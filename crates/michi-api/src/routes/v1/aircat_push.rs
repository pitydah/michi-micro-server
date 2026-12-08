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

fn is_read_only_io_error(err: &std::io::Error) -> bool {
    matches!(
        err.kind(),
        std::io::ErrorKind::PermissionDenied | std::io::ErrorKind::ReadOnlyFilesystem
    ) || matches!(err.raw_os_error(), Some(13 | 30))
}

fn compute_file_sha256_and_len(path: &FsPath) -> std::io::Result<(String, u64)> {
    let mut file = std::fs::File::open(path)?;
    let mut hasher = Sha256::new();
    let mut buf = [0u8; 64 * 1024];
    let mut total: u64 = 0;
    loop {
        let n = file.read(&mut buf)?;
        if n == 0 {
            break;
        }
        total = total.saturating_add(n as u64);
        hasher.update(&buf[..n]);
    }
    Ok((hex::encode(hasher.finalize()), total))
}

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

fn sync_dir_best_effort(dir: &FsPath) {
    if let Ok(d) = std::fs::File::open(dir) {
        let _ = d.sync_all();
    }
}

/// Atomically publishes `staged` into `incoming_dir` with ZERO overwrite:
/// 1. Copies staged bytes into an exclusive `.michi-tmp-*` file (`create_new(true)`), verifying SHA-256 + `sync_all()`.
/// 2. Atomically links into destination via `std::fs::hard_link` (guaranteed `AlreadyExists` on race).
/// 3. On `AlreadyExists`, checks if existing file has the exact same SHA-256 (idempotent reuse)
///    or iterates deterministic unique suffixes (`{stem}_{sha8}.{ext}`, `_1`, `_2`, ...).
/// 4. Unlinks temporary file and `fsync`s destination directory.
fn publish_file_atomic_no_overwrite(
    staged: &FsPath,
    incoming_dir: &FsPath,
    safe_filename: &str,
    expected_sha256: &str,
    session_id: &str,
) -> Result<PathBuf, std::io::Error> {
    let nonce = Uuid::new_v4().simple().to_string();
    let temp_name = format!(".michi-tmp-{session_id}-{nonce}");
    let temp_path = incoming_dir.join(&temp_name);

    // 1. Copy into exclusive temp file & re-verify SHA-256
    {
        let mut src = std::fs::File::open(staged)?;
        let mut dst = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&temp_path)?;

        let mut hasher = Sha256::new();
        let mut buf = [0u8; 64 * 1024];
        loop {
            let n = src.read(&mut buf)?;
            if n == 0 {
                break;
            }
            hasher.update(&buf[..n]);
            if let Err(e) = dst.write_all(&buf[..n]) {
                drop(dst);
                let _ = std::fs::remove_file(&temp_path);
                return Err(e);
            }
        }
        if let Err(e) = dst.sync_all() {
            drop(dst);
            let _ = std::fs::remove_file(&temp_path);
            return Err(e);
        }
        let copied_sha = hex::encode(hasher.finalize());
        if !copied_sha.eq_ignore_ascii_case(expected_sha256) {
            drop(dst);
            let _ = std::fs::remove_file(&temp_path);
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                "staged file digest changed during atomic publish copy",
            ));
        }
    }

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
    candidates.push(incoming_dir.join(safe_filename));
    candidates.push(incoming_dir.join(format!("{stem}_{sha_prefix}.{ext}")));
    for i in 1..=64u32 {
        candidates.push(incoming_dir.join(format!("{stem}_{sha_prefix}_{i}.{ext}")));
    }

    for candidate in candidates {
        match std::fs::hard_link(&temp_path, &candidate) {
            Ok(()) => {
                let _ = std::fs::remove_file(&temp_path);
                sync_dir_best_effort(incoming_dir);
                return Ok(candidate);
            }
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
                // Reject symlinks at destination candidate; if regular file with identical SHA-256, reuse idempotently
                if let Ok(meta) = std::fs::symlink_metadata(&candidate) {
                    if !meta.file_type().is_symlink() && meta.is_file() {
                        if let Ok((existing_sha, _)) = compute_file_sha256_and_len(&candidate) {
                            if existing_sha.eq_ignore_ascii_case(expected_sha256) {
                                let _ = std::fs::remove_file(&temp_path);
                                sync_dir_best_effort(incoming_dir);
                                return Ok(candidate);
                            }
                        }
                    }
                }
                continue;
            }
            Err(e) => {
                let _ = std::fs::remove_file(&temp_path);
                return Err(e);
            }
        }
    }

    let _ = std::fs::remove_file(&temp_path);
    Err(std::io::Error::new(
        std::io::ErrorKind::AlreadyExists,
        "exhausted unique non-colliding destination filenames",
    ))
}

