//! K22-R3 Durable Transactional Primitives (Migration 059):
//! - Linearizable operation idempotency journal (`operation_idempotency_journal`)
//! - Transactional playlist CAS & entry-ID operations
//! - Transactional AirCat Push admission, chunk checkpoints, and FS/DB intent journal
//! - Global Hub policies, CAS grant mutations, and atomic request approval
//! - Monotonic catalog revision (`catalog_meta`) and indexed release-keyed albums (`catalog_albums`)

use chrono::{Duration, Utc};
use michi_core::{Playlist, PlaylistTrack, Track};
use sha2::{Digest, Sha256};
use sqlx::{Row, SqlitePool};
use std::collections::{BTreeSet, HashMap, HashSet};
use uuid::Uuid;

use crate::{
    row_to_device_access_grant, row_to_device_access_request, row_to_track,
    AircatPushSessionRecord, DbError, DeviceAccessGrantRecord, DeviceAccessRequestRecord,
    UpsertDeviceAccessGrantInput,
};

// ── Migration 059 ─────────────────────────────────────────────────────────────

pub(crate) async fn migration_059(
    tx: &mut sqlx::Transaction<'_, sqlx::Sqlite>,
) -> Result<(), DbError> {
    // 1. Linearizable Operation Idempotency Journal (R3-A01)
    sqlx::query(
        "CREATE TABLE IF NOT EXISTS operation_idempotency_journal (
            principal_id TEXT NOT NULL,
            server_identity TEXT NOT NULL,
            namespace TEXT NOT NULL,
            operation_key TEXT NOT NULL,
            payload_hash TEXT NOT NULL,
            status TEXT NOT NULL,
            status_code INTEGER NOT NULL DEFAULT 200,
            response_json TEXT,
            boot_id TEXT NOT NULL,
            created_at TEXT NOT NULL,
            updated_at TEXT NOT NULL,
            expires_at TEXT NOT NULL,
            PRIMARY KEY (principal_id, server_identity, namespace, operation_key)
        )",
    )
    .execute(&mut **tx)
    .await?;

    sqlx::query(
        "CREATE INDEX IF NOT EXISTS idx_op_idemp_expires
         ON operation_idempotency_journal(status, expires_at)",
    )
    .execute(&mut **tx)
    .await?;

    // 2. AirCat Push Chunks & Crash-Safe FS/DB Journal (R3-A03 / A04 / A05)
    sqlx::query(
        "CREATE TABLE IF NOT EXISTS aircat_push_chunks (
            session_id TEXT NOT NULL,
            chunk_offset INTEGER NOT NULL,
            chunk_len INTEGER NOT NULL,
            chunk_sha256 TEXT NOT NULL,
            received_at TEXT NOT NULL,
            PRIMARY KEY (session_id, chunk_offset)
        )",
    )
    .execute(&mut **tx)
    .await?;

    sqlx::query(
        "CREATE TABLE IF NOT EXISTS aircat_push_journal (
            session_id TEXT PRIMARY KEY,
            destination_root_id TEXT NOT NULL,
            staging_path TEXT NOT NULL,
            temp_dest_path TEXT,
            final_dest_path TEXT,
            expected_sha256 TEXT NOT NULL,
            expected_size_bytes INTEGER NOT NULL,
            owner_principal_id TEXT NOT NULL,
            grant_revision INTEGER NOT NULL DEFAULT 0,
            phase TEXT NOT NULL,
            track_id TEXT,
            error_code TEXT,
            error_message TEXT,
            created_at TEXT NOT NULL,
            updated_at TEXT NOT NULL
        )",
    )
    .execute(&mut **tx)
    .await?;

    sqlx::query(
        "CREATE INDEX IF NOT EXISTS idx_aircat_push_journal_phase
         ON aircat_push_journal(phase, updated_at)",
    )
    .execute(&mut **tx)
    .await?;

    for (col, ddl) in [
        (
            "destination_root_id",
            "ALTER TABLE aircat_push_sessions ADD COLUMN destination_root_id TEXT",
        ),
        (
            "grant_revision",
            "ALTER TABLE aircat_push_sessions ADD COLUMN grant_revision INTEGER NOT NULL DEFAULT 0",
        ),
        (
            "batch_id",
            "ALTER TABLE aircat_push_sessions ADD COLUMN batch_id TEXT",
        ),
        (
            "manifest_digest",
            "ALTER TABLE aircat_push_sessions ADD COLUMN manifest_digest TEXT",
        ),
        (
            "index_state",
            "ALTER TABLE aircat_push_sessions ADD COLUMN index_state TEXT NOT NULL DEFAULT 'NONE'",
        ),
        (
            "receipt_id",
            "ALTER TABLE aircat_push_sessions ADD COLUMN receipt_id TEXT",
        ),
    ] {
        let exists: i64 = sqlx::query_scalar(
            "SELECT COUNT(*) FROM pragma_table_info('aircat_push_sessions') WHERE name = ?",
        )
        .bind(col)
        .fetch_one(&mut **tx)
        .await?;
        if exists == 0 {
            sqlx::query(ddl).execute(&mut **tx).await?;
        }
    }

    // 3. Global Hub Policies (R3-B01)
    sqlx::query(
        "CREATE TABLE IF NOT EXISTS global_hub_policies (
            id INTEGER PRIMARY KEY CHECK (id = 1),
            remote_control_enabled INTEGER NOT NULL DEFAULT 1,
            remote_catalog_enabled INTEGER NOT NULL DEFAULT 1,
            aircat_pull_enabled INTEGER NOT NULL DEFAULT 1,
            aircat_push_enabled INTEGER NOT NULL DEFAULT 1,
            sync_delegation_enabled INTEGER NOT NULL DEFAULT 1,
            safe_settings_delegation_enabled INTEGER NOT NULL DEFAULT 1,
            fresh_pin_default_profile TEXT NOT NULL DEFAULT 'library_only',
            updated_at TEXT NOT NULL,
            updated_by TEXT NOT NULL
        )",
    )
    .execute(&mut **tx)
    .await?;

    let now = Utc::now().to_rfc3339();
    sqlx::query(
        "INSERT OR IGNORE INTO global_hub_policies (
            id, remote_control_enabled, remote_catalog_enabled, aircat_pull_enabled,
            aircat_push_enabled, sync_delegation_enabled, safe_settings_delegation_enabled,
            fresh_pin_default_profile, updated_at, updated_by
         ) VALUES (1, 1, 1, 1, 1, 1, 1, 'library_only', ?, 'migration:059')",
    )
    .bind(&now)
    .execute(&mut **tx)
    .await?;

    // 4. Device Access Request TTL & Idempotency columns (R3-B03)
    for (col, ddl) in [
        (
            "expires_at",
            "ALTER TABLE device_access_requests ADD COLUMN expires_at TEXT",
        ),
        (
            "idempotency_key",
            "ALTER TABLE device_access_requests ADD COLUMN idempotency_key TEXT",
        ),
    ] {
        let exists: i64 = sqlx::query_scalar(
            "SELECT COUNT(*) FROM pragma_table_info('device_access_requests') WHERE name = ?",
        )
        .bind(col)
        .fetch_one(&mut **tx)
        .await?;
        if exists == 0 {
            sqlx::query(ddl).execute(&mut **tx).await?;
        }
    }

    // 5. Conservative ACL Migration for Pre-existing Evidenced Grants (R3-B01)
    // Preserve ONLY proven legacy permissions (never elevate, never overwrite existing explicit grants).
    migrate_proven_legacy_grants(tx, &now).await?;

    // 6. Monotonic Catalog Sequence + Triggers (R3-C01)
    sqlx::query(
        "CREATE TABLE IF NOT EXISTS catalog_meta (
            id INTEGER PRIMARY KEY CHECK (id = 1),
            catalog_seq INTEGER NOT NULL DEFAULT 0,
            updated_at TEXT NOT NULL
        )",
    )
    .execute(&mut **tx)
    .await?;

    sqlx::query(
        "INSERT OR IGNORE INTO catalog_meta (id, catalog_seq, updated_at) VALUES (1, 1, ?)",
    )
    .bind(&now)
    .execute(&mut **tx)
    .await?;

    sqlx::query(
        "CREATE TRIGGER IF NOT EXISTS trg_tracks_after_insert_seq
         AFTER INSERT ON tracks
         BEGIN
             UPDATE catalog_meta SET catalog_seq = catalog_seq + 1, updated_at = NEW.updated_at WHERE id = 1;
         END",
    )
    .execute(&mut **tx)
    .await?;

    sqlx::query(
        "CREATE TRIGGER IF NOT EXISTS trg_tracks_after_update_seq
         AFTER UPDATE ON tracks
         BEGIN
             UPDATE catalog_meta SET catalog_seq = catalog_seq + 1, updated_at = NEW.updated_at WHERE id = 1;
         END",
    )
    .execute(&mut **tx)
    .await?;

    sqlx::query(
        "CREATE TRIGGER IF NOT EXISTS trg_tracks_after_delete_seq
         AFTER DELETE ON tracks
         BEGIN
             UPDATE catalog_meta SET catalog_seq = catalog_seq + 1, updated_at = strftime('%Y-%m-%dT%H:%M:%fZ', 'now') WHERE id = 1;
         END",
    )
    .execute(&mut **tx)
    .await?;

    // 7. Indexed Stable Release-Keyed Albums Projection (R3-C02)
    let has_album_id: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM pragma_table_info('tracks') WHERE name = 'album_id'",
    )
    .fetch_one(&mut **tx)
    .await?;
    if has_album_id == 0 {
        sqlx::query("ALTER TABLE tracks ADD COLUMN album_id TEXT")
            .execute(&mut **tx)
            .await?;
    }

    sqlx::query(
        "CREATE TABLE IF NOT EXISTS catalog_albums (
            album_id TEXT PRIMARY KEY,
            legacy_alias_id TEXT NOT NULL,
            release_key TEXT NOT NULL UNIQUE,
            title TEXT NOT NULL,
            artist TEXT NOT NULL,
            year INTEGER,
            genre TEXT,
            track_count INTEGER NOT NULL DEFAULT 0,
            cover_id TEXT,
            duration_ms INTEGER NOT NULL DEFAULT 0,
            starred INTEGER NOT NULL DEFAULT 0,
            rating INTEGER NOT NULL DEFAULT 0,
            updated_at TEXT NOT NULL
        )",
    )
    .execute(&mut **tx)
    .await?;

    sqlx::query(
        "CREATE INDEX IF NOT EXISTS idx_catalog_albums_sort
         ON catalog_albums(title COLLATE NOCASE ASC, artist COLLATE NOCASE ASC, album_id ASC)",
    )
    .execute(&mut **tx)
    .await?;

    sqlx::query(
        "CREATE INDEX IF NOT EXISTS idx_catalog_albums_legacy_alias
         ON catalog_albums(legacy_alias_id)",
    )
    .execute(&mut **tx)
    .await?;

    sqlx::query(
        "CREATE INDEX IF NOT EXISTS idx_tracks_album_id_order
         ON tracks(album_id, disc_number, track_number, title, id)",
    )
    .execute(&mut **tx)
    .await?;

    backfill_catalog_albums_in_tx(tx, &now).await?;

    Ok(())
}

