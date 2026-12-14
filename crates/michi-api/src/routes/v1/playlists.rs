use axum::{
    extract::{Path, Query, State},
    http::{header, HeaderMap, StatusCode},
    response::Response,
    Json,
};
use serde::Deserialize;
use uuid::Uuid;

use crate::access::{AccessScope, AuthenticatedPrincipal};
use crate::routes::v1::tracks::track_to_safe_json;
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

fn playlist_conflict(expected: i64, actual: i64) -> (StatusCode, Json<serde_json::Value>) {
    (
        StatusCode::CONFLICT,
        Json(serde_json::json!({
            "error": {
                "code": "PLAYLIST_VERSION_CONFLICT",
                "message": format!("playlist version mismatch: expected {expected}, actual {actual}"),
                "details": {
                    "expected_version": expected,
                    "actual_version": actual,
                }
            }
        })),
    )
}

fn map_cas_error(
    err: michi_db::PlaylistCasError,
    id: &Uuid,
) -> (StatusCode, Json<serde_json::Value>) {
    match err {
        michi_db::PlaylistCasError::NotFound => v1_error(
            StatusCode::NOT_FOUND,
            "NOT_FOUND",
            &format!("playlist not found: {id}"),
        ),
        michi_db::PlaylistCasError::VersionConflict { expected, actual } => {
            playlist_conflict(expected, actual)
        }
        michi_db::PlaylistCasError::InvalidTrackIds(missing) => (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({
                "error": {
                    "code": "INVALID_TRACK_IDS",
                    "message": "one or more track_ids do not exist in the catalog",
                    "details": { "missing_track_ids": missing }
                }
            })),
        ),
        michi_db::PlaylistCasError::InvalidEntryIds(invalid) => (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({
                "error": {
                    "code": "INVALID_ENTRY_IDS",
                    "message": "entry_ids must be an exact permutation of the playlist's current entries",
                    "details": { "invalid_entry_ids": invalid }
                }
            })),
        ),
        michi_db::PlaylistCasError::Db(e) => v1_error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "DATABASE_ERROR",
            &e.to_string(),
        ),
    }
}

pub(crate) fn check_playlist_resource(
    principal: Option<&AuthenticatedPrincipal>,
    id: &Uuid,
) -> Result<(), (StatusCode, Json<serde_json::Value>)> {
    if let Some(p) = principal {
        if !p.allows_playlist(&id.to_string()) {
            return Err(v1_error(
                StatusCode::FORBIDDEN,
                "RESOURCE_NOT_ALLOWED",
                "playlist is outside the principal's allowed resource grant",
            ));
        }
    }
    Ok(())
}

/// TC01: Shared linearizable authorization + revocation barrier for ALL playlist mutations
/// (v1, legacy `/api/playlists/*`, M3U import, share toggle, smart playlist, sync playlist).
///
/// Acquires the per-principal + global-policy read fence (`PublicationFence::lock_publish`)
/// BEFORE revalidating the live DB ACL/revocation state so a confirmed revocation cannot race
/// ahead of an already-admitted mutation.
pub(crate) async fn authorize_playlist_mutation(
    state: &AppState,
    principal: Option<&AuthenticatedPrincipal>,
    required_scope: AccessScope,
    target_playlist: Option<&Uuid>,
    require_unrestricted_for_create: bool,
) -> Result<Option<crate::PublishFenceGuard>, (StatusCode, Json<serde_json::Value>)> {
    let Some(p) = principal else {
        return Ok(None);
    };
    let guard = state.publication_fence.lock_publish(&p.principal_id).await;
    let fresh =
        crate::auth::revalidate_principal_at_mutation_boundary(state, p, required_scope).await?;
    if let Some(id) = target_playlist {
        check_playlist_resource(Some(&fresh), id)?;
    }
    if require_unrestricted_for_create && fresh.resources.playlists.is_some() && !fresh.is_admin() {
        return Err(v1_error(
            StatusCode::FORBIDDEN,
            "RESOURCE_NOT_ALLOWED",
            "resource-restricted playlist grant cannot create new playlists",
        ));
    }
    Ok(Some(guard))
}

fn playlist_etag(id: &Uuid, version: i64) -> String {
    format!("\"pl-{id}-v{version}\"")
}

fn parse_if_match_version(
    headers: &HeaderMap,
    expected_body: Option<i64>,
) -> Result<Option<i64>, (StatusCode, Json<serde_json::Value>)> {
    let header_ver = if let Some(raw) = headers
        .get(header::IF_MATCH)
        .and_then(|v| v.to_str().ok())
        .map(str::trim)
        .filter(|s| !s.is_empty() && *s != "*")
    {
        let stripped = raw.trim_matches('"');
        let parsed = stripped
            .rsplit("-v")
            .next()
            .and_then(|s| s.parse::<i64>().ok())
            .or_else(|| stripped.parse::<i64>().ok());
        match parsed {
            Some(v) => Some(v),
            None => {
                return Err(v1_error(
                    StatusCode::PRECONDITION_FAILED,
                    "INVALID_IF_MATCH",
                    "If-Match header is not a valid playlist version token",
                ));
            }
        }
    } else {
        None
    };

    if let (Some(h), Some(b)) = (header_ver, expected_body) {
        if h != b {
            return Err(v1_error(
                StatusCode::BAD_REQUEST,
                "CONFLICTING_VERSION_PRECONDITION",
                "If-Match header does not match expected_version body field",
            ));
        }
    }

    Ok(header_ver.or(expected_body))
}

