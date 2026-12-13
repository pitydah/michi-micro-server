use axum::{http::StatusCode, Json};
use michi_playback::TrackResolver;
use sqlx::SqlitePool;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::RwLock;
use std::time::{Duration, Instant};
use uuid::Uuid;

use crate::AppState;

fn v1_error(
    status: StatusCode,
    code: &str,
    message: &str,
) -> (StatusCode, Json<serde_json::Value>) {
    (
        status,
        Json(serde_json::json!({
            "error": { "code": code, "message": message, "details": {} }
        })),
    )
}

fn v1_error_with_details(
    status: StatusCode,
    code: &str,
    message: &str,
    details: serde_json::Value,
) -> (StatusCode, Json<serde_json::Value>) {
    (
        status,
        Json(serde_json::json!({
            "error": { "code": code, "message": message, "details": details }
        })),
    )
}

/// Single authoritative mutation coordinator for the active playback queue.
///
/// Guarantees:
/// - All queue-mutating handlers (`create`, `add/append/next`, `jump`, `transfer`,
///   `reorder`, `clear`, `delete queue`, `delete item`, `save`, `restore`)
///   serialize via one async mutex without holding SQLite write transactions
///   open across audio engine operations.
/// - Assigns a fresh `server_boot_id` (UUID v4) per server process lifetime so
///   clients can reliably distinguish a server restart from a monotonic
///   `queue_version` progression.
/// - Enforces typed optimistic concurrency preconditions (`server_boot_id`,
///   `queue_id`, `expected_queue_version`) returning `409 Conflict` with
///   structured `details` before any state mutation occurs.
/// - Tracks explicit `degraded` state if an engine sync fails AND compensating
///   SQLite rollback also fails; rejects new mutations fail-closed with
///   `503 QUEUE_DEGRADED` until `reconcile_active_queue` verifies coherence.
///
/// Linearizable operation idempotency authority backed by SQLite `operation_idempotency_journal`
/// and in-process single-flight `Notify` waiters (R3-A01 / K22-DEF-04).
///
/// Guarantees:
/// - Atomic `BEGIN IMMEDIATE` reservation BEFORE any engine/queue mutation (`IN_FLIGHT`).
/// - Concurrent identical requests with the same `(principal, server, namespace, key)` wait for
///   the single owner and observe its exact receipt (NEVER double-executing NEXT/APPEND/CLEAR).
/// - Conflicting payload with same key (even while `IN_FLIGHT`) returns `409 IDEMPOTENCY_KEY_CONFLICT`.
/// - Invalid key or conflicting `Idempotency-Key` header vs body `operation_id` fails closed `400`
///   (NEVER silently degrades to non-idempotent execution).
/// - Survives restarts: stale `IN_FLIGHT` entries from a previous `server_boot_id` transition to
///   `UNKNOWN` (`409 OPERATION_OUTCOME_UNKNOWN`) so clients reconcile instead of blind-retrying.
/// - RAII Drop guard ensures dropped/cancelled futures never leave orphaned `IN_FLIGHT` locks.
pub fn extract_and_validate_idempotency_key(
    headers: &axum::http::HeaderMap,
    body_operation_id: Option<&str>,
) -> Result<Option<String>, (StatusCode, Json<serde_json::Value>)> {
    let header_raw = headers
        .get("Idempotency-Key")
        .map(|v| {
            v.to_str().map(str::trim).map_err(|_| {
                v1_error(
                    StatusCode::BAD_REQUEST,
                    "INVALID_IDEMPOTENCY_KEY",
                    "Idempotency-Key header must be valid ASCII/UTF-8",
                )
            })
        })
        .transpose()?;

    let body_raw = body_operation_id.map(str::trim);

    let validate = |s: &str| -> Result<String, (StatusCode, Json<serde_json::Value>)> {
        if s.is_empty() || s.len() > 128 {
            return Err(v1_error(
                StatusCode::BAD_REQUEST,
                "INVALID_IDEMPOTENCY_KEY",
                "operation_id / Idempotency-Key must be 1..=128 characters",
            ));
        }
        if !s
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b':'))
        {
            return Err(v1_error(
                StatusCode::BAD_REQUEST,
                "INVALID_IDEMPOTENCY_KEY",
                "operation_id / Idempotency-Key contains disallowed characters",
            ));
        }
        Ok(s.to_string())
    };

    match (header_raw, body_raw) {
        (Some(h), Some(b)) => {
            let h_valid = validate(h)?;
            let b_valid = validate(b)?;
            if h_valid != b_valid {
                return Err(v1_error(
                    StatusCode::BAD_REQUEST,
                    "IDEMPOTENCY_KEY_HEADER_BODY_CONFLICT",
                    "Idempotency-Key header does not match operation_id body field",
                ));
            }
            Ok(Some(h_valid))
        }
        (Some(h), None) => Ok(Some(validate(h)?)),
        (None, Some(b)) => Ok(Some(validate(b)?)),
        (None, None) => Ok(None),
    }
}

