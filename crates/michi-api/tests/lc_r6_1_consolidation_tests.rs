//! Legacy Consolidation R6.1 Acceptance Tests (T01..T12)
//! Verifies consolidated authorities, security boundaries, durability, and interoperability parity.

use axum::body::Body;
use axum::http::{Method, Request, StatusCode};
use michi_api::{create_router, AppState};
use michi_core::{AudioFormat, Track};
use serde_json::{json, Value};
use tower::ServiceExt;
use uuid::Uuid;

fn test_config() -> michi_config::Config {
    let dir = tempfile::tempdir().unwrap();
    let base = dir.keep();
    let music = base.join("music");
    let config_dir = base.join("config");
    let cache = base.join("cache");
    std::fs::create_dir_all(&music).unwrap();
    std::fs::create_dir_all(&config_dir).unwrap();
    std::fs::create_dir_all(&cache).unwrap();

    michi_config::Config {
        port: 9090,
        music_paths: vec![music],
        config_path: config_dir,
        cache_path: cache,
        database_url: "sqlite::memory:".to_string(),
        version: "test-lc-r6.1",
        sync_peers: Vec::new(),
        sync_name: "lc-test".to_string(),
        listenbrainz_token: None,
        lastfm_token: None,
        scrobble_enabled: false,
        auth_username: None,
        auth_password: None,
        auth_enabled: true,
        allow_registration: false,
        server_id: Uuid::new_v4(),
        cors_origin: None,
        dev_mode: false,
        resource_profile: michi_core::ResourceProfile::from_config_str("eco"),
        stream_profile: michi_core::StreamProfile::from_config_str("original"),
        format_policy: michi_core::AudioFormatPolicy::from_config_str("lossless"),
        max_remote_bitrate: 320_000,
        remote_sync: false,
        language: "en".into(),
        ui: michi_config::UiConfig::default(),
        auto_backup_enabled: false,
        backup_max_keep: 7,
        job_max_concurrent: 3,
        reconnect_delay_max: 300,
        opensubsonic_enabled: false,
        trust_proxy: false,
        trusted_proxies: Vec::new(),
        deployment_platform: "test".into(),
    }
}

async fn make_auth_app() -> (axum::Router, AppState, String, String, Uuid) {
    let pool = michi_db::init_pool("sqlite::memory:").await.unwrap();
    let cfg = test_config();
    let state = AppState::new(cfg, pool.clone(), None);

    let admin_id = Uuid::new_v4();
    let hash = michi_api::auth::hash_password("adminpass123").unwrap();
    michi_db::create_user(&pool, &admin_id, "admin", &hash, true)
        .await
        .unwrap();
    let admin_token = state.auth_sessions.create_session(admin_id).await.unwrap();

    let user_id = Uuid::new_v4();
    michi_db::create_user(&pool, &user_id, "listener", &hash, false)
        .await
        .unwrap();
    let user_token = state.auth_sessions.create_session(user_id).await.unwrap();

    let app = create_router(state.clone());
    (app, state, admin_token, user_token, user_id)
}

async fn seed_track(pool: &sqlx::SqlitePool, file_path: &str, title: &str) -> Uuid {
    let id = Uuid::new_v4();
    let now = chrono::Utc::now();
    let track = Track {
        id,
        title: Some(title.to_string()),
        artist: Some("LC Artist".to_string()),
        album: Some("LC Album".to_string()),
        album_artist: Some("LC Artist".to_string()),
        duration_ms: Some(180_000),
        file_path: file_path.to_string(),
        format: AudioFormat::Flac,
        sample_rate: Some(44100),
        bit_depth: Some(16),
        channels: Some(2),
        artwork_id: None,
        genre: Some("Jazz".to_string()),
        year: Some(2024),
        track_number: Some(1),
        disc_number: Some(1),
        content_hash: Some(format!("hash_{id}")),
        file_size: Some(1024),
        file_mtime_ns: Some(1_700_000_000_000_000_000),
        starred: true,
        rating: 5,
        starred_at: None,
        replaygain_track_gain: None,
        replaygain_track_peak: None,
        created_at: now,
        updated_at: now,
    };
    michi_db::upsert_track(pool, &track).await.unwrap();
    id
}

