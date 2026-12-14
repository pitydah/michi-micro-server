use axum::{
    body::Body,
    extract::{Query, State},
    http::{header, HeaderMap, StatusCode},
    response::{IntoResponse, Response},
    routing::get,
    Json, Router,
};
use serde_json::{json, Value};
use uuid::Uuid;

use crate::auth::check_auth;
use crate::errors;
use crate::models::{json_err, json_ok, SubsonicQuery, SubsonicResponse};

#[derive(Clone, Default)]
pub struct ScanStatusProvider {
    pub scanning: std::sync::Arc<std::sync::atomic::AtomicBool>,
    pub last_scan_count: std::sync::Arc<std::sync::atomic::AtomicU64>,
}

#[derive(Clone)]
pub struct OsAppState {
    pub db: sqlx::SqlitePool,
    pub music_paths: Vec<std::path::PathBuf>,
    pub cache_path: std::path::PathBuf,
    pub auth_username: Option<String>,
    pub auth_password: Option<String>,
    pub auth_enabled: bool,
    pub scan_status: ScanStatusProvider,
}

pub fn router(state: OsAppState) -> Router {
    Router::new()
        .route("/rest/ping", get(ping))
        .route("/rest/getLicense", get(get_license))
        .route("/rest/getMusicFolders", get(get_music_folders))
        .route("/rest/getArtists", get(get_artists))
        .route("/rest/getArtist", get(get_artist))
        .route("/rest/getAlbum", get(get_album))
        .route("/rest/getSong", get(get_song))
        .route("/rest/search3", get(search3))
        .route("/rest/stream", get(stream))
        .route("/rest/download", get(download))
        .route("/rest/getCoverArt", get(get_cover_art))
        .route("/rest/getLyrics", get(get_lyrics))
        .route("/rest/getPlaylists", get(get_playlists))
        .route("/rest/getPlaylist", get(get_playlist))
        .route("/rest/scrobble", get(scrobble))
        .route("/rest/star", get(star_handler))
        .route("/rest/unstar", get(unstar_handler))
        .route("/rest/startScan", get(start_scan))
        .route("/rest/getScanStatus", get(get_scan_status))
        .route("/rest/setRating", get(set_rating))
        .route("/rest/getRandomSongs", get(get_random_songs))
        .route("/rest/getNowPlaying", get(get_now_playing))
        .with_state(state)
}

async fn ping(
    State(state): State<OsAppState>,
    Query(query): Query<SubsonicQuery>,
) -> Result<Json<SubsonicResponse>, (StatusCode, Json<SubsonicResponse>)> {
    check_auth(&state, &query).await?;
    Ok(json_ok(None))
}

async fn get_license(
    State(state): State<OsAppState>,
    Query(query): Query<SubsonicQuery>,
) -> Result<Json<SubsonicResponse>, (StatusCode, Json<SubsonicResponse>)> {
    check_auth(&state, &query).await?;
    Ok(json_ok(Some(json!({
        "license": {
            "valid": true,
            "email": "",
            "licenseExpires": "",
            "trialExpires": "",
            "isOffline": false
        }
    }))))
}

async fn get_music_folders(
    State(state): State<OsAppState>,
    Query(query): Query<SubsonicQuery>,
) -> Result<Json<SubsonicResponse>, (StatusCode, Json<SubsonicResponse>)> {
    check_auth(&state, &query).await?;
    let folders: Vec<Value> = state
        .music_paths
        .iter()
        .enumerate()
        .map(|(i, p)| {
            json!({
                "id": i + 1,
                "name": p.file_name().map(|n| n.to_string_lossy()).unwrap_or_default()
            })
        })
        .collect();
    Ok(json_ok(Some(
        json!({ "musicFolders": { "musicFolder": folders } }),
    )))
}

