use axum::{
    extract::{Path, State},
    http::StatusCode,
    Json,
};
use chrono::Utc;
use serde::Deserialize;
use uuid::Uuid;

use crate::AppState;
use michi_core::ImportState;
use tracing::{error, warn};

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

const MAX_FILE_SIZE: u64 = 100 * 1024 * 1024;
const MAX_SESSION_SIZE: u64 = 1024 * 1024 * 1024;
const ALLOWED_AUDIO_EXTS: &[&str] = &["mp3", "flac", "ogg", "opus", "aac", "m4a", "wav"];

#[derive(Debug, Deserialize)]
pub struct ImportSessionRequest {
    pub total_tracks: u32,
    pub total_playlists: u32,
}

#[derive(Debug, Deserialize)]
pub struct ImportUploadBody {
    pub filename: String,
    pub hash: Option<String>,
    pub data: String,
}

use std::collections::HashMap;
use std::sync::Arc;
use tokio::sync::RwLock;

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct ImportFile {
    pub local_track_id: Option<Uuid>,
    pub filename: String,
    pub safe_name: String,
    pub staging_filename: String,
    pub checksum: String,
    pub size_bytes: u64,
    pub remote_track_id: Uuid,
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct ImportSessionState {
    pub session_id: Uuid,
    pub total_tracks: u32,
    pub total_playlists: u32,
    pub imported_tracks: u32,
    pub total_size_bytes: u64,
    pub device_id: Uuid,
    pub seen_hashes: Vec<String>,
    pub files: Vec<ImportFile>,
}

impl ImportSessionState {
    pub async fn save_manifest(&self, session_dir: &std::path::Path) -> Result<(), std::io::Error> {
        let manifest_path = session_dir.join("manifest.json");
        let tmp_path = session_dir.join("manifest.json.tmp");
        let data = serde_json::to_string_pretty(self)
            .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))?;

        // 1. Write temp file and fsync it
        {
            use tokio::io::AsyncWriteExt;
            let mut file = tokio::fs::File::create(&tmp_path).await?;
            file.write_all(data.as_bytes()).await?;
            file.sync_all().await?;
        }

        // 2. Atomic rename
        tokio::fs::rename(&tmp_path, &manifest_path).await?;

        // 3. Fsync parent directory to ensure metadata durability
        if let Ok(dir_file) = std::fs::File::open(session_dir) {
            let _ = dir_file.sync_all();
        }

        Ok(())
    }

    pub async fn load_manifest(session_dir: &std::path::Path) -> Option<Self> {
        let manifest_path = session_dir.join("manifest.json");
        if let Ok(data) = tokio::fs::read_to_string(&manifest_path).await {
            serde_json::from_str(&data).ok()
        } else {
            None
        }
    }
}

pub async fn get_or_recover_session(
    session_id: &Uuid,
    music_paths: &[std::path::PathBuf],
    cache_path: &std::path::Path,
) -> Option<ImportSessionState> {
    {
        let sessions = IMPORT_SESSIONS.read().await;
        if let Some(s) = sessions.get(session_id) {
            return Some(s.clone());
        }
    }
    let session_dir = get_session_dir(music_paths, cache_path, session_id);
    if let Some(recovered) = ImportSessionState::load_manifest(&session_dir).await {
        let mut sessions = IMPORT_SESSIONS.write().await;
        sessions.insert(*session_id, recovered.clone());
        return Some(recovered);
    }
    None
}

use lazy_static::lazy_static;

const MAX_IMPORT_SESSIONS: usize = 100;

lazy_static! {
    static ref IMPORT_SESSIONS: Arc<RwLock<HashMap<Uuid, ImportSessionState>>> =
        Arc::new(RwLock::new(HashMap::new()));
    static ref SESSION_LOCKS: Arc<RwLock<HashMap<Uuid, Arc<tokio::sync::Mutex<bool>>>>> =
        Arc::new(RwLock::new(HashMap::new()));
}

pub async fn get_session_lock(session_id: &Uuid) -> Arc<tokio::sync::Mutex<bool>> {
    let mut locks = SESSION_LOCKS.write().await;
    locks
        .entry(*session_id)
        .or_insert_with(|| Arc::new(tokio::sync::Mutex::new(false)))
        .clone()
}

pub async fn remove_session_lock(session_id: &Uuid) {
    let mut locks = SESSION_LOCKS.write().await;
    locks.remove(session_id);
}

pub async fn clear_import_sessions_for_test() {
    IMPORT_SESSIONS.write().await.clear();
    SESSION_LOCKS.write().await.clear();
}

fn sanitize_filename(filename: &str) -> String {
    let name = std::path::Path::new(filename)
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("unknown");
    name.chars()
        .map(|c| {
            if c.is_alphanumeric() || c == '.' || c == '-' || c == '_' {
                c
            } else {
                '_'
            }
        })
        .collect()
}

fn compute_sha256(data: &[u8]) -> String {
    use sha2::{Digest, Sha256};
    let mut hasher = Sha256::new();
    hasher.update(data);
    hex::encode(hasher.finalize())
}

fn is_allowed_extension(filename: &str) -> bool {
    std::path::Path::new(filename)
        .extension()
        .and_then(|e| e.to_str())
        .map(|e| ALLOWED_AUDIO_EXTS.contains(&e.to_lowercase().as_str()))
        .unwrap_or(false)
}

pub(crate) fn get_staging_dir(
    _music_paths: &[std::path::PathBuf],
    cache_path: &std::path::Path,
) -> std::path::PathBuf {
    cache_path.join("import_staging")
}

fn get_session_dir(
    music_paths: &[std::path::PathBuf],
    cache_path: &std::path::Path,
    session_id: &Uuid,
) -> std::path::PathBuf {
    get_staging_dir(music_paths, cache_path).join(session_id.to_string())
}

async fn cleanup_session_dir(path: &std::path::Path) {
    if path.exists() {
        let _ = tokio::fs::remove_dir_all(path).await;
    }
}

pub async fn import_session_handler(
    State(state): State<AppState>,
    Json(body): Json<ImportSessionRequest>,
) -> Result<Json<serde_json::Value>, (StatusCode, Json<serde_json::Value>)> {
    let session_id = Uuid::new_v4();
    let expires_at = Utc::now() + chrono::Duration::hours(1);
    let device_id = Uuid::nil();

    if body.total_tracks == 0 && body.total_playlists == 0 {
        return Err(v1_error(
            StatusCode::BAD_REQUEST,
            "INVALID_REQUEST",
            "total_tracks or total_playlists must be > 0",
        ));
    }
    if body.total_tracks > 10000 {
        return Err(v1_error(
            StatusCode::BAD_REQUEST,
            "TOO_MANY_TRACKS",
            "max 10000 tracks per session",
        ));
    }

    {
        let sessions = IMPORT_SESSIONS.read().await;
        if sessions.len() >= MAX_IMPORT_SESSIONS {
            return Err(v1_error(
                StatusCode::TOO_MANY_REQUESTS,
                "TOO_MANY_SESSIONS",
                "Too many active import sessions. Complete or cancel existing sessions first.",
            ));
        }
    }

    let db_session = michi_core::ImportSessionDb {
        session_id,
        device_id,
        total_tracks: body.total_tracks,
        total_playlists: body.total_playlists,
        imported_tracks: 0,
        imported_playlists: 0,
        total_size_bytes: 0,
        status: "created".into(),
        expires_at: expires_at.to_rfc3339(),
        created_at: Utc::now().to_rfc3339(),
    };

    michi_db::create_import_session(&state.db, &db_session)
        .await
        .map_err(|e| {
            v1_error(
                StatusCode::INTERNAL_SERVER_ERROR,
                "DATABASE_ERROR",
                &e.to_string(),
            )
        })?;
    michi_db::set_import_session_status(&state.db, &session_id, &ImportState::Created, None)
        .await
        .map_err(|e| {
            error!(session_id = %session_id, error = %e, "failed to set import session status created in DB");
            v1_error(
                StatusCode::INTERNAL_SERVER_ERROR,
                "DATABASE_ERROR",
                &format!("failed to initialize session status in database: {e}"),
            )
        })?;

    let session_dir = get_session_dir(
        &state.config.music_paths,
        &state.config.cache_path,
        &session_id,
    );
    tokio::fs::create_dir_all(&session_dir).await.map_err(|e| {
        v1_error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "IO_ERROR",
            &format!("failed to initialize session staging: {e}"),
        )
    })?;

    let session_state = ImportSessionState {
        session_id,
        total_tracks: body.total_tracks,
        total_playlists: body.total_playlists,
        imported_tracks: 0,
        total_size_bytes: 0,
        device_id,
        seen_hashes: Vec::new(),
        files: Vec::new(),
    };
    session_state
        .save_manifest(&session_dir)
        .await
        .map_err(|e| {
            v1_error(
                StatusCode::INTERNAL_SERVER_ERROR,
                "IO_ERROR",
                &format!("failed to persist initial session manifest: {e}"),
            )
        })?;

    {
        let mut sessions = IMPORT_SESSIONS.write().await;
        sessions.insert(session_id, session_state);
    }

    Ok(Json(serde_json::json!({
        "session_id": session_id, "expires_at": expires_at.to_rfc3339(),
        "max_chunk_size": 10485760, "allowed_extensions": ALLOWED_AUDIO_EXTS,
        "max_file_size": MAX_FILE_SIZE,
    })))
}

