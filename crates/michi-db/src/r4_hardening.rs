//! K22-R4 Hardening Primitives (Migration 060):
//! - Durable AirCat Push publish intent journal V2 with pre-recorded temp/candidate paths,
//!   attempt sequence, cursor-paginated recovery (>200 rows), quarantine, and safe expiry/cancel.
//! - True O(log N) keyset seek pagination indexes (`VIRTUAL` non-null sort columns + composite
//!   B-Tree indexes) and single-snapshot atomic revision + page queries for tracks & albums.

use chrono::Utc;
use michi_core::Track;
use serde::{Deserialize, Serialize};
use sqlx::{Row, SqlitePool};

use crate::{row_to_track, DbError, IndexedAlbumRecord};

// ── Migration 060 (Strictly Additive — Never Modifies Migrations 001..059) ───

pub(crate) async fn migration_060(
    tx: &mut sqlx::Transaction<'_, sqlx::Sqlite>,
) -> Result<(), DbError> {
    // 1. AirCat Push Journal V2 columns (R4-A02 / R4-A03)
    for (col, ddl) in [
        (
            "candidate_rel_path",
            "ALTER TABLE aircat_push_journal ADD COLUMN candidate_rel_path TEXT",
        ),
        (
            "temp_rel_path",
            "ALTER TABLE aircat_push_journal ADD COLUMN temp_rel_path TEXT",
        ),
        (
            "attempt_seq",
            "ALTER TABLE aircat_push_journal ADD COLUMN attempt_seq INTEGER NOT NULL DEFAULT 0",
        ),
        (
            "device_inode",
            "ALTER TABLE aircat_push_journal ADD COLUMN device_inode TEXT",
        ),
        (
            "quarantine_reason",
            "ALTER TABLE aircat_push_journal ADD COLUMN quarantine_reason TEXT",
        ),
    ] {
        let exists: i64 = sqlx::query_scalar(
            "SELECT COUNT(*) FROM pragma_table_info('aircat_push_journal') WHERE name = ?",
        )
        .bind(col)
        .fetch_one(&mut **tx)
        .await?;
        if exists == 0 {
            sqlx::query(ddl).execute(&mut **tx).await?;
        }
    }

    sqlx::query(
        "CREATE INDEX IF NOT EXISTS idx_aircat_push_journal_cursor
         ON aircat_push_journal(phase, session_id)",
    )
    .execute(&mut **tx)
    .await?;

    // 2. True O(log N) Keyset Seek VIRTUAL Sort Columns & Composite Indexes (R4-B01)
    for (col, ddl) in [
        (
            "sort_artist",
            "ALTER TABLE tracks ADD COLUMN sort_artist TEXT GENERATED ALWAYS AS (COALESCE(artist, '')) VIRTUAL",
        ),
        (
            "sort_album",
            "ALTER TABLE tracks ADD COLUMN sort_album TEXT GENERATED ALWAYS AS (COALESCE(album, '')) VIRTUAL",
        ),
        (
            "sort_disc",
            "ALTER TABLE tracks ADD COLUMN sort_disc INTEGER GENERATED ALWAYS AS (COALESCE(disc_number, 0)) VIRTUAL",
        ),
        (
            "sort_track",
            "ALTER TABLE tracks ADD COLUMN sort_track INTEGER GENERATED ALWAYS AS (COALESCE(track_number, 0)) VIRTUAL",
        ),
        (
            "sort_title",
            "ALTER TABLE tracks ADD COLUMN sort_title TEXT GENERATED ALWAYS AS (COALESCE(title, '')) VIRTUAL",
        ),
    ] {
        let exists: i64 = sqlx::query_scalar(
            "SELECT COUNT(*) FROM pragma_table_xinfo('tracks') WHERE name = ?",
        )
        .bind(col)
        .fetch_one(&mut **tx)
        .await?;
        if exists == 0 {
            sqlx::query(ddl).execute(&mut **tx).await?;
        }
    }

    sqlx::query(
        "CREATE INDEX IF NOT EXISTS idx_tracks_keyset_r4
         ON tracks(sort_artist, sort_album, sort_disc, sort_track, sort_title, id)",
    )
    .execute(&mut **tx)
    .await?;

    sqlx::query(
        "CREATE INDEX IF NOT EXISTS idx_tracks_album_keyset_r4
         ON tracks(album_id, sort_disc, sort_track, sort_title, id)",
    )
    .execute(&mut **tx)
    .await?;

    for (col, ddl) in [
        (
            "sort_title",
            "ALTER TABLE catalog_albums ADD COLUMN sort_title TEXT GENERATED ALWAYS AS (LOWER(title)) VIRTUAL",
        ),
        (
            "sort_artist",
            "ALTER TABLE catalog_albums ADD COLUMN sort_artist TEXT GENERATED ALWAYS AS (LOWER(artist)) VIRTUAL",
        ),
    ] {
        let exists: i64 = sqlx::query_scalar(
            "SELECT COUNT(*) FROM pragma_table_xinfo('catalog_albums') WHERE name = ?",
        )
        .bind(col)
        .fetch_one(&mut **tx)
        .await?;
        if exists == 0 {
            sqlx::query(ddl).execute(&mut **tx).await?;
        }
    }

    sqlx::query(
        "CREATE INDEX IF NOT EXISTS idx_catalog_albums_keyset_r4
         ON catalog_albums(sort_title, sort_artist, album_id)",
    )
    .execute(&mut **tx)
    .await?;

    Ok(())
}

