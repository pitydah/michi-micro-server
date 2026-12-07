use axum::{
    extract::{Path, State},
    http::{header, HeaderMap, HeaderValue, StatusCode},
    response::IntoResponse,
    Json,
};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use uuid::Uuid;

use crate::AppState;
use michi_identity::{
    IdentityError, PairConfirmRequest, PairConfirmResponse, PairStartRequest, PairStartResponse,
};
use michi_link::{
    generate_device_token, hash_token,
    models::{TokenRefreshRequest, TokenRefreshResponse},
    DeviceEntry, TokenType,
};

/// Returns a deterministic, non-reversible 8-hex-char pseudonym (`id#<8hex>`) for structured
/// pairing-boundary diagnostics. Never returns raw session IDs, client IDs, PINs, or tokens.
pub fn pseudonymize_boundary_id(raw: &str) -> String {
    let digest = hash_token(raw);
    let prefix: String = digest.chars().take(8).collect();
    format!("id#{prefix}")
}

/// Emit an allowlist-only structured rejection event for pairing/Home boundary correlation (I02).
/// Never logs raw PINs, tokens, passwords, headers, device names, or free-form request bodies.
pub fn emit_pairing_boundary_rejection(
    phase: &'static str,
    route: &'static str,
    status: u16,
    reason: &'static str,
    raw_ref: Option<&str>,
) {
    let ref_pseudo = raw_ref
        .filter(|s| !s.is_empty())
        .map(pseudonymize_boundary_id)
        .unwrap_or_else(|| "id#none".to_string());
    tracing::warn!(
        target: "michi_pairing_boundary",
        phase = phase,
        route = route,
        status = status,
        reason = reason,
        entity_ref = %ref_pseudo,
        "pairing boundary rejected"
    );
}

/// Maximum number of active pending pairing sessions admitted concurrently (fail-closed).
/// Active sessions are NEVER silently evicted to admit new sessions (S731-03).
pub const MAX_PAIRING_DISPLAY_ENTRIES: usize = 64;
/// Maximum number of resolved UI display history records retained in RAM (purely observability;
/// evicting resolved history NEVER weakens authorization because confirm uses the active allowlist).
pub const MAX_RESOLVED_PAIRING_HISTORY: usize = 64;
/// Retention window (seconds) for resolved (confirmed/cancelled/expired/exhausted/failed) display entries.
pub const RESOLVED_PAIRING_TOMBSTONE_SECS: i64 = 120;
/// Maximum number of unexpired `challenge_nonce` values retained for `POST /api/v1/pair/start`
/// anti-replay protection (fail-closed if saturated with unexpired entries; S731-04).
pub const MAX_SEEN_CHALLENGE_NONCES: usize = 4096;
/// Retention window (seconds) for `challenge_nonce` anti-replay tracking (strictly >= 5m session TTL).
pub const CHALLENGE_NONCE_TTL_SECS: i64 = 600;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PairingSessionDisplayStatus {
    Pending,
    Confirming,
    Confirmed,
    Cancelled,
    Expired,
    Exhausted,
    Failed,
}

#[derive(Debug, Clone)]
pub struct PendingPairingSessionRecord {
    pub session_id: Uuid,
    pub device_name: String,
    pub device_type: String,
    pub roles: Vec<String>,
    pub client_michi_id: String,
    pub source_ip: String,
    pub pin: String,
    pub created_at: chrono::DateTime<chrono::Utc>,
    pub expires_at: chrono::DateTime<chrono::Utc>,
    pub attempts_remaining: u8,
    pub status: PairingSessionDisplayStatus,
    pub resolved_at: Option<chrono::DateTime<chrono::Utc>>,
}

/// Authoritative, bounded, fail-closed coordinator for `SERVER_CODE` pairing sessions (R1.7.3.1).
///
/// Security invariants:
/// - `active` is the **mandatory allowlist** for live pending sessions (hard cap
///   `MAX_PAIRING_DISPLAY_ENTRIES = 64`). When full of unexpired pending sessions, new starts
///   are rejected fail-closed (`429 RATE_LIMITED`) rather than evicting live sessions.
/// - Cancellation removes the session from `active`, wipes its PIN in RAM, AND immediately
///   purges it from `PairingRegistry`. It does NOT rely on a finite `cancelled_until` blacklist,
///   so cancellation is permanently irreversible under arbitrary load or eviction pressure (S731-01).
/// - `resolved` is strictly a bounded UI observability ring (`MAX_RESOLVED_PAIRING_HISTORY = 64`)
///   with all PINs wiped (`""`). Evicting a resolved display entry NEVER reactivates a session.
/// - `seen_challenge_nonces` provides bounded fail-closed replay protection for `pair/start` (S731-04).
/// - All transitions between `start`, `cancel`, `confirm`, and `cleanup_expired` serialize on
///   this store's write lock (never held across async SQLite or network I/O; S731-02).
#[derive(Debug, Default)]
pub struct PairingSessionDisplayStore {
    active: HashMap<Uuid, PendingPairingSessionRecord>,
    /// Client Ed25519 public key (base64url) for each active session, used to immediately
    /// purge cancelled sessions from `PairingRegistry` without modifying `vendor/michi-link`.
    active_pubkeys: HashMap<Uuid, String>,
    resolved: HashMap<Uuid, PendingPairingSessionRecord>,
    seen_challenge_nonces: HashMap<String, chrono::DateTime<chrono::Utc>>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StartAdmissionError {
    NonceReplayed,
    NonceStoreSaturated,
    ActiveCapacityFull,
}

impl PairingSessionDisplayStore {
    pub fn new() -> Self {
        Self::default()
    }

    fn push_resolved(&mut self, mut rec: PendingPairingSessionRecord) {
        rec.pin.clear();
        while self.resolved.len() >= MAX_RESOLVED_PAIRING_HISTORY {
            // Never evict an in-flight `Confirming` guard while SQLite persistence is active.
            let evict_id = self
                .resolved
                .values()
                .filter(|r| r.status != PairingSessionDisplayStatus::Confirming)
                .min_by_key(|r| r.resolved_at.unwrap_or(r.created_at))
                .map(|r| r.session_id);
            match evict_id {
                Some(id) => {
                    self.resolved.remove(&id);
                }
                None => break,
            }
        }
        self.resolved.insert(rec.session_id, rec);
    }

    pub fn cleanup_expired(&mut self, now: chrono::DateTime<chrono::Utc>) -> Vec<Uuid> {
        let mut newly_expired = Vec::new();
        let expired_ids: Vec<Uuid> = self
            .active
            .iter()
            .filter(|(_, rec)| rec.expires_at <= now)
            .map(|(id, _)| *id)
            .collect();
        for id in expired_ids {
            if let Some(mut rec) = self.active.remove(&id) {
                self.active_pubkeys.remove(&id);
                rec.pin.clear();
                rec.status = PairingSessionDisplayStatus::Expired;
                rec.resolved_at = Some(now);
                self.push_resolved(rec);
                newly_expired.push(id);
            }
        }
        let tombstone_cutoff = now - chrono::Duration::seconds(RESOLVED_PAIRING_TOMBSTONE_SECS);
        self.resolved.retain(|_, rec| {
            // Keep in-flight Confirming entries until SQLite finishes.
            if rec.status == PairingSessionDisplayStatus::Confirming {
                return true;
            }
            rec.resolved_at
                .map(|t| t > tombstone_cutoff)
                .unwrap_or(false)
        });
        self.seen_challenge_nonces.retain(|_, exp| *exp > now);
        newly_expired
    }

    /// Check anti-replay and active capacity fail-closed BEFORE invoking `PairingRegistry::start_server`.
    pub fn check_start_admission(
        &mut self,
        challenge_nonce: &str,
        now: chrono::DateTime<chrono::Utc>,
    ) -> Result<(), StartAdmissionError> {
        self.cleanup_expired(now);
        if self.seen_challenge_nonces.contains_key(challenge_nonce) {
            return Err(StartAdmissionError::NonceReplayed);
        }
        if self.seen_challenge_nonces.len() >= MAX_SEEN_CHALLENGE_NONCES {
            return Err(StartAdmissionError::NonceStoreSaturated);
        }
        if self.active.len() >= MAX_PAIRING_DISPLAY_ENTRIES {
            return Err(StartAdmissionError::ActiveCapacityFull);
        }
        Ok(())
    }

    /// Admit a newly created `PairingRegistry` session into the authoritative active allowlist
    /// and record its `challenge_nonce` for replay protection.
    pub fn admit_pending_with_nonce(
        &mut self,
        record: PendingPairingSessionRecord,
        client_public_key: String,
        challenge_nonce: String,
        now: chrono::DateTime<chrono::Utc>,
    ) {
        let session_id = record.session_id;
        self.active.insert(session_id, record);
        self.active_pubkeys.insert(session_id, client_public_key);
        self.seen_challenge_nonces.insert(
            challenge_nonce,
            now + chrono::Duration::seconds(CHALLENGE_NONCE_TTL_SECS),
        );
    }

