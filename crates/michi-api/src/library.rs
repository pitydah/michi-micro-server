use crate::AppState;
use axum::{
    extract::{Path, Query, State},
    http::{header, HeaderMap, StatusCode},
    response::{IntoResponse, Response},
    Json,
};
use chrono::Utc;
use michi_playback::TrackResolver;
use serde::{Deserialize, Serialize};
use tracing::info;
use utoipa::ToSchema;
use uuid::Uuid;

#[derive(Debug, Serialize, ToSchema)]
pub struct ScanResponse {
    pub status: String,
    pub scanned: usize,
    pub saved: usize,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct ErrorResponse {
    pub status: String,
    pub message: String,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct DeleteResponse {
    pub deleted: bool,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct PurgeResponse {
    pub deleted: usize,
}

#[utoipa::path(
    post,
    path = "/api/library/scan",
    tag = "Library",
    responses(
        (status = 200, description = "Scan completed", body = ScanResponse),
        (status = 400, description = "Bad request", body = ErrorResponse),
        (status = 404, description = "Path not found", body = ErrorResponse),
        (status = 500, description = "Internal server error", body = ErrorResponse)
    )
)]
pub async fn scan_handler(
    State(state): State<AppState>,
) -> Result<Json<ScanResponse>, (StatusCode, Json<ErrorResponse>)> {
    let music_paths = &state.config.music_paths;

    if music_paths.is_empty() {
        return Err((
            StatusCode::BAD_REQUEST,
            Json(ErrorResponse {
                status: "error".to_string(),
                message: "no music paths configured".to_string(),
            }),
        ));
    }

    for path in music_paths {
        if !path.exists() {
            return Err((
                StatusCode::NOT_FOUND,
                Json(ErrorResponse {
                    status: "error".to_string(),
                    message: format!("music path not found: {}", path.display()),
                }),
            ));
        }
        if !path.is_dir() {
            return Err((
                StatusCode::BAD_REQUEST,
                Json(ErrorResponse {
                    status: "error".to_string(),
                    message: format!("music path is not a directory: {}", path.display()),
                }),
            ));
        }
    }

    info!("scanning music library at {:?}", music_paths);

    // LC-19: Delegate to the single root-aware ScanCoordinator.
    let cancel = state
        .module_tokens
        .read()
        .await
        .get("scan")
        .cloned()
        .unwrap_or_default();
    let outcome = state
        .scan_coordinator
        .run_library_scan(&state.db, music_paths, cancel, Some(&state.tx), None)
        .await
        .map_err(|e| {
            (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(ErrorResponse {
                    status: "error".to_string(),
                    message: format!("scan error: {e}"),
                }),
            )
        })?;

    info!(
        "scan complete: {} tracks scanned, {} saved",
        outcome.scanned, outcome.saved
    );

    Ok(Json(ScanResponse {
        status: "ok".to_string(),
        scanned: outcome.scanned,
        saved: outcome.saved,
    }))
}

#[derive(Debug, Deserialize, Default)]
pub struct TracksQuery {
    pub limit: Option<i64>,
    pub offset: Option<i64>,
}

#[utoipa::path(
    get,
    path = "/api/tracks",
    tag = "Tracks",
    params(
        ("limit" = Option<i64>, Query, description = "Maximum number of tracks (bounded 1..=500, default 500)"),
        ("offset" = Option<i64>, Query, description = "Number of tracks to skip"),
    ),
    responses(
        (status = 200, description = "List of tracks (safe projection without host file_path)", body = Vec<michi_core::SafeTrack>),
        (status = 500, description = "Internal server error", body = ErrorResponse)
    )
)]
pub async fn tracks_handler(
    State(state): State<AppState>,
    Query(query): Query<TracksQuery>,
) -> Result<Json<Vec<michi_core::SafeTrack>>, (StatusCode, Json<ErrorResponse>)> {
    // LC-01/LC-12: Always enforce SQL-level bounded paging and safe track DTO (zero file_path).
    let limit = query.limit.unwrap_or(500).clamp(1, 500);
    let offset = query.offset.unwrap_or(0).max(0);
    let tracks = michi_db::list_tracks_paged(&state.db, limit, offset)
        .await
        .map_err(|e| {
            (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(ErrorResponse {
                    status: "error".to_string(),
                    message: format!("database error: {e}"),
                }),
            )
        })?;

    Ok(Json(
        tracks
            .into_iter()
            .map(michi_core::SafeTrack::from)
            .collect(),
    ))
}

#[derive(Debug, Deserialize)]
pub struct SearchParams {
    pub q: String,
    pub limit: Option<i64>,
    pub offset: Option<i64>,
}

#[utoipa::path(
    get,
    path = "/api/search",
    tag = "Tracks",
    params(
        ("q" = String, Query, description = "Search query"),
        ("limit" = Option<i64>, Query, description = "Maximum results (1..=500, default 200)"),
        ("offset" = Option<i64>, Query, description = "Number of results to skip"),
    ),
    responses(
        (status = 200, description = "Search results (safe projection)", body = Vec<michi_core::SafeTrack>),
        (status = 500, description = "Internal server error", body = ErrorResponse)
    )
)]
pub async fn search_handler(
    State(state): State<AppState>,
    Query(params): Query<SearchParams>,
) -> Result<Json<Vec<michi_core::SafeTrack>>, (StatusCode, Json<ErrorResponse>)> {
    if params.q.trim().is_empty() {
        return Ok(Json(Vec::new()));
    }

    let limit = params.limit.unwrap_or(200).clamp(1, 500);
    let offset = params.offset.unwrap_or(0).max(0);
    let (tracks, _total) = michi_db::search_tracks_paged(&state.db, params.q.trim(), limit, offset)
        .await
        .map_err(|e| {
            (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(ErrorResponse {
                    status: "error".to_string(),
                    message: format!("database error: {e}"),
                }),
            )
        })?;

    Ok(Json(
        tracks
            .into_iter()
            .map(michi_core::SafeTrack::from)
            .collect(),
    ))
}