pub async fn import_upload_handler(
    State(state): State<AppState>,
    Path(session_id): Path<Uuid>,
    headers: axum::http::HeaderMap,
    Json(body): Json<ImportUploadBody>,
) -> Result<Json<serde_json::Value>, (StatusCode, Json<serde_json::Value>)> {
    use base64::Engine;

    // Acquire exclusive lock for this session to guarantee thread-safe upload & commit serialization
    let session_lock = get_session_lock(&session_id).await;
    let _session_guard = session_lock.lock().await;
    if *_session_guard {
        return Err(v1_error(
            StatusCode::GONE,
            "SESSION_CLOSED",
            "import session is already closed or terminal",
        ));
    }

    // Check durable SQLite status
    match michi_db::get_import_session_full(&state.db, &session_id).await {
        Ok(Some(db_session)) => {
            if db_session.status == "committed"
                || db_session.status == "completed"
                || db_session.status == "rolled_back"
                || db_session.status == "expired"
            {
                return Err(v1_error(
                    StatusCode::GONE,
                    "SESSION_CLOSED",
                    "import session is already closed or terminal",
                ));
            }
        }
        Ok(None) => {
            return Err(v1_error(
                StatusCode::NOT_FOUND,
                "SESSION_NOT_FOUND",
                "import session not found in database",
            ));
        }
        Err(e) => {
            error!(session_id = %session_id, error = %e, "database error checking session status");
            return Err(v1_error(
                StatusCode::INTERNAL_SERVER_ERROR,
                "DATABASE_ERROR",
                &format!("failed to verify session status from database: {e}"),
            ));
        }
    }

    let mut session_state = get_or_recover_session(
        &session_id,
        &state.config.music_paths,
        &state.config.cache_path,
    )
    .await
    .ok_or_else(|| {
        v1_error(
            StatusCode::NOT_FOUND,
            "SESSION_NOT_FOUND",
            "import session not found or expired",
        )
    })?;

    if !is_allowed_extension(&body.filename) {
        return Err(v1_error(
            StatusCode::BAD_REQUEST,
            "INVALID_EXTENSION",
            &format!(
                "extension not allowed. Accepted: {}",
                ALLOWED_AUDIO_EXTS.join(", ")
            ),
        ));
    }

    // Read X-Track-Id header if present (Player sends this)
    let local_track_id: Option<Uuid> = headers
        .get("X-Track-Id")
        .and_then(|v| v.to_str().ok())
        .and_then(|s| Uuid::parse_str(s).ok());

    // Read X-Checksum header if present
    let checksum_header = headers
        .get("X-Checksum")
        .and_then(|v| v.to_str().ok())
        .map(|s| s.to_string());

    let data = base64::engine::general_purpose::STANDARD
        .decode(&body.data)
        .map_err(|_| {
            v1_error(
                StatusCode::BAD_REQUEST,
                "INVALID_DATA",
                "invalid base64 data",
            )
        })?;

    if data.len() as u64 > MAX_FILE_SIZE {
        return Err(v1_error(
            StatusCode::BAD_REQUEST,
            "FILE_TOO_LARGE",
            &format!("file exceeds max size of {MAX_FILE_SIZE} bytes"),
        ));
    }

    let data_hash = compute_sha256(&data);

    // Prefer X-Checksum header if present, fall back to body.hash
    let expected_hash = checksum_header.as_ref().or(body.hash.as_ref());
    if let Some(hash) = expected_hash {
        if data_hash != *hash {
            return Err(v1_error(
                StatusCode::BAD_REQUEST,
                "HASH_MISMATCH",
                "SHA256 hash does not match data",
            ));
        }
    }

    // Check quota and duplicate under exclusive session lock
    if session_state.total_size_bytes + data.len() as u64 > MAX_SESSION_SIZE {
        return Err(v1_error(
            StatusCode::BAD_REQUEST,
            "SESSION_SIZE_EXCEEDED",
            &format!("session exceeds max total size of {MAX_SESSION_SIZE} bytes"),
        ));
    }
    if session_state.seen_hashes.contains(&data_hash) {
        // Reconcile absolute progress into SQLite on retry in case previous DB update failed
        michi_db::update_import_session_progress(
            &state.db,
            &session_id,
            session_state.imported_tracks,
            session_state.total_size_bytes,
        )
        .await
        .map_err(|e| {
            error!(session_id = %session_id, error = %e, "database error syncing session progress on duplicate retry");
            v1_error(
                StatusCode::INTERNAL_SERVER_ERROR,
                "DATABASE_ERROR",
                &format!("failed to sync import session progress in database: {e}"),
            )
        })?;

        return Ok(Json(serde_json::json!({
            "local_track_id": local_track_id,
            "status": "duplicate",
            "remote_track_id": null,
            "checksum": data_hash,
        })));
    }

    let ext = std::path::Path::new(&body.filename)
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_lowercase();

    let staging_filename = format!("{data_hash}.{ext}");
    let import_dir = get_session_dir(
        &state.config.music_paths,
        &state.config.cache_path,
        &session_id,
    );
    tokio::fs::create_dir_all(&import_dir).await.map_err(|e| {
        v1_error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "IO_ERROR",
            &e.to_string(),
        )
    })?;

    let file_path = import_dir.join(&staging_filename);
    if !file_path.exists() {
        use tokio::io::AsyncWriteExt;
        let mut f = tokio::fs::File::create(&file_path).await.map_err(|e| {
            v1_error(
                StatusCode::INTERNAL_SERVER_ERROR,
                "IO_ERROR",
                &e.to_string(),
            )
        })?;
        f.write_all(&data).await.map_err(|e| {
            v1_error(
                StatusCode::INTERNAL_SERVER_ERROR,
                "IO_ERROR",
                &e.to_string(),
            )
        })?;
        f.sync_all().await.map_err(|e| {
            v1_error(
                StatusCode::INTERNAL_SERVER_ERROR,
                "IO_ERROR",
                &e.to_string(),
            )
        })?;
    }

    // Resolve and atomically reserve safe_name within this session
    let mut safe_name = sanitize_filename(&body.filename);
    if session_state
        .files
        .iter()
        .any(|f| f.safe_name == safe_name && f.checksum != data_hash)
    {
        let stem = std::path::Path::new(&safe_name)
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("track")
            .to_string();
        let short_hash = &data_hash[..8.min(data_hash.len())];
        safe_name = format!("{stem}_{short_hash}.{ext}");
        let mut counter = 1;
        while session_state
            .files
            .iter()
            .any(|f| f.safe_name == safe_name && f.checksum != data_hash)
        {
            safe_name = format!("{stem}_{short_hash}_{counter}.{ext}");
            counter += 1;
        }
    }

    michi_db::set_import_session_status(&state.db, &session_id, &ImportState::Uploading, None)
        .await
        .ok();

    let final_dir = state
        .config
        .music_paths
        .first()
        .cloned()
        .unwrap_or_else(|| import_dir.clone());
    let final_path = final_dir.join(&safe_name);

    let remote_track_id = if ALLOWED_AUDIO_EXTS.contains(&ext.as_str()) {
        let tid = michi_core::track_id_from_library_path(&final_dir, &final_path);
        Some(tid)
    } else {
        None
    };

    let import_file_opt = remote_track_id.map(|r_id| ImportFile {
        local_track_id,
        filename: body.filename.clone(),
        safe_name: safe_name.clone(),
        staging_filename: staging_filename.clone(),
        checksum: data_hash.clone(),
        size_bytes: data.len() as u64,
        remote_track_id: r_id,
    });

    session_state.imported_tracks += 1;
    session_state.total_size_bytes += data.len() as u64;
    session_state.seen_hashes.push(data_hash.clone());
    if let Some(imp_file) = import_file_opt {
        session_state.files.push(imp_file);
    }

    // Persist manifest durably to disk
    session_state
        .save_manifest(&import_dir)
        .await
        .map_err(|e| {
            v1_error(
                StatusCode::INTERNAL_SERVER_ERROR,
                "IO_ERROR",
                &format!("failed to persist session manifest: {e}"),
            )
        })?;

    let total_tracks = session_state.imported_tracks;
    let total_bytes = session_state.total_size_bytes;

    {
        let mut sessions = IMPORT_SESSIONS.write().await;
        sessions.insert(session_id, session_state);
    }

    michi_db::update_import_session_progress(&state.db, &session_id, total_tracks, total_bytes)
        .await
        .map_err(|e| {
            error!(session_id = %session_id, error = %e, "database error updating session progress");
            v1_error(
                StatusCode::INTERNAL_SERVER_ERROR,
                "DATABASE_ERROR",
                &format!("failed to update import session progress in database: {e}"),
            )
        })?;

    Ok(Json(serde_json::json!({
        "local_track_id": local_track_id,
        "remote_track_id": remote_track_id,
        "status": "uploaded",
        "checksum": data_hash,
    })))
}

