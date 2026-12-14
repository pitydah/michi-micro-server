use axum::{
    extract::{Path, Query, State},
    http::StatusCode,
    Json,
};
use serde::{Deserialize, Serialize};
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

// ── Upload endpoints ─────────────────────────────────────────────

#[derive(Debug, Deserialize)]
pub struct UploadInitBody {
    pub filename: String,
    pub original_path: String,
    pub file_size: i64,
    pub expected_hash: String,
    pub uploaded_by: String,
}

fn sanitize_sync_filename(raw: &str) -> Result<String, (StatusCode, Json<serde_json::Value>)> {
    let trimmed = raw.trim();
    if trimmed.is_empty()
        || trimmed.len() > 200
        || trimmed.contains('/')
        || trimmed.contains('\\')
        || trimmed.contains("..")
        || trimmed.contains('\0')
        || trimmed.bytes().any(|b| b.is_ascii_control())
    {
        return Err(v1_error(
            StatusCode::BAD_REQUEST,
            "INVALID_FILENAME",
            "sync filename must be a clean basename without path separators or traversal",
        ));
    }
    Ok(trimmed.to_string())
}

async fn check_sync_upload_owner(
    pool: &sqlx::SqlitePool,
    file_id: &Uuid,
    principal: Option<&crate::access::AuthenticatedPrincipal>,
) -> Result<(), (StatusCode, Json<serde_json::Value>)> {
    let Some(p) = principal else {
        return Ok(());
    };
    if p.is_admin() {
        return Ok(());
    }
    let owner: Option<String> =
        sqlx::query_scalar("SELECT uploaded_by FROM sync_uploads WHERE id = ?")
            .bind(file_id.to_string())
            .fetch_optional(pool)
            .await
            .map_err(|e| {
                v1_error(
                    StatusCode::INTERNAL_SERVER_ERROR,
                    "DATABASE_ERROR",
                    &e.to_string(),
                )
            })?;
    if let Some(ref owner_id) = owner {
        if owner_id != &p.principal_id {
            return Err(v1_error(
                StatusCode::FORBIDDEN,
                "SESSION_OWNER_MISMATCH",
                "sync upload session belongs to a different principal",
            ));
        }
    }
    Ok(())
}

pub async fn sync_upload_init_handler(
    State(state): State<AppState>,
    principal: Option<axum::extract::Extension<crate::access::AuthenticatedPrincipal>>,
    Json(body): Json<UploadInitBody>,
) -> Result<Json<serde_json::Value>, (StatusCode, Json<serde_json::Value>)> {
    if state.disabled_modules.read().await.contains("sync") {
        return Err(v1_error(
            StatusCode::SERVICE_UNAVAILABLE,
            "MODULE_DISABLED",
            "sync module is disabled",
        ));
    }
    let safe_filename = sanitize_sync_filename(&body.filename)?;
    // MSH09 / V37: Owner derived strictly from AuthenticatedPrincipal (never trust body uploaded_by/original_path).
    let verified_owner = principal
        .as_ref()
        .map(|p| p.0.principal_id.clone())
        .unwrap_or_else(|| "unknown".to_string());

    // Check if file already exists by hash — privacy-safe (R3-C04): never disclose foreign upload IDs/filenames
    let caller_is_admin = principal.as_ref().map(|p| p.0.is_admin()).unwrap_or(false);
    match state
        .sync_manager
        .check_file_exists(&body.expected_hash)
        .await
    {
        Ok(Some(existing)) => {
            let own_or_admin = caller_is_admin || existing.uploaded_by == verified_owner;
            return Ok(Json(serde_json::json!({
                "status": "exists",
                "file_id": if own_or_admin { Some(existing.id) } else { None },
                "filename": if own_or_admin { Some(existing.filename) } else { None },
            })));
        }
        Ok(None) => {}
        Err(e) => {
            return Err(v1_error(
                StatusCode::INTERNAL_SERVER_ERROR,
                "DATABASE_ERROR",
                &e.to_string(),
            ));
        }
    }

    let init = michi_sync::UploadInit {
        filename: safe_filename.clone(),
        original_path: safe_filename,
        file_size: body.file_size,
        expected_hash: body.expected_hash,
        uploaded_by: verified_owner,
    };

    let file_id = state
        .sync_manager
        .init_upload(init)
        .await
        .map_err(|e| match &e {
            michi_sync::SyncError::InvalidChunkParameter(_) => {
                v1_error(StatusCode::BAD_REQUEST, "INVALID_PARAMETER", &e.to_string())
            }
            michi_sync::SyncError::DatabaseError(_) => v1_error(
                StatusCode::INTERNAL_SERVER_ERROR,
                "DATABASE_ERROR",
                &e.to_string(),
            ),
            _ => v1_error(
                StatusCode::INTERNAL_SERVER_ERROR,
                "UPLOAD_INIT_ERROR",
                &e.to_string(),
            ),
        })?;

    Ok(Json(serde_json::json!({
        "status": "initialized",
        "file_id": file_id,
    })))
}