#[utoipa::path(
    get,
    path = "/api/library/stats",
    tag = "Library",
    responses(
        (status = 200, description = "Library statistics", body = michi_core::LibraryStats),
        (status = 500, description = "Internal server error", body = ErrorResponse)
    )
)]
pub async fn stats_handler(
    State(state): State<AppState>,
) -> Result<Json<michi_core::LibraryStats>, (StatusCode, Json<ErrorResponse>)> {
    let stats = michi_db::library_stats(&state.db).await.map_err(|e| {
        (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(ErrorResponse {
                status: "error".to_string(),
                message: format!("database error: {e}"),
            }),
        )
    })?;

    Ok(Json(stats))
}

#[utoipa::path(
    get,
    path = "/api/tracks/{id}",
    tag = "Tracks",
    params(
        ("id" = Uuid, Path, description = "Track UUID"),
    ),
    responses(
        (status = 200, description = "Track found", body = michi_core::SafeTrack),
        (status = 404, description = "Track not found", body = ErrorResponse),
        (status = 500, description = "Internal server error", body = ErrorResponse)
    )
)]
pub async fn track_handler(
    State(state): State<AppState>,
    Path(id): Path<Uuid>,
) -> Result<Json<michi_core::SafeTrack>, (StatusCode, Json<ErrorResponse>)> {
    let track = michi_db::get_track(&state.db, &id)
        .await
        .map_err(|e| {
            (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(ErrorResponse {
                    status: "error".to_string(),
                    message: format!("database error: {e}"),
                }),
            )
        })?
        .ok_or_else(|| {
            (
                StatusCode::NOT_FOUND,
                Json(ErrorResponse {
                    status: "error".to_string(),
                    message: format!("track not found: {id}"),
                }),
            )
        })?;

    Ok(Json(michi_core::SafeTrack::from(track)))
}

#[utoipa::path(
    delete,
    path = "/api/tracks/{id}",
    tag = "Tracks",
    params(
        ("id" = Uuid, Path, description = "Track UUID"),
    ),
    responses(
        (status = 200, description = "Track deleted", body = DeleteResponse),
        (status = 404, description = "Track not found", body = ErrorResponse),
        (status = 500, description = "Internal server error", body = ErrorResponse)
    )
)]
pub async fn delete_track_handler(
    State(state): State<AppState>,
    Path(id): Path<Uuid>,
) -> Result<Json<DeleteResponse>, (StatusCode, Json<ErrorResponse>)> {
    let deleted = michi_db::delete_track(&state.db, &id).await.map_err(|e| {
        (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(ErrorResponse {
                status: "error".to_string(),
                message: format!("database error: {e}"),
            }),
        )
    })?;

    if deleted {
        Ok(Json(DeleteResponse { deleted: true }))
    } else {
        Err((
            StatusCode::NOT_FOUND,
            Json(ErrorResponse {
                status: "error".to_string(),
                message: format!("track not found: {id}"),
            }),
        ))
    }
}

#[utoipa::path(
    put,
    path = "/api/tracks/{id}",
    tag = "Tracks",
    params(
        ("id" = Uuid, Path, description = "Track UUID"),
    ),
    request_body = michi_core::TrackUpdate,
    responses(
        (status = 200, description = "Track updated", body = michi_core::SafeTrack),
        (status = 404, description = "Track not found", body = ErrorResponse),
        (status = 500, description = "Internal server error", body = ErrorResponse)
    )
)]
pub async fn update_track_handler(
    State(state): State<AppState>,
    Path(id): Path<Uuid>,
    Json(update): Json<michi_core::TrackUpdate>,
) -> Result<Json<michi_core::SafeTrack>, (StatusCode, Json<ErrorResponse>)> {
    let updated = michi_db::update_track(&state.db, &id, &update)
        .await
        .map_err(|e| {
            (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(ErrorResponse {
                    status: "error".to_string(),
                    message: format!("database error: {e}"),
                }),
            )
        })?;

    if !updated {
        return Err((
            StatusCode::NOT_FOUND,
            Json(ErrorResponse {
                status: "error".to_string(),
                message: format!("track not found: {id}"),
            }),
        ));
    }

    let track = michi_db::get_track(&state.db, &id)
        .await
        .map_err(|e| {
            (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(ErrorResponse {
                    status: "error".to_string(),
                    message: format!("database error: {e}"),
                }),
            )
        })?
        .ok_or_else(|| {
            (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(ErrorResponse {
                    status: "error".to_string(),
                    message: "track lost after update".to_string(),
                }),
            )
        })?;

    Ok(Json(michi_core::SafeTrack::from(track)))
}

#[utoipa::path(
    delete,
    path = "/api/library/tracks",
    tag = "Library",
    responses(
        (status = 200, description = "All tracks deleted", body = PurgeResponse),
        (status = 500, description = "Internal server error", body = ErrorResponse)
    )
)]
pub async fn delete_all_tracks_handler(
    State(state): State<AppState>,
) -> Result<Json<PurgeResponse>, (StatusCode, Json<ErrorResponse>)> {
    let deleted = michi_db::delete_all_tracks(&state.db).await.map_err(|e| {
        (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(ErrorResponse {
                status: "error".to_string(),
                message: format!("database error: {e}"),
            }),
        )
    })?;

    let _ = state.tx.send(r#"{"type":"library_updated"}"#.to_string());

    Ok(Json(PurgeResponse {
        deleted: deleted as usize,
    }))
}

#[utoipa::path(
    get,
    path = "/api/albums",
    tag = "Albums",
    params(
        ("limit" = Option<i64>, Query, description = "Maximum number of albums (1..=500, default 500)"),
        ("offset" = Option<i64>, Query, description = "Number of albums to skip"),
    ),
    responses(
        (status = 200, description = "List of albums", body = Vec<michi_core::AlbumSummary>),
        (status = 500, description = "Internal server error", body = ErrorResponse)
    )
)]
pub async fn albums_handler(
    State(state): State<AppState>,
    Query(query): Query<TracksQuery>,
) -> Result<Json<Vec<michi_core::AlbumSummary>>, (StatusCode, Json<ErrorResponse>)> {
    let limit = query.limit.unwrap_or(500).clamp(1, 500);
    let offset = query.offset.unwrap_or(0).max(0);
    let albums = michi_db::list_albums_paged(&state.db, limit, offset)
        .await
        .map_err(|e| {
            (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(ErrorResponse {
                    status: "error".to_string(),
                    message: format!("database error: {e}"),
                }),
            )
        })?;
    Ok(Json(albums))
}