    /// Direct insertion helper preserved for unit/regression tests that inject expired records.
    /// Live unexpired sessions are never silently evicted; expired records move directly to
    /// bounded `resolved` history with wiped PINs.
    pub fn insert_pending(&mut self, mut record: PendingPairingSessionRecord) {
        let now = chrono::Utc::now();
        self.cleanup_expired(now);
        if record.expires_at <= now {
            record.pin.clear();
            record.status = PairingSessionDisplayStatus::Expired;
            record.resolved_at = Some(now);
            self.push_resolved(record);
            return;
        }
        if self.active.len() >= MAX_PAIRING_DISPLAY_ENTRIES {
            // Fail-closed: never silently evict an active pending session.
            return;
        }
        self.active.insert(record.session_id, record);
    }

    pub fn resolved_status(&self, session_id: &Uuid) -> Option<PairingSessionDisplayStatus> {
        self.resolved.get(session_id).map(|r| r.status)
    }

    pub fn is_active(&self, session_id: &Uuid) -> bool {
        self.active.contains_key(session_id)
    }

    pub fn record_failed_attempt(&mut self, session_id: &Uuid, exhausted: bool) -> Option<String> {
        let now = chrono::Utc::now();
        let should_exhaust = if let Some(rec) = self.active.get_mut(session_id) {
            rec.attempts_remaining = rec.attempts_remaining.saturating_sub(1);
            exhausted || rec.attempts_remaining == 0
        } else {
            return None;
        };
        if should_exhaust {
            if let Some(mut rec) = self.active.remove(session_id) {
                self.active_pubkeys.remove(session_id);
                let old_pin = std::mem::take(&mut rec.pin);
                rec.status = PairingSessionDisplayStatus::Exhausted;
                rec.resolved_at = Some(now);
                self.push_resolved(rec);
                return Some(old_pin);
            }
        }
        None
    }

    pub fn mark_expired(&mut self, session_id: &Uuid) -> Option<String> {
        let now = chrono::Utc::now();
        if let Some(mut rec) = self.active.remove(session_id) {
            self.active_pubkeys.remove(session_id);
            let old_pin = std::mem::take(&mut rec.pin);
            rec.status = PairingSessionDisplayStatus::Expired;
            rec.resolved_at = Some(now);
            self.push_resolved(rec);
            return Some(old_pin);
        }
        None
    }

    /// Atomically transition an active session into `Confirming` right after
    /// `PairingRegistry::confirm` succeeds (linearization point for confirm, BEFORE SQLite I/O).
    pub fn mark_confirming(&mut self, session_id: &Uuid) -> Option<String> {
        let now = chrono::Utc::now();
        if let Some(mut rec) = self.active.remove(session_id) {
            self.active_pubkeys.remove(session_id);
            let old_pin = std::mem::take(&mut rec.pin);
            rec.status = PairingSessionDisplayStatus::Confirming;
            rec.resolved_at = Some(now);
            self.push_resolved(rec);
            return Some(old_pin);
        }
        None
    }

    /// Finalize a `Confirming` session after SQLite persistence succeeds (`Confirmed`)
    /// or fails (`Failed` — session remains permanently unusable with zero orphan tokens).
    pub fn finalize_confirm(&mut self, session_id: &Uuid, succeeded: bool) {
        let now = chrono::Utc::now();
        if let Some(rec) = self.resolved.get_mut(session_id) {
            rec.pin.clear();
            rec.status = if succeeded {
                PairingSessionDisplayStatus::Confirmed
            } else {
                PairingSessionDisplayStatus::Failed
            };
            rec.resolved_at = Some(now);
        }
    }

    /// Atomically cancel a pending session: removes it from `active`, wipes its PIN,
    /// returns `(wiped_pin, client_michi_id, client_public_key, source_ip)` so the caller
    /// purges `PairingRegistry` while still holding the coordinator lock, and records
    /// `Cancelled` in bounded `resolved` UI history.
    pub fn cancel_session(
        &mut self,
        session_id: &Uuid,
    ) -> Result<(String, String, Option<String>, String), PairingSessionDisplayStatus> {
        let now = chrono::Utc::now();
        self.cleanup_expired(now);
        if let Some(mut rec) = self.active.remove(session_id) {
            let pubkey = self.active_pubkeys.remove(session_id);
            let old_pin = std::mem::take(&mut rec.pin);
            let client_michi_id = rec.client_michi_id.clone();
            let source_ip = rec.source_ip.clone();
            rec.status = PairingSessionDisplayStatus::Cancelled;
            rec.resolved_at = Some(now);
            self.push_resolved(rec);
            return Ok((old_pin, client_michi_id, pubkey, source_ip));
        }
        if let Some(rec) = self.resolved.get(session_id) {
            return Err(rec.status);
        }
        Err(PairingSessionDisplayStatus::Expired)
    }

    pub fn list_snapshot(
        &mut self,
        now: chrono::DateTime<chrono::Utc>,
    ) -> Vec<PendingPairingSessionRecord> {
        self.cleanup_expired(now);
        let mut items: Vec<PendingPairingSessionRecord> = self
            .active
            .values()
            .chain(self.resolved.values())
            .cloned()
            .collect();
        items.sort_by(|a, b| {
            let a_pending = a.status == PairingSessionDisplayStatus::Pending;
            let b_pending = b.status == PairingSessionDisplayStatus::Pending;
            b_pending
                .cmp(&a_pending)
                .then_with(|| b.created_at.cmp(&a.created_at))
        });
        items
    }

    pub fn active_pending_count(&self) -> usize {
        self.active.len()
    }

    pub fn contains_pending_pin(&self, pin: &str) -> bool {
        self.active.values().any(|r| r.pin == pin)
    }

    pub fn record_count(&self) -> usize {
        self.active.len() + self.resolved.len()
    }

