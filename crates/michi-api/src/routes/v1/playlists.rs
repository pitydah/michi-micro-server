use axum::{
    extract::{Path, Query, State},
    http::{header, HeaderMap, StatusCode},
    response::Response,
    Json,
};
use serde::Deserialize;
use uuid::Uuid;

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

async fn check_playlist_version(
    pool: &sqlx::SqlitePool,
    id: &Uuid,
    expected: Option<i64>,
) -> Result<i64, (StatusCode, Json<serde_json::Value>)> {
    let actual = michi_db::get_playlist_version(pool, id)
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
    if let Some(exp) = expected {
        if exp != actual {
            return Err(playlist_conflict(exp, actual));
        }
    }
    Ok(actual)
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
    Query(query): Query<PlaylistsQuery>,
) -> Result<Json<serde_json::Value>, (StatusCode, Json<serde_json::Value>)> {
    let playlists = michi_db::list_playlists(&state.db, None)
        .await
        .map_err(|e| {
            v1_error(
                StatusCode::INTERNAL_SERVER_ERROR,
                "DATABASE_ERROR",
                &e.to_string(),
            )
        })?;

    let total = playlists.len() as i64;
    let limit = query.limit.or(query.page_size).unwrap_or(100).clamp(1, 500);
    let offset = if let Some(o) = query.offset {
        o.max(0)
    } else if let Some(p) = query.page {
        (p.max(1) - 1).saturating_mul(limit)
    } else {
        0
    };

    let mut page_items = Vec::new();
    for pl in playlists
        .into_iter()
        .skip(offset as usize)
        .take(limit as usize)
    {
        let ver = michi_db::get_playlist_version(&state.db, &pl.id)
            .await
            .ok()
            .flatten()
            .unwrap_or(1);
        page_items.push(playlist_with_version_json(&pl, ver));
    }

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
}

pub async fn create_playlist_handler(
    State(state): State<AppState>,
    Json(body): Json<CreatePlaylistBody>,
) -> Result<(HeaderMap, Json<serde_json::Value>), (StatusCode, Json<serde_json::Value>)> {
    if body.name.trim().is_empty() {
        return Err(v1_error(
            StatusCode::BAD_REQUEST,
            "VALIDATION_ERROR",
            "playlist name is required",
        ));
    }
    let input = michi_core::PlaylistCreate {
        name: body.name.trim().to_string(),
        description: body.description,
    };
    let playlist = michi_db::create_playlist(&state.db, &input, None)
        .await
        .map_err(|e| {
            v1_error(
                StatusCode::INTERNAL_SERVER_ERROR,
                "DATABASE_ERROR",
                &e.to_string(),
            )
        })?;
    let version = michi_db::get_playlist_version(&state.db, &playlist.id)
        .await
        .ok()
        .flatten()
        .unwrap_or(1);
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
            "tracks": [],
            "updated_at": playlist.updated_at,
            "version": version,
        })),
    ))
}

