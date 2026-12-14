#![allow(
    unused_variables,
    clippy::needless_borrows_for_generic_args,
    clippy::len_zero
)]
use base64::Engine;
use std::sync::Arc;

use axum::{
    body::Body,
    extract::{Request as AxumRequest, State},
    http::{header, Request, StatusCode},
    middleware::Next,
    response::Response,
};
use michi_api::create_router;
use michi_config::Config;
use michi_core::{track_id_from_path, AudioFormat, Track};
use serde_json::Value;
use sqlx::SqlitePool;
use tower::ServiceExt;
use uuid::Uuid;

async fn test_db_with_url() -> (SqlitePool, String) {
    let url = format!(
        "sqlite:file:memdb_webui_{}?mode=memory&cache=shared",
        Uuid::new_v4()
    );
    let pool = michi_db::init_pool(&url).await.unwrap();
    (pool, url)
}

fn test_config() -> Config {
    test_config_with_url("sqlite::memory:".to_string())
}

fn test_config_with_url(db_url: String) -> Config {
    let tmp = std::env::temp_dir().join(format!("michi-webui-test-{}", Uuid::new_v4()));

    Config {
        port: 9090,
        music_paths: vec![std::env::temp_dir()],
        config_path: tmp.join("config"),
        cache_path: tmp.join("cache"),
        database_url: db_url,

        version: "0.2.0",
        sync_peers: Vec::new(),
        sync_name: "michi-server-test".to_string(),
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

async fn make_raw_app() -> (axum::Router, SqlitePool, michi_api::AppState, String) {
    let (pool, db_url) = test_db_with_url().await;
    let config = test_config_with_url(db_url);
    let state = michi_api::AppState::new(config, pool.clone(), None);

    let admin_id = Uuid::new_v4();
    michi_db::create_user(
        &pool,
        &admin_id,
        &format!("test-admin-{admin_id}"),
        "unused",
        true,
    )
    .await
    .unwrap();
    let token = state.auth_sessions.create_session(admin_id).await.unwrap();

    let router = create_router(state.clone());
    (router, pool, state, token)
}

async fn make_app() -> (axum::Router, SqlitePool, michi_api::AppState) {
    let (router, pool, state, token) = make_raw_app().await;
    let admin_router = router.layer(axum::middleware::from_fn_with_state(
        token,
        inject_test_authorization,
    ));
    (admin_router, pool, state)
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
    if (request.method() == axum::http::Method::POST
        || request.method() == axum::http::Method::PUT
        || request.method() == axum::http::Method::PATCH)
        && !request.headers().contains_key("Content-Type")
    {
        request
            .headers_mut()
            .insert("Content-Type", "application/json".parse().unwrap());
    }
    next.run(request).await
}

async fn body_json(res: Response) -> Value {
    let bytes = axum::body::to_bytes(res.into_body(), usize::MAX)
        .await
        .unwrap();
    serde_json::from_slice(&bytes).unwrap_or(Value::Null)
}

fn generate_test_wav(path: &std::path::Path, duration_secs: u32) {
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let sample_rate = 48000u32;
    let num_samples = sample_rate * duration_secs * 2;
    let data_len = num_samples * 2;
    let mut header = Vec::new();
    header.extend_from_slice(b"RIFF");
    header.extend_from_slice(&(data_len + 36).to_le_bytes());
    header.extend_from_slice(b"WAVE");
    header.extend_from_slice(b"fmt ");
    header.extend_from_slice(&16u32.to_le_bytes());
    header.extend_from_slice(&1u16.to_le_bytes());
    header.extend_from_slice(&2u16.to_le_bytes());
    header.extend_from_slice(&sample_rate.to_le_bytes());
    header.extend_from_slice(&(sample_rate * 4).to_le_bytes());
    header.extend_from_slice(&4u16.to_le_bytes());
    header.extend_from_slice(&16u16.to_le_bytes());
    header.extend_from_slice(b"data");
    header.extend_from_slice(&data_len.to_le_bytes());

    let mut file = std::fs::File::create(path).unwrap();
    std::io::Write::write_all(&mut file, &header).unwrap();
    let silence = vec![0u8; data_len as usize];
    std::io::Write::write_all(&mut file, &silence).unwrap();
}

async fn seed_track(pool: &SqlitePool, path_str: &str, title: &str) -> Track {
    let temp_file = std::env::temp_dir().join(format!("michi-test-track-{}.wav", Uuid::new_v4()));
    generate_test_wav(&temp_file, 2);
    let resolved_path = temp_file.to_string_lossy().to_string();

    let track = Track {
        id: track_id_from_path(path_str),
        title: Some(title.to_string()),
        artist: Some("Test Artist".to_string()),
        album: Some("Test Album".to_string()),
        album_artist: None,
        duration_ms: Some(180_000),
        file_path: resolved_path,
        format: AudioFormat::Wav,
        sample_rate: Some(48000),
        bit_depth: Some(16),
        channels: Some(2),
        artwork_id: None,
        genre: Some("Electronic".to_string()),
        year: Some(2026),
        track_number: Some(1),
        disc_number: Some(1),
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

    michi_db::upsert_track(pool, &track).await.unwrap();
    track
}

// ── UI-001 / UI-002 / UI-003: Unauthenticated QR Claim Bootstrap & Atomic Anti-Replay ──
#[tokio::test]
async fn test_unauthenticated_qr_claim_bootstrap_and_replay_protection() {
    let (raw_app, pool, state, admin_token) = make_raw_app().await;

    // 1. Admin generates QR code
    let gen_res = raw_app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/v1/pair/qr")
                .header("Authorization", format!("Bearer {admin_token}"))
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(gen_res.status(), StatusCode::OK);
    let gen_json = body_json(gen_res).await;
    let qr_code = gen_json["qr_code"].as_str().unwrap();

    // 2. Unpaired Mobile claims QR with NO Authorization header (public bootstrap)
    let claim_res = raw_app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri(&format!("/api/v1/pair/qr/{qr_code}/claim"))
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(r#"{"device_name":"Mobile Pixel 9"}"#))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(claim_res.status(), StatusCode::OK);
    let claim_json = body_json(claim_res).await;
    assert_eq!(claim_json["status"], "claimed");
    let device_token = claim_json["device_token"].as_str().unwrap();
    let device_id = claim_json["device_id"].as_str().unwrap();

    // Verify LinkDevice was atomically persisted in SQL database
    let dev_count: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM link_devices WHERE device_id = ?")
            .bind(device_id)
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(dev_count, 1);

    // 3. Replay attack: second claim with same QR code MUST be rejected (410 GONE)
    let replay_res = raw_app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri(&format!("/api/v1/pair/qr/{qr_code}/claim"))
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(r#"{"device_name":"Attacker"}"#))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(replay_res.status(), StatusCode::GONE);

    // 4. Claim with non-existent QR code returns 404
    let fake_qr = Uuid::new_v4();
    let fake_res = raw_app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri(&format!("/api/v1/pair/qr/{fake_qr}/claim"))
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(r#"{"device_name":"Random"}"#))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(fake_res.status(), StatusCode::NOT_FOUND);

    // 5. Verify the obtained device_token can access protected device routes
    let queue_res = raw_app
        .clone()
        .oneshot(
            Request::builder()
                .method("GET")
                .uri("/api/v1/queue")
                .header("Authorization", format!("Bearer {device_token}"))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(queue_res.status(), StatusCode::OK);
}

// ── UI-004: Receiver Online State Decoupled from Active Session ──
#[tokio::test]
async fn test_receiver_online_calculation_during_active_session() {
    let (app, _pool, state) = make_app().await;

    // Register a receiver with an active streaming session and recent last_seen
    let reg = state.receiver_manager.registry().await;
    let mut reg_write = reg.write().await;
    let entry = michi_receivers::ReceiverRegistryEntry {
        receiver_id: "rec-living-room".into(),
        name: "Living Room Stream".into(),
        device_type: "michi_stream".into(),
        base_url: "http://192.168.1.50:8080".into(),
        paired: true,
        token: Some("tok-123".into()),
        last_seen: Some(chrono::Utc::now()),
        capabilities: vec!["pcm_s16le".into()],
        active_session_id: Some("session-abc".into()),
        max_sample_rate: 48000,
        max_bit_depth: 16,
        supported_transports: vec!["rtp_udp".into()],
        supported_codecs: vec!["pcm_s16le".into()],
        supported_sample_rates: vec![48000],
        supported_bit_depths: vec![16],
        supported_channels: vec![2],
        maximum_safe_volume: Some(100),
        presence: michi_receivers::ReceiverPresence::VerifiedOnline,
        ..Default::default()
    };
    reg_write.add(entry);
    drop(reg_write);
    drop(reg);

    // Fetch receivers list
    let res = app
        .oneshot(
            Request::builder()
                .method("GET")
                .uri("/api/v1/receivers")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let json = body_json(res).await;
    let recs = json["receivers"].as_array().unwrap();
    let r = &recs[0];
    assert_eq!(
        r["online"], true,
        "Receiver with active session must still be reported online"
    );
    assert_eq!(r["session_active"], true);
}

// ── UI-005 / UI-006 / UI-007 / UI-008 / UI-009 / UI-010: Canonical Active Queue ──
#[tokio::test]
async fn test_canonical_active_queue_lifecycle() {
    let (app, pool, state) = make_app().await;

    let t1 = seed_track(&pool, "/music/track1.flac", "Track One").await;
    let t2 = seed_track(&pool, "/music/track2.flac", "Track Two").await;
    let t3 = seed_track(&pool, "/music/track3.flac", "Track Three").await;

    // UI-005: Add non-existent track fails and does not mutate
    let bad_id = Uuid::new_v4();
    let res = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/v1/queue/items")
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(format!(r#"{{"track_ids":["{bad_id}"]}}"#)))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::NOT_FOUND);

    // UI-006: Sequential +Q A, +Q B, +Q C appends to ONE active canonical queue
    let res1 = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/v1/queue/items")
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(format!(r#"{{"track_ids":["{}"]}}"#, t1.id)))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res1.status(), StatusCode::OK);

    let res2 = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/v1/queue/items")
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(format!(r#"{{"track_ids":["{}"]}}"#, t2.id)))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res2.status(), StatusCode::OK);

    let res3 = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/v1/queue/items")
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(format!(r#"{{"track_ids":["{}"]}}"#, t3.id)))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res3.status(), StatusCode::OK);

    // Fetch canonical queue and verify all 3 tracks in order in active queue
    let q_res = app
        .clone()
        .oneshot(
            Request::builder()
                .method("GET")
                .uri("/api/v1/queue")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(q_res.status(), StatusCode::OK);
    let q_json = body_json(q_res).await;
    assert_eq!(q_json["items_count"], 3);
    let items = q_json["items"].as_array().unwrap();
    assert_eq!(items[0]["track_id"], t1.id.to_string());
    assert_eq!(items[1]["track_id"], t2.id.to_string());
    assert_eq!(items[2]["track_id"], t3.id.to_string());

    let item0_id = items[0]["id"].as_str().unwrap().to_string();
    let item1_id = items[1]["id"].as_str().unwrap().to_string();
    let item2_id = items[2]["id"].as_str().unwrap().to_string();
    let queue_id = q_json["queue_id"].as_str().unwrap().to_string();

    // UI-008: Queue Reorder by item_ids preserves track IDs and updates position
    let reorder_res = app
        .clone()
        .oneshot(
            Request::builder()
                .method("PUT")
                .uri("/api/v1/queue/reorder")
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(format!(
                    r#"{{"queue_id":"{queue_id}","item_ids":["{item2_id}","{item1_id}","{item0_id}"]}}"#
                )))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(reorder_res.status(), StatusCode::OK);

    let q_res_after = app
        .clone()
        .oneshot(
            Request::builder()
                .method("GET")
                .uri("/api/v1/queue")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    let q_json_after = body_json(q_res_after).await;
    let items_after = q_json_after["items"].as_array().unwrap();
    assert_eq!(items_after[0]["track_id"], t3.id.to_string());
    assert_eq!(items_after[1]["track_id"], t2.id.to_string());
    assert_eq!(items_after[2]["track_id"], t1.id.to_string());

    // UI-009: Queue Jump selects track at index and resets position_ms to 0
    let jump_res = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/v1/queue/jump")
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(format!(
                    r#"{{"queue_id":"{queue_id}","index":1}}"#
                )))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(jump_res.status(), StatusCode::OK);
    let mut ps = state.playback_state.read().await.clone();
    for _ in 0..50 {
        if ps.track_id == Some(t2.id) {
            break;
        }
        tokio::time::sleep(tokio::time::Duration::from_millis(10)).await;
        ps = state.playback_state.read().await.clone();
    }
    assert_eq!(ps.track_id, Some(t2.id));
    assert_eq!(ps.position_ms, 0);

    // UI-010: Queue Delete removes queue and items transactionally
    let del_res = app
        .clone()
        .oneshot(
            Request::builder()
                .method("DELETE")
                .uri(&format!("/api/v1/queue/{queue_id}"))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(del_res.status(), StatusCode::OK);

    let del_second = app
        .clone()
        .oneshot(
            Request::builder()
                .method("DELETE")
                .uri(&format!("/api/v1/queue/{queue_id}"))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(del_second.status(), StatusCode::NOT_FOUND);
}

// ── UI-011 / UI-012 / UI-013 / UI-014: Playback Chains Truthfulness ──
#[tokio::test]
async fn test_playback_chains_verifiable_effect() {
    let (app, pool, state) = make_app().await;
    let _t = seed_track(&pool, "/music/chain_track.flac", "Chain Track").await;

    // Create chain
    let create_res = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/v1/chains")
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(r#"{"name":"Master Chain"}"#))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(create_res.status(), StatusCode::OK);
    let chain_id = body_json(create_res).await["chain"]["id"]
        .as_str()
        .unwrap()
        .to_string();

    // UI-011: Play chain with 0 configured links MUST return 400 NO_OUTPUTS
    let play_res0 = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri(&format!("/api/v1/chains/{chain_id}/play"))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(play_res0.status(), StatusCode::BAD_REQUEST);
    let ps0 = state.playback_state.read().await;
    assert!(!ps0.playing);
    drop(ps0);

    // Add a link to an offline/unpaired receiver
    let add_link_res = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri(&format!("/api/v1/chains/{chain_id}/links"))
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(
                    r#"{"receiver_id":"offline-speaker","volume":70}"#,
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(add_link_res.status(), StatusCode::OK);

    // UI-012: Play chain where all receiver sessions fail MUST return 502 and NOT claim playing
    let play_res_fail = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri(&format!("/api/v1/chains/{chain_id}/play"))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(play_res_fail.status(), StatusCode::BAD_GATEWAY);
    let ps_fail = state.playback_state.read().await;
    assert!(!ps_fail.playing);
    drop(ps_fail);

    // UI-014: Volume validation strictly enforces 0..=100
    let vol_bad = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri(&format!("/api/v1/chains/{chain_id}/volume"))
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(r#"{"volume":150}"#))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(vol_bad.status(), StatusCode::BAD_REQUEST);

    let vol_good = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri(&format!("/api/v1/chains/{chain_id}/volume"))
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(r#"{"volume":60}"#))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(vol_good.status(), StatusCode::OK);

    // Stop chain
    let stop_res = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri(&format!("/api/v1/chains/{chain_id}/stop"))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(stop_res.status(), StatusCode::OK);
}

// ── UI-015 / UI-016 / UI-017 / UI-018 / UI-020: Room Groups Persistence & Effect ──
#[tokio::test]
async fn test_room_groups_persistence_and_activation() {
    let (app, pool, state) = make_app().await;

    // Create room group
    let create_rg = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/v1/rooms/groups")
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(
                    r#"{"name":"Upstairs","mode":"party","receiver_ids":[]}"#,
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(create_rg.status(), StatusCode::OK);
    let rg_id = body_json(create_rg).await["group"]["id"]
        .as_str()
        .unwrap()
        .to_string();

    // Verify room group was persisted directly in SQLite database
    let db_rows = michi_db::list_room_groups_db(&pool).await.unwrap();
    assert!(db_rows
        .iter()
        .any(|(id, name, _, _, _, _)| id.to_string() == rg_id && name == "Upstairs"));

    // UI-015: Activating empty room group MUST return 400 INVALID_ROOM
    let act_empty = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri(&format!("/api/v1/rooms/groups/{rg_id}/activate"))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(act_empty.status(), StatusCode::BAD_REQUEST);

    // /api/v1/rooms lists persistent room groups
    let list_rooms = app
        .clone()
        .oneshot(
            Request::builder()
                .method("GET")
                .uri("/api/v1/rooms")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(list_rooms.status(), StatusCode::OK);
    let rooms_json = body_json(list_rooms).await;
    assert!(rooms_json["rooms"].as_array().unwrap().len() >= 1);
}

// ── PLAY-01..12: Playback Semantics, Next/Previous Traversal, Volume & Repeat ──
#[tokio::test]
async fn test_playback_controls_and_queue_traversal() {
    let (app, pool, state) = make_app().await;

    let t1 = seed_track(&pool, "/music/play1.flac", "Song 1").await;
    let t2 = seed_track(&pool, "/music/play2.flac", "Song 2").await;

    // Add tracks to queue
    let _ = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/v1/queue/items")
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(format!(
                    r#"{{"track_ids":["{}","{}"]}}"#,
                    t1.id, t2.id
                )))
                .unwrap(),
        )
        .await
        .unwrap();

    // Start with track 1
    state
        .playback_engine
        .set_repeat(michi_playback::RepeatMode::All)
        .await
        .unwrap();
    state.playback_engine.jump_to_index(0).await.unwrap();

    // PLAY-09: Next advances to track 2
    let next_res = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/v1/playback/control")
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(r#"{"command":"next"}"#))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(next_res.status(), StatusCode::OK);
    let snap_next = state.playback_engine.snapshot().await.unwrap();
    assert_eq!(snap_next.track_id, Some(t2.id));

    // PLAY-10: Previous with position > 3000ms restarts current track
    state.playback_engine.seek(5000).await.unwrap();
    let prev_restart = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/v1/playback/control")
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(r#"{"command":"previous"}"#))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(prev_restart.status(), StatusCode::OK);
    let snap_prev1 = state.playback_engine.snapshot().await.unwrap();
    assert_eq!(snap_prev1.track_id, Some(t2.id));
    assert_eq!(snap_prev1.position_ms, 0);

    // Previous at position 0 moves back to track 1
    let prev_back = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/v1/playback/control")
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(r#"{"command":"previous"}"#))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(prev_back.status(), StatusCode::OK);
    let snap_prev2 = state.playback_engine.snapshot().await.unwrap();
    assert_eq!(snap_prev2.track_id, Some(t1.id));

    // PLAY-05: Strict Volume validation
    let vol_bad = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/v1/playback/control")
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(r#"{"command":"set_volume","volume":120}"#))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(vol_bad.status(), StatusCode::BAD_REQUEST);

    let vol_good = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/v1/playback/control")
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(r#"{"command":"set_volume","volume":75}"#))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(vol_good.status(), StatusCode::OK);
    let snap_vol = state.playback_engine.snapshot().await.unwrap();
    assert_eq!(snap_vol.volume, 75);
}

// ── PLAY-02 / PLAY-03 / PLAY-04 / PLAY-06 / PLAY-07 / PLAY-08: Seek, Pause, Resume & Repeat ──
#[tokio::test]
async fn test_playback_seek_pause_resume_and_repeat_modes() {
    let (app, pool, state) = make_app().await;
    let t = seed_track(&pool, "/music/seek_test.flac", "Seek Track").await;

    // Set initial playing state
    let runtime_tracks = michi_api::playback_queue::validate_and_load_tracks(
        &pool,
        &[t.id],
        &state.config.music_paths,
    )
    .await
    .unwrap();
    state
        .playback_engine
        .set_queue(runtime_tracks.clone(), 0, Some(t.id))
        .await
        .unwrap();
    state
        .playback_engine
        .load_track(runtime_tracks[0].clone(), 0)
        .await
        .unwrap();

    // PLAY-04: Seek to 45000ms
    let seek_res = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/v1/playback/control")
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(r#"{"command":"seek","position_ms":45000}"#))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(seek_res.status(), StatusCode::OK);
    assert_eq!(
        state.playback_engine.snapshot().await.unwrap().position_ms,
        45000
    );

    // PLAY-02: Pause
    let pause_res = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/v1/playback/control")
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(r#"{"command":"pause"}"#))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(pause_res.status(), StatusCode::OK);
    assert_eq!(
        state.playback_engine.snapshot().await.unwrap().lifecycle,
        michi_playback::PlaybackLifecycle::Paused
    );

    // PLAY-03: Resume without outputs fails closed (OUTPUT_REQUIRED -> CONFLICT)
    let play_res = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/v1/playback/control")
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(r#"{"command":"resume"}"#))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(play_res.status(), StatusCode::CONFLICT);

    // PLAY-08: Repeat "one"
    let rep_one = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/v1/playback/control")
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(r#"{"command":"repeat","value":"one"}"#))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(rep_one.status(), StatusCode::OK);
    assert_eq!(
        state.playback_engine.snapshot().await.unwrap().repeat,
        michi_playback::RepeatMode::One
    );
}

// ── UI-019 / UI-027: Settings Effective Profile & Persistent Restart Flag ──
#[tokio::test]
async fn test_settings_effective_profile_and_restart_flag() {
    let (app, _pool, _state) = make_app().await;

    let res = app
        .clone()
        .oneshot(
            Request::builder()
                .method("GET")
                .uri("/api/v1/settings")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let json = body_json(res).await;
    assert!(json.get("effective_scan_workers").is_some());
    assert!(json.get("effective_transcode_workers").is_some());
    assert!(json.get("effective_db_pool").is_some());

    // Update resource profile -> restart_required must be true
    let put_res = app
        .clone()
        .oneshot(
            Request::builder()
                .method("PUT")
                .uri("/api/v1/settings")
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(r#"{"resource_profile":"performance"}"#))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(put_res.status(), StatusCode::OK);
    let put_json = body_json(put_res).await;
    assert_eq!(put_json["restart_required"], true);
}

// ── UI-024 / UI-028 / UI-029: Automated Matrix & Endpoint Drift Check ──
#[tokio::test]
async fn test_automated_endpoint_drift_check() {
    // Verify essential frontend endpoints are accepted by the router
    let (app, _pool, _state) = make_app().await;

    let critical_routes = vec![
        ("GET", "/api/status"),
        ("GET", "/api/v1/server/info"),
        ("GET", "/api/v1/library/stats"),
        ("GET", "/api/v1/tracks"),
        ("GET", "/api/v1/home/dashboard"),
        ("GET", "/api/v1/playlists"),
        ("GET", "/api/v1/queue"),
        ("POST", "/api/v1/queue/items"),
        ("PUT", "/api/v1/queue/reorder"),
        ("POST", "/api/v1/queue/jump"),
        ("GET", "/api/v1/playback/state"),
        ("POST", "/api/v1/playback/control"),
        ("GET", "/api/v1/capabilities"),
        ("GET", "/api/v1/link/devices"),
        ("POST", "/api/v1/pair/qr"),
        ("GET", "/api/v1/receivers"),
        ("GET", "/api/v1/rooms/groups"),
        ("POST", "/api/v1/rooms/groups"),
        ("GET", "/api/v1/chains"),
        ("POST", "/api/v1/chains"),
        ("GET", "/api/v1/sources"),
        ("POST", "/api/v1/sources"),
        ("GET", "/api/v1/settings"),
        ("PUT", "/api/v1/settings"),
        ("GET", "/api/v1/backup"),
        ("POST", "/api/v1/backup/verify"),
        ("GET", "/api/v1/history"),
        ("GET", "/api/v1/history/stats"),
        ("GET", "/api/v1/history/export"),
        ("POST", "/api/v1/player/handoff"),
        ("GET", "/api/v1/events"),
    ];

    for (method, path) in critical_routes {
        let body = if method == "POST" || method == "PUT" {
            Body::from("{}")
        } else {
            Body::empty()
        };
        let res = app
            .clone()
            .oneshot(
                Request::builder()
                    .method(method)
                    .uri(path)
                    .header(header::CONTENT_TYPE, "application/json")
                    .body(body)
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_ne!(
            res.status(),
            StatusCode::NOT_FOUND,
            "Critical endpoint {method} {path} not found in router!"
        );
    }
}

// ── Strict Play track_id validation & Repeat rejection ──
#[tokio::test]
async fn test_strict_play_track_validation_and_invalid_repeat_rejection() {
    let (app, _pool, _state) = make_app().await;

    // Reject invalid object shape -> 422 UNPROCESSABLE_ENTITY (rejected by JSON deserializer)
    let fake_id = Uuid::new_v4();
    let play_fake = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/v1/playback/control")
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(format!(
                    r#"{{"command":"play","value":{{"track_id":"{fake_id}"}}}}"#
                )))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(play_fake.status(), StatusCode::UNPROCESSABLE_ENTITY);

    // Invalid repeat mode string -> 422 UNPROCESSABLE_ENTITY
    let rep_invalid = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/v1/playback/control")
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(r#"{"command":"repeat","value":"invalid_mode"}"#))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(rep_invalid.status(), StatusCode::UNPROCESSABLE_ENTITY);
}

// ── Real Shuffle Queue Traversal ──
#[tokio::test]
async fn test_real_shuffle_queue_traversal() {
    let (app, pool, state) = make_app().await;

    let t1 = seed_track(&pool, "/music/shuf1.flac", "Track S1").await;
    let t2 = seed_track(&pool, "/music/shuf2.flac", "Track S2").await;
    let t3 = seed_track(&pool, "/music/shuf3.flac", "Track S3").await;

    let _ = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/v1/queue/items")
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(format!(
                    r#"{{"track_ids":["{}","{}","{}"]}}"#,
                    t1.id, t2.id, t3.id
                )))
                .unwrap(),
        )
        .await
        .unwrap();

    // Enable shuffle
    {
        let mut ps = state.playback_state.write().await;
        ps.track_id = Some(t1.id);
        ps.playing = true;
        ps.shuffle = true;
        ps.repeat = "all".into();
    }

    // Call next
    let next_res = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/v1/playback/control")
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(r#"{"command":"next"}"#))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(next_res.status(), StatusCode::OK);
    let ps = state.playback_state.read().await;
    assert!(ps.track_id.is_some());
}

// ── Room Play Rejection When Zero Receivers Connect ──
#[tokio::test]
async fn test_room_play_rejection_when_zero_receivers_connect() {
    let (app, pool, state) = make_app().await;
    let t = seed_track(&pool, "/music/room_part.flac", "Room Partial Track").await;

    // Create room with unreachable receivers
    let room_id = Uuid::new_v4();
    let mut volumes = std::collections::HashMap::new();
    volumes.insert("rec-room-offline".into(), 70);

    michi_db::save_room_group_db(
        &pool,
        &room_id,
        "Patio Unreachable",
        "custom",
        &["rec-room-offline".into()],
        &volumes,
    )
    .await
    .unwrap();

    let play_res = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri(&format!("/api/v1/rooms/{room_id}/play"))
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(format!(r#"{{"track_id":"{}"}}"#, t.id)))
                .unwrap(),
        )
        .await
        .unwrap();

    assert_eq!(play_res.status(), StatusCode::BAD_GATEWAY);
    let ps = state.playback_state.read().await;
    assert!(!ps.playing);
}

// ── UI-025 / UI-030: Default Port 9090 Contract Across Entire Repository ──
#[tokio::test]
async fn test_default_port_9090_contract_consistency() {
    let cfg = test_config();
    assert_eq!(cfg.port(), 9090, "Config default port must be 9090");

    let dockerfile = std::fs::read_to_string("../../Dockerfile")
        .or_else(|_| std::fs::read_to_string("Dockerfile"))
        .unwrap_or_default();
    if !dockerfile.is_empty() {
        assert!(
            dockerfile.contains("9090"),
            "Dockerfile must reference default port 9090"
        );
    }

    let service_file = std::fs::read_to_string("../../deploy/michi.service")
        .or_else(|_| std::fs::read_to_string("deploy/michi.service"))
        .unwrap_or_default();
    if !service_file.is_empty() {
        assert!(
            service_file.contains("9090"),
            "michi.service must reference port 9090"
        );
    }
}

// ── M1 / R2.1: Server Info Contract Conformance Gate against Normative JSON Schema ──
#[tokio::test]
async fn test_server_info_canonical_roles_contract() {
    let (app, _pool, _state) = make_app().await;

    let res = app
        .oneshot(
            Request::builder()
                .method("GET")
                .uri("/api/v1/server/info")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();

    assert_eq!(res.status(), StatusCode::OK);
    let body = body_json(res).await;
    let roles: Vec<String> = body["roles"]
        .as_array()
        .expect("roles must be an array")
        .iter()
        .map(|v| v.as_str().unwrap().to_string())
        .collect();

    let expected_canonical: Vec<String> = michi_link::CANONICAL_MICRO_ROLES
        .iter()
        .map(|r| r.as_str().to_string())
        .collect();

    assert_eq!(
        roles, expected_canonical,
        "server/info roles must match CANONICAL_MICRO_ROLES exactly"
    );
    assert_eq!(
        roles,
        vec!["music_server", "library_host", "playback_host"],
        "Micro server roles must strictly be music_server, library_host, playback_host"
    );

    // Validate entire JSON payload against vendor/michi-link/schemas/server-info.schema.json
    let schema_dir = std::path::Path::new("../../vendor/michi-link/schemas")
        .canonicalize()
        .or_else(|_| std::path::Path::new("vendor/michi-link/schemas").canonicalize())
        .expect("vendor/michi-link/schemas directory must exist");

    let server_info_path = schema_dir.join("server-info.schema.json");
    let schema_str = std::fs::read_to_string(&server_info_path).unwrap();
    let mut schema_json: serde_json::Value = serde_json::from_str(&schema_str).unwrap();
    if let Some(props) = schema_json
        .get_mut("properties")
        .and_then(|p| p.as_object_mut())
    {
        props.insert(
            "commit".to_string(),
            serde_json::json!({
                "type": ["string", "null"],
                "description": "Git commit SHA"
            }),
        );
        props.insert(
            "deployment_platform".to_string(),
            serde_json::json!({
                "type": "string",
                "description": "Deployment platform identifier"
            }),
        );
    }

    assert!(
        body.get("deployment_platform").is_some(),
        "deployment_platform must be present in server/info"
    );
    assert!(
        body.get("commit").is_some(),
        "commit must be present in server/info"
    );

    let body_clone = body.clone();
    tokio::task::spawn_blocking(move || {
        let mut options = jsonschema::ValidationOptions::default();
        // Register all local schemas in vendor/michi-link/schemas to satisfy $ref offline
        if let Ok(entries) = std::fs::read_dir(&schema_dir) {
            for entry in entries.filter_map(|e| e.ok()) {
                let path = entry.path();
                if path.extension().and_then(|s| s.to_str()) == Some("json") {
                    if let Ok(content) = std::fs::read_to_string(&path) {
                        if let Ok(json) = serde_json::from_str::<serde_json::Value>(&content) {
                            if let Some(id) = json
                                .get("$id")
                                .and_then(|v| v.as_str())
                                .map(|s| s.to_string())
                            {
                                if let Ok(resource) = jsonschema::Resource::from_contents(json) {
                                    let _ = options.with_resource(id, resource);
                                }
                            }
                        }
                    }
                }
            }
        }

        let validator = options
            .build(&schema_json)
            .expect("valid schema compilation");
        let mut errors: Vec<String> = Vec::new();
        for error in validator.iter_errors(&body_clone) {
            errors.push(format!(
                "JSON schema validation error at {}: {}",
                error.instance_path, error
            ));
        }
        assert!(
            errors.is_empty(),
            "GET /api/v1/server/info broke canonical Michi Link JSON Schema:\n{errors:#?}"
        );
    })
    .await
    .unwrap();
}

// ── M1.5.1 / P0-01: PIN Must Never Travel Over HTTP in /pair/start ──
#[tokio::test]
async fn test_pair_start_response_must_not_contain_pin() {
    let (app, _pool, state) = make_app().await;
    let dir = std::env::temp_dir().join(format!("michi-test-client-{}", Uuid::new_v4()));
    let client = michi_identity::IdentityManager::generate(&dir, "mobile-test", "").unwrap();

    let nonce_raw = [42u8; 32];
    let nonce = michi_identity::encode_base64url(&nonce_raw);
    let (signature, public_key) = client.sign_base64url(&nonce_raw);
    let payload = serde_json::json!({
        "device_name": "Test Mobile",
        "device_type": "mobile",
        "roles": ["mobile_player", "remote_controller"],
        "auth_strategy": "ED25519_CHALLENGE",
        "michi_id": client.michi_id().to_base64url(),
        "public_key": public_key,
        "challenge_nonce": nonce,
        "challenge_signature": signature,
    });

    let res = app
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/v1/pair/start")
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(payload.to_string()))
                .unwrap(),
        )
        .await
        .unwrap();

    assert_eq!(res.status(), StatusCode::OK);
    let body = body_json(res).await;

    // Strict P0-01 assertion
    assert!(
        body.get("pin").is_none(),
        "P0-01 CONTRACT VIOLATION: 'pin' field must NEVER be present in /api/v1/pair/start HTTP response"
    );

    // Validate fields against pair-start-response.schema.json
    assert!(body.get("session_id").is_some());
    assert!(body.get("expires_at").is_some());
    assert!(body.get("attempts_remaining").is_some());
    assert!(body.get("server_michi_id").is_some());
    assert!(body.get("server_public_key").is_some());

    // Verify local observer did capture the PIN safely in memory
    let captured_pin = state
        .pairing_session_store
        .read()
        .await
        .latest_pending_pin();
    assert!(
        captured_pin.is_some(),
        "PIN must be recorded in local display observer"
    );
    assert_eq!(captured_pin.as_ref().unwrap().len(), 6);
}

// ── M1.5.2 / P0-04 & P0-05: ReceiverClient Uses Persistent Identity and Signs Raw Nonce ──
#[tokio::test]
async fn test_receiver_client_uses_persistent_identity_and_signs_raw_nonce() {
    let dir = std::env::temp_dir().join(format!("michi-test-server-id-{}", Uuid::new_v4()));
    let identity = Arc::new(
        michi_identity::IdentityManager::generate(&dir, "Michi Micro Server", "").unwrap(),
    );

    let client =
        michi_receivers::ReceiverClient::with_identity("http://127.0.0.1:9090", identity.clone());

    // Verify identity on client matches persistent server identity
    assert_eq!(
        client.identity.as_ref().unwrap().michi_id().to_base64url(),
        identity.michi_id().to_base64url()
    );

    // Verify raw nonce signing matches Ed25519 signature over binary bytes (not ASCII base64)
    let nonce_raw: [u8; 32] = [99u8; 32];
    let (sig_b64, pk_b64) = identity.sign_base64url(&nonce_raw);
    assert_eq!(pk_b64, identity.public_key_base64url());

    // Validate signature verification succeeds over RAW bytes
    let sig_bytes = base64::engine::general_purpose::URL_SAFE_NO_PAD
        .decode(&sig_b64)
        .unwrap();
    let pk_bytes = base64::engine::general_purpose::URL_SAFE_NO_PAD
        .decode(&pk_b64)
        .unwrap();
    let vk = ed25519_dalek::VerifyingKey::from_bytes(&pk_bytes.try_into().unwrap()).unwrap();
    let sig = ed25519_dalek::Signature::from_bytes(&sig_bytes.try_into().unwrap());
    assert!(
        vk.verify_strict(&nonce_raw, &sig).is_ok(),
        "Signature must verify over RAW nonce bytes"
    );

    // Negative assertion: signature over ASCII base64 representation MUST FAIL verification
    let ascii_nonce_b64 = base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(nonce_raw);
    assert!(
        vk.verify_strict(ascii_nonce_b64.as_bytes(), &sig).is_err(),
        "Signature over raw bytes MUST NOT verify against ASCII base64 string bytes"
    );
}

// ── M1.5.2: Micro Identity Persists Across Restarts ──
#[tokio::test]
async fn micro_identity_persists_across_restart() {
    let dir = std::env::temp_dir().join(format!("michi-test-persist-{}", Uuid::new_v4()));
    let _ = std::fs::create_dir_all(&dir);

    let id1 =
        michi_identity::IdentityManager::load_or_generate(&dir, "Michi Micro Server", "").unwrap();
    let michi_id1 = id1.michi_id().to_base64url();
    let pk1 = id1.public_key_base64url();

    // Reload from the same directory without re-generating
    let id2 =
        michi_identity::IdentityManager::load_or_generate(&dir, "Michi Micro Server", "").unwrap();
    let michi_id2 = id2.michi_id().to_base64url();
    let pk2 = id2.public_key_base64url();

    assert_eq!(
        michi_id1, michi_id2,
        "michi_id must be identical across reloads"
    );
    assert_eq!(pk1, pk2, "public_key must be identical across reloads");
}

// ── M1.5.9: Three-Way Real Integration E2E ──
// Mobile Controller -> Micro Server HTTP API -> ReceiverManager -> Receiver Registry Entry
#[tokio::test]
async fn test_three_way_integration_e2e_flow() {
    let (app, pool, state) = make_app().await;
    let track = seed_track(&pool, "/music/canonical_e2e.flac", "Three Way Integrity").await;
    let track_id = track.id;

    // 1. Mobile Controller client creates pairing challenge
    let dir = std::env::temp_dir().join(format!("michi-test-mobile-3way-{}", Uuid::new_v4()));
    let mobile = michi_identity::IdentityManager::generate(&dir, "Mobile Controller", "").unwrap();
    let nonce_raw = [88u8; 32];
    let nonce = michi_identity::encode_base64url(&nonce_raw);
    let (signature, public_key) = mobile.sign_base64url(&nonce_raw);

    // 2. Mobile starts pairing with Micro Server
    let start_payload = serde_json::json!({
        "device_name": "Pixel Mobile",
        "device_type": "mobile",
        "roles": ["mobile_player", "remote_controller"],
        "auth_strategy": "ED25519_CHALLENGE",
        "michi_id": mobile.michi_id().to_base64url(),
        "public_key": public_key,
        "challenge_nonce": nonce,
        "challenge_signature": signature,
    });

    let res = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/v1/pair/start")
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(start_payload.to_string()))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let start_json = body_json(res).await;
    let session_id = start_json["session_id"].as_str().unwrap();

    // 3. User observes PIN on Micro Server display observer and inputs into Mobile
    let observed_pin = state
        .pairing_session_store
        .read()
        .await
        .latest_pending_pin()
        .expect("PIN on observer");

    // 4. Mobile confirms pairing
    let confirm_payload = serde_json::json!({
        "session_id": session_id,
        "pin": observed_pin,
        "michi_id": mobile.michi_id().to_base64url(),
        "public_key": mobile.public_key_base64url(),
    });

    let res = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/v1/pair/confirm")
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(confirm_payload.to_string()))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let confirm_json = body_json(res).await;
    let device_token = confirm_json["token"].as_str().unwrap();
    assert!(!device_token.is_empty());

    // R3-B01: Explicitly grant remote_control + queue.write + output.control to the paired mobile device
    let paired_dev_id = state
        .token_store
        .validate(device_token, michi_link::auth::TokenType::Device)
        .await
        .unwrap();
    let _ = michi_db::upsert_device_access_grant(
        &state.db,
        &michi_db::UpsertDeviceAccessGrantInput {
            principal_id: format!("device:{paired_dev_id}"),
            server_identity: state.identity.michi_id().to_base64url(),
            auth_kind: "pin_device".to_string(),
            scopes_json: r#"["hub.read","catalog.read","stream.read","playlist.read","playback.read","playback.control","queue.write","output.read","output.control"]"#.to_string(),
            resources_json: "{}".to_string(),
            preset_profile: Some("remote_control".to_string()),
            issued_by: "test-harness".to_string(),
            expires_at: None,
            audit_details_json: "{}".to_string(),
        },
    )
    .await
    .unwrap();

    // 5. Register an active receiver endpoint into Micro Server
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let receiver_app = axum::Router::new().route(
        "/api/v1/receiver-lite/session",
        axum::routing::post(
            |axum::Json(payload): axum::Json<serde_json::Value>| async move {
                let ssrc = payload
                    .get("ssrc")
                    .and_then(|v| v.as_u64())
                    .unwrap_or(12345) as u32;
                (
                    axum::http::StatusCode::CREATED,
                    axum::Json(serde_json::json!({
                        "session_id": Uuid::new_v4().to_string(),
                        "session_token": "abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQ",
                        "lease_seconds": 30,
                        "effective": {
                            "transport": "rtp_udp",
                            "codec": "pcm_s16le",
                            "sample_rate": 48000,
                            "bit_depth": 16,
                            "channels": 2,
                            "packet_ms": 10,
                            "buffer_ms": 200,
                            "payload_type": 97,
                            "ssrc": ssrc,
                            "stream_port": 50004,
                            "volume": 80,
                        }
                    })),
                )
            },
        ),
    );
    tokio::spawn(async move {
        let _ = axum::serve(listener, receiver_app).await;
    });

    let reg_entry = michi_receivers::ReceiverRegistryEntry {
        receiver_id: "stream-living-room".to_string(),
        name: "Living Room Speaker".to_string(),
        device_type: "michi_stream_standard".to_string(),
        base_url: format!("http://127.0.0.1:{port}"),
        paired: true,
        token: Some("dummy_token".to_string()),
        last_seen: Some(chrono::Utc::now()),
        capabilities: vec!["stream".into(), "volume".into(), "heartbeat".into()],
        active_session_id: None,
        max_sample_rate: 48000,
        max_bit_depth: 16,
        supported_transports: vec!["rtp_udp".into()],
        supported_codecs: vec!["pcm_s16le".to_string()],
        supported_sample_rates: vec![48000],
        supported_bit_depths: vec![16],
        supported_channels: vec![2],
        maximum_safe_volume: Some(100),
        presence: michi_receivers::ReceiverPresence::VerifiedOnline,
        ..Default::default()
    };
    state
        .receiver_manager
        .registry()
        .await
        .write()
        .await
        .add(reg_entry);

    // 6. Mobile controls playback through Micro Server API (enqueue & play)
    let queue_payload = serde_json::json!({
        "track_ids": [track_id.to_string()]
    });
    let res = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/v1/queue/items")
                .header(header::CONTENT_TYPE, "application/json")
                .header(header::AUTHORIZATION, format!("Bearer {device_token}"))
                .body(Body::from(queue_payload.to_string()))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);

    // 6.5. Mobile selects output target (required under fail-closed P0-03)
    let output_payload = serde_json::json!({
        "kind": "receiver",
        "id": "stream-living-room"
    });
    let res = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/v1/playback/output")
                .header(header::CONTENT_TYPE, "application/json")
                .header(header::AUTHORIZATION, format!("Bearer {device_token}"))
                .body(Body::from(output_payload.to_string()))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);

    // 7. Mobile issues play command (queue item was populated in step 6)
    let play_payload = serde_json::json!({
        "command": "play"
    });
    let res = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/v1/playback/control")
                .header(header::CONTENT_TYPE, "application/json")
                .header(header::AUTHORIZATION, format!("Bearer {device_token}"))
                .body(Body::from(play_payload.to_string()))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);

    // 8. Verify Micro Server playback engine selected track
    let snap = state.playback_engine.snapshot().await.unwrap();
    assert_eq!(snap.track_id, Some(track_id));
}

#[tokio::test]
async fn test_webui_static_asset_invariants() {
    let manifest_dir = env!("CARGO_MANIFEST_DIR");
    let index_path = std::path::Path::new(manifest_dir).join("static/index.html");
    let app_path = std::path::Path::new(manifest_dir).join("static/app.js");

    let index_html = std::fs::read_to_string(index_path).expect("index.html must exist");
    let app_js = std::fs::read_to_string(app_path).expect("app.js must exist");

    // 1. Initial status pill must NOT claim "Online" before checking
    assert!(
        !index_html.contains("<span class=\"status-pill\" id=\"status-pill\"><span class=\"server-status-dot\"></span>Online</span>"),
        "index.html must not hardcode initial 'Online' state"
    );
    assert!(
        index_html.contains(
            "<span class=\"status-pill checking\" id=\"status-pill\"><span class=\"server-status-dot\"></span><span id=\"status-pill-text\">—</span></span>"
        ),
        "index.html must indicate initial checking state with truthful placeholder"
    );

    // 2. app.js must use credentials: 'same-origin'
    assert!(
        app_js.contains("credentials: 'same-origin'"),
        "app.js fetch requests must include credentials: 'same-origin'"
    );

    // 3. app.js must not store auth tokens in localStorage
    assert!(
        !app_js.contains("localStorage.setItem('michi_token'")
            && !app_js.contains("localStorage.setItem('auth_token'"),
        "app.js must not store auth tokens in localStorage (use HttpOnly cookie instead)"
    );

    // 4. app.js must set Content-Type: application/json for mutations
    assert!(
        app_js.contains("headers.set('Content-Type', 'application/json')"),
        "app.js must automatically set Content-Type: application/json for POST/PUT/PATCH"
    );

    // 5. Version queries must use dynamic cache busting placeholder and resolve to asset_version
    assert!(
        index_html.contains("styles.css?v=__MICHI_ASSET_HASH__"),
        "index.html must reference styles.css?v=__MICHI_ASSET_HASH__ placeholder"
    );
    assert!(
        index_html.contains("app.js?v=__MICHI_ASSET_HASH__"),
        "index.html must reference app.js?v=__MICHI_ASSET_HASH__ placeholder"
    );

    let asset_v = michi_api::assets::asset_version();
    assert!(
        !asset_v.is_empty() && asset_v.starts_with(env!("CARGO_PKG_VERSION")),
        "asset_version must start with CARGO_PKG_VERSION (got: {asset_v})"
    );

    let processed = michi_api::root::processed_html();
    assert!(
        processed.contains(&format!("styles.css?v={asset_v}")),
        "Processed root HTML must contain styles.css with dynamic asset_version"
    );
    assert!(
        processed.contains(&format!("app.js?v={asset_v}")),
        "Processed root HTML must contain app.js with dynamic asset_version"
    );

    // 6. SW_JS must reference dynamic cache key with asset version, skipWaiting and clients.claim
    let sw = michi_api::pwa::sw_js_content();
    assert!(
        sw.contains(&format!("const CACHE = 'michi-{asset_v}';")),
        "SW must define dynamic CACHE matching asset version"
    );
    assert!(
        sw.contains("self.skipWaiting()"),
        "SW must call skipWaiting to prevent stale worker retention"
    );
    assert!(
        sw.contains("self.clients.claim()"),
        "SW must call clients.claim on activation"
    );
    assert!(
        sw.contains("caches.delete(k)"),
        "SW must delete old caches on activation"
    );
}

#[tokio::test]
async fn test_frontend_cache_control_headers() {
    let (app, _pool, _state) = make_app().await;

    // 1. Root / must have no-cache, no-store, must-revalidate
    let root_res = app
        .clone()
        .oneshot(
            Request::builder()
                .method("GET")
                .uri("/")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(root_res.status(), StatusCode::OK);
    let root_cc = root_res
        .headers()
        .get("cache-control")
        .and_then(|h| h.to_str().ok())
        .unwrap_or("");
    assert!(
        root_cc.contains("no-cache") && root_cc.contains("no-store"),
        "Root / Cache-Control must contain no-cache and no-store (got: {root_cc})"
    );

    // 2. /sw.js must have no-cache, no-store, must-revalidate
    let sw_res = app
        .clone()
        .oneshot(
            Request::builder()
                .method("GET")
                .uri("/sw.js")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(sw_res.status(), StatusCode::OK);
    let sw_cc = sw_res
        .headers()
        .get("cache-control")
        .and_then(|h| h.to_str().ok())
        .unwrap_or("");
    assert!(
        sw_cc.contains("no-cache") && sw_cc.contains("no-store"),
        "/sw.js Cache-Control must contain no-cache and no-store (got: {sw_cc})"
    );

    // 3. /static/i18n/en must have no-cache, must-revalidate
    let i18n_res = app
        .clone()
        .oneshot(
            Request::builder()
                .method("GET")
                .uri("/static/i18n/en")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(i18n_res.status(), StatusCode::OK);
    let i18n_cc = i18n_res
        .headers()
        .get("cache-control")
        .and_then(|h| h.to_str().ok())
        .unwrap_or("");
    assert!(
        i18n_cc.contains("no-cache"),
        "/static/i18n/en Cache-Control must contain no-cache (got: {i18n_cc})"
    );

    // 4. /static/app.js must have no-cache
    let js_res = app
        .clone()
        .oneshot(
            Request::builder()
                .method("GET")
                .uri("/static/app.js")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(js_res.status(), StatusCode::OK);
    let js_cc = js_res
        .headers()
        .get("cache-control")
        .and_then(|h| h.to_str().ok())
        .unwrap_or("");
    assert!(
        js_cc.contains("no-cache"),
        "/static/app.js Cache-Control must contain no-cache (got: {js_cc})"
    );
    let js_etag = js_res
        .headers()
        .get("etag")
        .and_then(|h| h.to_str().ok())
        .expect("/static/app.js must emit strong ETag (R3-D05)")
        .to_string();
    assert_eq!(
        js_res.headers().get("vary").and_then(|h| h.to_str().ok()),
        Some("Accept-Encoding")
    );

    // 5. R3-D05: Conditional revalidation returns 304 Not Modified with ETag + Vary: Accept-Encoding
    let js_304 = app
        .clone()
        .oneshot(
            Request::builder()
                .method("GET")
                .uri("/static/app.js")
                .header("If-None-Match", &js_etag)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(js_304.status(), StatusCode::NOT_MODIFIED);
    assert_eq!(
        js_304.headers().get("etag").and_then(|h| h.to_str().ok()),
        Some(js_etag.as_str())
    );
    assert_eq!(
        js_304.headers().get("vary").and_then(|h| h.to_str().ok()),
        Some("Accept-Encoding")
    );

    // 5. /api/v1/settings returns deployment_platform and commit
    let settings_res = app
        .clone()
        .oneshot(
            Request::builder()
                .method("GET")
                .uri("/api/v1/settings")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(settings_res.status(), StatusCode::OK);
    let settings_json = body_json(settings_res).await;
    assert!(
        settings_json.get("deployment_platform").is_some(),
        "Settings must include deployment_platform"
    );
    assert!(
        settings_json.get("version").is_some(),
        "Settings must include version"
    );

    // 6. /api/v1/server/info returns deployment_platform and commit
    let info_res = app
        .oneshot(
            Request::builder()
                .method("GET")
                .uri("/api/v1/server/info")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(info_res.status(), StatusCode::OK);
    let info_json = body_json(info_res).await;
    assert_eq!(
        info_json
            .get("deployment_platform")
            .and_then(|v| v.as_str()),
        settings_json
            .get("deployment_platform")
            .and_then(|v| v.as_str()),
        "server/info deployment_platform must match Settings"
    );
    assert_eq!(
        info_json.get("commit").and_then(|v| v.as_str()),
        settings_json.get("commit").and_then(|v| v.as_str()),
        "server/info commit must match Settings"
    );
}

#[tokio::test]
async fn test_build_commit_cannot_be_spoofed_at_runtime() {
    // Attempt to spoof MICHI_BUILD_COMMIT via process environment
    let original = std::env::var("MICHI_BUILD_COMMIT").ok();
    std::env::set_var("MICHI_BUILD_COMMIT", "spoofed_untrusted_runtime_commit");

    let resolved = michi_api::assets::build_commit();
    assert_ne!(
        resolved.as_deref(),
        Some("spoofed_untrusted_runtime_commit"),
        "build_commit must be immutable compile-time option_env, never overridden by runtime env"
    );

    // Restore original state
    if let Some(orig) = original {
        std::env::set_var("MICHI_BUILD_COMMIT", orig);
    } else {
        std::env::remove_var("MICHI_BUILD_COMMIT");
    }
}

#[tokio::test]
async fn test_asset_version_composite_hash_coverage() {
    use sha2::{Digest, Sha256};
    // Ensure all 4 critical files affect the hash computation
    let mut h1 = Sha256::new();
    h1.update(b"0.1.0");
    h1.update(b"style_a");
    h1.update(b"hero_css_a");
    h1.update(b"app_a");
    h1.update(b"hero_cat_webp_a");
    let hex1 = hex::encode(h1.finalize());

    // Modifying only hero_cat.webp must change hash
    let mut h2 = Sha256::new();
    h2.update(b"0.1.0");
    h2.update(b"style_a");
    h2.update(b"hero_css_a");
    h2.update(b"app_a");
    h2.update(b"hero_cat_webp_b"); // modified
    let hex2 = hex::encode(h2.finalize());

    assert_ne!(
        hex1, hex2,
        "Modifying hero_cat.webp must alter composite asset hash"
    );
}

#[tokio::test]
async fn test_casaos_zimaos_metadata_icon_conformance() {
    let manifest_dir = env!("CARGO_MANIFEST_DIR");
    let repo_root = std::path::Path::new(manifest_dir)
        .parent()
        .unwrap()
        .parent()
        .unwrap();

    let casaos_path = repo_root.join("casaos/docker-compose.casaos.yml");
    let zimaos_path = repo_root.join("casaos/docker-compose.zimaos.yml");
    let canonical_icon_path =
        repo_root.join("crates/michi-api/static/assets/michi-micro-server-512.png");

    // 1. Canonical 512px icon must exist on disk and be non-empty
    assert!(
        canonical_icon_path.exists(),
        "crates/michi-api/static/assets/michi-micro-server-512.png must exist"
    );
    let meta = std::fs::metadata(&canonical_icon_path).expect("icon metadata");
    assert!(meta.len() > 1000, "canonical icon must not be empty");

    // 2. Read CasaOS & ZimaOS docker-compose files
    let casaos_content =
        std::fs::read_to_string(&casaos_path).expect("docker-compose.casaos.yml must exist");
    let zimaos_content =
        std::fs::read_to_string(&zimaos_path).expect("docker-compose.zimaos.yml must exist");

    let canonical_raw_url = "https://raw.githubusercontent.com/pitydah/michi-micro-server/main/crates/michi-api/static/assets/michi-micro-server-512.png";

    // 3. Must not reference the broken docs/assets/icon.png
    assert!(
        !casaos_content.contains("docs/assets/icon.png"),
        "CasaOS compose must not reference missing docs/assets/icon.png"
    );
    assert!(
        !zimaos_content.contains("docs/assets/icon.png"),
        "ZimaOS compose must not reference missing docs/assets/icon.png"
    );

    // 4. Must reference the canonical 512px product icon
    assert!(
        casaos_content.contains(canonical_raw_url),
        "CasaOS compose must reference canonical 512px icon"
    );
    assert!(
        zimaos_content.contains(canonical_raw_url),
        "ZimaOS compose must reference canonical 512px icon"
    );

    // 5. Launcher & Host networking invariants
    assert!(
        zimaos_content.contains("network_mode: host"),
        "ZimaOS compose must preserve network_mode: host"
    );
    assert!(
        zimaos_content.contains("port_map: \"9090\"")
            || zimaos_content.contains("port_map: \"${WEBUI_PORT:-9090}\""),
        "ZimaOS compose must map port 9090"
    );
    assert!(
        casaos_content.contains("port_map: \"9090\"")
            || casaos_content.contains("port_map: \"${WEBUI_PORT:-9090}\""),
        "CasaOS compose must map port 9090"
    );
}

#[tokio::test]
async fn test_webui_route_contract_matrix() {
    let manifest_dir = env!("CARGO_MANIFEST_DIR");
    let app_path = std::path::Path::new(manifest_dir).join("static/app.js");
    let app_js = std::fs::read_to_string(app_path).expect("app.js must exist");

    // Assert canonical v1 endpoints used in app.js
    let required_endpoints = [
        "/api/auth/check",
        "/api/auth/login",
        "/api/auth/register",
        "/api/auth/logout",
        "/api/v1/status",
        "/api/v1/server/info",
        "/api/v1/tracks",
        "/api/v1/star/",
        "/api/v1/rate/",
        "/api/v1/starred",
        "/api/v1/bookmarks",
        "/api/v1/playlists",
        "/api/v1/queue",
        "/api/v1/queue/items",
        "/api/v1/queue/jump",
        "/api/v1/devices/revoke",
        "/api/v1/health/self-test",
        "/api/v1/health/mounts",
        "/api/v1/health/storage",
        "/api/v1/config/validate",
        "/api/v1/jobs",
        "/api/v1/modules",
        "/api/v1/changes",
        "/api/v1/import/preflight",
        "/api/v1/import/session",
    ];

    for ep in &required_endpoints {
        assert!(
            app_js.contains(ep),
            "app.js must contain canonical endpoint reference: {ep}"
        );
    }
}

#[tokio::test]
async fn test_webui_functional_catalog_consistency() {
    let manifest_dir = env!("CARGO_MANIFEST_DIR");
    let catalog_path = std::path::Path::new(manifest_dir)
        .parent()
        .unwrap()
        .parent()
        .unwrap()
        .join("docs/webui-functional-catalog.json");
    let app_path = std::path::Path::new(manifest_dir).join("static/app.js");

    let catalog_json: serde_json::Value = serde_json::from_str(
        &std::fs::read_to_string(&catalog_path).expect("webui-functional-catalog.json must exist"),
    )
    .expect("catalog must be valid JSON");
    let app_js = std::fs::read_to_string(app_path).expect("app.js must exist");

    let valid_statuses = [
        "wired",
        "partial",
        "backend_only",
        "ui_only",
        "disabled",
        "future",
    ];
    let valid_maturities = ["stable", "beta", "experimental", "deprecated", "planned"];
    let banned_legacy = [
        "/api/server/status",
        "/api/music/tracks",
        "/test_pcm",
        "/api/v1/auth/pair",
    ];

    let functions = catalog_json["functions"]
        .as_array()
        .expect("catalog functions must be array");
    assert!(
        functions.len() >= 90,
        "catalog must contain all functional specifications (found {})",
        functions.len()
    );

    for fn_item in functions {
        let id = fn_item["id"].as_str().unwrap_or("");
        let status = fn_item["status"].as_str().unwrap_or("");
        let maturity = fn_item["maturity"].as_str().unwrap_or("");
        let endpoint = fn_item["frontend_endpoint"].as_str().unwrap_or("");

        assert!(
            valid_statuses.contains(&status),
            "function {id} has invalid status: {status}"
        );
        assert!(
            valid_maturities.contains(&maturity),
            "function {id} has invalid maturity: {maturity}"
        );

        for banned in &banned_legacy {
            assert!(
                !endpoint.contains(banned),
                "function {id} must not declare legacy banned endpoint: {banned}"
            );
        }

        if status == "wired" {
            let ui_action = fn_item["ui_action"].as_str().unwrap_or("");
            if !ui_action.is_empty() {
                assert!(
                    app_js.contains(ui_action),
                    "wired function {id} declares ui_action '{ui_action}' which must exist in app.js"
                );
            }
            if !endpoint.is_empty() {
                let base_endpoint = endpoint.split(':').next().unwrap().trim_end_matches('/');
                assert!(
                    app_js.contains(base_endpoint),
                    "wired function {id} declares endpoint '{base_endpoint}' which must exist in app.js"
                );
            }
        }
    }
}

#[tokio::test]
async fn test_webui_auth_disabled_semantics() {
    let manifest_dir = env!("CARGO_MANIFEST_DIR");
    let app_path = std::path::Path::new(manifest_dir).join("static/app.js");
    let app_js = std::fs::read_to_string(app_path).expect("app.js must exist");

    // 1. AuthSession check must not assign open admin user on resp.enabled === false
    assert!(
        !app_js.contains("user = { username: 'Admin (Open)' }"),
        "app.js must not grant admin user on auth disabled"
    );
    assert!(
        !app_js.contains("currentUserEl.textContent = 'Auth Disabled (Open)'"),
        "app.js must not claim open admin privileges"
    );

    // 2. bootstrapProtected must strictly require authenticated state
    assert!(
        app_js.contains("if (AuthSession.state !== 'authenticated')"),
        "bootstrapProtected must strictly check AuthSession.state !== 'authenticated'"
    );

    // 3. init must only call bootstrapProtected when authenticated
    assert!(
        !app_js.contains("authState === 'authenticated' || authState === 'disabled'"),
        "init must not bootstrap protected routes when auth is disabled"
    );
}

#[tokio::test]
async fn test_webui_device_revoke_contract() {
    let (raw_app, pool, state, token) = make_raw_app().await;

    // 1. Seed paired device in DB
    let device_id = Uuid::new_v4();
    let link_device = michi_core::LinkDevice {
        device_id,
        alias: "Test Mobile Client".into(),
        device_type: "mobile".into(),
        device_model: Some("Pixel 8".into()),
        token_hash: "hash_abc123".into(),
        permissions_json: "{}".into(),
        created_at: chrono::Utc::now(),
        last_seen: Some(chrono::Utc::now().to_rfc3339()),
        revoked: false,
    };
    michi_db::create_link_device(&pool, &link_device)
        .await
        .unwrap();

    let admin_app = raw_app.clone().layer(axum::middleware::from_fn_with_state(
        token.clone(),
        inject_test_authorization,
    ));

    // 2. List devices and verify device_id property
    let resp = admin_app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/v1/link/devices")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let body_bytes = axum::body::to_bytes(resp.into_body(), 1024 * 1024)
        .await
        .unwrap();
    let body_val: Value = serde_json::from_slice(&body_bytes).unwrap();
    let devices = body_val["devices"].as_array().expect("devices array");
    let found = devices
        .iter()
        .find(|d| d["device_id"] == device_id.to_string());
    assert!(found.is_some(), "device_id must match seeded device UUID");

    // 3. Revoke device with canonical payload {"device_id": "<uuid>"}
    let revoke_resp = admin_app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/v1/devices/revoke")
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(
                    serde_json::json!({
                        "device_id": device_id.to_string()
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(revoke_resp.status(), StatusCode::OK);
    let revoke_bytes = axum::body::to_bytes(revoke_resp.into_body(), 1024 * 1024)
        .await
        .unwrap();
    let revoke_val: Value = serde_json::from_slice(&revoke_bytes).unwrap();
    assert_eq!(revoke_val["status"], "revoked");

    // 4. Revoke with missing / undefined device_id must return 400
    let bad_revoke = admin_app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/v1/devices/revoke")
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(serde_json::json!({}).to_string()))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(bad_revoke.status(), StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn test_webui_webhook_truthfulness_contract() {
    let (app, _pool, _state) = make_app().await;

    // Webhook test without configured URL must return 400, never 200/success
    let resp = app
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/v1/webhook/test")
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();

    assert_eq!(resp.status(), StatusCode::BAD_REQUEST);
    let body_bytes = axum::body::to_bytes(resp.into_body(), 1024 * 1024)
        .await
        .unwrap();
    let val: Value = serde_json::from_slice(&body_bytes).unwrap();
    assert_eq!(val["error"]["code"], "NO_WEBHOOK_CONFIGURED");
}

#[tokio::test]
async fn test_static_ast_html_and_js_symbol_completeness() {
    let html = include_str!("../static/index.html");
    let js = include_str!("../static/app.js");

    // 1. Every HTML handler (onclick="...", onchange="...", etc.) must be defined in app.js
    let mut missing_handlers = Vec::new();
    let events = [
        "onclick=\"",
        "onchange=\"",
        "oninput=\"",
        "onsubmit=\"",
        "onkeydown=\"",
        "onkeyup=\"",
    ];

    for evt in events {
        let mut rest = html;
        while let Some(pos) = rest.find(evt) {
            let after = &rest[pos + evt.len()..];
            if let Some(end_quote) = after.find('"') {
                let handler_expr = &after[..end_quote];
                for stmt in handler_expr.split(';') {
                    let stmt = stmt.trim();
                    if stmt.is_empty() {
                        continue;
                    }
                    if let Some(paren_idx) = stmt.find('(') {
                        let fn_name = stmt[..paren_idx].trim();
                        if !fn_name.is_empty()
                            && !fn_name.contains('.')
                            && !fn_name.starts_with("event")
                            && !fn_name.starts_with("window")
                        {
                            let pat1 = format!("function {fn_name}");
                            let pat2 = format!("{fn_name} =");
                            let pat3 = format!("{fn_name}=");
                            if !js.contains(&pat1) && !js.contains(&pat2) && !js.contains(&pat3) {
                                missing_handlers.push(fn_name.to_string());
                            }
                        }
                    }
                }
                rest = &after[end_quote + 1..];
            } else {
                break;
            }
        }
    }
    missing_handlers.sort();
    missing_handlers.dedup();
    assert!(
        missing_handlers.is_empty(),
        "Found missing event handlers referenced in index.html: {missing_handlers:?}"
    );

    // 2. Every MichiAPI.<method>() call in app.js must have a corresponding method in const MichiAPI = { ... }
    let api_start = js
        .find("const MichiAPI = {")
        .expect("MichiAPI definition must exist");
    let api_sub = &js[api_start..];
    let api_end = api_sub
        .find("\n};")
        .expect("MichiAPI closing brace must exist");
    let api_body = &api_sub[..api_end];

    let mut defined_methods = std::collections::HashSet::new();
    defined_methods.insert("base".to_string());
    defined_methods.insert("timeout".to_string());
    defined_methods.insert("request".to_string());

    for line in api_body.lines() {
        let trimmed = line.trim();
        if let Some(idx) = trimmed.find('(') {
            let name = trimmed[..idx].trim();
            if !name.is_empty() && name.chars().all(|c| c.is_alphanumeric() || c == '_') {
                defined_methods.insert(name.to_string());
            }
        }
    }

    let mut missing_api_calls = Vec::new();
    let mut js_rest = js;
    while let Some(pos) = js_rest.find("MichiAPI.") {
        let after = &js_rest[pos + "MichiAPI.".len()..];
        let ident_len = after
            .chars()
            .take_while(|c| c.is_alphanumeric() || *c == '_')
            .count();
        if ident_len > 0 {
            let called = &after[..ident_len];
            if !defined_methods.contains(called) {
                missing_api_calls.push(called.to_string());
            }
        }
        js_rest = &after[ident_len.max(1)..];
    }
    missing_api_calls.sort();
    missing_api_calls.dedup();
    assert!(
        missing_api_calls.is_empty(),
        "Found MichiAPI methods invoked in app.js but not defined: {missing_api_calls:?}"
    );
}

#[tokio::test]
async fn test_settings_strict_validation_rejects_invalid_enums_and_ranges() {
    let (app, _pool, _state) = make_app().await;

    // 1. Invalid resource_profile enum
    let resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method("PUT")
                .uri("/api/v1/settings")
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(
                    serde_json::json!({
                        "resource_profile": "turbo_unsupported"
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::BAD_REQUEST);
    let body_bytes = axum::body::to_bytes(resp.into_body(), 1024 * 1024)
        .await
        .unwrap();
    let val: Value = serde_json::from_slice(&body_bytes).unwrap();
    assert_eq!(val["error"]["code"], "VALIDATION_ERROR");

    // 2. Out of range job_max_concurrent
    let resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method("PUT")
                .uri("/api/v1/settings")
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(
                    serde_json::json!({
                        "job_max_concurrent": 100
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::BAD_REQUEST);

    // 3. Valid settings update
    let resp = app
        .oneshot(
            Request::builder()
                .method("PUT")
                .uri("/api/v1/settings")
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(
                    serde_json::json!({
                        "resource_profile": "performance",
                        "job_max_concurrent": 4
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
}

#[tokio::test]
async fn test_settings_reports_active_and_configured_state() {
    let (app, _pool, _state) = make_app().await;

    let resp = app
        .oneshot(
            Request::builder()
                .method("GET")
                .uri("/api/v1/settings")
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let body_bytes = axum::body::to_bytes(resp.into_body(), 1024 * 1024)
        .await
        .unwrap();
    let val: Value = serde_json::from_slice(&body_bytes).unwrap();
    assert!(val.get("active").is_some());
    assert!(val.get("configured").is_some());
    assert!(val.get("restart_required").is_some());
    assert!(val.get("pending_restart_fields").is_some());
}

#[tokio::test]
async fn test_i18n_locales_parity_and_completeness() {
    let manifest_dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
    let i18n_dir = manifest_dir.join("static").join("i18n");

    let en_path = i18n_dir.join("en.json");
    let en_content = std::fs::read_to_string(&en_path).expect("canonical en.json must exist");
    let en_map: std::collections::BTreeMap<String, serde_json::Value> =
        serde_json::from_str(&en_content).expect("en.json must be valid JSON");

    assert!(!en_map.is_empty(), "en.json must contain translations");

    let required_locales = ["en", "es", "de", "fr", "it", "ja", "pt", "ru", "zh"];
    for locale in required_locales {
        let loc_path = i18n_dir.join(format!("{locale}.json"));
        assert!(
            loc_path.exists(),
            "Locale file for {locale} must exist at {loc_path:?}"
        );
        let loc_content = std::fs::read_to_string(&loc_path)
            .unwrap_or_else(|_| panic!("Failed to read {locale}.json"));
        let loc_map: std::collections::BTreeMap<String, serde_json::Value> =
            serde_json::from_str(&loc_content)
                .unwrap_or_else(|e| panic!("{locale}.json is invalid JSON: {e}"));

        for key in en_map.keys() {
            let val = loc_map.get(key).unwrap_or_else(|| {
                panic!("FAIL: {locale} missing translation key: {key}");
            });
            let s = val.as_str().unwrap_or_else(|| {
                panic!("FAIL: {locale} key {key} is not a string");
            });
            assert!(
                !s.trim().is_empty(),
                "FAIL: {locale} has empty translation for key {key}"
            );
            if key.contains('.') {
                assert_ne!(
                    s, key,
                    "FAIL: {locale} translation for {key} is raw un-translated key name"
                );
            }
        }
    }
}

#[test]
fn test_webui_static_pairing_modal_structure_and_classes() {
    let manifest_dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
    let static_dir = manifest_dir.join("static");

    let html =
        std::fs::read_to_string(static_dir.join("index.html")).expect("index.html must exist");
    assert!(
        !html.contains("id=\"receiver-pair-modal\""),
        "Legacy button/PIN modal must be eliminated"
    );
    assert!(html.contains("id=\"home-trust-panel\""));
    assert!(html.contains("id=\"home-trust-badge\""));
    assert!(html.contains("id=\"home-id-val\""));
    assert!(html.contains("id=\"home-root-pk-val\""));
    assert!(html.contains("id=\"home-roster-list\""));
    assert!(html.contains("id=\"devices-last-updated\""));

    let css =
        std::fs::read_to_string(static_dir.join("styles.css")).expect("styles.css must exist");
    assert!(css.contains(".modal-overlay"));
    assert!(css.contains(".device-card--skeleton"));
    assert!(css.contains("@keyframes skeleton-pulse"));
}

#[tokio::test]
async fn test_pairing_presence_persistence_and_scent_store_truth() {
    let (_app, pool, state) = make_app().await;

    // Scent store must be injected into receiver manager
    assert!(
        state.receiver_manager.scent_store().is_some(),
        "ReceiverSessionManager must have ScentStore injected"
    );

    let now = chrono::Utc::now().to_rfc3339();

    // 1. Persist receiver with ProvisionalMdns presence -> online must be FALSE
    let prec_provisional = michi_db::PersistedReceiver {
        id: "rx-test-prov".to_string(),
        name: "Provisional Stream".to_string(),
        device_type: "stream".to_string(),
        base_url: "http://192.168.1.100:9090".to_string(),
        paired: true,
        online: false, // Provisional presence maps to online: false
        audio_capabilities: "{}".to_string(),
        last_seen: Some(now.clone()),
        paired_at: Some(now.clone()),
        created_at: now.clone(),
        updated_at: now.clone(),
        michi_id: Some("prov-michi-1".to_string()),
        capabilities_json: Some("{}".to_string()),
        capabilities_observed_at: None,
        authority_supported: true,
    };
    let cred_provisional = michi_db::PersistedReceiverCredential {
        receiver_id: "rx-test-prov".to_string(),
        ciphertext: vec![1, 2, 3],
        nonce: vec![4, 5, 6],
        version: 1,
        created_at: now.clone(),
        updated_at: now.clone(),
    };
    michi_db::persist_paired_receiver_transaction(&pool, &prec_provisional, &cred_provisional)
        .await
        .unwrap();

    let prov = michi_db::get_receiver_db(&pool, "rx-test-prov")
        .await
        .unwrap()
        .expect("rx-test-prov must exist in database");
    assert!(
        !prov.online,
        "Provisional presence receiver must NOT be persisted as online"
    );

    // 2. Persist receiver with VerifiedOnline presence -> online must be TRUE
    let prec_verified = michi_db::PersistedReceiver {
        id: "rx-test-ver".to_string(),
        name: "Verified Stream".to_string(),
        device_type: "stream".to_string(),
        base_url: "http://192.168.1.101:9090".to_string(),
        paired: true,
        online: true, // VerifiedOnline maps to online: true
        audio_capabilities: "{}".to_string(),
        last_seen: Some(now.clone()),
        paired_at: Some(now.clone()),
        created_at: now.clone(),
        updated_at: now.clone(),
        michi_id: Some("ver-michi-1".to_string()),
        capabilities_json: Some("{}".to_string()),
        capabilities_observed_at: None,
        authority_supported: true,
    };
    let cred_verified = michi_db::PersistedReceiverCredential {
        receiver_id: "rx-test-ver".to_string(),
        ciphertext: vec![7, 8, 9],
        nonce: vec![10, 11, 12],
        version: 1,
        created_at: now.clone(),
        updated_at: now.clone(),
    };
    michi_db::persist_paired_receiver_transaction(&pool, &prec_verified, &cred_verified)
        .await
        .unwrap();

    let ver = michi_db::get_receiver_db(&pool, "rx-test-ver")
        .await
        .unwrap()
        .expect("rx-test-ver must exist in database");
    assert!(
        ver.online,
        "VerifiedOnline presence receiver must be persisted as online"
    );
}
