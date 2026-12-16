use axum::{
    body::Body,
    extract::{Extension, Path, State},
    http::{HeaderMap, StatusCode},
    Json,
};
use chrono::{Duration, Utc};
use futures_util::StreamExt;
use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path as FsPath, PathBuf};
use tokio::io::AsyncWriteExt;
use uuid::Uuid;

use crate::access::{AccessScope, AuthenticatedPrincipal};
use crate::AppState;

const ALLOWED_AUDIO_EXTS: &[&str] = &[
    "flac", "wav", "mp3", "ogg", "opus", "aac", "m4a", "alac", "aiff",
];
const DEFAULT_MAX_FILE_BYTES: u64 = 250 * 1024 * 1024;
const DEFAULT_STAGING_QUOTA_BYTES: u64 = 2 * 1024 * 1024 * 1024;
const DEFAULT_PRINCIPAL_QUOTA_BYTES: u64 = 1024 * 1024 * 1024;
const DEFAULT_MAX_ACTIVE_SESSIONS_PER_PRINCIPAL: i64 = 16;
const DEFAULT_MIN_FREE_DISK_MARGIN_BYTES: u64 = 32 * 1024 * 1024;
const MAX_SINGLE_CHUNK_BYTES: u64 = 16 * 1024 * 1024;

fn max_push_file_bytes() -> u64 {
    std::env::var("MICHI_AIRCAT_PUSH_MAX_FILE_BYTES")
        .ok()
        .and_then(|v| v.trim().parse::<u64>().ok())
        .filter(|&v| v > 0)
        .unwrap_or(DEFAULT_MAX_FILE_BYTES)
}

fn max_push_quota_bytes() -> u64 {
    std::env::var("MICHI_AIRCAT_PUSH_QUOTA_BYTES")
        .ok()
        .and_then(|v| v.trim().parse::<u64>().ok())
        .filter(|&v| v > 0)
        .unwrap_or(DEFAULT_STAGING_QUOTA_BYTES)
}

fn max_push_principal_quota_bytes() -> u64 {
    std::env::var("MICHI_AIRCAT_PUSH_PRINCIPAL_QUOTA_BYTES")
        .ok()
        .and_then(|v| v.trim().parse::<u64>().ok())
        .filter(|&v| v > 0)
        .unwrap_or_else(|| max_push_quota_bytes().min(DEFAULT_PRINCIPAL_QUOTA_BYTES))
}

fn max_active_sessions_per_principal() -> i64 {
    std::env::var("MICHI_AIRCAT_PUSH_MAX_ACTIVE_SESSIONS")
        .ok()
        .and_then(|v| v.trim().parse::<i64>().ok())
        .filter(|&v| v > 0)
        .unwrap_or(DEFAULT_MAX_ACTIVE_SESSIONS_PER_PRINCIPAL)
}

fn min_free_disk_margin_bytes() -> u64 {
    std::env::var("MICHI_AIRCAT_PUSH_MIN_FREE_BYTES")
        .ok()
        .and_then(|v| v.trim().parse::<u64>().ok())
        .unwrap_or(DEFAULT_MIN_FREE_DISK_MARGIN_BYTES)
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

fn is_valid_sha256_hex(raw: &str) -> bool {
    raw.len() == 64 && raw.bytes().all(|b| b.is_ascii_hexdigit())
}

fn validate_and_sanitize_filename(
    raw: &str,
) -> Result<String, (StatusCode, Json<serde_json::Value>)> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.len() > 200 {
        return Err(v1_error(
            StatusCode::BAD_REQUEST,
            "INVALID_FILENAME",
            "filename must be 1..=200 characters",
        ));
    }
    if trimmed.contains('/')
        || trimmed.contains('\\')
        || trimmed.contains("..")
        || trimmed.contains('\0')
        || trimmed.bytes().any(|b| b.is_ascii_control())
    {
        return Err(v1_error(
            StatusCode::BAD_REQUEST,
            "PATH_TRAVERSAL_REJECTED",
            "filename must not contain path separators, traversal sequences, or control characters",
        ));
    }
    let ext = FsPath::new(trimmed)
        .extension()
        .and_then(|e| e.to_str())
        .map(|s| s.to_ascii_lowercase())
        .unwrap_or_default();
    if !ALLOWED_AUDIO_EXTS.contains(&ext.as_str()) {
        return Err(v1_error(
            StatusCode::UNSUPPORTED_MEDIA_TYPE,
            "UNSUPPORTED_AUDIO_EXTENSION",
            "file extension is not in the allowed lossless/audio allowlist",
        ));
    }
    let sanitized: String = trimmed
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '.' || c == '-' || c == '_' {
                c
            } else {
                '_'
            }
        })
        .collect();
    if sanitized.starts_with('.') {
        return Err(v1_error(
            StatusCode::BAD_REQUEST,
            "INVALID_FILENAME",
            "hidden filenames starting with '.' are not allowed",
        ));
    }
    Ok(sanitized)
}

fn staging_root(state: &AppState) -> PathBuf {
    state.config.cache_path.join("aircat_push_staging")
}

fn staging_file_path(state: &AppState, rec: &michi_db::AircatPushSessionRecord) -> PathBuf {
    staging_root(state).join(&rec.staging_rel_path)
}

// ── Destination Root Registry (R3-A04 / R3-A05, Zero Host Path Leakage) ───────

#[derive(Debug, Clone)]
pub struct DestinationRootEntry {
    pub root_id: String,
    pub label: String,
    pub kind: &'static str,
    pub physical_path: PathBuf,
}

fn configured_destination_roots(state: &AppState) -> Vec<DestinationRootEntry> {
    let mut roots = Vec::new();
    if let Ok(import_root) = std::env::var("MICHI_AIRCAT_IMPORT_ROOT") {
        let trimmed = import_root.trim();
        if !trimmed.is_empty() {
            roots.push(DestinationRootEntry {
                root_id: "import_0".to_string(),
                label: "AirCat Import Root".to_string(),
                kind: "aircat_import",
                physical_path: PathBuf::from(trimmed),
            });
        }
    }
    for (idx, path) in state.config.music_paths.iter().enumerate() {
        roots.push(DestinationRootEntry {
            root_id: format!("music_{idx}"),
            label: format!("Music Library #{}", idx + 1),
            kind: "music_library",
            physical_path: path.clone(),
        });
    }
    roots
}

#[cfg(unix)]
fn check_dir_writable_readonly_safe(path: &FsPath) -> (bool, Option<&'static str>) {
    use std::ffi::CString;
    use std::os::unix::ffi::OsStrExt;

    let probe_path = if path.exists() {
        path.to_path_buf()
    } else if let Some(parent) = path.parent() {
        parent.to_path_buf()
    } else {
        return (false, Some("ROOT_NOT_FOUND"));
    };

    let Ok(cpath) = CString::new(probe_path.as_os_str().as_bytes()) else {
        return (false, Some("INVALID_ROOT_PATH"));
    };
    let mut st: libc::statvfs = unsafe { std::mem::zeroed() };
    let rc = unsafe { libc::statvfs(cpath.as_ptr(), &mut st) };
    if rc == 0 && (st.f_flag & libc::ST_RDONLY) != 0 {
        return (false, Some("MUSIC_ROOT_READ_ONLY"));
    }
    let writable = unsafe { libc::access(cpath.as_ptr(), libc::W_OK | libc::X_OK) } == 0;
    if !writable {
        return (false, Some("MUSIC_ROOT_READ_ONLY"));
    }
    // Also inspect incoming subdirectory if it already exists
    let incoming = path.join("aircat_incoming");
    if incoming.exists() {
        if let Ok(cin) = CString::new(incoming.as_os_str().as_bytes()) {
            let in_writable = unsafe { libc::access(cin.as_ptr(), libc::W_OK | libc::X_OK) } == 0;
            if !in_writable {
                return (false, Some("MUSIC_ROOT_READ_ONLY"));
            }
        }
    }
    (true, None)
}

#[cfg(not(unix))]
fn check_dir_writable_readonly_safe(path: &FsPath) -> (bool, Option<&'static str>) {
    match std::fs::metadata(path) {
        Ok(m) if !m.permissions().readonly() => (true, None),
        Ok(_) => (false, Some("MUSIC_ROOT_READ_ONLY")),
        Err(_) => (false, Some("ROOT_NOT_FOUND")),
    }
}

#[cfg(unix)]
fn available_disk_bytes(path: &FsPath) -> Option<u64> {
    use std::ffi::CString;
    use std::os::unix::ffi::OsStrExt;

    let mut cur = path.to_path_buf();
    while !cur.exists() {
        if !cur.pop() {
            return None;
        }
    }
    let cpath = CString::new(cur.as_os_str().as_bytes()).ok()?;
    let mut st: libc::statvfs = unsafe { std::mem::zeroed() };
    if unsafe { libc::statvfs(cpath.as_ptr(), &mut st) } == 0 {
        #[allow(clippy::unnecessary_cast)]
        Some((st.f_bavail as u64).saturating_mul(st.f_frsize as u64))
    } else {
        None
    }
}

#[cfg(not(unix))]
fn available_disk_bytes(_path: &FsPath) -> Option<u64> {
    None
}

/// Returns sanitized destination root descriptors (strictly zero physical host paths).
pub fn describe_destination_roots(state: &AppState) -> Vec<serde_json::Value> {
    configured_destination_roots(state)
        .into_iter()
        .map(|entry| {
            let (writable, reason) = check_dir_writable_readonly_safe(&entry.physical_path);
            serde_json::json!({
                "root_id": entry.root_id,
                "label": entry.label,
                "kind": entry.kind,
                "writable": writable,
                "read_only_reason": reason,
            })
        })
        .collect()
}

fn resolve_destination_root(
    state: &AppState,
    requested_root_id: Option<&str>,
) -> Result<Option<DestinationRootEntry>, (StatusCode, Json<serde_json::Value>)> {
    let roots = configured_destination_roots(state);
    match requested_root_id.map(str::trim).filter(|s| !s.is_empty()) {
        None | Some("default") => Ok(roots.into_iter().next()),
        Some("none") => Ok(None),
        Some(wanted) => {
            if let Some(found) = roots.into_iter().find(|r| r.root_id == wanted) {
                Ok(Some(found))
            } else {
                Err(v1_error(
                    StatusCode::BAD_REQUEST,
                    "UNKNOWN_DESTINATION_ROOT",
                    &format!("destination_root_id '{wanted}' is not a configured storage root"),
                ))
            }
        }
    }
}

/// GET /api/v1/admin/aircat/roots — Admin view of sanitized destination roots
pub async fn admin_list_aircat_roots_handler(
    State(state): State<AppState>,
) -> Json<serde_json::Value> {
    let roots = describe_destination_roots(&state);
    Json(serde_json::json!({
        "roots": roots,
    }))
}

#[derive(Debug, Deserialize, Default)]
pub struct AdminListPushSessionsQuery {
    pub status: Option<String>,
    pub principal_id: Option<String>,
    pub limit: Option<i64>,
    pub offset: Option<i64>,
}

/// GET /api/v1/admin/aircat/push/sessions — Admin-only paginated view of sanitized AirCat Push sessions
pub async fn admin_list_aircat_push_sessions_handler(
    State(state): State<AppState>,
    axum::extract::Query(query): axum::extract::Query<AdminListPushSessionsQuery>,
) -> Result<Json<serde_json::Value>, (StatusCode, Json<serde_json::Value>)> {
    let limit = query.limit.unwrap_or(50).clamp(1, 100);
    let offset = query.offset.unwrap_or(0).max(0);
    let (records, total) = michi_db::list_aircat_push_sessions_admin(
        &state.db,
        query.status.as_deref(),
        query.principal_id.as_deref(),
        limit,
        offset,
    )
    .await
    .map_err(|e| {
        v1_error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "DATABASE_ERROR",
            &format!("failed to list aircat push sessions: {e}"),
        )
    })?;

    let mut sessions = Vec::with_capacity(records.len());
    for rec in records {
        let ext = michi_db::get_aircat_push_session_ext(&state.db, &rec.session_id)
            .await
            .ok()
            .flatten();
        sessions.push(session_dto(&rec, ext.as_ref()));
    }
    let roots = describe_destination_roots(&state);
    Ok(Json(serde_json::json!({
        "sessions": sessions,
        "total": total,
        "limit": limit,
        "offset": offset,
        "roots": roots,
    })))
}

// ── Session DTO ───────────────────────────────────────────────────────────────