    pub fn seen_nonce_count(&self) -> usize {
        self.seen_challenge_nonces.len()
    }
}

/// Immediately purges a cancelled session from the vendored `PairingRegistry` by submitting
/// a guaranteed-invalid non-numeric PIN (`"______"`) until `PairingRegistry::confirm` removes
/// the session and zeroes its secrets (`attempts_remaining == 0`).
///
/// Called strictly while holding the `pairing_session_store` write lock so no concurrent
/// confirm can interleave. Requires zero changes to `vendor/michi-link`.
fn purge_session_from_registry(
    registry: &michi_identity::PairingRegistry,
    session_id: Uuid,
    client_michi_id: &str,
    client_public_key: Option<&str>,
    source_ip: &str,
) {
    let Some(public_key) = client_public_key.filter(|k| !k.is_empty()) else {
        return;
    };
    let dummy = PairConfirmRequest {
        session_id,
        pin: "______".to_string(),
        michi_id: client_michi_id.to_string(),
        public_key: public_key.to_string(),
    };
    for _ in 0..10 {
        match registry.confirm(&dummy, source_ip) {
            Err(IdentityError::PairingPinMismatch) => continue,
            // PairingAttemptsExceeded => sessions.remove(&session_id) executed!
            // PairingNotFound / PairingExpired / PairingAlreadyConsumed => already gone!
            Err(_) | Ok(_) => break,
        }
    }
}

fn no_store_admin_headers() -> HeaderMap {
    let mut headers = HeaderMap::new();
    headers.insert(
        header::CACHE_CONTROL,
        HeaderValue::from_static("no-store, no-cache, must-revalidate"),
    );
    headers.insert(header::PRAGMA, HeaderValue::from_static("no-cache"));
    headers.insert(
        header::HeaderName::from_static("cross-origin-resource-policy"),
        HeaderValue::from_static("same-origin"),
    );
    headers
}

/// Synchronize expired sessions across `PairingRegistry`, `pairing_session_store`,
/// and legacy test observer maps so obsolete PINs are never retained in RAM.
pub async fn cleanup_expired_pairing_state(state: &AppState) {
    let now = chrono::Utc::now();
    let (expired_ids, current_display_still_pending) = {
        let mut store = state.pairing_session_store.write().await;
        let _ = state.pairing_registry.cleanup_expired();
        let expired = store.cleanup_expired(now);
        let current_pin = state.pairing_display.read().await.clone();
        let still_valid = current_pin
            .as_deref()
            .map(|p| store.contains_pending_pin(p))
            .unwrap_or(false);
        (expired, still_valid)
    };
    if !expired_ids.is_empty() {
        let mut legacy = state.pairing_sessions_display.write().await;
        for id in expired_ids {
            legacy.remove(&id.to_string());
        }
    }
    if !current_display_still_pending {
        *state.pairing_display.write().await = None;
    }
}

async fn clear_legacy_observers_for_session(
    state: &AppState,
    session_id: Uuid,
    wiped_pin: Option<&str>,
) {
    state
        .pairing_sessions_display
        .write()
        .await
        .remove(&session_id.to_string());
    if let Some(old_pin) = wiped_pin.filter(|p| !p.is_empty()) {
        let mut disp = state.pairing_display.write().await;
        if disp.as_deref() == Some(old_pin) {
            *disp = None;
        }
    }
}

fn v1_error_code(
    status: StatusCode,
    code: michi_link::MichiLinkErrorCode,
    message: &str,
) -> (StatusCode, Json<serde_json::Value>) {
    (
        status,
        Json(serde_json::json!({
            "error": { "code": code.as_str(), "message": message, "details": {} }
        })),
    )
}

fn v1_error_code_resp(
    status: StatusCode,
    code: michi_link::MichiLinkErrorCode,
    message: &str,
) -> axum::response::Response {
    if status == StatusCode::TOO_MANY_REQUESTS {
        let mut headers = HeaderMap::new();
        headers.insert(header::RETRY_AFTER, HeaderValue::from_static("60"));
        return (
            status,
            headers,
            Json(serde_json::json!({
                "error": { "code": code.as_str(), "message": message, "details": {} }
            })),
        )
            .into_response();
    }
    v1_error_code(status, code, message).into_response()
}

fn emit_pairing_session_event(state: &AppState, action: &str, session_id: Uuid) {
    // Strictly metadata-only broadcast: NEVER include PINs, secrets, or tokens.
    let _ = state.tx.send(
        serde_json::json!({
            "type": "pairing_sessions_updated",
            "event": "pairing",
            "action": action,
            "session_id": session_id,
        })
        .to_string(),
    );
}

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

fn v1_internal_error(msg: &str) -> (StatusCode, Json<serde_json::Value>) {
    v1_error_code(
        StatusCode::INTERNAL_SERVER_ERROR,
        michi_link::MichiLinkErrorCode::InternalError,
        msg,
    )
}

/// Map canonical `IdentityError` to the v1 error envelope.
fn pairing_error(e: &IdentityError) -> (StatusCode, Json<serde_json::Value>) {
    match e {
        IdentityError::RateLimited => v1_error_code(
            StatusCode::TOO_MANY_REQUESTS,
            michi_link::MichiLinkErrorCode::RateLimited,
            "Too many pairing requests. Please wait.",
        ),
        IdentityError::PairingNotFound => v1_error_code(
            StatusCode::NOT_FOUND,
            michi_link::MichiLinkErrorCode::PairingNotFound,
            "pairing session not found or expired",
        ),
        IdentityError::PairingExpired => v1_error_code(
            StatusCode::GONE,
            michi_link::MichiLinkErrorCode::PairingExpired,
            "pairing session expired",
        ),
        IdentityError::PairingAlreadyConsumed => v1_error_code(
            StatusCode::CONFLICT,
            michi_link::MichiLinkErrorCode::PairingAlreadyConsumed,
            "pairing already confirmed",
        ),
        IdentityError::PairingPinMismatch => v1_error_code(
            StatusCode::UNAUTHORIZED,
            michi_link::MichiLinkErrorCode::PairingPinMismatch,
            "invalid pairing PIN",
        ),
        IdentityError::PairingAttemptsExceeded => v1_error_code(
            StatusCode::TOO_MANY_REQUESTS,
            michi_link::MichiLinkErrorCode::PairingAttemptsExceeded,
            "maximum pairing PIN attempts exceeded",
        ),
        IdentityError::PairingKeyMismatch => v1_error_code(
            StatusCode::FORBIDDEN,
            michi_link::MichiLinkErrorCode::PairingKeyMismatch,
            "cryptographic identity key mismatch",
        ),
        _ => v1_error_code(
            StatusCode::BAD_REQUEST,
            michi_link::MichiLinkErrorCode::InvalidRequest,
            &e.to_string(),
        ),
    }
}

pub async fn link_pair_start(
    connect_info: Option<axum::extract::ConnectInfo<std::net::SocketAddr>>,
    headers: axum::http::HeaderMap,
    State(state): State<AppState>,
    Json(body): Json<PairStartRequest>,
) -> Result<Json<PairStartResponse>, axum::response::Response> {
    // Rate limit por IP: 10 intentos/minuto en pair/start (gate local).
    let client_ip = crate::extract_client_ip(connect_info, &headers, &state.config);

    {
        let now = std::time::Instant::now();
        let mut entry = state
            .security_state
            .pairing_attempts
            .entry(client_ip.clone())
            .or_insert((0u32, now));
        let (count, last_reset) = entry.value();
        let elapsed = now.duration_since(*last_reset);

        if elapsed.as_secs() > 60 {
            *entry = (1, now);
        } else if *count >= 10 {
            emit_pairing_boundary_rejection(
                "pin_start",
                "/api/v1/pair/start",
                StatusCode::TOO_MANY_REQUESTS.as_u16(),
                "RATE_LIMITED",
                Some(&body.michi_id),
            );
            return Err(v1_error_code_resp(
                StatusCode::TOO_MANY_REQUESTS,
                michi_link::MichiLinkErrorCode::RateLimited,
                "Too many pairing attempts. Please wait 60 seconds.",
            ));
        } else {
            *entry = (count + 1, *last_reset);
        }
    }

    if let Some(device_id) = headers
        .get("X-Michi-Device-Id")
        .and_then(|v| v.to_str().ok())
    {
        tracing::debug!(
            device_ref = %pseudonymize_boundary_id(device_id),
            "pair/start request received"
        );
    }

    let bounded_name: String = body.device_name.trim().chars().take(128).collect();
    let bounded_type: String = body.device_type.trim().chars().take(64).collect();
    let roles: Vec<String> = body
        .roles
        .iter()
        .map(|r| {
            serde_json::to_value(r)
                .ok()
                .and_then(|v| v.as_str().map(ToString::to_string))
                .unwrap_or_else(|| format!("{r:?}"))
        })
        .collect();

    // Linearization point for session start (pure in-memory, zero async I/O under lock):
    // 1. Clean expired sessions across PairingRegistry and coordinator store.
    // 2. Enforce challenge_nonce anti-replay & active session cap fail-closed (never evict active sessions).
    // 3. Validate Ed25519 challenge + michi_id/public_key coherence in PairingRegistry::start_server.
    // 4. Atomically insert session into active allowlist + seen_challenge_nonces.
    let (response, pin, active_ids_snapshot) = {
        let mut store = state.pairing_session_store.write().await;
        let _ = state.pairing_registry.cleanup_expired();
        let now = chrono::Utc::now();

        match store.check_start_admission(&body.challenge_nonce, now) {
            Ok(()) => {}
            Err(StartAdmissionError::NonceReplayed) => {
                emit_pairing_boundary_rejection(
                    "pin_start",
                    "/api/v1/pair/start",
                    StatusCode::BAD_REQUEST.as_u16(),
                    "NONCE_REPLAYED",
                    Some(&body.michi_id),
                );
                return Err(v1_error_code_resp(
                    StatusCode::BAD_REQUEST,
                    michi_link::MichiLinkErrorCode::InvalidRequest,
                    "challenge_nonce has already been used (replay rejected)",
                ));
            }
            Err(StartAdmissionError::NonceStoreSaturated) => {
                emit_pairing_boundary_rejection(
                    "pin_start",
                    "/api/v1/pair/start",
                    StatusCode::TOO_MANY_REQUESTS.as_u16(),
                    "NONCE_STORE_SATURATED",
                    Some(&body.michi_id),
                );
                return Err(v1_error_code_resp(
                    StatusCode::TOO_MANY_REQUESTS,
                    michi_link::MichiLinkErrorCode::RateLimited,
                    "Too many pairing challenges in window. Please wait.",
                ));
            }
            Err(StartAdmissionError::ActiveCapacityFull) => {
                emit_pairing_boundary_rejection(
                    "pin_start",
                    "/api/v1/pair/start",
                    StatusCode::TOO_MANY_REQUESTS.as_u16(),
                    "ACTIVE_CAPACITY_FULL",
                    Some(&body.michi_id),
                );
                return Err(v1_error_code_resp(
                    StatusCode::TOO_MANY_REQUESTS,
                    michi_link::MichiLinkErrorCode::RateLimited,
                    "Maximum active pairing sessions reached. Wait for existing sessions to resolve or expire.",
                ));
            }
        }

        let (response, pin) = state
            .pairing_registry
            .start_server(&state.identity, &body, &client_ip)
            .map_err(|e| {
                let (st, j) = pairing_error(&e);
                emit_pairing_boundary_rejection(
                    "pin_start",
                    "/api/v1/pair/start",
                    st.as_u16(),
                    "START_REJECTED",
                    Some(&body.michi_id),
                );
                if st == StatusCode::TOO_MANY_REQUESTS {
                    let mut h = HeaderMap::new();
                    h.insert(header::RETRY_AFTER, HeaderValue::from_static("60"));
                    (st, h, j).into_response()
                } else {
                    (st, j).into_response()
                }
            })?;

        let expires_at = chrono::DateTime::parse_from_rfc3339(&response.expires_at)
            .map(|dt| dt.with_timezone(&chrono::Utc))
            .unwrap_or_else(|_| now + chrono::Duration::minutes(5));

        store.admit_pending_with_nonce(
            PendingPairingSessionRecord {
                session_id: response.session_id,
                device_name: if bounded_name.is_empty() {
                    "Unnamed Device".to_string()
                } else {
                    bounded_name
                },
                device_type: if bounded_type.is_empty() {
                    "unknown".to_string()
                } else {
                    bounded_type
                },
                roles,
                client_michi_id: body.michi_id.clone(),
                source_ip: client_ip,
                pin: pin.clone(),
                created_at: now,
                expires_at,
                attempts_remaining: response.attempts_remaining,
                status: PairingSessionDisplayStatus::Pending,
                resolved_at: None,
            },
            body.public_key.clone(),
            body.challenge_nonce.clone(),
            now,
        );

        let active_ids: std::collections::HashSet<String> =
            store.active.keys().map(|id| id.to_string()).collect();
        (response, pin, active_ids)
    };

    // Update legacy testability observers outside the coordinator lock.
    *state.pairing_display.write().await = Some(pin.clone());
    {
        let mut legacy = state.pairing_sessions_display.write().await;
        legacy.retain(|k, _| active_ids_snapshot.contains(k));
        legacy.insert(response.session_id.to_string(), pin);
    }
    emit_pairing_session_event(&state, "started", response.session_id);
    tracing::info!(
        target: "michi_pairing_boundary",
        phase = "pin_start",
        route = "/api/v1/pair/start",
        status = 200u16,
        session_ref = %pseudonymize_boundary_id(&response.session_id.to_string()),
        client_ref = %pseudonymize_boundary_id(&body.michi_id),
        "pairing boundary transition"
    );
    tracing::debug!(
        session_ref = %pseudonymize_boundary_id(&response.session_id.to_string()),
        "pairing session opened (PIN held for authorized HTTPS admin display only)"
    );
    Ok(Json(response))
}

pub async fn link_pair_confirm(
    connect_info: Option<axum::extract::ConnectInfo<std::net::SocketAddr>>,
    headers: axum::http::HeaderMap,
    State(state): State<AppState>,
    Json(body): Json<PairConfirmRequest>,
) -> Result<Json<PairConfirmResponse>, axum::response::Response> {
    // Rate limit por IP: 5 intentos/minuto (gate local).
    let client_ip = crate::extract_client_ip(connect_info, &headers, &state.config);

    {
        let now = std::time::Instant::now();
        let mut entry = state
            .security_state
            .pairing_attempts
            .entry(client_ip.clone())
            .or_insert((0u32, now));
        let (count, last_reset) = entry.value();
        let elapsed = now.duration_since(*last_reset);

        if elapsed.as_secs() > 60 {
            *entry = (1, now);
        } else if *count >= 5 {
            let sid = body.session_id.to_string();
            emit_pairing_boundary_rejection(
                "pin_confirm",
                "/api/v1/pair/confirm",
                StatusCode::TOO_MANY_REQUESTS.as_u16(),
                "RATE_LIMITED",
                Some(&sid),
            );
            return Err(v1_error_code_resp(
                StatusCode::TOO_MANY_REQUESTS,
                michi_link::MichiLinkErrorCode::RateLimited,
                "Too many pairing attempts. Please wait 60 seconds.",
            ));
        } else {
            *entry = (count + 1, *last_reset);
        }
    }
    if let Some(device_id) = headers
        .get("X-Michi-Device-Id")
        .and_then(|v| v.to_str().ok())
    {
        tracing::debug!(
            device_ref = %pseudonymize_boundary_id(device_id),
            "pair/confirm request received"
        );
    }

    // Linearization point for confirm vs cancel (S731-02):
    // Acquire the coordinator write lock ONCE for the pure in-memory allowlist check,
    // `PairingRegistry::confirm`, and atomic transition Active -> Confirming.
    // The lock is STRICTLY dropped BEFORE any SQLite or token_store `.await`.
    let (session, wiped_pin) = {
        let mut store = state.pairing_session_store.write().await;
        let _ = state.pairing_registry.cleanup_expired();
        let now = chrono::Utc::now();
        let _ = store.cleanup_expired(now);

        if !store.is_active(&body.session_id) {
            let sid = body.session_id.to_string();
            let (st, code, msg, reason) = match store.resolved_status(&body.session_id) {
                Some(PairingSessionDisplayStatus::Confirming)
                | Some(PairingSessionDisplayStatus::Confirmed) => (
                    StatusCode::CONFLICT,
                    michi_link::MichiLinkErrorCode::PairingAlreadyConsumed,
                    "pairing already confirmed",
                    "ALREADY_CONSUMED",
                ),
                Some(PairingSessionDisplayStatus::Expired) => (
                    StatusCode::GONE,
                    michi_link::MichiLinkErrorCode::PairingExpired,
                    "pairing session expired",
                    "SESSION_EXPIRED",
                ),
                Some(PairingSessionDisplayStatus::Exhausted) => (
                    StatusCode::TOO_MANY_REQUESTS,
                    michi_link::MichiLinkErrorCode::PairingAttemptsExceeded,
                    "maximum pairing PIN attempts exceeded",
                    "ATTEMPTS_EXCEEDED",
                ),
                Some(PairingSessionDisplayStatus::Cancelled) => (
                    StatusCode::NOT_FOUND,
                    michi_link::MichiLinkErrorCode::PairingNotFound,
                    "pairing session was cancelled by administrator",
                    "SESSION_CANCELLED",
                ),
                Some(PairingSessionDisplayStatus::Failed) | Some(_) | None => (
                    StatusCode::NOT_FOUND,
                    michi_link::MichiLinkErrorCode::PairingNotFound,
                    "pairing session not found or expired",
                    "SESSION_NOT_FOUND",
                ),
            };
            emit_pairing_boundary_rejection(
                "pin_confirm",
                "/api/v1/pair/confirm",
                st.as_u16(),
                reason,
                Some(&sid),
            );
            return Err(v1_error_code_resp(st, code, msg));
        }

        match state.pairing_registry.confirm(&body, &client_ip) {
            Ok(session) => {
                let old_pin = store.mark_confirming(&body.session_id);
                (session, old_pin)
            }
            Err(e) => {
                let reason = match &e {
                    IdentityError::PairingPinMismatch => "PIN_MISMATCH",
                    IdentityError::PairingAttemptsExceeded => "ATTEMPTS_EXCEEDED",
                    IdentityError::PairingExpired => "SESSION_EXPIRED",
                    _ => "CONFIRM_REJECTED",
                };
                let maybe_wiped_pin = match &e {
                    IdentityError::PairingPinMismatch => {
                        store.record_failed_attempt(&body.session_id, false);
                        None
                    }
                    IdentityError::PairingAttemptsExceeded => {
                        store.record_failed_attempt(&body.session_id, true)
                    }
                    IdentityError::PairingExpired => store.mark_expired(&body.session_id),
                    _ => None,
                };
                drop(store);
                if let Some(old_pin) = maybe_wiped_pin {
                    clear_legacy_observers_for_session(&state, body.session_id, Some(&old_pin))
                        .await;
                    emit_pairing_session_event(&state, "resolved", body.session_id);
                }
                let (st, j) = pairing_error(&e);
                let sid = body.session_id.to_string();
                emit_pairing_boundary_rejection(
                    "pin_confirm",
                    "/api/v1/pair/confirm",
                    st.as_u16(),
                    reason,
                    Some(&sid),
                );
                return Err(if st == StatusCode::TOO_MANY_REQUESTS {
                    let mut h = HeaderMap::new();
                    h.insert(header::RETRY_AFTER, HeaderValue::from_static("60"));
                    (st, h, j).into_response()
                } else {
                    (st, j).into_response()
                });
            }
        }
    };

    // Wipe legacy PIN observers immediately now that the session is consumed.
    clear_legacy_observers_for_session(&state, body.session_id, wiped_pin.as_deref()).await;

    let device_token = generate_device_token();
    let refresh_token = generate_device_token();
    let device_id = Uuid::new_v4();
    let token_hash = hash_token(&device_token);

    // El contrato canónico no transporta device_name en confirm; se identifica
    // al cliente por su michi_id (derivado de su public_key).
    let client_identity = session
        .client_michi_id
        .clone()
        .unwrap_or_else(|| body.michi_id.clone());
    let device_entry = DeviceEntry::new(
        device_id,
        client_identity.clone(),
        "paired".into(),
        None,
        token_hash,
    );

    let core_device = michi_core::LinkDevice {
        device_id,
        alias: client_identity,
        device_type: "paired".into(),
        device_model: None,
        token_hash: hash_token(&device_token),
        permissions_json: serde_json::to_string(&device_entry.permissions).unwrap_or_default(),
        created_at: chrono::Utc::now(),
        last_seen: Some(chrono::Utc::now().to_rfc3339()),
        revoked: false,
    };

    // Persist to durable SQLite FIRST; if persistence fails, emit ZERO tokens into `token_store`
    // and mark session `Failed` so no orphan tokens or partially authorized devices exist (S731-02).
    if let Err(e) = michi_db::create_link_device(&state.db, &core_device).await {
        tracing::error!(
            session_id = %body.session_id,
            error = %e,
            "Failed to persist confirmed pairing device to SQLite; emitting zero tokens"
        );
        state
            .pairing_session_store
            .write()
            .await
            .finalize_confirm(&body.session_id, false);
        emit_pairing_session_event(&state, "failed", body.session_id);
        return Err(v1_internal_error(&e.to_string()).into_response());
    }

    state
        .token_store
        .store(&device_token, TokenType::Device, device_id)
        .await;
    state
        .token_store
        .store(&refresh_token, TokenType::Refresh, device_id)
        .await;

    state
        .pairing_session_store
        .write()
        .await
        .finalize_confirm(&body.session_id, true);
    emit_pairing_session_event(&state, "confirmed", body.session_id);
    tracing::info!(
        target: "michi_pairing_boundary",
        phase = "pin_confirm",
        route = "/api/v1/pair/confirm",
        status = 200u16,
        session_ref = %pseudonymize_boundary_id(&body.session_id.to_string()),
        client_ref = %pseudonymize_boundary_id(session.client_michi_id.as_deref().unwrap_or("unknown")),
        "pairing boundary transition"
    );

    Ok(Json(PairConfirmResponse {
        token: device_token,
        refresh_token: Some(refresh_token),
        expires_in: 604800,
        device_id: device_id.to_string(),
        server_id: state.server_id().to_string(),
    }))
}

/// GET /api/v1/pair/sessions (R1.7.3 — Admin HTTPS-only PIN management)
///
/// Displays pending `SERVER_CODE` pairing sessions and their 6-digit PINs strictly
/// over an authenticated administrator HTTPS channel (never cleartext HTTP, never public,
/// never cached). Resolved/expired sessions have their PIN wiped (`null`).
pub async fn list_pairing_sessions_handler(
    State(state): State<AppState>,
    transport: crate::routes::v1::aircat::AirCatTransportInfo,
    headers: HeaderMap,
) -> Result<(HeaderMap, Json<serde_json::Value>), (StatusCode, Json<serde_json::Value>)> {
    crate::routes::v1::aircat::enforce_admin_https_transport(&state, &transport).await?;
    let _admin =
        crate::routes::v1::aircat::resolve_webui_or_bearer_caller(&state, &headers, true).await?;

    cleanup_expired_pairing_state(&state).await;
    let now = chrono::Utc::now();
    let (records, active_count) = {
        let mut store = state.pairing_session_store.write().await;
        let snapshot = store.list_snapshot(now);
        let active = store.active_pending_count();
        (snapshot, active)
    };

    let sessions: Vec<serde_json::Value> = records
        .into_iter()
        .map(|rec| {
            let expires_in_seconds = if rec.status == PairingSessionDisplayStatus::Pending {
                (rec.expires_at - now).num_seconds().max(0)
            } else {
                0
            };
            let pin_value = if rec.status == PairingSessionDisplayStatus::Pending
                && expires_in_seconds > 0
                && !rec.pin.is_empty()
            {
                serde_json::Value::String(rec.pin)
            } else {
                serde_json::Value::Null
            };
            serde_json::json!({
                "session_id": rec.session_id,
                "device_name": rec.device_name,
                "device_type": rec.device_type,
                "roles": rec.roles,
                "client_michi_id": rec.client_michi_id,
                "source_ip": rec.source_ip,
                "pin": pin_value,
                "status": rec.status,
                "attempts_remaining": rec.attempts_remaining,
                "created_at": rec.created_at.to_rfc3339(),
                "expires_at": rec.expires_at.to_rfc3339(),
                "expires_in_seconds": expires_in_seconds,
                "resolved_at": rec.resolved_at.map(|t| t.to_rfc3339()),
            })
        })
        .collect();

    Ok((
        no_store_admin_headers(),
        Json(serde_json::json!({
            "strategy": "SERVER_CODE",
            "tls_required_for_pin_display": true,
            "active_count": active_count,
            "max_tracked_sessions": MAX_PAIRING_DISPLAY_ENTRIES,
            "sessions": sessions,
        })),
    ))
}

/// POST /api/v1/pair/sessions/:session_id/cancel (R1.7.3.1 — Atomic irreversible Admin HTTPS-only)
///
/// Atomically cancels a pending `SERVER_CODE` pairing session under the coordinator lock:
/// removes it from the active allowlist, wipes its PIN from RAM, AND immediately purges
/// the underlying session from `PairingRegistry`. If a concurrent confirm already won the
/// linearization point (`Confirming` or `Confirmed`), returns `409 PAIRING_ALREADY_CONSUMED`
/// rather than falsely claiming cancellation (S731-01 / S731-02).
pub async fn cancel_pairing_session_handler(
    State(state): State<AppState>,
    transport: crate::routes::v1::aircat::AirCatTransportInfo,
    headers: HeaderMap,
    Path(session_id): Path<Uuid>,
) -> Result<(HeaderMap, Json<serde_json::Value>), (StatusCode, Json<serde_json::Value>)> {
    crate::routes::v1::aircat::enforce_admin_https_transport(&state, &transport).await?;
    let _admin =
        crate::routes::v1::aircat::resolve_webui_or_bearer_caller(&state, &headers, true).await?;

    let cancel_result = {
        let mut store = state.pairing_session_store.write().await;
        let _ = state.pairing_registry.cleanup_expired();
        let res = store.cancel_session(&session_id);
        if let Ok((ref _wiped_pin, ref client_michi_id, ref pubkey, ref source_ip)) = res {
            purge_session_from_registry(
                &state.pairing_registry,
                session_id,
                client_michi_id,
                pubkey.as_deref(),
                source_ip,
            );
        }
        res
    };

    match cancel_result {
        Ok((wiped_pin, _, _, _)) => {
            clear_legacy_observers_for_session(&state, session_id, Some(&wiped_pin)).await;
            emit_pairing_session_event(&state, "cancelled", session_id);
            tracing::info!(
                target: "michi_pairing_boundary",
                phase = "pin_cancel",
                route = "/api/v1/pair/sessions/:id/cancel",
                status = 200u16,
                session_ref = %pseudonymize_boundary_id(&session_id.to_string()),
                "pairing boundary transition"
            );
            Ok((
                no_store_admin_headers(),
                Json(serde_json::json!({
                    "session_id": session_id,
                    "status": "cancelled",
                })),
            ))
        }
        Err(PairingSessionDisplayStatus::Confirming)
        | Err(PairingSessionDisplayStatus::Confirmed) => Err(v1_error_code(
            StatusCode::CONFLICT,
            michi_link::MichiLinkErrorCode::PairingAlreadyConsumed,
            "pairing session was already confirmed",
        )),
        Err(_) => Err(v1_error_code(
            StatusCode::NOT_FOUND,
            michi_link::MichiLinkErrorCode::PairingNotFound,
            "pending pairing session not found or already resolved",
        )),
    }
}

pub async fn link_token_refresh(
    State(state): State<AppState>,
    Json(body): Json<TokenRefreshRequest>,
) -> Result<Json<TokenRefreshResponse>, (StatusCode, Json<serde_json::Value>)> {
    let device_id = match state
        .token_store
        .validate(&body.refresh_token, TokenType::Refresh)
        .await
    {
        Ok(id) => id,
        Err(_) => {
            return Err(v1_error(
                StatusCode::UNAUTHORIZED,
                "INVALID_TOKEN",
                "invalid or expired refresh token",
            ));
        }
    };

    let req_device_id = body.device_id.or_else(|| {
        body.client_device_id
            .as_ref()
            .and_then(|s| Uuid::parse_str(s).ok())
    });

    if let Some(req_id) = req_device_id {
        if req_id != device_id {
            return Err(v1_error(
                StatusCode::FORBIDDEN,
                "DEVICE_MISMATCH",
                "device id does not match token",
            ));
        }
    }

    let new_device_token = generate_device_token();
    let new_refresh_token = generate_device_token();

    // Revocar token anterior antes de emitir nuevo (rotación)
    state.token_store.revoke(&body.refresh_token).await;

    state
        .token_store
        .store(&new_device_token, TokenType::Device, device_id)
        .await;
    state
        .token_store
        .store(&new_refresh_token, TokenType::Refresh, device_id)
        .await;

    Ok(Json(TokenRefreshResponse {
        device_token: new_device_token,
        refresh_token: new_refresh_token,
    }))
}

pub async fn link_devices_revoke(
    State(state): State<AppState>,
    Json(body): Json<serde_json::Value>,
) -> Result<Json<serde_json::Value>, (StatusCode, Json<serde_json::Value>)> {
    let device_id = body
        .get("device_id")
        .and_then(|v| v.as_str())
        .and_then(|s| Uuid::parse_str(s).ok())
        .ok_or_else(|| {
            v1_error(
                StatusCode::BAD_REQUEST,
                "INVALID_REQUEST",
                "device_id is required",
            )
        })?;

    let existing_dev = michi_db::get_link_device(&state.db, &device_id)
        .await
        .ok()
        .flatten();

    let revoked = michi_db::revoke_link_device(&state.db, &device_id)
        .await
        .map_err(|e| v1_internal_error(&e.to_string()))?;

    if !revoked {
        return Err(v1_error(
            StatusCode::NOT_FOUND,
            "NOT_FOUND",
            "device not found",
        ));
    }

    state.token_store.revoke_all_by_device(device_id).await;
    state.aircat_security.revoke_member(&device_id.to_string());
    if let Some(dev) = existing_dev {
        if !dev.alias.is_empty() {
            state.aircat_security.revoke_member(&dev.alias);
        }
    }

    Ok(Json(serde_json::json!({ "status": "revoked" })))
}

pub async fn list_devices_handler(
    State(state): State<AppState>,
) -> Result<Json<serde_json::Value>, (StatusCode, Json<serde_json::Value>)> {
    let devices = michi_db::list_link_devices(&state.db).await.map_err(|e| {
        v1_error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "DB_ERROR",
            &e.to_string(),
        )
    })?;