pub async fn get_playlist_handler(
    State(state): State<AppState>,
    Path(id): Path<Uuid>,
) -> Result<(HeaderMap, Json<serde_json::Value>), (StatusCode, Json<serde_json::Value>)> {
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
    let tracks = michi_db::get_playlist_tracks(&state.db, &id)
        .await
        .unwrap_or_default();
    let safe_tracks: Vec<serde_json::Value> = tracks
        .into_iter()
        .map(|(pt, t)| playlist_track_safe_json(&pt, t))
        .collect();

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

#[derive(Debug, Deserialize)]
pub struct UpdatePlaylistBody {
    pub name: Option<String>,
    pub description: Option<String>,
    pub expected_version: Option<i64>,
}

pub async fn update_playlist_handler(
    State(state): State<AppState>,
    Path(id): Path<Uuid>,
    headers: HeaderMap,
    Json(body): Json<UpdatePlaylistBody>,
) -> Result<(HeaderMap, Json<serde_json::Value>), (StatusCode, Json<serde_json::Value>)> {
    let expected = parse_if_match_version(&headers, body.expected_version)?;
    let _current = check_playlist_version(&state.db, &id, expected).await?;

    let name_ref = body.name.as_deref();
    let desc_ref = body.description.as_deref().map(Some);
    let updated = michi_db::update_playlist(&state.db, &id, name_ref, desc_ref)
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

    let version = michi_db::bump_playlist_version(&state.db, &id)
        .await
        .unwrap_or(1);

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
    Path(id): Path<Uuid>,
    headers: HeaderMap,
) -> Result<Json<serde_json::Value>, (StatusCode, Json<serde_json::Value>)> {
    let expected = parse_if_match_version(&headers, None)?;
    if expected.is_some() {
        let _ = check_playlist_version(&state.db, &id, expected).await?;
    }

    let deleted = michi_db::delete_playlist(&state.db, &id)
        .await
        .map_err(|e| {
            v1_error(
                StatusCode::INTERNAL_SERVER_ERROR,
                "DATABASE_ERROR",
                &e.to_string(),
            )
        })?;
    if !deleted {
        return Err(v1_error(
            StatusCode::NOT_FOUND,
            "NOT_FOUND",
            &format!("playlist not found: {id}"),
        ));
    }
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
    Path(id): Path<Uuid>,
) -> Result<(HeaderMap, Json<serde_json::Value>), (StatusCode, Json<serde_json::Value>)> {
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

    let tracks = michi_db::get_playlist_tracks(&state.db, &id)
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

    let mut resp_headers = HeaderMap::new();
    if let Ok(v) = header::HeaderValue::from_str(&playlist_etag(&id, version)) {
        resp_headers.insert(header::ETAG, v);
    }

    Ok((
        resp_headers,
        Json(serde_json::json!({
            "playlist": playlist_with_version_json(&playlist, version),
            "tracks": safe_tracks,
            "total": safe_tracks.len(),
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
/// Reconciles Mobile `LinkClient.updatePlaylistTracks` (`PlaylistTracksUpdateRequest`) with
/// optimistic concurrency (`If-Match` / `expected_version`).
pub async fn replace_playlist_tracks_handler(
    State(state): State<AppState>,
    Path(id): Path<Uuid>,
    headers: HeaderMap,
    Json(body): Json<ReplacePlaylistTracksBody>,
) -> Result<(HeaderMap, Json<serde_json::Value>), (StatusCode, Json<serde_json::Value>)> {
    let expected = parse_if_match_version(&headers, body.expected_version)?;
    let _ = check_playlist_version(&state.db, &id, expected).await?;

    michi_db::reorder_playlist_tracks(&state.db, &id, &body.track_ids)
        .await
        .map_err(|e| {
            v1_error(
                StatusCode::INTERNAL_SERVER_ERROR,
                "DATABASE_ERROR",
                &e.to_string(),
            )
        })?;

    let version = michi_db::bump_playlist_version(&state.db, &id)
        .await
        .unwrap_or(1);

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

    let tracks = michi_db::get_playlist_tracks(&state.db, &id)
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
    Path((playlist_id, track_id)): Path<(Uuid, Uuid)>,
    headers: HeaderMap,
) -> Result<(HeaderMap, Json<serde_json::Value>), (StatusCode, Json<serde_json::Value>)> {
    let expected = parse_if_match_version(&headers, None)?;
    if expected.is_some() {
        let _ = check_playlist_version(&state.db, &playlist_id, expected).await?;
    }

    let pt = michi_db::add_track_to_playlist(&state.db, &playlist_id, &track_id)
        .await
        .map_err(|e| {
            v1_error(
                StatusCode::INTERNAL_SERVER_ERROR,
                "DATABASE_ERROR",
                &e.to_string(),
            )
        })?;
    let version = michi_db::bump_playlist_version(&state.db, &playlist_id)
        .await
        .unwrap_or(1);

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
    Path((playlist_id, track_id)): Path<(Uuid, Uuid)>,
    headers: HeaderMap,
) -> Result<(HeaderMap, Json<serde_json::Value>), (StatusCode, Json<serde_json::Value>)> {
    let expected = parse_if_match_version(&headers, None)?;
    if expected.is_some() {
        let _ = check_playlist_version(&state.db, &playlist_id, expected).await?;
    }

    let deleted = michi_db::remove_track_from_playlist(&state.db, &playlist_id, &track_id)
        .await
        .map_err(|e| {
            v1_error(
                StatusCode::INTERNAL_SERVER_ERROR,
                "DATABASE_ERROR",
                &e.to_string(),
            )
        })?;
    let version = michi_db::bump_playlist_version(&state.db, &playlist_id)
        .await
        .unwrap_or(1);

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
            "deleted": deleted,
            "version": version,
            "status": "ok"
        })),
    ))
}

#[derive(Debug, Deserialize)]
pub struct ReorderPlaylistBody {
    pub track_ids: Vec<Uuid>,
    pub expected_version: Option<i64>,
}

pub async fn reorder_playlist_tracks_handler(
    State(state): State<AppState>,
    Path(id): Path<Uuid>,
    headers: HeaderMap,
    Json(body): Json<ReorderPlaylistBody>,
) -> Result<(HeaderMap, Json<serde_json::Value>), (StatusCode, Json<serde_json::Value>)> {
    let expected = parse_if_match_version(&headers, body.expected_version)?;
    let _ = check_playlist_version(&state.db, &id, expected).await?;

    michi_db::reorder_playlist_tracks(&state.db, &id, &body.track_ids)
        .await
        .map_err(|e| {
            v1_error(
                StatusCode::INTERNAL_SERVER_ERROR,
                "DATABASE_ERROR",
                &e.to_string(),
            )
        })?;
    let version = michi_db::bump_playlist_version(&state.db, &id)
        .await
        .unwrap_or(1);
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

// ── Smart Playlists ────────────────────────────────────────────

#[derive(Debug, Deserialize)]
pub struct SmartPlaylistBody {
    pub name: String,
    pub rule: String,
    pub params: Option<serde_json::Value>,
}

pub async fn smart_playlist_handler(
    State(state): State<AppState>,
    Json(body): Json<SmartPlaylistBody>,
) -> Result<Json<serde_json::Value>, (StatusCode, Json<serde_json::Value>)> {
    if body.name.trim().is_empty() {
        return Err(v1_error(
            StatusCode::BAD_REQUEST,
            "VALIDATION_ERROR",
            "playlist name is required",
        ));
    }

    let limit = body
        .params
        .as_ref()
        .and_then(|p| p.get("limit").and_then(|v| v.as_u64()))
        .unwrap_or(50)
        .min(200) as usize;

    let tracks = match body.rule.as_str() {
        "most_played" => {
            let rows = sqlx::query_as::<_, (String, i64)>(
                "SELECT track_id, COUNT(*) as cnt FROM play_history GROUP BY track_id ORDER BY cnt DESC LIMIT ?"
            )
            .bind(limit as i64)
            .fetch_all(&state.db)
            .await
            .map_err(|e| v1_error(StatusCode::INTERNAL_SERVER_ERROR, "DATABASE_ERROR", &e.to_string()))?;

            let mut result = Vec::new();
            for (tid_str, _) in rows {
                if let Ok(tid) = Uuid::parse_str(&tid_str) {
                    if let Ok(Some(t)) = michi_db::get_track(&state.db, &tid).await {
                        result.push(t);
                    }
                }
            }
            result
        }
        "favorites" => michi_db::get_starred_tracks(&state.db)
            .await
            .unwrap_or_default(),
        "newest" => {
            let mut t = michi_db::list_tracks(&state.db).await.unwrap_or_default();
            t.sort_by_key(|t| std::cmp::Reverse(t.created_at));
            t.truncate(limit);
            t
        }
        "recently_played" => {
            let rows = sqlx::query_as::<_, (String, String)>(
                "SELECT track_id, MAX(played_at) as last FROM play_history GROUP BY track_id ORDER BY last DESC LIMIT ?"
            )
            .bind(limit as i64)
            .fetch_all(&state.db)
            .await
            .map_err(|e| v1_error(StatusCode::INTERNAL_SERVER_ERROR, "DATABASE_ERROR", &e.to_string()))?;

            let mut result = Vec::new();
            for (tid_str, _) in rows {
                if let Ok(tid) = Uuid::parse_str(&tid_str) {
                    if let Ok(Some(t)) = michi_db::get_track(&state.db, &tid).await {
                        result.push(t);
                    }
                }
            }
            result
        }
        "unplayed" => {
            let all = michi_db::list_tracks(&state.db).await.unwrap_or_default();
            let played_ids: std::collections::HashSet<Uuid> =
                sqlx::query_as::<_, (String,)>("SELECT DISTINCT track_id FROM play_history")
                    .fetch_all(&state.db)
                    .await
                    .unwrap_or_default()
                    .into_iter()
                    .filter_map(|(id,)| Uuid::parse_str(&id).ok())
                    .collect();

            all.into_iter()
                .filter(|t| !played_ids.contains(&t.id))
                .take(limit)
                .collect()
        }
        "by_genre" => {
            let genre = body
                .params
                .as_ref()
                .and_then(|p| p.get("genre").and_then(|v| v.as_str()))
                .unwrap_or("");
            let all = michi_db::list_tracks(&state.db).await.unwrap_or_default();
            all.into_iter()
                .filter(|t| t.genre.as_deref() == Some(genre))
                .take(limit)
                .collect()
        }
        "by_year" => {
            let year = body
                .params
                .as_ref()
                .and_then(|p| p.get("year").and_then(|v| v.as_i64()))
                .unwrap_or(2020) as i32;
            let all = michi_db::list_tracks(&state.db).await.unwrap_or_default();
            all.into_iter()
                .filter(|t| t.year == Some(year))
                .take(limit)
                .collect()
        }
        "random" => {
            let all = michi_db::list_tracks(&state.db).await.unwrap_or_default();
            use rand::seq::SliceRandom;
            all.choose_multiple(&mut rand::thread_rng(), limit)
                .cloned()
                .collect()
        }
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

    let playlist = michi_db::create_playlist(&state.db, &input, None)
        .await
        .map_err(|e| {
            v1_error(
                StatusCode::INTERNAL_SERVER_ERROR,
                "DATABASE_ERROR",
                &e.to_string(),
            )
        })?;

    for track in &tracks {
        let _ = michi_db::add_track_to_playlist(&state.db, &playlist.id, &track.id).await;
    }

    let _ = state.tx.send(r#"{"type":"playlist_updated"}"#.to_string());

    Ok(Json(serde_json::json!({
        "playlist": playlist,
        "tracks_added": tracks.len(),
        "rule": body.rule,
    })))
}

pub async fn export_playlist_m3u_handler(
    State(state): State<AppState>,
    Path(id): Path<Uuid>,
) -> Result<Response, (StatusCode, Json<serde_json::Value>)> {
    use axum::body::Body;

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

    let tracks = michi_db::get_playlist_tracks(&state.db, &id)
        .await
        .map_err(|e| {
            v1_error(
                StatusCode::INTERNAL_SERVER_ERROR,
                "DATABASE_ERROR",
                &e.to_string(),
            )
        })?;

    // MSV-F08: Never expose physical host filesystem paths in M3U export; emit logical stream URIs.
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