async fn send_json(
    app: &axum::Router,
    method: Method,
    uri: &str,
    token: Option<&str>,
    body: Option<Value>,
) -> (StatusCode, Value) {
    let mut builder = Request::builder().method(method).uri(uri);
    if let Some(tok) = token {
        builder = builder.header("Authorization", format!("Bearer {tok}"));
    }
    let mut req = if let Some(b) = body {
        builder
            .header("content-type", "application/json")
            .body(Body::from(b.to_string()))
            .unwrap()
    } else {
        builder.body(Body::empty()).unwrap()
    };
    req.extensions_mut()
        .insert(axum::extract::ConnectInfo(std::net::SocketAddr::from((
            [127, 0, 0, 1],
            45123,
        ))));
    let resp = app.clone().oneshot(req).await.unwrap();
    let status = resp.status();
    let bytes = axum::body::to_bytes(resp.into_body(), 10 * 1024 * 1024)
        .await
        .unwrap();
    let val = serde_json::from_slice(&bytes).unwrap_or_else(|_| json!({}));
    (status, val)
}

/// P1 — T01 & LC-01/LC-12/LC-21:
/// Legacy catalog endpoints and unauthenticated `/api/shared/:code` MUST NEVER expose
/// `file_path`, `content_hash`, `file_size`, or `file_mtime_ns`, and `/api/tracks`
/// MUST stay bounded (`<= 500`) even when `limit` is omitted.
#[tokio::test]
async fn test_p1_t01_legacy_catalog_and_shared_zero_file_path_and_bounded() {
    let (app, state, admin_token, _, _) = make_auth_app().await;

    // Seed 520 tracks to verify bounded SQL limit on `/api/tracks` when `limit` is omitted.
    let mut sample_id = Uuid::nil();
    for i in 0..520 {
        let tid = seed_track(
            &state.db,
            &format!("/secret/host/nas/track_{i:04}.flac"),
            &format!("Track {i:04}"),
        )
        .await;
        if i == 0 {
            sample_id = tid;
        }
    }

    // Create a public shared playlist containing sample_id.
    let pl = michi_db::create_playlist(
        &state.db,
        &michi_core::PlaylistCreate {
            name: "Public Share".into(),
            description: Some("Shared".into()),
        },
        None,
    )
    .await
    .unwrap();
    michi_db::add_track_to_playlist(&state.db, &pl.id, &sample_id)
        .await
        .unwrap();
    michi_db::set_share_code(&state.db, &pl.id, Some("lc-share-code"))
        .await
        .unwrap();

    // 1. GET /api/tracks (unbounded query omitted) -> capped at 500 and ZERO file_path
    let (st, val) = send_json(&app, Method::GET, "/api/tracks", Some(&admin_token), None).await;
    assert_eq!(st, StatusCode::OK);
    let arr = val
        .as_array()
        .expect("legacy /api/tracks returns JSON array");
    assert_eq!(
        arr.len(),
        500,
        "LC-01: /api/tracks must enforce bounded SQL limit"
    );
    assert!(
        arr[0].get("file_path").is_none(),
        "LC-01: /api/tracks must not leak file_path"
    );
    assert!(
        arr[0].get("content_hash").is_none(),
        "LC-01: /api/tracks must not leak content_hash"
    );
    assert!(arr[0].get("file_mtime_ns").is_none());

    // 2. GET /api/tracks/:id -> ZERO file_path
    let (st, val) = send_json(
        &app,
        Method::GET,
        &format!("/api/tracks/{sample_id}"),
        Some(&admin_token),
        None,
    )
    .await;
    assert_eq!(st, StatusCode::OK);
    assert!(
        val.get("file_path").is_none(),
        "LC-01: /api/tracks/:id must not leak file_path"
    );

    // 3. GET /api/search?q=Track -> bounded and ZERO file_path
    let (st, val) = send_json(
        &app,
        Method::GET,
        "/api/search?q=Track",
        Some(&admin_token),
        None,
    )
    .await;
    assert_eq!(st, StatusCode::OK);
    let arr = val.as_array().unwrap();
    assert!(!arr.is_empty() && arr.len() <= 200);
    assert!(arr[0].get("file_path").is_none());

    // 4. GET /api/albums/LC%20Album & /api/artists/LC%20Artist & /api/playlists/:id/tracks -> ZERO file_path
    for uri in [
        "/api/albums/LC%20Album".to_string(),
        "/api/artists/LC%20Artist".to_string(),
        format!("/api/playlists/{}/tracks", pl.id),
    ] {
        let (st, val) = send_json(&app, Method::GET, &uri, Some(&admin_token), None).await;
        assert_eq!(st, StatusCode::OK, "expected 200 on {uri}");
        let arr = val.as_array().unwrap();
        assert!(!arr.is_empty());
        assert!(
            arr[0].get("file_path").is_none(),
            "must not leak file_path on {uri}"
        );
    }

    // 5. Public unauthenticated GET /api/shared/lc-share-code -> ZERO file_path/content_hash/starred/rating
    let (st, val) = send_json(&app, Method::GET, "/api/shared/lc-share-code", None, None).await;
    assert_eq!(st, StatusCode::OK);
    let shared_tracks = val["tracks"].as_array().unwrap();
    assert_eq!(shared_tracks.len(), 1);
    assert!(
        shared_tracks[0].get("file_path").is_none(),
        "LC-21: /api/shared must not leak file_path"
    );
    assert!(shared_tracks[0].get("content_hash").is_none());
    assert!(shared_tracks[0].get("file_mtime_ns").is_none());
    assert!(shared_tracks[0].get("starred").is_none());
    assert!(shared_tracks[0].get("rating").is_none());
}