async fn migrate_proven_legacy_grants(
    tx: &mut sqlx::Transaction<'_, sqlx::Sqlite>,
    now: &str,
) -> Result<(), DbError> {
    // Migrate pre-existing paired PIN devices with explicit JSON permission flags
    let has_devices: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM sqlite_master WHERE type = 'table' AND name = 'devices'",
    )
    .fetch_one(&mut **tx)
    .await?;

    if has_devices > 0 {
        let rows = sqlx::query("SELECT id, permissions FROM devices WHERE revoked = 0")
            .fetch_all(&mut **tx)
            .await?;

        for row in rows {
            let dev_id: String = row.get("id");
            let perms_raw: String = row.get("permissions");
            let principal_id = format!("device:{dev_id}");

            let exists: i64 = sqlx::query_scalar(
                "SELECT COUNT(*) FROM device_access_grants WHERE principal_id = ?",
            )
            .bind(&principal_id)
            .fetch_one(&mut **tx)
            .await?;
            if exists > 0 {
                continue;
            }

            let Ok(val) = serde_json::from_str::<serde_json::Value>(&perms_raw) else {
                continue;
            };
            let mut scopes: BTreeSet<&'static str> = BTreeSet::new();
            let has_obj = val.is_object();
            if has_obj {
                if val.get("library_read").and_then(|v| v.as_bool()) == Some(true) {
                    scopes.insert("hub.read");
                    scopes.insert("catalog.read");
                    scopes.insert("playlist.read");
                    scopes.insert("playback.read");
                }
                if val.get("playback").and_then(|v| v.as_bool()) == Some(true) {
                    scopes.insert("hub.read");
                    scopes.insert("catalog.read");
                    scopes.insert("playback.read");
                    scopes.insert("playback.control");
                }
                if val.get("queue").and_then(|v| v.as_bool()) == Some(true) {
                    scopes.insert("playback.read");
                    scopes.insert("queue.write");
                }
            }
            if scopes.is_empty() {
                continue;
            }
            let scopes_json = serde_json::to_string(&scopes).unwrap_or_else(|_| "[]".to_string());
            sqlx::query(
                "INSERT INTO device_access_grants (
                    principal_id, server_identity, auth_kind, grant_revision, scopes_json,
                    resources_json, preset_profile, issued_by, created_at, updated_at,
                    expires_at, revoked_at, revocation_reason
                 ) VALUES (?, 'local', 'pin_device', 1, ?, '{}', NULL, 'migration:059:legacy_device_permissions', ?, ?, NULL, NULL, NULL)",
            )
            .bind(&principal_id)
            .bind(&scopes_json)
            .bind(now)
            .bind(now)
            .execute(&mut **tx)
            .await?;

            sqlx::query(
                "INSERT INTO device_access_audit (
                    id, principal_id, actor_id, action, grant_revision, scopes_json, details_json, created_at
                 ) VALUES (?, ?, 'migration:059:legacy_device_permissions', 'grant_migrated', 1, ?, '{\"source\":\"devices.permissions\"}', ?)",
            )
            .bind(Uuid::new_v4().to_string())
            .bind(&principal_id)
            .bind(&scopes_json)
            .bind(now)
            .execute(&mut **tx)
            .await?;
        }
    }

    // Migrate pre-existing active Home members with explicit admin-approved roles_json
    let has_home: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM sqlite_master WHERE type = 'table' AND name = 'home_members'",
    )
    .fetch_one(&mut **tx)
    .await?;

    if has_home > 0 {
        let rows =
            sqlx::query("SELECT device_michi_id, roles_json FROM home_members WHERE revoked = 0")
                .fetch_all(&mut **tx)
                .await?;

        for row in rows {
            let member_id: String = row.get("device_michi_id");
            let roles_raw: String = row.get("roles_json");
            let principal_id = format!("home:{member_id}");

            let exists: i64 = sqlx::query_scalar(
                "SELECT COUNT(*) FROM device_access_grants WHERE principal_id = ?",
            )
            .bind(&principal_id)
            .fetch_one(&mut **tx)
            .await?;
            if exists > 0 {
                continue;
            }

            let Ok(roles) = serde_json::from_str::<Vec<String>>(&roles_raw) else {
                continue;
            };
            let mut scopes: BTreeSet<&'static str> = BTreeSet::new();
            for r in &roles {
                match r.trim().to_ascii_lowercase().as_str() {
                    "client" | "mobile_player" => {
                        scopes.insert("hub.read");
                        scopes.insert("catalog.read");
                        scopes.insert("playlist.read");
                        scopes.insert("playback.read");
                        if r.eq_ignore_ascii_case("mobile_player") {
                            scopes.insert("aircat.pull");
                        }
                    }
                    "remote_controller" | "controller" => {
                        scopes.insert("hub.read");
                        scopes.insert("catalog.read");
                        scopes.insert("playlist.read");
                        scopes.insert("playback.read");
                        scopes.insert("playback.control");
                        scopes.insert("queue.write");
                    }
                    "sync_client" => {
                        scopes.insert("hub.read");
                        scopes.insert("catalog.read");
                        scopes.insert("sync.read");
                        scopes.insert("sync.write");
                    }
                    _ => {}
                }
            }
            if scopes.is_empty() {
                continue;
            }
            let scopes_json = serde_json::to_string(&scopes).unwrap_or_else(|_| "[]".to_string());
            sqlx::query(
                "INSERT INTO device_access_grants (
                    principal_id, server_identity, auth_kind, grant_revision, scopes_json,
                    resources_json, preset_profile, issued_by, created_at, updated_at,
                    expires_at, revoked_at, revocation_reason
                 ) VALUES (?, 'local', 'home_member', 1, ?, '{}', NULL, 'migration:059:home_roles', ?, ?, NULL, NULL, NULL)",
            )
            .bind(&principal_id)
            .bind(&scopes_json)
            .bind(now)
            .bind(now)
            .execute(&mut **tx)
            .await?;

            sqlx::query(
                "INSERT INTO device_access_audit (
                    id, principal_id, actor_id, action, grant_revision, scopes_json, details_json, created_at
                 ) VALUES (?, ?, 'migration:059:home_roles', 'grant_migrated', 1, ?, '{\"source\":\"home_members.roles_json\"}', ?)",
            )
            .bind(Uuid::new_v4().to_string())
            .bind(&principal_id)
            .bind(&scopes_json)
            .bind(now)
            .execute(&mut **tx)
            .await?;
        }
    }

    Ok(())
}

// ── R3-A01: Linearizable Operation Idempotency Journal ────────────────────────

#[derive(Debug, Clone)]
pub struct OperationIdempotencyRecord {
    pub principal_id: String,
    pub server_identity: String,
    pub namespace: String,
    pub operation_key: String,
    pub payload_hash: String,
    pub status: String,
    pub status_code: i64,
    pub response_json: Option<String>,
    pub boot_id: String,
    pub created_at: String,
    pub updated_at: String,
    pub expires_at: String,
}

#[derive(Debug, Clone)]
pub enum IdempotencyReserveOutcome {
    Acquired,
    InFlight,
    Replay {
        status_code: u16,
        response_json: String,
    },
    Conflict,
    Unknown {
        boot_id: String,
    },
    CapacityExceeded,
}

#[allow(clippy::too_many_arguments)]
pub async fn reserve_operation_idempotency(
    pool: &SqlitePool,
    principal_id: &str,
    server_identity: &str,
    namespace: &str,
    operation_key: &str,
    payload_hash: &str,
    boot_id: &str,
    ttl_secs: i64,
    max_per_principal: i64,
    max_global: i64,
) -> Result<IdempotencyReserveOutcome, DbError> {
    let now = Utc::now();
    let now_str = now.to_rfc3339();
    let expires_str = (now + Duration::seconds(ttl_secs.max(30))).to_rfc3339();

    let mut tx = pool.begin_with("BEGIN IMMEDIATE").await?;

    // Terminal-only GC (NEVER evict IN_FLIGHT entries)
    sqlx::query(
        "DELETE FROM operation_idempotency_journal
         WHERE status != 'IN_FLIGHT' AND expires_at <= ?",
    )
    .bind(&now_str)
    .execute(&mut *tx)
    .await?;

    // Check existing entry atomically inside write transaction
    let existing = sqlx::query(
        "SELECT payload_hash, status, status_code, response_json, boot_id, expires_at
         FROM operation_idempotency_journal
         WHERE principal_id = ? AND server_identity = ? AND namespace = ? AND operation_key = ?",
    )
    .bind(principal_id)
    .bind(server_identity)
    .bind(namespace)
    .bind(operation_key)
    .fetch_optional(&mut *tx)
    .await?;

    if let Some(row) = existing {
        let stored_hash: String = row.get("payload_hash");
        let status: String = row.get("status");
        let status_code: i64 = row.get("status_code");
        let response_json: Option<String> = row.get("response_json");
        let stored_boot: String = row.get("boot_id");

        if stored_hash != payload_hash {
            tx.commit().await?;
            return Ok(IdempotencyReserveOutcome::Conflict);
        }

        let outcome = match status.as_str() {
            "IN_FLIGHT" => {
                if stored_boot != boot_id {
                    // Server restarted while operation was in-flight: transition to UNKNOWN
                    sqlx::query(
                        "UPDATE operation_idempotency_journal
                         SET status = 'UNKNOWN', updated_at = ?
                         WHERE principal_id = ? AND server_identity = ? AND namespace = ? AND operation_key = ?",
                    )
                    .bind(&now_str)
                    .bind(principal_id)
                    .bind(server_identity)
                    .bind(namespace)
                    .bind(operation_key)
                    .execute(&mut *tx)
                    .await?;
                    IdempotencyReserveOutcome::Unknown {
                        boot_id: stored_boot,
                    }
                } else {
                    IdempotencyReserveOutcome::InFlight
                }
            }
            "APPLIED" | "REJECTED" => IdempotencyReserveOutcome::Replay {
                status_code: u16::try_from(status_code).unwrap_or(200),
                response_json: response_json.unwrap_or_else(|| "{}".to_string()),
            },
            _ => IdempotencyReserveOutcome::Unknown {
                boot_id: stored_boot,
            },
        };
        tx.commit().await?;
        return Ok(outcome);
    }

    // Enforce bounded per-principal & global caps (evicting oldest terminal entries only)
    let principal_count: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM operation_idempotency_journal WHERE principal_id = ?",
    )
    .bind(principal_id)
    .fetch_one(&mut *tx)
    .await?;

    if principal_count >= max_per_principal {
        let evicted = sqlx::query(
            "DELETE FROM operation_idempotency_journal
             WHERE rowid IN (
                 SELECT rowid FROM operation_idempotency_journal
                 WHERE principal_id = ? AND status != 'IN_FLIGHT'
                 ORDER BY updated_at ASC LIMIT 1
             )",
        )
        .bind(principal_id)
        .execute(&mut *tx)
        .await?
        .rows_affected();
        if evicted == 0 {
            tx.commit().await?;
            return Ok(IdempotencyReserveOutcome::CapacityExceeded);
        }
    }

    let global_count: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM operation_idempotency_journal")
            .fetch_one(&mut *tx)
            .await?;
    if global_count >= max_global {
        let evicted = sqlx::query(
            "DELETE FROM operation_idempotency_journal
             WHERE rowid IN (
                 SELECT rowid FROM operation_idempotency_journal
                 WHERE status != 'IN_FLIGHT'
                 ORDER BY updated_at ASC LIMIT 1
             )",
        )
        .execute(&mut *tx)
        .await?
        .rows_affected();
        if evicted == 0 {
            tx.commit().await?;
            return Ok(IdempotencyReserveOutcome::CapacityExceeded);
        }
    }

    sqlx::query(
        "INSERT INTO operation_idempotency_journal (
            principal_id, server_identity, namespace, operation_key, payload_hash,
            status, status_code, response_json, boot_id, created_at, updated_at, expires_at
         ) VALUES (?, ?, ?, ?, ?, 'IN_FLIGHT', 0, NULL, ?, ?, ?, ?)",
    )
    .bind(principal_id)
    .bind(server_identity)
    .bind(namespace)
    .bind(operation_key)
    .bind(payload_hash)
    .bind(boot_id)
    .bind(&now_str)
    .bind(&now_str)
    .bind(&expires_str)
    .execute(&mut *tx)
    .await?;

    tx.commit().await?;
    Ok(IdempotencyReserveOutcome::Acquired)
}

#[allow(clippy::too_many_arguments)]
pub async fn finalize_operation_idempotency(
    pool: &SqlitePool,
    principal_id: &str,
    server_identity: &str,
    namespace: &str,
    operation_key: &str,
    status: &str,
    status_code: u16,
    response_json: Option<&str>,
) -> Result<(), DbError> {
    let now_str = Utc::now().to_rfc3339();
    sqlx::query(
        "UPDATE operation_idempotency_journal
         SET status = ?, status_code = ?, response_json = ?, updated_at = ?
         WHERE principal_id = ? AND server_identity = ? AND namespace = ? AND operation_key = ?",
    )
    .bind(status)
    .bind(i64::from(status_code))
    .bind(response_json)
    .bind(&now_str)
    .bind(principal_id)
    .bind(server_identity)
    .bind(namespace)
    .bind(operation_key)
    .execute(pool)
    .await?;
    Ok(())
}

pub async fn release_unapplied_operation_idempotency(
    pool: &SqlitePool,
    principal_id: &str,
    server_identity: &str,
    namespace: &str,
    operation_key: &str,
) -> Result<(), DbError> {
    sqlx::query(
        "DELETE FROM operation_idempotency_journal
         WHERE principal_id = ? AND server_identity = ? AND namespace = ? AND operation_key = ?
           AND status = 'IN_FLIGHT'",
    )
    .bind(principal_id)
    .bind(server_identity)
    .bind(namespace)
    .bind(operation_key)
    .execute(pool)
    .await?;
    Ok(())
}

pub async fn reconcile_stale_inflight_operations(
    pool: &SqlitePool,
    current_boot_id: &str,
) -> Result<u64, DbError> {
    let now_str = Utc::now().to_rfc3339();
    let affected = sqlx::query(
        "UPDATE operation_idempotency_journal
         SET status = 'UNKNOWN', updated_at = ?
         WHERE status = 'IN_FLIGHT' AND boot_id != ?",
    )
    .bind(&now_str)
    .bind(current_boot_id)
    .execute(pool)
    .await?
    .rows_affected();
    Ok(affected)
}

// ── R3-A02: Transactional Playlist CAS ────────────────────────────────────────

#[derive(Debug)]
pub enum PlaylistCasError {
    NotFound,
    VersionConflict { expected: i64, actual: i64 },
    InvalidTrackIds(Vec<Uuid>),
    InvalidEntryIds(Vec<Uuid>),
    Db(DbError),
}

impl From<DbError> for PlaylistCasError {
    fn from(e: DbError) -> Self {
        Self::Db(e)
    }
}

impl From<sqlx::Error> for PlaylistCasError {
    fn from(e: sqlx::Error) -> Self {
        Self::Db(DbError::Sqlx(e))
    }
}

async fn verify_playlist_version_in_tx(
    tx: &mut sqlx::Transaction<'_, sqlx::Sqlite>,
    id: &Uuid,
    expected_version: Option<i64>,
) -> Result<i64, PlaylistCasError> {
    let actual: Option<i64> = sqlx::query_scalar("SELECT version FROM playlists WHERE id = ?")
        .bind(id.to_string())
        .fetch_optional(&mut **tx)
        .await?;
    let Some(actual) = actual else {
        return Err(PlaylistCasError::NotFound);
    };
    if let Some(exp) = expected_version {
        if exp != actual {
            return Err(PlaylistCasError::VersionConflict {
                expected: exp,
                actual,
            });
        }
    }
    Ok(actual)
}