pub enum IdempotencyBeginOutcome {
    Acquired(IdempotencyGuard),
    Replay(StatusCode, serde_json::Value),
}

pub struct IdempotencyGuard {
    pool: SqlitePool,
    principal_id: String,
    server_identity: String,
    namespace: String,
    operation_key: String,
    waiters: std::sync::Arc<RwLock<HashMap<String, std::sync::Arc<tokio::sync::Notify>>>>,
    waiter_key: String,
    finalized: bool,
    mutation_started: bool,
}

impl IdempotencyGuard {
    /// Marks that a non-transactional side-effect is about to execute so if the task is dropped
    /// before finalization, the journal transitions to `UNKNOWN` rather than releasing the key.
    pub fn mark_mutation_started(&mut self) {
        self.mutation_started = true;
    }

    /// Finalizes the idempotent operation durably in SQLite and wakes any concurrent waiters.
    pub async fn commit(
        mut self,
        status: &str,
        status_code: StatusCode,
        response: &serde_json::Value,
    ) {
        self.finalized = true;
        let json_str = serde_json::to_string(response).unwrap_or_else(|_| "{}".to_string());
        let _ = michi_db::finalize_operation_idempotency(
            &self.pool,
            &self.principal_id,
            &self.server_identity,
            &self.namespace,
            &self.operation_key,
            status,
            status_code.as_u16(),
            Some(&json_str),
        )
        .await;
        self.notify_waiters();
    }

    fn notify_waiters(&self) {
        if let Ok(mut map) = self.waiters.write() {
            if let Some(n) = map.remove(&self.waiter_key) {
                n.notify_waiters();
            }
        }
    }
}

impl Drop for IdempotencyGuard {
    fn drop(&mut self) {
        if !self.finalized {
            let pool = self.pool.clone();
            let pid = self.principal_id.clone();
            let sid = self.server_identity.clone();
            let ns = self.namespace.clone();
            let key = self.operation_key.clone();
            let started = self.mutation_started;
            let waiters = self.waiters.clone();
            let wkey = self.waiter_key.clone();
            if let Ok(handle) = tokio::runtime::Handle::try_current() {
                handle.spawn(async move {
                    if started {
                        let _ = michi_db::finalize_operation_idempotency(
                            &pool, &pid, &sid, &ns, &key, "UNKNOWN", 409, None,
                        )
                        .await;
                    } else {
                        let _ = michi_db::release_unapplied_operation_idempotency(
                            &pool, &pid, &sid, &ns, &key,
                        )
                        .await;
                    }
                    if let Ok(mut map) = waiters.write() {
                        if let Some(n) = map.remove(&wkey) {
                            n.notify_waiters();
                        }
                    }
                });
            } else {
                self.notify_waiters();
            }
        }
    }
}

#[derive(Debug)]
pub struct ActiveQueueCoordinator {
    /// R16-08: RwLock allows concurrent coherent `GET /api/v1/queue` snapshots
    /// without blocking each other or audio I/O, while serializing all mutators
    /// exclusively so SQLite, PlaybackEngine, and `queue_version` stay atomic.
    mutation_lock: tokio::sync::RwLock<()>,
    server_boot_id: Uuid,
    version: AtomicU64,
    degraded: AtomicBool,
    degraded_reason: RwLock<Option<String>>,
    /// R3-A01: Single-flight in-process waiters keyed by `(principal, server, namespace, op_key)`.
    inflight_waiters: std::sync::Arc<RwLock<HashMap<String, std::sync::Arc<tokio::sync::Notify>>>>,
}

impl Default for ActiveQueueCoordinator {
    fn default() -> Self {
        Self::new()
    }
}