fn playlist_with_version_json(playlist: &michi_core::Playlist, version: i64) -> serde_json::Value {
    let mut val = serde_json::to_value(playlist).unwrap_or_else(|_| serde_json::json!({}));
    if let Some(obj) = val.as_object_mut() {
        obj.insert("version".to_string(), serde_json::json!(version));
        obj.insert(
            "etag".to_string(),
            serde_json::json!(playlist_etag(&playlist.id, version)),
        );
    }
    val
}

fn playlist_track_safe_json(
    pt: &michi_core::PlaylistTrack,
    track: michi_core::Track,
) -> serde_json::Value {
    let mut val = track_to_safe_json(track);
    if let Some(obj) = val.as_object_mut() {
        obj.insert("entry_id".to_string(), serde_json::json!(pt.id));
        obj.insert("position".to_string(), serde_json::json!(pt.position));
        obj.insert("added_at".to_string(), serde_json::json!(pt.added_at));
    }
    val
}

#[derive(Debug, Deserialize, Default)]
pub struct PlaylistsQuery {
    pub page: Option<i64>,
    #[serde(alias = "pageSize")]
    pub page_size: Option<i64>,
    pub limit: Option<i64>,
    pub offset: Option<i64>,
}

pub async fn playlists_handler(
    State(state): State<AppState>,
    principal: Option<axum::extract::Extension<AuthenticatedPrincipal>>,
    Query(query): Query<PlaylistsQuery>,
) -> Result<Json<serde_json::Value>, (StatusCode, Json<serde_json::Value>)> {
    if let (Some(l), Some(ps)) = (query.limit, query.page_size) {
        if l != ps {
            return Err(v1_error(
                StatusCode::BAD_REQUEST,
                "CONFLICTING_PAGE_SIZE",
                "limit and page_size/pageSize parameters conflict",
            ));
        }
    }
    let limit = query.limit.or(query.page_size).unwrap_or(50).clamp(1, 200);
    let offset = if let Some(o) = query.offset {
        o.max(0)
    } else if let Some(p) = query.page {
        (p.max(1) - 1).saturating_mul(limit)
    } else {
        0
    };

    let allowed_vec: Option<Vec<String>> = principal.as_ref().and_then(|p| {
        if p.0.is_admin() {
            None
        } else {
            p.0.resources
                .playlists
                .as_ref()
                .map(|set| set.iter().cloned().collect())
        }
    });

    let (rows, total) =
        michi_db::list_playlists_paged_sql(&state.db, limit, offset, allowed_vec.as_deref())
            .await
            .map_err(|e| {
                v1_error(
                    StatusCode::INTERNAL_SERVER_ERROR,
                    "DATABASE_ERROR",
                    &e.to_string(),
                )
            })?;

    let page_items: Vec<serde_json::Value> = rows
        .iter()
        .map(|(pl, ver)| playlist_with_version_json(pl, *ver))
        .collect();

    let returned = page_items.len() as i64;
    let has_more = offset.saturating_add(returned) < total;
    let page = (offset / limit) + 1;

    Ok(Json(serde_json::json!({
        "playlists": page_items,
        "items": page_items,
        "total": total,
        "page": page,
        "page_size": limit,
        "limit": limit,
        "offset": offset,
        "has_more": has_more,
    })))
}

#[derive(Debug, Deserialize)]
pub struct CreatePlaylistBody {
    pub name: String,
    pub description: Option<String>,
    /// TC01 / LC-04: Optional atomic initial tracks created inside a single DB transaction.
    #[serde(default)]
    pub track_ids: Option<Vec<Uuid>>,
}

pub async fn create_playlist_handler(
    State(state): State<AppState>,
    principal: Option<axum::extract::Extension<AuthenticatedPrincipal>>,
    Json(body): Json<CreatePlaylistBody>,
) -> Result<(HeaderMap, Json<serde_json::Value>), (StatusCode, Json<serde_json::Value>)> {
    if body.name.trim().is_empty() {
        return Err(v1_error(
            StatusCode::BAD_REQUEST,
            "VALIDATION_ERROR",
            "playlist name is required",
        ));
    }
    let _fence = authorize_playlist_mutation(
        &state,
        principal.as_ref().map(|p| &p.0),
        AccessScope::PlaylistWrite,
        None,
        true,
    )
    .await?;
    let input = michi_core::PlaylistCreate {
        name: body.name.trim().to_string(),
        description: body.description,
    };
    let (playlist, version) = if let Some(ref tids) = body.track_ids {
        if !tids.is_empty() {
            let (pl, ver, _) = michi_db::create_playlist_with_tracks(&state.db, &input, None, tids)
                .await
                .map_err(|e| map_cas_error(e, &Uuid::nil()))?;
            (pl, ver)
        } else {
            let pl = michi_db::create_playlist(&state.db, &input, None)
                .await
                .map_err(|e| {
                    v1_error(
                        StatusCode::INTERNAL_SERVER_ERROR,
                        "DATABASE_ERROR",
                        &e.to_string(),
                    )
                })?;
            let ver = michi_db::get_playlist_version(&state.db, &pl.id)
                .await
                .ok()
                .flatten()
                .unwrap_or(1);
            (pl, ver)
        }
    } else {
        let pl = michi_db::create_playlist(&state.db, &input, None)
            .await
            .map_err(|e| {
                v1_error(
                    StatusCode::INTERNAL_SERVER_ERROR,
                    "DATABASE_ERROR",
                    &e.to_string(),
                )
            })?;
        let ver = michi_db::get_playlist_version(&state.db, &pl.id)
            .await
            .ok()
            .flatten()
            .unwrap_or(1);
        (pl, ver)
    };
    drop(_fence);

    let safe_tracks: Vec<serde_json::Value> = if playlist.track_count > 0 {
        michi_db::get_playlist_tracks_paged(&state.db, &playlist.id, 500, 0)
            .await
            .map(|(rows, _)| {
                rows.into_iter()
                    .map(|(pt, t)| playlist_track_safe_json(&pt, t))
                    .collect()
            })
            .unwrap_or_default()
    } else {
        Vec::new()
    };

    let _ = state.tx.send(
        serde_json::json!({
            "type": "playlist_updated",
            "playlist_id": playlist.id,
            "version": version,
        })
        .to_string(),
    );

    let mut resp_headers = HeaderMap::new();
    if let Ok(v) = header::HeaderValue::from_str(&playlist_etag(&playlist.id, version)) {
        resp_headers.insert(header::ETAG, v);
    }

    let pl_json = playlist_with_version_json(&playlist, version);
    Ok((
        resp_headers,
        Json(serde_json::json!({
            "playlist": pl_json,
            "id": playlist.id,
            "name": playlist.name,
            "description": playlist.description,
            "track_count": playlist.track_count,
            "tracks": safe_tracks,
            "updated_at": playlist.updated_at,
            "version": version,
        })),
    ))
}