    let now = chrono::Utc::now();
    let items: Vec<serde_json::Value> = devices
        .into_iter()
        .map(|d| {
            let online = !d.revoked
                && d.last_seen
                    .as_ref()
                    .and_then(|s| chrono::DateTime::parse_from_rfc3339(s).ok())
                    .map(|t| (now - t.with_timezone(&chrono::Utc)).num_seconds() < 180)
                    .unwrap_or(false);
            serde_json::json!({
                "device_id": d.device_id,
                "alias": d.alias,
                "device_type": d.device_type,
                "device_model": d.device_model,
                "last_seen": d.last_seen,
                "online": online,
                "revoked": d.revoked,
            })
        })
        .collect();

    Ok(Json(serde_json::json!({ "devices": items })))
}

// ── QR Pairing (Legacy SERVER_CODE v1 — strictly distinct from Home Enrollment QR) ──

#[derive(Serialize, Debug, Deserialize, Default)]
pub struct QrGenerateBody {
    pub server_url: Option<String>,
}

pub struct QrGenerateResponse {
    pub qr_code: Uuid,
    pub expires_at: String,
    pub svg_url: String,
    pub server_url: String,
}

#[derive(Debug, Clone, Default)]
pub struct QrUrlPolicy {
    /// Operator-configured canonical public URL (`MICHI_PUBLIC_URL` / `MICHI_PUBLIC_HTTPS_URL`).
    pub configured_public_url: Option<String>,
    /// Explicitly authorized hosts (lowercased hostnames or IP literals from operator config,
    /// `MICHI_ALLOWED_QR_HOSTS`, `MICHI_ADVERTISE_HOST`, `MICHI_TAILSCALE_HOST`, or TLS SAN).
    /// NOTE (R16-07): CORS origin is NEVER treated as proof of server origin ownership.
    pub allowed_hosts: Vec<String>,
    /// Actual IP addresses owned by this server's network interfaces (plus loopback).
    pub local_interface_ips: Vec<std::net::IpAddr>,
    /// Actual `.local` mDNS hostnames advertised by this server instance.
    pub local_mdns_hosts: Vec<String>,
    /// Server HTTP listener port for local fallback.
    pub server_port: u16,
    /// Optional active HTTPS/TLS listener port (R16-07 full origin validation).
    pub tls_port: Option<u16>,
    /// Exact `(scheme, normalized_host, effective_port)` origins explicitly authorized (e.g. TLS pinnedBaseUrl).
    pub allowed_exact_origins: Vec<(String, String, u16)>,
    /// Whether trusted reverse-proxy standard ports (https:443 / http:80) are permitted.
    pub trust_proxy: bool,
}