/// P1 — LC-02 & CT-03:
/// Legacy `/api/*` routes enforce the unified default-deny policy & global Hub policies,
/// and `POST /api/v1/sync/state` prevents non-admin principals from impersonating foreign `device_id`.
#[tokio::test]
async fn test_p1_lc02_legacy_acl_parity_and_sync_state_principal_binding() {
    let (app, state, admin_token, user_token, user_id) = make_auth_app().await;

    // Non-admin defaults do NOT include playback.control, sync.write, or stream.read.
    let (st, _) = send_json(
        &app,
        Method::POST,
        "/api/playback/record",
        Some(&user_token),
        Some(json!({ "track_id": Uuid::new_v4() })),
    )
    .await;
    assert_eq!(
        st,
        StatusCode::FORBIDDEN,
        "LC-02: /api/playback/record must deny non-admin without playback.control"
    );

    // Disable global remote_catalog_enabled -> legacy /api/tracks must also be denied for non-admin!
    let mut policies = michi_db::get_global_hub_policies(&state.db).await.unwrap();
    policies.remote_catalog_enabled = false;
    michi_db::update_global_hub_policies(&state.db, &policies, "admin")
        .await
        .unwrap();

    let (st, val) = send_json(&app, Method::GET, "/api/tracks", Some(&user_token), None).await;
    assert_eq!(st, StatusCode::FORBIDDEN);
    assert_eq!(val["error"]["code"], "GLOBAL_POLICY_DISABLED");

    // Admin is still permitted.
    let (st, _) = send_json(&app, Method::GET, "/api/tracks", Some(&admin_token), None).await;
    assert_eq!(st, StatusCode::OK);

    // Grant sync.write to non-admin user and enable sync_delegation_enabled.
    policies.sync_delegation_enabled = true;
    michi_db::update_global_hub_policies(&state.db, &policies, "admin")
        .await
        .unwrap();
    michi_db::upsert_device_access_grant(
        &state.db,
        &michi_db::UpsertDeviceAccessGrantInput {
            principal_id: format!("user:{user_id}"),
            server_identity: state.identity.michi_id().to_string(),
            auth_kind: "non_admin_user".to_string(),
            scopes_json: r#"["sync.read","sync.write","catalog.read"]"#.to_string(),
            resources_json: "{}".to_string(),
            preset_profile: None,
            issued_by: "admin".to_string(),
            expires_at: None,
            audit_details_json: "{}".to_string(),
        },
    )
    .await
    .unwrap();

    // CT-03: Non-admin trying to impersonate foreign device_id -> 403 DEVICE_IDENTITY_MISMATCH
    let (st, val) = send_json(
        &app,
        Method::POST,
        "/api/v1/sync/state",
        Some(&user_token),
        Some(json!({
            "device_id": "foreign-device-999",
            "position_ms": 1000,
            "playing": true,
            "volume": 0.5
        })),
    )
    .await;
    assert_eq!(st, StatusCode::FORBIDDEN);
    assert_eq!(val["error"]["code"], "DEVICE_IDENTITY_MISMATCH");

    // Non-admin using own principal/subject ID succeeds.
    let (st, _) = send_json(
        &app,
        Method::POST,
        "/api/v1/sync/state",
        Some(&user_token),
        Some(json!({
            "device_id": user_id.to_string(),
            "position_ms": 1000,
            "playing": true,
            "volume": 0.5
        })),
    )
    .await;
    assert_eq!(st, StatusCode::OK);
}