pub async fn get_playlist_handler(
    State(state): State<AppState>,
    principal: Option<axum::extract::Extension<AuthenticatedPrincipal>>,
    Path(id): Path<Uuid>,
    Query(query): Query<PlaylistsQuery>,
) -> Result<(HeaderMap, Json<serde_json::Value>), (StatusCode, Json<serde_json::Value>)> {
    check_playlist_resource(principal.as_ref().map(|p| &p.0), &id)?;
    let playlist = michi_db::get_playlist(&state.db, &id)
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
                "NOT_FOUND",
                &format!("playlist not found: {id}"),
            )
        })?;
    let version = michi_db::get_playlist_version(&state.db, &id)
        .await
        .ok()
        .flatten()
        .unwrap_or(1);
    let limit = query.limit.or(query.page_size).unwrap_or(200).clamp(1, 500);
    let offset = query
        .offset
        .unwrap_or_else(|| query.page.map(|p| (p.max(1) - 1) * limit).unwrap_or(0))
        .max(0);
    let (tracks, total_tracks) = michi_db::get_playlist_tracks_paged(&state.db, &id, limit, offset)
        .await
        .map_err(|e| {
            v1_error(
                StatusCode::INTERNAL_SERVER_ERROR,
                "DATABASE_ERROR",
                &e.to_string(),
            )
        })?;
    let safe_tracks: Vec<serde_json::Value> = tracks
        .into_iter()
        .map(|(pt, t)| playlist_track_safe_json(&pt, t))
        .collect();
    let has_more = offset.saturating_add(safe_tracks.len() as i64) < total_tracks;

    let mut resp_headers = HeaderMap::new();
    if let Ok(v) = header::HeaderValue::from_str(&playlist_etag(&playlist.id, version)) {
        resp_headers.insert(header::ETAG, v);
    }

    let pl_json = playlist_with_version_json(&playlist, version);
    Ok((
        resp_headers,
        Json(serde_json::json!({
            "playlist": pl_json,
            "id": playlist.id,
            "name": playlist.name,
            "description": playlist.description,
            "track_count": total_tracks,
            "tracks": safe_tracks,
            "total": total_tracks,
            "limit": limit,
            "offset": offset,
            "has_more": has_more,
            "updated_at": playlist.updated_at,
            "version": version,
        })),
    ))
}

#[derive(Debug, Deserialize)]
pub struct UpdatePlaylistBody {
    pub name: Option<String>,
    pub description: Option<String>,
    pub expected_version: Option<i64>,
}

pub async fn update_playlist_handler(
    State(state): State<AppState>,
    principal: Option<axum::extract::Extension<AuthenticatedPrincipal>>,
    Path(id): Path<Uuid>,
    headers: HeaderMap,
    Json(body): Json<UpdatePlaylistBody>,
) -> Result<(HeaderMap, Json<serde_json::Value>), (StatusCode, Json<serde_json::Value>)> {
    let expected = parse_if_match_version(&headers, body.expected_version)?;
    let _fence = authorize_playlist_mutation(
        &state,
        principal.as_ref().map(|p| &p.0),
        AccessScope::PlaylistWrite,
        Some(&id),
        false,
    )
    .await?;

    let name_ref = body.name.as_deref();
    let desc_ref = body.description.as_deref().map(Some);
    let (updated, version) =
        michi_db::update_playlist_cas(&state.db, &id, expected, name_ref, desc_ref)
            .await
            .map_err(|e| map_cas_error(e, &id))?;
    drop(_fence);

    // Emit event strictly POST-COMMIT (R3-A02)
    let _ = state.tx.send(
        serde_json::json!({
            "type": "playlist_updated",
            "playlist_id": id,
            "version": version,
        })
        .to_string(),
    );

    let mut resp_headers = HeaderMap::new();
    if let Ok(v) = header::HeaderValue::from_str(&playlist_etag(&id, version)) {
        resp_headers.insert(header::ETAG, v);
    }

    let pl_json = playlist_with_version_json(&updated, version);
    Ok((
        resp_headers,
        Json(serde_json::json!({
            "playlist": pl_json,
            "id": updated.id,
            "name": updated.name,
            "description": updated.description,
            "track_count": updated.track_count,
            "updated_at": updated.updated_at,
            "version": version,
            "status": "ok",
        })),
    ))
}