fn build_track_from_published(
    final_dest: &FsPath,
    safe_filename: &str,
    expected_sha256: &str,
    declared_size_bytes: i64,
    meta: michi_core::AudioMetadata,
) -> michi_core::Track {
    let final_path_str = final_dest.to_string_lossy().to_string();
    let track_id = michi_core::track_id_from_path(&final_path_str);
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

    // Expire overdue sessions before quota accounting so abandoned transfers don't block admission
    let _ = michi_db::mark_expired_aircat_push_sessions(&state.db).await;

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

    // Re-check revocation one final time right before persisting INTENT + publishing file
    if let Err(err) = ensure_principal_push_still_active(state, principal).await {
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

    // R3-A05 Step 1: Write durable INTENT journal entry BEFORE touching destination filesystem
    let now_iso = Utc::now().to_rfc3339();
    let mut journal = michi_db::AirCatPushJournalRecord {
        session_id: session_id.to_string(),
        destination_root_id: root_entry.root_id.clone(),
        staging_path: staged.to_string_lossy().to_string(),
        temp_dest_path: None,
        final_dest_path: None,
        expected_sha256: rec.expected_sha256.clone(),
        expected_size_bytes: rec.declared_size_bytes,
        owner_principal_id: rec.owner_principal_id.clone(),
        grant_revision: fresh.grant_revision,
        phase: "INTENT".to_string(),
        track_id: None,
        error_code: None,
        error_message: None,
        created_at: now_iso.clone(),
        updated_at: now_iso,
    };
    michi_db::upsert_aircat_push_journal(&state.db, &journal)
        .await
        .map_err(|e| {
            v1_error(
                StatusCode::INTERNAL_SERVER_ERROR,
                "DATABASE_ERROR",
                &format!("failed writing commit intent journal: {e}"),
            )
        })?;

    // R3-A04 Step 2: Atomic zero-overwrite file publication with hard_link + fsync
    let staged_pub = staged.clone();
    let incoming_pub = incoming_dir.clone();
    let safe_pub = rec.safe_filename.clone();
    let sha_pub = rec.expected_sha256.clone();
    let sid_pub = session_id.to_string();

    let pub_res = tokio::task::spawn_blocking(move || {
        publish_file_atomic_no_overwrite(&staged_pub, &incoming_pub, &safe_pub, &sha_pub, &sid_pub)
    })
    .await
    .map_err(|e| {
        v1_error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "IO_ERROR",
            &format!("atomic publish task failed: {e}"),
        )
    })?;

    let final_dest = match pub_res {
        Ok(p) => p,
        Err(e) if is_read_only_io_error(&e) => {
            journal.phase = "IMPORT_PENDING".to_string();
            journal.error_code = Some("MUSIC_ROOT_READ_ONLY".to_string());
            journal.error_message =
                Some("destination mount is read-only; staged file retained".to_string());
            let _ = michi_db::upsert_aircat_push_journal(&state.db, &journal).await;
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
            journal.phase = "FAILED".to_string();
            journal.error_code = Some("IO_ERROR".to_string());
            journal.error_message = Some(e.to_string());
            let _ = michi_db::upsert_aircat_push_journal(&state.db, &journal).await;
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
    };

    // R3-A05 Step 3: Persist PUBLISHED_FILE in journal BEFORE DB track indexing
    journal.phase = "PUBLISHED_FILE".to_string();
    journal.final_dest_path = Some(final_dest.to_string_lossy().to_string());
    michi_db::upsert_aircat_push_journal(&state.db, &journal)
        .await
        .map_err(|e| {
            v1_error(
                StatusCode::INTERNAL_SERVER_ERROR,
                "DATABASE_ERROR",
                &format!("failed persisting PUBLISHED_FILE journal state: {e}"),
            )
        })?;

    // R3-A05 Step 4: Single-transaction track index + album projection + journal INDEXED + session PUBLISHED
    let track = build_track_from_published(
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
            // Keep staging + PUBLISHED_FILE journal intact for startup/manual reconciliation!
            journal.phase = "INDEX_PENDING".to_string();
            journal.error_code = Some("INDEX_ERROR".to_string());
            journal.error_message = Some(e.to_string());
            let _ = michi_db::upsert_aircat_push_journal(&state.db, &journal).await;
            return Err(v1_error(
                StatusCode::INTERNAL_SERVER_ERROR,
                "INDEX_ERROR",
                &format!("file published safely but catalog indexing deferred: {e}"),
            ));
        }
    };

    // R3-A05 Step 5: Remove staging ONLY after atomic DB commit succeeded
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

    let staged = staging_file_path(&state, &rec);
    if let Some(parent) = staged.parent() {
        let _ = tokio::fs::remove_dir_all(parent).await;
    }

    let transitioned = michi_db::transition_aircat_push_state_cas(
        &state.db,
        &session_id,
        &[
            "PROPOSED",
            "ADMITTED",
            "RECEIVING",
            "VERIFIED",
            "IMPORT_PENDING",
            "FAILED",
            "EXPIRED",
        ],
        "CANCELLED",
        0,
        None,
        None,
        Some("CANCELLED_BY_CALLER"),
        Some("cancelled by session owner"),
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
            "session cannot be cancelled in its current state",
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
    pub errors: usize,
}

/// Reconciles incomplete AirCat Push commit journals and expired/interrupted sessions cleanly.
/// Safe and idempotent to run at server startup and during recovery tests.
pub async fn reconcile_aircat_push_journal(state: &AppState) -> AirCatPushReconcileSummary {
    let mut summary = AirCatPushReconcileSummary::default();

    // 1. Mark and clean expired sessions
    if let Ok(expired_ids) = michi_db::mark_expired_aircat_push_sessions(&state.db).await {
        for sid in expired_ids {
            let dir = staging_root(state).join(&sid);
            if dir.exists() {
                let _ = tokio::fs::remove_dir_all(&dir).await;
            }
            summary.expired_cleaned += 1;
        }
    }

    // 2. Reconcile incomplete commit journals (`INTENT`, `PUBLISHED_FILE`, `INDEX_PENDING`)
    let journals = match michi_db::list_incomplete_aircat_push_journals(&state.db, 200).await {
        Ok(j) => j,
        Err(e) => {
            tracing::warn!(error = %e, "failed reading incomplete aircat push journals");
            summary.errors += 1;
            return summary;
        }
    };

    for mut j in journals {
        match j.phase.as_str() {
            "INTENT" => {
                // Remove any orphan temp file if recorded
                if let Some(ref tmp) = j.temp_dest_path {
                    let _ = tokio::fs::remove_file(tmp).await;
                }
                let staged = PathBuf::from(&j.staging_path);
                let staging_ok = staged.is_file()
                    && compute_file_sha256_and_len(&staged)
                        .map(|(sha, len)| {
                            len as i64 == j.expected_size_bytes
                                && sha.eq_ignore_ascii_case(&j.expected_sha256)
                        })
                        .unwrap_or(false);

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
                let _ = michi_db::upsert_aircat_push_journal(&state.db, &j).await;
                summary.intent_rolled_back += 1;
            }
            "PUBLISHED_FILE" | "INDEX_PENDING" => {
                let Some(ref final_path_str) = j.final_dest_path else {
                    summary.errors += 1;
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
                    .or_else(|| {
                        final_path
                            .file_name()
                            .and_then(|n| n.to_str())
                            .map(ToString::to_string)
                    })
                    .unwrap_or_else(|| "recovered.flac".to_string());

                let verified_disk = final_path.is_file()
                    && compute_file_sha256_and_len(&final_path)
                        .map(|(sha, len)| {
                            len as i64 == j.expected_size_bytes
                                && sha.eq_ignore_ascii_case(&j.expected_sha256)
                        })
                        .unwrap_or(false);

                if verified_disk {
                    let meta = michi_metadata::read_metadata_safe(&final_path);
                    let track = build_track_from_published(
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
                        "published aircat file missing or digest mismatch during recovery"
                    );
                    summary.errors += 1;
                }
            }
            _ => {}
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
            let intact = staged.is_file()
                && compute_file_sha256_and_len(&staged)
                    .map(|(sha, len)| {
                        len as i64 == rec.declared_size_bytes
                            && sha.eq_ignore_ascii_case(&rec.expected_sha256)
                    })
                    .unwrap_or(false);
            if intact {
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