pub async fn sync_upload_chunk_handler(
    State(state): State<AppState>,
    principal: Option<axum::extract::Extension<crate::access::AuthenticatedPrincipal>>,
    Path(file_id): Path<Uuid>,
    Json(chunk): Json<michi_sync::UploadChunk>,
) -> Result<Json<serde_json::Value>, (StatusCode, Json<serde_json::Value>)> {
    if state.disabled_modules.read().await.contains("sync") {
        return Err(v1_error(
            StatusCode::SERVICE_UNAVAILABLE,
            "MODULE_DISABLED",
            "sync module is disabled",
        ));
    }
    check_sync_upload_owner(&state.db, &file_id, principal.as_ref().map(|p| &p.0)).await?;
    if chunk.file_id != file_id {
        return Err(v1_error(
            StatusCode::BAD_REQUEST,
            "FILE_ID_MISMATCH",
            "chunk file_id does not match path",
        ));
    }

    let progress = state
        .sync_manager
        .upload_chunk(chunk)
        .await
        .map_err(|e| match &e {
            michi_sync::SyncError::SessionNotFound(_) => {
                v1_error(StatusCode::NOT_FOUND, "SESSION_NOT_FOUND", &e.to_string())
            }
            michi_sync::SyncError::ChunkConflict { .. } => {
                v1_error(StatusCode::CONFLICT, "CHUNK_CONFLICT", &e.to_string())
            }
            michi_sync::SyncError::UploadAlreadyCompleted(_) => {
                v1_error(StatusCode::CONFLICT, "ALREADY_COMPLETED", &e.to_string())
            }
            michi_sync::SyncError::UploadCancelled(_) => {
                v1_error(StatusCode::GONE, "UPLOAD_CANCELLED", &e.to_string())
            }
            michi_sync::SyncError::InvalidChunkParameter(_) => {
                v1_error(StatusCode::BAD_REQUEST, "INVALID_PARAMETER", &e.to_string())
            }
            michi_sync::SyncError::HashMismatch { .. } => {
                v1_error(StatusCode::BAD_REQUEST, "HASH_MISMATCH", &e.to_string())
            }
            michi_sync::SyncError::DatabaseError(_) => v1_error(
                StatusCode::INTERNAL_SERVER_ERROR,
                "DATABASE_ERROR",
                &e.to_string(),
            ),
            _ => v1_error(
                StatusCode::INTERNAL_SERVER_ERROR,
                "UPLOAD_CHUNK_ERROR",
                &e.to_string(),
            ),
        })?;

    Ok(Json(serde_json::json!({
        "status": progress.status.as_db_str(),
        "progress": progress,
    })))
}