#[utoipa::path(
    get,
    path = "/api/artists",
    tag = "Artists",
    params(
        ("limit" = Option<i64>, Query, description = "Maximum number of artists (1..=500, default 500)"),
        ("offset" = Option<i64>, Query, description = "Number of artists to skip"),
    ),
    responses(
        (status = 200, description = "List of artists", body = Vec<michi_core::ArtistSummary>),
        (status = 500, description = "Internal server error", body = ErrorResponse)
    )
)]
pub async fn artists_handler(
    State(state): State<AppState>,
    Query(query): Query<TracksQuery>,
) -> Result<Json<Vec<michi_core::ArtistSummary>>, (StatusCode, Json<ErrorResponse>)> {
    let limit = query.limit.unwrap_or(500).clamp(1, 500);
    let offset = query.offset.unwrap_or(0).max(0);
    let artists = michi_db::list_artists_paged(&state.db, limit, offset)
        .await
        .map_err(|e| {
            (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(ErrorResponse {
                    status: "error".to_string(),
                    message: format!("database error: {e}"),
                }),
            )
        })?;
    Ok(Json(artists))
}

#[utoipa::path(
    get,
    path = "/api/albums/{album}",
    tag = "Albums",
    params(
        ("album" = String, Path, description = "Album name"),
        ("limit" = Option<i64>, Query, description = "Maximum number of tracks (1..=500, default 500)"),
        ("offset" = Option<i64>, Query, description = "Number of tracks to skip"),
    ),
    responses(
        (status = 200, description = "Album tracks (safe projection)", body = Vec<michi_core::SafeTrack>),
        (status = 500, description = "Internal server error", body = ErrorResponse)
    )
)]
pub async fn album_tracks_handler(
    State(state): State<AppState>,
    Path(album): Path<String>,
    Query(query): Query<TracksQuery>,
) -> Result<Json<Vec<michi_core::SafeTrack>>, (StatusCode, Json<ErrorResponse>)> {
    let limit = query.limit.unwrap_or(500).clamp(1, 500);
    let offset = query.offset.unwrap_or(0).max(0);
    let tracks = michi_db::get_album_tracks_paged(&state.db, &album, limit, offset)
        .await
        .map_err(|e| {
            (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(ErrorResponse {
                    status: "error".to_string(),
                    message: format!("database error: {e}"),
                }),
            )
        })?;
    Ok(Json(
        tracks
            .into_iter()
            .map(michi_core::SafeTrack::from)
            .collect(),
    ))
}

#[utoipa::path(
    get,
    path = "/api/artists/{artist}",
    tag = "Artists",
    params(
        ("artist" = String, Path, description = "Artist name"),
        ("limit" = Option<i64>, Query, description = "Maximum number of tracks (1..=500, default 500)"),
        ("offset" = Option<i64>, Query, description = "Number of tracks to skip"),
    ),
    responses(
        (status = 200, description = "Artist tracks (safe projection)", body = Vec<michi_core::SafeTrack>),
        (status = 500, description = "Internal server error", body = ErrorResponse)
    )
)]
pub async fn artist_tracks_handler(
    State(state): State<AppState>,
    Path(artist): Path<String>,
    Query(query): Query<TracksQuery>,
) -> Result<Json<Vec<michi_core::SafeTrack>>, (StatusCode, Json<ErrorResponse>)> {
    let limit = query.limit.unwrap_or(500).clamp(1, 500);
    let offset = query.offset.unwrap_or(0).max(0);
    let tracks = michi_db::get_artist_tracks_paged(&state.db, &artist, limit, offset)
        .await
        .map_err(|e| {
            (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(ErrorResponse {
                    status: "error".to_string(),
                    message: format!("database error: {e}"),
                }),
            )
        })?;
    Ok(Json(
        tracks
            .into_iter()
            .map(michi_core::SafeTrack::from)
            .collect(),
    ))
}

#[utoipa::path(
    get,
    path = "/api/artwork/{id}",
    tag = "Artwork",
    params(
        ("id" = Uuid, Path, description = "Track UUID"),
    ),
    responses(
        (status = 200, description = "Artwork image"),
        (status = 404, description = "Artwork not found", body = ErrorResponse),
        (status = 500, description = "Internal server error", body = ErrorResponse)
    )
)]
pub async fn artwork_handler(
    state: State<AppState>,
    id: Path<Uuid>,
    headers: HeaderMap,
) -> axum::response::Response {
    // LC-01: Delegate legacy /api/artwork/:id to v1 artwork authority (ETag, MIME validation, path containment).
    match crate::routes::v1::artwork::artwork_handler(state, id, headers).await {
        Ok(resp) => resp,
        Err((status, Json(err))) => {
            let msg = err["error"]["message"]
                .as_str()
                .unwrap_or("artwork error")
                .to_string();
            (
                status,
                Json(ErrorResponse {
                    status: "error".to_string(),
                    message: msg,
                }),
            )
                .into_response()
        }
    }
}