// ── R4-A02 / R4-A03: Durable AirCat Push Journal V2 & Safe Expiry/Cancel ────

pub const UNRESOLVED_AIRCAT_JOURNAL_PHASES: &[&str] = &[
    "INTENT",
    "INTENT_RESERVED",
    "TEMP_SYNCED",
    "PUBLISH_INTENT",
    "FILE_VISIBLE",
    "PUBLISHED_FILE",
    "INDEX_PENDING",
];

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AirCatPushJournalV2 {
    pub session_id: String,
    pub destination_root_id: String,
    pub staging_path: String,
    pub temp_dest_path: Option<String>,
    pub final_dest_path: Option<String>,
    pub candidate_rel_path: Option<String>,
    pub temp_rel_path: Option<String>,
    pub attempt_seq: i64,
    pub device_inode: Option<String>,
    pub quarantine_reason: Option<String>,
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

fn row_to_journal_v2(r: &sqlx::sqlite::SqliteRow) -> AirCatPushJournalV2 {
    AirCatPushJournalV2 {
        session_id: r.get("session_id"),
        destination_root_id: r.get("destination_root_id"),
        staging_path: r.get("staging_path"),
        temp_dest_path: r.get("temp_dest_path"),
        final_dest_path: r.get("final_dest_path"),
        candidate_rel_path: r.get("candidate_rel_path"),
        temp_rel_path: r.get("temp_rel_path"),
        attempt_seq: r.get("attempt_seq"),
        device_inode: r.get("device_inode"),
        quarantine_reason: r.get("quarantine_reason"),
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
    }
}

pub async fn upsert_aircat_push_journal_v2(
    pool: &SqlitePool,
    rec: &AirCatPushJournalV2,
) -> Result<(), DbError> {
    let now = Utc::now().to_rfc3339();
    let mut tx = pool.begin_with("BEGIN IMMEDIATE").await?;
    sqlx::query(
        "INSERT INTO aircat_push_journal (
            session_id, destination_root_id, staging_path, temp_dest_path, final_dest_path,
            candidate_rel_path, temp_rel_path, attempt_seq, device_inode, quarantine_reason,
            expected_sha256, expected_size_bytes, owner_principal_id, grant_revision,
            phase, track_id, error_code, error_message, created_at, updated_at
         ) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)
         ON CONFLICT(session_id) DO UPDATE SET
            destination_root_id = excluded.destination_root_id,
            staging_path = excluded.staging_path,
            temp_dest_path = excluded.temp_dest_path,
            final_dest_path = excluded.final_dest_path,
            candidate_rel_path = excluded.candidate_rel_path,
            temp_rel_path = excluded.temp_rel_path,
            attempt_seq = excluded.attempt_seq,
            device_inode = excluded.device_inode,
            quarantine_reason = excluded.quarantine_reason,
            grant_revision = excluded.grant_revision,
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
    .bind(&rec.candidate_rel_path)
    .bind(&rec.temp_rel_path)
    .bind(rec.attempt_seq)
    .bind(&rec.device_inode)
    .bind(&rec.quarantine_reason)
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
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(())
}