pub async fn sync_upload_status_handler(
    State(state): State<AppState>,
    principal: Option<axum::extract::Extension<crate::access::AuthenticatedPrincipal>>,
    Path(file_id): Path<Uuid>,
) -> Result<Json<serde_json::Value>, (StatusCode, Json<serde_json::Value>)> {
    if state.disabled_modules.read().await.contains("sync") {
        return Err(v1_error(
            StatusCode::SERVICE_UNAVAILABLE,
            "MODULE_DISABLED",
            "sync module is disabled",
        ));
    }
    check_sync_upload_owner(&state.db, &file_id, principal.as_ref().map(|p| &p.0)).await?;
    let progress = state
        .sync_manager
        .get_upload_progress(&file_id)
        .await
        .map_err(|e| {
            v1_error(
                StatusCode::INTERNAL_SERVER_ERROR,
                "UPLOAD_STATUS_ERROR",
                &e.to_string(),
            )
        })?;

    match progress {
        Some(p) => Ok(Json(serde_json::json!({
            "status": p.status.as_db_str(),
            "progress": p,
        }))),
        None => Ok(Json(serde_json::json!({
            "status": "not_found",
        }))),
    }
}

// ── Simple file upload (single POST, base64) ─────────────────────

#[derive(Debug, Deserialize)]
pub struct UploadFileBody {
    pub filename: String,
    pub original_path: String,
    pub uploaded_by: String,
    pub data_base64: String,
}

pub async fn sync_upload_file_handler(
    State(state): State<AppState>,
    principal: Option<axum::extract::Extension<crate::access::AuthenticatedPrincipal>>,
    Json(body): Json<UploadFileBody>,
) -> Result<Json<serde_json::Value>, (StatusCode, Json<serde_json::Value>)> {
    if state.disabled_modules.read().await.contains("sync") {
        return Err(v1_error(
            StatusCode::SERVICE_UNAVAILABLE,
            "MODULE_DISABLED",
            "sync module is disabled",
        ));
    }
    let safe_filename = sanitize_sync_filename(&body.filename)?;
    // R3-C04: Cap base64 payload size BEFORE decoding to prevent memory exhaustion (16 MiB base64 ~= 12 MiB raw)
    const MAX_SYNC_BASE64_BYTES: usize = 16 * 1024 * 1024;
    if body.data_base64.len() > MAX_SYNC_BASE64_BYTES {
        return Err(v1_error(
            StatusCode::PAYLOAD_TOO_LARGE,
            "PAYLOAD_TOO_LARGE",
            "inline base64 sync upload exceeds 16 MiB limit; use chunked upload API instead",
        ));
    }
    let caller_is_admin = principal.as_ref().map(|p| p.0.is_admin()).unwrap_or(false);
    let verified_owner = principal
        .as_ref()
        .map(|p| p.0.principal_id.clone())
        .unwrap_or_else(|| "unknown".to_string());
    use base64::Engine;

    let data = base64::engine::general_purpose::STANDARD
        .decode(&body.data_base64)
        .map_err(|e| {
            v1_error(
                StatusCode::BAD_REQUEST,
                "BASE64_DECODE_ERROR",
                &e.to_string(),
            )
        })?;

    let file_id = uuid::Uuid::new_v4();
    let server_path = state
        .config
        .cache_path
        .join("uploads")
        .join(file_id.to_string());

    if let Some(parent) = server_path.parent() {
        tokio::fs::create_dir_all(parent).await.map_err(|e| {
            v1_error(
                StatusCode::INTERNAL_SERVER_ERROR,
                "DIRECTORY_CREATE_ERROR",
                &e.to_string(),
            )
        })?;
    }

    tokio::fs::write(&server_path, &data).await.map_err(|e| {
        v1_error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "WRITE_ERROR",
            &e.to_string(),
        )
    })?;

    let hash = match state.sync_manager.calculate_file_hash(&server_path).await {
        Ok(h) => h,
        Err(e) => {
            let _ = tokio::fs::remove_file(&server_path).await;
            return Err(v1_error(
                StatusCode::INTERNAL_SERVER_ERROR,
                "HASH_ERROR",
                &e.to_string(),
            ));
        }
    };

    // Check dedup (privacy-safe: never expose foreign file_id/filename)
    match state.sync_manager.check_file_exists(&hash).await {
        Ok(Some(existing)) => {
            if let Err(e) = tokio::fs::remove_file(&server_path).await {
                tracing::warn!(path = ?server_path, error = %e, "failed to clean up deduplicated staging file");
            }
            let own_or_admin = caller_is_admin || existing.uploaded_by == verified_owner;
            return Ok(Json(serde_json::json!({
                "status": "exists",
                "file_id": if own_or_admin { Some(existing.id) } else { None },
                "filename": if own_or_admin { Some(existing.filename) } else { None },
                "hash": hash,
            })));
        }
        Ok(None) => {}
        Err(e) => {
            let _ = tokio::fs::remove_file(&server_path).await;
            return Err(v1_error(
                StatusCode::INTERNAL_SERVER_ERROR,
                "DATABASE_ERROR",
                &e.to_string(),
            ));
        }
    }

    let file_id = match state
        .sync_manager
        .register_uploaded_file(
            safe_filename.clone(),
            safe_filename,
            server_path.to_string_lossy().to_string(),
            hash.clone(),
            data.len() as i64,
            verified_owner,
        )
        .await
    {
        Ok(id) => id,
        Err(e) => {
            let _ = tokio::fs::remove_file(&server_path).await;
            return Err(v1_error(
                StatusCode::INTERNAL_SERVER_ERROR,
                "REGISTER_ERROR",
                &e.to_string(),
            ));
        }
    };

    Ok(Json(serde_json::json!({
        "status": "uploaded",
        "file_id": file_id,
        "hash": hash,
        "size_bytes": data.len(),
    })))
}

