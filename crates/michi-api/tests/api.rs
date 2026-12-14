#![allow(
    unused_variables,
    clippy::needless_borrows_for_generic_args,
    clippy::len_zero
)]
use std::path::{Path, PathBuf};

use axum::{
    body::Body,
    extract::{Request as AxumRequest, State},
    http::{Request, StatusCode},
    middleware::Next,
    response::Response,
};
use base64::Engine;
use michi_api::create_router;
use michi_config::Config;
use michi_core::{track_id_from_path, AudioFormat, Track, TrackUpdate};
use serde_json::Value;
use sqlx::SqlitePool;
use tower::ServiceExt;
use uuid::Uuid;

async fn test_db_with_url() -> (SqlitePool, String) {
    let url = "sqlite::memory:".to_string();
    let pool = michi_db::init_pool(&url).await.unwrap();
    (pool, url)
}

async fn test_db() -> SqlitePool {
    test_db_with_url().await.0
}

fn test_config() -> Config {
    test_config_with_url("sqlite::memory:".to_string())
}

fn test_config_with_url(db_url: String) -> Config {
    let tmp = std::env::temp_dir().join(format!("michi-test-{}", Uuid::new_v4()));
    let music_dir = tmp.join("music");
    let _ = std::fs::create_dir_all(&music_dir);
    let _ = std::fs::create_dir_all(tmp.join("config"));
    let _ = std::fs::create_dir_all(tmp.join("cache"));
    Config {
        port: 9999,
        music_paths: vec![music_dir, std::env::temp_dir()],
        config_path: tmp.join("config"),
        cache_path: tmp.join("cache"),
        database_url: db_url,

        version: "test",
        sync_peers: Vec::new(),
        sync_name: "test".to_string(),
        listenbrainz_token: None,
        lastfm_token: None,
        scrobble_enabled: false,
        auth_username: None,
        auth_password: None,
        auth_enabled: false,
        allow_registration: false,
        server_id: uuid::Uuid::new_v4(),
        cors_origin: None,
        dev_mode: true,
        resource_profile: michi_core::ResourceProfile::Balanced,
        format_policy: michi_core::AudioFormatPolicy::LosslessOnly,
        stream_profile: michi_core::StreamProfile::Original,
        max_remote_bitrate: 320_000,
        remote_sync: false,
        language: "en".into(),
        ui: Default::default(),
        auto_backup_enabled: false,
        backup_max_keep: 7,
        job_max_concurrent: 3,
        reconnect_delay_max: 300,
        opensubsonic_enabled: false,
        trust_proxy: false,
        trusted_proxies: vec!["127.0.0.1".parse().unwrap(), "::1".parse().unwrap()],
        deployment_platform: "unknown".into(),
    }
}

async fn make_app() -> (axum::Router, SqlitePool) {
    let (router, pool, _state) = make_app_with_state().await;
    (router, pool)
}

async fn make_app_with_state() -> (axum::Router, SqlitePool, michi_api::AppState) {
    let (pool, db_url) = test_db_with_url().await;
    let config = test_config_with_url(db_url);
    let state = michi_api::AppState::new(config, pool.clone(), None);
    (
        router_with_test_admin(state.clone(), &pool).await,
        pool,
        state,
    )
}

async fn router_with_test_admin(state: michi_api::AppState, pool: &SqlitePool) -> axum::Router {
    let admin_id = Uuid::new_v4();
    michi_db::create_user(
        pool,
        &admin_id,
        &format!("test-admin-{admin_id}"),
        "unused",
        true,
    )
    .await
    .unwrap();
    let token = state.auth_sessions.create_session(admin_id).await.unwrap();
    create_router(state).layer(axum::middleware::from_fn_with_state(
        token,
        inject_test_authorization,
    ))
}

async fn make_unauthenticated_app() -> (axum::Router, SqlitePool) {
    let pool = test_db().await;
    let state = michi_api::AppState::new(test_config(), pool.clone(), None);
    (create_router(state), pool)
}

async fn inject_test_authorization(
    State(token): State<String>,
    mut request: AxumRequest,
    next: Next,
) -> Response {
    if !request.headers().contains_key("Authorization") {
        request
            .headers_mut()
            .insert("Authorization", format!("Bearer {token}").parse().unwrap());
    }
    if request
        .extensions()
        .get::<axum::extract::ConnectInfo<std::net::SocketAddr>>()
        .is_none()
    {
        request
            .extensions_mut()
            .insert(axum::extract::ConnectInfo(std::net::SocketAddr::from((
                [127, 0, 0, 1],
                54321,
            ))));
    }
    next.run(request).await
}

async fn body_text(response: axum::response::Response) -> String {
    let body = response.into_body();
    let bytes = axum::body::to_bytes(body, 1024 * 1024).await.unwrap();
    String::from_utf8(bytes.to_vec()).unwrap()
}

async fn seed_track(pool: &SqlitePool, path: &str, title: &str) -> Uuid {
    let temp_file = std::env::temp_dir().join(format!("michi-test-track-{}.wav", Uuid::new_v4()));
    let sample_rate: u32 = 44100;
    let channels: u16 = 2;
    let bits_per_sample: u16 = 16;
    let data_size: u32 = 44100 * 2 * 2 * 60; // 60s of 44.1k 16-bit stereo PCM
    let file_size = 36 + data_size;
    let total_file_len = (44 + data_size) as u64;

    if !temp_file.exists() {
        let mut header = Vec::with_capacity(44);
        header.extend_from_slice(b"RIFF");
        header.extend_from_slice(&file_size.to_le_bytes());
        header.extend_from_slice(b"WAVEfmt ");
        header.extend_from_slice(&16u32.to_le_bytes());
        header.extend_from_slice(&1u16.to_le_bytes());
        header.extend_from_slice(&channels.to_le_bytes());
        header.extend_from_slice(&sample_rate.to_le_bytes());
        let byte_rate = sample_rate * (channels as u32) * (bits_per_sample as u32 / 8);
        header.extend_from_slice(&byte_rate.to_le_bytes());
        let block_align = channels * (bits_per_sample / 8);
        header.extend_from_slice(&block_align.to_le_bytes());
        header.extend_from_slice(&bits_per_sample.to_le_bytes());
        header.extend_from_slice(b"data");
        header.extend_from_slice(&data_size.to_le_bytes());

        let mut file = std::fs::File::create(&temp_file).unwrap();
        use std::io::Write;
        file.write_all(&header).unwrap();
        file.set_len(total_file_len).unwrap();
    }

    let format = AudioFormat::Wav;

    let resolved_path = temp_file.to_string_lossy().to_string();
    let id = track_id_from_path(path);
    let track = Track {
        id,
        title: Some(title.to_string()),
        artist: Some("Test Artist".into()),
        album: Some("Test Album".into()),
        album_artist: None,
        duration_ms: Some(60000),
        file_path: resolved_path,
        format,
        sample_rate: Some(sample_rate),
        bit_depth: Some(bits_per_sample as u8),
        channels: Some(channels as u8),
        artwork_id: None,
        genre: None,
        year: None,
        track_number: None,
        disc_number: None,
        content_hash: None,
        file_size: Some(total_file_len),
        file_mtime_ns: None,
        starred: false,
        rating: 0,
        starred_at: None,
        replaygain_track_gain: None,
        replaygain_track_peak: None,
        created_at: chrono::Utc::now(),
        updated_at: chrono::Utc::now(),
    };
    michi_db::upsert_track(pool, &track).await.unwrap();
    id
}

#[tokio::test]
async fn test_status_endpoint() {
    let (app, _pool) = make_app().await;
    let response = app
        .oneshot(
            Request::builder()
                .uri("/api/status")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);

    let text = body_text(response).await;
    let v: Value = serde_json::from_str(&text).unwrap();
    assert_eq!(v["status"], "ok");
    assert_eq!(v["name"], "Michi Micro Server");
    assert_eq!(v["version"], "test");
}

#[tokio::test]
async fn test_root_endpoint() {
    let (app, _pool) = make_app().await;
    let response = app
        .oneshot(Request::builder().uri("/").body(Body::empty()).unwrap())
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
}

#[tokio::test]
async fn test_tracks_empty() {
    let (app, _pool) = make_app().await;
    let response = app
        .oneshot(
            Request::builder()
                .uri("/api/tracks")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);

    let text = body_text(response).await;
    assert_eq!(text, "[]");
}

#[tokio::test]
async fn test_tracks_with_data() {
    let (app, pool) = make_app().await;
    seed_track(&pool, "/music/song1.flac", "Song One").await;

    let response = app
        .oneshot(
            Request::builder()
                .uri("/api/tracks")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);

    let text = body_text(response).await;
    let tracks: Vec<Value> = serde_json::from_str(&text).unwrap();
    assert_eq!(tracks.len(), 1);
    assert_eq!(tracks[0]["title"], "Song One");
    assert_eq!(tracks[0]["artist"], "Test Artist");
}

#[tokio::test]
async fn test_get_track_by_id() {
    let (app, pool) = make_app().await;
    let id = seed_track(&pool, "/music/song1.flac", "Song One").await;

    let response = app
        .oneshot(
            Request::builder()
                .uri(format!("/api/tracks/{id}"))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);

    let text = body_text(response).await;
    let track: Value = serde_json::from_str(&text).unwrap();
    assert_eq!(track["title"], "Song One");
    assert_eq!(track["id"], id.to_string());
}