async fn get_artists(
    State(state): State<OsAppState>,
    Query(query): Query<SubsonicQuery>,
) -> Result<Json<SubsonicResponse>, (StatusCode, Json<SubsonicResponse>)> {
    check_auth(&state, &query).await?;
    match michi_db::list_artists(&state.db).await {
        Ok(artists) => {
            let indexes = build_artist_index(&artists);
            Ok(json_ok(Some(json!({ "artists": { "index": indexes } }))))
        }
        Err(e) => Err(json_err(errors::GENERIC, &format!("db error: {e}"))),
    }
}

fn build_artist_index(artists: &[michi_core::ArtistSummary]) -> Vec<Value> {
    use std::collections::BTreeMap;
    let mut map: BTreeMap<String, Vec<Value>> = BTreeMap::new();
    for a in artists {
        let name = a.artist.as_deref().unwrap_or("Unknown");
        let first = name
            .chars()
            .next()
            .map(|c| c.to_uppercase().to_string())
            .unwrap_or_else(|| "#".to_string());
        let entry = json!({
            "id": name,
            "name": name,
            "albumCount": a.track_count,
        });
        map.entry(first).or_default().push(entry);
    }
    map.into_iter()
        .map(|(key, entries)| json!({ "name": key, "artist": entries }))
        .collect()
}

use std::collections::BTreeMap;

fn build_artist_albums(tracks: &[michi_core::Track]) -> Vec<Value> {
    let mut grouped: BTreeMap<String, (Option<String>, usize)> = BTreeMap::new();
    for track in tracks {
        let Some(album_name) = track.album.as_deref() else {
            continue;
        };
        let entry = grouped
            .entry(album_name.to_string())
            .or_insert_with(|| (track.artist.clone(), 0));
        entry.1 += 1;
    }
    grouped
        .into_iter()
        .map(|(album_name, (artist, count))| {
            json!({
                "id": album_name,
                "name": album_name,
                "artist": artist,
                "songCount": count
            })
        })
        .collect()
}

async fn get_artist(
    State(state): State<OsAppState>,
    Query(query): Query<SubsonicQuery>,
) -> Result<Json<SubsonicResponse>, (StatusCode, Json<SubsonicResponse>)> {
    check_auth(&state, &query).await?;
    let id = query.get_id().or(query.artist.as_deref()).unwrap_or("");
    let tracks = michi_db::get_artist_tracks(&state.db, id)
        .await
        .map_err(|e| json_err(errors::GENERIC, &format!("db error: {e}")))?;

    let album_list = build_artist_albums(&tracks);

    Ok(json_ok(Some(json!({
        "artist": {
            "id": id,
            "name": id,
            "albumCount": album_list.len(),
            "album": album_list,
        }
    }))))
}

async fn get_album(
    State(state): State<OsAppState>,
    Query(query): Query<SubsonicQuery>,
) -> Result<Json<SubsonicResponse>, (StatusCode, Json<SubsonicResponse>)> {
    check_auth(&state, &query).await?;
    let id = query.get_id().or(query.album.as_deref()).unwrap_or("");
    let tracks = michi_db::get_album_tracks(&state.db, id)
        .await
        .map_err(|e| json_err(errors::GENERIC, &format!("db error: {e}")))?;

    let songs: Vec<Value> = tracks
        .iter()
        .map(|t| {
            json!({
                "id": t.id.to_string(),
                "title": t.title,
                "artist": t.artist,
                "album": t.album,
                "duration": t.duration_ms.map(|d| d as i64 / 1000),
                "format": t.format.as_str(),
            })
        })
        .collect();

    Ok(json_ok(Some(json!({
        "album": {
            "id": id,
            "name": id,
            "song": songs,
        }
    }))))
}