impl QrUrlPolicy {
    pub async fn from_env_and_state(state: &AppState) -> Self {
        let configured_public_url = std::env::var("MICHI_PUBLIC_URL")
            .ok()
            .filter(|v| !v.trim().is_empty())
            .or_else(|| {
                std::env::var("MICHI_PUBLIC_HTTPS_URL")
                    .ok()
                    .filter(|v| !v.trim().is_empty())
            });

        let mut allowed_hosts = Vec::new();
        let mut push_allowed = |raw: &str| {
            let normalized = normalize_host_for_allowlist(raw);
            if !normalized.is_empty() && !allowed_hosts.contains(&normalized) {
                allowed_hosts.push(normalized);
            }
        };

        if let Ok(raw_hosts) = std::env::var("MICHI_ALLOWED_QR_HOSTS") {
            for h in raw_hosts.split(',') {
                push_allowed(h);
            }
        }
        if let Ok(adv_host) = std::env::var("MICHI_ADVERTISE_HOST") {
            push_allowed(&adv_host);
        }
        if let Ok(ts_host) = std::env::var("MICHI_TAILSCALE_HOST") {
            push_allowed(&ts_host);
        }
        if let Some(ref pub_url) = configured_public_url {
            if let Ok(parsed) = reqwest::Url::parse(pub_url.trim()) {
                if let Some(h) = parsed.host_str() {
                    push_allowed(h);
                }
            }
        }
        // R16-07: Do NOT use CORS (`state.config.cors_origin`) as proof of server origin ownership.
        let mut allowed_tls_origins = Vec::new();
        if let Some(ref tls) = *state.aircat_tls.read().await {
            if let Ok(parsed) = reqwest::Url::parse(tls.pinned_base_url.trim()) {
                if let Some(h) = parsed.host_str() {
                    push_allowed(h);
                    if let Some(port) = parsed.port_or_known_default() {
                        allowed_tls_origins.push((
                            parsed.scheme().to_ascii_lowercase(),
                            normalize_host_for_allowlist(h),
                            port,
                        ));
                    }
                }
            }
        }
        let tls_port = state.aircat_tls.read().await.as_ref().map(|t| t.tls_port);

        let local_interface_ips = michi_connect::MichiConnect::local_server_ips();
        let local_mdns_hosts = michi_connect::MichiConnect::local_mdns_hostnames_for_host(None);

        Self {
            configured_public_url,
            allowed_hosts,
            local_interface_ips,
            local_mdns_hosts,
            server_port: state.config.port(),
            tls_port,
            allowed_exact_origins: allowed_tls_origins,
            trust_proxy: state.config.trust_proxy,
        }
    }
}