// ── Playlist sync endpoint ───────────────────────────────────────

#[derive(Debug, Deserialize)]
pub struct SyncPlaylistBody {
    pub name: String,
    pub description: Option<String>,
    pub tracks: Vec<String>,
}

pub async fn sync_playlist_handler(
    State(state): State<AppState>,
    principal: Option<axum::extract::Extension<crate::access::AuthenticatedPrincipal>>,
    Json(body): Json<SyncPlaylistBody>,
) -> Result<Json<serde_json::Value>, (StatusCode, Json<serde_json::Value>)> {
    if state.disabled_modules.read().await.contains("sync") {
        return Err(v1_error(
            StatusCode::SERVICE_UNAVAILABLE,
            "MODULE_DISABLED",
            "sync module is disabled",
        ));
    }
    if body.name.trim().is_empty() {
        return Err(v1_error(
            StatusCode::BAD_REQUEST,
            "VALIDATION_ERROR",
            "playlist name is required",
        ));
    }

    let _fence = crate::routes::v1::playlists::authorize_playlist_mutation(
        &state,
        principal.as_ref().map(|p| &p.0),
        crate::access::AccessScope::PlaylistWrite,
        None,
        true,
    )
    .await?;

    let mut valid_tracks = Vec::new();
    let mut missing_tracks = Vec::new();

    for tid_str in &body.tracks {
        if let Ok(tid) = Uuid::parse_str(tid_str) {
            match michi_db::get_track(&state.db, &tid).await {
                Ok(Some(_)) => valid_tracks.push(tid),
                Ok(None) => missing_tracks.push(tid_str.clone()),
                Err(e) => {
                    return Err(v1_error(
                        StatusCode::INTERNAL_SERVER_ERROR,
                        "DATABASE_ERROR",
                        &e.to_string(),
                    ));
                }
            }
        } else {
            missing_tracks.push(tid_str.clone());
        }
    }

    let input = michi_core::PlaylistCreate {
        name: body.name.trim().to_string(),
        description: body.description,
    };

    // LC-04: Single atomic transaction creating playlist + all valid tracks (eliminates N+1 partial writes).
    let (playlist, version, tracks_added) =
        michi_db::create_playlist_with_tracks(&state.db, &input, None, &valid_tracks)
            .await
            .map_err(|e| {
                v1_error(
                    StatusCode::INTERNAL_SERVER_ERROR,
                    "DATABASE_ERROR",
                    &format!("{e:?}"),
                )
            })?;
    drop(_fence);

    let tracks_failed: Vec<serde_json::Value> = Vec::new();
    let _ = state.tx.send(
        serde_json::json!({
            "type": "playlist_updated",
            "playlist_id": playlist.id,
            "version": version,
        })
        .to_string(),
    );

    let is_partial = !missing_tracks.is_empty() || tracks_added != valid_tracks.len();
    let status_str = if is_partial { "partial" } else { "ok" };

    Ok(Json(serde_json::json!({
        "status": status_str,
        "playlist": playlist,
        "version": version,
        "tracks_added": tracks_added,
        "tracks_missing": missing_tracks,
        "tracks_failed": tracks_failed,
    })))
}