async fn get_song(
    State(state): State<OsAppState>,
    Query(query): Query<SubsonicQuery>,
) -> Result<Json<SubsonicResponse>, (StatusCode, Json<SubsonicResponse>)> {
    check_auth(&state, &query).await?;
    let id_str = query
        .get_id()
        .ok_or_else(|| json_err(errors::MISSING_PARAMETER, "id parameter required"))?;
    let id = Uuid::parse_str(id_str).map_err(|_| json_err(errors::NOT_FOUND, "invalid song id"))?;

    let track = michi_db::get_track(&state.db, &id)
        .await
        .map_err(|e| json_err(errors::GENERIC, &format!("db error: {e}")))?
        .ok_or_else(|| json_err(errors::NOT_FOUND, "song not found"))?;

    Ok(json_ok(Some(json!({
        "song": {
            "id": track.id.to_string(),
            "title": track.title,
            "artist": track.artist,
            "album": track.album,
            "duration": track.duration_ms.map(|d| d as i64 / 1000),
            "format": track.format.as_str(),
            "size": 0,
        }
    }))))
}

async fn search3(
    State(state): State<OsAppState>,
    Query(query): Query<SubsonicQuery>,
) -> Result<Json<SubsonicResponse>, (StatusCode, Json<SubsonicResponse>)> {
    check_auth(&state, &query).await?;
    let query_q = query.get_search_query();
    if query_q.is_empty() {
        return Ok(json_ok(Some(json!({
            "searchResult3": {
                "artist": [],
                "album": [],
                "song": [],
            }
        }))));
    }

    let (tracks, _total) = michi_db::search_tracks_paged(&state.db, query_q, 500, 0)
        .await
        .map_err(|e| json_err(errors::GENERIC, &format!("db error: {e}")))?;

    let songs: Vec<Value> = tracks
        .iter()
        .map(|t| {
            json!({
                "id": t.id.to_string(),
                "title": t.title,
                "artist": t.artist,
                "album": t.album,
                "duration": t.duration_ms.map(|d| d as i64 / 1000),
            })
        })
        .collect();

    Ok(json_ok(Some(json!({
        "searchResult3": {
            "artist": [],
            "album": [],
            "song": songs,
        }
    }))))
}

async fn stream(
    State(state): State<OsAppState>,
    Query(query): Query<SubsonicQuery>,
    headers: HeaderMap,
) -> Result<Response, (StatusCode, Json<SubsonicResponse>)> {
    check_auth(&state, &query).await?;
    let id_str = query
        .get_id()
        .ok_or_else(|| json_err(errors::MISSING_PARAMETER, "id parameter required"))?;
    let id = Uuid::parse_str(id_str).map_err(|_| json_err(errors::NOT_FOUND, "invalid id"))?;

    let track = michi_db::get_track(&state.db, &id)
        .await
        .map_err(|e| json_err(errors::GENERIC, &format!("db error: {e}")))?
        .ok_or_else(|| json_err(errors::NOT_FOUND, "track not found"))?;

    let (path, _file) = michi_streaming::open_track_file_async(&state.music_paths, &track)
        .await
        .map_err(|_| json_err(errors::NOT_FOUND, "file not found"))?;

    let mime = track.format.mime_type();
    let mut file = tokio::fs::File::open(&path)
        .await
        .map_err(|_| json_err(errors::GENERIC, "cannot open file"))?;

    let file_size = file.metadata().await.map(|m| m.len()).unwrap_or(0);

    if let Some(range_header) = headers.get(header::RANGE) {
        if let Ok(range_str) = range_header.to_str() {
            match michi_streaming::parse_range(range_str, file_size) {
                Ok(range) => {
                    use tokio::io::{AsyncReadExt, AsyncSeekExt};
                    file.seek(std::io::SeekFrom::Start(range.start))
                        .await
                        .map_err(|_| json_err(errors::GENERIC, "seek failed"))?;
                    let taken = file.take(range.content_length());
                    let stream = tokio_util::io::ReaderStream::new(taken);
                    return Ok(Response::builder()
                        .status(StatusCode::PARTIAL_CONTENT)
                        .header(header::CONTENT_TYPE, mime)
                        .header(header::CONTENT_RANGE, range.content_range_header())
                        .header(header::CONTENT_LENGTH, range.content_length().to_string())
                        .header(header::ACCEPT_RANGES, "bytes")
                        .body(Body::from_stream(stream))
                        .unwrap());
                }
                Err(michi_streaming::StreamError::InvalidRange(_)) => {
                    return Ok(Response::builder()
                        .status(StatusCode::RANGE_NOT_SATISFIABLE)
                        .header(header::CONTENT_RANGE, format!("bytes */{file_size}"))
                        .body(Body::empty())
                        .unwrap());
                }
                Err(_) => {}
            }
        }
    }

    let stream = tokio_util::io::ReaderStream::new(file);

    Ok(Response::builder()
        .header(header::CONTENT_TYPE, mime)
        .header(header::CONTENT_LENGTH, file_size.to_string())
        .header(header::ACCEPT_RANGES, "bytes")
        .body(Body::from_stream(stream))
        .unwrap())
}