pub async fn get_aircat_push_journal_v2(
    pool: &SqlitePool,
    session_id: &str,
) -> Result<Option<AirCatPushJournalV2>, DbError> {
    let row = sqlx::query(
        "SELECT session_id, destination_root_id, staging_path, temp_dest_path, final_dest_path,
                candidate_rel_path, temp_rel_path, attempt_seq, device_inode, quarantine_reason,
                expected_sha256, expected_size_bytes, owner_principal_id, grant_revision,
                phase, track_id, error_code, error_message, created_at, updated_at
         FROM aircat_push_journal WHERE session_id = ?",
    )
    .bind(session_id)
    .fetch_optional(pool)
    .await?;
    Ok(row.as_ref().map(row_to_journal_v2))
}

/// Cursor-paginated scan of unresolved AirCat Push journals so >200 pending journals never starve.
pub async fn list_incomplete_aircat_push_journals_cursor(
    pool: &SqlitePool,
    after_session_id: Option<&str>,
    limit: i64,
) -> Result<Vec<AirCatPushJournalV2>, DbError> {
    let cap = limit.clamp(1, 200);
    let rows = if let Some(after_sid) = after_session_id {
        sqlx::query(
            "SELECT session_id, destination_root_id, staging_path, temp_dest_path, final_dest_path,
                    candidate_rel_path, temp_rel_path, attempt_seq, device_inode, quarantine_reason,
                    expected_sha256, expected_size_bytes, owner_principal_id, grant_revision,
                    phase, track_id, error_code, error_message, created_at, updated_at
             FROM aircat_push_journal
             WHERE phase IN (
                'INTENT', 'INTENT_RESERVED', 'TEMP_SYNCED', 'PUBLISH_INTENT',
                'FILE_VISIBLE', 'PUBLISHED_FILE', 'INDEX_PENDING'
             )
               AND session_id > ?
             ORDER BY session_id ASC
             LIMIT ?",
        )
        .bind(after_sid)
        .bind(cap)
        .fetch_all(pool)
        .await?
    } else {
        sqlx::query(
            "SELECT session_id, destination_root_id, staging_path, temp_dest_path, final_dest_path,
                    candidate_rel_path, temp_rel_path, attempt_seq, device_inode, quarantine_reason,
                    expected_sha256, expected_size_bytes, owner_principal_id, grant_revision,
                    phase, track_id, error_code, error_message, created_at, updated_at
             FROM aircat_push_journal
             WHERE phase IN (
                'INTENT', 'INTENT_RESERVED', 'TEMP_SYNCED', 'PUBLISH_INTENT',
                'FILE_VISIBLE', 'PUBLISHED_FILE', 'INDEX_PENDING'
             )
             ORDER BY session_id ASC
             LIMIT ?",
        )
        .bind(cap)
        .fetch_all(pool)
        .await?
    };
    Ok(rows.iter().map(row_to_journal_v2).collect())
}

/// Quarantines a corrupt or unrecoverable journal row without touching any published file on disk.
pub async fn quarantine_aircat_push_journal(
    pool: &SqlitePool,
    session_id: &str,
    reason: &str,
) -> Result<(), DbError> {
    let now = Utc::now().to_rfc3339();
    let mut tx = pool.begin_with("BEGIN IMMEDIATE").await?;
    sqlx::query(
        "UPDATE aircat_push_journal
         SET phase = 'QUARANTINED',
             quarantine_reason = ?,
             error_code = 'JOURNAL_QUARANTINED',
             error_message = ?,
             updated_at = ?
         WHERE session_id = ?",
    )
    .bind(reason)
    .bind(reason)
    .bind(&now)
    .bind(session_id)
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(())
}