pub async fn import_preflight_handler(
    State(state): State<AppState>,
    Json(body): Json<michi_core::ImportPreflightRequest>,
) -> Result<Json<serde_json::Value>, (StatusCode, Json<serde_json::Value>)> {
    let mut cached_all_tracks: Option<Vec<michi_core::Track>> = None;
    let mut results: Vec<serde_json::Value> = Vec::new();
    for track in body.tracks {
        let local_track_id = track.local_track_id;
        let content_hash = track.content_hash.clone();
        let quick_hash = track.quick_hash.clone();
        let sha256_prefix = track.sha256_prefix.clone();
        let duration_ms = track.duration_ms;
        let title = track.title.clone();

        // Try exact match by full content_hash
        let exact_match = if let Some(ref h) = content_hash {
            michi_db::find_tracks_by_content_hash(&state.db, h)
                .await
                .ok()
                .and_then(|t| t.into_iter().next())
        } else {
            None
        };

        // Load catalog tracks at most ONCE per preflight batch when fallback matching is needed
        if exact_match.is_none()
            && (quick_hash.is_some()
                || sha256_prefix.is_some()
                || (title.is_some() && duration_ms.is_some()))
            && cached_all_tracks.is_none()
        {
            cached_all_tracks = Some(
                michi_db::list_tracks(&state.db)
                    .await
                    .ok()
                    .unwrap_or_default(),
            );
        }
        let all_ref = cached_all_tracks.as_deref().unwrap_or(&[]);

        // Try quick_hash (first 16 hex chars) as fallback
        let quick_match = if exact_match.is_none() {
            quick_hash.as_ref().and_then(|qh| {
                all_ref
                    .iter()
                    .find(|t| {
                        t.content_hash
                            .as_deref()
                            .map(|ch| ch.starts_with(qh))
                            .unwrap_or(false)
                    })
                    .cloned()
            })
        } else {
            None
        };

        // Try sha256_prefix as legacy fallback
        let legacy_match = if exact_match.is_none() && quick_match.is_none() {
            sha256_prefix.as_ref().and_then(|sp| {
                all_ref
                    .iter()
                    .find(|t| {
                        t.content_hash
                            .as_deref()
                            .map(|ch| ch.starts_with(sp))
                            .unwrap_or(false)
                    })
                    .cloned()
            })
        } else {
            None
        };

        // Try metadata+duration as last resort
        let metadata_match =
            if exact_match.is_none() && quick_match.is_none() && legacy_match.is_none() {
                match (title.as_ref(), duration_ms) {
                    (Some(ttl), Some(dur)) => all_ref
                        .iter()
                        .find(|t| {
                            t.title.as_deref() == Some(ttl)
                                && t.duration_ms
                                    .map(|d| (d as i64 - dur as i64).abs() < 2000)
                                    .unwrap_or(false)
                        })
                        .cloned(),
                    _ => None,
                }
            } else {
                None
            };

        // Check for partial conflict (same title, different duration)
        let conflict = if exact_match.is_none()
            && quick_match.is_none()
            && legacy_match.is_none()
            && metadata_match.is_none()
        {
            match (title.as_ref(), duration_ms) {
                (Some(ttl), Some(dur)) => all_ref
                    .iter()
                    .find(|t| {
                        t.title.as_deref() == Some(ttl)
                            && t.duration_ms
                                .map(|d| (d as i64 - dur as i64).abs() >= 2000)
                                .unwrap_or(false)
                    })
                    .cloned(),
                _ => None,
            }
        } else {
            None
        };

        let matched_track = exact_match
            .as_ref()
            .or(quick_match.as_ref())
            .or(legacy_match.as_ref())
            .or(metadata_match.as_ref());

        let (status, remote_track_id, match_type): (String, Option<Uuid>, String) =
            match matched_track {
                Some(t) if exact_match.is_some() => {
                    ("already_present".into(), Some(t.id), "exact_hash".into())
                }
                Some(t) if quick_match.is_some() => {
                    ("already_present".into(), Some(t.id), "quick_hash".into())
                }
                Some(t) if legacy_match.is_some() => {
                    ("already_present".into(), Some(t.id), "sha256_prefix".into())
                }
                Some(t) => (
                    "already_present".into(),
                    Some(t.id),
                    "metadata_duration".into(),
                ),
                None => match conflict.as_ref() {
                    Some(t) => ("conflict".into(), Some(t.id), "metadata_duration".into()),
                    None => ("needs_upload".into(), None, "none".into()),
                },
            };

        results.push(serde_json::json!({
            "local_track_id": local_track_id,
            "status": status,
            "remote_track_id": remote_track_id,
            "match": match_type,
        }));
    }

    Ok(Json(serde_json::json!({ "results": results })))
}

pub async fn import_session_status_handler(
    State(state): State<AppState>,
    Path(session_id): Path<Uuid>,
) -> Result<Json<serde_json::Value>, (StatusCode, Json<serde_json::Value>)> {
    let db_session = michi_db::get_import_session_full(&state.db, &session_id)
        .await
        .map_err(|e| {
            v1_error(
                StatusCode::INTERNAL_SERVER_ERROR,
                "DATABASE_ERROR",
                &e.to_string(),
            )
        })?
        .ok_or_else(|| {
            v1_error(
                StatusCode::NOT_FOUND,
                "SESSION_NOT_FOUND",
                "import session not found",
            )
        })?;

    Ok(Json(serde_json::json!({
        "session_id": db_session.session_id,
        "status": db_session.status,
        "total_tracks": db_session.total_tracks,
        "total_playlists": db_session.total_playlists,
        "imported_tracks": db_session.imported_tracks,
        "total_size_bytes": db_session.total_size_bytes,
    })))
}

#[derive(Debug, Clone, Default)]
pub struct ImportRecoveryReport {
    pub sessions_inspected: usize,
    pub sessions_completed: usize,
    pub sessions_compensated_for_retry: usize,
    pub rows_reconciliation_required: usize,
}

#[derive(Debug, Clone, Default)]
struct JournalRollbackOutcome {
    compensated_count: usize,
    reconciliation_count: usize,
    journal_write_errors: usize,
}

impl JournalRollbackOutcome {
    fn is_clean(&self) -> bool {
        self.reconciliation_count == 0 && self.journal_write_errors == 0
    }
}