impl ActiveQueueCoordinator {
    pub fn new() -> Self {
        Self {
            mutation_lock: tokio::sync::RwLock::new(()),
            server_boot_id: Uuid::new_v4(),
            version: AtomicU64::new(0),
            degraded: AtomicBool::new(false),
            degraded_reason: RwLock::new(None),
            inflight_waiters: std::sync::Arc::new(RwLock::new(HashMap::new())),
        }
    }

    /// Linearizable idempotency entry point backed by SQLite `BEGIN IMMEDIATE` journal + single-flight notify.
    #[allow(clippy::too_many_arguments)]
    pub async fn begin_idempotent_operation(
        &self,
        pool: &SqlitePool,
        principal_id: &str,
        server_identity: &str,
        namespace: &str,
        operation_key: &str,
        payload_hash: &str,
    ) -> Result<IdempotencyBeginOutcome, (StatusCode, Json<serde_json::Value>)> {
        const TTL_SECS: i64 = 300;
        const MAX_PER_PRINCIPAL: i64 = 128;
        const MAX_GLOBAL: i64 = 2048;

        let boot_str = self.server_boot_id.to_string();
        let waiter_key =
            format!("{principal_id}\x1f{server_identity}\x1f{namespace}\x1f{operation_key}");
        let deadline = Instant::now() + Duration::from_secs(10);

        loop {
            // R4-A05: Register & enable `Notify` waiter BEFORE querying SQLite so a concurrent
            // owner finalizing right after our DB read can NEVER cause a lost wakeup!
            let notify_arc = self.inflight_waiters.write().ok().map(|mut map| {
                map.entry(waiter_key.clone())
                    .or_insert_with(|| std::sync::Arc::new(tokio::sync::Notify::new()))
                    .clone()
            });
            let notified_fut = notify_arc.as_ref().map(|n| n.notified());
            tokio::pin!(notified_fut);
            if let Some(fut) = notified_fut.as_mut().as_pin_mut() {
                fut.enable();
            }

            let outcome = michi_db::reserve_operation_idempotency(
                pool,
                principal_id,
                server_identity,
                namespace,
                operation_key,
                payload_hash,
                &boot_str,
                TTL_SECS,
                MAX_PER_PRINCIPAL,
                MAX_GLOBAL,
            )
            .await
            .map_err(|e| {
                self.prune_unused_waiter(&waiter_key, &notify_arc);
                v1_error(
                    StatusCode::SERVICE_UNAVAILABLE,
                    "IDEMPOTENCY_STORE_UNAVAILABLE",
                    &format!("failed to reserve operation idempotency: {e}"),
                )
            })?;

            match outcome {
                michi_db::IdempotencyReserveOutcome::Acquired => {
                    return Ok(IdempotencyBeginOutcome::Acquired(IdempotencyGuard {
                        pool: pool.clone(),
                        principal_id: principal_id.to_string(),
                        server_identity: server_identity.to_string(),
                        namespace: namespace.to_string(),
                        operation_key: operation_key.to_string(),
                        waiters: self.inflight_waiters.clone(),
                        waiter_key,
                        finalized: false,
                        mutation_started: false,
                    }));
                }
                michi_db::IdempotencyReserveOutcome::Replay {
                    status_code,
                    response_json,
                } => {
                    self.prune_unused_waiter(&waiter_key, &notify_arc);
                    let mut val: serde_json::Value = serde_json::from_str(&response_json)
                        .unwrap_or_else(|_| serde_json::json!({}));
                    if let Some(obj) = val.as_object_mut() {
                        obj.insert("idempotent_replay".to_string(), serde_json::json!(true));
                        obj.insert("operation_id".to_string(), serde_json::json!(operation_key));
                    }
                    let st = StatusCode::from_u16(status_code).unwrap_or(StatusCode::OK);
                    return Ok(IdempotencyBeginOutcome::Replay(st, val));
                }
                michi_db::IdempotencyReserveOutcome::Conflict => {
                    self.prune_unused_waiter(&waiter_key, &notify_arc);
                    return Err(v1_error(
                        StatusCode::CONFLICT,
                        "IDEMPOTENCY_KEY_CONFLICT",
                        "operation_id / Idempotency-Key was already used with a different command payload",
                    ));
                }
                michi_db::IdempotencyReserveOutcome::Unknown { boot_id } => {
                    self.prune_unused_waiter(&waiter_key, &notify_arc);
                    return Err(v1_error_with_details(
                        StatusCode::CONFLICT,
                        "OPERATION_OUTCOME_UNKNOWN",
                        "previous execution outcome is unknown (process restarted or cancelled mid-effect); refresh state before issuing a new operation",
                        serde_json::json!({
                            "operation_id": operation_key,
                            "recorded_boot_id": boot_id,
                            "actual_server_boot_id": self.server_boot_id,
                            "actual_queue_version": self.version(),
                        }),
                    ));
                }
                michi_db::IdempotencyReserveOutcome::CapacityExceeded => {
                    self.prune_unused_waiter(&waiter_key, &notify_arc);
                    return Err(v1_error(
                        StatusCode::TOO_MANY_REQUESTS,
                        "IDEMPOTENCY_CAPACITY_EXCEEDED",
                        "too many concurrent in-flight idempotent operations; retry shortly",
                    ));
                }
                michi_db::IdempotencyReserveOutcome::InFlight => {
                    if Instant::now() >= deadline {
                        self.prune_unused_waiter(&waiter_key, &notify_arc);
                        return Err(v1_error_with_details(
                            StatusCode::CONFLICT,
                            "OPERATION_IN_PROGRESS",
                            "operation with this Idempotency-Key is still in flight; retry to observe receipt",
                            serde_json::json!({
                                "operation_id": operation_key,
                                "actual_server_boot_id": self.server_boot_id,
                                "actual_queue_version": self.version(),
                            }),
                        ));
                    }
                    if let Some(fut) = notified_fut.as_pin_mut() {
                        let _ = tokio::time::timeout(Duration::from_millis(200), fut).await;
                    } else {
                        tokio::time::sleep(Duration::from_millis(25)).await;
                    }
                }
            }
        }
    }