pub async fn delete_playlist_handler(
    State(state): State<AppState>,
    principal: Option<axum::extract::Extension<AuthenticatedPrincipal>>,
    Path(id): Path<Uuid>,
    headers: HeaderMap,
) -> Result<Json<serde_json::Value>, (StatusCode, Json<serde_json::Value>)> {
    let expected = parse_if_match_version(&headers, None)?;
    let _fence = authorize_playlist_mutation(
        &state,
        principal.as_ref().map(|p| &p.0),
        AccessScope::PlaylistWrite,
        Some(&id),
        false,
    )
    .await?;
    michi_db::delete_playlist_cas(&state.db, &id, expected)
        .await
        .map_err(|e| map_cas_error(e, &id))?;
    drop(_fence);

    let _ = state.tx.send(
        serde_json::json!({
            "type": "playlist_updated",
            "playlist_id": id,
            "deleted": true,
        })
        .to_string(),
    );
    Ok(Json(serde_json::json!({ "status": "deleted" })))
}

pub async fn get_playlist_tracks_handler(
    State(state): State<AppState>,
    principal: Option<axum::extract::Extension<AuthenticatedPrincipal>>,
    Path(id): Path<Uuid>,
    Query(query): Query<PlaylistsQuery>,
) -> Result<(HeaderMap, Json<serde_json::Value>), (StatusCode, Json<serde_json::Value>)> {
    check_playlist_resource(principal.as_ref().map(|p| &p.0), &id)?;
    let playlist = michi_db::get_playlist(&state.db, &id)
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
                "NOT_FOUND",
                &format!("playlist not found: {id}"),
            )
        })?;

    let version = michi_db::get_playlist_version(&state.db, &id)
        .await
        .ok()
        .flatten()
        .unwrap_or(1);

    let limit = query.limit.or(query.page_size).unwrap_or(200).clamp(1, 500);
    let offset = query
        .offset
        .unwrap_or_else(|| query.page.map(|p| (p.max(1) - 1) * limit).unwrap_or(0))
        .max(0);

    let (tracks, total) = michi_db::get_playlist_tracks_paged(&state.db, &id, limit, offset)
        .await
        .map_err(|e| {
            v1_error(
                StatusCode::INTERNAL_SERVER_ERROR,
                "DATABASE_ERROR",
                &e.to_string(),
            )
        })?;

    // MSV-F08 / V17: Strictly sanitized Track DTO — NEVER emit raw `michi_core::Track` (file_path).
    let safe_tracks: Vec<serde_json::Value> = tracks
        .into_iter()
        .map(|(pt, t)| playlist_track_safe_json(&pt, t))
        .collect();
    let has_more = offset.saturating_add(safe_tracks.len() as i64) < total;

    let mut resp_headers = HeaderMap::new();
    if let Ok(v) = header::HeaderValue::from_str(&playlist_etag(&id, version)) {
        resp_headers.insert(header::ETAG, v);
    }

    Ok((
        resp_headers,
        Json(serde_json::json!({
            "playlist": playlist_with_version_json(&playlist, version),
            "tracks": safe_tracks,
            "total": total,
            "limit": limit,
            "offset": offset,
            "has_more": has_more,
            "version": version,
        })),
    ))
}

#[derive(Debug, Deserialize)]
pub struct ReplacePlaylistTracksBody {
    pub track_ids: Vec<Uuid>,
    pub expected_version: Option<i64>,
}

/// POST /api/v1/playlists/:id/tracks
///
/// Atomic single-transaction bulk track replacement with optimistic concurrency (`If-Match` / `expected_version`).
pub async fn replace_playlist_tracks_handler(
    State(state): State<AppState>,
    principal: Option<axum::extract::Extension<AuthenticatedPrincipal>>,
    Path(id): Path<Uuid>,
    headers: HeaderMap,
    Json(body): Json<ReplacePlaylistTracksBody>,
) -> Result<(HeaderMap, Json<serde_json::Value>), (StatusCode, Json<serde_json::Value>)> {
    let expected = parse_if_match_version(&headers, body.expected_version)?;
    let _fence = authorize_playlist_mutation(
        &state,
        principal.as_ref().map(|p| &p.0),
        AccessScope::PlaylistWrite,
        Some(&id),
        false,
    )
    .await?;

    let version = michi_db::replace_playlist_tracks_cas(&state.db, &id, expected, &body.track_ids)
        .await
        .map_err(|e| map_cas_error(e, &id))?;
    drop(_fence);

    let playlist = michi_db::get_playlist(&state.db, &id)
        .await
        .ok()
        .flatten()
        .ok_or_else(|| {
            v1_error(
                StatusCode::NOT_FOUND,
                "NOT_FOUND",
                &format!("playlist not found: {id}"),
            )
        })?;

    let (tracks, _) = michi_db::get_playlist_tracks_paged(&state.db, &id, 500, 0)
        .await
        .unwrap_or_default();
    let safe_tracks: Vec<serde_json::Value> = tracks
        .into_iter()
        .map(|(pt, t)| playlist_track_safe_json(&pt, t))
        .collect();

    let _ = state.tx.send(
        serde_json::json!({
            "type": "playlist_updated",
            "playlist_id": id,
            "version": version,
        })
        .to_string(),
    );

    let mut resp_headers = HeaderMap::new();
    if let Ok(v) = header::HeaderValue::from_str(&playlist_etag(&id, version)) {
        resp_headers.insert(header::ETAG, v);
    }

    Ok((
        resp_headers,
        Json(serde_json::json!({
            "playlist": playlist_with_version_json(&playlist, version),
            "id": playlist.id,
            "name": playlist.name,
            "description": playlist.description,
            "track_count": playlist.track_count,
            "tracks": safe_tracks,
            "updated_at": playlist.updated_at,
            "version": version,
            "status": "ok",
        })),
    ))
}