fn session_dto(
    rec: &michi_db::AircatPushSessionRecord,
    ext: Option<&michi_db::AirCatPushSessionExt>,
) -> serde_json::Value {
    // Strictly omit host filesystem paths (staging_rel_path / absolute paths).
    let destination_root_id = ext
        .map(|e| e.destination_root_id.as_str())
        .unwrap_or("default");
    let index_state = ext.map(|e| e.index_state.as_str()).unwrap_or("NONE");
    let receipt_id = ext.and_then(|e| e.receipt_id.as_deref());
    let batch_id = ext.and_then(|e| e.batch_id.as_deref());
    let manifest_digest = ext.and_then(|e| e.manifest_digest.as_deref());
    serde_json::json!({
        "session_id": rec.session_id,
        "owner_principal_id": rec.owner_principal_id,
        "state": rec.state,
        "index_state": index_state,
        "receipt_id": receipt_id,
        "destination_root_id": destination_root_id,
        "batch_id": batch_id,
        "manifest_digest": manifest_digest,
        "filename": rec.safe_filename,
        "declared_size_bytes": rec.declared_size_bytes,
        "received_bytes": rec.received_bytes,
        "expected_sha256": rec.expected_sha256,
        "computed_sha256": rec.computed_sha256,
        "published_track_id": rec.published_track_id,
        "duplicate_of_track_id": rec.duplicate_of_track_id,
        "error_code": rec.error_code,
        "error_message": rec.error_message,
        "can_retry": rec.state == "IMPORT_PENDING",
        "created_at": rec.created_at,
        "updated_at": rec.updated_at,
        "expires_at": rec.expires_at,
    })
}

async fn ensure_principal_push_still_active(
    state: &AppState,
    principal: &AuthenticatedPrincipal,
) -> Result<AuthenticatedPrincipal, (StatusCode, Json<serde_json::Value>)> {
    crate::auth::revalidate_principal_at_mutation_boundary(
        state,
        principal,
        AccessScope::AircatPush,
    )
    .await
}

fn check_owner_or_admin(
    rec: &michi_db::AircatPushSessionRecord,
    principal: &AuthenticatedPrincipal,
) -> Result<(), (StatusCode, Json<serde_json::Value>)> {
    if principal.is_admin() || rec.owner_principal_id == principal.principal_id {
        Ok(())
    } else {
        Err(v1_error(
            StatusCode::FORBIDDEN,
            "SESSION_OWNER_MISMATCH",
            "aircat push session belongs to a different principal",
        ))
    }
}

fn is_session_expired(rec: &michi_db::AircatPushSessionRecord) -> bool {
    match chrono::DateTime::parse_from_rfc3339(&rec.expires_at) {
        Ok(dt) => dt.with_timezone(&Utc) <= Utc::now(),
        Err(_) => true,
    }
}

fn is_path_symlink_free(root: &FsPath, target: &FsPath) -> bool {
    if let Ok(meta) = std::fs::symlink_metadata(root) {
        if meta.file_type().is_symlink() {
            return false;
        }
    }
    let mut cur = target.to_path_buf();
    while cur != root {
        if let Ok(meta) = std::fs::symlink_metadata(&cur) {
            if meta.file_type().is_symlink() {
                return false;
            }
        }
        if !cur.pop() {
            break;
        }
    }
    true
}

fn parse_audio_format_from_ext(filename: &str) -> michi_core::AudioFormat {
    match FsPath::new(filename)
        .extension()
        .and_then(|e| e.to_str())
        .map(|s| s.to_ascii_lowercase())
        .as_deref()
    {
        Some("flac") => michi_core::AudioFormat::Flac,
        Some("wav") => michi_core::AudioFormat::Wav,
        Some("mp3") => michi_core::AudioFormat::Mp3,
        Some("ogg") => michi_core::AudioFormat::Ogg,
        Some("opus") => michi_core::AudioFormat::Opus,
        Some("aac") => michi_core::AudioFormat::Aac,
        Some("m4a") => michi_core::AudioFormat::M4a,
        _ => michi_core::AudioFormat::Unknown,
    }
}

use crate::durable_publish::{
    compute_file_sha256_and_len, file_device_inode, is_read_only_io_error,
    prepare_synced_temp_file, sync_parent_dir, try_hard_link_candidate, HardLinkOutcome,
};

/// Validates audio container magic bytes AND real structural metadata via `infer` + `lofty`
/// (R3-A04: rejects spoofed/non-audio/corrupt files before reaching VERIFIED or publication).
fn validate_audio_payload_and_extract_metadata(
    path: &FsPath,
    safe_filename: &str,
) -> Result<michi_core::AudioMetadata, String> {
    let ext = FsPath::new(safe_filename)
        .extension()
        .and_then(|e| e.to_str())
        .map(|s| s.to_ascii_lowercase())
        .unwrap_or_default();

    let mut header = [0u8; 64];
    let n = {
        let mut f = std::fs::File::open(path).map_err(|e| format!("failed opening audio: {e}"))?;
        f.read(&mut header)
            .map_err(|e| format!("failed reading audio header: {e}"))?
    };
    if n < 12 {
        return Err("file too small to be a valid audio container".to_string());
    }
    let slice = &header[..n];

    let detected = infer::get(slice);
    let magic_ok = match ext.as_str() {
        "flac" => slice.starts_with(b"fLaC"),
        "wav" => slice.starts_with(b"RIFF") && slice.len() >= 12 && &slice[8..12] == b"WAVE",
        "ogg" | "opus" => slice.starts_with(b"OggS"),
        "mp3" => {
            slice.starts_with(b"ID3")
                || (slice[0] == 0xFF && (slice[1] & 0xE0) == 0xE0)
                || detected.map(|t| t.extension() == "mp3").unwrap_or(false)
        }
        "m4a" | "alac" => {
            (slice.len() >= 8 && &slice[4..8] == b"ftyp")
                || detected
                    .map(|t| matches!(t.extension(), "m4a" | "mp4" | "mov"))
                    .unwrap_or(false)
        }
        "aac" => {
            (slice[0] == 0xFF && (slice[1] & 0xF6) == 0xF0)
                || (slice.len() >= 8 && &slice[4..8] == b"ftyp")
                || detected.map(|t| t.extension() == "aac").unwrap_or(false)
        }
        "aiff" => {
            slice.starts_with(b"FORM")
                && slice.len() >= 12
                && (&slice[8..12] == b"AIFF" || &slice[8..12] == b"AIFC")
        }
        _ => false,
    };

    if !magic_ok {
        return Err(format!(
            "audio magic signature does not match declared extension '.{ext}'"
        ));
    }

    // Parse full structural container & tags using lofty (via michi_metadata)
    let meta = michi_metadata::read_metadata(path)
        .map_err(|e| format!("corrupt or invalid audio container: {e}"))?;

    Ok(meta)
}

/// Deterministic in-process fault-injection & barrier checkpoints for R4-A02 / R4-A04 tests.
/// Strictly Rust-level (NEVER exposed via any HTTP route).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AirCatPublishCheckpoint {
    AfterIntentReserved,
    AfterTempSynced,
    BeforePublishFence,
    InsidePublishFenceBeforeHardLink,
    AfterPublishIntentBeforeHardLink,
    AfterHardLinkBeforeFileVisible,
    AfterFileVisibleBeforeIndex,
}

#[async_trait::async_trait]
pub trait AirCatPublishHook: Send + Sync {
    /// Returns `Ok(())` to continue or `Err(reason)` to abort/simulate a crash at this boundary.
    async fn on_checkpoint(&self, cp: AirCatPublishCheckpoint) -> Result<(), String>;
}

/// Deterministic ordered non-colliding candidate filenames for zero-overwrite publication.
fn candidate_filenames_for(safe_filename: &str, expected_sha256: &str) -> Vec<String> {
    let stem = FsPath::new(safe_filename)
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("track");
    let ext = FsPath::new(safe_filename)
        .extension()
        .and_then(|s| s.to_str())
        .unwrap_or("flac");
    let sha_prefix = &expected_sha256[..expected_sha256.len().min(8)];

    let mut candidates = Vec::with_capacity(66);
    candidates.push(safe_filename.to_string());
    candidates.push(format!("{stem}_{sha_prefix}.{ext}"));
    for i in 1..=64u32 {
        candidates.push(format!("{stem}_{sha_prefix}_{i}.{ext}"));
    }
    candidates
}

fn build_track_from_published(
    music_paths: &[PathBuf],
    final_dest: &FsPath,
    safe_filename: &str,
    expected_sha256: &str,
    declared_size_bytes: i64,
    meta: michi_core::AudioMetadata,
) -> michi_core::Track {
    let final_path_str = final_dest.to_string_lossy().to_string();
    // R6-E01: Derive track_id using the same canonical library-relative algorithm as michi-scanner.
    let canonical_dest =
        std::fs::canonicalize(final_dest).unwrap_or_else(|_| final_dest.to_path_buf());
    let track_id = music_paths
        .iter()
        .find_map(|root| {
            let canonical_root = std::fs::canonicalize(root).unwrap_or_else(|_| root.clone());
            if canonical_dest.starts_with(&canonical_root) {
                Some(michi_core::track_id_from_library_path(
                    &canonical_root,
                    &canonical_dest,
                ))
            } else if final_dest.starts_with(root) {
                Some(michi_core::track_id_from_library_path(root, final_dest))
            } else {
                None
            }
        })
        .unwrap_or_else(|| michi_core::track_id_from_path(&final_path_str));
    let now = Utc::now();
    let fallback_title = FsPath::new(safe_filename)
        .file_stem()
        .and_then(|s| s.to_str())
        .map(ToString::to_string);
    let format = if meta.format != michi_core::AudioFormat::Unknown {
        meta.format
    } else {
        parse_audio_format_from_ext(safe_filename)
    };
    let mtime_ns = std::fs::metadata(final_dest)
        .ok()
        .and_then(|m| m.modified().ok())
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|d| d.as_nanos() as i64);

    michi_core::Track {
        id: track_id,
        title: meta.title.or(fallback_title),
        artist: meta.artist,
        album: meta.album,
        album_artist: meta.album_artist,
        duration_ms: meta.duration_ms,
        file_path: final_path_str,
        format,
        sample_rate: meta.sample_rate,
        bit_depth: meta.bit_depth,
        channels: meta.channels,
        artwork_id: None,
        genre: meta.genre,
        year: meta.year,
        track_number: meta.track_number,
        disc_number: meta.disc_number,
        content_hash: Some(expected_sha256.to_string()),
        file_size: u64::try_from(declared_size_bytes).ok(),
        file_mtime_ns: mtime_ns,
        starred: false,
        rating: 0,
        starred_at: None,
        replaygain_track_gain: meta.replaygain_track_gain,
        replaygain_track_peak: meta.replaygain_track_peak,
        created_at: now,
        updated_at: now,
    }
}

// ── Propose Handler (R3-A03) ──────────────────────────────────────────────────

#[derive(Debug, Deserialize)]
pub struct AirCatPushProposeBody {
    pub filename: String,
    pub size_bytes: u64,
    pub expected_sha256: String,
    #[serde(default)]
    pub destination_root_id: Option<String>,
    #[serde(default)]
    pub batch_id: Option<String>,
    #[serde(default)]
    pub manifest_digest: Option<String>,
    /// Explicitly ignored for ownership/trust (V31: owner comes strictly from AuthenticatedPrincipal).
    #[serde(default)]
    pub uploaded_by: Option<String>,
    #[serde(default)]
    pub original_path: Option<String>,
}