fn map_playlist_auth_err(
    (status, Json(val)): (StatusCode, Json<serde_json::Value>),
) -> (StatusCode, Json<ErrorResponse>) {
    let msg = val
        .get("error")
        .and_then(|e| e.get("message"))
        .and_then(|m| m.as_str())
        .unwrap_or("access denied")
        .to_string();
    (
        status,
        Json(ErrorResponse {
            status: "error".to_string(),
            message: msg,
        }),
    )
}

#[utoipa::path(
    get,
    path = "/api/playlists",
    tag = "Playlists",
    responses(
        (status = 200, description = "List of playlists", body = Vec<michi_core::Playlist>),
        (status = 500, description = "Internal server error", body = ErrorResponse)
    )
)]
pub async fn playlists_handler(
    State(state): State<AppState>,
    principal: Option<axum::extract::Extension<crate::access::AuthenticatedPrincipal>>,
    headers: HeaderMap,
) -> Result<Json<Vec<michi_core::Playlist>>, (StatusCode, Json<ErrorResponse>)> {
    let has_explicit_playlist_allowlist = principal
        .as_ref()
        .is_some_and(|p| p.0.resources.playlists.is_some());
    let user_id = if has_explicit_playlist_allowlist {
        None
    } else {
        state.get_user_id(&headers).await
    };
    let mut playlists = michi_db::list_playlists(&state.db, user_id.as_ref())
        .await
        .map_err(|e| {
            (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(ErrorResponse {
                    status: "error".to_string(),
                    message: format!("database error: {e}"),
                }),
            )
        })?;
    if let Some(axum::extract::Extension(ref p)) = principal {
        playlists.retain(|pl| p.allows_playlist(&pl.id.to_string()));
    }
    Ok(Json(playlists))
}

#[utoipa::path(
    post,
    path = "/api/playlists",
    tag = "Playlists",
    request_body = michi_core::PlaylistCreate,
    responses(
        (status = 200, description = "Playlist created", body = michi_core::Playlist),
        (status = 400, description = "Bad request", body = ErrorResponse),
        (status = 500, description = "Internal server error", body = ErrorResponse)
    )
)]
pub async fn create_playlist_handler(
    State(state): State<AppState>,
    principal: Option<axum::extract::Extension<crate::access::AuthenticatedPrincipal>>,
    headers: HeaderMap,
    Json(input): Json<michi_core::PlaylistCreate>,
) -> Result<Json<michi_core::Playlist>, (StatusCode, Json<ErrorResponse>)> {
    if input.name.trim().is_empty() {
        return Err((
            StatusCode::BAD_REQUEST,
            Json(ErrorResponse {
                status: "error".to_string(),
                message: "playlist name is required".to_string(),
            }),
        ));
    }
    let _fence = crate::routes::v1::playlists::authorize_playlist_mutation(
        &state,
        principal.as_ref().map(|p| &p.0),
        crate::access::AccessScope::PlaylistWrite,
        None,
        true,
    )
    .await
    .map_err(map_playlist_auth_err)?;
    let user_id = state.get_user_id(&headers).await;
    let playlist = michi_db::create_playlist(&state.db, &input, user_id.as_ref())
        .await
        .map_err(|e| {
            (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(ErrorResponse {
                    status: "error".to_string(),
                    message: format!("database error: {e}"),
                }),
            )
        })?;
    drop(_fence);
    let _ = state.tx.send(
        serde_json::json!({
            "type": "playlist_updated",
            "playlist_id": playlist.id,
        })
        .to_string(),
    );
    Ok(Json(playlist))
}

#[utoipa::path(
    get,
    path = "/api/playlists/{id}",
    tag = "Playlists",
    params(
        ("id" = Uuid, Path, description = "Playlist UUID"),
    ),
    responses(
        (status = 200, description = "Playlist found", body = michi_core::Playlist),
        (status = 404, description = "Playlist not found", body = ErrorResponse),
        (status = 500, description = "Internal server error", body = ErrorResponse)
    )
)]
pub async fn get_playlist_handler(
    State(state): State<AppState>,
    principal: Option<axum::extract::Extension<crate::access::AuthenticatedPrincipal>>,
    Path(id): Path<Uuid>,
) -> Result<Json<michi_core::Playlist>, (StatusCode, Json<ErrorResponse>)> {
    crate::routes::v1::playlists::check_playlist_resource(principal.as_ref().map(|p| &p.0), &id)
        .map_err(map_playlist_auth_err)?;
    let playlist = michi_db::get_playlist(&state.db, &id)
        .await
        .map_err(|e| {
            (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(ErrorResponse {
                    status: "error".to_string(),
                    message: format!("database error: {e}"),
                }),
            )
        })?
        .ok_or_else(|| {
            (
                StatusCode::NOT_FOUND,
                Json(ErrorResponse {
                    status: "error".to_string(),
                    message: format!("playlist not found: {id}"),
                }),
            )
        })?;
    Ok(Json(playlist))
}

#[utoipa::path(
    delete,
    path = "/api/playlists/{id}",
    tag = "Playlists",
    params(
        ("id" = Uuid, Path, description = "Playlist UUID"),
    ),
    responses(
        (status = 200, description = "Playlist deleted", body = DeleteResponse),
        (status = 404, description = "Playlist not found", body = ErrorResponse),
        (status = 500, description = "Internal server error", body = ErrorResponse)
    )
)]
pub async fn delete_playlist_handler(
    State(state): State<AppState>,
    principal: Option<axum::extract::Extension<crate::access::AuthenticatedPrincipal>>,
    Path(id): Path<Uuid>,
) -> Result<Json<DeleteResponse>, (StatusCode, Json<ErrorResponse>)> {
    let _fence = crate::routes::v1::playlists::authorize_playlist_mutation(
        &state,
        principal.as_ref().map(|p| &p.0),
        crate::access::AccessScope::PlaylistWrite,
        Some(&id),
        false,
    )
    .await
    .map_err(map_playlist_auth_err)?;
    let deleted = michi_db::delete_playlist(&state.db, &id)
        .await
        .map_err(|e| {
            (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(ErrorResponse {
                    status: "error".to_string(),
                    message: format!("database error: {e}"),
                }),
            )
        })?;
    drop(_fence);
    if deleted {
        let _ = state.tx.send(
            serde_json::json!({
                "type": "playlist_updated",
                "playlist_id": id,
                "deleted": true,
            })
            .to_string(),
        );
        Ok(Json(DeleteResponse { deleted: true }))
    } else {
        Err((
            StatusCode::NOT_FOUND,
            Json(ErrorResponse {
                status: "error".to_string(),
                message: format!("playlist not found: {id}"),
            }),
        ))
    }
}