async fn download(
    State(state): State<OsAppState>,
    Query(query): Query<SubsonicQuery>,
) -> Result<Response, (StatusCode, Json<SubsonicResponse>)> {
    check_auth(&state, &query).await?;
    let id_str = query
        .get_id()
        .ok_or_else(|| json_err(errors::MISSING_PARAMETER, "id parameter required"))?;
    let id = Uuid::parse_str(id_str).map_err(|_| json_err(errors::NOT_FOUND, "invalid id"))?;

    let track = michi_db::get_track(&state.db, &id)
        .await
        .map_err(|e| json_err(errors::GENERIC, &format!("db error: {e}")))?
        .ok_or_else(|| json_err(errors::NOT_FOUND, "track not found"))?;

    let (path, _file) = michi_streaming::open_track_file_async(&state.music_paths, &track)
        .await
        .map_err(|_| json_err(errors::NOT_FOUND, "file not found"))?;

    let file = tokio::fs::File::open(&path)
        .await
        .map_err(|_| json_err(errors::GENERIC, "cannot open file"))?;

    let file_size = file.metadata().await.map(|m| m.len()).unwrap_or(0);
    let filename = format!("{}.{}", track.id, track.format.as_str());
    let stream = tokio_util::io::ReaderStream::new(file);

    Ok(Response::builder()
        .header(header::CONTENT_TYPE, "application/octet-stream")
        .header(
            header::CONTENT_DISPOSITION,
            format!("attachment; filename=\"{filename}\""),
        )
        .header(header::CONTENT_LENGTH, file_size.to_string())
        .body(axum::body::Body::from_stream(stream))
        .unwrap())
}

async fn get_cover_art(
    State(state): State<OsAppState>,
    Query(query): Query<SubsonicQuery>,
) -> Result<Response, (StatusCode, Json<SubsonicResponse>)> {
    check_auth(&state, &query).await?;
    let id_str = query
        .get_id()
        .ok_or_else(|| json_err(errors::MISSING_PARAMETER, "id parameter required"))?;
    let id = Uuid::parse_str(id_str).map_err(|_| json_err(errors::NOT_FOUND, "invalid id"))?;

    // Try to find the track and extract artwork
    let track = match michi_db::get_track(&state.db, &id).await {
        Ok(Some(t)) => t,
        _ => return Err(json_err(errors::NOT_FOUND, "track not found")),
    };

    let cache_path = state.cache_path.join("artwork");
    let artwork_path = cache_path.join(id.to_string());

    if artwork_path.exists() {
        let data = tokio::fs::read(&artwork_path).await.unwrap_or_default();
        let mime = infer::get(&data)
            .map(|t| t.mime_type())
            .unwrap_or("image/jpeg");
        return Ok(([(header::CONTENT_TYPE, mime)], data).into_response());
    }

    // Try to extract from file
    let file_path = std::path::Path::new(&track.file_path);
    let path = if file_path.is_absolute() && file_path.exists() {
        file_path.to_path_buf()
    } else {
        match state.music_paths.iter().find_map(|p| {
            let full = p.join(file_path);
            if full.exists() {
                Some(full)
            } else {
                None
            }
        }) {
            Some(p) => p,
            None => return Err(json_err(errors::NOT_FOUND, "no artwork found")),
        }
    };

    if let Ok(data) = michi_metadata::extract_artwork(&path) {
        let _ = tokio::fs::create_dir_all(&cache_path).await;
        let _ = tokio::fs::write(&artwork_path, &data).await;
        let mime = infer::get(&data)
            .map(|t| t.mime_type())
            .unwrap_or("image/jpeg");
        return Ok(([(header::CONTENT_TYPE, mime)], data).into_response());
    }

    Err(json_err(errors::NOT_FOUND, "no artwork found"))
}