/// POST /api/v1/aircat/push/propose
pub async fn aircat_push_propose_handler(
    State(state): State<AppState>,
    Extension(principal): Extension<AuthenticatedPrincipal>,
    Json(body): Json<AirCatPushProposeBody>,
) -> Result<(StatusCode, Json<serde_json::Value>), (StatusCode, Json<serde_json::Value>)> {
    let _ = (&body.uploaded_by, &body.original_path); // Never trusted for ownership or paths.
    let fresh = ensure_principal_push_still_active(&state, &principal).await?;

    let safe_filename = validate_and_sanitize_filename(&body.filename)?;
    if !is_valid_sha256_hex(&body.expected_sha256) {
        return Err(v1_error(
            StatusCode::BAD_REQUEST,
            "INVALID_SHA256",
            "expected_sha256 must be a 64-character hex string",
        ));
    }
    let expected_sha = body.expected_sha256.to_ascii_lowercase();

    let max_file = max_push_file_bytes();
    if body.size_bytes == 0 || body.size_bytes > max_file {
        return Err(v1_error(
            StatusCode::PAYLOAD_TOO_LARGE,
            "FILE_SIZE_OUT_OF_BOUNDS",
            &format!("size_bytes must be between 1 and {max_file}"),
        ));
    }

    let resolved_root = resolve_destination_root(&state, body.destination_root_id.as_deref())?;
    let effective_root_id = resolved_root
        .as_ref()
        .map(|r| r.root_id.clone())
        .unwrap_or_else(|| "none".to_string());
    if !fresh.allows_destination_root(&effective_root_id) {
        return Err(v1_error(
            StatusCode::FORBIDDEN,
            "DESTINATION_ROOT_DENIED",
            &format!(
                "principal is not permitted to push to destination root '{effective_root_id}'"
            ),
        ));
    }

    // Check real available disk space on staging filesystem (R3-A03)
    let st_root = staging_root(&state);
    if let Some(avail) = available_disk_bytes(&st_root) {
        let required = body.size_bytes.saturating_add(min_free_disk_margin_bytes());
        if avail < required {
            return Err(v1_error(
                StatusCode::INSUFFICIENT_STORAGE,
                "INSUFFICIENT_DISK_SPACE",
                "insufficient free disk space on staging filesystem",
            ));
        }
    }

    // Expire ONLY overdue pre-commit sessions without unresolved journals before quota accounting (R4-A03)
    let _ = michi_db::mark_expired_aircat_push_sessions_safe(&state.db).await;

    // Privacy-safe duplicate hash detection (R3-A03 / R3-T017):
    // Never reveal foreign track IDs to principals without catalog.read.
    if let Ok(Some(existing_track_id)) =
        michi_db::find_track_id_by_content_hash(&state.db, &expected_sha).await
    {
        let exposed_id = if fresh.has_scope(AccessScope::CatalogRead) {
            Some(existing_track_id)
        } else {
            None
        };
        return Ok((
            StatusCode::OK,
            Json(serde_json::json!({
                "state": "DUPLICATE",
                "duplicate": true,
                "existing_track_id": exposed_id,
                "expected_sha256": expected_sha,
            })),
        ));
    }

    let session_id = Uuid::new_v4().to_string();
    let now = Utc::now();
    let expires_at = now + Duration::hours(2);
    let staging_rel = format!("{session_id}/{safe_filename}");

    let rec = michi_db::AircatPushSessionRecord {
        session_id: session_id.clone(),
        owner_principal_id: fresh.principal_id.clone(),
        owner_auth_kind: fresh.auth_kind.as_str().to_string(),
        state: "ADMITTED".to_string(),
        filename: body.filename.trim().to_string(),
        safe_filename: safe_filename.clone(),
        declared_size_bytes: body.size_bytes as i64,
        received_bytes: 0,
        expected_sha256: expected_sha,
        computed_sha256: None,
        staging_rel_path: staging_rel,
        published_track_id: None,
        duplicate_of_track_id: None,
        error_code: None,
        error_message: None,
        created_at: now.to_rfc3339(),
        updated_at: now.to_rfc3339(),
        expires_at: expires_at.to_rfc3339(),
    };

    // Transactional quota + active session limit admission under BEGIN IMMEDIATE (R3-A03)
    michi_db::admit_aircat_push_session_atomic(
        &state.db,
        &rec,
        &effective_root_id,
        fresh.grant_revision,
        body.batch_id.as_deref(),
        body.manifest_digest.as_deref(),
        max_push_principal_quota_bytes(),
        max_push_quota_bytes(),
        max_active_sessions_per_principal(),
    )
    .await
    .map_err(|err| match err {
        michi_db::AirCatPushAdmitError::GlobalQuotaExceeded { .. } => v1_error(
            StatusCode::INSUFFICIENT_STORAGE,
            "STAGING_QUOTA_EXCEEDED",
            "global aircat push staging quota exceeded; commit or cancel pending transfers first",
        ),
        michi_db::AirCatPushAdmitError::PrincipalQuotaExceeded { .. } => v1_error(
            StatusCode::INSUFFICIENT_STORAGE,
            "PRINCIPAL_QUOTA_EXCEEDED",
            "per-principal aircat push staging quota exceeded; commit or cancel pending transfers first",
        ),
        michi_db::AirCatPushAdmitError::TooManyActiveSessions { .. } => v1_error(
            StatusCode::TOO_MANY_REQUESTS,
            "TOO_MANY_ACTIVE_SESSIONS",
            "maximum concurrent active aircat push sessions reached for this principal",
        ),
        michi_db::AirCatPushAdmitError::Db(e) => v1_error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "DATABASE_ERROR",
            &format!("failed to admit push session: {e}"),
        ),
    })?;

    let ext = michi_db::get_aircat_push_session_ext(&state.db, &session_id)
        .await
        .ok()
        .flatten();

    Ok((
        StatusCode::CREATED,
        Json(serde_json::json!({
            "session": session_dto(&rec, ext.as_ref()),
            "upload_url": format!("/api/v1/aircat/push/{session_id}/upload"),
            "chunk_url_template": format!("/api/v1/aircat/push/{session_id}/chunks/{{offset}}"),
            "commit_url": format!("/api/v1/aircat/push/{session_id}/commit"),
            "retry_url": format!("/api/v1/aircat/push/{session_id}/retry"),
            "max_file_bytes": max_file,
            "max_chunk_bytes": MAX_SINGLE_CHUNK_BYTES,
        })),
    ))
}

// ── Streaming Full-Body Upload Handler (R3-A03 / R3-A04) ──────────────────────

/// PUT/POST /api/v1/aircat/push/:session_id/upload
pub async fn aircat_push_upload_handler(
    State(state): State<AppState>,
    Extension(principal): Extension<AuthenticatedPrincipal>,
    Path(session_id): Path<String>,
    body: Body,
) -> Result<Json<serde_json::Value>, (StatusCode, Json<serde_json::Value>)> {
    let _fresh = ensure_principal_push_still_active(&state, &principal).await?;

    let rec = michi_db::get_aircat_push_session(&state.db, &session_id)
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
                "aircat push session not found",
            )
        })?;

    check_owner_or_admin(&rec, &principal)?;

    if is_session_expired(&rec) {
        let _ = michi_db::transition_aircat_push_state_cas(
            &state.db,
            &session_id,
            &["ADMITTED", "RECEIVING"],
            "EXPIRED",
            rec.received_bytes,
            None,
            None,
            Some("SESSION_EXPIRED"),
            Some("push session expired"),
            None,
            None,
        )
        .await;
        return Err(v1_error(
            StatusCode::GONE,
            "SESSION_EXPIRED",
            "aircat push session has expired",
        ));
    }

    // Strict CAS ADMITTED -> RECEIVING single-writer guard (R3-A03)
    let transitioned = michi_db::transition_aircat_push_state_cas(
        &state.db,
        &session_id,
        &["ADMITTED"],
        "RECEIVING",
        0,
        None,
        None,
        None,
        None,
        None,
        None,
    )
    .await
    .map_err(|e| {
        v1_error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "DATABASE_ERROR",
            &e.to_string(),
        )
    })?;
    if !transitioned {
        return Err(v1_error(
            StatusCode::CONFLICT,
            "INVALID_SESSION_STATE",
            &format!(
                "cannot start full upload while session is in state '{}' or another upload is already active",
                rec.state
            ),
        ));
    }

    let root = staging_root(&state);
    let dest = staging_file_path(&state, &rec);
    if !is_path_symlink_free(&root, &dest) {
        let _ = michi_db::transition_aircat_push_state_cas(
            &state.db,
            &session_id,
            &["RECEIVING"],
            "FAILED",
            0,
            None,
            None,
            Some("SYMLINK_REJECTED"),
            Some("staging path contains a symlink"),
            None,
            None,
        )
        .await;
        return Err(v1_error(
            StatusCode::FORBIDDEN,
            "SYMLINK_REJECTED",
            "staging path contains a forbidden symlink",
        ));
    }

    if let Some(parent) = dest.parent() {
        tokio::fs::create_dir_all(parent).await.map_err(|e| {
            v1_error(
                StatusCode::INTERNAL_SERVER_ERROR,
                "IO_ERROR",
                &format!("failed to create staging directory: {e}"),
            )
        })?;
    }

    let tmp_dest = dest.with_file_name(format!(".part_{}", rec.safe_filename));
    if !is_path_symlink_free(&root, &tmp_dest) {
        return Err(v1_error(
            StatusCode::FORBIDDEN,
            "SYMLINK_REJECTED",
            "staging temp path contains a forbidden symlink",
        ));
    }

    let mut file = tokio::fs::File::create(&tmp_dest).await.map_err(|e| {
        v1_error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "IO_ERROR",
            &format!("failed to open staging file: {e}"),
        )
    })?;

    let declared_size = rec.declared_size_bytes as u64;
    let mut hasher = Sha256::new();
    let mut received: u64 = 0;
    let mut stream = body.into_data_stream();

    while let Some(chunk_res) = stream.next().await {
        let chunk = match chunk_res {
            Ok(c) => c,
            Err(e) => {
                drop(file);
                let _ = tokio::fs::remove_file(&tmp_dest).await;
                let _ = michi_db::transition_aircat_push_state_cas(
                    &state.db,
                    &session_id,
                    &["RECEIVING"],
                    "FAILED",
                    received as i64,
                    None,
                    None,
                    Some("STREAM_READ_ERROR"),
                    Some("upload stream interrupted"),
                    None,
                    None,
                )
                .await;
                return Err(v1_error(
                    StatusCode::BAD_REQUEST,
                    "STREAM_READ_ERROR",
                    &format!("failed reading upload stream: {e}"),
                ));
            }
        };

        received = received.saturating_add(chunk.len() as u64);
        if received > declared_size {
            drop(file);
            let _ = tokio::fs::remove_file(&tmp_dest).await;
            let _ = michi_db::transition_aircat_push_state_cas(
                &state.db,
                &session_id,
                &["RECEIVING"],
                "FAILED",
                received as i64,
                None,
                None,
                Some("SIZE_EXCEEDED"),
                Some("uploaded bytes exceeded declared_size_bytes"),
                None,
                None,
            )
            .await;
            return Err(v1_error(
                StatusCode::PAYLOAD_TOO_LARGE,
                "SIZE_EXCEEDED",
                "uploaded payload exceeds declared_size_bytes",
            ));
        }

        hasher.update(&chunk);
        if let Err(e) = file.write_all(&chunk).await {
            drop(file);
            let _ = tokio::fs::remove_file(&tmp_dest).await;
            let _ = michi_db::transition_aircat_push_state_cas(
                &state.db,
                &session_id,
                &["RECEIVING"],
                "FAILED",
                received as i64,
                None,
                None,
                Some("IO_ERROR"),
                Some("failed writing staging bytes"),
                None,
                None,
            )
            .await;
            return Err(v1_error(
                StatusCode::INTERNAL_SERVER_ERROR,
                "IO_ERROR",
                &format!("failed writing staging file: {e}"),
            ));
        }
    }

    if let Err(e) = file.sync_all().await {
        drop(file);
        let _ = tokio::fs::remove_file(&tmp_dest).await;
        return Err(v1_error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "IO_ERROR",
            &format!("failed syncing staging file: {e}"),
        ));
    }
    drop(file);

    let computed_sha = hex::encode(hasher.finalize());
    if received != declared_size {
        let _ = tokio::fs::remove_file(&tmp_dest).await;
        let _ = michi_db::transition_aircat_push_state_cas(
            &state.db,
            &session_id,
            &["RECEIVING"],
            "FAILED",
            received as i64,
            Some(&computed_sha),
            None,
            Some("SIZE_MISMATCH"),
            Some("uploaded size does not match declared_size_bytes"),
            None,
            None,
        )
        .await;
        return Err(v1_error(
            StatusCode::BAD_REQUEST,
            "SIZE_MISMATCH",
            "uploaded byte length does not match declared_size_bytes",
        ));
    }

    if computed_sha != rec.expected_sha256 {
        let _ = tokio::fs::remove_file(&tmp_dest).await;
        let _ = michi_db::transition_aircat_push_state_cas(
            &state.db,
            &session_id,
            &["RECEIVING"],
            "FAILED",
            received as i64,
            Some(&computed_sha),
            None,
            Some("HASH_MISMATCH"),
            Some("computed SHA-256 does not match expected_sha256"),
            None,
            None,
        )
        .await;
        return Err(v1_error(
            StatusCode::BAD_REQUEST,
            "HASH_MISMATCH",
            "computed SHA-256 digest does not match expected_sha256",
        ));
    }

    // R3-A04: Validate real audio container magic & structural integrity BEFORE marking VERIFIED
    let tmp_for_val = tmp_dest.clone();
    let safe_for_val = rec.safe_filename.clone();
    let validation = tokio::task::spawn_blocking(move || {
        validate_audio_payload_and_extract_metadata(&tmp_for_val, &safe_for_val)
    })
    .await
    .map_err(|e| {
        v1_error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "VALIDATION_TASK_FAILED",
            &format!("audio validation task failed: {e}"),
        )
    })?;
    if let Err(reason) = validation {
        let _ = tokio::fs::remove_file(&tmp_dest).await;
        let _ = michi_db::transition_aircat_push_state_cas(
            &state.db,
            &session_id,
            &["RECEIVING"],
            "FAILED",
            received as i64,
            Some(&computed_sha),
            None,
            Some("INVALID_AUDIO_CONTENT"),
            Some(&reason),
            None,
            None,
        )
        .await;
        return Err(v1_error(
            StatusCode::UNSUPPORTED_MEDIA_TYPE,
            "INVALID_AUDIO_CONTENT",
            &reason,
        ));
    }

    // Re-verify principal grant before finalizing VERIFIED (V36 revocation fencing)
    if let Err(err) = ensure_principal_push_still_active(&state, &principal).await {
        let _ = tokio::fs::remove_file(&tmp_dest).await;
        let _ = michi_db::transition_aircat_push_state_cas(
            &state.db,
            &session_id,
            &["RECEIVING"],
            "CANCELLED",
            0,
            None,
            None,
            Some("GRANT_REVOKED"),
            Some("principal grant revoked during upload"),
            None,
            None,
        )
        .await;
        return Err(err);
    }

    tokio::fs::rename(&tmp_dest, &dest).await.map_err(|e| {
        v1_error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "IO_ERROR",
            &format!("failed finalizing staged file: {e}"),
        )
    })?;

    let verified_ok = michi_db::transition_aircat_push_state_cas(
        &state.db,
        &session_id,
        &["RECEIVING"],
        "VERIFIED",
        received as i64,
        Some(&computed_sha),
        None,
        None,
        None,
        None,
        None,
    )
    .await
    .map_err(|e| {
        v1_error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "DATABASE_ERROR",
            &e.to_string(),
        )
    })?;
    if !verified_ok {
        return Err(v1_error(
            StatusCode::CONFLICT,
            "STATE_TRANSITION_CONFLICT",
            "session state changed concurrently during upload finalization",
        ));
    }

    let updated = michi_db::get_aircat_push_session(&state.db, &session_id)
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
                StatusCode::INTERNAL_SERVER_ERROR,
                "DATABASE_ERROR",
                "verified session missing after update",
            )
        })?;
    let ext = michi_db::get_aircat_push_session_ext(&state.db, &session_id)
        .await
        .ok()
        .flatten();

    Ok(Json(serde_json::json!({
        "session": session_dto(&updated, ext.as_ref()),
    })))
}