#[utoipa::path(
    post,
    path = "/api/playlists/{playlist_id}/tracks/{track_id}",
    tag = "Playlists",
    params(
        ("playlist_id" = Uuid, Path, description = "Playlist UUID"),
        ("track_id" = Uuid, Path, description = "Track UUID"),
    ),
    responses(
        (status = 200, description = "Track added to playlist", body = michi_core::PlaylistTrack),
        (status = 500, description = "Internal server error", body = ErrorResponse)
    )
)]
pub async fn add_playlist_track_handler(
    State(state): State<AppState>,
    principal: Option<axum::extract::Extension<crate::access::AuthenticatedPrincipal>>,
    Path((playlist_id, track_id)): Path<(Uuid, Uuid)>,
) -> Result<Json<michi_core::PlaylistTrack>, (StatusCode, Json<ErrorResponse>)> {
    let _fence = crate::routes::v1::playlists::authorize_playlist_mutation(
        &state,
        principal.as_ref().map(|p| &p.0),
        crate::access::AccessScope::PlaylistWrite,
        Some(&playlist_id),
        false,
    )
    .await
    .map_err(map_playlist_auth_err)?;
    let pt = michi_db::add_track_to_playlist(&state.db, &playlist_id, &track_id)
        .await
        .map_err(|e| {
            (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(ErrorResponse {
                    status: "error".to_string(),
                    message: format!("database error: {e}"),
                }),
            )
        })?;
    drop(_fence);
    let _ = state.tx.send(
        serde_json::json!({
            "type": "playlist_updated",
            "playlist_id": playlist_id,
        })
        .to_string(),
    );
    Ok(Json(pt))
}

#[utoipa::path(
    delete,
    path = "/api/playlists/{playlist_id}/tracks/{track_id}",
    tag = "Playlists",
    params(
        ("playlist_id" = Uuid, Path, description = "Playlist UUID"),
        ("track_id" = Uuid, Path, description = "Track UUID"),
    ),
    responses(
        (status = 200, description = "Track removed from playlist", body = DeleteResponse),
        (status = 500, description = "Internal server error", body = ErrorResponse)
    )
)]
pub async fn remove_playlist_track_handler(
    State(state): State<AppState>,
    principal: Option<axum::extract::Extension<crate::access::AuthenticatedPrincipal>>,
    Path((playlist_id, track_id)): Path<(Uuid, Uuid)>,
) -> Result<Json<DeleteResponse>, (StatusCode, Json<ErrorResponse>)> {
    let _fence = crate::routes::v1::playlists::authorize_playlist_mutation(
        &state,
        principal.as_ref().map(|p| &p.0),
        crate::access::AccessScope::PlaylistWrite,
        Some(&playlist_id),
        false,
    )
    .await
    .map_err(map_playlist_auth_err)?;
    let deleted = michi_db::remove_track_from_playlist(&state.db, &playlist_id, &track_id)
        .await
        .map_err(|e| {
            (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(ErrorResponse {
                    status: "error".to_string(),
                    message: format!("database error: {e}"),
                }),
            )
        })?;
    drop(_fence);
    if deleted {
        let _ = state.tx.send(
            serde_json::json!({
                "type": "playlist_updated",
                "playlist_id": playlist_id,
            })
            .to_string(),
        );
    }
    Ok(Json(DeleteResponse { deleted }))
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct SetPlaybackState {
    pub track_id: Option<Uuid>,
    pub position_ms: u64,
    pub playing: bool,
    pub volume: Option<f64>,
}

#[utoipa::path(
    get,
    path = "/api/playback/state",
    tag = "Playback",
    responses(
        (status = 200, description = "Current playback state", body = michi_sync::PlaybackState),
        (status = 500, description = "Internal server error", body = ErrorResponse)
    )
)]
pub async fn get_playback_state_handler(
    State(state): State<AppState>,
) -> Result<Json<michi_sync::PlaybackState>, (StatusCode, Json<ErrorResponse>)> {
    let current = state.playback_state.read().await;
    Ok(Json(current.clone()))
}