async fn get_lyrics(
    State(state): State<OsAppState>,
    Query(query): Query<SubsonicQuery>,
) -> Result<Json<SubsonicResponse>, (StatusCode, Json<SubsonicResponse>)> {
    check_auth(&state, &query).await?;
    let artist_name = query.artist.as_deref().or(query.get_id()).unwrap_or("");
    let song_title = query.title.as_deref().unwrap_or("");

    Ok(json_ok(Some(json!({
        "lyrics": {
            "artist": artist_name,
            "title": song_title,
            "value": "",
        }
    }))))
}

async fn get_playlists(
    State(state): State<OsAppState>,
    Query(query): Query<SubsonicQuery>,
) -> Result<Json<SubsonicResponse>, (StatusCode, Json<SubsonicResponse>)> {
    check_auth(&state, &query).await?;
    match michi_db::list_playlists(&state.db, None).await {
        Ok(playlists) => {
            let items: Vec<Value> = playlists
                .iter()
                .map(|p| {
                    json!({
                        "id": p.id.to_string(),
                        "name": p.name,
                        "songCount": p.track_count,
                        "created": p.created_at.to_rfc3339(),
                    })
                })
                .collect();
            Ok(json_ok(Some(json!({ "playlists": { "playlist": items } }))))
        }
        Err(e) => Err(json_err(errors::GENERIC, &format!("db error: {e}"))),
    }
}

async fn get_playlist(
    State(state): State<OsAppState>,
    Query(query): Query<SubsonicQuery>,
) -> Result<Json<SubsonicResponse>, (StatusCode, Json<SubsonicResponse>)> {
    check_auth(&state, &query).await?;
    let id_str = query
        .get_id()
        .ok_or_else(|| json_err(errors::MISSING_PARAMETER, "id parameter required"))?;
    let id =
        Uuid::parse_str(id_str).map_err(|_| json_err(errors::NOT_FOUND, "invalid playlist id"))?;

    let playlist = michi_db::get_playlist(&state.db, &id)
        .await
        .map_err(|e| json_err(errors::GENERIC, &format!("db error: {e}")))?
        .ok_or_else(|| json_err(errors::NOT_FOUND, "playlist not found"))?;

    let tracks = michi_db::get_playlist_tracks(&state.db, &id)
        .await
        .map_err(|e| json_err(errors::GENERIC, &format!("db error: {e}")))?;

    let entries: Vec<Value> = tracks
        .iter()
        .map(|(_, t)| {
            json!({
                "id": t.id.to_string(),
                "title": t.title,
                "artist": t.artist,
                "album": t.album,
                "duration": t.duration_ms.map(|d| d as i64 / 1000),
            })
        })
        .collect();

    Ok(json_ok(Some(json!({
        "playlist": {
            "id": playlist.id.to_string(),
            "name": playlist.name,
            "songCount": playlist.track_count,
            "entry": entries,
        }
    }))))
}