fn normalize_host_for_allowlist(raw: &str) -> String {
    raw.trim()
        .trim_start_matches('[')
        .trim_end_matches(']')
        .trim_end_matches('.')
        .to_ascii_lowercase()
}

fn has_forbidden_url_chars(s: &str) -> bool {
    s.bytes()
        .any(|b| b < 0x20 || b == 0x7f || b == b' ' || b == b'\t')
}

fn is_valid_dns_hostname(host: &str) -> bool {
    if host.is_empty() || host.len() > 253 {
        return false;
    }
    let trimmed = host.trim_end_matches('.');
    if trimmed.is_empty() {
        return false;
    }
    for label in trimmed.split('.') {
        if label.is_empty() || label.len() > 63 {
            return false;
        }
        if label.starts_with('-') || label.ends_with('-') {
            return false;
        }
        if !label
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-')
        {
            return false;
        }
    }
    true
}

/// Checks whether a parsed URL host string is authorized as a Michi QR destination
/// bound strictly to THIS server (R1.4 §3.4):
/// - Loopback (`localhost`, `127.0.0.1`, `::1`), OR
/// - An IP address actually owned by one of this server's local network interfaces
///   (`policy.local_interface_ips`), OR
/// - An mDNS `.local` hostname actually advertised by this server instance
///   (`policy.local_mdns_hosts`), OR
/// - Explicitly authorized in `policy.allowed_hosts` (`MICHI_PUBLIC_URL`,
///   `MICHI_PUBLIC_HTTPS_URL`, `MICHI_ALLOWED_QR_HOSTS`, `MICHI_ADVERTISE_HOST`,
///   `MICHI_TAILSCALE_HOST`, `MICHI_CORS_ORIGIN`, or active TLS pinned host).
///
/// Arbitrary third-party hosts — including OTHER RFC 1918 LAN IPs, other `*.local`
/// hosts, other `*.ts.net` peers, and public internet hosts — are REJECTED fail-closed.
pub fn is_authorized_qr_host(raw_host: &str, policy: &QrUrlPolicy) -> bool {
    let trimmed = raw_host
        .trim()
        .trim_start_matches('[')
        .trim_end_matches(']');
    if let Ok(ip) = trimmed.parse::<std::net::IpAddr>() {
        if ip.is_unspecified() || ip.is_multicast() {
            return false;
        }
        if let std::net::IpAddr::V4(v4) = ip {
            if v4.is_broadcast() {
                return false;
            }
        }
        if ip.is_loopback() || policy.local_interface_ips.contains(&ip) {
            return true;
        }
        let norm = ip.to_string().to_ascii_lowercase();
        return policy.allowed_hosts.iter().any(|h| h == &norm);
    }

    if !is_valid_dns_hostname(trimmed) {
        return false;
    }
    let norm = normalize_host_for_allowlist(trimmed);
    if norm == "localhost" {
        return true;
    }
    if policy.allowed_hosts.iter().any(|h| h == &norm) {
        return true;
    }
    if policy.local_mdns_hosts.iter().any(|h| h == &norm) {
        return true;
    }
    false
}