#[utoipa::path(
    post,
    path = "/api/playback/state",
    tag = "Playback",
    request_body = SetPlaybackState,
    responses(
        (status = 200, description = "Playback state updated", body = michi_sync::PlaybackState),
        (status = 500, description = "Internal server error", body = ErrorResponse)
    )
)]
pub async fn set_playback_state_handler(
    State(state): State<AppState>,
    Json(input): Json<SetPlaybackState>,
) -> Result<Json<michi_sync::PlaybackState>, (StatusCode, Json<ErrorResponse>)> {
    // LC-07: Enforce playback module fail-closed gate consistently with v1 playback authority.
    if state.disabled_modules.read().await.contains("playback") {
        return Err((
            StatusCode::SERVICE_UNAVAILABLE,
            Json(ErrorResponse {
                status: "error".into(),
                message: "playback module is disabled".into(),
            }),
        ));
    }

    if let Some(vol) = input.volume {
        let vol_u8 = (vol * 100.0).round().clamp(0.0, 100.0) as u8;
        let _ = state.playback_engine.set_volume(vol_u8).await;
    }

    let resolved_track = if let Some(tid) = input.track_id {
        let resolver = michi_playback::SqliteTrackResolver::new(
            state.db.clone(),
            state.config.music_paths.clone(),
        );
        resolver.get_track(tid).await.ok()
    } else {
        None
    };

    if let Some(ref track) = resolved_track {
        let _ = state
            .playback_engine
            .load_track(track.clone(), input.position_ms)
            .await;
    }
    if input.playing {
        let selection_opt = state.playback_output_selection.read().await.clone();
        if let Some(selection) = selection_opt {
            if let Ok(plan) = crate::output::resolve_output(&selection, &state).await {
                if let Some(track) = resolved_track {
                    let _ = state
                        .playback_engine
                        .play(track, plan.sinks, plan.description, input.position_ms)
                        .await;
                }
            }
        }
    } else {
        let _ = state.playback_engine.pause().await;
    }

    let snap = state.playback_engine.snapshot().await.map_err(|e| {
        (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(ErrorResponse {
                status: "ENGINE_ERROR".into(),
                message: e.to_string(),
            }),
        )
    })?;

    let out_state = michi_sync::PlaybackState {
        track_id: snap.track_id,
        position_ms: snap.position_ms,
        playing: snap.is_playing(),
        volume: (snap.volume as f64) / 100.0,
        updated_at: Utc::now(),
        playlist_id: None,
        queue_position: None,
        device_id: Some(state.server_id().to_string()),
        shuffle: snap.shuffle,
        repeat: snap.repeat.as_str().into(),
        event_id: Some(Uuid::new_v4()),
        sequence: None,
        epoch: Some(state.playback_projection.server_epoch()),
        boot_id: Some(state.playback_projection.boot_id()),
        lamport: Some(state.playback_projection.next_lamport()),
    };

    *state.playback_state.write().await = out_state.clone();
    let _ = state.sync_tx.send(out_state.clone().into());
    Ok(Json(out_state))
}

#[utoipa::path(
    get,
    path = "/api/playlists/{id}/export",
    tag = "Playlists",
    params(
        ("id" = Uuid, Path, description = "Playlist UUID"),
    ),
    responses(
        (status = 200, description = "M3U playlist export"),
        (status = 500, description = "Internal server error", body = ErrorResponse)
    )
)]
pub async fn export_playlist_handler(
    State(state): State<AppState>,
    principal: Option<axum::extract::Extension<crate::access::AuthenticatedPrincipal>>,
    Path(id): Path<Uuid>,
) -> Result<Response, (StatusCode, Json<ErrorResponse>)> {
    crate::routes::v1::playlists::check_playlist_resource(principal.as_ref().map(|p| &p.0), &id)
        .map_err(map_playlist_auth_err)?;
    let _playlist = michi_db::get_playlist(&state.db, &id)
        .await
        .map_err(|e| {
            (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(ErrorResponse {
                    status: "error".to_string(),
                    message: format!("database error: {e}"),
                }),
            )
        })?
        .ok_or_else(|| {
            (
                StatusCode::NOT_FOUND,
                Json(ErrorResponse {
                    status: "error".to_string(),
                    message: format!("playlist not found: {id}"),
                }),
            )
        })?;
    let tracks = michi_db::get_playlist_tracks(&state.db, &id)
        .await
        .map_err(|e| {
            (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(ErrorResponse {
                    status: "error".to_string(),
                    message: format!("database error: {e}"),
                }),
            )
        })?;

    // TC01: Never leak host filesystem paths to non-admin principals via legacy M3U export.
    let is_admin = principal
        .as_ref()
        .map(|p| p.0.is_admin())
        .unwrap_or(!state.config.auth_enabled);
    let entries: Vec<michi_m3u::M3uEntry> = tracks
        .into_iter()
        .map(|(_, t)| michi_m3u::M3uEntry {
            duration: t.duration_ms,
            title: t.title.clone(),
            path: if is_admin {
                t.file_path.clone()
            } else {
                format!("/api/v1/stream/{}", t.id)
            },
        })
        .collect();

    let m3u_content = michi_m3u::serialize_m3u(&entries);

    let mut headers = HeaderMap::new();
    headers.insert(header::CONTENT_TYPE, "audio/x-mpegurl".parse().unwrap());
    headers.insert(
        header::CONTENT_DISPOSITION,
        format!("attachment; filename=\"playlist-{id}.m3u\"")
            .parse()
            .unwrap(),
    );

    Ok((headers, m3u_content).into_response())
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct ImportPlaylistInput {
    pub name: String,
    pub content: String,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct ImportPlaylistResponse {
    pub playlist: michi_core::Playlist,
    pub matched: usize,
    pub total: usize,
}

#[utoipa::path(
    post,
    path = "/api/playlists/import",
    tag = "Playlists",
    request_body = ImportPlaylistInput,
    responses(
        (status = 200, description = "Playlist imported", body = ImportPlaylistResponse),
        (status = 400, description = "Bad request", body = ErrorResponse),
        (status = 500, description = "Internal server error", body = ErrorResponse)
    )
)]
pub async fn import_playlist_handler(
    State(state): State<AppState>,
    principal: Option<axum::extract::Extension<crate::access::AuthenticatedPrincipal>>,
    headers: HeaderMap,
    Json(input): Json<ImportPlaylistInput>,
) -> Result<Json<ImportPlaylistResponse>, (StatusCode, Json<ErrorResponse>)> {
    if input.name.trim().is_empty() {
        return Err((
            StatusCode::BAD_REQUEST,
            Json(ErrorResponse {
                status: "error".to_string(),
                message: "playlist name is required".to_string(),
            }),
        ));
    }
    let _fence = crate::routes::v1::playlists::authorize_playlist_mutation(
        &state,
        principal.as_ref().map(|p| &p.0),
        crate::access::AccessScope::PlaylistWrite,
        None,
        true,
    )
    .await
    .map_err(map_playlist_auth_err)?;

    let entries = michi_m3u::parse_m3u(&input.content).map_err(|e| {
        (
            StatusCode::BAD_REQUEST,
            Json(ErrorResponse {
                status: "error".to_string(),
                message: format!("invalid M3U file: {e}"),
            }),
        )
    })?;

    let paths: Vec<String> = entries.iter().map(|e| e.path.clone()).collect();
    let matched_tracks = michi_db::find_tracks_by_paths(&state.db, &paths)
        .await
        .map_err(|e| {
            (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(ErrorResponse {
                    status: "error".to_string(),
                    message: format!("database error: {e}"),
                }),
            )
        })?;

    let create = michi_core::PlaylistCreate {
        name: input.name.trim().to_string(),
        description: Some(format!(
            "Imported from M3U ({} of {} tracks matched)",
            matched_tracks.len(),
            entries.len()
        )),
    };

    let user_id = state.get_user_id(&headers).await;
    let track_ids: Vec<Uuid> = matched_tracks.iter().map(|t| t.id).collect();
    // LC-03: Create playlist + tracks atomically in a single CAS transaction (zero N+1 partial writes).
    let (playlist, _ver, _) =
        michi_db::create_playlist_with_tracks(&state.db, &create, user_id.as_ref(), &track_ids)
            .await
            .map_err(|e| {
                (
                    StatusCode::INTERNAL_SERVER_ERROR,
                    Json(ErrorResponse {
                        status: "error".to_string(),
                        message: format!("database error: {e:?}"),
                    }),
                )
            })?;

    drop(_fence);
    let _ = state.tx.send(
        serde_json::json!({
            "type": "playlist_updated",
            "playlist_id": playlist.id,
        })
        .to_string(),
    );

    Ok(Json(ImportPlaylistResponse {
        matched: matched_tracks.len(),
        total: entries.len(),
        playlist,
    }))
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct ReorderPlaylistInput {
    pub track_ids: Vec<Uuid>,
}

#[utoipa::path(
    put,
    path = "/api/playlists/{id}/reorder",
    tag = "Playlists",
    params(
        ("id" = Uuid, Path, description = "Playlist UUID"),
    ),
    request_body = ReorderPlaylistInput,
    responses(
        (status = 200, description = "Playlist reordered", body = DeleteResponse),
        (status = 500, description = "Internal server error", body = ErrorResponse)
    )
)]
pub async fn reorder_playlist_handler(
    State(state): State<AppState>,
    principal: Option<axum::extract::Extension<crate::access::AuthenticatedPrincipal>>,
    Path(id): Path<Uuid>,
    Json(input): Json<ReorderPlaylistInput>,
) -> Result<Json<DeleteResponse>, (StatusCode, Json<ErrorResponse>)> {
    let _fence = crate::routes::v1::playlists::authorize_playlist_mutation(
        &state,
        principal.as_ref().map(|p| &p.0),
        crate::access::AccessScope::PlaylistWrite,
        Some(&id),
        false,
    )
    .await
    .map_err(map_playlist_auth_err)?;
    michi_db::reorder_playlist_tracks(&state.db, &id, &input.track_ids)
        .await
        .map_err(|e| {
            (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(ErrorResponse {
                    status: "error".to_string(),
                    message: format!("database error: {e}"),
                }),
            )
        })?;
    drop(_fence);
    let _ = state.tx.send(
        serde_json::json!({
            "type": "playlist_updated",
            "playlist_id": id,
        })
        .to_string(),
    );
    Ok(Json(DeleteResponse { deleted: true }))
}