async fn scrobble(
    State(state): State<OsAppState>,
    Query(query): Query<SubsonicQuery>,
) -> Result<Json<SubsonicResponse>, (StatusCode, Json<SubsonicResponse>)> {
    check_auth(&state, &query).await?;
    let id_str = query
        .get_id()
        .ok_or_else(|| json_err(errors::MISSING_PARAMETER, "id parameter required"))?;
    let id = Uuid::parse_str(id_str).map_err(|_| json_err(errors::NOT_FOUND, "invalid id"))?;

    let _track = michi_db::get_track(&state.db, &id)
        .await
        .map_err(|e| json_err(errors::GENERIC, &format!("db error: {e}")))?
        .ok_or_else(|| json_err(errors::NOT_FOUND, "track not found"))?;

    michi_db::record_play(&state.db, &id, None, &chrono::Utc::now(), None, None)
        .await
        .map_err(|e| json_err(errors::GENERIC, &format!("failed to record play: {e}")))?;

    Ok(json_ok(None))
}

async fn star_handler(
    State(state): State<OsAppState>,
    Query(query): Query<SubsonicQuery>,
) -> Result<Json<SubsonicResponse>, (StatusCode, Json<SubsonicResponse>)> {
    check_auth(&state, &query).await?;
    let id_str = query
        .get_id()
        .ok_or_else(|| json_err(errors::MISSING_PARAMETER, "id parameter required"))?;
    let id = Uuid::parse_str(id_str).map_err(|_| json_err(errors::NOT_FOUND, "invalid id"))?;
    let updated = michi_db::star_track(&state.db, &id, true)
        .await
        .map_err(|e| json_err(errors::GENERIC, &format!("failed to star track: {e}")))?;
    if !updated {
        return Err(json_err(errors::NOT_FOUND, "track not found"));
    }
    Ok(json_ok(None))
}

async fn unstar_handler(
    State(state): State<OsAppState>,
    Query(query): Query<SubsonicQuery>,
) -> Result<Json<SubsonicResponse>, (StatusCode, Json<SubsonicResponse>)> {
    check_auth(&state, &query).await?;
    let id_str = query
        .get_id()
        .ok_or_else(|| json_err(errors::MISSING_PARAMETER, "id parameter required"))?;
    let id = Uuid::parse_str(id_str).map_err(|_| json_err(errors::NOT_FOUND, "invalid id"))?;
    let updated = michi_db::star_track(&state.db, &id, false)
        .await
        .map_err(|e| json_err(errors::GENERIC, &format!("failed to unstar track: {e}")))?;
    if !updated {
        return Err(json_err(errors::NOT_FOUND, "track not found"));
    }
    Ok(json_ok(None))
}

async fn set_rating(
    State(state): State<OsAppState>,
    Query(query): Query<SubsonicQuery>,
) -> Result<Json<SubsonicResponse>, (StatusCode, Json<SubsonicResponse>)> {
    check_auth(&state, &query).await?;
    let id_str = query
        .get_id()
        .ok_or_else(|| json_err(errors::MISSING_PARAMETER, "id parameter required"))?;
    let id = Uuid::parse_str(id_str).map_err(|_| json_err(errors::NOT_FOUND, "invalid id"))?;
    let rating_val = query
        .rating
        .or_else(|| query.query.as_deref().and_then(|r| r.parse::<u8>().ok()))
        .ok_or_else(|| json_err(errors::MISSING_PARAMETER, "rating parameter required"))?;
    if rating_val > 5 {
        return Err(json_err(errors::GENERIC, "rating must be between 0 and 5"));
    }
    let updated = michi_db::rate_track(&state.db, &id, rating_val)
        .await
        .map_err(|e| json_err(errors::GENERIC, &format!("failed to rate track: {e}")))?;
    if !updated {
        return Err(json_err(errors::NOT_FOUND, "track not found"));
    }
    Ok(json_ok(None))
}