pub async fn add_playlist_track_handler(
    State(state): State<AppState>,
    principal: Option<axum::extract::Extension<AuthenticatedPrincipal>>,
    Path((playlist_id, track_id)): Path<(Uuid, Uuid)>,
    headers: HeaderMap,
) -> Result<(HeaderMap, Json<serde_json::Value>), (StatusCode, Json<serde_json::Value>)> {
    let expected = parse_if_match_version(&headers, None)?;
    let _fence = authorize_playlist_mutation(
        &state,
        principal.as_ref().map(|p| &p.0),
        AccessScope::PlaylistWrite,
        Some(&playlist_id),
        false,
    )
    .await?;
    let (pt, version) =
        michi_db::add_track_to_playlist_cas(&state.db, &playlist_id, &track_id, expected)
            .await
            .map_err(|e| map_cas_error(e, &playlist_id))?;
    drop(_fence);

    let _ = state.tx.send(
        serde_json::json!({
            "type": "playlist_updated",
            "playlist_id": playlist_id,
            "version": version,
        })
        .to_string(),
    );

    let mut resp_headers = HeaderMap::new();
    if let Ok(v) = header::HeaderValue::from_str(&playlist_etag(&playlist_id, version)) {
        resp_headers.insert(header::ETAG, v);
    }

    Ok((
        resp_headers,
        Json(serde_json::json!({
            "playlist_track": pt,
            "entry_id": pt.id,
            "version": version,
            "status": "ok"
        })),
    ))
}

pub async fn remove_playlist_track_handler(
    State(state): State<AppState>,
    principal: Option<axum::extract::Extension<AuthenticatedPrincipal>>,
    Path((playlist_id, track_id)): Path<(Uuid, Uuid)>,
    headers: HeaderMap,
) -> Result<(HeaderMap, Json<serde_json::Value>), (StatusCode, Json<serde_json::Value>)> {
    let expected = parse_if_match_version(&headers, None)?;
    let _fence = authorize_playlist_mutation(
        &state,
        principal.as_ref().map(|p| &p.0),
        AccessScope::PlaylistWrite,
        Some(&playlist_id),
        false,
    )
    .await?;
    let (deleted, version) =
        michi_db::remove_playlist_entry_cas(&state.db, &playlist_id, &track_id, false, expected)
            .await
            .map_err(|e| map_cas_error(e, &playlist_id))?;
    drop(_fence);

    if deleted {
        let _ = state.tx.send(
            serde_json::json!({
                "type": "playlist_updated",
                "playlist_id": playlist_id,
                "version": version,
            })
            .to_string(),
        );
    }

    let mut resp_headers = HeaderMap::new();
    if let Ok(v) = header::HeaderValue::from_str(&playlist_etag(&playlist_id, version)) {
        resp_headers.insert(header::ETAG, v);
    }

    Ok((
        resp_headers,
        Json(serde_json::json!({
            "deleted": deleted,
            "version": version,
            "status": "ok"
        })),
    ))
}

/// DELETE /api/v1/playlists/:playlist_id/entries/:entry_id (R3-A02 / V19)
///
/// Unambiguously removes one specific entry by `entry_id` even when duplicate `track_id`s exist.
pub async fn remove_playlist_entry_handler(
    State(state): State<AppState>,
    principal: Option<axum::extract::Extension<AuthenticatedPrincipal>>,
    Path((playlist_id, entry_id)): Path<(Uuid, Uuid)>,
    headers: HeaderMap,
) -> Result<(HeaderMap, Json<serde_json::Value>), (StatusCode, Json<serde_json::Value>)> {
    let expected = parse_if_match_version(&headers, None)?;
    let _fence = authorize_playlist_mutation(
        &state,
        principal.as_ref().map(|p| &p.0),
        AccessScope::PlaylistWrite,
        Some(&playlist_id),
        false,
    )
    .await?;
    let (deleted, version) =
        michi_db::remove_playlist_entry_cas(&state.db, &playlist_id, &entry_id, true, expected)
            .await
            .map_err(|e| map_cas_error(e, &playlist_id))?;
    drop(_fence);

    if deleted {
        let _ = state.tx.send(
            serde_json::json!({
                "type": "playlist_updated",
                "playlist_id": playlist_id,
                "version": version,
            })
            .to_string(),
        );
    }

    let mut resp_headers = HeaderMap::new();
    if let Ok(v) = header::HeaderValue::from_str(&playlist_etag(&playlist_id, version)) {
        resp_headers.insert(header::ETAG, v);
    }

    Ok((
        resp_headers,
        Json(serde_json::json!({
            "deleted": deleted,
            "entry_id": entry_id,
            "version": version,
            "status": "ok"
        })),
    ))
}

#[derive(Debug, Deserialize)]
pub struct ReorderPlaylistBody {
    #[serde(default)]
    pub track_ids: Vec<Uuid>,
    #[serde(default)]
    pub entry_ids: Option<Vec<Uuid>>,
    pub expected_version: Option<i64>,
}