// ── Existing sync endpoints ───────────────────────────────────────

#[derive(Debug, Deserialize, Default)]
pub struct ManifestQuery {
    pub limit: Option<usize>,
    pub offset: Option<usize>,
}

pub async fn sync_manifest_handler(
    State(state): State<AppState>,
    Query(query): Query<ManifestQuery>,
) -> Result<Json<serde_json::Value>, (StatusCode, Json<serde_json::Value>)> {
    if state.disabled_modules.read().await.contains("sync") {
        return Err(v1_error(
            StatusCode::SERVICE_UNAVAILABLE,
            "MODULE_DISABLED",
            "sync module is disabled",
        ));
    }
    let limit = query.limit.unwrap_or(1000).clamp(1, 1000) as i64;
    let offset = query.offset.unwrap_or(0) as i64;
    // TC02: SQL-bounded manifest page + consistent total inside a single read tx (zero full-library RAM load).
    let (tracks, total_i64) = michi_db::get_tracks_manifest_paged(&state.db, limit, offset)
        .await
        .map_err(|e| {
            v1_error(
                StatusCode::INTERNAL_SERVER_ERROR,
                "DATABASE_ERROR",
                &e.to_string(),
            )
        })?;

    let total = total_i64.max(0) as usize;
    let mut manifest: Vec<serde_json::Value> = Vec::with_capacity(tracks.len());
    let mut max_index: i64 = offset;

    for (i, (_track_id, _file_path, title, artist, album, duration_ms, artwork_id)) in
        tracks.into_iter().enumerate()
    {
        manifest.push(serde_json::json!({
            "track_id": _track_id,
            "title": title,
            "artist": artist,
            "album": album,
            "duration_ms": duration_ms,
            "artwork_id": if artwork_id.is_empty() { None } else { Some(artwork_id) },
        }));
        max_index = offset + (i as i64) + 1;
    }

    let has_more = (offset as usize).saturating_add(manifest.len()) < total;
    Ok(Json(serde_json::json!({
        "tracks": manifest,
        "total": total,
        "limit": limit as usize,
        "offset": offset as usize,
        "has_more": has_more,
        "cursor": max_index,
    })))
}

#[derive(Debug, Deserialize)]
pub struct DeltaQuery {
    pub device_id: Option<Uuid>,
    pub cursor: Option<i64>,
    pub since: Option<String>,
    pub manifest_id: Option<i64>,
}

#[derive(Debug, Serialize)]
pub struct DeltaEntry {
    pub track_id: Uuid,
    pub title: Option<String>,
    pub artist: Option<String>,
    pub album: Option<String>,
    pub duration_ms: Option<i64>,
    pub artwork_id: Option<String>,
}