// ── Resumable Chunk/Range Upload Handler (R3-A03) ─────────────────────────────

/// PUT /api/v1/aircat/push/:session_id/chunks/:offset
///
/// Resumable, idempotent byte-range upload backed by `aircat_push_chunks`.
/// Automatically finalizes and verifies the full file once contiguous chunks cover `[0, declared_size)`.
pub async fn aircat_push_chunk_handler(
    State(state): State<AppState>,
    Extension(principal): Extension<AuthenticatedPrincipal>,
    Path((session_id, offset)): Path<(String, u64)>,
    headers: HeaderMap,
    body: Body,
) -> Result<Json<serde_json::Value>, (StatusCode, Json<serde_json::Value>)> {
    let _fresh = ensure_principal_push_still_active(&state, &principal).await?;

    let rec = michi_db::get_aircat_push_session(&state.db, &session_id)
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
                "aircat push session not found",
            )
        })?;

    check_owner_or_admin(&rec, &principal)?;

    if is_session_expired(&rec) {
        let _ = michi_db::transition_aircat_push_state_cas(
            &state.db,
            &session_id,
            &["ADMITTED", "RECEIVING"],
            "EXPIRED",
            rec.received_bytes,
            None,
            None,
            Some("SESSION_EXPIRED"),
            Some("push session expired"),
            None,
            None,
        )
        .await;
        return Err(v1_error(
            StatusCode::GONE,
            "SESSION_EXPIRED",
            "aircat push session has expired",
        ));
    }

    if !matches!(rec.state.as_str(), "ADMITTED" | "RECEIVING") {
        return Err(v1_error(
            StatusCode::CONFLICT,
            "INVALID_SESSION_STATE",
            &format!(
                "cannot upload chunks while session is in state '{}'",
                rec.state
            ),
        ));
    }

    let declared_size = rec.declared_size_bytes as u64;
    if offset >= declared_size {
        return Err(v1_error(
            StatusCode::BAD_REQUEST,
            "CHUNK_OFFSET_OUT_OF_RANGE",
            "chunk offset must be strictly less than declared_size_bytes",
        ));
    }

    let chunk_bytes = axum::body::to_bytes(body, MAX_SINGLE_CHUNK_BYTES as usize)
        .await
        .map_err(|e| {
            v1_error(
                StatusCode::PAYLOAD_TOO_LARGE,
                "CHUNK_TOO_LARGE",
                &format!("chunk body exceeded limit or failed read: {e}"),
            )
        })?;

    let chunk_len = chunk_bytes.len() as u64;
    if chunk_len == 0 {
        return Err(v1_error(
            StatusCode::BAD_REQUEST,
            "EMPTY_CHUNK",
            "chunk body must be non-empty",
        ));
    }
    if offset.saturating_add(chunk_len) > declared_size {
        return Err(v1_error(
            StatusCode::PAYLOAD_TOO_LARGE,
            "CHUNK_EXCEEDS_DECLARED_SIZE",
            "chunk offset + length exceeds declared_size_bytes",
        ));
    }

    let chunk_sha = hex::encode(Sha256::digest(&chunk_bytes));
    if let Some(expected_hdr) = headers
        .get("x-chunk-sha256")
        .and_then(|v| v.to_str().ok())
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        if !expected_hdr.eq_ignore_ascii_case(&chunk_sha) {
            return Err(v1_error(
                StatusCode::BAD_REQUEST,
                "CHUNK_HASH_MISMATCH",
                "chunk payload SHA-256 does not match X-Chunk-Sha256 header",
            ));
        }
    }

    // Move ADMITTED -> RECEIVING atomically on first chunk
    if rec.state == "ADMITTED" {
        let _ = michi_db::transition_aircat_push_state_cas(
            &state.db,
            &session_id,
            &["ADMITTED"],
            "RECEIVING",
            rec.received_bytes,
            None,
            None,
            None,
            None,
            None,
            None,
        )
        .await;
    }

    let root = staging_root(&state);
    let dest = staging_file_path(&state, &rec);
    let tmp_dest = dest.with_file_name(format!(".part_{}", rec.safe_filename));
    if !is_path_symlink_free(&root, &dest) || !is_path_symlink_free(&root, &tmp_dest) {
        return Err(v1_error(
            StatusCode::FORBIDDEN,
            "SYMLINK_REJECTED",
            "staging path contains a forbidden symlink",
        ));
    }

    // Record chunk atomically first so conflicts/overlaps fail BEFORE mutating staged bytes!
    let record_outcome = michi_db::record_aircat_push_chunk_atomic(
        &state.db,
        &session_id,
        offset as i64,
        chunk_len as i64,
        &chunk_sha,
    )
    .await
    .map_err(|e| {
        v1_error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "DATABASE_ERROR",
            &e.to_string(),
        )
    })?;

    let (idempotent, total_received) = match record_outcome {
        michi_db::AirCatChunkRecordOutcome::Conflict => {
            return Err(v1_error(
                StatusCode::CONFLICT,
                "CHUNK_CONFLICT",
                "a different chunk payload was already recorded at this offset",
            ));
        }
        michi_db::AirCatChunkRecordOutcome::OverlapConflict => {
            return Err(v1_error(
                StatusCode::CONFLICT,
                "CHUNK_OVERLAP_CONFLICT",
                "chunk byte range overlaps an existing recorded chunk",
            ));
        }
        michi_db::AirCatChunkRecordOutcome::Idempotent {
            total_received_bytes,
        } => (true, total_received_bytes),
        michi_db::AirCatChunkRecordOutcome::Recorded {
            total_received_bytes,
        } => {
            if let Some(parent) = tmp_dest.parent() {
                tokio::fs::create_dir_all(parent).await.map_err(|e| {
                    v1_error(
                        StatusCode::INTERNAL_SERVER_ERROR,
                        "IO_ERROR",
                        &format!("failed creating staging dir: {e}"),
                    )
                })?;
            }
            let tmp_write = tmp_dest.clone();
            let bytes_vec = chunk_bytes.to_vec();
            tokio::task::spawn_blocking(move || -> std::io::Result<()> {
                let mut f = std::fs::OpenOptions::new()
                    .create(true)
                    .write(true)
                    .truncate(false)
                    .open(&tmp_write)?;
                f.seek(SeekFrom::Start(offset))?;
                f.write_all(&bytes_vec)?;
                f.sync_data()?;
                Ok(())
            })
            .await
            .map_err(|e| {
                v1_error(
                    StatusCode::INTERNAL_SERVER_ERROR,
                    "IO_ERROR",
                    &format!("chunk write task failed: {e}"),
                )
            })?
            .map_err(|e| {
                v1_error(
                    StatusCode::INTERNAL_SERVER_ERROR,
                    "IO_ERROR",
                    &format!("failed writing staged chunk: {e}"),
                )
            })?;
            (false, total_received_bytes)
        }
    };

    // Check if contiguous chunks now cover [0, declared_size) completely
    let chunks = michi_db::list_aircat_push_chunks(&state.db, &session_id)
        .await
        .map_err(|e| {
            v1_error(
                StatusCode::INTERNAL_SERVER_ERROR,
                "DATABASE_ERROR",
                &e.to_string(),
            )
        })?;
    let next_missing = compute_next_missing_offset(&chunks, declared_size as i64);

    if next_missing == declared_size as i64 && total_received == declared_size as i64 {
        let tmp_check = tmp_dest.clone();
        let safe_name = rec.safe_filename.clone();
        let expected_sha = rec.expected_sha256.clone();

        let (computed_sha, actual_len) =
            tokio::task::spawn_blocking(move || compute_file_sha256_and_len(&tmp_check))
                .await
                .map_err(|e| {
                    v1_error(
                        StatusCode::INTERNAL_SERVER_ERROR,
                        "IO_ERROR",
                        &format!("hash verify task failed: {e}"),
                    )
                })?
                .map_err(|e| {
                    v1_error(
                        StatusCode::INTERNAL_SERVER_ERROR,
                        "IO_ERROR",
                        &format!("failed reading assembled chunks: {e}"),
                    )
                })?;

        if actual_len != declared_size || !computed_sha.eq_ignore_ascii_case(&expected_sha) {
            let _ = tokio::fs::remove_file(&tmp_dest).await;
            let _ = michi_db::transition_aircat_push_state_cas(
                &state.db,
                &session_id,
                &["RECEIVING"],
                "FAILED",
                actual_len as i64,
                Some(&computed_sha),
                None,
                Some("HASH_MISMATCH"),
                Some("assembled chunks failed size or SHA-256 verification"),
                None,
                None,
            )
            .await;
            return Err(v1_error(
                StatusCode::BAD_REQUEST,
                "HASH_MISMATCH",
                "assembled chunks do not match expected_sha256 or declared_size_bytes",
            ));
        }

        let tmp_val = tmp_dest.clone();
        let validation = tokio::task::spawn_blocking(move || {
            validate_audio_payload_and_extract_metadata(&tmp_val, &safe_name)
        })
        .await
        .map_err(|e| {
            v1_error(
                StatusCode::INTERNAL_SERVER_ERROR,
                "VALIDATION_TASK_FAILED",
                &e.to_string(),
            )
        })?;
        if let Err(reason) = validation {
            let _ = tokio::fs::remove_file(&tmp_dest).await;
            let _ = michi_db::transition_aircat_push_state_cas(
                &state.db,
                &session_id,
                &["RECEIVING"],
                "FAILED",
                actual_len as i64,
                Some(&computed_sha),
                None,
                Some("INVALID_AUDIO_CONTENT"),
                Some(&reason),
                None,
                None,
            )
            .await;
            return Err(v1_error(
                StatusCode::UNSUPPORTED_MEDIA_TYPE,
                "INVALID_AUDIO_CONTENT",
                &reason,
            ));
        }

        ensure_principal_push_still_active(&state, &principal).await?;

        tokio::fs::rename(&tmp_dest, &dest).await.map_err(|e| {
            v1_error(
                StatusCode::INTERNAL_SERVER_ERROR,
                "IO_ERROR",
                &format!("failed finalizing assembled staged file: {e}"),
            )
        })?;

        let _ = michi_db::transition_aircat_push_state_cas(
            &state.db,
            &session_id,
            &["RECEIVING"],
            "VERIFIED",
            actual_len as i64,
            Some(&computed_sha),
            None,
            None,
            None,
            None,
            None,
        )
        .await
        .map_err(|e| {
            v1_error(
                StatusCode::INTERNAL_SERVER_ERROR,
                "DATABASE_ERROR",
                &e.to_string(),
            )
        })?;
    }

    let updated = michi_db::get_aircat_push_session(&state.db, &session_id)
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
                "session missing after chunk write",
            )
        })?;
    let ext = michi_db::get_aircat_push_session_ext(&state.db, &session_id)
        .await
        .ok()
        .flatten();

    Ok(Json(serde_json::json!({
        "session": session_dto(&updated, ext.as_ref()),
        "chunk_offset": offset,
        "chunk_len": chunk_len,
        "chunk_sha256": chunk_sha,
        "idempotent": idempotent,
        "next_missing_offset": next_missing,
    })))
}

fn compute_next_missing_offset(
    chunks: &[michi_db::AirCatPushChunkRecord],
    declared_size: i64,
) -> i64 {
    let mut cursor: i64 = 0;
    for ch in chunks {
        if ch.chunk_offset > cursor {
            break;
        }
        let end = ch.chunk_offset.saturating_add(ch.chunk_len);
        if end > cursor {
            cursor = end;
        }
        if cursor >= declared_size {
            return declared_size;
        }
    }
    cursor.min(declared_size)
}

// ── Commit & Retry Core (R3-A04 / R3-A05) ─────────────────────────────────────