pub async fn reorder_playlist_tracks_handler(
    State(state): State<AppState>,
    principal: Option<axum::extract::Extension<AuthenticatedPrincipal>>,
    Path(id): Path<Uuid>,
    headers: HeaderMap,
    Json(body): Json<ReorderPlaylistBody>,
) -> Result<(HeaderMap, Json<serde_json::Value>), (StatusCode, Json<serde_json::Value>)> {
    let expected = parse_if_match_version(&headers, body.expected_version)?;
    let _fence = authorize_playlist_mutation(
        &state,
        principal.as_ref().map(|p| &p.0),
        AccessScope::PlaylistWrite,
        Some(&id),
        false,
    )
    .await?;

    let version = if let Some(ref eids) = body.entry_ids {
        michi_db::reorder_playlist_entries_cas(&state.db, &id, expected, eids)
            .await
            .map_err(|e| map_cas_error(e, &id))?
    } else {
        michi_db::replace_playlist_tracks_cas(&state.db, &id, expected, &body.track_ids)
            .await
            .map_err(|e| map_cas_error(e, &id))?
    };
    drop(_fence);

    let _ = state.tx.send(
        serde_json::json!({
            "type": "playlist_updated",
            "playlist_id": id,
            "version": version,
        })
        .to_string(),
    );

    let mut resp_headers = HeaderMap::new();
    if let Ok(v) = header::HeaderValue::from_str(&playlist_etag(&id, version)) {
        resp_headers.insert(header::ETAG, v);
    }

    Ok((
        resp_headers,
        Json(serde_json::json!({ "status": "ok", "version": version })),
    ))
}

#[derive(Debug, Deserialize, Default)]
pub struct PlayPlaylistBody {
    #[serde(default)]
    pub start_index: Option<usize>,
    #[serde(default)]
    pub operation_id: Option<String>,
}

/// POST /api/v1/playlists/:id/play (R3-C03 / R3-T084)
///
/// Builds the server's active queue from the authorized playlist in exact server order
/// and plays on the server engine without streaming/transferring audio bytes to the caller.
pub async fn play_playlist_handler(
    State(state): State<AppState>,
    headers: HeaderMap,
    principal: Option<axum::extract::Extension<AuthenticatedPrincipal>>,
    Path(id): Path<Uuid>,
    body: Option<Json<PlayPlaylistBody>>,
) -> Result<Json<serde_json::Value>, (StatusCode, Json<serde_json::Value>)> {
    if state.disabled_modules.read().await.contains("playback") {
        return Err(v1_error(
            StatusCode::SERVICE_UNAVAILABLE,
            "MODULE_DISABLED",
            "playback module is disabled",
        ));
    }
    let verified = if let Some(axum::extract::Extension(ref p)) = principal {
        let fresh = crate::auth::revalidate_principal_at_mutation_boundary(
            &state,
            p,
            AccessScope::PlaybackControl,
        )
        .await?;
        if !fresh.has_scope(AccessScope::QueueWrite) || !fresh.has_scope(AccessScope::PlaylistRead)
        {
            return Err(v1_error(
                StatusCode::FORBIDDEN,
                "SCOPE_DENIED",
                "playing a playlist requires playlist.read, playback.control, and queue.write",
            ));
        }
        check_playlist_resource(Some(&fresh), &id)?;
        Some(fresh)
    } else {
        None
    };

    let body = body.map(|b| b.0).unwrap_or_default();
    let op_id = crate::playback_queue::extract_and_validate_idempotency_key(
        &headers,
        body.operation_id.as_deref(),
    )?;

    let mut guard = if let Some(ref key) = op_id {
        let Some(ref p) = verified else {
            return Err(v1_error(
                StatusCode::UNAUTHORIZED,
                "AUTH_REQUIRED",
                "idempotent playlist play requires authenticated principal",
            ));
        };
        use sha2::{Digest, Sha256};
        let hash = hex::encode(Sha256::digest(
            serde_json::to_vec(&serde_json::json!({
                "playlist_id": id,
                "start_index": body.start_index,
            }))
            .unwrap_or_default(),
        ));
        let server_identity = state.identity.michi_id().to_string();
        match state
            .queue_coordinator
            .begin_idempotent_operation(
                &state.db,
                &p.principal_id,
                &server_identity,
                "playlist.play",
                key,
                &hash,
            )
            .await?
        {
            crate::playback_queue::IdempotencyBeginOutcome::Replay(st, val) => {
                if st.is_success() {
                    return Ok(Json(val));
                }
                return Err((st, Json(val)));
            }
            crate::playback_queue::IdempotencyBeginOutcome::Acquired(g) => Some(g),
        }
    } else {
        None
    };

    let _playlist = michi_db::get_playlist(&state.db, &id)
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
                "NOT_FOUND",
                &format!("playlist not found: {id}"),
            )
        })?;

    let (entries, _) = michi_db::get_playlist_tracks_paged(&state.db, &id, 500, 0)
        .await
        .map_err(|e| {
            v1_error(
                StatusCode::INTERNAL_SERVER_ERROR,
                "DATABASE_ERROR",
                &e.to_string(),
            )
        })?;

    if entries.is_empty() {
        let err = v1_error(
            StatusCode::BAD_REQUEST,
            "PLAYLIST_EMPTY",
            "cannot play an empty playlist",
        );
        if let Some(g) = guard {
            g.commit("REJECTED", err.0, &err.1 .0).await;
        }
        return Err(err);
    }

    if let Some(ref mut g) = guard {
        g.mark_mutation_started();
    }

    let _lock = state.queue_coordinator.lock().await;
    state.queue_coordinator.ensure_coherent()?;

    let tracks: Vec<michi_core::Track> = entries.into_iter().map(|(_, t)| t).collect();
    let start_idx = body.start_index.unwrap_or(0).min(tracks.len() - 1);
    let active_queue_id = crate::playback_queue::get_or_create_active_queue(&state.db)
        .await
        .map_err(|e| {
            v1_error(
                StatusCode::INTERNAL_SERVER_ERROR,
                "DATABASE_ERROR",
                &e.to_string(),
            )
        })?;

    let now = chrono::Utc::now().to_rfc3339();
    let mut tx = state.db.begin_with("BEGIN IMMEDIATE").await.map_err(|e| {
        v1_error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "DATABASE_ERROR",
            &e.to_string(),
        )
    })?;
    sqlx::query("DELETE FROM queue_items WHERE queue_id = ?")
        .bind(active_queue_id.to_string())
        .execute(&mut *tx)
        .await
        .map_err(|e| {
            v1_error(
                StatusCode::INTERNAL_SERVER_ERROR,
                "DATABASE_ERROR",
                &e.to_string(),
            )
        })?;
    for (pos, t) in tracks.iter().enumerate() {
        sqlx::query(
            "INSERT INTO queue_items (id, queue_id, track_id, position, added_at) VALUES (?, ?, ?, ?, ?)",
        )
        .bind(Uuid::new_v4().to_string())
        .bind(active_queue_id.to_string())
        .bind(t.id.to_string())
        .bind(pos as i64)
        .bind(&now)
        .execute(&mut *tx)
        .await
        .map_err(|e| v1_error(StatusCode::INTERNAL_SERVER_ERROR, "DATABASE_ERROR", &e.to_string()))?;
    }
    tx.commit().await.map_err(|e| {
        v1_error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "DATABASE_ERROR",
            &e.to_string(),
        )
    })?;

    if let Err(e) = state
        .playback_engine
        .set_queue(tracks.clone(), start_idx, None)
        .await
    {
        return Err(v1_error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "ENGINE_ERROR",
            &e.to_string(),
        ));
    }

    let queue_version = state.queue_coordinator.bump_version();
    let server_boot_id = state.queue_coordinator.server_boot_id();

    let mut resp = serde_json::json!({
        "status": "ok",
        "playlist_id": id,
        "queue_id": active_queue_id,
        "queue_version": queue_version,
        "server_boot_id": server_boot_id,
        "tracks_queued": tracks.len(),
        "start_index": start_idx,
    });
    if let (Some(key), Some(g)) = (op_id, guard) {
        if let Some(obj) = resp.as_object_mut() {
            obj.insert("operation_id".to_string(), serde_json::json!(key));
            obj.insert("idempotent_replay".to_string(), serde_json::json!(false));
        }
        g.commit("APPLIED", StatusCode::OK, &resp).await;
    }

    let _ = state.tx.send(
        serde_json::json!({
            "type": "queue_updated",
            "queue_id": active_queue_id,
            "queue_version": queue_version,
            "server_boot_id": server_boot_id,
            "playlist_id": id,
        })
        .to_string(),
    );

    Ok(Json(resp))
}