    fn prune_unused_waiter(
        &self,
        waiter_key: &str,
        local_arc: &Option<std::sync::Arc<tokio::sync::Notify>>,
    ) {
        let Some(local) = local_arc else {
            return;
        };
        if let Ok(mut map) = self.inflight_waiters.write() {
            if let Some(existing) = map.get(waiter_key) {
                if std::sync::Arc::ptr_eq(existing, local)
                    && std::sync::Arc::strong_count(existing) <= 2
                {
                    map.remove(waiter_key);
                }
            }
        }
    }

    pub fn server_boot_id(&self) -> Uuid {
        self.server_boot_id
    }

    /// Exclusive write lock for all queue-mutating handlers.
    pub async fn lock(&self) -> tokio::sync::RwLockWriteGuard<'_, ()> {
        self.mutation_lock.write().await
    }

    /// Shared read lock for coherent `GET /api/v1/queue` snapshots (R16-08).
    pub async fn read_lock(&self) -> tokio::sync::RwLockReadGuard<'_, ()> {
        self.mutation_lock.read().await
    }

    pub fn version(&self) -> u64 {
        self.version.load(Ordering::SeqCst)
    }

    pub fn bump_version(&self) -> u64 {
        self.version.fetch_add(1, Ordering::SeqCst) + 1
    }

    /// Evaluates optional R1.5 optimistic concurrency preconditions inside the
    /// coordinator lock before any mutation occurs. Legacy callers that omit
    /// preconditions continue working with full backwards compatibility.
    pub fn verify_preconditions(
        &self,
        active_queue_id: &Uuid,
        queue_id: Option<Uuid>,
        expected_queue_version: Option<u64>,
        server_boot_id: Option<Uuid>,
        allow_other_queue_id: bool,
    ) -> Result<(), (StatusCode, Json<serde_json::Value>)> {
        let actual_boot_id = self.server_boot_id;
        let actual_version = self.version();

        if let Some(expected_boot) = server_boot_id {
            if expected_boot != actual_boot_id {
                return Err(v1_error_with_details(
                    StatusCode::CONFLICT,
                    "SERVER_BOOT_MISMATCH",
                    "server restarted since client snapshot; refresh queue state before retrying",
                    serde_json::json!({
                        "expected_server_boot_id": expected_boot,
                        "actual_server_boot_id": actual_boot_id,
                        "queue_id": active_queue_id,
                        "actual_queue_version": actual_version,
                    }),
                ));
            }
        }

        if let Some(expected_qid) = queue_id {
            if !allow_other_queue_id && expected_qid != *active_queue_id {
                return Err(v1_error_with_details(
                    StatusCode::CONFLICT,
                    "QUEUE_ID_MISMATCH",
                    &format!(
                        "expected queue_id {expected_qid} does not match active queue_id {active_queue_id}"
                    ),
                    serde_json::json!({
                        "expected_queue_id": expected_qid,
                        "actual_queue_id": active_queue_id,
                        "actual_queue_version": actual_version,
                        "server_boot_id": actual_boot_id,
                    }),
                ));
            }
        }

        if let Some(expected_ver) = expected_queue_version {
            if expected_ver != actual_version {
                return Err(v1_error_with_details(
                    StatusCode::CONFLICT,
                    "QUEUE_VERSION_CONFLICT",
                    &format!(
                        "expected queue_version {expected_ver} does not match active queue_version {actual_version}"
                    ),
                    serde_json::json!({
                        "expected_queue_version": expected_ver,
                        "actual_queue_version": actual_version,
                        "queue_id": active_queue_id,
                        "server_boot_id": actual_boot_id,
                    }),
                ));
            }
        }

        Ok(())
    }

    pub fn is_degraded(&self) -> bool {
        self.degraded.load(Ordering::SeqCst)
    }

    pub fn degraded_reason(&self) -> Option<String> {
        self.degraded_reason.read().ok().and_then(|g| g.clone())
    }

    /// Rejects new mutations fail-closed whenever SQLite and PlaybackEngine have
    /// entered an unrecovered degraded state.
    pub fn ensure_coherent(&self) -> Result<(), (StatusCode, Json<serde_json::Value>)> {
        if self.is_degraded() {
            let reason = self
                .degraded_reason()
                .unwrap_or_else(|| "queue storage and playback engine diverged".to_string());
            return Err(v1_error(
                StatusCode::SERVICE_UNAVAILABLE,
                "QUEUE_DEGRADED",
                &format!("active queue is in degraded state until reconciled: {reason}"),
            ));
        }
        Ok(())
    }

    pub fn mark_degraded(&self, reason: impl Into<String>) {
        let msg = reason.into();
        if let Ok(mut guard) = self.degraded_reason.write() {
            *guard = Some(msg);
        }
        self.degraded.store(true, Ordering::SeqCst);
    }

    pub fn clear_degraded(&self) {
        self.degraded.store(false, Ordering::SeqCst);
        if let Ok(mut guard) = self.degraded_reason.write() {
            *guard = None;
        }
    }
}