pub async fn update_playlist_cas(
    pool: &SqlitePool,
    id: &Uuid,
    expected_version: Option<i64>,
    name: Option<&str>,
    description: Option<Option<&str>>,
) -> Result<(Playlist, i64), PlaylistCasError> {
    let mut tx = pool.begin_with("BEGIN IMMEDIATE").await?;
    let current = verify_playlist_version_in_tx(&mut tx, id, expected_version).await?;
    let next_ver = current + 1;
    let now = Utc::now().to_rfc3339();
    let id_str = id.to_string();

    let existing_row = sqlx::query("SELECT name, description FROM playlists WHERE id = ?")
        .bind(&id_str)
        .fetch_one(&mut *tx)
        .await?;
    let cur_name: String = existing_row.get("name");
    let cur_desc: Option<String> = existing_row.get("description");

    let new_name = name
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or(&cur_name);
    let new_desc: Option<String> = match description {
        Some(opt) => opt.map(ToString::to_string),
        None => cur_desc,
    };

    let affected = sqlx::query(
        "UPDATE playlists SET name = ?, description = ?, updated_at = ?, version = ?
         WHERE id = ? AND version = ?",
    )
    .bind(new_name)
    .bind(&new_desc)
    .bind(&now)
    .bind(next_ver)
    .bind(&id_str)
    .bind(current)
    .execute(&mut *tx)
    .await?
    .rows_affected();

    if affected == 0 {
        return Err(PlaylistCasError::VersionConflict {
            expected: current,
            actual: current + 1,
        });
    }

    let pl_row = sqlx::query(
        "SELECT id, name, description, track_count, share_code, is_public, created_at, updated_at FROM playlists WHERE id = ?",
    )
    .bind(&id_str)
    .fetch_one(&mut *tx)
    .await?;

    let playlist = Playlist {
        id: *id,
        name: pl_row.get("name"),
        description: pl_row.get("description"),
        track_count: pl_row.get("track_count"),
        share_code: pl_row.get("share_code"),
        is_public: pl_row.get::<i64, _>("is_public") != 0,
        created_at: chrono::DateTime::parse_from_rfc3339(&pl_row.get::<String, _>("created_at"))
            .map(|d| d.with_timezone(&Utc))
            .unwrap_or_else(|_| Utc::now()),
        updated_at: chrono::DateTime::parse_from_rfc3339(&pl_row.get::<String, _>("updated_at"))
            .map(|d| d.with_timezone(&Utc))
            .unwrap_or_else(|_| Utc::now()),
    };

    crate::record_change_tx(&mut tx, "playlist", &id_str, "update", None).await?;
    tx.commit().await?;
    Ok((playlist, next_ver))
}

pub async fn delete_playlist_cas(
    pool: &SqlitePool,
    id: &Uuid,
    expected_version: Option<i64>,
) -> Result<(), PlaylistCasError> {
    let mut tx = pool.begin_with("BEGIN IMMEDIATE").await?;
    let current = verify_playlist_version_in_tx(&mut tx, id, expected_version).await?;
    let id_str = id.to_string();

    sqlx::query("DELETE FROM playlist_tracks WHERE playlist_id = ?")
        .bind(&id_str)
        .execute(&mut *tx)
        .await?;

    let affected = sqlx::query("DELETE FROM playlists WHERE id = ? AND version = ?")
        .bind(&id_str)
        .bind(current)
        .execute(&mut *tx)
        .await?
        .rows_affected();

    if affected == 0 {
        return Err(PlaylistCasError::VersionConflict {
            expected: current,
            actual: current + 1,
        });
    }

    crate::record_change_tx(&mut tx, "playlist", &id_str, "delete", None).await?;
    tx.commit().await?;
    Ok(())
}

/// Atomically creates a playlist and appends all provided `track_ids` in a single
/// `BEGIN IMMEDIATE` SQLite transaction (LC-03/LC-04), updating `track_count`, `version`,
/// and `change_journal` together.
pub async fn create_playlist_with_tracks(
    pool: &SqlitePool,
    input: &michi_core::PlaylistCreate,
    user_id: Option<&Uuid>,
    track_ids: &[Uuid],
) -> Result<(Playlist, i64, usize), PlaylistCasError> {
    let mut tx = pool.begin_with("BEGIN IMMEDIATE").await?;

    // Validate all track IDs exist before creating anything
    let mut missing = Vec::new();
    let mut checked: HashSet<Uuid> = HashSet::new();
    for tid in track_ids {
        if !checked.insert(*tid) {
            continue;
        }
        let exists: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM tracks WHERE id = ?")
            .bind(tid.to_string())
            .fetch_one(&mut *tx)
            .await?;
        if exists == 0 {
            missing.push(*tid);
        }
    }
    if !missing.is_empty() {
        return Err(PlaylistCasError::InvalidTrackIds(missing));
    }

    let mut playlist = crate::create_playlist_tx(&mut tx, input, user_id).await?;
    let pid_str = playlist.id.to_string();
    let now = Utc::now().to_rfc3339();

    for (pos, tid) in track_ids.iter().enumerate() {
        let entry_id = Uuid::new_v4().to_string();
        sqlx::query(
            "INSERT INTO playlist_tracks (id, playlist_id, track_id, position, added_at)
             VALUES (?, ?, ?, ?, ?)",
        )
        .bind(&entry_id)
        .bind(&pid_str)
        .bind(tid.to_string())
        .bind(pos as i64)
        .bind(&now)
        .execute(&mut *tx)
        .await?;
    }

    let count = track_ids.len() as i64;
    let version = if count > 0 { 2 } else { 1 };
    if count > 0 {
        sqlx::query(
            "UPDATE playlists SET track_count = ?, updated_at = ?, version = ? WHERE id = ?",
        )
        .bind(count)
        .bind(&now)
        .bind(version)
        .bind(&pid_str)
        .execute(&mut *tx)
        .await?;
        playlist.track_count = count;
    }

    tx.commit().await?;
    Ok((playlist, version, track_ids.len()))
}

pub async fn replace_playlist_tracks_cas(
    pool: &SqlitePool,
    id: &Uuid,
    expected_version: Option<i64>,
    track_ids: &[Uuid],
) -> Result<i64, PlaylistCasError> {
    let mut tx = pool.begin_with("BEGIN IMMEDIATE").await?;
    let current = verify_playlist_version_in_tx(&mut tx, id, expected_version).await?;

    // Validate ALL track IDs exist BEFORE mutating anything (atomic all-or-nothing)
    let mut missing = Vec::new();
    let mut checked: HashSet<Uuid> = HashSet::new();
    for tid in track_ids {
        if !checked.insert(*tid) {
            continue;
        }
        let exists: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM tracks WHERE id = ?")
            .bind(tid.to_string())
            .fetch_one(&mut *tx)
            .await?;
        if exists == 0 {
            missing.push(*tid);
        }
    }
    if !missing.is_empty() {
        return Err(PlaylistCasError::InvalidTrackIds(missing));
    }

    let id_str = id.to_string();
    let now = Utc::now().to_rfc3339();
    let next_ver = current + 1;

    sqlx::query("DELETE FROM playlist_tracks WHERE playlist_id = ?")
        .bind(&id_str)
        .execute(&mut *tx)
        .await?;

    for (pos, tid) in track_ids.iter().enumerate() {
        let entry_id = Uuid::new_v4().to_string();
        sqlx::query(
            "INSERT INTO playlist_tracks (id, playlist_id, track_id, position, added_at)
             VALUES (?, ?, ?, ?, ?)",
        )
        .bind(&entry_id)
        .bind(&id_str)
        .bind(tid.to_string())
        .bind(pos as i64)
        .bind(&now)
        .execute(&mut *tx)
        .await?;
    }

    let affected = sqlx::query(
        "UPDATE playlists SET track_count = ?, updated_at = ?, version = ?
         WHERE id = ? AND version = ?",
    )
    .bind(track_ids.len() as i64)
    .bind(&now)
    .bind(next_ver)
    .bind(&id_str)
    .bind(current)
    .execute(&mut *tx)
    .await?
    .rows_affected();

    if affected == 0 {
        return Err(PlaylistCasError::VersionConflict {
            expected: current,
            actual: current + 1,
        });
    }

    crate::record_change_tx(&mut tx, "playlist", &id_str, "replace_tracks", None).await?;
    tx.commit().await?;
    Ok(next_ver)
}

/// Reorders playlist entries unambiguously by `entry_id` (preserves duplicates & exact identity).
pub async fn reorder_playlist_entries_cas(
    pool: &SqlitePool,
    id: &Uuid,
    expected_version: Option<i64>,
    entry_ids: &[Uuid],
) -> Result<i64, PlaylistCasError> {
    let mut tx = pool.begin_with("BEGIN IMMEDIATE").await?;
    let current = verify_playlist_version_in_tx(&mut tx, id, expected_version).await?;
    let id_str = id.to_string();

    let rows =
        sqlx::query("SELECT id, track_id, added_at FROM playlist_tracks WHERE playlist_id = ?")
            .bind(&id_str)
            .fetch_all(&mut *tx)
            .await?;

    let mut existing: HashMap<Uuid, (String, String)> = HashMap::new();
    for r in rows {
        let eid_str: String = r.get("id");
        if let Ok(eid) = Uuid::parse_str(&eid_str) {
            existing.insert(eid, (r.get("track_id"), r.get("added_at")));
        }
    }

    let requested_set: HashSet<Uuid> = entry_ids.iter().copied().collect();
    if entry_ids.len() != requested_set.len()
        || requested_set.len() != existing.len()
        || !requested_set.iter().all(|e| existing.contains_key(e))
    {
        let invalid: Vec<Uuid> = entry_ids
            .iter()
            .copied()
            .filter(|e| !existing.contains_key(e))
            .collect();
        return Err(PlaylistCasError::InvalidEntryIds(invalid));
    }

    let now = Utc::now().to_rfc3339();
    let next_ver = current + 1;

    // Two-phase position shift avoids UNIQUE(playlist_id, position) collisions during permutation
    sqlx::query(
        "UPDATE playlist_tracks SET position = -(position + 1000000) WHERE playlist_id = ?",
    )
    .bind(&id_str)
    .execute(&mut *tx)
    .await?;

    for (pos, eid) in entry_ids.iter().enumerate() {
        sqlx::query("UPDATE playlist_tracks SET position = ? WHERE id = ? AND playlist_id = ?")
            .bind(pos as i64)
            .bind(eid.to_string())
            .bind(&id_str)
            .execute(&mut *tx)
            .await?;
    }

    let affected = sqlx::query(
        "UPDATE playlists SET updated_at = ?, version = ? WHERE id = ? AND version = ?",
    )
    .bind(&now)
    .bind(next_ver)
    .bind(&id_str)
    .bind(current)
    .execute(&mut *tx)
    .await?
    .rows_affected();

    if affected == 0 {
        return Err(PlaylistCasError::VersionConflict {
            expected: current,
            actual: current + 1,
        });
    }

    crate::record_change_tx(&mut tx, "playlist", &id_str, "reorder", None).await?;
    tx.commit().await?;
    Ok(next_ver)
}

pub async fn add_track_to_playlist_cas(
    pool: &SqlitePool,
    playlist_id: &Uuid,
    track_id: &Uuid,
    expected_version: Option<i64>,
) -> Result<(PlaylistTrack, i64), PlaylistCasError> {
    let mut tx = pool.begin_with("BEGIN IMMEDIATE").await?;
    let current = verify_playlist_version_in_tx(&mut tx, playlist_id, expected_version).await?;

    let track_exists: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM tracks WHERE id = ?")
        .bind(track_id.to_string())
        .fetch_one(&mut *tx)
        .await?;
    if track_exists == 0 {
        return Err(PlaylistCasError::InvalidTrackIds(vec![*track_id]));
    }

    let pid_str = playlist_id.to_string();
    let next_pos: i64 = sqlx::query_scalar(
        "SELECT COALESCE(MAX(position) + 1, 0) FROM playlist_tracks WHERE playlist_id = ?",
    )
    .bind(&pid_str)
    .fetch_one(&mut *tx)
    .await?;

    let entry_id = Uuid::new_v4();
    let now_dt = Utc::now();
    let now = now_dt.to_rfc3339();
    let next_ver = current + 1;

    sqlx::query(
        "INSERT INTO playlist_tracks (id, playlist_id, track_id, position, added_at)
         VALUES (?, ?, ?, ?, ?)",
    )
    .bind(entry_id.to_string())
    .bind(&pid_str)
    .bind(track_id.to_string())
    .bind(next_pos)
    .bind(&now)
    .execute(&mut *tx)
    .await?;

    let count: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM playlist_tracks WHERE playlist_id = ?")
            .bind(&pid_str)
            .fetch_one(&mut *tx)
            .await?;

    let affected = sqlx::query(
        "UPDATE playlists SET track_count = ?, updated_at = ?, version = ?
         WHERE id = ? AND version = ?",
    )
    .bind(count)
    .bind(&now)
    .bind(next_ver)
    .bind(&pid_str)
    .bind(current)
    .execute(&mut *tx)
    .await?
    .rows_affected();

    if affected == 0 {
        return Err(PlaylistCasError::VersionConflict {
            expected: current,
            actual: current + 1,
        });
    }

    crate::record_change_tx(
        &mut tx,
        "playlist",
        &pid_str,
        "add_track",
        Some(&track_id.to_string()),
    )
    .await?;
    tx.commit().await?;
    Ok((
        PlaylistTrack {
            id: entry_id,
            playlist_id: *playlist_id,
            track_id: *track_id,
            position: next_pos,
            added_at: now_dt,
        },
        next_ver,
    ))
}