// ── Smart Playlists (SQL-bounded, zero full-catalog RAM load) ────────────────

#[derive(Debug, Deserialize)]
pub struct SmartPlaylistBody {
    pub name: String,
    pub rule: String,
    pub params: Option<serde_json::Value>,
}

pub async fn smart_playlist_handler(
    State(state): State<AppState>,
    principal: Option<axum::extract::Extension<AuthenticatedPrincipal>>,
    Json(body): Json<SmartPlaylistBody>,
) -> Result<Json<serde_json::Value>, (StatusCode, Json<serde_json::Value>)> {
    if body.name.trim().is_empty() {
        return Err(v1_error(
            StatusCode::BAD_REQUEST,
            "VALIDATION_ERROR",
            "playlist name is required",
        ));
    }
    let _fence = authorize_playlist_mutation(
        &state,
        principal.as_ref().map(|p| &p.0),
        AccessScope::PlaylistWrite,
        None,
        true,
    )
    .await?;

    let limit = body
        .params
        .as_ref()
        .and_then(|p| p.get("limit").and_then(|v| v.as_u64()))
        .unwrap_or(50)
        .min(200) as i64;

    let track_ids: Vec<Uuid> = match body.rule.as_str() {
        "most_played" => sqlx::query_scalar::<_, String>(
            "SELECT track_id FROM play_history GROUP BY track_id ORDER BY COUNT(*) DESC LIMIT ?",
        )
        .bind(limit)
        .fetch_all(&state.db)
        .await
        .map_err(|e| v1_error(StatusCode::INTERNAL_SERVER_ERROR, "DATABASE_ERROR", &e.to_string()))?
        .into_iter()
        .filter_map(|s| Uuid::parse_str(&s).ok())
        .collect(),
        "favorites" => sqlx::query_scalar::<_, String>(
            "SELECT id FROM tracks WHERE starred = 1 ORDER BY starred_at DESC LIMIT ?",
        )
        .bind(limit)
        .fetch_all(&state.db)
        .await
        .unwrap_or_default()
        .into_iter()
        .filter_map(|s| Uuid::parse_str(&s).ok())
        .collect(),
        "newest" => sqlx::query_scalar::<_, String>(
            "SELECT id FROM tracks ORDER BY created_at DESC LIMIT ?",
        )
        .bind(limit)
        .fetch_all(&state.db)
        .await
        .unwrap_or_default()
        .into_iter()
        .filter_map(|s| Uuid::parse_str(&s).ok())
        .collect(),
        "recently_played" => sqlx::query_scalar::<_, String>(
            "SELECT track_id FROM play_history GROUP BY track_id ORDER BY MAX(played_at) DESC LIMIT ?",
        )
        .bind(limit)
        .fetch_all(&state.db)
        .await
        .map_err(|e| v1_error(StatusCode::INTERNAL_SERVER_ERROR, "DATABASE_ERROR", &e.to_string()))?
        .into_iter()
        .filter_map(|s| Uuid::parse_str(&s).ok())
        .collect(),
        "unplayed" => sqlx::query_scalar::<_, String>(
            "SELECT t.id FROM tracks t LEFT JOIN play_history h ON h.track_id = t.id WHERE h.track_id IS NULL LIMIT ?",
        )
        .bind(limit)
        .fetch_all(&state.db)
        .await
        .unwrap_or_default()
        .into_iter()
        .filter_map(|s| Uuid::parse_str(&s).ok())
        .collect(),
        "by_genre" => {
            let genre = body
                .params
                .as_ref()
                .and_then(|p| p.get("genre").and_then(|v| v.as_str()))
                .unwrap_or("");
            sqlx::query_scalar::<_, String>(
                "SELECT id FROM tracks WHERE genre = ? LIMIT ?",
            )
            .bind(genre)
            .bind(limit)
            .fetch_all(&state.db)
            .await
            .unwrap_or_default()
            .into_iter()
            .filter_map(|s| Uuid::parse_str(&s).ok())
            .collect()
        }
        "by_year" => {
            let year = body
                .params
                .as_ref()
                .and_then(|p| p.get("year").and_then(|v| v.as_i64()))
                .unwrap_or(2020);
            sqlx::query_scalar::<_, String>(
                "SELECT id FROM tracks WHERE year = ? LIMIT ?",
            )
            .bind(year)
            .bind(limit)
            .fetch_all(&state.db)
            .await
            .unwrap_or_default()
            .into_iter()
            .filter_map(|s| Uuid::parse_str(&s).ok())
            .collect()
        }
        "random" => sqlx::query_scalar::<_, String>(
            "SELECT id FROM tracks ORDER BY RANDOM() LIMIT ?",
        )
        .bind(limit)
        .fetch_all(&state.db)
        .await
        .unwrap_or_default()
        .into_iter()
        .filter_map(|s| Uuid::parse_str(&s).ok())
        .collect(),
        _ => {
            return Err(v1_error(
                StatusCode::BAD_REQUEST,
                "INVALID_RULE",
                &format!("unknown rule: {}. Supported: most_played, favorites, newest, recently_played, unplayed, by_genre, by_year, random", body.rule),
            ));
        }
    };

    let input = michi_core::PlaylistCreate {
        name: body.name.trim().to_string(),
        description: Some(format!("Smart playlist: {}", body.rule)),
    };

    let (playlist, version, tracks_added) =
        michi_db::create_playlist_with_tracks(&state.db, &input, None, &track_ids)
            .await
            .map_err(|e| map_cas_error(e, &Uuid::nil()))?;
    drop(_fence);

    let _ = state.tx.send(
        serde_json::json!({
            "type": "playlist_updated",
            "playlist_id": playlist.id,
            "version": version,
        })
        .to_string(),
    );

    Ok(Json(serde_json::json!({
        "playlist": playlist_with_version_json(&playlist, version),
        "tracks_added": tracks_added,
        "rule": body.rule,
        "version": version,
    })))
}