/// Snapshot of a persisted `queue_items` row used for verified compensating
/// rollback if PlaybackEngine synchronization fails after SQLite commit.
#[derive(Debug, Clone)]
pub struct QueueItemBackup {
    pub id: String,
    pub track_id: String,
    pub position: i64,
    pub added_at: String,
}

/// Read the current ordered items of a queue prior to mutation so a verified
/// compensating rollback can restore exact row IDs, positions, and timestamps.
pub async fn snapshot_queue_items(
    pool: &SqlitePool,
    queue_id: &Uuid,
) -> Result<Vec<QueueItemBackup>, (StatusCode, Json<serde_json::Value>)> {
    let rows = sqlx::query_as::<_, (String, String, i64, String)>(
        "SELECT id, track_id, position, added_at FROM queue_items WHERE queue_id = ? ORDER BY position ASC",
    )
    .bind(queue_id.to_string())
    .fetch_all(pool)
    .await
    .map_err(|e| {
        v1_error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "DATABASE_ERROR",
            &e.to_string(),
        )
    })?;

    Ok(rows
        .into_iter()
        .map(|(id, track_id, position, added_at)| QueueItemBackup {
            id,
            track_id,
            position,
            added_at,
        })
        .collect())
}

/// Verified compensating rollback for `queue_items` after a PlaybackEngine sync
/// error. Every SQLite statement result is checked; if rollback fails, the
/// coordinator enters fail-closed `degraded` state (`503 QUEUE_DEGRADED`) until
/// `reconcile_active_queue` succeeds.
pub async fn restore_queue_items_or_degrade(
    state: &AppState,
    queue_id: &Uuid,
    previous_items: &[QueueItemBackup],
    ensure_queue_name: Option<&str>,
    engine_error: &str,
) -> (StatusCode, Json<serde_json::Value>) {
    let rollback_result: Result<(), sqlx::Error> = async {
        let mut rb_tx = state.db.begin_with("BEGIN IMMEDIATE").await?;
        let now = chrono::Utc::now().to_rfc3339();
        if let Some(q_name) = ensure_queue_name {
            sqlx::query(
                "INSERT OR IGNORE INTO queues (id, name, created_at, updated_at) VALUES (?, ?, ?, ?)",
            )
            .bind(queue_id.to_string())
            .bind(q_name)
            .bind(&now)
            .bind(&now)
            .execute(&mut *rb_tx)
            .await?;
        }
        sqlx::query("DELETE FROM queue_items WHERE queue_id = ?")
            .bind(queue_id.to_string())
            .execute(&mut *rb_tx)
            .await?;
        for item in previous_items {
            sqlx::query(
                "INSERT INTO queue_items (id, queue_id, track_id, position, added_at) VALUES (?, ?, ?, ?, ?)",
            )
            .bind(&item.id)
            .bind(queue_id.to_string())
            .bind(&item.track_id)
            .bind(item.position)
            .bind(&item.added_at)
            .execute(&mut *rb_tx)
            .await?;
        }
        sqlx::query("UPDATE queues SET updated_at = ? WHERE id = ?")
            .bind(&now)
            .bind(queue_id.to_string())
            .execute(&mut *rb_tx)
            .await?;
        rb_tx.commit().await?;
        Ok(())
    }
    .await;

    match rollback_result {
        Ok(()) => v1_error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "RUNTIME_SYNC_FAILED",
            engine_error,
        ),
        Err(rb_err) => {
            let reason = format!(
                "engine sync failed ({engine_error}) and compensating SQLite rollback failed ({rb_err})"
            );
            tracing::error!("ActiveQueueCoordinator entering DEGRADED state: {reason}");
            state.queue_coordinator.mark_degraded(reason.clone());
            v1_error(
                StatusCode::SERVICE_UNAVAILABLE,
                "QUEUE_DEGRADED",
                &format!("active queue entered degraded state until reconciled: {reason}"),
            )
        }
    }
}