/// SD02 (§3.2.1): Typed journal-backed rollback compensating ONLY proven-inode owned files.
/// Never swallows DB read/write errors, never treats pre-existing `RECONCILIATION_REQUIRED`
/// rows as clean, and never deletes unproven, foreign, or symlinked files.
async fn rollback_journal_owned_files(
    db: &sqlx::SqlitePool,
    session_id: &Uuid,
    error_code: &str,
) -> Result<JournalRollbackOutcome, String> {
    let rows = michi_db::list_import_file_journal_for_session(db, session_id)
        .await
        .map_err(|e| {
            error!(
                session_id = %session_id,
                error = %e,
                "failed reading import_file_journal during rollback"
            );
            format!("failed reading import_file_journal: {e}")
        })?;

    let mut outcome = JournalRollbackOutcome::default();
    for row in rows {
        if matches!(row.phase.as_str(), "INDEXED" | "ABORTED") {
            continue;
        }
        if row.phase == "RECONCILIATION_REQUIRED" {
            // Preserve existing reconciliation requirement across repeated rollbacks!
            outcome.reconciliation_count += 1;
            continue;
        }
        if row.reused_foreign {
            // NEVER delete a pre-existing foreign file; only mark this session's journal row ABORTED.
            if let Err(e) = michi_db::update_import_file_journal_phase(
                db,
                &row.op_id,
                "ABORTED",
                None,
                None,
                None,
                Some(error_code),
            )
            .await
            {
                error!(op_id = %row.op_id, error = %e, "failed persisting ABORTED on reused foreign journal row");
                outcome.journal_write_errors += 1;
            } else {
                outcome.compensated_count += 1;
            }
            continue;
        }
        let dest = std::path::PathBuf::from(&row.dest_path);
        match row.owned_device_inode.clone() {
            Some(ino) if !ino.trim().is_empty() => {
                let owned = crate::durable_publish::OwnedPublishedFile {
                    path: dest,
                    device_inode: Some(ino),
                };
                let rm = tokio::task::spawn_blocking(move || {
                    crate::durable_publish::remove_owned_published_file(&owned)
                })
                .await
                .unwrap_or_else(|e| {
                    crate::durable_publish::RemoveOwnedOutcome::IoError(e.to_string())
                });
                let (next_phase, reason, is_rec) = match rm {
                    crate::durable_publish::RemoveOwnedOutcome::Removed
                    | crate::durable_publish::RemoveOwnedOutcome::Missing => {
                        ("ABORTED", error_code, false)
                    }
                    crate::durable_publish::RemoveOwnedOutcome::RefusedUnprovenOwnership => {
                        ("RECONCILIATION_REQUIRED", "UNPROVEN_OWNERSHIP", true)
                    }
                    crate::durable_publish::RemoveOwnedOutcome::RefusedSymlink => {
                        ("RECONCILIATION_REQUIRED", "DESTINATION_SYMLINK", true)
                    }
                    crate::durable_publish::RemoveOwnedOutcome::RefusedInodeMismatch => {
                        ("RECONCILIATION_REQUIRED", "INODE_MISMATCH", true)
                    }
                    crate::durable_publish::RemoveOwnedOutcome::IoError(_) => {
                        ("RECONCILIATION_REQUIRED", "COMPENSATION_IO_ERROR", true)
                    }
                };
                if is_rec {
                    outcome.reconciliation_count += 1;
                }
                if let Err(e) = michi_db::update_import_file_journal_phase(
                    db,
                    &row.op_id,
                    next_phase,
                    None,
                    None,
                    None,
                    Some(reason),
                )
                .await
                {
                    error!(op_id = %row.op_id, error = %e, "failed persisting journal rollback phase");
                    outcome.journal_write_errors += 1;
                } else if !is_rec {
                    outcome.compensated_count += 1;
                }
            }
            _ => {
                // Unproven ownership: NEVER delete if file exists on disk!
                let exists = std::fs::symlink_metadata(&dest).is_ok();
                if exists {
                    outcome.reconciliation_count += 1;
                    if let Err(e) = michi_db::update_import_file_journal_phase(
                        db,
                        &row.op_id,
                        "RECONCILIATION_REQUIRED",
                        None,
                        None,
                        None,
                        Some("UNPROVEN_OWNERSHIP"),
                    )
                    .await
                    {
                        error!(op_id = %row.op_id, error = %e, "failed persisting RECONCILIATION_REQUIRED");
                        outcome.journal_write_errors += 1;
                    }
                } else if let Err(e) = michi_db::update_import_file_journal_phase(
                    db,
                    &row.op_id,
                    "ABORTED",
                    None,
                    None,
                    None,
                    Some(error_code),
                )
                .await
                {
                    error!(op_id = %row.op_id, error = %e, "failed persisting ABORTED on absent unproven row");
                    outcome.journal_write_errors += 1;
                } else {
                    outcome.compensated_count += 1;
                }
            }
        }
    }
    Ok(outcome)
}

async fn compensate_commit_and_set_status(
    db: &sqlx::SqlitePool,
    session_id: &Uuid,
    error_code: &str,
    clean_state: ImportState,
    clean_detail: &str,
) {
    match rollback_journal_owned_files(db, session_id, error_code).await {
        Ok(out) if out.is_clean() => {
            let _ = michi_db::set_import_session_status(
                db,
                session_id,
                &clean_state,
                Some(clean_detail),
            )
            .await;
        }
        Ok(out) => {
            let msg = format!(
                "{clean_detail}; rollback incomplete (reconciliation={}, journal_write_errors={})",
                out.reconciliation_count, out.journal_write_errors
            );
            let _ = michi_db::set_import_session_status(
                db,
                session_id,
                &ImportState::Failed,
                Some(&msg),
            )
            .await;
        }
        Err(e) => {
            let msg = format!("{clean_detail}; journal rollback read error: {e}");
            let _ = michi_db::set_import_session_status(
                db,
                session_id,
                &ImportState::Failed,
                Some(&msg),
            )
            .await;
        }
    }
}

