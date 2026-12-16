use std::path::Path;
use std::str::FromStr;

use chrono::{DateTime, Utc};
use michi_core::{
    AlbumSummary, ArtistSummary, AudioFormat, ChainLink, ChainLinkCreate, ChainLinkUpdate,
    LibraryStats, PlayHistory, PlaybackChain, PlaybackChainCreate, PlaybackChainUpdate, Playlist,
    PlaylistCreate, PlaylistTrack, Track, TrackUpdate,
};
use sqlx::sqlite::{SqliteConnectOptions, SqlitePoolOptions};
use sqlx::{Connection, Row, SqlitePool};
use thiserror::Error;
use tracing::info;
use uuid::Uuid;

pub mod r3_durability;
pub use r3_durability::*;
pub mod r4_hardening;
pub use r4_hardening::*;

#[derive(Debug, Error)]
pub enum DbError {
    #[error("database error: {0}")]
    Sqlx(#[from] sqlx::Error),

    #[error("migration error: {0}")]
    Migration(String),

    #[error("invalid data: {0}")]
    InvalidData(String),
}

static SQLITE_WRITE_RETRY_COUNT: std::sync::atomic::AtomicU64 =
    std::sync::atomic::AtomicU64::new(0);

/// Returns total transient SQLite write retries executed since process start
/// (observability counter for concurrency & stress verification).
pub fn sqlite_write_retry_count() -> u64 {
    SQLITE_WRITE_RETRY_COUNT.load(std::sync::atomic::Ordering::Relaxed)
}

/// Extracts the numeric SQLite primary or extended error code if present.
pub fn sqlite_extended_error_code(err: &sqlx::Error) -> Option<i32> {
    err.as_database_error()
        .and_then(|db_err| db_err.code())
        .and_then(|code| code.parse::<i32>().ok())
}

/// Returns `true` ONLY for transient SQLite contention errors that are safe to
/// retry from a fresh `BEGIN IMMEDIATE` transaction (new WAL snapshot):
/// - `5`   (`SQLITE_BUSY`)
/// - `261` (`SQLITE_BUSY_RECOVERY`)
/// - `517` (`SQLITE_BUSY_SNAPSHOT`)
/// - `773` (`SQLITE_BUSY_TIMEOUT`)
/// - `6`   (`SQLITE_LOCKED`)
/// - `262` (`SQLITE_LOCKED_SHAREDCACHE`)
/// - `sqlx::Error::PoolTimedOut`
///
/// Never classifies integrity/constraint violations, corruption, invalid data,
/// or closed-pool errors as retryable busy contention.
pub fn is_sqlite_transient_busy_error(err: &sqlx::Error) -> bool {
    if matches!(err, sqlx::Error::PoolTimedOut) {
        return true;
    }
    matches!(
        sqlite_extended_error_code(err),
        Some(5 | 261 | 517 | 773 | 6 | 262)
    )
}

/// Returns `true` when a `DbError` represents transient/unavailable storage
/// (busy/locked/pool-timeout/pool-closed/IO/worker-crashed) rather than a
/// client/contract/version error (`InvalidData`, `Migration`, constraint).
pub fn is_db_error_transient_storage(err: &DbError) -> bool {
    match err {
        DbError::Sqlx(sqlx_err) => {
            if is_sqlite_transient_busy_error(sqlx_err) {
                return true;
            }
            matches!(
                sqlx_err,
                sqlx::Error::PoolClosed | sqlx::Error::Io(_) | sqlx::Error::WorkerCrashed
            )
        }
        DbError::InvalidData(_) | DbError::Migration(_) => false,
    }
}

const SQLITE_WRITE_MAX_ATTEMPTS: u32 = 8;
const SQLITE_WRITE_MAX_BUDGET_MS: u64 = 5_000;

fn sqlite_retry_backoff(attempt: u32) -> std::time::Duration {
    // Exponential backoff (10ms -> 20ms -> 40ms -> ... capped at 500ms) + bounded jitter.
    let exp_ms = 10u64
        .saturating_mul(1u64 << attempt.saturating_sub(1).min(6))
        .min(500);
    let seq = SQLITE_WRITE_RETRY_COUNT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let jitter_ms = (seq.wrapping_mul(2654435761) ^ u64::from(attempt)) % 17;
    std::time::Duration::from_millis(exp_ms.saturating_add(jitter_ms))
}

fn should_retry_sqlite_attempt(
    err: &sqlx::Error,
    attempt: u32,
    started: std::time::Instant,
) -> Option<std::time::Duration> {
    if attempt >= SQLITE_WRITE_MAX_ATTEMPTS || !is_sqlite_transient_busy_error(err) {
        return None;
    }
    let elapsed_ms = started.elapsed().as_millis() as u64;
    if elapsed_ms >= SQLITE_WRITE_MAX_BUDGET_MS {
        return None;
    }
    let delay = sqlite_retry_backoff(attempt);
    let remaining_ms = SQLITE_WRITE_MAX_BUDGET_MS.saturating_sub(elapsed_ms);
    Some(delay.min(std::time::Duration::from_millis(remaining_ms.max(1))))
}

fn ensure_db_parent_dir(database_url: &str) -> Result<(), DbError> {
    // Strip sqlite:// or sqlite: prefix and any query params to get the file path.
    // Works for: sqlite:///path/to/db.db, sqlite:/path, sqlite:./path, :memory:
    let no_scheme = database_url
        .trim_start_matches("sqlite://")
        .trim_start_matches("sqlite:")
        .trim_start_matches("sqlite");

    let path = no_scheme.split('?').next().unwrap_or(no_scheme);

    // Skip in-memory databases and purely relative-looking paths that don't need parent dirs
    if path.is_empty() || path == ":memory:" {
        return Ok(());
    }

    let db_path = Path::new(path);
    if let Some(parent) = db_path.parent() {
        if !parent.as_os_str().is_empty() && !parent.exists() {
            std::fs::create_dir_all(parent)
                .map_err(|e| DbError::Migration(format!("failed to create db dir: {e}")))?;
        }
    }
    Ok(())
}

pub async fn init_pool(database_url: &str) -> Result<SqlitePool, DbError> {
    init_pool_with_size(database_url, 5).await
}

pub async fn init_pool_with_size(
    database_url: &str,
    max_connections: u32,
) -> Result<SqlitePool, DbError> {
    info!("initializing database at {}", database_url);

    ensure_db_parent_dir(database_url)?;

    let is_memory = database_url == ":memory:"
        || database_url == "sqlite::memory:"
        || database_url.starts_with("sqlite:file:memdb_")
        || database_url.contains("mode=memory");

    let opts = SqliteConnectOptions::from_str(database_url)
        .map_err(|e| DbError::Migration(format!("invalid database URL: {e}")))?
        .create_if_missing(true)
        .foreign_keys(true)
        .busy_timeout(std::time::Duration::from_secs(30));

    let opts = if is_memory {
        opts
    } else {
        opts.journal_mode(sqlx::sqlite::SqliteJournalMode::Wal)
            .synchronous(sqlx::sqlite::SqliteSynchronous::Full)
    };

    let pool_size = if is_memory { 1 } else { max_connections };

    let pool = if is_memory {
        let pool = SqlitePoolOptions::new()
            .min_connections(1)
            .max_connections(1)
            .idle_timeout(None)
            .max_lifetime(None)
            .connect_with(opts)
            .await?;
        let mut conn = pool.acquire().await?;
        run_migrations_on_conn(&mut conn).await?;
        pool
    } else {
        // Run migrations on an isolated single connection first to guarantee zero lock contention
        // during schema creation and WAL initialization under virtualized/QEMU environments.
        let mut setup_conn = sqlx::SqliteConnection::connect_with(&opts).await?;
        run_migrations_on_conn(&mut setup_conn).await?;
        drop(setup_conn);

        SqlitePoolOptions::new()
            .min_connections(0)
            .idle_timeout(None)
            .max_lifetime(None)
            .max_connections(pool_size)
            .connect_with(opts)
            .await?
    };

    Ok(pool)
}

pub async fn run_migrations(pool: &SqlitePool) -> Result<(), DbError> {
    let mut conn = pool.acquire().await?;
    run_migrations_on_conn(&mut conn).await
}

pub const CURRENT_SCHEMA_VERSION: i64 = 61;

async fn run_migrations_on_conn(conn: &mut sqlx::SqliteConnection) -> Result<(), DbError> {
    // R6-E02: Non-destructive pre-migration integrity & anti-downgrade guard.
    // Inspect existing `_migrations` BEFORE creating/altering any schema objects.
    let has_migrations_table: Option<String> = sqlx::query_scalar(
        "SELECT name FROM sqlite_master WHERE type = 'table' AND name = '_migrations'",
    )
    .fetch_optional(&mut *conn)
    .await?;

    if has_migrations_table.is_some() {
        let applied: Vec<i64> =
            sqlx::query_scalar("SELECT version FROM _migrations ORDER BY version ASC")
                .fetch_all(&mut *conn)
                .await?;
        if let Some(&max_ver) = applied.last() {
            if max_ver > CURRENT_SCHEMA_VERSION {
                return Err(DbError::Migration(format!(
                    "refusing to open newer database schema v{max_ver} with runtime supporting up to v{CURRENT_SCHEMA_VERSION}"
                )));
            }
            let expected_len = usize::try_from(max_ver).unwrap_or(0);
            let is_contiguous = applied.len() == expected_len
                && applied
                    .iter()
                    .enumerate()
                    .all(|(idx, &ver)| ver == (idx as i64) + 1);
            if !is_contiguous {
                return Err(DbError::Migration(format!(
                    "corrupted or incomplete migration ledger: max version v{max_ver} with {} recorded entries (expected contiguous 1..={max_ver})",
                    applied.len()
                )));
            }
        }
    }

    sqlx::query(
        "CREATE TABLE IF NOT EXISTS _migrations (
            version INTEGER PRIMARY KEY,
            applied_at TEXT NOT NULL
        )",
    )
    .execute(&mut *conn)
    .await?;

    let current: i64 = sqlx::query_scalar("SELECT COALESCE(MAX(version), 0) FROM _migrations")
        .fetch_one(&mut *conn)
        .await?;

    macro_rules! run_migration_step {
        ($conn:expr, $version:expr, $name:expr, $mig:ident) => {{
            info!("applying migration {}: {}", $version, $name);
            let mut tx = sqlx::Connection::begin($conn).await?;
            $mig(&mut tx).await?;
            sqlx::query("INSERT INTO _migrations (version, applied_at) VALUES (?, ?)")
                .bind($version)
                .bind(Utc::now().to_rfc3339())
                .execute(&mut *tx)
                .await?;
            tx.commit().await?;
            info!("migration {} applied", $version);
        }};
    }

    if current < 1 {
        run_migration_step!(conn, 1, "initial schema", migration_001);
    }
    if current < 2 {
        run_migration_step!(conn, 2, "playlists", migration_002);
    }
    if current < 3 {
        run_migration_step!(conn, 3, "indices", migration_003);
    }
    if current < 4 {
        run_migration_step!(conn, 4, "play history", migration_004);
    }
    if current < 5 {
        run_migration_step!(conn, 5, "users", migration_005);
    }
    if current < 6 {
        run_migration_step!(conn, 6, "user_id on playlists", migration_006);
    }
    if current < 7 {
        run_migration_step!(conn, 7, "user_id on play_history", migration_007);
    }
    if current < 8 {
        run_migration_step!(conn, 8, "playlist sharing", migration_008);
    }
    if current < 9 {
        run_migration_step!(conn, 9, "sync devices", migration_009);
    }
    if current < 10 {
        run_migration_step!(conn, 10, "sync pairing tokens", migration_010);
    }
    if current < 11 {
        run_migration_step!(conn, 11, "sync jobs", migration_011);
    }
    if current < 12 {
        run_migration_step!(conn, 12, "sync job items", migration_012);
    }
    if current < 13 {
        run_migration_step!(conn, 13, "players", migration_013);
    }
    if current < 14 {
        run_migration_step!(conn, 14, "queues", migration_014);
    }
    if current < 15 {
        run_migration_step!(conn, 15, "track metadata fields", migration_015);
    }
    if current < 16 {
        run_migration_step!(conn, 16, "link devices", migration_016);
    }
    if current < 17 {
        run_migration_step!(conn, 17, "pairing sessions", migration_017);
    }
    if current < 18 {
        run_migration_step!(conn, 18, "import sessions", migration_018);
    }
    if current < 19 {
        run_migration_step!(conn, 19, "receivers", migration_019);
    }
    if current < 20 {
        run_migration_step!(conn, 20, "playback sessions", migration_020);
    }
    if current < 21 {
        run_migration_step!(conn, 21, "import sessions extended", migration_021);
    }
    if current < 22 {
        run_migration_step!(conn, 22, "playback sessions extended", migration_022);
    }
    if current < 23 {
        run_migration_step!(conn, 23, "content_hash on tracks", migration_023);
    }
    if current < 24 {
        run_migration_step!(conn, 24, "star/rating on tracks", migration_024);
    }
    if current < 25 {
        run_migration_step!(conn, 25, "replaygain on tracks", migration_025);
    }
    if current < 26 {
        run_migration_step!(conn, 26, "playback chains", migration_026);
    }
    if current < 27 {
        run_migration_step!(conn, 27, "bookmarks", migration_027);
    }
    if current < 28 {
        run_migration_step!(conn, 28, "radio stations", migration_028);
    }
    if current < 29 {
        run_migration_step!(conn, 29, "shared links", migration_029);
    }
    if current < 30 {
        run_migration_step!(conn, 30, "pairing QR codes", migration_030);
    }
    if current < 31 {
        run_migration_step!(conn, 31, "stream sources", migration_031);
    }
    if current < 32 {
        run_migration_step!(conn, 32, "mount guard", migration_032);
    }
    if current < 33 {
        run_migration_step!(conn, 33, "job queue", migration_033);
    }
    if current < 34 {
        run_migration_step!(conn, 34, "audit log", migration_034);
    }
    if current < 35 {
        run_migration_step!(conn, 35, "change journal", migration_035);
    }
    if current < 36 {
        run_migration_step!(conn, 36, "backup snapshots", migration_036);
    }
    if current < 37 {
        run_migration_step!(conn, 37, "server config", migration_037);
    }
    if current < 38 {
        run_migration_step!(conn, 38, "room groups", migration_038);
    }
    if current < 39 {
        run_migration_step!(conn, 39, "track file fingerprint", migration_039);
    }
    if current < 40 {
        run_migration_step!(conn, 40, "mount guard device identity", migration_040);
    }
    if current < 41 {
        run_migration_step!(conn, 41, "receiver credentials and metadata", migration_041);
    }
    if current < 42 {
        run_migration_step!(conn, 42, "sync uploads and resumable chunks", migration_042);
    }
    if current < 43 {
        run_migration_step!(conn, 43, "sync upload finalize token", migration_043);
    }
    if current < 44 {
        run_migration_step!(
            conn,
            44,
            "sync upload lease and recovery tracking",
            migration_044
        );
    }
    if current < 45 {
        run_migration_step!(
            conn,
            45,
            "sync upload failure classification and lease deadline",
            migration_045
        );
    }
    if current < 46 {
        run_migration_step!(
            conn,
            46,
            "sync upload process epoch and synced files unique index",
            migration_046
        );
    }
    if current < 47 {
        run_migration_step!(
            conn,
            47,
            "play_history client_event_id column and unique index",
            migration_047
        );
    }
    if current < 48 {
        run_migration_step!(conn, 48, "auth_sessions table and indexes", migration_048);
    }
    if current < 49 {
        run_migration_step!(
            conn,
            49,
            "users managed_by_environment column and unique index",
            migration_049
        );
    }
    if current < 50 {
        run_migration_step!(
            conn,
            50,
            "receivers table michi_id, capabilities_json, capabilities_observed_at, and authority_supported",
            migration_050
        );
    }
    if current < 51 {
        run_migration_step!(
            conn,
            51,
            "receiver_pairing_journal table for atomic pairing recovery",
            migration_051
        );
    }
    if current < 52 {
        run_migration_step!(
            conn,
            52,
            "receiver_pairing_journal encrypted tokens, remote_session_id and drop plaintext token",
            migration_052
        );
    }
    if current < 53 {
        run_migration_step!(
            conn,
            53,
            "home_revocations and revocation_outbox durable storage",
            migration_053
        );
    }
    if current < 54 {
        run_migration_step!(
            conn,
            54,
            "home_members durable roster for enrolled Home devices",
            migration_054
        );
    }
    if current < 55 {
        run_migration_step!(
            conn,
            55,
            "home_enrollment_requests durable queue and atomic home_serial_counters",
            migration_055
        );
    }
    if current < 56 {
        run_migration_step!(
            conn,
            56,
            "device_access_grants, device_access_requests, and device_access_audit for MSH Hub ACL",
            migration_056
        );
    }
    if current < 57 {
        run_migration_step!(
            conn,
            57,
            "playlists version column and catalog album index for MSH03/MSH04",
            migration_057
        );
    }
    if current < 58 {
        run_migration_step!(
            conn,
            58,
            "aircat_push_sessions durable staging state machine for MSH08",
            migration_058
        );
    }
    if current < 59 {
        run_migration_step!(
            conn,
            59,
            "K22-R3 linearizable idempotency, AirCat push chunks/journal, global Hub policies, monotonic catalog_seq, and indexed catalog_albums",
            migration_059
        );
    }
    if current < 60 {
        run_migration_step!(
            conn,
            60,
            "K22-R4 durable AirCat push journal v2 columns/cursor index and true O(log N) keyset seek catalog/album indexes",
            migration_060
        );
    }
    if current < 61 {
        run_migration_step!(
            conn,
            61,
            "LC-R6.1-TC02/TC03 durable monotonic change_journal seq/meta and import_file_journal state machine",
            migration_061
        );
    }

    info!("database schema at version 61");
    Ok(())
}

async fn migration_061(tx: &mut sqlx::Transaction<'_, sqlx::Sqlite>) -> Result<(), DbError> {
    let cols: Vec<(i64, String, String, i64, Option<String>, i64)> =
        sqlx::query_as("PRAGMA table_info(change_journal)")
            .fetch_all(&mut **tx)
            .await?;
    let has_seq = cols.iter().any(|(_, name, _, _, _, _)| name == "seq");
    if !has_seq {
        sqlx::query("ALTER TABLE change_journal ADD COLUMN seq INTEGER")
            .execute(&mut **tx)
            .await?;
    }
    sqlx::query("UPDATE change_journal SET seq = rowid WHERE seq IS NULL")
        .execute(&mut **tx)
        .await?;
    sqlx::query("CREATE UNIQUE INDEX IF NOT EXISTS idx_change_journal_seq ON change_journal(seq)")
        .execute(&mut **tx)
        .await?;

    sqlx::query(
        "CREATE TABLE IF NOT EXISTS change_journal_meta (
            id INTEGER PRIMARY KEY CHECK (id = 1),
            next_seq INTEGER NOT NULL,
            min_retained_seq INTEGER NOT NULL,
            last_reset_seq INTEGER NOT NULL,
            updated_at TEXT NOT NULL
        )",
    )
    .execute(&mut **tx)
    .await?;

    let (max_seq, min_seq): (Option<i64>, Option<i64>) =
        sqlx::query_as("SELECT MAX(seq), MIN(seq) FROM change_journal")
            .fetch_one(&mut **tx)
            .await?;
    let last_reset_seq: i64 = sqlx::query_scalar(
        "SELECT COALESCE(MAX(seq), 0) FROM change_journal WHERE action IN ('delete_all', 'restore_reset')",
    )
    .fetch_one(&mut **tx)
    .await?;
    let next_seq = max_seq.unwrap_or(0) + 1;
    let min_retained = min_seq.unwrap_or(1);
    let now = Utc::now().to_rfc3339();
    sqlx::query(
        "INSERT OR IGNORE INTO change_journal_meta (id, next_seq, min_retained_seq, last_reset_seq, updated_at)
         VALUES (1, ?, ?, ?, ?)",
    )
    .bind(next_seq)
    .bind(min_retained)
    .bind(last_reset_seq)
    .bind(&now)
    .execute(&mut **tx)
    .await?;

    sqlx::query(
        "CREATE TABLE IF NOT EXISTS import_file_journal (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            session_id TEXT NOT NULL,
            op_id TEXT NOT NULL UNIQUE,
            filename TEXT NOT NULL,
            staged_rel_path TEXT NOT NULL,
            dest_path TEXT NOT NULL,
            content_sha256 TEXT NOT NULL,
            byte_len INTEGER NOT NULL,
            phase TEXT NOT NULL,
            owned_device_inode TEXT,
            reused_foreign INTEGER NOT NULL DEFAULT 0,
            indexed_track_id TEXT,
            error_code TEXT,
            created_at TEXT NOT NULL,
            updated_at TEXT NOT NULL
        )",
    )
    .execute(&mut **tx)
    .await?;
    sqlx::query(
        "CREATE INDEX IF NOT EXISTS idx_import_file_journal_session ON import_file_journal(session_id, phase)",
    )
    .execute(&mut **tx)
    .await?;
    Ok(())
}

async fn migration_001(tx: &mut sqlx::Transaction<'_, sqlx::Sqlite>) -> Result<(), DbError> {
    sqlx::query(
        "CREATE TABLE IF NOT EXISTS tracks (
            id TEXT PRIMARY KEY,
            title TEXT,
            artist TEXT,
            album TEXT,
            album_artist TEXT,
            duration_ms INTEGER,
            file_path TEXT NOT NULL UNIQUE,
            format TEXT NOT NULL DEFAULT 'unknown',
            sample_rate INTEGER,
            bit_depth INTEGER,
            channels INTEGER,
            artwork_id TEXT,
            created_at TEXT NOT NULL,
            updated_at TEXT NOT NULL
        )",
    )
    .execute(&mut **tx)
    .await?;

    Ok(())
}

async fn migration_002(tx: &mut sqlx::Transaction<'_, sqlx::Sqlite>) -> Result<(), DbError> {
    sqlx::query(
        "CREATE TABLE IF NOT EXISTS playlists (
            id TEXT PRIMARY KEY,
            name TEXT NOT NULL,
            description TEXT,
            track_count INTEGER NOT NULL DEFAULT 0,
            created_at TEXT NOT NULL,
            updated_at TEXT NOT NULL
        )",
    )
    .execute(&mut **tx)
    .await?;

    sqlx::query(
        "CREATE TABLE IF NOT EXISTS playlist_tracks (
            id TEXT PRIMARY KEY,
            playlist_id TEXT NOT NULL REFERENCES playlists(id) ON DELETE CASCADE,
            track_id TEXT NOT NULL REFERENCES tracks(id) ON DELETE CASCADE,
            position INTEGER NOT NULL,
            added_at TEXT NOT NULL
        )",
    )
    .execute(&mut **tx)
    .await?;

    sqlx::query(
        "CREATE INDEX IF NOT EXISTS idx_playlist_tracks_playlist_id ON playlist_tracks(playlist_id)",
    )
    .execute(&mut **tx)
    .await?;

    sqlx::query(
        "CREATE UNIQUE INDEX IF NOT EXISTS idx_playlist_tracks_position ON playlist_tracks(playlist_id, position)",
    )
    .execute(&mut **tx)
    .await?;

    Ok(())
}

async fn migration_003(tx: &mut sqlx::Transaction<'_, sqlx::Sqlite>) -> Result<(), DbError> {
    sqlx::query("CREATE INDEX IF NOT EXISTS idx_tracks_title ON tracks(title)")
        .execute(&mut **tx)
        .await?;
    sqlx::query("CREATE INDEX IF NOT EXISTS idx_tracks_artist ON tracks(artist)")
        .execute(&mut **tx)
        .await?;
    sqlx::query("CREATE INDEX IF NOT EXISTS idx_tracks_album ON tracks(album)")
        .execute(&mut **tx)
        .await?;
    sqlx::query("CREATE INDEX IF NOT EXISTS idx_tracks_album_artist ON tracks(album_artist)")
        .execute(&mut **tx)
        .await?;
    Ok(())
}

async fn migration_004(tx: &mut sqlx::Transaction<'_, sqlx::Sqlite>) -> Result<(), DbError> {
    sqlx::query(
        "CREATE TABLE IF NOT EXISTS play_history (
            id TEXT PRIMARY KEY,
            track_id TEXT NOT NULL REFERENCES tracks(id) ON DELETE CASCADE,
            played_at TEXT NOT NULL,
            duration_ms INTEGER,
            scrobbled INTEGER NOT NULL DEFAULT 0
        )",
    )
    .execute(&mut **tx)
    .await?;

    sqlx::query("CREATE INDEX IF NOT EXISTS idx_play_history_played_at ON play_history(played_at)")
        .execute(&mut **tx)
        .await?;

    sqlx::query("CREATE INDEX IF NOT EXISTS idx_play_history_track_id ON play_history(track_id)")
        .execute(&mut **tx)
        .await?;

    Ok(())
}

async fn migration_005(tx: &mut sqlx::Transaction<'_, sqlx::Sqlite>) -> Result<(), DbError> {
    sqlx::query(
        "CREATE TABLE IF NOT EXISTS users (
            id BLOB PRIMARY KEY,
            username TEXT NOT NULL UNIQUE,
            password_hash TEXT NOT NULL,
            is_admin INTEGER NOT NULL DEFAULT 0,
            created_at TEXT NOT NULL DEFAULT (datetime('now'))
        )",
    )
    .execute(&mut **tx)
    .await?;

    Ok(())
}

async fn migration_006(tx: &mut sqlx::Transaction<'_, sqlx::Sqlite>) -> Result<(), DbError> {
    sqlx::query("ALTER TABLE playlists ADD COLUMN user_id BLOB REFERENCES users(id)")
        .execute(&mut **tx)
        .await?;

    Ok(())
}

async fn migration_007(tx: &mut sqlx::Transaction<'_, sqlx::Sqlite>) -> Result<(), DbError> {
    sqlx::query("ALTER TABLE play_history ADD COLUMN user_id BLOB REFERENCES users(id)")
        .execute(&mut **tx)
        .await?;

    Ok(())
}

async fn migration_008(tx: &mut sqlx::Transaction<'_, sqlx::Sqlite>) -> Result<(), DbError> {
    sqlx::query("ALTER TABLE playlists ADD COLUMN share_code TEXT")
        .execute(&mut **tx)
        .await?;

    sqlx::query("ALTER TABLE playlists ADD COLUMN is_public INTEGER NOT NULL DEFAULT 0")
        .execute(&mut **tx)
        .await?;

    Ok(())
}

async fn migration_009(tx: &mut sqlx::Transaction<'_, sqlx::Sqlite>) -> Result<(), DbError> {
    sqlx::query(
        "CREATE TABLE IF NOT EXISTS sync_devices (
            id TEXT PRIMARY KEY,
            name TEXT NOT NULL,
            device_type TEXT NOT NULL DEFAULT 'desktop',
            fingerprint TEXT,
            last_seen TEXT,
            paired_at TEXT NOT NULL,
            revoked INTEGER NOT NULL DEFAULT 0
        )",
    )
    .execute(&mut **tx)
    .await?;
    Ok(())
}

async fn migration_010(tx: &mut sqlx::Transaction<'_, sqlx::Sqlite>) -> Result<(), DbError> {
    sqlx::query(
        "CREATE TABLE IF NOT EXISTS sync_pairing_tokens (
            id TEXT PRIMARY KEY,
            code TEXT NOT NULL UNIQUE,
            device_name TEXT NOT NULL,
            expires_at TEXT NOT NULL,
            used INTEGER NOT NULL DEFAULT 0
        )",
    )
    .execute(&mut **tx)
    .await?;
    Ok(())
}

async fn migration_011(tx: &mut sqlx::Transaction<'_, sqlx::Sqlite>) -> Result<(), DbError> {
    sqlx::query(
        "CREATE TABLE IF NOT EXISTS sync_jobs (
            id TEXT PRIMARY KEY,
            device_id TEXT NOT NULL REFERENCES sync_devices(id),
            status TEXT NOT NULL DEFAULT 'pending',
            total_items INTEGER NOT NULL DEFAULT 0,
            completed_items INTEGER NOT NULL DEFAULT 0,
            created_at TEXT NOT NULL,
            updated_at TEXT NOT NULL
        )",
    )
    .execute(&mut **tx)
    .await?;
    Ok(())
}

async fn migration_012(tx: &mut sqlx::Transaction<'_, sqlx::Sqlite>) -> Result<(), DbError> {
    sqlx::query(
        "CREATE TABLE IF NOT EXISTS sync_job_items (
            id TEXT PRIMARY KEY,
            job_id TEXT NOT NULL REFERENCES sync_jobs(id) ON DELETE CASCADE,
            track_id TEXT NOT NULL REFERENCES tracks(id) ON DELETE CASCADE,
            status TEXT NOT NULL DEFAULT 'pending',
            error TEXT
        )",
    )
    .execute(&mut **tx)
    .await?;
    Ok(())
}

async fn migration_013(tx: &mut sqlx::Transaction<'_, sqlx::Sqlite>) -> Result<(), DbError> {
    sqlx::query(
        "CREATE TABLE IF NOT EXISTS players (
            id TEXT PRIMARY KEY,
            name TEXT NOT NULL,
            kind TEXT NOT NULL DEFAULT 'webui',
            state TEXT NOT NULL DEFAULT 'idle',
            volume INTEGER NOT NULL DEFAULT 80,
            muted INTEGER NOT NULL DEFAULT 0,
            current_track_id TEXT REFERENCES tracks(id),
            position_ms INTEGER NOT NULL DEFAULT 0,
            last_seen TEXT,
            created_at TEXT NOT NULL,
            updated_at TEXT NOT NULL
        )",
    )
    .execute(&mut **tx)
    .await?;
    Ok(())
}

async fn migration_014(tx: &mut sqlx::Transaction<'_, sqlx::Sqlite>) -> Result<(), DbError> {
    sqlx::query(
        "CREATE TABLE IF NOT EXISTS queues (
            id TEXT PRIMARY KEY,
            name TEXT NOT NULL,
            player_id TEXT REFERENCES players(id),
            current_index INTEGER NOT NULL DEFAULT 0,
            repeat_mode TEXT NOT NULL DEFAULT 'none',
            shuffle INTEGER NOT NULL DEFAULT 0,
            created_at TEXT NOT NULL,
            updated_at TEXT NOT NULL
        )",
    )
    .execute(&mut **tx)
    .await?;

    sqlx::query(
        "CREATE TABLE IF NOT EXISTS queue_items (
            id TEXT PRIMARY KEY,
            queue_id TEXT NOT NULL REFERENCES queues(id) ON DELETE CASCADE,
            track_id TEXT NOT NULL REFERENCES tracks(id) ON DELETE CASCADE,
            position INTEGER NOT NULL,
            added_by TEXT,
            added_at TEXT NOT NULL
        )",
    )
    .execute(&mut **tx)
    .await?;

    Ok(())
}

async fn migration_016(tx: &mut sqlx::Transaction<'_, sqlx::Sqlite>) -> Result<(), DbError> {
    sqlx::query(
        "CREATE TABLE IF NOT EXISTS link_devices (
            device_id TEXT PRIMARY KEY,
            alias TEXT NOT NULL,
            device_type TEXT NOT NULL DEFAULT 'unknown',
            device_model TEXT,
            token_hash TEXT NOT NULL,
            permissions TEXT NOT NULL DEFAULT '{}',
            created_at TEXT NOT NULL,
            last_seen TEXT,
            revoked INTEGER NOT NULL DEFAULT 0
        )",
    )
    .execute(&mut **tx)
    .await?;
    Ok(())
}

async fn migration_017(tx: &mut sqlx::Transaction<'_, sqlx::Sqlite>) -> Result<(), DbError> {
    sqlx::query(
        "CREATE TABLE IF NOT EXISTS pairing_sessions (
            pairing_id TEXT PRIMARY KEY,
            code TEXT NOT NULL,
            device_name TEXT NOT NULL,
            device_type TEXT NOT NULL DEFAULT 'unknown',
            expires_at TEXT NOT NULL,
            confirmed INTEGER NOT NULL DEFAULT 0
        )",
    )
    .execute(&mut **tx)
    .await?;
    sqlx::query("CREATE INDEX IF NOT EXISTS idx_pairing_code ON pairing_sessions(code)")
        .execute(&mut **tx)
        .await?;
    Ok(())
}

async fn migration_018(tx: &mut sqlx::Transaction<'_, sqlx::Sqlite>) -> Result<(), DbError> {
    sqlx::query(
        "CREATE TABLE IF NOT EXISTS import_sessions (
            session_id TEXT PRIMARY KEY,
            device_id TEXT NOT NULL,
            total_tracks INTEGER NOT NULL DEFAULT 0,
            total_playlists INTEGER NOT NULL DEFAULT 0,
            imported_tracks INTEGER NOT NULL DEFAULT 0,
            imported_playlists INTEGER NOT NULL DEFAULT 0,
            total_size_bytes INTEGER NOT NULL DEFAULT 0,
            status TEXT NOT NULL DEFAULT 'active',
            expires_at TEXT NOT NULL,
            created_at TEXT NOT NULL
        )",
    )
    .execute(&mut **tx)
    .await?;
    Ok(())
}

async fn migration_019(tx: &mut sqlx::Transaction<'_, sqlx::Sqlite>) -> Result<(), DbError> {
    sqlx::query(
        "CREATE TABLE IF NOT EXISTS receivers (
            id TEXT PRIMARY KEY,
            name TEXT NOT NULL,
            device_type TEXT NOT NULL,
            host TEXT,
            port INTEGER,
            capabilities TEXT NOT NULL DEFAULT '[]',
            online INTEGER NOT NULL DEFAULT 0,
            last_seen TEXT,
            created_at TEXT NOT NULL
        )",
    )
    .execute(&mut **tx)
    .await?;
    Ok(())
}

async fn migration_020(tx: &mut sqlx::Transaction<'_, sqlx::Sqlite>) -> Result<(), DbError> {
    sqlx::query(
        "CREATE TABLE IF NOT EXISTS playback_sessions (
            id TEXT PRIMARY KEY,
            device_id TEXT NOT NULL,
            queue_state TEXT NOT NULL DEFAULT '[]',
            current_index INTEGER NOT NULL DEFAULT 0,
            current_track_id TEXT,
            position_ms INTEGER NOT NULL DEFAULT 0,
            playing INTEGER NOT NULL DEFAULT 0,
            repeat_mode TEXT NOT NULL DEFAULT 'none',
            shuffle INTEGER NOT NULL DEFAULT 0,
            volume REAL NOT NULL DEFAULT 0.8,
            created_at TEXT NOT NULL,
            updated_at TEXT NOT NULL
        )",
    )
    .execute(&mut **tx)
    .await?;
    Ok(())
}

async fn migration_021(tx: &mut sqlx::Transaction<'_, sqlx::Sqlite>) -> Result<(), DbError> {
    // Add status text field to import_sessions for state machine
    sqlx::query(
        "ALTER TABLE import_sessions ADD COLUMN status_text TEXT NOT NULL DEFAULT 'created'",
    )
    .execute(&mut **tx)
    .await?;
    sqlx::query("ALTER TABLE import_sessions ADD COLUMN error_message TEXT")
        .execute(&mut **tx)
        .await?;
    sqlx::query("CREATE INDEX IF NOT EXISTS idx_import_sessions_status ON import_sessions(status)")
        .execute(&mut **tx)
        .await?;
    Ok(())
}

async fn migration_022(tx: &mut sqlx::Transaction<'_, sqlx::Sqlite>) -> Result<(), DbError> {
    sqlx::query("ALTER TABLE playback_sessions ADD COLUMN queue_id TEXT")
        .execute(&mut **tx)
        .await?;
    sqlx::query("ALTER TABLE playback_sessions ADD COLUMN source TEXT NOT NULL DEFAULT 'player'")
        .execute(&mut **tx)
        .await?;
    sqlx::query(
        "ALTER TABLE playback_sessions ADD COLUMN resume_policy TEXT NOT NULL DEFAULT 'manual'",
    )
    .execute(&mut **tx)
    .await?;
    sqlx::query("ALTER TABLE playback_sessions ADD COLUMN restored INTEGER NOT NULL DEFAULT 0")
        .execute(&mut **tx)
        .await?;
    sqlx::query("ALTER TABLE queues ADD COLUMN source_device_id TEXT")
        .execute(&mut **tx)
        .await?;
    Ok(())
}

async fn migration_023(tx: &mut sqlx::Transaction<'_, sqlx::Sqlite>) -> Result<(), DbError> {
    sqlx::query("ALTER TABLE tracks ADD COLUMN content_hash TEXT")
        .execute(&mut **tx)
        .await?;
    sqlx::query("CREATE INDEX IF NOT EXISTS idx_tracks_content_hash ON tracks(content_hash)")
        .execute(&mut **tx)
        .await?;
    Ok(())
}

async fn migration_024(tx: &mut sqlx::Transaction<'_, sqlx::Sqlite>) -> Result<(), DbError> {
    sqlx::query("ALTER TABLE tracks ADD COLUMN starred INTEGER NOT NULL DEFAULT 0")
        .execute(&mut **tx)
        .await?;
    sqlx::query("ALTER TABLE tracks ADD COLUMN rating INTEGER NOT NULL DEFAULT 0")
        .execute(&mut **tx)
        .await?;
    sqlx::query("ALTER TABLE tracks ADD COLUMN starred_at TEXT")
        .execute(&mut **tx)
        .await?;
    Ok(())
}

async fn migration_025(tx: &mut sqlx::Transaction<'_, sqlx::Sqlite>) -> Result<(), DbError> {
    sqlx::query("ALTER TABLE tracks ADD COLUMN replaygain_track_gain REAL")
        .execute(&mut **tx)
        .await?;
    sqlx::query("ALTER TABLE tracks ADD COLUMN replaygain_track_peak REAL")
        .execute(&mut **tx)
        .await?;
    Ok(())
}

async fn migration_026(tx: &mut sqlx::Transaction<'_, sqlx::Sqlite>) -> Result<(), DbError> {
    sqlx::query(
        "CREATE TABLE IF NOT EXISTS playback_chains (
            id TEXT PRIMARY KEY,
            name TEXT NOT NULL,
            track_id TEXT REFERENCES tracks(id),
            position_ms INTEGER NOT NULL DEFAULT 0,
            playing INTEGER NOT NULL DEFAULT 0,
            shuffle INTEGER NOT NULL DEFAULT 0,
            repeat_mode TEXT NOT NULL DEFAULT 'none',
            created_at TEXT NOT NULL,
            updated_at TEXT NOT NULL
        )",
    )
    .execute(&mut **tx)
    .await?;

    sqlx::query(
        "CREATE TABLE IF NOT EXISTS chain_links (
            id TEXT PRIMARY KEY,
            chain_id TEXT NOT NULL REFERENCES playback_chains(id) ON DELETE CASCADE,
            position INTEGER NOT NULL,
            receiver_id TEXT NOT NULL,
            volume INTEGER NOT NULL DEFAULT 80,
            muted INTEGER NOT NULL DEFAULT 0,
            delay_ms INTEGER NOT NULL DEFAULT 0
        )",
    )
    .execute(&mut **tx)
    .await?;

    Ok(())
}

async fn migration_027(tx: &mut sqlx::Transaction<'_, sqlx::Sqlite>) -> Result<(), DbError> {
    sqlx::query(
        "CREATE TABLE IF NOT EXISTS bookmarks (
            id TEXT PRIMARY KEY,
            track_id TEXT NOT NULL REFERENCES tracks(id),
            user_id TEXT NOT NULL DEFAULT 'default',
            device_id TEXT,
            position_ms INTEGER NOT NULL DEFAULT 0,
            duration_ms INTEGER NOT NULL DEFAULT 0,
            finished INTEGER NOT NULL DEFAULT 0,
            created_at TEXT NOT NULL,
            updated_at TEXT NOT NULL
        )",
    )
    .execute(&mut **tx)
    .await?;

    sqlx::query(
        "CREATE INDEX IF NOT EXISTS idx_bookmarks_track_user ON bookmarks(track_id, user_id)",
    )
    .execute(&mut **tx)
    .await?;

    Ok(())
}

async fn migration_028(tx: &mut sqlx::Transaction<'_, sqlx::Sqlite>) -> Result<(), DbError> {
    sqlx::query(
        "CREATE TABLE IF NOT EXISTS radio_stations (
            id TEXT PRIMARY KEY,
            name TEXT NOT NULL,
            stream_url TEXT NOT NULL,
            homepage TEXT,
            icon TEXT,
            codec TEXT,
            bitrate INTEGER,
            last_checked TEXT,
            enabled INTEGER NOT NULL DEFAULT 1,
            favorite INTEGER NOT NULL DEFAULT 0,
            created_at TEXT NOT NULL
        )",
    )
    .execute(&mut **tx)
    .await?;
    Ok(())
}

async fn migration_029(tx: &mut sqlx::Transaction<'_, sqlx::Sqlite>) -> Result<(), DbError> {
    sqlx::query(
        "CREATE TABLE IF NOT EXISTS shared_links (
            id TEXT PRIMARY KEY,
            token_hash TEXT NOT NULL,
            track_id TEXT NOT NULL REFERENCES tracks(id),
            password_hash TEXT,
            expires_at TEXT,
            max_plays INTEGER,
            max_downloads INTEGER,
            allow_stream INTEGER NOT NULL DEFAULT 1,
            allow_download INTEGER NOT NULL DEFAULT 0,
            play_count INTEGER NOT NULL DEFAULT 0,
            download_count INTEGER NOT NULL DEFAULT 0,
            last_accessed TEXT,
            created_at TEXT NOT NULL
        )",
    )
    .execute(&mut **tx)
    .await?;
    Ok(())
}

async fn migration_030(tx: &mut sqlx::Transaction<'_, sqlx::Sqlite>) -> Result<(), DbError> {
    sqlx::query(
        "CREATE TABLE IF NOT EXISTS pairing_qr_codes (
            id TEXT PRIMARY KEY,
            qr_code TEXT NOT NULL UNIQUE,
            server_url TEXT NOT NULL,
            expires_at TEXT NOT NULL,
            claimed INTEGER NOT NULL DEFAULT 0,
            claimed_at TEXT,
            created_at TEXT NOT NULL
        )",
    )
    .execute(&mut **tx)
    .await?;
    sqlx::query("CREATE INDEX IF NOT EXISTS idx_pairing_qr_code ON pairing_qr_codes(qr_code)")
        .execute(&mut **tx)
        .await?;
    Ok(())
}

async fn migration_031(tx: &mut sqlx::Transaction<'_, sqlx::Sqlite>) -> Result<(), DbError> {
    sqlx::query(
        "CREATE TABLE IF NOT EXISTS stream_sources (
            id TEXT PRIMARY KEY,
            url TEXT NOT NULL,
            stream_type TEXT NOT NULL DEFAULT 'unknown',
            name TEXT,
            genre TEXT,
            description TEXT,
            logo_url TEXT,
            codec TEXT,
            enabled INTEGER NOT NULL DEFAULT 1,
            last_checked TEXT,
            created_at TEXT NOT NULL
        )",
    )
    .execute(&mut **tx)
    .await?;
    sqlx::query(
        "CREATE TABLE IF NOT EXISTS podcast_episodes (
            id TEXT PRIMARY KEY,
            source_id TEXT NOT NULL REFERENCES stream_sources(id),
            title TEXT NOT NULL,
            audio_url TEXT NOT NULL UNIQUE,
            pub_date TEXT,
            duration_secs INTEGER,
            played INTEGER NOT NULL DEFAULT 0,
            position_ms INTEGER NOT NULL DEFAULT 0,
            created_at TEXT NOT NULL
        )",
    )
    .execute(&mut **tx)
    .await?;
    sqlx::query(
        "CREATE UNIQUE INDEX IF NOT EXISTS idx_podcast_episodes_audio_url ON podcast_episodes(audio_url)",
    )
    .execute(&mut **tx)
    .await?;
    Ok(())
}

async fn migration_032(tx: &mut sqlx::Transaction<'_, sqlx::Sqlite>) -> Result<(), DbError> {
    sqlx::query(
        "CREATE TABLE IF NOT EXISTS mount_guard (
            path TEXT PRIMARY KEY,
            state TEXT NOT NULL DEFAULT 'online',
            last_checked TEXT NOT NULL,
            last_online TEXT,
            error_message TEXT
        )",
    )
    .execute(&mut **tx)
    .await?;
    Ok(())
}

async fn migration_033(tx: &mut sqlx::Transaction<'_, sqlx::Sqlite>) -> Result<(), DbError> {
    sqlx::query(
        "CREATE TABLE IF NOT EXISTS job_queue (
            id TEXT PRIMARY KEY,
            kind TEXT NOT NULL,
            state TEXT NOT NULL DEFAULT 'pending',
            priority INTEGER NOT NULL DEFAULT 0,
            progress REAL NOT NULL DEFAULT 0.0,
            payload_json TEXT,
            error_message TEXT,
            created_at TEXT NOT NULL,
            started_at TEXT,
            finished_at TEXT
        )",
    )
    .execute(&mut **tx)
    .await?;
    Ok(())
}

async fn migration_034(tx: &mut sqlx::Transaction<'_, sqlx::Sqlite>) -> Result<(), DbError> {
    sqlx::query(
        "CREATE TABLE IF NOT EXISTS audit_log (
            id TEXT PRIMARY KEY,
            action TEXT NOT NULL,
            entity_type TEXT,
            entity_id TEXT,
            details_json TEXT,
            ip_prefix TEXT,
            created_at TEXT NOT NULL
        )",
    )
    .execute(&mut **tx)
    .await?;
    sqlx::query("CREATE INDEX IF NOT EXISTS idx_audit_created ON audit_log(created_at DESC)")
        .execute(&mut **tx)
        .await?;
    Ok(())
}

async fn migration_035(tx: &mut sqlx::Transaction<'_, sqlx::Sqlite>) -> Result<(), DbError> {
    sqlx::query(
        "CREATE TABLE IF NOT EXISTS change_journal (
            id TEXT PRIMARY KEY,
            entity_type TEXT NOT NULL,
            entity_id TEXT NOT NULL,
            action TEXT NOT NULL,
            diff_json TEXT,
            created_at TEXT NOT NULL
        )",
    )
    .execute(&mut **tx)
    .await?;
    Ok(())
}

async fn migration_036(tx: &mut sqlx::Transaction<'_, sqlx::Sqlite>) -> Result<(), DbError> {
    sqlx::query(
        "CREATE TABLE IF NOT EXISTS backup_snapshots (
            id TEXT PRIMARY KEY,
            data TEXT NOT NULL,
            created_at TEXT NOT NULL
        )",
    )
    .execute(&mut **tx)
    .await?;
    Ok(())
}

async fn migration_037(tx: &mut sqlx::Transaction<'_, sqlx::Sqlite>) -> Result<(), DbError> {
    sqlx::query(
        "CREATE TABLE IF NOT EXISTS server_config (
            key TEXT PRIMARY KEY,
            value TEXT NOT NULL
        )",
    )
    .execute(&mut **tx)
    .await?;
    Ok(())
}

async fn migration_038(tx: &mut sqlx::Transaction<'_, sqlx::Sqlite>) -> Result<(), DbError> {
    sqlx::query(
        "CREATE TABLE IF NOT EXISTS room_groups (
            id TEXT PRIMARY KEY,
            name TEXT NOT NULL,
            mode TEXT NOT NULL,
            receiver_ids TEXT NOT NULL,
            volumes TEXT NOT NULL,
            created_at TEXT NOT NULL
        )",
    )
    .execute(&mut **tx)
    .await?;
    Ok(())
}

async fn migration_039(tx: &mut sqlx::Transaction<'_, sqlx::Sqlite>) -> Result<(), DbError> {
    sqlx::query("ALTER TABLE tracks ADD COLUMN file_size INTEGER")
        .execute(&mut **tx)
        .await?;
    sqlx::query("ALTER TABLE tracks ADD COLUMN file_mtime_ns INTEGER")
        .execute(&mut **tx)
        .await?;
    Ok(())
}

async fn migration_040(tx: &mut sqlx::Transaction<'_, sqlx::Sqlite>) -> Result<(), DbError> {
    sqlx::query("ALTER TABLE mount_guard ADD COLUMN device_id INTEGER")
        .execute(&mut **tx)
        .await?;
    Ok(())
}

async fn migration_041(tx: &mut sqlx::Transaction<'_, sqlx::Sqlite>) -> Result<(), DbError> {
    sqlx::query(
        "CREATE TABLE IF NOT EXISTS receiver_credentials (
            receiver_id TEXT PRIMARY KEY,
            ciphertext BLOB NOT NULL,
            nonce BLOB NOT NULL,
            version INTEGER NOT NULL DEFAULT 1,
            created_at TEXT NOT NULL,
            updated_at TEXT NOT NULL,
            FOREIGN KEY (receiver_id) REFERENCES receivers(id) ON DELETE CASCADE
        )",
    )
    .execute(&mut **tx)
    .await?;

    let rows: Vec<(i64, String, String, i64, Option<String>, i64)> =
        sqlx::query_as("PRAGMA table_info(receivers)")
            .fetch_all(&mut **tx)
            .await?;

    let existing_cols: std::collections::HashSet<String> = rows.into_iter().map(|r| r.1).collect();

    if !existing_cols.contains("base_url") {
        sqlx::query("ALTER TABLE receivers ADD COLUMN base_url TEXT")
            .execute(&mut **tx)
            .await?;
    }
    if !existing_cols.contains("paired") {
        sqlx::query("ALTER TABLE receivers ADD COLUMN paired INTEGER NOT NULL DEFAULT 0")
            .execute(&mut **tx)
            .await?;
    }
    if !existing_cols.contains("paired_at") {
        sqlx::query("ALTER TABLE receivers ADD COLUMN paired_at TEXT")
            .execute(&mut **tx)
            .await?;
    }
    if !existing_cols.contains("updated_at") {
        sqlx::query("ALTER TABLE receivers ADD COLUMN updated_at TEXT")
            .execute(&mut **tx)
            .await?;
    }
    if !existing_cols.contains("audio_capabilities") {
        sqlx::query(
            "ALTER TABLE receivers ADD COLUMN audio_capabilities TEXT NOT NULL DEFAULT '{}'",
        )
        .execute(&mut **tx)
        .await?;
    }

    Ok(())
}

async fn migration_042(tx: &mut sqlx::Transaction<'_, sqlx::Sqlite>) -> Result<(), DbError> {
    sqlx::query(
        "CREATE TABLE IF NOT EXISTS synced_files (
            id TEXT PRIMARY KEY,
            filename TEXT NOT NULL,
            original_path TEXT NOT NULL,
            server_path TEXT NOT NULL,
            file_hash TEXT NOT NULL,
            file_size INTEGER NOT NULL,
            uploaded_at TEXT NOT NULL,
            uploaded_by TEXT NOT NULL,
            checksum_verified INTEGER NOT NULL DEFAULT 1,
            UNIQUE(file_hash, server_path)
        )",
    )
    .execute(&mut **tx)
    .await?;

    sqlx::query(
        "CREATE UNIQUE INDEX IF NOT EXISTS idx_synced_files_hash_path ON synced_files(file_hash, server_path)",
    )
    .execute(&mut **tx)
    .await?;

    sqlx::query(
        "CREATE TABLE IF NOT EXISTS sync_uploads (
            id TEXT PRIMARY KEY,
            filename TEXT NOT NULL,
            original_path TEXT NOT NULL,
            file_size INTEGER NOT NULL,
            expected_hash TEXT NOT NULL,
            uploaded_by TEXT NOT NULL,
            total_chunks INTEGER NOT NULL,
            chunk_size INTEGER NOT NULL,
            status TEXT NOT NULL DEFAULT 'uploading',
            created_at TEXT NOT NULL,
            updated_at TEXT NOT NULL
        )",
    )
    .execute(&mut **tx)
    .await?;

    sqlx::query(
        "CREATE TABLE IF NOT EXISTS sync_upload_chunks (
            file_id TEXT NOT NULL,
            chunk_index INTEGER NOT NULL,
            chunk_hash TEXT NOT NULL,
            size INTEGER NOT NULL,
            created_at TEXT NOT NULL,
            PRIMARY KEY (file_id, chunk_index),
            FOREIGN KEY (file_id) REFERENCES sync_uploads(id) ON DELETE CASCADE
        )",
    )
    .execute(&mut **tx)
    .await?;

    Ok(())
}

async fn migration_043(tx: &mut sqlx::Transaction<'_, sqlx::Sqlite>) -> Result<(), DbError> {
    let has_column: bool = sqlx::query_scalar(
        "SELECT COUNT(*) > 0 FROM pragma_table_info('sync_uploads') WHERE name = 'finalize_token'",
    )
    .fetch_one(&mut **tx)
    .await
    .unwrap_or(false);

    if !has_column {
        sqlx::query("ALTER TABLE sync_uploads ADD COLUMN finalize_token TEXT")
            .execute(&mut **tx)
            .await?;
    }

    Ok(())
}

async fn migration_044(tx: &mut sqlx::Transaction<'_, sqlx::Sqlite>) -> Result<(), DbError> {
    let rows: Vec<(i64, String, String, i64, Option<String>, i64)> =
        sqlx::query_as("PRAGMA table_info(sync_uploads)")
            .fetch_all(&mut **tx)
            .await?;

    let existing_cols: std::collections::HashSet<String> = rows.into_iter().map(|r| r.1).collect();

    if !existing_cols.contains("finalize_started_at") {
        sqlx::query("ALTER TABLE sync_uploads ADD COLUMN finalize_started_at TEXT")
            .execute(&mut **tx)
            .await?;
    }
    if !existing_cols.contains("finalize_attempts") {
        sqlx::query(
            "ALTER TABLE sync_uploads ADD COLUMN finalize_attempts INTEGER NOT NULL DEFAULT 0",
        )
        .execute(&mut **tx)
        .await?;
    }
    if !existing_cols.contains("last_error") {
        sqlx::query("ALTER TABLE sync_uploads ADD COLUMN last_error TEXT")
            .execute(&mut **tx)
            .await?;
    }

    Ok(())
}

async fn migration_045(tx: &mut sqlx::Transaction<'_, sqlx::Sqlite>) -> Result<(), DbError> {
    let rows: Vec<(i64, String, String, i64, Option<String>, i64)> =
        sqlx::query_as("PRAGMA table_info(sync_uploads)")
            .fetch_all(&mut **tx)
            .await?;

    let existing_cols: std::collections::HashSet<String> = rows.into_iter().map(|r| r.1).collect();

    if !existing_cols.contains("failure_class") {
        sqlx::query("ALTER TABLE sync_uploads ADD COLUMN failure_class TEXT")
            .execute(&mut **tx)
            .await?;
    }
    if !existing_cols.contains("failure_code") {
        sqlx::query("ALTER TABLE sync_uploads ADD COLUMN failure_code TEXT")
            .execute(&mut **tx)
            .await?;
    }
    if !existing_cols.contains("finalize_lease_until") {
        sqlx::query("ALTER TABLE sync_uploads ADD COLUMN finalize_lease_until TEXT")
            .execute(&mut **tx)
            .await?;
    }

    Ok(())
}

async fn migration_046(tx: &mut sqlx::Transaction<'_, sqlx::Sqlite>) -> Result<(), DbError> {
    let rows: Vec<(i64, String, String, i64, Option<String>, i64)> =
        sqlx::query_as("PRAGMA table_info(sync_uploads)")
            .fetch_all(&mut **tx)
            .await?;

    let existing_cols: std::collections::HashSet<String> = rows.into_iter().map(|r| r.1).collect();

    if !existing_cols.contains("finalize_owner_epoch") {
        sqlx::query("ALTER TABLE sync_uploads ADD COLUMN finalize_owner_epoch TEXT")
            .execute(&mut **tx)
            .await?;
    }

    // Deduplicate any pre-existing duplicates by keeping the earliest canonical record (MIN(rowid))
    sqlx::query(
        "DELETE FROM synced_files
         WHERE rowid NOT IN (
             SELECT MIN(rowid)
             FROM synced_files
             GROUP BY file_hash, server_path
         )",
    )
    .execute(&mut **tx)
    .await?;

    // Ensure synced_files has a unique index on (file_hash, server_path) for atomic DB-level dedup
    sqlx::query(
        "CREATE UNIQUE INDEX IF NOT EXISTS idx_synced_files_hash_path ON synced_files(file_hash, server_path)",
    )
    .execute(&mut **tx)
    .await?;

    Ok(())
}

async fn migration_047(tx: &mut sqlx::Transaction<'_, sqlx::Sqlite>) -> Result<(), DbError> {
    let rows: Vec<(i64, String, String, i64, Option<String>, i64)> =
        sqlx::query_as("PRAGMA table_info(play_history)")
            .fetch_all(&mut **tx)
            .await?;

    let existing_cols: std::collections::HashSet<String> = rows.into_iter().map(|r| r.1).collect();

    if !existing_cols.contains("client_event_id") {
        sqlx::query("ALTER TABLE play_history ADD COLUMN client_event_id TEXT")
            .execute(&mut **tx)
            .await?;
    }

    sqlx::query(
        "CREATE UNIQUE INDEX IF NOT EXISTS idx_play_history_client_event_id ON play_history(client_event_id) WHERE client_event_id IS NOT NULL",
    )
    .execute(&mut **tx)
    .await?;

    Ok(())
}

async fn migration_048(tx: &mut sqlx::Transaction<'_, sqlx::Sqlite>) -> Result<(), DbError> {
    sqlx::query(
        "CREATE TABLE IF NOT EXISTS auth_sessions (
            token_hash TEXT PRIMARY KEY,
            user_id BLOB NOT NULL REFERENCES users(id) ON DELETE CASCADE,
            created_at TEXT NOT NULL,
            expires_at TEXT NOT NULL,
            last_seen_at TEXT
        )",
    )
    .execute(&mut **tx)
    .await?;

    sqlx::query(
        "CREATE INDEX IF NOT EXISTS idx_auth_sessions_expires_at ON auth_sessions(expires_at)",
    )
    .execute(&mut **tx)
    .await?;

    sqlx::query("CREATE INDEX IF NOT EXISTS idx_auth_sessions_user_id ON auth_sessions(user_id)")
        .execute(&mut **tx)
        .await?;

    Ok(())
}

async fn migration_049(tx: &mut sqlx::Transaction<'_, sqlx::Sqlite>) -> Result<(), DbError> {
    sqlx::query("ALTER TABLE users ADD COLUMN managed_by_environment INTEGER NOT NULL DEFAULT 0")
        .execute(&mut **tx)
        .await?;

    sqlx::query(
        "CREATE UNIQUE INDEX IF NOT EXISTS idx_users_managed_by_environment ON users(managed_by_environment) WHERE managed_by_environment != 0",
    )
    .execute(&mut **tx)
    .await?;

    Ok(())
}

async fn migration_050(tx: &mut sqlx::Transaction<'_, sqlx::Sqlite>) -> Result<(), DbError> {
    sqlx::query("ALTER TABLE receivers ADD COLUMN michi_id TEXT")
        .execute(&mut **tx)
        .await?;

    sqlx::query("ALTER TABLE receivers ADD COLUMN capabilities_json TEXT NOT NULL DEFAULT '{}'")
        .execute(&mut **tx)
        .await?;

    sqlx::query("ALTER TABLE receivers ADD COLUMN capabilities_observed_at TEXT")
        .execute(&mut **tx)
        .await?;

    sqlx::query("ALTER TABLE receivers ADD COLUMN authority_supported INTEGER NOT NULL DEFAULT 0")
        .execute(&mut **tx)
        .await?;

    sqlx::query("CREATE INDEX IF NOT EXISTS idx_receivers_michi_id ON receivers(michi_id)")
        .execute(&mut **tx)
        .await?;

    Ok(())
}

async fn migration_051(tx: &mut sqlx::Transaction<'_, sqlx::Sqlite>) -> Result<(), DbError> {
    sqlx::query(
        "CREATE TABLE IF NOT EXISTS receiver_pairing_journal (
            pairing_id TEXT PRIMARY KEY,
            receiver_id TEXT NOT NULL,
            base_url TEXT NOT NULL,
            michi_id TEXT NOT NULL,
            token TEXT,
            state TEXT NOT NULL DEFAULT 'started',
            error_reason TEXT,
            created_at TEXT NOT NULL,
            updated_at TEXT NOT NULL
        )",
    )
    .execute(&mut **tx)
    .await?;

    sqlx::query(
        "CREATE INDEX IF NOT EXISTS idx_pairing_journal_state ON receiver_pairing_journal(state)",
    )
    .execute(&mut **tx)
    .await?;

    sqlx::query(
        "CREATE INDEX IF NOT EXISTS idx_pairing_journal_receiver_id ON receiver_pairing_journal(receiver_id)",
    )
    .execute(&mut **tx)
    .await?;

    Ok(())
}

async fn migration_052(tx: &mut sqlx::Transaction<'_, sqlx::Sqlite>) -> Result<(), DbError> {
    let rows: Vec<(i64, String, String, i64, Option<String>, i64)> =
        sqlx::query_as("PRAGMA table_info(receiver_pairing_journal)")
            .fetch_all(&mut **tx)
            .await?;

    let existing_cols: std::collections::HashSet<String> = rows.into_iter().map(|r| r.1).collect();

    if existing_cols.contains("token") {
        sqlx::query("ALTER TABLE receiver_pairing_journal DROP COLUMN token")
            .execute(&mut **tx)
            .await?;
    }

    if !existing_cols.contains("token_ciphertext") {
        sqlx::query("ALTER TABLE receiver_pairing_journal ADD COLUMN token_ciphertext BLOB")
            .execute(&mut **tx)
            .await?;
    }

    if !existing_cols.contains("token_nonce") {
        sqlx::query("ALTER TABLE receiver_pairing_journal ADD COLUMN token_nonce BLOB")
            .execute(&mut **tx)
            .await?;
    }

    if !existing_cols.contains("remote_session_id") {
        sqlx::query("ALTER TABLE receiver_pairing_journal ADD COLUMN remote_session_id TEXT")
            .execute(&mut **tx)
            .await?;
    }

    sqlx::query(
        "CREATE INDEX IF NOT EXISTS idx_pairing_journal_remote_session_id ON receiver_pairing_journal(remote_session_id)",
    )
    .execute(&mut **tx)
    .await?;

    Ok(())
}

async fn migration_053(tx: &mut sqlx::Transaction<'_, sqlx::Sqlite>) -> Result<(), DbError> {
    sqlx::query(
        "CREATE TABLE IF NOT EXISTS home_revocations (
            id TEXT PRIMARY KEY,
            home_id TEXT NOT NULL,
            revoked_device_michi_id TEXT NOT NULL,
            revoked_at TEXT NOT NULL,
            reason TEXT NOT NULL,
            version INTEGER NOT NULL DEFAULT 1,
            signature TEXT NOT NULL,
            signed_payload TEXT NOT NULL,
            created_at TEXT NOT NULL
        )",
    )
    .execute(&mut **tx)
    .await?;

    sqlx::query(
        "CREATE UNIQUE INDEX IF NOT EXISTS idx_home_revocations_unique_device
         ON home_revocations(home_id, revoked_device_michi_id)",
    )
    .execute(&mut **tx)
    .await?;

    sqlx::query(
        "CREATE INDEX IF NOT EXISTS idx_home_revocations_home_id
         ON home_revocations(home_id)",
    )
    .execute(&mut **tx)
    .await?;

    sqlx::query(
        "CREATE TABLE IF NOT EXISTS revocation_outbox (
            id TEXT PRIMARY KEY,
            revocation_id TEXT NOT NULL,
            home_id TEXT NOT NULL,
            receiver_id TEXT NOT NULL,
            receiver_michi_id TEXT NOT NULL,
            target_endpoint TEXT NOT NULL,
            status TEXT NOT NULL,
            attempt_count INTEGER NOT NULL DEFAULT 0,
            last_attempt_at TEXT,
            next_attempt_at TEXT,
            last_error TEXT,
            acknowledged_at TEXT,
            created_at TEXT NOT NULL,
            FOREIGN KEY (revocation_id) REFERENCES home_revocations(id) ON DELETE CASCADE
        )",
    )
    .execute(&mut **tx)
    .await?;

    sqlx::query(
        "CREATE INDEX IF NOT EXISTS idx_revocation_outbox_status_next
         ON revocation_outbox(status, next_attempt_at)",
    )
    .execute(&mut **tx)
    .await?;

    sqlx::query(
        "CREATE INDEX IF NOT EXISTS idx_revocation_outbox_receiver
         ON revocation_outbox(receiver_id)",
    )
    .execute(&mut **tx)
    .await?;

    sqlx::query(
        "CREATE UNIQUE INDEX IF NOT EXISTS idx_revocation_outbox_unique_target
         ON revocation_outbox(revocation_id, receiver_id)",
    )
    .execute(&mut **tx)
    .await?;

    Ok(())
}

async fn migration_054(tx: &mut sqlx::Transaction<'_, sqlx::Sqlite>) -> Result<(), DbError> {
    sqlx::query(
        "CREATE TABLE IF NOT EXISTS home_members (
            device_michi_id TEXT PRIMARY KEY,
            home_id TEXT NOT NULL,
            device_public_key TEXT NOT NULL,
            device_name TEXT NOT NULL,
            device_type TEXT NOT NULL,
            roles_json TEXT NOT NULL,
            membership_json TEXT NOT NULL,
            serial INTEGER NOT NULL,
            issued_at TEXT NOT NULL,
            revoked INTEGER NOT NULL DEFAULT 0,
            last_seen_at TEXT NOT NULL,
            created_at TEXT NOT NULL
        )",
    )
    .execute(&mut **tx)
    .await?;

    sqlx::query(
        "CREATE INDEX IF NOT EXISTS idx_home_members_home_id
         ON home_members(home_id)",
    )
    .execute(&mut **tx)
    .await?;

    Ok(())
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct PersistedHomeMember {
    pub device_michi_id: String,
    pub home_id: String,
    pub device_public_key: String,
    pub device_name: String,
    pub device_type: String,
    pub roles_json: String,
    pub membership_json: String,
    pub serial: i64,
    pub issued_at: String,
    pub revoked: bool,
    pub last_seen_at: String,
    pub created_at: String,
}

pub async fn next_home_member_serial(pool: &SqlitePool, home_id: &str) -> Result<u64, DbError> {
    let max_serial: Option<i64> =
        sqlx::query_scalar("SELECT MAX(serial) FROM home_members WHERE home_id = ?")
            .bind(home_id)
            .fetch_one(pool)
            .await?;
    let next = max_serial.unwrap_or(1).max(1) + 1;
    Ok(next as u64)
}

pub async fn upsert_home_member(
    pool: &SqlitePool,
    member: &PersistedHomeMember,
) -> Result<(), DbError> {
    sqlx::query(
        "INSERT INTO home_members (
            device_michi_id, home_id, device_public_key, device_name, device_type,
            roles_json, membership_json, serial, issued_at, revoked, last_seen_at, created_at
         ) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)
         ON CONFLICT(device_michi_id) DO UPDATE SET
            home_id = excluded.home_id,
            device_public_key = excluded.device_public_key,
            device_name = excluded.device_name,
            device_type = excluded.device_type,
            roles_json = excluded.roles_json,
            membership_json = excluded.membership_json,
            serial = excluded.serial,
            issued_at = excluded.issued_at,
            revoked = excluded.revoked,
            last_seen_at = excluded.last_seen_at",
    )
    .bind(&member.device_michi_id)
    .bind(&member.home_id)
    .bind(&member.device_public_key)
    .bind(&member.device_name)
    .bind(&member.device_type)
    .bind(&member.roles_json)
    .bind(&member.membership_json)
    .bind(member.serial)
    .bind(&member.issued_at)
    .bind(if member.revoked { 1i64 } else { 0i64 })
    .bind(&member.last_seen_at)
    .bind(&member.created_at)
    .execute(pool)
    .await?;
    Ok(())
}

pub async fn list_home_members(
    pool: &SqlitePool,
    home_id: &str,
) -> Result<Vec<PersistedHomeMember>, DbError> {
    #[allow(clippy::type_complexity)]
    let rows = sqlx::query_as::<
        _,
        (
            String,
            String,
            String,
            String,
            String,
            String,
            String,
            i64,
            String,
            i64,
            String,
            String,
        ),
    >(
        "SELECT device_michi_id, home_id, device_public_key, device_name, device_type,
                roles_json, membership_json, serial, issued_at, revoked, last_seen_at, created_at
         FROM home_members
         WHERE home_id = ?
         ORDER BY created_at ASC",
    )
    .bind(home_id)
    .fetch_all(pool)
    .await?;

    Ok(rows
        .into_iter()
        .map(
            |(
                device_michi_id,
                home_id,
                device_public_key,
                device_name,
                device_type,
                roles_json,
                membership_json,
                serial,
                issued_at,
                revoked,
                last_seen_at,
                created_at,
            )| PersistedHomeMember {
                device_michi_id,
                home_id,
                device_public_key,
                device_name,
                device_type,
                roles_json,
                membership_json,
                serial,
                issued_at,
                revoked: revoked != 0,
                last_seen_at,
                created_at,
            },
        )
        .collect())
}

pub async fn get_home_member_by_id(
    pool: &SqlitePool,
    home_id: &str,
    device_michi_id: &str,
) -> Result<Option<PersistedHomeMember>, DbError> {
    #[allow(clippy::type_complexity)]
    let row = sqlx::query_as::<
        _,
        (
            String,
            String,
            String,
            String,
            String,
            String,
            String,
            i64,
            String,
            i64,
            String,
            String,
        ),
    >(
        "SELECT device_michi_id, home_id, device_public_key, device_name, device_type,
                roles_json, membership_json, serial, issued_at, revoked, last_seen_at, created_at
         FROM home_members
         WHERE home_id = ? AND device_michi_id = ?",
    )
    .bind(home_id)
    .bind(device_michi_id)
    .fetch_optional(pool)
    .await?;

    Ok(row.map(
        |(
            device_michi_id,
            home_id,
            device_public_key,
            device_name,
            device_type,
            roles_json,
            membership_json,
            serial,
            issued_at,
            revoked,
            last_seen_at,
            created_at,
        )| PersistedHomeMember {
            device_michi_id,
            home_id,
            device_public_key,
            device_name,
            device_type,
            roles_json,
            membership_json,
            serial,
            issued_at,
            revoked: revoked != 0,
            last_seen_at,
            created_at,
        },
    ))
}

pub async fn mark_home_member_revoked(
    pool: &SqlitePool,
    home_id: &str,
    device_michi_id: &str,
) -> Result<(), DbError> {
    sqlx::query("UPDATE home_members SET revoked = 1 WHERE home_id = ? AND device_michi_id = ?")
        .bind(home_id)
        .bind(device_michi_id)
        .execute(pool)
        .await?;
    Ok(())
}

pub async fn touch_home_member_last_seen(
    pool: &SqlitePool,
    home_id: &str,
    device_michi_id: &str,
    last_seen_at: &str,
) -> Result<(), DbError> {
    let started = std::time::Instant::now();
    let mut attempt = 0u32;
    loop {
        attempt += 1;
        match sqlx::query(
            "UPDATE home_members SET last_seen_at = ? WHERE home_id = ? AND device_michi_id = ?",
        )
        .bind(last_seen_at)
        .bind(home_id)
        .bind(device_michi_id)
        .execute(pool)
        .await
        {
            Ok(_) => return Ok(()),
            Err(e) => {
                if let Some(delay) = should_retry_sqlite_attempt(&e, attempt, started) {
                    tokio::time::sleep(delay).await;
                    continue;
                }
                return Err(DbError::Sqlx(e));
            }
        }
    }
}

async fn migration_055(tx: &mut sqlx::Transaction<'_, sqlx::Sqlite>) -> Result<(), DbError> {
    sqlx::query(
        "CREATE TABLE IF NOT EXISTS home_enrollment_requests (
            request_id TEXT PRIMARY KEY,
            home_id TEXT NOT NULL,
            client_michi_id TEXT NOT NULL,
            client_public_key TEXT NOT NULL,
            device_name TEXT NOT NULL,
            device_type TEXT NOT NULL,
            requested_roles_json TEXT NOT NULL,
            claim_token_hash TEXT NOT NULL,
            status TEXT NOT NULL,
            membership_json TEXT,
            created_at TEXT NOT NULL,
            expires_at TEXT NOT NULL,
            expires_at_ms INTEGER NOT NULL,
            resolved_at TEXT
        )",
    )
    .execute(&mut **tx)
    .await?;

    sqlx::query(
        "CREATE INDEX IF NOT EXISTS idx_home_enrollment_home_status
         ON home_enrollment_requests(home_id, status, expires_at_ms)",
    )
    .execute(&mut **tx)
    .await?;

    sqlx::query(
        "CREATE INDEX IF NOT EXISTS idx_home_enrollment_client
         ON home_enrollment_requests(home_id, client_michi_id)",
    )
    .execute(&mut **tx)
    .await?;

    sqlx::query(
        "CREATE TABLE IF NOT EXISTS home_serial_counters (
            home_id TEXT PRIMARY KEY,
            last_serial INTEGER NOT NULL
        )",
    )
    .execute(&mut **tx)
    .await?;

    Ok(())
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct PersistedHomeEnrollment {
    pub request_id: String,
    pub home_id: String,
    pub client_michi_id: String,
    pub client_public_key: String,
    pub device_name: String,
    pub device_type: String,
    pub requested_roles_json: String,
    pub claim_token_hash: String,
    pub status: String,
    pub membership_json: Option<String>,
    pub created_at: String,
    pub expires_at: String,
    pub expires_at_ms: i64,
    pub resolved_at: Option<String>,
}

#[derive(Debug)]
pub enum HomeEnrollmentDbError {
    NotFound,
    AlreadyResolved,
    Expired,
    MemberRevoked,
    QueueFull,
    InvalidRoles(String),
    Db(DbError),
}

impl From<DbError> for HomeEnrollmentDbError {
    fn from(e: DbError) -> Self {
        Self::Db(e)
    }
}

impl From<sqlx::Error> for HomeEnrollmentDbError {
    fn from(e: sqlx::Error) -> Self {
        Self::Db(DbError::Sqlx(e))
    }
}

/// Inserts a new pending Home enrollment request atomically, superseding any
/// prior pending request for the same `(home_id, client_michi_id)` and enforcing
/// a hard cap on concurrent pending requests.
pub async fn create_home_enrollment_request_db(
    pool: &SqlitePool,
    rec: &PersistedHomeEnrollment,
    now_ms: i64,
    max_pending: i64,
) -> Result<(), HomeEnrollmentDbError> {
    let started = std::time::Instant::now();
    let mut attempt = 0u32;
    loop {
        attempt += 1;
        let mut tx = match pool.begin_with("BEGIN IMMEDIATE").await {
            Ok(tx) => tx,
            Err(e) => {
                if let Some(delay) = should_retry_sqlite_attempt(&e, attempt, started) {
                    tokio::time::sleep(delay).await;
                    continue;
                }
                return Err(HomeEnrollmentDbError::Db(DbError::Sqlx(e)));
            }
        };

        let result: Result<(), HomeEnrollmentDbError> = async {
            // Expire stale pending requests
            sqlx::query(
                "UPDATE home_enrollment_requests
                 SET status = 'expired'
                 WHERE status = 'pending' AND expires_at_ms <= ?",
            )
            .bind(now_ms)
            .execute(&mut *tx)
            .await?;

            // Refuse if device is already revoked in durable store
            let revoked_count: i64 = sqlx::query_scalar(
                "SELECT COUNT(*) FROM home_revocations
                 WHERE home_id = ? AND revoked_device_michi_id = ?",
            )
            .bind(&rec.home_id)
            .bind(&rec.client_michi_id)
            .fetch_one(&mut *tx)
            .await?;
            if revoked_count > 0 {
                return Err(HomeEnrollmentDbError::MemberRevoked);
            }

            // Supersede any prior pending request from the same device to avoid duplicate queue entries
            sqlx::query(
                "UPDATE home_enrollment_requests
                 SET status = 'expired'
                 WHERE home_id = ? AND client_michi_id = ? AND status = 'pending'",
            )
            .bind(&rec.home_id)
            .bind(&rec.client_michi_id)
            .execute(&mut *tx)
            .await?;

            let active_pending: i64 = sqlx::query_scalar(
                "SELECT COUNT(*) FROM home_enrollment_requests
                 WHERE home_id = ? AND status = 'pending' AND expires_at_ms > ?",
            )
            .bind(&rec.home_id)
            .bind(now_ms)
            .fetch_one(&mut *tx)
            .await?;
            if active_pending >= max_pending {
                return Err(HomeEnrollmentDbError::QueueFull);
            }

            sqlx::query(
                "INSERT INTO home_enrollment_requests (
                    request_id, home_id, client_michi_id, client_public_key, device_name,
                    device_type, requested_roles_json, claim_token_hash, status, membership_json,
                    created_at, expires_at, expires_at_ms, resolved_at
                 ) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
            )
            .bind(&rec.request_id)
            .bind(&rec.home_id)
            .bind(&rec.client_michi_id)
            .bind(&rec.client_public_key)
            .bind(&rec.device_name)
            .bind(&rec.device_type)
            .bind(&rec.requested_roles_json)
            .bind(&rec.claim_token_hash)
            .bind(&rec.status)
            .bind(&rec.membership_json)
            .bind(&rec.created_at)
            .bind(&rec.expires_at)
            .bind(rec.expires_at_ms)
            .bind(&rec.resolved_at)
            .execute(&mut *tx)
            .await?;
            Ok(())
        }
        .await;

        match result {
            Ok(()) => match tx.commit().await {
                Ok(()) => return Ok(()),
                Err(e) => {
                    if let Some(delay) = should_retry_sqlite_attempt(&e, attempt, started) {
                        tokio::time::sleep(delay).await;
                        continue;
                    }
                    return Err(HomeEnrollmentDbError::Db(DbError::Sqlx(e)));
                }
            },
            Err(HomeEnrollmentDbError::Db(DbError::Sqlx(e))) => {
                drop(tx);
                if let Some(delay) = should_retry_sqlite_attempt(&e, attempt, started) {
                    tokio::time::sleep(delay).await;
                    continue;
                }
                return Err(HomeEnrollmentDbError::Db(DbError::Sqlx(e)));
            }
            Err(e) => {
                drop(tx);
                return Err(e);
            }
        }
    }
}

#[allow(clippy::type_complexity)]
fn map_enrollment_row(
    r: (
        String,
        String,
        String,
        String,
        String,
        String,
        String,
        String,
        String,
        Option<String>,
        String,
        String,
        i64,
        Option<String>,
    ),
) -> PersistedHomeEnrollment {
    PersistedHomeEnrollment {
        request_id: r.0,
        home_id: r.1,
        client_michi_id: r.2,
        client_public_key: r.3,
        device_name: r.4,
        device_type: r.5,
        requested_roles_json: r.6,
        claim_token_hash: r.7,
        status: r.8,
        membership_json: r.9,
        created_at: r.10,
        expires_at: r.11,
        expires_at_ms: r.12,
        resolved_at: r.13,
    }
}

pub async fn list_pending_home_enrollments_db(
    pool: &SqlitePool,
    home_id: &str,
    now_ms: i64,
) -> Result<Vec<PersistedHomeEnrollment>, DbError> {
    #[allow(clippy::type_complexity)]
    let rows = sqlx::query_as::<
        _,
        (
            String,
            String,
            String,
            String,
            String,
            String,
            String,
            String,
            String,
            Option<String>,
            String,
            String,
            i64,
            Option<String>,
        ),
    >(
        "SELECT request_id, home_id, client_michi_id, client_public_key, device_name,
                device_type, requested_roles_json, claim_token_hash, status, membership_json,
                created_at, expires_at, expires_at_ms, resolved_at
         FROM home_enrollment_requests
         WHERE home_id = ? AND status = 'pending' AND expires_at_ms > ?
         ORDER BY created_at ASC",
    )
    .bind(home_id)
    .bind(now_ms)
    .fetch_all(pool)
    .await?;
    Ok(rows.into_iter().map(map_enrollment_row).collect())
}

pub async fn get_home_enrollment_by_id_db(
    pool: &SqlitePool,
    request_id: &str,
) -> Result<Option<PersistedHomeEnrollment>, DbError> {
    #[allow(clippy::type_complexity)]
    let row = sqlx::query_as::<
        _,
        (
            String,
            String,
            String,
            String,
            String,
            String,
            String,
            String,
            String,
            Option<String>,
            String,
            String,
            i64,
            Option<String>,
        ),
    >(
        "SELECT request_id, home_id, client_michi_id, client_public_key, device_name,
                device_type, requested_roles_json, claim_token_hash, status, membership_json,
                created_at, expires_at, expires_at_ms, resolved_at
         FROM home_enrollment_requests
         WHERE request_id = ?",
    )
    .bind(request_id)
    .fetch_optional(pool)
    .await?;
    Ok(row.map(map_enrollment_row))
}

async fn allocate_serial_in_conn(
    conn: &mut sqlx::SqliteConnection,
    home_id: &str,
) -> Result<u64, sqlx::Error> {
    let existing_member_max: Option<i64> =
        sqlx::query_scalar("SELECT MAX(serial) FROM home_members WHERE home_id = ?")
            .bind(home_id)
            .fetch_one(&mut *conn)
            .await?;
    let counter_val: Option<i64> =
        sqlx::query_scalar("SELECT last_serial FROM home_serial_counters WHERE home_id = ?")
            .bind(home_id)
            .fetch_optional(&mut *conn)
            .await?;
    let base = existing_member_max
        .unwrap_or(1)
        .max(counter_val.unwrap_or(1))
        .max(1);
    let next = base + 1;
    sqlx::query(
        "INSERT INTO home_serial_counters (home_id, last_serial) VALUES (?, ?)
         ON CONFLICT(home_id) DO UPDATE SET last_serial = excluded.last_serial",
    )
    .bind(home_id)
    .bind(next)
    .execute(&mut *conn)
    .await?;
    Ok(next as u64)
}

/// Atomically approves a pending Home enrollment inside a SQLx-managed SQLite
/// `BEGIN IMMEDIATE` transaction (automatic rollback on cancellation/error) with
/// bounded transient retry on `SQLITE_BUSY`/`SQLITE_BUSY_SNAPSHOT`, preventing
/// double-approval races, duplicate serial numbers, and approving concurrently
/// revoked devices.
pub async fn approve_home_enrollment_atomic_db<T, F>(
    pool: &SqlitePool,
    home_id: &str,
    request_id: &str,
    now_ms: i64,
    issued_at: &str,
    claim_ttl_ms: i64,
    mut sign_membership: F,
) -> Result<(PersistedHomeEnrollment, T), HomeEnrollmentDbError>
where
    F: FnMut(&PersistedHomeEnrollment, u64) -> Result<(T, String, String), HomeEnrollmentDbError>,
{
    let started = std::time::Instant::now();
    let mut attempt = 0u32;
    loop {
        attempt += 1;
        let mut tx = match pool.begin_with("BEGIN IMMEDIATE").await {
            Ok(tx) => tx,
            Err(e) => {
                if let Some(delay) = should_retry_sqlite_attempt(&e, attempt, started) {
                    tokio::time::sleep(delay).await;
                    continue;
                }
                return Err(HomeEnrollmentDbError::Db(DbError::Sqlx(e)));
            }
        };

        let result: Result<(PersistedHomeEnrollment, T), HomeEnrollmentDbError> = async {
            #[allow(clippy::type_complexity)]
            let row = sqlx::query_as::<
                _,
                (
                    String,
                    String,
                    String,
                    String,
                    String,
                    String,
                    String,
                    String,
                    String,
                    Option<String>,
                    String,
                    String,
                    i64,
                    Option<String>,
                ),
            >(
                "SELECT request_id, home_id, client_michi_id, client_public_key, device_name,
                        device_type, requested_roles_json, claim_token_hash, status, membership_json,
                        created_at, expires_at, expires_at_ms, resolved_at
                 FROM home_enrollment_requests
                 WHERE request_id = ? AND home_id = ?",
            )
            .bind(request_id)
            .bind(home_id)
            .fetch_optional(&mut *tx)
            .await?
            .map(map_enrollment_row)
            .ok_or(HomeEnrollmentDbError::NotFound)?;

            if row.status != "pending" {
                return Err(HomeEnrollmentDbError::AlreadyResolved);
            }
            if row.expires_at_ms <= now_ms {
                sqlx::query(
                    "UPDATE home_enrollment_requests SET status = 'expired' WHERE request_id = ?",
                )
                .bind(request_id)
                .execute(&mut *tx)
                .await?;
                return Err(HomeEnrollmentDbError::Expired);
            }

            let revoked_count: i64 = sqlx::query_scalar(
                "SELECT COUNT(*) FROM home_revocations
                 WHERE home_id = ? AND revoked_device_michi_id = ?",
            )
            .bind(home_id)
            .bind(&row.client_michi_id)
            .fetch_one(&mut *tx)
            .await?;
            if revoked_count > 0 {
                return Err(HomeEnrollmentDbError::MemberRevoked);
            }

            let serial = allocate_serial_in_conn(&mut tx, home_id).await?;
            let (membership_val, granted_roles_json, membership_json) =
                sign_membership(&row, serial)?;

            sqlx::query(
                "INSERT INTO home_members (
                    device_michi_id, home_id, device_public_key, device_name, device_type,
                    roles_json, membership_json, serial, issued_at, revoked, last_seen_at, created_at
                 ) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, 0, ?, ?)
                 ON CONFLICT(device_michi_id) DO UPDATE SET
                    home_id = excluded.home_id,
                    device_public_key = excluded.device_public_key,
                    device_name = excluded.device_name,
                    device_type = excluded.device_type,
                    roles_json = excluded.roles_json,
                    membership_json = excluded.membership_json,
                    serial = excluded.serial,
                    issued_at = excluded.issued_at,
                    revoked = 0,
                    last_seen_at = excluded.last_seen_at",
            )
            .bind(&row.client_michi_id)
            .bind(home_id)
            .bind(&row.client_public_key)
            .bind(&row.device_name)
            .bind(&row.device_type)
            .bind(&granted_roles_json)
            .bind(&membership_json)
            .bind(serial as i64)
            .bind(issued_at)
            .bind(issued_at)
            .bind(issued_at)
            .execute(&mut *tx)
            .await?;

            let new_exp_ms = now_ms.saturating_add(claim_ttl_ms);
            sqlx::query(
                "UPDATE home_enrollment_requests
                 SET status = 'approved',
                     membership_json = ?,
                     expires_at_ms = ?,
                     resolved_at = ?
                 WHERE request_id = ?",
            )
            .bind(&membership_json)
            .bind(new_exp_ms)
            .bind(issued_at)
            .bind(request_id)
            .execute(&mut *tx)
            .await?;

            let mut updated = row;
            updated.status = "approved".to_string();
            updated.membership_json = Some(membership_json);
            updated.expires_at_ms = new_exp_ms;
            updated.resolved_at = Some(issued_at.to_string());
            Ok((updated, membership_val))
        }
        .await;

        match result {
            Ok(val) => match tx.commit().await {
                Ok(()) => return Ok(val),
                Err(e) => {
                    if let Some(delay) = should_retry_sqlite_attempt(&e, attempt, started) {
                        tokio::time::sleep(delay).await;
                        continue;
                    }
                    return Err(HomeEnrollmentDbError::Db(DbError::Sqlx(e)));
                }
            },
            Err(HomeEnrollmentDbError::Expired) => {
                // Commit the status='expired' transition cleanly before returning Expired.
                let _ = tx.commit().await;
                return Err(HomeEnrollmentDbError::Expired);
            }
            Err(HomeEnrollmentDbError::Db(DbError::Sqlx(e))) => {
                drop(tx);
                if let Some(delay) = should_retry_sqlite_attempt(&e, attempt, started) {
                    tokio::time::sleep(delay).await;
                    continue;
                }
                return Err(HomeEnrollmentDbError::Db(DbError::Sqlx(e)));
            }
            Err(e) => {
                drop(tx);
                return Err(e);
            }
        }
    }
}

/// Atomically allocates a monotonic serial and persists a directly-enrolled Home member
/// inside a SQLx-managed `BEGIN IMMEDIATE` transaction with bounded transient retry.
#[allow(clippy::too_many_arguments)]
pub async fn direct_enroll_home_member_atomic_db<T, F>(
    pool: &SqlitePool,
    home_id: &str,
    device_michi_id: &str,
    device_public_key: &str,
    device_name: &str,
    device_type: &str,
    roles_json: &str,
    issued_at: &str,
    mut sign_membership: F,
) -> Result<T, HomeEnrollmentDbError>
where
    F: FnMut(u64) -> Result<(T, String), HomeEnrollmentDbError>,
{
    let started = std::time::Instant::now();
    let mut attempt = 0u32;
    loop {
        attempt += 1;
        let mut tx = match pool.begin_with("BEGIN IMMEDIATE").await {
            Ok(tx) => tx,
            Err(e) => {
                if let Some(delay) = should_retry_sqlite_attempt(&e, attempt, started) {
                    tokio::time::sleep(delay).await;
                    continue;
                }
                return Err(HomeEnrollmentDbError::Db(DbError::Sqlx(e)));
            }
        };

        let result: Result<T, HomeEnrollmentDbError> = async {
            let revoked_count: i64 = sqlx::query_scalar(
                "SELECT COUNT(*) FROM home_revocations
                 WHERE home_id = ? AND revoked_device_michi_id = ?",
            )
            .bind(home_id)
            .bind(device_michi_id)
            .fetch_one(&mut *tx)
            .await?;
            if revoked_count > 0 {
                return Err(HomeEnrollmentDbError::MemberRevoked);
            }

            let serial = allocate_serial_in_conn(&mut tx, home_id).await?;
            let (membership_val, membership_json) = sign_membership(serial)?;

            sqlx::query(
                "INSERT INTO home_members (
                    device_michi_id, home_id, device_public_key, device_name, device_type,
                    roles_json, membership_json, serial, issued_at, revoked, last_seen_at, created_at
                 ) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, 0, ?, ?)
                 ON CONFLICT(device_michi_id) DO UPDATE SET
                    home_id = excluded.home_id,
                    device_public_key = excluded.device_public_key,
                    device_name = excluded.device_name,
                    device_type = excluded.device_type,
                    roles_json = excluded.roles_json,
                    membership_json = excluded.membership_json,
                    serial = excluded.serial,
                    issued_at = excluded.issued_at,
                    revoked = 0,
                    last_seen_at = excluded.last_seen_at",
            )
            .bind(device_michi_id)
            .bind(home_id)
            .bind(device_public_key)
            .bind(device_name)
            .bind(device_type)
            .bind(roles_json)
            .bind(&membership_json)
            .bind(serial as i64)
            .bind(issued_at)
            .bind(issued_at)
            .bind(issued_at)
            .execute(&mut *tx)
            .await?;

            Ok(membership_val)
        }
        .await;

        match result {
            Ok(val) => match tx.commit().await {
                Ok(()) => return Ok(val),
                Err(e) => {
                    if let Some(delay) = should_retry_sqlite_attempt(&e, attempt, started) {
                        tokio::time::sleep(delay).await;
                        continue;
                    }
                    return Err(HomeEnrollmentDbError::Db(DbError::Sqlx(e)));
                }
            },
            Err(HomeEnrollmentDbError::Db(DbError::Sqlx(e))) => {
                drop(tx);
                if let Some(delay) = should_retry_sqlite_attempt(&e, attempt, started) {
                    tokio::time::sleep(delay).await;
                    continue;
                }
                return Err(HomeEnrollmentDbError::Db(DbError::Sqlx(e)));
            }
            Err(e) => {
                drop(tx);
                return Err(e);
            }
        }
    }
}

pub async fn reject_home_enrollment_db(
    pool: &SqlitePool,
    home_id: &str,
    request_id: &str,
    now_ms: i64,
    resolved_at: &str,
) -> Result<(), HomeEnrollmentDbError> {
    let res = sqlx::query(
        "UPDATE home_enrollment_requests
         SET status = 'rejected', membership_json = NULL, resolved_at = ?
         WHERE request_id = ? AND home_id = ? AND status = 'pending' AND expires_at_ms > ?",
    )
    .bind(resolved_at)
    .bind(request_id)
    .bind(home_id)
    .bind(now_ms)
    .execute(pool)
    .await?;
    if res.rows_affected() == 0 {
        return Err(HomeEnrollmentDbError::NotFound);
    }
    Ok(())
}

pub async fn reject_enrollments_for_device_db(
    pool: &SqlitePool,
    home_id: &str,
    device_michi_id: &str,
    resolved_at: &str,
) -> Result<(), DbError> {
    sqlx::query(
        "UPDATE home_enrollment_requests
         SET status = 'rejected', membership_json = NULL, resolved_at = ?
         WHERE home_id = ? AND client_michi_id = ? AND status IN ('pending', 'approved')",
    )
    .bind(resolved_at)
    .bind(home_id)
    .bind(device_michi_id)
    .execute(pool)
    .await?;
    Ok(())
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct PersistedReceiver {
    pub id: String,
    pub name: String,
    pub device_type: String,
    pub base_url: String,
    pub paired: bool,
    pub online: bool,
    pub audio_capabilities: String,
    pub last_seen: Option<String>,
    pub paired_at: Option<String>,
    pub created_at: String,
    pub updated_at: String,
    #[serde(default)]
    pub michi_id: Option<String>,
    #[serde(default)]
    pub capabilities_json: Option<String>,
    #[serde(default)]
    pub capabilities_observed_at: Option<String>,
    #[serde(default)]
    pub authority_supported: bool,
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct PersistedReceiverCredential {
    pub receiver_id: String,
    pub ciphertext: Vec<u8>,
    pub nonce: Vec<u8>,
    pub version: i64,
    pub created_at: String,
    pub updated_at: String,
}

pub async fn upsert_receiver_db(pool: &SqlitePool, rec: &PersistedReceiver) -> Result<(), DbError> {
    sqlx::query(
        "INSERT INTO receivers (id, name, device_type, base_url, paired, online, audio_capabilities, last_seen, paired_at, created_at, updated_at, michi_id, capabilities_json, capabilities_observed_at, authority_supported)
         VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)
         ON CONFLICT(id) DO UPDATE SET
            name = excluded.name,
            device_type = excluded.device_type,
            base_url = excluded.base_url,
            paired = excluded.paired,
            online = excluded.online,
            audio_capabilities = excluded.audio_capabilities,
            last_seen = excluded.last_seen,
            paired_at = excluded.paired_at,
            updated_at = excluded.updated_at,
            michi_id = excluded.michi_id,
            capabilities_json = excluded.capabilities_json,
            capabilities_observed_at = excluded.capabilities_observed_at,
            authority_supported = excluded.authority_supported"
    )
    .bind(&rec.id)
    .bind(&rec.name)
    .bind(&rec.device_type)
    .bind(&rec.base_url)
    .bind(if rec.paired { 1 } else { 0 })
    .bind(if rec.online { 1 } else { 0 })
    .bind(&rec.audio_capabilities)
    .bind(&rec.last_seen)
    .bind(&rec.paired_at)
    .bind(&rec.created_at)
    .bind(&rec.updated_at)
    .bind(&rec.michi_id)
    .bind(rec.capabilities_json.as_deref().unwrap_or("{}"))
    .bind(&rec.capabilities_observed_at)
    .bind(if rec.authority_supported { 1 } else { 0 })
    .execute(pool)
    .await?;

    Ok(())
}

pub async fn list_receivers_db(pool: &SqlitePool) -> Result<Vec<PersistedReceiver>, DbError> {
    let rows = sqlx::query(
        "SELECT id, name, device_type, COALESCE(base_url, '') as base_url, paired, online, COALESCE(audio_capabilities, '{}') as audio_capabilities, last_seen, paired_at, created_at, COALESCE(updated_at, created_at) as updated_at, michi_id, capabilities_json, capabilities_observed_at, authority_supported
         FROM receivers ORDER BY name ASC"
    )
    .fetch_all(pool)
    .await?;

    let mut receivers = Vec::new();
    for row in rows {
        use sqlx::Row;
        let id: String = row.get("id");
        let name: String = row.get("name");
        let device_type: String = row.get("device_type");
        let base_url: String = row.get("base_url");
        let paired: i64 = row.get("paired");
        let online: i64 = row.get("online");
        let audio_capabilities: String = row.get("audio_capabilities");
        let last_seen: Option<String> = row.get("last_seen");
        let paired_at: Option<String> = row.get("paired_at");
        let created_at: String = row.get("created_at");
        let updated_at: String = row.get("updated_at");
        let michi_id: Option<String> = row.try_get("michi_id").ok();
        let capabilities_json: Option<String> = row.try_get("capabilities_json").ok();
        let capabilities_observed_at: Option<String> = row.try_get("capabilities_observed_at").ok();
        let authority_supported: bool = row
            .try_get::<i64, _>("authority_supported")
            .map(|v| v != 0)
            .unwrap_or(false);

        receivers.push(PersistedReceiver {
            id,
            name,
            device_type,
            base_url,
            paired: paired != 0,
            online: online != 0,
            audio_capabilities,
            last_seen,
            paired_at,
            created_at,
            updated_at,
            michi_id,
            capabilities_json,
            capabilities_observed_at,
            authority_supported,
        });
    }

    Ok(receivers)
}

pub async fn get_receiver_db(
    pool: &SqlitePool,
    id: &str,
) -> Result<Option<PersistedReceiver>, DbError> {
    let row_opt = sqlx::query(
        "SELECT id, name, device_type, COALESCE(base_url, '') as base_url, paired, online, COALESCE(audio_capabilities, '{}') as audio_capabilities, last_seen, paired_at, created_at, COALESCE(updated_at, created_at) as updated_at, michi_id, capabilities_json, capabilities_observed_at, authority_supported
         FROM receivers WHERE id = ?"
    )
    .bind(id)
    .fetch_optional(pool)
    .await?;

    if let Some(row) = row_opt {
        use sqlx::Row;
        let id: String = row.get("id");
        let name: String = row.get("name");
        let device_type: String = row.get("device_type");
        let base_url: String = row.get("base_url");
        let paired: i64 = row.get("paired");
        let online: i64 = row.get("online");
        let audio_capabilities: String = row.get("audio_capabilities");
        let last_seen: Option<String> = row.get("last_seen");
        let paired_at: Option<String> = row.get("paired_at");
        let created_at: String = row.get("created_at");
        let updated_at: String = row.get("updated_at");
        let michi_id: Option<String> = row.try_get("michi_id").ok();
        let capabilities_json: Option<String> = row.try_get("capabilities_json").ok();
        let capabilities_observed_at: Option<String> = row.try_get("capabilities_observed_at").ok();
        let authority_supported: bool = row
            .try_get::<i64, _>("authority_supported")
            .map(|v| v != 0)
            .unwrap_or(false);

        Ok(Some(PersistedReceiver {
            id,
            name,
            device_type,
            base_url,
            paired: paired != 0,
            online: online != 0,
            audio_capabilities,
            last_seen,
            paired_at,
            created_at,
            updated_at,
            michi_id,
            capabilities_json,
            capabilities_observed_at,
            authority_supported,
        }))
    } else {
        Ok(None)
    }
}

pub async fn delete_receiver_db(pool: &SqlitePool, id: &str) -> Result<bool, DbError> {
    let res = sqlx::query("DELETE FROM receivers WHERE id = ?")
        .bind(id)
        .execute(pool)
        .await?;
    Ok(res.rows_affected() > 0)
}

pub async fn save_receiver_credential_db(
    pool: &SqlitePool,
    cred: &PersistedReceiverCredential,
) -> Result<(), DbError> {
    sqlx::query(
        "INSERT INTO receiver_credentials (receiver_id, ciphertext, nonce, version, created_at, updated_at)
         VALUES (?, ?, ?, ?, ?, ?)
         ON CONFLICT(receiver_id) DO UPDATE SET
            ciphertext = excluded.ciphertext,
            nonce = excluded.nonce,
            version = excluded.version,
            updated_at = excluded.updated_at"
    )
    .bind(&cred.receiver_id)
    .bind(&cred.ciphertext)
    .bind(&cred.nonce)
    .bind(cred.version)
    .bind(&cred.created_at)
    .bind(&cred.updated_at)
    .execute(pool)
    .await?;

    Ok(())
}

pub async fn persist_paired_receiver_transaction(
    pool: &SqlitePool,
    rec: &PersistedReceiver,
    cred: &PersistedReceiverCredential,
) -> Result<(), DbError> {
    let started = std::time::Instant::now();
    let mut attempt = 0u32;
    loop {
        attempt += 1;
        let mut tx = match pool.begin_with("BEGIN IMMEDIATE").await {
            Ok(tx) => tx,
            Err(e) => {
                if let Some(delay) = should_retry_sqlite_attempt(&e, attempt, started) {
                    tokio::time::sleep(delay).await;
                    continue;
                }
                return Err(DbError::Sqlx(e));
            }
        };

        let result: Result<(), sqlx::Error> = async {
            sqlx::query(
                "INSERT INTO receivers (id, name, device_type, base_url, paired, online, audio_capabilities, last_seen, paired_at, created_at, updated_at, michi_id, capabilities_json, capabilities_observed_at, authority_supported)
                 VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)
                 ON CONFLICT(id) DO UPDATE SET
                    name = excluded.name,
                    device_type = excluded.device_type,
                    base_url = excluded.base_url,
                    paired = excluded.paired,
                    online = excluded.online,
                    audio_capabilities = excluded.audio_capabilities,
                    last_seen = excluded.last_seen,
                    paired_at = excluded.paired_at,
                    updated_at = excluded.updated_at,
                    michi_id = excluded.michi_id,
                    capabilities_json = excluded.capabilities_json,
                    capabilities_observed_at = excluded.capabilities_observed_at,
                    authority_supported = excluded.authority_supported"
            )
            .bind(&rec.id)
            .bind(&rec.name)
            .bind(&rec.device_type)
            .bind(&rec.base_url)
            .bind(if rec.paired { 1 } else { 0 })
            .bind(if rec.online { 1 } else { 0 })
            .bind(&rec.audio_capabilities)
            .bind(&rec.last_seen)
            .bind(&rec.paired_at)
            .bind(&rec.created_at)
            .bind(&rec.updated_at)
            .bind(&rec.michi_id)
            .bind(rec.capabilities_json.as_deref().unwrap_or("{}"))
            .bind(&rec.capabilities_observed_at)
            .bind(if rec.authority_supported { 1 } else { 0 })
            .execute(&mut *tx)
            .await?;

            sqlx::query(
                "INSERT INTO receiver_credentials (receiver_id, ciphertext, nonce, version, created_at, updated_at)
                 VALUES (?, ?, ?, ?, ?, ?)
                 ON CONFLICT(receiver_id) DO UPDATE SET
                    ciphertext = excluded.ciphertext,
                    nonce = excluded.nonce,
                    version = excluded.version,
                    updated_at = excluded.updated_at"
            )
            .bind(&cred.receiver_id)
            .bind(&cred.ciphertext)
            .bind(&cred.nonce)
            .bind(cred.version)
            .bind(&cred.created_at)
            .bind(&cred.updated_at)
            .execute(&mut *tx)
            .await?;
            Ok(())
        }
        .await;

        match result {
            Ok(()) => match tx.commit().await {
                Ok(()) => return Ok(()),
                Err(e) => {
                    if let Some(delay) = should_retry_sqlite_attempt(&e, attempt, started) {
                        tokio::time::sleep(delay).await;
                        continue;
                    }
                    return Err(DbError::Sqlx(e));
                }
            },
            Err(e) => {
                drop(tx);
                if let Some(delay) = should_retry_sqlite_attempt(&e, attempt, started) {
                    tokio::time::sleep(delay).await;
                    continue;
                }
                return Err(DbError::Sqlx(e));
            }
        }
    }
}

pub async fn get_receiver_credential_db(
    pool: &SqlitePool,
    receiver_id: &str,
) -> Result<Option<PersistedReceiverCredential>, DbError> {
    let row_opt = sqlx::query(
        "SELECT receiver_id, ciphertext, nonce, version, created_at, updated_at
         FROM receiver_credentials WHERE receiver_id = ?",
    )
    .bind(receiver_id)
    .fetch_optional(pool)
    .await?;

    if let Some(row) = row_opt {
        use sqlx::Row;
        let receiver_id: String = row.get("receiver_id");
        let ciphertext: Vec<u8> = row.get("ciphertext");
        let nonce: Vec<u8> = row.get("nonce");
        let version: i64 = row.get("version");
        let created_at: String = row.get("created_at");
        let updated_at: String = row.get("updated_at");

        Ok(Some(PersistedReceiverCredential {
            receiver_id,
            ciphertext,
            nonce,
            version,
            created_at,
            updated_at,
        }))
    } else {
        Ok(None)
    }
}

pub async fn delete_receiver_credential_db(
    pool: &SqlitePool,
    receiver_id: &str,
) -> Result<bool, DbError> {
    let res = sqlx::query("DELETE FROM receiver_credentials WHERE receiver_id = ?")
        .bind(receiver_id)
        .execute(pool)
        .await?;
    Ok(res.rows_affected() > 0)
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct PairingJournalEntry {
    pub pairing_id: String,
    pub receiver_id: String,
    pub base_url: String,
    pub michi_id: String,
    pub remote_session_id: Option<String>,
    pub token_ciphertext: Option<Vec<u8>>,
    pub token_nonce: Option<Vec<u8>>,
    pub state: String,
    pub error_reason: Option<String>,
    pub created_at: String,
    pub updated_at: String,
}

pub async fn record_pairing_journal_start_db(
    pool: &SqlitePool,
    pairing_id: &str,
    receiver_id: &str,
    base_url: &str,
    michi_id: &str,
    remote_session_id: Option<&str>,
) -> Result<(), DbError> {
    let now = chrono::Utc::now().to_rfc3339();
    sqlx::query(
        "INSERT INTO receiver_pairing_journal (pairing_id, receiver_id, base_url, michi_id, remote_session_id, state, created_at, updated_at)
         VALUES (?, ?, ?, ?, ?, 'started', ?, ?)
         ON CONFLICT(pairing_id) DO UPDATE SET
            receiver_id = excluded.receiver_id,
            base_url = excluded.base_url,
            michi_id = excluded.michi_id,
            remote_session_id = excluded.remote_session_id,
            updated_at = excluded.updated_at",
    )
    .bind(pairing_id)
    .bind(receiver_id)
    .bind(base_url)
    .bind(michi_id)
    .bind(remote_session_id)
    .bind(&now)
    .bind(&now)
    .execute(pool)
    .await?;
    Ok(())
}

pub async fn record_pairing_journal_confirm_sent_db(
    pool: &SqlitePool,
    pairing_id: &str,
) -> Result<(), DbError> {
    let now = chrono::Utc::now().to_rfc3339();
    sqlx::query(
        "UPDATE receiver_pairing_journal
         SET state = 'confirm_sent', updated_at = ?
         WHERE pairing_id = ?",
    )
    .bind(&now)
    .bind(pairing_id)
    .execute(pool)
    .await?;
    Ok(())
}

pub async fn record_pairing_journal_outcome_unknown_db(
    pool: &SqlitePool,
    pairing_id: &str,
    error_reason: &str,
) -> Result<(), DbError> {
    let now = chrono::Utc::now().to_rfc3339();
    sqlx::query(
        "UPDATE receiver_pairing_journal
         SET state = 'remote_outcome_unknown', error_reason = ?, updated_at = ?
         WHERE pairing_id = ?",
    )
    .bind(error_reason)
    .bind(&now)
    .bind(pairing_id)
    .execute(pool)
    .await?;
    Ok(())
}

pub async fn record_pairing_journal_token_received_db(
    pool: &SqlitePool,
    pairing_id: &str,
    ciphertext: &[u8],
    nonce: &[u8],
) -> Result<(), DbError> {
    let now = chrono::Utc::now().to_rfc3339();
    sqlx::query(
        "UPDATE receiver_pairing_journal
         SET state = 'token_received', token_ciphertext = ?, token_nonce = ?, updated_at = ?
         WHERE pairing_id = ?",
    )
    .bind(ciphertext)
    .bind(nonce)
    .bind(&now)
    .bind(pairing_id)
    .execute(pool)
    .await?;
    Ok(())
}

pub async fn record_pairing_journal_completed_db(
    pool: &SqlitePool,
    pairing_id: &str,
) -> Result<(), DbError> {
    let now = chrono::Utc::now().to_rfc3339();
    sqlx::query(
        "UPDATE receiver_pairing_journal
         SET state = 'persisted', updated_at = ?
         WHERE pairing_id = ?",
    )
    .bind(&now)
    .bind(pairing_id)
    .execute(pool)
    .await?;
    Ok(())
}

pub async fn record_pairing_journal_failed_db(
    pool: &SqlitePool,
    pairing_id: &str,
    error_reason: &str,
) -> Result<(), DbError> {
    let now = chrono::Utc::now().to_rfc3339();
    sqlx::query(
        "UPDATE receiver_pairing_journal
         SET state = 'failed', error_reason = ?, updated_at = ?
         WHERE pairing_id = ?",
    )
    .bind(error_reason)
    .bind(&now)
    .bind(pairing_id)
    .execute(pool)
    .await?;
    Ok(())
}

pub async fn record_pairing_journal_recovery_required_db(
    pool: &SqlitePool,
    pairing_id: &str,
    error_reason: &str,
) -> Result<(), DbError> {
    let now = chrono::Utc::now().to_rfc3339();
    sqlx::query(
        "UPDATE receiver_pairing_journal
         SET state = 'recovery_required', error_reason = ?, updated_at = ?
         WHERE pairing_id = ?",
    )
    .bind(error_reason)
    .bind(&now)
    .bind(pairing_id)
    .execute(pool)
    .await?;
    Ok(())
}

pub async fn get_pairing_journal_entry_db(
    pool: &SqlitePool,
    pairing_id: &str,
) -> Result<Option<PairingJournalEntry>, DbError> {
    use sqlx::Row;
    let row_opt = sqlx::query(
        "SELECT pairing_id, receiver_id, base_url, michi_id, remote_session_id, token_ciphertext, token_nonce, state, error_reason, created_at, updated_at
         FROM receiver_pairing_journal WHERE pairing_id = ?",
    )
    .bind(pairing_id)
    .fetch_optional(pool)
    .await?;

    if let Some(row) = row_opt {
        Ok(Some(PairingJournalEntry {
            pairing_id: row.get("pairing_id"),
            receiver_id: row.get("receiver_id"),
            base_url: row.get("base_url"),
            michi_id: row.get("michi_id"),
            remote_session_id: row.get("remote_session_id"),
            token_ciphertext: row.get("token_ciphertext"),
            token_nonce: row.get("token_nonce"),
            state: row.get("state"),
            error_reason: row.get("error_reason"),
            created_at: row.get("created_at"),
            updated_at: row.get("updated_at"),
        }))
    } else {
        Ok(None)
    }
}

pub async fn list_unrecovered_pairing_journals_db(
    pool: &SqlitePool,
) -> Result<Vec<PairingJournalEntry>, DbError> {
    use sqlx::Row;
    let rows = sqlx::query(
        "SELECT pairing_id, receiver_id, base_url, michi_id, remote_session_id, token_ciphertext, token_nonce, state, error_reason, created_at, updated_at
         FROM receiver_pairing_journal
         WHERE state IN ('confirm_sent', 'remote_outcome_unknown', 'token_received', 'recovery_required')
         ORDER BY created_at ASC",
    )
    .fetch_all(pool)
    .await?;

    let mut out = Vec::with_capacity(rows.len());
    for row in rows {
        out.push(PairingJournalEntry {
            pairing_id: row.get("pairing_id"),
            receiver_id: row.get("receiver_id"),
            base_url: row.get("base_url"),
            michi_id: row.get("michi_id"),
            remote_session_id: row.get("remote_session_id"),
            token_ciphertext: row.get("token_ciphertext"),
            token_nonce: row.get("token_nonce"),
            state: row.get("state"),
            error_reason: row.get("error_reason"),
            created_at: row.get("created_at"),
            updated_at: row.get("updated_at"),
        });
    }
    Ok(out)
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct PersistedHomeRevocation {
    pub id: String,
    pub home_id: String,
    pub revoked_device_michi_id: String,
    pub revoked_at: String,
    pub reason: String,
    pub version: i64,
    pub signature: String,
    pub signed_payload: String,
    pub created_at: String,
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct PersistedRevocationOutboxEntry {
    pub id: String,
    pub revocation_id: String,
    pub home_id: String,
    pub receiver_id: String,
    pub receiver_michi_id: String,
    pub target_endpoint: String,
    pub status: String,
    pub attempt_count: i64,
    pub last_attempt_at: Option<String>,
    pub next_attempt_at: Option<String>,
    pub last_error: Option<String>,
    pub acknowledged_at: Option<String>,
    pub created_at: String,
}

async fn apply_revocation_side_effects_in_tx(
    tx: &mut sqlx::Transaction<'_, sqlx::Sqlite>,
    home_id: &str,
    device_michi_id: &str,
    effective_revocation_id: &str,
    now: &str,
    targets: &[(String, String, String)],
    is_idempotent_dup: bool,
) -> Result<(), sqlx::Error> {
    // Atomically mark member revoked and reject any pending/approved enrollment requests
    // inside the same BEGIN IMMEDIATE transaction as home_revocations.
    sqlx::query("UPDATE home_members SET revoked = 1 WHERE home_id = ? AND device_michi_id = ?")
        .bind(home_id)
        .bind(device_michi_id)
        .execute(&mut **tx)
        .await?;

    sqlx::query(
        "UPDATE home_enrollment_requests
         SET status = 'rejected', membership_json = NULL, resolved_at = ?
         WHERE home_id = ? AND client_michi_id = ? AND status IN ('pending', 'approved')",
    )
    .bind(now)
    .bind(home_id)
    .bind(device_michi_id)
    .execute(&mut **tx)
    .await?;

    for (receiver_id, receiver_michi_id, target_endpoint) in targets {
        let outbox_id = uuid::Uuid::new_v4().to_string();
        if is_idempotent_dup {
            // Idempotent duplicate of the exact same revocation version:
            // insert for any brand-new target receiver, update target_endpoint if changed,
            // but NEVER reset status='acknowledged' / acknowledged_at on already-acked receivers.
            sqlx::query(
                "INSERT INTO revocation_outbox (id, revocation_id, home_id, receiver_id, receiver_michi_id, target_endpoint, status, attempt_count, next_attempt_at, created_at)
                 VALUES (?, ?, ?, ?, ?, ?, 'pending', 0, ?, ?)
                 ON CONFLICT(revocation_id, receiver_id) DO UPDATE SET
                    target_endpoint = excluded.target_endpoint",
            )
            .bind(&outbox_id)
            .bind(effective_revocation_id)
            .bind(home_id)
            .bind(receiver_id)
            .bind(receiver_michi_id)
            .bind(target_endpoint)
            .bind(now)
            .bind(now)
            .execute(&mut **tx)
            .await?;
        } else {
            // New revocation or strictly newer monotonic version: queue/re-queue delivery.
            sqlx::query(
                "INSERT INTO revocation_outbox (id, revocation_id, home_id, receiver_id, receiver_michi_id, target_endpoint, status, attempt_count, next_attempt_at, created_at)
                 VALUES (?, ?, ?, ?, ?, ?, 'pending', 0, ?, ?)
                 ON CONFLICT(revocation_id, receiver_id) DO UPDATE SET
                    target_endpoint = excluded.target_endpoint,
                    status = 'pending',
                    attempt_count = 0,
                    acknowledged_at = NULL,
                    last_error = NULL,
                    next_attempt_at = excluded.next_attempt_at",
            )
            .bind(&outbox_id)
            .bind(effective_revocation_id)
            .bind(home_id)
            .bind(receiver_id)
            .bind(receiver_michi_id)
            .bind(target_endpoint)
            .bind(now)
            .bind(now)
            .execute(&mut **tx)
            .await?;
        }
    }

    Ok(())
}

/// Atomically persists a signed Home revocation together with `home_members.revoked = 1`,
/// pending enrollment rejection, and `revocation_outbox` rows inside a SQLx-managed
/// `BEGIN IMMEDIATE` transaction with bounded transient retry on `SQLITE_BUSY` /
/// `SQLITE_BUSY_SNAPSHOT` (eliminating SQLite 517 deferred-snapshot upgrade failures).
///
/// Monotonicity & idempotency contract:
/// - `candidate.version < existing.version` -> `Err(DbError::InvalidData)` (never retried)
/// - `candidate.version == existing.version`:
///   - identical `signature` AND `signed_payload` -> idempotent `Ok(())` (preserves ACKed outbox)
///   - differing `signature` OR `signed_payload` -> `Err(DbError::InvalidData)` (equivocation rejected)
/// - `candidate.version > existing.version` -> monotonic update + outbox re-queue.
pub async fn persist_home_revocation_transaction(
    pool: &SqlitePool,
    revocation: &PersistedHomeRevocation,
    targets: &[(String, String, String)], // (receiver_id, receiver_michi_id, target_endpoint)
) -> Result<(), DbError> {
    use sqlx::Row;

    if revocation.version < 1 {
        return Err(DbError::InvalidData(format!(
            "Invalid revocation version {}: must be >= 1",
            revocation.version
        )));
    }

    let started = std::time::Instant::now();
    let mut attempt = 0u32;
    loop {
        attempt += 1;
        let mut tx = match pool.begin_with("BEGIN IMMEDIATE").await {
            Ok(tx) => tx,
            Err(e) => {
                if let Some(delay) = should_retry_sqlite_attempt(&e, attempt, started) {
                    tokio::time::sleep(delay).await;
                    continue;
                }
                return Err(DbError::Sqlx(e));
            }
        };

        let result: Result<(), DbError> = async {
            let existing_row = sqlx::query(
                "SELECT id, version, signature, signed_payload
                 FROM home_revocations
                 WHERE home_id = ? AND revoked_device_michi_id = ?",
            )
            .bind(&revocation.home_id)
            .bind(&revocation.revoked_device_michi_id)
            .fetch_optional(&mut *tx)
            .await?;

            let (effective_revocation_id, is_idempotent_dup): (String, bool) =
                if let Some(row) = existing_row {
                    let existing_id: String = row.get("id");
                    let existing_version: i64 = row.get("version");
                    let existing_signature: String = row.get("signature");
                    let existing_signed_payload: String = row.get("signed_payload");

                    if revocation.version < existing_version {
                        return Err(DbError::InvalidData(format!(
                            "Non-monotonic revocation version: candidate version {} < existing version {}",
                            revocation.version, existing_version
                        )));
                    }

                    if revocation.version == existing_version {
                        if revocation.signature == existing_signature
                            && revocation.signed_payload == existing_signed_payload
                        {
                            // Idempotent duplicate: already persisted identical revocation
                            (existing_id, true)
                        } else {
                            return Err(DbError::InvalidData(format!(
                                "Conflicting revocation payload or signature for existing version {existing_version}"
                            )));
                        }
                    } else {
                        sqlx::query(
                            "UPDATE home_revocations SET
                                revoked_at = ?,
                                reason = ?,
                                version = ?,
                                signature = ?,
                                signed_payload = ?
                             WHERE id = ?",
                        )
                        .bind(&revocation.revoked_at)
                        .bind(&revocation.reason)
                        .bind(revocation.version)
                        .bind(&revocation.signature)
                        .bind(&revocation.signed_payload)
                        .bind(&existing_id)
                        .execute(&mut *tx)
                        .await?;
                        (existing_id, false)
                    }
                } else {
                    sqlx::query(
                        "INSERT INTO home_revocations (id, home_id, revoked_device_michi_id, revoked_at, reason, version, signature, signed_payload, created_at)
                         VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?)",
                    )
                    .bind(&revocation.id)
                    .bind(&revocation.home_id)
                    .bind(&revocation.revoked_device_michi_id)
                    .bind(&revocation.revoked_at)
                    .bind(&revocation.reason)
                    .bind(revocation.version)
                    .bind(&revocation.signature)
                    .bind(&revocation.signed_payload)
                    .bind(&revocation.created_at)
                    .execute(&mut *tx)
                    .await?;
                    (revocation.id.clone(), false)
                };

            let now = chrono::Utc::now().to_rfc3339();
            apply_revocation_side_effects_in_tx(
                &mut tx,
                &revocation.home_id,
                &revocation.revoked_device_michi_id,
                &effective_revocation_id,
                &now,
                targets,
                is_idempotent_dup,
            )
            .await?;

            Ok(())
        }
        .await;

        match result {
            Ok(()) => match tx.commit().await {
                Ok(()) => return Ok(()),
                Err(e) => {
                    if let Some(delay) = should_retry_sqlite_attempt(&e, attempt, started) {
                        tokio::time::sleep(delay).await;
                        continue;
                    }
                    return Err(DbError::Sqlx(e));
                }
            },
            Err(DbError::Sqlx(e)) => {
                drop(tx);
                if let Some(delay) = should_retry_sqlite_attempt(&e, attempt, started) {
                    tokio::time::sleep(delay).await;
                    continue;
                }
                return Err(DbError::Sqlx(e));
            }
            Err(e) => {
                drop(tx);
                return Err(e);
            }
        }
    }
}

/// Atomically issues or idempotently reuses an authoritative Home revocation inside a
/// SQLx-managed `BEGIN IMMEDIATE` transaction with bounded transient retry:
/// - If no revocation exists for `(home_id, device_michi_id)`: calls `build_revocation(1)`
///   and inserts it atomically with `home_members.revoked = 1`, enrollment rejection, and outbox.
/// - If a revocation already exists for `(home_id, device_michi_id)`: treats the repeated
///   administrative revocation as strictly idempotent (preserving the existing canonical v1
///   signed revocation so `verify_revocation` always succeeds on restart, and preserving
///   already-`acknowledged` outbox entries while still ensuring `home_members.revoked = 1`,
///   pending enrollment rejection, and outbox entries for any newly added target receivers).
pub async fn persist_or_issue_home_revocation_transaction<F>(
    pool: &SqlitePool,
    home_id: &str,
    device_michi_id: &str,
    targets: &[(String, String, String)],
    mut build_revocation: F,
) -> Result<PersistedHomeRevocation, DbError>
where
    F: FnMut(i64) -> PersistedHomeRevocation,
{
    use sqlx::Row;

    let started = std::time::Instant::now();
    let mut attempt = 0u32;
    loop {
        attempt += 1;
        let mut tx = match pool.begin_with("BEGIN IMMEDIATE").await {
            Ok(tx) => tx,
            Err(e) => {
                if let Some(delay) = should_retry_sqlite_attempt(&e, attempt, started) {
                    tokio::time::sleep(delay).await;
                    continue;
                }
                return Err(DbError::Sqlx(e));
            }
        };

        let result: Result<PersistedHomeRevocation, DbError> = async {
            let existing_row = sqlx::query(
                "SELECT id, home_id, revoked_device_michi_id, revoked_at, reason, version, signature, signed_payload, created_at
                 FROM home_revocations
                 WHERE home_id = ? AND revoked_device_michi_id = ?",
            )
            .bind(home_id)
            .bind(device_michi_id)
            .fetch_optional(&mut *tx)
            .await?;

            let now = chrono::Utc::now().to_rfc3339();
            if let Some(row) = existing_row {
                let existing = PersistedHomeRevocation {
                    id: row.get("id"),
                    home_id: row.get("home_id"),
                    revoked_device_michi_id: row.get("revoked_device_michi_id"),
                    revoked_at: row.get("revoked_at"),
                    reason: row.get("reason"),
                    version: row.get("version"),
                    signature: row.get("signature"),
                    signed_payload: row.get("signed_payload"),
                    created_at: row.get("created_at"),
                };
                apply_revocation_side_effects_in_tx(
                    &mut tx,
                    home_id,
                    device_michi_id,
                    &existing.id,
                    &now,
                    targets,
                    true,
                )
                .await?;
                Ok(existing)
            } else {
                let created = build_revocation(1);
                sqlx::query(
                    "INSERT INTO home_revocations (id, home_id, revoked_device_michi_id, revoked_at, reason, version, signature, signed_payload, created_at)
                     VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?)",
                )
                .bind(&created.id)
                .bind(&created.home_id)
                .bind(&created.revoked_device_michi_id)
                .bind(&created.revoked_at)
                .bind(&created.reason)
                .bind(created.version)
                .bind(&created.signature)
                .bind(&created.signed_payload)
                .bind(&created.created_at)
                .execute(&mut *tx)
                .await?;

                apply_revocation_side_effects_in_tx(
                    &mut tx,
                    home_id,
                    device_michi_id,
                    &created.id,
                    &now,
                    targets,
                    false,
                )
                .await?;
                Ok(created)
            }
        }
        .await;

        match result {
            Ok(persisted) => match tx.commit().await {
                Ok(()) => return Ok(persisted),
                Err(e) => {
                    if let Some(delay) = should_retry_sqlite_attempt(&e, attempt, started) {
                        tokio::time::sleep(delay).await;
                        continue;
                    }
                    return Err(DbError::Sqlx(e));
                }
            },
            Err(DbError::Sqlx(e)) => {
                drop(tx);
                if let Some(delay) = should_retry_sqlite_attempt(&e, attempt, started) {
                    tokio::time::sleep(delay).await;
                    continue;
                }
                return Err(DbError::Sqlx(e));
            }
            Err(e) => {
                drop(tx);
                return Err(e);
            }
        }
    }
}

pub async fn is_home_device_revoked_db(
    pool: &SqlitePool,
    home_id: &str,
    device_michi_id: &str,
) -> Result<bool, DbError> {
    let count: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM home_revocations WHERE home_id = ? AND revoked_device_michi_id = ?",
    )
    .bind(home_id)
    .bind(device_michi_id)
    .fetch_one(pool)
    .await?;
    Ok(count > 0)
}

pub async fn list_home_revocations_db(
    pool: &SqlitePool,
    home_id: &str,
) -> Result<Vec<PersistedHomeRevocation>, DbError> {
    use sqlx::Row;
    let rows = sqlx::query(
        "SELECT id, home_id, revoked_device_michi_id, revoked_at, reason, version, signature, signed_payload, created_at
         FROM home_revocations
         WHERE home_id = ?
         ORDER BY revoked_at ASC",
    )
    .bind(home_id)
    .fetch_all(pool)
    .await?;

    let mut out = Vec::with_capacity(rows.len());
    for row in rows {
        out.push(PersistedHomeRevocation {
            id: row.get("id"),
            home_id: row.get("home_id"),
            revoked_device_michi_id: row.get("revoked_device_michi_id"),
            revoked_at: row.get("revoked_at"),
            reason: row.get("reason"),
            version: row.get("version"),
            signature: row.get("signature"),
            signed_payload: row.get("signed_payload"),
            created_at: row.get("created_at"),
        });
    }
    Ok(out)
}

pub async fn get_home_revocation_by_id_db(
    pool: &SqlitePool,
    id: &str,
) -> Result<Option<PersistedHomeRevocation>, DbError> {
    use sqlx::Row;
    let row = sqlx::query(
        "SELECT id, home_id, revoked_device_michi_id, revoked_at, reason, version, signature, signed_payload, created_at
         FROM home_revocations
         WHERE id = ?",
    )
    .bind(id)
    .fetch_optional(pool)
    .await?;

    Ok(row.map(|r| PersistedHomeRevocation {
        id: r.get("id"),
        home_id: r.get("home_id"),
        revoked_device_michi_id: r.get("revoked_device_michi_id"),
        revoked_at: r.get("revoked_at"),
        reason: r.get("reason"),
        version: r.get("version"),
        signature: r.get("signature"),
        signed_payload: r.get("signed_payload"),
        created_at: r.get("created_at"),
    }))
}

pub async fn list_revocation_outbox_db(
    pool: &SqlitePool,
    home_id: &str,
) -> Result<Vec<PersistedRevocationOutboxEntry>, DbError> {
    use sqlx::Row;
    let rows = sqlx::query(
        "SELECT id, revocation_id, home_id, receiver_id, receiver_michi_id, target_endpoint, status, attempt_count, last_attempt_at, next_attempt_at, last_error, acknowledged_at, created_at
         FROM revocation_outbox
         WHERE home_id = ?
         ORDER BY created_at DESC",
    )
    .bind(home_id)
    .fetch_all(pool)
    .await?;

    let mut out = Vec::with_capacity(rows.len());
    for row in rows {
        out.push(PersistedRevocationOutboxEntry {
            id: row.get("id"),
            revocation_id: row.get("revocation_id"),
            home_id: row.get("home_id"),
            receiver_id: row.get("receiver_id"),
            receiver_michi_id: row.get("receiver_michi_id"),
            target_endpoint: row.get("target_endpoint"),
            status: row.get("status"),
            attempt_count: row.get("attempt_count"),
            last_attempt_at: row.get("last_attempt_at"),
            next_attempt_at: row.get("next_attempt_at"),
            last_error: row.get("last_error"),
            acknowledged_at: row.get("acknowledged_at"),
            created_at: row.get("created_at"),
        });
    }
    Ok(out)
}

pub async fn list_due_revocation_outbox_db(
    pool: &SqlitePool,
) -> Result<Vec<PersistedRevocationOutboxEntry>, DbError> {
    use sqlx::Row;
    let now = chrono::Utc::now().to_rfc3339();
    let rows = sqlx::query(
        "SELECT id, revocation_id, home_id, receiver_id, receiver_michi_id, target_endpoint, status, attempt_count, last_attempt_at, next_attempt_at, last_error, acknowledged_at, created_at
         FROM revocation_outbox
         WHERE status IN ('pending', 'failed') AND (next_attempt_at IS NULL OR next_attempt_at <= ?)
         ORDER BY attempt_count ASC, created_at ASC",
    )
    .bind(&now)
    .fetch_all(pool)
    .await?;

    let mut out = Vec::with_capacity(rows.len());
    for row in rows {
        out.push(PersistedRevocationOutboxEntry {
            id: row.get("id"),
            revocation_id: row.get("revocation_id"),
            home_id: row.get("home_id"),
            receiver_id: row.get("receiver_id"),
            receiver_michi_id: row.get("receiver_michi_id"),
            target_endpoint: row.get("target_endpoint"),
            status: row.get("status"),
            attempt_count: row.get("attempt_count"),
            last_attempt_at: row.get("last_attempt_at"),
            next_attempt_at: row.get("next_attempt_at"),
            last_error: row.get("last_error"),
            acknowledged_at: row.get("acknowledged_at"),
            created_at: row.get("created_at"),
        });
    }
    Ok(out)
}

pub async fn mark_revocation_outbox_delivering_db(
    pool: &SqlitePool,
    id: &str,
) -> Result<bool, DbError> {
    let now = chrono::Utc::now().to_rfc3339();
    let res = sqlx::query(
        "UPDATE revocation_outbox
         SET status = 'delivering', last_attempt_at = ?
         WHERE id = ? AND status IN ('pending', 'failed')",
    )
    .bind(&now)
    .bind(id)
    .execute(pool)
    .await?;
    Ok(res.rows_affected() > 0)
}

pub async fn mark_revocation_outbox_acknowledged_db(
    pool: &SqlitePool,
    id: &str,
) -> Result<(), DbError> {
    let now = chrono::Utc::now().to_rfc3339();
    sqlx::query(
        "UPDATE revocation_outbox
         SET status = 'acknowledged', acknowledged_at = ?, last_attempt_at = ?, last_error = NULL
         WHERE id = ?",
    )
    .bind(&now)
    .bind(&now)
    .bind(id)
    .execute(pool)
    .await?;
    Ok(())
}

pub async fn mark_revocation_outbox_attempt_failed_db(
    pool: &SqlitePool,
    id: &str,
    error: &str,
    next_attempt_at: &str,
) -> Result<(), DbError> {
    let now = chrono::Utc::now().to_rfc3339();
    sqlx::query(
        "UPDATE revocation_outbox
         SET status = 'failed',
             attempt_count = attempt_count + 1,
             last_attempt_at = ?,
             next_attempt_at = ?,
             last_error = ?
         WHERE id = ?",
    )
    .bind(&now)
    .bind(next_attempt_at)
    .bind(error)
    .bind(id)
    .execute(pool)
    .await?;
    Ok(())
}

pub async fn reset_revocation_outbox_for_retry_db(
    pool: &SqlitePool,
    revocation_id: Option<&str>,
) -> Result<u64, DbError> {
    let now = chrono::Utc::now().to_rfc3339();
    let res = if let Some(rev_id) = revocation_id {
        sqlx::query(
            "UPDATE revocation_outbox
             SET status = 'pending', next_attempt_at = ?
             WHERE revocation_id = ? AND status != 'acknowledged'",
        )
        .bind(&now)
        .bind(rev_id)
        .execute(pool)
        .await?
    } else {
        sqlx::query(
            "UPDATE revocation_outbox
             SET status = 'pending', next_attempt_at = ?
             WHERE status != 'acknowledged'",
        )
        .bind(&now)
        .execute(pool)
        .await?
    };
    Ok(res.rows_affected())
}

pub async fn save_room_group_db(
    pool: &SqlitePool,
    id: &Uuid,
    name: &str,
    mode: &str,
    receiver_ids: &[String],
    volumes: &std::collections::HashMap<String, u32>,
) -> Result<(), DbError> {
    let now = Utc::now().to_rfc3339();
    let r_json = serde_json::to_string(receiver_ids).unwrap_or_else(|_| "[]".into());
    let v_json = serde_json::to_string(volumes).unwrap_or_else(|_| "{}".into());
    sqlx::query(
        "INSERT INTO room_groups (id, name, mode, receiver_ids, volumes, created_at)
         VALUES (?, ?, ?, ?, ?, ?)
         ON CONFLICT(id) DO UPDATE SET name = excluded.name, mode = excluded.mode, receiver_ids = excluded.receiver_ids, volumes = excluded.volumes"
    )
    .bind(id.to_string())
    .bind(name)
    .bind(mode)
    .bind(r_json)
    .bind(v_json)
    .bind(now)
    .execute(pool)
    .await?;
    Ok(())
}

pub async fn list_room_groups_db(
    pool: &SqlitePool,
) -> Result<
    Vec<(
        Uuid,
        String,
        String,
        Vec<String>,
        std::collections::HashMap<String, u32>,
        String,
    )>,
    DbError,
> {
    let rows = sqlx::query_as::<_, (String, String, String, String, String, String)>(
        "SELECT id, name, mode, receiver_ids, volumes, created_at FROM room_groups ORDER BY datetime(created_at) ASC"
    )
    .fetch_all(pool)
    .await?;

    let mut result = Vec::new();
    for (id_s, name, mode, r_s, v_s, created) in rows {
        let id = Uuid::parse_str(&id_s).unwrap_or_else(|_| Uuid::new_v4());
        let r_ids: Vec<String> = serde_json::from_str(&r_s).unwrap_or_default();
        let vols: std::collections::HashMap<String, u32> =
            serde_json::from_str(&v_s).unwrap_or_default();
        result.push((id, name, mode, r_ids, vols, created));
    }
    Ok(result)
}

pub async fn delete_room_group_db(pool: &SqlitePool, id: &Uuid) -> Result<bool, DbError> {
    let res = sqlx::query("DELETE FROM room_groups WHERE id = ?")
        .bind(id.to_string())
        .execute(pool)
        .await?;
    Ok(res.rows_affected() > 0)
}

pub async fn save_snapshot(pool: &SqlitePool, data: &str) -> Result<(), DbError> {
    let id = uuid::Uuid::new_v4().to_string();
    let now = chrono::Utc::now().to_rfc3339();
    sqlx::query("INSERT INTO backup_snapshots (id, data, created_at) VALUES (?, ?, ?)")
        .bind(&id)
        .bind(data)
        .bind(&now)
        .execute(pool)
        .await?;
    Ok(())
}

pub async fn last_snapshot(pool: &SqlitePool) -> Result<Option<String>, DbError> {
    let row = sqlx::query_scalar::<_, String>(
        "SELECT data FROM backup_snapshots ORDER BY created_at DESC LIMIT 1",
    )
    .fetch_optional(pool)
    .await?;
    Ok(row)
}

pub async fn set_server_config(pool: &SqlitePool, key: &str, value: &str) -> Result<(), DbError> {
    sqlx::query(
        "INSERT INTO server_config (key, value) VALUES (?, ?) ON CONFLICT(key) DO UPDATE SET value = excluded.value",
    )
    .bind(key)
    .bind(value)
    .execute(pool)
    .await?;
    Ok(())
}

pub async fn get_server_config(pool: &SqlitePool, key: &str) -> Result<Option<String>, DbError> {
    let row = sqlx::query_scalar::<_, String>("SELECT value FROM server_config WHERE key = ?")
        .bind(key)
        .fetch_optional(pool)
        .await?;
    Ok(row)
}

async fn migration_015(tx: &mut sqlx::Transaction<'_, sqlx::Sqlite>) -> Result<(), DbError> {
    sqlx::query("ALTER TABLE tracks ADD COLUMN genre TEXT")
        .execute(&mut **tx)
        .await?;
    sqlx::query("ALTER TABLE tracks ADD COLUMN year INTEGER")
        .execute(&mut **tx)
        .await?;
    sqlx::query("ALTER TABLE tracks ADD COLUMN track_number INTEGER")
        .execute(&mut **tx)
        .await?;
    sqlx::query("ALTER TABLE tracks ADD COLUMN disc_number INTEGER")
        .execute(&mut **tx)
        .await?;
    Ok(())
}

pub async fn create_user(
    pool: &SqlitePool,
    id: &Uuid,
    username: &str,
    password_hash: &str,
    is_admin: bool,
) -> Result<(), DbError> {
    let id_str = id.to_string();
    sqlx::query("INSERT INTO users (id, username, password_hash, is_admin) VALUES (?, ?, ?, ?)")
        .bind(&id_str)
        .bind(username)
        .bind(password_hash)
        .bind(is_admin as i64)
        .execute(pool)
        .await?;
    Ok(())
}

pub async fn get_user_by_username(
    pool: &SqlitePool,
    username: &str,
) -> Result<Option<(Uuid, String, String, bool)>, DbError> {
    let rows =
        sqlx::query("SELECT id, username, password_hash, is_admin FROM users WHERE username = ?")
            .bind(username)
            .fetch_all(pool)
            .await?;

    Ok(rows.first().map(|r| {
        let id = Uuid::parse_str(r.get::<&str, _>("id")).unwrap_or(Uuid::nil());
        let is_admin: bool = r.get::<i64, _>("is_admin") != 0;
        (
            id,
            r.get::<&str, _>("username").to_string(),
            r.get::<&str, _>("password_hash").to_string(),
            is_admin,
        )
    }))
}

pub async fn get_user_by_id(
    pool: &SqlitePool,
    id: &Uuid,
) -> Result<Option<(Uuid, String, String, bool)>, DbError> {
    let id_str = id.to_string();
    let rows = sqlx::query("SELECT id, username, password_hash, is_admin FROM users WHERE id = ?")
        .bind(&id_str)
        .fetch_all(pool)
        .await?;

    Ok(rows.first().map(|r| {
        let id = Uuid::parse_str(r.get::<&str, _>("id")).unwrap_or(Uuid::nil());
        let is_admin: bool = r.get::<i64, _>("is_admin") != 0;
        (
            id,
            r.get::<&str, _>("username").to_string(),
            r.get::<&str, _>("password_hash").to_string(),
            is_admin,
        )
    }))
}

pub async fn update_user_password_and_admin(
    pool: &SqlitePool,
    id: &Uuid,
    password_hash: &str,
    is_admin: bool,
) -> Result<(), DbError> {
    let id_str = id.to_string();
    sqlx::query("UPDATE users SET password_hash = ?, is_admin = ? WHERE id = ?")
        .bind(password_hash)
        .bind(is_admin as i64)
        .bind(&id_str)
        .execute(pool)
        .await?;
    Ok(())
}

pub async fn update_user_password_and_revoke_sessions(
    pool: &SqlitePool,
    id: &Uuid,
    password_hash: &str,
    is_admin: bool,
) -> Result<(), DbError> {
    let id_str = id.to_string();
    let mut tx = pool.begin().await?;

    sqlx::query("UPDATE users SET password_hash = ?, is_admin = ? WHERE id = ?")
        .bind(password_hash)
        .bind(is_admin as i64)
        .bind(&id_str)
        .execute(&mut *tx)
        .await?;

    sqlx::query("DELETE FROM auth_sessions WHERE user_id = ?")
        .bind(&id_str)
        .execute(&mut *tx)
        .await?;

    tx.commit().await?;
    Ok(())
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AdminUserRecord {
    pub id: Uuid,
    pub username: String,
    pub password_hash: String,
    pub is_admin: bool,
    pub managed_by_environment: bool,
}

pub async fn get_managed_admin_user(pool: &SqlitePool) -> Result<Option<AdminUserRecord>, DbError> {
    let rows = sqlx::query(
        "SELECT id, username, password_hash, is_admin, managed_by_environment FROM users WHERE managed_by_environment != 0 LIMIT 1"
    )
    .fetch_all(pool)
    .await?;

    Ok(rows.first().map(|r| {
        let id = Uuid::parse_str(r.get::<&str, _>("id")).unwrap_or(Uuid::nil());
        let is_admin: bool = r.get::<i64, _>("is_admin") != 0;
        let managed: bool = r.get::<i64, _>("managed_by_environment") != 0;
        AdminUserRecord {
            id,
            username: r.get::<&str, _>("username").to_string(),
            password_hash: r.get::<&str, _>("password_hash").to_string(),
            is_admin,
            managed_by_environment: managed,
        }
    }))
}

pub async fn list_admin_users(pool: &SqlitePool) -> Result<Vec<AdminUserRecord>, DbError> {
    let rows = sqlx::query(
        "SELECT id, username, password_hash, is_admin, managed_by_environment FROM users WHERE is_admin != 0 ORDER BY created_at ASC"
    )
    .fetch_all(pool)
    .await?;

    Ok(rows
        .into_iter()
        .map(|r| {
            let id = Uuid::parse_str(r.get::<&str, _>("id")).unwrap_or(Uuid::nil());
            let is_admin: bool = r.get::<i64, _>("is_admin") != 0;
            let managed: bool = r.get::<i64, _>("managed_by_environment") != 0;
            AdminUserRecord {
                id,
                username: r.get::<&str, _>("username").to_string(),
                password_hash: r.get::<&str, _>("password_hash").to_string(),
                is_admin,
                managed_by_environment: managed,
            }
        })
        .collect())
}

pub async fn create_managed_admin_user(
    pool: &SqlitePool,
    id: &Uuid,
    username: &str,
    password_hash: &str,
) -> Result<(), DbError> {
    let id_str = id.to_string();
    sqlx::query(
        "INSERT INTO users (id, username, password_hash, is_admin, managed_by_environment) VALUES (?, ?, ?, 1, 1)"
    )
    .bind(&id_str)
    .bind(username)
    .bind(password_hash)
    .execute(pool)
    .await?;
    Ok(())
}

pub async fn reconcile_managed_admin(
    pool: &SqlitePool,
    id: &Uuid,
    username: &str,
    password_hash: &str,
    revoke_sessions: bool,
) -> Result<(), DbError> {
    let id_str = id.to_string();
    let mut attempts = 0;
    loop {
        attempts += 1;
        let mut tx = match pool.begin_with("BEGIN IMMEDIATE").await {
            Ok(tx) => tx,
            Err(_e) if attempts < 10 => {
                tokio::time::sleep(std::time::Duration::from_millis(50)).await;
                continue;
            }
            Err(e) => return Err(DbError::Sqlx(e)),
        };

        // Pre-check for username collision with a DIFFERENT user
        let existing_user = match sqlx::query("SELECT id FROM users WHERE username = ? AND id != ?")
            .bind(username)
            .bind(&id_str)
            .fetch_optional(&mut *tx)
            .await
        {
            Ok(u) => u,
            Err(_e) if attempts < 10 => {
                let _ = tx.rollback().await;
                tokio::time::sleep(std::time::Duration::from_millis(50)).await;
                continue;
            }
            Err(e) => return Err(DbError::Sqlx(e)),
        };

        if existing_user.is_some() {
            return Err(DbError::InvalidData(format!(
                "Username collision: '{username}' is already taken by another user"
            )));
        }

        if let Err(e) = sqlx::query(
            "UPDATE users SET username = ?, password_hash = ?, is_admin = 1, managed_by_environment = 1 WHERE id = ?"
        )
        .bind(username)
        .bind(password_hash)
        .bind(&id_str)
        .execute(&mut *tx)
        .await
        {
            let _ = tx.rollback().await;
            if attempts < 10 {
                tokio::time::sleep(std::time::Duration::from_millis(50)).await;
                continue;
            }
            return Err(DbError::Sqlx(e));
        }

        if revoke_sessions {
            if let Err(e) = sqlx::query("DELETE FROM auth_sessions WHERE user_id = ?")
                .bind(&id_str)
                .execute(&mut *tx)
                .await
            {
                let _ = tx.rollback().await;
                if attempts < 10 {
                    tokio::time::sleep(std::time::Duration::from_millis(50)).await;
                    continue;
                }
                return Err(DbError::Sqlx(e));
            }
        }

        match tx.commit().await {
            Ok(()) => return Ok(()),
            Err(_e) if attempts < 10 => {
                tokio::time::sleep(std::time::Duration::from_millis(50)).await;
                continue;
            }
            Err(e) => return Err(DbError::Sqlx(e)),
        }
    }
}

pub async fn update_user_credentials_and_revoke_sessions(
    pool: &SqlitePool,
    id: &Uuid,
    username: &str,
    password_hash: &str,
    is_admin: bool,
) -> Result<(), DbError> {
    let id_str = id.to_string();
    let mut tx = pool.begin().await?;

    sqlx::query("UPDATE users SET username = ?, password_hash = ?, is_admin = ? WHERE id = ?")
        .bind(username)
        .bind(password_hash)
        .bind(is_admin as i64)
        .bind(&id_str)
        .execute(&mut *tx)
        .await?;

    sqlx::query("DELETE FROM auth_sessions WHERE user_id = ?")
        .bind(&id_str)
        .execute(&mut *tx)
        .await?;

    tx.commit().await?;
    Ok(())
}

pub async fn delete_auth_sessions_for_user(
    pool: &SqlitePool,
    user_id: &Uuid,
) -> Result<u64, DbError> {
    let id_str = user_id.to_string();
    let res = sqlx::query("DELETE FROM auth_sessions WHERE user_id = ?")
        .bind(&id_str)
        .execute(pool)
        .await?;
    Ok(res.rows_affected())
}

pub async fn create_auth_session(
    pool: &SqlitePool,
    token_hash: &str,
    user_id: &Uuid,
    created_at: &str,
    expires_at: &str,
) -> Result<(), DbError> {
    let user_id_str = user_id.to_string();
    sqlx::query(
        "INSERT INTO auth_sessions (token_hash, user_id, created_at, expires_at, last_seen_at) \
         VALUES (?, ?, ?, ?, ?)",
    )
    .bind(token_hash)
    .bind(&user_id_str)
    .bind(created_at)
    .bind(expires_at)
    .bind(created_at)
    .execute(pool)
    .await?;
    Ok(())
}

pub async fn get_auth_session(
    pool: &SqlitePool,
    token_hash: &str,
) -> Result<Option<(Uuid, String)>, DbError> {
    let row = sqlx::query("SELECT user_id, expires_at FROM auth_sessions WHERE token_hash = ?")
        .bind(token_hash)
        .fetch_optional(pool)
        .await?;

    match row {
        Some(r) => {
            let uid_str: &str = r.get("user_id");
            match Uuid::parse_str(uid_str) {
                Ok(user_id) => {
                    let expires_at: &str = r.get("expires_at");
                    Ok(Some((user_id, expires_at.to_string())))
                }
                Err(err) => {
                    tracing::warn!("corrupt user_id in auth_sessions for token_hash: {err}");
                    Ok(None)
                }
            }
        }
        None => Ok(None),
    }
}

pub async fn touch_auth_session(
    pool: &SqlitePool,
    token_hash: &str,
    last_seen_at: &str,
) -> Result<(), DbError> {
    sqlx::query("UPDATE auth_sessions SET last_seen_at = ? WHERE token_hash = ?")
        .bind(last_seen_at)
        .bind(token_hash)
        .execute(pool)
        .await?;
    Ok(())
}

pub async fn delete_auth_session(pool: &SqlitePool, token_hash: &str) -> Result<(), DbError> {
    sqlx::query("DELETE FROM auth_sessions WHERE token_hash = ?")
        .bind(token_hash)
        .execute(pool)
        .await?;
    Ok(())
}

pub async fn cleanup_expired_auth_sessions(pool: &SqlitePool, now: &str) -> Result<u64, DbError> {
    let res = sqlx::query("DELETE FROM auth_sessions WHERE expires_at <= ?")
        .bind(now)
        .execute(pool)
        .await?;
    Ok(res.rows_affected())
}

pub async fn record_play(
    pool: &SqlitePool,
    track_id: &Uuid,
    duration_ms: Option<u64>,
    played_at: &DateTime<Utc>,
    user_id: Option<&Uuid>,
    client_event_id: Option<&Uuid>,
) -> Result<(PlayHistory, bool), DbError> {
    let client_event_str = client_event_id.map(|u| u.to_string());
    let id = Uuid::new_v4();
    let id_str = id.to_string();
    let tid_str = track_id.to_string();
    let played_str = played_at.to_rfc3339();
    let uid_str = user_id.map(|u| u.to_string());

    if let Some(ref ceid) = client_event_str {
        // Atomic insert with ON CONFLICT DO NOTHING against unique partial index
        let result = sqlx::query(
            "INSERT INTO play_history (id, track_id, played_at, duration_ms, scrobbled, user_id, client_event_id)
             VALUES (?, ?, ?, ?, 0, ?, ?)
             ON CONFLICT DO NOTHING",
        )
        .bind(&id_str)
        .bind(&tid_str)
        .bind(&played_str)
        .bind(duration_ms.map(|v| v as i64))
        .bind(&uid_str)
        .bind(ceid)
        .execute(pool)
        .await?;

        if result.rows_affected() == 0 {
            // Already existed or concurrent request inserted it: retrieve existing row
            let row = sqlx::query(
                "SELECT id, track_id, played_at, duration_ms, scrobbled FROM play_history WHERE client_event_id = ?",
            )
            .bind(ceid)
            .fetch_one(pool)
            .await?;

            let id = Uuid::parse_str(row.get::<&str, _>("id")).unwrap_or(Uuid::nil());
            let tid = Uuid::parse_str(row.get::<&str, _>("track_id")).unwrap_or(*track_id);
            let played = row
                .get::<&str, _>("played_at")
                .parse()
                .unwrap_or(*played_at);
            let dur = row.get::<Option<i64>, _>("duration_ms").map(|v| v as u64);
            let scrobbled = row.get::<i64, _>("scrobbled") != 0;

            return Ok((
                PlayHistory {
                    id,
                    track_id: tid,
                    played_at: played,
                    duration_ms: dur,
                    scrobbled,
                },
                false, // was_new = false (duplicate skipped)
            ));
        }

        return Ok((
            PlayHistory {
                id,
                track_id: *track_id,
                played_at: *played_at,
                duration_ms,
                scrobbled: false,
            },
            true, // was_new = true
        ));
    }

    // No client_event_id provided: standard insert
    sqlx::query(
        "INSERT INTO play_history (id, track_id, played_at, duration_ms, scrobbled, user_id, client_event_id) VALUES (?, ?, ?, ?, 0, ?, NULL)",
    )
    .bind(&id_str)
    .bind(&tid_str)
    .bind(&played_str)
    .bind(duration_ms.map(|v| v as i64))
    .bind(&uid_str)
    .execute(pool)
    .await?;

    Ok((
        PlayHistory {
            id,
            track_id: *track_id,
            played_at: *played_at,
            duration_ms,
            scrobbled: false,
        },
        true, // was_new = true
    ))
}

pub async fn get_play_history(
    pool: &SqlitePool,
    limit: i64,
    offset: i64,
    user_id: Option<&Uuid>,
) -> Result<Vec<(PlayHistory, Track)>, DbError> {
    let rows = if let Some(uid) = user_id {
        let uid_str = uid.to_string();
        sqlx::query(
            "SELECT ph.id, ph.track_id, ph.played_at, ph.duration_ms, ph.scrobbled,
                    t.id as t_id, t.title, t.artist, t.album, t.album_artist,
                    t.duration_ms as t_duration_ms, t.file_path, t.format,
t.sample_rate, t.bit_depth, t.channels, t.artwork_id,
                     t.genre, t.year, t.track_number, t.disc_number,
                     t.content_hash,
                     t.created_at, t.updated_at
             FROM play_history ph
             JOIN tracks t ON t.id = ph.track_id
             WHERE ph.user_id = ?
             ORDER BY ph.played_at DESC
             LIMIT ? OFFSET ?",
        )
        .bind(&uid_str)
        .bind(limit)
        .bind(offset)
        .fetch_all(pool)
        .await?
    } else {
        sqlx::query(
            "SELECT ph.id, ph.track_id, ph.played_at, ph.duration_ms, ph.scrobbled,
                    t.id as t_id, t.title, t.artist, t.album, t.album_artist,
                    t.duration_ms as t_duration_ms, t.file_path, t.format,
t.sample_rate, t.bit_depth, t.channels, t.artwork_id,
                     t.genre, t.year, t.track_number, t.disc_number,
                     t.content_hash,
                     t.created_at, t.updated_at
             FROM play_history ph
             JOIN tracks t ON t.id = ph.track_id
             ORDER BY ph.played_at DESC
             LIMIT ? OFFSET ?",
        )
        .bind(limit)
        .bind(offset)
        .fetch_all(pool)
        .await?
    };

    Ok(rows.iter().map(row_to_play_history_with_track).collect())
}

pub async fn get_unscrobbled(pool: &SqlitePool) -> Result<Vec<(PlayHistory, Track)>, DbError> {
    let rows = sqlx::query(
        "SELECT ph.id, ph.track_id, ph.played_at, ph.duration_ms, ph.scrobbled,
                t.id as t_id, t.title, t.artist, t.album, t.album_artist,
                t.duration_ms as t_duration_ms, t.file_path, t.format,
                t.sample_rate, t.bit_depth, t.channels, t.artwork_id,
                t.genre, t.year, t.track_number, t.disc_number,
                t.created_at, t.updated_at
         FROM play_history ph
         JOIN tracks t ON t.id = ph.track_id
         WHERE ph.scrobbled = 0",
    )
    .fetch_all(pool)
    .await?;

    Ok(rows.iter().map(row_to_play_history_with_track).collect())
}

pub async fn mark_scrobbled(pool: &SqlitePool, id: &Uuid) -> Result<(), DbError> {
    let id_str = id.to_string();
    sqlx::query("UPDATE play_history SET scrobbled = 1 WHERE id = ?")
        .bind(&id_str)
        .execute(pool)
        .await?;
    Ok(())
}

pub async fn list_albums(pool: &SqlitePool) -> Result<Vec<AlbumSummary>, DbError> {
    list_albums_paged(pool, 500, 0).await
}

pub async fn list_albums_paged(
    pool: &SqlitePool,
    limit: i64,
    offset: i64,
) -> Result<Vec<AlbumSummary>, DbError> {
    let rows = sqlx::query(
        "SELECT album, album_artist, COUNT(*) as track_count \
         FROM tracks WHERE album IS NOT NULL \
         GROUP BY album ORDER BY album COLLATE NOCASE ASC \
         LIMIT ? OFFSET ?",
    )
    .bind(limit.clamp(1, 500))
    .bind(offset.max(0))
    .fetch_all(pool)
    .await?;

    Ok(rows
        .iter()
        .map(|r| AlbumSummary {
            album: r.get("album"),
            album_artist: r.get("album_artist"),
            track_count: r.get("track_count"),
        })
        .collect())
}

pub async fn list_artists(pool: &SqlitePool) -> Result<Vec<ArtistSummary>, DbError> {
    list_artists_paged(pool, 500, 0).await
}

pub async fn list_artists_paged(
    pool: &SqlitePool,
    limit: i64,
    offset: i64,
) -> Result<Vec<ArtistSummary>, DbError> {
    let rows = sqlx::query(
        "SELECT artist, COUNT(*) as track_count \
         FROM tracks WHERE artist IS NOT NULL \
         GROUP BY artist ORDER BY artist COLLATE NOCASE ASC \
         LIMIT ? OFFSET ?",
    )
    .bind(limit.clamp(1, 500))
    .bind(offset.max(0))
    .fetch_all(pool)
    .await?;

    Ok(rows
        .iter()
        .map(|r| ArtistSummary {
            artist: r.get("artist"),
            track_count: r.get("track_count"),
        })
        .collect())
}

pub async fn count_album_tracks(pool: &SqlitePool, album: &str) -> Result<i64, DbError> {
    let count: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM tracks WHERE album = ?")
        .bind(album)
        .fetch_one(pool)
        .await?;
    Ok(count)
}

pub async fn get_album_tracks(pool: &SqlitePool, album: &str) -> Result<Vec<Track>, DbError> {
    get_album_tracks_paged(pool, album, 500, 0).await
}

pub async fn get_album_tracks_paged(
    pool: &SqlitePool,
    album: &str,
    limit: i64,
    offset: i64,
) -> Result<Vec<Track>, DbError> {
    let rows = sqlx::query(
        "SELECT id, title, artist, album, album_artist, duration_ms, file_path, \
         format, sample_rate, bit_depth, channels, artwork_id, genre, year, \
         track_number, disc_number, content_hash, file_size, file_mtime_ns, starred, rating, starred_at, replaygain_track_gain, replaygain_track_peak, created_at, updated_at \
          FROM tracks WHERE album = ? ORDER BY title ASC LIMIT ? OFFSET ?",
    )
    .bind(album)
    .bind(limit.clamp(1, 500))
    .bind(offset.max(0))
    .fetch_all(pool)
    .await?;

    Ok(rows.iter().map(row_to_track).collect())
}

pub async fn get_artist_tracks(pool: &SqlitePool, artist: &str) -> Result<Vec<Track>, DbError> {
    get_artist_tracks_paged(pool, artist, 500, 0).await
}

pub async fn get_artist_tracks_paged(
    pool: &SqlitePool,
    artist: &str,
    limit: i64,
    offset: i64,
) -> Result<Vec<Track>, DbError> {
    let rows = sqlx::query(
        "SELECT id, title, artist, album, album_artist, duration_ms, file_path, \
         format, sample_rate, bit_depth, channels, artwork_id, genre, year, \
         track_number, disc_number, content_hash, file_size, file_mtime_ns, starred, rating, starred_at, replaygain_track_gain, replaygain_track_peak, created_at, updated_at \
          FROM tracks WHERE artist = ? ORDER BY album ASC, title ASC LIMIT ? OFFSET ?",
    )
    .bind(artist)
    .bind(limit.clamp(1, 500))
    .bind(offset.max(0))
    .fetch_all(pool)
    .await?;

    Ok(rows.iter().map(row_to_track).collect())
}

pub async fn get_random_tracks(pool: &SqlitePool, limit: i64) -> Result<Vec<Track>, DbError> {
    let rows = sqlx::query(
        "SELECT id, title, artist, album, album_artist, duration_ms, file_path, \
         format, sample_rate, bit_depth, channels, artwork_id, genre, year, \
         track_number, disc_number, content_hash, file_size, file_mtime_ns, starred, rating, starred_at, replaygain_track_gain, replaygain_track_peak, created_at, updated_at \
         FROM tracks ORDER BY RANDOM() LIMIT ?",
    )
    .bind(limit.clamp(1, 500))
    .fetch_all(pool)
    .await?;

    Ok(rows.iter().map(row_to_track).collect())
}

// ── Playback Chains ──────────────────────────────────────────────

pub async fn create_chain(
    pool: &SqlitePool,
    input: &PlaybackChainCreate,
) -> Result<PlaybackChain, DbError> {
    let id = Uuid::new_v4();
    let now = Utc::now().to_rfc3339();
    sqlx::query(
        "INSERT INTO playback_chains (id, name, position_ms, playing, shuffle, repeat_mode, created_at, updated_at)
         VALUES (?, ?, 0, 0, 0, 'none', ?, ?)"
    )
        .bind(id.to_string())
        .bind(&input.name)
        .bind(&now)
        .bind(&now)
    .execute(pool)
    .await?;

    let _ = record_change(pool, "chain", &id.to_string(), "create", None).await;

    Ok(PlaybackChain {
        id,
        name: input.name.clone(),
        track_id: None,
        position_ms: 0,
        playing: false,
        shuffle: false,
        repeat_mode: "none".into(),
        created_at: Utc::now(),
        updated_at: Utc::now(),
    })
}

pub async fn get_chain(pool: &SqlitePool, id: &Uuid) -> Result<Option<PlaybackChain>, DbError> {
    let id_str = id.to_string();
    let rows = sqlx::query(
        "SELECT id, name, track_id, position_ms, playing, shuffle, repeat_mode, created_at, updated_at
         FROM playback_chains WHERE id = ?"
    )
        .bind(&id_str)
        .fetch_all(pool)
        .await?;

    if rows.is_empty() {
        return Ok(None);
    }
    let r = &rows[0];
    let id_str: &str = r.try_get("id")?;
    let name: &str = r.try_get("name")?;
    let track_id_str: Option<&str> = r.try_get("track_id").ok();
    let pos: i64 = r.try_get("position_ms")?;
    let playing: i64 = r.try_get("playing")?;
    let shuffle: i64 = r.try_get("shuffle")?;
    let repeat_mode: &str = r.try_get("repeat_mode")?;
    let created_str: &str = r.try_get("created_at")?;
    let updated_str: &str = r.try_get("updated_at")?;

    Ok(Some(PlaybackChain {
        id: Uuid::parse_str(id_str)
            .map_err(|e| DbError::InvalidData(format!("invalid uuid: {e}")))?,
        name: name.to_string(),
        track_id: track_id_str.and_then(|s| Uuid::parse_str(s).ok()),
        position_ms: pos as u64,
        playing: playing != 0,
        shuffle: shuffle != 0,
        repeat_mode: repeat_mode.to_string(),
        created_at: DateTime::parse_from_rfc3339(created_str)
            .map(|d| d.with_timezone(&Utc))
            .unwrap_or_else(|_| Utc::now()),
        updated_at: DateTime::parse_from_rfc3339(updated_str)
            .map(|d| d.with_timezone(&Utc))
            .unwrap_or_else(|_| Utc::now()),
    }))
}

pub async fn list_chains(pool: &SqlitePool) -> Result<Vec<PlaybackChain>, DbError> {
    let rows = sqlx::query(
        "SELECT id, name, track_id, position_ms, playing, shuffle, repeat_mode, created_at, updated_at
         FROM playback_chains ORDER BY created_at DESC"
    )
        .fetch_all(pool)
        .await?;

    let chains: Result<Vec<_>, _> = rows
        .iter()
        .map(|r| -> Result<_, DbError> {
            let id_str: &str = r.try_get("id")?;
            let name: &str = r.try_get("name")?;
            let track_id_str: Option<&str> = r.try_get("track_id").ok();
            let pos: i64 = r.try_get("position_ms")?;
            let playing: i64 = r.try_get("playing")?;
            let shuffle_val: i64 = r.try_get("shuffle")?;
            let repeat_mode: &str = r.try_get("repeat_mode")?;
            let created_str: &str = r.try_get("created_at")?;
            let updated_str: &str = r.try_get("updated_at")?;
            Ok(PlaybackChain {
                id: Uuid::parse_str(id_str)
                    .map_err(|e| DbError::InvalidData(format!("invalid uuid: {e}")))?,
                name: name.to_string(),
                track_id: track_id_str.and_then(|s| Uuid::parse_str(s).ok()),
                position_ms: pos as u64,
                playing: playing != 0,
                shuffle: shuffle_val != 0,
                repeat_mode: repeat_mode.to_string(),
                created_at: DateTime::parse_from_rfc3339(created_str)
                    .map(|d| d.with_timezone(&Utc))
                    .unwrap_or_else(|_| Utc::now()),
                updated_at: DateTime::parse_from_rfc3339(updated_str)
                    .map(|d| d.with_timezone(&Utc))
                    .unwrap_or_else(|_| Utc::now()),
            })
        })
        .collect();
    chains
}

pub async fn update_chain(
    pool: &SqlitePool,
    id: &Uuid,
    input: &PlaybackChainUpdate,
) -> Result<bool, DbError> {
    let now = Utc::now().to_rfc3339();
    let mut sets = Vec::new();
    let mut params: Vec<String> = Vec::new();

    if let Some(ref name) = input.name {
        params.push(name.clone());
        sets.push(format!("name = ?{}", params.len()));
    }
    if let Some(pos) = input.position_ms {
        params.push(pos.to_string());
        sets.push(format!("position_ms = ?{}", params.len()));
    }
    if let Some(playing) = input.playing {
        params.push((playing as i64).to_string());
        sets.push(format!("playing = ?{}", params.len()));
    }
    if let Some(shuffle) = input.shuffle {
        params.push((shuffle as i64).to_string());
        sets.push(format!("shuffle = ?{}", params.len()));
    }
    if let Some(ref mode) = input.repeat_mode {
        params.push(mode.clone());
        sets.push(format!("repeat_mode = ?{}", params.len()));
    }
    if let Some(track_id) = input.track_id {
        params.push(track_id.to_string());
        sets.push(format!("track_id = ?{}", params.len()));
    }

    if sets.is_empty() {
        return Ok(false);
    }

    params.push(now);
    sets.push(format!("updated_at = ?{}", params.len()));
    params.push(id.to_string());

    let sql = format!(
        "UPDATE playback_chains SET {} WHERE id = ?{}",
        sets.join(", "),
        params.len()
    );

    let mut q = sqlx::query(&sql);
    for p in &params {
        q = q.bind(p);
    }
    let res = q.execute(pool).await?;
    let affected = res.rows_affected() > 0;
    if affected {
        let _ = record_change(pool, "chain", &id.to_string(), "update", None).await;
    }
    Ok(affected)
}

pub async fn delete_chain(pool: &SqlitePool, id: &Uuid) -> Result<bool, DbError> {
    let id_str = id.to_string();
    // Delete links first
    sqlx::query("DELETE FROM chain_links WHERE chain_id = ?")
        .bind(&id_str)
        .execute(pool)
        .await?;
    let res = sqlx::query("DELETE FROM playback_chains WHERE id = ?")
        .bind(&id_str)
        .execute(pool)
        .await?;
    let affected = res.rows_affected() > 0;
    if affected {
        let _ = record_change(pool, "chain", &id_str, "delete", None).await;
    }
    Ok(affected)
}

// ── Chain Links ──────────────────────────────────────────────────

pub async fn add_chain_link(
    pool: &SqlitePool,
    chain_id: &Uuid,
    input: &ChainLinkCreate,
) -> Result<ChainLink, DbError> {
    let id = Uuid::new_v4();
    let cid = chain_id.to_string();

    let max_pos: i64 = sqlx::query_scalar(
        "SELECT COALESCE(MAX(position), -1) FROM chain_links WHERE chain_id = ?",
    )
    .bind(&cid)
    .fetch_one(pool)
    .await
    .unwrap_or(-1);

    let volume = input.volume.unwrap_or(80);
    let delay = input.delay_ms.unwrap_or(0);

    sqlx::query(
        "INSERT INTO chain_links (id, chain_id, position, receiver_id, volume, muted, delay_ms)
         VALUES (?, ?, ?, ?, ?, 0, ?)",
    )
    .bind(id.to_string())
    .bind(&cid)
    .bind(max_pos + 1)
    .bind(&input.receiver_id)
    .bind(volume)
    .bind(delay)
    .execute(pool)
    .await?;

    let _ = record_change(pool, "chain_link", &id.to_string(), "create", None).await;

    Ok(ChainLink {
        id,
        chain_id: *chain_id,
        position: max_pos + 1,
        receiver_id: input.receiver_id.clone(),
        receiver_name: None,
        volume,
        muted: false,
        delay_ms: delay,
    })
}

pub async fn get_chain_links(
    pool: &SqlitePool,
    chain_id: &Uuid,
) -> Result<Vec<ChainLink>, DbError> {
    let cid = chain_id.to_string();
    let rows = sqlx::query(
        "SELECT id, chain_id, position, receiver_id, volume, muted, delay_ms
         FROM chain_links WHERE chain_id = ? ORDER BY position ASC",
    )
    .bind(&cid)
    .fetch_all(pool)
    .await?;

    let links: Result<Vec<_>, _> = rows
        .iter()
        .map(|r| -> Result<_, DbError> {
            let id_str: &str = r.try_get("id")?;
            let cid_str: &str = r.try_get("chain_id")?;
            let pos: i64 = r.try_get("position")?;
            let recv_id: &str = r.try_get("receiver_id")?;
            let vol: i64 = r.try_get("volume")?;
            let muted: i64 = r.try_get("muted")?;
            let delay: i64 = r.try_get("delay_ms")?;
            Ok(ChainLink {
                id: Uuid::parse_str(id_str)
                    .map_err(|e| DbError::InvalidData(format!("invalid uuid: {e}")))?,
                chain_id: Uuid::parse_str(cid_str)
                    .map_err(|e| DbError::InvalidData(format!("invalid uuid: {e}")))?,
                position: pos,
                receiver_id: recv_id.to_string(),
                receiver_name: None,
                volume: vol,
                muted: muted != 0,
                delay_ms: delay,
            })
        })
        .collect();
    links
}

pub async fn update_chain_link(
    pool: &SqlitePool,
    link_id: &Uuid,
    input: &ChainLinkUpdate,
) -> Result<bool, DbError> {
    let lid = link_id.to_string();
    let mut sets = Vec::new();
    let mut params: Vec<String> = Vec::new();

    if let Some(v) = input.volume {
        params.push(v.to_string());
        sets.push(format!("volume = ?{}", params.len()));
    }
    if let Some(m) = input.muted {
        params.push((m as i64).to_string());
        sets.push(format!("muted = ?{}", params.len()));
    }
    if let Some(d) = input.delay_ms {
        params.push(d.to_string());
        sets.push(format!("delay_ms = ?{}", params.len()));
    }
    if let Some(p) = input.position {
        params.push(p.to_string());
        sets.push(format!("position = ?{}", params.len()));
    }

    if sets.is_empty() {
        return Ok(false);
    }

    params.push(lid);
    let sql = format!(
        "UPDATE chain_links SET {} WHERE id = ?{}",
        sets.join(", "),
        params.len()
    );
    let mut q = sqlx::query(&sql);
    for p in &params {
        q = q.bind(p);
    }
    let res = q.execute(pool).await?;
    let affected = res.rows_affected() > 0;
    if affected {
        let _ = record_change(pool, "chain_link", &link_id.to_string(), "update", None).await;
    }
    Ok(affected)
}

pub async fn delete_chain_link(pool: &SqlitePool, link_id: &Uuid) -> Result<bool, DbError> {
    let lid = link_id.to_string();
    let res = sqlx::query("DELETE FROM chain_links WHERE id = ?")
        .bind(&lid)
        .execute(pool)
        .await?;
    let affected = res.rows_affected() > 0;
    if affected {
        let _ = record_change(pool, "chain_link", &lid, "delete", None).await;
    }
    Ok(affected)
}

pub async fn reorder_chain_links(
    pool: &SqlitePool,
    chain_id: &Uuid,
    link_ids: &[Uuid],
) -> Result<(), DbError> {
    let cid = chain_id.to_string();
    for (i, link_id) in link_ids.iter().enumerate() {
        sqlx::query("UPDATE chain_links SET position = ? WHERE id = ? AND chain_id = ?")
            .bind(i as i64)
            .bind(link_id.to_string())
            .bind(&cid)
            .execute(pool)
            .await?;
    }
    let _ = record_change(pool, "chain_link", &cid, "reorder", None).await;
    Ok(())
}

pub async fn get_chain_with_links(
    pool: &SqlitePool,
    id: &Uuid,
) -> Result<Option<(PlaybackChain, Vec<ChainLink>)>, DbError> {
    let chain = get_chain(pool, id).await?;
    match chain {
        Some(c) => {
            let links = get_chain_links(pool, id).await?;
            Ok(Some((c, links)))
        }
        None => Ok(None),
    }
}

pub async fn create_playlist(
    pool: &SqlitePool,
    input: &PlaylistCreate,
    user_id: Option<&Uuid>,
) -> Result<Playlist, DbError> {
    let mut tx = pool.begin_with("BEGIN IMMEDIATE").await?;
    let pl = create_playlist_tx(&mut tx, input, user_id).await?;
    tx.commit().await?;
    Ok(pl)
}

pub async fn create_playlist_tx(
    tx: &mut sqlx::Transaction<'_, sqlx::Sqlite>,
    input: &PlaylistCreate,
    user_id: Option<&Uuid>,
) -> Result<Playlist, DbError> {
    let id = Uuid::new_v4();
    let now = Utc::now().to_rfc3339();
    let uid_str = user_id.map(|u| u.to_string());
    sqlx::query(
        "INSERT INTO playlists (id, name, description, track_count, created_at, updated_at, user_id, share_code, is_public) VALUES (?, ?, ?, 0, ?, ?, ?, NULL, 0)",
    )
    .bind(id.to_string())
    .bind(&input.name)
    .bind(&input.description)
    .bind(&now)
    .bind(&now)
    .bind(&uid_str)
    .execute(&mut **tx)
    .await?;

    record_change_tx(tx, "playlist", &id.to_string(), "create", None).await?;

    Ok(Playlist {
        id,
        name: input.name.clone(),
        description: input.description.clone(),
        track_count: 0,
        share_code: None,
        is_public: false,
        created_at: now.parse().unwrap_or_else(|_| Utc::now()),
        updated_at: Utc::now(),
    })
}

pub async fn list_playlists(
    pool: &SqlitePool,
    user_id: Option<&Uuid>,
) -> Result<Vec<Playlist>, DbError> {
    let rows = if let Some(uid) = user_id {
        let uid_str = uid.to_string();
        sqlx::query(
            "SELECT id, name, description, track_count, share_code, is_public, \
             created_at, updated_at FROM playlists \
             WHERE user_id = ? ORDER BY name COLLATE NOCASE ASC",
        )
        .bind(&uid_str)
        .fetch_all(pool)
        .await?
    } else {
        sqlx::query(
            "SELECT id, name, description, track_count, share_code, is_public, created_at, updated_at FROM playlists ORDER BY name COLLATE NOCASE ASC",
        )
        .fetch_all(pool)
        .await?
    };

    Ok(rows.iter().map(row_to_playlist).collect())
}

pub async fn get_playlist(pool: &SqlitePool, id: &Uuid) -> Result<Option<Playlist>, DbError> {
    let id_str = id.to_string();
    let rows = sqlx::query(
        "SELECT id, name, description, track_count, share_code, is_public, created_at, updated_at FROM playlists WHERE id = ?",
    )
    .bind(&id_str)
    .fetch_all(pool)
    .await?;

    Ok(rows.first().map(row_to_playlist))
}

pub async fn update_playlist(
    pool: &SqlitePool,
    id: &Uuid,
    name: Option<&str>,
    description: Option<Option<&str>>,
) -> Result<Option<Playlist>, DbError> {
    // LC-03: Delegate to single transactional CAS authority so playlists.version and change_journal stay consistent.
    match update_playlist_cas(pool, id, None, name, description).await {
        Ok((pl, _)) => Ok(Some(pl)),
        Err(PlaylistCasError::NotFound) => Ok(None),
        Err(PlaylistCasError::Db(e)) => Err(e),
        Err(other) => Err(DbError::InvalidData(format!("{other:?}"))),
    }
}

pub async fn delete_playlist(pool: &SqlitePool, id: &Uuid) -> Result<bool, DbError> {
    // LC-03: Delegate to single transactional CAS authority.
    match delete_playlist_cas(pool, id, None).await {
        Ok(()) => Ok(true),
        Err(PlaylistCasError::NotFound) => Ok(false),
        Err(PlaylistCasError::Db(e)) => Err(e),
        Err(other) => Err(DbError::InvalidData(format!("{other:?}"))),
    }
}

pub async fn set_share_code(
    pool: &SqlitePool,
    playlist_id: &Uuid,
    share_code: Option<&str>,
) -> Result<(), DbError> {
    let id_str = playlist_id.to_string();
    let mut tx = pool.begin_with("BEGIN IMMEDIATE").await?;
    let res = sqlx::query("UPDATE playlists SET share_code = ?, is_public = ? WHERE id = ?")
        .bind(share_code)
        .bind(if share_code.is_some() { 1 } else { 0 })
        .bind(&id_str)
        .execute(&mut *tx)
        .await?;
    if res.rows_affected() > 0 {
        record_change_tx(&mut tx, "playlist", &id_str, "share", None).await?;
    }
    tx.commit().await?;
    Ok(())
}

pub async fn find_playlist_by_share_code(
    pool: &SqlitePool,
    code: &str,
) -> Result<Option<(Playlist, Vec<(PlaylistTrack, Track)>)>, DbError> {
    let rows = sqlx::query(
        "SELECT id, name, description, track_count, share_code, is_public, created_at, updated_at FROM playlists WHERE share_code = ? AND is_public = 1",
    )
    .bind(code)
    .fetch_all(pool)
    .await?;

    match rows.first() {
        Some(r) => {
            let playlist = row_to_playlist(r);
            let tracks = get_playlist_tracks(pool, &playlist.id).await?;
            Ok(Some((playlist, tracks)))
        }
        None => Ok(None),
    }
}

pub async fn add_track_to_playlist(
    pool: &SqlitePool,
    playlist_id: &Uuid,
    track_id: &Uuid,
) -> Result<PlaylistTrack, DbError> {
    // LC-03: Delegate to single transactional CAS authority (bumps version & writes change_journal).
    match add_track_to_playlist_cas(pool, playlist_id, track_id, None).await {
        Ok((pt, _)) => Ok(pt),
        Err(PlaylistCasError::Db(e)) => Err(e),
        Err(PlaylistCasError::NotFound) => Err(DbError::InvalidData(format!(
            "playlist not found: {playlist_id}"
        ))),
        Err(PlaylistCasError::InvalidTrackIds(_)) => {
            Err(DbError::InvalidData(format!("track not found: {track_id}")))
        }
        Err(other) => Err(DbError::InvalidData(format!("{other:?}"))),
    }
}

pub async fn add_track_to_playlist_tx(
    tx: &mut sqlx::Transaction<'_, sqlx::Sqlite>,
    playlist_id: &Uuid,
    track_id: &Uuid,
) -> Result<PlaylistTrack, DbError> {
    let id = Uuid::new_v4();
    let now = Utc::now().to_rfc3339();
    let p_id = playlist_id.to_string();
    let t_id = track_id.to_string();

    let max_pos: Option<i64> =
        sqlx::query_scalar("SELECT MAX(position) FROM playlist_tracks WHERE playlist_id = ?")
            .bind(&p_id)
            .fetch_one(&mut **tx)
            .await?;
    let position = max_pos.unwrap_or(-1) + 1;

    sqlx::query(
        "INSERT INTO playlist_tracks (id, playlist_id, track_id, position, added_at) VALUES (?, ?, ?, ?, ?)",
    )
    .bind(id.to_string())
    .bind(&p_id)
    .bind(&t_id)
    .bind(position)
    .bind(&now)
    .execute(&mut **tx)
    .await?;

    sqlx::query(
        "UPDATE playlists SET track_count = (SELECT COUNT(*) FROM playlist_tracks WHERE playlist_id = ?), updated_at = ? WHERE id = ?",
    )
    .bind(&p_id)
    .bind(&now)
    .bind(&p_id)
    .execute(&mut **tx)
    .await?;

    Ok(PlaylistTrack {
        id,
        playlist_id: *playlist_id,
        track_id: *track_id,
        position,
        added_at: Utc::now(),
    })
}

pub async fn remove_track_from_playlist(
    pool: &SqlitePool,
    playlist_id: &Uuid,
    track_id: &Uuid,
) -> Result<bool, DbError> {
    // LC-03: Delegate to single transactional CAS authority (removes one occurrence, compacts positions, bumps version).
    match remove_playlist_entry_cas(pool, playlist_id, track_id, false, None).await {
        Ok((removed, _)) => Ok(removed),
        Err(PlaylistCasError::NotFound) => Ok(false),
        Err(PlaylistCasError::Db(e)) => Err(e),
        Err(other) => Err(DbError::InvalidData(format!("{other:?}"))),
    }
}

pub async fn reorder_playlist_tracks(
    pool: &SqlitePool,
    playlist_id: &Uuid,
    track_ids: &[Uuid],
) -> Result<(), DbError> {
    // LC-03: Delegate to single transactional CAS authority (validates track IDs, bumps version, atomic journal).
    match replace_playlist_tracks_cas(pool, playlist_id, None, track_ids).await {
        Ok(_) => Ok(()),
        Err(PlaylistCasError::Db(e)) => Err(e),
        Err(PlaylistCasError::NotFound) => Err(DbError::InvalidData(format!(
            "playlist not found: {playlist_id}"
        ))),
        Err(PlaylistCasError::InvalidTrackIds(missing)) => Err(DbError::InvalidData(format!(
            "invalid track ids: {missing:?}"
        ))),
        Err(other) => Err(DbError::InvalidData(format!("{other:?}"))),
    }
}

pub async fn get_playlist_tracks(
    pool: &SqlitePool,
    playlist_id: &Uuid,
) -> Result<Vec<(PlaylistTrack, Track)>, DbError> {
    let p_id = playlist_id.to_string();
    let rows = sqlx::query(
        "SELECT pt.id, pt.playlist_id, pt.track_id, pt.position, pt.added_at,
                t.id as t_id, t.title, t.artist, t.album, t.album_artist,
                t.duration_ms, t.file_path, t.format, t.sample_rate, t.bit_depth, t.channels,
                t.artwork_id, t.genre, t.year, t.track_number, t.disc_number, t.content_hash,
                t.file_size, t.file_mtime_ns, t.starred, t.rating, t.starred_at,
                t.replaygain_track_gain, t.replaygain_track_peak,
                t.created_at as t_created_at, t.updated_at as t_updated_at
         FROM playlist_tracks pt
         JOIN tracks t ON t.id = pt.track_id
         WHERE pt.playlist_id = ?
         ORDER BY pt.position ASC",
    )
    .bind(&p_id)
    .fetch_all(pool)
    .await?;

    Ok(rows
        .iter()
        .map(|r| {
            let playlist_track = PlaylistTrack {
                id: Uuid::parse_str(r.get::<&str, _>("id")).unwrap_or(Uuid::nil()),
                playlist_id: Uuid::parse_str(r.get::<&str, _>("playlist_id"))
                    .unwrap_or(Uuid::nil()),
                track_id: Uuid::parse_str(r.get::<&str, _>("track_id")).unwrap_or(Uuid::nil()),
                position: r.get("position"),
                added_at: r
                    .get::<&str, _>("added_at")
                    .parse()
                    .unwrap_or_else(|_| Utc::now()),
            };
            let track = Track {
                id: playlist_track.track_id,
                title: r.get("title"),
                artist: r.get("artist"),
                album: r.get("album"),
                album_artist: r.get("album_artist"),
                duration_ms: r.get::<Option<i64>, _>("duration_ms").map(|v| v as u64),
                file_path: r.get("file_path"),
                format: parse_format(r.get::<&str, _>("format")),
                sample_rate: r.get::<Option<i64>, _>("sample_rate").map(|v| v as u32),
                bit_depth: r.get::<Option<i64>, _>("bit_depth").map(|v| v as u8),
                channels: r.get::<Option<i64>, _>("channels").map(|v| v as u8),
                artwork_id: r
                    .get::<Option<&str>, _>("artwork_id")
                    .and_then(|s| Uuid::parse_str(s).ok()),
                genre: r.get("genre"),
                year: r.get::<Option<i64>, _>("year").map(|v| v as i32),
                track_number: r.get::<Option<i64>, _>("track_number").map(|v| v as u32),
                disc_number: r.get::<Option<i64>, _>("disc_number").map(|v| v as u32),
                content_hash: r.get("content_hash"),
                file_size: r
                    .try_get::<Option<i64>, _>("file_size")
                    .ok()
                    .flatten()
                    .map(|v| v as u64),
                file_mtime_ns: r.try_get::<Option<i64>, _>("file_mtime_ns").ok().flatten(),
                starred: r.try_get::<i64, _>("starred").unwrap_or(0) != 0,
                rating: r.try_get::<i64, _>("rating").unwrap_or(0).clamp(0, 5) as u8,
                starred_at: r.try_get::<Option<String>, _>("starred_at").ok().flatten(),
                replaygain_track_gain: r
                    .try_get::<Option<f64>, _>("replaygain_track_gain")
                    .ok()
                    .flatten(),
                replaygain_track_peak: r
                    .try_get::<Option<f64>, _>("replaygain_track_peak")
                    .ok()
                    .flatten(),
                created_at: r
                    .get::<&str, _>("t_created_at")
                    .parse()
                    .unwrap_or_else(|_| Utc::now()),
                updated_at: r
                    .get::<&str, _>("t_updated_at")
                    .parse()
                    .unwrap_or_else(|_| Utc::now()),
            };
            (playlist_track, track)
        })
        .collect())
}

pub async fn upsert_track(pool: &SqlitePool, track: &Track) -> Result<(), DbError> {
    let mut tx = pool.begin_with("BEGIN IMMEDIATE").await?;
    upsert_track_tx(&mut tx, track).await?;
    tx.commit().await?;
    Ok(())
}

pub async fn find_tracks_by_content_hash(
    pool: &SqlitePool,
    hash: &str,
) -> Result<Vec<Track>, DbError> {
    let rows = sqlx::query(
        "SELECT id, title, artist, album, album_artist, duration_ms, file_path, format, sample_rate, bit_depth, channels, artwork_id, genre, year, track_number, disc_number, content_hash, file_size, file_mtime_ns, starred, rating, starred_at, replaygain_track_gain, replaygain_track_peak, created_at, updated_at FROM tracks WHERE content_hash = ?",
    )
    .bind(hash)
    .fetch_all(pool)
    .await?;
    Ok(rows.iter().map(row_to_track).collect())
}

pub async fn star_track_tx(
    tx: &mut sqlx::Transaction<'_, sqlx::Sqlite>,
    track_id: &Uuid,
    starred: bool,
) -> Result<bool, DbError> {
    let result = if starred {
        sqlx::query("UPDATE tracks SET starred = 1, starred_at = ? WHERE id = ?")
            .bind(Utc::now().to_rfc3339())
            .bind(track_id.to_string())
            .execute(&mut **tx)
            .await?
    } else {
        sqlx::query("UPDATE tracks SET starred = 0, starred_at = NULL WHERE id = ?")
            .bind(track_id.to_string())
            .execute(&mut **tx)
            .await?
    };
    let affected = result.rows_affected() > 0;
    if affected {
        record_change_tx(
            tx,
            "track",
            &track_id.to_string(),
            if starred { "star" } else { "unstar" },
            None,
        )
        .await?;
    }
    Ok(affected)
}

pub async fn star_track(
    pool: &SqlitePool,
    track_id: &Uuid,
    starred: bool,
) -> Result<bool, DbError> {
    let mut tx = pool.begin_with("BEGIN IMMEDIATE").await?;
    let affected = star_track_tx(&mut tx, track_id, starred).await?;
    tx.commit().await?;
    Ok(affected)
}

pub async fn rate_track(pool: &SqlitePool, track_id: &Uuid, rating: u8) -> Result<bool, DbError> {
    let rating = rating.min(5);
    let mut tx = pool.begin_with("BEGIN IMMEDIATE").await?;
    let result = sqlx::query("UPDATE tracks SET rating = ? WHERE id = ?")
        .bind(rating as i64)
        .bind(track_id.to_string())
        .execute(&mut *tx)
        .await?;
    let affected = result.rows_affected() > 0;
    if affected {
        record_change_tx(&mut tx, "track", &track_id.to_string(), "rate", None).await?;
    }
    tx.commit().await?;
    Ok(affected)
}

pub async fn get_starred_tracks(pool: &SqlitePool) -> Result<Vec<Track>, DbError> {
    let rows = sqlx::query(
        "SELECT id, title, artist, album, album_artist, duration_ms, file_path, format, sample_rate, bit_depth, channels, artwork_id, genre, year, track_number, disc_number, content_hash, file_size, file_mtime_ns, starred, rating, starred_at, replaygain_track_gain, replaygain_track_peak, created_at, updated_at FROM tracks WHERE starred = 1 ORDER BY starred_at DESC",
    )
    .fetch_all(pool)
    .await?;
    Ok(rows.iter().map(row_to_track).collect())
}

pub async fn upsert_track_tx(
    tx: &mut sqlx::Transaction<'_, sqlx::Sqlite>,
    track: &Track,
) -> Result<(), DbError> {
    upsert_track_tx_returning_id(tx, track).await.map(|_| ())
}

/// TC02 / R6-E01: Canonical track upsert authority inside an active write transaction.
///
/// - If `track.file_path` already exists, preserves its existing `tracks.id` (never breaks FKs
///   or AirCat/Import track IDs) and clears stale `content_hash` on size/mtime drift.
/// - If `track.file_path` is new and proposed `track.id` collides with a *distinct* `file_path`
///   (e.g. two legitimate roots sharing the same relative path), allocates a unique persisted UUID
///   instead of failing the batch, and returns the authoritative stored `Uuid`.
pub async fn upsert_track_tx_returning_id(
    tx: &mut sqlx::Transaction<'_, sqlx::Sqlite>,
    track: &Track,
) -> Result<Uuid, DbError> {
    let format = track.format.as_str();
    let now = track.updated_at.to_rfc3339();
    let created = track.created_at.to_rfc3339();
    let artwork_id = track.artwork_id.map(|u| u.to_string());

    let existing_id_for_path: Option<String> =
        sqlx::query_scalar("SELECT id FROM tracks WHERE file_path = ?")
            .bind(&track.file_path)
            .fetch_optional(&mut **tx)
            .await?;

    let effective_uuid = if let Some(ref existing_str) = existing_id_for_path {
        Uuid::parse_str(existing_str).unwrap_or(track.id)
    } else {
        let mut candidate = track.id;
        let mut resolved = None;
        for attempt in 0..8 {
            let cand_str = candidate.to_string();
            let existing_path_for_id: Option<String> =
                sqlx::query_scalar("SELECT file_path FROM tracks WHERE id = ?")
                    .bind(&cand_str)
                    .fetch_optional(&mut **tx)
                    .await?;
            match existing_path_for_id {
                None => {
                    resolved = Some(candidate);
                    break;
                }
                Some(other_path) if other_path == track.file_path => {
                    resolved = Some(candidate);
                    break;
                }
                Some(_) => {
                    if attempt == 7 {
                        return Err(DbError::InvalidData(format!(
                            "unable to allocate unique track_id after collision retries for {}",
                            track.file_path
                        )));
                    }
                    candidate = Uuid::new_v4();
                }
            }
        }
        resolved.unwrap_or(track.id)
    };
    let id = effective_uuid.to_string();

    sqlx::query(
        "INSERT INTO tracks (id, title, artist, album, album_artist, duration_ms, file_path, format, sample_rate, bit_depth, channels, artwork_id, genre, year, track_number, disc_number, content_hash, file_size, file_mtime_ns, created_at, updated_at)
         VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)
         ON CONFLICT(file_path) DO UPDATE SET
            title = excluded.title,
            artist = excluded.artist,
            album = excluded.album,
            album_artist = excluded.album_artist,
            duration_ms = excluded.duration_ms,
            format = excluded.format,
            sample_rate = excluded.sample_rate,
            bit_depth = excluded.bit_depth,
            channels = excluded.channels,
            artwork_id = excluded.artwork_id,
            genre = excluded.genre,
            year = excluded.year,
            track_number = excluded.track_number,
            disc_number = excluded.disc_number,
            content_hash = CASE
                WHEN excluded.content_hash IS NOT NULL THEN excluded.content_hash
                WHEN (tracks.file_size IS NOT excluded.file_size) OR (tracks.file_mtime_ns IS NOT excluded.file_mtime_ns) THEN NULL
                ELSE tracks.content_hash
            END,
            file_size = excluded.file_size,
            file_mtime_ns = excluded.file_mtime_ns,
            updated_at = excluded.updated_at",
    )
    .bind(&id)
    .bind(&track.title)
    .bind(&track.artist)
    .bind(&track.album)
    .bind(&track.album_artist)
    .bind(track.duration_ms.map(|v| v as i64))
    .bind(&track.file_path)
    .bind(format)
    .bind(track.sample_rate.map(|v| v as i64))
    .bind(track.bit_depth.map(|v| v as i64))
    .bind(track.channels.map(|v| v as i64))
    .bind(&artwork_id)
    .bind(&track.genre)
    .bind(track.year.map(|v| v as i64))
    .bind(track.track_number.map(|v| v as i64))
    .bind(track.disc_number.map(|v| v as i64))
    .bind(&track.content_hash)
    .bind(track.file_size.map(|v| v as i64))
    .bind(track.file_mtime_ns)
    .bind(&created)
    .bind(&now)
    .execute(&mut **tx)
    .await?;

    // EX-01: Record change_journal entry inside the SAME SQLite transaction using the authoritative PK.
    record_change_tx(tx, "track", &id, "upsert", None).await?;

    Ok(effective_uuid)
}

pub async fn upsert_track_returning_id(pool: &SqlitePool, track: &Track) -> Result<Uuid, DbError> {
    let mut tx = pool.begin_with("BEGIN IMMEDIATE").await?;
    let stored_id = upsert_track_tx_returning_id(&mut tx, track).await?;
    tx.commit().await?;
    Ok(stored_id)
}

pub async fn upsert_tracks_returning_ids(
    pool: &SqlitePool,
    tracks: &[Track],
) -> Result<Vec<Uuid>, DbError> {
    if tracks.is_empty() {
        return Ok(Vec::new());
    }
    let mut tx = pool.begin_with("BEGIN IMMEDIATE").await?;
    let mut ids = Vec::with_capacity(tracks.len());
    for track in tracks {
        ids.push(upsert_track_tx_returning_id(&mut tx, track).await?);
    }
    tx.commit().await?;
    Ok(ids)
}

pub async fn upsert_tracks(pool: &SqlitePool, tracks: &[Track]) -> Result<usize, DbError> {
    if tracks.is_empty() {
        return Ok(0);
    }
    let mut tx = pool.begin_with("BEGIN IMMEDIATE").await?;
    for track in tracks {
        upsert_track_tx(&mut tx, track).await?;
    }
    tx.commit().await?;
    Ok(tracks.len())
}

pub async fn list_tracks(pool: &SqlitePool) -> Result<Vec<Track>, DbError> {
    let rows = sqlx::query(
        "SELECT id, title, artist, album, album_artist, duration_ms, file_path, format, sample_rate, bit_depth, channels, artwork_id, genre, year, track_number, disc_number, content_hash, file_size, file_mtime_ns, starred, rating, starred_at, replaygain_track_gain, replaygain_track_peak, created_at, updated_at FROM tracks ORDER BY title ASC",
    )
    .fetch_all(pool)
    .await?;

    let tracks = rows.iter().map(row_to_track).collect();

    Ok(tracks)
}

pub async fn list_tracks_tx(
    tx: &mut sqlx::Transaction<'_, sqlx::Sqlite>,
) -> Result<Vec<Track>, DbError> {
    let rows = sqlx::query(
        "SELECT id, title, artist, album, album_artist, duration_ms, file_path, format, sample_rate, bit_depth, channels, artwork_id, genre, year, track_number, disc_number, content_hash, file_size, file_mtime_ns, starred, rating, starred_at, replaygain_track_gain, replaygain_track_peak, created_at, updated_at FROM tracks ORDER BY title ASC",
    )
    .fetch_all(&mut **tx)
    .await?;

    Ok(rows.iter().map(row_to_track).collect())
}

pub async fn search_tracks(pool: &SqlitePool, q: &str) -> Result<Vec<Track>, DbError> {
    let pattern = format!("%{q}%");
    let rows = sqlx::query(
        "SELECT id, title, artist, album, album_artist, duration_ms, file_path, format, sample_rate, bit_depth, channels, artwork_id, genre, year, track_number, disc_number, content_hash, file_size, file_mtime_ns, starred, rating, starred_at, replaygain_track_gain, replaygain_track_peak, created_at, updated_at FROM tracks WHERE title LIKE ? OR artist LIKE ? OR album LIKE ? OR album_artist LIKE ? OR format LIKE ? ORDER BY title ASC",
    )
    .bind(&pattern)
    .bind(&pattern)
    .bind(&pattern)
    .bind(&pattern)
    .bind(&pattern)
    .fetch_all(pool)
    .await?;

    let tracks = rows.iter().map(row_to_track).collect();

    Ok(tracks)
}

pub async fn search_tracks_advanced(pool: &SqlitePool, query: &str) -> Result<Vec<Track>, DbError> {
    let mut sql = String::from(
        "SELECT id, title, artist, album, album_artist, duration_ms, file_path, format, sample_rate, bit_depth, channels, artwork_id, genre, year, track_number, disc_number, content_hash, file_size, file_mtime_ns, starred, rating, starred_at, replaygain_track_gain, replaygain_track_peak, created_at, updated_at FROM tracks WHERE 1=1"
    );
    let mut params: Vec<String> = Vec::new();

    let mut fulltext_parts: Vec<String> = Vec::new();

    for token in query.split_whitespace() {
        if let Some((key, val)) = token.split_once(':') {
            match key.to_lowercase().as_str() {
                "artist" => {
                    params.push(format!("%{val}%"));
                    sql.push_str(&format!(" AND artist LIKE ?{}", params.len()));
                }
                "album" => {
                    params.push(format!("%{val}%"));
                    sql.push_str(&format!(" AND album LIKE ?{}", params.len()));
                }
                "genre" => {
                    params.push(format!("%{val}%"));
                    sql.push_str(&format!(" AND genre LIKE ?{}", params.len()));
                }
                "format" => {
                    params.push(val.to_uppercase());
                    sql.push_str(&format!(" AND format = ?{}", params.len()));
                }
                "year" => {
                    if let Some(rest) = val.strip_prefix('>') {
                        if let Ok(y) = rest.parse::<i32>() {
                            params.push(y.to_string());
                            sql.push_str(&format!(" AND year > ?{}", params.len()));
                        }
                    } else if let Some(rest) = val.strip_prefix('<') {
                        if let Ok(y) = rest.parse::<i32>() {
                            params.push(y.to_string());
                            sql.push_str(&format!(" AND year < ?{}", params.len()));
                        }
                    } else if let Some(rest) = val.strip_prefix(">=") {
                        if let Ok(y) = rest.parse::<i32>() {
                            params.push(y.to_string());
                            sql.push_str(&format!(" AND year >= ?{}", params.len()));
                        }
                    } else if let Some(rest) = val.strip_prefix("<=") {
                        if let Ok(y) = rest.parse::<i32>() {
                            params.push(y.to_string());
                            sql.push_str(&format!(" AND year <= ?{}", params.len()));
                        }
                    } else if let Ok(y) = val.parse::<i32>() {
                        params.push(y.to_string());
                        sql.push_str(&format!(" AND year = ?{}", params.len()));
                    }
                }
                "rating" => {
                    if let Some(rest) = val.strip_prefix('>') {
                        if let Ok(r) = rest.parse::<i32>() {
                            params.push(r.to_string());
                            sql.push_str(&format!(" AND rating >= ?{}", params.len()));
                        }
                    } else if let Ok(r) = val.parse::<i32>() {
                        params.push(r.to_string());
                        sql.push_str(&format!(" AND rating = ?{}", params.len()));
                    }
                }
                _ => {
                    fulltext_parts.push(format!("%{token}%"));
                }
            }
        } else {
            fulltext_parts.push(format!("%{token}%"));
        }
    }

    if !fulltext_parts.is_empty() {
        let like_clauses: Vec<String> = fulltext_parts
            .iter()
            .map(|p| {
                params.push(p.clone());
                format!(
                    "(title LIKE ?{} OR artist LIKE ?{} OR album LIKE ?{})",
                    params.len(),
                    params.len(),
                    params.len()
                )
            })
            .collect();
        sql.push_str(" AND (");
        sql.push_str(&like_clauses.join(" AND "));
        sql.push(')');
    }

    sql.push_str(" ORDER BY title ASC LIMIT 100");

    let mut query_builder = sqlx::query(&sql);
    for p in &params {
        query_builder = query_builder.bind(p);
    }

    let rows = query_builder.fetch_all(pool).await?;
    let tracks = rows.iter().map(row_to_track).collect();
    Ok(tracks)
}

pub async fn list_tracks_paged(
    pool: &SqlitePool,
    limit: i64,
    offset: i64,
) -> Result<Vec<Track>, DbError> {
    let rows = sqlx::query(
        "SELECT id, title, artist, album, album_artist, duration_ms, file_path, format, sample_rate, bit_depth, channels, artwork_id, genre, year, track_number, disc_number, content_hash, file_size, file_mtime_ns, starred, rating, starred_at, replaygain_track_gain, replaygain_track_peak, created_at, updated_at FROM tracks ORDER BY title ASC LIMIT ? OFFSET ?",
    )
    .bind(limit)
    .bind(offset)
    .fetch_all(pool)
    .await?;

    let tracks = rows.iter().map(row_to_track).collect();

    Ok(tracks)
}

pub async fn count_tracks(pool: &SqlitePool) -> Result<i64, DbError> {
    let count: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM tracks")
        .fetch_one(pool)
        .await?;
    Ok(count)
}

pub async fn library_stats(pool: &SqlitePool) -> Result<LibraryStats, DbError> {
    let row = sqlx::query(
        "SELECT COUNT(*) as tracks, COUNT(DISTINCT album) as albums, COUNT(DISTINCT artist) as artists FROM tracks",
    )
    .fetch_one(pool)
    .await?;

    Ok(LibraryStats {
        tracks: row.get("tracks"),
        albums: row.get("albums"),
        artists: row.get("artists"),
    })
}

pub async fn get_track(pool: &SqlitePool, id: &Uuid) -> Result<Option<Track>, DbError> {
    let id_str = id.to_string();
    let rows = sqlx::query(
        "SELECT id, title, artist, album, album_artist, duration_ms, file_path, format, sample_rate, bit_depth, channels, artwork_id, genre, year, track_number, disc_number, content_hash, file_size, file_mtime_ns, starred, rating, starred_at, replaygain_track_gain, replaygain_track_peak, created_at, updated_at FROM tracks WHERE id = ?",
    )
    .bind(&id_str)
    .fetch_all(pool)
    .await?;

    Ok(rows.first().map(row_to_track))
}

pub async fn delete_track(pool: &SqlitePool, id: &Uuid) -> Result<bool, DbError> {
    let id_str = id.to_string();
    let mut tx = pool.begin_with("BEGIN IMMEDIATE").await?;
    let result = sqlx::query("DELETE FROM tracks WHERE id = ?")
        .bind(&id_str)
        .execute(&mut *tx)
        .await?;
    let deleted = result.rows_affected() > 0;
    if deleted {
        record_change_tx(&mut tx, "track", &id_str, "delete", None).await?;
    }
    tx.commit().await?;
    Ok(deleted)
}

pub async fn delete_all_tracks(pool: &SqlitePool) -> Result<u64, DbError> {
    let mut tx = pool.begin_with("BEGIN IMMEDIATE").await?;
    let count = delete_all_tracks_tx(&mut tx).await?;
    tx.commit().await?;
    Ok(count)
}

pub async fn delete_all_tracks_tx(
    tx: &mut sqlx::Transaction<'_, sqlx::Sqlite>,
) -> Result<u64, DbError> {
    let result = sqlx::query("DELETE FROM tracks").execute(&mut **tx).await?;
    let count = result.rows_affected();
    if count > 0 {
        record_change_tx(tx, "track", "all", "delete_all", None).await?;
    }
    Ok(count)
}

pub async fn find_track_by_path(
    pool: &SqlitePool,
    file_path: &str,
) -> Result<Option<Track>, DbError> {
    let rows = sqlx::query(
        "SELECT id, title, artist, album, album_artist, duration_ms, file_path, format, sample_rate, bit_depth, channels, artwork_id, genre, year, track_number, disc_number, content_hash, file_size, file_mtime_ns, starred, rating, starred_at, replaygain_track_gain, replaygain_track_peak, created_at, updated_at FROM tracks WHERE file_path = ?",
    )
    .bind(file_path)
    .fetch_all(pool)
    .await?;

    Ok(rows.first().map(row_to_track))
}

pub async fn find_tracks_by_paths(
    pool: &SqlitePool,
    paths: &[String],
) -> Result<Vec<Track>, DbError> {
    if paths.is_empty() {
        return Ok(Vec::new());
    }
    let placeholders: Vec<String> = (0..paths.len()).map(|_| "?".to_string()).collect();
    let sql = format!(
        "SELECT id, title, artist, album, album_artist, duration_ms, file_path, format, sample_rate, bit_depth, channels, artwork_id, genre, year, track_number, disc_number, content_hash, file_size, file_mtime_ns, starred, rating, starred_at, replaygain_track_gain, replaygain_track_peak, created_at, updated_at FROM tracks WHERE file_path IN ({})",
        placeholders.join(",")
    );
    let mut query = sqlx::query(&sql);
    for path in paths {
        query = query.bind(path);
    }
    let rows = query.fetch_all(pool).await?;
    Ok(rows.iter().map(row_to_track).collect())
}

pub async fn create_sync_device(
    pool: &SqlitePool,
    id: &Uuid,
    name: &str,
    device_type: &str,
    fingerprint: Option<&str>,
) -> Result<(), DbError> {
    let now = Utc::now().to_rfc3339();
    sqlx::query(
        "INSERT INTO sync_devices (id, name, device_type, fingerprint, paired_at) VALUES (?, ?, ?, ?, ?)",
    )
    .bind(id.to_string())
    .bind(name)
    .bind(device_type)
    .bind(fingerprint)
    .bind(&now)
    .execute(pool)
    .await?;
    Ok(())
}

pub async fn list_sync_devices(
    pool: &SqlitePool,
) -> Result<Vec<(String, String, String, bool, Option<String>)>, DbError> {
    let rows = sqlx::query(
        "SELECT id, name, device_type, revoked, last_seen FROM sync_devices ORDER BY revoked ASC, name ASC",
    )
    .fetch_all(pool)
    .await?;
    Ok(rows
        .iter()
        .map(|r| {
            let revoked: bool = r.get::<i64, _>("revoked") != 0;
            (
                r.get("id"),
                r.get("name"),
                r.get("device_type"),
                revoked,
                r.get("last_seen"),
            )
        })
        .collect())
}

pub async fn revoke_sync_device(pool: &SqlitePool, id: &Uuid) -> Result<bool, DbError> {
    let result = sqlx::query("UPDATE sync_devices SET revoked = 1 WHERE id = ?")
        .bind(id.to_string())
        .execute(pool)
        .await?;
    Ok(result.rows_affected() > 0)
}

pub async fn create_pairing_token(
    pool: &SqlitePool,
    id: &Uuid,
    code: &str,
    device_name: &str,
    expires_at: &str,
) -> Result<(), DbError> {
    sqlx::query(
        "INSERT INTO sync_pairing_tokens (id, code, device_name, expires_at) VALUES (?, ?, ?, ?)",
    )
    .bind(id.to_string())
    .bind(code)
    .bind(device_name)
    .bind(expires_at)
    .execute(pool)
    .await?;
    Ok(())
}

pub async fn consume_pairing_token(
    pool: &SqlitePool,
    code: &str,
) -> Result<Option<(Uuid, String)>, DbError> {
    // LC-09: Atomic single-use token consumption inside BEGIN IMMEDIATE transaction.
    let mut tx = pool.begin_with("BEGIN IMMEDIATE").await?;
    let row = sqlx::query(
        "SELECT id, device_name, expires_at FROM sync_pairing_tokens WHERE code = ? AND used = 0 LIMIT 1",
    )
    .bind(code)
    .fetch_optional(&mut *tx)
    .await?;
    let Some(r) = row else {
        return Ok(None);
    };
    let expires_at: &str = r.get("expires_at");
    if let Ok(exp) = chrono::DateTime::parse_from_rfc3339(expires_at) {
        if exp < Utc::now() {
            return Ok(None);
        }
    }
    let token_id: String = r.get("id");
    let device_name: String = r.get("device_name");
    let res = sqlx::query("UPDATE sync_pairing_tokens SET used = 1 WHERE id = ? AND used = 0")
        .bind(&token_id)
        .execute(&mut *tx)
        .await?;
    if res.rows_affected() != 1 {
        return Ok(None);
    }
    tx.commit().await?;
    Ok(Some((
        Uuid::parse_str(&token_id).unwrap_or(Uuid::nil()),
        device_name,
    )))
}

/// Atomically consumes a single-use sync pairing code AND registers the paired `sync_devices`
/// row in ONE `BEGIN IMMEDIATE` SQLite transaction (LC-09), preventing double redemption under
/// concurrent confirm races and preserving existing `sync_devices` IDs.
pub async fn consume_pairing_token_and_register_device(
    pool: &SqlitePool,
    code: &str,
    device_id: &Uuid,
    device_type: &str,
) -> Result<Option<(Uuid, String)>, DbError> {
    let mut tx = pool.begin_with("BEGIN IMMEDIATE").await?;
    let row = sqlx::query(
        "SELECT id, device_name, expires_at FROM sync_pairing_tokens WHERE code = ? AND used = 0 LIMIT 1",
    )
    .bind(code)
    .fetch_optional(&mut *tx)
    .await?;
    let Some(r) = row else {
        return Ok(None);
    };
    let expires_at: &str = r.get("expires_at");
    if let Ok(exp) = chrono::DateTime::parse_from_rfc3339(expires_at) {
        if exp < Utc::now() {
            return Ok(None);
        }
    }
    let token_id: String = r.get("id");
    let device_name: String = r.get("device_name");
    let res = sqlx::query("UPDATE sync_pairing_tokens SET used = 1 WHERE id = ? AND used = 0")
        .bind(&token_id)
        .execute(&mut *tx)
        .await?;
    if res.rows_affected() != 1 {
        return Ok(None);
    }
    let now = Utc::now().to_rfc3339();
    sqlx::query(
        "INSERT INTO sync_devices (id, name, device_type, fingerprint, paired_at) VALUES (?, ?, ?, NULL, ?)",
    )
    .bind(device_id.to_string())
    .bind(&device_name)
    .bind(device_type)
    .bind(&now)
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(Some((*device_id, device_name)))
}

pub async fn create_sync_job(
    pool: &SqlitePool,
    id: &Uuid,
    device_id: &Uuid,
) -> Result<(), DbError> {
    let now = Utc::now().to_rfc3339();
    sqlx::query(
        "INSERT INTO sync_jobs (id, device_id, status, created_at, updated_at) VALUES (?, ?, 'pending', ?, ?)",
    )
    .bind(id.to_string())
    .bind(device_id.to_string())
    .bind(&now)
    .bind(&now)
    .execute(pool)
    .await?;
    Ok(())
}

pub async fn add_sync_job_item(
    pool: &SqlitePool,
    id: &Uuid,
    job_id: &Uuid,
    track_id: &Uuid,
) -> Result<(), DbError> {
    sqlx::query("INSERT INTO sync_job_items (id, job_id, track_id) VALUES (?, ?, ?)")
        .bind(id.to_string())
        .bind(job_id.to_string())
        .bind(track_id.to_string())
        .execute(pool)
        .await?;
    Ok(())
}

pub async fn get_sync_job(
    pool: &SqlitePool,
    job_id: &Uuid,
) -> Result<Option<(String, i64, i64)>, DbError> {
    let rows =
        sqlx::query("SELECT status, total_items, completed_items FROM sync_jobs WHERE id = ?")
            .bind(job_id.to_string())
            .fetch_all(pool)
            .await?;
    Ok(rows.first().map(|r| {
        (
            r.get("status"),
            r.get("total_items"),
            r.get("completed_items"),
        )
    }))
}

pub async fn get_all_tracks_manifest(
    pool: &SqlitePool,
) -> Result<
    Vec<(
        Uuid,
        String,
        Option<String>,
        Option<String>,
        Option<String>,
        Option<i64>,
        String,
    )>,
    DbError,
> {
    let rows = sqlx::query(
        "SELECT id, file_path, title, artist, album, duration_ms, artwork_id FROM tracks ORDER BY file_path ASC",
    )
    .fetch_all(pool)
    .await?;
    Ok(rows
        .iter()
        .map(|r| {
            let id = Uuid::parse_str(r.get::<&str, _>("id")).unwrap_or(Uuid::nil());
            (
                id,
                r.get::<&str, _>("file_path").to_string(),
                r.get("title"),
                r.get("artist"),
                r.get("album"),
                r.get::<Option<i64>, _>("duration_ms"),
                r.get::<Option<&str>, _>("artwork_id")
                    .map(|s| s.to_string())
                    .unwrap_or_default(),
            )
        })
        .collect())
}

pub type ManifestTrackTuple = (
    Uuid,
    String,
    Option<String>,
    Option<String>,
    Option<String>,
    Option<i64>,
    String,
);

/// TC02: SQL-bounded manifest page + consistent total count inside a single read transaction
/// (eliminates full-library `get_all_tracks_manifest` materialization on paginated Sync routes).
pub async fn get_tracks_manifest_paged(
    pool: &SqlitePool,
    limit: i64,
    offset: i64,
) -> Result<(Vec<ManifestTrackTuple>, i64), DbError> {
    let mut tx = pool.begin().await?;
    let total: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM tracks")
        .fetch_one(&mut *tx)
        .await?;
    let rows = sqlx::query(
        "SELECT id, file_path, title, artist, album, duration_ms, artwork_id
         FROM tracks ORDER BY file_path ASC, id ASC LIMIT ? OFFSET ?",
    )
    .bind(limit.clamp(1, 5000))
    .bind(offset.max(0))
    .fetch_all(&mut *tx)
    .await?;
    tx.commit().await?;

    let items = rows
        .iter()
        .map(|r| {
            let id = Uuid::parse_str(r.get::<&str, _>("id")).unwrap_or(Uuid::nil());
            (
                id,
                r.get::<&str, _>("file_path").to_string(),
                r.get::<Option<String>, _>("title"),
                r.get::<Option<String>, _>("artist"),
                r.get::<Option<String>, _>("album"),
                r.get::<Option<i64>, _>("duration_ms"),
                r.get::<Option<String>, _>("artwork_id").unwrap_or_default(),
            )
        })
        .collect();
    Ok((items, total))
}

/// SD01: Locate the exact `(file_path, id)` keyset anchor at 0-based `cursor - 1` inside an
/// open read snapshot transaction so subsequent streaming batches use pure keyset seeks.
pub async fn get_tracks_manifest_anchor_tx(
    tx: &mut sqlx::Transaction<'_, sqlx::Sqlite>,
    cursor: i64,
) -> Result<Option<(String, String)>, DbError> {
    if cursor <= 0 {
        return Ok(None);
    }
    let row = sqlx::query(
        "SELECT file_path, id FROM tracks ORDER BY file_path ASC, id ASC LIMIT 1 OFFSET ?",
    )
    .bind(cursor - 1)
    .fetch_optional(&mut **tx)
    .await?;
    Ok(row.map(|r| {
        (
            r.get::<&str, _>("file_path").to_string(),
            r.get::<&str, _>("id").to_string(),
        )
    }))
}

/// SD01: Fetch a bounded keyset batch of tracks (`ORDER BY file_path ASC, id ASC`) inside an open
/// read snapshot transaction without allocating the full library in memory.
pub async fn get_tracks_manifest_batch_tx(
    tx: &mut sqlx::Transaction<'_, sqlx::Sqlite>,
    after: Option<(&str, &str)>,
    batch_size: i64,
) -> Result<Vec<ManifestTrackTuple>, DbError> {
    let limit = batch_size.clamp(1, 1000);
    let rows = match after {
        None => {
            sqlx::query(
                "SELECT id, file_path, title, artist, album, duration_ms, artwork_id
                 FROM tracks ORDER BY file_path ASC, id ASC LIMIT ?",
            )
            .bind(limit)
            .fetch_all(&mut **tx)
            .await?
        }
        Some((fp, id)) => {
            sqlx::query(
                "SELECT id, file_path, title, artist, album, duration_ms, artwork_id
                 FROM tracks
                 WHERE (file_path, id) > (?, ?)
                 ORDER BY file_path ASC, id ASC
                 LIMIT ?",
            )
            .bind(fp)
            .bind(id)
            .bind(limit)
            .fetch_all(&mut **tx)
            .await?
        }
    };
    Ok(rows
        .iter()
        .map(|r| {
            let id = Uuid::parse_str(r.get::<&str, _>("id")).unwrap_or(Uuid::nil());
            (
                id,
                r.get::<&str, _>("file_path").to_string(),
                r.get::<Option<String>, _>("title"),
                r.get::<Option<String>, _>("artist"),
                r.get::<Option<String>, _>("album"),
                r.get::<Option<i64>, _>("duration_ms"),
                r.get::<Option<String>, _>("artwork_id").unwrap_or_default(),
            )
        })
        .collect())
}

pub async fn update_track(
    pool: &SqlitePool,
    id: &Uuid,
    update: &TrackUpdate,
) -> Result<bool, DbError> {
    let id_str = id.to_string();
    let now = Utc::now().to_rfc3339();
    let mut tx = pool.begin_with("BEGIN IMMEDIATE").await?;

    let rows_affected = sqlx::query(
        "UPDATE tracks SET
            title = COALESCE(?, title),
            artist = COALESCE(?, artist),
            album = COALESCE(?, album),
            album_artist = COALESCE(?, album_artist),
            duration_ms = COALESCE(?, duration_ms),
            sample_rate = COALESCE(?, sample_rate),
            bit_depth = COALESCE(?, bit_depth),
            channels = COALESCE(?, channels),
            updated_at = ?
         WHERE id = ?",
    )
    .bind(&update.title)
    .bind(&update.artist)
    .bind(&update.album)
    .bind(&update.album_artist)
    .bind(update.duration_ms.map(|v| v as i64))
    .bind(update.sample_rate.map(|v| v as i64))
    .bind(update.bit_depth.map(|v| v as i64))
    .bind(update.channels.map(|v| v as i64))
    .bind(&now)
    .bind(&id_str)
    .execute(&mut *tx)
    .await?
    .rows_affected();

    let affected = rows_affected > 0;
    if affected {
        record_change_tx(&mut tx, "track", &id_str, "update", None).await?;
    }
    tx.commit().await?;
    Ok(affected)
}

// --- Link Device functions ---

pub async fn create_link_device(
    pool: &SqlitePool,
    device: &michi_core::LinkDevice,
) -> Result<(), DbError> {
    let now = Utc::now().to_rfc3339();
    sqlx::query(
        "INSERT INTO link_devices (device_id, alias, device_type, device_model, token_hash, permissions, created_at, last_seen, revoked) VALUES (?, ?, ?, ?, ?, ?, ?, ?, 0)",
    )
    .bind(device.device_id.to_string())
    .bind(&device.alias)
    .bind(&device.device_type)
    .bind(&device.device_model)
    .bind(&device.token_hash)
    .bind(&device.permissions_json)
    .bind(&now)
    .bind(&now)
    .execute(pool)
    .await?;
    Ok(())
}

pub async fn get_link_device_by_token_hash(
    pool: &SqlitePool,
    token_hash: &str,
) -> Result<Option<michi_core::LinkDevice>, DbError> {
    let rows = sqlx::query(
        "SELECT device_id, alias, device_type, device_model, token_hash, permissions, created_at, last_seen, revoked FROM link_devices WHERE token_hash = ?",
    )
    .bind(token_hash)
    .fetch_all(pool)
    .await?;
    Ok(rows.first().map(row_to_link_device))
}

pub async fn get_link_device(
    pool: &SqlitePool,
    device_id: &Uuid,
) -> Result<Option<michi_core::LinkDevice>, DbError> {
    let rows = sqlx::query(
        "SELECT device_id, alias, device_type, device_model, token_hash, permissions, created_at, last_seen, revoked FROM link_devices WHERE device_id = ?",
    )
    .bind(device_id.to_string())
    .fetch_all(pool)
    .await?;
    Ok(rows.first().map(row_to_link_device))
}

pub async fn list_link_devices(pool: &SqlitePool) -> Result<Vec<michi_core::LinkDevice>, DbError> {
    let rows = sqlx::query(
        "SELECT device_id, alias, device_type, device_model, token_hash, permissions, created_at, last_seen, revoked FROM link_devices ORDER BY created_at DESC",
    )
    .fetch_all(pool)
    .await?;
    Ok(rows.iter().map(row_to_link_device).collect())
}

pub async fn revoke_link_device(pool: &SqlitePool, device_id: &Uuid) -> Result<bool, DbError> {
    let result = sqlx::query("UPDATE link_devices SET revoked = 1 WHERE device_id = ?")
        .bind(device_id.to_string())
        .execute(pool)
        .await?;
    Ok(result.rows_affected() > 0)
}

pub async fn update_link_device_last_seen(
    pool: &SqlitePool,
    device_id: &Uuid,
) -> Result<(), DbError> {
    let now = Utc::now().to_rfc3339();
    sqlx::query("UPDATE link_devices SET last_seen = ? WHERE device_id = ?")
        .bind(&now)
        .bind(device_id.to_string())
        .execute(pool)
        .await?;
    Ok(())
}

// --- Pairing functions ---

pub async fn create_pairing_session(
    pool: &SqlitePool,
    session: &michi_core::PairingSessionDb,
) -> Result<(), DbError> {
    sqlx::query(
        "INSERT INTO pairing_sessions (pairing_id, code, device_name, device_type, expires_at, confirmed) VALUES (?, ?, ?, ?, ?, 0)",
    )
    .bind(session.pairing_id.to_string())
    .bind(&session.code)
    .bind(&session.device_name)
    .bind(&session.device_type)
    .bind(&session.expires_at)
    .execute(pool)
    .await?;
    Ok(())
}

pub async fn get_pairing_session_by_code(
    pool: &SqlitePool,
    code: &str,
) -> Result<Option<michi_core::PairingSessionDb>, DbError> {
    let rows = sqlx::query(
        "SELECT pairing_id, code, device_name, device_type, expires_at, confirmed FROM pairing_sessions WHERE code = ? AND confirmed = 0",
    )
    .bind(code)
    .fetch_all(pool)
    .await?;
    Ok(rows.first().map(row_to_pairing_session))
}

pub async fn confirm_pairing_session(
    pool: &SqlitePool,
    pairing_id: &Uuid,
) -> Result<bool, DbError> {
    let result = sqlx::query("UPDATE pairing_sessions SET confirmed = 1 WHERE pairing_id = ?")
        .bind(pairing_id.to_string())
        .execute(pool)
        .await?;
    Ok(result.rows_affected() > 0)
}

// --- Import Session functions ---

pub async fn create_import_session(
    pool: &SqlitePool,
    session: &michi_core::ImportSessionDb,
) -> Result<(), DbError> {
    sqlx::query(
        "INSERT INTO import_sessions (session_id, device_id, total_tracks, total_playlists, imported_tracks, imported_playlists, total_size_bytes, status, expires_at, created_at) VALUES (?, ?, ?, ?, 0, 0, 0, 'active', ?, ?)",
    )
    .bind(session.session_id.to_string())
    .bind(session.device_id.to_string())
    .bind(session.total_tracks)
    .bind(session.total_playlists)
    .bind(&session.expires_at)
    .bind(&session.created_at)
    .execute(pool)
    .await?;
    Ok(())
}

pub async fn get_import_session(
    pool: &SqlitePool,
    session_id: &Uuid,
) -> Result<Option<michi_core::ImportSessionDb>, DbError> {
    let rows = sqlx::query(
        "SELECT session_id, device_id, total_tracks, total_playlists, imported_tracks, imported_playlists, total_size_bytes, status, expires_at, created_at FROM import_sessions WHERE session_id = ?",
    )
    .bind(session_id.to_string())
    .fetch_all(pool)
    .await?;
    Ok(rows.first().map(row_to_import_session))
}

pub async fn update_import_session_progress(
    pool: &SqlitePool,
    session_id: &Uuid,
    imported_tracks: u32,
    size_bytes: u64,
) -> Result<(), DbError> {
    sqlx::query(
        "UPDATE import_sessions SET imported_tracks = ?, total_size_bytes = ? WHERE session_id = ?",
    )
    .bind(imported_tracks)
    .bind(size_bytes as i64)
    .bind(session_id.to_string())
    .execute(pool)
    .await?;
    Ok(())
}

pub async fn close_import_session(pool: &SqlitePool, session_id: &Uuid) -> Result<(), DbError> {
    sqlx::query("UPDATE import_sessions SET status = 'committed', status_text = 'committed' WHERE session_id = ?")
        .bind(session_id.to_string())
        .execute(pool)
        .await?;
    Ok(())
}

pub async fn set_import_session_status(
    pool: &SqlitePool,
    session_id: &Uuid,
    status: &michi_core::ImportState,
    error_message: Option<&str>,
) -> Result<(), DbError> {
    sqlx::query(
        "UPDATE import_sessions
         SET status = ?, status_text = ?, error_message = ?
         WHERE session_id = ? AND status NOT IN ('committed', 'completed', 'rolled_back', 'expired')",
    )
    .bind(status.as_str())
    .bind(status.as_str())
    .bind(error_message)
    .bind(session_id.to_string())
    .execute(pool)
    .await?;
    Ok(())
}

pub async fn get_import_session_full(
    pool: &SqlitePool,
    session_id: &Uuid,
) -> Result<Option<michi_core::ImportSessionDb>, DbError> {
    let rows = sqlx::query(
        "SELECT session_id, device_id, total_tracks, total_playlists, imported_tracks, imported_playlists, total_size_bytes, status, status_text, error_message, expires_at, created_at FROM import_sessions WHERE session_id = ?",
    )
    .bind(session_id.to_string())
    .fetch_all(pool)
    .await?;
    Ok(rows.first().map(row_to_import_session_full))
}

pub async fn list_expired_import_sessions(
    pool: &SqlitePool,
    cutoff: &str,
) -> Result<Vec<Uuid>, DbError> {
    // LC-DEF-03 / TC03: Never expire sessions actively committing or with active/pending/reconciliation journal entries.
    let rows = sqlx::query(
        "SELECT s.session_id
         FROM import_sessions s
         WHERE s.expires_at < ?
           AND s.status NOT IN ('committing', 'committed', 'completed', 'rolled_back', 'expired')
           AND NOT EXISTS (
               SELECT 1 FROM import_file_journal j
               WHERE j.session_id = s.session_id
                 AND j.phase IN ('INTENT_RESERVED', 'TEMP_SYNCED', 'PUBLISH_INTENT', 'FILE_VISIBLE', 'INDEX_PENDING', 'RECONCILIATION_REQUIRED')
           )",
    )
    .bind(cutoff)
    .fetch_all(pool)
    .await?;
    Ok(rows
        .iter()
        .map(|r| Uuid::parse_str(r.get::<&str, _>("session_id")).unwrap_or(Uuid::nil()))
        .collect())
}

pub async fn expire_import_session(pool: &SqlitePool, session_id: &Uuid) -> Result<bool, DbError> {
    let res = sqlx::query(
        "UPDATE import_sessions
         SET status = 'expired', status_text = 'expired'
         WHERE session_id = ?
           AND status NOT IN ('committing', 'committed', 'completed', 'rolled_back', 'expired')
           AND NOT EXISTS (
               SELECT 1 FROM import_file_journal j
               WHERE j.session_id = import_sessions.session_id
                 AND j.phase IN ('INTENT_RESERVED', 'TEMP_SYNCED', 'PUBLISH_INTENT', 'FILE_VISIBLE', 'INDEX_PENDING', 'RECONCILIATION_REQUIRED')
           )",
    )
    .bind(session_id.to_string())
    .execute(pool)
    .await?;
    Ok(res.rows_affected() > 0)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ImportCommitClaim {
    Claimed,
    AlreadyCommitting,
    AlreadyCommitted,
    Closed(String),
    NotFound,
}

/// LC-DEF-03 / TC03: Atomically claims an import session for commit via BEGIN IMMEDIATE CAS.
/// Prevents double concurrent commits and commit-vs-rollback/expiry races.
pub async fn try_claim_import_session_for_commit(
    pool: &SqlitePool,
    session_id: &Uuid,
) -> Result<ImportCommitClaim, DbError> {
    let mut tx = pool.begin_with("BEGIN IMMEDIATE").await?;
    let status: Option<String> =
        sqlx::query_scalar("SELECT status FROM import_sessions WHERE session_id = ?")
            .bind(session_id.to_string())
            .fetch_optional(&mut *tx)
            .await?;
    let Some(st) = status else {
        tx.rollback().await?;
        return Ok(ImportCommitClaim::NotFound);
    };
    let outcome = match st.as_str() {
        "committed" | "completed" => ImportCommitClaim::AlreadyCommitted,
        "committing" => ImportCommitClaim::AlreadyCommitting,
        "rolled_back" | "expired" | "failed" => ImportCommitClaim::Closed(st),
        _ => {
            sqlx::query(
                "UPDATE import_sessions
                 SET status = 'committing', status_text = 'committing', error_message = NULL
                 WHERE session_id = ?",
            )
            .bind(session_id.to_string())
            .execute(&mut *tx)
            .await?;
            ImportCommitClaim::Claimed
        }
    };
    tx.commit().await?;
    Ok(outcome)
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct ImportFileJournalRow {
    pub id: i64,
    pub session_id: String,
    pub op_id: String,
    pub filename: String,
    pub staged_rel_path: String,
    pub dest_path: String,
    pub content_sha256: String,
    pub byte_len: i64,
    pub phase: String,
    pub owned_device_inode: Option<String>,
    pub reused_foreign: bool,
    pub indexed_track_id: Option<String>,
    pub error_code: Option<String>,
    pub created_at: String,
    pub updated_at: String,
}

fn row_to_import_file_journal(row: &sqlx::sqlite::SqliteRow) -> ImportFileJournalRow {
    ImportFileJournalRow {
        id: row.get("id"),
        session_id: row.get("session_id"),
        op_id: row.get("op_id"),
        filename: row.get("filename"),
        staged_rel_path: row.get("staged_rel_path"),
        dest_path: row.get("dest_path"),
        content_sha256: row.get("content_sha256"),
        byte_len: row.get("byte_len"),
        phase: row.get("phase"),
        owned_device_inode: row.get("owned_device_inode"),
        reused_foreign: row.get::<i64, _>("reused_foreign") != 0,
        indexed_track_id: row.get("indexed_track_id"),
        error_code: row.get("error_code"),
        created_at: row.get("created_at"),
        updated_at: row.get("updated_at"),
    }
}

#[allow(clippy::too_many_arguments)]
pub async fn upsert_import_file_journal_entry(
    pool: &SqlitePool,
    session_id: &Uuid,
    op_id: &str,
    filename: &str,
    staged_rel_path: &str,
    dest_path: &str,
    content_sha256: &str,
    byte_len: i64,
    phase: &str,
    owned_device_inode: Option<&str>,
    reused_foreign: bool,
    error_code: Option<&str>,
) -> Result<(), DbError> {
    let now = Utc::now().to_rfc3339();
    sqlx::query(
        "INSERT INTO import_file_journal (
            session_id, op_id, filename, staged_rel_path, dest_path,
            content_sha256, byte_len, phase, owned_device_inode, reused_foreign,
            error_code, created_at, updated_at
         ) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)
         ON CONFLICT(op_id) DO UPDATE SET
            phase = excluded.phase,
            owned_device_inode = COALESCE(excluded.owned_device_inode, import_file_journal.owned_device_inode),
            reused_foreign = excluded.reused_foreign,
            error_code = excluded.error_code,
            updated_at = excluded.updated_at",
    )
    .bind(session_id.to_string())
    .bind(op_id)
    .bind(filename)
    .bind(staged_rel_path)
    .bind(dest_path)
    .bind(content_sha256)
    .bind(byte_len)
    .bind(phase)
    .bind(owned_device_inode)
    .bind(if reused_foreign { 1i64 } else { 0i64 })
    .bind(error_code)
    .bind(&now)
    .bind(&now)
    .execute(pool)
    .await?;
    Ok(())
}

pub async fn update_import_file_journal_phase(
    pool: &SqlitePool,
    op_id: &str,
    phase: &str,
    owned_device_inode: Option<&str>,
    reused_foreign: Option<bool>,
    indexed_track_id: Option<&Uuid>,
    error_code: Option<&str>,
) -> Result<(), DbError> {
    let now = Utc::now().to_rfc3339();
    sqlx::query(
        "UPDATE import_file_journal
         SET phase = ?,
             owned_device_inode = COALESCE(?, owned_device_inode),
             reused_foreign = COALESCE(?, reused_foreign),
             indexed_track_id = COALESCE(?, indexed_track_id),
             error_code = ?,
             updated_at = ?
         WHERE op_id = ?",
    )
    .bind(phase)
    .bind(owned_device_inode)
    .bind(reused_foreign.map(|v| if v { 1i64 } else { 0i64 }))
    .bind(indexed_track_id.map(|id| id.to_string()))
    .bind(error_code)
    .bind(&now)
    .bind(op_id)
    .execute(pool)
    .await?;
    Ok(())
}

pub async fn get_import_file_journal_by_op(
    pool: &SqlitePool,
    op_id: &str,
) -> Result<Option<ImportFileJournalRow>, DbError> {
    let row = sqlx::query(
        "SELECT id, session_id, op_id, filename, staged_rel_path, dest_path, content_sha256,
                byte_len, phase, owned_device_inode, reused_foreign, indexed_track_id, error_code,
                created_at, updated_at
         FROM import_file_journal WHERE op_id = ?",
    )
    .bind(op_id)
    .fetch_optional(pool)
    .await?;
    Ok(row.as_ref().map(row_to_import_file_journal))
}

pub async fn list_import_file_journal_for_session(
    pool: &SqlitePool,
    session_id: &Uuid,
) -> Result<Vec<ImportFileJournalRow>, DbError> {
    let rows = sqlx::query(
        "SELECT id, session_id, op_id, filename, staged_rel_path, dest_path, content_sha256,
                byte_len, phase, owned_device_inode, reused_foreign, indexed_track_id, error_code,
                created_at, updated_at
         FROM import_file_journal WHERE session_id = ? ORDER BY id ASC",
    )
    .bind(session_id.to_string())
    .fetch_all(pool)
    .await?;
    Ok(rows.iter().map(row_to_import_file_journal).collect())
}

pub async fn list_incomplete_import_journal_sessions(
    pool: &SqlitePool,
) -> Result<Vec<Uuid>, DbError> {
    let rows: Vec<String> = sqlx::query_scalar(
        "SELECT DISTINCT session_id FROM (
             SELECT session_id FROM import_sessions WHERE status = 'committing'
             UNION
             SELECT session_id FROM import_file_journal
             WHERE phase IN ('INTENT_RESERVED', 'TEMP_SYNCED', 'PUBLISH_INTENT', 'FILE_VISIBLE', 'INDEX_PENDING')
         )",
    )
    .fetch_all(pool)
    .await?;
    Ok(rows
        .into_iter()
        .filter_map(|s| Uuid::parse_str(&s).ok())
        .collect())
}

/// LC-DEF-03 / TC03: Atomically upserts all scanned tracks for an import session (preserving
/// TC02 cross-root PK resolution), updates `import_file_journal` rows to `INDEXED`/`REUSED_EXISTING`
/// with the authoritative `indexed_track_id`, and transitions `import_sessions` to `committed`
/// inside a single `BEGIN IMMEDIATE` transaction.
pub async fn commit_import_session_tracks_atomic(
    pool: &SqlitePool,
    session_id: &Uuid,
    op_tracks: &[(String, bool, Track)],
) -> Result<Vec<(String, Uuid)>, DbError> {
    let mut tx = pool.begin_with("BEGIN IMMEDIATE").await?;
    let status: Option<String> =
        sqlx::query_scalar("SELECT status FROM import_sessions WHERE session_id = ?")
            .bind(session_id.to_string())
            .fetch_optional(&mut *tx)
            .await?;
    match status.as_deref() {
        Some("committing") => {}
        Some("committed" | "completed") => {
            tx.rollback().await?;
            return Err(DbError::InvalidData(
                "import session already committed".to_string(),
            ));
        }
        Some(other) => {
            tx.rollback().await?;
            return Err(DbError::InvalidData(format!(
                "import session in non-committing state: {other}"
            )));
        }
        None => {
            tx.rollback().await?;
            return Err(DbError::InvalidData("import session not found".to_string()));
        }
    }

    let now = Utc::now().to_rfc3339();
    let mut resolved = Vec::with_capacity(op_tracks.len());
    for (op_id, reused_foreign, track) in op_tracks {
        let resolved_id = upsert_track_tx_returning_id(&mut tx, track).await?;
        let final_phase = if *reused_foreign {
            "REUSED_EXISTING"
        } else {
            "INDEXED"
        };
        sqlx::query(
            "UPDATE import_file_journal
             SET phase = ?, indexed_track_id = ?, error_code = NULL, updated_at = ?
             WHERE op_id = ? AND session_id = ?",
        )
        .bind(final_phase)
        .bind(resolved_id.to_string())
        .bind(&now)
        .bind(op_id)
        .bind(session_id.to_string())
        .execute(&mut *tx)
        .await?;
        resolved.push((op_id.clone(), resolved_id));
    }

    sqlx::query(
        "UPDATE import_sessions
         SET status = 'committed', status_text = 'committed', error_message = NULL
         WHERE session_id = ?",
    )
    .bind(session_id.to_string())
    .execute(&mut *tx)
    .await?;

    tx.commit().await?;
    Ok(resolved)
}

// --- Receiver functions ---

pub async fn upsert_receiver(
    pool: &SqlitePool,
    receiver: &michi_core::ReceiverDb,
) -> Result<(), DbError> {
    let now = Utc::now().to_rfc3339();
    sqlx::query(
        "INSERT INTO receivers (id, name, device_type, host, port, capabilities, online, last_seen, created_at) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?) ON CONFLICT(id) DO UPDATE SET name = excluded.name, host = excluded.host, port = excluded.port, capabilities = excluded.capabilities, online = excluded.online, last_seen = excluded.last_seen",
    )
    .bind(receiver.id.to_string())
    .bind(&receiver.name)
    .bind(&receiver.device_type)
    .bind(&receiver.host)
    .bind(receiver.port.map(|p| p as i64))
    .bind(&receiver.capabilities_json)
    .bind(receiver.online as i64)
    .bind(&now)
    .bind(&now)
    .execute(pool)
    .await?;
    let _ = record_change(pool, "receiver", &receiver.id.to_string(), "upsert", None).await;
    Ok(())
}

pub async fn list_receivers(pool: &SqlitePool) -> Result<Vec<michi_core::ReceiverDb>, DbError> {
    let rows = sqlx::query(
        "SELECT id, name, device_type, host, port, capabilities, online, last_seen, created_at FROM receivers ORDER BY name ASC",
    )
    .fetch_all(pool)
    .await?;
    Ok(rows.iter().map(row_to_receiver).collect())
}

pub async fn get_receiver(
    pool: &SqlitePool,
    id: &Uuid,
) -> Result<Option<michi_core::ReceiverDb>, DbError> {
    let rows = sqlx::query(
        "SELECT id, name, device_type, host, port, capabilities, online, last_seen, created_at FROM receivers WHERE id = ?",
    )
    .bind(id.to_string())
    .fetch_all(pool)
    .await?;
    Ok(rows.first().map(row_to_receiver))
}

// --- Playback Session functions ---

pub async fn create_playback_session(
    pool: &SqlitePool,
    session: &michi_core::PlaybackSessionDb,
) -> Result<(), DbError> {
    let now = Utc::now().to_rfc3339();
    sqlx::query(
        "INSERT INTO playback_sessions (id, device_id, queue_id, queue_state, current_index, current_track_id, position_ms, playing, repeat_mode, shuffle, volume, source, resume_policy, restored, created_at, updated_at) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
    )
    .bind(session.id.to_string())
    .bind(session.device_id.to_string())
    .bind(session.queue_id.map(|u| u.to_string()))
    .bind(&session.queue_state_json)
    .bind(session.current_index)
    .bind(session.current_track_id.map(|u| u.to_string()))
    .bind(session.position_ms as i64)
    .bind(session.playing as i64)
    .bind(&session.repeat_mode)
    .bind(session.shuffle as i64)
    .bind(session.volume)
    .bind(&session.source)
    .bind(&session.resume_policy)
    .bind(session.restored as i64)
    .bind(&now)
    .bind(&now)
    .execute(pool)
    .await?;
    let _ = record_change(pool, "session", &session.id.to_string(), "create", None).await;
    Ok(())
}

pub async fn update_playback_session(
    pool: &SqlitePool,
    session: &michi_core::PlaybackSessionDb,
) -> Result<(), DbError> {
    let now = Utc::now().to_rfc3339();
    let res = sqlx::query(
        "UPDATE playback_sessions SET queue_id = ?, queue_state = ?, current_index = ?, current_track_id = ?, position_ms = ?, playing = ?, repeat_mode = ?, shuffle = ?, volume = ?, source = ?, resume_policy = ?, restored = ?, updated_at = ? WHERE id = ?",
    )
    .bind(session.queue_id.map(|u| u.to_string()))
    .bind(&session.queue_state_json)
    .bind(session.current_index)
    .bind(session.current_track_id.map(|u| u.to_string()))
    .bind(session.position_ms as i64)
    .bind(session.playing as i64)
    .bind(&session.repeat_mode)
    .bind(session.shuffle as i64)
    .bind(session.volume)
    .bind(&session.source)
    .bind(&session.resume_policy)
    .bind(session.restored as i64)
    .bind(&now)
    .bind(session.id.to_string())
    .execute(pool)
    .await?;
    if res.rows_affected() > 0 {
        let _ = record_change(pool, "session", &session.id.to_string(), "update", None).await;
    }
    Ok(())
}

pub async fn get_playback_session(
    pool: &SqlitePool,
    id: &Uuid,
) -> Result<Option<michi_core::PlaybackSessionDb>, DbError> {
    let rows = sqlx::query(
        "SELECT id, device_id, queue_id, queue_state, current_index, current_track_id, position_ms, playing, repeat_mode, shuffle, volume, source, resume_policy, restored, created_at, updated_at FROM playback_sessions WHERE id = ?",
    )
    .bind(id.to_string())
    .fetch_all(pool)
    .await?;
    Ok(rows.first().map(row_to_playback_session))
}

pub async fn get_latest_playback_session(
    pool: &SqlitePool,
) -> Result<Option<michi_core::PlaybackSessionDb>, DbError> {
    let rows = sqlx::query(
        "SELECT id, device_id, queue_id, queue_state, current_index, current_track_id, position_ms, playing, repeat_mode, shuffle, volume, source, resume_policy, restored, created_at, updated_at FROM playback_sessions ORDER BY updated_at DESC LIMIT 1",
    )
    .fetch_all(pool)
    .await?;
    Ok(rows.first().map(row_to_playback_session))
}

pub async fn get_or_create_latest_playback_session(
    pool: &SqlitePool,
) -> Result<michi_core::PlaybackSessionDb, DbError> {
    if let Some(sess) = get_latest_playback_session(pool).await? {
        return Ok(sess);
    }

    let default_sess = michi_core::PlaybackSessionDb {
        id: Uuid::new_v4(),
        device_id: Uuid::new_v4(),
        queue_id: None,
        queue_state_json: "{}".into(),
        current_index: 0,
        current_track_id: None,
        position_ms: 0,
        playing: false,
        repeat_mode: "off".into(),
        shuffle: false,
        volume: 0.8,
        source: "local".into(),
        resume_policy: "keep_position".into(),
        restored: false,
    };

    create_playback_session(pool, &default_sess).await?;
    Ok(default_sess)
}

pub async fn get_queue_items(
    pool: &SqlitePool,
    queue_id: &Uuid,
) -> Result<Vec<(Uuid, i64)>, DbError> {
    let rows = sqlx::query(
        "SELECT track_id, position FROM queue_items WHERE queue_id = ? ORDER BY position ASC",
    )
    .bind(queue_id.to_string())
    .fetch_all(pool)
    .await?;
    Ok(rows
        .iter()
        .map(|r| {
            let tid = Uuid::parse_str(r.get::<&str, _>("track_id")).unwrap_or(Uuid::nil());
            let pos: i64 = r.get("position");
            (tid, pos)
        })
        .collect())
}

pub async fn save_queue_state(
    pool: &SqlitePool,
    name: &str,
    track_ids: &[Uuid],
    current_index: i32,
    position_ms: u64,
) -> Result<Uuid, DbError> {
    let queue_id = Uuid::new_v4();
    let now = Utc::now().to_rfc3339();

    sqlx::query("INSERT INTO queues (id, name, created_at, updated_at) VALUES (?, ?, ?, ?)")
        .bind(queue_id.to_string())
        .bind(name)
        .bind(&now)
        .bind(&now)
        .execute(pool)
        .await?;

    for (i, tid) in track_ids.iter().enumerate() {
        let item_id = Uuid::new_v4();
        let _ = sqlx::query(
            "INSERT INTO queue_items (id, queue_id, track_id, position, added_at) VALUES (?, ?, ?, ?, ?)",
        ).bind(item_id.to_string()).bind(queue_id.to_string())
         .bind(tid.to_string()).bind(i as i64).bind(&now)
         .execute(pool).await;
    }

    let session_id = Uuid::new_v4();
    let queue_json = serde_json::to_string(track_ids).unwrap_or_default();
    sqlx::query(
        "INSERT INTO playback_sessions (id, device_id, queue_id, queue_state, current_index, current_track_id, position_ms, playing, repeat_mode, shuffle, volume, source, resume_policy, restored, created_at, updated_at) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
    )
    .bind(session_id.to_string())
    .bind(Uuid::nil().to_string())
    .bind(queue_id.to_string())
    .bind(&queue_json)
    .bind(current_index)
    .bind(track_ids.first().map(|u| u.to_string()))
    .bind(position_ms as i64)
    .bind(0i64)
    .bind("none")
    .bind(0i64)
    .bind(0.8f64)
    .bind("cross-device")
    .bind("manual")
    .bind(0i64)
    .bind(&now)
    .bind(&now)
    .execute(pool).await?;

    Ok(session_id)
}

fn row_to_link_device(row: &sqlx::sqlite::SqliteRow) -> michi_core::LinkDevice {
    michi_core::LinkDevice {
        device_id: Uuid::parse_str(row.get::<&str, _>("device_id")).unwrap_or(Uuid::nil()),
        alias: row.get("alias"),
        device_type: row.get("device_type"),
        device_model: row.get("device_model"),
        token_hash: row.get("token_hash"),
        permissions_json: row.get("permissions"),
        created_at: row
            .get::<&str, _>("created_at")
            .parse()
            .unwrap_or_else(|_| Utc::now()),
        last_seen: row.get("last_seen"),
        revoked: row.get::<i64, _>("revoked") != 0,
    }
}

fn row_to_pairing_session(row: &sqlx::sqlite::SqliteRow) -> michi_core::PairingSessionDb {
    michi_core::PairingSessionDb {
        pairing_id: Uuid::parse_str(row.get::<&str, _>("pairing_id")).unwrap_or(Uuid::nil()),
        code: row.get("code"),
        device_name: row.get("device_name"),
        device_type: row.get("device_type"),
        expires_at: row.get("expires_at"),
        confirmed: row.get::<i64, _>("confirmed") != 0,
    }
}

fn row_to_import_session(row: &sqlx::sqlite::SqliteRow) -> michi_core::ImportSessionDb {
    michi_core::ImportSessionDb {
        session_id: Uuid::parse_str(row.get::<&str, _>("session_id")).unwrap_or(Uuid::nil()),
        device_id: Uuid::parse_str(row.get::<&str, _>("device_id")).unwrap_or(Uuid::nil()),
        total_tracks: row.get::<i64, _>("total_tracks") as u32,
        total_playlists: row.get::<i64, _>("total_playlists") as u32,
        imported_tracks: row.get::<i64, _>("imported_tracks") as u32,
        imported_playlists: row.get::<i64, _>("imported_playlists") as u32,
        total_size_bytes: row.get::<i64, _>("total_size_bytes") as u64,
        status: row.get("status"),
        expires_at: row.get("expires_at"),
        created_at: row.get("created_at"),
    }
}

fn row_to_receiver(row: &sqlx::sqlite::SqliteRow) -> michi_core::ReceiverDb {
    michi_core::ReceiverDb {
        id: Uuid::parse_str(row.get::<&str, _>("id")).unwrap_or(Uuid::nil()),
        name: row.get("name"),
        device_type: row.get("device_type"),
        host: row.get("host"),
        port: row.get::<Option<i64>, _>("port").map(|v| v as u16),
        capabilities_json: row.get("capabilities"),
        online: row.get::<i64, _>("online") != 0,
        last_seen: row.get("last_seen"),
    }
}

fn row_to_playback_session(row: &sqlx::sqlite::SqliteRow) -> michi_core::PlaybackSessionDb {
    michi_core::PlaybackSessionDb {
        id: Uuid::parse_str(row.get::<&str, _>("id")).unwrap_or(Uuid::nil()),
        device_id: Uuid::parse_str(row.get::<&str, _>("device_id")).unwrap_or(Uuid::nil()),
        queue_id: row
            .get::<Option<&str>, _>("queue_id")
            .and_then(|s| Uuid::parse_str(s).ok()),
        queue_state_json: row.get("queue_state"),
        current_index: row.get::<i64, _>("current_index") as i32,
        current_track_id: row
            .get::<Option<&str>, _>("current_track_id")
            .and_then(|s| Uuid::parse_str(s).ok()),
        position_ms: row.get::<i64, _>("position_ms") as u64,
        playing: row.get::<i64, _>("playing") != 0,
        repeat_mode: row.get("repeat_mode"),
        shuffle: row.get::<i64, _>("shuffle") != 0,
        volume: row.get::<f64, _>("volume"),
        source: row.get("source"),
        resume_policy: row.get("resume_policy"),
        restored: row.get::<i64, _>("restored") != 0,
    }
}

fn row_to_import_session_full(row: &sqlx::sqlite::SqliteRow) -> michi_core::ImportSessionDb {
    michi_core::ImportSessionDb {
        session_id: Uuid::parse_str(row.get::<&str, _>("session_id")).unwrap_or(Uuid::nil()),
        device_id: Uuid::parse_str(row.get::<&str, _>("device_id")).unwrap_or(Uuid::nil()),
        total_tracks: row.get::<i64, _>("total_tracks") as u32,
        total_playlists: row.get::<i64, _>("total_playlists") as u32,
        imported_tracks: row.get::<i64, _>("imported_tracks") as u32,
        imported_playlists: row.get::<i64, _>("imported_playlists") as u32,
        total_size_bytes: row.get::<i64, _>("total_size_bytes") as u64,
        status: row.get::<&str, _>("status").to_string(),
        expires_at: row.get("expires_at"),
        created_at: row.get("created_at"),
    }
}

fn row_to_track(row: &sqlx::sqlite::SqliteRow) -> Track {
    let id_str: &str = row.get("id");
    let format_str: &str = row.get("format");
    let artwork_id_str: Option<&str> = row.get("artwork_id");
    let created_str: &str = row.get("created_at");
    let updated_str: &str = row.get("updated_at");

    Track {
        id: Uuid::parse_str(id_str).unwrap_or_else(|_| Uuid::nil()),
        title: row.get("title"),
        artist: row.get("artist"),
        album: row.get("album"),
        album_artist: row.get("album_artist"),
        duration_ms: row.get::<Option<i64>, _>("duration_ms").map(|v| v as u64),
        file_path: row.get("file_path"),
        format: parse_format(format_str),
        sample_rate: row.get::<Option<i64>, _>("sample_rate").map(|v| v as u32),
        bit_depth: row.get::<Option<i64>, _>("bit_depth").map(|v| v as u8),
        channels: row.get::<Option<i64>, _>("channels").map(|v| v as u8),
        artwork_id: artwork_id_str.and_then(|s| Uuid::parse_str(s).ok()),
        genre: row.get("genre"),
        year: row.get::<Option<i64>, _>("year").map(|v| v as i32),
        track_number: row.get::<Option<i64>, _>("track_number").map(|v| v as u32),
        disc_number: row.get::<Option<i64>, _>("disc_number").map(|v| v as u32),
        created_at: DateTime::parse_from_rfc3339(created_str)
            .map(|d| d.with_timezone(&Utc))
            .unwrap_or_else(|_| Utc::now()),
        updated_at: DateTime::parse_from_rfc3339(updated_str)
            .map(|d| d.with_timezone(&Utc))
            .unwrap_or_else(|_| Utc::now()),
        content_hash: row.get("content_hash"),
        file_size: row
            .try_get::<Option<i64>, _>("file_size")
            .ok()
            .flatten()
            .map(|v| v as u64),
        file_mtime_ns: row
            .try_get::<Option<i64>, _>("file_mtime_ns")
            .ok()
            .flatten(),
        starred: row.get::<i64, _>("starred") != 0,
        rating: row.get::<i64, _>("rating") as u8,
        starred_at: row.get("starred_at"),
        replaygain_track_gain: row.get("replaygain_track_gain"),
        replaygain_track_peak: row.get("replaygain_track_peak"),
    }
}

fn row_to_playlist(row: &sqlx::sqlite::SqliteRow) -> Playlist {
    Playlist {
        id: Uuid::parse_str(row.get::<&str, _>("id")).unwrap_or(Uuid::nil()),
        name: row.get("name"),
        description: row.get("description"),
        track_count: row.get("track_count"),
        share_code: row
            .get::<Option<&str>, _>("share_code")
            .map(|s| s.to_string()),
        is_public: row.get::<i64, _>("is_public") != 0,
        created_at: row
            .get::<&str, _>("created_at")
            .parse()
            .unwrap_or_else(|_| Utc::now()),
        updated_at: row
            .get::<&str, _>("updated_at")
            .parse()
            .unwrap_or_else(|_| Utc::now()),
    }
}

fn row_to_play_history_with_track(row: &sqlx::sqlite::SqliteRow) -> (PlayHistory, Track) {
    let play_history = PlayHistory {
        id: Uuid::parse_str(row.get::<&str, _>("id")).unwrap_or(Uuid::nil()),
        track_id: Uuid::parse_str(row.get::<&str, _>("track_id")).unwrap_or(Uuid::nil()),
        played_at: row
            .get::<&str, _>("played_at")
            .parse()
            .unwrap_or_else(|_| Utc::now()),
        duration_ms: row.get::<Option<i64>, _>("duration_ms").map(|v| v as u64),
        scrobbled: row.get::<i64, _>("scrobbled") != 0,
    };
    let track = Track {
        id: play_history.track_id,
        title: row.get("title"),
        artist: row.get("artist"),
        album: row.get("album"),
        album_artist: row.get("album_artist"),
        duration_ms: row.get::<Option<i64>, _>("t_duration_ms").map(|v| v as u64),
        file_path: row.get("file_path"),
        format: parse_format(row.get::<&str, _>("format")),
        sample_rate: row.get::<Option<i64>, _>("sample_rate").map(|v| v as u32),
        bit_depth: row.get::<Option<i64>, _>("bit_depth").map(|v| v as u8),
        channels: row.get::<Option<i64>, _>("channels").map(|v| v as u8),
        artwork_id: row
            .get::<Option<&str>, _>("artwork_id")
            .and_then(|s| Uuid::parse_str(s).ok()),
        genre: row.get("genre"),
        year: row.get::<Option<i64>, _>("year").map(|v| v as i32),
        track_number: row.get::<Option<i64>, _>("track_number").map(|v| v as u32),
        disc_number: row.get::<Option<i64>, _>("disc_number").map(|v| v as u32),
        content_hash: row.get("content_hash"),
        file_size: row
            .try_get::<Option<i64>, _>("file_size")
            .ok()
            .flatten()
            .map(|v| v as u64),
        file_mtime_ns: row
            .try_get::<Option<i64>, _>("file_mtime_ns")
            .ok()
            .flatten(),
        starred: false,
        rating: 0,
        starred_at: None,
        replaygain_track_gain: None,
        replaygain_track_peak: None,
        created_at: row
            .get::<&str, _>("created_at")
            .parse()
            .unwrap_or_else(|_| Utc::now()),
        updated_at: row
            .get::<&str, _>("updated_at")
            .parse()
            .unwrap_or_else(|_| Utc::now()),
    };
    (play_history, track)
}

fn parse_format(s: &str) -> AudioFormat {
    match s.to_lowercase().as_str() {
        "mp3" => AudioFormat::Mp3,
        "flac" => AudioFormat::Flac,
        "ogg" => AudioFormat::Ogg,
        "opus" => AudioFormat::Opus,
        "aac" => AudioFormat::Aac,
        "m4a" => AudioFormat::M4a,
        "wav" => AudioFormat::Wav,
        _ => AudioFormat::Unknown,
    }
}

// ── Migration 056: MSH Hub Device Access Grants, Requests & Audit ────────────

async fn migration_056(tx: &mut sqlx::Transaction<'_, sqlx::Sqlite>) -> Result<(), DbError> {
    sqlx::query(
        "CREATE TABLE IF NOT EXISTS device_access_grants (
            principal_id TEXT PRIMARY KEY,
            server_identity TEXT NOT NULL,
            auth_kind TEXT NOT NULL,
            grant_revision INTEGER NOT NULL DEFAULT 1,
            scopes_json TEXT NOT NULL,
            resources_json TEXT NOT NULL DEFAULT '{}',
            preset_profile TEXT,
            issued_by TEXT NOT NULL,
            created_at TEXT NOT NULL,
            updated_at TEXT NOT NULL,
            expires_at TEXT,
            revoked_at TEXT,
            revocation_reason TEXT
        )",
    )
    .execute(&mut **tx)
    .await?;

    sqlx::query(
        "CREATE INDEX IF NOT EXISTS idx_device_access_grants_auth_kind
         ON device_access_grants(auth_kind, revoked_at)",
    )
    .execute(&mut **tx)
    .await?;

    sqlx::query(
        "CREATE TABLE IF NOT EXISTS device_access_requests (
            request_id TEXT PRIMARY KEY,
            principal_id TEXT NOT NULL,
            auth_kind TEXT NOT NULL,
            requested_scopes_json TEXT NOT NULL,
            requested_profile TEXT,
            reason TEXT,
            status TEXT NOT NULL DEFAULT 'pending',
            created_at TEXT NOT NULL,
            resolved_at TEXT,
            resolved_by TEXT,
            resolution_note TEXT
        )",
    )
    .execute(&mut **tx)
    .await?;

    sqlx::query(
        "CREATE INDEX IF NOT EXISTS idx_device_access_requests_status
         ON device_access_requests(status, created_at)",
    )
    .execute(&mut **tx)
    .await?;

    sqlx::query(
        "CREATE INDEX IF NOT EXISTS idx_device_access_requests_principal
         ON device_access_requests(principal_id, status)",
    )
    .execute(&mut **tx)
    .await?;

    sqlx::query(
        "CREATE TABLE IF NOT EXISTS device_access_audit (
            id TEXT PRIMARY KEY,
            principal_id TEXT NOT NULL,
            actor_id TEXT NOT NULL,
            action TEXT NOT NULL,
            grant_revision INTEGER NOT NULL,
            scopes_json TEXT NOT NULL,
            details_json TEXT NOT NULL DEFAULT '{}',
            created_at TEXT NOT NULL
        )",
    )
    .execute(&mut **tx)
    .await?;

    sqlx::query(
        "CREATE INDEX IF NOT EXISTS idx_device_access_audit_principal
         ON device_access_audit(principal_id, created_at)",
    )
    .execute(&mut **tx)
    .await?;

    Ok(())
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct DeviceAccessGrantRecord {
    pub principal_id: String,
    pub server_identity: String,
    pub auth_kind: String,
    pub grant_revision: i64,
    pub scopes_json: String,
    pub resources_json: String,
    pub preset_profile: Option<String>,
    pub issued_by: String,
    pub created_at: String,
    pub updated_at: String,
    pub expires_at: Option<String>,
    pub revoked_at: Option<String>,
    pub revocation_reason: Option<String>,
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct DeviceAccessRequestRecord {
    pub request_id: String,
    pub principal_id: String,
    pub auth_kind: String,
    pub requested_scopes_json: String,
    pub requested_profile: Option<String>,
    pub reason: Option<String>,
    pub status: String,
    pub created_at: String,
    pub resolved_at: Option<String>,
    pub resolved_by: Option<String>,
    pub resolution_note: Option<String>,
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct DeviceAccessAuditRecord {
    pub id: String,
    pub principal_id: String,
    pub actor_id: String,
    pub action: String,
    pub grant_revision: i64,
    pub scopes_json: String,
    pub details_json: String,
    pub created_at: String,
}

#[derive(Debug, Clone)]
pub struct UpsertDeviceAccessGrantInput {
    pub principal_id: String,
    pub server_identity: String,
    pub auth_kind: String,
    pub scopes_json: String,
    pub resources_json: String,
    pub preset_profile: Option<String>,
    pub issued_by: String,
    pub expires_at: Option<String>,
    pub audit_details_json: String,
}

fn row_to_device_access_grant(row: &sqlx::sqlite::SqliteRow) -> DeviceAccessGrantRecord {
    DeviceAccessGrantRecord {
        principal_id: row.get("principal_id"),
        server_identity: row.get("server_identity"),
        auth_kind: row.get("auth_kind"),
        grant_revision: row.get("grant_revision"),
        scopes_json: row.get("scopes_json"),
        resources_json: row.get("resources_json"),
        preset_profile: row.get("preset_profile"),
        issued_by: row.get("issued_by"),
        created_at: row.get("created_at"),
        updated_at: row.get("updated_at"),
        expires_at: row.get("expires_at"),
        revoked_at: row.get("revoked_at"),
        revocation_reason: row.get("revocation_reason"),
    }
}

fn row_to_device_access_request(row: &sqlx::sqlite::SqliteRow) -> DeviceAccessRequestRecord {
    DeviceAccessRequestRecord {
        request_id: row.get("request_id"),
        principal_id: row.get("principal_id"),
        auth_kind: row.get("auth_kind"),
        requested_scopes_json: row.get("requested_scopes_json"),
        requested_profile: row.get("requested_profile"),
        reason: row.get("reason"),
        status: row.get("status"),
        created_at: row.get("created_at"),
        resolved_at: row.get("resolved_at"),
        resolved_by: row.get("resolved_by"),
        resolution_note: row.get("resolution_note"),
    }
}

fn row_to_device_access_audit(row: &sqlx::sqlite::SqliteRow) -> DeviceAccessAuditRecord {
    DeviceAccessAuditRecord {
        id: row.get("id"),
        principal_id: row.get("principal_id"),
        actor_id: row.get("actor_id"),
        action: row.get("action"),
        grant_revision: row.get("grant_revision"),
        scopes_json: row.get("scopes_json"),
        details_json: row.get("details_json"),
        created_at: row.get("created_at"),
    }
}

pub async fn get_device_access_grant(
    pool: &SqlitePool,
    principal_id: &str,
) -> Result<Option<DeviceAccessGrantRecord>, DbError> {
    let row = sqlx::query(
        "SELECT principal_id, server_identity, auth_kind, grant_revision, scopes_json,
                resources_json, preset_profile, issued_by, created_at, updated_at,
                expires_at, revoked_at, revocation_reason
         FROM device_access_grants
         WHERE principal_id = ?",
    )
    .bind(principal_id)
    .fetch_optional(pool)
    .await?;
    Ok(row.as_ref().map(row_to_device_access_grant))
}

pub async fn list_device_access_grants(
    pool: &SqlitePool,
) -> Result<Vec<DeviceAccessGrantRecord>, DbError> {
    let rows = sqlx::query(
        "SELECT principal_id, server_identity, auth_kind, grant_revision, scopes_json,
                resources_json, preset_profile, issued_by, created_at, updated_at,
                expires_at, revoked_at, revocation_reason
         FROM device_access_grants
         ORDER BY updated_at DESC, principal_id ASC",
    )
    .fetch_all(pool)
    .await?;
    Ok(rows.iter().map(row_to_device_access_grant).collect())
}

pub async fn upsert_device_access_grant(
    pool: &SqlitePool,
    input: &UpsertDeviceAccessGrantInput,
) -> Result<DeviceAccessGrantRecord, DbError> {
    let now = Utc::now().to_rfc3339();
    let mut tx = pool.begin_with("BEGIN IMMEDIATE").await?;

    let existing_rev: Option<i64> = sqlx::query_scalar(
        "SELECT grant_revision FROM device_access_grants WHERE principal_id = ?",
    )
    .bind(&input.principal_id)
    .fetch_optional(&mut *tx)
    .await?;

    let new_rev = existing_rev.map(|r| r + 1).unwrap_or(1);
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
             WHERE principal_id = ?",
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

pub async fn revoke_device_access_grant(
    pool: &SqlitePool,
    principal_id: &str,
    server_identity: &str,
    auth_kind: &str,
    actor_id: &str,
    reason: Option<&str>,
) -> Result<DeviceAccessGrantRecord, DbError> {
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

    let new_rev = existing_rev.map(|r| r + 1).unwrap_or(1);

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

    let details_json = serde_json::json!({
        "reason": reason_clean,
    })
    .to_string();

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

pub async fn create_device_access_request(
    pool: &SqlitePool,
    principal_id: &str,
    auth_kind: &str,
    requested_scopes_json: &str,
    requested_profile: Option<&str>,
    reason: Option<&str>,
) -> Result<DeviceAccessRequestRecord, DbError> {
    let request_id = Uuid::new_v4().to_string();
    let now = Utc::now().to_rfc3339();
    let reason_clean = reason
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|s| s.chars().take(240).collect::<String>());

    let mut tx = pool.begin().await?;
    // Supersede any existing pending request from the same principal to prevent unbounded queue flooding.
    sqlx::query(
        "UPDATE device_access_requests
         SET status = 'superseded', resolved_at = ?
         WHERE principal_id = ? AND status = 'pending'",
    )
    .bind(&now)
    .bind(principal_id)
    .execute(&mut *tx)
    .await?;

    sqlx::query(
        "INSERT INTO device_access_requests (
            request_id, principal_id, auth_kind, requested_scopes_json, requested_profile,
            reason, status, created_at
         ) VALUES (?, ?, ?, ?, ?, ?, 'pending', ?)",
    )
    .bind(&request_id)
    .bind(principal_id)
    .bind(auth_kind)
    .bind(requested_scopes_json)
    .bind(requested_profile)
    .bind(&reason_clean)
    .bind(&now)
    .execute(&mut *tx)
    .await?;

    let row = sqlx::query(
        "SELECT request_id, principal_id, auth_kind, requested_scopes_json, requested_profile,
                reason, status, created_at, resolved_at, resolved_by, resolution_note
         FROM device_access_requests
         WHERE request_id = ?",
    )
    .bind(&request_id)
    .fetch_one(&mut *tx)
    .await?;

    tx.commit().await?;
    Ok(row_to_device_access_request(&row))
}

pub async fn list_device_access_requests(
    pool: &SqlitePool,
    status_filter: Option<&str>,
) -> Result<Vec<DeviceAccessRequestRecord>, DbError> {
    let rows = if let Some(status) = status_filter {
        sqlx::query(
            "SELECT request_id, principal_id, auth_kind, requested_scopes_json, requested_profile,
                    reason, status, created_at, resolved_at, resolved_by, resolution_note
             FROM device_access_requests
             WHERE status = ?
             ORDER BY created_at DESC LIMIT 200",
        )
        .bind(status)
        .fetch_all(pool)
        .await?
    } else {
        sqlx::query(
            "SELECT request_id, principal_id, auth_kind, requested_scopes_json, requested_profile,
                    reason, status, created_at, resolved_at, resolved_by, resolution_note
             FROM device_access_requests
             ORDER BY created_at DESC LIMIT 200",
        )
        .fetch_all(pool)
        .await?
    };
    Ok(rows.iter().map(row_to_device_access_request).collect())
}

pub async fn get_device_access_request(
    pool: &SqlitePool,
    request_id: &str,
) -> Result<Option<DeviceAccessRequestRecord>, DbError> {
    let row = sqlx::query(
        "SELECT request_id, principal_id, auth_kind, requested_scopes_json, requested_profile,
                reason, status, created_at, resolved_at, resolved_by, resolution_note
         FROM device_access_requests
         WHERE request_id = ?",
    )
    .bind(request_id)
    .fetch_optional(pool)
    .await?;
    Ok(row.as_ref().map(row_to_device_access_request))
}

pub async fn mark_device_access_request_resolved(
    pool: &SqlitePool,
    request_id: &str,
    status: &str,
    resolved_by: &str,
    resolution_note: Option<&str>,
) -> Result<Option<DeviceAccessRequestRecord>, DbError> {
    let now = Utc::now().to_rfc3339();
    let note_clean = resolution_note
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|s| s.chars().take(240).collect::<String>());
    let affected = sqlx::query(
        "UPDATE device_access_requests
         SET status = ?, resolved_at = ?, resolved_by = ?, resolution_note = ?
         WHERE request_id = ? AND status = 'pending'",
    )
    .bind(status)
    .bind(&now)
    .bind(resolved_by)
    .bind(&note_clean)
    .bind(request_id)
    .execute(pool)
    .await?
    .rows_affected();

    if affected == 0 {
        return Ok(None);
    }
    get_device_access_request(pool, request_id).await
}

pub async fn list_device_access_audit(
    pool: &SqlitePool,
    limit: i64,
) -> Result<Vec<DeviceAccessAuditRecord>, DbError> {
    let rows = sqlx::query(
        "SELECT id, principal_id, actor_id, action, grant_revision, scopes_json, details_json, created_at
         FROM device_access_audit
         ORDER BY created_at DESC LIMIT ?",
    )
    .bind(limit.clamp(1, 500))
    .fetch_all(pool)
    .await?;
    Ok(rows.iter().map(row_to_device_access_audit).collect())
}

// ── Migration 057: MSH03/MSH04 Catalog Pagination & Playlist Versioning ──────

async fn migration_057(tx: &mut sqlx::Transaction<'_, sqlx::Sqlite>) -> Result<(), DbError> {
    let has_version: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM pragma_table_info('playlists') WHERE name = 'version'",
    )
    .fetch_one(&mut **tx)
    .await?;

    if has_version == 0 {
        sqlx::query("ALTER TABLE playlists ADD COLUMN version INTEGER NOT NULL DEFAULT 1")
            .execute(&mut **tx)
            .await?;
    }

    sqlx::query(
        "CREATE INDEX IF NOT EXISTS idx_tracks_album_artist_title
         ON tracks(album, album_artist, artist, disc_number, track_number, title)",
    )
    .execute(&mut **tx)
    .await?;

    Ok(())
}

#[derive(Debug, Clone)]
pub struct CatalogAlbumSummary {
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

pub async fn count_tracks_and_revision(pool: &SqlitePool) -> Result<(i64, String), DbError> {
    let mut tx = pool.begin().await?;
    let total: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM tracks")
        .fetch_one(&mut *tx)
        .await?;
    let seq: i64 = sqlx::query_scalar("SELECT catalog_seq FROM catalog_meta WHERE id = 1")
        .fetch_optional(&mut *tx)
        .await?
        .unwrap_or(0);
    tx.commit().await?;
    let revision = format!("cat-seq-{seq}-n-{total}");
    Ok((total, revision))
}

pub async fn search_tracks_paged(
    pool: &SqlitePool,
    q: &str,
    limit: i64,
    offset: i64,
) -> Result<(Vec<Track>, i64), DbError> {
    let pattern = format!("%{}%", q.trim());
    let total: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM tracks
         WHERE title LIKE ?1 COLLATE NOCASE
            OR artist LIKE ?1 COLLATE NOCASE
            OR album LIKE ?1 COLLATE NOCASE
            OR album_artist LIKE ?1 COLLATE NOCASE",
    )
    .bind(&pattern)
    .fetch_one(pool)
    .await?;

    let rows = sqlx::query(
        "SELECT id, title, artist, album, album_artist, duration_ms, file_path, format,
                sample_rate, bit_depth, channels, artwork_id, genre, year, track_number,
                disc_number, content_hash, starred, rating, starred_at,
                replaygain_track_gain, replaygain_track_peak, created_at, updated_at
         FROM tracks
         WHERE title LIKE ?1 COLLATE NOCASE
            OR artist LIKE ?1 COLLATE NOCASE
            OR album LIKE ?1 COLLATE NOCASE
            OR album_artist LIKE ?1 COLLATE NOCASE
         ORDER BY artist ASC, album ASC, disc_number ASC, track_number ASC, title ASC
         LIMIT ?2 OFFSET ?3",
    )
    .bind(&pattern)
    .bind(limit.clamp(1, 500))
    .bind(offset.max(0))
    .fetch_all(pool)
    .await?;

    Ok((rows.iter().map(row_to_track).collect(), total))
}

pub async fn list_albums_grouped(
    pool: &SqlitePool,
    q: Option<&str>,
) -> Result<Vec<CatalogAlbumSummary>, DbError> {
    let rows = if let Some(filter) = q.map(str::trim).filter(|s| !s.is_empty()) {
        let pattern = format!("%{filter}%");
        sqlx::query(
            "SELECT
                COALESCE(NULLIF(TRIM(album), ''), 'Unknown Album') as album_title,
                COALESCE(NULLIF(TRIM(album_artist), ''), NULLIF(TRIM(artist), ''), 'Unknown Artist') as album_artist_eff,
                MAX(year) as year,
                MAX(genre) as genre,
                COUNT(*) as track_count,
                MIN(COALESCE(NULLIF(artwork_id, ''), id)) as cover_id,
                COALESCE(SUM(COALESCE(duration_ms, 0)), 0) as duration_ms,
                MAX(COALESCE(starred, 0)) as starred,
                MAX(COALESCE(rating, 0)) as rating
             FROM tracks
             WHERE album LIKE ?1 COLLATE NOCASE
                OR album_artist LIKE ?1 COLLATE NOCASE
                OR artist LIKE ?1 COLLATE NOCASE
             GROUP BY LOWER(COALESCE(NULLIF(TRIM(album), ''), 'Unknown Album')),
                      LOWER(COALESCE(NULLIF(TRIM(album_artist), ''), NULLIF(TRIM(artist), ''), 'Unknown Artist'))
             ORDER BY album_title COLLATE NOCASE ASC, album_artist_eff COLLATE NOCASE ASC",
        )
        .bind(&pattern)
        .fetch_all(pool)
        .await?
    } else {
        sqlx::query(
            "SELECT
                COALESCE(NULLIF(TRIM(album), ''), 'Unknown Album') as album_title,
                COALESCE(NULLIF(TRIM(album_artist), ''), NULLIF(TRIM(artist), ''), 'Unknown Artist') as album_artist_eff,
                MAX(year) as year,
                MAX(genre) as genre,
                COUNT(*) as track_count,
                MIN(COALESCE(NULLIF(artwork_id, ''), id)) as cover_id,
                COALESCE(SUM(COALESCE(duration_ms, 0)), 0) as duration_ms,
                MAX(COALESCE(starred, 0)) as starred,
                MAX(COALESCE(rating, 0)) as rating
             FROM tracks
             GROUP BY LOWER(COALESCE(NULLIF(TRIM(album), ''), 'Unknown Album')),
                      LOWER(COALESCE(NULLIF(TRIM(album_artist), ''), NULLIF(TRIM(artist), ''), 'Unknown Artist'))
             ORDER BY album_title COLLATE NOCASE ASC, album_artist_eff COLLATE NOCASE ASC",
        )
        .fetch_all(pool)
        .await?
    };

    Ok(rows
        .iter()
        .map(|r| CatalogAlbumSummary {
            title: r.get("album_title"),
            artist: r.get("album_artist_eff"),
            year: r.get::<Option<i64>, _>("year").map(|v| v as i32),
            genre: r.get("genre"),
            track_count: r.get("track_count"),
            cover_id: r.get("cover_id"),
            duration_ms: r.get("duration_ms"),
            starred: r.get::<i64, _>("starred") != 0,
            rating: r.get::<i64, _>("rating") as i32,
        })
        .collect())
}

pub async fn get_tracks_for_album_group(
    pool: &SqlitePool,
    album_title: &str,
    album_artist_eff: &str,
) -> Result<Vec<Track>, DbError> {
    let rows = sqlx::query(
        "SELECT id, title, artist, album, album_artist, duration_ms, file_path, format,
                sample_rate, bit_depth, channels, artwork_id, genre, year, track_number,
                disc_number, content_hash, starred, rating, starred_at,
                replaygain_track_gain, replaygain_track_peak, created_at, updated_at
         FROM tracks
         WHERE LOWER(COALESCE(NULLIF(TRIM(album), ''), 'Unknown Album')) = LOWER(?1)
           AND LOWER(COALESCE(NULLIF(TRIM(album_artist), ''), NULLIF(TRIM(artist), ''), 'Unknown Artist')) = LOWER(?2)
         ORDER BY COALESCE(disc_number, 1) ASC, COALESCE(track_number, 0) ASC, title COLLATE NOCASE ASC",
    )
    .bind(album_title)
    .bind(album_artist_eff)
    .fetch_all(pool)
    .await?;

    Ok(rows.iter().map(row_to_track).collect())
}

pub async fn get_playlist_version(pool: &SqlitePool, id: &Uuid) -> Result<Option<i64>, DbError> {
    let v: Option<i64> = sqlx::query_scalar("SELECT version FROM playlists WHERE id = ?")
        .bind(id.to_string())
        .fetch_optional(pool)
        .await?;
    Ok(v)
}

pub async fn bump_playlist_version(pool: &SqlitePool, id: &Uuid) -> Result<i64, DbError> {
    let p_id = id.to_string();
    sqlx::query("UPDATE playlists SET version = version + 1 WHERE id = ?")
        .bind(&p_id)
        .execute(pool)
        .await?;
    let v: i64 = sqlx::query_scalar("SELECT version FROM playlists WHERE id = ?")
        .bind(&p_id)
        .fetch_one(pool)
        .await?;
    Ok(v)
}

// ── Migration 058: MSH08 Durable AirCat Push Sessions ────────────────────────

async fn migration_058(tx: &mut sqlx::Transaction<'_, sqlx::Sqlite>) -> Result<(), DbError> {
    sqlx::query(
        "CREATE TABLE IF NOT EXISTS aircat_push_sessions (
            session_id TEXT PRIMARY KEY,
            owner_principal_id TEXT NOT NULL,
            owner_auth_kind TEXT NOT NULL,
            state TEXT NOT NULL,
            filename TEXT NOT NULL,
            safe_filename TEXT NOT NULL,
            declared_size_bytes INTEGER NOT NULL,
            received_bytes INTEGER NOT NULL DEFAULT 0,
            expected_sha256 TEXT NOT NULL,
            computed_sha256 TEXT,
            staging_rel_path TEXT NOT NULL,
            published_track_id TEXT,
            duplicate_of_track_id TEXT,
            error_code TEXT,
            error_message TEXT,
            created_at TEXT NOT NULL,
            updated_at TEXT NOT NULL,
            expires_at TEXT NOT NULL
        )",
    )
    .execute(&mut **tx)
    .await?;

    sqlx::query(
        "CREATE INDEX IF NOT EXISTS idx_aircat_push_owner_state
         ON aircat_push_sessions(owner_principal_id, state, created_at)",
    )
    .execute(&mut **tx)
    .await?;

    sqlx::query(
        "CREATE INDEX IF NOT EXISTS idx_aircat_push_sha256
         ON aircat_push_sessions(expected_sha256)",
    )
    .execute(&mut **tx)
    .await?;

    Ok(())
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct AircatPushSessionRecord {
    pub session_id: String,
    pub owner_principal_id: String,
    pub owner_auth_kind: String,
    pub state: String,
    pub filename: String,
    pub safe_filename: String,
    pub declared_size_bytes: i64,
    pub received_bytes: i64,
    pub expected_sha256: String,
    pub computed_sha256: Option<String>,
    pub staging_rel_path: String,
    pub published_track_id: Option<String>,
    pub duplicate_of_track_id: Option<String>,
    pub error_code: Option<String>,
    pub error_message: Option<String>,
    pub created_at: String,
    pub updated_at: String,
    pub expires_at: String,
}

fn row_to_aircat_push_session(row: &sqlx::sqlite::SqliteRow) -> AircatPushSessionRecord {
    AircatPushSessionRecord {
        session_id: row.get("session_id"),
        owner_principal_id: row.get("owner_principal_id"),
        owner_auth_kind: row.get("owner_auth_kind"),
        state: row.get("state"),
        filename: row.get("filename"),
        safe_filename: row.get("safe_filename"),
        declared_size_bytes: row.get("declared_size_bytes"),
        received_bytes: row.get("received_bytes"),
        expected_sha256: row.get("expected_sha256"),
        computed_sha256: row.get("computed_sha256"),
        staging_rel_path: row.get("staging_rel_path"),
        published_track_id: row.get("published_track_id"),
        duplicate_of_track_id: row.get("duplicate_of_track_id"),
        error_code: row.get("error_code"),
        error_message: row.get("error_message"),
        created_at: row.get("created_at"),
        updated_at: row.get("updated_at"),
        expires_at: row.get("expires_at"),
    }
}

pub async fn create_aircat_push_session(
    pool: &SqlitePool,
    rec: &AircatPushSessionRecord,
) -> Result<(), DbError> {
    sqlx::query(
        "INSERT INTO aircat_push_sessions (
            session_id, owner_principal_id, owner_auth_kind, state, filename, safe_filename,
            declared_size_bytes, received_bytes, expected_sha256, computed_sha256,
            staging_rel_path, published_track_id, duplicate_of_track_id, error_code,
            error_message, created_at, updated_at, expires_at
         ) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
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
    .execute(pool)
    .await?;
    Ok(())
}

pub async fn get_aircat_push_session(
    pool: &SqlitePool,
    session_id: &str,
) -> Result<Option<AircatPushSessionRecord>, DbError> {
    let row = sqlx::query(
        "SELECT session_id, owner_principal_id, owner_auth_kind, state, filename, safe_filename,
                declared_size_bytes, received_bytes, expected_sha256, computed_sha256,
                staging_rel_path, published_track_id, duplicate_of_track_id, error_code,
                error_message, created_at, updated_at, expires_at
         FROM aircat_push_sessions
         WHERE session_id = ?",
    )
    .bind(session_id)
    .fetch_optional(pool)
    .await?;
    Ok(row.as_ref().map(row_to_aircat_push_session))
}

pub async fn list_aircat_push_sessions_for_owner(
    pool: &SqlitePool,
    owner_principal_id: &str,
    limit: i64,
) -> Result<Vec<AircatPushSessionRecord>, DbError> {
    let rows = sqlx::query(
        "SELECT session_id, owner_principal_id, owner_auth_kind, state, filename, safe_filename,
                declared_size_bytes, received_bytes, expected_sha256, computed_sha256,
                staging_rel_path, published_track_id, duplicate_of_track_id, error_code,
                error_message, created_at, updated_at, expires_at
         FROM aircat_push_sessions
         WHERE owner_principal_id = ?
         ORDER BY created_at DESC LIMIT ?",
    )
    .bind(owner_principal_id)
    .bind(limit.clamp(1, 200))
    .fetch_all(pool)
    .await?;
    Ok(rows.iter().map(row_to_aircat_push_session).collect())
}

pub async fn list_aircat_push_sessions_admin(
    pool: &SqlitePool,
    state_filter: Option<&str>,
    owner_filter: Option<&str>,
    limit: i64,
    offset: i64,
) -> Result<(Vec<AircatPushSessionRecord>, i64), DbError> {
    let st = state_filter.map(str::trim).filter(|s| !s.is_empty());
    let own = owner_filter.map(str::trim).filter(|s| !s.is_empty());
    let own_pattern = own.map(|o| format!("%{o}%"));

    let total: i64 = sqlx::query_scalar(
        "SELECT COUNT(*)
         FROM aircat_push_sessions
         WHERE (?1 IS NULL OR UPPER(state) = UPPER(?1))
           AND (?2 IS NULL OR owner_principal_id LIKE ?2)",
    )
    .bind(st)
    .bind(own_pattern.as_deref())
    .fetch_one(pool)
    .await?;

    let rows = sqlx::query(
        "SELECT session_id, owner_principal_id, owner_auth_kind, state, filename, safe_filename,
                declared_size_bytes, received_bytes, expected_sha256, computed_sha256,
                staging_rel_path, published_track_id, duplicate_of_track_id, error_code,
                error_message, created_at, updated_at, expires_at
         FROM aircat_push_sessions
         WHERE (?1 IS NULL OR UPPER(state) = UPPER(?1))
           AND (?2 IS NULL OR owner_principal_id LIKE ?2)
         ORDER BY updated_at DESC, created_at DESC
         LIMIT ?3 OFFSET ?4",
    )
    .bind(st)
    .bind(own_pattern.as_deref())
    .bind(limit.clamp(1, 100))
    .bind(offset.max(0))
    .fetch_all(pool)
    .await?;

    Ok((rows.iter().map(row_to_aircat_push_session).collect(), total))
}

pub async fn sum_active_aircat_push_bytes(pool: &SqlitePool) -> Result<i64, DbError> {
    let total: i64 = sqlx::query_scalar(
        "SELECT COALESCE(SUM(declared_size_bytes), 0)
         FROM aircat_push_sessions
         WHERE state IN ('PROPOSED', 'ADMITTED', 'RECEIVING', 'VERIFIED', 'COMMITTING', 'IMPORT_PENDING')",
    )
    .fetch_one(pool)
    .await?;
    Ok(total)
}

#[allow(clippy::too_many_arguments)]
pub async fn update_aircat_push_session_state(
    pool: &SqlitePool,
    session_id: &str,
    new_state: &str,
    received_bytes: i64,
    computed_sha256: Option<&str>,
    published_track_id: Option<&str>,
    error_code: Option<&str>,
    error_message: Option<&str>,
) -> Result<(), DbError> {
    let now = Utc::now().to_rfc3339();
    sqlx::query(
        "UPDATE aircat_push_sessions
         SET state = ?,
             received_bytes = ?,
             computed_sha256 = COALESCE(?, computed_sha256),
             published_track_id = COALESCE(?, published_track_id),
             error_code = ?,
             error_message = ?,
             updated_at = ?
         WHERE session_id = ?",
    )
    .bind(new_state)
    .bind(received_bytes)
    .bind(computed_sha256)
    .bind(published_track_id)
    .bind(error_code)
    .bind(error_message)
    .bind(&now)
    .bind(session_id)
    .execute(pool)
    .await?;
    Ok(())
}

pub async fn find_track_id_by_content_hash(
    pool: &SqlitePool,
    sha256_hex: &str,
) -> Result<Option<Uuid>, DbError> {
    let row: Option<String> =
        sqlx::query_scalar("SELECT id FROM tracks WHERE LOWER(content_hash) = LOWER(?) LIMIT 1")
            .bind(sha256_hex)
            .fetch_optional(pool)
            .await?;
    Ok(row.and_then(|s| Uuid::parse_str(&s).ok()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use michi_core::track_id_from_path;
    use sqlx::sqlite::SqliteConnectOptions;
    use std::str::FromStr;

    async fn test_pool() -> SqlitePool {
        let opts = SqliteConnectOptions::from_str("sqlite::memory:")
            .unwrap()
            .create_if_missing(true);
        let pool = SqlitePoolOptions::new()
            .max_connections(1)
            .connect_with(opts)
            .await
            .unwrap();
        run_migrations(&pool).await.unwrap();
        pool
    }

    fn sample_track() -> Track {
        Track {
            id: track_id_from_path("/music/test.flac"),
            title: Some("Test Song".into()),
            artist: Some("Test Artist".into()),
            album: Some("Test Album".into()),
            album_artist: Some("Test Album Artist".into()),
            duration_ms: Some(240000),
            file_path: "/music/test.flac".into(),
            format: AudioFormat::Flac,
            sample_rate: Some(44100),
            bit_depth: Some(16),
            channels: Some(2),
            artwork_id: None,
            genre: None,
            year: None,
            track_number: None,
            disc_number: None,
            content_hash: None,
            file_size: Some(1024),
            file_mtime_ns: Some(1700000000000000),
            starred: false,
            rating: 0,
            starred_at: None,
            replaygain_track_gain: None,
            replaygain_track_peak: None,
            created_at: chrono::Utc::now(),
            updated_at: chrono::Utc::now(),
        }
    }

    #[tokio::test]
    async fn test_upsert_and_get_track() {
        let pool = test_pool().await;
        let track = sample_track();

        upsert_track(&pool, &track).await.unwrap();

        let fetched = get_track(&pool, &track.id).await.unwrap();
        assert!(fetched.is_some());
        let fetched = fetched.unwrap();
        assert_eq!(fetched.title, track.title);
        assert_eq!(fetched.artist, track.artist);
        assert_eq!(fetched.album, track.album);
        assert_eq!(fetched.file_path, track.file_path);
        assert_eq!(fetched.format, track.format);
    }

    #[tokio::test]
    async fn test_upsert_idempotent() {
        let pool = test_pool().await;
        let mut track = sample_track();

        upsert_track(&pool, &track).await.unwrap();
        track.title = Some("Updated Title".into());
        upsert_track(&pool, &track).await.unwrap();

        let fetched = get_track(&pool, &track.id).await.unwrap().unwrap();
        assert_eq!(fetched.title, Some("Updated Title".into()));
    }

    #[tokio::test]
    async fn test_upsert_updates_by_file_path() {
        let pool = test_pool().await;
        let track1 = sample_track();
        upsert_track(&pool, &track1).await.unwrap();

        let mut track2 = sample_track();
        track2.title = Some("Updated via path".into());
        upsert_track(&pool, &track2).await.unwrap();

        let tracks = list_tracks(&pool).await.unwrap();
        assert_eq!(tracks.len(), 1);
        assert_eq!(tracks[0].title, Some("Updated via path".into()));
    }

    #[tokio::test]
    async fn test_list_tracks() {
        let pool = test_pool().await;
        assert!(list_tracks(&pool).await.unwrap().is_empty());

        upsert_track(&pool, &sample_track()).await.unwrap();
        let tracks = list_tracks(&pool).await.unwrap();
        assert_eq!(tracks.len(), 1);
    }

    #[tokio::test]
    async fn test_upsert_tracks_transactional_atomicity() {
        let pool = test_pool().await;
        let mut t1 = sample_track();
        t1.id = track_id_from_path("/music/track1.flac");
        t1.file_path = "/music/track1.flac".into();

        let mut t2 = sample_track();
        t2.id = track_id_from_path("/music/track2.flac");
        t2.file_path = "/music/track2.flac".into();

        let saved = upsert_tracks(&pool, &[t1, t2]).await.unwrap();
        assert_eq!(saved, 2);
        let all = list_tracks(&pool).await.unwrap();
        assert_eq!(all.len(), 2);
    }

    #[tokio::test]
    async fn test_update_track() {
        let pool = test_pool().await;
        let track = sample_track();
        upsert_track(&pool, &track).await.unwrap();

        let update = TrackUpdate {
            title: Some("New Title".into()),
            artist: Some("New Artist".into()),
            ..Default::default()
        };
        let updated = update_track(&pool, &track.id, &update).await.unwrap();
        assert!(updated);

        let fetched = get_track(&pool, &track.id).await.unwrap().unwrap();
        assert_eq!(fetched.title, Some("New Title".into()));
        assert_eq!(fetched.artist, Some("New Artist".into()));
        assert_eq!(fetched.album, track.album);
    }

    #[tokio::test]
    async fn test_delete_track() {
        let pool = test_pool().await;
        let track = sample_track();
        upsert_track(&pool, &track).await.unwrap();
        assert!(get_track(&pool, &track.id).await.unwrap().is_some());

        let deleted = delete_track(&pool, &track.id).await.unwrap();
        assert!(deleted);
        assert!(get_track(&pool, &track.id).await.unwrap().is_none());

        let not_found = delete_track(&pool, &track.id).await.unwrap();
        assert!(!not_found);
    }

    #[tokio::test]
    async fn test_delete_all_tracks() {
        let pool = test_pool().await;
        upsert_track(&pool, &sample_track()).await.unwrap();
        let mut t2 = sample_track();
        t2.file_path = "/music/other.flac".into();
        t2.id = track_id_from_path("/music/other.flac");
        upsert_track(&pool, &t2).await.unwrap();
        assert_eq!(list_tracks(&pool).await.unwrap().len(), 2);

        let deleted = delete_all_tracks(&pool).await.unwrap();
        assert_eq!(deleted, 2);
        assert!(list_tracks(&pool).await.unwrap().is_empty());
    }

    #[tokio::test]
    async fn test_library_stats() {
        let pool = test_pool().await;
        let stats = library_stats(&pool).await.unwrap();
        assert_eq!(stats.tracks, 0);

        upsert_track(&pool, &sample_track()).await.unwrap();
        let stats = library_stats(&pool).await.unwrap();
        assert_eq!(stats.tracks, 1);
    }

    #[tokio::test]
    async fn test_get_track_not_found() {
        let pool = test_pool().await;
        let result = get_track(&pool, &uuid::Uuid::nil()).await.unwrap();
        assert!(result.is_none());
    }

    #[tokio::test]
    async fn test_cancel_job_is_terminal_and_idempotent() {
        let pool = test_pool().await;
        let job = create_job(&pool, "scan", 0, None).await.unwrap();

        assert!(cancel_job(&pool, &job.id).await.unwrap());
        assert!(!cancel_job(&pool, &job.id).await.unwrap());
        complete_job(&pool, &job.id).await.unwrap();
        fail_job(&pool, &job.id, "late worker result")
            .await
            .unwrap();

        let job = get_job(&pool, &job.id).await.unwrap().unwrap();
        assert_eq!(job.state, "cancelled");
        assert!(job.error_message.is_none());
    }

    #[tokio::test]
    async fn test_running_job_can_be_cancelled() {
        let pool = test_pool().await;
        let job = create_job(&pool, "scan", 0, None).await.unwrap();
        assert!(claim_job(&pool, &job.id).await.unwrap());
        assert!(cancel_job(&pool, &job.id).await.unwrap());
        assert_eq!(
            get_job(&pool, &job.id).await.unwrap().unwrap().state,
            "cancelled"
        );
    }

    #[tokio::test]
    async fn test_migration_046_deduplication_upgrade_safety() {
        let pool = test_pool().await;

        // 1. Recreate synced_files without table-level UNIQUE constraint to simulate dirty legacy state
        sqlx::query("DROP TABLE IF EXISTS synced_files")
            .execute(&pool)
            .await
            .unwrap();
        sqlx::query(
            "CREATE TABLE synced_files (
                id TEXT PRIMARY KEY,
                filename TEXT NOT NULL,
                original_path TEXT NOT NULL,
                server_path TEXT NOT NULL,
                file_hash TEXT NOT NULL,
                file_size INTEGER NOT NULL,
                uploaded_at TEXT NOT NULL,
                uploaded_by TEXT NOT NULL,
                checksum_verified INTEGER NOT NULL DEFAULT 1
            )",
        )
        .execute(&pool)
        .await
        .unwrap();

        // 2. Insert duplicate rows with identical (file_hash, server_path)
        let hash = "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855";
        let path = "/music/song.flac";
        let id1 = uuid::Uuid::new_v4().to_string();
        let id2 = uuid::Uuid::new_v4().to_string();
        let id3 = uuid::Uuid::new_v4().to_string();
        let now = chrono::Utc::now().to_rfc3339();

        sqlx::query(
            "INSERT INTO synced_files (id, filename, original_path, server_path, file_hash, file_size, uploaded_at, uploaded_by)
             VALUES (?, 'song.flac', '/music/song.flac', ?, ?, 100, ?, 'user1')"
        )
        .bind(&id1)
        .bind(path)
        .bind(hash)
        .bind(&now)
        .execute(&pool)
        .await
        .unwrap();

        sqlx::query(
            "INSERT INTO synced_files (id, filename, original_path, server_path, file_hash, file_size, uploaded_at, uploaded_by)
             VALUES (?, 'song.flac', '/music/song.flac', ?, ?, 100, ?, 'user2')"
        )
        .bind(&id2)
        .bind(path)
        .bind(hash)
        .bind(&now)
        .execute(&pool)
        .await
        .unwrap();

        sqlx::query(
            "INSERT INTO synced_files (id, filename, original_path, server_path, file_hash, file_size, uploaded_at, uploaded_by)
             VALUES (?, 'song.flac', '/music/song.flac', ?, ?, 100, ?, 'user3')"
        )
        .bind(&id3)
        .bind(path)
        .bind(hash)
        .bind(&now)
        .execute(&pool)
        .await
        .unwrap();

        let count_before: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM synced_files")
            .fetch_one(&pool)
            .await
            .unwrap();
        assert_eq!(count_before, 3);

        // 3. Run migration 046
        let mut tx = pool.begin().await.unwrap();
        migration_046(&mut tx).await.unwrap();
        tx.commit().await.unwrap();

        // 4. Verify exactly 1 canonical row remains and unique index exists
        let count_after: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM synced_files")
            .fetch_one(&pool)
            .await
            .unwrap();
        assert_eq!(count_after, 1);

        let canonical_id: String = sqlx::query_scalar("SELECT id FROM synced_files")
            .fetch_one(&pool)
            .await
            .unwrap();
        assert_eq!(canonical_id, id1);
    }

    #[tokio::test]
    async fn test_record_play_concurrent_atomic_idempotency() {
        let pool = test_pool().await;
        let track = sample_track();
        upsert_track(&pool, &track).await.unwrap();

        let event_id = uuid::Uuid::new_v4();
        let now = chrono::Utc::now();

        // Spawn 10 concurrent tasks all attempting to record play with the same client_event_id
        let mut handles = Vec::new();
        for _ in 0..10 {
            let pool_clone = pool.clone();
            let tid = track.id;
            let eid = event_id;
            handles.push(tokio::spawn(async move {
                record_play(&pool_clone, &tid, Some(120_000), &now, None, Some(&eid)).await
            }));
        }

        let mut inserted_count = 0;
        let mut skipped_count = 0;

        for h in handles {
            let res = h
                .await
                .unwrap()
                .expect("record_play must succeed without database errors");
            let (_, was_new) = res;
            if was_new {
                inserted_count += 1;
            } else {
                skipped_count += 1;
            }
        }

        assert_eq!(
            inserted_count, 1,
            "Exactly one concurrent request must insert the record"
        );
        assert_eq!(
            skipped_count, 9,
            "Remaining 9 concurrent requests must be skipped as duplicates"
        );

        // Verify only 1 row exists in DB
        let total_rows: i64 =
            sqlx::query_scalar("SELECT COUNT(*) FROM play_history WHERE client_event_id = ?")
                .bind(event_id.to_string())
                .fetch_one(&pool)
                .await
                .unwrap();
        assert_eq!(total_rows, 1);
    }
}

// ── Bookmarks ────────────────────────────────────────────────────

#[derive(Debug, Clone)]
pub struct Bookmark {
    pub id: Uuid,
    pub track_id: Uuid,
    pub user_id: String,
    pub device_id: Option<String>,
    pub position_ms: i64,
    pub duration_ms: i64,
    pub finished: bool,
}

pub async fn upsert_bookmark(
    pool: &SqlitePool,
    track_id: &Uuid,
    user_id: &str,
    device_id: Option<&str>,
    position_ms: i64,
    duration_ms: i64,
    finished: bool,
) -> Result<(), DbError> {
    let now = Utc::now().to_rfc3339();
    let tid = track_id.to_string();

    sqlx::query(
        "INSERT INTO bookmarks (id, track_id, user_id, device_id, position_ms, duration_ms, finished, created_at, updated_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)
         ON CONFLICT(track_id, user_id) DO UPDATE SET
           position_ms = excluded.position_ms,
           device_id = excluded.device_id,
           duration_ms = excluded.duration_ms,
           finished = excluded.finished,
           updated_at = excluded.updated_at"
    )
        .bind(Uuid::new_v4().to_string())
        .bind(&tid)
        .bind(user_id)
        .bind(device_id)
        .bind(position_ms)
        .bind(duration_ms)
        .bind(finished as i64)
        .bind(&now)
        .bind(&now)
        .execute(pool)
        .await?;

    let _ = record_change(pool, "bookmark", &tid, "upsert", None).await;

    Ok(())
}

pub async fn get_bookmark(
    pool: &SqlitePool,
    track_id: &Uuid,
    user_id: &str,
) -> Result<Option<Bookmark>, DbError> {
    let tid = track_id.to_string();
    let rows = sqlx::query(
        "SELECT id, track_id, user_id, device_id, position_ms, duration_ms, finished
         FROM bookmarks WHERE track_id = ? AND user_id = ?",
    )
    .bind(&tid)
    .bind(user_id)
    .fetch_all(pool)
    .await?;

    let bookmark: Option<Result<_, DbError>> = rows.first().map(|r| -> Result<_, DbError> {
        let id_str: &str = r.try_get("id")?;
        let tid_str: &str = r.try_get("track_id")?;
        let uid: &str = r.try_get("user_id")?;
        let did: Option<&str> = r.try_get("device_id").ok();
        let pos: i64 = r.try_get("position_ms")?;
        let dur: i64 = r.try_get("duration_ms")?;
        let fin: i64 = r.try_get("finished")?;
        Ok(Bookmark {
            id: Uuid::parse_str(id_str)
                .map_err(|e| DbError::InvalidData(format!("invalid uuid: {e}")))?,
            track_id: Uuid::parse_str(tid_str)
                .map_err(|e| DbError::InvalidData(format!("invalid uuid: {e}")))?,
            user_id: uid.to_string(),
            device_id: did.map(|s| s.to_string()),
            position_ms: pos,
            duration_ms: dur,
            finished: fin != 0,
        })
    });
    bookmark.transpose()
}

pub async fn list_bookmarks(
    pool: &SqlitePool,
    user_id: &str,
    limit: i64,
    offset: i64,
) -> Result<Vec<Bookmark>, DbError> {
    let rows = sqlx::query(
        "SELECT id, track_id, user_id, device_id, position_ms, duration_ms, finished
         FROM bookmarks WHERE user_id = ? AND finished = 0
         ORDER BY updated_at DESC LIMIT ? OFFSET ?",
    )
    .bind(user_id)
    .bind(limit)
    .bind(offset)
    .fetch_all(pool)
    .await?;

    let bookmarks: Result<Vec<_>, _> = rows
        .iter()
        .map(|r| -> Result<_, DbError> {
            let id_str: &str = r.try_get("id")?;
            let tid_str: &str = r.try_get("track_id")?;
            let uid: &str = r.try_get("user_id")?;
            let did: Option<&str> = r.try_get("device_id").ok();
            let pos: i64 = r.try_get("position_ms")?;
            let dur: i64 = r.try_get("duration_ms")?;
            let fin: i64 = r.try_get("finished")?;
            Ok(Bookmark {
                id: Uuid::parse_str(id_str)
                    .map_err(|e| DbError::InvalidData(format!("invalid uuid: {e}")))?,
                track_id: Uuid::parse_str(tid_str)
                    .map_err(|e| DbError::InvalidData(format!("invalid uuid: {e}")))?,
                user_id: uid.to_string(),
                device_id: did.map(|s| s.to_string()),
                position_ms: pos,
                duration_ms: dur,
                finished: fin != 0,
            })
        })
        .collect();
    bookmarks
}

pub async fn delete_bookmark(
    pool: &SqlitePool,
    track_id: &Uuid,
    user_id: &str,
) -> Result<bool, DbError> {
    let tid = track_id.to_string();
    let res = sqlx::query("DELETE FROM bookmarks WHERE track_id = ? AND user_id = ?")
        .bind(&tid)
        .bind(user_id)
        .execute(pool)
        .await?;
    let affected = res.rows_affected() > 0;
    if affected {
        let _ = record_change(pool, "bookmark", &tid, "delete", None).await;
    }
    Ok(affected)
}

pub async fn cleanup_old_bookmarks(pool: &SqlitePool) -> Result<(), DbError> {
    sqlx::query(
        "DELETE FROM bookmarks WHERE finished = 1 AND updated_at < datetime('now', '-30 days')",
    )
    .execute(pool)
    .await?;
    Ok(())
}

pub async fn run_hourly_maintenance(pool: &SqlitePool) -> Result<(), DbError> {
    cleanup_old_bookmarks(pool).await?;
    // Checkpoint WAL
    sqlx::query("PRAGMA wal_checkpoint(TRUNCATE)")
        .execute(pool)
        .await?;
    // Clean expired pairing sessions
    sqlx::query("DELETE FROM pairing_sessions WHERE expires_at < datetime('now')")
        .execute(pool)
        .await
        .ok();
    // Clean expired QR codes (claimed or expired)
    sqlx::query("DELETE FROM pairing_qr_codes WHERE expires_at < datetime('now') OR claimed = 1")
        .execute(pool)
        .await
        .ok();
    // Clean old import sessions
    sqlx::query(
        "DELETE FROM import_sessions WHERE created_at < datetime('now', '-7 days') AND state = 'rolled_back'"
    )
        .execute(pool)
        .await
        .ok();
    Ok(())
}

pub async fn run_daily_maintenance(pool: &SqlitePool) -> Result<(), DbError> {
    run_hourly_maintenance(pool).await?;
    // Integrity check
    let result: String = sqlx::query_scalar("PRAGMA integrity_check")
        .fetch_one(pool)
        .await?;
    if result != "ok" {
        tracing::warn!("database integrity check failed: {}", result);
    }
    // Analyze
    sqlx::query("ANALYZE").execute(pool).await?;
    // Clean old play history (>90 days)
    sqlx::query("DELETE FROM play_history WHERE played_at < datetime('now', '-90 days')")
        .execute(pool)
        .await
        .ok();
    Ok(())
}

pub async fn run_weekly_maintenance(pool: &SqlitePool) -> Result<(), DbError> {
    run_daily_maintenance(pool).await?;
    // Check if VACUUM would reclaim significant space
    let page_count: i64 = sqlx::query_scalar("PRAGMA page_count")
        .fetch_one(pool)
        .await
        .unwrap_or(0);
    let freelist_count: i64 = sqlx::query_scalar("PRAGMA freelist_count")
        .fetch_one(pool)
        .await
        .unwrap_or(0);
    if page_count > 0 && freelist_count > page_count / 10 {
        tracing::info!(
            "VACUUM: {} free pages out of {} total (>{:.0}%), reclaiming space",
            freelist_count,
            page_count,
            (freelist_count as f64 / page_count as f64) * 100.0
        );
        sqlx::query("VACUUM").execute(pool).await?;
    }
    Ok(())
}

// ── Job Queue ──────────────────────────────────────────────────

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct Job {
    pub id: String,
    pub kind: String,
    pub state: String,
    pub priority: i32,
    pub progress: f64,
    pub payload: Option<serde_json::Value>,
    pub error_message: Option<String>,
    pub created_at: String,
    pub started_at: Option<String>,
    pub finished_at: Option<String>,
}

pub async fn create_job(
    db: &SqlitePool,
    kind: &str,
    priority: i32,
    payload: Option<&serde_json::Value>,
) -> Result<Job, DbError> {
    let id = uuid::Uuid::new_v4().to_string();
    let now = chrono::Utc::now().to_rfc3339();
    let payload_str = payload.and_then(|p| serde_json::to_string(p).ok());
    sqlx::query(
        "INSERT INTO job_queue (id, kind, state, priority, progress, payload_json, created_at)
         VALUES (?, ?, 'pending', ?, 0.0, ?, ?)",
    )
    .bind(&id)
    .bind(kind)
    .bind(priority)
    .bind(&payload_str)
    .bind(&now)
    .execute(db)
    .await?;
    Ok(Job {
        id,
        kind: kind.to_string(),
        state: "pending".into(),
        priority,
        progress: 0.0,
        payload: payload.cloned(),
        error_message: None,
        created_at: now,
        started_at: None,
        finished_at: None,
    })
}

pub async fn get_pending_jobs(db: &SqlitePool, limit: i32) -> Result<Vec<Job>, DbError> {
    let rows = sqlx::query_as::<_, (String, String, String, i32, f64, Option<String>, Option<String>, String, Option<String>, Option<String>)>(
        "SELECT id, kind, state, priority, progress, payload_json, error_message, created_at, started_at, finished_at
         FROM job_queue WHERE state = 'pending' ORDER BY priority DESC, created_at ASC LIMIT ?"
    )
        .bind(limit)
        .fetch_all(db)
        .await?;
    Ok(rows_to_jobs(rows))
}

pub async fn claim_job(db: &SqlitePool, id: &str) -> Result<bool, DbError> {
    let now = chrono::Utc::now().to_rfc3339();
    let result = sqlx::query(
        "UPDATE job_queue SET state = 'running', started_at = ? WHERE id = ? AND state = 'pending'",
    )
    .bind(&now)
    .bind(id)
    .execute(db)
    .await?;
    Ok(result.rows_affected() > 0)
}

pub async fn update_job_progress(db: &SqlitePool, id: &str, progress: f64) -> Result<(), DbError> {
    sqlx::query("UPDATE job_queue SET progress = ? WHERE id = ?")
        .bind(progress)
        .bind(id)
        .execute(db)
        .await?;
    Ok(())
}

pub async fn complete_job(db: &SqlitePool, id: &str) -> Result<(), DbError> {
    let now = chrono::Utc::now().to_rfc3339();
    sqlx::query(
        "UPDATE job_queue SET state = 'completed', progress = 1.0, finished_at = ? WHERE id = ? AND state = 'running'",
    )
    .bind(&now)
    .bind(id)
    .execute(db)
    .await?;
    Ok(())
}

pub async fn fail_job(db: &SqlitePool, id: &str, error: &str) -> Result<(), DbError> {
    let now = chrono::Utc::now().to_rfc3339();
    sqlx::query(
        "UPDATE job_queue SET state = 'failed', error_message = ?, finished_at = ? WHERE id = ? AND state = 'running'",
    )
    .bind(error)
    .bind(&now)
    .bind(id)
    .execute(db)
    .await?;
    Ok(())
}

pub async fn cancel_job(db: &SqlitePool, id: &str) -> Result<bool, DbError> {
    let now = chrono::Utc::now().to_rfc3339();
    let result = sqlx::query(
        "UPDATE job_queue SET state = 'cancelled', finished_at = ? WHERE id = ? AND state IN ('pending', 'running')"
    )
        .bind(&now)
        .bind(id)
        .execute(db)
        .await?;
    Ok(result.rows_affected() > 0)
}

pub async fn list_jobs(
    db: &SqlitePool,
    kind: Option<&str>,
    state: Option<&str>,
    limit: i32,
    offset: i32,
) -> Result<Vec<Job>, DbError> {
    let mut sql = "SELECT id, kind, state, priority, progress, payload_json, error_message, created_at, started_at, finished_at FROM job_queue WHERE 1=1".to_string();
    let mut params: Vec<String> = Vec::new();
    if let Some(k) = kind {
        params.push(format!("AND kind = '{}'", k.replace('\'', "''")));
    }
    if let Some(s) = state {
        params.push(format!("AND state = '{}'", s.replace('\'', "''")));
    }
    if !params.is_empty() {
        sql.push(' ');
        sql.push_str(&params.join(" "));
    }
    sql.push_str(" ORDER BY created_at DESC LIMIT ? OFFSET ?");

    let rows = sqlx::query_as::<
        _,
        (
            String,
            String,
            String,
            i32,
            f64,
            Option<String>,
            Option<String>,
            String,
            Option<String>,
            Option<String>,
        ),
    >(&sql)
    .bind(limit)
    .bind(offset)
    .fetch_all(db)
    .await?;
    Ok(rows_to_jobs(rows))
}

pub async fn get_job(db: &SqlitePool, id: &str) -> Result<Option<Job>, DbError> {
    let rows = sqlx::query_as::<_, (String, String, String, i32, f64, Option<String>, Option<String>, String, Option<String>, Option<String>)>(
        "SELECT id, kind, state, priority, progress, payload_json, error_message, created_at, started_at, finished_at
         FROM job_queue WHERE id = ?"
    )
        .bind(id)
        .fetch_all(db)
        .await?;
    Ok(rows_to_jobs(rows).into_iter().next())
}

type JobRow = (
    String,
    String,
    String,
    i32,
    f64,
    Option<String>,
    Option<String>,
    String,
    Option<String>,
    Option<String>,
);

fn rows_to_jobs(rows: Vec<JobRow>) -> Vec<Job> {
    rows.into_iter()
        .map(
            |(
                id,
                kind,
                state,
                priority,
                progress,
                payload_json,
                error_message,
                created_at,
                started_at,
                finished_at,
            )| {
                let payload = payload_json.and_then(|s| serde_json::from_str(&s).ok());
                Job {
                    id,
                    kind,
                    state,
                    priority,
                    progress,
                    payload,
                    error_message,
                    created_at,
                    started_at,
                    finished_at,
                }
            },
        )
        .collect()
}

// ── Radio Stations ───────────────────────────────────────────────

pub async fn list_radio_stations(
    pool: &SqlitePool,
) -> Result<Vec<michi_core::RadioStation>, DbError> {
    let rows = sqlx::query(
        "SELECT id, name, stream_url, homepage, icon, codec, bitrate, last_checked, enabled, favorite
         FROM radio_stations ORDER BY name ASC"
    )
        .fetch_all(pool)
        .await?;

    let stations: Result<Vec<_>, _> = rows
        .iter()
        .map(|r| -> Result<_, DbError> {
            let id_str: &str = r.try_get("id")?;
            let name: &str = r.try_get("name")?;
            let url: &str = r.try_get("stream_url")?;
            let homepage: Option<&str> = r.try_get("homepage").ok();
            let icon: Option<&str> = r.try_get("icon").ok();
            let codec: Option<&str> = r.try_get("codec").ok();
            let bitrate: Option<i64> = r.try_get("bitrate").ok();
            let checked: Option<&str> = r.try_get("last_checked").ok();
            let enabled: i64 = r.try_get("enabled")?;
            let fav: i64 = r.try_get("favorite")?;
            Ok(michi_core::RadioStation {
                id: Uuid::parse_str(id_str)
                    .map_err(|e| DbError::InvalidData(format!("invalid uuid: {e}")))?,
                name: name.to_string(),
                stream_url: url.to_string(),
                homepage: homepage.map(|s| s.to_string()),
                icon: icon.map(|s| s.to_string()),
                codec: codec.map(|s| s.to_string()),
                bitrate: bitrate.map(|b| b as u32),
                last_checked: checked.and_then(|s| {
                    DateTime::parse_from_rfc3339(s)
                        .ok()
                        .map(|d| d.with_timezone(&Utc))
                }),
                enabled: enabled != 0,
                favorite: fav != 0,
            })
        })
        .collect();
    stations
}

pub async fn create_radio_station(
    pool: &SqlitePool,
    id: &Uuid,
    station: &michi_core::RadioStation,
) -> Result<(), DbError> {
    let now = Utc::now().to_rfc3339();
    sqlx::query(
        "INSERT INTO radio_stations (id, name, stream_url, homepage, icon, codec, bitrate, enabled, favorite, created_at)
         VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?)"
    )
        .bind(id.to_string())
        .bind(&station.name)
        .bind(&station.stream_url)
        .bind(&station.homepage)
        .bind(&station.icon)
        .bind(&station.codec)
        .bind(station.bitrate.map(|b| b as i64))
        .bind(station.enabled as i64)
        .bind(station.favorite as i64)
        .bind(&now)
    .execute(pool)
    .await?;
    let _ = record_change(pool, "radio", &id.to_string(), "create", None).await;
    Ok(())
}

pub async fn update_radio_station(
    pool: &SqlitePool,
    id: &Uuid,
    station: &michi_core::RadioStation,
) -> Result<bool, DbError> {
    let id_s = id.to_string();
    let res = sqlx::query(
        "UPDATE radio_stations SET name = ?, stream_url = ?, homepage = ?, icon = ?, codec = ?, bitrate = ?, enabled = ?, favorite = ? WHERE id = ?"
    )
        .bind(&station.name)
        .bind(&station.stream_url)
        .bind(&station.homepage)
        .bind(&station.icon)
        .bind(&station.codec)
        .bind(station.bitrate.map(|b| b as i64))
        .bind(station.enabled as i64)
        .bind(station.favorite as i64)
        .bind(&id_s)
        .execute(pool)
        .await?;
    let affected = res.rows_affected() > 0;
    if affected {
        let _ = record_change(pool, "radio", &id_s, "update", None).await;
    }
    Ok(affected)
}

pub async fn delete_radio_station(pool: &SqlitePool, id: &Uuid) -> Result<bool, DbError> {
    let id_s = id.to_string();
    let res = sqlx::query("DELETE FROM radio_stations WHERE id = ?")
        .bind(&id_s)
        .execute(pool)
        .await?;
    let affected = res.rows_affected() > 0;
    if affected {
        let _ = record_change(pool, "radio", &id_s, "delete", None).await;
    }
    Ok(affected)
}

pub async fn toggle_radio_favorite(
    pool: &SqlitePool,
    id: &Uuid,
    favorite: bool,
) -> Result<bool, DbError> {
    let id_s = id.to_string();
    let res = sqlx::query("UPDATE radio_stations SET favorite = ? WHERE id = ?")
        .bind(favorite as i64)
        .bind(&id_s)
        .execute(pool)
        .await?;
    Ok(res.rows_affected() > 0)
}

// ── Stream Sources ───────────────────────────────────────────────

pub async fn list_stream_sources(
    pool: &SqlitePool,
) -> Result<Vec<michi_core::StreamSource>, DbError> {
    let rows = sqlx::query(
        "SELECT id, url, stream_type, name, genre, description, logo_url, codec, enabled
         FROM stream_sources ORDER BY name ASC",
    )
    .fetch_all(pool)
    .await?;
    let sources: Result<Vec<_>, _> = rows
        .iter()
        .map(|r| -> Result<_, DbError> {
            let id_str: &str = r.try_get("id")?;
            let url: &str = r.try_get("url")?;
            let st: &str = r.try_get("stream_type")?;
            let name: Option<&str> = r.try_get("name").ok();
            let genre: Option<&str> = r.try_get("genre").ok();
            let desc: Option<&str> = r.try_get("description").ok();
            let logo: Option<&str> = r.try_get("logo_url").ok();
            let codec: Option<&str> = r.try_get("codec").ok();
            let enabled: i64 = r.try_get("enabled")?;
            Ok(michi_core::StreamSource {
                id: Uuid::parse_str(id_str)
                    .map_err(|e| DbError::InvalidData(format!("invalid uuid: {e}")))?,
                url: url.to_string(),
                stream_type: st.to_string(),
                name: name.map(|s| s.to_string()),
                genre: genre.map(|s| s.to_string()),
                description: desc.map(|s| s.to_string()),
                logo_url: logo.map(|s| s.to_string()),
                codec: codec.map(|s| s.to_string()),
                enabled: enabled != 0,
            })
        })
        .collect();
    sources
}

pub async fn add_stream_source(
    pool: &SqlitePool,
    source: &michi_core::StreamSource,
) -> Result<(), DbError> {
    let id = if source.id.is_nil() {
        Uuid::new_v4()
    } else {
        source.id
    };
    let now = Utc::now().to_rfc3339();
    sqlx::query(
        "INSERT INTO stream_sources (id, url, stream_type, name, genre, description, logo_url, codec, enabled, created_at)
         VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?)"
    )
        .bind(id.to_string()).bind(&source.url).bind(&source.stream_type)
        .bind(&source.name).bind(&source.genre).bind(&source.description)
        .bind(&source.logo_url).bind(&source.codec).bind(source.enabled as i64)
        .bind(&now)
        .execute(pool).await?;
    Ok(())
}

pub async fn delete_stream_source(pool: &SqlitePool, id: &Uuid) -> Result<bool, DbError> {
    let id_s = id.to_string();
    sqlx::query("DELETE FROM podcast_episodes WHERE source_id = ?")
        .bind(&id_s)
        .execute(pool)
        .await?;
    let res = sqlx::query("DELETE FROM stream_sources WHERE id = ?")
        .bind(&id_s)
        .execute(pool)
        .await?;
    Ok(res.rows_affected() > 0)
}

pub async fn update_stream_source_enabled(
    pool: &SqlitePool,
    id: &Uuid,
    enabled: bool,
) -> Result<bool, DbError> {
    let id_s = id.to_string();
    let res = sqlx::query("UPDATE stream_sources SET enabled = ? WHERE id = ?")
        .bind(enabled as i64)
        .bind(&id_s)
        .execute(pool)
        .await?;
    Ok(res.rows_affected() > 0)
}

// ── Podcast Episodes ─────────────────────────────────────────────

pub async fn list_podcast_episodes(
    pool: &SqlitePool,
    source_id: &Uuid,
) -> Result<Vec<michi_core::PodcastEpisodeDb>, DbError> {
    let sid = source_id.to_string();
    let rows = sqlx::query(
        "SELECT id, title, audio_url, pub_date, duration_secs, played, position_ms
         FROM podcast_episodes WHERE source_id = ? ORDER BY pub_date DESC",
    )
    .bind(&sid)
    .fetch_all(pool)
    .await?;
    let episodes: Result<Vec<_>, _> = rows
        .iter()
        .map(|r| -> Result<_, DbError> {
            let id_str: &str = r.try_get("id")?;
            let title: &str = r.try_get("title")?;
            let url_str: &str = r.try_get("audio_url")?;
            let pub_date_str: Option<&str> = r.try_get("pub_date").ok();
            let dur: Option<i64> = r.try_get("duration_secs").ok();
            let played: i64 = r.try_get("played")?;
            let pos: i64 = r.try_get("position_ms")?;
            Ok(michi_core::PodcastEpisodeDb {
                id: Uuid::parse_str(id_str)
                    .map_err(|e| DbError::InvalidData(format!("invalid uuid: {e}")))?,
                source_id: *source_id,
                title: title.to_string(),
                audio_url: url_str.to_string(),
                pub_date: pub_date_str.map(|s| s.to_string()),
                duration_secs: dur.map(|d| d as u64),
                played: played != 0,
                position_ms: pos as u64,
            })
        })
        .collect();
    episodes
}

pub async fn upsert_podcast_episode(
    pool: &SqlitePool,
    ep: &michi_core::PodcastEpisodeDb,
) -> Result<(), DbError> {
    let id = if ep.id.is_nil() {
        Uuid::new_v4()
    } else {
        ep.id
    };
    let now = Utc::now().to_rfc3339();
    sqlx::query(
        "INSERT INTO podcast_episodes (id, source_id, title, audio_url, pub_date, duration_secs, created_at)
         VALUES (?, ?, ?, ?, ?, ?, ?) ON CONFLICT(audio_url) DO NOTHING"
    )
        .bind(id.to_string()).bind(ep.source_id.to_string()).bind(&ep.title)
        .bind(&ep.audio_url).bind(&ep.pub_date).bind(ep.duration_secs.map(|d| d as i64))
        .bind(&now).execute(pool).await?;
    Ok(())
}

pub async fn update_episode_progress(
    pool: &SqlitePool,
    id: &Uuid,
    position_ms: u64,
    played: bool,
) -> Result<bool, DbError> {
    let id_s = id.to_string();
    let res = sqlx::query("UPDATE podcast_episodes SET position_ms = ?, played = ? WHERE id = ?")
        .bind(position_ms as i64)
        .bind(played as i64)
        .bind(&id_s)
        .execute(pool)
        .await?;
    Ok(res.rows_affected() > 0)
}

// ── Mount Guard ─────────────────────────────────────────────────

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum JournalDeltaStatus {
    Continuation,
    NoMore,
    ResetRequired,
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct JournalEntry {
    pub seq: i64,
    pub id: String,
    pub entity_type: String,
    pub entity_id: String,
    pub action: String,
    pub diff_json: Option<String>,
    pub created_at: String,
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct JournalDeltaPage {
    pub status: JournalDeltaStatus,
    pub entries: Vec<JournalEntry>,
    pub next_seq: i64,
    pub high_watermark_seq: i64,
    pub last_reset_seq: i64,
    pub min_retained_seq: i64,
}

pub async fn record_change_tx(
    tx: &mut sqlx::Transaction<'_, sqlx::Sqlite>,
    entity_type: &str,
    entity_id: &str,
    action: &str,
    diff_json: Option<&str>,
) -> Result<(), DbError> {
    let id = uuid::Uuid::new_v4().to_string();
    let now = chrono::Utc::now().to_rfc3339();
    let is_reset = matches!(action, "delete_all" | "restore_reset");
    let seq: i64 = sqlx::query_scalar(
        "UPDATE change_journal_meta
         SET next_seq = next_seq + 1,
             last_reset_seq = CASE WHEN ?1 THEN next_seq ELSE last_reset_seq END,
             updated_at = ?2
         WHERE id = 1
         RETURNING next_seq - 1",
    )
    .bind(is_reset)
    .bind(&now)
    .fetch_one(&mut **tx)
    .await?;

    sqlx::query(
        "INSERT INTO change_journal (id, entity_type, entity_id, action, diff_json, created_at, seq) VALUES (?, ?, ?, ?, ?, ?, ?)",
    )
    .bind(&id)
    .bind(entity_type)
    .bind(entity_id)
    .bind(action)
    .bind(diff_json)
    .bind(&now)
    .bind(seq)
    .execute(&mut **tx)
    .await?;
    Ok(())
}

pub async fn record_change(
    pool: &SqlitePool,
    entity_type: &str,
    entity_id: &str,
    action: &str,
    diff_json: Option<&str>,
) -> Result<(), DbError> {
    let mut tx = pool.begin_with("BEGIN IMMEDIATE").await?;
    record_change_tx(&mut tx, entity_type, entity_id, action, diff_json).await?;
    tx.commit().await?;
    Ok(())
}

/// TC02: Internal durable monotonic delta reader (`change_journal.seq`).
///
/// Never relies on SQLite `rowid` or non-unique timestamps; detects `delete_all`,
/// `restore_reset`, compacted retention boundaries, and out-of-range future cursors
/// deterministically by returning `JournalDeltaStatus::ResetRequired`.
pub async fn read_journal_delta_since(
    pool: &SqlitePool,
    since_seq: i64,
    limit: i64,
) -> Result<JournalDeltaPage, DbError> {
    let page_limit = limit.clamp(1, 500);
    let mut tx = pool.begin().await?;
    let (next_alloc, min_retained_seq, last_reset_seq): (i64, i64, i64) = sqlx::query_as(
        "SELECT next_seq, min_retained_seq, last_reset_seq FROM change_journal_meta WHERE id = 1",
    )
    .fetch_one(&mut *tx)
    .await?;
    let high_watermark_seq = (next_alloc - 1).max(0);

    let needs_reset = since_seq < 0
        || since_seq > high_watermark_seq
        || (last_reset_seq > 0 && since_seq < last_reset_seq)
        || (min_retained_seq > 1 && since_seq + 1 < min_retained_seq);

    if needs_reset {
        tx.commit().await?;
        return Ok(JournalDeltaPage {
            status: JournalDeltaStatus::ResetRequired,
            entries: Vec::new(),
            next_seq: high_watermark_seq,
            high_watermark_seq,
            last_reset_seq,
            min_retained_seq,
        });
    }

    let rows = sqlx::query(
        "SELECT seq, id, entity_type, entity_id, action, diff_json, created_at
         FROM change_journal
         WHERE seq > ?
         ORDER BY seq ASC
         LIMIT ?",
    )
    .bind(since_seq)
    .bind(page_limit + 1)
    .fetch_all(&mut *tx)
    .await?;
    tx.commit().await?;

    let mut entries: Vec<JournalEntry> = rows
        .iter()
        .map(|r| JournalEntry {
            seq: r.get("seq"),
            id: r.get("id"),
            entity_type: r.get("entity_type"),
            entity_id: r.get("entity_id"),
            action: r.get("action"),
            diff_json: r.get("diff_json"),
            created_at: r.get("created_at"),
        })
        .collect();

    let has_more = (entries.len() as i64) > page_limit;
    if has_more {
        entries.truncate(page_limit as usize);
    }
    let next_seq = entries.last().map(|e| e.seq).unwrap_or(since_seq);
    let status = if has_more {
        JournalDeltaStatus::Continuation
    } else {
        JournalDeltaStatus::NoMore
    };

    Ok(JournalDeltaPage {
        status,
        entries,
        next_seq,
        high_watermark_seq,
        last_reset_seq,
        min_retained_seq,
    })
}

/// TC02: Retention pruner that preserves high-watermark and advances `min_retained_seq`
/// atomically so older cursors receive `ResetRequired` instead of silent gaps.
pub async fn prune_change_journal_before(
    pool: &SqlitePool,
    retain_from_seq: i64,
) -> Result<u64, DbError> {
    let mut tx = pool.begin_with("BEGIN IMMEDIATE").await?;
    let res = sqlx::query("DELETE FROM change_journal WHERE seq < ?")
        .bind(retain_from_seq)
        .execute(&mut *tx)
        .await?;
    let now = Utc::now().to_rfc3339();
    sqlx::query(
        "UPDATE change_journal_meta
         SET min_retained_seq = MAX(min_retained_seq, ?1), updated_at = ?2
         WHERE id = 1",
    )
    .bind(retain_from_seq)
    .bind(&now)
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(res.rows_affected())
}

pub async fn check_mount_health(paths: &[std::path::PathBuf]) -> Vec<(String, String, String)> {
    let mut results = Vec::new();
    for p in paths {
        let path_str = p.display().to_string();
        if p.exists() {
            results.push((path_str, "online".to_string(), String::new()));
        } else {
            results.push((
                path_str,
                "unavailable".to_string(),
                "path does not exist".to_string(),
            ));
        }
    }
    results
}

pub async fn update_mount_state(
    pool: &SqlitePool,
    path: &str,
    state: &str,
    error: &str,
) -> Result<(), DbError> {
    update_mount_state_with_device(pool, path, state, error, None).await
}

pub async fn update_mount_state_with_device(
    pool: &SqlitePool,
    path: &str,
    state: &str,
    error: &str,
    device_id: Option<u64>,
) -> Result<(), DbError> {
    let now = Utc::now().to_rfc3339();
    sqlx::query(
        "INSERT INTO mount_guard (path, state, last_checked, last_online, error_message, device_id)
         VALUES (?, ?, ?, ?, ?, ?)
         ON CONFLICT(path) DO UPDATE SET
            state = excluded.state,
            last_checked = excluded.last_checked,
            last_online = CASE WHEN excluded.state = 'online' THEN excluded.last_checked ELSE mount_guard.last_online END,
            error_message = excluded.error_message,
            device_id = CASE
               WHEN excluded.state = 'online' AND excluded.device_id IS NOT NULL THEN excluded.device_id
               ELSE mount_guard.device_id
            END
"
    )
    .bind(path)
    .bind(state)
    .bind(&now)
    .bind(&now)
    .bind(error)
    .bind(device_id.map(|d| d as i64))
    .execute(pool)
    .await?;
    Ok(())
}

pub async fn get_mount_device_id(pool: &SqlitePool, path: &str) -> Result<Option<u64>, DbError> {
    let row = sqlx::query("SELECT device_id FROM mount_guard WHERE path = ?")
        .bind(path)
        .fetch_optional(pool)
        .await?;
    Ok(row
        .and_then(|r| r.try_get::<Option<i64>, _>("device_id").ok().flatten())
        .map(|v| v as u64))
}

pub async fn get_mount_states(
    pool: &SqlitePool,
) -> Result<Vec<(String, String, String, Option<String>, String)>, DbError> {
    let rows = sqlx::query(
        "SELECT path, state, last_checked, last_online, error_message FROM mount_guard ORDER BY path"
    )
        .fetch_all(pool)
        .await?;
    let states: Result<Vec<_>, _> = rows
        .iter()
        .map(|r| -> Result<_, DbError> {
            let p: &str = r.try_get("path")?;
            let s: &str = r.try_get("state")?;
            let lc: &str = r.try_get("last_checked")?;
            let lo: Option<&str> = r.try_get("last_online").ok();
            let err: &str = r.try_get("error_message").unwrap_or("");
            Ok((
                p.to_string(),
                s.to_string(),
                lc.to_string(),
                lo.map(|x| x.to_string()),
                err.to_string(),
            ))
        })
        .collect();
    states
}