#[utoipa::path(
    get,
    path = "/api/playlists/{id}/tracks",
    tag = "Playlists",
    params(
        ("id" = Uuid, Path, description = "Playlist UUID"),
    ),
    responses(
        (status = 200, description = "Playlist tracks (safe projection)", body = Vec<michi_core::SafeTrack>),
        (status = 500, description = "Internal server error", body = ErrorResponse)
    )
)]
pub async fn get_playlist_tracks_handler(
    State(state): State<AppState>,
    principal: Option<axum::extract::Extension<crate::access::AuthenticatedPrincipal>>,
    Path(id): Path<Uuid>,
) -> Result<Json<Vec<michi_core::SafeTrack>>, (StatusCode, Json<ErrorResponse>)> {
    crate::routes::v1::playlists::check_playlist_resource(principal.as_ref().map(|p| &p.0), &id)
        .map_err(map_playlist_auth_err)?;
    let tracks = michi_db::get_playlist_tracks(&state.db, &id)
        .await
        .map_err(|e| {
            (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(ErrorResponse {
                    status: "error".to_string(),
                    message: format!("database error: {e}"),
                }),
            )
        })?;
    Ok(Json(
        tracks
            .into_iter()
            .map(|(_, t)| michi_core::SafeTrack::from(t))
            .collect(),
    ))
}

#[derive(Debug, Serialize, ToSchema)]
pub struct ShareInfo {
    pub share_code: Option<String>,
    pub is_public: bool,
    pub share_url: Option<String>,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct SharedPlaylist {
    pub name: String,
    pub description: Option<String>,
    pub tracks: Vec<michi_core::SharedTrack>,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct MessageResponse {
    pub status: String,
    pub message: String,
}

#[utoipa::path(
    get,
    path = "/api/playlists/{id}/share",
    tag = "Playlists",
    params(
        ("id" = String, Path, description = "Playlist ID"),
    ),
    responses(
        (status = 200, description = "Share info", body = ShareInfo),
        (status = 500, description = "Internal server error", body = ErrorResponse)
    )
)]
pub async fn get_share_handler(
    State(state): State<AppState>,
    principal: Option<axum::extract::Extension<crate::access::AuthenticatedPrincipal>>,
    Path(id): Path<Uuid>,
    _headers: HeaderMap,
) -> Result<Json<ShareInfo>, (StatusCode, Json<ErrorResponse>)> {
    crate::routes::v1::playlists::check_playlist_resource(principal.as_ref().map(|p| &p.0), &id)
        .map_err(map_playlist_auth_err)?;
    let playlist = michi_db::get_playlist(&state.db, &id)
        .await
        .map_err(|e| {
            (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(ErrorResponse {
                    status: "error".to_string(),
                    message: format!("database error: {e}"),
                }),
            )
        })?
        .ok_or_else(|| {
            (
                StatusCode::NOT_FOUND,
                Json(ErrorResponse {
                    status: "error".to_string(),
                    message: "playlist not found".to_string(),
                }),
            )
        })?;

    let share_url = playlist
        .share_code
        .as_ref()
        .map(|c| format!("/api/shared/{c}"));

    Ok(Json(ShareInfo {
        share_code: playlist.share_code,
        is_public: playlist.is_public,
        share_url,
    }))
}