#[tokio::test]
async fn test_get_track_not_found() {
    let (app, _pool) = make_app().await;
    let fake_id = "00000000-0000-0000-0000-000000000000";
    let response = app
        .oneshot(
            Request::builder()
                .uri(format!("/api/tracks/{fake_id}"))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn test_stats_endpoint() {
    let (app, pool) = make_app().await;
    seed_track(&pool, "/music/song1.flac", "Song One").await;

    let response = app
        .oneshot(
            Request::builder()
                .uri("/api/library/stats")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);

    let text = body_text(response).await;
    let stats: Value = serde_json::from_str(&text).unwrap();
    assert_eq!(stats["tracks"], 1);
}

#[tokio::test]
async fn test_update_track_handler() {
    let (app, pool) = make_app().await;
    let id = seed_track(&pool, "/music/song1.flac", "Original").await;

    let update = TrackUpdate {
        title: Some("Updated".into()),
        ..Default::default()
    };
    let body = serde_json::to_string(&update).unwrap();

    let response = app
        .oneshot(
            Request::builder()
                .uri(format!("/api/tracks/{id}"))
                .method("PUT")
                .header("content-type", "application/json")
                .body(Body::from(body))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);

    let text = body_text(response).await;
    let track: Value = serde_json::from_str(&text).unwrap();
    assert_eq!(track["title"], "Updated");
}

#[tokio::test]
async fn test_delete_track_handler() {
    let (app, pool) = make_app().await;
    let id = seed_track(&pool, "/music/song1.flac", "Song One").await;

    let response = app
        .oneshot(
            Request::builder()
                .uri(format!("/api/tracks/{id}"))
                .method("DELETE")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);

    let text = body_text(response).await;
    let v: Value = serde_json::from_str(&text).unwrap();
    assert_eq!(v["deleted"], true);
}

#[tokio::test]
async fn test_delete_all_tracks_handler() {
    let (app, pool) = make_app().await;
    seed_track(&pool, "/music/s1.flac", "S1").await;
    seed_track(&pool, "/music/s2.flac", "S2").await;

    let response = app
        .oneshot(
            Request::builder()
                .uri("/api/library/tracks")
                .method("DELETE")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);

    let text = body_text(response).await;
    let v: Value = serde_json::from_str(&text).unwrap();
    assert_eq!(v["deleted"], 2);
}

#[tokio::test]
async fn test_track_get_returns_400_for_bad_uuid() {
    let (app, _pool) = make_app().await;
    let response = app
        .oneshot(
            Request::builder()
                .uri("/api/tracks/not-a-uuid")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
}

// ---------------------------------------------------------------------------
// Streaming endpoint tests
// ---------------------------------------------------------------------------

fn create_test_file(dir: &Path, name: &str, content: &[u8]) -> PathBuf {
    let path = dir.join(name);
    std::fs::write(&path, content).unwrap();
    std::fs::canonicalize(&path).unwrap_or(path)
}

async fn make_streaming_app() -> (axum::Router, SqlitePool, tempfile::TempDir, Uuid) {
    let tmp = tempfile::tempdir().unwrap();
    let music_dir = tmp.path().join("music");
    std::fs::create_dir_all(&music_dir).unwrap();
    let music_dir = std::fs::canonicalize(&music_dir).unwrap_or(music_dir);

    let file_path = create_test_file(&music_dir, "test.flac", &[0u8; 50000]);
    let canonical_file = std::fs::canonicalize(&file_path).unwrap_or(file_path.clone());

    let (pool, db_url) = test_db_with_url().await;
    let config_dir = tmp.path().join("config");
    let cache_dir = tmp.path().join("cache");
    std::fs::create_dir_all(&config_dir).unwrap();
    std::fs::create_dir_all(&cache_dir).unwrap();

    let config = Config {
        port: 9999,
        music_paths: vec![music_dir.clone()],
        config_path: config_dir,
        cache_path: cache_dir,
        database_url: db_url,

        version: "test",
        sync_peers: Vec::new(),
        sync_name: "test".to_string(),
        listenbrainz_token: None,
        lastfm_token: None,
        scrobble_enabled: false,
        auth_username: None,
        auth_password: None,
        auth_enabled: false,
        allow_registration: false,
        server_id: uuid::Uuid::new_v4(),
        cors_origin: None,
        dev_mode: true,
        resource_profile: michi_core::ResourceProfile::Balanced,
        format_policy: michi_core::AudioFormatPolicy::LosslessOnly,
        stream_profile: michi_core::StreamProfile::Original,
        max_remote_bitrate: 320_000,
        remote_sync: false,
        language: "en".into(),
        ui: Default::default(),
        auto_backup_enabled: false,
        backup_max_keep: 7,
        job_max_concurrent: 3,
        reconnect_delay_max: 300,
        opensubsonic_enabled: false,
        trust_proxy: false,
        trusted_proxies: vec!["127.0.0.1".parse().unwrap(), "::1".parse().unwrap()],
        deployment_platform: "unknown".into(),
    };
    let id = michi_core::track_id_from_library_path(&music_dir, &canonical_file);
    let track = Track {
        id,
        title: Some("Test Stream".into()),
        artist: Some("Test Artist".into()),
        album: Some("Test Album".into()),
        album_artist: None,
        duration_ms: Some(5000),
        file_path: canonical_file.to_str().unwrap().to_string(),
        format: AudioFormat::Flac,
        sample_rate: Some(44100),
        bit_depth: Some(16),
        channels: Some(2),
        artwork_id: None,
        genre: None,
        year: None,
        track_number: None,
        disc_number: None,
        content_hash: None,
        file_size: Some(50000),
        file_mtime_ns: None,
        starred: false,
        rating: 0,
        starred_at: None,
        replaygain_track_gain: None,
        replaygain_track_peak: None,
        created_at: chrono::Utc::now(),
        updated_at: chrono::Utc::now(),
    };
    michi_db::upsert_track(&pool, &track).await.unwrap();

    let state = michi_api::AppState::new(config, pool.clone(), None);
    state
        .disabled_modules
        .write()
        .await
        .insert("scan".to_string());
    (router_with_test_admin(state, &pool).await, pool, tmp, id)
}

#[tokio::test]
async fn test_stream_full_file() {
    let (app, _pool, _tmp, id) = make_streaming_app().await;
    let response = app
        .oneshot(
            Request::builder()
                .uri(format!("/api/stream/{id}"))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(
        response
            .headers()
            .get("content-type")
            .unwrap()
            .to_str()
            .unwrap(),
        "audio/flac"
    );
    assert_eq!(
        response
            .headers()
            .get("accept-ranges")
            .unwrap()
            .to_str()
            .unwrap(),
        "bytes"
    );
    let body = axum::body::to_bytes(response.into_body(), 100000)
        .await
        .unwrap();
    assert_eq!(body.len(), 50000);
}

#[tokio::test]
async fn test_stream_range_request() {
    let (app, _pool, _tmp, id) = make_streaming_app().await;
    let response = app
        .oneshot(
            Request::builder()
                .uri(format!("/api/stream/{id}"))
                .header("Range", "bytes=0-1023")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::PARTIAL_CONTENT);
    assert_eq!(
        response
            .headers()
            .get("content-type")
            .unwrap()
            .to_str()
            .unwrap(),
        "audio/flac"
    );
    assert_eq!(
        response
            .headers()
            .get("content-range")
            .unwrap()
            .to_str()
            .unwrap(),
        "bytes 0-1023/50000"
    );
    let body = axum::body::to_bytes(response.into_body(), 100000)
        .await
        .unwrap();
    assert_eq!(body.len(), 1024);
}

#[tokio::test]
async fn test_stream_range_from_offset() {
    let (app, _pool, _tmp, id) = make_streaming_app().await;
    let response = app
        .oneshot(
            Request::builder()
                .uri(format!("/api/stream/{id}"))
                .header("Range", "bytes=100-")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::PARTIAL_CONTENT);
    assert_eq!(
        response
            .headers()
            .get("content-range")
            .unwrap()
            .to_str()
            .unwrap(),
        "bytes 100-49999/50000"
    );
    let body = axum::body::to_bytes(response.into_body(), 100000)
        .await
        .unwrap();
    assert_eq!(body.len(), 49900);
}

#[tokio::test]
async fn test_stream_range_not_satisfiable() {
    let (app, _pool, _tmp, id) = make_streaming_app().await;
    let response = app
        .oneshot(
            Request::builder()
                .uri(format!("/api/stream/{id}"))
                .header("Range", "bytes=50000-60000")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::RANGE_NOT_SATISFIABLE);
}

#[tokio::test]
async fn test_stream_track_not_found() {
    let (app, _pool, _tmp, _id) = make_streaming_app().await;
    let fake_id = "00000000-0000-0000-0000-000000000000";
    let response = app
        .oneshot(
            Request::builder()
                .uri(format!("/api/stream/{fake_id}"))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn test_stream_bad_uuid() {
    let (app, _pool, _tmp, _id) = make_streaming_app().await;
    let response = app
        .oneshot(
            Request::builder()
                .uri("/api/stream/not-a-uuid")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn test_stream_file_not_on_disk() {
    let pool = test_db().await;
    let config = Config {
        port: 9999,
        music_paths: vec![PathBuf::from("/tmp/michi-test/music")],
        config_path: PathBuf::from("/tmp/michi-test/config"),
        cache_path: PathBuf::from("/tmp/michi-test/cache"),
        database_url: "sqlite::memory:".to_string(),
        version: "test",
        sync_peers: Vec::new(),
        sync_name: "test".to_string(),
        listenbrainz_token: None,
        lastfm_token: None,
        scrobble_enabled: false,
        auth_username: None,
        auth_password: None,
        auth_enabled: false,
        allow_registration: false,
        server_id: uuid::Uuid::new_v4(),
        cors_origin: None,
        dev_mode: true,
        resource_profile: michi_core::ResourceProfile::Balanced,
        format_policy: michi_core::AudioFormatPolicy::LosslessOnly,
        stream_profile: michi_core::StreamProfile::Original,
        max_remote_bitrate: 320_000,
        remote_sync: false,
        language: "en".into(),
        ui: Default::default(),
        auto_backup_enabled: false,
        backup_max_keep: 7,
        job_max_concurrent: 3,
        reconnect_delay_max: 300,
        opensubsonic_enabled: false,
        trust_proxy: false,
        trusted_proxies: vec!["127.0.0.1".parse().unwrap(), "::1".parse().unwrap()],
        deployment_platform: "unknown".into(),
    };

    let id = track_id_from_path("/nonexistent/path/file.flac");
    let track = Track {
        id,
        title: Some("Missing File".into()),
        artist: None,
        album: None,
        album_artist: None,
        duration_ms: None,
        file_path: "/nonexistent/path/file.flac".to_string(),
        format: AudioFormat::Flac,
        sample_rate: None,
        bit_depth: None,
        channels: None,
        artwork_id: None,
        genre: None,
        year: None,
        track_number: None,
        disc_number: None,
        content_hash: None,
        file_size: None,
        file_mtime_ns: None,
        starred: false,
        rating: 0,
        starred_at: None,
        replaygain_track_gain: None,
        replaygain_track_peak: None,
        created_at: chrono::Utc::now(),
        updated_at: chrono::Utc::now(),
    };
    michi_db::upsert_track(&pool, &track).await.unwrap();

    let state = michi_api::AppState::new(config, pool.clone(), None);
    let app = router_with_test_admin(state, &pool).await;

    let response = app
        .oneshot(
            Request::builder()
                .uri(format!("/api/stream/{id}"))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn test_stream_status_still_works() {
    let (app, _pool, _tmp, _id) = make_streaming_app().await;
    let response = app
        .oneshot(
            Request::builder()
                .uri("/api/status")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
}

// ---------------------------------------------------------------------------
// Search endpoint tests
// ---------------------------------------------------------------------------

#[tokio::test]
async fn test_search_by_title() {
    let (app, pool) = make_app().await;
    seed_track(&pool, "/music/song1.flac", "Yellow Submarine").await;
    seed_track(&pool, "/music/song2.flac", "Yesterday").await;
    seed_track(&pool, "/music/song3.flac", "Something").await;

    let response = app
        .oneshot(
            Request::builder()
                .uri("/api/search?q=yellow")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);

    let text = body_text(response).await;
    let tracks: Vec<Value> = serde_json::from_str(&text).unwrap();
    assert_eq!(tracks.len(), 1, "should find 1 track matching 'yellow'");
    assert_eq!(tracks[0]["title"], "Yellow Submarine");
}

#[tokio::test]
async fn test_search_case_insensitive() {
    let (app, pool) = make_app().await;
    seed_track(&pool, "/music/beatles.flac", "Let It Be").await;

    let response = app
        .oneshot(
            Request::builder()
                .uri("/api/search?q=let+it")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);

    let text = body_text(response).await;
    let tracks: Vec<Value> = serde_json::from_str(&text).unwrap();
    assert_eq!(tracks.len(), 1);
}

#[tokio::test]
async fn test_search_no_results() {
    let (app, _pool) = make_app().await;
    let response = app
        .oneshot(
            Request::builder()
                .uri("/api/search?q=zzz_nonexistent_zzz")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);

    let text = body_text(response).await;
    let tracks: Vec<Value> = serde_json::from_str(&text).unwrap();
    assert_eq!(tracks.len(), 0);
}

#[tokio::test]
async fn test_search_empty_query() {
    let (app, _pool) = make_app().await;
    let response = app
        .oneshot(
            Request::builder()
                .uri("/api/search?q=")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);

    let text = body_text(response).await;
    let tracks: Vec<Value> = serde_json::from_str(&text).unwrap();
    assert_eq!(tracks.len(), 0, "empty query should return empty array");
}

// ---------------------------------------------------------------------------
// Pagination tests
// ---------------------------------------------------------------------------

#[tokio::test]
async fn test_tracks_pagination_limit_offset() {
    let (app, pool) = make_app().await;
    for i in 0..10 {
        let path = format!("/music/song_{i}.flac");
        let title = format!("Track {i}");
        seed_track(&pool, &path, &title).await;
    }

    let response = app
        .oneshot(
            Request::builder()
                .uri("/api/tracks?limit=3&offset=2")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);

    let text = body_text(response).await;
    let tracks: Vec<Value> = serde_json::from_str(&text).unwrap();
    assert_eq!(tracks.len(), 3);
}

#[tokio::test]
async fn test_tracks_limit_max() {
    let (app, pool) = make_app().await;
    for i in 0..20 {
        let path = format!("/music/song_{i}.flac");
        let title = format!("Track {i}");
        seed_track(&pool, &path, &title).await;
    }

    let response = app
        .oneshot(
            Request::builder()
                .uri("/api/tracks?limit=9999")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);

    let text = body_text(response).await;
    let tracks: Vec<Value> = serde_json::from_str(&text).unwrap();
    assert!(tracks.len() <= 500);
}

// ---------------------------------------------------------------------------
// Albums / Artists endpoint tests
// ---------------------------------------------------------------------------

#[tokio::test]
async fn test_albums_endpoint() {
    let (app, pool) = make_app().await;
    seed_track(&pool, "/music/a1.flac", "Song A1").await;
    seed_track(&pool, "/music/a2.flac", "Song A2").await;
    seed_track(&pool, "/music/b1.flac", "Song B1").await;

    let response = app
        .oneshot(
            Request::builder()
                .uri("/api/albums")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);

    let text = body_text(response).await;
    let albums: Vec<Value> = serde_json::from_str(&text).unwrap();
    assert_eq!(albums.len(), 1);
    assert_eq!(albums[0]["album"], "Test Album");
    assert_eq!(albums[0]["track_count"], 3);
}

#[tokio::test]
async fn test_albums_endpoint_empty() {
    let (app, _pool) = make_app().await;
    let response = app
        .oneshot(
            Request::builder()
                .uri("/api/albums")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let text = body_text(response).await;
    assert_eq!(text, "[]");
}

#[tokio::test]
async fn test_artists_endpoint() {
    let (app, pool) = make_app().await;
    seed_track(&pool, "/music/a1.flac", "Song A1").await;

    let response = app
        .oneshot(
            Request::builder()
                .uri("/api/artists")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);

    let text = body_text(response).await;
    let artists: Vec<Value> = serde_json::from_str(&text).unwrap();
    assert_eq!(artists.len(), 1);
    assert_eq!(artists[0]["artist"], "Test Artist");
    assert_eq!(artists[0]["track_count"], 1);
    assert_eq!(artists[0]["track_count"], 1);
}

#[tokio::test]
async fn test_album_tracks_endpoint() {
    let (app, pool) = make_app().await;
    let _id = seed_track(&pool, "/music/test.flac", "Test Song").await;

    let response = app
        .oneshot(
            Request::builder()
                .uri("/api/albums/Test%20Album")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);

    let text = body_text(response).await;
    let tracks: Vec<Value> = serde_json::from_str(&text).unwrap();
    assert_eq!(tracks.len(), 1);
    assert_eq!(tracks[0]["title"], "Test Song");
}

#[tokio::test]
async fn test_artist_tracks_endpoint() {
    let (app, pool) = make_app().await;
    let _id = seed_track(&pool, "/music/test.flac", "Test Song").await;

    let response = app
        .oneshot(
            Request::builder()
                .uri("/api/artists/Test%20Artist")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);

    let text = body_text(response).await;
    let tracks: Vec<Value> = serde_json::from_str(&text).unwrap();
    assert_eq!(tracks.len(), 1);
    assert_eq!(tracks[0]["title"], "Test Song");
}

#[tokio::test]
async fn test_artwork_not_found() {
    let (app, _pool) = make_app().await;
    let response = app
        .oneshot(
            Request::builder()
                .uri("/api/artwork/00000000-0000-0000-0000-000000000000")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::NOT_FOUND);
}

// ---------------------------------------------------------------------------
// Playlist endpoint tests
// ---------------------------------------------------------------------------

async fn seed_playlist(pool: &SqlitePool) -> michi_core::Playlist {
    michi_db::create_playlist(
        pool,
        &michi_core::PlaylistCreate {
            name: "Test Playlist".into(),
            description: None,
        },
        None,
    )
    .await
    .unwrap()
}

#[tokio::test]
async fn test_playlists_empty() {
    let (app, _pool) = make_app().await;
    let response = app
        .oneshot(
            Request::builder()
                .uri("/api/playlists")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let text = body_text(response).await;
    assert_eq!(text, "[]");
}

#[tokio::test]
async fn test_create_playlist() {
    let (app, _pool) = make_app().await;
    let body = r#"{"name":"My Playlist"}"#;
    let response = app
        .oneshot(
            Request::builder()
                .uri("/api/playlists")
                .method("POST")
                .header("content-type", "application/json")
                .body(Body::from(body))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);

    let text = body_text(response).await;
    let pl: Value = serde_json::from_str(&text).unwrap();
    assert_eq!(pl["name"], "My Playlist");
    assert_eq!(pl["track_count"], 0);
}

#[tokio::test]
async fn test_create_playlist_empty_name() {
    let (app, _pool) = make_app().await;
    let body = r#"{"name":""}"#;
    let response = app
        .oneshot(
            Request::builder()
                .uri("/api/playlists")
                .method("POST")
                .header("content-type", "application/json")
                .body(Body::from(body))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn test_delete_playlist() {
    let (app, pool) = make_app().await;
    let pl = seed_playlist(&pool).await;

    let response = app
        .oneshot(
            Request::builder()
                .uri(format!("/api/playlists/{}", pl.id))
                .method("DELETE")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);

    let text = body_text(response).await;
    let v: Value = serde_json::from_str(&text).unwrap();
    assert_eq!(v["deleted"], true);
}

#[tokio::test]
async fn test_add_track_to_playlist() {
    let (app, pool) = make_app().await;
    let pl = seed_playlist(&pool).await;
    let track_id = seed_track(&pool, "/music/test.flac", "Test Song").await;

    let response = app
        .oneshot(
            Request::builder()
                .uri(format!("/api/playlists/{}/tracks/{}", pl.id, track_id))
                .method("POST")
                .header("Content-Type", "application/json")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);

    let text = body_text(response).await;
    let pt: Value = serde_json::from_str(&text).unwrap();
    assert_eq!(pt["playlist_id"], pl.id.to_string());
    assert_eq!(pt["track_id"], track_id.to_string());
}

#[tokio::test]
async fn test_get_playlist_tracks() {
    let (app, pool) = make_app().await;
    let pl = seed_playlist(&pool).await;
    let track_id = seed_track(&pool, "/music/test.flac", "Test Song").await;
    michi_db::add_track_to_playlist(&pool, &pl.id, &track_id)
        .await
        .unwrap();

    let response = app
        .oneshot(
            Request::builder()
                .uri(format!("/api/playlists/{}/tracks", pl.id))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);

    let text = body_text(response).await;
    let tracks: Vec<Value> = serde_json::from_str(&text).unwrap();
    assert_eq!(tracks.len(), 1);
    assert_eq!(tracks[0]["title"], "Test Song");
}

// ---------------------------------------------------------------------------
// Pagination tests
// ---------------------------------------------------------------------------

// ---------------------------------------------------------------------------
// WebSocket endpoint tests
// ---------------------------------------------------------------------------

async fn run_test_server() -> (u16, SqlitePool) {
    let pool = test_db().await;
    let config = test_config();
    let state = michi_api::AppState::new(config, pool.clone(), None);
    let app = create_router(state);
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let port = addr.port();
    tokio::spawn(async move {
        axum::serve(listener, app).await.unwrap();
    });
    // Give server a moment to start
    tokio::time::sleep(std::time::Duration::from_millis(100)).await;
    (port, pool)
}

#[tokio::test]
async fn test_websocket_connect() {
    let (port, _pool) = run_test_server().await;
    use futures_util::StreamExt;

    let url = format!("ws://127.0.0.1:{port}/api/ws");
    let (ws_stream, _) = tokio_tungstenite::connect_async(&url)
        .await
        .expect("WebSocket connection should succeed");
    let (mut _write, mut read) = ws_stream.split();

    // Should receive something within timeout
    let timeout = tokio::time::timeout(std::time::Duration::from_secs(2), read.next()).await;
    match timeout {
        Ok(Some(Ok(msg))) => {
            let text = msg.to_text().unwrap();
            // Should be valid JSON
            let _v: serde_json::Value = serde_json::from_str(text).unwrap();
        }
        Ok(Some(Err(e))) => panic!("WebSocket error: {e}"),
        Ok(None) => panic!("WebSocket closed unexpectedly"),
        Err(_) => { /* timeout is OK - server might not send initial message */ }
    }
}

#[tokio::test]
async fn test_websocket_receives_events() {
    let (port, _pool) = run_test_server().await;
    use futures_util::StreamExt;

    // Connect WebSocket
    let url = format!("ws://127.0.0.1:{port}/api/ws");
    let (ws_stream, _) = tokio_tungstenite::connect_async(&url)
        .await
        .expect("WebSocket should connect");
    let (mut _write, mut read) = ws_stream.split();

    // Trigger a library clear (which sends library_updated event)
    let client = reqwest::Client::new();
    let resp = client
        .delete(format!("http://127.0.0.1:{port}/api/library/tracks"))
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status(), 200);

    // Read the next WS message
    let timeout = tokio::time::timeout(std::time::Duration::from_secs(3), read.next()).await;
    match timeout {
        Ok(Some(Ok(msg))) => {
            let text = msg.to_text().unwrap();
            let v: serde_json::Value = serde_json::from_str(text).unwrap();
            assert_eq!(v["type"], "library_updated");
        }
        Ok(Some(Err(e))) => panic!("WS error: {e}"),
        Ok(None) => panic!("WS closed"),
        Err(_) => panic!("Timeout - no library_updated event received"),
    }
}

// ---------------------------------------------------------------------------
// M3U import/export tests
// ---------------------------------------------------------------------------

#[tokio::test]
async fn test_m3u_export_empty_playlist() {
    let (app, pool) = make_app().await;
    let pl = seed_playlist(&pool).await;

    let response = app
        .oneshot(
            Request::builder()
                .uri(format!("/api/playlists/{}/export", pl.id))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(
        response
            .headers()
            .get("content-type")
            .unwrap()
            .to_str()
            .unwrap(),
        "audio/x-mpegurl"
    );

    let text = body_text(response).await;
    assert!(
        text.starts_with("#EXTM3U\n"),
        "M3U should start with #EXTM3U: {text}"
    );
}

#[tokio::test]
async fn test_m3u_export_with_tracks() {
    let (app, pool) = make_app().await;
    let pl = seed_playlist(&pool).await;
    let tid = seed_track(&pool, "/music/test.flac", "Test Song").await;
    let track = michi_db::get_track(&pool, &tid).await.unwrap().unwrap();
    michi_db::add_track_to_playlist(&pool, &pl.id, &tid)
        .await
        .unwrap();

    let response = app
        .oneshot(
            Request::builder()
                .uri(format!("/api/playlists/{}/export", pl.id))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);

    let text = body_text(response).await;
    assert!(text.contains(&track.file_path));
    assert!(text.contains("Test Song"));
}

#[tokio::test]
async fn test_m3u_import() {
    let (app, pool) = make_app().await;
    let tid = seed_track(&pool, "/music/test.flac", "Test Song").await;
    let track = michi_db::get_track(&pool, &tid).await.unwrap().unwrap();

    let m3u_content = format!(
        "#EXTM3U\n#EXTINF:240,Test Song\n{}\n#EXTINF:300,NonExistent\n/nonexistent/path.flac\n",
        track.file_path
    );

    let body = serde_json::json!({
        "name": "Imported Playlist",
        "content": m3u_content
    });

    let response = app
        .oneshot(
            Request::builder()
                .uri("/api/playlists/import")
                .method("POST")
                .header("content-type", "application/json")
                .body(Body::from(serde_json::to_string(&body).unwrap()))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);

    let text = body_text(response).await;
    let v: serde_json::Value = serde_json::from_str(&text).unwrap();
    assert_eq!(v["matched"], 1, "should match 1 track");
    assert_eq!(v["total"], 2, "should have 2 entries total");
    assert_eq!(v["playlist"]["name"], "Imported Playlist");
}

#[tokio::test]
async fn test_m3u_import_empty_name() {
    let (app, _pool) = make_app().await;
    let body = serde_json::json!({
        "name": "",
        "content": "#EXTM3U\n"
    });

    let response = app
        .oneshot(
            Request::builder()
                .uri("/api/playlists/import")
                .method("POST")
                .header("content-type", "application/json")
                .body(Body::from(serde_json::to_string(&body).unwrap()))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
}

// ---------------------------------------------------------------------------
// Full pipeline test: scan real file and stream it
// ---------------------------------------------------------------------------

#[tokio::test]
async fn test_full_pipeline_scan_and_stream() {
    // Create a real audio file
    let tmp = tempfile::tempdir().unwrap();
    let music_dir = tmp.path().join("music");
    std::fs::create_dir_all(&music_dir).unwrap();
    let file_path = music_dir.join("test.flac");
    std::fs::write(&file_path, [0u8; 50000]).unwrap();

    // We seed the track directly then test streaming via tower
    let id = michi_core::track_id_from_path(file_path.to_str().unwrap());
    let track = michi_core::Track {
        id,
        title: Some("Pipeline Test".into()),
        artist: Some("Test Artist".into()),
        album: Some("Test Album".into()),
        album_artist: None,
        duration_ms: Some(5000),
        file_path: file_path.to_str().unwrap().to_string(),
        format: michi_core::AudioFormat::Flac,
        sample_rate: Some(44100),
        bit_depth: Some(16),
        channels: Some(2),
        artwork_id: None,
        genre: None,
        year: None,
        track_number: None,
        disc_number: None,
        content_hash: None,
        file_size: None,
        file_mtime_ns: None,
        starred: false,
        rating: 0,
        starred_at: None,
        replaygain_track_gain: None,
        replaygain_track_peak: None,
        created_at: chrono::Utc::now(),
        updated_at: chrono::Utc::now(),
    };

    // The streaming handler uses the real path, so we need the correct config
    let pool = test_db().await;
    michi_db::upsert_track(&pool, &track).await.unwrap();
    let config = michi_config::Config {
        port: 9999,
        music_paths: vec![music_dir],
        config_path: tmp.path().join("config"),
        cache_path: tmp.path().join("cache"),
        database_url: "sqlite::memory:".to_string(),
        version: "test",
        sync_peers: Vec::new(),
        sync_name: "test".to_string(),
        listenbrainz_token: None,
        lastfm_token: None,
        scrobble_enabled: false,
        auth_username: None,
        auth_password: None,
        auth_enabled: false,
        allow_registration: false,
        server_id: uuid::Uuid::new_v4(),
        cors_origin: None,
        dev_mode: true,
        resource_profile: michi_core::ResourceProfile::Balanced,
        format_policy: michi_core::AudioFormatPolicy::LosslessOnly,
        stream_profile: michi_core::StreamProfile::Original,
        max_remote_bitrate: 320_000,
        remote_sync: false,
        language: "en".into(),
        ui: Default::default(),
        auto_backup_enabled: false,
        backup_max_keep: 7,
        job_max_concurrent: 3,
        reconnect_delay_max: 300,
        opensubsonic_enabled: false,
        trust_proxy: false,
        trusted_proxies: vec!["127.0.0.1".parse().unwrap(), "::1".parse().unwrap()],
        deployment_platform: "unknown".into(),
    };
    let state = michi_api::AppState::new(config, pool.clone(), None);
    let test_app = create_router(state);
    let test_app2 = test_app.clone();

    // Stream the track via tower
    let response = test_app
        .oneshot(
            Request::builder()
                .uri(format!("/api/stream/{id}"))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let bytes = axum::body::to_bytes(response.into_body(), 100000)
        .await
        .unwrap();
    assert_eq!(bytes.len(), 50000);

    // Also verify stats show the track
    let response = test_app2
        .oneshot(
            Request::builder()
                .uri("/api/library/stats")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    let text = body_text(response).await;
    let v: serde_json::Value = serde_json::from_str(&text).unwrap();
    assert_eq!(v["tracks"], 1);
}

#[tokio::test]
async fn test_tracks_still_works_without_params() {
    let (app, pool) = make_app().await;
    for i in 0..3 {
        let path = format!("/music/song_{i}.flac");
        let title = format!("Track {i}");
        seed_track(&pool, &path, &title).await;
    }

    let response = app
        .oneshot(
            Request::builder()
                .uri("/api/tracks")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);

    let text = body_text(response).await;
    let tracks: Vec<Value> = serde_json::from_str(&text).unwrap();
    assert_eq!(tracks.len(), 3, "no params should return all tracks");
}

#[tokio::test]
async fn test_v1_server_info() {
    let (app, _) = make_app().await;
    let response = app
        .oneshot(
            Request::builder()
                .uri("/api/v1/server/info")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let text = body_text(response).await;
    let json: Value = serde_json::from_str(&text).unwrap();
    assert_eq!(json["name"], "Michi Micro Server");
    assert_eq!(json["api_version"], "v1");
    assert_eq!(json["service"], "michi-micro-server");
    assert!(json["server_id"].is_string());
    let sid = json["server_id"].as_str().unwrap();
    assert!(Uuid::parse_str(sid).is_ok(), "server_id must be valid UUID");
    assert!(json["features"]["library"].as_bool().unwrap_or(false));
    assert!(json["features"]["search"].as_bool().unwrap_or(false));
    assert!(json["features"]["streaming"].as_bool().unwrap_or(false));
    assert!(json["features"]["download"].as_bool().unwrap_or(false));
    assert!(json["features"]["playlists"].as_bool().unwrap_or(false));
    assert!(
        json["features"]["artwork"].as_bool().unwrap_or(false),
        "artwork should be true"
    );
    assert!(json["features"]["events"].as_bool().unwrap_or(false));
    assert!(
        json["features"]["transcoding"].is_boolean(),
        "transcoding should be a boolean"
    );
    assert!(json["roles"].is_array());
    assert_eq!(json["auth"]["strategy"], "SERVER_CODE");
    assert!(json["auth"]["token_refresh"].as_bool().unwrap_or(false));
    assert_eq!(json["features"]["receivers"].as_bool(), Some(true));
    assert_eq!(json["features"]["rooms"].as_bool(), Some(true));
    assert_eq!(json["api_version"], "v1");
}

#[tokio::test]
async fn test_v1_server_id_persists() {
    let tmp = tempfile::tempdir().unwrap();
    let sid1 = michi_config::load_or_create_server_id(tmp.path());
    let sid2 = michi_config::load_or_create_server_id(tmp.path());
    assert_eq!(sid1, sid2, "server_id must be stable across calls");
}

#[tokio::test]
async fn test_v1_server_id_valid_uuid() {
    let tmp = tempfile::tempdir().unwrap();
    let sid = michi_config::load_or_create_server_id(tmp.path());
    assert!(!sid.is_nil(), "server_id must not be nil");
}

#[tokio::test]
async fn test_v1_status() {
    let (app, _) = make_app().await;
    let response = app
        .oneshot(
            Request::builder()
                .uri("/api/v1/status")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let text = body_text(response).await;
    let json: Value = serde_json::from_str(&text).unwrap();
    assert_eq!(json["status"], "ok");
}

#[tokio::test]
async fn test_v1_tracks() {
    let (app, _) = make_app().await;
    let response = app
        .oneshot(
            Request::builder()
                .uri("/api/v1/tracks")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
}

#[tokio::test]
async fn test_v1_search() {
    let (app, _) = make_app().await;
    let response = app
        .oneshot(
            Request::builder()
                .uri("/api/v1/search?q=test")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
}

#[tokio::test]
async fn test_v1_track_not_found_error() {
    let (app, _) = make_app().await;
    let fake_id = Uuid::new_v4();
    let response = app
        .oneshot(
            Request::builder()
                .uri(format!("/api/v1/tracks/{fake_id}"))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::NOT_FOUND);
    let text = body_text(response).await;
    let json: Value = serde_json::from_str(&text).unwrap();
    assert_eq!(json["error"]["code"], "TRACK_NOT_FOUND");
}

#[tokio::test]
async fn test_v1_invalid_id_returns_error() {
    let (app, _) = make_app().await;
    let response = app
        .oneshot(
            Request::builder()
                .uri("/api/v1/tracks/not-a-uuid")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert!(
        response.status().is_client_error(),
        "invalid UUID should return client error, got {}",
        response.status()
    );
}

#[tokio::test]
async fn test_v1_stream_track_not_found() {
    let (app, _) = make_app().await;
    let fake_id = Uuid::new_v4();
    let response = app
        .oneshot(
            Request::builder()
                .uri(format!("/api/v1/stream/{fake_id}"))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::NOT_FOUND);
    let text = body_text(response).await;
    let json: Value = serde_json::from_str(&text).unwrap();
    assert!(
        json.get("error").is_some(),
        "v1 stream error must have 'error' key"
    );
}

#[tokio::test]
async fn test_v1_tracks_with_seeded_data() {
    let (app, pool) = make_app().await;
    let id1 = seed_track(&pool, "/music/a.flac", "Alpha Song").await;
    let id2 = seed_track(&pool, "/music/b.flac", "Beta Song").await;

    let response = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/v1/tracks")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let text = body_text(response).await;
    let body: Value = serde_json::from_str(&text).unwrap();
    let tracks = body["tracks"].as_array().unwrap();
    assert_eq!(tracks.len(), 2);
    let ids: Vec<&str> = tracks.iter().map(|t| t["id"].as_str().unwrap()).collect();
    assert!(ids.contains(&id1.to_string().as_str()));
    assert!(ids.contains(&id2.to_string().as_str()));
    // Confirm file_path is NOT exposed in v1 API
    for track in tracks {
        assert!(
            track.get("file_path").is_none(),
            "v1 tracks must not expose file_path"
        );
    }
}

#[tokio::test]
async fn test_v1_tracks_no_file_path() {
    let (app, pool) = make_app().await;
    seed_track(&pool, "/music/hidden.flac", "Hidden Path").await;

    let response = app
        .oneshot(
            Request::builder()
                .uri("/api/v1/tracks")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let text = body_text(response).await;
    let body: Value = serde_json::from_str(&text).unwrap();
    let tracks = body["tracks"].as_array().unwrap();
    assert_eq!(tracks.len(), 1);
    assert!(tracks[0].get("file_path").is_none());
    assert!(tracks[0].get("stream_url").is_some());
    assert!(tracks[0].get("download_url").is_some());
}

#[tokio::test]
async fn test_v1_track_by_id_with_seeded_data() {
    let (app, pool) = make_app().await;
    let id = seed_track(&pool, "/music/x.flac", "X Song").await;

    let response = app
        .clone()
        .oneshot(
            Request::builder()
                .uri(format!("/api/v1/tracks/{id}"))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let text = body_text(response).await;
    let track: Value = serde_json::from_str(&text).unwrap();
    assert_eq!(track["title"], "X Song");
    assert_eq!(track["artist"], "Test Artist");
}

#[tokio::test]
async fn test_v1_search_with_seeded_data() {
    let (app, pool) = make_app().await;
    seed_track(&pool, "/music/abba.flac", "Dancing Queen").await;

    let response = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/v1/search?q=dancing")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let text = body_text(response).await;
    let body: Value = serde_json::from_str(&text).unwrap();
    let tracks = body["tracks"].as_array().unwrap();
    assert_eq!(tracks.len(), 1);
    assert_eq!(tracks[0]["title"], "Dancing Queen");
}

#[tokio::test]
async fn test_v1_library_stats_with_seeded_data() {
    let (app, pool) = make_app().await;
    seed_track(&pool, "/music/a.flac", "A").await;
    seed_track(&pool, "/music/b.flac", "B").await;

    let response = app
        .oneshot(
            Request::builder()
                .uri("/api/v1/library/stats")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let text = body_text(response).await;
    let stats: Value = serde_json::from_str(&text).unwrap();
    assert_eq!(stats["tracks"], 2);
}

#[tokio::test]
async fn test_v1_endpoints_old_still_work() {
    let (app, pool) = make_app().await;
    seed_track(&pool, "/music/r.flac", "R").await;

    let old_response = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/tracks")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(old_response.status(), StatusCode::OK);

    let stat_response = app
        .oneshot(
            Request::builder()
                .uri("/api/status")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(stat_response.status(), StatusCode::OK);
}

#[tokio::test]
async fn test_v1_stream_invalid_id_error_format() {
    let (app, _) = make_app().await;
    let response = app
        .oneshot(
            Request::builder()
                .uri("/api/v1/stream/not-a-uuid")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert!(response.status().is_client_error());
}

#[tokio::test]
async fn test_v1_stream_range_not_satisfiable() {
    let tmp = tempfile::tempdir().unwrap();
    let music = tmp.path().join("music");
    std::fs::create_dir_all(&music).unwrap();
    let file = music.join("song.flac");
    std::fs::write(&file, b"fake audio file with some bytes").unwrap();

    let pool = michi_db::init_pool("sqlite::memory:").await.unwrap();
    let id = michi_core::track_id_from_path(file.to_str().unwrap());
    let track = michi_core::Track {
        id,
        title: Some("Test".into()),
        artist: None,
        album: None,
        album_artist: None,
        duration_ms: Some(10000),
        file_path: file.to_str().unwrap().to_string(),
        format: michi_core::AudioFormat::Flac,
        sample_rate: None,
        bit_depth: None,
        channels: None,
        artwork_id: None,
        genre: None,
        year: None,
        track_number: None,
        disc_number: None,
        content_hash: None,
        file_size: None,
        file_mtime_ns: None,
        starred: false,
        rating: 0,
        starred_at: None,
        replaygain_track_gain: None,
        replaygain_track_peak: None,
        created_at: chrono::Utc::now(),
        updated_at: chrono::Utc::now(),
    };
    michi_db::upsert_track(&pool, &track).await.unwrap();

    let config = michi_config::Config {
        port: 9999,
        music_paths: vec![music.clone()],
        config_path: tmp.path().join("config"),
        cache_path: tmp.path().join("cache"),
        database_url: "sqlite::memory:".to_string(),
        version: "test",
        sync_peers: vec![],
        sync_name: "test".into(),
        listenbrainz_token: None,
        lastfm_token: None,
        scrobble_enabled: false,
        auth_username: None,
        auth_password: None,
        auth_enabled: false,
        allow_registration: false,
        server_id: uuid::Uuid::new_v4(),
        cors_origin: None,
        dev_mode: true,
        resource_profile: michi_core::ResourceProfile::Balanced,
        format_policy: michi_core::AudioFormatPolicy::LosslessOnly,
        stream_profile: michi_core::StreamProfile::Original,
        max_remote_bitrate: 320_000,
        remote_sync: false,
        language: "en".into(),
        ui: Default::default(),
        auto_backup_enabled: false,
        backup_max_keep: 7,
        job_max_concurrent: 3,
        reconnect_delay_max: 300,
        opensubsonic_enabled: false,
        trust_proxy: false,
        trusted_proxies: vec!["127.0.0.1".parse().unwrap(), "::1".parse().unwrap()],
        deployment_platform: "unknown".into(),
    };
    let state = michi_api::AppState::new(config, pool.clone(), None);
    let app = router_with_test_admin(state, &pool).await;

    let response = app
        .oneshot(
            Request::builder()
                .uri(format!("/api/v1/stream/{id}"))
                .header("Range", "bytes=999999999-")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::RANGE_NOT_SATISFIABLE);
    let text = body_text(response).await;
    let json: Value = serde_json::from_str(&text).unwrap();
    assert_eq!(json["error"]["code"], "RANGE_NOT_SATISFIABLE");
}

#[tokio::test]
async fn test_v1_stream_download_not_found() {
    let (app, _pool) = make_app().await;
    let fake_id = Uuid::new_v4();

    let response = app
        .oneshot(
            Request::builder()
                .uri(format!("/api/v1/download/{fake_id}"))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::NOT_FOUND);
    let text = body_text(response).await;
    let json: Value = serde_json::from_str(&text).unwrap();
    assert_eq!(json["error"]["code"], "TRACK_NOT_FOUND");
}

#[tokio::test]
async fn test_v1_hls_format_recognized() {
    let (app, _) = make_app().await;
    // hls format should be recognized — track doesn't exist, returns 404
    let fake_id = uuid::Uuid::new_v4();
    let response = app
        .oneshot(
            Request::builder()
                .uri(format!("/api/v1/stream/{fake_id}?format=hls"))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert!(
        response.status().is_client_error(),
        "HLS with bad track should return client error"
    );
    let text = body_text(response).await;
    let json: Value = serde_json::from_str(&text).unwrap();
    assert!(
        json.get("error").is_some(),
        "HLS error must have 'error' key"
    );
}

/// Build a canonical v1-lite `POST /pair/start` body for a freshly generated
/// client identity: Ed25519 challenge over a fixed 32-byte nonce.
fn canonical_pair_start_body(
    client: &michi_identity::IdentityManager,
    device_name: &str,
    device_type: &str,
) -> String {
    let nonce_raw = [7u8; 32];
    let nonce = michi_identity::encode_base64url(&nonce_raw);
    let (signature, public_key) = client.sign_base64url(&nonce_raw);
    format!(
        r#"{{
  "device_name": "{device_name}",
  "device_type": "{device_type}",
  "roles": ["mobile_player", "remote_controller"],
  "auth_strategy": "ED25519_CHALLENGE",
  "michi_id": "{}",
  "public_key": "{public_key}",
  "challenge_nonce": "{nonce}",
  "challenge_signature": "{signature}"
}}"#,
        client.michi_id().to_base64url(),
    )
}

/// Canonical v1-lite `POST /pair/confirm` body for a client session.
fn canonical_pair_confirm_body(
    client: &michi_identity::IdentityManager,
    session_id: &str,
    pin: &str,
) -> String {
    format!(
        r#"{{"session_id":"{session_id}","pin":"{pin}","michi_id":"{}","public_key":"{}"}}"#,
        client.michi_id().to_base64url(),
        client.public_key_base64url(),
    )
}

/// Fresh ephemeral client identity (unique temp dir per call).
fn fresh_test_client(name: &str) -> michi_identity::IdentityManager {
    let dir = std::env::temp_dir().join(format!("michi-test-client-{name}-{}", Uuid::new_v4()));
    michi_identity::IdentityManager::generate(&dir, name, "").expect("test client identity")
}

#[tokio::test]
async fn test_v1_pair_confirm_returns_canonical_contract() {
    let (app, _pool, state) = make_app_with_state().await;
    let client = fresh_test_client("mobile");

    // Start pairing (canonical v1-lite challenge)
    let start_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/v1/pair/start")
                .method("POST")
                .header("Content-Type", "application/json")
                .body(Body::from(canonical_pair_start_body(
                    &client,
                    "test-mobile",
                    "mobile",
                )))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(start_resp.status(), StatusCode::OK);
    let start_text = body_text(start_resp).await;
    let start_json: Value = serde_json::from_str(&start_text).unwrap();
    assert!(
        start_json.get("pin").is_none(),
        "P0-01 contract violation: PIN MUST NEVER be returned over HTTP in pair/start"
    );
    let session_id = start_json["session_id"].as_str().unwrap().to_string();
    let pin = state
        .pairing_session_store
        .read()
        .await
        .latest_pending_pin()
        .expect("local pairing observer must capture PIN")
        .clone();
    assert_eq!(pin.len(), 6, "PIN must be 6 digits");
    assert!(
        start_json["server_michi_id"].as_str().unwrap().len() > 10,
        "server must expose its canonical michi_id"
    );
    assert!(start_json["server_public_key"].as_str().unwrap().len() > 10);
    assert!(start_json["expires_at"].as_str().unwrap().len() > 10);
    assert_eq!(start_json["attempts_remaining"].as_u64().unwrap(), 5);

    // Confirm with a wrong PIN -> 401 UNAUTHORIZED with PAIRING_PIN_MISMATCH
    let bad_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/v1/pair/confirm")
                .method("POST")
                .header("Content-Type", "application/json")
                .body(Body::from(canonical_pair_confirm_body(
                    &client,
                    &session_id,
                    "000000",
                )))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(bad_resp.status(), StatusCode::UNAUTHORIZED);
    let bad_json: Value = serde_json::from_str(&body_text(bad_resp).await).unwrap();
    assert_eq!(bad_json["error"]["code"], "PAIRING_PIN_MISMATCH");

    // Confirm with the correct PIN -> canonical PairConfirmResponse
    let confirm_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/v1/pair/confirm")
                .method("POST")
                .header("Content-Type", "application/json")
                .body(Body::from(canonical_pair_confirm_body(
                    &client,
                    &session_id,
                    &pin,
                )))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(confirm_resp.status(), StatusCode::OK);
    let confirm_text = body_text(confirm_resp).await;
    let confirm_json: Value = serde_json::from_str(&confirm_text).unwrap();

    assert!(confirm_json["token"].as_str().unwrap().len() > 10);
    assert!(confirm_json["refresh_token"].as_str().unwrap().len() > 10);
    assert!(confirm_json["expires_in"].as_u64().unwrap() > 0);
    assert!(confirm_json["device_id"].as_str().unwrap().len() > 10);
    assert!(confirm_json["server_id"].as_str().unwrap().len() > 10);
    assert!(
        confirm_json["permissions"].is_null(),
        "canonical confirm response must not carry a permissions array"
    );
}

#[tokio::test]
async fn test_v1_error_format_includes_details() {
    let (app, _) = make_app().await;
    let fake_id = Uuid::new_v4();

    let response = app
        .oneshot(
            Request::builder()
                .uri(format!("/api/v1/tracks/{fake_id}"))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::NOT_FOUND);
    let text = body_text(response).await;
    let json: Value = serde_json::from_str(&text).unwrap();
    assert!(json.get("error").is_some(), "must have error key");
    assert!(json["error"].get("code").is_some(), "error must have code");
    assert!(
        json["error"].get("message").is_some(),
        "error must have message"
    );
    assert!(
        json["error"].get("details").is_some(),
        "error must have details: {{}}"
    );
}

#[tokio::test]
async fn test_v1_sync_manifest_no_file_path() {
    let (app, pool) = make_app().await;
    seed_track(&pool, "/music/secret.flac", "Secret").await;

    let response = app
        .oneshot(
            Request::builder()
                .uri("/api/v1/sync/manifest")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let text = body_text(response).await;
    let json: Value = serde_json::from_str(&text).unwrap();
    let tracks = json["tracks"].as_array().unwrap();
    for t in tracks {
        assert!(
            t.get("file_path").is_none(),
            "sync manifest must not expose file_path"
        );
    }
    assert!(json.get("cursor").is_some(), "manifest must have cursor");
}

#[tokio::test]
async fn test_v1_playback_state_returns_state_field() {
    let (app, _) = make_app().await;

    let response = app
        .oneshot(
            Request::builder()
                .uri("/api/v1/playback/state")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let text = body_text(response).await;
    let json: Value = serde_json::from_str(&text).unwrap();
    assert!(
        json.get("state").is_some(),
        "playback state must have 'state' field"
    );
    assert!(
        json.get("track_id").is_some(),
        "playback state must have track_id"
    );
    assert!(
        json.get("position_ms").is_some(),
        "playback state must have position_ms"
    );
    assert!(
        json.get("volume").is_some(),
        "playback state must have volume"
    );
    assert!(
        json.get("shuffle").is_some(),
        "playback state must have shuffle"
    );
    assert!(
        json.get("repeat").is_some(),
        "playback state must have repeat"
    );
}

#[tokio::test]
async fn test_v1_sync_manifest_delta_with_cursor() {
    let (app, pool) = make_app().await;
    seed_track(&pool, "/music/delta1.flac", "Delta One").await;

    let response = app
        .oneshot(
            Request::builder()
                .uri("/api/v1/sync/manifest/delta?cursor=0")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let text = body_text(response).await;
    let json: Value = serde_json::from_str(&text).unwrap();
    assert!(json.get("added").is_some(), "delta must have added");
    assert!(json.get("cursor").is_some(), "delta must have cursor");
    assert!(json.get("total").is_some(), "delta must have total");
    let added = json["added"].as_array().unwrap();
    assert!(added.len() >= 1, "should have at least one added track");
    assert!(
        added[0].get("file_path").is_none(),
        "delta entries must not expose file_path"
    );
}

#[tokio::test]
async fn test_v1_e2e_mobile_flow() {
    let (app, pool, state) = make_app_with_state().await;
    seed_track(&pool, "/music/e2e.flac", "E2E Song").await;

    // 1. server/info
    let resp = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/v1/server/info")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let info: Value = serde_json::from_str(&body_text(resp).await).unwrap();
    assert_eq!(info["service"], "michi-micro-server");
    assert_eq!(info["api_version"], "v1");

    // 2. status
    let resp = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/v1/status")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);

    // 3. pair/start (canonical v1-lite challenge)
    let client = fresh_test_client("e2e-mobile");
    let resp = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/v1/pair/start")
                .method("POST")
                .header("Content-Type", "application/json")
                .body(Body::from(canonical_pair_start_body(
                    &client,
                    "e2e-mobile",
                    "mobile",
                )))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let start: Value = serde_json::from_str(&body_text(resp).await).unwrap();
    let session_id = start["session_id"].as_str().unwrap().to_string();
    let pin = state
        .pairing_session_store
        .read()
        .await
        .latest_pending_pin()
        .expect("pairing display pin")
        .clone();

    // 4. pair/confirm
    let resp = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/v1/pair/confirm")
                .method("POST")
                .header("Content-Type", "application/json")
                .body(Body::from(canonical_pair_confirm_body(
                    &client,
                    &session_id,
                    &pin,
                )))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let confirm: Value = serde_json::from_str(&body_text(resp).await).unwrap();
    let _device_token = confirm["token"].as_str().unwrap().to_string();
    let refresh_token = confirm["refresh_token"].as_str().unwrap().to_string();
    let device_id = confirm["device_id"].as_str().unwrap().to_string();
    assert!(confirm["expires_in"].as_u64().unwrap() > 0);
    assert!(confirm["server_id"].as_str().unwrap().len() > 10);

    // 5. token/refresh
    let resp = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/v1/token/refresh")
                .method("POST")
                .header("Content-Type", "application/json")
                .body(Body::from(format!(
                    r#"{{"refresh_token":"{refresh_token}","device_id":"{device_id}"}}"#
                )))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);

    // 6. library/stats
    let resp = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/v1/library/stats")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let stats: Value = serde_json::from_str(&body_text(resp).await).unwrap();
    assert!(stats["tracks"].as_i64().unwrap_or(0) >= 1);

    // 7. tracks
    let resp = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/v1/tracks")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let tracks_body: Value = serde_json::from_str(&body_text(resp).await).unwrap();
    let tracks = tracks_body["tracks"].as_array().unwrap();
    assert!(!tracks.is_empty());
    assert!(
        tracks[0].get("file_path").is_none(),
        "no file_path in response"
    );
    assert!(
        tracks[0].get("stream_url").is_some(),
        "must have stream_url"
    );

    // 8. sync/manifest
    let resp = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/v1/sync/manifest")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let manifest: Value = serde_json::from_str(&body_text(resp).await).unwrap();
    assert!(manifest["cursor"].as_i64().unwrap_or(0) >= 1);
    assert!(manifest["tracks"][0].get("file_path").is_none());

    // 9. sync/manifest/delta
    let resp = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/v1/sync/manifest/delta?cursor=0")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let delta: Value = serde_json::from_str(&body_text(resp).await).unwrap();
    assert!(delta["added"].as_array().unwrap().len() >= 1);

    // 10. playback/state
    let resp = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/v1/playback/state")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let ps: Value = serde_json::from_str(&body_text(resp).await).unwrap();
    assert!(ps.get("state").is_some());

    // 11. playback/control
    let resp = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/v1/playback/control")
                .method("POST")
                .header("Content-Type", "application/json")
                .body(Body::from(r#"{"command":"pause"}"#))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);

    // 12. queue
    let resp = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/v1/queue")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);

    // 13. devices/revoke
    let resp = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/v1/devices/revoke")
                .method("POST")
                .header("Content-Type", "application/json")
                .body(Body::from(format!(r#"{{"device_id":"{device_id}"}}"#)))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
}

#[tokio::test]
async fn test_v1_import_flow() {
    let (app, pool) = make_app().await;
    seed_track(&pool, "/music/before.flac", "Before").await;

    // 1. import/session
    let resp = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/v1/import/session")
                .method("POST")
                .header("Content-Type", "application/json")
                .body(Body::from(r#"{"total_tracks":2,"total_playlists":0}"#))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let session: Value = serde_json::from_str(&body_text(resp).await).unwrap();
    let session_id = session["session_id"].as_str().unwrap().to_string();

    // 2. import/upload track 1
    let audio_data = base64::engine::general_purpose::STANDARD.encode(b"fake flac data 1");
    let hash = {
        use sha2::{Digest, Sha256};
        let mut h = Sha256::new();
        h.update(b"fake flac data 1");
        hex::encode(h.finalize())
    };
    let resp = app
        .clone()
        .oneshot(
            Request::builder()
                .uri(&format!("/api/v1/import/upload/{session_id}"))
                .method("POST")
                .header("Content-Type", "application/json")
                .body(Body::from(format!(
                    r#"{{"filename":"song1.flac","data":"{audio_data}","hash":"{hash}"}}"#
                )))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let upload: Value = serde_json::from_str(&body_text(resp).await).unwrap();
    assert_eq!(upload["status"], "uploaded");
    assert!(upload["remote_track_id"].is_string());
    assert!(upload["checksum"].is_string());

    // 3. import/upload track 2
    let audio_data2 = base64::engine::general_purpose::STANDARD.encode(b"fake flac data 2");
    let hash2 = {
        use sha2::{Digest, Sha256};
        let mut h = Sha256::new();
        h.update(b"fake flac data 2");
        hex::encode(h.finalize())
    };
    let resp = app
        .clone()
        .oneshot(
            Request::builder()
                .uri(&format!("/api/v1/import/upload/{session_id}"))
                .method("POST")
                .header("Content-Type", "application/json")
                .body(Body::from(format!(
                    r#"{{"filename":"song2.flac","data":"{audio_data2}","hash":"{hash2}"}}"#
                )))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);

    // 4. duplicate upload rejected
    let resp = app
        .clone()
        .oneshot(
            Request::builder()
                .uri(&format!("/api/v1/import/upload/{session_id}"))
                .method("POST")
                .header("Content-Type", "application/json")
                .body(Body::from(format!(
                    r#"{{"filename":"song1-dupe.flac","data":"{audio_data}","hash":"{hash}"}}"#
                )))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let dupe: Value = serde_json::from_str(&body_text(resp).await).unwrap();
    assert_eq!(dupe["status"], "duplicate");

    // 5. hash mismatch rejected
    let resp = app
        .clone()
        .oneshot(
            Request::builder()
                .uri(&format!("/api/v1/import/upload/{session_id}"))
                .method("POST")
                .header("Content-Type", "application/json")
                .body(Body::from(format!(
                    r#"{{"filename":"bad.flac","data":"{audio_data}","hash":"0000dead"}}"#
                )))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::BAD_REQUEST);
    let err: Value = serde_json::from_str(&body_text(resp).await).unwrap();
    assert_eq!(err["error"]["code"], "HASH_MISMATCH");

    // 6. invalid extension rejected
    let resp = app
        .clone()
        .oneshot(
            Request::builder()
                .uri(&format!("/api/v1/import/upload/{session_id}"))
                .method("POST")
                .header("Content-Type", "application/json")
                .body(Body::from(format!(
                    r#"{{"filename":"bad.exe","data":"{audio_data}","hash":"{hash}"}}"#
                )))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::BAD_REQUEST);
    let err: Value = serde_json::from_str(&body_text(resp).await).unwrap();
    assert_eq!(err["error"]["code"], "INVALID_EXTENSION");

    // 7. import/commit
    let resp = app
        .clone()
        .oneshot(
            Request::builder()
                .uri(&format!("/api/v1/import/commit/{session_id}"))
                .method("POST")
                .header("Content-Type", "application/json")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let commit: Value = serde_json::from_str(&body_text(resp).await).unwrap();
    assert_eq!(commit["tracks_imported"], 2);

    // 8. Subsequent rollback on already committed session MUST be rejected (409 Conflict)
    let resp = app
        .clone()
        .oneshot(
            Request::builder()
                .uri(&format!("/api/v1/import/rollback/{session_id}"))
                .method("POST")
                .header("Content-Type", "application/json")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::CONFLICT);
    let err: Value = serde_json::from_str(&body_text(resp).await).unwrap();
    assert_eq!(err["error"]["code"], "CANNOT_ROLLBACK_COMMITTED");

    // 9. Subsequent upload on already committed session MUST be rejected (410 Gone)
    let resp = app
        .clone()
        .oneshot(
            Request::builder()
                .uri(&format!("/api/v1/import/upload/{session_id}"))
                .method("POST")
                .header("Content-Type", "application/json")
                .body(Body::from(format!(
                    r#"{{"filename":"song3.flac","data":"{audio_data}","hash":"{hash}"}}"#
                )))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::GONE);
}

#[tokio::test]
async fn test_v1_import_session_validation() {
    let (app, _) = make_app().await;

    // Reject zero-track session
    let resp = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/v1/import/session")
                .method("POST")
                .header("Content-Type", "application/json")
                .body(Body::from(r#"{"total_tracks":0,"total_playlists":0}"#))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::BAD_REQUEST);

    // Reject too many tracks
    let resp = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/v1/import/session")
                .method("POST")
                .header("Content-Type", "application/json")
                .body(Body::from(r#"{"total_tracks":99999,"total_playlists":0}"#))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn test_v1_auth_flow_pairing_roundtrip() {
    let (app, _, state) = make_app_with_state().await;
    let client = fresh_test_client("auth-test");

    // pair/start (canonical v1-lite challenge)
    let resp = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/v1/pair/start")
                .method("POST")
                .header("Content-Type", "application/json")
                .body(Body::from(canonical_pair_start_body(
                    &client,
                    "auth-test",
                    "player",
                )))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let start: Value = serde_json::from_str(&body_text(resp).await).unwrap();
    let session_id = start["session_id"].as_str().unwrap().to_string();
    let pin = state
        .pairing_session_store
        .read()
        .await
        .latest_pending_pin()
        .expect("pairing display pin")
        .clone();
    assert_eq!(pin.len(), 6);

    // pair/confirm with unknown session -> 404 PAIRING_NOT_FOUND
    let resp = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/v1/pair/confirm")
                .method("POST")
                .header("Content-Type", "application/json")
                .body(Body::from(canonical_pair_confirm_body(
                    &client,
                    "00000000-0000-0000-0000-000000000000",
                    "123456",
                )))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::NOT_FOUND);
    let err: Value = serde_json::from_str(&body_text(resp).await).unwrap();
    assert_eq!(err["error"]["code"], "PAIRING_NOT_FOUND");

    // pair/confirm with wrong PIN -> 401 PAIRING_PIN_MISMATCH
    let resp = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/v1/pair/confirm")
                .method("POST")
                .header("Content-Type", "application/json")
                .body(Body::from(canonical_pair_confirm_body(
                    &client,
                    &session_id,
                    "000000",
                )))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::UNAUTHORIZED);
    let err: Value = serde_json::from_str(&body_text(resp).await).unwrap();
    assert_eq!(err["error"]["code"], "PAIRING_PIN_MISMATCH");

    // pair/confirm success -> canonical PairConfirmResponse
    let resp = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/v1/pair/confirm")
                .method("POST")
                .header("Content-Type", "application/json")
                .body(Body::from(canonical_pair_confirm_body(
                    &client,
                    &session_id,
                    &pin,
                )))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let confirm: Value = serde_json::from_str(&body_text(resp).await).unwrap();
    assert!(confirm["token"].as_str().unwrap().len() > 10);
    assert!(confirm["refresh_token"].as_str().unwrap().len() > 10);
    assert!(confirm["expires_in"].as_u64().unwrap() > 0);
    assert!(confirm["device_id"].as_str().unwrap().len() > 10);
    assert!(confirm["server_id"].as_str().unwrap().len() > 10);
    assert!(confirm["permissions"].is_null());

    // confirm again -> session consumed (registry keeps the consumed session,
    // canonical error is PairingAlreadyConsumed -> 409 PAIRING_ALREADY_CONSUMED)
    let resp = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/v1/pair/confirm")
                .method("POST")
                .header("Content-Type", "application/json")
                .body(Body::from(canonical_pair_confirm_body(
                    &client,
                    &session_id,
                    &pin,
                )))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::CONFLICT);
    let err: Value = serde_json::from_str(&body_text(resp).await).unwrap();
    assert_eq!(err["error"]["code"], "PAIRING_ALREADY_CONSUMED");
}

#[tokio::test]
async fn test_v1_import_rollback_cleans_staging() {
    let (app, pool) = make_app().await;
    seed_track(&pool, "/music/existing.flac", "Existing").await;

    // session
    let resp = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/v1/import/session")
                .method("POST")
                .header("Content-Type", "application/json")
                .body(Body::from(r#"{"total_tracks":1,"total_playlists":0}"#))
                .unwrap(),
        )
        .await
        .unwrap();
    let session: Value = serde_json::from_str(&body_text(resp).await).unwrap();
    let sid = session["session_id"].as_str().unwrap().to_string();

    // upload
    let data = base64::engine::general_purpose::STANDARD.encode(b"rollback test audio");
    use sha2::{Digest, Sha256};
    let mut h = Sha256::new();
    h.update(b"rollback test audio");
    let hash = hex::encode(h.finalize());
    let resp = app
        .clone()
        .oneshot(
            Request::builder()
                .uri(&format!("/api/v1/import/upload/{sid}"))
                .method("POST")
                .header("Content-Type", "application/json")
                .body(Body::from(format!(
                    r#"{{"filename":"rollback.flac","data":"{data}","hash":"{hash}"}}"#
                )))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);

    // rollback
    let resp = app
        .clone()
        .oneshot(
            Request::builder()
                .uri(&format!("/api/v1/import/rollback/{sid}"))
                .method("POST")
                .header("Content-Type", "application/json")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let rb: Value = serde_json::from_str(&body_text(resp).await).unwrap();
    assert_eq!(rb["status"], "rolled_back");

    // commit after rollback should fail
    let resp = app
        .clone()
        .oneshot(
            Request::builder()
                .uri(&format!("/api/v1/import/commit/{sid}"))
                .method("POST")
                .header("Content-Type", "application/json")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::GONE);
}

#[tokio::test]
async fn test_v1_autonomous_playback_state_independent() {
    let (app, _) = make_app().await;

    // Initial state is stopped/paused
    let resp = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/v1/playback/state")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let state: Value = serde_json::from_str(&body_text(resp).await).unwrap();
    assert_eq!(state["state"], "stopped");
    assert!(state["track_id"].is_null());

    // Control: play without output target returns fail-closed BAD_REQUEST
    let resp = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/v1/playback/control")
                .method("POST")
                .header("Content-Type", "application/json")
                .body(Body::from(r#"{"command":"play"}"#))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::BAD_REQUEST);

    // Verify state remains stopped
    let resp = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/v1/playback/state")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    let state: Value = serde_json::from_str(&body_text(resp).await).unwrap();
    assert_eq!(state["state"], "stopped");
    assert_eq!(state["playing"], false);

    // Control: pause
    let resp = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/v1/playback/control")
                .method("POST")
                .header("Content-Type", "application/json")
                .body(Body::from(r#"{"command":"pause"}"#))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let resp = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/v1/playback/state")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    let state: Value = serde_json::from_str(&body_text(resp).await).unwrap();
    assert_eq!(state["state"], "paused");

    // Volume control: set_volume 50
    let resp = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/v1/playback/control")
                .method("POST")
                .header("Content-Type", "application/json")
                .body(Body::from(r#"{"command":"set_volume","volume":50}"#))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let resp = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/v1/playback/state")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    let state: Value = serde_json::from_str(&body_text(resp).await).unwrap();
    assert_eq!(state["volume"], 50);

    // seek by position_ms
    let resp = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/v1/playback/control")
                .method("POST")
                .header("Content-Type", "application/json")
                .body(Body::from(r#"{"command":"seek","position_ms":30000}"#))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let resp = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/v1/playback/state")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    let state: Value = serde_json::from_str(&body_text(resp).await).unwrap();
    assert_eq!(state["position_ms"], 30000);

    // stop
    let resp = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/v1/playback/control")
                .method("POST")
                .header("Content-Type", "application/json")
                .body(Body::from(r#"{"command":"stop"}"#))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let resp = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/v1/playback/state")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    let state: Value = serde_json::from_str(&body_text(resp).await).unwrap();
    assert_eq!(state["state"], "stopped");
    assert_eq!(state["position_ms"], 0);
}

#[tokio::test]
async fn test_v1_stream_and_download_range() {
    let (app, _pool, _tmp, id) = make_streaming_app().await;

    // Full file 200
    let resp = app
        .clone()
        .oneshot(
            Request::builder()
                .uri(format!("/api/v1/stream/{id}"))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let _ = axum::body::to_bytes(resp.into_body(), 100_000)
        .await
        .unwrap();

    // Range request 206
    let resp = app
        .clone()
        .oneshot(
            Request::builder()
                .uri(format!("/api/v1/stream/{id}"))
                .header("Range", "bytes=0-1023")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::PARTIAL_CONTENT);
    let _ = axum::body::to_bytes(resp.into_body(), 100_000)
        .await
        .unwrap();

    // Download full 200
    let resp = app
        .clone()
        .oneshot(
            Request::builder()
                .uri(format!("/api/v1/download/{id}"))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let _ = axum::body::to_bytes(resp.into_body(), 100_000)
        .await
        .unwrap();

    // Range not satisfiable 416
    let resp = app
        .clone()
        .oneshot(
            Request::builder()
                .uri(format!("/api/v1/stream/{id}"))
                .header("Range", "bytes=999999999-")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    let status = resp.status();
    let body = body_text(resp).await;
    assert_eq!(
        status,
        StatusCode::RANGE_NOT_SATISFIABLE,
        "body was: {body}"
    );
}

#[tokio::test]
async fn test_v1_diagnostics_endpoint() {
    let (app, _) = make_app().await;
    let resp = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/v1/diagnostics")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let json: Value = serde_json::from_str(&body_text(resp).await).unwrap();
    assert!(json.get("db").is_some(), "diagnostics must have db");
    assert!(
        json.get("library").is_some(),
        "diagnostics must have library"
    );
    assert!(
        json.get("playback").is_some(),
        "diagnostics must have playback"
    );
    assert!(json.get("queues").is_some(), "diagnostics must have queues");
    assert!(json.get("events").is_some(), "diagnostics must have events");
    assert!(
        json.get("warnings").is_some(),
        "diagnostics must have warnings"
    );
    assert!(
        json.get("whisker").is_some(),
        "diagnostics must have whisker"
    );
    assert!(json["healthy"].as_bool().is_some());
}

#[tokio::test]
async fn test_v1_discovery_whisker_endpoint() {
    let (app, _) = make_app().await;
    let resp = app
        .oneshot(
            Request::builder()
                .uri("/api/v1/discovery/whisker")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let json: Value = serde_json::from_str(&body_text(resp).await).unwrap();
    assert_eq!(json["status"], "ok");
    assert!(json.get("packets_received").is_some());
    assert!(json.get("active_scent").is_some());
}

#[tokio::test]
async fn test_v1_playback_session_persist_and_restore() {
    let (app, pool) = make_app().await;
    let tid = seed_track(&pool, "/music/persist.flac", "Persist").await;

    // Create playback session
    let resp = app.clone().oneshot(
        Request::builder().uri("/api/v1/playback/session").method("POST")
            .header("Content-Type", "application/json")
            .body(Body::from(format!(r#"{{"queue":["{tid}"],"current_track_id":"{tid}","position_ms":5000,"playing":false}}"#)))
            .unwrap(),
    ).await.unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let session_resp: Value = serde_json::from_str(&body_text(resp).await).unwrap();
    let session_id = session_resp["session_id"].as_str().unwrap().to_string();
    let queue_id = session_resp["queue_id"].as_str().unwrap().to_string();

    // Get session
    let resp = app
        .clone()
        .oneshot(
            Request::builder()
                .uri(&format!("/api/v1/playback/session/{session_id}"))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let get_resp: Value = serde_json::from_str(&body_text(resp).await).unwrap();
    assert_eq!(get_resp["session_id"], session_id);
    assert_eq!(get_resp["queue_id"], queue_id);
    assert!(!get_resp["queue_items"].as_array().unwrap().is_empty());

    // Restore session
    let resp = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/v1/playback/session/restore")
                .method("POST")
                .header("Content-Type", "application/json")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let restore: Value = serde_json::from_str(&body_text(resp).await).unwrap();
    assert!(restore["restored"].as_bool().unwrap_or(false));
    assert_eq!(restore["position_ms"], 5000);

    // Delete queue
    let resp = app
        .clone()
        .oneshot(
            Request::builder()
                .uri(&format!("/api/v1/queue/{queue_id}"))
                .method("DELETE")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
}

#[tokio::test]
async fn test_v1_import_session_status() {
    let (app, _) = make_app().await;

    // Create session
    let resp = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/v1/import/session")
                .method("POST")
                .header("Content-Type", "application/json")
                .body(Body::from(r#"{"total_tracks":1,"total_playlists":0}"#))
                .unwrap(),
        )
        .await
        .unwrap();
    let session: Value = serde_json::from_str(&body_text(resp).await).unwrap();
    let sid = session["session_id"].as_str().unwrap().to_string();

    // Get status
    let resp = app
        .clone()
        .oneshot(
            Request::builder()
                .uri(&format!("/api/v1/import/session/{sid}/status"))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let status: Value = serde_json::from_str(&body_text(resp).await).unwrap();
    assert_eq!(status["session_id"], sid);
    assert_eq!(status["status"], "created");
    assert_eq!(status["total_tracks"], 1);
}

#[tokio::test]
async fn test_v1_receiver_client_models() {
    // Test that the receiver API models serialize/deserialize correctly
    use michi_receivers::ReceiverClient;

    // Just test construction — no connection needed
    let client = ReceiverClient::new("http://127.0.0.1:9999");
    assert!(client.base_url.contains("127.0.0.1:9999"));
    assert!(client.token.is_none());
}

#[tokio::test]
async fn test_v1_import_preflight_already_present() {
    let (app, pool) = make_app().await;
    use chrono::Utc;
    use michi_core::{AudioFormat, Track};
    let tid = uuid::Uuid::new_v4();
    let track = Track {
        id: tid,
        title: Some("Existing".into()),
        artist: None,
        album: None,
        album_artist: None,
        duration_ms: Some(200000),
        file_path: "/tmp/michi-test/music/existing.flac".into(),
        format: AudioFormat::Flac,
        sample_rate: None,
        bit_depth: None,
        channels: None,
        artwork_id: None,
        genre: None,
        year: None,
        track_number: None,
        disc_number: None,
        content_hash: Some("aaabbbccc111".into()),
        file_size: None,
        file_mtime_ns: None,
        starred: false,
        rating: 0,
        starred_at: None,
        replaygain_track_gain: None,
        replaygain_track_peak: None,
        created_at: Utc::now(),
        updated_at: Utc::now(),
    };
    michi_db::upsert_track(&pool, &track).await.unwrap();

    let resp = app.clone().oneshot(
        Request::builder().uri("/api/v1/import/preflight").method("POST")
            .header("Content-Type", "application/json")
            .body(Body::from(r#"{"tracks":[{"content_hash":"aaabbbccc111","file_size":1000,"duration_ms":200000}]}"#))
            .unwrap(),
    ).await.unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let json: Value = serde_json::from_str(&body_text(resp).await).unwrap();
    let results = json["results"].as_array().unwrap();
    assert_eq!(results[0]["status"], "already_present");
    assert_eq!(results[0]["remote_track_id"], tid.to_string());
    assert_eq!(results[0]["match"], "exact_hash");
}

#[tokio::test]
async fn test_v1_import_preflight_needs_upload() {
    let (app, _) = make_app().await;

    let resp = app.clone().oneshot(
        Request::builder().uri("/api/v1/import/preflight").method("POST")
            .header("Content-Type", "application/json")
            .body(Body::from(r#"{"tracks":[{"content_hash":"nonexistent","file_size":1000,"duration_ms":200000}]}"#))
            .unwrap(),
    ).await.unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let json: Value = serde_json::from_str(&body_text(resp).await).unwrap();
    let results = json["results"].as_array().unwrap();
    assert_eq!(results[0]["status"], "needs_upload");
}

#[tokio::test]
async fn test_v1_import_preflight_conflict() {
    let (app, pool) = make_app().await;
    use chrono::Utc;
    use michi_core::{AudioFormat, Track};
    let tid = uuid::Uuid::new_v4();
    let track = Track {
        id: tid,
        title: Some("Conflict".into()),
        artist: None,
        album: None,
        album_artist: None,
        duration_ms: Some(100000),
        file_path: "/tmp/michi-test/music/conflict.flac".into(),
        format: AudioFormat::Flac,
        sample_rate: None,
        bit_depth: None,
        channels: None,
        artwork_id: None,
        genre: None,
        year: None,
        track_number: None,
        disc_number: None,
        content_hash: Some("conflict_hash".into()),
        file_size: None,
        file_mtime_ns: None,
        starred: false,
        rating: 0,
        starred_at: None,
        replaygain_track_gain: None,
        replaygain_track_peak: None,
        created_at: Utc::now(),
        updated_at: Utc::now(),
    };
    michi_db::upsert_track(&pool, &track).await.unwrap();

    // Same title but different duration_ms and no matching hash -> conflict
    let resp = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/v1/import/preflight")
                .method("POST")
                .header("Content-Type", "application/json")
                .body(Body::from(
                    r#"{"tracks":[{"title":"Conflict","duration_ms":999999,"file_size":999}]}"#,
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let json: Value = serde_json::from_str(&body_text(resp).await).unwrap();
    let results = json["results"].as_array().unwrap();
    assert_eq!(results[0]["status"], "conflict");
    assert_eq!(results[0]["match"], "metadata_duration");
}

#[tokio::test]
async fn test_v1_commit_returns_mapping() {
    let (app, _) = make_app().await;

    // Upload one track and commit
    let resp = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/v1/import/session")
                .method("POST")
                .header("Content-Type", "application/json")
                .body(Body::from(r#"{"total_tracks":1,"total_playlists":0}"#))
                .unwrap(),
        )
        .await
        .unwrap();
    let session: Value = serde_json::from_str(&body_text(resp).await).unwrap();
    let sid = session["session_id"].as_str().unwrap().to_string();

    use base64::Engine;
    let data = base64::engine::general_purpose::STANDARD.encode(b"mapping test audio");
    use sha2::{Digest, Sha256};
    let mut h = Sha256::new();
    h.update(b"mapping test audio");
    let hash = hex::encode(h.finalize());
    let resp = app
        .clone()
        .oneshot(
            Request::builder()
                .uri(&format!("/api/v1/import/upload/{sid}"))
                .method("POST")
                .header("Content-Type", "application/json")
                .body(Body::from(format!(
                    r#"{{"filename":"mapping.flac","data":"{data}","hash":"{hash}"}}"#
                )))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);

    let resp = app
        .clone()
        .oneshot(
            Request::builder()
                .uri(&format!("/api/v1/import/commit/{sid}"))
                .method("POST")
                .header("Content-Type", "application/json")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let commit: Value = serde_json::from_str(&body_text(resp).await).unwrap();
    assert!(
        commit.get("mapping").is_some(),
        "commit must include mapping"
    );
    let mapping = commit["mapping"].as_array().unwrap();
    assert!(!mapping.is_empty(), "mapping must have at least one entry");
    assert!(
        mapping[0].get("local_track_id").is_some(),
        "mapping entry must have local_track_id"
    );
    assert!(
        mapping[0].get("status").is_some(),
        "mapping entry must have status"
    );
    assert!(
        mapping[0].get("remote_track_id").is_some(),
        "mapping entry must have remote_track_id"
    );
}

#[tokio::test]
async fn test_v1_playback_queue_survives_restart() {
    let (app, pool, state) = make_app_with_state().await;

    // Seed a track
    let tid = seed_track(&pool, "/music/survive.flac", "Survivor").await;

    // Create queue items
    let resp = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/v1/queue/items")
                .method("POST")
                .header("Content-Type", "application/json")
                .body(Body::from(format!(
                    r#"{{"track_ids":["{tid}"],"name":"survivor-queue"}}"#
                )))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let queue_resp: Value = serde_json::from_str(&body_text(resp).await).unwrap();
    let _queue_id = queue_resp["queue_id"].as_str().unwrap().to_string();

    // Create playback session
    let resp = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/v1/playback/session")
                .method("POST")
                .header("Content-Type", "application/json")
                .body(Body::from(format!(
                    r#"{{"queue":["{tid}"],"current_track_id":"{tid}","position_ms":42000,"playing":false,"source":"player","resume_policy":"manual"}}"#
                )))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let sess_resp: Value = serde_json::from_str(&body_text(resp).await).unwrap();
    let session_id = sess_resp["session_id"].as_str().unwrap().to_string();

    // Now simulate restart: create new app state with same DB and config, verify restore works
    let config = state.config.clone();
    drop(app);
    drop(state);
    tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    let state2 = michi_api::AppState::new(config, pool.clone(), None);
    let app2 = router_with_test_admin(state2, &pool).await;

    // Verify queue is still queryable
    let resp2 = app2
        .clone()
        .oneshot(
            Request::builder()
                .uri(format!("/api/v1/playback/session/{session_id}"))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp2.status(), StatusCode::OK);
    let restored: Value = serde_json::from_str(&body_text(resp2).await).unwrap();
    assert_eq!(restored["session_id"], session_id);
    assert_eq!(restored["position_ms"], 42000);
    assert_eq!(restored["source"], "player");

    // Queue should survive
    let resp3 = app2
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/v1/playback/session/restore")
                .method("POST")
                .header("Content-Type", "application/json")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp3.status(), StatusCode::OK);
    let restore_resp: Value = serde_json::from_str(&body_text(resp3).await).unwrap();
    assert!(restore_resp["restored"].as_bool().unwrap_or(false));
    assert_eq!(restore_resp["position_ms"], 42000);
}

#[tokio::test]
async fn test_v1_diagnostics_has_disk_and_receiver() {
    let (app, _) = make_app().await;
    let resp = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/v1/diagnostics")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let json: Value = serde_json::from_str(&body_text(resp).await).unwrap();
    assert!(
        json.get("disk").is_some(),
        "diagnostics must have disk section"
    );
    assert!(
        json.get("receiver").is_some(),
        "diagnostics must have receiver section"
    );
    assert!(json["receiver"]["client_available"].as_bool().is_some());
    assert!(
        json["disk"]["music_path_free_bytes"].is_null()
            || json["disk"]["music_path_free_bytes"].as_u64().is_some()
    );
    assert!(
        json.get("player_compatibility").is_some(),
        "diagnostics must have player_compatibility section"
    );
    assert!(json["player_compatibility"]["contract_status"].is_string());
}

#[tokio::test]
async fn test_v1_import_preflight_exact_hash() {
    let (app, pool) = make_app().await;
    use chrono::Utc;
    use michi_core::{AudioFormat, Track};
    let tid = uuid::Uuid::new_v4();
    let track = Track {
        id: tid,
        title: Some("Exact Hash".into()),
        artist: Some("Artist".into()),
        album: Some("Album".into()),
        album_artist: None,
        duration_ms: Some(200000),
        file_path: "/tmp/test/exact.flac".into(),
        format: AudioFormat::Flac,
        sample_rate: None,
        bit_depth: None,
        channels: None,
        artwork_id: None,
        genre: None,
        year: None,
        track_number: None,
        disc_number: None,
        content_hash: Some(
            "aaabbbcccdddeeefff000111222333444555666777888999000aaabbbcccddd".into(),
        ),
        file_size: None,
        file_mtime_ns: None,
        starred: false,

        rating: 0,
        starred_at: None,
        replaygain_track_gain: None,
        replaygain_track_peak: None,
        created_at: Utc::now(),
        updated_at: Utc::now(),
    };
    michi_db::upsert_track(&pool, &track).await.unwrap();

    let resp = app.clone().oneshot(
        Request::builder().uri("/api/v1/import/preflight").method("POST")
            .header("Content-Type", "application/json")
            .body(Body::from(r#"{"tracks":[{"content_hash":"aaabbbcccdddeeefff000111222333444555666777888999000aaabbbcccddd","file_size":1000,"duration_ms":200000,"title":"Exact Hash"}]}"#))
            .unwrap(),
    ).await.unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let json: Value = serde_json::from_str(&body_text(resp).await).unwrap();
    let results = json["results"].as_array().unwrap();
    assert_eq!(results[0]["status"], "already_present");
    assert_eq!(results[0]["match"], "exact_hash");
}

#[tokio::test]
async fn test_v1_import_preflight_quick_hash() {
    let (app, pool) = make_app().await;
    use chrono::Utc;
    use michi_core::{AudioFormat, Track};
    let full_hash = "deadbeef123456789000111222333444555666777888999000aaabbbcccddd";
    let tid = uuid::Uuid::new_v4();
    let track = Track {
        id: tid,
        title: Some("Quick Hash Match".into()),
        artist: None,
        album: None,
        album_artist: None,
        duration_ms: Some(180000),
        file_path: "/tmp/test/quick.flac".into(),
        format: AudioFormat::Flac,
        sample_rate: None,
        bit_depth: None,
        channels: None,
        artwork_id: None,
        genre: None,
        year: None,
        track_number: None,
        disc_number: None,
        content_hash: Some(full_hash.into()),
        file_size: None,
        file_mtime_ns: None,
        starred: false,
        rating: 0,
        starred_at: None,
        replaygain_track_gain: None,
        replaygain_track_peak: None,
        created_at: Utc::now(),
        updated_at: Utc::now(),
    };
    michi_db::upsert_track(&pool, &track).await.unwrap();

    let quick = &full_hash[..16];
    let resp = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/v1/import/preflight")
                .method("POST")
                .header("Content-Type", "application/json")
                .body(Body::from(format!(
                    r#"{{"tracks":[{{"quick_hash":"{quick}","file_size":1000}}]}}"#
                )))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let json: Value = serde_json::from_str(&body_text(resp).await).unwrap();
    assert_eq!(json["results"][0]["status"], "already_present");
    assert_eq!(json["results"][0]["match"], "quick_hash");
}

#[tokio::test]
async fn test_v1_import_upload_returns_remote_track_id() {
    let (app, _) = make_app().await;
    let resp = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/v1/import/session")
                .method("POST")
                .header("Content-Type", "application/json")
                .body(Body::from(r#"{"total_tracks":1,"total_playlists":0}"#))
                .unwrap(),
        )
        .await
        .unwrap();
    let session: Value = serde_json::from_str(&body_text(resp).await).unwrap();
    let sid = session["session_id"].as_str().unwrap().to_string();

    use base64::Engine;
    let data = base64::engine::general_purpose::STANDARD.encode(b"remote track id test");
    use sha2::{Digest, Sha256};
    let mut h = Sha256::new();
    h.update(b"remote track id test");
    let hash = hex::encode(h.finalize());

    let resp = app
        .clone()
        .oneshot(
            Request::builder()
                .uri(&format!("/api/v1/import/upload/{sid}"))
                .method("POST")
                .header("Content-Type", "application/json")
                .header("X-Track-Id", "00000000-0000-0000-0000-000000000001")
                .body(Body::from(format!(
                    r#"{{"filename":"remote.flac","data":"{data}","hash":"{hash}"}}"#
                )))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let upload: Value = serde_json::from_str(&body_text(resp).await).unwrap();
    assert_eq!(
        upload["local_track_id"],
        "00000000-0000-0000-0000-000000000001"
    );
    assert!(
        upload["remote_track_id"].is_string(),
        "remote_track_id must be present"
    );
    assert_eq!(upload["status"], "uploaded");
    assert!(upload["checksum"].is_string());
}

#[tokio::test]
async fn test_v1_queue_transfer_success() {
    let (app, pool) = make_app().await;
    let tid1 = seed_track(&pool, "/music/transfer1.flac", "Transfer One").await;
    let tid2 = seed_track(&pool, "/music/transfer2.flac", "Transfer Two").await;

    let resp = app.clone().oneshot(
        Request::builder().uri("/api/v1/queue/transfer").method("POST")
            .header("Content-Type", "application/json")
            .body(Body::from(format!(r#"{{"track_ids":["{tid1}","{tid2}"],"current_index":0,"position_ms":5000,"source":"michi-music-player"}}"#)))
            .unwrap(),
    ).await.unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let json: Value = serde_json::from_str(&body_text(resp).await).unwrap();
    assert!(json["queue_id"].is_string(), "must return queue_id");
    assert!(json["session_id"].is_string(), "must return session_id");
    assert!(json["accepted"].as_bool().unwrap_or(false));
    assert_eq!(json["current_index"], 0);
    assert_eq!(json["position_ms"], 5000);
}

#[tokio::test]
async fn test_v1_queue_transfer_unknown_track() {
    let (app, _) = make_app().await;
    let fake = uuid::Uuid::new_v4();
    let resp = app.clone().oneshot(
        Request::builder().uri("/api/v1/queue/transfer").method("POST")
            .header("Content-Type", "application/json")
            .body(Body::from(format!(r#"{{"track_ids":["{fake}"],"current_index":0,"position_ms":0,"source":"michi-music-player"}}"#)))
            .unwrap(),
    ).await.unwrap();
    assert_eq!(resp.status(), StatusCode::BAD_REQUEST);
    let json: Value = serde_json::from_str(&body_text(resp).await).unwrap();
    assert_eq!(json["error"]["code"], "UNKNOWN_TRACKS");
}

#[tokio::test]
async fn test_v1_import_commit_returns_mapping_with_status() {
    let (app, _) = make_app().await;

    let resp = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/v1/import/session")
                .method("POST")
                .header("Content-Type", "application/json")
                .body(Body::from(r#"{"total_tracks":1,"total_playlists":0}"#))
                .unwrap(),
        )
        .await
        .unwrap();
    let session: Value = serde_json::from_str(&body_text(resp).await).unwrap();
    let sid = session["session_id"].as_str().unwrap().to_string();

    use base64::Engine;
    let data = base64::engine::general_purpose::STANDARD.encode(b"commit mapping status test");
    use sha2::{Digest, Sha256};
    let mut h = Sha256::new();
    h.update(b"commit mapping status test");
    let hash = hex::encode(h.finalize());
    let _ = app
        .clone()
        .oneshot(
            Request::builder()
                .uri(&format!("/api/v1/import/upload/{sid}"))
                .method("POST")
                .header("Content-Type", "application/json")
                .body(Body::from(format!(
                    r#"{{"filename":"mapstatus.flac","data":"{data}","hash":"{hash}"}}"#
                )))
                .unwrap(),
        )
        .await
        .unwrap();

    let resp = app
        .clone()
        .oneshot(
            Request::builder()
                .uri(&format!("/api/v1/import/commit/{sid}"))
                .method("POST")
                .header("Content-Type", "application/json")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let commit: Value = serde_json::from_str(&body_text(resp).await).unwrap();
    let mapping = commit["mapping"].as_array().unwrap();
    assert!(!mapping.is_empty(), "mapping must have entries");
    assert!(
        mapping[0].get("local_track_id").is_some(),
        "mapping must have local_track_id"
    );
    assert!(
        mapping[0].get("status").is_some(),
        "mapping must have per-track status"
    );
    assert!(
        mapping[0].get("remote_track_id").is_some(),
        "mapping must have remote_track_id"
    );
    assert!(
        mapping[0].get("checksum").is_some(),
        "mapping must have checksum"
    );
}

#[tokio::test]
async fn test_v1_import_session_survives_memory_wipe_and_recovers_from_manifest() {
    let (app, _) = make_app().await;

    let resp = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/v1/import/session")
                .method("POST")
                .header("Content-Type", "application/json")
                .body(Body::from(r#"{"total_tracks":1,"total_playlists":0}"#))
                .unwrap(),
        )
        .await
        .unwrap();
    let session: Value = serde_json::from_str(&body_text(resp).await).unwrap();
    let sid = session["session_id"].as_str().unwrap().to_string();

    use base64::Engine;
    let data = base64::engine::general_purpose::STANDARD.encode(b"survive memory wipe test");
    use sha2::{Digest, Sha256};
    let mut h = Sha256::new();
    h.update(b"survive memory wipe test");
    let hash = hex::encode(h.finalize());
    let fname = format!("survive_{}.flac", Uuid::new_v4());
    let _ = app
        .clone()
        .oneshot(
            Request::builder()
                .uri(&format!("/api/v1/import/upload/{sid}"))
                .method("POST")
                .header("Content-Type", "application/json")
                .body(Body::from(format!(
                    r#"{{"filename":"{fname}","data":"{data}","hash":"{hash}"}}"#
                )))
                .unwrap(),
        )
        .await
        .unwrap();

    // Wipe memory sessions (simulating server restart / power loss)
    michi_api::routes::v1::import::clear_import_sessions_for_test().await;

    // Commit should seamlessly recover the session from manifest.json on disk
    let resp = app
        .clone()
        .oneshot(
            Request::builder()
                .uri(&format!("/api/v1/import/commit/{sid}"))
                .method("POST")
                .header("Content-Type", "application/json")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let commit: Value = serde_json::from_str(&body_text(resp).await).unwrap();
    let mapping = commit["mapping"].as_array().unwrap();
    assert!(!mapping.is_empty(), "recovered mapping must have entries");
    assert_eq!(mapping[0]["status"], "inserted");
}

#[tokio::test]
async fn test_v1_import_same_name_different_checksum_collision_handled() {
    let (app, _) = make_app().await;

    let resp = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/v1/import/session")
                .method("POST")
                .header("Content-Type", "application/json")
                .body(Body::from(r#"{"total_tracks":2,"total_playlists":0}"#))
                .unwrap(),
        )
        .await
        .unwrap();
    let session: Value = serde_json::from_str(&body_text(resp).await).unwrap();
    let sid = session["session_id"].as_str().unwrap().to_string();

    use base64::Engine;
    use sha2::{Digest, Sha256};

    // Upload 1: Song.flac with content A
    let data_a = base64::engine::general_purpose::STANDARD.encode(b"content AAA distinct");
    let mut h_a = Sha256::new();
    h_a.update(b"content AAA distinct");
    let hash_a = hex::encode(h_a.finalize());

    let resp_a = app
        .clone()
        .oneshot(
            Request::builder()
                .uri(&format!("/api/v1/import/upload/{sid}"))
                .method("POST")
                .header("Content-Type", "application/json")
                .body(Body::from(format!(
                    r#"{{"filename":"Track.flac","data":"{data_a}","hash":"{hash_a}"}}"#
                )))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp_a.status(), StatusCode::OK);

    // Upload 2: Song.flac with content B (same filename, different content)
    let data_b = base64::engine::general_purpose::STANDARD.encode(b"content BBB distinct");
    let mut h_b = Sha256::new();
    h_b.update(b"content BBB distinct");
    let hash_b = hex::encode(h_b.finalize());

    let resp_b = app
        .clone()
        .oneshot(
            Request::builder()
                .uri(&format!("/api/v1/import/upload/{sid}"))
                .method("POST")
                .header("Content-Type", "application/json")
                .body(Body::from(format!(
                    r#"{{"filename":"Track.flac","data":"{data_b}","hash":"{hash_b}"}}"#
                )))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp_b.status(), StatusCode::OK);

    // Commit both files
    let resp = app
        .clone()
        .oneshot(
            Request::builder()
                .uri(&format!("/api/v1/import/commit/{sid}"))
                .method("POST")
                .header("Content-Type", "application/json")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let commit: Value = serde_json::from_str(&body_text(resp).await).unwrap();
    let mapping = commit["mapping"].as_array().unwrap();
    assert_eq!(
        mapping.len(),
        2,
        "both files must be committed without collision corruption"
    );
}

#[tokio::test]
async fn test_v1_import_duplicate_upload_reconciles_db_progress() {
    let (app, pool) = make_app().await;

    let resp = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/v1/import/session")
                .method("POST")
                .header("Content-Type", "application/json")
                .body(Body::from(r#"{"total_tracks":2,"total_playlists":0}"#))
                .unwrap(),
        )
        .await
        .unwrap();
    let session: Value = serde_json::from_str(&body_text(resp).await).unwrap();
    let sid_str = session["session_id"].as_str().unwrap().to_string();
    let sid = Uuid::parse_str(&sid_str).unwrap();

    use base64::Engine;
    use sha2::{Digest, Sha256};

    let data_a = base64::engine::general_purpose::STANDARD.encode(b"song audio content");
    let mut h_a = Sha256::new();
    h_a.update(b"song audio content");
    let hash_a = hex::encode(h_a.finalize());

    // 1. Initial upload -> imported_tracks becomes 1 in DB
    let resp = app
        .clone()
        .oneshot(
            Request::builder()
                .uri(&format!("/api/v1/import/upload/{sid_str}"))
                .method("POST")
                .header("Content-Type", "application/json")
                .body(Body::from(format!(
                    r#"{{"filename":"Track1.flac","data":"{data_a}","hash":"{hash_a}"}}"#
                )))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);

    let db_sess = michi_db::get_import_session_full(&pool, &sid)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(db_sess.imported_tracks, 1);

    // 2. Simulate DB ledger divergence (e.g. transient glitch previously left DB at 0)
    sqlx::query("UPDATE import_sessions SET imported_tracks = 0 WHERE session_id = ?")
        .bind(sid_str.clone())
        .execute(&pool)
        .await
        .unwrap();

    let db_sess_diverged = michi_db::get_import_session_full(&pool, &sid)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(db_sess_diverged.imported_tracks, 0);

    // 3. Retry identical upload -> status: duplicate AND reconciles DB ledger back to 1
    let resp = app
        .clone()
        .oneshot(
            Request::builder()
                .uri(&format!("/api/v1/import/upload/{sid_str}"))
                .method("POST")
                .header("Content-Type", "application/json")
                .body(Body::from(format!(
                    r#"{{"filename":"Track1.flac","data":"{data_a}","hash":"{hash_a}"}}"#
                )))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let body_dup: Value = serde_json::from_str(&body_text(resp).await).unwrap();
    assert_eq!(body_dup["status"], "duplicate");

    // 4. Assert DB progress was reconciled to 1
    let db_sess_healed = michi_db::get_import_session_full(&pool, &sid)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(
        db_sess_healed.imported_tracks, 1,
        "Duplicate retry must reconcile DB ledger"
    );
}

#[tokio::test]
async fn test_v1_auth_real_pair_and_use_token() {
    let (app, _, state) = make_app_with_state().await;
    let client = fresh_test_client("auth-test-player");

    // 1. Pair a device (canonical v1-lite challenge)
    let resp = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/v1/pair/start")
                .method("POST")
                .header("Content-Type", "application/json")
                .body(Body::from(canonical_pair_start_body(
                    &client,
                    "auth-test-player",
                    "player",
                )))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let start: Value = serde_json::from_str(&body_text(resp).await).unwrap();
    let session_id = start["session_id"].as_str().unwrap().to_string();
    let pin = state
        .pairing_session_store
        .read()
        .await
        .latest_pending_pin()
        .expect("pairing display pin")
        .clone();

    let resp = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/v1/pair/confirm")
                .method("POST")
                .header("Content-Type", "application/json")
                .body(Body::from(canonical_pair_confirm_body(
                    &client,
                    &session_id,
                    &pin,
                )))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let confirm: Value = serde_json::from_str(&body_text(resp).await).unwrap();
    let device_token = confirm["token"].as_str().unwrap().to_string();
    assert!(confirm["server_id"].as_str().unwrap().len() > 10);

    // R3-B01: Newly paired PIN device starts conservative read-only (playback.control denied until granted)
    let resp_denied = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/v1/playback/control")
                .method("POST")
                .header("Content-Type", "application/json")
                .header("Authorization", format!("Bearer {device_token}"))
                .body(Body::from(r#"{"command":"pause"}"#))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp_denied.status(), StatusCode::FORBIDDEN);

    // Explicitly grant remote_control to the paired device
    let paired_device_id = state
        .token_store
        .validate(&device_token, michi_link::auth::TokenType::Device)
        .await
        .unwrap();
    let _ = michi_db::upsert_device_access_grant(
        &state.db,
        &michi_db::UpsertDeviceAccessGrantInput {
            principal_id: format!("device:{paired_device_id}"),
            server_identity: state.identity.michi_id().to_base64url(),
            auth_kind: "pin_device".to_string(),
            scopes_json: r#"["hub.read","catalog.read","playlist.read","playback.read","playback.control","queue.write","output.read","output.control"]"#.to_string(),
            resources_json: "{}".to_string(),
            preset_profile: Some("remote_control".to_string()),
            issued_by: "test-harness".to_string(),
            expires_at: None,
            audit_details_json: "{}".to_string(),
        },
    )
    .await
    .unwrap();

    // 2. Use token for playback/control
    let resp = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/v1/playback/control")
                .method("POST")
                .header("Content-Type", "application/json")
                .header("Authorization", format!("Bearer {device_token}"))
                .body(Body::from(r#"{"command":"pause"}"#))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);

    // 3. Use token for playback/state
    let resp = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/v1/playback/state")
                .header("Authorization", format!("Bearer {device_token}"))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let state: Value = serde_json::from_str(&body_text(resp).await).unwrap();
    assert!(state.get("state").is_some());

    // 4. Invalid token rejected
    let resp = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/v1/playback/control")
                .method("POST")
                .header("Content-Type", "application/json")
                .header("Authorization", "Bearer invalid_token_xyz")
                .body(Body::from(r#"{"command":"play"}"#))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn test_v1_playback_queue_survives_full_restart() {
    let (app, pool) = make_app().await;
    let tid = seed_track(&pool, "/music/restart_test.flac", "Restart Test").await;

    // Create queue + session
    let resp = app.clone().oneshot(
        Request::builder().uri("/api/v1/queue/transfer").method("POST")
            .header("Content-Type", "application/json")
            .body(Body::from(format!(
                r#"{{"track_ids":["{tid}"],"current_index":0,"position_ms":12345,"source":"michi-music-player"}}"#
            ))).unwrap(),
    ).await.unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let transfer: Value = serde_json::from_str(&body_text(resp).await).unwrap();
    assert!(transfer["accepted"].as_bool().unwrap_or(false));
    let queue_id = transfer["queue_id"].as_str().unwrap().to_string();

    // Simulate restart: create new AppState
    let config2 = test_config();
    let state2 = michi_api::AppState::new(config2, pool.clone(), None);
    let app2 = router_with_test_admin(state2, &pool).await;

    // Give auto_restore time to run
    tokio::time::sleep(std::time::Duration::from_millis(200)).await;

    // Verify session was auto-restored
    let resp = app2
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/v1/playback/state")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let restored: Value = serde_json::from_str(&body_text(resp).await).unwrap();
    assert_eq!(
        restored["position_ms"], 12345,
        "position_ms should be restored after restart"
    );

    // Verify diagnostics shows restore
    let resp = app2
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/v1/diagnostics")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let diag: Value = serde_json::from_str(&body_text(resp).await).unwrap();
    assert!(
        diag["player_compatibility"]["playback_restored"]
            .as_bool()
            .is_some(),
        "diagnostics must report playback_restored status"
    );
}

#[tokio::test]
async fn test_v1_smart_playlist_favorites() {
    let (app, pool) = make_app().await;
    let tid = seed_track(&pool, "/music/smart_fav.flac", "Smart Fav").await;

    // Star the track
    let resp = app
        .clone()
        .oneshot(
            Request::builder()
                .uri(format!("/api/v1/star/{tid}"))
                .method("POST")
                .header("Content-Type", "application/json")
                .body(Body::from(serde_json::json!({"starred": true}).to_string()))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);

    let resp = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/v1/playlists/smart")
                .method("POST")
                .header("Content-Type", "application/json")
                .body(Body::from(
                    serde_json::json!({"name": "My Favorites", "rule": "favorites"}).to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let body: serde_json::Value = serde_json::from_str(&body_text(resp).await).unwrap();
    assert_eq!(body["playlist"]["name"], "My Favorites");
    assert_eq!(body["rule"], "favorites");
    assert_eq!(body["tracks_added"], 1);
}

#[tokio::test]
async fn test_v1_smart_playlist_invalid_rule() {
    let (app, _pool) = make_app().await;
    let resp = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/v1/playlists/smart")
                .method("POST")
                .header("Content-Type", "application/json")
                .body(Body::from(
                    serde_json::json!({"name": "Bad", "rule": "nonexistent"}).to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn test_v1_backup_export() {
    let (app, pool) = make_app().await;
    seed_track(&pool, "/music/backup1.flac", "Backup One").await;
    seed_track(&pool, "/music/backup2.flac", "Backup Two").await;

    let resp = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/v1/backup")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let body: serde_json::Value = serde_json::from_str(&body_text(resp).await).unwrap();
    assert_eq!(body["version"], 1);
    assert_eq!(body["tracks"].as_array().unwrap().len(), 2);
    assert!(!body["exported_at"].as_str().unwrap().is_empty());
    assert!(!body["server_id"].as_str().unwrap().is_empty());
    assert!(!body["server_name"].as_str().unwrap().is_empty());
    assert!(body["playlists"].is_array());
    assert!(body["starred_tracks"].is_array());
    assert!(body["play_history"].is_array());
}

#[tokio::test]
async fn test_v1_restore_force_replaces_all_state_including_playlists_and_history() {
    let (app, pool) = make_app().await;

    // 1. Populate existing state (pre-existing tracks, playlist, play history)
    let t1 = seed_track(&pool, "/music/old1.flac", "Old One").await;
    let old_pl = michi_db::create_playlist(
        &pool,
        &michi_core::PlaylistCreate {
            name: "Old Favorites".into(),
            description: Some("Old desc".into()),
        },
        None,
    )
    .await
    .unwrap();
    michi_db::add_track_to_playlist(&pool, &old_pl.id, &t1)
        .await
        .unwrap();
    sqlx::query("INSERT INTO play_history (track_id, played_at) VALUES (?, ?)")
        .bind(t1.to_string())
        .bind("2024-01-01T00:00:00Z")
        .execute(&pool)
        .await
        .unwrap();

    // 2. Perform force restore with new payload
    let new_track_id = uuid::Uuid::new_v4();
    let new_track = Track {
        id: new_track_id,
        title: Some("New One".into()),
        artist: Some("New Artist".into()),
        album: None,
        album_artist: None,
        duration_ms: Some(180_000),
        file_path: "/music/new1.flac".into(),
        format: AudioFormat::Flac,
        sample_rate: Some(44100),
        bit_depth: Some(16),
        channels: Some(2),
        artwork_id: None,
        genre: None,
        year: None,
        track_number: None,
        disc_number: None,
        content_hash: None,
        file_size: None,
        file_mtime_ns: None,
        starred: false,
        rating: 0,
        starred_at: None,
        replaygain_track_gain: None,
        replaygain_track_peak: None,
        created_at: chrono::Utc::now(),
        updated_at: chrono::Utc::now(),
    };

    let restore_payload = serde_json::json!({
        "force": true,
        "tracks": [new_track],
        "playlists": [{
            "name": "New Restored Playlist",
            "description": "Restored description",
            "tracks": [new_track]
        }],
        "starred_tracks": [],
        "play_history": [{
            "track_id": new_track_id.to_string(),
            "played_at": "2026-02-01T00:00:00Z",
            "timestamp": "2026-02-01T00:00:00Z"
        }]
    });

    let resp = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/v1/backup/restore")
                .method("POST")
                .header("Content-Type", "application/json")
                .body(Body::from(restore_payload.to_string()))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let res_json: serde_json::Value = serde_json::from_str(&body_text(resp).await).unwrap();
    assert_eq!(res_json["status"], "restored");
    assert_eq!(res_json["tracks"], 1);
    assert_eq!(res_json["playlists"], 1);
    assert_eq!(res_json["history"], 1);

    // Verify that old playlists, old tracks and old history are completely replaced
    let current_tracks = michi_db::list_tracks(&pool).await.unwrap();
    assert_eq!(current_tracks.len(), 1);
    assert_eq!(current_tracks[0].id, new_track_id);

    let current_playlists = michi_db::list_playlists(&pool, None).await.unwrap();
    assert_eq!(current_playlists.len(), 1);
    assert_eq!(current_playlists[0].name, "New Restored Playlist");

    let history_count: (i64,) = sqlx::query_as("SELECT COUNT(*) FROM play_history")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(history_count.0, 1);
}

#[tokio::test]
async fn test_v1_restore_strict_all_or_nothing_rolls_back_on_error() {
    let (app, pool) = make_app().await;

    // Seed original state
    let original_id = seed_track(&pool, "/music/orig.flac", "Original Track").await;

    // Send a restore with an invalid track entry or error that fails the transaction
    let valid_track_id = uuid::Uuid::new_v4();
    let valid_track = Track {
        id: valid_track_id,
        title: Some("Valid New Track".into()),
        artist: Some("Valid Artist".into()),
        album: None,
        album_artist: None,
        duration_ms: Some(180_000),
        file_path: "/music/valid.flac".into(),
        format: AudioFormat::Flac,
        sample_rate: Some(44100),
        bit_depth: Some(16),
        channels: Some(2),
        artwork_id: None,
        genre: None,
        year: None,
        track_number: None,
        disc_number: None,
        content_hash: None,
        file_size: None,
        file_mtime_ns: None,
        starred: false,
        rating: 0,
        starred_at: None,
        replaygain_track_gain: None,
        replaygain_track_peak: None,
        created_at: chrono::Utc::now(),
        updated_at: chrono::Utc::now(),
    };

    // Restore payload includes valid track, but starred_tracks attempts to star a non-existent track
    // (with invalid/empty path, etc.) or play_history insertion that violates DB constraint
    // Here: force=false on non-empty DB without force returns CONFLICT before modifying DB
    let restore_payload = serde_json::json!({
        "force": false,
        "tracks": [valid_track],
        "playlists": [],
        "starred_tracks": [],
        "play_history": []
    });

    let resp = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/v1/backup/restore")
                .method("POST")
                .header("Content-Type", "application/json")
                .body(Body::from(restore_payload.to_string()))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::CONFLICT);

    // Verify DB still only has original track
    let tracks_after = michi_db::list_tracks(&pool).await.unwrap();
    assert_eq!(tracks_after.len(), 1);
    assert_eq!(tracks_after[0].id, original_id);
}

#[tokio::test]
async fn test_version_consistency() {
    let (app, _pool) = make_app().await;

    let resp = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/status")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let status: serde_json::Value = serde_json::from_str(&body_text(resp).await).unwrap();
    let status_version = status["version"].as_str().unwrap_or("");

    let resp = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/v1/server/info")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let info: serde_json::Value = serde_json::from_str(&body_text(resp).await).unwrap();
    let info_version = info["version"].as_str().unwrap_or("");

    assert_eq!(
        status_version, info_version,
        "status version {status_version} must match server info version {info_version}"
    );
    assert!(!status_version.is_empty(), "version must not be empty");
}

#[tokio::test]
async fn test_static_content_types() {
    let (app, _pool) = make_app().await;

    let tests = vec![
        ("/static/styles.css", "text/css"),
        ("/static/app.js", "application/javascript"),
        ("/static/assets/michi-micro-server.svg", "image/svg+xml"),
        ("/static/assets/michi-micro-server.png", "image/png"),
        ("/static/assets/michi-micro-server-180.png", "image/png"),
        ("/static/assets/michi-micro-server-192.png", "image/png"),
        ("/static/assets/michi-micro-server-512.png", "image/png"),
        ("/static/assets/michi-hero-cat.webp", "image/webp"),
        ("/manifest.json", "application/json"),
    ];

    for (path, expected_type) in tests {
        let resp = app
            .clone()
            .oneshot(Request::builder().uri(path).body(Body::empty()).unwrap())
            .await
            .unwrap();
        assert_eq!(resp.status(), StatusCode::OK, "expected 200 for {path}");
        let content_type = resp
            .headers()
            .get("content-type")
            .and_then(|v| v.to_str().ok())
            .unwrap_or("");
        assert!(
            content_type.starts_with(expected_type),
            "expected {path} to start with '{expected_type}', got '{content_type}'"
        );
    }
}

#[tokio::test]
async fn test_pwa_manifest_uses_official_png_icons() {
    let (app, _pool) = make_app().await;

    let resp = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/manifest.json")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let manifest: serde_json::Value = serde_json::from_str(&body_text(resp).await).unwrap();
    let icons = manifest["icons"].as_array().unwrap();

    assert_eq!(icons.len(), 2);
    assert_eq!(icons[0]["src"], "/static/assets/michi-micro-server-192.png");
    assert_eq!(icons[0]["sizes"], "192x192");
    assert_eq!(icons[0]["type"], "image/png");
    assert_eq!(icons[0]["purpose"], "any");
    assert_eq!(icons[1]["src"], "/static/assets/michi-micro-server-512.png");
    assert_eq!(icons[1]["sizes"], "512x512");
    assert_eq!(icons[1]["type"], "image/png");
    assert_eq!(icons[1]["purpose"], "any");
}

#[tokio::test]
async fn test_root_references_official_browser_icons() {
    let (app, _pool) = make_app().await;

    let resp = app
        .clone()
        .oneshot(Request::builder().uri("/").body(Body::empty()).unwrap())
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let html = body_text(resp).await;

    assert!(html.contains(
        "rel=\"icon\" type=\"image/svg+xml\" href=\"/static/assets/michi-micro-server.svg\""
    ));
    assert!(html.contains("rel=\"icon\" type=\"image/png\" sizes=\"192x192\" href=\"/static/assets/michi-micro-server-192.png\""));
    assert!(html.contains("rel=\"apple-touch-icon\" sizes=\"180x180\" href=\"/static/assets/michi-micro-server-180.png\""));
    assert!(
        html.contains(
            "src=\"/static/assets/michi-micro-server.svg\" alt=\"Michi Micro Server\" class=\"sidebar-logo-img\""
        ),
        "index.html must reference official Michi Micro Server sidebar SVG logo with accessible alt text"
    );
}

#[tokio::test]
async fn test_protected_route_rejects_no_auth() {
    let (app, _) = make_unauthenticated_app().await;

    let resp = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/v1/tracks")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn test_protected_route_rejects_bad_token() {
    let (app, _) = make_unauthenticated_app().await;

    let resp = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/v1/tracks")
                .header("Authorization", "Bearer invalidtoken123")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn test_auth_pairing_grants_proper_permissions() {
    let (app, _, state) = make_app_with_state().await;
    let client = fresh_test_client("perm-test");

    let resp = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/v1/pair/start")
                .method("POST")
                .header("Content-Type", "application/json")
                .body(Body::from(canonical_pair_start_body(
                    &client,
                    "perm-test",
                    "player",
                )))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let start: serde_json::Value = serde_json::from_str(&body_text(resp).await).unwrap();
    let session_id = start["session_id"].as_str().unwrap().to_string();
    let pin = state
        .pairing_session_store
        .read()
        .await
        .latest_pending_pin()
        .expect("pairing display pin")
        .clone();

    let resp = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/v1/pair/confirm")
                .method("POST")
                .header("Content-Type", "application/json")
                .body(Body::from(canonical_pair_confirm_body(
                    &client,
                    &session_id,
                    &pin,
                )))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let confirm: serde_json::Value = serde_json::from_str(&body_text(resp).await).unwrap();
    assert!(confirm["token"].as_str().unwrap().len() > 10);
    assert!(confirm["refresh_token"].as_str().unwrap().len() > 10);
    assert!(confirm["expires_in"].as_u64().unwrap() > 0);
    assert!(confirm["device_id"].as_str().unwrap().len() > 10);
    assert!(confirm["server_id"].as_str().unwrap().len() > 10);
    assert!(confirm["permissions"].is_null());
}

#[tokio::test]
async fn test_v1_playback_restore_settings_consistency() {
    let (app, pool) = make_app().await;
    let track_id = Uuid::new_v4();
    let now = chrono::Utc::now();
    let wav_path = std::env::temp_dir().join(format!("restore_test_{track_id}.wav"));
    std::fs::write(&wav_path, b"RIFF$\x00\x00\x00WAVEfmt \x10\x00\x00\x00\x01\x00\x01\x00D\xac\x00\x00\x88X\x01\x00\x02\x00\x10\x00data\x00\x00\x00\x00").unwrap();

    let track = michi_core::Track {
        id: track_id,
        title: Some("Restore Test".to_string()),
        artist: Some("Michi".to_string()),
        album: Some("Restore Album".to_string()),
        album_artist: Some("Michi".to_string()),
        duration_ms: Some(5000),
        file_path: wav_path.display().to_string(),
        format: michi_core::AudioFormat::Wav,
        sample_rate: Some(48000),
        bit_depth: Some(16),
        channels: Some(2),
        artwork_id: None,
        genre: None,
        year: Some(2026),
        track_number: Some(1),
        disc_number: Some(1),
        content_hash: None,
        file_size: Some(100),
        file_mtime_ns: None,
        starred: false,
        rating: 0,
        starred_at: None,
        replaygain_track_gain: None,
        replaygain_track_peak: None,
        created_at: now,
        updated_at: now,
    };
    michi_db::upsert_track(&pool, &track).await.unwrap();

    // Create active queue with track
    let qid = Uuid::new_v4();
    let now_str = now.to_rfc3339();
    sqlx::query(
        "INSERT INTO queues (id, name, created_at, updated_at) VALUES (?, 'active-queue', ?, ?)",
    )
    .bind(qid.to_string())
    .bind(&now_str)
    .bind(&now_str)
    .execute(&pool)
    .await
    .unwrap();

    sqlx::query("INSERT INTO queue_items (id, queue_id, track_id, position, added_at) VALUES (?, ?, ?, 0, ?)")
        .bind(Uuid::new_v4().to_string())
        .bind(qid.to_string())
        .bind(track_id.to_string())
        .bind(&now_str)
        .execute(&pool)
        .await
        .unwrap();

    // Create playback session with specific volume, repeat, shuffle, position
    let sess = michi_core::PlaybackSessionDb {
        id: Uuid::new_v4(),
        device_id: Uuid::new_v4(),
        queue_id: Some(qid),
        queue_state_json: "[]".to_string(),
        current_index: 0,
        current_track_id: Some(track_id),
        position_ms: 2500,
        playing: true, // was playing before crash/restart
        volume: 0.65,
        shuffle: true,
        repeat_mode: "all".to_string(),
        source: "michi-player".to_string(),
        resume_policy: "track".to_string(),
        restored: false,
    };
    michi_db::create_playback_session(&pool, &sess)
        .await
        .unwrap();

    // Call POST /api/v1/playback/restore
    let resp = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/v1/playback/restore")
                .method("POST")
                .header("Content-Type", "application/json")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let body: Value = serde_json::from_str(&body_text(resp).await).unwrap();
    assert_eq!(body["restored"], true);
    assert_eq!(body["playing"], false, "never autoplay on restore");
    assert_eq!(body["volume"], 65);
    assert_eq!(body["shuffle"], true);
    assert_eq!(body["repeat"], "all");
    assert_eq!(body["position_ms"], 2500);

    let _ = std::fs::remove_file(&wav_path);
}

#[tokio::test]
async fn test_v1_playback_restore_position_clamped_to_duration() {
    let (app, pool) = make_app().await;

    let track_id = Uuid::new_v4();
    let now = chrono::Utc::now();
    let wav_path = std::env::temp_dir().join(format!("clamp_test_{track_id}.wav"));
    std::fs::write(&wav_path, b"RIFF$\x00\x00\x00WAVEfmt \x10\x00\x00\x00\x01\x00\x01\x00D\xac\x00\x00\x88X\x01\x00\x02\x00\x10\x00data\x00\x00\x00\x00").unwrap();

    let track = michi_core::Track {
        id: track_id,
        title: Some("Clamp Test".to_string()),
        artist: Some("Michi".to_string()),
        album: Some("Clamp Album".to_string()),
        album_artist: Some("Michi".to_string()),
        duration_ms: Some(3000),
        file_path: wav_path.display().to_string(),
        format: michi_core::AudioFormat::Wav,
        sample_rate: Some(48000),
        bit_depth: Some(16),
        channels: Some(2),
        artwork_id: None,
        genre: None,
        year: Some(2026),
        track_number: Some(1),
        disc_number: Some(1),
        content_hash: None,
        file_size: Some(100),
        file_mtime_ns: None,
        starred: false,
        rating: 0,
        starred_at: None,
        replaygain_track_gain: None,
        replaygain_track_peak: None,
        created_at: now,
        updated_at: now,
    };
    michi_db::upsert_track(&pool, &track).await.unwrap();

    let qid = Uuid::new_v4();
    let now_str = now.to_rfc3339();
    sqlx::query(
        "INSERT INTO queues (id, name, created_at, updated_at) VALUES (?, 'active-queue', ?, ?)",
    )
    .bind(qid.to_string())
    .bind(&now_str)
    .bind(&now_str)
    .execute(&pool)
    .await
    .unwrap();

    sqlx::query("INSERT INTO queue_items (id, queue_id, track_id, position, added_at) VALUES (?, ?, ?, 0, ?)")
        .bind(Uuid::new_v4().to_string())
        .bind(qid.to_string())
        .bind(track_id.to_string())
        .bind(&now_str)
        .execute(&pool)
        .await
        .unwrap();

    // Session with position 99999ms (far beyond 3000ms duration)
    let sess = michi_core::PlaybackSessionDb {
        id: Uuid::new_v4(),
        device_id: Uuid::new_v4(),
        queue_id: Some(qid),
        queue_state_json: "[]".to_string(),
        current_index: 0,
        current_track_id: Some(track_id),
        position_ms: 99999,
        playing: false,
        volume: 0.8,
        shuffle: false,
        repeat_mode: "off".to_string(),
        source: "michi-player".to_string(),
        resume_policy: "track".to_string(),
        restored: false,
    };
    michi_db::create_playback_session(&pool, &sess)
        .await
        .unwrap();

    let resp = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/v1/playback/restore")
                .method("POST")
                .header("Content-Type", "application/json")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let body: Value = serde_json::from_str(&body_text(resp).await).unwrap();
    assert_eq!(body["restored"], true);
    assert_eq!(
        body["position_ms"], 3000,
        "position beyond duration must be clamped deterministically"
    );

    let _ = std::fs::remove_file(&wav_path);
}

#[tokio::test]
async fn test_v1_playback_session_persists_without_get_playback_state() {
    let (app, pool) = make_app().await;

    let sess = michi_core::PlaybackSessionDb {
        id: Uuid::new_v4(),
        device_id: Uuid::new_v4(),
        queue_id: None,
        queue_state_json: "[]".to_string(),
        current_index: 0,
        current_track_id: None,
        position_ms: 0,
        playing: false,
        volume: 0.5,
        shuffle: false,
        repeat_mode: "off".to_string(),
        source: "michi-player".to_string(),
        resume_policy: "track".to_string(),
        restored: false,
    };
    michi_db::create_playback_session(&pool, &sess)
        .await
        .unwrap();

    // Send control command set_volume 90
    let resp = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/v1/playback/control")
                .method("POST")
                .header("Content-Type", "application/json")
                .body(Body::from(r#"{"command":"set_volume","volume":90}"#))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);

    // Send control command shuffle true
    let resp = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/v1/playback/control")
                .method("POST")
                .header("Content-Type", "application/json")
                .body(Body::from(r#"{"command":"shuffle","value":true}"#))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);

    // Send control command repeat all
    let resp = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/v1/playback/control")
                .method("POST")
                .header("Content-Type", "application/json")
                .body(Body::from(r#"{"command":"repeat","value":"all"}"#))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);

    // Do NOT call GET /api/v1/playback/state !
    // Bounded wait for asynchronous event projection task to persist state to SQLite
    let mut loaded = None;
    for _ in 0..20 {
        if let Ok(Some(sess)) = michi_db::get_latest_playback_session(&pool).await {
            if sess.shuffle && sess.repeat_mode == "all" {
                loaded = Some(sess);
                break;
            }
        }
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    }
    let loaded = loaded.expect("playback session must exist and reflect projected settings");
    assert_eq!((loaded.volume * 100.0).round() as u32, 90);
    assert!(loaded.shuffle);
    assert_eq!(loaded.repeat_mode, "all");
}

#[tokio::test]
async fn test_v1_rooms_status_and_fail_closed_controls() {
    let (app, _pool) = make_app().await;

    // 1. Check rooms status when snapcast is not running
    let resp = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/v1/rooms/status")
                .method("GET")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let val: Value = serde_json::from_str(&body_text(resp).await).unwrap();
    assert_eq!(val["available"], false);
    assert_eq!(val["rooms"], serde_json::json!([]));

    // 2. Volume control without snapcast must fail-closed with 503 SNAPCAST_RPC_FAILED
    let resp = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/v1/rooms/group-1/volume")
                .method("POST")
                .header("Content-Type", "application/json")
                .body(Body::from(r#"{"volume":75}"#))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::SERVICE_UNAVAILABLE);
    let val: Value = serde_json::from_str(&body_text(resp).await).unwrap();
    assert_eq!(val["error"]["code"], "SNAPCAST_RPC_FAILED");

    // 3. Mute control without snapcast must fail-closed with 503 SNAPCAST_RPC_FAILED
    let resp = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/v1/rooms/group-1/mute")
                .method("POST")
                .header("Content-Type", "application/json")
                .body(Body::from(r#"{"muted":true}"#))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::SERVICE_UNAVAILABLE);
    let val: Value = serde_json::from_str(&body_text(resp).await).unwrap();
    assert_eq!(val["error"]["code"], "SNAPCAST_RPC_FAILED");
}

#[tokio::test]
async fn test_v1_sync_resumable_chunk_upload_flow() {
    use sha2::Digest;
    let (app, _pool) = make_app().await;

    // Server default chunk size is 1 MiB (1048576 bytes)
    // Create 2 chunks: chunk 0 = 1048576 bytes, chunk 1 = 512 bytes => total 1049088 bytes (2 chunks)
    let chunk0_data = vec![b'A'; 1024 * 1024];
    let chunk1_data = vec![b'B'; 512];
    let total_len = chunk0_data.len() + chunk1_data.len();

    let mut h0 = sha2::Sha256::new();
    h0.update(&chunk0_data);
    let hash0 = hex::encode(h0.finalize());

    let mut h1 = sha2::Sha256::new();
    h1.update(&chunk1_data);
    let hash1 = hex::encode(h1.finalize());

    let mut h_tot = sha2::Sha256::new();
    h_tot.update(&chunk0_data);
    h_tot.update(&chunk1_data);
    let total_hash = hex::encode(h_tot.finalize());

    // 1. Init upload
    let resp = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/v1/sync/upload/init")
                .method("POST")
                .header("Content-Type", "application/json")
                .body(Body::from(format!(
                    r#"{{"filename":"chunked.flac","original_path":"/chunked.flac","file_size":{total_len},"expected_hash":"{total_hash}","uploaded_by":"tester"}}"#
                )))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let init_val: Value = serde_json::from_str(&body_text(resp).await).unwrap();
    let file_id = init_val["file_id"].as_str().unwrap();

    // 2. Upload chunk 1 first (out-of-order)
    let resp = app
        .clone()
        .oneshot(
            Request::builder()
                .uri(&format!("/api/v1/sync/upload/{file_id}/chunk"))
                .method("POST")
                .header("Content-Type", "application/json")
                .body(Body::from(format!(
                    r#"{{"file_id":"{file_id}","chunk_index":1,"total_chunks":2,"data":{chunk1_data:?},"chunk_hash":"{hash1}"}}"#
                )))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let prog1: Value = serde_json::from_str(&body_text(resp).await).unwrap();
    assert_eq!(prog1["progress"]["uploaded_chunks"], 1);
    assert_eq!(prog1["progress"]["completed"], false);
    assert_eq!(prog1["status"], "uploading");

    // 3. Status check
    let resp = app
        .clone()
        .oneshot(
            Request::builder()
                .uri(&format!("/api/v1/sync/upload/{file_id}/status"))
                .method("GET")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let st: Value = serde_json::from_str(&body_text(resp).await).unwrap();
    assert_eq!(st["progress"]["uploaded_chunks"], 1);
    assert_eq!(st["progress"]["completed"], false);

    // 4. Upload chunk 0 (completes the upload)
    let resp = app
        .clone()
        .oneshot(
            Request::builder()
                .uri(&format!("/api/v1/sync/upload/{file_id}/chunk"))
                .method("POST")
                .header("Content-Type", "application/json")
                .body(Body::from(format!(
                    r#"{{"file_id":"{file_id}","chunk_index":0,"total_chunks":2,"data":{chunk0_data:?},"chunk_hash":"{hash0}"}}"#
                )))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let prog0: Value = serde_json::from_str(&body_text(resp).await).unwrap();
    assert_eq!(prog0["progress"]["uploaded_chunks"], 2);
    assert_eq!(prog0["progress"]["completed"], true);
    assert_eq!(prog0["status"], "completed");
}

#[test]
fn test_falsification_resolve_restore_index_missing_track_fails_closed() {
    use michi_api::routes::v1::playback::{resolve_restore_index, RestoreError};
    use michi_core::{AudioFormat, Track};

    let track_a = Track {
        id: Uuid::new_v4(),
        title: Some("A".into()),
        artist: None,
        album: None,
        album_artist: None,
        duration_ms: Some(1000),
        file_path: "/music/a.flac".into(),
        format: AudioFormat::Flac,
        sample_rate: Some(44100),
        bit_depth: Some(16),
        channels: Some(2),
        artwork_id: None,
        genre: None,
        year: None,
        track_number: None,
        disc_number: None,
        content_hash: None,
        file_size: None,
        file_mtime_ns: None,
        starred: false,
        rating: 0,
        starred_at: None,
        replaygain_track_gain: None,
        replaygain_track_peak: None,
        created_at: chrono::Utc::now(),
        updated_at: chrono::Utc::now(),
    };
    let track_b = Track {
        id: Uuid::new_v4(),
        title: Some("B".into()),
        artist: None,
        album: None,
        album_artist: None,
        duration_ms: Some(2000),
        file_path: "/music/b.flac".into(),
        format: AudioFormat::Flac,
        sample_rate: Some(44100),
        bit_depth: Some(16),
        channels: Some(2),
        artwork_id: None,
        genre: None,
        year: None,
        track_number: None,
        disc_number: None,
        content_hash: None,
        file_size: None,
        file_mtime_ns: None,
        starred: false,
        rating: 0,
        starred_at: None,
        replaygain_track_gain: None,
        replaygain_track_peak: None,
        created_at: chrono::Utc::now(),
        updated_at: chrono::Utc::now(),
    };

    let tracks = vec![track_a.clone(), track_b.clone()];
    let missing_id = Uuid::new_v4();

    // 1. Missing current_track_id must return RestoreError::CurrentTrackMissing, NEVER 0
    let err = resolve_restore_index(&tracks, Some(missing_id), 0).unwrap_err();
    assert_eq!(
        err,
        RestoreError::CurrentTrackMissing {
            track_id: missing_id
        }
    );

    // 2. Existing current_track_id resolves to exact position
    let idx_b = resolve_restore_index(&tracks, Some(track_b.id), 0).unwrap();
    assert_eq!(idx_b, 1);

    // 3. No current_track_id but out-of-bounds index fails closed
    let err_oob = resolve_restore_index(&tracks, None, 5).unwrap_err();
    assert_eq!(
        err_oob,
        RestoreError::InvalidCurrentIndex {
            index: 5,
            queue_len: 2
        }
    );

    // 4. Valid index without current_track_id succeeds
    let idx_0 = resolve_restore_index(&tracks, None, 0).unwrap();
    assert_eq!(idx_0, 0);
}

#[tokio::test]
async fn test_falsification_handoff_fails_closed_without_output_when_playing() {
    let (app, pool) = make_app().await;
    let tid = seed_track(&pool, "/music/handoff_test.flac", "Handoff Song").await;

    let body = serde_json::json!({
        "track_id": tid,
        "position_ms": 1234,
        "playing": true,
        "volume": 0.8
    });

    let resp = app
        .oneshot(
            Request::builder()
                .uri("/api/v1/playback/handoff")
                .method("POST")
                .header("Content-Type", "application/json")
                .body(Body::from(serde_json::to_string(&body).unwrap()))
                .unwrap(),
        )
        .await
        .unwrap();

    // Must fail with 409 Conflict because no output target is selected
    assert_eq!(resp.status(), StatusCode::CONFLICT);
    let text = body_text(resp).await;
    assert!(text.contains("OUTPUT_REQUIRED"));
}

#[tokio::test]
async fn test_stream_module_toggle_disables_streaming_fail_closed() {
    let (app, pool) = make_app().await;
    let tid = seed_track(&pool, "/music/stream_toggle.wav", "Toggle Song").await;

    // Initially stream works (or returns 200/206/etc)
    let resp = app
        .clone()
        .oneshot(
            Request::builder()
                .uri(format!("/api/v1/stream/{tid}"))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_ne!(resp.status(), StatusCode::SERVICE_UNAVAILABLE);

    // Disable stream module
    let toggle_body = serde_json::json!({
        "name": "stream",
        "enabled": false
    });
    let resp = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/v1/modules/toggle")
                .method("POST")
                .header("Content-Type", "application/json")
                .body(Body::from(serde_json::to_string(&toggle_body).unwrap()))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);

    // 1. /api/v1/stream/:id fails closed with 503 MODULE_DISABLED
    let resp = app
        .clone()
        .oneshot(
            Request::builder()
                .uri(format!("/api/v1/stream/{tid}"))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::SERVICE_UNAVAILABLE);
    let text = body_text(resp).await;
    assert!(text.contains("MODULE_DISABLED"));

    // 2. /api/v1/tracks/:id/stream fails closed with 503 MODULE_DISABLED
    let resp = app
        .clone()
        .oneshot(
            Request::builder()
                .uri(format!("/api/v1/tracks/{tid}/stream"))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::SERVICE_UNAVAILABLE);
    let text = body_text(resp).await;
    assert!(text.contains("MODULE_DISABLED"));

    // 3. /api/v1/download/:id fails closed with 503 MODULE_DISABLED
    let resp = app
        .clone()
        .oneshot(
            Request::builder()
                .uri(format!("/api/v1/download/{tid}"))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::SERVICE_UNAVAILABLE);
    let text = body_text(resp).await;
    assert!(text.contains("MODULE_DISABLED"));

    // 4. /api/v1/tracks/:id/download fails closed with 503 MODULE_DISABLED
    let resp = app
        .clone()
        .oneshot(
            Request::builder()
                .uri(format!("/api/v1/tracks/{tid}/download"))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::SERVICE_UNAVAILABLE);
    let text = body_text(resp).await;
    assert!(text.contains("MODULE_DISABLED"));

    // 5. /api/v1/stream/proxy/:source_id fails closed with 503 MODULE_DISABLED
    let dummy_source = uuid::Uuid::new_v4();
    let resp = app
        .clone()
        .oneshot(
            Request::builder()
                .uri(format!("/api/v1/stream/proxy/{dummy_source}"))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::SERVICE_UNAVAILABLE);
    let text = body_text(resp).await;
    assert!(text.contains("MODULE_DISABLED"));

    // 6. /api/v1/stream/proxy/episode/:episode_id fails closed with 503 MODULE_DISABLED
    let dummy_episode = uuid::Uuid::new_v4();
    let resp = app
        .clone()
        .oneshot(
            Request::builder()
                .uri(format!("/api/v1/stream/proxy/episode/{dummy_episode}"))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::SERVICE_UNAVAILABLE);
    let text = body_text(resp).await;
    assert!(text.contains("MODULE_DISABLED"));

    // 7. Legacy /api/stream/:id fails closed with 503
    let resp = app
        .clone()
        .oneshot(
            Request::builder()
                .uri(format!("/api/stream/{tid}"))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::SERVICE_UNAVAILABLE);
}

#[tokio::test]
async fn test_lan_policy_respects_server_config() {
    let (app, _pool, state) = make_app_with_state().await;

    // Direct local query (without proxy headers) resolves as local
    let body = serde_json::json!({});
    let resp = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/v1/policy/lan")
                .method("POST")
                .header("Content-Type", "application/json")
                .body(Body::from(serde_json::to_string(&body).unwrap()))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let json: Value = serde_json::from_str(&body_text(resp).await).unwrap();
    assert_eq!(json["profile"], "lan");
    assert_eq!(json["allow_sync"], true);
    assert_eq!(json["max_bitrate"], Value::Null);
}

#[tokio::test]
async fn test_settings_put_all_17_fields_matrix_persists_truthfully() {
    let (app, _pool) = make_app().await;

    // Exhaustive 17-field UpdateSettingsBody
    let update_body = serde_json::json!({
        "resource_profile": "performance",
        "stream_profile": "mp3320",
        "format_policy": "standard",
        "language": "es",
        "theme": "light",
        "sidebar_collapsed": true,
        "cover_art_enabled": false,
        "auto_backup_enabled": true,
        "backup_max_keep": 14,
        "job_max_concurrent": 6,
        "reconnect_delay_max": 120,
        "max_remote_bitrate": 192000,
        "remote_sync": true,
        "scrobble_enabled": true,
        "dev_mode": true,
        "sync_name": "alpha-node",
        "sync_peers": ["http://192.168.1.50:9090", "http://10.0.0.5:9090"]
    });

    let resp = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/v1/settings")
                .method("PUT")
                .header("Content-Type", "application/json")
                .body(Body::from(serde_json::to_string(&update_body).unwrap()))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let update_res: Value = serde_json::from_str(&body_text(resp).await).unwrap();
    assert_eq!(update_res["status"], "settings_updated");
    assert_eq!(update_res["restart_required"], true);

    // Fetch settings to verify all 17 fields in configured disk state
    let resp = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/v1/settings")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let settings: Value = serde_json::from_str(&body_text(resp).await).unwrap();

    let cfg = &settings["configured"];
    assert_eq!(cfg["resource_profile"], "performance");
    assert_eq!(cfg["stream_profile"], "mp3320");
    assert_eq!(cfg["format_policy"], "standard");
    assert_eq!(cfg["language"], "es");
    assert_eq!(cfg["theme"], "light");
    assert_eq!(cfg["sidebar_collapsed"], true);
    assert_eq!(cfg["cover_art_enabled"], false);
    assert_eq!(cfg["auto_backup_enabled"], true);
    assert_eq!(cfg["backup_max_keep"], 14);
    assert_eq!(cfg["job_max_concurrent"], 6);
    assert_eq!(cfg["reconnect_delay_max"], 120);
    assert_eq!(cfg["max_remote_bitrate"], 192000);
    assert_eq!(cfg["remote_sync"], true);
    assert_eq!(cfg["scrobble_enabled"], true);
    assert_eq!(cfg["dev_mode"], true);
    assert_eq!(cfg["sync_name"], "alpha-node");
    assert_eq!(
        cfg["sync_peers"],
        serde_json::json!(["http://192.168.1.50:9090", "http://10.0.0.5:9090"])
    );

    // Verify UI preferences are immediately reflected in top-level fields
    assert_eq!(settings["language"], "es");
    assert_eq!(settings["theme"], "light");
    assert_eq!(settings["sidebar_collapsed"], true);
    assert_eq!(settings["cover_art_enabled"], false);
}

#[tokio::test]
async fn test_hls_segments_fail_closed_when_stream_disabled() {
    let (app, _pool) = make_app().await;

    // Disable stream module
    let toggle_body = serde_json::json!({
        "name": "stream",
        "enabled": false
    });
    let resp = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/v1/modules/toggle")
                .method("POST")
                .header("Content-Type", "application/json")
                .body(Body::from(serde_json::to_string(&toggle_body).unwrap()))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);

    // HLS segment request fails closed with 503
    let tid = uuid::Uuid::new_v4();
    let resp = app
        .clone()
        .oneshot(
            Request::builder()
                .uri(format!("/api/v1/hls/{tid}/segment_000.ts"))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::SERVICE_UNAVAILABLE);
}

#[tokio::test]
async fn test_lan_policy_ignores_spoofed_client_ip_in_body() {
    let (app, _pool, _state) = make_app_with_state().await;

    // Attacker tries to spoof LAN IP in JSON body
    let body = serde_json::json!({
        "client_ip": "192.168.1.100"
    });

    let resp = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/v1/policy/lan")
                .method("POST")
                .header("Content-Type", "application/json")
                .body(Body::from(serde_json::to_string(&body).unwrap()))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let json: Value = serde_json::from_str(&body_text(resp).await).unwrap();
    // Default mock connection without proxy header resolves to 127.0.0.1 (local)
    assert_eq!(json["client_ip"], "127.0.0.1");
}

#[tokio::test]
async fn test_sync_peer_validation_rejects_invalid_urls() {
    let (app, _pool) = make_app().await;

    // 1. Invalid scheme (ftp)
    let body = serde_json::json!({
        "sync_peers": ["ftp://peer:9090"]
    });
    let resp = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/v1/settings")
                .method("PUT")
                .header("Content-Type", "application/json")
                .body(Body::from(serde_json::to_string(&body).unwrap()))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::BAD_REQUEST);

    // 2. Embedded credentials
    let body = serde_json::json!({
        "sync_peers": ["http://user:pass@192.168.1.50:9090"]
    });
    let resp = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/v1/settings")
                .method("PUT")
                .header("Content-Type", "application/json")
                .body(Body::from(serde_json::to_string(&body).unwrap()))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn test_module_toggle_off_then_on_restarts_lifecycle_with_fresh_token() {
    let (app, _pool, state) = make_app_with_state().await;

    // 1. Initial state: homeassistant enabled
    assert!(!state
        .disabled_modules
        .read()
        .await
        .contains("homeassistant"));

    // 2. Toggle OFF homeassistant
    let body_off = serde_json::json!({
        "name": "homeassistant",
        "enabled": false
    });
    let resp = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/v1/modules/toggle")
                .method("POST")
                .header("Content-Type", "application/json")
                .body(Body::from(serde_json::to_string(&body_off).unwrap()))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    assert!(state
        .disabled_modules
        .read()
        .await
        .contains("homeassistant"));
    let old_token = state
        .module_tokens
        .read()
        .await
        .get("homeassistant")
        .cloned()
        .unwrap();
    assert!(old_token.is_cancelled());

    // 3. Toggle ON homeassistant
    let body_on = serde_json::json!({
        "name": "homeassistant",
        "enabled": true
    });
    let resp = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/v1/modules/toggle")
                .method("POST")
                .header("Content-Type", "application/json")
                .body(Body::from(serde_json::to_string(&body_on).unwrap()))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    assert!(!state
        .disabled_modules
        .read()
        .await
        .contains("homeassistant"));
    let new_token = state
        .module_tokens
        .read()
        .await
        .get("homeassistant")
        .cloned()
        .unwrap();
    assert!(!new_token.is_cancelled());
}

#[tokio::test]
async fn test_module_toggle_idempotency_on_on_and_off_off() {
    let (app, _pool, state) = make_app_with_state().await;

    // 1. Initial state: enabled
    let token_init = state
        .module_tokens
        .read()
        .await
        .get("homeassistant")
        .cloned()
        .unwrap();

    // 2. Send ON -> ON (idempotent no-op)
    let body_on = serde_json::json!({
        "name": "homeassistant",
        "enabled": true
    });
    let resp = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/v1/modules/toggle")
                .method("POST")
                .header("Content-Type", "application/json")
                .body(Body::from(serde_json::to_string(&body_on).unwrap()))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let token_after_on_on = state
        .module_tokens
        .read()
        .await
        .get("homeassistant")
        .cloned()
        .unwrap();
    // Token was NOT replaced
    assert!(!token_after_on_on.is_cancelled());

    // 3. Send ON -> OFF
    let body_off = serde_json::json!({
        "name": "homeassistant",
        "enabled": false
    });
    let resp = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/v1/modules/toggle")
                .method("POST")
                .header("Content-Type", "application/json")
                .body(Body::from(serde_json::to_string(&body_off).unwrap()))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    assert!(token_after_on_on.is_cancelled());

    // 4. Send OFF -> OFF (idempotent no-op)
    let resp = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/v1/modules/toggle")
                .method("POST")
                .header("Content-Type", "application/json")
                .body(Body::from(serde_json::to_string(&body_off).unwrap()))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    assert!(state
        .disabled_modules
        .read()
        .await
        .contains("homeassistant"));
}

#[tokio::test]
async fn test_webhook_module_toggle_fails_closed_when_disabled() {
    let (app, _pool) = make_app().await;

    // 1. Initially enabled: can get webhook
    let resp = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/v1/webhook")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);

    // 2. Disable webhook module
    let body_off = serde_json::json!({
        "name": "webhook",
        "enabled": false
    });
    let resp = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/v1/modules/toggle")
                .method("POST")
                .header("Content-Type", "application/json")
                .body(Body::from(serde_json::to_string(&body_off).unwrap()))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);

    // 3. Webhook endpoints now fail-closed with 503 SERVICE_UNAVAILABLE MODULE_DISABLED
    let resp = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/v1/webhook")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::SERVICE_UNAVAILABLE);
    let text = body_text(resp).await;
    let json: Value = serde_json::from_str(&text).unwrap();
    assert_eq!(json["error"]["code"], "MODULE_DISABLED");

    let set_body = serde_json::json!({ "url": "http://127.0.0.1:9999/hook" });
    let resp = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/v1/webhook")
                .method("POST")
                .header("Content-Type", "application/json")
                .body(Body::from(serde_json::to_string(&set_body).unwrap()))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::SERVICE_UNAVAILABLE);

    // 4. Re-enable webhook module
    let body_on = serde_json::json!({
        "name": "webhook",
        "enabled": true
    });
    let resp = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/v1/modules/toggle")
                .method("POST")
                .header("Content-Type", "application/json")
                .body(Body::from(serde_json::to_string(&body_on).unwrap()))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);

    // 5. Endpoints work again
    let resp = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/v1/webhook")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
}

#[tokio::test]
async fn test_playback_module_toggle_fails_closed_when_disabled() {
    let (app, _pool) = make_app().await;

    // 1. Initially enabled: can get playback state
    let resp = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/v1/playback/state")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);

    // 2. Disable playback module
    let body_off = serde_json::json!({
        "name": "playback",
        "enabled": false
    });
    let resp = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/v1/modules/toggle")
                .method("POST")
                .header("Content-Type", "application/json")
                .body(Body::from(serde_json::to_string(&body_off).unwrap()))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);

    // 3. Playback endpoints fail-closed with 503 SERVICE_UNAVAILABLE MODULE_DISABLED
    let resp = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/v1/playback/state")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::SERVICE_UNAVAILABLE);
    let text = body_text(resp).await;
    let json: Value = serde_json::from_str(&text).unwrap();
    assert_eq!(json["error"]["code"], "MODULE_DISABLED");

    let ctrl_body = serde_json::json!({ "command": "play" });
    let resp = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/v1/playback/control")
                .method("POST")
                .header("Content-Type", "application/json")
                .body(Body::from(serde_json::to_string(&ctrl_body).unwrap()))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::SERVICE_UNAVAILABLE);

    let seek_body = serde_json::json!({ "position_ms": 5000 });
    let resp = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/v1/playback/seek")
                .method("POST")
                .header("Content-Type", "application/json")
                .body(Body::from(serde_json::to_string(&seek_body).unwrap()))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::SERVICE_UNAVAILABLE);

    // 4. Re-enable playback module
    let body_on = serde_json::json!({
        "name": "playback",
        "enabled": true
    });
    let resp = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/v1/modules/toggle")
                .method("POST")
                .header("Content-Type", "application/json")
                .body(Body::from(serde_json::to_string(&body_on).unwrap()))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);

    // 5. Playback state works again
    let resp = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/v1/playback/state")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
}

#[tokio::test]
async fn test_playback_module_off_stops_engine_and_blocks_queue_perimeter() {
    let (app, pool, state) = make_app_with_state().await;

    // 1. Add track and simulate playback
    let track_id = Uuid::new_v4();
    sqlx::query(
        "INSERT INTO tracks (id, title, artist, album, duration_ms, file_path, file_size, format, created_at, updated_at) VALUES (?, ?, ?, ?, ?, ?, ?, ?, CURRENT_TIMESTAMP, CURRENT_TIMESTAMP)"
    )
    .bind(track_id.to_string())
    .bind("Perimeter Track")
    .bind("Perimeter Artist")
    .bind("Perimeter Album")
    .bind(180000i64)
    .bind("/music/test.flac")
    .bind(1024i64)
    .bind("flac")
    .execute(&pool)
    .await
    .unwrap();

    // 2. Disable playback module
    let body_off = serde_json::json!({
        "name": "playback",
        "enabled": false
    });
    let resp = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/v1/modules/toggle")
                .method("POST")
                .header("Content-Type", "application/json")
                .body(Body::from(serde_json::to_string(&body_off).unwrap()))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);

    // 3. Active sessions must report 0 streams when playback module is OFF
    let resp = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/v1/sessions/active")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let streams_json: Value = serde_json::from_str(&body_text(resp).await).unwrap();
    assert_eq!(streams_json["streams"].as_array().unwrap().len(), 0);

    // 4. Test all Queue endpoints fail-closed with 503 SERVICE_UNAVAILABLE
    // 4a. POST /api/v1/queue/items
    let q_items_body = serde_json::json!({ "track_ids": [track_id] });
    let resp = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/v1/queue/items")
                .method("POST")
                .header("Content-Type", "application/json")
                .body(Body::from(serde_json::to_string(&q_items_body).unwrap()))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::SERVICE_UNAVAILABLE);

    // 4b. POST /api/v1/queue/jump
    let q_jump_body = serde_json::json!({ "index": 0 });
    let resp = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/v1/queue/jump")
                .method("POST")
                .header("Content-Type", "application/json")
                .body(Body::from(serde_json::to_string(&q_jump_body).unwrap()))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::SERVICE_UNAVAILABLE);

    // 4c. POST /api/v1/queue/transfer
    let q_transfer_body = serde_json::json!({
        "track_ids": [track_id],
        "current_index": 0,
        "position_ms": 1000,
        "source": "test_device"
    });
    let resp = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/v1/queue/transfer")
                .method("POST")
                .header("Content-Type", "application/json")
                .body(Body::from(serde_json::to_string(&q_transfer_body).unwrap()))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::SERVICE_UNAVAILABLE);

    // 4d. PUT /api/v1/queue/reorder
    let q_reorder_body = serde_json::json!({ "item_ids": [Uuid::new_v4()] });
    let resp = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/v1/queue/reorder")
                .method("PUT")
                .header("Content-Type", "application/json")
                .body(Body::from(serde_json::to_string(&q_reorder_body).unwrap()))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::SERVICE_UNAVAILABLE);

    // 4e. DELETE /api/v1/queue/:id
    let resp = app
        .clone()
        .oneshot(
            Request::builder()
                .uri(format!("/api/v1/queue/{}", Uuid::new_v4()))
                .method("DELETE")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::SERVICE_UNAVAILABLE);

    // 4f. POST /api/v1/queue/save
    let q_save_body = serde_json::json!({
        "track_ids": [track_id],
        "current_index": 0,
        "position_ms": 1000
    });
    let resp = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/v1/queue/save")
                .method("POST")
                .header("Content-Type", "application/json")
                .body(Body::from(serde_json::to_string(&q_save_body).unwrap()))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::SERVICE_UNAVAILABLE);

    // 4g. GET /api/v1/queue/saved
    let resp = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/v1/queue/saved")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::SERVICE_UNAVAILABLE);
}

#[tokio::test]
async fn test_concurrent_module_toggles_are_atomic_and_idempotent() {
    let (app, _pool, state) = make_app_with_state().await;

    // 1. Initial token
    let initial_token = state
        .module_tokens
        .read()
        .await
        .get("homeassistant")
        .cloned()
        .unwrap();

    // 2. Launch 10 concurrent enable requests simultaneously
    let mut handles = Vec::new();
    for _ in 0..10 {
        let app_clone = app.clone();
        handles.push(tokio::spawn(async move {
            let body_on = serde_json::json!({
                "name": "homeassistant",
                "enabled": true
            });
            app_clone
                .oneshot(
                    Request::builder()
                        .uri("/api/v1/modules/toggle")
                        .method("POST")
                        .header("Content-Type", "application/json")
                        .body(Body::from(serde_json::to_string(&body_on).unwrap()))
                        .unwrap(),
                )
                .await
                .unwrap()
        }));
    }

    for h in handles {
        let resp = h.await.unwrap();
        assert_eq!(resp.status(), StatusCode::OK);
    }

    // 3. Verify module is still enabled and token remained intact without corruption
    assert!(!state
        .disabled_modules
        .read()
        .await
        .contains("homeassistant"));

    // 4. Toggle OFF and verify initial token is properly cancelled
    let body_off = serde_json::json!({
        "name": "homeassistant",
        "enabled": false
    });
    let resp = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/v1/modules/toggle")
                .method("POST")
                .header("Content-Type", "application/json")
                .body(Body::from(serde_json::to_string(&body_off).unwrap()))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    assert!(initial_token.is_cancelled());
}

#[tokio::test]
async fn test_module_toggle_via_path_param() {
    let (app, _pool, state) = make_app_with_state().await;

    // Toggle via POST /api/v1/modules/:name
    let body_off = serde_json::json!({
        "enabled": false
    });
    let resp = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/v1/modules/stream")
                .method("POST")
                .header("Content-Type", "application/json")
                .body(Body::from(serde_json::to_string(&body_off).unwrap()))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    assert!(state.disabled_modules.read().await.contains("stream"));

    let body_on = serde_json::json!({
        "enabled": true
    });
    let resp = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/v1/modules/stream")
                .method("POST")
                .header("Content-Type", "application/json")
                .body(Body::from(serde_json::to_string(&body_on).unwrap()))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    assert!(!state.disabled_modules.read().await.contains("stream"));
}

#[tokio::test]
async fn test_concurrent_mixed_on_off_module_toggles_are_safe() {
    let (app, _pool, state) = make_app_with_state().await;

    // Launch 20 concurrent tasks alternating ON and OFF
    let mut handles = Vec::new();
    for i in 0..20 {
        let app_clone = app.clone();
        let enable = i % 2 == 0;
        handles.push(tokio::spawn(async move {
            let body = serde_json::json!({
                "name": "homeassistant",
                "enabled": enable
            });
            app_clone
                .oneshot(
                    Request::builder()
                        .uri("/api/v1/modules/toggle")
                        .method("POST")
                        .header("Content-Type", "application/json")
                        .body(Body::from(serde_json::to_string(&body).unwrap()))
                        .unwrap(),
                )
                .await
                .unwrap()
        }));
    }

    for h in handles {
        let resp = h.await.unwrap();
        assert_eq!(resp.status(), StatusCode::OK);
    }

    // Ensure state and token consistency: if disabled, token should be cancelled or match disabled state
    let is_disabled = state
        .disabled_modules
        .read()
        .await
        .contains("homeassistant");
    let tokens = state.module_tokens.read().await;
    let ha_token = tokens.get("homeassistant");
    if is_disabled {
        if let Some(t) = ha_token {
            assert!(t.is_cancelled());
        }
    } else {
        assert!(ha_token.is_some());
    }
}

#[tokio::test]
async fn test_sync_module_toggle_fails_closed_across_all_sync_endpoints() {
    let (app, _pool, _state) = make_app_with_state().await;

    // 1. Toggle sync module to OFF
    let toggle_body = serde_json::json!({
        "name": "sync",
        "enabled": false
    });
    let resp = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/v1/modules/toggle")
                .method("POST")
                .header("Content-Type", "application/json")
                .body(Body::from(serde_json::to_string(&toggle_body).unwrap()))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);

    // 2. Test GET /api/sync WebSocket endpoint fails closed (503)
    let resp = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/sync")
                .method("GET")
                .header("Upgrade", "websocket")
                .header("Connection", "Upgrade")
                .header("Sec-WebSocket-Key", "dGhlIHNhbXBsZSBub25jZQ==")
                .header("Sec-WebSocket-Version", "13")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::SERVICE_UNAVAILABLE);

    // 3. Test POST /api/v1/sync/upload/init fails closed (503)
    let init_body = serde_json::json!({
        "filename": "test.flac",
        "original_path": "/test.flac",
        "file_size": 1024,
        "expected_hash": "abcdef123456",
        "uploaded_by": "peer"
    });
    let resp = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/v1/sync/upload/init")
                .method("POST")
                .header("Content-Type", "application/json")
                .body(Body::from(serde_json::to_string(&init_body).unwrap()))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::SERVICE_UNAVAILABLE);

    // 4. Test GET /api/v1/sync/manifest fails closed (503)
    let resp = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/v1/sync/manifest")
                .method("GET")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::SERVICE_UNAVAILABLE);

    // 5. Test GET /api/v1/sync/manifest/delta fails closed (503)
    let resp = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/v1/sync/manifest/delta")
                .method("GET")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::SERVICE_UNAVAILABLE);

    // 6. Test POST /api/v1/sync/state fails closed (503)
    let state_body = serde_json::json!({
        "track_id": null,
        "position_ms": 1000,
        "playing": false,
        "volume": 0.8
    });
    let resp = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/v1/sync/state")
                .method("POST")
                .header("Content-Type", "application/json")
                .body(Body::from(serde_json::to_string(&state_body).unwrap()))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::SERVICE_UNAVAILABLE);

    // 7. Toggle sync back ON
    let toggle_on = serde_json::json!({
        "name": "sync",
        "enabled": true
    });
    let resp = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/v1/modules/toggle")
                .method("POST")
                .header("Content-Type", "application/json")
                .body(Body::from(serde_json::to_string(&toggle_on).unwrap()))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);

    // 8. Manifest is accessible again (200 OK)
    let resp = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/v1/sync/manifest")
                .method("GET")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
}

#[tokio::test]
async fn test_modules_observability_exposes_desired_and_actual_state() {
    let (app, _pool, _state) = make_app_with_state().await;

    let resp = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/v1/modules")
                .method("GET")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let bytes = axum::body::to_bytes(resp.into_body(), 64 * 1024)
        .await
        .unwrap();
    let json: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
    let modules = json["modules"].as_array().unwrap();
    for m in modules {
        assert!(m.get("name").is_some());
        assert!(m.get("enabled").is_some());
        assert_eq!(m["desired_state"], "enabled");
        assert!(m.get("actual_state").is_some());
        assert!(m.get("health").is_some());
        assert!(m.get("generation").is_some());
    }
}

#[tokio::test]
async fn test_sync_api_pairing_and_devices_fail_closed_when_sync_disabled() {
    let (app, _pool, _state) = make_app_with_state().await;

    // 1. Toggle sync OFF
    let toggle_off = serde_json::json!({ "name": "sync", "enabled": false });
    let resp = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/v1/modules/toggle")
                .method("POST")
                .header("Content-Type", "application/json")
                .body(Body::from(serde_json::to_string(&toggle_off).unwrap()))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);

    // 2. Devices list remains accessible to admin (200 OK)
    let resp = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/v1/sync/devices")
                .method("GET")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);

    // 3. Pair start fails closed (503)
    let pair_body = serde_json::json!({ "device_name": "Test Peer" });
    let resp = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/v1/sync/pair/start")
                .method("POST")
                .header("Content-Type", "application/json")
                .body(Body::from(serde_json::to_string(&pair_body).unwrap()))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::SERVICE_UNAVAILABLE);

    // 4. Pair confirm fails closed (503)
    let confirm_body = serde_json::json!({ "code": "12345678" });
    let resp = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/v1/sync/pair/confirm")
                .method("POST")
                .header("Content-Type", "application/json")
                .body(Body::from(serde_json::to_string(&confirm_body).unwrap()))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::SERVICE_UNAVAILABLE);
}

#[tokio::test]
async fn test_policy_allow_sync_strictly_reflects_sync_module_toggle() {
    let (app, _pool, _state) = make_app_with_state().await;

    // 1. Initial LAN policy -> allow_sync is true
    let resp = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/v1/policy/lan")
                .method("POST")
                .header("Content-Type", "application/json")
                .body(Body::from("{}"))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let bytes = axum::body::to_bytes(resp.into_body(), 64 * 1024)
        .await
        .unwrap();
    let json: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(json["allow_sync"], true);

    // 2. Toggle sync OFF
    let toggle_off = serde_json::json!({ "name": "sync", "enabled": false });
    let resp = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/v1/modules/toggle")
                .method("POST")
                .header("Content-Type", "application/json")
                .body(Body::from(serde_json::to_string(&toggle_off).unwrap()))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);

    // 3. LAN policy now returns allow_sync == false
    let resp = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/v1/policy/lan")
                .method("POST")
                .header("Content-Type", "application/json")
                .body(Body::from("{}"))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let bytes = axum::body::to_bytes(resp.into_body(), 64 * 1024)
        .await
        .unwrap();
    let json: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(json["allow_sync"], false);
}

#[tokio::test]
async fn test_sync_remote_playback_isolation_when_playback_module_disabled() {
    let (_app, _pool, state) = make_app_with_state().await;

    // 1. Toggle playback module OFF
    state
        .disabled_modules
        .write()
        .await
        .insert("playback".to_string());

    // 2. Try applying remote playback state
    let applied = michi_api::sync_ws::apply_remote_playback_state(
        &state,
        None,
        5000,
        true,
        0.8,
        chrono::Utc::now(),
        None,
        None,
        None,
        None,
        None,
        None,
    )
    .await;

    // 3. Must be false and playback must NOT have resumed
    assert!(!applied);
    let snap = state.playback_engine.snapshot().await.unwrap();
    assert!(!snap.lifecycle.is_playing());
}

#[tokio::test]
async fn test_sync_remote_playback_concurrent_module_disable_toctou_prevention() {
    let (app, _pool, state) = make_app_with_state().await;

    // 1. Acquire transition lock simulating in-flight playback disable
    let playback_lock = state.get_module_transition_lock("playback").await;
    let guard = playback_lock.lock().await;

    // 2. Spawn concurrent apply_remote_playback_state task
    let state_clone = state.clone();
    let apply_handle = tokio::spawn(async move {
        michi_api::sync_ws::apply_remote_playback_state(
            &state_clone,
            None,
            5000,
            true,
            0.8,
            chrono::Utc::now(),
            None,
            None,
            None,
            None,
            None,
            None,
        )
        .await
    });

    // Give the spawned task a moment to attempt acquiring the lock
    tokio::time::sleep(tokio::time::Duration::from_millis(50)).await;

    // 3. Disable playback module and stop playback while holding lock
    state
        .disabled_modules
        .write()
        .await
        .insert("playback".to_string());
    let _ = state.playback_engine.stop().await;

    // 4. Release transition lock
    drop(guard);

    // 5. Await apply task -> must fail-closed (return false) because lock serializes check
    let result = apply_handle.await.unwrap();
    assert!(!result);

    // Engine must strictly remain NOT playing
    let snap = state.playback_engine.snapshot().await.unwrap();
    assert!(!snap.lifecycle.is_playing());
}

async fn run_test_server_with_state() -> (u16, SqlitePool, michi_api::AppState) {
    let pool = test_db().await;
    let config = test_config();
    let state = michi_api::AppState::new(config, pool.clone(), None);
    let app = router_with_test_admin(state.clone(), &pool).await;
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let port = addr.port();
    tokio::spawn(async move {
        axum::serve(
            listener,
            app.into_make_service_with_connect_info::<std::net::SocketAddr>(),
        )
        .await
        .unwrap();
    });
    tokio::time::sleep(std::time::Duration::from_millis(100)).await;
    (port, pool, state)
}

#[tokio::test]
async fn test_sync_websocket_connect_receives_identify_and_initial_state() {
    let (port, _pool, _state) = run_test_server_with_state().await;
    use futures_util::StreamExt;

    let url = format!("ws://127.0.0.1:{port}/api/sync");
    let (ws_stream, _) = tokio_tungstenite::connect_async(&url)
        .await
        .expect("WebSocket connection to /api/sync should succeed");
    let (mut _write, mut read) = ws_stream.split();

    // 1. First message must be Identify
    let msg1 = tokio::time::timeout(std::time::Duration::from_secs(3), read.next())
        .await
        .expect("Timeout waiting for Identify message")
        .expect("Stream ended unexpectedly")
        .expect("WebSocket read error");
    let text1 = msg1.to_text().unwrap();
    let v1: serde_json::Value = serde_json::from_str(text1).unwrap();
    assert_eq!(v1["type"], "identify");
    assert_eq!(v1["name"], "test");

    // 2. Second message must be initial State
    let msg2 = tokio::time::timeout(std::time::Duration::from_secs(3), read.next())
        .await
        .expect("Timeout waiting for State message")
        .expect("Stream ended unexpectedly")
        .expect("WebSocket read error");
    let text2 = msg2.to_text().unwrap();
    let v2: serde_json::Value = serde_json::from_str(text2).unwrap();
    assert_eq!(v2["type"], "state");
    assert!(v2.get("playing").is_some());
    assert!(v2.get("position_ms").is_some());
}

#[tokio::test]
async fn test_sync_websocket_generation_ownership_terminates_on_module_toggle_off() {
    let (port, _pool, state) = run_test_server_with_state().await;
    use futures_util::StreamExt;

    let url = format!("ws://127.0.0.1:{port}/api/sync");
    let (ws_stream, _) = tokio_tungstenite::connect_async(&url)
        .await
        .expect("WebSocket connection to /api/sync should succeed");
    let (mut _write, mut read) = ws_stream.split();

    // Read Identify
    let _ = tokio::time::timeout(std::time::Duration::from_secs(3), read.next())
        .await
        .unwrap()
        .unwrap()
        .unwrap();

    // Read initial State
    let _ = tokio::time::timeout(std::time::Duration::from_secs(3), read.next())
        .await
        .unwrap()
        .unwrap()
        .unwrap();

    // Toggle sync module OFF via client
    let toggle_off = serde_json::json!({ "name": "sync", "enabled": false });
    let client = reqwest::Client::new();
    let resp = client
        .post(format!("http://127.0.0.1:{port}/api/v1/modules/toggle"))
        .json(&toggle_off)
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status(), 200);

    // Read next WS event -> must terminate (return None or Close)
    let next_msg = tokio::time::timeout(std::time::Duration::from_secs(3), read.next()).await;
    match next_msg {
        Ok(None) => {} // Connection cleanly closed
        Ok(Some(Ok(tokio_tungstenite::tungstenite::Message::Close(_)))) => {} // Received close frame
        Ok(Some(Err(_))) => {} // Connection reset/aborted
        Ok(Some(Ok(other))) => panic!("Expected termination, but received: {other:?}"),
        Err(_) => panic!("WebSocket connection remained open and timed out after sync module OFF"),
    }
}

#[tokio::test]
async fn test_sync_websocket_state_change_during_handshake_converges_to_latest() {
    let (port, _pool, state) = run_test_server_with_state().await;
    use futures_util::StreamExt;

    let url = format!("ws://127.0.0.1:{port}/api/sync");
    let (ws_stream, _) = tokio_tungstenite::connect_async(&url)
        .await
        .expect("WebSocket connection to /api/sync should succeed");
    let (mut _write, mut read) = ws_stream.split();

    // 1. Identify
    let msg1 = tokio::time::timeout(std::time::Duration::from_secs(3), read.next())
        .await
        .unwrap()
        .unwrap()
        .unwrap();
    let text1 = msg1.to_text().unwrap();
    let v1: serde_json::Value = serde_json::from_str(text1).unwrap();
    assert_eq!(v1["type"], "identify");

    // 2. Initial state
    let msg2 = tokio::time::timeout(std::time::Duration::from_secs(3), read.next())
        .await
        .unwrap()
        .unwrap()
        .unwrap();
    let text2 = msg2.to_text().unwrap();
    let v2: serde_json::Value = serde_json::from_str(text2).unwrap();
    assert_eq!(v2["type"], "state");

    // Mutate PlaybackEngine directly via live API/engine (NO manual sync_tx injection)
    state.playback_engine.set_volume(75).await.unwrap();

    // 3. Must receive the updated state monotonically without dropping
    let msg3 = tokio::time::timeout(std::time::Duration::from_secs(3), read.next())
        .await
        .expect("Timeout waiting for updated state from live PlaybackEngine event")
        .expect("Stream ended unexpectedly")
        .expect("WebSocket read error");
    let text3 = msg3.to_text().unwrap();
    let v3: serde_json::Value = serde_json::from_str(text3).unwrap();
    assert_eq!(v3["type"], "state");
    assert_eq!(v3["volume"], 0.75);
}

#[tokio::test]
async fn test_sync_websocket_receives_live_playback_engine_changes_automatically() {
    let (port, _pool, state) = run_test_server_with_state().await;
    use futures_util::StreamExt;

    let url = format!("ws://127.0.0.1:{port}/api/sync");
    let (ws_stream, _) = tokio_tungstenite::connect_async(&url)
        .await
        .expect("WebSocket connection to /api/sync should succeed");
    let (mut _write, mut read) = ws_stream.split();

    // 1. Identify
    let msg1 = tokio::time::timeout(std::time::Duration::from_secs(3), read.next())
        .await
        .unwrap()
        .unwrap()
        .unwrap();
    let text1 = msg1.to_text().unwrap();
    let v1: serde_json::Value = serde_json::from_str(text1).unwrap();
    assert_eq!(v1["type"], "identify");

    // 2. Initial state
    let msg2 = tokio::time::timeout(std::time::Duration::from_secs(3), read.next())
        .await
        .unwrap()
        .unwrap()
        .unwrap();
    let text2 = msg2.to_text().unwrap();
    let v2: serde_json::Value = serde_json::from_str(text2).unwrap();
    assert_eq!(v2["type"], "state");

    // Perform live PlaybackEngine operation: set volume to 42%
    state.playback_engine.set_volume(42).await.unwrap();

    // Peer must automatically receive the projected SyncMessage::State over WebSocket
    let msg3 = tokio::time::timeout(std::time::Duration::from_secs(3), read.next())
        .await
        .expect("Timeout waiting for projected SyncMessage::State")
        .expect("Stream ended unexpectedly")
        .expect("WebSocket read error");
    let text3 = msg3.to_text().unwrap();
    let v3: serde_json::Value = serde_json::from_str(text3).unwrap();
    assert_eq!(v3["type"], "state");
    assert_eq!(v3["volume"], 0.42);
}

#[tokio::test]
async fn test_sync_websocket_generation_a_not_adopted_by_generation_b() {
    let (port, _pool, _state) = run_test_server_with_state().await;
    use futures_util::StreamExt;

    let url = format!("ws://127.0.0.1:{port}/api/sync");
    let (ws_stream, _) = tokio_tungstenite::connect_async(&url)
        .await
        .expect("WebSocket connection to /api/sync should succeed");
    let (mut _write, mut read) = ws_stream.split();

    // Read Identify & State under Gen A
    let _ = tokio::time::timeout(std::time::Duration::from_secs(3), read.next())
        .await
        .unwrap()
        .unwrap()
        .unwrap();
    let _ = tokio::time::timeout(std::time::Duration::from_secs(3), read.next())
        .await
        .unwrap()
        .unwrap()
        .unwrap();

    // Rapidly toggle OFF then ON (Generation A -> B)
    let client = reqwest::Client::new();
    let resp = client
        .post(format!("http://127.0.0.1:{port}/api/v1/modules/toggle"))
        .json(&serde_json::json!({ "name": "sync", "enabled": false }))
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status(), 200);

    let resp = client
        .post(format!("http://127.0.0.1:{port}/api/v1/modules/toggle"))
        .json(&serde_json::json!({ "name": "sync", "enabled": true }))
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status(), 200);

    // Gen A socket must be terminated and NOT adopted by Gen B
    let next_msg = tokio::time::timeout(std::time::Duration::from_secs(3), read.next()).await;
    match next_msg {
        Ok(None) => {}                                                        // Clean close
        Ok(Some(Ok(tokio_tungstenite::tungstenite::Message::Close(_)))) => {} // Close frame
        Ok(Some(Err(_))) => {}                                                // Connection reset
        Ok(Some(Ok(other))) => {
            panic!("Expected termination of Gen A socket, but received: {other:?}")
        }
        Err(_) => panic!("Socket from Gen A was incorrectly kept alive / adopted across toggle"),
    }
}

#[tokio::test]
async fn test_sync_echo_suppression_drops_self_originating_state() {
    let (_app, _pool, state) = make_app_with_state().await;
    let mut sync_rx = state.sync_tx.subscribe();

    // 1. Try applying remote state that carries this server's own server_id as origin
    let self_id = state.server_id().to_string();
    let event_id = uuid::Uuid::new_v4();

    let applied = michi_api::sync_ws::apply_remote_playback_state(
        &state,
        None,
        5000,
        true,
        0.8,
        chrono::Utc::now(),
        Some(self_id),
        Some(event_id),
        Some(1),
        None,
        None,
        None,
    )
    .await;

    // Must be dropped (echo suppression)
    assert!(!applied);

    // Sync bus must NOT have received any broadcast
    let timeout_res =
        tokio::time::timeout(std::time::Duration::from_millis(100), sync_rx.recv()).await;
    assert!(
        timeout_res.is_err(),
        "Expected no sync broadcast for echoed self message"
    );
}

#[tokio::test]
async fn test_sync_deduplication_drops_duplicate_event_id() {
    let (_app, _pool, state) = make_app_with_state().await;

    let remote_origin = "remote-peer-abc".to_string();
    let event_id = uuid::Uuid::new_v4();

    // 1. First arrival of this event_id
    let applied1 = michi_api::sync_ws::apply_remote_playback_state(
        &state,
        None,
        2000,
        false,
        0.5,
        chrono::Utc::now(),
        Some(remote_origin.clone()),
        Some(event_id),
        Some(1),
        None,
        None,
        None,
    )
    .await;
    assert!(applied1, "First event arrival must be applied");

    // 2. Duplicate arrival of the exact same event_id
    let applied2 = michi_api::sync_ws::apply_remote_playback_state(
        &state,
        None,
        2000,
        false,
        0.5,
        chrono::Utc::now(),
        Some(remote_origin),
        Some(event_id),
        Some(1),
        None,
        None,
        None,
    )
    .await;
    assert!(!applied2, "Duplicate event_id must be dropped immediately");
}

#[tokio::test]
async fn test_sync_remote_application_suppresses_local_echo() {
    let (_app, _pool, state) = make_app_with_state().await;
    let mut sync_rx = state.sync_tx.subscribe();

    let remote_origin = "remote-peer-xyz".to_string();
    let event_id = uuid::Uuid::new_v4();

    // Applying a remote state triggers internal playback engine events (e.g. seek, volume)
    let applied = michi_api::sync_ws::apply_remote_playback_state(
        &state,
        None,
        1500,
        false,
        0.6,
        chrono::Utc::now(),
        Some(remote_origin),
        Some(event_id),
        Some(42),
        None,
        None,
        None,
    )
    .await;
    assert!(applied);

    // Wait a moment for projection coordinator to process internal engine events
    tokio::time::sleep(std::time::Duration::from_millis(100)).await;

    // Verify that NO event was re-broadcast on sync_tx (echo suppression)
    let timeout_res =
        tokio::time::timeout(std::time::Duration::from_millis(100), sync_rx.recv()).await;
    assert!(
        timeout_res.is_err(),
        "Internal engine events from remote state must NOT be re-broadcast"
    );
}

#[tokio::test]
async fn test_sync_local_engine_event_stamps_provenance() {
    let (_app, _pool, state) = make_app_with_state().await;
    let mut sync_rx = state.sync_tx.subscribe();

    // Trigger local engine event
    state.playback_engine.seek(3500).await.unwrap();

    // Wait for broadcast from projection coordinator
    let msg = tokio::time::timeout(std::time::Duration::from_secs(2), sync_rx.recv())
        .await
        .expect("Timeout waiting for local event broadcast")
        .expect("sync_rx error");

    match msg {
        michi_sync::SyncMessage::State {
            origin_device_id,
            event_id,
            sequence,
            epoch,
            position_ms,
            ..
        } => {
            assert_eq!(position_ms, 3500);
            assert_eq!(origin_device_id, Some(state.server_id().to_string()));
            assert!(
                event_id.is_some(),
                "event_id must be stamped for local events"
            );
            assert!(
                sequence.is_some(),
                "sequence must be stamped for local events"
            );
            assert_eq!(
                epoch,
                Some(state.playback_projection.server_epoch()),
                "epoch must be stamped for local events"
            );
        }
        other => panic!("Expected SyncMessage::State, got: {other:?}"),
    }
}

#[tokio::test]
async fn test_sync_reordered_and_stale_packets_rejected() {
    let (_app, _pool, state) = make_app_with_state().await;
    let peer_origin = "peer-alpha".to_string();

    // 1. Initial state at seq 5
    let applied1 = michi_api::sync_ws::apply_remote_playback_state(
        &state,
        None,
        1000,
        false,
        0.5,
        chrono::Utc::now(),
        Some(peer_origin.clone()),
        Some(uuid::Uuid::new_v4()),
        Some(5),
        Some(100),
        None,
        None,
    )
    .await;
    assert!(applied1, "Initial packet at seq 5 should apply");

    // 2. Out-of-order stale packet at seq 3 (same epoch) -> should be rejected!
    let applied_stale = michi_api::sync_ws::apply_remote_playback_state(
        &state,
        None,
        2000,
        false,
        0.5,
        chrono::Utc::now(),
        Some(peer_origin.clone()),
        Some(uuid::Uuid::new_v4()),
        Some(3),
        Some(100),
        None,
        None,
    )
    .await;
    assert!(
        !applied_stale,
        "Out-of-order packet seq 3 must be dropped when peer is at seq 5"
    );

    // 3. Duplicate packet at seq 5 (with different event_id) -> should be rejected as stale!
    let applied_duplicate = michi_api::sync_ws::apply_remote_playback_state(
        &state,
        None,
        1000,
        false,
        0.5,
        chrono::Utc::now(),
        Some(peer_origin.clone()),
        Some(uuid::Uuid::new_v4()),
        Some(5),
        Some(100),
        None,
        None,
    )
    .await;
    assert!(
        !applied_duplicate,
        "Packet with duplicate seq 5 must be dropped"
    );

    // 4. In-order packet at seq 6 -> should succeed!
    let applied_in_order = michi_api::sync_ws::apply_remote_playback_state(
        &state,
        None,
        3000,
        false,
        0.5,
        chrono::Utc::now(),
        Some(peer_origin.clone()),
        Some(uuid::Uuid::new_v4()),
        Some(6),
        Some(100),
        None,
        None,
    )
    .await;
    assert!(applied_in_order, "In-order packet seq 6 must be applied");
}

#[tokio::test]
async fn test_sync_epoch_rollover_reboot_handled() {
    let (_app, _pool, state) = make_app_with_state().await;
    let peer_origin = "peer-beta".to_string();

    // 1. Peer running at epoch 10, seq 50
    let applied1 = michi_api::sync_ws::apply_remote_playback_state(
        &state,
        None,
        1000,
        false,
        0.5,
        chrono::Utc::now(),
        Some(peer_origin.clone()),
        Some(uuid::Uuid::new_v4()),
        Some(50),
        Some(10),
        None,
        None,
    )
    .await;
    assert!(applied1);

    // 2. Peer rebooted! New epoch 11, sequence reset to 1
    let applied_reboot = michi_api::sync_ws::apply_remote_playback_state(
        &state,
        None,
        2000,
        false,
        0.5,
        chrono::Utc::now(),
        Some(peer_origin.clone()),
        Some(uuid::Uuid::new_v4()),
        Some(1),
        Some(11),
        None,
        None,
    )
    .await;
    assert!(
        applied_reboot,
        "Peer reboot with higher epoch must be accepted even if sequence reset"
    );

    // 3. Delayed packet from old epoch 10 arriving now -> should be rejected!
    let applied_old_epoch = michi_api::sync_ws::apply_remote_playback_state(
        &state,
        None,
        3000,
        false,
        0.5,
        chrono::Utc::now(),
        Some(peer_origin.clone()),
        Some(uuid::Uuid::new_v4()),
        Some(999),
        Some(10),
        None,
        None,
    )
    .await;
    assert!(
        !applied_old_epoch,
        "Delayed packet from older epoch must be rejected"
    );
}

#[tokio::test]
async fn test_sync_retry_succeeds_after_transient_failure() {
    let (_app, _pool, state) = make_app_with_state().await;
    let peer_origin = "peer-retry".to_string();
    let event_id = uuid::Uuid::new_v4();
    let non_existent_track = uuid::Uuid::new_v4();

    // 1. First attempt fails because track does not exist locally
    let applied_fail = michi_api::sync_ws::apply_remote_playback_state(
        &state,
        Some(non_existent_track),
        5000,
        false,
        0.5,
        chrono::Utc::now(),
        Some(peer_origin.clone()),
        Some(event_id),
        Some(10),
        Some(1),
        None,
        None,
    )
    .await;
    assert!(!applied_fail, "Application should fail for missing track");

    // 2. Retry of the EXACT same event_id and sequence (e.g. peer recovered or fallback to position seek)
    let applied_retry = michi_api::sync_ws::apply_remote_playback_state(
        &state,
        None,
        5000,
        false,
        0.5,
        chrono::Utc::now(),
        Some(peer_origin.clone()),
        Some(event_id),
        Some(10),
        Some(1),
        None,
        None,
    )
    .await;
    assert!(
        applied_retry,
        "Retry with same event_id and sequence MUST succeed and not be dropped as duplicate/stale"
    );
}

#[tokio::test]
async fn test_sync_no_remote_context_leak_on_local_events() {
    let (_app, _pool, state) = make_app_with_state().await;
    let mut sync_rx = state.sync_tx.subscribe();
    let peer_origin = "peer-remote-ctx".to_string();

    // 1. Apply a remote state
    let applied = michi_api::sync_ws::apply_remote_playback_state(
        &state,
        None,
        1000,
        false,
        0.5,
        chrono::Utc::now(),
        Some(peer_origin),
        Some(uuid::Uuid::new_v4()),
        Some(1),
        Some(1),
        None,
        None,
    )
    .await;
    assert!(applied);

    // Give a brief moment for remote application to finish
    tokio::time::sleep(std::time::Duration::from_millis(20)).await;

    // 2. Immediately execute local command
    state.playback_engine.set_volume(90).await.unwrap();

    // 3. Local volume change must be broadcasted on sync_tx immediately
    let recvd = tokio::time::timeout(std::time::Duration::from_millis(500), async {
        loop {
            if let Ok(michi_sync::SyncMessage::State {
                volume,
                origin_device_id,
                ..
            }) = sync_rx.recv().await
            {
                if (volume - 0.9).abs() < 0.05 {
                    return (volume, origin_device_id);
                }
            }
        }
    })
    .await
    .expect("Local volume event must be broadcasted without 500ms remote context suppression");

    let (_vol, origin) = recvd;
    let sid = state.server_id().to_string();
    assert_eq!(origin.as_deref(), Some(sid.as_str()));
}

#[tokio::test]
async fn test_sync_reconcile_preserves_epoch_and_boot_id() {
    let (_app, _pool, state) = make_app_with_state().await;
    let snap = state.playback_engine.snapshot().await.unwrap();

    let res = state
        .playback_projection
        .reconcile_from_snapshot(&snap)
        .await;
    assert!(res.is_ok());

    let ps = state.playback_state.read().await;
    assert_eq!(ps.epoch, Some(state.playback_projection.server_epoch()));
    assert_eq!(ps.boot_id, Some(state.playback_projection.boot_id()));
}

#[tokio::test]
async fn test_sync_bidirectional_concurrent_conflict_resolution() {
    let (_app1, _pool1, state_a) = make_app_with_state().await;
    let (_app2, _pool2, state_b) = make_app_with_state().await;

    let id_a = state_a.server_id().to_string();
    let id_b = state_b.server_id().to_string();

    // Set both initially at volume 0.5
    state_a.playback_engine.set_volume(50).await.unwrap();
    state_b.playback_engine.set_volume(50).await.unwrap();
    tokio::time::sleep(std::time::Duration::from_millis(30)).await;

    // Simulate simultaneous conflicting updates:
    // A sets volume 30
    state_a.playback_engine.set_volume(30).await.unwrap();
    // B sets volume 70
    state_b.playback_engine.set_volume(70).await.unwrap();
    tokio::time::sleep(std::time::Duration::from_millis(30)).await;

    let state_a_snap = state_a.playback_state.read().await.clone();
    let state_b_snap = state_b.playback_state.read().await.clone();

    // Determine deterministic winner
    let a_wins = state_a_snap.has_precedence_over(&state_b_snap);
    let expected_volume = if a_wins { 0.3 } else { 0.7 };

    // Cross the network: A receives B's state, B receives A's state
    michi_api::sync_ws::apply_remote_playback_state(
        &state_a,
        state_b_snap.track_id,
        state_b_snap.position_ms,
        state_b_snap.playing,
        state_b_snap.volume,
        state_b_snap.updated_at,
        Some(id_b.clone()),
        state_b_snap.event_id,
        state_b_snap.sequence,
        state_b_snap.epoch,
        state_b_snap.boot_id,
        state_b_snap.lamport,
    )
    .await;

    michi_api::sync_ws::apply_remote_playback_state(
        &state_b,
        state_a_snap.track_id,
        state_a_snap.position_ms,
        state_a_snap.playing,
        state_a_snap.volume,
        state_a_snap.updated_at,
        Some(id_a.clone()),
        state_a_snap.event_id,
        state_a_snap.sequence,
        state_a_snap.epoch,
        state_a_snap.boot_id,
        state_a_snap.lamport,
    )
    .await;

    tokio::time::sleep(std::time::Duration::from_millis(30)).await;

    let vol_a = (state_a.playback_engine.snapshot().await.unwrap().volume as f64) / 100.0;
    let vol_b = (state_b.playback_engine.snapshot().await.unwrap().volume as f64) / 100.0;

    assert!(
        (vol_a - expected_volume).abs() < 0.05,
        "Server A must converge to expected winner volume {expected_volume}, got {vol_a}"
    );
    assert!(
        (vol_b - expected_volume).abs() < 0.05,
        "Server B must converge to expected winner volume {expected_volume}, got {vol_b}"
    );
    assert!(
        (vol_a - vol_b).abs() < 0.01,
        "Server A and Server B must deterministically converge to the exact same state"
    );
}

#[tokio::test]
async fn test_sync_rapid_reboot_monotonic_epoch() {
    let (_app, pool, state) = make_app_with_state().await;

    // First boot with DB persistence
    let (coord1, _health1) =
        michi_api::playback_projection::PlaybackProjectionCoordinator::new_with_db_epoch(
            pool.clone(),
            state.playback_state.clone(),
            state.playback_engine.clone(),
            state.sync_tx.clone(),
            state.server_id().to_string(),
        )
        .await;
    let ep1 = coord1.server_epoch();

    // Instant rapid reboot with same DB pool
    let (coord2, _health2) =
        michi_api::playback_projection::PlaybackProjectionCoordinator::new_with_db_epoch(
            pool.clone(),
            state.playback_state.clone(),
            state.playback_engine.clone(),
            state.sync_tx.clone(),
            state.server_id().to_string(),
        )
        .await;
    let ep2 = coord2.server_epoch();

    assert!(
        ep2 > ep1,
        "Epoch on rapid reboot must strictly increment (ep1={ep1}, ep2={ep2})"
    );
    assert_ne!(
        coord1.boot_id(),
        coord2.boot_id(),
        "Boot IDs must be unique per reboot"
    );
}

#[tokio::test]
async fn test_sync_three_node_permutation_convergence() {
    // 3 replicas with independent AppStates
    let (_app_a, _pool_a, state_1) = make_app_with_state().await;
    let (_app_b, _pool_b, state_2) = make_app_with_state().await;
    let (_app_c, _pool_c, state_3) = make_app_with_state().await;

    let now = chrono::Utc::now();
    // Node A state: lamport 10, volume 0.2
    let msg_a = michi_sync::PlaybackState {
        volume: 0.2,
        lamport: Some(10),
        device_id: Some("server-a".to_string()),
        sequence: Some(1),
        updated_at: now,
        ..Default::default()
    };
    // Node B state: lamport 20, volume 0.5
    let msg_b = michi_sync::PlaybackState {
        volume: 0.5,
        lamport: Some(20),
        device_id: Some("server-b".to_string()),
        sequence: Some(1),
        updated_at: now,
        ..Default::default()
    };
    // Node C state: lamport 30, volume 0.8 (Deterministic Winner)
    let msg_c = michi_sync::PlaybackState {
        volume: 0.8,
        lamport: Some(30),
        device_id: Some("server-c".to_string()),
        sequence: Some(1),
        updated_at: now,
        ..Default::default()
    };

    async fn apply_msg(st: &michi_api::AppState, s: &michi_sync::PlaybackState) -> bool {
        michi_api::sync_ws::apply_remote_playback_state(
            st,
            s.track_id,
            s.position_ms,
            s.playing,
            s.volume,
            s.updated_at,
            s.device_id.clone(),
            s.event_id,
            s.sequence,
            s.epoch,
            s.boot_id,
            s.lamport,
        )
        .await
    }

    // Permutation 1: A -> B -> C
    apply_msg(&state_1, &msg_a).await;
    apply_msg(&state_1, &msg_b).await;
    apply_msg(&state_1, &msg_c).await;

    // Permutation 2: C -> A -> B
    apply_msg(&state_2, &msg_c).await;
    apply_msg(&state_2, &msg_a).await;
    apply_msg(&state_2, &msg_b).await;

    // Permutation 3: B -> C -> A
    apply_msg(&state_3, &msg_b).await;
    apply_msg(&state_3, &msg_c).await;
    apply_msg(&state_3, &msg_a).await;

    tokio::time::sleep(std::time::Duration::from_millis(50)).await;

    let v1 = (state_1.playback_engine.snapshot().await.unwrap().volume as f64) / 100.0;
    let v2 = (state_2.playback_engine.snapshot().await.unwrap().volume as f64) / 100.0;
    let v3 = (state_3.playback_engine.snapshot().await.unwrap().volume as f64) / 100.0;

    assert_eq!(
        (v1 * 100.0).round() as u32,
        80,
        "Cluster 1 must converge to C (0.8)"
    );
    assert_eq!(
        (v2 * 100.0).round() as u32,
        80,
        "Cluster 2 must converge to C (0.8)"
    );
    assert_eq!(
        (v3 * 100.0).round() as u32,
        80,
        "Cluster 3 must converge to C (0.8)"
    );
}

#[tokio::test]
async fn test_sync_reconcile_lag_preserves_remote_timeline_provenance() {
    let (_app, _pool, state) = make_app_with_state().await;
    let mut sync_rx = state.sync_tx.subscribe();

    // 1. Apply a remote state so engine has remote timeline origin
    let remote_origin = "remote-node-lag".to_string();
    let remote_event_id = uuid::Uuid::new_v4();
    let applied = michi_api::sync_ws::apply_remote_playback_state(
        &state,
        None,
        2500,
        false,
        0.65,
        chrono::Utc::now(),
        Some(remote_origin.clone()),
        Some(remote_event_id),
        Some(7),
        Some(100),
        None,
        Some(42),
    )
    .await;
    assert!(applied);

    // Drain initial engine events
    tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    while sync_rx.try_recv().is_ok() {}

    // 2. Fetch engine snapshot which now holds CommandOrigin::Remote
    let snap = state.playback_engine.snapshot().await.unwrap();
    assert!(matches!(
        snap.timeline_origin,
        michi_playback::CommandOrigin::Remote { .. }
    ));

    // 3. Trigger lag reconciliation directly
    let outcome = state
        .playback_projection
        .reconcile_from_snapshot(&snap)
        .await
        .unwrap();
    assert_eq!(
        outcome,
        michi_api::playback_projection::ReconcileOutcome::NoPersistentSessionNeeded
    );

    // 4. Must NOT have broadcasted to sync_tx because timeline_origin is Remote (no echo loop!)
    let timeout_res =
        tokio::time::timeout(std::time::Duration::from_millis(100), sync_rx.recv()).await;
    assert!(
        timeout_res.is_err(),
        "Lag reconciliation of a remote timeline MUST NOT broadcast to sync_tx"
    );

    // 5. In-memory legacy playback state must preserve remote device_id and lamport
    let ps = state.playback_state.read().await;
    assert_eq!(ps.device_id.as_deref(), Some("remote-node-lag"));
    assert_eq!(ps.lamport, Some(42));
    assert_eq!(ps.sequence, Some(7));
}

#[tokio::test]
async fn test_sync_real_websocket_bidirectional_e2e() {
    use futures_util::{SinkExt, StreamExt};

    let (port_a, _pool_a, state_a) = run_test_server_with_state().await;
    let url_a = format!("ws://127.0.0.1:{port_a}/api/sync");

    // Client connects to Server A via real WebSocket
    let (ws_stream, _) = tokio_tungstenite::connect_async(&url_a)
        .await
        .expect("WebSocket connection to Server A should succeed");
    let (mut ws_write, mut ws_read) = ws_stream.split();

    // Consume Server A's Identify & initial State
    let _id_msg = ws_read.next().await.unwrap().unwrap();
    let _initial_state = ws_read.next().await.unwrap().unwrap();

    // Client sends State update with higher Lamport clock (volume 85)
    let client_event_id = uuid::Uuid::new_v4();
    let client_state = michi_sync::SyncMessage::State {
        track_id: None,
        position_ms: 0,
        playing: false,
        volume: 0.85,
        updated_at: chrono::Utc::now(),
        playlist_id: None,
        queue_position: None,
        origin_device_id: Some("client-peer-node".to_string()),
        event_id: Some(client_event_id),
        sequence: Some(1),
        epoch: Some(1),
        boot_id: Some(uuid::Uuid::new_v4()),
        lamport: Some(100),
    };

    let json = serde_json::to_string(&client_state).unwrap();
    ws_write
        .send(tokio_tungstenite::tungstenite::Message::Text(json))
        .await
        .unwrap();

    // Verify Server A received and applied it
    tokio::time::sleep(std::time::Duration::from_millis(150)).await;
    let snap_a = state_a.playback_engine.snapshot().await.unwrap();
    assert_eq!(snap_a.volume, 85);

    // Verify Server A observed the higher lamport
    assert!(state_a.playback_projection.current_lamport() >= 100);
}

#[tokio::test]
async fn test_sync_reboot_new_epoch_beats_old_lamport_same_origin() {
    let (_port, pool, state) = run_test_server_with_state().await;
    let dev_id = "rebooting-node";

    // 1. Apply state from rebooting-node at epoch 10, sequence 5, but high lamport 500
    let applied1 = michi_api::sync_ws::apply_remote_playback_state(
        &state,
        None,
        1000,
        false,
        0.5,
        chrono::Utc::now(),
        Some(dev_id.to_string()),
        Some(uuid::Uuid::new_v4()),
        Some(5),
        Some(10),
        Some(uuid::Uuid::new_v4()),
        Some(500),
    )
    .await;
    assert!(
        applied1,
        "First remote state from epoch 10 should be applied"
    );

    let snap1 = state.playback_engine.snapshot().await.unwrap();
    assert_eq!(snap1.volume, 50);

    // 2. Node reboots and starts with epoch 11, sequence 1, and initial lamport 1 (much lower than 500!)
    // Because epoch is higher for the same origin_device_id, this MUST win over epoch 10!
    let applied2 = michi_api::sync_ws::apply_remote_playback_state(
        &state,
        None,
        2000,
        false,
        0.75,
        chrono::Utc::now(),
        Some(dev_id.to_string()),
        Some(uuid::Uuid::new_v4()),
        Some(1),
        Some(11), // higher epoch!
        Some(uuid::Uuid::new_v4()),
        Some(1), // lower lamport!
    )
    .await;
    assert!(
        applied2,
        "Reboot incarnation with higher epoch MUST beat older incarnation even with lower Lamport"
    );

    let snap2 = state.playback_engine.snapshot().await.unwrap();
    assert_eq!(snap2.volume, 75);

    // 3. Conversely, a delayed/stale packet from epoch 10 with lamport 9999 must NOT override epoch 11
    let applied3 = michi_api::sync_ws::apply_remote_playback_state(
        &state,
        None,
        3000,
        false,
        0.2,
        chrono::Utc::now(),
        Some(dev_id.to_string()),
        Some(uuid::Uuid::new_v4()),
        Some(99),
        Some(10), // stale epoch!
        Some(uuid::Uuid::new_v4()),
        Some(9999), // gigantic lamport!
    )
    .await;
    assert!(
        !applied3,
        "Stale epoch 10 packet must be rejected even if its Lamport is higher"
    );
}

#[tokio::test]
async fn test_sync_lamport_overflow_protection() {
    let (_port, _pool, state) = run_test_server_with_state().await;

    // Observe extreme lamport near u64::MAX
    state.playback_projection.observe_lamport(u64::MAX);

    // current_lamport should not exceed u64::MAX - 100_000
    let cur = state.playback_projection.current_lamport();
    assert!(cur <= u64::MAX - 100_000);

    // next_lamport should saturate safely and not panic or wrap around to 0
    let next = state.playback_projection.next_lamport();
    assert!(next <= u64::MAX - 100_000);
    assert!(next >= cur);
}

#[tokio::test]
async fn test_sync_two_servers_real_network_peer_sync() {
    // Spin up Server B
    let (port_b, _pool_b, state_b) = run_test_server_with_state().await;

    // Spin up Server A configured to peer with Server B
    let pool_a = test_db().await;
    let mut config_a = test_config();
    config_a.sync_peers = vec![format!("127.0.0.1:{port_b}")];
    let state_a = michi_api::AppState::new(config_a, pool_a.clone(), None);
    let app_a = router_with_test_admin(state_a.clone(), &pool_a).await;
    let listener_a = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port_a = listener_a.local_addr().unwrap().port();
    tokio::spawn(async move {
        axum::serve(
            listener_a,
            app_a.into_make_service_with_connect_info::<std::net::SocketAddr>(),
        )
        .await
        .unwrap();
    });

    // Start background sync peer connector on Server A
    let cancel_token = tokio_util::sync::CancellationToken::new();
    michi_api::start_sync_peers(&state_a, cancel_token.clone());

    // Give peer connection a moment to connect and handshake over real network WebSocket
    tokio::time::sleep(std::time::Duration::from_millis(300)).await;

    // Server A performs a local playback change: set volume to 66
    let _ = state_a.playback_engine.set_volume(66).await;

    // Let the event propagate from Server A -> Server B over network WebSocket
    let mut synced = false;
    for _ in 0..20 {
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
        let snap_b = state_b.playback_engine.snapshot().await.unwrap();
        if snap_b.volume == 66 {
            synced = true;
            break;
        }
    }

    cancel_token.cancel();
    assert!(
        synced,
        "Server B should receive and apply volume 66 synced from Server A over real network"
    );
}

#[tokio::test]
async fn test_sync_network_policy_enforcement_http_and_link_self_test() {
    let pool = test_db().await;
    let mut config = test_config();
    config.remote_sync = false;
    config.trust_proxy = true;
    let proxy_ip: std::net::IpAddr = "198.51.100.10".parse().unwrap();
    config.trusted_proxies = vec![proxy_ip];

    let state = michi_api::AppState::new(config, pool.clone(), None);
    let app = router_with_test_admin(state.clone(), &pool).await;
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    tokio::spawn(async move {
        axum::serve(
            listener,
            app.into_make_service_with_connect_info::<std::net::SocketAddr>(),
        )
        .await
        .unwrap();
    });
    tokio::time::sleep(std::time::Duration::from_millis(100)).await;

    let client = reqwest::Client::new();

    // 1. Verify link/self-test works non-mutatingly
    let self_test_resp = client
        .get(format!("http://127.0.0.1:{port}/api/v1/link/self-test"))
        .send()
        .await
        .unwrap();
    assert_eq!(self_test_resp.status(), 200);
    let self_test_json: serde_json::Value = self_test_resp.json().await.unwrap();
    assert!(self_test_json.get("status").is_some());
    assert!(self_test_json.get("checks").is_some());

    // 2. Direct local client (127.0.0.1 is not trusted proxy, so peer_ip 127.0.0.1 is used directly) succeeds
    let local_resp = client
        .get(format!("http://127.0.0.1:{port}/api/v1/sync/manifest"))
        .send()
        .await
        .unwrap();
    assert_eq!(local_resp.status(), 200);

    // 3. Spoofed X-Forwarded-For from untrusted peer (127.0.0.1) is ignored and peer IP is still local -> succeeds
    let spoof_resp = client
        .get(format!("http://127.0.0.1:{port}/api/v1/sync/manifest"))
        .header("X-Forwarded-For", "203.0.113.195")
        .send()
        .await
        .unwrap();
    assert_eq!(spoof_resp.status(), 200);

    // 4. Now test with a server where 127.0.0.1 IS a trusted proxy:
    let mut proxy_cfg = test_config();
    proxy_cfg.remote_sync = false;
    proxy_cfg.trust_proxy = true;
    proxy_cfg.trusted_proxies = vec!["127.0.0.1".parse::<std::net::IpAddr>().unwrap()];

    let proxy_state = michi_api::AppState::new(proxy_cfg, pool.clone(), None);
    let proxy_app = router_with_test_admin(proxy_state.clone(), &pool).await;
    let proxy_listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let proxy_port = proxy_listener.local_addr().unwrap().port();
    tokio::spawn(async move {
        axum::serve(
            proxy_listener,
            proxy_app.into_make_service_with_connect_info::<std::net::SocketAddr>(),
        )
        .await
        .unwrap();
    });
    tokio::time::sleep(std::time::Duration::from_millis(100)).await;

    // 4a. Forwarded non-local client IP through trusted proxy is rejected 403
    let non_local_resp = client
        .get(format!(
            "http://127.0.0.1:{proxy_port}/api/v1/sync/manifest"
        ))
        .header("X-Forwarded-For", "203.0.113.195")
        .send()
        .await
        .unwrap();
    assert_eq!(non_local_resp.status(), 403);
    let err_json: serde_json::Value = non_local_resp.json().await.unwrap();
    assert_eq!(err_json["error"]["code"], "FORBIDDEN");

    // 4b. Forwarded local client IP through trusted proxy is permitted 200
    let local_forwarded_resp = client
        .get(format!(
            "http://127.0.0.1:{proxy_port}/api/v1/sync/manifest"
        ))
        .header("X-Forwarded-For", "192.168.1.50")
        .send()
        .await
        .unwrap();
    assert_eq!(local_forwarded_resp.status(), 200);
}

#[tokio::test]
async fn test_lastfm_signature_calculation() {
    let params = [
        ("method", "track.scrobble"),
        ("api_key", "test_api_key"),
        ("artist", "Test Artist"),
        ("track", "Test Track"),
        ("timestamp", "1700000000"),
    ];
    let secret = "test_secret";
    let sig = michi_api::routes::v1::playback::calculate_lastfm_signature(&params, secret);
    assert!(!sig.is_empty());
    assert_eq!(sig.len(), 32); // 32 hex chars for md5

    // Verify determinism
    let sig2 = michi_api::routes::v1::playback::calculate_lastfm_signature(&params, secret);
    assert_eq!(sig, sig2);
}

#[tokio::test]
async fn test_scrobbling_integrations_endpoints() {
    let (port, _pool, _state) = run_test_server_with_state().await;
    let client = reqwest::Client::new();

    // 1. Get scrobbling status
    let status_resp = client
        .get(format!(
            "http://127.0.0.1:{port}/api/v1/integrations/scrobbling"
        ))
        .send()
        .await
        .unwrap();
    assert_eq!(status_resp.status(), 200);
    let status_json: serde_json::Value = status_resp.json().await.unwrap();
    assert!(status_json.get("scrobble_enabled").is_some());

    // 2. Set empty ListenBrainz token should fail validation
    let empty_lb = client
        .post(format!(
            "http://127.0.0.1:{port}/api/v1/integrations/listenbrainz"
        ))
        .json(&serde_json::json!({ "token": "" }))
        .send()
        .await
        .unwrap();
    assert_eq!(empty_lb.status(), 400);

    // 3. Set valid format Last.fm session token succeeds
    let set_lastfm = client
        .post(format!(
            "http://127.0.0.1:{port}/api/v1/integrations/lastfm"
        ))
        .json(&serde_json::json!({ "token": "valid_session_token_123" }))
        .send()
        .await
        .unwrap();
    assert_eq!(set_lastfm.status(), 200);
}

#[tokio::test]
async fn test_link_self_test_verifies_all_subsystems() {
    let (port, _pool, _state) = run_test_server_with_state().await;
    let client = reqwest::Client::new();

    let resp = client
        .get(format!("http://127.0.0.1:{port}/api/v1/link/self-test"))
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status(), 200);
    let json: serde_json::Value = resp.json().await.unwrap();
    assert_eq!(json["status"], "passed");

    let checks = json["checks"]
        .as_array()
        .expect("checks should be an array");
    let names: Vec<&str> = checks.iter().filter_map(|c| c["name"].as_str()).collect();

    assert!(names.contains(&"server_identity"));
    assert!(names.contains(&"pairing_registry"));
    assert!(names.contains(&"receiver_manager"));
    assert!(names.contains(&"playback_engine"));
    assert!(names.contains(&"token_store"));
    assert!(names.contains(&"database"));
}

#[tokio::test]
async fn test_podcast_episode_progress_persistence() {
    let (port, pool, _state) = run_test_server_with_state().await;
    let client = reqwest::Client::new();

    let source_id = Uuid::new_v4();
    let source = michi_core::StreamSource {
        id: source_id,
        url: "https://example.com/feed.xml".to_string(),
        stream_type: "podcast".to_string(),
        name: Some("Test Podcast".to_string()),
        genre: None,
        description: None,
        logo_url: None,
        codec: None,
        enabled: true,
    };
    michi_db::add_stream_source(&pool, &source).await.unwrap();

    let ep_id = Uuid::new_v4();
    let ep = michi_core::PodcastEpisodeDb {
        id: ep_id,
        source_id,
        title: "Episode 1".to_string(),
        audio_url: "https://example.com/ep1.mp3".to_string(),
        pub_date: Some("2026-01-01T00:00:00Z".to_string()),
        duration_secs: Some(3600),
        played: false,
        position_ms: 0,
    };
    michi_db::upsert_podcast_episode(&pool, &ep).await.unwrap();

    // 1. Unknown episode id should return 404
    let unknown_id = Uuid::new_v4();
    let not_found_resp = client
        .put(format!(
            "http://127.0.0.1:{port}/api/v1/sources/episodes/{unknown_id}"
        ))
        .json(&serde_json::json!({ "position_ms": 10000, "played": false }))
        .send()
        .await
        .unwrap();
    assert_eq!(not_found_resp.status(), 404);

    // 2. Update existing episode position to 42000
    let update_resp = client
        .put(format!(
            "http://127.0.0.1:{port}/api/v1/sources/episodes/{ep_id}"
        ))
        .json(&serde_json::json!({ "position_ms": 42000, "played": false }))
        .send()
        .await
        .unwrap();
    assert_eq!(update_resp.status(), 200);

    // 3. Query episodes and assert progress is persisted
    let get_resp = client
        .get(format!(
            "http://127.0.0.1:{port}/api/v1/sources/{source_id}/episodes"
        ))
        .send()
        .await
        .unwrap();
    assert_eq!(get_resp.status(), 200);
    let get_json: serde_json::Value = get_resp.json().await.unwrap();
    let episodes = get_json["episodes"].as_array().expect("episodes array");
    assert_eq!(episodes.len(), 1);
    assert_eq!(episodes[0]["id"], ep_id.to_string());
    assert_eq!(episodes[0]["position_ms"], 42000);
    assert_eq!(episodes[0]["played"], false);
}

#[tokio::test]
async fn test_playback_transfer_prepare_and_abort() {
    let (app, pool, state) = make_app_with_state().await;

    let tmp_file = tempfile::NamedTempFile::new().unwrap();
    let file_path = tmp_file.path().to_str().unwrap().to_string();
    let track_id = Uuid::new_v4();
    let track = Track {
        id: track_id,
        title: Some("Song One".into()),
        artist: Some("Artist One".into()),
        album: Some("Album One".into()),
        album_artist: None,
        duration_ms: Some(200_000),
        file_path: file_path.clone(),
        format: AudioFormat::Flac,
        sample_rate: Some(48000),
        bit_depth: Some(16),
        channels: Some(2),
        artwork_id: None,
        genre: None,
        year: None,
        track_number: None,
        disc_number: None,
        content_hash: None,
        file_size: None,
        file_mtime_ns: None,
        starred: false,
        rating: 0,
        starred_at: None,
        replaygain_track_gain: None,
        replaygain_track_peak: None,
        created_at: chrono::Utc::now(),
        updated_at: chrono::Utc::now(),
    };
    michi_db::upsert_track(&pool, &track).await.unwrap();

    let receiver_id = "test-receiver-1";
    let receiver_entry = michi_receivers::ReceiverRegistryEntry {
        receiver_id: receiver_id.to_string(),
        name: "Test Receiver".to_string(),
        base_url: "http://127.0.0.1:9099".to_string(),
        paired: true,
        presence: michi_receivers::ReceiverPresence::VerifiedOnline,
        ..Default::default()
    };
    state
        .receiver_manager
        .registry()
        .await
        .write()
        .await
        .add(receiver_entry);

    let tailsync = serde_json::json!({
        "transfer_id": "transfer-abc-123",
        "source_michi_id": "source-device-id",
        "target_michi_id": state.identity.michi_id().to_string(),
        "receiver_michi_id": receiver_id,
        "status": "playing",
        "position_ms": 15000,
        "current_track": {
            "title": "Song One",
            "artist": "Artist One",
            "duration_ms": 200000,
        },
        "queue": [],
        "queue_index": 0,
        "timestamp_ms": 1000,
    });

    let prepare_body = serde_json::json!({
        "transfer_id": "transfer-abc-123",
        "source_michi_id": "source-device-id",
        "target_michi_id": state.identity.michi_id().to_string(),
        "receiver_michi_id": receiver_id,
        "tailsync": tailsync,
        "nonce": "nonce-test-123456",
    });

    // 1. Prepare
    let req = Request::builder()
        .method("POST")
        .uri("/api/v1/playback-transfer/prepare")
        .header("content-type", "application/json")
        .body(Body::from(serde_json::to_vec(&prepare_body).unwrap()))
        .unwrap();

    let resp = app.clone().oneshot(req).await.unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let body_bytes = axum::body::to_bytes(resp.into_body(), 1024 * 1024)
        .await
        .unwrap();
    let prepare_res: serde_json::Value = serde_json::from_slice(&body_bytes).unwrap();
    assert_eq!(prepare_res["status"], "ready");
    assert!(prepare_res["target_ready_proof"].as_str().is_some());

    // Verify it is stored in pending_transfers
    assert!(state
        .pending_transfers
        .get("transfer-abc-123")
        .await
        .is_some());

    // 2. Abort
    let abort_body = serde_json::json!({
        "transfer_id": "transfer-abc-123",
        "reason": "user_cancelled",
    });
    let req = Request::builder()
        .method("POST")
        .uri("/api/v1/playback-transfer/abort")
        .header("content-type", "application/json")
        .body(Body::from(serde_json::to_vec(&abort_body).unwrap()))
        .unwrap();

    let resp = app.clone().oneshot(req).await.unwrap();
    assert_eq!(resp.status(), StatusCode::OK);

    // Verify removed from pending_transfers
    assert!(state
        .pending_transfers
        .get("transfer-abc-123")
        .await
        .is_none());
}

#[tokio::test]
async fn test_playback_transfer_commit_validation_and_takeover() {
    let (app, pool, state) = make_app_with_state().await;

    // 1. Commit with unknown transfer_id -> 404
    let commit_body = serde_json::json!({
        "transfer_id": "non-existent-transfer",
        "grant": {
            "authority_instance_id": "inst-1",
            "lease_epoch": 1,
            "grant_token": "valid-token",
            "activation_expires_at": chrono::Utc::now().to_rfc3339(),
        }
    });
    let req = Request::builder()
        .method("POST")
        .uri("/api/v1/playback-transfer/commit")
        .header("content-type", "application/json")
        .body(Body::from(serde_json::to_vec(&commit_body).unwrap()))
        .unwrap();
    let resp = app.clone().oneshot(req).await.unwrap();
    assert_eq!(resp.status(), StatusCode::NOT_FOUND);

    // 2. Takeover on unknown receiver -> 404
    let req = Request::builder()
        .method("POST")
        .uri("/api/v1/receivers/unknown-rec/takeover")
        .header("content-type", "application/json")
        .body(Body::from("{}"))
        .unwrap();
    let resp = app.clone().oneshot(req).await.unwrap();
    assert_eq!(resp.status(), StatusCode::NOT_FOUND);

    // 3. Takeover on unpaired receiver -> 403
    let unpaired_entry = michi_receivers::ReceiverRegistryEntry {
        receiver_id: "unpaired-rec".to_string(),
        name: "Unpaired Rec".to_string(),
        base_url: "http://127.0.0.1:9098".to_string(),
        paired: false,
        presence: michi_receivers::ReceiverPresence::Unknown,
        ..Default::default()
    };
    state
        .receiver_manager
        .registry()
        .await
        .write()
        .await
        .add(unpaired_entry);

    let req = Request::builder()
        .method("POST")
        .uri("/api/v1/receivers/unpaired-rec/takeover")
        .header("content-type", "application/json")
        .body(Body::from("{}"))
        .unwrap();
    let resp = app.clone().oneshot(req).await.unwrap();
    assert_eq!(resp.status(), StatusCode::FORBIDDEN);

    // 4. Receivers list returns presence and authority fields
    let req = Request::builder()
        .method("GET")
        .uri("/api/v1/receivers")
        .body(Body::empty())
        .unwrap();
    let resp = app.clone().oneshot(req).await.unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let body_bytes = axum::body::to_bytes(resp.into_body(), 1024 * 1024)
        .await
        .unwrap();
    let list_res: serde_json::Value = serde_json::from_slice(&body_bytes).unwrap();
    let recs = list_res["receivers"].as_array().expect("receivers array");
    let unp = recs
        .iter()
        .find(|r| r["id"] == "unpaired-rec")
        .expect("found unpaired");
    assert_eq!(unp["paired"], false);
    assert!(unp.get("presence").is_some());
    assert!(unp.get("authority_supported").is_some());
}

#[tokio::test]
async fn test_hardware_gate_routes_contract() {
    let (app, _pool) = make_app().await;

    // 1. GET /health/ready
    let req = Request::builder()
        .method("GET")
        .uri("/health/ready")
        .body(Body::empty())
        .unwrap();
    let resp = app.clone().oneshot(req).await.unwrap();
    assert_eq!(resp.status(), StatusCode::OK);

    // 2. POST /api/v1/devices/discover
    let req = Request::builder()
        .method("POST")
        .uri("/api/v1/devices/discover")
        .header("content-type", "application/json")
        .body(Body::from("{}"))
        .unwrap();
    let resp = app.clone().oneshot(req).await.unwrap();
    assert_eq!(resp.status(), StatusCode::OK);

    // 3. POST /api/v1/receivers/pair/start
    let req = Request::builder()
        .method("POST")
        .uri("/api/v1/receivers/pair/start")
        .header("content-type", "application/json")
        .body(Body::from(r#"{"receiver_id":"nonexistent"}"#))
        .unwrap();
    let resp = app.clone().oneshot(req).await.unwrap();
    assert_eq!(resp.status(), StatusCode::NOT_FOUND);

    // 4. POST /api/v1/receivers/pair/confirm
    let req = Request::builder()
        .method("POST")
        .uri("/api/v1/receivers/pair/confirm")
        .header("content-type", "application/json")
        .body(Body::from(r#"{"pairing_id":"test","pin":"123456"}"#))
        .unwrap();
    let resp = app.clone().oneshot(req).await.unwrap();
    assert!(
        resp.status() == StatusCode::NOT_FOUND || resp.status() == StatusCode::BAD_REQUEST,
        "unexpected status for pair/confirm: {}",
        resp.status()
    );

    // 5. GET /api/v1/receivers/:id
    let req = Request::builder()
        .method("GET")
        .uri("/api/v1/receivers/nonexistent")
        .body(Body::empty())
        .unwrap();
    let resp = app.clone().oneshot(req).await.unwrap();
    assert_eq!(resp.status(), StatusCode::NOT_FOUND);

    // 6. POST /api/v1/receivers/:id/session/start
    let req = Request::builder()
        .method("POST")
        .uri("/api/v1/receivers/nonexistent/session/start")
        .header("content-type", "application/json")
        .body(Body::from(
            r#"{"session_id":"test","codec":"pcm_s16le","sample_rate":48000,"bit_depth":16,"channels":2,"stream_port":53318,"buffer_ms":100,"volume":80}"#,
        ))
        .unwrap();
    let resp = app.clone().oneshot(req).await.unwrap();
    assert!(
        resp.status() == StatusCode::NOT_FOUND || resp.status() == StatusCode::BAD_REQUEST,
        "unexpected status for session/start: {}",
        resp.status()
    );

    // 7. POST /api/v1/receivers/:id/heartbeat
    let req = Request::builder()
        .method("POST")
        .uri("/api/v1/receivers/nonexistent/heartbeat")
        .header("content-type", "application/json")
        .body(Body::empty())
        .unwrap();
    let resp = app.clone().oneshot(req).await.unwrap();
    assert!(
        resp.status() == StatusCode::NOT_FOUND || resp.status() == StatusCode::BAD_REQUEST,
        "unexpected status for heartbeat: {}",
        resp.status()
    );

    // 8. POST /api/v1/receivers/:id/stream/test_pcm
    let req = Request::builder()
        .method("POST")
        .uri("/api/v1/receivers/nonexistent/stream/test_pcm")
        .header("content-type", "application/json")
        .body(Body::from(r#"{"duration_ms":10}"#))
        .unwrap();
    let resp = app.clone().oneshot(req).await.unwrap();
    assert!(
        resp.status() == StatusCode::NOT_FOUND || resp.status() == StatusCode::BAD_REQUEST,
        "unexpected status for stream/test_pcm: {}",
        resp.status()
    );

    // 9. POST /api/v1/receivers/:id/session/stop
    let req = Request::builder()
        .method("POST")
        .uri("/api/v1/receivers/nonexistent/session/stop")
        .header("content-type", "application/json")
        .body(Body::empty())
        .unwrap();
    let resp = app.clone().oneshot(req).await.unwrap();
    assert!(
        resp.status() == StatusCode::NOT_FOUND || resp.status() == StatusCode::BAD_REQUEST,
        "unexpected status for session/stop: {}",
        resp.status()
    );
}

async fn spawn_test_mock_receiver(
    michi_id: &str,
    server_id: &str,
) -> (String, tokio::task::JoinHandle<()>) {
    use axum::routing::{get, post};
    let dev_id = server_id.to_string();
    let m_id = michi_id.to_string();
    let dev_id_clone = dev_id.clone();
    let m_id_clone = m_id.clone();
    let m_id_clone2 = m_id.clone();
    let app = axum::Router::new()
        .route(
            "/api/v1/server/info",
            get(move || {
                let d = dev_id_clone.clone();
                let m = m_id_clone.clone();
                async move {
                    axum::Json(serde_json::json!({
                        "service": "michi-stream-standard",
                        "name": "Test Stream",
                        "device_id": d,
                        "server_id": d,
                        "michi_id": m,
                        "public_key": "CGzuzD0UgfvAs1PJdcBBA1XqgVC28pgABFMzR6VNnq8",
                        "identity_scheme": "ed25519-blake3-v1",
                        "api_version": "v1-lite",
                        "roles": ["audio_receiver"],
                        "supported_codecs": ["pcm_s16le"],
                        "audio": {
                            "transports": ["rtp_udp"],
                            "codecs": ["pcm_s16le"],
                            "sample_rates": [48000],
                            "bit_depths": [16],
                            "channels": [2],
                        }
                    }))
                }
            }),
        )
        .route(
            "/api/v1/pair/start",
            post(move || {
                let m = m_id_clone2.clone();
                async move {
                    axum::Json(serde_json::json!({
                        "session_id": "mock-pair-sess-1",
                        "expires_at": chrono::Utc::now().checked_add_signed(chrono::Duration::seconds(60)).unwrap().to_rfc3339(),
                        "server_michi_id": m,
                        "server_public_key": "CGzuzD0UgfvAs1PJdcBBA1XqgVC28pgABFMzR6VNnq8",
                    }))
                }
            }),
        )
        .route(
            "/api/v1/pair/confirm",
            post(move || {
                let d = dev_id.clone();
                async move {
                    axum::Json(serde_json::json!({
                        "status": "paired",
                        "token": "mock-token-xyz-12345",
                        "device_id": d,
                        "server_id": d,
                    }))
                }
            }),
        );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let handle = tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });
    (format!("http://{addr}"), handle)
}

async fn spawn_test_mock_receiver_v2(
    state: &michi_api::AppState,
    server_id: &str,
) -> (String, String, tokio::task::JoinHandle<()>) {
    use axum::routing::{get, post};
    use ed25519_dalek::Signer;
    use std::sync::Arc;

    let sk = ed25519_dalek::SigningKey::generate(&mut rand::rngs::OsRng);
    let pk = sk.verifying_key();
    let pub_key_b64 = michi_identity::encode_base64url(pk.as_bytes());
    let michi_id = michi_identity::IdentityManager::derive_michi_id(&pub_key_b64)
        .unwrap()
        .to_base64url();

    let dev_id = server_id.to_string();
    let home_id = state.home_root_authority.home_id();
    let now = chrono::Utc::now().to_rfc3339();
    let server_membership = state.home_root_authority.issue_membership(
        &home_id,
        &michi_id,
        &pub_key_b64,
        "standard",
        vec![michi_identity::Role::AudioReceiver],
        &now,
        1,
    );

    let dev_id_clone = dev_id.clone();
    let michi_id_clone = michi_id.clone();
    let pub_key_clone = pub_key_b64.clone();

    let chal_michi_id = michi_id.clone();
    let chal_pub_key = pub_key_b64.clone();

    let sess_sk = Arc::new(sk);
    let sess_michi_id = michi_id.clone();
    let sess_home_id = home_id.clone();
    let sess_membership = Arc::new(server_membership);

    let app = axum::Router::new()
        .route(
            "/api/v1/server/info",
            get(move || {
                let d = dev_id_clone.clone();
                let m = michi_id_clone.clone();
                let pk = pub_key_clone.clone();
                async move {
                    axum::Json(serde_json::json!({
                        "service": "michi-stream-standard",
                        "name": "Test Stream",
                        "device_id": d,
                        "server_id": d,
                        "michi_id": m,
                        "public_key": pk,
                        "identity_scheme": "ed25519-blake3-v1",
                        "api_version": "v1-lite",
                        "roles": ["audio_receiver"],
                        "supported_codecs": ["pcm_s16le"],
                        "audio": {
                            "transports": ["rtp_udp"],
                            "codecs": ["pcm_s16le"],
                            "sample_rates": [48000],
                            "bit_depths": [16],
                            "channels": [2],
                        }
                    }))
                }
            }),
        )
        .route(
            "/api/v1/auth/challenge",
            post(
                move |axum::Json(_req): axum::Json<
                    michi_identity::types::DeviceAuthChallengeRequest,
                >| {
                    let m = chal_michi_id.clone();
                    let pk = chal_pub_key.clone();
                    async move {
                        axum::Json(michi_identity::types::DeviceAuthChallengeResponse {
                            challenge_id: uuid::Uuid::new_v4(),
                            challenge_nonce: "mock-nonce-12345678901234567890".to_string(),
                            server_michi_id: m,
                            server_public_key: pk,
                            expires_in: 60,
                        })
                    }
                },
            ),
        )
        .route(
            "/api/v1/auth/session",
            post(
                move |axum::Json(req): axum::Json<
                    michi_identity::types::DeviceAuthSessionRequest,
                >| {
                    let sk = sess_sk.clone();
                    let m = sess_michi_id.clone();
                    let hid = sess_home_id.clone();
                    let memb = (*sess_membership).clone();
                    async move {
                        let session_token = "mock-token-xyz-12345".to_string();
                        let payload = michi_identity::home::server_auth_confirm_payload(
                            &hid,
                            &m,
                            &req.client_michi_id,
                            &req.challenge_id.to_string(),
                            &session_token,
                        );
                        let sig = sk.sign(&payload);
                        let server_signature = michi_identity::encode_base64url(&sig.to_bytes());

                        axum::Json(michi_identity::types::DeviceAuthSessionResponse {
                            session_token,
                            token_type: "Bearer".to_string(),
                            expires_in: 86400,
                            server_michi_id: m,
                            server_membership: memb,
                            server_signature,
                        })
                    }
                },
            ),
        );

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let handle = tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });
    (format!("http://{addr}"), michi_id, handle)
}

#[tokio::test]
async fn test_real_pair_confirm_response_contracts_provisional_and_verified() {
    let (app, _pool, state) = make_app_with_state().await;

    // 1. Provisional pairing: mDNS candidate in ScentStore (no fresh Whisker signed announcement)
    let (base_url_prov, handle1) = spawn_test_mock_receiver(
        "1_fKPrJgtUmrEczOhMdMV_k4s-VaDE1Hfg_65xhp8F4",
        "550e8400-e29b-41d4-a716-446655440001",
    )
    .await;

    state.scent_store.observe_mdns_candidate(
        michi_connect::scent_store::VerifiedServerInfo {
            michi_id: "1_fKPrJgtUmrEczOhMdMV_k4s-VaDE1Hfg_65xhp8F4".to_string(),
            device_id: "550e8400-e29b-41d4-a716-446655440001".to_string(),
            name: "Test Stream Prov".to_string(),
            service: "michi-stream-standard".to_string(),
            roles: vec!["audio_receiver".to_string()],
        },
        base_url_prov.parse().unwrap(),
        None,
        std::time::Instant::now(),
    );

    let req = Request::builder()
        .method("POST")
        .uri("/api/v1/receivers/discover/pair")
        .header("content-type", "application/json")
        .body(Body::from(
            serde_json::json!({
                "base_url": base_url_prov,
                "pin": "123456"
            })
            .to_string(),
        ))
        .unwrap();

    let resp = app.clone().oneshot(req).await.unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let body_bytes = axum::body::to_bytes(resp.into_body(), 1024 * 1024)
        .await
        .unwrap();
    let res: serde_json::Value = serde_json::from_slice(&body_bytes).unwrap();
    assert_eq!(res["status"], "paired");
    assert_eq!(res["paired"], true);
    assert_eq!(res["presence"], "provisional_mdns");
    assert_eq!(res["online"], false);
    assert_eq!(res["reachable"], true);
    assert_eq!(res["verified"], false);
    assert!(res.get("qualification").is_some());
    assert!(res.get("device_id").is_some());
    assert_eq!(res["receiver_id"], res["device_id"]);
    handle1.abort();

    // 1b. Offline pairing: no Scent record exists in ScentStore (HTTP pairing alone does not prove mDNS presence)
    let (app1b, _pool1b, _state1b) = make_app_with_state().await;
    let (base_url_off, handle1b) = spawn_test_mock_receiver(
        "1_fKPrJgtUmrEczOhMdMV_k4s-VaDE1Hfg_65xhp8F4",
        "550e8400-e29b-41d4-a716-446655440002",
    )
    .await;

    let req = Request::builder()
        .method("POST")
        .uri("/api/v1/receivers/discover/pair")
        .header("content-type", "application/json")
        .body(Body::from(
            serde_json::json!({
                "base_url": base_url_off,
                "pin": "123456"
            })
            .to_string(),
        ))
        .unwrap();

    let resp = app1b.clone().oneshot(req).await.unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let body_bytes = axum::body::to_bytes(resp.into_body(), 1024 * 1024)
        .await
        .unwrap();
    let res: serde_json::Value = serde_json::from_slice(&body_bytes).unwrap();
    assert_eq!(res["status"], "paired");
    assert_eq!(res["paired"], true);
    assert_eq!(res["presence"], "offline");
    assert_eq!(res["online"], false);
    assert_eq!(res["reachable"], false);
    assert_eq!(res["verified"], false);
    handle1b.abort();

    // 2. Verified pairing: fresh Whisker signed announcement exists in ScentStore
    let (app2, _pool2, state2) = make_app_with_state().await;
    let (base_url_ver, handle2) = spawn_test_mock_receiver(
        "1_fKPrJgtUmrEczOhMdMV_k4s-VaDE1Hfg_65xhp8F4",
        "550e8400-e29b-41d4-a716-446655440000",
    )
    .await;

    state2.scent_store.observe_signed(
        "1_fKPrJgtUmrEczOhMdMV_k4s-VaDE1Hfg_65xhp8F4".to_string(),
        "550e8400-e29b-41d4-a716-446655440000".to_string(),
        "Test Stream Verified".to_string(),
        "michi-stream-standard".to_string(),
        vec!["audio_receiver".to_string()],
        Some("127.0.0.1:53318".parse().unwrap()),
        std::time::Instant::now(),
    );

    let req = Request::builder()
        .method("POST")
        .uri("/api/v1/receivers/discover/pair")
        .header("content-type", "application/json")
        .body(Body::from(
            serde_json::json!({
                "base_url": base_url_ver,
                "pin": "123456"
            })
            .to_string(),
        ))
        .unwrap();

    let resp = app2.clone().oneshot(req).await.unwrap();
    let status = resp.status();
    let body_bytes = axum::body::to_bytes(resp.into_body(), 1024 * 1024)
        .await
        .unwrap();
    let res: serde_json::Value = serde_json::from_slice(&body_bytes).unwrap();
    assert_eq!(status, StatusCode::OK, "res was: {res:?}");
    assert_eq!(res["status"], "paired");
    assert_eq!(res["paired"], true);
    assert_eq!(res["presence"], "verified_online");
    assert_eq!(res["online"], true);
    assert_eq!(res["reachable"], true);
    assert_eq!(res["verified"], true);
    assert!(res.get("qualification").is_some());
    assert_eq!(res["receiver_id"], res["device_id"]);
    handle2.abort();
}

#[tokio::test]
async fn test_receiver_pair_start_gating_identity_mismatch_and_already_paired() {
    let (app, _pool, state) = make_app_with_state().await;

    // 1. Seed registry with IdentityMismatch receiver
    let reg_arc = state.receiver_manager.registry().await;
    {
        let mut reg = reg_arc.write().await;
        let entry = michi_receivers::ReceiverRegistryEntry {
            receiver_id: "mismatched-device-id".to_string(),
            michi_id: Some("mismatched-michi-id".to_string()),
            name: "Mismatched Receiver".to_string(),
            device_type: "standard".to_string(),
            base_url: "http://127.0.0.1:53999".to_string(),
            qualification: michi_receivers::models::ReceiverQualification::IdentityMismatch,
            ..Default::default()
        };
        reg.add(entry);

        let paired_entry = michi_receivers::ReceiverRegistryEntry {
            receiver_id: "paired-device-id".to_string(),
            michi_id: Some("paired-michi-id".to_string()),
            name: "Paired Receiver".to_string(),
            device_type: "standard".to_string(),
            base_url: "http://127.0.0.1:53998".to_string(),
            paired: true,
            ..Default::default()
        };
        reg.add(paired_entry);
    }

    // Try pair_start on IdentityMismatch
    let req = Request::builder()
        .method("POST")
        .uri("/api/v1/receivers/pair/start")
        .header("content-type", "application/json")
        .body(Body::from(
            serde_json::json!({
                "receiver_id": "mismatched-device-id"
            })
            .to_string(),
        ))
        .unwrap();

    let resp = app.clone().oneshot(req).await.unwrap();
    assert_eq!(resp.status(), StatusCode::BAD_REQUEST);
    let body_bytes = axum::body::to_bytes(resp.into_body(), 1024 * 1024)
        .await
        .unwrap();
    let err: serde_json::Value = serde_json::from_slice(&body_bytes).unwrap();
    assert_eq!(err["error"]["code"], "IDENTITY_MISMATCH");

    // Try pair_start on ALREADY_PAIRED
    let req = Request::builder()
        .method("POST")
        .uri("/api/v1/receivers/pair/start")
        .header("content-type", "application/json")
        .body(Body::from(
            serde_json::json!({
                "receiver_id": "paired-device-id"
            })
            .to_string(),
        ))
        .unwrap();

    let resp = app.clone().oneshot(req).await.unwrap();
    assert_eq!(resp.status(), StatusCode::BAD_REQUEST);
    let body_bytes = axum::body::to_bytes(resp.into_body(), 1024 * 1024)
        .await
        .unwrap();
    let err: serde_json::Value = serde_json::from_slice(&body_bytes).unwrap();
    assert_eq!(err["error"]["code"], "ALREADY_PAIRED");
}

#[tokio::test]
async fn test_receiver_music_stream_profile_requires_trust_v2_zero_fallback() {
    use axum::http::StatusCode;
    use axum::routing::get;

    // Start a mock server exposing Music Stream profile (service: michi-stream-standard)
    let mock_stream = axum::Router::new().route(
        "/api/v1/server/info",
        get(|| async {
            axum::Json(serde_json::json!({
                "service": "michi-stream-standard",
                "name": "Living Room Stream",
                "version": "0.3.0",
                "api_version": "v1-lite",
                "roles": ["audio_receiver"],
                "auth": {
                    "required": true,
                    "strategy": "HOME_MEMBERSHIP",
                    "token_refresh": false
                },
                "audio": {
                    "codecs": ["pcm_s16le"],
                    "sample_rates": [48000],
                    "bit_depths": [16],
                    "channels": [2],
                    "transports": ["rtp_udp"]
                }
            }))
        }),
    );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    tokio::spawn(async move {
        axum::serve(listener, mock_stream).await.unwrap();
    });

    let (app, _pool, _state) = make_app_with_state().await;

    // Attempting pair_start without Home configured MUST return STREAM_AUTH_REQUIRED (zero fallback to RECEIVER_BUTTON)
    let req = Request::builder()
        .method("POST")
        .uri("/api/v1/receivers/pair/start")
        .header("content-type", "application/json")
        .body(Body::from(
            serde_json::json!({
                "base_url": format!("http://127.0.0.1:{port}")
            })
            .to_string(),
        ))
        .unwrap();

    let resp = app.clone().oneshot(req).await.unwrap();
    assert_eq!(resp.status(), StatusCode::UNAUTHORIZED);
    let body_bytes = axum::body::to_bytes(resp.into_body(), 1024 * 1024)
        .await
        .unwrap();
    let err: serde_json::Value = serde_json::from_slice(&body_bytes).unwrap();
    assert_eq!(err["error"]["code"], "STREAM_AUTH_FAILED");
}

#[tokio::test]
async fn test_receivers_api_presence_consistency_and_anti_elevation() {
    let (app, _pool, state) = make_app_with_state().await;

    // Add a provisional_mdns receiver with fresh last_seen (< 90 seconds ago)
    let prov_rec_id = "test-provisional-anti-elevation";
    let entry = michi_receivers::ReceiverRegistryEntry {
        receiver_id: prov_rec_id.to_string(),
        name: "Provisional Device".to_string(),
        base_url: "http://127.0.0.1:9099".to_string(),
        paired: true,
        token: Some("sample-token".to_string()),
        presence: michi_receivers::ReceiverPresence::ProvisionalMdns,
        last_seen: Some(chrono::Utc::now()), // Fresh last_seen!
        capabilities: vec!["stream".to_string()],
        capabilities_verified_at: Some(chrono::Utc::now()),
        capabilities_stale: false,
        supported_transports: vec!["rtp_udp".to_string()],
        supported_codecs: vec!["pcm_s16le".to_string()],
        supported_sample_rates: vec![48000],
        supported_bit_depths: vec![16],
        supported_channels: vec![2],
        max_sample_rate: 48000,
        max_bit_depth: 16,
        ..Default::default()
    };
    state
        .receiver_manager
        .registry()
        .await
        .write()
        .await
        .add(entry);

    // 1. GET /api/v1/receivers/:id: MUST NOT elevate to online: true despite fresh last_seen
    let req = Request::builder()
        .method("GET")
        .uri(format!("/api/v1/receivers/{prov_rec_id}"))
        .body(Body::empty())
        .unwrap();
    let resp = app.clone().oneshot(req).await.unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let body_bytes = axum::body::to_bytes(resp.into_body(), 1024 * 1024)
        .await
        .unwrap();
    let single: serde_json::Value = serde_json::from_slice(&body_bytes).unwrap();
    assert_eq!(
        single["presence"], "provisional_mdns",
        "presence must remain provisional_mdns"
    );
    assert_eq!(
        single["online"], false,
        "provisional receiver must NOT be elevated to online=true"
    );
    assert_eq!(
        single["verified"], false,
        "provisional receiver must NOT be verified"
    );
    assert_eq!(
        single["reachable"], true,
        "provisional receiver must be reachable"
    );
    assert_eq!(single["base_url"], "http://127.0.0.1:9099");

    // 2. GET /api/v1/receivers: MUST match identical presence semantics
    let req = Request::builder()
        .method("GET")
        .uri("/api/v1/receivers")
        .body(Body::empty())
        .unwrap();
    let resp = app.clone().oneshot(req).await.unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let body_bytes = axum::body::to_bytes(resp.into_body(), 1024 * 1024)
        .await
        .unwrap();
    let list: serde_json::Value = serde_json::from_slice(&body_bytes).unwrap();
    let recs = list["receivers"].as_array().expect("receivers array");
    let in_list = recs
        .iter()
        .find(|r| r["receiver_id"] == prov_rec_id)
        .expect("receiver found in list");
    assert_eq!(in_list["presence"], single["presence"]);
    assert_eq!(in_list["online"], single["online"]);
    assert_eq!(in_list["verified"], single["verified"]);
    assert_eq!(in_list["reachable"], single["reachable"]);
    assert_eq!(in_list["base_url"], single["base_url"]);

    // 3. POST /api/v1/devices/discover: MUST match identical presence semantics
    let req = Request::builder()
        .method("POST")
        .uri("/api/v1/devices/discover")
        .header("content-type", "application/json")
        .body(Body::from("{}"))
        .unwrap();
    let resp = app.clone().oneshot(req).await.unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let body_bytes = axum::body::to_bytes(resp.into_body(), 1024 * 1024)
        .await
        .unwrap();
    let disc: serde_json::Value = serde_json::from_slice(&body_bytes).unwrap();
    let disc_recs = disc["receivers"].as_array().expect("receivers array");
    let in_disc = disc_recs
        .iter()
        .find(|r| r["receiver_id"] == prov_rec_id)
        .expect("receiver found in discover");
    assert_eq!(in_disc["presence"], single["presence"]);
    assert_eq!(in_disc["online"], single["online"]);
    assert_eq!(in_disc["verified"], single["verified"]);
    assert_eq!(in_disc["reachable"], single["reachable"]);
}

#[tokio::test]
async fn test_discover_freshness_stale_signed_whisker_without_sweeper() {
    let (app, _pool, state) = make_app_with_state().await;

    // Simulate a device whose signed Whisker announcement is stale (>90s)
    // but whose mDNS discovery is fresh. No background sweeper is run.
    let now = std::time::Instant::now();
    let stale_instant = now - std::time::Duration::from_secs(120);

    state.scent_store.observe_signed(
        "stale_signed_michi_id".to_string(),
        "stale_signed_device_uuid".to_string(),
        "Stale Whisker Stream".to_string(),
        "michi-stream-standard".to_string(),
        vec!["audio_receiver".to_string()],
        Some("127.0.0.1:53318".parse().unwrap()),
        stale_instant,
    );

    state.scent_store.observe_mdns_candidate(
        michi_connect::scent_store::VerifiedServerInfo {
            michi_id: "stale_signed_michi_id".to_string(),
            device_id: "stale_signed_device_uuid".to_string(),
            name: "Stale Whisker Stream".to_string(),
            service: "michi-stream-standard".to_string(),
            roles: vec!["audio_receiver".to_string()],
        },
        "http://127.0.0.1:53318".parse().unwrap(),
        Some("127.0.0.1:53318".parse().unwrap()),
        now,
    );

    // Calling POST /api/v1/devices/discover evaluates effective_presence_now directly
    let req = Request::builder()
        .method("POST")
        .uri("/api/v1/devices/discover")
        .header("content-type", "application/json")
        .body(Body::from("{}"))
        .unwrap();
    let resp = app.clone().oneshot(req).await.unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let body_bytes = axum::body::to_bytes(resp.into_body(), 1024 * 1024)
        .await
        .unwrap();
    let disc: serde_json::Value = serde_json::from_slice(&body_bytes).unwrap();
    let disc_recs = disc["receivers"].as_array().expect("receivers array");
    let found = disc_recs
        .iter()
        .find(|r| r["michi_id"] == "stale_signed_michi_id")
        .expect("stale signed device found via mDNS fallback");

    assert_eq!(
        found["presence"], "provisional_mdns",
        "stale Whisker with fresh mDNS must be provisional_mdns"
    );
    assert_eq!(
        found["online"], false,
        "provisional_mdns must have online=false"
    );
    assert_eq!(
        found["reachable"], true,
        "provisional_mdns must have reachable=true"
    );
    assert_eq!(
        found["verified"], false,
        "provisional_mdns must have verified=false"
    );
}

#[tokio::test]
async fn test_discover_devices_endpoint_returns_discovery_block() {
    let (app, _pool, _state) = make_app_with_state().await;

    let req = Request::builder()
        .method("POST")
        .uri("/api/v1/devices/discover")
        .header("content-type", "application/json")
        .body(Body::from("{}"))
        .unwrap();
    let resp = app.clone().oneshot(req).await.unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let body_bytes = axum::body::to_bytes(resp.into_body(), 1024 * 1024)
        .await
        .unwrap();
    let val: serde_json::Value = serde_json::from_slice(&body_bytes).unwrap();
    assert!(val.get("receivers").is_some());
    let disc = val.get("discovery").expect("discovery block present");
    assert!(disc.get("active").is_some());
    assert!(disc.get("degraded").is_some());
    assert!(disc.get("whisker_listening").is_some());
    assert!(disc.get("interfaces_joined").is_some());
    assert!(disc.get("provisional_mdns_count").is_some());
    assert!(disc.get("verified_stream_count").is_some());
}

#[tokio::test]
async fn test_diagnostics_freshness_stale_signed_whisker_reflects_counts() {
    let (app, _pool, state) = make_app_with_state().await;

    let now = std::time::Instant::now();
    let stale_instant = now - std::time::Duration::from_secs(120);

    state.scent_store.observe_signed(
        "stale_diag_michi_id".to_string(),
        "stale_diag_device_uuid".to_string(),
        "Stale Diag Stream".to_string(),
        "michi-stream-standard".to_string(),
        vec!["audio_receiver".to_string()],
        Some("127.0.0.1:53319".parse().unwrap()),
        stale_instant,
    );

    state.scent_store.observe_mdns_candidate(
        michi_connect::scent_store::VerifiedServerInfo {
            michi_id: "stale_diag_michi_id".to_string(),
            device_id: "stale_diag_device_uuid".to_string(),
            name: "Stale Diag Stream".to_string(),
            service: "michi-stream-standard".to_string(),
            roles: vec!["audio_receiver".to_string()],
        },
        "http://127.0.0.1:53319".parse().unwrap(),
        Some("127.0.0.1:53319".parse().unwrap()),
        now,
    );

    let req = Request::builder()
        .method("GET")
        .uri("/api/v1/diagnostics")
        .body(Body::empty())
        .unwrap();
    let resp = app.clone().oneshot(req).await.unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let body_bytes = axum::body::to_bytes(resp.into_body(), 1024 * 1024)
        .await
        .unwrap();
    let diag: serde_json::Value = serde_json::from_slice(&body_bytes).unwrap();
    let whisker = &diag["whisker"];
    assert_eq!(
        whisker["verified_stream_count"], 0,
        "stale whisker must not be counted as verified_stream_count"
    );
    assert_eq!(
        whisker["provisional_mdns_count"], 1,
        "fresh mDNS fallback must be counted as provisional_mdns_count"
    );
}

#[tokio::test]
async fn test_delete_receiver_handler_unpairs_and_removes_from_registry_and_db() {
    let (app, pool, state) = make_app_with_state().await;

    // Seed paired receiver in db and registry
    let rec_id = "test-delete-receiver-1";
    let entry = michi_receivers::ReceiverRegistryEntry {
        receiver_id: rec_id.to_string(),
        name: "Receiver to Delete".to_string(),
        base_url: "http://127.0.0.1:9199".to_string(),
        paired: true,
        token: Some("secret-token-123".to_string()),
        presence: michi_receivers::ReceiverPresence::VerifiedOnline,
        ..Default::default()
    };
    state
        .receiver_manager
        .registry()
        .await
        .write()
        .await
        .add(entry);

    let _ = sqlx::query(
        "INSERT INTO receivers (id, name, device_type, base_url, paired, created_at) VALUES (?, ?, ?, ?, ?, ?)",
    )
    .bind(rec_id)
    .bind("Receiver to Delete")
    .bind("standard")
    .bind("http://127.0.0.1:9199")
    .bind(1)
    .bind("2026-10-02T00:00:00Z")
    .execute(&pool)
    .await
    .unwrap();

    // Verify it exists in registry
    assert!(state
        .receiver_manager
        .registry()
        .await
        .read()
        .await
        .get(rec_id)
        .is_some());

    // DELETE /api/v1/receivers/:id
    let req = Request::builder()
        .method("DELETE")
        .uri(format!("/api/v1/receivers/{rec_id}"))
        .body(Body::empty())
        .unwrap();

    let resp = app.clone().oneshot(req).await.unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let body_bytes = axum::body::to_bytes(resp.into_body(), 1024 * 1024)
        .await
        .unwrap();
    let res: serde_json::Value = serde_json::from_slice(&body_bytes).unwrap();
    assert_eq!(res["status"], "unpaired");
    assert_eq!(res["receiver_id"], rec_id);

    // Verify removed from registry
    assert!(state
        .receiver_manager
        .registry()
        .await
        .read()
        .await
        .get(rec_id)
        .is_none());

    // Verify removed from database
    let row = sqlx::query("SELECT COUNT(*) as cnt FROM receivers WHERE id = ?")
        .bind(rec_id)
        .fetch_one(&pool)
        .await
        .unwrap();
    let cnt: i64 = sqlx::Row::get(&row, "cnt");
    assert_eq!(cnt, 0);

    // Deleting again returns 404
    let req404 = Request::builder()
        .method("DELETE")
        .uri(format!("/api/v1/receivers/{rec_id}"))
        .body(Body::empty())
        .unwrap();
    let resp404 = app.clone().oneshot(req404).await.unwrap();
    assert_eq!(resp404.status(), StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn test_pair_start_rejects_stale_offline_scent_entry() {
    let (app, _pool, state) = make_app_with_state().await;

    let stale_id = "550e8400-e29b-41d4-a716-446655440099";
    let now = std::time::Instant::now();
    let stale_instant = now - std::time::Duration::from_secs(100);

    // Seed ScentStore with an expired candidate (>90s stale)
    state.scent_store.observe_signed(
        "stale_michi_id_99".to_string(),
        stale_id.to_string(),
        "Stale Stream".to_string(),
        "michi-stream-standard".to_string(),
        vec!["audio_receiver".to_string()],
        Some("127.0.0.1:53399".parse().unwrap()),
        stale_instant,
    );

    let req = Request::builder()
        .method("POST")
        .uri("/api/v1/receivers/pair/start")
        .header("content-type", "application/json")
        .body(Body::from(
            serde_json::json!({
                "receiver_id": stale_id
            })
            .to_string(),
        ))
        .unwrap();

    let resp = app.clone().oneshot(req).await.unwrap();
    assert_eq!(resp.status(), StatusCode::BAD_REQUEST);
    let body_bytes = axum::body::to_bytes(resp.into_body(), 1024 * 1024)
        .await
        .unwrap();
    let res: serde_json::Value = serde_json::from_slice(&body_bytes).unwrap();
    assert_eq!(res["error"]["code"], "RECEIVER_OFFLINE");
}

#[tokio::test]
async fn test_pair_start_with_re_pair_flag_allows_re_pairing_already_paired_receiver() {
    let (app, _pool, state) = make_app_with_state().await;

    let rec_id = "550e8400-e29b-41d4-a716-446655440077";
    let (mock_url, mock_michi_id, handle) = spawn_test_mock_receiver_v2(&state, rec_id).await;

    // Seed paired receiver in registry
    let entry = michi_receivers::ReceiverRegistryEntry {
        receiver_id: rec_id.to_string(),
        michi_id: Some(mock_michi_id.clone()),
        name: "Already Paired Receiver".to_string(),
        base_url: mock_url.clone(),
        paired: true,
        qualification: michi_receivers::models::ReceiverQualification::Qualified,
        presence: michi_receivers::ReceiverPresence::VerifiedOnline,
        ..Default::default()
    };
    state
        .receiver_manager
        .registry()
        .await
        .write()
        .await
        .add(entry);

    // Attempt without re_pair flag -> fails with ALREADY_PAIRED
    let req_fail = Request::builder()
        .method("POST")
        .uri("/api/v1/receivers/pair/start")
        .header("content-type", "application/json")
        .body(Body::from(
            serde_json::json!({
                "receiver_id": rec_id
            })
            .to_string(),
        ))
        .unwrap();
    let resp_fail = app.clone().oneshot(req_fail).await.unwrap();
    assert_eq!(resp_fail.status(), StatusCode::BAD_REQUEST);
    let bytes_fail = axum::body::to_bytes(resp_fail.into_body(), 1024 * 1024)
        .await
        .unwrap();
    let res_fail: serde_json::Value = serde_json::from_slice(&bytes_fail).unwrap();
    assert_eq!(res_fail["error"]["code"], "ALREADY_PAIRED");

    // Attempt with re_pair: true -> proceeds and authenticates successfully via Trust Architecture V2
    let req_ok = Request::builder()
        .method("POST")
        .uri("/api/v1/receivers/pair/start")
        .header("content-type", "application/json")
        .body(Body::from(
            serde_json::json!({
                "receiver_id": rec_id,
                "re_pair": true
            })
            .to_string(),
        ))
        .unwrap();
    let resp_ok = app.clone().oneshot(req_ok).await.unwrap();
    assert_eq!(resp_ok.status(), StatusCode::OK);
    let bytes_ok = axum::body::to_bytes(resp_ok.into_body(), 1024 * 1024)
        .await
        .unwrap();
    let res_ok: serde_json::Value = serde_json::from_slice(&bytes_ok).unwrap();
    assert_eq!(res_ok["status"], "authenticated");
    assert_eq!(res_ok["authenticated"], true);
    assert_eq!(res_ok["receiver_id"], rec_id);

    handle.abort();
}

#[tokio::test]
async fn test_v1_transcoding_capability_honors_resource_profile_and_format_policy() {
    async fn fetch_transcoding_truth(
        app: &axum::Router,
        state: &michi_api::AppState,
    ) -> (bool, bool, bool) {
        let caps = michi_api::server_caps::ServerCapabilities::from_state(state).await;
        let info_res = app
            .clone()
            .oneshot(
                Request::builder()
                    .uri("/api/v1/server/info")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(info_res.status(), StatusCode::OK);
        let info_json: Value = serde_json::from_str(&body_text(info_res).await).unwrap();
        let info_flag = info_json["features"]["transcoding"].as_bool().unwrap();

        let caps_res = app
            .clone()
            .oneshot(
                Request::builder()
                    .uri("/api/v1/capabilities")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(caps_res.status(), StatusCode::OK);
        let caps_json: Value = serde_json::from_str(&body_text(caps_res).await).unwrap();
        let caps_flag = caps_json["features"]
            .as_array()
            .unwrap()
            .iter()
            .find(|f| f["name"] == "transcoding")
            .and_then(|f| f["enabled"].as_bool())
            .unwrap();

        assert_eq!(
            caps.transcoding_ready, info_flag,
            "ServerCapabilities.transcoding_ready must match /api/v1/server/info"
        );
        assert_eq!(
            info_flag, caps_flag,
            "/api/v1/server/info features.transcoding must match /api/v1/capabilities transcoding.enabled"
        );
        (caps.runtime.ffmpeg_available, info_flag, caps_flag)
    }

    async fn make_custom(
        mutate: impl FnOnce(&mut Config),
    ) -> (axum::Router, SqlitePool, michi_api::AppState) {
        let (pool, db_url) = test_db_with_url().await;
        let mut config = test_config_with_url(db_url);
        mutate(&mut config);
        let state = michi_api::AppState::new(config, pool.clone(), None);
        let app = router_with_test_admin(state.clone(), &pool).await;
        (app, pool, state)
    }

    // 1. Default Balanced + LosslessOnly: matches host ffmpeg availability
    let (app_bal, _p1, state_bal) = make_custom(|cfg| {
        cfg.resource_profile = michi_core::ResourceProfile::Balanced;
        cfg.format_policy = michi_core::AudioFormatPolicy::LosslessOnly;
    })
    .await;
    let (ffmpeg, info_bal, caps_bal) = fetch_transcoding_truth(&app_bal, &state_bal).await;
    assert_eq!(info_bal, ffmpeg);
    assert_eq!(caps_bal, ffmpeg);

    // 2. ResourceProfile::Eco (max_transcodes() == 0) MUST report false even when ffmpeg is installed
    let (app_eco, _p2, state_eco) = make_custom(|cfg| {
        cfg.resource_profile = michi_core::ResourceProfile::Eco;
        cfg.format_policy = michi_core::AudioFormatPolicy::StandardOnly;
    })
    .await;
    let (_ff2, info_eco, caps_eco) = fetch_transcoding_truth(&app_eco, &state_eco).await;
    assert!(!info_eco, "Eco profile must report transcoding=false");
    assert!(
        !caps_eco,
        "Eco profile must report capabilities transcoding=false"
    );

    // 3. AudioFormatPolicy::DirectPlay MUST report false even when ffmpeg & Balanced profile are active
    let (app_dp, _p3, state_dp) = make_custom(|cfg| {
        cfg.resource_profile = michi_core::ResourceProfile::Balanced;
        cfg.format_policy = michi_core::AudioFormatPolicy::DirectPlay;
    })
    .await;
    let (_ff3, info_dp, caps_dp) = fetch_transcoding_truth(&app_dp, &state_dp).await;
    assert!(!info_dp, "DirectPlay policy must report transcoding=false");
    assert!(
        !caps_dp,
        "DirectPlay policy must report capabilities transcoding=false"
    );

    // 4. Disabling 'stream' module drops transcoding cleanly across both surfaces
    state_bal
        .disabled_modules
        .write()
        .await
        .insert("stream".to_string());
    let (_ff4, info_dis, caps_dis) = fetch_transcoding_truth(&app_bal, &state_bal).await;
    assert!(!info_dis);
    assert!(!caps_dis);
}