/// LC-DEF-03 / TC03: Startup/retry crash recovery over `import_file_journal`.
/// - Forward-completes sessions whose files are durably present with proven ownership or verified foreign reuse;
/// - Safely compensates ONLY proven-inode files on partial crash and reverts session to `uploading` retaining staging;
/// - Marks unproven/mismatched files `RECONCILIATION_REQUIRED` and NEVER deletes foreign or unproven files.
pub async fn recover_import_journal_sessions(
    db: &sqlx::SqlitePool,
    music_paths: &[std::path::PathBuf],
    cache_path: &std::path::Path,
) -> ImportRecoveryReport {
    let mut report = ImportRecoveryReport::default();
    let sessions = match michi_db::list_incomplete_import_journal_sessions(db).await {
        Ok(s) => s,
        Err(e) => {
            warn!(error = %e, "import journal recovery skipped due to DB query error");
            return report;
        }
    };

    for sid in sessions {
        report.sessions_inspected += 1;
        let session_lock = get_session_lock(&sid).await;
        let mut session_guard = session_lock.lock().await;
        if *session_guard {
            continue;
        }

        let db_session = match michi_db::get_import_session_full(db, &sid).await {
            Ok(Some(s)) => s,
            _ => continue,
        };
        if matches!(
            db_session.status.as_str(),
            "committed" | "completed" | "rolled_back" | "expired"
        ) {
            continue;
        }

        let journal_rows = match michi_db::list_import_file_journal_for_session(db, &sid).await {
            Ok(r) => r,
            Err(_) => continue,
        };
        let staging_dir = get_session_dir(music_paths, cache_path, &sid);
        let manifest = ImportSessionState::load_manifest(&staging_dir).await;
        // SD02 (§3.2.1): Never treat a missing/corrupt manifest as "journal_rows.len() expected".
        // Forward commit requires either a valid manifest whose full file set matches journal_rows,
        // OR durable SQLite session metadata proving `total_tracks > 0 && journal_rows.len() == total_tracks`.
        let expected_set_complete = match manifest.as_ref() {
            Some(m) => {
                !m.files.is_empty()
                    && m.files.len() == journal_rows.len()
                    && (db_session.total_tracks == 0
                        || (m.files.len() as u32) == db_session.total_tracks)
                    && m.files.iter().all(|mf| {
                        journal_rows.iter().any(|jr| {
                            jr.staged_rel_path == mf.staging_filename
                                && jr.content_sha256.eq_ignore_ascii_case(&mf.checksum)
                        })
                    })
            }
            None => {
                db_session.total_tracks > 0
                    && (journal_rows.len() as u32) == db_session.total_tracks
            }
        };

        let mut has_reconciliation = false;
        let mut all_visible_and_verified =
            db_session.status == "committing" && !journal_rows.is_empty() && expected_set_complete;
        let mut ready_tracks: Vec<(String, bool, michi_core::Track)> = Vec::new();
        let final_dir = music_paths
            .first()
            .cloned()
            .unwrap_or_else(|| staging_dir.clone());

        for row in &journal_rows {
            if matches!(row.phase.as_str(), "INDEXED" | "ABORTED") {
                continue;
            }
            if row.phase == "RECONCILIATION_REQUIRED" {
                has_reconciliation = true;
                all_visible_and_verified = false;
                report.rows_reconciliation_required += 1;
                continue;
            }

            let dest = std::path::PathBuf::from(&row.dest_path);
            let meta_opt = std::fs::symlink_metadata(&dest).ok();
            if let Some(ref meta) = meta_opt {
                if meta.file_type().is_symlink() {
                    let _ = michi_db::update_import_file_journal_phase(
                        db,
                        &row.op_id,
                        "RECONCILIATION_REQUIRED",
                        None,
                        None,
                        None,
                        Some("DESTINATION_SYMLINK"),
                    )
                    .await;
                    has_reconciliation = true;
                    all_visible_and_verified = false;
                    report.rows_reconciliation_required += 1;
                    continue;
                }
            }

            if row.reused_foreign {
                let dest_clone = dest.clone();
                let sha_ok = meta_opt.is_some()
                    && tokio::task::spawn_blocking(move || {
                        crate::durable_publish::compute_file_sha256_and_len(&dest_clone)
                    })
                    .await
                    .ok()
                    .and_then(|r| r.ok())
                    .map(|(sha, _)| sha.eq_ignore_ascii_case(&row.content_sha256))
                    .unwrap_or(false);
                if sha_ok {
                    if let Some(mut track) = michi_scanner::scan_single_file(&final_dir, &dest) {
                        track.content_hash = Some(row.content_sha256.clone());
                        ready_tracks.push((row.op_id.clone(), true, track));
                    } else {
                        all_visible_and_verified = false;
                    }
                } else {
                    all_visible_and_verified = false;
                }
                continue;
            }

            match row
                .owned_device_inode
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
            {
                None => {
                    if meta_opt.is_some() {
                        // File exists at dest without proven inode ownership -> NEVER delete, mark RECONCILIATION_REQUIRED!
                        let _ = michi_db::update_import_file_journal_phase(
                            db,
                            &row.op_id,
                            "RECONCILIATION_REQUIRED",
                            None,
                            None,
                            None,
                            Some("UNPROVEN_OWNERSHIP"),
                        )
                        .await;
                        has_reconciliation = true;
                        report.rows_reconciliation_required += 1;
                    }
                    all_visible_and_verified = false;
                }
                Some(expected_ino) => {
                    if meta_opt.is_none() {
                        // Crash occurred before hard_link became visible; safe to compensate/retry.
                        all_visible_and_verified = false;
                        continue;
                    }
                    let cur_ino = crate::durable_publish::file_device_inode(&dest);
                    if cur_ino.as_deref() != Some(expected_ino) {
                        let _ = michi_db::update_import_file_journal_phase(
                            db,
                            &row.op_id,
                            "RECONCILIATION_REQUIRED",
                            None,
                            None,
                            None,
                            Some("INODE_MISMATCH"),
                        )
                        .await;
                        has_reconciliation = true;
                        all_visible_and_verified = false;
                        report.rows_reconciliation_required += 1;
                        continue;
                    }
                    let dest_clone = dest.clone();
                    let sha_ok = tokio::task::spawn_blocking(move || {
                        crate::durable_publish::compute_file_sha256_and_len(&dest_clone)
                    })
                    .await
                    .ok()
                    .and_then(|r| r.ok())
                    .map(|(sha, _)| sha.eq_ignore_ascii_case(&row.content_sha256))
                    .unwrap_or(false);
                    if sha_ok {
                        if let Some(mut track) = michi_scanner::scan_single_file(&final_dir, &dest)
                        {
                            track.content_hash = Some(row.content_sha256.clone());
                            ready_tracks.push((row.op_id.clone(), false, track));
                        } else {
                            all_visible_and_verified = false;
                        }
                    } else {
                        all_visible_and_verified = false;
                    }
                }
            }
        }

        if has_reconciliation {
            let _ = michi_db::set_import_session_status(
                db,
                &sid,
                &ImportState::Failed,
                Some("import recovery detected reconciliation_required files; manual inspection needed"),
            )
            .await;
            continue;
        }

        if all_visible_and_verified && ready_tracks.len() == journal_rows.len() {
            match michi_db::commit_import_session_tracks_atomic(db, &sid, &ready_tracks).await {
                Ok(_) => {
                    *session_guard = true;
                    IMPORT_SESSIONS.write().await.remove(&sid);
                    cleanup_session_dir(&staging_dir).await;
                    report.sessions_completed += 1;
                    continue;
                }
                Err(e) => {
                    warn!(session_id = %sid, error = %e, "import recovery forward commit failed; compensating owned files");
                }
            }
        }

        // Partial crash compensation: unlink ONLY proven-inode owned files, preserve foreign files & staging for retry!
        match rollback_journal_owned_files(db, &sid, "CRASH_RECOVERY_COMPENSATED").await {
            Ok(rb) if rb.is_clean() => {
                // Only revert to Uploading when expected file set or manifest is intact for safe retry;
                // a missing manifest with a partial journal set is marked Failed honestly.
                let (next_state, msg) = if manifest.is_some() || expected_set_complete {
                    (
                        ImportState::Uploading,
                        "recovered interrupted import commit; staging retained for retry",
                    )
                } else {
                    (
                        ImportState::Failed,
                        "interrupted import commit had missing manifest and incomplete journal set; owned files compensated and session marked failed",
                    )
                };
                let _ = michi_db::set_import_session_status(db, &sid, &next_state, Some(msg)).await;
                report.sessions_compensated_for_retry += 1;
            }
            Ok(rb) => {
                report.rows_reconciliation_required +=
                    rb.reconciliation_count + rb.journal_write_errors;
                let _ = michi_db::set_import_session_status(
                    db,
                    &sid,
                    &ImportState::Failed,
                    Some("import recovery requires reconciliation"),
                )
                .await;
            }
            Err(e) => {
                report.rows_reconciliation_required += 1;
                let _ = michi_db::set_import_session_status(
                    db,
                    &sid,
                    &ImportState::Failed,
                    Some(&format!("import recovery journal error: {e}")),
                )
                .await;
            }
        }
    }

    report
}