/// Safely expires ONLY overdue pre-commit sessions that do NOT hold any unresolved publish journal.
/// Protects `VERIFIED`, `COMMITTING`, `IMPORT_PENDING`, `PUBLISHED`, and any session with an active
/// journal row from premature expiration or staging deletion (R4-A03).
pub async fn mark_expired_aircat_push_sessions_safe(
    pool: &SqlitePool,
) -> Result<Vec<String>, DbError> {
    let now = Utc::now().to_rfc3339();
    let mut tx = pool.begin_with("BEGIN IMMEDIATE").await?;
    let expired: Vec<String> = sqlx::query_scalar(
        "SELECT s.session_id
         FROM aircat_push_sessions s
         WHERE s.state IN ('PROPOSED', 'ADMITTED', 'RECEIVING')
           AND s.expires_at <= ?
           AND NOT EXISTS (
               SELECT 1 FROM aircat_push_journal j
               WHERE j.session_id = s.session_id
                 AND j.phase IN (
                     'INTENT', 'INTENT_RESERVED', 'TEMP_SYNCED', 'PUBLISH_INTENT',
                     'FILE_VISIBLE', 'PUBLISHED_FILE', 'INDEX_PENDING'
                 )
           )",
    )
    .bind(&now)
    .fetch_all(&mut *tx)
    .await?;

    for sid in &expired {
        sqlx::query(
            "UPDATE aircat_push_sessions
             SET state = 'EXPIRED',
                 error_code = 'SESSION_EXPIRED',
                 error_message = 'push session expired',
                 updated_at = ?
             WHERE session_id = ?
               AND state IN ('PROPOSED', 'ADMITTED', 'RECEIVING')",
        )
        .bind(&now)
        .bind(sid)
        .execute(&mut *tx)
        .await?;
    }
    tx.commit().await?;
    Ok(expired)
}

/// Atomically cancels a push session inside `BEGIN IMMEDIATE` ONLY if it has NO unresolved
/// publish journal and is not `COMMITTING`/`PUBLISHED`. Callers MUST delete staging ONLY if this
/// returns `Ok(true)` (R4-A03).
pub async fn cancel_aircat_push_session_atomic(
    pool: &SqlitePool,
    session_id: &str,
) -> Result<bool, DbError> {
    let now = Utc::now().to_rfc3339();
    let mut tx = pool.begin_with("BEGIN IMMEDIATE").await?;

    let unresolved_journal: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM aircat_push_journal
         WHERE session_id = ?
           AND phase IN (
               'INTENT', 'INTENT_RESERVED', 'TEMP_SYNCED', 'PUBLISH_INTENT',
               'FILE_VISIBLE', 'PUBLISHED_FILE', 'INDEX_PENDING'
           )",
    )
    .bind(session_id)
    .fetch_one(&mut *tx)
    .await?;

    if unresolved_journal > 0 {
        tx.rollback().await?;
        return Ok(false);
    }

    let res = sqlx::query(
        "UPDATE aircat_push_sessions
         SET state = 'CANCELLED',
             received_bytes = 0,
             computed_sha256 = NULL,
             error_code = 'CANCELLED_BY_CALLER',
             error_message = 'cancelled by session owner',
             updated_at = ?
         WHERE session_id = ?
           AND state IN ('PROPOSED', 'ADMITTED', 'RECEIVING', 'VERIFIED', 'IMPORT_PENDING', 'FAILED', 'EXPIRED')",
    )
    .bind(&now)
    .bind(session_id)
    .execute(&mut *tx)
    .await?;

    tx.commit().await?;
    Ok(res.rows_affected() == 1)
}

// ── R4-B01 / R4-B02: True Keyset Seek + Single-Snapshot Atomic Revision ──────

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct TrackKeysetCursor {
    pub sort_artist: String,
    pub sort_album: String,
    pub sort_disc: i64,
    pub sort_track: i64,
    pub sort_title: String,
    pub id: String,
}