pub async fn remove_playlist_entry_cas(
    pool: &SqlitePool,
    playlist_id: &Uuid,
    target_id: &Uuid,
    by_entry_id: bool,
    expected_version: Option<i64>,
) -> Result<(bool, i64), PlaylistCasError> {
    let mut tx = pool.begin_with("BEGIN IMMEDIATE").await?;
    let current = verify_playlist_version_in_tx(&mut tx, playlist_id, expected_version).await?;
    let pid_str = playlist_id.to_string();
    let target_str = target_id.to_string();

    let removed = if by_entry_id {
        sqlx::query("DELETE FROM playlist_tracks WHERE playlist_id = ? AND id = ?")
            .bind(&pid_str)
            .bind(&target_str)
            .execute(&mut *tx)
            .await?
            .rows_affected()
    } else {
        // Delete only ONE matching entry (highest position) if duplicates exist; caller can use entry_id for exact targeting
        sqlx::query(
            "DELETE FROM playlist_tracks WHERE id = (
                 SELECT id FROM playlist_tracks
                 WHERE playlist_id = ? AND track_id = ?
                 ORDER BY position DESC LIMIT 1
             )",
        )
        .bind(&pid_str)
        .bind(&target_str)
        .execute(&mut *tx)
        .await?
        .rows_affected()
    };

    if removed == 0 {
        tx.commit().await?;
        return Ok((false, current));
    }

    // Re-compact contiguous positions via two-phase shift to avoid UNIQUE(playlist_id, position) collisions
    let remaining: Vec<String> = sqlx::query_scalar(
        "SELECT id FROM playlist_tracks WHERE playlist_id = ? ORDER BY position ASC, added_at ASC",
    )
    .bind(&pid_str)
    .fetch_all(&mut *tx)
    .await?;

    sqlx::query(
        "UPDATE playlist_tracks SET position = -(position + 1000000) WHERE playlist_id = ?",
    )
    .bind(&pid_str)
    .execute(&mut *tx)
    .await?;

    for (pos, eid) in remaining.iter().enumerate() {
        sqlx::query("UPDATE playlist_tracks SET position = ? WHERE id = ?")
            .bind(pos as i64)
            .bind(eid)
            .execute(&mut *tx)
            .await?;
    }

    let now = Utc::now().to_rfc3339();
    let next_ver = current + 1;
    let affected = sqlx::query(
        "UPDATE playlists SET track_count = ?, updated_at = ?, version = ?
         WHERE id = ? AND version = ?",
    )
    .bind(remaining.len() as i64)
    .bind(&now)
    .bind(next_ver)
    .bind(&pid_str)
    .bind(current)
    .execute(&mut *tx)
    .await?
    .rows_affected();

    if affected == 0 {
        return Err(PlaylistCasError::VersionConflict {
            expected: current,
            actual: current + 1,
        });
    }

    crate::record_change_tx(
        &mut tx,
        "playlist",
        &pid_str,
        "remove_track",
        Some(&target_str),
    )
    .await?;
    tx.commit().await?;
    Ok((true, next_ver))
}

pub async fn list_playlists_paged_sql(
    pool: &SqlitePool,
    limit: i64,
    offset: i64,
    allowed_ids: Option<&[String]>,
) -> Result<(Vec<(Playlist, i64)>, i64), DbError> {
    let mut tx = pool.begin().await?;
    let all_rows = sqlx::query(
        "SELECT id, name, description, track_count, share_code, is_public, created_at, updated_at, version
         FROM playlists
         ORDER BY updated_at DESC, id ASC",
    )
    .fetch_all(&mut *tx)
    .await?;
    tx.commit().await?;

    let filtered: Vec<(Playlist, i64)> = all_rows
        .into_iter()
        .filter_map(|r| {
            let id_str: String = r.get("id");
            if let Some(allow) = allowed_ids {
                if !allow.iter().any(|a| a == &id_str) {
                    return None;
                }
            }
            let id = Uuid::parse_str(&id_str).ok()?;
            let pl = Playlist {
                id,
                name: r.get("name"),
                description: r.get("description"),
                track_count: r.get("track_count"),
                share_code: r.get("share_code"),
                is_public: r.get::<i64, _>("is_public") != 0,
                created_at: chrono::DateTime::parse_from_rfc3339(&r.get::<String, _>("created_at"))
                    .map(|d| d.with_timezone(&Utc))
                    .unwrap_or_else(|_| Utc::now()),
                updated_at: chrono::DateTime::parse_from_rfc3339(&r.get::<String, _>("updated_at"))
                    .map(|d| d.with_timezone(&Utc))
                    .unwrap_or_else(|_| Utc::now()),
            };
            let ver: i64 = r.get("version");
            Some((pl, ver))
        })
        .collect();

    let total = filtered.len() as i64;
    let page: Vec<(Playlist, i64)> = filtered
        .into_iter()
        .skip(offset.max(0) as usize)
        .take(limit.clamp(1, 500) as usize)
        .collect();
    Ok((page, total))
}

pub async fn get_playlist_tracks_paged(
    pool: &SqlitePool,
    playlist_id: &Uuid,
    limit: i64,
    offset: i64,
) -> Result<(Vec<(PlaylistTrack, Track)>, i64), DbError> {
    let pid_str = playlist_id.to_string();
    let mut tx = pool.begin().await?;
    let total: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM playlist_tracks pt JOIN tracks t ON pt.track_id = t.id WHERE pt.playlist_id = ?",
    )
    .bind(&pid_str)
    .fetch_one(&mut *tx)
    .await?;

    let rows = sqlx::query(
        "SELECT pt.id as pt_id, pt.playlist_id, pt.track_id, pt.position, pt.added_at,
                t.id, t.title, t.artist, t.album, t.album_artist, t.duration_ms, t.file_path,
                t.format, t.sample_rate, t.bit_depth, t.channels, t.artwork_id, t.genre, t.year,
                t.track_number, t.disc_number, t.content_hash, t.starred, t.rating, t.starred_at,
                t.replaygain_track_gain, t.replaygain_track_peak, t.created_at, t.updated_at
         FROM playlist_tracks pt
         JOIN tracks t ON pt.track_id = t.id
         WHERE pt.playlist_id = ?
         ORDER BY pt.position ASC, pt.added_at ASC, pt.id ASC
         LIMIT ? OFFSET ?",
    )
    .bind(&pid_str)
    .bind(limit.clamp(1, 500))
    .bind(offset.max(0))
    .fetch_all(&mut *tx)
    .await?;
    tx.commit().await?;

    let mut out = Vec::with_capacity(rows.len());
    for row in &rows {
        let pt = PlaylistTrack {
            id: Uuid::parse_str(&row.get::<String, _>("pt_id")).unwrap_or_else(|_| Uuid::new_v4()),
            playlist_id: *playlist_id,
            track_id: Uuid::parse_str(&row.get::<String, _>("track_id"))
                .unwrap_or_else(|_| Uuid::nil()),
            position: row.get("position"),
            added_at: chrono::DateTime::parse_from_rfc3339(&row.get::<String, _>("added_at"))
                .map(|d| d.with_timezone(&Utc))
                .unwrap_or_else(|_| Utc::now()),
        };
        let track = row_to_track(row);
        out.push((pt, track));
    }
    Ok((out, total))
}

// ── R3-A03 / A04 / A05: Transactional AirCat Push Admission, Chunks & Journal ─

#[derive(Debug)]
pub enum AirCatPushAdmitError {
    GlobalQuotaExceeded { active_bytes: u64, quota_bytes: u64 },
    PrincipalQuotaExceeded { active_bytes: u64, quota_bytes: u64 },
    TooManyActiveSessions { active: i64, max: i64 },
    Db(DbError),
}

impl From<DbError> for AirCatPushAdmitError {
    fn from(e: DbError) -> Self {
        Self::Db(e)
    }
}

impl From<sqlx::Error> for AirCatPushAdmitError {
    fn from(e: sqlx::Error) -> Self {
        Self::Db(DbError::Sqlx(e))
    }
}

#[allow(clippy::too_many_arguments)]
pub async fn admit_aircat_push_session_atomic(
    pool: &SqlitePool,
    rec: &AircatPushSessionRecord,
    destination_root_id: &str,
    grant_revision: i64,
    batch_id: Option<&str>,
    manifest_digest: Option<&str>,
    principal_quota_bytes: u64,
    global_quota_bytes: u64,
    max_active_sessions_per_principal: i64,
) -> Result<(), AirCatPushAdmitError> {
    let mut tx = pool.begin_with("BEGIN IMMEDIATE").await?;

    let global_active: i64 = sqlx::query_scalar(
        "SELECT COALESCE(SUM(declared_size_bytes), 0)
         FROM aircat_push_sessions
         WHERE state IN ('PROPOSED', 'ADMITTED', 'RECEIVING', 'VERIFIED', 'COMMITTING', 'IMPORT_PENDING')",
    )
    .fetch_one(&mut *tx)
    .await?;

    let declared = u64::try_from(rec.declared_size_bytes).unwrap_or(u64::MAX);
    let global_u64 = u64::try_from(global_active.max(0)).unwrap_or(u64::MAX);
    if global_u64.saturating_add(declared) > global_quota_bytes {
        return Err(AirCatPushAdmitError::GlobalQuotaExceeded {
            active_bytes: global_u64,
            quota_bytes: global_quota_bytes,
        });
    }

    let principal_row = sqlx::query(
        "SELECT COALESCE(SUM(declared_size_bytes), 0) as bytes, COUNT(*) as cnt
         FROM aircat_push_sessions
         WHERE owner_principal_id = ?
           AND state IN ('PROPOSED', 'ADMITTED', 'RECEIVING', 'VERIFIED', 'COMMITTING', 'IMPORT_PENDING')",
    )
    .bind(&rec.owner_principal_id)
    .fetch_one(&mut *tx)
    .await?;

    let principal_bytes =
        u64::try_from(principal_row.get::<i64, _>("bytes").max(0)).unwrap_or(u64::MAX);
    let principal_cnt: i64 = principal_row.get("cnt");

    if principal_cnt >= max_active_sessions_per_principal {
        return Err(AirCatPushAdmitError::TooManyActiveSessions {
            active: principal_cnt,
            max: max_active_sessions_per_principal,
        });
    }
    if principal_bytes.saturating_add(declared) > principal_quota_bytes {
        return Err(AirCatPushAdmitError::PrincipalQuotaExceeded {
            active_bytes: principal_bytes,
            quota_bytes: principal_quota_bytes,
        });
    }

    sqlx::query(
        "INSERT INTO aircat_push_sessions (
            session_id, owner_principal_id, owner_auth_kind, state, filename, safe_filename,
            declared_size_bytes, received_bytes, expected_sha256, computed_sha256,
            staging_rel_path, published_track_id, duplicate_of_track_id, error_code,
            error_message, created_at, updated_at, expires_at,
            destination_root_id, grant_revision, batch_id, manifest_digest, index_state, receipt_id
         ) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, 'NONE', NULL)",
    )
    .bind(&rec.session_id)
    .bind(&rec.owner_principal_id)
    .bind(&rec.owner_auth_kind)
    .bind(&rec.state)
    .bind(&rec.filename)
    .bind(&rec.safe_filename)
    .bind(rec.declared_size_bytes)
    .bind(rec.received_bytes)
    .bind(&rec.expected_sha256)
    .bind(&rec.computed_sha256)
    .bind(&rec.staging_rel_path)
    .bind(&rec.published_track_id)
    .bind(&rec.duplicate_of_track_id)
    .bind(&rec.error_code)
    .bind(&rec.error_message)
    .bind(&rec.created_at)
    .bind(&rec.updated_at)
    .bind(&rec.expires_at)
    .bind(destination_root_id)
    .bind(grant_revision)
    .bind(batch_id)
    .bind(manifest_digest)
    .execute(&mut *tx)
    .await?;

    tx.commit().await?;
    Ok(())
}

#[allow(clippy::too_many_arguments)]
pub async fn transition_aircat_push_state_cas(
    pool: &SqlitePool,
    session_id: &str,
    allowed_from_states: &[&str],
    new_state: &str,
    received_bytes: i64,
    computed_sha256: Option<&str>,
    published_track_id: Option<&str>,
    error_code: Option<&str>,
    error_message: Option<&str>,
    index_state: Option<&str>,
    receipt_id: Option<&str>,
) -> Result<bool, DbError> {
    if allowed_from_states.is_empty() {
        return Ok(false);
    }
    let now = Utc::now().to_rfc3339();
    let placeholders = vec!["?"; allowed_from_states.len()].join(", ");
    let sql = format!(
        "UPDATE aircat_push_sessions
         SET state = ?,
             received_bytes = ?,
             computed_sha256 = COALESCE(?, computed_sha256),
             published_track_id = COALESCE(?, published_track_id),
             error_code = ?,
             error_message = ?,
             index_state = COALESCE(?, index_state),
             receipt_id = COALESCE(?, receipt_id),
             updated_at = ?
         WHERE session_id = ? AND state IN ({placeholders})"
    );
    let mut tx = pool.begin_with("BEGIN IMMEDIATE").await?;
    let mut q = sqlx::query(&sql)
        .bind(new_state)
        .bind(received_bytes)
        .bind(computed_sha256)
        .bind(published_track_id)
        .bind(error_code)
        .bind(error_message)
        .bind(index_state)
        .bind(receipt_id)
        .bind(&now)
        .bind(session_id);
    for st in allowed_from_states {
        q = q.bind(*st);
    }
    let affected = q.execute(&mut *tx).await?.rows_affected();
    tx.commit().await?;
    Ok(affected == 1)
}