pub async fn sync_manifest_delta_handler(
    State(state): State<AppState>,
    Query(query): Query<DeltaQuery>,
) -> Result<Json<serde_json::Value>, (StatusCode, Json<serde_json::Value>)> {
    if state.disabled_modules.read().await.contains("sync") {
        return Err(v1_error(
            StatusCode::SERVICE_UNAVAILABLE,
            "MODULE_DISABLED",
            "sync module is disabled",
        ));
    }
    let cursor = query.cursor.or(query.manifest_id).unwrap_or(0).max(0);
    // TC02: SQL-bounded delta page (preserves frozen wire shape without loading entire catalog into RAM).
    let (page_rows, total_count) = michi_db::get_tracks_manifest_paged(&state.db, 5000, cursor)
        .await
        .map_err(|e| {
            v1_error(
                StatusCode::INTERNAL_SERVER_ERROR,
                "DATABASE_ERROR",
                &e.to_string(),
            )
        })?;

    let mut added: Vec<DeltaEntry> = Vec::with_capacity(page_rows.len());
    for (track_id, _file_path, title, artist, album, duration_ms, artwork_id) in page_rows {
        added.push(DeltaEntry {
            track_id,
            title,
            artist,
            album,
            duration_ms,
            artwork_id: if artwork_id.is_empty() {
                None
            } else {
                Some(artwork_id)
            },
        });
    }

    let mut deleted: Vec<String> = Vec::new();
    let mut updated: Vec<String> = Vec::new();
    if let Some(since) = query.since.as_ref() {
        let changes = sqlx::query_as::<_, (String, String, String)>(
            "SELECT entity_id, action, created_at FROM change_journal WHERE created_at > ? ORDER BY seq ASC LIMIT 500",
        )
        .bind(since)
        .fetch_all(&state.db)
        .await
        .map_err(|e| {
            v1_error(
                StatusCode::INTERNAL_SERVER_ERROR,
                "DATABASE_ERROR",
                &e.to_string(),
            )
        })?;

        for (entity_id, action, _created_at) in changes {
            match action.as_str() {
                "delete" => deleted.push(entity_id),
                "upsert" => updated.push(entity_id),
                _ => {}
            }
        }
    }

    Ok(Json(serde_json::json!({
        "added": added,
        "deleted": deleted,
        "updated": updated,
        "playlists_updated": false,
        "cursor": total_count,
        "total": total_count,
    })))
}

#[derive(Debug, Deserialize)]
pub struct SyncStateBody {
    pub track_id: Option<Uuid>,
    pub position_ms: u64,
    pub playing: bool,
    pub volume: f64,
    #[serde(default)]
    pub updated_at: Option<chrono::DateTime<chrono::Utc>>,
    #[serde(default)]
    pub device_id: Option<String>,
    #[serde(default)]
    pub event_id: Option<Uuid>,
    #[serde(default)]
    pub sequence: Option<u64>,
    #[serde(default)]
    pub epoch: Option<u64>,
    #[serde(default)]
    pub boot_id: Option<Uuid>,
    #[serde(default)]
    pub lamport: Option<u64>,
}

pub async fn sync_state_handler(
    State(state): State<AppState>,
    principal: Option<axum::Extension<crate::access::AuthenticatedPrincipal>>,
    Json(body): Json<SyncStateBody>,
) -> Result<Json<serde_json::Value>, (StatusCode, Json<serde_json::Value>)> {
    if state.disabled_modules.read().await.contains("sync") {
        return Err(v1_error(
            StatusCode::SERVICE_UNAVAILABLE,
            "MODULE_DISABLED",
            "sync module is disabled",
        ));
    }

    let dev = match body.device_id {
        Some(d) if !d.trim().is_empty() => d.trim().to_string(),
        _ => {
            return Err(v1_error(
                StatusCode::BAD_REQUEST,
                "DEVICE_ID_REQUIRED",
                "sync_state requires explicit device_id for remote state peer reconciliation",
            ));
        }
    };

    // CT-03 / LC-02: Non-admin principals cannot impersonate another device's identity.
    if let Some(axum::Extension(ref p)) = principal {
        if !p.is_admin() && dev != p.raw_subject_id && dev != p.principal_id {
            return Err(v1_error(
                StatusCode::FORBIDDEN,
                "DEVICE_IDENTITY_MISMATCH",
                "device_id must match the authenticated caller identity",
            ));
        }
    }

    if let Some(remote_lamp) = body.lamport {
        state.playback_projection.observe_lamport(remote_lamp);
    }
    let (device_id, event_id, sequence, epoch, boot_id, lamport) = (
        Some(dev),
        Some(body.event_id.unwrap_or_else(Uuid::new_v4)),
        body.sequence,
        body.epoch,
        body.boot_id,
        body.lamport,
    );

    let peer_state = michi_sync::PlaybackState {
        track_id: body.track_id,
        position_ms: body.position_ms,
        playing: body.playing,
        volume: body.volume,
        updated_at: body.updated_at.unwrap_or_else(chrono::Utc::now),
        playlist_id: None,
        queue_position: None,
        device_id,
        shuffle: false,
        repeat: "off".into(),
        event_id,
        sequence,
        epoch,
        boot_id,
        lamport,
    };

    let _ = state.sync_tx.send(peer_state.into());
    let _ = state.tx.send(
        serde_json::json!({
            "type": "sync_state",
            "track_id": body.track_id,
            "position_ms": body.position_ms,
            "playing": body.playing,
        })
        .to_string(),
    );

    // Return authoritative local server state for confirmation
    let local_snap = state.playback_engine.snapshot().await.map_err(|e| {
        v1_error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "ENGINE_ERROR",
            &e.to_string(),
        )
    })?;

    Ok(Json(serde_json::json!({
        "status": "received",
        "server_playback": {
            "playing": local_snap.is_playing(),
            "track_id": local_snap.track_id,
            "position_ms": local_snap.position_ms,
            "lifecycle": local_snap.lifecycle.as_str(),
        }
    })))
}