pub async fn import_commit_handler(
    State(state): State<AppState>,
    Path(session_id): Path<Uuid>,
) -> Result<Json<serde_json::Value>, (StatusCode, Json<serde_json::Value>)> {
    let session_lock = get_session_lock(&session_id).await;
    let mut session_guard = session_lock.lock().await;
    if *session_guard {
        return Err(v1_error(
            StatusCode::GONE,
            "SESSION_CLOSED",
            "import session is already closed or terminal",
        ));
    }

    // LC-DEF-03 / TC03: Atomic DB-level CAS claim preventing double concurrent commit or rollback/expiry race.
    match michi_db::try_claim_import_session_for_commit(&state.db, &session_id).await {
        Ok(michi_db::ImportCommitClaim::Claimed) => {}
        Ok(michi_db::ImportCommitClaim::AlreadyCommitted) => {
            return Err(v1_error(
                StatusCode::CONFLICT,
                "SESSION_ALREADY_COMMITTED",
                "session has already been committed",
            ));
        }
        Ok(michi_db::ImportCommitClaim::AlreadyCommitting) => {
            return Err(v1_error(
                StatusCode::CONFLICT,
                "COMMIT_IN_PROGRESS",
                "import session commit is already in progress",
            ));
        }
        Ok(michi_db::ImportCommitClaim::Closed(_)) => {
            return Err(v1_error(
                StatusCode::GONE,
                "SESSION_CLOSED",
                "import session is closed or terminal",
            ));
        }
        Ok(michi_db::ImportCommitClaim::NotFound) => {
            return Err(v1_error(
                StatusCode::NOT_FOUND,
                "SESSION_NOT_FOUND",
                "import session not found in database",
            ));
        }
        Err(e) => {
            error!(session_id = %session_id, error = %e, "database error claiming import session for commit");
            return Err(v1_error(
                StatusCode::INTERNAL_SERVER_ERROR,
                "DATABASE_ERROR",
                &format!("failed to claim import session in database: {e}"),
            ));
        }
    }

    let Some(session_state) = get_or_recover_session(
        &session_id,
        &state.config.music_paths,
        &state.config.cache_path,
    )
    .await
    else {
        let _ = michi_db::set_import_session_status(
            &state.db,
            &session_id,
            &ImportState::Failed,
            Some("import session manifest not found on disk"),
        )
        .await;
        return Err(v1_error(
            StatusCode::NOT_FOUND,
            "SESSION_NOT_FOUND",
            "import session not found or expired",
        ));
    };

    let staging_dir = get_session_dir(
        &state.config.music_paths,
        &state.config.cache_path,
        &session_id,
    );
    let final_dir = state
        .config
        .music_paths
        .first()
        .cloned()
        .unwrap_or_else(|| staging_dir.clone());

    if let Err(e) = tokio::fs::create_dir_all(&final_dir).await {
        let is_ro = crate::durable_publish::is_read_only_io_error(&e);
        let _ = michi_db::set_import_session_status(
            &state.db,
            &session_id,
            &ImportState::Uploading,
            Some(&format!("failed to ensure destination directory: {e}")),
        )
        .await;
        if is_ro {
            return Err(v1_error(
                StatusCode::SERVICE_UNAVAILABLE,
                "MUSIC_ROOT_READ_ONLY",
                &format!("destination root is read-only: {e}"),
            ));
        }
        return Err(v1_error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "IO_ERROR",
            &format!("failed to ensure destination directory: {e}"),
        ));
    }

    // Step 1: Pre-validate all destination paths (containment, symlink rejection, streaming SHA-256).
    for file in &session_state.files {
        let dest = crate::durable_publish::validate_dest_in_dir(&final_dir, &file.safe_name)
            .map_err(|e| {
                v1_error(
                    StatusCode::BAD_REQUEST,
                    "INVALID_FILENAME",
                    &format!("invalid destination filename {}: {e}", file.safe_name),
                )
            })?;
        if let Ok(meta) = std::fs::symlink_metadata(&dest) {
            if meta.file_type().is_symlink() {
                let _ = michi_db::set_import_session_status(
                    &state.db,
                    &session_id,
                    &ImportState::Failed,
                    Some("destination path is a symlink"),
                )
                .await;
                return Err(v1_error(
                    StatusCode::CONFLICT,
                    "DESTINATION_SYMLINK",
                    &format!("Refusing to publish onto symlink {}", file.safe_name),
                ));
            }
            let dest_for_hash = dest.clone();
            let (existing_hash, _) = tokio::task::spawn_blocking(move || {
                crate::durable_publish::compute_file_sha256_and_len(&dest_for_hash)
            })
            .await
            .map_err(|e| {
                v1_error(
                    StatusCode::INTERNAL_SERVER_ERROR,
                    "IO_ERROR",
                    &format!("failed joining hash check for {}: {e}", file.safe_name),
                )
            })?
            .map_err(|e| {
                v1_error(
                    StatusCode::INTERNAL_SERVER_ERROR,
                    "IO_ERROR",
                    &format!("failed to read existing file {}: {e}", file.safe_name),
                )
            })?;
            if !existing_hash.eq_ignore_ascii_case(&file.checksum) {
                michi_db::set_import_session_status(
                    &state.db,
                    &session_id,
                    &ImportState::Failed,
                    Some("destination conflict: file already exists with different content"),
                )
                .await
                .ok();
                return Err(v1_error(
                    StatusCode::CONFLICT,
                    "DESTINATION_CONFLICT",
                    &format!(
                        "Destination file {} already exists with different checksum. Commit aborted.",
                        file.safe_name
                    ),
                ));
            }
        }
    }

    // Step 2: Durable two-phase publication backed by SQLite `import_file_journal` (LC-DEF-03 / TC03).
    // Persists `PUBLISH_INTENT` + proven `owned_device_inode` BEFORE `hard_link`; never adopts foreign
    // files as owned, and rolls back ONLY journal-proven inodes.
    struct PublishedEntry {
        op_id: String,
        dest: std::path::PathBuf,
        file: ImportFile,
        status: String,
        reused_foreign: bool,
    }
    let mut committed_files: Vec<PublishedEntry> = Vec::with_capacity(session_state.files.len());

    for (idx, file) in session_state.files.iter().enumerate() {
        let src = staging_dir.join(&file.staging_filename);
        let actual_src = if src.exists() {
            src
        } else {
            staging_dir.join(&file.safe_name)
        };
        let dest = crate::durable_publish::validate_dest_in_dir(&final_dir, &file.safe_name)
            .map_err(|e| {
                v1_error(
                    StatusCode::BAD_REQUEST,
                    "INVALID_FILENAME",
                    &format!("invalid destination filename {}: {e}", file.safe_name),
                )
            })?;
        let sha_prefix = &file.checksum[..file.checksum.len().min(16)];
        let op_id = format!("imp:{}:{idx}:{sha_prefix}", session_id.simple());
        let dest_str = dest.to_string_lossy().to_string();

        if let Ok(meta) = std::fs::symlink_metadata(&dest) {
            if meta.file_type().is_symlink() {
                compensate_commit_and_set_status(
                    &state.db,
                    &session_id,
                    "DESTINATION_SYMLINK",
                    ImportState::Failed,
                    "destination path is a symlink",
                )
                .await;
                return Err(v1_error(
                    StatusCode::CONFLICT,
                    "DESTINATION_SYMLINK",
                    &format!("Refusing to publish onto symlink {}", file.safe_name),
                ));
            }
            let dest_for_hash = dest.clone();
            let (existing_hash, existing_len) = tokio::task::spawn_blocking(move || {
                crate::durable_publish::compute_file_sha256_and_len(&dest_for_hash)
            })
            .await
            .map_err(|e| {
                v1_error(
                    StatusCode::INTERNAL_SERVER_ERROR,
                    "IO_ERROR",
                    &format!("failed joining hash check for {}: {e}", file.safe_name),
                )
            })?
            .map_err(|e| {
                v1_error(
                    StatusCode::INTERNAL_SERVER_ERROR,
                    "IO_ERROR",
                    &format!("failed to read existing file {}: {e}", file.safe_name),
                )
            })?;
            if !existing_hash.eq_ignore_ascii_case(&file.checksum) {
                compensate_commit_and_set_status(
                    &state.db,
                    &session_id,
                    "DESTINATION_CONFLICT",
                    ImportState::Failed,
                    "destination conflict during publish",
                )
                .await;
                return Err(v1_error(
                    StatusCode::CONFLICT,
                    "DESTINATION_CONFLICT",
                    &format!(
                        "Destination file {} already exists with different checksum. Commit aborted.",
                        file.safe_name
                    ),
                ));
            }

            // Explicit foreign reuse: NEVER acquires ownership, NEVER deleted on rollback!
            michi_db::upsert_import_file_journal_entry(
                &state.db,
                &session_id,
                &op_id,
                &file.safe_name,
                &file.staging_filename,
                &dest_str,
                &file.checksum,
                existing_len as i64,
                "REUSED_EXISTING",
                None,
                true,
                None,
            )
            .await
            .map_err(|e| {
                v1_error(
                    StatusCode::INTERNAL_SERVER_ERROR,
                    "DATABASE_ERROR",
                    &format!("failed recording foreign reuse in import_file_journal: {e}"),
                )
            })?;
            committed_files.push(PublishedEntry {
                op_id,
                dest,
                file: file.clone(),
                status: "already_present".to_string(),
                reused_foreign: true,
            });
            continue;
        }

        if !actual_src.exists() {
            compensate_commit_and_set_status(
                &state.db,
                &session_id,
                "STAGING_MISSING",
                ImportState::Uploading,
                "staging source file missing",
            )
            .await;
            return Err(v1_error(
                StatusCode::INTERNAL_SERVER_ERROR,
                "IO_ERROR",
                &format!("staging source file for {} not found", file.safe_name),
            ));
        }

        // Phase 0: INTENT_RESERVED
        michi_db::upsert_import_file_journal_entry(
            &state.db,
            &session_id,
            &op_id,
            &file.safe_name,
            &file.staging_filename,
            &dest_str,
            &file.checksum,
            file.size_bytes as i64,
            "INTENT_RESERVED",
            None,
            false,
            None,
        )
        .await
        .map_err(|e| {
            v1_error(
                StatusCode::INTERNAL_SERVER_ERROR,
                "DATABASE_ERROR",
                &format!("failed recording INTENT_RESERVED: {e}"),
            )
        })?;

        // Phase 1: Create unique exclusive O_NOFOLLOW temp file, verify SHA-256, fsync, capture proven device:inode
        let src_pub = actual_src.clone();
        let dir_pub = final_dir.clone();
        let safe_pub = file.safe_name.clone();
        let sha_pub = file.checksum.clone();
        let tok_pub = format!("{}-{idx}", session_id.simple());
        let prep_res = tokio::task::spawn_blocking(move || {
            crate::durable_publish::prepare_temp_for_publish(
                &src_pub, &dir_pub, &safe_pub, &sha_pub, &tok_pub,
            )
        })
        .await
        .map_err(|e| {
            v1_error(
                StatusCode::INTERNAL_SERVER_ERROR,
                "IO_ERROR",
                &format!(
                    "prepare publish worker join error for {}: {e}",
                    file.safe_name
                ),
            )
        })?;

        let prepared = match prep_res {
            Ok(p) => p,
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
                // Re-check concurrently appeared destination without TOCTOU blind reuse
                let dest_for_hash = dest.clone();
                let verified_match = std::fs::symlink_metadata(&dest)
                    .map(|m| !m.file_type().is_symlink())
                    .unwrap_or(false)
                    && tokio::task::spawn_blocking(move || {
                        crate::durable_publish::compute_file_sha256_and_len(&dest_for_hash)
                    })
                    .await
                    .ok()
                    .and_then(|r| r.ok())
                    .map(|(sha, _)| sha.eq_ignore_ascii_case(&file.checksum))
                    .unwrap_or(false);
                if verified_match {
                    let _ = michi_db::update_import_file_journal_phase(
                        &state.db,
                        &op_id,
                        "REUSED_EXISTING",
                        None,
                        Some(true),
                        None,
                        None,
                    )
                    .await;
                    committed_files.push(PublishedEntry {
                        op_id,
                        dest,
                        file: file.clone(),
                        status: "already_present".to_string(),
                        reused_foreign: true,
                    });
                    continue;
                }
                compensate_commit_and_set_status(
                    &state.db,
                    &session_id,
                    "DESTINATION_CONFLICT",
                    ImportState::Failed,
                    "destination appeared concurrently with mismatched content",
                )
                .await;
                return Err(v1_error(
                    StatusCode::CONFLICT,
                    "DESTINATION_CONFLICT",
                    &format!(
                        "Destination file {} appeared concurrently with different content",
                        file.safe_name
                    ),
                ));
            }
            Err(e) if crate::durable_publish::is_read_only_io_error(&e) => {
                compensate_commit_and_set_status(
                    &state.db,
                    &session_id,
                    "MUSIC_ROOT_READ_ONLY",
                    ImportState::Uploading,
                    "destination root is read-only; staging retained for retry",
                )
                .await;
                return Err(v1_error(
                    StatusCode::SERVICE_UNAVAILABLE,
                    "MUSIC_ROOT_READ_ONLY",
                    &format!(
                        "destination root is read-only while publishing {}; staged files retained for retry",
                        file.safe_name
                    ),
                ));
            }
            Err(e) => {
                compensate_commit_and_set_status(
                    &state.db,
                    &session_id,
                    "PUBLISH_IO_ERROR",
                    ImportState::Uploading,
                    &format!("publish failed; staging retained: {e}"),
                )
                .await;
                return Err(v1_error(
                    StatusCode::INTERNAL_SERVER_ERROR,
                    "IO_ERROR",
                    &format!(
                        "failed to durably publish {} to destination: {e}",
                        file.safe_name
                    ),
                ));
            }
        };

        // Phase 2: Persist PUBLISH_INTENT + proven owned_device_inode to SQLite BEFORE hard_link!
        if let Err(e) = michi_db::update_import_file_journal_phase(
            &state.db,
            &op_id,
            "PUBLISH_INTENT",
            Some(&prepared.owned_device_inode),
            Some(false),
            None,
            None,
        )
        .await
        {
            let _ = std::fs::remove_file(&prepared.temp_path);
            compensate_commit_and_set_status(
                &state.db,
                &session_id,
                "JOURNAL_WRITE_ERROR",
                ImportState::Uploading,
                "failed persisting PUBLISH_INTENT",
            )
            .await;
            return Err(v1_error(
                StatusCode::INTERNAL_SERVER_ERROR,
                "DATABASE_ERROR",
                &format!(
                    "failed persisting PUBLISH_INTENT for {}: {e}",
                    file.safe_name
                ),
            ));
        }

        // Phase 3: Atomic hard_link + unlink temp + fsync parent dir
        let sha_fin = file.checksum.clone();
        let fin_res = tokio::task::spawn_blocking(move || {
            crate::durable_publish::finalize_prepared_publish(&prepared, &sha_fin)
        })
        .await
        .map_err(|e| {
            v1_error(
                StatusCode::INTERNAL_SERVER_ERROR,
                "IO_ERROR",
                &format!(
                    "finalize publish worker join error for {}: {e}",
                    file.safe_name
                ),
            )
        })?;

        match fin_res {
            Ok(owned) => {
                if let Err(e) = michi_db::update_import_file_journal_phase(
                    &state.db,
                    &op_id,
                    "FILE_VISIBLE",
                    owned.device_inode.as_deref(),
                    Some(false),
                    None,
                    None,
                )
                .await
                {
                    compensate_commit_and_set_status(
                        &state.db,
                        &session_id,
                        "JOURNAL_WRITE_ERROR",
                        ImportState::Uploading,
                        "failed persisting FILE_VISIBLE",
                    )
                    .await;
                    return Err(v1_error(
                        StatusCode::INTERNAL_SERVER_ERROR,
                        "DATABASE_ERROR",
                        &format!("failed updating FILE_VISIBLE for {}: {e}", file.safe_name),
                    ));
                }
                committed_files.push(PublishedEntry {
                    op_id,
                    dest: owned.path,
                    file: file.clone(),
                    status: "inserted".to_string(),
                    reused_foreign: false,
                });
            }
            Err(e) if crate::durable_publish::is_read_only_io_error(&e) => {
                compensate_commit_and_set_status(
                    &state.db,
                    &session_id,
                    "MUSIC_ROOT_READ_ONLY",
                    ImportState::Uploading,
                    "destination root is read-only; staging retained for retry",
                )
                .await;
                return Err(v1_error(
                    StatusCode::SERVICE_UNAVAILABLE,
                    "MUSIC_ROOT_READ_ONLY",
                    &format!(
                        "destination root is read-only while finalizing {}; staged files retained for retry",
                        file.safe_name
                    ),
                ));
            }
            Err(e) => {
                compensate_commit_and_set_status(
                    &state.db,
                    &session_id,
                    "PUBLISH_IO_ERROR",
                    ImportState::Uploading,
                    &format!("publish finalize failed; staging retained: {e}"),
                )
                .await;
                return Err(v1_error(
                    StatusCode::INTERNAL_SERVER_ERROR,
                    "IO_ERROR",
                    &format!("failed to finalize publish for {}: {e}", file.safe_name),
                ));
            }
        }
    }

    // Step 3: Scan imported tracks and attach verified content_hash
    let mut op_tracks: Vec<(String, bool, michi_core::Track)> = Vec::new();
    for entry in &committed_files {
        if let Some(mut track) = michi_scanner::scan_single_file(&final_dir, &entry.dest) {
            track.content_hash = Some(entry.file.checksum.clone());
            op_tracks.push((entry.op_id.clone(), entry.reused_foreign, track));
        }
    }

    // Step 4: Check for unresolved duration conflicts
    let mut conflict = false;
    for (_, _, track) in &op_tracks {
        if let Some(ref hash) = track.content_hash {
            let existing = michi_db::find_tracks_by_content_hash(&state.db, hash)
                .await
                .ok()
                .unwrap_or_default();
            if existing.iter().any(|t| {
                t.id != track.id
                    && t.duration_ms
                        .map(|d| (d as i64 - track.duration_ms.unwrap_or(0) as i64).abs() > 2000)
                        .unwrap_or(false)
            }) {
                conflict = true;
                break;
            }
        }
    }

    if conflict {
        compensate_commit_and_set_status(
            &state.db,
            &session_id,
            "UNRESOLVED_CONFLICTS",
            ImportState::Failed,
            "unresolved conflicts",
        )
        .await;
        return Err(v1_error(
            StatusCode::CONFLICT,
            "UNRESOLVED_CONFLICTS",
            "Import has duration conflicts with existing tracks. Rollback and fix metadata before retrying.",
        ));
    }

    // Transition journal rows to INDEX_PENDING before atomic indexing + commit
    for (op_id, reused_foreign, _) in &op_tracks {
        if !reused_foreign {
            let _ = michi_db::update_import_file_journal_phase(
                &state.db,
                op_id,
                "INDEX_PENDING",
                None,
                None,
                None,
                None,
            )
            .await;
        }
    }

    // Step 5: Single atomic SQLite transaction upserting tracks (with TC02 PK resolution),
    // updating `import_file_journal` with authoritative `indexed_track_id`, and closing `import_sessions`!
    let resolved_ids =
        match michi_db::commit_import_session_tracks_atomic(&state.db, &session_id, &op_tracks)
            .await
        {
            Ok(ids) => ids,
            Err(e) => {
                compensate_commit_and_set_status(
                    &state.db,
                    &session_id,
                    "DATABASE_COMMIT_ERROR",
                    ImportState::Uploading,
                    &format!("atomic import commit failed: {e}"),
                )
                .await;
                return Err(v1_error(
                    StatusCode::INTERNAL_SERVER_ERROR,
                    "DATABASE_ERROR",
                    &format!("failed to atomically index & commit imported tracks: {e}"),
                ));
            }
        };
    let resolved_map: HashMap<String, Uuid> = resolved_ids.into_iter().collect();

    // Step 6: Build mapping receipts keyed strictly by `(op_id / dest_path)` using the authoritative DB PK!
    let mut mapping: Vec<serde_json::Value> = Vec::with_capacity(committed_files.len());
    for entry in &committed_files {
        let remote_id = resolved_map
            .get(&entry.op_id)
            .copied()
            .unwrap_or(entry.file.remote_track_id);

        mapping.push(serde_json::json!({
            "local_track_id": entry.file.local_track_id.unwrap_or(remote_id),
            "status": entry.status,
            "remote_track_id": remote_id,
            "checksum": entry.file.checksum,
        }));
    }

    // Remove from active RAM sessions
    IMPORT_SESSIONS.write().await.remove(&session_id);

    // Step 7: Best-effort cleanup of staging directory ONLY AFTER atomic durable commit
    cleanup_session_dir(&staging_dir).await;

    *session_guard = true;
    drop(session_guard);
    remove_session_lock(&session_id).await;

    let _ = state.tx.send(r#"{"type":"library_updated"}"#.to_string());

    Ok(Json(serde_json::json!({
        "tracks_imported": session_state.imported_tracks,
        "playlists_imported": 0,
        "total_size_bytes": session_state.total_size_bytes,
        "mapping": mapping,
    })))
}