async fn execute_commit_or_retry(
    state: &AppState,
    principal: &AuthenticatedPrincipal,
    session_id: &str,
    allow_import_pending_retry: bool,
    override_root_id: Option<&str>,
) -> Result<(StatusCode, Json<serde_json::Value>), (StatusCode, Json<serde_json::Value>)> {
    execute_commit_or_retry_with_hook(
        state,
        principal,
        session_id,
        allow_import_pending_retry,
        override_root_id,
        None,
    )
    .await
}

/// R4-A02 / R4-A04: Durable 6-phase AirCat Push publication (`INTENT_RESERVED -> TEMP_SYNCED ->
/// PUBLISH_INTENT -> FILE_VISIBLE -> INDEX_PENDING -> INDEXED`) guarded by `PublicationFence`
/// and optional Rust-only test fault-injection hook (never exposed over HTTP).
pub async fn execute_commit_or_retry_with_hook(
    state: &AppState,
    principal: &AuthenticatedPrincipal,
    session_id: &str,
    allow_import_pending_retry: bool,
    override_root_id: Option<&str>,
    hook: Option<std::sync::Arc<dyn AirCatPublishHook>>,
) -> Result<(StatusCode, Json<serde_json::Value>), (StatusCode, Json<serde_json::Value>)> {
    let fresh = ensure_principal_push_still_active(state, principal).await?;

    let rec = michi_db::get_aircat_push_session(&state.db, session_id)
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
                "aircat push session not found",
            )
        })?;

    check_owner_or_admin(&rec, &fresh)?;
    let ext = michi_db::get_aircat_push_session_ext(&state.db, session_id)
        .await
        .map_err(|e| {
            v1_error(
                StatusCode::INTERNAL_SERVER_ERROR,
                "DATABASE_ERROR",
                &e.to_string(),
            )
        })?;

    if rec.state == "PUBLISHED" {
        return Ok((
            StatusCode::OK,
            Json(serde_json::json!({
                "session": session_dto(&rec, ext.as_ref()),
                "track_id": rec.published_track_id,
                "idempotent": true,
            })),
        ));
    }
    if rec.state == "IMPORT_PENDING" && !allow_import_pending_retry {
        let reason = rec.error_code.as_deref().unwrap_or("MUSIC_ROOT_READ_ONLY");
        return Ok((
            StatusCode::ACCEPTED,
            Json(serde_json::json!({
                "session": session_dto(&rec, ext.as_ref()),
                "reason": reason,
                "idempotent": true,
            })),
        ));
    }

    let allowed_from: &[&str] = if allow_import_pending_retry {
        &["VERIFIED", "IMPORT_PENDING"]
    } else {
        &["VERIFIED"]
    };

    if !allowed_from.contains(&rec.state.as_str()) {
        return Err(v1_error(
            StatusCode::CONFLICT,
            "INVALID_SESSION_STATE",
            &format!("cannot commit session in state '{}'", rec.state),
        ));
    }

    let requested_root =
        override_root_id.or_else(|| ext.as_ref().map(|e| e.destination_root_id.as_str()));
    let resolved_root = resolve_destination_root(state, requested_root)?;
    let effective_root_id = resolved_root
        .as_ref()
        .map(|r| r.root_id.clone())
        .unwrap_or_else(|| "none".to_string());

    if !fresh.allows_destination_root(&effective_root_id) {
        return Err(v1_error(
            StatusCode::FORBIDDEN,
            "DESTINATION_ROOT_DENIED",
            &format!(
                "principal is not permitted to commit to destination root '{effective_root_id}'"
            ),
        ));
    }

    if override_root_id.is_some() {
        michi_db::update_aircat_push_destination_root(&state.db, session_id, &effective_root_id)
            .await
            .map_err(|e| {
                v1_error(
                    StatusCode::INTERNAL_SERVER_ERROR,
                    "DATABASE_ERROR",
                    &e.to_string(),
                )
            })?;
    }

    // Acquire exclusive COMMITTING transition via CAS
    let transitioned = michi_db::transition_aircat_push_state_cas(
        &state.db,
        session_id,
        allowed_from,
        "COMMITTING",
        rec.received_bytes,
        rec.computed_sha256.as_deref(),
        None,
        None,
        None,
        None,
        None,
    )
    .await
    .map_err(|e| {
        v1_error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "DATABASE_ERROR",
            &e.to_string(),
        )
    })?;
    if !transitioned {
        return Err(v1_error(
            StatusCode::CONFLICT,
            "COMMIT_ALREADY_IN_PROGRESS",
            "session state changed concurrently during commit",
        ));
    }

    let st_root = staging_root(state);
    let staged = staging_file_path(state, &rec);
    if !is_path_symlink_free(&st_root, &staged) {
        let _ = michi_db::transition_aircat_push_state_cas(
            &state.db,
            session_id,
            &["COMMITTING"],
            "FAILED",
            rec.received_bytes,
            rec.computed_sha256.as_deref(),
            None,
            Some("SYMLINK_REJECTED"),
            Some("staging path contains a forbidden symlink"),
            None,
            None,
        )
        .await;
        return Err(v1_error(
            StatusCode::FORBIDDEN,
            "SYMLINK_REJECTED",
            "staging path contains a forbidden symlink",
        ));
    }

    if !staged.is_file() {
        let _ = michi_db::transition_aircat_push_state_cas(
            &state.db,
            session_id,
            &["COMMITTING"],
            "FAILED",
            rec.received_bytes,
            rec.computed_sha256.as_deref(),
            None,
            Some("STAGING_FILE_MISSING"),
            Some("verified staging artifact is missing on disk"),
            None,
            None,
        )
        .await;
        return Err(v1_error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "STAGING_FILE_MISSING",
            "verified staging artifact is missing on disk",
        ));
    }

    // Re-verify staged bytes SHA-256 + length + audio metadata right before publish (TOCTOU defense)
    let staged_for_check = staged.clone();
    let safe_for_check = rec.safe_filename.clone();
    let expected_sha_for_check = rec.expected_sha256.clone();
    let declared_len_u64 = rec.declared_size_bytes as u64;

    let validated_meta = tokio::task::spawn_blocking(
        move || -> Result<michi_core::AudioMetadata, (StatusCode, &'static str, String)> {
            let (sha, len) = compute_file_sha256_and_len(&staged_for_check).map_err(|e| {
                (
                    StatusCode::INTERNAL_SERVER_ERROR,
                    "IO_ERROR",
                    format!("failed re-verifying staged file: {e}"),
                )
            })?;
            if len != declared_len_u64 || !sha.eq_ignore_ascii_case(&expected_sha_for_check) {
                return Err((
                    StatusCode::CONFLICT,
                    "STAGING_TAMPERED",
                    "staged file size or SHA-256 no longer matches verified session digest"
                        .to_string(),
                ));
            }
            validate_audio_payload_and_extract_metadata(&staged_for_check, &safe_for_check).map_err(
                |reason| {
                    (
                        StatusCode::UNSUPPORTED_MEDIA_TYPE,
                        "INVALID_AUDIO_CONTENT",
                        reason,
                    )
                },
            )
        },
    )
    .await
    .map_err(|e| {
        v1_error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "VALIDATION_TASK_FAILED",
            &e.to_string(),
        )
    })?;

    let audio_meta = match validated_meta {
        Ok(m) => m,
        Err((status, code, msg)) => {
            let _ = michi_db::transition_aircat_push_state_cas(
                &state.db,
                session_id,
                &["COMMITTING"],
                "FAILED",
                rec.received_bytes,
                rec.computed_sha256.as_deref(),
                None,
                Some(code),
                Some(&msg),
                None,
                None,
            )
            .await;
            return Err(v1_error(status, code, &msg));
        }
    };

    // No destination root configured -> IMPORT_PENDING (NO_WRITABLE_MUSIC_ROOT)
    let Some(root_entry) = resolved_root else {
        michi_db::transition_aircat_push_state_cas(
            &state.db,
            session_id,
            &["COMMITTING"],
            "IMPORT_PENDING",
            rec.received_bytes,
            rec.computed_sha256.as_deref(),
            None,
            Some("NO_WRITABLE_MUSIC_ROOT"),
            Some("no destination root configured; verified file retained safely in staging"),
            Some("STAGED_ONLY"),
            None,
        )
        .await
        .map_err(|e| {
            v1_error(
                StatusCode::INTERNAL_SERVER_ERROR,
                "DATABASE_ERROR",
                &e.to_string(),
            )
        })?;
        let updated = michi_db::get_aircat_push_session(&state.db, session_id)
            .await
            .map_err(|e| {
                v1_error(
                    StatusCode::INTERNAL_SERVER_ERROR,
                    "DATABASE_ERROR",
                    &e.to_string(),
                )
            })?
            .unwrap_or(rec);
        let ext_now = michi_db::get_aircat_push_session_ext(&state.db, session_id)
            .await
            .ok()
            .flatten();
        return Ok((
            StatusCode::ACCEPTED,
            Json(serde_json::json!({
                "session": session_dto(&updated, ext_now.as_ref()),
                "reason": "NO_WRITABLE_MUSIC_ROOT",
            })),
        ));
    };

    let incoming_dir = root_entry.physical_path.join("aircat_incoming");
    if let Err(e) = tokio::fs::create_dir_all(&incoming_dir).await {
        if is_read_only_io_error(&e) {
            michi_db::transition_aircat_push_state_cas(
                &state.db,
                session_id,
                &["COMMITTING"],
                "IMPORT_PENDING",
                rec.received_bytes,
                rec.computed_sha256.as_deref(),
                None,
                Some("MUSIC_ROOT_READ_ONLY"),
                Some(
                    "destination music root is read-only; verified file retained safely in staging",
                ),
                Some("STAGED_ONLY"),
                None,
            )
            .await
            .map_err(|db_err| {
                v1_error(
                    StatusCode::INTERNAL_SERVER_ERROR,
                    "DATABASE_ERROR",
                    &db_err.to_string(),
                )
            })?;
            let updated = michi_db::get_aircat_push_session(&state.db, session_id)
                .await
                .map_err(|db_err| {
                    v1_error(
                        StatusCode::INTERNAL_SERVER_ERROR,
                        "DATABASE_ERROR",
                        &db_err.to_string(),
                    )
                })?
                .unwrap_or(rec);
            let ext_now = michi_db::get_aircat_push_session_ext(&state.db, session_id)
                .await
                .ok()
                .flatten();
            return Ok((
                StatusCode::ACCEPTED,
                Json(serde_json::json!({
                    "session": session_dto(&updated, ext_now.as_ref()),
                    "reason": "MUSIC_ROOT_READ_ONLY",
                })),
            ));
        }
        let _ = michi_db::transition_aircat_push_state_cas(
            &state.db,
            session_id,
            &["COMMITTING"],
            "VERIFIED",
            rec.received_bytes,
            rec.computed_sha256.as_deref(),
            None,
            Some("IO_ERROR"),
            Some("failed preparing incoming directory"),
            None,
            None,
        )
        .await;
        return Err(v1_error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "IO_ERROR",
            &format!("failed preparing incoming directory: {e}"),
        ));
    }

    if !is_path_symlink_free(&root_entry.physical_path, &incoming_dir) {
        let _ = michi_db::transition_aircat_push_state_cas(
            &state.db,
            session_id,
            &["COMMITTING"],
            "FAILED",
            rec.received_bytes,
            rec.computed_sha256.as_deref(),
            None,
            Some("SYMLINK_REJECTED"),
            Some("destination incoming path contains a forbidden symlink"),
            None,
            None,
        )
        .await;
        return Err(v1_error(
            StatusCode::FORBIDDEN,
            "SYMLINK_REJECTED",
            "music incoming path contains a forbidden symlink",
        ));
    }

    // R4-A02 Step 1: Write durable `INTENT_RESERVED` with deterministic temp filename BEFORE
    // creating any file on the destination filesystem.
    let now_iso = Utc::now().to_rfc3339();
    let nonce = Uuid::new_v4().simple().to_string();
    let temp_rel = format!(".michi-tmp-{session_id}-{nonce}");
    let temp_path = incoming_dir.join(&temp_rel);
    let mut journal = michi_db::AirCatPushJournalV2 {
        session_id: session_id.to_string(),
        destination_root_id: root_entry.root_id.clone(),
        staging_path: staged.to_string_lossy().to_string(),
        temp_dest_path: Some(temp_path.to_string_lossy().to_string()),
        final_dest_path: None,
        candidate_rel_path: Some(rec.safe_filename.clone()),
        temp_rel_path: Some(temp_rel),
        attempt_seq: 1,
        device_inode: None,
        quarantine_reason: None,
        expected_sha256: rec.expected_sha256.clone(),
        expected_size_bytes: rec.declared_size_bytes,
        owner_principal_id: rec.owner_principal_id.clone(),
        grant_revision: fresh.grant_revision,
        phase: "INTENT_RESERVED".to_string(),
        track_id: None,
        error_code: None,
        error_message: None,
        created_at: now_iso.clone(),
        updated_at: now_iso,
    };
    michi_db::upsert_aircat_push_journal_v2(&state.db, &journal)
        .await
        .map_err(|e| {
            v1_error(
                StatusCode::INTERNAL_SERVER_ERROR,
                "DATABASE_ERROR",
                &format!("failed writing INTENT_RESERVED journal: {e}"),
            )
        })?;

    if let Some(ref hk) = hook {
        if let Err(reason) = hk
            .on_checkpoint(AirCatPublishCheckpoint::AfterIntentReserved)
            .await
        {
            return Err(v1_error(
                StatusCode::INTERNAL_SERVER_ERROR,
                "INJECTED_CRASH",
                &reason,
            ));
        }
    }

    // R4-A02 Step 2: Copy + SHA-256 verify + fsync into exclusive `O_NOFOLLOW` temp file
    // (executed OUTSIDE the revocation fence so multi-GB disk I/O never stalls revocations).
    let staged_copy = staged.clone();
    let temp_copy = temp_path.clone();
    let sha_copy = rec.expected_sha256.clone();
    let temp_res = tokio::task::spawn_blocking(move || {
        prepare_synced_temp_file(&staged_copy, &temp_copy, &sha_copy)
    })
    .await
    .map_err(|e| {
        v1_error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "IO_ERROR",
            &format!("temp sync task failed: {e}"),
        )
    })?;

    if let Err(e) = temp_res {
        if is_read_only_io_error(&e) {
            journal.phase = "IMPORT_PENDING".to_string();
            journal.error_code = Some("MUSIC_ROOT_READ_ONLY".to_string());
            journal.error_message =
                Some("destination mount is read-only; staged file retained".to_string());
            let _ = michi_db::upsert_aircat_push_journal_v2(&state.db, &journal).await;
            michi_db::transition_aircat_push_state_cas(
                &state.db,
                session_id,
                &["COMMITTING"],
                "IMPORT_PENDING",
                rec.received_bytes,
                rec.computed_sha256.as_deref(),
                None,
                Some("MUSIC_ROOT_READ_ONLY"),
                Some("destination mount is read-only; verified file safely held in staging for retry"),
                Some("STAGED_ONLY"),
                None,
            )
            .await
            .map_err(|db_err| {
                v1_error(
                    StatusCode::INTERNAL_SERVER_ERROR,
                    "DATABASE_ERROR",
                    &db_err.to_string(),
                )
            })?;
            let updated = michi_db::get_aircat_push_session(&state.db, session_id)
                .await
                .map_err(|db_err| {
                    v1_error(
                        StatusCode::INTERNAL_SERVER_ERROR,
                        "DATABASE_ERROR",
                        &db_err.to_string(),
                    )
                })?
                .unwrap_or(rec);
            let ext_now = michi_db::get_aircat_push_session_ext(&state.db, session_id)
                .await
                .ok()
                .flatten();
            return Ok((
                StatusCode::ACCEPTED,
                Json(serde_json::json!({
                    "session": session_dto(&updated, ext_now.as_ref()),
                    "reason": "MUSIC_ROOT_READ_ONLY",
                })),
            ));
        }
        journal.phase = "FAILED".to_string();
        journal.error_code = Some("IO_ERROR".to_string());
        journal.error_message = Some(e.to_string());
        let _ = michi_db::upsert_aircat_push_journal_v2(&state.db, &journal).await;
        let _ = michi_db::transition_aircat_push_state_cas(
            &state.db,
            session_id,
            &["COMMITTING"],
            "VERIFIED",
            rec.received_bytes,
            rec.computed_sha256.as_deref(),
            None,
            Some("IO_ERROR"),
            Some("failed staging temp file in destination root"),
            None,
            None,
        )
        .await;
        return Err(v1_error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "IO_ERROR",
            &format!("failed preparing synced temp file: {e}"),
        ));
    }

    // Persist `TEMP_SYNCED` + exact `(dev, ino)` of our exclusive temp file BEFORE entering
    // the publication fence so `PUBLISH_INTENT` recovery can cryptographically/inode-verify ownership.
    journal.device_inode = file_device_inode(&temp_path);
    journal.phase = "TEMP_SYNCED".to_string();
    michi_db::upsert_aircat_push_journal_v2(&state.db, &journal)
        .await
        .map_err(|e| {
            v1_error(
                StatusCode::INTERNAL_SERVER_ERROR,
                "DATABASE_ERROR",
                &format!("failed persisting TEMP_SYNCED journal: {e}"),
            )
        })?;

    if let Some(ref hk) = hook {
        if let Err(reason) = hk
            .on_checkpoint(AirCatPublishCheckpoint::AfterTempSynced)
            .await
        {
            return Err(v1_error(
                StatusCode::INTERNAL_SERVER_ERROR,
                "INJECTED_CRASH",
                &reason,
            ));
        }
        if let Err(reason) = hk
            .on_checkpoint(AirCatPublishCheckpoint::BeforePublishFence)
            .await
        {
            return Err(v1_error(
                StatusCode::INTERNAL_SERVER_ERROR,
                "INJECTED_CRASH",
                &reason,
            ));
        }
    }

    // R4-A04 Step 3: Enter linearizable `PublicationFence` (shared global-policy + per-principal
    // read guard) for the brief atomic publish window (`PUBLISH_INTENT -> hard_link -> FILE_VISIBLE`).
    let final_dest: PathBuf = {
        let _publish_fence = state
            .publication_fence
            .lock_publish(&fresh.principal_id)
            .await;

        if let Some(ref hk) = hook {
            if let Err(reason) = hk
                .on_checkpoint(AirCatPublishCheckpoint::InsidePublishFenceBeforeHardLink)
                .await
            {
                return Err(v1_error(
                    StatusCode::INTERNAL_SERVER_ERROR,
                    "INJECTED_CRASH",
                    &reason,
                ));
            }
        }

        // Re-check revocation, grant revision, global policy, and allowlist INSIDE the fence!
        let fenced_principal = match ensure_principal_push_still_active(state, principal).await {
            Ok(p) => p,
            Err(err) => {
                let _ = tokio::fs::remove_file(&temp_path).await;
                journal.phase = "ROLLED_BACK".to_string();
                journal.error_code = Some("GRANT_REVOKED".to_string());
                journal.error_message =
                    Some("grant or policy revoked inside publication fence".to_string());
                let _ = michi_db::upsert_aircat_push_journal_v2(&state.db, &journal).await;
                let _ = michi_db::transition_aircat_push_state_cas(
                    &state.db,
                    session_id,
                    &["COMMITTING"],
                    "CANCELLED",
                    rec.received_bytes,
                    rec.computed_sha256.as_deref(),
                    None,
                    Some("GRANT_REVOKED"),
                    Some("grant revoked before publication"),
                    None,
                    None,
                )
                .await;
                return Err(err);
            }
        };

        if !fenced_principal.allows_destination_root(&effective_root_id) {
            let _ = tokio::fs::remove_file(&temp_path).await;
            journal.phase = "ROLLED_BACK".to_string();
            journal.error_code = Some("DESTINATION_ROOT_DENIED".to_string());
            journal.error_message =
                Some("destination root allowlist narrowed inside publication fence".to_string());
            let _ = michi_db::upsert_aircat_push_journal_v2(&state.db, &journal).await;
            let _ = michi_db::transition_aircat_push_state_cas(
                &state.db,
                session_id,
                &["COMMITTING"],
                "CANCELLED",
                rec.received_bytes,
                rec.computed_sha256.as_deref(),
                None,
                Some("DESTINATION_ROOT_DENIED"),
                Some("destination root allowlist changed before publication"),
                None,
                None,
            )
            .await;
            return Err(v1_error(
                StatusCode::FORBIDDEN,
                "DESTINATION_ROOT_DENIED",
                &format!(
                    "principal is no longer permitted to publish to destination root '{effective_root_id}'"
                ),
            ));
        }

        // Re-verify symlink-free destination parent immediately before hard_link (TOCTOU defense)
        if !is_path_symlink_free(&root_entry.physical_path, &incoming_dir) {
            let _ = tokio::fs::remove_file(&temp_path).await;
            journal.phase = "ROLLED_BACK".to_string();
            journal.error_code = Some("SYMLINK_REJECTED".to_string());
            journal.error_message = Some("destination parent replaced with symlink".to_string());
            let _ = michi_db::upsert_aircat_push_journal_v2(&state.db, &journal).await;
            let _ = michi_db::transition_aircat_push_state_cas(
                &state.db,
                session_id,
                &["COMMITTING"],
                "FAILED",
                rec.received_bytes,
                rec.computed_sha256.as_deref(),
                None,
                Some("SYMLINK_REJECTED"),
                Some("destination incoming path contains a forbidden symlink"),
                None,
                None,
            )
            .await;
            return Err(v1_error(
                StatusCode::FORBIDDEN,
                "SYMLINK_REJECTED",
                "music incoming path contains a forbidden symlink",
            ));
        }

        journal.grant_revision = fenced_principal.grant_revision;
        let candidates = candidate_filenames_for(&rec.safe_filename, &rec.expected_sha256);
        let mut chosen_dest: Option<PathBuf> = None;

        for cand_rel in candidates {
            let cand_path = incoming_dir.join(&cand_rel);

            // R4-A02: Persist exact `PUBLISH_INTENT` (candidate_rel_path + final_dest_path)
            // BEFORE executing `hard_link` so a crash right after `hard_link` is 100% recoverable!
            journal.attempt_seq += 1;
            journal.phase = "PUBLISH_INTENT".to_string();
            journal.candidate_rel_path = Some(cand_rel.clone());
            journal.final_dest_path = Some(cand_path.to_string_lossy().to_string());
            michi_db::upsert_aircat_push_journal_v2(&state.db, &journal)
                .await
                .map_err(|e| {
                    v1_error(
                        StatusCode::INTERNAL_SERVER_ERROR,
                        "DATABASE_ERROR",
                        &format!("failed persisting PUBLISH_INTENT journal: {e}"),
                    )
                })?;

            if let Some(ref hk) = hook {
                if let Err(reason) = hk
                    .on_checkpoint(AirCatPublishCheckpoint::AfterPublishIntentBeforeHardLink)
                    .await
                {
                    return Err(v1_error(
                        StatusCode::INTERNAL_SERVER_ERROR,
                        "INJECTED_CRASH",
                        &reason,
                    ));
                }
            }

            let t_link = temp_path.clone();
            let c_link = cand_path.clone();
            let sha_link = rec.expected_sha256.clone();
            let link_res = tokio::task::spawn_blocking(move || {
                try_hard_link_candidate(&t_link, &c_link, &sha_link)
            })
            .await
            .map_err(|e| {
                v1_error(
                    StatusCode::INTERNAL_SERVER_ERROR,
                    "IO_ERROR",
                    &format!("hard_link task failed: {e}"),
                )
            })?;

            match link_res {
                Ok(HardLinkOutcome::Linked | HardLinkOutcome::IdempotentReuse) => {
                    if let Some(ref hk) = hook {
                        if let Err(reason) = hk
                            .on_checkpoint(AirCatPublishCheckpoint::AfterHardLinkBeforeFileVisible)
                            .await
                        {
                            // Simulate process death RIGHT after `hard_link` succeeded and BEFORE
                            // `FILE_VISIBLE` is written! Do NOT unlink temp or alter journal.
                            return Err(v1_error(
                                StatusCode::INTERNAL_SERVER_ERROR,
                                "INJECTED_CRASH",
                                &reason,
                            ));
                        }
                    }

                    let _ = tokio::fs::remove_file(&temp_path).await;
                    let inc_sync = incoming_dir.clone();
                    tokio::task::spawn_blocking(move || sync_parent_dir(&inc_sync))
                        .await
                        .map_err(|e| {
                            v1_error(
                                StatusCode::INTERNAL_SERVER_ERROR,
                                "PUBLISH_SYNC_FAILED",
                                &format!("failed joining parent directory fsync task: {e}"),
                            )
                        })?
                        .map_err(|e| {
                            v1_error(
                                StatusCode::INTERNAL_SERVER_ERROR,
                                "PUBLISH_SYNC_FAILED",
                                &format!(
                                    "failed fsyncing destination directory after publish: {e}"
                                ),
                            )
                        })?;

                    journal.device_inode = file_device_inode(&cand_path);
                    journal.phase = "FILE_VISIBLE".to_string();
                    michi_db::upsert_aircat_push_journal_v2(&state.db, &journal)
                        .await
                        .map_err(|e| {
                            v1_error(
                                StatusCode::INTERNAL_SERVER_ERROR,
                                "DATABASE_ERROR",
                                &format!("failed persisting FILE_VISIBLE journal state: {e}"),
                            )
                        })?;

                    chosen_dest = Some(cand_path);
                    break;
                }
                Ok(HardLinkOutcome::CollisionTryNext) => continue,
                Err(e) if is_read_only_io_error(&e) => {
                    let _ = tokio::fs::remove_file(&temp_path).await;
                    journal.phase = "IMPORT_PENDING".to_string();
                    journal.error_code = Some("MUSIC_ROOT_READ_ONLY".to_string());
                    journal.error_message =
                        Some("destination mount is read-only; staged file retained".to_string());
                    let _ = michi_db::upsert_aircat_push_journal_v2(&state.db, &journal).await;
                    michi_db::transition_aircat_push_state_cas(
                        &state.db,
                        session_id,
                        &["COMMITTING"],
                        "IMPORT_PENDING",
                        rec.received_bytes,
                        rec.computed_sha256.as_deref(),
                        None,
                        Some("MUSIC_ROOT_READ_ONLY"),
                        Some("destination mount is read-only; verified file safely held in staging for retry"),
                        Some("STAGED_ONLY"),
                        None,
                    )
                    .await
                    .map_err(|db_err| {
                        v1_error(
                            StatusCode::INTERNAL_SERVER_ERROR,
                            "DATABASE_ERROR",
                            &db_err.to_string(),
                        )
                    })?;
                    let updated = michi_db::get_aircat_push_session(&state.db, session_id)
                        .await
                        .map_err(|db_err| {
                            v1_error(
                                StatusCode::INTERNAL_SERVER_ERROR,
                                "DATABASE_ERROR",
                                &db_err.to_string(),
                            )
                        })?
                        .unwrap_or(rec);
                    let ext_now = michi_db::get_aircat_push_session_ext(&state.db, session_id)
                        .await
                        .ok()
                        .flatten();
                    return Ok((
                        StatusCode::ACCEPTED,
                        Json(serde_json::json!({
                            "session": session_dto(&updated, ext_now.as_ref()),
                            "reason": "MUSIC_ROOT_READ_ONLY",
                        })),
                    ));
                }
                Err(e) => {
                    let _ = tokio::fs::remove_file(&temp_path).await;
                    journal.phase = "FAILED".to_string();
                    journal.error_code = Some("IO_ERROR".to_string());
                    journal.error_message = Some(e.to_string());
                    let _ = michi_db::upsert_aircat_push_journal_v2(&state.db, &journal).await;
                    let _ = michi_db::transition_aircat_push_state_cas(
                        &state.db,
                        session_id,
                        &["COMMITTING"],
                        "VERIFIED",
                        rec.received_bytes,
                        rec.computed_sha256.as_deref(),
                        None,
                        Some("IO_ERROR"),
                        Some("failed atomic publication into destination root"),
                        None,
                        None,
                    )
                    .await;
                    return Err(v1_error(
                        StatusCode::INTERNAL_SERVER_ERROR,
                        "IO_ERROR",
                        &format!("failed publishing verified file atomically: {e}"),
                    ));
                }
            }
        }

        match chosen_dest {
            Some(p) => p,
            None => {
                let _ = tokio::fs::remove_file(&temp_path).await;
                journal.phase = "FAILED".to_string();
                journal.error_code = Some("DESTINATION_COLLISION_EXHAUSTED".to_string());
                journal.error_message =
                    Some("exhausted unique non-colliding destination filenames".to_string());
                let _ = michi_db::upsert_aircat_push_journal_v2(&state.db, &journal).await;
                let _ = michi_db::transition_aircat_push_state_cas(
                    &state.db,
                    session_id,
                    &["COMMITTING"],
                    "VERIFIED",
                    rec.received_bytes,
                    rec.computed_sha256.as_deref(),
                    None,
                    Some("DESTINATION_COLLISION_EXHAUSTED"),
                    Some("exhausted unique non-colliding destination filenames"),
                    None,
                    None,
                )
                .await;
                return Err(v1_error(
                    StatusCode::CONFLICT,
                    "DESTINATION_COLLISION_EXHAUSTED",
                    "exhausted unique non-colliding destination filenames",
                ));
            }
        }
    };

    if let Some(ref hk) = hook {
        if let Err(reason) = hk
            .on_checkpoint(AirCatPublishCheckpoint::AfterFileVisibleBeforeIndex)
            .await
        {
            return Err(v1_error(
                StatusCode::INTERNAL_SERVER_ERROR,
                "INJECTED_CRASH",
                &reason,
            ));
        }
    }

    // R4-A02 Step 4: Single-transaction track index + album projection + journal INDEXED + session PUBLISHED
    let track = build_track_from_published(
        &state.config.music_paths,
        &final_dest,
        &rec.safe_filename,
        &rec.expected_sha256,
        rec.declared_size_bytes,
        audio_meta,
    );
    let receipt_id = format!("rcpt_{}", Uuid::new_v4().simple());

    let indexed_track_id = match michi_db::index_published_aircat_track_atomic(
        &state.db,
        session_id,
        &track,
        &receipt_id,
    )
    .await
    {
        Ok(tid) => tid,
        Err(e) => {
            // Keep staging + FILE_VISIBLE/INDEX_PENDING journal intact for startup/manual reconciliation!
            journal.phase = "INDEX_PENDING".to_string();
            journal.error_code = Some("INDEX_ERROR".to_string());
            journal.error_message = Some(e.to_string());
            let _ = michi_db::upsert_aircat_push_journal_v2(&state.db, &journal).await;
            return Err(v1_error(
                StatusCode::INTERNAL_SERVER_ERROR,
                "INDEX_ERROR",
                &format!("file published safely but catalog indexing deferred: {e}"),
            ));
        }
    };

    // R4-A02 Step 5: Remove staging ONLY after atomic DB receipt commit succeeded!
    if let Some(parent) = staged.parent() {
        let _ = tokio::fs::remove_dir_all(parent).await;
    }

    let _ = state.tx.send(
        serde_json::json!({
            "type": "aircat_push_published",
            "target_principal_id": rec.owner_principal_id,
            "session_id": session_id,
            "track_id": indexed_track_id,
            "receipt_id": receipt_id,
        })
        .to_string(),
    );

    let updated = michi_db::get_aircat_push_session(&state.db, session_id)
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
                StatusCode::INTERNAL_SERVER_ERROR,
                "DATABASE_ERROR",
                "published session missing after commit",
            )
        })?;
    let ext_now = michi_db::get_aircat_push_session_ext(&state.db, session_id)
        .await
        .ok()
        .flatten();

    Ok((
        StatusCode::OK,
        Json(serde_json::json!({
            "session": session_dto(&updated, ext_now.as_ref()),
            "track_id": indexed_track_id,
            "receipt_id": receipt_id,
        })),
    ))
}