#[derive(Debug, Clone)]
pub struct AirCatPushSessionExt {
    pub destination_root_id: String,
    pub grant_revision: i64,
    pub batch_id: Option<String>,
    pub manifest_digest: Option<String>,
    pub index_state: String,
    pub receipt_id: Option<String>,
}

pub async fn get_aircat_push_session_ext(
    pool: &SqlitePool,
    session_id: &str,
) -> Result<Option<AirCatPushSessionExt>, DbError> {
    let row = sqlx::query(
        "SELECT COALESCE(destination_root_id, 'default') as destination_root_id,
                COALESCE(grant_revision, 0) as grant_revision,
                batch_id, manifest_digest,
                COALESCE(index_state, 'NONE') as index_state,
                receipt_id
         FROM aircat_push_sessions WHERE session_id = ?",
    )
    .bind(session_id)
    .fetch_optional(pool)
    .await?;

    Ok(row.map(|r| AirCatPushSessionExt {
        destination_root_id: r.get("destination_root_id"),
        grant_revision: r.get("grant_revision"),
        batch_id: r.get("batch_id"),
        manifest_digest: r.get("manifest_digest"),
        index_state: r.get("index_state"),
        receipt_id: r.get("receipt_id"),
    }))
}

pub async fn update_aircat_push_destination_root(
    pool: &SqlitePool,
    session_id: &str,
    destination_root_id: &str,
) -> Result<(), DbError> {
    let now = Utc::now().to_rfc3339();
    sqlx::query(
        "UPDATE aircat_push_sessions SET destination_root_id = ?, updated_at = ? WHERE session_id = ?",
    )
    .bind(destination_root_id)
    .bind(&now)
    .bind(session_id)
    .execute(pool)
    .await?;
    Ok(())
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AirCatChunkRecordOutcome {
    Recorded { total_received_bytes: i64 },
    Idempotent { total_received_bytes: i64 },
    Conflict,
    OverlapConflict,
}

pub async fn record_aircat_push_chunk_atomic(
    pool: &SqlitePool,
    session_id: &str,
    offset: i64,
    len: i64,
    chunk_sha256: &str,
) -> Result<AirCatChunkRecordOutcome, DbError> {
    let now = Utc::now().to_rfc3339();
    let end = offset.saturating_add(len);
    let mut tx = pool.begin_with("BEGIN IMMEDIATE").await?;

    let existing = sqlx::query(
        "SELECT chunk_len, chunk_sha256 FROM aircat_push_chunks
         WHERE session_id = ? AND chunk_offset = ?",
    )
    .bind(session_id)
    .bind(offset)
    .fetch_optional(&mut *tx)
    .await?;

    if let Some(row) = existing {
        let ex_len: i64 = row.get("chunk_len");
        let ex_sha: String = row.get("chunk_sha256");
        let total: i64 = sqlx::query_scalar(
            "SELECT COALESCE(SUM(chunk_len), 0) FROM aircat_push_chunks WHERE session_id = ?",
        )
        .bind(session_id)
        .fetch_one(&mut *tx)
        .await?;
        tx.commit().await?;
        if ex_len == len && ex_sha.eq_ignore_ascii_case(chunk_sha256) {
            return Ok(AirCatChunkRecordOutcome::Idempotent {
                total_received_bytes: total,
            });
        }
        return Ok(AirCatChunkRecordOutcome::Conflict);
    }

    // Reject partial overlap with any existing recorded chunk
    let overlaps: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM aircat_push_chunks
         WHERE session_id = ?
           AND chunk_offset < ?
           AND (chunk_offset + chunk_len) > ?",
    )
    .bind(session_id)
    .bind(end)
    .bind(offset)
    .fetch_one(&mut *tx)
    .await?;

    if overlaps > 0 {
        tx.commit().await?;
        return Ok(AirCatChunkRecordOutcome::OverlapConflict);
    }

    sqlx::query(
        "INSERT INTO aircat_push_chunks (session_id, chunk_offset, chunk_len, chunk_sha256, received_at)
         VALUES (?, ?, ?, ?, ?)",
    )
    .bind(session_id)
    .bind(offset)
    .bind(len)
    .bind(chunk_sha256)
    .bind(&now)
    .execute(&mut *tx)
    .await?;

    let total: i64 = sqlx::query_scalar(
        "SELECT COALESCE(SUM(chunk_len), 0) FROM aircat_push_chunks WHERE session_id = ?",
    )
    .bind(session_id)
    .fetch_one(&mut *tx)
    .await?;

    sqlx::query(
        "UPDATE aircat_push_sessions SET received_bytes = ?, updated_at = ? WHERE session_id = ?",
    )
    .bind(total)
    .bind(&now)
    .bind(session_id)
    .execute(&mut *tx)
    .await?;

    tx.commit().await?;
    Ok(AirCatChunkRecordOutcome::Recorded {
        total_received_bytes: total,
    })
}

#[derive(Debug, Clone)]
pub struct AirCatPushChunkRecord {
    pub chunk_offset: i64,
    pub chunk_len: i64,
    pub chunk_sha256: String,
}

pub async fn list_aircat_push_chunks(
    pool: &SqlitePool,
    session_id: &str,
) -> Result<Vec<AirCatPushChunkRecord>, DbError> {
    let rows = sqlx::query(
        "SELECT chunk_offset, chunk_len, chunk_sha256
         FROM aircat_push_chunks
         WHERE session_id = ?
         ORDER BY chunk_offset ASC",
    )
    .bind(session_id)
    .fetch_all(pool)
    .await?;
    Ok(rows
        .into_iter()
        .map(|r| AirCatPushChunkRecord {
            chunk_offset: r.get("chunk_offset"),
            chunk_len: r.get("chunk_len"),
            chunk_sha256: r.get("chunk_sha256"),
        })
        .collect())
}

#[derive(Debug, Clone)]
pub struct AirCatPushJournalRecord {
    pub session_id: String,
    pub destination_root_id: String,
    pub staging_path: String,
    pub temp_dest_path: Option<String>,
    pub final_dest_path: Option<String>,
    pub expected_sha256: String,
    pub expected_size_bytes: i64,
    pub owner_principal_id: String,
    pub grant_revision: i64,
    pub phase: String,
    pub track_id: Option<String>,
    pub error_code: Option<String>,
    pub error_message: Option<String>,
    pub created_at: String,
    pub updated_at: String,
}

pub async fn upsert_aircat_push_journal(
    pool: &SqlitePool,
    rec: &AirCatPushJournalRecord,
) -> Result<(), DbError> {
    let now = Utc::now().to_rfc3339();
    sqlx::query(
        "INSERT INTO aircat_push_journal (
            session_id, destination_root_id, staging_path, temp_dest_path, final_dest_path,
            expected_sha256, expected_size_bytes, owner_principal_id, grant_revision,
            phase, track_id, error_code, error_message, created_at, updated_at
         ) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)
         ON CONFLICT(session_id) DO UPDATE SET
            destination_root_id = excluded.destination_root_id,
            temp_dest_path = COALESCE(excluded.temp_dest_path, aircat_push_journal.temp_dest_path),
            final_dest_path = COALESCE(excluded.final_dest_path, aircat_push_journal.final_dest_path),
            phase = excluded.phase,
            track_id = COALESCE(excluded.track_id, aircat_push_journal.track_id),
            error_code = excluded.error_code,
            error_message = excluded.error_message,
            updated_at = excluded.updated_at",
    )
    .bind(&rec.session_id)
    .bind(&rec.destination_root_id)
    .bind(&rec.staging_path)
    .bind(&rec.temp_dest_path)
    .bind(&rec.final_dest_path)
    .bind(&rec.expected_sha256)
    .bind(rec.expected_size_bytes)
    .bind(&rec.owner_principal_id)
    .bind(rec.grant_revision)
    .bind(&rec.phase)
    .bind(&rec.track_id)
    .bind(&rec.error_code)
    .bind(&rec.error_message)
    .bind(&rec.created_at)
    .bind(&now)
    .execute(pool)
    .await?;
    Ok(())
}

pub async fn get_aircat_push_journal(
    pool: &SqlitePool,
    session_id: &str,
) -> Result<Option<AirCatPushJournalRecord>, DbError> {
    let row = sqlx::query(
        "SELECT session_id, destination_root_id, staging_path, temp_dest_path, final_dest_path,
                expected_sha256, expected_size_bytes, owner_principal_id, grant_revision,
                phase, track_id, error_code, error_message, created_at, updated_at
         FROM aircat_push_journal WHERE session_id = ?",
    )
    .bind(session_id)
    .fetch_optional(pool)
    .await?;
    Ok(row.map(|r| AirCatPushJournalRecord {
        session_id: r.get("session_id"),
        destination_root_id: r.get("destination_root_id"),
        staging_path: r.get("staging_path"),
        temp_dest_path: r.get("temp_dest_path"),
        final_dest_path: r.get("final_dest_path"),
        expected_sha256: r.get("expected_sha256"),
        expected_size_bytes: r.get("expected_size_bytes"),
        owner_principal_id: r.get("owner_principal_id"),
        grant_revision: r.get("grant_revision"),
        phase: r.get("phase"),
        track_id: r.get("track_id"),
        error_code: r.get("error_code"),
        error_message: r.get("error_message"),
        created_at: r.get("created_at"),
        updated_at: r.get("updated_at"),
    }))
}

pub async fn list_incomplete_aircat_push_journals(
    pool: &SqlitePool,
    limit: i64,
) -> Result<Vec<AirCatPushJournalRecord>, DbError> {
    let rows = sqlx::query(
        "SELECT session_id, destination_root_id, staging_path, temp_dest_path, final_dest_path,
                expected_sha256, expected_size_bytes, owner_principal_id, grant_revision,
                phase, track_id, error_code, error_message, created_at, updated_at
         FROM aircat_push_journal
         WHERE phase IN ('INTENT', 'PUBLISHED_FILE', 'INDEX_PENDING')
         ORDER BY updated_at ASC LIMIT ?",
    )
    .bind(limit.clamp(1, 500))
    .fetch_all(pool)
    .await?;
    Ok(rows
        .into_iter()
        .map(|r| AirCatPushJournalRecord {
            session_id: r.get("session_id"),
            destination_root_id: r.get("destination_root_id"),
            staging_path: r.get("staging_path"),
            temp_dest_path: r.get("temp_dest_path"),
            final_dest_path: r.get("final_dest_path"),
            expected_sha256: r.get("expected_sha256"),
            expected_size_bytes: r.get("expected_size_bytes"),
            owner_principal_id: r.get("owner_principal_id"),
            grant_revision: r.get("grant_revision"),
            phase: r.get("phase"),
            track_id: r.get("track_id"),
            error_code: r.get("error_code"),
            error_message: r.get("error_message"),
            created_at: r.get("created_at"),
            updated_at: r.get("updated_at"),
        })
        .collect())
}