#[utoipa::path(
    post,
    path = "/api/playlists/{id}/share",
    tag = "Playlists",
    params(
        ("id" = String, Path, description = "Playlist ID"),
    ),
    responses(
        (status = 200, description = "Share enabled", body = ShareInfo),
        (status = 404, description = "Playlist not found", body = ErrorResponse),
        (status = 500, description = "Internal server error", body = ErrorResponse)
    )
)]
pub async fn enable_share_handler(
    State(state): State<AppState>,
    principal: Option<axum::extract::Extension<crate::access::AuthenticatedPrincipal>>,
    Path(id): Path<Uuid>,
    _headers: HeaderMap,
) -> Result<Json<ShareInfo>, (StatusCode, Json<ErrorResponse>)> {
    let _fence = crate::routes::v1::playlists::authorize_playlist_mutation(
        &state,
        principal.as_ref().map(|p| &p.0),
        crate::access::AccessScope::PlaylistWrite,
        Some(&id),
        false,
    )
    .await
    .map_err(map_playlist_auth_err)?;
    let playlist = michi_db::get_playlist(&state.db, &id)
        .await
        .map_err(|e| {
            (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(ErrorResponse {
                    status: "error".to_string(),
                    message: format!("database error: {e}"),
                }),
            )
        })?
        .ok_or_else(|| {
            (
                StatusCode::NOT_FOUND,
                Json(ErrorResponse {
                    status: "error".to_string(),
                    message: "playlist not found".to_string(),
                }),
            )
        })?;

    let code = uuid::Uuid::new_v4().to_string()[..8].to_string();
    michi_db::set_share_code(&state.db, &playlist.id, Some(&code))
        .await
        .map_err(|e| {
            (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(ErrorResponse {
                    status: "error".to_string(),
                    message: format!("database error: {e}"),
                }),
            )
        })?;

    let share_url = format!("/api/shared/{code}");

    Ok(Json(ShareInfo {
        share_code: Some(code),
        is_public: true,
        share_url: Some(share_url),
    }))
}

#[utoipa::path(
    delete,
    path = "/api/playlists/{id}/share",
    tag = "Playlists",
    params(
        ("id" = String, Path, description = "Playlist ID"),
    ),
    responses(
        (status = 200, description = "Share disabled", body = MessageResponse),
        (status = 404, description = "Playlist not found", body = ErrorResponse),
        (status = 500, description = "Internal server error", body = ErrorResponse)
    )
)]
pub async fn disable_share_handler(
    State(state): State<AppState>,
    principal: Option<axum::extract::Extension<crate::access::AuthenticatedPrincipal>>,
    Path(id): Path<Uuid>,
    _headers: HeaderMap,
) -> Result<Json<MessageResponse>, (StatusCode, Json<ErrorResponse>)> {
    let _fence = crate::routes::v1::playlists::authorize_playlist_mutation(
        &state,
        principal.as_ref().map(|p| &p.0),
        crate::access::AccessScope::PlaylistWrite,
        Some(&id),
        false,
    )
    .await
    .map_err(map_playlist_auth_err)?;
    let playlist = michi_db::get_playlist(&state.db, &id)
        .await
        .map_err(|e| {
            (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(ErrorResponse {
                    status: "error".to_string(),
                    message: format!("database error: {e}"),
                }),
            )
        })?
        .ok_or_else(|| {
            (
                StatusCode::NOT_FOUND,
                Json(ErrorResponse {
                    status: "error".to_string(),
                    message: "playlist not found".to_string(),
                }),
            )
        })?;

    michi_db::set_share_code(&state.db, &playlist.id, None)
        .await
        .map_err(|e| {
            (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(ErrorResponse {
                    status: "error".to_string(),
                    message: format!("database error: {e}"),
                }),
            )
        })?;

    Ok(Json(MessageResponse {
        status: "ok".to_string(),
        message: "sharing disabled".to_string(),
    }))
}

#[utoipa::path(
    get,
    path = "/api/shared/{code}",
    tag = "Playlists",
    params(("code" = String, Path, description = "Public playlist share code")),
    responses(
        (status = 200, description = "Shared playlist (minimal public DTO)", body = SharedPlaylist),
        (status = 404, description = "Share code not found", body = ErrorResponse),
        (status = 500, description = "Internal server error", body = ErrorResponse)
    )
)]
pub async fn shared_playlist_handler(
    State(state): State<AppState>,
    Path(code): Path<String>,
) -> Result<Json<SharedPlaylist>, (StatusCode, Json<ErrorResponse>)> {
    let result = michi_db::find_playlist_by_share_code(&state.db, &code)
        .await
        .map_err(|e| {
            (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(ErrorResponse {
                    status: "error".to_string(),
                    message: format!("database error: {e}"),
                }),
            )
        })?;

    match result {
        Some((playlist, tracks)) => Ok(Json(SharedPlaylist {
            name: playlist.name,
            description: playlist.description,
            tracks: tracks
                .into_iter()
                .map(|(_, t)| michi_core::SharedTrack::from(t))
                .collect(),
        })),
        None => Err((
            StatusCode::NOT_FOUND,
            Json(ErrorResponse {
                status: "error".to_string(),
                message: "shared playlist not found or no longer public".to_string(),
            }),
        )),
    }
}