pub async fn export_playlist_m3u_handler(
    State(state): State<AppState>,
    principal: Option<axum::extract::Extension<AuthenticatedPrincipal>>,
    Path(id): Path<Uuid>,
) -> Result<Response, (StatusCode, Json<serde_json::Value>)> {
    use axum::body::Body;
    check_playlist_resource(principal.as_ref().map(|p| &p.0), &id)?;

    let playlist = michi_db::get_playlist(&state.db, &id)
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
                "NOT_FOUND",
                &format!("playlist not found: {id}"),
            )
        })?;

    let (tracks, _) = michi_db::get_playlist_tracks_paged(&state.db, &id, 500, 0)
        .await
        .map_err(|e| {
            v1_error(
                StatusCode::INTERNAL_SERVER_ERROR,
                "DATABASE_ERROR",
                &e.to_string(),
            )
        })?;

    // MSV-F08: Never expose physical host filesystem paths or credentials in M3U export.
    let mut m3u = String::from("#EXTM3U\n");
    for (_, track) in &tracks {
        m3u.push_str(&format!(
            "#EXTINF:{},{} - {}\n/api/v1/stream/{}\n",
            track.duration_ms.unwrap_or(0) / 1000,
            track.artist.as_deref().unwrap_or("Unknown"),
            track.title.as_deref().unwrap_or("Unknown"),
            track.id,
        ));
    }

    let filename = format!(
        "{}.m3u",
        playlist
            .name
            .chars()
            .map(|c| if c.is_alphanumeric() || c == '-' || c == '_' {
                c
            } else {
                '_'
            })
            .collect::<String>()
    );
    let response = Response::builder()
        .header(header::CONTENT_TYPE, "audio/x-mpegurl")
        .header(
            header::CONTENT_DISPOSITION,
            format!("attachment; filename=\"{filename}\""),
        )
        .body(Body::from(m3u))
        .unwrap();

    Ok(response)
}