/// Strictly validates a full QR server URL (scheme, no userinfo, no control chars,
/// origin-only without path/query/fragment, and authorized destination host).
pub fn validate_and_canonicalize_qr_url(
    raw: &str,
    policy: &QrUrlPolicy,
) -> Result<String, &'static str> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || has_forbidden_url_chars(trimmed) {
        return Err("server_url contains forbidden characters or is empty");
    }
    let parsed = reqwest::Url::parse(trimmed).map_err(|_| "invalid server_url syntax")?;
    let scheme = parsed.scheme();
    if scheme != "http" && scheme != "https" {
        return Err("server_url scheme must be http or https");
    }
    if !parsed.username().is_empty() || parsed.password().is_some() {
        return Err("server_url must not contain userinfo");
    }
    if parsed.query().is_some() || parsed.fragment().is_some() {
        return Err("server_url must be an origin without query or fragment");
    }
    if parsed.path() != "/" && !parsed.path().is_empty() {
        return Err("server_url must be an origin without a path");
    }
    let host_str = parsed.host_str().ok_or("server_url missing host")?;
    if !is_authorized_qr_host(host_str, policy) {
        return Err("server_url host is not authorized for QR pairing");
    }

    // R16-07: Validate full `(scheme, host, port)` origin — reject arbitrary scheme/port combinations
    // (for example `http://127.0.0.1:1337` or `https://192.168.1.50:9090`).
    let norm_host = normalize_host_for_allowlist(host_str);
    let effective_port = parsed
        .port_or_known_default()
        .ok_or("server_url missing valid port")?;

    let matches_configured_public = policy
        .configured_public_url
        .as_deref()
        .and_then(|u| reqwest::Url::parse(u.trim()).ok())
        .map(|u| {
            u.scheme() == scheme
                && u.host_str().map(normalize_host_for_allowlist).as_deref()
                    == Some(norm_host.as_str())
                && u.port_or_known_default() == Some(effective_port)
        })
        .unwrap_or(false);

    let matches_exact_origin = policy
        .allowed_exact_origins
        .iter()
        .any(|(s, h, p)| s == scheme && h == &norm_host && *p == effective_port);

    let is_explicitly_allowlisted_host = policy.allowed_hosts.iter().any(|h| h == &norm_host);
    let allowed_scheme_port = matches_configured_public
        || matches_exact_origin
        || (scheme == "http" && effective_port == policy.server_port)
        || (scheme == "https" && policy.tls_port == Some(effective_port))
        || (scheme == "https"
            && effective_port == 443
            && (is_explicitly_allowlisted_host || policy.trust_proxy))
        || (scheme == "http" && effective_port == 80 && policy.trust_proxy);

    if !allowed_scheme_port {
        return Err("server_url scheme/port combination is not authorized for this server");
    }

    match parsed.port() {
        Some(port) => Ok(format!("{scheme}://{host_str}:{port}")),
        None => Ok(format!("{scheme}://{host_str}")),
    }
}

fn extract_single_host_header<'a>(
    headers: &'a axum::http::HeaderMap,
    name: &'static str,
) -> Result<Option<&'a str>, &'static str> {
    let mut values = headers.get_all(name).iter();
    let Some(first) = values.next() else {
        return Ok(None);
    };
    if values.next().is_some() {
        return Err("multiple host forwarding headers are not permitted");
    }
    let raw = first
        .to_str()
        .map_err(|_| "host header contains non-UTF-8 bytes")?;
    let trimmed = raw.trim();
    if trimmed.is_empty()
        || has_forbidden_url_chars(trimmed)
        || trimmed.contains(',')
        || trimmed.contains('/')
        || trimmed.contains('@')
        || trimmed.contains('?')
        || trimmed.contains('#')
        || trimmed.contains('\\')
    {
        return Err("invalid host header value");
    }
    Ok(Some(trimmed))
}

/// Resolves the canonical `server_url` for legacy SERVER_CODE QR generation using strict
/// 3-tier precedence and fail-closed header/origin validation:
/// 1. Explicit authorized `server_url` (rejected if invalid, unauthorized, or contradicting a configured public URL).
/// 2. Operator-configured public URL (`MICHI_PUBLIC_URL` / `MICHI_PUBLIC_HTTPS_URL`).
/// 3. Verified trusted-proxy host/proto (rejecting contradictory proxy headers or spoofed hosts)
///    or direct listener host/scheme (ignoring any forwarded headers from untrusted peers).
pub fn resolve_canonical_qr_server_url(
    config: &michi_config::Config,
    policy: &QrUrlPolicy,
    peer_ip: Option<std::net::IpAddr>,
    direct_tls: bool,
    headers: &axum::http::HeaderMap,
    explicit_url: Option<&str>,
) -> Result<String, &'static str> {
    let from_trusted_proxy = config.trust_proxy
        && peer_ip
            .map(|ip| config.is_trusted_proxy(&ip))
            .unwrap_or(false);

    let proxy_proto = if from_trusted_proxy {
        let evidence = crate::home_tls_policy::classify_proxy_proto_headers(headers);
        if evidence == crate::home_tls_policy::ProxyProtoEvidence::ContradictoryOrMalformed {
            return Err("contradictory or malformed reverse proxy forwarding headers");
        }
        evidence
    } else {
        crate::home_tls_policy::ProxyProtoEvidence::Absent
    };

    if let Some(raw_explicit) = explicit_url.map(str::trim).filter(|u| !u.is_empty()) {
        let canonical = validate_and_canonicalize_qr_url(raw_explicit, policy)?;
        if let Some(ref configured_pub) = policy.configured_public_url {
            let configured_canonical = validate_and_canonicalize_qr_url(configured_pub, policy)?;
            let exp_parsed = reqwest::Url::parse(&canonical).map_err(|_| "invalid explicit url")?;
            let exp_host = exp_parsed
                .host_str()
                .map(normalize_host_for_allowlist)
                .unwrap_or_default();
            if canonical != configured_canonical
                && !policy.allowed_hosts.iter().any(|h| h == &exp_host)
            {
                return Err(
                    "explicit server_url does not match configured public URL or allowed QR hosts",
                );
            }
        }
        return Ok(canonical);
    }

    if let Some(ref configured_pub) = policy.configured_public_url {
        return validate_and_canonicalize_qr_url(configured_pub, policy);
    }

    let scheme =
        if direct_tls || proxy_proto == crate::home_tls_policy::ProxyProtoEvidence::CoherentHttps {
            "https"
        } else {
            "http"
        };

    if from_trusted_proxy {
        let candidate_host = match extract_single_host_header(headers, "x-forwarded-host")? {
            Some(xfh) => Some(xfh),
            None => extract_single_host_header(headers, "host")?,
        };
        if let Some(host_val) = candidate_host {
            return validate_and_canonicalize_qr_url(&format!("{scheme}://{host_val}"), policy);
        }
    } else if let Some(host_val) = extract_single_host_header(headers, "host")? {
        return validate_and_canonicalize_qr_url(&format!("{scheme}://{host_val}"), policy);
    }

    Ok(format!("{scheme}://localhost:{}", policy.server_port))
}

pub async fn qr_generate_handler(
    connect_info: Option<axum::extract::ConnectInfo<std::net::SocketAddr>>,
    direct_tls: Option<axum::Extension<crate::AirCatTlsVerifiedConnection>>,
    headers: axum::http::HeaderMap,
    State(state): State<AppState>,
    body: Option<Json<QrGenerateBody>>,
) -> Result<Json<serde_json::Value>, (StatusCode, Json<serde_json::Value>)> {
    let qr_code = Uuid::new_v4();
    let explicit_url = body
        .and_then(|b| b.0.server_url)
        .filter(|u| !u.trim().is_empty());

    let peer_ip = connect_info.map(|axum::extract::ConnectInfo(addr)| addr.ip());
    let policy = QrUrlPolicy::from_env_and_state(&state).await;
    let server_url = resolve_canonical_qr_server_url(
        &state.config,
        &policy,
        peer_ip,
        direct_tls.is_some(),
        &headers,
        explicit_url.as_deref(),
    )
    .map_err(|reason| {
        v1_error_code(
            StatusCode::BAD_REQUEST,
            michi_link::MichiLinkErrorCode::InvalidRequest,
            reason,
        )
    })?;

    let expires_at = chrono::Utc::now() + chrono::Duration::minutes(5);
    sqlx::query(
        "INSERT INTO pairing_qr_codes (id, qr_code, server_url, expires_at, created_at)
         VALUES (?, ?, ?, ?, ?)",
    )
    .bind(Uuid::new_v4().to_string())
    .bind(qr_code.to_string())
    .bind(&server_url)
    .bind(expires_at.to_rfc3339())
    .bind(chrono::Utc::now().to_rfc3339())
    .execute(&state.db)
    .await
    .map_err(|e| {
        v1_error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "DB_ERROR",
            &e.to_string(),
        )
    })?;

    Ok(Json(serde_json::json!({
        "qr_code": qr_code,
        "qr_protocol": "legacy_server_code_v1",
        "grants_home_or_aircat": false,
        "mobile_home_scanner_compatible": false,
        "expires_at": expires_at.to_rfc3339(),
        "server_url": server_url,
        "svg_url": format!("/api/v1/pair/qr/{}/svg", qr_code),
    })))
}

pub async fn qr_status_handler(
    State(state): State<AppState>,
    Path(qr_code): Path<Uuid>,
) -> Result<Json<serde_json::Value>, (StatusCode, Json<serde_json::Value>)> {
    let qr_str = qr_code.to_string();
    let row = sqlx::query_as::<_, (String, String, i64, Option<String>)>(
        "SELECT server_url, expires_at, claimed, claimed_at FROM pairing_qr_codes WHERE qr_code = ?"
    )
    .bind(&qr_str)
    .fetch_optional(&state.db)
    .await
    .map_err(|e| v1_error(StatusCode::INTERNAL_SERVER_ERROR, "DB_ERROR", &e.to_string()))?;

    let (server_url, expires_at_str, claimed, claimed_at) =
        row.ok_or_else(|| v1_error(StatusCode::NOT_FOUND, "NOT_FOUND", "QR code not found"))?;

    if claimed != 0 {
        return Ok(Json(serde_json::json!({
            "status": "claimed",
            "claimed": true,
            "claimed_at": claimed_at,
            "qr_code": qr_str,
        })));
    }

    let expires_at = chrono::DateTime::parse_from_rfc3339(&expires_at_str).map_err(|_| {
        v1_error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "PARSE_ERROR",
            "invalid expiry",
        )
    })?;

    if expires_at < chrono::Utc::now() {
        return Ok(Json(serde_json::json!({
            "status": "expired",
            "claimed": false,
            "qr_code": qr_str,
        })));
    }

    Ok(Json(serde_json::json!({
        "status": "waiting_for_scan",
        "claimed": false,
        "expires_at": expires_at_str,
        "server_url": server_url,
        "qr_code": qr_str,
    })))
}