pub async fn enforce_sync_network_policy(
    State(state): State<AppState>,
    req: axum::extract::Request,
    next: axum::middleware::Next,
) -> axum::response::Response {
    use axum::response::IntoResponse;
    if !state.config.remote_sync {
        let connect_info = req
            .extensions()
            .get::<axum::extract::ConnectInfo<std::net::SocketAddr>>()
            .cloned();
        let client_ip = crate::resolve_client_ip(connect_info, req.headers(), &state.config);
        match client_ip {
            Some(ip) => {
                if !crate::sync_ws::is_local_or_private_ip(ip) {
                    tracing::warn!(
                        "sync_http: rejected non-local sync request from {} (remote_sync=false)",
                        ip
                    );
                    return v1_error(
                        StatusCode::FORBIDDEN,
                        "FORBIDDEN",
                        "Remote sync is disabled on this server",
                    )
                    .into_response();
                }
            }
            None => {
                // MSV-F14: Fail closed whenever ConnectInfo is missing or trusted-proxy
                // forwarded headers cannot be verified. Never silently treat missing peer
                // identity as loopback.
                tracing::warn!(
                    "sync_http: missing or unverifiable peer IP while remote_sync=false; rejecting fail-closed"
                );
                return v1_error(
                    StatusCode::FORBIDDEN,
                    "FORBIDDEN",
                    "Remote sync is disabled on this server and client IP could not be verified",
                )
                .into_response();
            }
        }
    }
    next.run(req).await
}

pub fn sync_router() -> axum::Router<AppState> {
    use axum::routing::{get, post};
    axum::Router::new()
        .route("/api/v1/sync/manifest", get(sync_manifest_handler))
        .route(
            "/api/v1/sync/manifest/delta",
            get(sync_manifest_delta_handler),
        )
        .route("/api/v1/sync/state", post(sync_state_handler))
        .route("/api/v1/sync/upload/init", post(sync_upload_init_handler))
        .route(
            "/api/v1/sync/upload/:file_id/chunk",
            post(sync_upload_chunk_handler)
                .layer(axum::extract::DefaultBodyLimit::max(32 * 1024 * 1024)),
        )
        .route(
            "/api/v1/sync/upload/:file_id/status",
            get(sync_upload_status_handler),
        )
        .route(
            "/api/v1/sync/upload/file",
            post(sync_upload_file_handler)
                .layer(axum::extract::DefaultBodyLimit::max(32 * 1024 * 1024)),
        )
        .route("/api/v1/sync/playlist", post(sync_playlist_handler))
}