async fn get_random_songs(
    State(state): State<OsAppState>,
    Query(query): Query<SubsonicQuery>,
) -> Result<Json<SubsonicResponse>, (StatusCode, Json<SubsonicResponse>)> {
    check_auth(&state, &query).await?;
    let size = query.size.unwrap_or(10).clamp(1, 500);
    let tracks = michi_db::get_random_tracks(&state.db, size as i64)
        .await
        .map_err(|e| json_err(errors::GENERIC, &format!("db error: {e}")))?;

    let selected: Vec<Value> = tracks
        .iter()
        .map(|t| {
            json!({
                "id": t.id.to_string(),
                "title": t.title,
                "artist": t.artist,
                "album": t.album,
                "duration": t.duration_ms.map(|d| d as i64 / 1000),
            })
        })
        .collect();

    Ok(json_ok(Some(
        json!({ "randomSongs": { "song": selected } }),
    )))
}

async fn get_now_playing(
    State(state): State<OsAppState>,
    Query(query): Query<SubsonicQuery>,
) -> Result<Json<SubsonicResponse>, (StatusCode, Json<SubsonicResponse>)> {
    check_auth(&state, &query).await?;
    Ok(json_ok(Some(json!({ "nowPlaying": { "entry": [] } }))))
}

async fn start_scan(
    State(state): State<OsAppState>,
    Query(query): Query<SubsonicQuery>,
) -> Result<Json<SubsonicResponse>, (StatusCode, Json<SubsonicResponse>)> {
    check_auth(&state, &query).await?;
    let music_paths = state.music_paths.clone();
    let db = state.db.clone();
    let scan_status = state.scan_status.clone();

    let acquired = scan_status
        .scanning
        .compare_exchange(
            false,
            true,
            std::sync::atomic::Ordering::SeqCst,
            std::sync::atomic::Ordering::SeqCst,
        )
        .is_ok();

    if !acquired {
        let count = michi_db::count_tracks(&state.db).await.unwrap_or(0);
        return Ok(json_ok(Some(json!({
            "scanStatus": {
                "scanning": true,
                "count": count,
                "alreadyRunning": true
            }
        }))));
    }

    tokio::spawn(async move {
        // LC-19: Root-aware mount-safe scan & reconciliation (never deletes catalog rows on missing mount).
        let cancel = tokio_util::sync::CancellationToken::new();
        let mut total_count = 0u64;
        for root in &music_paths {
            let probe = root.clone();
            let available = tokio::task::spawn_blocking(move || std::fs::read_dir(&probe).is_ok())
                .await
                .unwrap_or(false);
            if !available {
                let _ = michi_db::update_mount_state(
                    &db,
                    &root.display().to_string(),
                    "unavailable",
                    "root unavailable during OpenSubsonic scan",
                )
                .await;
                continue;
            }
            let scan_res = michi_scanner::scan_root_cancellable(root, cancel.clone()).await;
            total_count = total_count.saturating_add(scan_res.tracks().len() as u64);
            let _ = michi_scanner::reconcile_root(&db, root, &scan_res, &cancel).await;
        }
        scan_status
            .last_scan_count
            .store(total_count, std::sync::atomic::Ordering::SeqCst);
        scan_status
            .scanning
            .store(false, std::sync::atomic::Ordering::SeqCst);
    });

    let current_count = michi_db::count_tracks(&state.db).await.unwrap_or(0);
    Ok(json_ok(Some(json!({
        "scanStatus": {
            "scanning": true,
            "count": current_count,
        }
    }))))
}

async fn get_scan_status(
    State(state): State<OsAppState>,
    Query(query): Query<SubsonicQuery>,
) -> Result<Json<SubsonicResponse>, (StatusCode, Json<SubsonicResponse>)> {
    check_auth(&state, &query).await?;
    let is_scanning = state
        .scan_status
        .scanning
        .load(std::sync::atomic::Ordering::SeqCst);
    let count = michi_db::count_tracks(&state.db).await.unwrap_or(0);
    Ok(json_ok(Some(json!({
        "scanStatus": {
            "scanning": is_scanning,
            "count": count,
            "folderCount": state.music_paths.len() as i64,
        }
    }))))
}