/// Atomically indexes a newly published AirCat Push track (rejecting path collision against any
/// different content hash), updates the catalog album projection, marks the journal `INDEXED`,
/// and persists the `PUBLISHED` session receipt in ONE SQLite `BEGIN IMMEDIATE` transaction.
pub async fn index_published_aircat_track_atomic(
    pool: &SqlitePool,
    session_id: &str,
    track: &Track,
    receipt_id: &str,
) -> Result<Uuid, DbError> {
    let now = Utc::now().to_rfc3339();
    let mut tx = pool.begin_with("BEGIN IMMEDIATE").await?;

    // Never overwrite an existing track at the same file_path with a different content hash
    let existing_by_path: Option<(String, Option<String>)> =
        sqlx::query_as("SELECT id, content_hash FROM tracks WHERE file_path = ?")
            .bind(&track.file_path)
            .fetch_optional(&mut *tx)
            .await?;

    let final_track_id = if let Some((existing_id, existing_hash)) = existing_by_path {
        if existing_hash.as_deref() != track.content_hash.as_deref() {
            return Err(DbError::Sqlx(sqlx::Error::Protocol(
                "REFUSING_TRACK_PATH_OVERWRITE_DIFFERENT_HASH".to_string(),
            )));
        }
        Uuid::parse_str(&existing_id).unwrap_or(track.id)
    } else {
        // TC02 / R6-E01: Resolve legitimate cross-root PK collision (two distinct roots with same
        // relative path) by assigning a unique persisted UUID instead of failing AirCat publication.
        let mut resolved_track_id = track.id;
        for attempt in 0..8 {
            let cand_str = resolved_track_id.to_string();
            let existing_path_for_id: Option<String> =
                sqlx::query_scalar("SELECT file_path FROM tracks WHERE id = ?")
                    .bind(&cand_str)
                    .fetch_optional(&mut *tx)
                    .await?;
            match existing_path_for_id {
                None => break,
                Some(other_path) if other_path == track.file_path => break,
                Some(_) => {
                    if attempt == 7 {
                        return Err(DbError::InvalidData(format!(
                            "REFUSING_TRACK_ID_COLLISION: unable to allocate unique track_id for {}",
                            track.file_path
                        )));
                    }
                    resolved_track_id = Uuid::new_v4();
                }
            }
        }
        let (album_id, legacy_alias_id, release_key, album_title, album_artist_eff) =
            compute_album_release_key_and_ids(
                track.album.as_deref(),
                track.album_artist.as_deref(),
                track.artist.as_deref(),
                track.year,
            );
        sqlx::query(
            "INSERT INTO tracks (
                id, title, artist, album, album_artist, duration_ms, file_path, format,
                sample_rate, bit_depth, channels, artwork_id, genre, year, track_number,
                disc_number, content_hash, file_size, file_mtime_ns, created_at, updated_at, album_id
             ) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
        )
        .bind(resolved_track_id.to_string())
        .bind(&track.title)
        .bind(&track.artist)
        .bind(&track.album)
        .bind(&track.album_artist)
        .bind(track.duration_ms.map(|v| v as i64))
        .bind(&track.file_path)
        .bind(track.format.as_str())
        .bind(track.sample_rate.map(|v| v as i64))
        .bind(track.bit_depth.map(|v| v as i64))
        .bind(track.channels.map(|v| v as i64))
        .bind(track.artwork_id)
        .bind(&track.genre)
        .bind(track.year)
        .bind(track.track_number.map(|v| v as i64))
        .bind(track.disc_number.map(|v| v as i64))
        .bind(&track.content_hash)
        .bind(track.file_size.map(|v| v as i64))
        .bind(track.file_mtime_ns)
        .bind(track.created_at.to_rfc3339())
        .bind(track.updated_at.to_rfc3339())
        .bind(&album_id)
        .execute(&mut *tx)
        .await?;

        upsert_album_projection_row_in_tx(
            &mut tx,
            &album_id,
            &legacy_alias_id,
            &release_key,
            &album_title,
            &album_artist_eff,
            &now,
        )
        .await?;

        resolved_track_id
    };

    let track_id_str = final_track_id.to_string();
    crate::record_change_tx(&mut tx, "track", &track_id_str, "upsert", None).await?;
    sqlx::query(
        "UPDATE aircat_push_journal
         SET phase = 'INDEXED', track_id = ?, error_code = NULL, error_message = NULL, updated_at = ?
         WHERE session_id = ?",
    )
    .bind(&track_id_str)
    .bind(&now)
    .bind(session_id)
    .execute(&mut *tx)
    .await?;

    sqlx::query(
        "UPDATE aircat_push_sessions
         SET state = 'PUBLISHED',
             index_state = 'INDEXED',
             published_track_id = ?,
             receipt_id = ?,
             error_code = NULL,
             error_message = NULL,
             updated_at = ?
         WHERE session_id = ?",
    )
    .bind(&track_id_str)
    .bind(receipt_id)
    .bind(&now)
    .bind(session_id)
    .execute(&mut *tx)
    .await?;

    tx.commit().await?;
    Ok(final_track_id)
}

pub async fn mark_expired_aircat_push_sessions(pool: &SqlitePool) -> Result<Vec<String>, DbError> {
    let now = Utc::now().to_rfc3339();
    let mut tx = pool.begin_with("BEGIN IMMEDIATE").await?;
    let expired: Vec<String> = sqlx::query_scalar(
        "SELECT session_id FROM aircat_push_sessions
         WHERE state IN ('PROPOSED', 'ADMITTED', 'RECEIVING') AND expires_at <= ?",
    )
    .bind(&now)
    .fetch_all(&mut *tx)
    .await?;

    for sid in &expired {
        sqlx::query(
            "UPDATE aircat_push_sessions
             SET state = 'EXPIRED', error_code = 'SESSION_EXPIRED', error_message = 'push session expired', updated_at = ?
             WHERE session_id = ?",
        )
        .bind(&now)
        .bind(sid)
        .execute(&mut *tx)
        .await?;
    }
    tx.commit().await?;
    Ok(expired)
}

// ── R3-B01 / B03: Global Hub Policies, CAS Grants & Atomic Approval ───────────

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct GlobalHubPolicies {
    pub remote_control_enabled: bool,
    pub remote_catalog_enabled: bool,
    pub aircat_pull_enabled: bool,
    pub aircat_push_enabled: bool,
    pub sync_delegation_enabled: bool,
    pub safe_settings_delegation_enabled: bool,
    pub fresh_pin_default_profile: String,
    pub updated_at: String,
    pub updated_by: String,
}

pub async fn get_global_hub_policies(pool: &SqlitePool) -> Result<GlobalHubPolicies, DbError> {
    let row = sqlx::query(
        "SELECT remote_control_enabled, remote_catalog_enabled, aircat_pull_enabled,
                aircat_push_enabled, sync_delegation_enabled, safe_settings_delegation_enabled,
                fresh_pin_default_profile, updated_at, updated_by
         FROM global_hub_policies WHERE id = 1",
    )
    .fetch_one(pool)
    .await?;
    Ok(GlobalHubPolicies {
        remote_control_enabled: row.get::<i64, _>("remote_control_enabled") != 0,
        remote_catalog_enabled: row.get::<i64, _>("remote_catalog_enabled") != 0,
        aircat_pull_enabled: row.get::<i64, _>("aircat_pull_enabled") != 0,
        aircat_push_enabled: row.get::<i64, _>("aircat_push_enabled") != 0,
        sync_delegation_enabled: row.get::<i64, _>("sync_delegation_enabled") != 0,
        safe_settings_delegation_enabled: row.get::<i64, _>("safe_settings_delegation_enabled")
            != 0,
        fresh_pin_default_profile: row.get("fresh_pin_default_profile"),
        updated_at: row.get("updated_at"),
        updated_by: row.get("updated_by"),
    })
}

pub async fn update_global_hub_policies(
    pool: &SqlitePool,
    policies: &GlobalHubPolicies,
    actor_id: &str,
) -> Result<GlobalHubPolicies, DbError> {
    let now = Utc::now().to_rfc3339();
    sqlx::query(
        "UPDATE global_hub_policies
         SET remote_control_enabled = ?,
             remote_catalog_enabled = ?,
             aircat_pull_enabled = ?,
             aircat_push_enabled = ?,
             sync_delegation_enabled = ?,
             safe_settings_delegation_enabled = ?,
             fresh_pin_default_profile = ?,
             updated_at = ?,
             updated_by = ?
         WHERE id = 1",
    )
    .bind(i64::from(policies.remote_control_enabled))
    .bind(i64::from(policies.remote_catalog_enabled))
    .bind(i64::from(policies.aircat_pull_enabled))
    .bind(i64::from(policies.aircat_push_enabled))
    .bind(i64::from(policies.sync_delegation_enabled))
    .bind(i64::from(policies.safe_settings_delegation_enabled))
    .bind(&policies.fresh_pin_default_profile)
    .bind(&now)
    .bind(actor_id)
    .execute(pool)
    .await?;
    get_global_hub_policies(pool).await
}

#[derive(Debug)]
pub enum GrantCasError {
    RevisionConflict { expected: i64, actual: i64 },
    RequestNotFound,
    RequestNotPending,
    RequestExpired,
    Db(DbError),
}

impl From<DbError> for GrantCasError {
    fn from(e: DbError) -> Self {
        Self::Db(e)
    }
}

impl From<sqlx::Error> for GrantCasError {
    fn from(e: sqlx::Error) -> Self {
        Self::Db(DbError::Sqlx(e))
    }
}

pub async fn upsert_device_access_grant_cas(
    pool: &SqlitePool,
    input: &UpsertDeviceAccessGrantInput,
    expected_revision: Option<i64>,
) -> Result<DeviceAccessGrantRecord, GrantCasError> {
    let now = Utc::now().to_rfc3339();
    let mut tx = pool.begin_with("BEGIN IMMEDIATE").await?;

    let existing_rev: Option<i64> = sqlx::query_scalar(
        "SELECT grant_revision FROM device_access_grants WHERE principal_id = ?",
    )
    .bind(&input.principal_id)
    .fetch_optional(&mut *tx)
    .await?;

    let actual_rev = existing_rev.unwrap_or(0);
    if let Some(exp) = expected_revision {
        if exp != actual_rev {
            return Err(GrantCasError::RevisionConflict {
                expected: exp,
                actual: actual_rev,
            });
        }
    }

    let new_rev = actual_rev + 1;
    let action = if existing_rev.is_some() {
        "grant_updated"
    } else {
        "grant_created"
    };

    if existing_rev.is_some() {
        sqlx::query(
            "UPDATE device_access_grants
             SET server_identity = ?,
                 auth_kind = ?,
                 grant_revision = ?,
                 scopes_json = ?,
                 resources_json = ?,
                 preset_profile = ?,
                 issued_by = ?,
                 updated_at = ?,
                 expires_at = ?,
                 revoked_at = NULL,
                 revocation_reason = NULL
             WHERE principal_id = ? AND grant_revision = ?",
        )
        .bind(&input.server_identity)
        .bind(&input.auth_kind)
        .bind(new_rev)
        .bind(&input.scopes_json)
        .bind(&input.resources_json)
        .bind(&input.preset_profile)
        .bind(&input.issued_by)
        .bind(&now)
        .bind(&input.expires_at)
        .bind(&input.principal_id)
        .bind(actual_rev)
        .execute(&mut *tx)
        .await?;
    } else {
        sqlx::query(
            "INSERT INTO device_access_grants (
                principal_id, server_identity, auth_kind, grant_revision, scopes_json,
                resources_json, preset_profile, issued_by, created_at, updated_at,
                expires_at, revoked_at, revocation_reason
             ) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, NULL, NULL)",
        )
        .bind(&input.principal_id)
        .bind(&input.server_identity)
        .bind(&input.auth_kind)
        .bind(new_rev)
        .bind(&input.scopes_json)
        .bind(&input.resources_json)
        .bind(&input.preset_profile)
        .bind(&input.issued_by)
        .bind(&now)
        .bind(&now)
        .bind(&input.expires_at)
        .execute(&mut *tx)
        .await?;
    }

    sqlx::query(
        "INSERT INTO device_access_audit (
            id, principal_id, actor_id, action, grant_revision, scopes_json, details_json, created_at
         ) VALUES (?, ?, ?, ?, ?, ?, ?, ?)",
    )
    .bind(Uuid::new_v4().to_string())
    .bind(&input.principal_id)
    .bind(&input.issued_by)
    .bind(action)
    .bind(new_rev)
    .bind(&input.scopes_json)
    .bind(&input.audit_details_json)
    .bind(&now)
    .execute(&mut *tx)
    .await?;

    let row = sqlx::query(
        "SELECT principal_id, server_identity, auth_kind, grant_revision, scopes_json,
                resources_json, preset_profile, issued_by, created_at, updated_at,
                expires_at, revoked_at, revocation_reason
         FROM device_access_grants
         WHERE principal_id = ?",
    )
    .bind(&input.principal_id)
    .fetch_one(&mut *tx)
    .await?;

    tx.commit().await?;
    Ok(row_to_device_access_grant(&row))
}

#[allow(clippy::too_many_arguments)]
pub async fn revoke_device_access_grant_cas(
    pool: &SqlitePool,
    principal_id: &str,
    server_identity: &str,
    auth_kind: &str,
    actor_id: &str,
    reason: Option<&str>,
    expected_revision: Option<i64>,
) -> Result<DeviceAccessGrantRecord, GrantCasError> {
    let now = Utc::now().to_rfc3339();
    let reason_clean = reason
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|s| s.chars().take(240).collect::<String>());
    let mut tx = pool.begin_with("BEGIN IMMEDIATE").await?;

    let existing_rev: Option<i64> = sqlx::query_scalar(
        "SELECT grant_revision FROM device_access_grants WHERE principal_id = ?",
    )
    .bind(principal_id)
    .fetch_optional(&mut *tx)
    .await?;

    let actual_rev = existing_rev.unwrap_or(0);
    if let Some(exp) = expected_revision {
        if exp != actual_rev {
            return Err(GrantCasError::RevisionConflict {
                expected: exp,
                actual: actual_rev,
            });
        }
    }

    let new_rev = actual_rev + 1;
    if existing_rev.is_some() {
        sqlx::query(
            "UPDATE device_access_grants
             SET grant_revision = ?,
                 scopes_json = '[]',
                 preset_profile = NULL,
                 updated_at = ?,
                 revoked_at = ?,
                 revocation_reason = ?
             WHERE principal_id = ?",
        )
        .bind(new_rev)
        .bind(&now)
        .bind(&now)
        .bind(&reason_clean)
        .bind(principal_id)
        .execute(&mut *tx)
        .await?;
    } else {
        sqlx::query(
            "INSERT INTO device_access_grants (
                principal_id, server_identity, auth_kind, grant_revision, scopes_json,
                resources_json, preset_profile, issued_by, created_at, updated_at,
                expires_at, revoked_at, revocation_reason
             ) VALUES (?, ?, ?, ?, '[]', '{}', NULL, ?, ?, ?, NULL, ?, ?)",
        )
        .bind(principal_id)
        .bind(server_identity)
        .bind(auth_kind)
        .bind(new_rev)
        .bind(actor_id)
        .bind(&now)
        .bind(&now)
        .bind(&now)
        .bind(&reason_clean)
        .execute(&mut *tx)
        .await?;
    }

    let details_json = serde_json::json!({ "reason": reason_clean }).to_string();
    sqlx::query(
        "INSERT INTO device_access_audit (
            id, principal_id, actor_id, action, grant_revision, scopes_json, details_json, created_at
         ) VALUES (?, ?, ?, 'grant_revoked', ?, '[]', ?, ?)",
    )
    .bind(Uuid::new_v4().to_string())
    .bind(principal_id)
    .bind(actor_id)
    .bind(new_rev)
    .bind(&details_json)
    .bind(&now)
    .execute(&mut *tx)
    .await?;

    let row = sqlx::query(
        "SELECT principal_id, server_identity, auth_kind, grant_revision, scopes_json,
                resources_json, preset_profile, issued_by, created_at, updated_at,
                expires_at, revoked_at, revocation_reason
         FROM device_access_grants
         WHERE principal_id = ?",
    )
    .bind(principal_id)
    .fetch_one(&mut *tx)
    .await?;

    tx.commit().await?;
    Ok(row_to_device_access_grant(&row))
}