/// Explicitly reconciles SQLite active queue state into PlaybackEngine and clears
/// degraded status ONLY after synchronization succeeds.
pub async fn reconcile_active_queue(
    state: &AppState,
) -> Result<u64, (StatusCode, Json<serde_json::Value>)> {
    let _guard = state.queue_coordinator.lock().await;
    let active_queue_id = get_or_create_active_queue(&state.db).await.map_err(|e| {
        v1_error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "DATABASE_ERROR",
            &e.to_string(),
        )
    })?;
    let cur_track_id = state
        .playback_engine
        .snapshot()
        .await
        .map_err(|e| {
            v1_error(
                StatusCode::INTERNAL_SERVER_ERROR,
                "ENGINE_UNAVAILABLE",
                &e.to_string(),
            )
        })?
        .track_id;
    sync_active_queue_to_engine(state, &active_queue_id, cur_track_id).await?;
    state.queue_coordinator.clear_degraded();
    Ok(state.queue_coordinator.bump_version())
}

/// All-or-nothing validation of a sequence of track IDs using SqliteTrackResolver
pub async fn validate_and_load_tracks(
    pool: &SqlitePool,
    track_ids: &[Uuid],
    music_paths: &[PathBuf],
) -> Result<Vec<michi_core::Track>, (StatusCode, Json<serde_json::Value>)> {
    let resolver = michi_playback::SqliteTrackResolver::new(pool.clone(), music_paths.to_vec());
    let mut tracks = Vec::with_capacity(track_ids.len());

    for tid in track_ids {
        match resolver.get_track(*tid).await {
            Ok(track) => tracks.push(track),
            Err(e) => {
                let status = match e {
                    michi_playback::PlaybackError::TrackNotFound(_)
                    | michi_playback::PlaybackError::TrackFileMissing(_)
                    | michi_playback::PlaybackError::TrackOutsideLibrary(_) => {
                        StatusCode::NOT_FOUND
                    }
                    _ => StatusCode::BAD_REQUEST,
                };
                return Err(v1_error(
                    status,
                    e.error_code(),
                    &format!("track {tid} validation failed: {e}"),
                ));
            }
        }
    }

    Ok(tracks)
}