/// POST /api/v1/aircat/push/:session_id/commit
pub async fn aircat_push_commit_handler(
    State(state): State<AppState>,
    Extension(principal): Extension<AuthenticatedPrincipal>,
    Path(session_id): Path<String>,
) -> Result<(StatusCode, Json<serde_json::Value>), (StatusCode, Json<serde_json::Value>)> {
    execute_commit_or_retry(&state, &principal, &session_id, false, None).await
}

#[derive(Debug, Deserialize, Default)]
pub struct AirCatPushRetryBody {
    #[serde(default)]
    pub destination_root_id: Option<String>,
}

/// POST /api/v1/aircat/push/:session_id/retry (R3-A05)
///
/// Retries publication of an `IMPORT_PENDING` (or `VERIFIED`) session without re-uploading bytes,
/// optionally targeting a newly configured writable `destination_root_id` (subject to ACL).
pub async fn aircat_push_retry_handler(
    State(state): State<AppState>,
    Extension(principal): Extension<AuthenticatedPrincipal>,
    Path(session_id): Path<String>,
    body: Option<Json<AirCatPushRetryBody>>,
) -> Result<(StatusCode, Json<serde_json::Value>), (StatusCode, Json<serde_json::Value>)> {
    let dest_root = body.and_then(|b| b.0.destination_root_id);
    execute_commit_or_retry(&state, &principal, &session_id, true, dest_root.as_deref()).await
}