#[allow(clippy::too_many_arguments)]
pub async fn create_device_access_request_v2(
    pool: &SqlitePool,
    principal_id: &str,
    auth_kind: &str,
    requested_scopes_json: &str,
    requested_profile: Option<&str>,
    reason: Option<&str>,
    ttl_secs: i64,
    idempotency_key: Option<&str>,
) -> Result<(DeviceAccessRequestRecord, bool), DbError> {
    let now_dt = Utc::now();
    let now = now_dt.to_rfc3339();
    let expires_at = (now_dt + Duration::seconds(ttl_secs.clamp(60, 86_400 * 7))).to_rfc3339();
    let reason_clean = reason
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|s| s.chars().take(240).collect::<String>());

    let mut tx = pool.begin_with("BEGIN IMMEDIATE").await?;

    // Idempotent replay when same principal repeats same idempotency_key or same pending scopes
    if let Some(idem) = idempotency_key {
        let existing = sqlx::query(
            "SELECT request_id, principal_id, auth_kind, requested_scopes_json, requested_profile,
                    reason, status, created_at, resolved_at, resolved_by, resolution_note
             FROM device_access_requests
             WHERE principal_id = ? AND idempotency_key = ?
             ORDER BY created_at DESC LIMIT 1",
        )
        .bind(principal_id)
        .bind(idem)
        .fetch_optional(&mut *tx)
        .await?;
        if let Some(row) = existing {
            tx.commit().await?;
            return Ok((row_to_device_access_request(&row), true));
        }
    }

    // Check if an identical unexpired pending request already exists for this principal
    let identical_pending = sqlx::query(
        "SELECT request_id, principal_id, auth_kind, requested_scopes_json, requested_profile,
                reason, status, created_at, resolved_at, resolved_by, resolution_note
         FROM device_access_requests
         WHERE principal_id = ? AND status = 'pending'
           AND requested_scopes_json = ?
           AND (expires_at IS NULL OR expires_at > ?)
         ORDER BY created_at DESC LIMIT 1",
    )
    .bind(principal_id)
    .bind(requested_scopes_json)
    .bind(&now)
    .fetch_optional(&mut *tx)
    .await?;

    if let Some(row) = identical_pending {
        tx.commit().await?;
        return Ok((row_to_device_access_request(&row), true));
    }

    // Expire or supersede older pending requests from same principal
    sqlx::query(
        "UPDATE device_access_requests
         SET status = 'superseded', resolved_at = ?
         WHERE principal_id = ? AND status = 'pending'",
    )
    .bind(&now)
    .bind(principal_id)
    .execute(&mut *tx)
    .await?;

    let request_id = Uuid::new_v4().to_string();
    sqlx::query(
        "INSERT INTO device_access_requests (
            request_id, principal_id, auth_kind, requested_scopes_json, requested_profile,
            reason, status, created_at, expires_at, idempotency_key
         ) VALUES (?, ?, ?, ?, ?, ?, 'pending', ?, ?, ?)",
    )
    .bind(&request_id)
    .bind(principal_id)
    .bind(auth_kind)
    .bind(requested_scopes_json)
    .bind(requested_profile)
    .bind(&reason_clean)
    .bind(&now)
    .bind(&expires_at)
    .bind(idempotency_key)
    .execute(&mut *tx)
    .await?;

    let row = sqlx::query(
        "SELECT request_id, principal_id, auth_kind, requested_scopes_json, requested_profile,
                reason, status, created_at, resolved_at, resolved_by, resolution_note
         FROM device_access_requests WHERE request_id = ?",
    )
    .bind(&request_id)
    .fetch_one(&mut *tx)
    .await?;

    tx.commit().await?;
    Ok((row_to_device_access_request(&row), false))
}

/// Atomically approves a pending, unexpired access request and upserts the grant in ONE transaction.
#[allow(clippy::too_many_arguments)]
pub async fn approve_device_access_request_atomic(
    pool: &SqlitePool,
    request_id: &str,
    grant_input: &UpsertDeviceAccessGrantInput,
    resolution_status: &str,
    resolution_note: Option<&str>,
) -> Result<(DeviceAccessRequestRecord, DeviceAccessGrantRecord), GrantCasError> {
    let now = Utc::now().to_rfc3339();
    let note_clean = resolution_note
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|s| s.chars().take(240).collect::<String>());
    let mut tx = pool.begin_with("BEGIN IMMEDIATE").await?;

    let req_row =
        sqlx::query("SELECT status, expires_at FROM device_access_requests WHERE request_id = ?")
            .bind(request_id)
            .fetch_optional(&mut *tx)
            .await?;

    let Some(req_row) = req_row else {
        return Err(GrantCasError::RequestNotFound);
    };
    let status: String = req_row.get("status");
    let expires_at: Option<String> = req_row.get("expires_at");
    if status != "pending" {
        return Err(GrantCasError::RequestNotPending);
    }
    if let Some(ref exp) = expires_at {
        if chrono::DateTime::parse_from_rfc3339(exp)
            .map(|dt| dt.with_timezone(&Utc) <= Utc::now())
            .unwrap_or(true)
        {
            sqlx::query(
                "UPDATE device_access_requests SET status = 'expired', resolved_at = ? WHERE request_id = ?",
            )
            .bind(&now)
            .bind(request_id)
            .execute(&mut *tx)
            .await?;
            tx.commit().await?;
            return Err(GrantCasError::RequestExpired);
        }
    }

    let affected = sqlx::query(
        "UPDATE device_access_requests
         SET status = ?, resolved_at = ?, resolved_by = ?, resolution_note = ?
         WHERE request_id = ? AND status = 'pending'",
    )
    .bind(resolution_status)
    .bind(&now)
    .bind(&grant_input.issued_by)
    .bind(&note_clean)
    .bind(request_id)
    .execute(&mut *tx)
    .await?
    .rows_affected();
    if affected == 0 {
        return Err(GrantCasError::RequestNotPending);
    }

    let existing_rev: Option<i64> = sqlx::query_scalar(
        "SELECT grant_revision FROM device_access_grants WHERE principal_id = ?",
    )
    .bind(&grant_input.principal_id)
    .fetch_optional(&mut *tx)
    .await?;
    let new_rev = existing_rev.map(|r| r + 1).unwrap_or(1);

    if existing_rev.is_some() {
        sqlx::query(
            "UPDATE device_access_grants
             SET server_identity = ?,
                 auth_kind = ?,
                 grant_revision = ?,
                 scopes_json = ?,
                 resources_json = ?,
                 preset_profile = ?,
                 issued_by = ?,
                 updated_at = ?,
                 expires_at = ?,
                 revoked_at = NULL,
                 revocation_reason = NULL
             WHERE principal_id = ?",
        )
        .bind(&grant_input.server_identity)
        .bind(&grant_input.auth_kind)
        .bind(new_rev)
        .bind(&grant_input.scopes_json)
        .bind(&grant_input.resources_json)
        .bind(&grant_input.preset_profile)
        .bind(&grant_input.issued_by)
        .bind(&now)
        .bind(&grant_input.expires_at)
        .bind(&grant_input.principal_id)
        .execute(&mut *tx)
        .await?;
    } else {
        sqlx::query(
            "INSERT INTO device_access_grants (
                principal_id, server_identity, auth_kind, grant_revision, scopes_json,
                resources_json, preset_profile, issued_by, created_at, updated_at,
                expires_at, revoked_at, revocation_reason
             ) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, NULL, NULL)",
        )
        .bind(&grant_input.principal_id)
        .bind(&grant_input.server_identity)
        .bind(&grant_input.auth_kind)
        .bind(new_rev)
        .bind(&grant_input.scopes_json)
        .bind(&grant_input.resources_json)
        .bind(&grant_input.preset_profile)
        .bind(&grant_input.issued_by)
        .bind(&now)
        .bind(&now)
        .bind(&grant_input.expires_at)
        .execute(&mut *tx)
        .await?;
    }

    sqlx::query(
        "INSERT INTO device_access_audit (
            id, principal_id, actor_id, action, grant_revision, scopes_json, details_json, created_at
         ) VALUES (?, ?, ?, 'request_approved', ?, ?, ?, ?)",
    )
    .bind(Uuid::new_v4().to_string())
    .bind(&grant_input.principal_id)
    .bind(&grant_input.issued_by)
    .bind(new_rev)
    .bind(&grant_input.scopes_json)
    .bind(&grant_input.audit_details_json)
    .bind(&now)
    .execute(&mut *tx)
    .await?;

    let final_req = sqlx::query(
        "SELECT request_id, principal_id, auth_kind, requested_scopes_json, requested_profile,
                reason, status, created_at, resolved_at, resolved_by, resolution_note
         FROM device_access_requests WHERE request_id = ?",
    )
    .bind(request_id)
    .fetch_one(&mut *tx)
    .await?;

    let final_grant = sqlx::query(
        "SELECT principal_id, server_identity, auth_kind, grant_revision, scopes_json,
                resources_json, preset_profile, issued_by, created_at, updated_at,
                expires_at, revoked_at, revocation_reason
         FROM device_access_grants WHERE principal_id = ?",
    )
    .bind(&grant_input.principal_id)
    .fetch_one(&mut *tx)
    .await?;

    tx.commit().await?;
    Ok((
        row_to_device_access_request(&final_req),
        row_to_device_access_grant(&final_grant),
    ))
}

// ── R3-C01 / C02: Consistent Catalog Snapshot & Indexed Stable Albums ─────────

fn normalize_release_component(raw: &str) -> String {
    raw.split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase()
}

/// Computes canonical release-keyed album identity (`alb2_<24hex>`) preserving year/edition
/// disambiguation and Unicode casefolding, alongside deterministic legacy alias (`alb_<16hex>`).
pub fn compute_album_release_key_and_ids(
    album: Option<&str>,
    album_artist: Option<&str>,
    artist: Option<&str>,
    year: Option<i32>,
) -> (String, String, String, String, String) {
    let album_title = album
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("Unknown Album")
        .to_string();
    let album_artist_eff = album_artist
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .or_else(|| artist.map(str::trim).filter(|s| !s.is_empty()))
        .unwrap_or("Unknown Artist")
        .to_string();

    let norm_title = normalize_release_component(&album_title);
    let norm_artist = normalize_release_component(&album_artist_eff);
    let year_tag = year
        .map(|y| y.to_string())
        .unwrap_or_else(|| "none".to_string());
    let release_key = format!("v2\x1f{norm_title}\x1f{norm_artist}\x1f{year_tag}");

    let mut hasher = Sha256::new();
    hasher.update(release_key.as_bytes());
    let digest = hex::encode(hasher.finalize());
    let album_id = format!("alb_v2_{}", &digest[..24]);

    let mut legacy_hasher = Sha256::new();
    legacy_hasher.update(album_title.trim().to_ascii_lowercase().as_bytes());
    legacy_hasher.update([0u8]);
    legacy_hasher.update(album_artist_eff.trim().to_ascii_lowercase().as_bytes());
    let legacy_digest = hex::encode(legacy_hasher.finalize());
    let legacy_alias_id = format!("alb_{}", &legacy_digest[..16]);

    (
        album_id,
        legacy_alias_id,
        release_key,
        album_title,
        album_artist_eff,
    )
}