pub async fn import_rollback_handler(
    State(state): State<AppState>,
    Path(session_id): Path<Uuid>,
) -> Result<Json<serde_json::Value>, (StatusCode, Json<serde_json::Value>)> {
    let session_lock = get_session_lock(&session_id).await;
    let mut session_guard = session_lock.lock().await;

    // Check durable SQLite status first
    match michi_db::get_import_session_full(&state.db, &session_id).await {
        Ok(Some(db_session)) => {
            if db_session.status == "committed" || db_session.status == "completed" {
                return Err(v1_error(
                    StatusCode::CONFLICT,
                    "CANNOT_ROLLBACK_COMMITTED",
                    "cannot rollback an import session that has already been committed",
                ));
            }
            if db_session.status == "rolled_back" {
                return Ok(Json(serde_json::json!({ "status": "rolled_back" })));
            }
            if db_session.status == "expired" {
                return Err(v1_error(
                    StatusCode::GONE,
                    "SESSION_CLOSED",
                    "import session is expired",
                ));
            }
        }
        Ok(None) => {
            return Err(v1_error(
                StatusCode::NOT_FOUND,
                "SESSION_NOT_FOUND",
                "import session not found in database",
            ));
        }
        Err(e) => {
            error!(session_id = %session_id, error = %e, "database error checking session status in rollback");
            return Err(v1_error(
                StatusCode::INTERNAL_SERVER_ERROR,
                "DATABASE_ERROR",
                &format!("failed to verify session status from database: {e}"),
            ));
        }
    }

    if *session_guard {
        return Ok(Json(serde_json::json!({ "status": "already_closed" })));
    }

    // Step 1: Compensate ONLY proven-inode journal-owned files (NEVER delete foreign files,
    // NEVER mark RolledBack or remove staging when compensation is incomplete or DB fails!).
    let rb = rollback_journal_owned_files(&state.db, &session_id, "USER_ROLLBACK")
        .await
        .map_err(|e| {
            error!(session_id = %session_id, error = %e, "database error reading import journal during rollback");
            v1_error(
                StatusCode::INTERNAL_SERVER_ERROR,
                "DATABASE_ERROR",
                &format!("rollback aborted due to journal read error; staging preserved: {e}"),
            )
        })?;

    if !rb.is_clean() {
        let diag = format!(
            "rollback incomplete: {} file(s) require reconciliation, {} journal write error(s); staging and journal preserved",
            rb.reconciliation_count, rb.journal_write_errors
        );
        let _ = michi_db::set_import_session_status(
            &state.db,
            &session_id,
            &ImportState::Failed,
            Some(&diag),
        )
        .await;
        return Err((
            StatusCode::CONFLICT,
            Json(serde_json::json!({
                "error": {
                    "code": "ROLLBACK_RECONCILIATION_REQUIRED",
                    "message": diag,
                    "details": {
                        "compensated_count": rb.compensated_count,
                        "reconciliation_count": rb.reconciliation_count,
                        "journal_write_errors": rb.journal_write_errors,
                        "staging_preserved": true
                    }
                }
            })),
        ));
    }

    // Step 2: Durably set RolledBack status in SQLite BEFORE tearing down memory or staging
    michi_db::set_import_session_status(&state.db, &session_id, &ImportState::RolledBack, None)
        .await
        .map_err(|e| {
            error!(session_id = %session_id, error = %e, "failed to mark import session rolled back in DB");
            v1_error(
                StatusCode::INTERNAL_SERVER_ERROR,
                "DATABASE_ERROR",
                &format!("failed to mark import session rolled back in DB: {e}"),
            )
        })?;

    // Step 2: Mark runtime terminal and remove RAM session
    *session_guard = true;
    IMPORT_SESSIONS.write().await.remove(&session_id);

    // Step 3: Best-effort cleanup of staging directory AFTER durable state update
    let staging_dir = get_session_dir(
        &state.config.music_paths,
        &state.config.cache_path,
        &session_id,
    );
    cleanup_session_dir(&staging_dir).await;

    // Step 4: Drop mutex guard and remove runtime lock
    drop(session_guard);
    remove_session_lock(&session_id).await;

    Ok(Json(serde_json::json!({ "status": "rolled_back" })))
}