/// POST/DELETE /api/v1/aircat/push/:session_id/cancel
pub async fn aircat_push_cancel_handler(
    State(state): State<AppState>,
    Extension(principal): Extension<AuthenticatedPrincipal>,
    Path(session_id): Path<String>,
) -> Result<Json<serde_json::Value>, (StatusCode, Json<serde_json::Value>)> {
    let rec = michi_db::get_aircat_push_session(&state.db, &session_id)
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
                "aircat push session not found",
            )
        })?;

    check_owner_or_admin(&rec, &principal)?;

    if rec.state == "PUBLISHED" {
        return Err(v1_error(
            StatusCode::CONFLICT,
            "ALREADY_PUBLISHED",
            "cannot cancel an already published push session",
        ));
    }

    // R4-A03: Atomically transition to CANCELLED inside BEGIN IMMEDIATE verifying NO unresolved
    // publish journal exists BEFORE deleting any staging bytes on disk.
    let transitioned = michi_db::cancel_aircat_push_session_atomic(&state.db, &session_id)
        .await
        .map_err(|e| {
            v1_error(
                StatusCode::INTERNAL_SERVER_ERROR,
                "DATABASE_ERROR",
                &e.to_string(),
            )
        })?;
    if !transitioned {
        return Err(v1_error(
            StatusCode::CONFLICT,
            "INVALID_SESSION_STATE",
            "session cannot be cancelled while committing, published, or holding an unresolved publish intent",
        ));
    }

    let staged = staging_file_path(&state, &rec);
    if let Some(parent) = staged.parent() {
        let _ = tokio::fs::remove_dir_all(parent).await;
    }

    let updated = michi_db::get_aircat_push_session(&state.db, &session_id)
        .await
        .map_err(|e| {
            v1_error(
                StatusCode::INTERNAL_SERVER_ERROR,
                "DATABASE_ERROR",
                &e.to_string(),
            )
        })?
        .unwrap_or(rec);
    let ext = michi_db::get_aircat_push_session_ext(&state.db, &session_id)
        .await
        .ok()
        .flatten();

    Ok(Json(serde_json::json!({
        "session": session_dto(&updated, ext.as_ref()),
    })))
}

/// GET /api/v1/aircat/push/:session_id
pub async fn aircat_push_status_handler(
    State(state): State<AppState>,
    Extension(principal): Extension<AuthenticatedPrincipal>,
    Path(session_id): Path<String>,
) -> Result<Json<serde_json::Value>, (StatusCode, Json<serde_json::Value>)> {
    let rec = michi_db::get_aircat_push_session(&state.db, &session_id)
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
                "aircat push session not found",
            )
        })?;

    check_owner_or_admin(&rec, &principal)?;

    let ext = michi_db::get_aircat_push_session_ext(&state.db, &session_id)
        .await
        .ok()
        .flatten();
    let chunks = michi_db::list_aircat_push_chunks(&state.db, &session_id)
        .await
        .unwrap_or_default();
    let next_missing = compute_next_missing_offset(&chunks, rec.declared_size_bytes);
    let chunks_json: Vec<serde_json::Value> = chunks
        .into_iter()
        .map(|c| {
            serde_json::json!({
                "offset": c.chunk_offset,
                "len": c.chunk_len,
                "sha256": c.chunk_sha256,
            })
        })
        .collect();

    Ok(Json(serde_json::json!({
        "session": session_dto(&rec, ext.as_ref()),
        "chunks": chunks_json,
        "next_missing_offset": next_missing,
    })))
}

// ── Startup / Crash-Boundary Journal Reconciliation (R3-A05) ──────────────────

#[derive(Debug, Default, Clone)]
pub struct AirCatPushReconcileSummary {
    pub expired_cleaned: usize,
    pub intent_rolled_back: usize,
    pub published_reindexed: usize,
    pub committing_restored: usize,
    pub quarantined: usize,
    pub errors: usize,
}

fn is_verified_regular_file(path: &FsPath, expected_size: i64, expected_sha: &str) -> bool {
    let Ok(meta) = std::fs::symlink_metadata(path) else {
        return false;
    };
    if meta.file_type().is_symlink() || !meta.is_file() {
        return false;
    }
    compute_file_sha256_and_len(path)
        .map(|(sha, len)| len as i64 == expected_size && sha.eq_ignore_ascii_case(expected_sha))
        .unwrap_or(false)
}

