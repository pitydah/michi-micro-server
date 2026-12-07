use axum::{
    body::Body,
    extract::{Extension, Path, State},
    http::StatusCode,
    Json,
};
use chrono::{Duration, Utc};
use futures_util::StreamExt;
use serde::Deserialize;
use sha2::{Digest, Sha256};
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

fn session_dto(rec: &michi_db::AircatPushSessionRecord) -> serde_json::Value {
    // Strictly omit host filesystem paths (staging_rel_path / absolute paths).
    serde_json::json!({
        "session_id": rec.session_id,
        "owner_principal_id": rec.owner_principal_id,
        "state": rec.state,
        "filename": rec.safe_filename,
        "declared_size_bytes": rec.declared_size_bytes,
        "received_bytes": rec.received_bytes,
        "expected_sha256": rec.expected_sha256,
        "computed_sha256": rec.computed_sha256,
        "published_track_id": rec.published_track_id,
        "duplicate_of_track_id": rec.duplicate_of_track_id,
        "error_code": rec.error_code,
        "error_message": rec.error_message,
        "created_at": rec.created_at,
        "updated_at": rec.updated_at,
        "expires_at": rec.expires_at,
    })
}

async fn ensure_principal_push_still_active(
    state: &AppState,
    principal: &AuthenticatedPrincipal,
) -> Result<(), (StatusCode, Json<serde_json::Value>)> {
    if principal.is_admin() {
        return Ok(());
    }
    let fresh = crate::auth::hydrate_principal_acl(
        state,
        principal.principal_id.clone(),
        principal.raw_subject_id.clone(),
        principal.auth_kind,
        principal.home_id.clone(),
    )
    .await
    .map_err(|_| {
        v1_error(
            StatusCode::SERVICE_UNAVAILABLE,
            "ACL_STORE_UNAVAILABLE",
            "unable to re-verify push authorization",
        )
    })?;
    if fresh.revoked || !fresh.has_scope(AccessScope::AircatPush) {
        return Err(v1_error(
            StatusCode::FORBIDDEN,
            "GRANT_REVOKED",
            "aircat.push grant was revoked or narrowed",
        ));
    }
    Ok(())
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

#[derive(Debug, Deserialize)]
pub struct AirCatPushProposeBody {
    pub filename: String,
    pub size_bytes: u64,
    pub expected_sha256: String,
    /// Explicitly ignored for ownership/trust (V31: owner comes strictly from AuthenticatedPrincipal).
    #[serde(default)]
    pub uploaded_by: Option<String>,
    #[serde(default)]
    pub original_path: Option<String>,
}

/// POST /api/v1/aircat/push/propose
///
/// Proposes a lossless/audio file push into Michi Hub staging (`PROPOSED -> ADMITTED`),
/// enforcing strict principal ownership, filename allowlist, SHA-256 format, size & staging quota,
/// and duplicate hash detection.
pub async fn aircat_push_propose_handler(
    State(state): State<AppState>,
    Extension(principal): Extension<AuthenticatedPrincipal>,
    Json(body): Json<AirCatPushProposeBody>,
) -> Result<(StatusCode, Json<serde_json::Value>), (StatusCode, Json<serde_json::Value>)> {
    let _ = (&body.uploaded_by, &body.original_path); // Never trusted for ownership or paths.
    ensure_principal_push_still_active(&state, &principal).await?;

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

    // Duplicate hash detection against existing catalog (V33)
    if let Ok(Some(existing_track_id)) =
        michi_db::find_track_id_by_content_hash(&state.db, &expected_sha).await
    {
        return Ok((
            StatusCode::OK,
            Json(serde_json::json!({
                "state": "DUPLICATE",
                "duplicate": true,
                "existing_track_id": existing_track_id,
                "expected_sha256": expected_sha,
            })),
        ));
    }

    // Enforce transactional staging quota (V34)
    let active_bytes = michi_db::sum_active_aircat_push_bytes(&state.db)
        .await
        .map_err(|e| {
            v1_error(
                StatusCode::SERVICE_UNAVAILABLE,
                "DATABASE_ERROR",
                &format!("failed to check staging quota: {e}"),
            )
        })? as u64;
    let quota = max_push_quota_bytes();
    if active_bytes.saturating_add(body.size_bytes) > quota {
        return Err(v1_error(
            StatusCode::INSUFFICIENT_STORAGE,
            "STAGING_QUOTA_EXCEEDED",
            "aircat push staging quota exceeded; commit or cancel pending transfers first",
        ));
    }

    let session_id = Uuid::new_v4().to_string();
    let now = Utc::now();
    let expires_at = now + Duration::hours(2);
    let staging_rel = format!("{session_id}/{safe_filename}");

    let rec = michi_db::AircatPushSessionRecord {
        session_id: session_id.clone(),
        owner_principal_id: principal.principal_id.clone(),
        owner_auth_kind: principal.auth_kind.as_str().to_string(),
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

    michi_db::create_aircat_push_session(&state.db, &rec)
        .await
        .map_err(|e| {
            v1_error(
                StatusCode::INTERNAL_SERVER_ERROR,
                "DATABASE_ERROR",
                &format!("failed to persist push session: {e}"),
            )
        })?;

    Ok((
        StatusCode::CREATED,
        Json(serde_json::json!({
            "session": session_dto(&rec),
            "upload_url": format!("/api/v1/aircat/push/{session_id}/upload"),
            "commit_url": format!("/api/v1/aircat/push/{session_id}/commit"),
            "max_file_bytes": max_file,
        })),
    ))
}

/// PUT/POST /api/v1/aircat/push/:session_id/upload
///
/// Streams raw audio bytes to staging, verifying incremental SHA-256 and exact declared size
/// without buffering the entire file in memory (`ADMITTED -> RECEIVING -> VERIFIED | FAILED`).
pub async fn aircat_push_upload_handler(
    State(state): State<AppState>,
    Extension(principal): Extension<AuthenticatedPrincipal>,
    Path(session_id): Path<String>,
    body: Body,
) -> Result<Json<serde_json::Value>, (StatusCode, Json<serde_json::Value>)> {
    ensure_principal_push_still_active(&state, &principal).await?;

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
        let _ = michi_db::update_aircat_push_session_state(
            &state.db,
            &session_id,
            "EXPIRED",
            rec.received_bytes,
            None,
            None,
            Some("SESSION_EXPIRED"),
            Some("push session expired"),
        )
        .await;
        return Err(v1_error(
            StatusCode::GONE,
            "SESSION_EXPIRED",
            "aircat push session has expired",
        ));
    }

    if rec.state != "ADMITTED" {
        return Err(v1_error(
            StatusCode::CONFLICT,
            "INVALID_SESSION_STATE",
            &format!("cannot upload while session is in state '{}'", rec.state),
        ));
    }

    michi_db::update_aircat_push_session_state(
        &state.db,
        &session_id,
        "RECEIVING",
        0,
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

    let root = staging_root(&state);
    let dest = staging_file_path(&state, &rec);
    if !is_path_symlink_free(&root, &dest) {
        let _ = michi_db::update_aircat_push_session_state(
            &state.db,
            &session_id,
            "FAILED",
            0,
            None,
            None,
            Some("SYMLINK_REJECTED"),
            Some("staging path contains a symlink"),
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

    let tmp_dest = dest.with_extension("part");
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
                let _ = michi_db::update_aircat_push_session_state(
                    &state.db,
                    &session_id,
                    "FAILED",
                    received as i64,
                    None,
                    None,
                    Some("STREAM_READ_ERROR"),
                    Some("upload stream interrupted"),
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
            let _ = michi_db::update_aircat_push_session_state(
                &state.db,
                &session_id,
                "FAILED",
                received as i64,
                None,
                None,
                Some("SIZE_EXCEEDED"),
                Some("uploaded bytes exceeded declared_size_bytes"),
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
            let _ = michi_db::update_aircat_push_session_state(
                &state.db,
                &session_id,
                "FAILED",
                received as i64,
                None,
                None,
                Some("IO_ERROR"),
                Some("failed writing staging bytes"),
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
        let _ = michi_db::update_aircat_push_session_state(
            &state.db,
            &session_id,
            "FAILED",
            received as i64,
            Some(&computed_sha),
            None,
            Some("SIZE_MISMATCH"),
            Some("uploaded size does not match declared_size_bytes"),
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
        let _ = michi_db::update_aircat_push_session_state(
            &state.db,
            &session_id,
            "FAILED",
            received as i64,
            Some(&computed_sha),
            None,
            Some("HASH_MISMATCH"),
            Some("computed SHA-256 does not match expected_sha256"),
        )
        .await;
        return Err(v1_error(
            StatusCode::BAD_REQUEST,
            "HASH_MISMATCH",
            "computed SHA-256 digest does not match expected_sha256",
        ));
    }

    // Re-verify principal grant before finalizing VERIFIED (V36 revocation fencing)
    if let Err(err) = ensure_principal_push_still_active(&state, &principal).await {
        let _ = tokio::fs::remove_file(&tmp_dest).await;
        let _ = michi_db::update_aircat_push_session_state(
            &state.db,
            &session_id,
            "CANCELLED",
            0,
            None,
            None,
            Some("GRANT_REVOKED"),
            Some("principal grant revoked during upload"),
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

    michi_db::update_aircat_push_session_state(
        &state.db,
        &session_id,
        "VERIFIED",
        received as i64,
        Some(&computed_sha),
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

    let updated = michi_db::get_aircat_push_session(&state.db, &session_id)
        .await
        .ok()
        .flatten()
        .unwrap_or(rec);

    Ok(Json(serde_json::json!({
        "session": session_dto(&updated),
    })))
}

/// POST /api/v1/aircat/push/:session_id/commit
///
/// Commits a verified staged push into the library (`VERIFIED -> COMMITTING -> PUBLISHED | IMPORT_PENDING`).
/// When the configured music root is mounted read-only (e.g., `/music:ro`), NEVER attempts to bypass
/// mount permissions or fail dishonestly — keeps the verified staged file intact and transitions
/// cleanly to `IMPORT_PENDING` (`202 Accepted`).
pub async fn aircat_push_commit_handler(
    State(state): State<AppState>,
    Extension(principal): Extension<AuthenticatedPrincipal>,
    Path(session_id): Path<String>,
) -> Result<(StatusCode, Json<serde_json::Value>), (StatusCode, Json<serde_json::Value>)> {
    ensure_principal_push_still_active(&state, &principal).await?;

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
        return Ok((
            StatusCode::OK,
            Json(serde_json::json!({
                "session": session_dto(&rec),
                "idempotent": true,
            })),
        ));
    }
    if rec.state == "IMPORT_PENDING" {
        return Ok((
            StatusCode::ACCEPTED,
            Json(serde_json::json!({
                "session": session_dto(&rec),
                "reason": "MUSIC_ROOT_READ_ONLY",
                "idempotent": true,
            })),
        ));
    }
    if rec.state != "VERIFIED" {
        return Err(v1_error(
            StatusCode::CONFLICT,
            "INVALID_SESSION_STATE",
            &format!(
                "cannot commit session in state '{}'; must be VERIFIED",
                rec.state
            ),
        ));
    }

    michi_db::update_aircat_push_session_state(
        &state.db,
        &session_id,
        "COMMITTING",
        rec.received_bytes,
        rec.computed_sha256.as_deref(),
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

    let staged = staging_file_path(&state, &rec);
    if !staged.is_file() {
        let _ = michi_db::update_aircat_push_session_state(
            &state.db,
            &session_id,
            "FAILED",
            rec.received_bytes,
            rec.computed_sha256.as_deref(),
            None,
            Some("STAGING_FILE_MISSING"),
            Some("verified staging artifact is missing on disk"),
        )
        .await;
        return Err(v1_error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "STAGING_FILE_MISSING",
            "verified staging artifact is missing on disk",
        ));
    }

    let Some(primary_music_root) = state.config.music_paths.first() else {
        michi_db::update_aircat_push_session_state(
            &state.db,
            &session_id,
            "IMPORT_PENDING",
            rec.received_bytes,
            rec.computed_sha256.as_deref(),
            None,
            Some("NO_WRITABLE_MUSIC_ROOT"),
            Some("no music root configured; verified file retained in staging"),
        )
        .await
        .ok();
        let updated = michi_db::get_aircat_push_session(&state.db, &session_id)
            .await
            .ok()
            .flatten()
            .unwrap_or(rec);
        return Ok((
            StatusCode::ACCEPTED,
            Json(serde_json::json!({
                "session": session_dto(&updated),
                "reason": "NO_WRITABLE_MUSIC_ROOT",
            })),
        ));
    };

    let incoming_dir = primary_music_root.join("aircat_incoming");
    if let Err(e) = tokio::fs::create_dir_all(&incoming_dir).await {
        if is_read_only_io_error(&e) {
            michi_db::update_aircat_push_session_state(
                &state.db,
                &session_id,
                "IMPORT_PENDING",
                rec.received_bytes,
                rec.computed_sha256.as_deref(),
                None,
                Some("MUSIC_ROOT_READ_ONLY"),
                Some("music library mount is read-only; verified file safely held in staging for import"),
            )
            .await
            .ok();
            let updated = michi_db::get_aircat_push_session(&state.db, &session_id)
                .await
                .ok()
                .flatten()
                .unwrap_or(rec);
            return Ok((
                StatusCode::ACCEPTED,
                Json(serde_json::json!({
                    "session": session_dto(&updated),
                    "reason": "MUSIC_ROOT_READ_ONLY",
                })),
            ));
        }
        return Err(v1_error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "IO_ERROR",
            &format!("failed preparing incoming directory: {e}"),
        ));
    }

    if !is_path_symlink_free(primary_music_root, &incoming_dir) {
        return Err(v1_error(
            StatusCode::FORBIDDEN,
            "SYMLINK_REJECTED",
            "music incoming path contains a forbidden symlink",
        ));
    }

    // Handle filename collision safely with deterministic SHA-256 prefix
    let mut final_dest = incoming_dir.join(&rec.safe_filename);
    if final_dest.exists() {
        let stem = FsPath::new(&rec.safe_filename)
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("track");
        let ext = FsPath::new(&rec.safe_filename)
            .extension()
            .and_then(|s| s.to_str())
            .unwrap_or("flac");
        final_dest = incoming_dir.join(format!("{stem}_{}.{ext}", &rec.expected_sha256[..8]));
    }

    let copy_res = tokio::fs::copy(&staged, &final_dest).await;
    if let Err(e) = copy_res {
        if is_read_only_io_error(&e) {
            michi_db::update_aircat_push_session_state(
                &state.db,
                &session_id,
                "IMPORT_PENDING",
                rec.received_bytes,
                rec.computed_sha256.as_deref(),
                None,
                Some("MUSIC_ROOT_READ_ONLY"),
                Some("music library mount is read-only; verified file safely held in staging for import"),
            )
            .await
            .ok();
            let updated = michi_db::get_aircat_push_session(&state.db, &session_id)
                .await
                .ok()
                .flatten()
                .unwrap_or(rec);
            return Ok((
                StatusCode::ACCEPTED,
                Json(serde_json::json!({
                    "session": session_dto(&updated),
                    "reason": "MUSIC_ROOT_READ_ONLY",
                })),
            ));
        }
        return Err(v1_error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "IO_ERROR",
            &format!("failed copying verified file into library: {e}"),
        ));
    }

    let final_path_str = final_dest.to_string_lossy().to_string();
    let track_id = michi_core::track_id_from_path(&final_path_str);
    let now = Utc::now();
    let title = FsPath::new(&rec.safe_filename)
        .file_stem()
        .and_then(|s| s.to_str())
        .map(ToString::to_string);

    let track = michi_core::Track {
        id: track_id,
        title,
        artist: None,
        album: None,
        album_artist: None,
        duration_ms: None,
        file_path: final_path_str,
        format: parse_audio_format_from_ext(&rec.safe_filename),
        sample_rate: None,
        bit_depth: None,
        channels: None,
        artwork_id: None,
        genre: None,
        year: None,
        track_number: None,
        disc_number: None,
        content_hash: Some(rec.expected_sha256.clone()),
        file_size: u64::try_from(rec.declared_size_bytes).ok(),
        file_mtime_ns: None,
        starred: false,
        rating: 0,
        starred_at: None,
        replaygain_track_gain: None,
        replaygain_track_peak: None,
        created_at: now,
        updated_at: now,
    };

    if let Err(e) = michi_db::upsert_track(&state.db, &track).await {
        let _ = tokio::fs::remove_file(&final_dest).await;
        return Err(v1_error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "DATABASE_ERROR",
            &format!("failed indexing published track: {e}"),
        ));
    }

    // Clean staging directory after successful publication
    if let Some(parent) = staged.parent() {
        let _ = tokio::fs::remove_dir_all(parent).await;
    }

    let track_id_str = track_id.to_string();
    michi_db::update_aircat_push_session_state(
        &state.db,
        &session_id,
        "PUBLISHED",
        rec.received_bytes,
        rec.computed_sha256.as_deref(),
        Some(&track_id_str),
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

    let _ = state.tx.send(
        serde_json::json!({
            "type": "aircat_push_published",
            "target_principal_id": rec.owner_principal_id,
            "session_id": session_id,
            "track_id": track_id,
        })
        .to_string(),
    );

    let updated = michi_db::get_aircat_push_session(&state.db, &session_id)
        .await
        .ok()
        .flatten()
        .unwrap_or(rec);

    Ok((
        StatusCode::OK,
        Json(serde_json::json!({
            "session": session_dto(&updated),
            "track_id": track_id,
        })),
    ))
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

    michi_db::update_aircat_push_session_state(
        &state.db,
        &session_id,
        "CANCELLED",
        0,
        None,
        None,
        Some("CANCELLED_BY_CALLER"),
        Some("cancelled by session owner"),
    )
    .await
    .map_err(|e| {
        v1_error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "DATABASE_ERROR",
            &e.to_string(),
        )
    })?;

    let updated = michi_db::get_aircat_push_session(&state.db, &session_id)
        .await
        .ok()
        .flatten()
        .unwrap_or(rec);

    Ok(Json(serde_json::json!({
        "session": session_dto(&updated),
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

    Ok(Json(serde_json::json!({
        "session": session_dto(&rec),
    })))
}
