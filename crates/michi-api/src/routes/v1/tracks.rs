use axum::{
    extract::{Path, Query, State},
    http::StatusCode,
    Json,
};
use serde::Deserialize;
use sha2::{Digest, Sha256};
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

#[derive(Debug, Deserialize)]
pub struct TracksQuery {
    pub limit: Option<i64>,
    pub offset: Option<i64>,
    pub page: Option<i64>,
    #[serde(alias = "pageSize")]
    pub page_size: Option<i64>,
    pub cursor: Option<i64>,
}

pub fn deterministic_album_id(title: &str, artist: &str) -> String {
    let mut hasher = Sha256::new();
    hasher.update(title.trim().to_ascii_lowercase().as_bytes());
    hasher.update([0u8]);
    hasher.update(artist.trim().to_ascii_lowercase().as_bytes());
    let digest = hex::encode(hasher.finalize());
    format!("alb_{}", &digest[..16])
}

pub fn album_to_json(album: &michi_db::CatalogAlbumSummary) -> serde_json::Value {
    let id = deterministic_album_id(&album.title, &album.artist);
    serde_json::json!({
        "id": id,
        "title": album.title,
        "artist": album.artist,
        "year": album.year,
        "genre": album.genre,
        "track_count": album.track_count,
        "cover_id": album.cover_id,
        "duration_ms": album.duration_ms,
        "starred": album.starred,
        "rating": album.rating,
    })
}

pub fn track_to_safe_json(track: michi_core::Track) -> serde_json::Value {
    let track_id = track.id;
    let album_title = track
        .album
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("Unknown Album");
    let album_artist_eff = track
        .album_artist
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .or_else(|| {
            track
                .artist
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
        })
        .unwrap_or("Unknown Artist");
    let album_id = deterministic_album_id(album_title, album_artist_eff);

    serde_json::json!({
        "id": track_id,
        "title": track.title,
        "artist": track.artist,
        "album": track.album,
        "album_id": album_id,
        "album_artist": track.album_artist,
        "duration_ms": track.duration_ms,
        "format": track.format.as_str(),
        "sample_rate": track.sample_rate,
        "bit_depth": track.bit_depth,
        "channels": track.channels,
        "cover_id": track.artwork_id,
        "artwork_id": track.artwork_id,
        "genre": track.genre,
        "year": track.year,
        "track_number": track.track_number,
        "disc_number": track.disc_number,
        "created_at": track.created_at,
        "updated_at": track.updated_at,
        "stream_url": format!("/api/v1/stream/{}", track_id),
        "download_url": format!("/api/v1/download/{}", track_id),
        "starred": track.starred,
        "rating": track.rating,
        "starred_at": track.starred_at,
        "replaygain_track_gain": track.replaygain_track_gain,
        "replaygain_track_peak": track.replaygain_track_peak,
    })
}

pub async fn tracks_handler(
    State(state): State<AppState>,
    Query(query): Query<TracksQuery>,
) -> Result<Json<serde_json::Value>, (StatusCode, Json<serde_json::Value>)> {
    let (total, catalog_revision) = michi_db::count_tracks_and_revision(&state.db)
        .await
        .map_err(|e| {
            v1_error(
                StatusCode::INTERNAL_SERVER_ERROR,
                "DATABASE_ERROR",
                &e.to_string(),
            )
        })?;

    let has_paging_params = query.limit.is_some()
        || query.offset.is_some()
        || query.page.is_some()
        || query.page_size.is_some()
        || query.cursor.is_some();

    let limit = if let Some(l) = query.limit.or(query.page_size) {
        l.clamp(1, 500)
    } else if has_paging_params {
        50
    } else {
        // Bounded cap protects server memory even on 100k+ libraries when caller omits limit.
        500
    };

    let offset = if let Some(c) = query.cursor {
        c.max(0)
    } else if let Some(o) = query.offset {
        o.max(0)
    } else if let Some(p) = query.page {
        (p.max(1) - 1).saturating_mul(limit)
    } else {
        0
    };

    let tracks = michi_db::list_tracks_paged(&state.db, limit, offset)
        .await
        .map_err(|e| {
            v1_error(
                StatusCode::INTERNAL_SERVER_ERROR,
                "DATABASE_ERROR",
                &e.to_string(),
            )
        })?;

    let returned = tracks.len() as i64;
    let has_more = offset.saturating_add(returned) < total;
    let next_cursor = if has_more {
        Some(offset.saturating_add(returned))
    } else {
        None
    };
    let page = (offset / limit) + 1;

    let safe_tracks: Vec<serde_json::Value> = tracks.into_iter().map(track_to_safe_json).collect();

    Ok(Json(serde_json::json!({
        "tracks": safe_tracks,
        "total": total,
        "limit": limit,
        "offset": offset,
        "page": page,
        "page_size": limit,
        "has_more": has_more,
        "next_cursor": next_cursor,
        "catalog_revision": catalog_revision,
    })))
}

pub async fn track_handler(
    State(state): State<AppState>,
    Path(id): Path<Uuid>,
) -> Result<Json<serde_json::Value>, (StatusCode, Json<serde_json::Value>)> {
    let track = michi_db::get_track(&state.db, &id)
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
                "TRACK_NOT_FOUND",
                &format!("track not found: {id}"),
            )
        })?;

    Ok(Json(track_to_safe_json(track)))
}