async fn upsert_album_projection_row_in_tx(
    tx: &mut sqlx::Transaction<'_, sqlx::Sqlite>,
    album_id: &str,
    legacy_alias_id: &str,
    release_key: &str,
    title: &str,
    artist: &str,
    now: &str,
) -> Result<(), DbError> {
    let agg = sqlx::query(
        "SELECT COUNT(*) as track_count,
                MAX(year) as year,
                MAX(genre) as genre,
                MIN(COALESCE(NULLIF(artwork_id, ''), id)) as cover_id,
                COALESCE(SUM(COALESCE(duration_ms, 0)), 0) as duration_ms,
                MAX(COALESCE(starred, 0)) as starred,
                MAX(COALESCE(rating, 0)) as rating
         FROM tracks WHERE album_id = ?",
    )
    .bind(album_id)
    .fetch_one(&mut **tx)
    .await?;

    let track_count: i64 = agg.get("track_count");
    if track_count == 0 {
        sqlx::query("DELETE FROM catalog_albums WHERE album_id = ?")
            .bind(album_id)
            .execute(&mut **tx)
            .await?;
        return Ok(());
    }

    sqlx::query(
        "INSERT INTO catalog_albums (
            album_id, legacy_alias_id, release_key, title, artist, year, genre,
            track_count, cover_id, duration_ms, starred, rating, updated_at
         ) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)
         ON CONFLICT(album_id) DO UPDATE SET
            legacy_alias_id = excluded.legacy_alias_id,
            title = excluded.title,
            artist = excluded.artist,
            year = excluded.year,
            genre = excluded.genre,
            track_count = excluded.track_count,
            cover_id = excluded.cover_id,
            duration_ms = excluded.duration_ms,
            starred = excluded.starred,
            rating = excluded.rating,
            updated_at = excluded.updated_at",
    )
    .bind(album_id)
    .bind(legacy_alias_id)
    .bind(release_key)
    .bind(title)
    .bind(artist)
    .bind(agg.get::<Option<i64>, _>("year"))
    .bind(agg.get::<Option<String>, _>("genre"))
    .bind(track_count)
    .bind(agg.get::<Option<String>, _>("cover_id"))
    .bind(agg.get::<i64, _>("duration_ms"))
    .bind(agg.get::<i64, _>("starred"))
    .bind(agg.get::<i64, _>("rating"))
    .bind(now)
    .execute(&mut **tx)
    .await?;

    Ok(())
}

async fn backfill_catalog_albums_in_tx(
    tx: &mut sqlx::Transaction<'_, sqlx::Sqlite>,
    now: &str,
) -> Result<(), DbError> {
    let rows = sqlx::query(
        "SELECT id, album, album_artist, artist, year FROM tracks WHERE album_id IS NULL",
    )
    .fetch_all(&mut **tx)
    .await?;

    let mut touched: HashMap<String, (String, String, String, String)> = HashMap::new();
    for r in rows {
        let tid: String = r.get("id");
        let album: Option<String> = r.get("album");
        let album_artist: Option<String> = r.get("album_artist");
        let artist: Option<String> = r.get("artist");
        let year: Option<i32> = r.get::<Option<i64>, _>("year").map(|v| v as i32);
        let (album_id, legacy_alias_id, release_key, title, artist_eff) =
            compute_album_release_key_and_ids(
                album.as_deref(),
                album_artist.as_deref(),
                artist.as_deref(),
                year,
            );
        sqlx::query("UPDATE tracks SET album_id = ? WHERE id = ?")
            .bind(&album_id)
            .bind(&tid)
            .execute(&mut **tx)
            .await?;
        touched
            .entry(album_id)
            .or_insert((legacy_alias_id, release_key, title, artist_eff));
    }

    for (album_id, (legacy_alias_id, release_key, title, artist_eff)) in touched {
        upsert_album_projection_row_in_tx(
            tx,
            &album_id,
            &legacy_alias_id,
            &release_key,
            &title,
            &artist_eff,
            now,
        )
        .await?;
    }
    Ok(())
}

/// Ensures any tracks with `album_id IS NULL` (e.g. inserted via legacy helpers) are indexed into `catalog_albums`.
pub async fn ensure_catalog_albums_indexed(pool: &SqlitePool) -> Result<(), DbError> {
    let missing: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM tracks WHERE album_id IS NULL")
        .fetch_one(pool)
        .await?;
    if missing == 0 {
        return Ok(());
    }
    let now = Utc::now().to_rfc3339();
    let mut tx = pool.begin_with("BEGIN IMMEDIATE").await?;
    backfill_catalog_albums_in_tx(&mut tx, &now).await?;
    tx.commit().await?;
    Ok(())
}

/// Syncs `catalog_albums` incrementally after a single track upsert/update.
pub async fn sync_track_album_projection(
    pool: &SqlitePool,
    track: &Track,
) -> Result<String, DbError> {
    let (album_id, legacy_alias_id, release_key, title, artist_eff) =
        compute_album_release_key_and_ids(
            track.album.as_deref(),
            track.album_artist.as_deref(),
            track.artist.as_deref(),
            track.year,
        );
    let now = Utc::now().to_rfc3339();
    let mut tx = pool.begin_with("BEGIN IMMEDIATE").await?;

    let old_album_id: Option<String> =
        sqlx::query_scalar("SELECT album_id FROM tracks WHERE id = ?")
            .bind(track.id.to_string())
            .fetch_optional(&mut *tx)
            .await?
            .flatten();

    sqlx::query("UPDATE tracks SET album_id = ? WHERE id = ?")
        .bind(&album_id)
        .bind(track.id.to_string())
        .execute(&mut *tx)
        .await?;

    upsert_album_projection_row_in_tx(
        &mut tx,
        &album_id,
        &legacy_alias_id,
        &release_key,
        &title,
        &artist_eff,
        &now,
    )
    .await?;

    if let Some(old_id) = old_album_id {
        if old_id != album_id {
            let remaining: i64 =
                sqlx::query_scalar("SELECT COUNT(*) FROM tracks WHERE album_id = ?")
                    .bind(&old_id)
                    .fetch_one(&mut *tx)
                    .await?;
            if remaining == 0 {
                sqlx::query("DELETE FROM catalog_albums WHERE album_id = ?")
                    .bind(&old_id)
                    .execute(&mut *tx)
                    .await?;
            }
        }
    }

    tx.commit().await?;
    Ok(album_id)
}

#[derive(Debug, Clone)]
pub struct IndexedAlbumRecord {
    pub album_id: String,
    pub legacy_alias_id: String,
    pub title: String,
    pub artist: String,
    pub year: Option<i32>,
    pub genre: Option<String>,
    pub track_count: i64,
    pub cover_id: Option<String>,
    pub duration_ms: i64,
    pub starred: bool,
    pub rating: i32,
}

fn row_to_indexed_album(r: &sqlx::sqlite::SqliteRow) -> IndexedAlbumRecord {
    IndexedAlbumRecord {
        album_id: r.get("album_id"),
        legacy_alias_id: r.get("legacy_alias_id"),
        title: r.get("title"),
        artist: r.get("artist"),
        year: r.get::<Option<i64>, _>("year").map(|v| v as i32),
        genre: r.get("genre"),
        track_count: r.get("track_count"),
        cover_id: r.get("cover_id"),
        duration_ms: r.get("duration_ms"),
        starred: r.get::<i64, _>("starred") != 0,
        rating: r.get::<i64, _>("rating") as i32,
    }
}

/// Consistent read snapshot returning `(tracks, total, catalog_revision)` in ONE SQLite transaction.
pub async fn get_catalog_tracks_snapshot_paged(
    pool: &SqlitePool,
    limit: i64,
    offset: i64,
) -> Result<(Vec<Track>, i64, String), DbError> {
    let mut tx = pool.begin().await?;
    let total: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM tracks")
        .fetch_one(&mut *tx)
        .await?;
    let seq: i64 = sqlx::query_scalar("SELECT catalog_seq FROM catalog_meta WHERE id = 1")
        .fetch_optional(&mut *tx)
        .await?
        .unwrap_or(0);

    let rows = sqlx::query(
        "SELECT id, title, artist, album, album_artist, duration_ms, file_path, format,
                sample_rate, bit_depth, channels, artwork_id, genre, year, track_number,
                disc_number, content_hash, starred, rating, starred_at,
                replaygain_track_gain, replaygain_track_peak, created_at, updated_at
         FROM tracks
         ORDER BY artist ASC, album ASC, disc_number ASC, track_number ASC, title ASC, id ASC
         LIMIT ? OFFSET ?",
    )
    .bind(limit.clamp(1, 500))
    .bind(offset.max(0))
    .fetch_all(&mut *tx)
    .await?;
    tx.commit().await?;

    let revision = format!("cat-seq-{seq}-n-{total}");
    Ok((rows.iter().map(row_to_track).collect(), total, revision))
}

/// True SQL-paginated album listing over `catalog_albums` (O(limit) memory even at 100k tracks).
pub async fn list_albums_indexed_paged(
    pool: &SqlitePool,
    q: Option<&str>,
    limit: i64,
    offset: i64,
) -> Result<(Vec<IndexedAlbumRecord>, i64, String), DbError> {
    ensure_catalog_albums_indexed(pool).await?;

    let mut tx = pool.begin().await?;
    let seq: i64 = sqlx::query_scalar("SELECT catalog_seq FROM catalog_meta WHERE id = 1")
        .fetch_optional(&mut *tx)
        .await?
        .unwrap_or(0);
    let total_tracks: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM tracks")
        .fetch_one(&mut *tx)
        .await?;

    let (rows, total) = if let Some(filter) = q.map(str::trim).filter(|s| !s.is_empty()) {
        let pattern = format!("%{filter}%");
        let cnt: i64 = sqlx::query_scalar(
            "SELECT COUNT(*) FROM catalog_albums
             WHERE title LIKE ?1 COLLATE NOCASE OR artist LIKE ?1 COLLATE NOCASE",
        )
        .bind(&pattern)
        .fetch_one(&mut *tx)
        .await?;

        let rs = sqlx::query(
            "SELECT album_id, legacy_alias_id, title, artist, year, genre,
                    track_count, cover_id, duration_ms, starred, rating
             FROM catalog_albums
             WHERE title LIKE ?1 COLLATE NOCASE OR artist LIKE ?1 COLLATE NOCASE
             ORDER BY title COLLATE NOCASE ASC, artist COLLATE NOCASE ASC, album_id ASC
             LIMIT ?2 OFFSET ?3",
        )
        .bind(&pattern)
        .bind(limit.clamp(1, 200))
        .bind(offset.max(0))
        .fetch_all(&mut *tx)
        .await?;
        (rs, cnt)
    } else {
        let cnt: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM catalog_albums")
            .fetch_one(&mut *tx)
            .await?;

        let rs = sqlx::query(
            "SELECT album_id, legacy_alias_id, title, artist, year, genre,
                    track_count, cover_id, duration_ms, starred, rating
             FROM catalog_albums
             ORDER BY title COLLATE NOCASE ASC, artist COLLATE NOCASE ASC, album_id ASC
             LIMIT ?1 OFFSET ?2",
        )
        .bind(limit.clamp(1, 200))
        .bind(offset.max(0))
        .fetch_all(&mut *tx)
        .await?;
        (rs, cnt)
    };

    tx.commit().await?;
    let revision = format!("cat-seq-{seq}-n-{total_tracks}");
    Ok((
        rows.iter().map(row_to_indexed_album).collect(),
        total,
        revision,
    ))
}

#[derive(Debug)]
pub enum AlbumLookupOutcome {
    Found(IndexedAlbumRecord),
    NotFound,
    AmbiguousLegacyAlias { candidates: Vec<String> },
}

/// O(1) indexed album lookup by canonical `alb2_*` ID or unique `legacy_alias_id` (`alb_*`).
/// Rejects ambiguous legacy aliases explicitly; NEVER falls back to arbitrary title matching.
pub async fn get_album_indexed_by_id(
    pool: &SqlitePool,
    id: &str,
) -> Result<AlbumLookupOutcome, DbError> {
    ensure_catalog_albums_indexed(pool).await?;

    let direct = sqlx::query(
        "SELECT album_id, legacy_alias_id, title, artist, year, genre,
                track_count, cover_id, duration_ms, starred, rating
         FROM catalog_albums WHERE album_id = ?",
    )
    .bind(id)
    .fetch_optional(pool)
    .await?;

    if let Some(row) = direct {
        return Ok(AlbumLookupOutcome::Found(row_to_indexed_album(&row)));
    }

    let aliases = sqlx::query(
        "SELECT album_id, legacy_alias_id, title, artist, year, genre,
                track_count, cover_id, duration_ms, starred, rating
         FROM catalog_albums WHERE legacy_alias_id = ? ORDER BY album_id ASC LIMIT 10",
    )
    .bind(id)
    .fetch_all(pool)
    .await?;

    match aliases.len() {
        0 => Ok(AlbumLookupOutcome::NotFound),
        1 => Ok(AlbumLookupOutcome::Found(row_to_indexed_album(&aliases[0]))),
        _ => Ok(AlbumLookupOutcome::AmbiguousLegacyAlias {
            candidates: aliases
                .iter()
                .map(|r| r.get::<String, _>("album_id"))
                .collect(),
        }),
    }
}

pub async fn get_tracks_for_album_id_paged(
    pool: &SqlitePool,
    album_id: &str,
    limit: i64,
    offset: i64,
) -> Result<(Vec<Track>, i64), DbError> {
    let mut tx = pool.begin().await?;
    let total: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM tracks WHERE album_id = ?")
        .bind(album_id)
        .fetch_one(&mut *tx)
        .await?;

    let rows = sqlx::query(
        "SELECT id, title, artist, album, album_artist, duration_ms, file_path, format,
                sample_rate, bit_depth, channels, artwork_id, genre, year, track_number,
                disc_number, content_hash, starred, rating, starred_at,
                replaygain_track_gain, replaygain_track_peak, created_at, updated_at
         FROM tracks
         WHERE album_id = ?
         ORDER BY COALESCE(disc_number, 1) ASC, COALESCE(track_number, 0) ASC, title COLLATE NOCASE ASC, id ASC
         LIMIT ? OFFSET ?",
    )
    .bind(album_id)
    .bind(limit.clamp(1, 500))
    .bind(offset.max(0))
    .fetch_all(&mut *tx)
    .await?;
    tx.commit().await?;

    Ok((rows.iter().map(row_to_track).collect(), total))
}