impl TrackKeysetCursor {
    pub fn from_track(t: &Track) -> Self {
        Self {
            sort_artist: t.artist.clone().unwrap_or_default(),
            sort_album: t.album.clone().unwrap_or_default(),
            sort_disc: t.disc_number.map(i64::from).unwrap_or(0),
            sort_track: t.track_number.map(i64::from).unwrap_or(0),
            sort_title: t.title.clone().unwrap_or_default(),
            id: t.id.to_string(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct AlbumKeysetCursor {
    pub sort_title: String,
    pub sort_artist: String,
    pub album_id: String,
}

impl AlbumKeysetCursor {
    pub fn from_album(a: &IndexedAlbumRecord) -> Self {
        Self {
            sort_title: a.title.to_lowercase(),
            sort_artist: a.artist.to_lowercase(),
            album_id: a.album_id.clone(),
        }
    }
}

#[derive(Debug)]
pub enum TracksKeysetSnapshotOutcome {
    Ok {
        tracks: Vec<Track>,
        total: i64,
        catalog_revision: String,
        has_more: bool,
        next_keyset: Option<TrackKeysetCursor>,
    },
    StaleCursor {
        expected_revision: String,
        actual_revision: String,
    },
}

/// Executes revision verification + total count + O(log N) B-Tree keyset seek inside ONE single
/// SQLite `BEGIN DEFERRED` read transaction (R4-B01 + R4-B02).
pub async fn get_catalog_tracks_keyset_snapshot(
    pool: &SqlitePool,
    expected_revision: Option<&str>,
    after: Option<&TrackKeysetCursor>,
    limit: i64,
) -> Result<TracksKeysetSnapshotOutcome, DbError> {
    let page_limit = limit.clamp(1, 500);
    let fetch_limit = page_limit + 1;

    let mut tx = pool.begin().await?;
    let total: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM tracks")
        .fetch_one(&mut *tx)
        .await?;
    let seq: i64 = sqlx::query_scalar("SELECT catalog_seq FROM catalog_meta WHERE id = 1")
        .fetch_optional(&mut *tx)
        .await?
        .unwrap_or(0);
    let catalog_revision = format!("cat-seq-{seq}-n-{total}");

    if let Some(exp_rev) = expected_revision {
        if exp_rev != catalog_revision {
            tx.commit().await?;
            return Ok(TracksKeysetSnapshotOutcome::StaleCursor {
                expected_revision: exp_rev.to_string(),
                actual_revision: catalog_revision,
            });
        }
    }

    let rows = if let Some(k) = after {
        sqlx::query(
            "SELECT id, title, artist, album, album_artist, duration_ms, file_path, format,
                    sample_rate, bit_depth, channels, artwork_id, genre, year, track_number,
                    disc_number, content_hash, starred, rating, starred_at,
                    replaygain_track_gain, replaygain_track_peak, created_at, updated_at
             FROM tracks
             WHERE (sort_artist, sort_album, sort_disc, sort_track, sort_title, id) > (?, ?, ?, ?, ?, ?)
             ORDER BY sort_artist ASC, sort_album ASC, sort_disc ASC, sort_track ASC, sort_title ASC, id ASC
             LIMIT ?",
        )
        .bind(&k.sort_artist)
        .bind(&k.sort_album)
        .bind(k.sort_disc)
        .bind(k.sort_track)
        .bind(&k.sort_title)
        .bind(&k.id)
        .bind(fetch_limit)
        .fetch_all(&mut *tx)
        .await?
    } else {
        sqlx::query(
            "SELECT id, title, artist, album, album_artist, duration_ms, file_path, format,
                    sample_rate, bit_depth, channels, artwork_id, genre, year, track_number,
                    disc_number, content_hash, starred, rating, starred_at,
                    replaygain_track_gain, replaygain_track_peak, created_at, updated_at
             FROM tracks
             ORDER BY sort_artist ASC, sort_album ASC, sort_disc ASC, sort_track ASC, sort_title ASC, id ASC
             LIMIT ?",
        )
        .bind(fetch_limit)
        .fetch_all(&mut *tx)
        .await?
    };
    tx.commit().await?;

    let mut tracks: Vec<Track> = rows.iter().map(row_to_track).collect();
    let has_more = (tracks.len() as i64) > page_limit;
    if has_more {
        tracks.truncate(page_limit as usize);
    }
    let next_keyset = if has_more {
        tracks.last().map(TrackKeysetCursor::from_track)
    } else {
        None
    };

    Ok(TracksKeysetSnapshotOutcome::Ok {
        tracks,
        total,
        catalog_revision,
        has_more,
        next_keyset,
    })
}

/// TC02: True keyset seek search inside a single read transaction (ZERO SQL `OFFSET`).
/// Uses the exact R4 6-column deterministic sort key `(sort_artist, sort_album, sort_disc, sort_track, sort_title, id)`.
pub async fn search_tracks_keyset_snapshot(
    pool: &SqlitePool,
    q: &str,
    limit: i64,
    after: Option<&TrackKeysetCursor>,
    expected_revision: Option<&str>,
) -> Result<TracksKeysetSnapshotOutcome, DbError> {
    let page_limit = limit.clamp(1, 500);
    let fetch_limit = page_limit + 1;
    let pattern = format!("%{}%", q.trim());

    let mut tx = pool.begin().await?;
    let total_all: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM tracks")
        .fetch_one(&mut *tx)
        .await?;
    let seq: i64 = sqlx::query_scalar("SELECT catalog_seq FROM catalog_meta WHERE id = 1")
        .fetch_optional(&mut *tx)
        .await?
        .unwrap_or(0);
    let catalog_revision = format!("cat-seq-{seq}-n-{total_all}");

    if let Some(exp_rev) = expected_revision {
        if exp_rev != catalog_revision {
            tx.commit().await?;
            return Ok(TracksKeysetSnapshotOutcome::StaleCursor {
                expected_revision: exp_rev.to_string(),
                actual_revision: catalog_revision,
            });
        }
    }

    let matched_total: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM tracks
         WHERE title LIKE ?1 COLLATE NOCASE
            OR artist LIKE ?1 COLLATE NOCASE
            OR album LIKE ?1 COLLATE NOCASE
            OR album_artist LIKE ?1 COLLATE NOCASE",
    )
    .bind(&pattern)
    .fetch_one(&mut *tx)
    .await?;

    let rows = if let Some(k) = after {
        sqlx::query(
            "SELECT id, title, artist, album, album_artist, duration_ms, file_path, format,
                    sample_rate, bit_depth, channels, artwork_id, genre, year, track_number,
                    disc_number, content_hash, starred, rating, starred_at,
                    replaygain_track_gain, replaygain_track_peak, created_at, updated_at
             FROM tracks
             WHERE (title LIKE ?1 COLLATE NOCASE
                    OR artist LIKE ?1 COLLATE NOCASE
                    OR album LIKE ?1 COLLATE NOCASE
                    OR album_artist LIKE ?1 COLLATE NOCASE)
               AND (sort_artist, sort_album, sort_disc, sort_track, sort_title, id) > (?2, ?3, ?4, ?5, ?6, ?7)
             ORDER BY sort_artist ASC, sort_album ASC, sort_disc ASC, sort_track ASC, sort_title ASC, id ASC
             LIMIT ?8",
        )
        .bind(&pattern)
        .bind(&k.sort_artist)
        .bind(&k.sort_album)
        .bind(k.sort_disc)
        .bind(k.sort_track)
        .bind(&k.sort_title)
        .bind(&k.id)
        .bind(fetch_limit)
        .fetch_all(&mut *tx)
        .await?
    } else {
        sqlx::query(
            "SELECT id, title, artist, album, album_artist, duration_ms, file_path, format,
                    sample_rate, bit_depth, channels, artwork_id, genre, year, track_number,
                    disc_number, content_hash, starred, rating, starred_at,
                    replaygain_track_gain, replaygain_track_peak, created_at, updated_at
             FROM tracks
             WHERE title LIKE ?1 COLLATE NOCASE
                OR artist LIKE ?1 COLLATE NOCASE
                OR album LIKE ?1 COLLATE NOCASE
                OR album_artist LIKE ?1 COLLATE NOCASE
             ORDER BY sort_artist ASC, sort_album ASC, sort_disc ASC, sort_track ASC, sort_title ASC, id ASC
             LIMIT ?2",
        )
        .bind(&pattern)
        .bind(fetch_limit)
        .fetch_all(&mut *tx)
        .await?
    };
    tx.commit().await?;

    let mut tracks: Vec<Track> = rows.iter().map(row_to_track).collect();
    let has_more = (tracks.len() as i64) > page_limit;
    if has_more {
        tracks.truncate(page_limit as usize);
    }
    let next_keyset = if has_more {
        tracks.last().map(TrackKeysetCursor::from_track)
    } else {
        None
    };

    Ok(TracksKeysetSnapshotOutcome::Ok {
        tracks,
        total: matched_total,
        catalog_revision,
        has_more,
        next_keyset,
    })
}

#[derive(Debug)]
pub enum AlbumsKeysetSnapshotOutcome {
    Ok {
        albums: Vec<IndexedAlbumRecord>,
        total: i64,
        catalog_revision: String,
        has_more: bool,
        next_keyset: Option<AlbumKeysetCursor>,
    },
    StaleCursor {
        expected_revision: String,
        actual_revision: String,
    },
}

/// Executes revision verification + total count + O(log N) keyset seek over `catalog_albums`
/// inside ONE single SQLite read transaction (R4-B01 + R4-B02).
pub async fn get_catalog_albums_keyset_snapshot(
    pool: &SqlitePool,
    q: Option<&str>,
    expected_revision: Option<&str>,
    after: Option<&AlbumKeysetCursor>,
    limit: i64,
) -> Result<AlbumsKeysetSnapshotOutcome, DbError> {
    crate::ensure_catalog_albums_indexed(pool).await?;

    let page_limit = limit.clamp(1, 200);
    let fetch_limit = page_limit + 1;

    let mut tx = pool.begin().await?;
    let seq: i64 = sqlx::query_scalar("SELECT catalog_seq FROM catalog_meta WHERE id = 1")
        .fetch_optional(&mut *tx)
        .await?
        .unwrap_or(0);
    let total_tracks: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM tracks")
        .fetch_one(&mut *tx)
        .await?;
    let catalog_revision = format!("cat-seq-{seq}-n-{total_tracks}");

    if let Some(exp_rev) = expected_revision {
        if exp_rev != catalog_revision {
            tx.commit().await?;
            return Ok(AlbumsKeysetSnapshotOutcome::StaleCursor {
                expected_revision: exp_rev.to_string(),
                actual_revision: catalog_revision,
            });
        }
    }

    let (rows, total) = if let Some(filter) = q.map(str::trim).filter(|s| !s.is_empty()) {
        let pattern = format!("%{filter}%");
        let cnt: i64 = sqlx::query_scalar(
            "SELECT COUNT(*) FROM catalog_albums
             WHERE title LIKE ?1 COLLATE NOCASE OR artist LIKE ?1 COLLATE NOCASE",
        )
        .bind(&pattern)
        .fetch_one(&mut *tx)
        .await?;

        let rs = if let Some(k) = after {
            sqlx::query(
                "SELECT album_id, legacy_alias_id, title, artist, year, genre,
                        track_count, cover_id, duration_ms, starred, rating
                 FROM catalog_albums
                 WHERE (title LIKE ?1 COLLATE NOCASE OR artist LIKE ?1 COLLATE NOCASE)
                   AND (sort_title, sort_artist, album_id) > (?2, ?3, ?4)
                 ORDER BY sort_title ASC, sort_artist ASC, album_id ASC
                 LIMIT ?5",
            )
            .bind(&pattern)
            .bind(&k.sort_title)
            .bind(&k.sort_artist)
            .bind(&k.album_id)
            .bind(fetch_limit)
            .fetch_all(&mut *tx)
            .await?
        } else {
            sqlx::query(
                "SELECT album_id, legacy_alias_id, title, artist, year, genre,
                        track_count, cover_id, duration_ms, starred, rating
                 FROM catalog_albums
                 WHERE title LIKE ?1 COLLATE NOCASE OR artist LIKE ?1 COLLATE NOCASE
                 ORDER BY sort_title ASC, sort_artist ASC, album_id ASC
                 LIMIT ?2",
            )
            .bind(&pattern)
            .bind(fetch_limit)
            .fetch_all(&mut *tx)
            .await?
        };
        (rs, cnt)
    } else {
        let cnt: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM catalog_albums")
            .fetch_one(&mut *tx)
            .await?;

        let rs = if let Some(k) = after {
            sqlx::query(
                "SELECT album_id, legacy_alias_id, title, artist, year, genre,
                        track_count, cover_id, duration_ms, starred, rating
                 FROM catalog_albums
                 WHERE (sort_title, sort_artist, album_id) > (?1, ?2, ?3)
                 ORDER BY sort_title ASC, sort_artist ASC, album_id ASC
                 LIMIT ?4",
            )
            .bind(&k.sort_title)
            .bind(&k.sort_artist)
            .bind(&k.album_id)
            .bind(fetch_limit)
            .fetch_all(&mut *tx)
            .await?
        } else {
            sqlx::query(
                "SELECT album_id, legacy_alias_id, title, artist, year, genre,
                        track_count, cover_id, duration_ms, starred, rating
                 FROM catalog_albums
                 ORDER BY sort_title ASC, sort_artist ASC, album_id ASC
                 LIMIT ?1",
            )
            .bind(fetch_limit)
            .fetch_all(&mut *tx)
            .await?
        };
        (rs, cnt)
    };
    tx.commit().await?;

    let mut albums: Vec<IndexedAlbumRecord> = rows
        .into_iter()
        .map(|row| IndexedAlbumRecord {
            album_id: row.get("album_id"),
            legacy_alias_id: row.get("legacy_alias_id"),
            title: row.get("title"),
            artist: row.get("artist"),
            year: row.get("year"),
            genre: row.get("genre"),
            track_count: row.get("track_count"),
            cover_id: row.get("cover_id"),
            duration_ms: row.get("duration_ms"),
            starred: row.get::<i64, _>("starred") != 0,
            rating: row.get("rating"),
        })
        .collect();
    let has_more = (albums.len() as i64) > page_limit;
    if has_more {
        albums.truncate(page_limit as usize);
    }
    let next_keyset = if has_more {
        albums.last().map(AlbumKeysetCursor::from_album)
    } else {
        None
    };

    Ok(AlbumsKeysetSnapshotOutcome::Ok {
        albums,
        total,
        catalog_revision,
        has_more,
        next_keyset,
    })
}

/// Returns `EXPLAIN QUERY PLAN` details for the canonical tracks keyset seek query (R4-B01).
pub async fn explain_tracks_keyset_query_plan(pool: &SqlitePool) -> Result<Vec<String>, DbError> {
    let rows = sqlx::query(
        "EXPLAIN QUERY PLAN
         SELECT id, title FROM tracks
         WHERE (sort_artist, sort_album, sort_disc, sort_track, sort_title, id) > ('A', 'B', 1, 1, 'T', '0')
         ORDER BY sort_artist ASC, sort_album ASC, sort_disc ASC, sort_track ASC, sort_title ASC, id ASC
         LIMIT 51",
    )
    .fetch_all(pool)
    .await?;
    Ok(rows.into_iter().map(|r| r.get::<String, _>(3)).collect())
}

/// Returns `EXPLAIN QUERY PLAN` details for the canonical albums keyset seek query (R4-B01).
pub async fn explain_albums_keyset_query_plan(pool: &SqlitePool) -> Result<Vec<String>, DbError> {
    let rows = sqlx::query(
        "EXPLAIN QUERY PLAN
         SELECT album_id, title FROM catalog_albums
         WHERE (sort_title, sort_artist, album_id) > ('a', 'b', 'alb2_0')
         ORDER BY sort_title ASC, sort_artist ASC, album_id ASC
         LIMIT 51",
    )
    .fetch_all(pool)
    .await?;
    Ok(rows.into_iter().map(|r| r.get::<String, _>(3)).collect())
}