#[derive(Debug, Deserialize)]
pub struct AlbumsQuery {
    pub page: Option<i64>,
    #[serde(alias = "pageSize")]
    pub page_size: Option<i64>,
    pub limit: Option<i64>,
    pub offset: Option<i64>,
    pub cursor: Option<i64>,
    pub q: Option<String>,
}

/// GET /api/v1/albums
///
/// Paginated album catalog compatible with Mobile `ListResponse<AlbumDto>` (`items`, `total`,
/// `page`, `page_size`) as well as cursor/limit consumers (`albums`, `limit`, `offset`, `has_more`, `next_cursor`).
pub async fn albums_handler(
    State(state): State<AppState>,
    Query(query): Query<AlbumsQuery>,
) -> Result<Json<serde_json::Value>, (StatusCode, Json<serde_json::Value>)> {
    let all_albums = michi_db::list_albums_grouped(&state.db, query.q.as_deref())
        .await
        .map_err(|e| {
            v1_error(
                StatusCode::INTERNAL_SERVER_ERROR,
                "DATABASE_ERROR",
                &e.to_string(),
            )
        })?;

    let total = all_albums.len() as i64;
    let limit = query.limit.or(query.page_size).unwrap_or(50).clamp(1, 200);
    let offset = if let Some(c) = query.cursor {
        c.max(0)
    } else if let Some(o) = query.offset {
        o.max(0)
    } else if let Some(p) = query.page {
        (p.max(1) - 1).saturating_mul(limit)
    } else {
        0
    };

    let page_items: Vec<serde_json::Value> = all_albums
        .iter()
        .skip(offset as usize)
        .take(limit as usize)
        .map(album_to_json)
        .collect();

    let returned = page_items.len() as i64;
    let has_more = offset.saturating_add(returned) < total;
    let next_cursor = if has_more {
        Some(offset.saturating_add(returned))
    } else {
        None
    };
    let page = (offset / limit) + 1;

    Ok(Json(serde_json::json!({
        "items": page_items,
        "albums": page_items,
        "total": total,
        "page": page,
        "page_size": limit,
        "limit": limit,
        "offset": offset,
        "has_more": has_more,
        "next_cursor": next_cursor,
    })))
}

/// GET /api/v1/albums/:id
///
/// Resolves an album by deterministic `alb_<16hex>` ID (or exact title match fallback) and
/// returns `AlbumDetailDto` (`{ "album": ..., "tracks": [...] }`) with sanitized Track DTOs.
pub async fn album_detail_handler(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> Result<Json<serde_json::Value>, (StatusCode, Json<serde_json::Value>)> {
    let all_albums = michi_db::list_albums_grouped(&state.db, None)
        .await
        .map_err(|e| {
            v1_error(
                StatusCode::INTERNAL_SERVER_ERROR,
                "DATABASE_ERROR",
                &e.to_string(),
            )
        })?;

    let found = all_albums
        .into_iter()
        .find(|a| {
            deterministic_album_id(&a.title, &a.artist) == id
                || a.title.eq_ignore_ascii_case(id.trim())
        })
        .ok_or_else(|| {
            v1_error(
                StatusCode::NOT_FOUND,
                "ALBUM_NOT_FOUND",
                &format!("album not found: {id}"),
            )
        })?;

    let tracks = michi_db::get_tracks_for_album_group(&state.db, &found.title, &found.artist)
        .await
        .map_err(|e| {
            v1_error(
                StatusCode::INTERNAL_SERVER_ERROR,
                "DATABASE_ERROR",
                &e.to_string(),
            )
        })?;

    let safe_tracks: Vec<serde_json::Value> = tracks.into_iter().map(track_to_safe_json).collect();

    Ok(Json(serde_json::json!({
        "album": album_to_json(&found),
        "tracks": safe_tracks,
    })))
}

#[derive(Debug, Deserialize)]
pub struct SearchQuery {
    pub q: String,
    pub limit: Option<i64>,
    pub offset: Option<i64>,
}

pub async fn search_handler(
    State(state): State<AppState>,
    Query(query): Query<SearchQuery>,
) -> Result<Json<serde_json::Value>, (StatusCode, Json<serde_json::Value>)> {
    let limit = query.limit.unwrap_or(50).clamp(1, 200);
    let offset = query.offset.unwrap_or(0).max(0);

    if query.q.trim().is_empty() {
        return Ok(Json(serde_json::json!({
            "tracks": [],
            "results": [],
            "total": 0,
            "limit": limit,
            "offset": offset,
            "has_more": false,
        })));
    }

    let (tracks, total) = michi_db::search_tracks_paged(&state.db, query.q.trim(), limit, offset)
        .await
        .map_err(|e| {
            v1_error(
                StatusCode::INTERNAL_SERVER_ERROR,
                "DATABASE_ERROR",
                &e.to_string(),
            )
        })?;

    let returned = tracks.len() as i64;
    let has_more = offset.saturating_add(returned) < total;
    let safe_tracks: Vec<serde_json::Value> = tracks.into_iter().map(track_to_safe_json).collect();

    Ok(Json(serde_json::json!({
        "tracks": safe_tracks,
        "results": safe_tracks,
        "total": total,
        "limit": limit,
        "offset": offset,
        "has_more": has_more,
    })))
}