/// Reconciles incomplete AirCat Push commit journals FIRST (with cursor pagination over >200 rows),
/// recovers crashes after `hard_link` via pre-recorded `PUBLISH_INTENT` paths, quarantines corrupt
/// journal rows without deleting published files, and ONLY THEN expires overdue pre-commit sessions
/// that hold zero unresolved journals (R4-A02 + R4-A03).
pub async fn reconcile_aircat_push_journal(state: &AppState) -> AirCatPushReconcileSummary {
    let mut summary = AirCatPushReconcileSummary::default();

    // 1. Reconcile ALL incomplete commit journals FIRST using bounded cursor pagination
    //    (NEVER capped at 200 rows; zero starvation even with hundreds of pending journals).
    let mut cursor: Option<String> = None;
    loop {
        let journals = match michi_db::list_incomplete_aircat_push_journals_cursor(
            &state.db,
            cursor.as_deref(),
            100,
        )
        .await
        {
            Ok(batch) => batch,
            Err(e) => {
                tracing::warn!(error = %e, "failed reading incomplete aircat push journals");
                summary.errors += 1;
                break;
            }
        };

        if journals.is_empty() {
            break;
        }
        cursor = journals.last().map(|j| j.session_id.clone());

        /// SD02: Remove a journaled temp file ONLY after proving `(device, inode)` ownership via
        /// `durable_publish::remove_owned_published_file`. Never deletes unproven, foreign, or
        /// symlinked paths; returns `Err(reason)` so the caller quarantines the journal honestly.
        async fn remove_owned_temp_for_journal(
            tmp_path: &str,
            expected_device_inode: Option<&str>,
        ) -> Result<(), String> {
            let path = PathBuf::from(tmp_path);
            let expected = expected_device_inode
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(ToString::to_string);
            // If no inode was persisted yet, a genuinely absent temp file is harmless (`Missing`),
            // while ANY existing file/symlink/dir at `tmp_path` is unproven and MUST NOT be unlinked.
            if expected.is_none() {
                return match std::fs::symlink_metadata(&path) {
                    Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
                    Ok(_) => Err(format!(
                        "refusing to delete unproven temp file without device_inode proof: {}",
                        path.display()
                    )),
                    Err(e) => Err(format!(
                        "cannot inspect temp file {} without device_inode proof: {e}",
                        path.display()
                    )),
                };
            }
            let owned = crate::durable_publish::OwnedPublishedFile {
                path: path.clone(),
                device_inode: expected,
            };
            let outcome = tokio::task::spawn_blocking(move || {
                crate::durable_publish::remove_owned_published_file(&owned)
            })
            .await
            .unwrap_or_else(|e| crate::durable_publish::RemoveOwnedOutcome::IoError(e.to_string()));
            match outcome {
                crate::durable_publish::RemoveOwnedOutcome::Removed
                | crate::durable_publish::RemoveOwnedOutcome::Missing => Ok(()),
                crate::durable_publish::RemoveOwnedOutcome::RefusedUnprovenOwnership => Err(
                    "refused temp cleanup: unproven ownership (missing device_inode)".to_string(),
                ),
                crate::durable_publish::RemoveOwnedOutcome::RefusedSymlink => {
                    Err("refused temp cleanup: temp_dest_path is a symlink".to_string())
                }
                crate::durable_publish::RemoveOwnedOutcome::RefusedInodeMismatch => Err(
                    "refused temp cleanup: temp_dest_path device_inode does not match journal"
                        .to_string(),
                ),
                crate::durable_publish::RemoveOwnedOutcome::IoError(e) => {
                    Err(format!("temp cleanup IO error: {e}"))
                }
            }
        }

        for mut j in journals {
            match j.phase.as_str() {
                "INTENT" | "INTENT_RESERVED" | "TEMP_SYNCED" | "PUBLISH_INTENT" => {
                    // R4-A02 / TP03 / SD02 critical ownership guard: resolve `PUBLISH_INTENT`
                    // candidate BEFORE cleaning up `temp_dest_path`, and ONLY adopt `final_path`
                    // when `device_inode` is proven and matches regular file + size + SHA-256.
                    if j.phase == "PUBLISH_INTENT" {
                        if let Some(ref final_path_str) = j.final_dest_path {
                            let final_path = PathBuf::from(final_path_str);
                            let inode_matches = match j
                                .device_inode
                                .as_deref()
                                .map(str::trim)
                                .filter(|s| !s.is_empty())
                            {
                                Some(expected_ino) => {
                                    file_device_inode(&final_path).as_deref() == Some(expected_ino)
                                }
                                None => false,
                            };
                            if inode_matches
                                && is_verified_regular_file(
                                    &final_path,
                                    j.expected_size_bytes,
                                    &j.expected_sha256,
                                )
                            {
                                if let Some(ref tmp) = j.temp_dest_path {
                                    if let Err(reason) = remove_owned_temp_for_journal(
                                        tmp,
                                        j.device_inode.as_deref(),
                                    )
                                    .await
                                    {
                                        let _ = michi_db::quarantine_aircat_push_journal(
                                            &state.db,
                                            &j.session_id,
                                            &reason,
                                        )
                                        .await;
                                        summary.quarantined += 1;
                                        continue;
                                    }
                                }
                                let rec_opt =
                                    michi_db::get_aircat_push_session(&state.db, &j.session_id)
                                        .await
                                        .ok()
                                        .flatten();
                                let safe_filename = rec_opt
                                    .as_ref()
                                    .map(|r| r.safe_filename.clone())
                                    .or_else(|| j.candidate_rel_path.clone())
                                    .or_else(|| {
                                        final_path
                                            .file_name()
                                            .and_then(|n| n.to_str())
                                            .map(ToString::to_string)
                                    })
                                    .unwrap_or_else(|| "recovered.flac".to_string());

                                j.device_inode = file_device_inode(&final_path);
                                j.phase = "FILE_VISIBLE".to_string();
                                if let Err(e) =
                                    michi_db::upsert_aircat_push_journal_v2(&state.db, &j).await
                                {
                                    tracing::warn!(
                                        session_id = %j.session_id,
                                        error = %e,
                                        "failed persisting FILE_VISIBLE transition during recovery"
                                    );
                                    summary.errors += 1;
                                    continue;
                                }

                                let meta = michi_metadata::read_metadata_safe(&final_path);
                                let track = build_track_from_published(
                                    &state.config.music_paths,
                                    &final_path,
                                    &safe_filename,
                                    &j.expected_sha256,
                                    j.expected_size_bytes,
                                    meta,
                                );
                                let receipt_id = format!("rcpt_rec_{}", Uuid::new_v4().simple());
                                match michi_db::index_published_aircat_track_atomic(
                                    &state.db,
                                    &j.session_id,
                                    &track,
                                    &receipt_id,
                                )
                                .await
                                {
                                    Ok(_) => {
                                        let staged = PathBuf::from(&j.staging_path);
                                        if let Some(parent) = staged.parent() {
                                            let _ = tokio::fs::remove_dir_all(parent).await;
                                        }
                                        summary.published_reindexed += 1;
                                    }
                                    Err(e) => {
                                        tracing::warn!(
                                            session_id = %j.session_id,
                                            error = %e,
                                            "failed indexing recovered PUBLISH_INTENT file"
                                        );
                                        j.phase = "INDEX_PENDING".to_string();
                                        j.error_code = Some("INDEX_ERROR".to_string());
                                        j.error_message = Some(e.to_string());
                                        let _ =
                                            michi_db::upsert_aircat_push_journal_v2(&state.db, &j)
                                                .await;
                                        summary.errors += 1;
                                    }
                                }
                                continue;
                            }
                        }
                    }

                    // SD02: Clean up owned temp file ONLY after proving ownership; quarantine on mismatch/symlink/unproven!
                    if let Some(ref tmp) = j.temp_dest_path {
                        if let Err(reason) =
                            remove_owned_temp_for_journal(tmp, j.device_inode.as_deref()).await
                        {
                            let _ = michi_db::quarantine_aircat_push_journal(
                                &state.db,
                                &j.session_id,
                                &reason,
                            )
                            .await;
                            summary.quarantined += 1;
                            continue;
                        }
                    }

                    // Otherwise destination was NOT published: verify staging & restore cleanly.
                    let staged = PathBuf::from(&j.staging_path);
                    let staging_ok = is_verified_regular_file(
                        &staged,
                        j.expected_size_bytes,
                        &j.expected_sha256,
                    );

                    if staging_ok {
                        let _ = michi_db::transition_aircat_push_state_cas(
                            &state.db,
                            &j.session_id,
                            &["COMMITTING"],
                            "VERIFIED",
                            j.expected_size_bytes,
                            Some(&j.expected_sha256),
                            None,
                            None,
                            None,
                            None,
                            None,
                        )
                        .await;
                    } else {
                        let _ = michi_db::transition_aircat_push_state_cas(
                            &state.db,
                            &j.session_id,
                            &["COMMITTING"],
                            "FAILED",
                            0,
                            None,
                            None,
                            Some("RECOVERY_STAGING_MISSING"),
                            Some("staging file missing or invalid after interrupted commit"),
                            None,
                            None,
                        )
                        .await;
                    }
                    j.phase = "ROLLED_BACK".to_string();
                    let _ = michi_db::upsert_aircat_push_journal_v2(&state.db, &j).await;
                    summary.intent_rolled_back += 1;
                }
                "FILE_VISIBLE" | "PUBLISHED_FILE" | "INDEX_PENDING" => {
                    // SD02: Never blindly unlink temp_dest_path without proven ownership
                    if let Some(ref tmp) = j.temp_dest_path {
                        if let Err(reason) =
                            remove_owned_temp_for_journal(tmp, j.device_inode.as_deref()).await
                        {
                            let _ = michi_db::quarantine_aircat_push_journal(
                                &state.db,
                                &j.session_id,
                                &reason,
                            )
                            .await;
                            summary.quarantined += 1;
                            continue;
                        }
                    }
                    let Some(ref final_path_str) = j.final_dest_path else {
                        let _ = michi_db::quarantine_aircat_push_journal(
                            &state.db,
                            &j.session_id,
                            "missing final_dest_path in FILE_VISIBLE/INDEX_PENDING journal",
                        )
                        .await;
                        summary.quarantined += 1;
                        continue;
                    };
                    let final_path = PathBuf::from(final_path_str);
                    let rec_opt = michi_db::get_aircat_push_session(&state.db, &j.session_id)
                        .await
                        .ok()
                        .flatten();
                    let safe_filename = rec_opt
                        .as_ref()
                        .map(|r| r.safe_filename.clone())
                        .or_else(|| j.candidate_rel_path.clone())
                        .or_else(|| {
                            final_path
                                .file_name()
                                .and_then(|n| n.to_str())
                                .map(ToString::to_string)
                        })
                        .unwrap_or_else(|| "recovered.flac".to_string());

                    // SD02: Fail-closed ownership proof — NEVER `None => true`! Legacy or incomplete
                    // journals lacking `device_inode` are conservatively quarantined without deleting
                    // or adopting bytes on disk.
                    let visible_inode_ok = match j
                        .device_inode
                        .as_deref()
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                    {
                        Some(expected_ino) => {
                            file_device_inode(&final_path).as_deref() == Some(expected_ino)
                        }
                        None => false,
                    };
                    if visible_inode_ok
                        && is_verified_regular_file(
                            &final_path,
                            j.expected_size_bytes,
                            &j.expected_sha256,
                        )
                    {
                        let meta = michi_metadata::read_metadata_safe(&final_path);
                        let track = build_track_from_published(
                            &state.config.music_paths,
                            &final_path,
                            &safe_filename,
                            &j.expected_sha256,
                            j.expected_size_bytes,
                            meta,
                        );
                        let receipt_id = format!("rcpt_rec_{}", Uuid::new_v4().simple());
                        match michi_db::index_published_aircat_track_atomic(
                            &state.db,
                            &j.session_id,
                            &track,
                            &receipt_id,
                        )
                        .await
                        {
                            Ok(_) => {
                                let staged = PathBuf::from(&j.staging_path);
                                if let Some(parent) = staged.parent() {
                                    let _ = tokio::fs::remove_dir_all(parent).await;
                                }
                                summary.published_reindexed += 1;
                            }
                            Err(e) => {
                                tracing::warn!(
                                    session_id = %j.session_id,
                                    error = %e,
                                    "failed re-indexing published aircat track during recovery"
                                );
                                summary.errors += 1;
                            }
                        }
                    } else {
                        tracing::warn!(
                            session_id = %j.session_id,
                            "published aircat file missing or digest mismatch; quarantining journal without deleting files"
                        );
                        let _ = michi_db::quarantine_aircat_push_journal(
                            &state.db,
                            &j.session_id,
                            "published destination file missing or SHA-256 mismatch during recovery",
                        )
                        .await;
                        summary.quarantined += 1;
                    }
                }
                _ => {}
            }
        }
    }

    // 2. ONLY AFTER journals are reconciled, safely expire overdue pre-commit sessions
    //    that hold ZERO unresolved journals (R4-A03).
    if let Ok(expired_ids) = michi_db::mark_expired_aircat_push_sessions_safe(&state.db).await {
        for sid in expired_ids {
            let dir = staging_root(state).join(&sid);
            if dir.exists() {
                let _ = tokio::fs::remove_dir_all(&dir).await;
            }
            summary.expired_cleaned += 1;
        }
    }

    // 3. Recover any session stranded in COMMITTING without an active journal entry
    let stranded_ids: Vec<String> = sqlx::query_scalar(
        "SELECT session_id FROM aircat_push_sessions WHERE state = 'COMMITTING'",
    )
    .fetch_all(&state.db)
    .await
    .unwrap_or_default();

    for sid in stranded_ids {
        if let Ok(Some(rec)) = michi_db::get_aircat_push_session(&state.db, &sid).await {
            let staged = staging_file_path(state, &rec);
            if is_verified_regular_file(&staged, rec.declared_size_bytes, &rec.expected_sha256) {
                let _ = michi_db::transition_aircat_push_state_cas(
                    &state.db,
                    &sid,
                    &["COMMITTING"],
                    "VERIFIED",
                    rec.received_bytes,
                    rec.computed_sha256.as_deref(),
                    None,
                    None,
                    None,
                    None,
                    None,
                )
                .await;
                summary.committing_restored += 1;
            }
        }
    }

    summary
}