pub async fn qr_svg_handler(
    State(state): State<AppState>,
    Path(qr_code): Path<Uuid>,
) -> Result<axum::response::Response, (StatusCode, Json<serde_json::Value>)> {
    let qr_str = qr_code.to_string();

    let row = sqlx::query_as::<_, (String, String, i64, Option<String>)>(
        "SELECT server_url, expires_at, claimed, claimed_at FROM pairing_qr_codes WHERE qr_code = ?"
    )
        .bind(&qr_str)
        .fetch_optional(&state.db)
        .await
        .map_err(|e| v1_error(StatusCode::INTERNAL_SERVER_ERROR, "DB_ERROR", &e.to_string()))?;

    let (server_url, expires_at_str, claimed, _claimed_at) =
        row.ok_or_else(|| v1_error(StatusCode::NOT_FOUND, "NOT_FOUND", "QR code not found"))?;

    if claimed != 0 {
        return Err(v1_error(
            StatusCode::GONE,
            "ALREADY_USED",
            "QR code has already been used",
        ));
    }

    let expires_at = chrono::DateTime::parse_from_rfc3339(&expires_at_str).map_err(|_| {
        v1_error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "PARSE_ERROR",
            "invalid expiry",
        )
    })?;
    if expires_at < chrono::Utc::now() {
        return Err(v1_error(StatusCode::GONE, "EXPIRED", "QR code has expired"));
    }

    // Build QR content
    let payload = serde_json::json!({
        "michi": "v1",
        "url": server_url,
        "code": qr_str,
    });
    let payload_str = serde_json::to_string(&payload).map_err(|_| {
        v1_error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "JSON_ERROR",
            "serialization failed",
        )
    })?;

    // Generate clean, high-contrast QR SVG (EcLevel::H) with quiet zone so real
    // camera scanners / decoders decode the exact legacy JSON payload reliably.
    let svg = crate::routes::v1::aircat::render_qr_svg_high_contrast(
        &payload_str,
        "Legacy Michi Server Code QR",
        qrcode::EcLevel::H,
    )
    .map_err(|_| {
        v1_error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "QR_ERROR",
            "QR generation failed",
        )
    })?;

    Ok((
        [
            (header::CONTENT_TYPE, "image/svg+xml; charset=utf-8"),
            (header::CACHE_CONTROL, "no-store, no-cache, must-revalidate"),
            (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
        ],
        svg,
    )
        .into_response())
}

/// Legacy QR claim request body (`POST /api/v1/pair/qr/:qr_code/claim`).
///
/// R1.7.3.2 Fase F contract note: Mobile's `QrClaimRequest` sends `client_device_id`,
/// whereas the server's `device_id` MUST remain strictly server-authoritative (`Uuid::new_v4()`).
/// Omitting `#[serde(deny_unknown_fields)]` intentionally ignores unknown client-supplied
/// identity fields (including `client_device_id`) without allowing clients to dictate
/// authoritative `device_id`, preserving full compatibility with Mobile LOTE 07.3.1+ while
/// ML-007 coordinates optional `device_name`/`device_type` alignment in Michi Link.
#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct QrClaimBody {
    pub device_name: Option<String>,
    pub device_type: Option<String>,
}

pub async fn qr_claim_handler(
    State(state): State<AppState>,
    Path(qr_code): Path<Uuid>,
    Json(body): Json<QrClaimBody>,
) -> Result<Json<serde_json::Value>, (StatusCode, Json<serde_json::Value>)> {
    let qr_str = qr_code.to_string();

    // Use BEGIN IMMEDIATE so SQLite honors busy_timeout cleanly instead of failing
    // with SQLITE_BUSY when upgrading a DEFERRED read transaction to a write lock.
    let mut tx = state.db.begin_with("BEGIN IMMEDIATE").await.map_err(|e| {
        v1_error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "DB_ERROR",
            &e.to_string(),
        )
    })?;

    let row = sqlx::query_as::<_, (String, String, i64)>(
        "SELECT id, expires_at, claimed FROM pairing_qr_codes WHERE qr_code = ?",
    )
    .bind(&qr_str)
    .fetch_optional(&mut *tx)
    .await
    .map_err(|e| {
        v1_error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "DB_ERROR",
            &e.to_string(),
        )
    })?;

    let (db_id, expires_at_str, claimed) =
        row.ok_or_else(|| v1_error(StatusCode::NOT_FOUND, "NOT_FOUND", "QR code not found"))?;

    if claimed != 0 {
        return Err(v1_error(
            StatusCode::GONE,
            "ALREADY_USED",
            "QR code has already been used",
        ));
    }

    let expires_at = chrono::DateTime::parse_from_rfc3339(&expires_at_str).map_err(|_| {
        v1_error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "PARSE_ERROR",
            "invalid expiry",
        )
    })?;
    if expires_at < chrono::Utc::now() {
        return Err(v1_error(StatusCode::GONE, "EXPIRED", "QR code has expired"));
    }

    // Mark claimed atomically in transaction (guarantees no concurrent double claim)
    let update_res = sqlx::query(
        "UPDATE pairing_qr_codes SET claimed = 1, claimed_at = ? WHERE id = ? AND claimed = 0",
    )
    .bind(chrono::Utc::now().to_rfc3339())
    .bind(&db_id)
    .execute(&mut *tx)
    .await
    .map_err(|e| {
        v1_error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "DB_ERROR",
            &e.to_string(),
        )
    })?;

    if update_res.rows_affected() == 0 {
        return Err(v1_error(
            StatusCode::CONFLICT,
            "CONCURRENT_CLAIM",
            "QR code was claimed concurrently",
        ));
    }

    // Generate device token for the claimer
    let device_name = body
        .device_name
        .unwrap_or_else(|| "QR-Paired Device".into());
    let device_id = Uuid::new_v4();
    let token = generate_device_token();

    // Register device in canonical link_devices registry inside the same transaction
    let core_device = michi_core::LinkDevice {
        device_id,
        alias: device_name.clone(),
        device_type: body.device_type.unwrap_or_else(|| "mobile".into()),
        device_model: None,
        token_hash: hash_token(&token),
        permissions_json: r#"{"playback":true,"queue":true,"library_read":true,"settings":false}"#
            .into(),
        created_at: chrono::Utc::now(),
        last_seen: Some(chrono::Utc::now().to_rfc3339()),
        revoked: false,
    };

    let dev_id_str = core_device.device_id.to_string();
    let created_str = core_device.created_at.to_rfc3339();
    sqlx::query(
        "INSERT INTO link_devices (device_id, alias, device_type, device_model, token_hash, permissions, created_at, last_seen, revoked)
         VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?)",
    )
    .bind(&dev_id_str)
    .bind(&core_device.alias)
    .bind(&core_device.device_type)
    .bind(&core_device.device_model)
    .bind(&core_device.token_hash)
    .bind(&core_device.permissions_json)
    .bind(&created_str)
    .bind(&core_device.last_seen)
    .bind(core_device.revoked as i64)
    .execute(&mut *tx)
    .await
    .map_err(|e| {
        v1_error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "DEVICE_PERSISTENCE_ERROR",
            &e.to_string(),
        )
    })?;

    tx.commit().await.map_err(|e| {
        v1_error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "COMMIT_ERROR",
            &e.to_string(),
        )
    })?;

    state
        .token_store
        .store(&token, TokenType::Device, device_id)
        .await;

    // Broadcast device paired event
    let _ = state.tx.send(
        serde_json::json!({
            "type": "device_paired",
            "device_id": device_id,
            "alias": device_name,
        })
        .to_string(),
    );

    Ok(Json(serde_json::json!({
        "status": "claimed",
        "device_token": token,
        "device_id": device_id,
        "server_id": state.server_id(),
        "pairing_code": qr_str,
    })))
}

#[cfg(test)]
mod k21_boundary_observability_tests {
    use super::pseudonymize_boundary_id;

    #[test]
    fn test_pseudonymize_boundary_id_is_deterministic_fixed_and_redacts_secrets() {
        let secret_token = "michi_home_super_secret_token_value_123456";
        let raw_pin = "042819";
        let p1 = pseudonymize_boundary_id(secret_token);
        let p2 = pseudonymize_boundary_id(secret_token);
        assert_eq!(p1, p2);
        assert!(p1.starts_with("id#"));
        assert_eq!(p1.len(), 11); // "id#" + 8 hex chars
        assert!(!p1.contains("michi_home"));
        assert!(!p1.contains("secret"));

        let pin_p = pseudonymize_boundary_id(raw_pin);
        assert!(pin_p.starts_with("id#"));
        assert_eq!(pin_p.len(), 11);
        assert!(!pin_p.contains(raw_pin));
        assert_ne!(p1, pin_p);
    }
}