/// P1 — T10 / LC-21:
/// Share password creation stores an Argon2id PHC hash (`$argon2`), never an unsalted SHA-256 hex digest,
/// and rejects empty passwords fail-closed.
#[tokio::test]
async fn test_p1_t10_share_password_argon2_fail_closed() {
    let (app, state, admin_token, _, _) = make_auth_app().await;
    let tid = seed_track(&state.db, "/music/share_test.flac", "Share Test").await;

    // Empty password rejected fail-closed with 400
    let (st, val) = send_json(
        &app,
        Method::POST,
        "/api/v1/shares",
        Some(&admin_token),
        Some(json!({ "track_id": tid, "password": "" })),
    )
    .await;
    assert_eq!(st, StatusCode::BAD_REQUEST);
    assert_eq!(val["error"]["code"], "INVALID_PASSWORD");

    // Valid password stored strictly as Argon2 PHC string
    let (st, _) = send_json(
        &app,
        Method::POST,
        "/api/v1/shares",
        Some(&admin_token),
        Some(json!({ "track_id": tid, "password": "strong-passphrase" })),
    )
    .await;
    assert_eq!(st, StatusCode::OK);

    let stored_hash: String =
        sqlx::query_scalar("SELECT password_hash FROM shared_links WHERE track_id = ?")
            .bind(tid.to_string())
            .fetch_one(&state.db)
            .await
            .unwrap();
    assert!(
        stored_hash.starts_with("$argon2"),
        "LC-21: share password must be Argon2 PHC hash, got: {stored_hash}"
    );
}

/// P1 — T08 / LC-08:
/// `/api/ws` runs through the shared principal-filtered & revocation-enforcing event loop:
/// 1) Non-admin principal does NOT receive admin/other-principal events;
/// 2) Revoking the user's grant terminates the active `/api/ws` connection.
#[tokio::test]
async fn test_p1_t08_legacy_ws_principal_filtering_and_revocation_close() {
    use futures_util::StreamExt;
    use tokio_tungstenite::tungstenite::client::IntoClientRequest;

    let (app, state, _admin_token, user_token, user_id) = make_auth_app().await;
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    tokio::spawn(async move {
        axum::serve(listener, app).await.unwrap();
    });
    tokio::time::sleep(std::time::Duration::from_millis(50)).await;

    let mut req = format!("ws://127.0.0.1:{port}/api/ws")
        .into_client_request()
        .unwrap();
    req.headers_mut().insert(
        "Authorization",
        format!("Bearer {user_token}").parse().unwrap(),
    );
    let (ws_stream, _) = tokio_tungstenite::connect_async(req)
        .await
        .expect("authenticated non-admin should connect to /api/ws");
    let (_write, mut read) = ws_stream.split();

    // Send a foreign principal's revocation event (must be filtered/skipped, NOT delivered)
    let _ = state.tx.send(
        json!({
            "type": "access_grant_revoked",
            "principal_id": "device:someone-else"
        })
        .to_string(),
    );
    // Followed by a normal library_updated event (must be delivered)
    let _ = state
        .tx
        .send(json!({ "type": "library_updated" }).to_string());

    let msg = tokio::time::timeout(std::time::Duration::from_secs(3), read.next())
        .await
        .expect("must receive permitted event")
        .unwrap()
        .unwrap();
    let v: Value = serde_json::from_str(msg.to_text().unwrap()).unwrap();
    assert_eq!(
        v["type"], "library_updated",
        "LC-08: foreign access_grant_revoked must be filtered on /api/ws"
    );

    // Now revoke this user's grant and broadcast revocation -> socket MUST terminate!
    michi_db::revoke_device_access_grant(
        &state.db,
        &format!("user:{user_id}"),
        &state.identity.michi_id().to_string(),
        "non_admin_user",
        "admin",
        Some("lc-test-revoke"),
    )
    .await
    .unwrap();
    let _ = state.tx.send(
        json!({
            "type": "access_grant_revoked",
            "principal_id": format!("user:{user_id}")
        })
        .to_string(),
    );

    let closed = tokio::time::timeout(std::time::Duration::from_secs(4), async {
        while let Some(item) = read.next().await {
            match item {
                Ok(tokio_tungstenite::tungstenite::Message::Close(_)) | Err(_) => return true,
                Ok(_) => continue,
            }
        }
        true
    })
    .await
    .expect("LC-08: /api/ws must close promptly when principal grant is revoked");
    assert!(closed);
}