/// Read-only lookup for the single canonical active queue (MSH05 / V20: never mutates SQLite on GET).
pub async fn get_active_queue_readonly(pool: &SqlitePool) -> Result<Option<Uuid>, sqlx::Error> {
    let row = sqlx::query_as::<_, (String,)>(
        "SELECT id FROM queues WHERE name = 'active-queue' ORDER BY datetime(created_at) DESC LIMIT 1",
    )
    .fetch_optional(pool)
    .await?;

    match row {
        Some((id_str,)) => {
            let id = Uuid::parse_str(&id_str).map_err(|e| {
                sqlx::Error::Decode(Box::new(std::io::Error::new(
                    std::io::ErrorKind::InvalidData,
                    format!("corrupt queue UUID '{id_str}': {e}"),
                )))
            })?;
            Ok(Some(id))
        }
        None => Ok(None),
    }
}

/// Helper to get or create the single canonical active queue
pub async fn get_or_create_active_queue(pool: &SqlitePool) -> Result<Uuid, sqlx::Error> {
    let row = sqlx::query_as::<_, (String,)>(
        "SELECT id FROM queues WHERE name = 'active-queue' ORDER BY datetime(created_at) DESC LIMIT 1"
    )
    .fetch_optional(pool)
    .await?;

    if let Some((id_str,)) = row {
        let id = Uuid::parse_str(&id_str).map_err(|e| {
            sqlx::Error::Decode(Box::new(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                format!("corrupt queue UUID '{id_str}': {e}"),
            )))
        })?;
        return Ok(id);
    }

    let new_id = Uuid::new_v4();
    let now = chrono::Utc::now().to_rfc3339();
    sqlx::query(
        "INSERT INTO queues (id, name, created_at, updated_at) VALUES (?, 'active-queue', ?, ?)",
    )
    .bind(new_id.to_string())
    .bind(&now)
    .bind(&now)
    .execute(pool)
    .await?;

    Ok(new_id)
}

/// Synchronize the canonical active queue from SQLite to the autonomous PlaybackEngine
pub async fn sync_active_queue_to_engine(
    state: &AppState,
    active_queue_id: &Uuid,
    current_track_id: Option<Uuid>,
) -> Result<(), (StatusCode, Json<serde_json::Value>)> {
    let items_rows = sqlx::query_as::<_, (String, i64)>(
        "SELECT track_id, position FROM queue_items WHERE queue_id = ? ORDER BY position ASC",
    )
    .bind(active_queue_id.to_string())
    .fetch_all(&state.db)
    .await
    .map_err(|e| {
        v1_error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "DATABASE_ERROR",
            &e.to_string(),
        )
    })?;

    if items_rows.is_empty() {
        state
            .playback_engine
            .set_queue(Vec::new(), 0, None)
            .await
            .map_err(|e| {
                v1_error(
                    StatusCode::INTERNAL_SERVER_ERROR,
                    "RUNTIME_SYNC_FAILED",
                    &e.to_string(),
                )
            })?;
        return Ok(());
    }

    let resolver = michi_playback::SqliteTrackResolver::new(
        state.db.clone(),
        state.config.music_paths.clone(),
    );

    let mut runtime_tracks = Vec::with_capacity(items_rows.len());
    for (tid_str, _) in &items_rows {
        let tid = Uuid::parse_str(tid_str).map_err(|e| {
            v1_error(
                StatusCode::INTERNAL_SERVER_ERROR,
                "RUNTIME_SYNC_FAILED",
                &format!("invalid track UUID {tid_str} in queue: {e}"),
            )
        })?;

        let track = resolver.get_track(tid).await.map_err(|e| {
            v1_error(
                StatusCode::INTERNAL_SERVER_ERROR,
                "RUNTIME_SYNC_FAILED",
                &format!("failed to resolve queue track {tid}: {e}"),
            )
        })?;

        runtime_tracks.push(track);
    }

    let cur_idx = if let Some(ref cur_tid) = current_track_id {
        let preferred_idx = state
            .playback_engine
            .snapshot()
            .await
            .ok()
            .and_then(|s| s.queue_index)
            .filter(|&idx| runtime_tracks.get(idx).map(|t| t.id) == Some(*cur_tid));
        preferred_idx.unwrap_or_else(|| {
            runtime_tracks
                .iter()
                .position(|t| t.id == *cur_tid)
                .unwrap_or(0)
        })
    } else {
        0
    };

    state
        .playback_engine
        .set_queue(runtime_tracks, cur_idx, current_track_id)
        .await
        .map_err(|e| {
            v1_error(
                StatusCode::INTERNAL_SERVER_ERROR,
                "RUNTIME_SYNC_FAILED",
                &e.to_string(),
            )
        })?;

    Ok(())
}