pub fn spawn_import_cleanup(
    config: &michi_config::Config,
    db: sqlx::SqlitePool,
    shutdown: tokio_util::sync::CancellationToken,
) -> tokio::task::JoinHandle<()> {
    let music_paths = config.music_paths.clone();
    let cache_path = config.cache_path.clone();
    tokio::spawn(async move {
        let mut interval = tokio::time::interval(std::time::Duration::from_secs(3600));
        loop {
            tokio::select! {
                _ = shutdown.cancelled() => break,
                _ = interval.tick() => {}
            }
            let cutoff = (Utc::now() - chrono::Duration::hours(2)).to_rfc3339();
            if let Ok(expired) = michi_db::list_expired_import_sessions(&db, &cutoff).await {
                for sid in expired {
                    let session_lock = get_session_lock(&sid).await;
                    let mut session_guard = session_lock.lock().await;
                    if *session_guard {
                        continue;
                    }
                    match michi_db::expire_import_session(&db, &sid).await {
                        Ok(true) => {
                            *session_guard = true;
                            let dir = get_session_dir(&music_paths, &cache_path, &sid);
                            cleanup_session_dir(&dir).await;
                            IMPORT_SESSIONS.write().await.remove(&sid);
                            drop(session_guard);
                            remove_session_lock(&sid).await;
                        }
                        Ok(false) => {
                            // Session transitioned to committing/terminal or has active journal rows -> preserve!
                            drop(session_guard);
                        }
                        Err(e) => {
                            error!(session_id = %sid, error = %e, "database error expiring import session; preserving staging and RAM");
                            drop(session_guard);
                        }
                    }
                }
            }
            // Also clean old staging dirs with no DB record
            let staging = get_staging_dir(&music_paths, &cache_path);
            if staging.exists() {
                if let Ok(mut entries) = tokio::fs::read_dir(&staging).await {
                    while let Ok(Some(entry)) = entries.next_entry().await {
                        if entry.path().is_dir() {
                            let name = entry.file_name().to_string_lossy().to_string();
                            if let Ok(uid) = Uuid::parse_str(&name) {
                                match michi_db::get_import_session_full(&db, &uid).await {
                                    Ok(Some(_)) => {
                                        // Valid session exists in DB -> preserve
                                    }
                                    Ok(None) => {
                                        // Genuine orphan with no DB row -> clean up
                                        let session_lock = get_session_lock(&uid).await;
                                        let mut session_guard = session_lock.lock().await;
                                        *session_guard = true;
                                        cleanup_session_dir(&entry.path()).await;
                                        IMPORT_SESSIONS.write().await.remove(&uid);
                                        drop(session_guard);
                                        remove_session_lock(&uid).await;
                                    }
                                    Err(e) => {
                                        warn!(session_id = %uid, error = %e, "database error checking session for orphan cleanup; failing closed and preserving staging");
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
    })
}
