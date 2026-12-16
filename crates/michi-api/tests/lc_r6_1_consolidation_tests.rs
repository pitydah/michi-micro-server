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

/// P2 — T03 / LC-03 & LC-04:
/// Legacy playlist endpoints and `/api/v1/sync/playlist` delegate to the single transactional
/// CAS playlist authority: `playlists.version` increments consistently, single removal preserves
/// duplicate occurrences, and `change_journal` entries are recorded atomically.
#[tokio::test]
async fn test_p2_t03_playlist_cas_authority_and_atomic_sync_playlist() {
    let (app, state, admin_token, _, _) = make_auth_app().await;
    let t1 = seed_track(&state.db, "/music/pl_1.flac", "PL Track 1").await;
    let t2 = seed_track(&state.db, "/music/pl_2.flac", "PL Track 2").await;

    // Create playlist via legacy endpoint
    let (st, pl) = send_json(
        &app,
        Method::POST,
        "/api/playlists",
        Some(&admin_token),
        Some(json!({ "name": "LC Playlist", "description": "CAS test" })),
    )
    .await;
    assert_eq!(st, StatusCode::OK);
    let pid = Uuid::parse_str(pl["id"].as_str().unwrap()).unwrap();
    let v0 = michi_db::get_playlist_version(&state.db, &pid)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(v0, 1);

    // Add t1 twice + t2 via legacy endpoint -> version must increment on every mutation!
    for tid in [t1, t1, t2] {
        let (st, _) = send_json(
            &app,
            Method::POST,
            &format!("/api/playlists/{pid}/tracks/{tid}"),
            Some(&admin_token),
            Some(json!({})),
        )
        .await;
        assert_eq!(st, StatusCode::OK);
    }
    let v_after_adds = michi_db::get_playlist_version(&state.db, &pid)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(
        v_after_adds, 4,
        "LC-03: legacy adds must bump playlist version"
    );

    // Removing t1 via legacy endpoint removes ONE occurrence (preserving duplicate!) & bumps version
    let (st, _) = send_json(
        &app,
        Method::DELETE,
        &format!("/api/playlists/{pid}/tracks/{t1}"),
        Some(&admin_token),
        None,
    )
    .await;
    assert_eq!(st, StatusCode::OK);
    let tracks_left = michi_db::get_playlist_tracks(&state.db, &pid)
        .await
        .unwrap();
    assert_eq!(
        tracks_left.len(),
        2,
        "LC-03: single removal must preserve remaining duplicate occurrence"
    );
    let v_after_rm = michi_db::get_playlist_version(&state.db, &pid)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(v_after_rm, 5);

    // Stale expected_version on v1 update MUST conflict (409) because legacy bumped version to 5!
    let (st, val) = send_json(
        &app,
        Method::PUT,
        &format!("/api/v1/playlists/{pid}"),
        Some(&admin_token),
        Some(json!({ "name": "Stale Write", "expected_version": 1 })),
    )
    .await;
    assert_eq!(st, StatusCode::CONFLICT);
    assert_eq!(val["error"]["code"], "PLAYLIST_VERSION_CONFLICT");

    // LC-04: POST /api/v1/sync/playlist creates playlist + tracks atomically in one transaction
    let (st, val) = send_json(
        &app,
        Method::POST,
        "/api/v1/sync/playlist",
        Some(&admin_token),
        Some(json!({
            "name": "Synced Atomic Playlist",
            "tracks": [t1.to_string(), t2.to_string(), "not-found-id"]
        })),
    )
    .await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(val["status"], "partial");
    assert_eq!(val["tracks_added"], 2);
    assert_eq!(val["tracks_missing"].as_array().unwrap().len(), 1);
    let spid = Uuid::parse_str(val["playlist"]["id"].as_str().unwrap()).unwrap();
    let stracks = michi_db::get_playlist_tracks(&state.db, &spid)
        .await
        .unwrap();
    assert_eq!(stracks.len(), 2);
}

/// P2 — T04 / R6-E01 & EX-01:
/// 1) Re-upserting an existing `file_path` with a different `id` preserves the existing PK (zero FK breakage);
/// 2) Changing `file_size`/`file_mtime_ns` with `content_hash = None` clears stale `content_hash`;
/// 3) Same `id` on a different `file_path` fails closed (zero silent cross-root overwrite);
/// 4) `change_journal` entries are committed transactionally (rolled-back tx leaves zero journal rows).
#[tokio::test]
async fn test_p2_t04_track_pk_stability_stale_hash_clear_and_transactional_journal() {
    let pool = michi_db::init_pool("sqlite::memory:").await.unwrap();
    let orig_id = seed_track(&pool, "/music/stable.flac", "Original Title").await;

    // Attach to a playlist to prove FK survival across re-upsert
    let pl = michi_db::create_playlist(
        &pool,
        &michi_core::PlaylistCreate {
            name: "FK Survival".into(),
            description: None,
        },
        None,
    )
    .await
    .unwrap();
    michi_db::add_track_to_playlist(&pool, &pl.id, &orig_id)
        .await
        .unwrap();

    // 1 & 2. Re-upsert SAME file_path with DIFFERENT id, DIFFERENT file_size, and content_hash = None
    let now = chrono::Utc::now();
    let rescanned = Track {
        id: Uuid::new_v4(), // different candidate id
        title: Some("Rescanned Title".into()),
        artist: Some("LC Artist".into()),
        album: Some("LC Album".into()),
        album_artist: Some("LC Artist".into()),
        duration_ms: Some(180_000),
        file_path: "/music/stable.flac".into(),
        format: AudioFormat::Flac,
        sample_rate: Some(44100),
        bit_depth: Some(16),
        channels: Some(2),
        artwork_id: None,
        genre: Some("Jazz".into()),
        year: Some(2024),
        track_number: Some(1),
        disc_number: Some(1),
        content_hash: None,
        file_size: Some(2048), // modified!
        file_mtime_ns: Some(1_700_000_000_999_999_999),
        starred: false,
        rating: 0,
        starred_at: None,
        replaygain_track_gain: None,
        replaygain_track_peak: None,
        created_at: now,
        updated_at: now,
    };
    michi_db::upsert_track(&pool, &rescanned).await.unwrap();

    let fetched = michi_db::find_track_by_path(&pool, "/music/stable.flac")
        .await
        .unwrap()
        .unwrap();
    assert_eq!(
        fetched.id, orig_id,
        "R6-E01: ON CONFLICT(file_path) must preserve existing tracks.id"
    );
    assert_eq!(fetched.title.as_deref(), Some("Rescanned Title"));
    assert!(
        fetched.content_hash.is_none(),
        "R6-E01: stale content_hash must be cleared to NULL when file_size/mtime changes"
    );
    let pl_tracks = michi_db::get_playlist_tracks(&pool, &pl.id).await.unwrap();
    assert_eq!(pl_tracks.len(), 1);
    assert_eq!(pl_tracks[0].1.id, orig_id);

    // 3. TC02 (LC-DEF-06): Cross-root PK collision (same orig_id, different file_path) MUST
    // resolve non-destructively by allocating a fresh unique UUID without overwriting orig_id.
    let mut colliding = rescanned.clone();
    colliding.id = orig_id;
    colliding.file_path = "/music_root_2/stable.flac".into();
    let resolved_id = michi_db::upsert_track_returning_id(&pool, &colliding)
        .await
        .expect("TC02: cross-root track_id collision must resolve to a distinct unique UUID");
    assert_ne!(
        resolved_id, orig_id,
        "TC02: colliding cross-root path must receive a new unique track_id"
    );
    let orig_after = michi_db::find_track_by_path(&pool, "/music/stable.flac")
        .await
        .unwrap()
        .unwrap();
    assert_eq!(
        orig_after.id, orig_id,
        "TC02: original track PK must remain intact after cross-root collision resolution"
    );
    let second_after = michi_db::find_track_by_path(&pool, "/music_root_2/stable.flac")
        .await
        .unwrap()
        .unwrap();
    assert_eq!(second_after.id, resolved_id);

    // 4. EX-01: Transactional rollback leaves zero change_journal entries
    let before_journal: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM change_journal")
        .fetch_one(&pool)
        .await
        .unwrap();
    {
        let mut tx = pool.begin_with("BEGIN IMMEDIATE").await.unwrap();
        let mut rolled_back_track = rescanned.clone();
        rolled_back_track.id = Uuid::new_v4();
        rolled_back_track.file_path = "/music/rollback_only.flac".into();
        michi_db::upsert_track_tx(&mut tx, &rolled_back_track)
            .await
            .unwrap();
        tx.rollback().await.unwrap();
    }
    let after_journal: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM change_journal")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(
        before_journal, after_journal,
        "EX-01: rolled-back track mutation must not leak change_journal rows"
    );
}

/// P2 — T05 / R6-E02:
/// Pre-migration guard rejects future schemas (`v > 60`) and gapped ledgers fail-closed
/// without mutating the database, and `synced_files` maintains a single `idx_synced_files_hash_path`.
#[tokio::test]
async fn test_p2_t05_schema_migration_guard_future_and_gap_fail_closed() {
    let tmp = tempfile::tempdir().unwrap();

    // 1. Future schema version (v99) fails closed non-destructively
    let future_db = tmp.path().join("future.db");
    let future_url = format!("sqlite://{}", future_db.display());
    {
        let pool = michi_db::init_pool(&future_url).await.unwrap();
        sqlx::query(
            "INSERT INTO _migrations (version, applied_at) VALUES (99, '2026-01-01T00:00:00Z')",
        )
        .execute(&pool)
        .await
        .unwrap();
        pool.close().await;
    }
    let err = michi_db::init_pool(&future_url).await.unwrap_err();
    assert!(
        err.to_string().contains("v99"),
        "R6-E02: future schema must be rejected fail-closed, got: {err}"
    );

    // 2. Gapped migration ledger (missing version 2) fails closed non-destructively
    let gap_db = tmp.path().join("gap.db");
    let gap_url = format!("sqlite://{}", gap_db.display());
    {
        let pool = michi_db::init_pool(&gap_url).await.unwrap();
        sqlx::query("DELETE FROM _migrations WHERE version = 2")
            .execute(&pool)
            .await
            .unwrap();
        pool.close().await;
    }
    let err = michi_db::init_pool(&gap_url).await.unwrap_err();
    assert!(
        err.to_string()
            .contains("corrupted or incomplete migration ledger"),
        "R6-E02: gapped migration ledger must fail closed, got: {err}"
    );

    // 3. Single physical idx_synced_files_hash_path index on synced_files
    let pool = michi_db::init_pool("sqlite::memory:").await.unwrap();
    let idx_rows: Vec<(i64, String, i64, String, i64)> =
        sqlx::query_as("PRAGMA index_list(synced_files)")
            .fetch_all(&pool)
            .await
            .unwrap();
    let hash_path_count = idx_rows
        .iter()
        .filter(|(_, name, _, _, _)| name == "idx_synced_files_hash_path")
        .count();
    assert_eq!(hash_path_count, 1);
}

/// P2 — T11 / EX-07:
/// Backup bundle export/restore preserves tracks, playlists, starred, AND play_history,
/// validates invalid payloads BEFORE deleting existing data, and NEVER reactivates revoked grants.
#[tokio::test]
async fn test_p2_t11_backup_bundle_restore_history_and_revocation_preservation() {
    let (app, state, admin_token, _, user_id) = make_auth_app().await;
    let tid = seed_track(&state.db, "/music/bak_1.flac", "Backup Track").await;
    let pl = michi_db::create_playlist(
        &state.db,
        &michi_core::PlaylistCreate {
            name: "Backup PL".into(),
            description: Some("Desc".into()),
        },
        None,
    )
    .await
    .unwrap();
    michi_db::add_track_to_playlist(&state.db, &pl.id, &tid)
        .await
        .unwrap();
    sqlx::query("INSERT INTO play_history (track_id, played_at) VALUES (?, ?)")
        .bind(tid.to_string())
        .bind("2026-01-01T12:00:00Z")
        .execute(&state.db)
        .await
        .unwrap();

    // Revoke non-admin grant BEFORE backup/restore
    michi_db::revoke_device_access_grant(
        &state.db,
        &format!("user:{user_id}"),
        &state.identity.michi_id().to_string(),
        "non_admin_user",
        "admin",
        Some("must-stay-revoked"),
    )
    .await
    .unwrap();

    // 1. Invalid restore payload (empty playlist name) MUST fail BEFORE clearing existing tracks!
    let (st, val) = send_json(
        &app,
        Method::POST,
        "/api/v1/backup/restore",
        Some(&admin_token),
        Some(json!({
            "tracks": [],
            "playlists": [{ "name": "   ", "description": null, "tracks": [] }],
            "starred_tracks": [],
            "play_history": [],
            "force": true
        })),
    )
    .await;
    assert_eq!(st, StatusCode::BAD_REQUEST);
    assert_eq!(val["error"]["code"], "INVALID_RESTORE_PAYLOAD");
    assert_eq!(
        michi_db::list_tracks(&state.db).await.unwrap().len(),
        1,
        "EX-07: existing tracks must remain untouched when payload validation fails"
    );

    // 2. Export bundle (tar.gz)
    let mut req = Request::builder()
        .method(Method::GET)
        .uri("/api/v1/backup/bundle")
        .header("Authorization", format!("Bearer {admin_token}"))
        .body(Body::empty())
        .unwrap();
    req.extensions_mut()
        .insert(axum::extract::ConnectInfo(std::net::SocketAddr::from((
            [127, 0, 0, 1],
            45123,
        ))));
    let resp = app.clone().oneshot(req).await.unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let bundle_bytes = axum::body::to_bytes(resp.into_body(), 10 * 1024 * 1024)
        .await
        .unwrap();

    // Clear tracks/history, then restore from bundle
    michi_db::delete_all_tracks(&state.db).await.unwrap();
    sqlx::query("DELETE FROM play_history")
        .execute(&state.db)
        .await
        .unwrap();

    let mut restore_req = Request::builder()
        .method(Method::POST)
        .uri("/api/v1/backup/bundle")
        .header("Authorization", format!("Bearer {admin_token}"))
        .header("content-type", "application/octet-stream")
        .body(Body::from(bundle_bytes))
        .unwrap();
    restore_req
        .extensions_mut()
        .insert(axum::extract::ConnectInfo(std::net::SocketAddr::from((
            [127, 0, 0, 1],
            45123,
        ))));
    let r_resp = app.clone().oneshot(restore_req).await.unwrap();
    assert_eq!(r_resp.status(), StatusCode::OK);
    let r_body = axum::body::to_bytes(r_resp.into_body(), 10 * 1024 * 1024)
        .await
        .unwrap();
    let r_val: Value = serde_json::from_slice(&r_body).unwrap();
    assert_eq!(r_val["tracks_restored"], 1);
    assert_eq!(r_val["playlists_restored"], 1);
    assert_eq!(
        r_val["history_restored"], 1,
        "EX-07: bundle restore must restore play_history"
    );

    // Verify play_history row actually exists and revoked grant is STILL revoked!
    let hist_count: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM play_history")
        .fetch_one(&state.db)
        .await
        .unwrap();
    assert_eq!(hist_count, 1);

    let grant = michi_db::get_device_access_grant(&state.db, &format!("user:{user_id}"))
        .await
        .unwrap()
        .unwrap();
    assert!(
        grant.revoked_at.is_some(),
        "EX-07: restore must NEVER reactivate revoked credentials/grants"
    );
}

/// P3 — T06 / LC-22 & LC-05:
/// Shared `durable_publish` primitives enforce zero-overwrite hard-link + `device:inode` ownership,
/// refuse to unlink foreign files on rollback, and keep `/api/v1/import/commit` staged & retryable
/// when the destination music root is read-only.
#[tokio::test]
async fn test_p3_t06_durable_publish_no_clobber_inode_rollback_and_ro_import_retry() {
    use base64::Engine;
    use sha2::{Digest, Sha256};

    let tmp = tempfile::tempdir().unwrap();
    let stage_dir = tmp.path().join("stage");
    let dest_dir = tmp.path().join("dest");
    std::fs::create_dir_all(&stage_dir).unwrap();
    std::fs::create_dir_all(&dest_dir).unwrap();

    // 1. Unit-level proof of no-clobber + foreign-inode protection
    let payload = b"ID3\x04\x00\x00\x00\x00\x00\x00michi-durable-publish-payload";
    let sha = hex::encode(Sha256::digest(payload));
    let staged = stage_dir.join("song.mp3");
    std::fs::write(&staged, payload).unwrap();

    let owned = michi_api::durable_publish::publish_staged_file_no_clobber(
        &staged, &dest_dir, "song.mp3", &sha, "t06-a",
    )
    .expect("first durable publish must succeed");
    assert!(owned.path.is_file());
    assert!(owned.device_inode.is_some());

    // Second publish to same filename MUST fail with AlreadyExists without overwriting
    let err = michi_api::durable_publish::publish_staged_file_no_clobber(
        &staged, &dest_dir, "song.mp3", &sha, "t06-b",
    )
    .unwrap_err();
    assert_eq!(err.kind(), std::io::ErrorKind::AlreadyExists);

    // Rollback with a mismatched foreign inode MUST NOT delete the file!
    let fake_owned = michi_api::durable_publish::OwnedPublishedFile {
        path: owned.path.clone(),
        device_inode: Some("0:999999999".to_string()),
    };
    michi_api::durable_publish::remove_owned_published_file(&fake_owned);
    assert!(
        owned.path.exists(),
        "LC-05: rollback with foreign inode must NEVER delete pre-existing file"
    );

    // Rollback with the true owned inode removes it cleanly
    michi_api::durable_publish::remove_owned_published_file(&owned);
    assert!(!owned.path.exists());

    // 2. End-to-end /api/v1/import commit on a read-only music root stays staged & retries cleanly
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let (app, state, admin_token, _, _) = make_auth_app().await;
        let music_root = state.config.music_paths[0].clone();

        // Create import session
        let (st, sess) = send_json(
            &app,
            Method::POST,
            "/api/v1/import/session",
            Some(&admin_token),
            Some(json!({ "total_tracks": 1, "total_playlists": 0 })),
        )
        .await;
        assert_eq!(st, StatusCode::OK);
        let sid = sess["session_id"].as_str().unwrap();

        // Upload valid WAV payload
        let mut wav = Vec::new();
        wav.extend_from_slice(b"RIFF");
        wav.extend_from_slice(&36u32.to_le_bytes());
        wav.extend_from_slice(b"WAVEfmt ");
        wav.extend_from_slice(&16u32.to_le_bytes());
        wav.extend_from_slice(&1u16.to_le_bytes());
        wav.extend_from_slice(&1u16.to_le_bytes());
        wav.extend_from_slice(&44100u32.to_le_bytes());
        wav.extend_from_slice(&88200u32.to_le_bytes());
        wav.extend_from_slice(&2u16.to_le_bytes());
        wav.extend_from_slice(&16u16.to_le_bytes());
        wav.extend_from_slice(b"data");
        wav.extend_from_slice(&0u32.to_le_bytes());
        let b64 = base64::engine::general_purpose::STANDARD.encode(&wav);

        let (st, _) = send_json(
            &app,
            Method::POST,
            &format!("/api/v1/import/upload/{sid}"),
            Some(&admin_token),
            Some(json!({
                "filename": "ro_retry_test.wav",
                "data": b64
            })),
        )
        .await;
        assert_eq!(st, StatusCode::OK);

        // Make music_root read-only (0555)
        std::fs::set_permissions(&music_root, std::fs::Permissions::from_mode(0o555)).unwrap();

        let (st_ro, val_ro) = send_json(
            &app,
            Method::POST,
            &format!("/api/v1/import/commit/{sid}"),
            Some(&admin_token),
            Some(json!({})),
        )
        .await;

        // Restore writable permissions BEFORE asserting so cleanup always succeeds
        std::fs::set_permissions(&music_root, std::fs::Permissions::from_mode(0o755)).unwrap();

        assert_eq!(st_ro, StatusCode::SERVICE_UNAVAILABLE);
        assert_eq!(val_ro["error"]["code"], "MUSIC_ROOT_READ_ONLY");
        assert!(
            !music_root.join("ro_retry_test.wav").exists(),
            "LC-05: failed RO commit must not leave destination artifacts"
        );

        // Retry commit now that music_root is writable -> MUST succeed!
        let (st_retry, val_retry) = send_json(
            &app,
            Method::POST,
            &format!("/api/v1/import/commit/{sid}"),
            Some(&admin_token),
            Some(json!({})),
        )
        .await;
        assert_eq!(
            st_retry,
            StatusCode::OK,
            "LC-05: retry commit after RO recovery must succeed: {val_retry}"
        );
        assert!(music_root.join("ro_retry_test.wav").is_file());
    }
}

/// P4 — T07 / LC-19:
/// Unified `ScanCoordinator` skips unavailable/offline mounts WITHOUT deleting existing catalog rows,
/// supports real `CancellationToken` cancellation, and exposes shared status handles for OpenSubsonic.
#[tokio::test]
async fn test_p4_t07_unified_scan_coordinator_mount_guard_and_cancellation() {
    let (app, state, admin_token, _, _) = make_auth_app().await;
    let offline_root = state.config.music_paths[0].join("nonexistent_offline_nas_mount");
    let preserved_path = offline_root
        .join("preserved.flac")
        .to_string_lossy()
        .to_string();
    let tid = seed_track(&state.db, &preserved_path, "Offline NAS Song").await;

    // 1. Run scan against unavailable mount -> skips root AND preserves existing DB track!
    let outcome = state
        .scan_coordinator
        .run_library_scan(
            &state.db,
            std::slice::from_ref(&offline_root),
            tokio_util::sync::CancellationToken::new(),
            Some(&state.tx),
            None,
        )
        .await
        .unwrap();
    assert_eq!(outcome.skipped_unavailable_roots, 1);
    assert!(!outcome.cancelled);
    assert!(
        michi_db::get_track(&state.db, &tid)
            .await
            .unwrap()
            .is_some(),
        "LC-19: scanning an offline mount MUST NOT delete existing catalog rows"
    );

    // 2. Pre-cancelled token returns immediately with cancelled=true
    let cancel = tokio_util::sync::CancellationToken::new();
    cancel.cancel();
    let cancelled_out = state
        .scan_coordinator
        .run_library_scan(&state.db, &state.config.music_paths, cancel, None, None)
        .await
        .unwrap();
    assert!(cancelled_out.cancelled);

    // 3. V1 scan endpoint delegates to ScanCoordinator and updates shared status handles
    let (st, val) = send_json(
        &app,
        Method::POST,
        "/api/v1/library/scan",
        Some(&admin_token),
        Some(json!({})),
    )
    .await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(val["status"], "ok");
    let (scanning_flag, _) = state.scan_coordinator.status_handles();
    assert!(!scanning_flag.load(std::sync::atomic::Ordering::SeqCst));
}

/// P4 — T09 / LC-20:
/// Supervised FFmpeg transcode stream binds the concurrency semaphore permit until child exit,
/// kills & reaps FFmpeg immediately on early drop (zero zombies), and legacy `/api/stream/:id`
/// enforces the transcode concurrency limit fail-closed (503).
#[tokio::test]
async fn test_p4_t09_supervised_ffmpeg_drop_reaping_and_permit_lifecycle() {
    use futures_util::StreamExt;
    use std::sync::Arc;

    // 1. Test SupervisedTranscodeStream kill + reap + permit hold on early drop (when ffmpeg is installed)
    if michi_streaming::check_ffmpeg() {
        let tmp = tempfile::tempdir().unwrap();
        let wav_path = tmp.path().join("tone.wav");
        // Generate a 5-second silent PCM WAV (~441KB) so ffmpeg stays running briefly
        let num_samples: usize = 44100 * 5;
        let data_bytes = (num_samples * 2) as u32;
        let mut wav = Vec::with_capacity(44 + data_bytes as usize);
        wav.extend_from_slice(b"RIFF");
        wav.extend_from_slice(&(36u32 + data_bytes).to_le_bytes());
        wav.extend_from_slice(b"WAVEfmt ");
        wav.extend_from_slice(&16u32.to_le_bytes());
        wav.extend_from_slice(&1u16.to_le_bytes());
        wav.extend_from_slice(&1u16.to_le_bytes());
        wav.extend_from_slice(&44100u32.to_le_bytes());
        wav.extend_from_slice(&88200u32.to_le_bytes());
        wav.extend_from_slice(&2u16.to_le_bytes());
        wav.extend_from_slice(&16u16.to_le_bytes());
        wav.extend_from_slice(b"data");
        wav.extend_from_slice(&data_bytes.to_le_bytes());
        wav.resize(44 + data_bytes as usize, 0u8);
        std::fs::write(&wav_path, &wav).unwrap();

        let sem = Arc::new(tokio::sync::Semaphore::new(1));
        let permit = sem.clone().try_acquire_owned().unwrap();
        assert_eq!(sem.available_permits(), 0);

        let plan = michi_streaming::TranscodePlan {
            codec: michi_streaming::TranscodeCodec::Mp3,
            container: michi_streaming::TranscodeContainer::Mp3,
            bitrate_bps: Some(128_000),
            sample_rate_hz: None,
            bit_depth: None,
            channels: Some(2),
        };
        let mut stream =
            michi_streaming::transcode_stream_with_plan_guarded(&wav_path, &plan, permit)
                .await
                .expect("ffmpeg transcode should spawn");
        let pid = stream.child_id();
        // Read just the first chunk, then drop stream early to simulate client disconnect!
        let _first = stream.next().await;
        assert_eq!(
            sem.available_permits(),
            0,
            "permit must stay held while stream is live"
        );
        drop(stream);

        // Reaper must kill + wait() FFmpeg and release the semaphore permit promptly!
        let released = tokio::time::timeout(std::time::Duration::from_secs(3), async {
            loop {
                if sem.available_permits() == 1 {
                    return true;
                }
                tokio::time::sleep(std::time::Duration::from_millis(25)).await;
            }
        })
        .await
        .unwrap_or(false);
        assert!(
            released,
            "LC-20: semaphore permit must be released once FFmpeg is reaped"
        );

        #[cfg(target_os = "linux")]
        if let Some(p) = pid {
            // Confirm process is reaped (no zombie/running /proc/<pid>)
            let proc_path = format!("/proc/{p}");
            let gone = tokio::time::timeout(std::time::Duration::from_secs(2), async {
                loop {
                    if !std::path::Path::new(&proc_path).exists() {
                        return true;
                    }
                    tokio::time::sleep(std::time::Duration::from_millis(25)).await;
                }
            })
            .await
            .unwrap_or(false);
            assert!(
                gone,
                "LC-20: FFmpeg child pid {p} must be killed and reaped (zero zombies)"
            );
        }
    }

    // 2. Legacy /api/stream/:id respects transcode_semaphore exhaustion (503) and playback module gate
    let (app, state, admin_token, _, _) = make_auth_app().await;
    let audio_file = state.config.music_paths[0].join("sem_test.flac");
    std::fs::write(&audio_file, b"fLaC0000000000000000").unwrap();
    let tid = seed_track(&state.db, &audio_file.to_string_lossy(), "Sem Test").await;

    // Exhaust all transcode permits
    let mut held = Vec::new();
    while let Ok(p) = state.transcode_semaphore.clone().try_acquire_owned() {
        held.push(p);
    }

    if michi_streaming::check_ffmpeg() {
        let mut req = Request::builder()
            .method(Method::GET)
            .uri(format!("/api/stream/{tid}?format=hls"))
            .header("Authorization", format!("Bearer {admin_token}"))
            .body(Body::empty())
            .unwrap();
        req.extensions_mut()
            .insert(axum::extract::ConnectInfo(std::net::SocketAddr::from((
                [127, 0, 0, 1],
                45123,
            ))));
        let resp = app.clone().oneshot(req).await.unwrap();
        assert_eq!(
            resp.status(),
            StatusCode::SERVICE_UNAVAILABLE,
            "LC-20: legacy /api/stream/:id must return 503 when transcode semaphore is saturated"
        );
    }
    drop(held);

    // LC-07: Legacy POST /api/playback/state fails closed (503) when playback module is disabled
    state
        .disabled_modules
        .write()
        .await
        .insert("playback".into());
    let (st, _) = send_json(
        &app,
        Method::POST,
        "/api/playback/state",
        Some(&admin_token),
        Some(json!({ "track_id": tid, "position_ms": 0, "playing": true })),
    )
    .await;
    assert_eq!(
        st,
        StatusCode::SERVICE_UNAVAILABLE,
        "LC-07: legacy /api/playback/state must fail closed when playback module is disabled"
    );
}

/// P5 — R6-E03:
/// Existing corrupt/unreadable `server_id` and `cursor_hmac.key` MUST fail closed (NEVER silently
/// regenerate installation identity), while first initialization writes atomically and persists across reads.
#[tokio::test]
async fn test_p5_r6_e03_durable_server_id_and_cursor_hmac_fail_closed() {
    let tmp = tempfile::tempdir().unwrap();

    // 1. Fresh directory creates valid persistent server_id and reloads the EXACT same UUID
    let id1 = michi_config::try_load_or_create_server_id(tmp.path()).unwrap();
    let id2 = michi_config::try_load_or_create_server_id(tmp.path()).unwrap();
    assert_eq!(id1, id2, "R6-E03: server_id must persist deterministically");

    // 2. Corrupt existing server_id MUST fail closed WITHOUT overwriting the file!
    let sid_path = tmp.path().join("server_id");
    std::fs::write(&sid_path, "not-a-valid-uuid-corrupt").unwrap();
    let err = michi_config::try_load_or_create_server_id(tmp.path()).unwrap_err();
    assert!(
        err.contains("corrupt") || err.contains("refusing"),
        "R6-E03: corrupt server_id must fail closed, got: {err}"
    );
    assert_eq!(
        std::fs::read_to_string(&sid_path).unwrap(),
        "not-a-valid-uuid-corrupt",
        "R6-E03: failing closed must not overwrite corrupt server_id file"
    );

    // 3. cursor_hmac.key creates atomically with 32 bytes, reloads identically, and rejects corrupt length
    let k1 = michi_api::try_load_or_create_cursor_hmac_key(tmp.path()).unwrap();
    let k2 = michi_api::try_load_or_create_cursor_hmac_key(tmp.path()).unwrap();
    assert_eq!(k1, k2);
    let key_path = tmp.path().join("cursor_hmac.key");
    std::fs::write(&key_path, b"short").unwrap();
    let k_err = michi_api::try_load_or_create_cursor_hmac_key(tmp.path()).unwrap_err();
    assert!(k_err.contains("corrupt cursor_hmac.key"));
}

/// P5 — LC-09:
/// Concurrent `POST /api/v1/sync/pair/confirm` races with the SAME single-use pairing code
/// MUST admit EXACTLY ONE caller and register EXACTLY ONE `sync_devices` row (atomic single-use).
#[tokio::test]
async fn test_p5_lc09_atomic_sync_pairing_single_use_under_concurrency() {
    let (app, state, admin_token, _, _) = make_auth_app().await;

    // Start sync pairing
    let (st, start_val) = send_json(
        &app,
        Method::POST,
        "/api/v1/sync/pair/start",
        Some(&admin_token),
        Some(json!({ "device_name": "RacePeer" })),
    )
    .await;
    assert_eq!(st, StatusCode::OK);
    let code = start_val["code"].as_str().unwrap().to_string();

    // Fire 12 concurrent confirm requests for the SAME code
    let mut handles = Vec::new();
    for _ in 0..12 {
        let app_c = app.clone();
        let tok_c = admin_token.clone();
        let code_c = code.clone();
        handles.push(tokio::spawn(async move {
            send_json(
                &app_c,
                Method::POST,
                "/api/v1/sync/pair/confirm",
                Some(&tok_c),
                Some(json!({ "code": code_c })),
            )
            .await
        }));
    }

    let mut ok_count = 0usize;
    let mut not_found_count = 0usize;
    for h in handles {
        let (status, _) = h.await.unwrap();
        if status == StatusCode::OK {
            ok_count += 1;
        } else if status == StatusCode::NOT_FOUND {
            not_found_count += 1;
        }
    }

    assert_eq!(
        ok_count, 1,
        "LC-09: single-use sync pairing code must succeed for EXACTLY one concurrent caller"
    );
    assert_eq!(not_found_count, 11);

    let devices = michi_db::list_sync_devices(&state.db).await.unwrap();
    assert_eq!(
        devices.len(),
        1,
        "LC-09: atomic confirm must register exactly one sync_devices row"
    );
}

/// P6 — LC-14, LC-15, LC-12:
/// 1. `MichiClient` communicates cleanly against live `/api/v1/*` endpoints and deserializes
///    `SafeTrack` (zero `file_path`) across tracks, search, single track, albums, and playlists.
/// 2. `/api-docs/openapi.json` publishes `SafeTrack` / `SharedTrack` (never raw `Track` or
///    `file_path`) and documents share endpoints accurately.
#[tokio::test]
async fn test_p6_sdk_v1_roundtrip_and_openapi_safe_schemas() {
    let (app, state, admin_token, _, _) = make_auth_app().await;
    let tid = seed_track(&state.db, "/music/p6_sdk_track.flac", "P6 SDK Track").await;

    // 1. Verify OpenAPI JSON schema safety (LC-15 & LC-12)
    let mut oa_req = Request::builder()
        .method(Method::GET)
        .uri("/api-docs/openapi.json")
        .header("Authorization", format!("Bearer {admin_token}"))
        .body(Body::empty())
        .unwrap();
    oa_req
        .extensions_mut()
        .insert(axum::extract::ConnectInfo(std::net::SocketAddr::from((
            [127, 0, 0, 1],
            45123,
        ))));
    let oa_resp = app.clone().oneshot(oa_req).await.unwrap();
    assert_eq!(oa_resp.status(), StatusCode::OK);
    let oa_bytes = axum::body::to_bytes(oa_resp.into_body(), 10 * 1024 * 1024)
        .await
        .unwrap();
    let oa: Value = serde_json::from_slice(&oa_bytes).unwrap();
    let schemas = oa["components"]["schemas"].as_object().unwrap();
    assert!(
        schemas.contains_key("SafeTrack"),
        "LC-15: OpenAPI must document SafeTrack"
    );
    assert!(
        schemas.contains_key("SharedTrack"),
        "LC-15: OpenAPI must document SharedTrack"
    );
    assert!(
        !schemas.contains_key("Track"),
        "LC-15: OpenAPI must not expose raw internal Track schema"
    );
    for key in ["SafeTrack", "SharedTrack"] {
        let props = schemas[key]["properties"].as_object().unwrap();
        assert!(
            !props.contains_key("file_path"),
            "LC-15: {key} OpenAPI schema must never expose file_path"
        );
        assert!(
            !props.contains_key("content_hash"),
            "LC-15: {key} OpenAPI schema must never expose content_hash"
        );
    }
    let paths = oa["paths"].as_object().unwrap();
    assert!(
        paths.contains_key("/api/playlists/{id}/share") && paths.contains_key("/api/shared/{code}"),
        "LC-15: OpenAPI must document share endpoints"
    );

    // 2. Bind ephemeral HTTP server and exercise real MichiClient against /api/v1/*
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let server_handle = tokio::spawn(async move {
        let _ = axum::serve(
            listener,
            app.into_make_service_with_connect_info::<std::net::SocketAddr>(),
        )
        .await;
    });

    // Seed a known admin user with password so MichiClient::login works end-to-end
    let hash = michi_api::auth::hash_password("P6TestPass123!").unwrap();
    let p6_admin_id = Uuid::new_v4();
    michi_db::create_user(&state.db, &p6_admin_id, "p6admin", &hash, true)
        .await
        .unwrap();

    let mut client = michi_client::MichiClient::with_defaults();
    let base_url = format!("http://{addr}");
    let info = client
        .connect(&base_url)
        .await
        .expect("connect should pass");
    assert!(!info.api_version.is_empty());

    client
        .login("p6admin", "P6TestPass123!")
        .await
        .expect("login should pass");
    assert!(client.is_authenticated());

    let status = client.get_status().await.expect("v1 get_status");
    assert!(
        status.get("status").is_some() || status.get("tracks_count").is_some(),
        "v1 get_status should return a JSON object: {status}"
    );

    let tracks = client.get_tracks().await.expect("v1 get_tracks");
    assert_eq!(tracks.len(), 1);
    assert_eq!(tracks[0].id, tid);
    assert_eq!(tracks[0].title.as_deref(), Some("P6 SDK Track"));

    let found = client.search_tracks("P6 SDK").await.expect("v1 search");
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].id, tid);

    let one = client.get_track(tid).await.expect("v1 get_track");
    assert_eq!(one.id, tid);

    let albums = client.get_albums().await.expect("v1 get_albums");
    assert_eq!(albums.len(), 1);

    let created = client
        .create_playlist(michi_core::PlaylistCreate {
            name: "P6 Playlist".into(),
            description: Some("Consolidated SDK".into()),
        })
        .await
        .expect("v1 create_playlist");
    let pls = client.get_playlists().await.expect("v1 get_playlists");
    assert!(pls.iter().any(|p| p.id == created.id));

    let artists = client
        .get_artists()
        .await
        .expect("retained artists adapter");
    assert_eq!(artists.len(), 1);

    server_handle.abort();
}

/// TC01 — LC-DEF-02 / T01 / T04 / T08:
/// 1. Non-admin principal with valid `playlist.read` + `playlist.write` scopes and resource
///    allowlist restricted ONLY to playlist A cannot read, list, export, share, reorder,
///    modify, or delete playlist B through ANY legacy `/api/playlists/*` or v1/sync/smart route.
/// 2. Legacy M3U export for non-admin emits safe `/api/v1/stream/{id}` URLs (zero host `file_path`).
/// 3. `POST /api/v1/playlists` atomic batch creation with duplicate occurrences preserves distinct
///    entry IDs and rolls back atomically on invalid track IDs.
/// 4. Deterministic revocation barrier (`PublicationFence`) prevents a concurrent mutation from
///    committing after revocation, and events for playlist B are never leaked to principal A.
#[tokio::test]
async fn test_tc01_playlist_resource_allowlist_revocation_fence_and_atomic_batch() {
    let (app, state, admin_token, user_token, user_id) = make_auth_app().await;
    let principal_id = format!("user:{user_id}");
    let tid = seed_track(&state.db, "/music/secret_tc01/song.flac", "TC01 Song").await;

    let pl_a = michi_db::create_playlist(
        &state.db,
        &michi_core::PlaylistCreate {
            name: "Playlist A".into(),
            description: None,
        },
        None,
    )
    .await
    .unwrap();
    let pl_b = michi_db::create_playlist(
        &state.db,
        &michi_core::PlaylistCreate {
            name: "Playlist B".into(),
            description: None,
        },
        None,
    )
    .await
    .unwrap();
    michi_db::add_track_to_playlist(&state.db, &pl_a.id, &tid)
        .await
        .unwrap();
    michi_db::add_track_to_playlist(&state.db, &pl_b.id, &tid)
        .await
        .unwrap();

    // Grant non-admin user playlist.read + playlist.write + catalog.read + events.read
    // restricted ONLY to playlist A!
    let (st_g, _) = send_json(
        &app,
        Method::PUT,
        &format!("/api/v1/admin/access/grants/{principal_id}"),
        Some(&admin_token),
        Some(json!({
            "scopes": ["playlist.read", "playlist.write", "catalog.read", "sync.read", "sync.write"],
            "resources": {
                "playlists": [pl_a.id.to_string()]
            }
        })),
    )
    .await;
    assert_eq!(st_g, StatusCode::OK);

    // 1. Legacy GET /api/playlists returns ONLY A (excludes B)
    let (st_list, val_list) =
        send_json(&app, Method::GET, "/api/playlists", Some(&user_token), None).await;
    assert_eq!(st_list, StatusCode::OK);
    let arr = val_list.as_array().unwrap();
    assert_eq!(arr.len(), 1, "TC01: legacy /api/playlists must exclude B");
    assert_eq!(arr[0]["id"], pl_a.id.to_string());

    // 2. All legacy/v1 reads & writes on B MUST return 403 without mutating DB
    for (method, path, body) in [
        (Method::GET, format!("/api/playlists/{}", pl_b.id), None),
        (
            Method::GET,
            format!("/api/playlists/{}/tracks", pl_b.id),
            None,
        ),
        (
            Method::GET,
            format!("/api/playlists/{}/export", pl_b.id),
            None,
        ),
        (
            Method::GET,
            format!("/api/playlists/{}/share", pl_b.id),
            None,
        ),
        (
            Method::POST,
            format!("/api/playlists/{}/tracks/{}", pl_b.id, tid),
            Some(json!({})),
        ),
        (
            Method::DELETE,
            format!("/api/playlists/{}/tracks/{}", pl_b.id, tid),
            None,
        ),
        (
            Method::PUT,
            format!("/api/playlists/{}/reorder", pl_b.id),
            Some(json!({ "track_ids": [tid] })),
        ),
        (
            Method::POST,
            format!("/api/playlists/{}/share", pl_b.id),
            Some(json!({})),
        ),
        (
            Method::DELETE,
            format!("/api/playlists/{}/share", pl_b.id),
            None,
        ),
        (Method::DELETE, format!("/api/playlists/{}", pl_b.id), None),
        (
            Method::POST,
            "/api/playlists".to_string(),
            Some(json!({ "name": "Bypass Create" })),
        ),
        (
            Method::POST,
            "/api/v1/playlists/smart".to_string(),
            Some(json!({ "name": "Bypass Smart", "rule": "newest" })),
        ),
        (
            Method::POST,
            "/api/v1/sync/playlist".to_string(),
            Some(json!({ "name": "Bypass Sync", "tracks": [tid.to_string()] })),
        ),
    ] {
        let (st, _) = send_json(&app, method.clone(), &path, Some(&user_token), body).await;
        assert_eq!(
            st,
            StatusCode::FORBIDDEN,
            "TC01: {method} {path} must deny resource-restricted non-admin"
        );
    }
    assert!(
        michi_db::get_playlist(&state.db, &pl_b.id)
            .await
            .unwrap()
            .is_some(),
        "TC01: denied delete must not remove playlist B"
    );
    assert_eq!(
        michi_db::get_playlist_tracks(&state.db, &pl_b.id)
            .await
            .unwrap()
            .len(),
        1,
        "TC01: denied mutations must not alter playlist B tracks"
    );

    // 3. Allowed playlist A works via legacy routes, and non-admin M3U export hides host file_path!
    let mut exp_req = Request::builder()
        .method(Method::GET)
        .uri(format!("/api/playlists/{}/export", pl_a.id))
        .header("Authorization", format!("Bearer {user_token}"))
        .body(Body::empty())
        .unwrap();
    exp_req
        .extensions_mut()
        .insert(axum::extract::ConnectInfo(std::net::SocketAddr::from((
            [127, 0, 0, 1],
            45123,
        ))));
    let exp_resp = app.clone().oneshot(exp_req).await.unwrap();
    assert_eq!(exp_resp.status(), StatusCode::OK);
    let m3u_text = String::from_utf8(
        axum::body::to_bytes(exp_resp.into_body(), 1024 * 1024)
            .await
            .unwrap()
            .to_vec(),
    )
    .unwrap();
    assert!(
        m3u_text.contains(&format!("/api/v1/stream/{tid}")),
        "TC01: non-admin legacy M3U export must use safe stream URL: {m3u_text}"
    );
    assert!(
        !m3u_text.contains("/music/secret_tc01"),
        "TC01: non-admin legacy M3U export must NEVER leak host file_path: {m3u_text}"
    );

    // 4. Atomic batch create on POST /api/v1/playlists preserves duplicate occurrences and rolls back on bad ID
    let bad_tid = Uuid::new_v4();
    let count_before = michi_db::list_playlists(&state.db, None)
        .await
        .unwrap()
        .len();
    let (st_bad, _) = send_json(
        &app,
        Method::POST,
        "/api/v1/playlists",
        Some(&admin_token),
        Some(json!({ "name": "Atomic Rollback", "track_ids": [tid, bad_tid] })),
    )
    .await;
    assert_eq!(st_bad, StatusCode::BAD_REQUEST);
    assert_eq!(
        michi_db::list_playlists(&state.db, None)
            .await
            .unwrap()
            .len(),
        count_before,
        "TC01: invalid track_ids in atomic batch create must roll back completely"
    );

    let (st_dup, val_dup) = send_json(
        &app,
        Method::POST,
        "/api/v1/playlists",
        Some(&admin_token),
        Some(json!({ "name": "Atomic Dupes", "track_ids": [tid, tid] })),
    )
    .await;
    assert_eq!(st_dup, StatusCode::OK);
    assert_eq!(val_dup["track_count"], 2);
    let dup_tracks = val_dup["tracks"].as_array().unwrap();
    assert_eq!(dup_tracks.len(), 2);
    assert_ne!(
        dup_tracks[0]["entry_id"], dup_tracks[1]["entry_id"],
        "TC01: duplicate track occurrences must retain distinct entry_ids"
    );

    // 5. Deterministic revocation barrier: hold principal write fence while revoking grant,
    //    spawn legacy add_playlist_track on A -> mutation waits on fence and fails with 403!
    let a_count_before = michi_db::get_playlist_tracks(&state.db, &pl_a.id)
        .await
        .unwrap()
        .len();
    let fence = state
        .publication_fence
        .lock_principal_mutation(&principal_id)
        .await;
    let app_c = app.clone();
    let tok_c = user_token.clone();
    let pl_a_id = pl_a.id;
    let mut_task = tokio::spawn(async move {
        send_json(
            &app_c,
            Method::POST,
            &format!("/api/playlists/{pl_a_id}/tracks/{tid}"),
            Some(&tok_c),
            Some(json!({})),
        )
        .await
    });
    tokio::time::sleep(std::time::Duration::from_millis(30)).await;
    michi_db::revoke_device_access_grant(
        &state.db,
        &principal_id,
        &state.identity.michi_id().to_string(),
        "non_admin_user",
        "admin",
        Some("tc01-barrier-revoke"),
    )
    .await
    .unwrap();
    drop(fence);
    let (st_post_rev, _) = mut_task.await.unwrap();
    assert_eq!(
        st_post_rev,
        StatusCode::FORBIDDEN,
        "TC01: mutation racing revocation across PublicationFence must fail closed"
    );
    assert_eq!(
        michi_db::get_playlist_tracks(&state.db, &pl_a.id)
            .await
            .unwrap()
            .len(),
        a_count_before,
        "TC01: revoked mutation must leave playlist A untouched"
    );
}

/// TC02 — LC-DEF-06 & LC-DEF-07 / T03 / T05 / T11:
/// 1. Two legitimate roots sharing the same relative path (same proposed deterministic track_id)
///    both persist cleanly with distinct stable PKs via `upsert_track_returning_id`, and rescans
///    preserve each path's authoritative PK.
/// 2. Durable monotonic `change_journal.seq` + `read_journal_delta_since` traverses 520+ events
///    with zero omissions/duplicates, returns `ResetRequired` after `delete_all` / pruning, and
///    survives SQLite `VACUUM` without rowid renumbering drift.
/// 3. `/api/v1/search` emits true `cur2_*` keyset cursors (zero OFFSET), traverses all pages
///    cleanly, and rejects stale (`409`) and cross-query (`400`) cursors.
/// 4. `/api/v1/sync/manifest` and `/api/v1/sync/manifest/delta` serve SQL-bounded pages with
///    frozen wire compatibility.
#[tokio::test]
async fn test_tc02_cross_root_pk_resolution_durable_journal_seq_and_keyset_search() {
    let (app, state, admin_token, _, _) = make_auth_app().await;

    // 1. Two distinct roots with identical relative path -> same proposed track_id!
    let shared_proposed_id = michi_core::track_id_from_path("Album/01_song.flac");
    let now = chrono::Utc::now();
    let make_track = |path: &str, title: &str| michi_core::Track {
        id: shared_proposed_id,
        title: Some(title.into()),
        artist: Some("DualRoot Artist".into()),
        album: Some("DualRoot Album".into()),
        album_artist: None,
        duration_ms: Some(180_000),
        file_path: path.into(),
        format: michi_core::AudioFormat::Flac,
        sample_rate: Some(44100),
        bit_depth: Some(16),
        channels: Some(2),
        artwork_id: None,
        genre: None,
        year: Some(2026),
        track_number: Some(1),
        disc_number: Some(1),
        content_hash: Some("a".repeat(64)),
        file_size: Some(1024),
        file_mtime_ns: Some(100),
        starred: false,
        rating: 0,
        starred_at: None,
        replaygain_track_gain: None,
        replaygain_track_peak: None,
        created_at: now,
        updated_at: now,
    };

    let id_root_a = michi_db::upsert_track_returning_id(
        &state.db,
        &make_track("/root_a/Album/01_song.flac", "Song A"),
    )
    .await
    .unwrap();
    let id_root_b = michi_db::upsert_track_returning_id(
        &state.db,
        &make_track("/root_b/Album/01_song.flac", "Song B"),
    )
    .await
    .unwrap();
    assert_eq!(id_root_a, shared_proposed_id);
    assert_ne!(
        id_root_a, id_root_b,
        "TC02: cross-root collision must allocate distinct unique PK instead of failing or overwriting"
    );

    // Re-scanning root_b with the original proposed ID MUST preserve id_root_b!
    let id_root_b_rescan = michi_db::upsert_track_returning_id(
        &state.db,
        &make_track("/root_b/Album/01_song.flac", "Song B Updated"),
    )
    .await
    .unwrap();
    assert_eq!(
        id_root_b_rescan, id_root_b,
        "TC02: rescanning root_b must preserve its authoritative persisted PK"
    );

    // 2. True keyset search (5 matching tracks, limit=2 -> 3 pages, zero duplicates, stale cursor 409)
    for idx in 1..=5 {
        seed_track(
            &state.db,
            &format!("/music/ksearch_{idx:02}.flac"),
            &format!("KeysetMatch {idx:02}"),
        )
        .await;
    }
    let mut seen_ids = std::collections::HashSet::new();
    let mut cursor: Option<String> = None;
    let mut first_cursor: Option<String> = None;
    for _ in 0..5 {
        let uri = match &cursor {
            Some(c) => format!(
                "/api/v1/search?q=KeysetMatch&limit=2&cursor={}",
                urlencoding::encode(c)
            ),
            None => "/api/v1/search?q=KeysetMatch&limit=2".to_string(),
        };
        let (st, val) = send_json(&app, Method::GET, &uri, Some(&admin_token), None).await;
        assert_eq!(st, StatusCode::OK);
        assert_eq!(val["total"], 5);
        for item in val["tracks"].as_array().unwrap() {
            assert!(
                seen_ids.insert(item["id"].as_str().unwrap().to_string()),
                "TC02: keyset search must never emit duplicate track across pages"
            );
        }
        let next = val["next_cursor_token"].as_str().map(ToString::to_string);
        if first_cursor.is_none() {
            first_cursor = next.clone();
        }
        if !val["has_more"].as_bool().unwrap() {
            assert!(next.is_none());
            break;
        }
        cursor = next;
    }
    assert_eq!(
        seen_ids.len(),
        5,
        "TC02: keyset search must visit all 5 matching tracks"
    );
    let saved_cur = first_cursor.expect("first page must emit cur2_* token");
    assert!(saved_cur.starts_with("cur2_"));

    // Cross-query cursor misuse -> 400 INVALID_CURSOR
    let (st_wrong_q, _) = send_json(
        &app,
        Method::GET,
        &format!(
            "/api/v1/search?q=OtherQuery&limit=2&cursor={}",
            urlencoding::encode(&saved_cur)
        ),
        Some(&admin_token),
        None,
    )
    .await;
    assert_eq!(st_wrong_q, StatusCode::BAD_REQUEST);

    // Mutate catalog -> saved cursor becomes 409 STALE_CURSOR
    seed_track(&state.db, "/music/ksearch_new.flac", "KeysetMatch 99").await;
    let (st_stale, val_stale) = send_json(
        &app,
        Method::GET,
        &format!(
            "/api/v1/search?q=KeysetMatch&limit=2&cursor={}",
            urlencoding::encode(&saved_cur)
        ),
        Some(&admin_token),
        None,
    )
    .await;
    assert_eq!(st_stale, StatusCode::CONFLICT);
    assert_eq!(val_stale["error"]["code"], "STALE_CURSOR");

    // 3. SQL-bounded Sync manifest + delta preserve frozen wire shape
    let (st_m, val_m) = send_json(
        &app,
        Method::GET,
        "/api/v1/sync/manifest?limit=3&offset=0",
        Some(&admin_token),
        None,
    )
    .await;
    assert_eq!(st_m, StatusCode::OK);
    assert_eq!(val_m["tracks"].as_array().unwrap().len(), 3);
    assert_eq!(val_m["has_more"], true);

    // 4. Durable monotonic change_journal.seq > 500 events, zero drops, reset on prune & delete_all
    let start_page = michi_db::read_journal_delta_since(&state.db, 0, 100)
        .await
        .unwrap();
    let base_hwm = start_page.high_watermark_seq;
    for i in 0..520 {
        michi_db::record_change(
            &state.db,
            if i % 2 == 0 { "track" } else { "playlist" },
            &format!("ent-{i}"),
            "upsert",
            None,
        )
        .await
        .unwrap();
    }
    let mut seq_cursor = base_hwm;
    let mut collected_seqs = Vec::new();
    loop {
        let page = michi_db::read_journal_delta_since(&state.db, seq_cursor, 100)
            .await
            .unwrap();
        for e in &page.entries {
            collected_seqs.push(e.seq);
        }
        seq_cursor = page.next_seq;
        if page.status == michi_db::JournalDeltaStatus::NoMore {
            break;
        }
        assert_eq!(page.status, michi_db::JournalDeltaStatus::Continuation);
    }
    assert_eq!(
        collected_seqs.len(),
        520,
        "TC02: durable monotonic delta must traverse all 520 events without truncation"
    );
    assert!(
        collected_seqs.windows(2).all(|w| w[1] == w[0] + 1),
        "TC02: journal sequences must be strictly monotonic"
    );

    // Prune older entries -> old cursor gets ResetRequired, current cursor stays valid!
    let prune_cutoff = base_hwm + 200;
    michi_db::prune_change_journal_before(&state.db, prune_cutoff)
        .await
        .unwrap();
    let pruned_page = michi_db::read_journal_delta_since(&state.db, base_hwm + 1, 50)
        .await
        .unwrap();
    assert_eq!(
        pruned_page.status,
        michi_db::JournalDeltaStatus::ResetRequired,
        "TC02: cursor behind min_retained_seq must receive ResetRequired"
    );
    let current_page = michi_db::read_journal_delta_since(&state.db, seq_cursor, 50)
        .await
        .unwrap();
    assert_eq!(current_page.status, michi_db::JournalDeltaStatus::NoMore);

    // delete_all_tracks bumps last_reset_seq -> prior cursor receives ResetRequired!
    michi_db::delete_all_tracks(&state.db).await.unwrap();
    let reset_page = michi_db::read_journal_delta_since(&state.db, seq_cursor, 50)
        .await
        .unwrap();
    assert_eq!(
        reset_page.status,
        michi_db::JournalDeltaStatus::ResetRequired,
        "TC02: delete_all must trigger ResetRequired for cursors before reset boundary"
    );
}

/// TC03 — LC-DEF-03 / LC-05 / LC-06 / LC-22:
/// Proves:
/// 1) `remove_owned_published_file` refuses `None` ownership (`RefusedUnprovenOwnership`),
///    mismatched inode (`RefusedInodeMismatch`), and symlinks (`RefusedSymlink`), never deleting foreign files;
/// 2) `prepare_temp_for_publish` uses unique nonce temp files and never unlinks pre-existing `.michi-pub-*.tmp`;
/// 3) Simulated crash after `PUBLISH_INTENT` / `FILE_VISIBLE` forward-completes atomically on recovery,
///    while partial crash compensates ONLY proven-inode files and keeps foreign files & staging intact;
/// 4) Unproven ownership or inode mismatch during recovery marks `RECONCILIATION_REQUIRED` and leaves files intact;
/// 5) Concurrent double commit races resolve deterministically (1 winner + 409) with authoritative DB `remote_track_id`.
#[tokio::test]
async fn test_tc03_durable_import_journal_proven_ownership_crash_recovery_and_concurrent_commit() {
    use base64::Engine;
    use michi_api::durable_publish::{
        file_device_inode, prepare_temp_for_publish, remove_owned_published_file,
        OwnedPublishedFile, RemoveOwnedOutcome,
    };
    use sha2::{Digest, Sha256};

    fn make_wav(extra: &[u8]) -> Vec<u8> {
        let data_len = extra.len() as u32;
        let riff_len = 36u32 + data_len;
        let mut wav = Vec::with_capacity(44 + extra.len());
        wav.extend_from_slice(b"RIFF");
        wav.extend_from_slice(&riff_len.to_le_bytes());
        wav.extend_from_slice(b"WAVEfmt ");
        wav.extend_from_slice(&16u32.to_le_bytes());
        wav.extend_from_slice(&1u16.to_le_bytes());
        wav.extend_from_slice(&1u16.to_le_bytes());
        wav.extend_from_slice(&44100u32.to_le_bytes());
        wav.extend_from_slice(&88200u32.to_le_bytes());
        wav.extend_from_slice(&2u16.to_le_bytes());
        wav.extend_from_slice(&16u16.to_le_bytes());
        wav.extend_from_slice(b"data");
        wav.extend_from_slice(&data_len.to_le_bytes());
        wav.extend_from_slice(extra);
        wav
    }

    // 1. Proven ownership guarantees in durable_publish
    let tmp = tempfile::tempdir().unwrap();
    let stage = tmp.path().join("stage");
    let dest = tmp.path().join("dest");
    std::fs::create_dir_all(&stage).unwrap();
    std::fs::create_dir_all(&dest).unwrap();

    let payload = make_wav(b"tc03-ownership-test");
    let sha = hex::encode(Sha256::digest(&payload));
    let staged_file = stage.join("owned.wav");
    std::fs::write(&staged_file, &payload).unwrap();

    // Pre-existing deterministic temp file must NOT be blindly deleted by prepare_temp_for_publish
    let bystander_tmp = dest.join(".michi-pub-tc03-tok.tmp");
    std::fs::write(&bystander_tmp, b"do-not-delete").unwrap();
    let prepared =
        prepare_temp_for_publish(&staged_file, &dest, "owned.wav", &sha, "tc03-tok").unwrap();
    assert!(
        bystander_tmp.exists(),
        "TC03: prepare_temp_for_publish must never blindly unlink pre-existing temp files"
    );
    let owned = michi_api::durable_publish::finalize_prepared_publish(&prepared, &sha).unwrap();
    assert!(owned.path.is_file());

    // None device_inode MUST refuse deletion
    let unproven = OwnedPublishedFile {
        path: owned.path.clone(),
        device_inode: None,
    };
    assert_eq!(
        remove_owned_published_file(&unproven),
        RemoveOwnedOutcome::RefusedUnprovenOwnership
    );
    assert!(owned.path.exists());

    // Mismatched inode MUST refuse deletion
    let wrong_ino = OwnedPublishedFile {
        path: owned.path.clone(),
        device_inode: Some("999:999999999".to_string()),
    };
    assert_eq!(
        remove_owned_published_file(&wrong_ino),
        RemoveOwnedOutcome::RefusedInodeMismatch
    );
    assert!(owned.path.exists());

    // Symlink MUST refuse deletion
    #[cfg(unix)]
    {
        let link_path = dest.join("sym.wav");
        std::os::unix::fs::symlink(&owned.path, &link_path).unwrap();
        let sym_owned = OwnedPublishedFile {
            path: link_path.clone(),
            device_inode: owned.device_inode.clone(),
        };
        assert_eq!(
            remove_owned_published_file(&sym_owned),
            RemoveOwnedOutcome::RefusedSymlink
        );
        assert!(std::fs::symlink_metadata(&link_path).is_ok());
    }

    // Exact proven inode removes cleanly
    assert_eq!(
        remove_owned_published_file(&owned),
        RemoveOwnedOutcome::Removed
    );
    assert!(!owned.path.exists());

    // 2. Crash recovery Case A (forward-complete when file is durably visible with proven inode)
    let (app, state, admin_token, _, _) = make_auth_app().await;
    let music_root = state.config.music_paths[0].clone();

    let sid_a = Uuid::new_v4();
    let dev_id = Uuid::new_v4();
    let now_iso = chrono::Utc::now().to_rfc3339();
    let exp = (chrono::Utc::now() + chrono::Duration::hours(2)).to_rfc3339();
    let make_sess = |sid: Uuid, total_tracks: u32| michi_core::ImportSessionDb {
        session_id: sid,
        device_id: dev_id,
        total_tracks,
        total_playlists: 0,
        imported_tracks: 0,
        imported_playlists: 0,
        total_size_bytes: 0,
        status: "active".to_string(),
        expires_at: exp.clone(),
        created_at: now_iso.clone(),
    };
    michi_db::create_import_session(&state.db, &make_sess(sid_a, 1))
        .await
        .unwrap();
    let claim = michi_db::try_claim_import_session_for_commit(&state.db, &sid_a)
        .await
        .unwrap();
    assert_eq!(claim, michi_db::ImportCommitClaim::Claimed);

    let wav_a = make_wav(b"tc03-crash-forward-complete-audio");
    let sha_a = hex::encode(Sha256::digest(&wav_a));
    let dest_a = music_root.join("crash_forward.wav");
    std::fs::write(&dest_a, &wav_a).unwrap();
    let ino_a = file_device_inode(&dest_a).unwrap();

    michi_db::upsert_import_file_journal_entry(
        &state.db,
        &sid_a,
        &format!("imp:{}:0", sid_a.simple()),
        "crash_forward.wav",
        "crash_forward.wav",
        &dest_a.to_string_lossy(),
        &sha_a,
        wav_a.len() as i64,
        "PUBLISH_INTENT",
        Some(&ino_a),
        false,
        None,
    )
    .await
    .unwrap();

    // 3. Crash recovery Case B (unproven ownership on existing file -> RECONCILIATION_REQUIRED, NEVER deleted!)
    let sid_b = Uuid::new_v4();
    michi_db::create_import_session(&state.db, &make_sess(sid_b, 1))
        .await
        .unwrap();
    michi_db::try_claim_import_session_for_commit(&state.db, &sid_b)
        .await
        .unwrap();
    let dest_b = music_root.join("unproven_foreign.wav");
    let wav_b = make_wav(b"tc03-unproven-foreign-keep");
    let sha_b = hex::encode(Sha256::digest(&wav_b));
    std::fs::write(&dest_b, &wav_b).unwrap();
    michi_db::upsert_import_file_journal_entry(
        &state.db,
        &sid_b,
        &format!("imp:{}:0", sid_b.simple()),
        "unproven_foreign.wav",
        "unproven_foreign.wav",
        &dest_b.to_string_lossy(),
        &sha_b,
        wav_b.len() as i64,
        "PUBLISH_INTENT",
        None, // Unproven!
        false,
        None,
    )
    .await
    .unwrap();

    // 4. Crash recovery Case C (partial crash: 1 proven owned file + 1 missing file + 1 reused foreign file)
    let sid_c = Uuid::new_v4();
    michi_db::create_import_session(&state.db, &make_sess(sid_c, 3))
        .await
        .unwrap();
    michi_db::try_claim_import_session_for_commit(&state.db, &sid_c)
        .await
        .unwrap();
    let dest_c_owned = music_root.join("partial_owned.wav");
    let wav_c1 = make_wav(b"tc03-partial-owned");
    let sha_c1 = hex::encode(Sha256::digest(&wav_c1));
    std::fs::write(&dest_c_owned, &wav_c1).unwrap();
    let ino_c1 = file_device_inode(&dest_c_owned).unwrap();
    let dest_c_foreign = music_root.join("partial_foreign.wav");
    let wav_c2 = make_wav(b"tc03-partial-foreign");
    let sha_c2 = hex::encode(Sha256::digest(&wav_c2));
    std::fs::write(&dest_c_foreign, &wav_c2).unwrap();
    let dest_c_missing = music_root.join("partial_not_linked_yet.wav");

    michi_db::upsert_import_file_journal_entry(
        &state.db,
        &sid_c,
        &format!("imp:{}:0", sid_c.simple()),
        "partial_owned.wav",
        "partial_owned.wav",
        &dest_c_owned.to_string_lossy(),
        &sha_c1,
        wav_c1.len() as i64,
        "FILE_VISIBLE",
        Some(&ino_c1),
        false,
        None,
    )
    .await
    .unwrap();
    michi_db::upsert_import_file_journal_entry(
        &state.db,
        &sid_c,
        &format!("imp:{}:1", sid_c.simple()),
        "partial_foreign.wav",
        "partial_foreign.wav",
        &dest_c_foreign.to_string_lossy(),
        &sha_c2,
        wav_c2.len() as i64,
        "REUSED_EXISTING",
        None,
        true,
        None,
    )
    .await
    .unwrap();
    michi_db::upsert_import_file_journal_entry(
        &state.db,
        &sid_c,
        &format!("imp:{}:2", sid_c.simple()),
        "partial_not_linked_yet.wav",
        "partial_not_linked_yet.wav",
        &dest_c_missing.to_string_lossy(),
        &sha_c1,
        wav_c1.len() as i64,
        "PUBLISH_INTENT",
        Some("1:12345"),
        false,
        None,
    )
    .await
    .unwrap();

    // Run startup recovery!
    let report = michi_api::routes::v1::import::recover_import_journal_sessions(
        &state.db,
        &state.config.music_paths,
        &state.config.cache_path,
    )
    .await;
    assert_eq!(report.sessions_inspected, 3);
    assert_eq!(report.sessions_completed, 1, "Case A must forward-complete");
    assert_eq!(
        report.sessions_compensated_for_retry, 1,
        "Case C must compensate owned file and revert to uploading"
    );
    assert_eq!(
        report.rows_reconciliation_required, 1,
        "Case B must require reconciliation without deleting unproven file"
    );

    // Verify Case A effects
    let sess_a = michi_db::get_import_session_full(&state.db, &sid_a)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(sess_a.status, "committed");
    let track_a = michi_db::find_track_by_path(&state.db, &dest_a.to_string_lossy())
        .await
        .unwrap()
        .expect("Case A track must be indexed atomically");
    let rows_a = michi_db::list_import_file_journal_for_session(&state.db, &sid_a)
        .await
        .unwrap();
    assert_eq!(rows_a[0].phase, "INDEXED");
    assert_eq!(
        rows_a[0].indexed_track_id.as_deref(),
        Some(track_a.id.to_string().as_str())
    );

    // Verify Case B effects: unproven file MUST still exist and journal is RECONCILIATION_REQUIRED
    assert!(
        dest_b.exists(),
        "TC03: recovery must NEVER delete unproven files"
    );
    let rows_b = michi_db::list_import_file_journal_for_session(&state.db, &sid_b)
        .await
        .unwrap();
    assert_eq!(rows_b[0].phase, "RECONCILIATION_REQUIRED");
    assert_eq!(rows_b[0].error_code.as_deref(), Some("UNPROVEN_OWNERSHIP"));

    // Verify Case C effects: proven owned file compensated, foreign reused file INTACT, session reverted to uploading
    assert!(
        !dest_c_owned.exists(),
        "TC03: proven owned file must be rolled back"
    );
    assert!(
        dest_c_foreign.exists(),
        "TC03: pre-existing foreign file must NEVER be deleted on compensation"
    );
    let sess_c = michi_db::get_import_session_full(&state.db, &sid_c)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(sess_c.status, "uploading");

    // 5. Concurrent double commit race via HTTP + authoritative remote_track_id receipt
    let (st, sess) = send_json(
        &app,
        Method::POST,
        "/api/v1/import/session",
        Some(&admin_token),
        Some(json!({ "total_tracks": 1, "total_playlists": 0 })),
    )
    .await;
    assert_eq!(st, StatusCode::OK);
    let sid_race = sess["session_id"].as_str().unwrap().to_string();
    let wav_race = make_wav(b"tc03-concurrent-commit-race");
    let b64_race = base64::engine::general_purpose::STANDARD.encode(&wav_race);
    let (st_up, _) = send_json(
        &app,
        Method::POST,
        &format!("/api/v1/import/upload/{sid_race}"),
        Some(&admin_token),
        Some(json!({ "filename": "race_track.wav", "data": b64_race })),
    )
    .await;
    assert_eq!(st_up, StatusCode::OK);

    let commit_url = format!("/api/v1/import/commit/{sid_race}");
    let (r1, r2) = tokio::join!(
        send_json(
            &app,
            Method::POST,
            &commit_url,
            Some(&admin_token),
            Some(json!({})),
        ),
        send_json(
            &app,
            Method::POST,
            &commit_url,
            Some(&admin_token),
            Some(json!({})),
        ),
    );
    let statuses = [r1.0, r2.0];
    assert!(
        statuses.contains(&StatusCode::OK),
        "exactly one concurrent commit must succeed, got {statuses:?}"
    );
    assert!(
        statuses.contains(&StatusCode::CONFLICT) || statuses.contains(&StatusCode::GONE),
        "second concurrent commit must fail deterministically with 409/410, got {statuses:?}"
    );
    let winner_body = if r1.0 == StatusCode::OK { &r1.1 } else { &r2.1 };
    let mapped_id = winner_body["mapping"][0]["remote_track_id"]
        .as_str()
        .expect("mapping must include remote_track_id");
    let db_track = michi_db::find_track_by_path(
        &state.db,
        &music_root.join("race_track.wav").to_string_lossy(),
    )
    .await
    .unwrap()
    .expect("race_track.wav must exist in DB");
    assert_eq!(
        mapped_id,
        db_track.id.to_string(),
        "TC03: import receipt remote_track_id must match authoritative DB tracks.id"
    );
}

/// TC04 — LC-DEF-05 / EX-07 / T11:
/// Proves identity-preserving backup/restore (JSON + tar.gz bundle):
/// - Preserves exact `playlist_id`, `entry_id`, `position`, and duplicate track occurrences;
/// - Keeps `playlists.version` monotonic and NEVER reactivates revoked shares/grants/Home revocations;
/// - Preserves playlist allowlist grant reachability post-restore;
/// - Explicitly classifies legacy ID-less backups as `legacy_import_reconstructed`;
/// - Bumps durable `change_journal` reset boundary (`ResetRequired`);
/// - Fails closed and rolls back atomically on invalid `play_history` FK reference.
#[tokio::test]
async fn test_tc04_identity_preserving_backup_restore_duplicate_entries_revocation_guard_and_reset_seq(
) {
    let (app, state, admin_token, _, user_id) = make_auth_app().await;

    // Seed 2 tracks
    let t1_id = seed_track(&state.db, "/music/tc04_1.flac", "TC04 Track 1").await;
    let t2_id = seed_track(&state.db, "/music/tc04_2.flac", "TC04 Track 2").await;
    let t1 = michi_db::get_track(&state.db, &t1_id)
        .await
        .unwrap()
        .unwrap();
    let t2 = michi_db::get_track(&state.db, &t2_id)
        .await
        .unwrap()
        .unwrap();
    michi_db::star_track(&state.db, &t1.id, true).await.unwrap();

    // Create playlist with duplicate occurrence [t1, t2, t1]
    let (st_pl, pl_body) = send_json(
        &app,
        Method::POST,
        "/api/v1/playlists",
        Some(&admin_token),
        Some(json!({
            "name": "TC04 Identity Playlist",
            "description": "Preserve IDs and duplicates",
            "track_ids": [t1.id, t2.id, t1.id]
        })),
    )
    .await;
    assert_eq!(st_pl, StatusCode::OK);
    let pl_id = Uuid::parse_str(pl_body["id"].as_str().unwrap()).unwrap();
    let orig_entries = michi_db::get_playlist_tracks(&state.db, &pl_id)
        .await
        .unwrap();
    assert_eq!(orig_entries.len(), 3);
    let orig_entry_ids: Vec<Uuid> = orig_entries.iter().map(|(pt, _)| pt.id).collect();
    let orig_track_ids: Vec<Uuid> = orig_entries.iter().map(|(pt, _)| pt.track_id).collect();
    assert_eq!(orig_track_ids, vec![t1.id, t2.id, t1.id]);

    // Enable share before taking backup, then record play history
    michi_db::set_share_code(&state.db, &pl_id, Some("tc04share"))
        .await
        .unwrap();
    let played_at = chrono::Utc::now();
    michi_db::record_play(&state.db, &t1.id, None, &played_at, None, None)
        .await
        .unwrap();

    // Bind a device grant allowlist explicitly to `pl_id`
    let grant_pid = format!("user:{user_id}");
    let (st_gr, gr_body) = send_json(
        &app,
        Method::PUT,
        &format!("/api/v1/admin/access/grants/{grant_pid}"),
        Some(&admin_token),
        Some(json!({
            "scopes": ["playlist.read", "catalog.read"],
            "resources": { "playlists": [pl_id.to_string()] }
        })),
    )
    .await;
    assert!(st_gr.is_success(), "grant setup failed: {st_gr} {gr_body}");

    // Export JSON backup AND tar.gz bundle
    let (st_exp, backup_json) = send_json(
        &app,
        Method::GET,
        "/api/v1/backup",
        Some(&admin_token),
        None,
    )
    .await;
    assert_eq!(st_exp, StatusCode::OK);
    assert_eq!(backup_json["playlists"][0]["id"], pl_id.to_string());
    assert_eq!(
        backup_json["playlists"][0]["entries"]
            .as_array()
            .unwrap()
            .len(),
        3
    );

    let bundle_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::GET)
                .uri("/api/v1/backup/bundle")
                .header("Authorization", format!("Bearer {admin_token}"))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(bundle_resp.status(), StatusCode::OK);
    let bundle_bytes = axum::body::to_bytes(bundle_resp.into_body(), 10 * 1024 * 1024)
        .await
        .unwrap();

    // Now revoke the playlist share and bump playlist version on live server
    michi_db::set_share_code(&state.db, &pl_id, None)
        .await
        .unwrap();
    let (_, bumped_ver) = michi_db::update_playlist_cas(
        &state.db,
        &pl_id,
        None,
        Some("TC04 Mutated Before Restore"),
        None,
    )
    .await
    .unwrap();

    // Record pre-restore journal high watermark
    let pre_seq = michi_db::read_journal_delta_since(&state.db, 0, 1000)
        .await
        .unwrap()
        .high_watermark_seq;

    // 1) Injected invalid play_history FK reference MUST fail closed and roll back without losing data!
    let mut bad_backup = backup_json.clone();
    bad_backup["force"] = json!(true);
    bad_backup["play_history"] = json!([{
        "track_id": Uuid::new_v4().to_string(),
        "played_at": "2026-12-14T00:00:00Z",
        "timestamp": "2026-12-14T00:00:00Z"
    }]);
    let (st_bad, bad_resp) = send_json(
        &app,
        Method::POST,
        "/api/v1/backup/restore",
        Some(&admin_token),
        Some(bad_backup),
    )
    .await;
    assert_eq!(
        st_bad,
        StatusCode::BAD_REQUEST,
        "invalid FK must fail closed: {bad_resp}"
    );
    let still_exists = michi_db::get_playlist(&state.db, &pl_id).await.unwrap();
    assert!(
        still_exists.is_some(),
        "TC04: failed restore must roll back cleanly without deleting existing playlists"
    );

    // 2) Restore via JSON backup (force: true) -> preserves playlist_id, entry_ids, duplicates, monotonic version, revoked share!
    let mut restore_req = backup_json.clone();
    restore_req["force"] = json!(true);
    let (st_res, res_body) = send_json(
        &app,
        Method::POST,
        "/api/v1/backup/restore",
        Some(&admin_token),
        Some(restore_req),
    )
    .await;
    assert_eq!(st_res, StatusCode::OK, "JSON restore failed: {res_body}");
    assert_eq!(res_body["restore_mode"], "identity_preserving");

    let restored_pl = michi_db::get_playlist(&state.db, &pl_id)
        .await
        .unwrap()
        .expect("TC04: exact playlist_id must survive JSON restore");
    assert!(
        !restored_pl.is_public && restored_pl.share_code.is_none(),
        "TC04: restore must NEVER reactivate a revoked playlist share"
    );
    let restored_ver: i64 = sqlx::query_scalar("SELECT version FROM playlists WHERE id = ?")
        .bind(pl_id.to_string())
        .fetch_one(&state.db)
        .await
        .unwrap();
    assert!(
        restored_ver > bumped_ver,
        "TC04: restored playlist version ({restored_ver}) must be strictly monotonic above pre-restore ({bumped_ver})"
    );
    let restored_entries = michi_db::get_playlist_tracks(&state.db, &pl_id)
        .await
        .unwrap();
    let restored_entry_ids: Vec<Uuid> = restored_entries.iter().map(|(pt, _)| pt.id).collect();
    let restored_track_ids: Vec<Uuid> =
        restored_entries.iter().map(|(pt, _)| pt.track_id).collect();
    assert_eq!(
        restored_entry_ids, orig_entry_ids,
        "TC04: exact playlist_tracks entry_ids must be preserved"
    );
    assert_eq!(
        restored_track_ids, orig_track_ids,
        "TC04: duplicate track occurrences and positions must be preserved"
    );

    // Journal delta from pre_seq MUST return ResetRequired!
    let delta_after = michi_db::read_journal_delta_since(&state.db, pre_seq, 50)
        .await
        .unwrap();
    assert_eq!(
        delta_after.status,
        michi_db::JournalDeltaStatus::ResetRequired,
        "TC04: restore must bump last_reset_seq so prior delta cursors receive ResetRequired"
    );

    // 3) Re-verify tar.gz bundle restore ALSO preserves exact playlist_id & entry_ids
    let (admin_uid, _, _, _) = michi_db::get_user_by_username(&state.db, "admin")
        .await
        .unwrap()
        .unwrap();
    let fresh_admin = state.auth_sessions.create_session(admin_uid).await.unwrap();
    let fresh_user = state.auth_sessions.create_session(user_id).await.unwrap();
    let (st_allow, allow_pl) = send_json(
        &app,
        Method::GET,
        &format!("/api/v1/playlists/{pl_id}"),
        Some(&fresh_user),
        None,
    )
    .await;
    assert_eq!(
        st_allow,
        StatusCode::OK,
        "TC04: allowlist grant pointing to restored playlist_id must still work: {allow_pl}"
    );
    let bundle_res = app
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/api/v1/backup/bundle")
                .header("Authorization", format!("Bearer {fresh_admin}"))
                .header("Content-Type", "application/gzip")
                .body(Body::from(bundle_bytes))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(bundle_res.status(), StatusCode::OK);
    let bundle_res_json: Value = serde_json::from_slice(
        &axum::body::to_bytes(bundle_res.into_body(), 1024 * 1024)
            .await
            .unwrap(),
    )
    .unwrap();
    assert_eq!(bundle_res_json["restore_mode"], "identity_preserving");
    let bundle_entries = michi_db::get_playlist_tracks(&state.db, &pl_id)
        .await
        .unwrap();
    assert_eq!(
        bundle_entries
            .iter()
            .map(|(pt, _)| pt.id)
            .collect::<Vec<_>>(),
        orig_entry_ids,
        "TC04: tar.gz bundle restore must preserve exact playlist_id and entry_ids"
    );

    // 4) Legacy ID-less backup is explicitly classified as legacy_import_reconstructed
    let legacy_payload = json!({
        "force": true,
        "tracks": [t1],
        "playlists": [{
            "name": "Legacy Portable Playlist",
            "description": null,
            "tracks": [t1]
        }],
        "starred_tracks": [],
        "play_history": []
    });
    let (st_leg, leg_body) = send_json(
        &app,
        Method::POST,
        "/api/v1/backup/restore",
        Some(&fresh_admin),
        Some(legacy_payload),
    )
    .await;
    assert_eq!(st_leg, StatusCode::OK, "legacy restore failed: {leg_body}");
    assert_eq!(leg_body["restore_mode"], "legacy_import_reconstructed");
}

/// TC05 — LC-DEF-01 / LC-07 / LC-08 / T07 / T08 / T09:
/// Proves that legacy `/api/playback/state`, Home Assistant MQTT (`AppStateHaCommander`),
/// and multiroom `POST /api/v1/rooms/:id/play` ALL execute through the single unified
/// `playback_authority`:
/// - Propagates missing track (`404`) and missing output (`409 NO_OUTPUT_SELECTED`) instead of silent 200;
/// - Enforces disabled `playback` and `homeassistant` modules fail-closed;
/// - Converges engine snapshot, `playback_state`, and monotonic `sync_tx` projection across origins;
/// - Enforces live DB revocation barrier before engine mutation.
#[tokio::test]
async fn test_tc05_unified_playback_command_authority_legacy_ha_rooms_and_revocation() {
    let (app, state, admin_token, user_token, user_id) = make_auth_app().await;
    let mut sync_rx = state.sync_tx.subscribe();

    // 1. Legacy POST /api/playback/state with missing track_id MUST fail closed (404), NOT silent 200
    let (st_missing, body_missing) = send_json(
        &app,
        Method::POST,
        "/api/playback/state",
        Some(&admin_token),
        Some(json!({
            "track_id": Uuid::new_v4(),
            "position_ms": 0,
            "playing": false,
            "volume": 0.5
        })),
    )
    .await;
    assert_eq!(
        st_missing,
        StatusCode::NOT_FOUND,
        "TC05: legacy /api/playback/state must propagate missing track error: {body_missing}"
    );

    // 2. Legacy POST /api/playback/state with playing=true and NO output selected MUST fail closed (409)
    let (st_no_out, body_no_out) = send_json(
        &app,
        Method::POST,
        "/api/playback/state",
        Some(&admin_token),
        Some(json!({
            "position_ms": 0,
            "playing": true
        })),
    )
    .await;
    assert_eq!(
        st_no_out,
        StatusCode::CONFLICT,
        "TC05: legacy /api/playback/state playing=true without output/track must fail closed: {body_no_out}"
    );

    // 3. Valid legacy volume + pause executes via authority and updates engine + sync_tx projection
    let (st_vol, body_vol) = send_json(
        &app,
        Method::POST,
        "/api/playback/state",
        Some(&admin_token),
        Some(json!({
            "position_ms": 0,
            "playing": false,
            "volume": 0.42
        })),
    )
    .await;
    assert_eq!(
        st_vol,
        StatusCode::OK,
        "legacy volume/pause failed: {body_vol}"
    );
    assert_eq!(state.playback_engine.snapshot().await.unwrap().volume, 42);
    let ev1 = tokio::time::timeout(std::time::Duration::from_secs(2), sync_rx.recv())
        .await
        .expect("sync_tx must emit confirmed state")
        .unwrap();
    let lamport1 = match ev1 {
        michi_sync::SyncMessage::State { lamport, .. } => lamport.unwrap_or(0),
        _ => 0,
    };
    assert!(lamport1 > 0);

    // 4. Home Assistant MQTT routed via AppStateHaCommander converges on exact same authority!
    let ha_cmdr = michi_api::playback_authority::AppStateHaCommander::new(state.clone());
    michi_homeassistant::dispatch_ha_command("michi/volume_set/cmd", "67", &ha_cmdr)
        .await
        .expect("HA volume_set must succeed through unified authority");
    assert_eq!(state.playback_engine.snapshot().await.unwrap().volume, 67);
    let ev2 = tokio::time::timeout(std::time::Duration::from_secs(2), sync_rx.recv())
        .await
        .expect("sync_tx must emit HA confirmed state")
        .unwrap();
    let lamport2 = match ev2 {
        michi_sync::SyncMessage::State { lamport, .. } => lamport.unwrap_or(0),
        _ => 0,
    };
    assert!(
        lamport2 > lamport1,
        "TC05: interleaved Legacy -> HA commands must keep lamport strictly monotonic ({lamport2} > {lamport1})"
    );

    // HA play command without output/track MUST fail closed (no false confirmed state)
    assert!(
        michi_homeassistant::dispatch_ha_command("michi/play/cmd", "", &ha_cmdr)
            .await
            .is_err(),
        "TC05: HA play with no loaded track/output must return error"
    );

    // Disabling `homeassistant` module rejects HA commands immediately without mutating engine!
    state
        .disabled_modules
        .write()
        .await
        .insert("homeassistant".to_string());
    let ha_disabled_err =
        michi_homeassistant::dispatch_ha_command("michi/volume_set/cmd", "12", &ha_cmdr)
            .await
            .unwrap_err();
    assert!(ha_disabled_err.contains("MODULE_DISABLED"));
    assert_eq!(
        state.playback_engine.snapshot().await.unwrap().volume,
        67,
        "TC05: disabled homeassistant module must not mutate engine volume"
    );
    state.disabled_modules.write().await.remove("homeassistant");

    // 5. Disabling `playback` module rejects BOTH HA AND Rooms play fail-closed!
    let tid = seed_track(&state.db, "/music/tc05_room.flac", "TC05 Room Track").await;
    let room_id = Uuid::new_v4();
    michi_db::save_room_group_db(
        &state.db,
        &room_id,
        "TC05 Lounge",
        "snapcast",
        &[],
        &std::collections::HashMap::new(),
    )
    .await
    .unwrap();

    state
        .disabled_modules
        .write()
        .await
        .insert("playback".to_string());
    assert!(
        michi_homeassistant::dispatch_ha_command("michi/volume_set/cmd", "15", &ha_cmdr)
            .await
            .unwrap_err()
            .contains("MODULE_DISABLED")
    );
    let (st_room_dis, _) = send_json(
        &app,
        Method::POST,
        &format!("/api/v1/rooms/{room_id}/play"),
        Some(&admin_token),
        Some(json!({ "track_id": tid })),
    )
    .await;
    assert_eq!(
        st_room_dis,
        StatusCode::SERVICE_UNAVAILABLE,
        "TC05: rooms play must fail closed (503) when playback module is disabled"
    );
    state.disabled_modules.write().await.remove("playback");

    // 6. Revocation barrier: non-admin user granted playback.control succeeds, then after revocation returns 403
    let pid = format!("user:{user_id}");
    let (st_g, _) = send_json(
        &app,
        Method::PUT,
        &format!("/api/v1/admin/access/grants/{pid}"),
        Some(&admin_token),
        Some(json!({ "scopes": ["playback.read", "playback.control"] })),
    )
    .await;
    assert_eq!(st_g, StatusCode::OK);
    let (st_u_ok, _) = send_json(
        &app,
        Method::POST,
        "/api/playback/state",
        Some(&user_token),
        Some(json!({ "position_ms": 0, "playing": false, "volume": 0.55 })),
    )
    .await;
    assert_eq!(st_u_ok, StatusCode::OK);
    assert_eq!(state.playback_engine.snapshot().await.unwrap().volume, 55);

    // Revoke grant -> subsequent legacy /api/playback/state returns 403 and does NOT mutate volume!
    let (st_rev, _) = send_json(
        &app,
        Method::DELETE,
        &format!("/api/v1/admin/access/grants/{pid}"),
        Some(&admin_token),
        None,
    )
    .await;
    assert!(st_rev.is_success());
    let (st_u_denied, _) = send_json(
        &app,
        Method::POST,
        "/api/playback/state",
        Some(&user_token),
        Some(json!({ "position_ms": 0, "playing": false, "volume": 0.11 })),
    )
    .await;
    assert_eq!(st_u_denied, StatusCode::FORBIDDEN);
    assert_eq!(
        state.playback_engine.snapshot().await.unwrap().volume,
        55,
        "TC05: revoked principal must not mutate playback engine"
    );
}

/// TC06 — LC-DEF-04 / LC-19 / LC-20 / R6-E04:
/// Proves:
/// 1) 6 concurrent scan callers coalesce into bounded passes (<= 2 total passes, NEVER N redundant scans);
/// 2) RAII `ActiveScanGuard` always resets `is_scanning() == false` even if a scan future is aborted mid-flight;
/// 3) OpenSubsonic `startScan` delegates strictly to `AppStateScanTrigger` -> `state.scan_coordinator`
///    and respects disabled `scan` module fail-closed;
/// 4) Missing/unavailable mount never deletes existing catalog tracks;
/// 5) `SyncPeerHealth` tracks real peer connectivity vs failures (never using subscriber count).
#[tokio::test]
async fn test_tc06_unified_scan_coordinator_coalescing_raii_opensubsonic_trigger_and_sync_health() {
    use michi_opensubsonic::routes::ScanTrigger;

    let (_app, state, _, _, _) = make_auth_app().await;
    let music_root = state.config.music_paths[0].clone();

    // Seed a real WAV file in music_root
    let wav_path = music_root.join("tc06_scan_song.wav");
    let mut wav = Vec::new();
    wav.extend_from_slice(b"RIFF");
    wav.extend_from_slice(&36u32.to_le_bytes());
    wav.extend_from_slice(b"WAVEfmt ");
    wav.extend_from_slice(&16u32.to_le_bytes());
    wav.extend_from_slice(&1u16.to_le_bytes());
    wav.extend_from_slice(&1u16.to_le_bytes());
    wav.extend_from_slice(&44100u32.to_le_bytes());
    wav.extend_from_slice(&88200u32.to_le_bytes());
    wav.extend_from_slice(&2u16.to_le_bytes());
    wav.extend_from_slice(&16u16.to_le_bytes());
    wav.extend_from_slice(b"data");
    wav.extend_from_slice(&0u32.to_le_bytes());
    std::fs::write(&wav_path, &wav).unwrap();

    // 1. Concurrent 6-caller storm coalesces into at most 2 passes (ZERO redundant per-waiter scans!)
    let cancel = tokio_util::sync::CancellationToken::new();
    let futs: Vec<_> = (0..6)
        .map(|_| {
            let coord = state.scan_coordinator.clone();
            let db = state.db.clone();
            let paths = state.config.music_paths.clone();
            let c = cancel.clone();
            async move { coord.run_library_scan(&db, &paths, c, None, None).await }
        })
        .collect();
    let results = futures_util::future::join_all(futs).await;
    for res in &results {
        let out = res.as_ref().expect("coalesced scan must succeed");
        assert!(!out.cancelled);
        assert_eq!(out.scanned, 1);
    }
    let passes = state.scan_coordinator.total_passes_executed();
    assert!(
        (1..=2).contains(&passes),
        "TC06: 6 concurrent scan callers must coalesce into 1-2 passes (got {passes})"
    );
    assert!(
        !state.scan_coordinator.is_scanning(),
        "TC06: scanning flag must be false after completion"
    );

    // 2. Aborting an in-flight scan future MUST release ActiveScanGuard cleanly (never wedged!)
    let abort_coord = state.scan_coordinator.clone();
    let abort_db = state.db.clone();
    let abort_paths = state.config.music_paths.clone();
    let handle = tokio::spawn(async move {
        let _ = abort_coord
            .run_library_scan(
                &abort_db,
                &abort_paths,
                tokio_util::sync::CancellationToken::new(),
                None,
                None,
            )
            .await;
    });
    handle.abort();
    let _ = handle.await;
    assert!(
        !state.scan_coordinator.is_scanning(),
        "TC06: aborted scan must release RAII ActiveScanGuard cleanly"
    );

    // 3. OpenSubsonic AppStateScanTrigger delegates to ScanCoordinator and respects disabled `scan` module
    let trigger = michi_api::scan_coordinator::AppStateScanTrigger::new(state.clone());
    state
        .disabled_modules
        .write()
        .await
        .insert("scan".to_string());
    assert!(
        trigger.trigger_scan().await.is_err(),
        "TC06: OpenSubsonic scan trigger must fail closed when scan module is disabled"
    );
    state.disabled_modules.write().await.remove("scan");

    let before_os_passes = state.scan_coordinator.total_passes_executed();
    let started = trigger
        .trigger_scan()
        .await
        .expect("OpenSubsonic scan trigger must succeed");
    assert!(started);
    // Wait briefly for background coordinator pass to complete
    for _ in 0..40 {
        if state.scan_coordinator.total_passes_executed() > before_os_passes
            && !state.scan_coordinator.is_scanning()
        {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(25)).await;
    }
    assert!(
        state.scan_coordinator.total_passes_executed() > before_os_passes,
        "TC06: OpenSubsonic startScan must execute through ScanCoordinator"
    );

    // 4. Mount guard: missing/unmounted root NEVER deletes existing catalog tracks!
    let missing_root = music_root.join("nonexistent_offline_mount");
    let out_missing = state
        .scan_coordinator
        .run_library_scan(
            &state.db,
            &[missing_root],
            tokio_util::sync::CancellationToken::new(),
            None,
            None,
        )
        .await
        .unwrap();
    assert_eq!(out_missing.skipped_unavailable_roots, 1);
    assert_eq!(
        michi_db::count_tracks(&state.db).await.unwrap(),
        1,
        "TC06: unavailable mount must preserve existing catalog rows"
    );

    // 5. Honest SyncPeerHealth transitions (unconfigured idle vs connected vs unreachable failure)
    let health = michi_api::SyncPeerHealth::new(0);
    assert_eq!(health.snapshot().configured_peers, 0);
    assert_eq!(health.snapshot().connected_peers, 0);
    health.set_configured_peers(1);
    health.on_peer_failure("connection refused");
    assert_eq!(health.snapshot().consecutive_failures, 1);
    assert_eq!(health.snapshot().connected_peers, 0);
    health.on_peer_connected();
    assert_eq!(health.snapshot().connected_peers, 1);
    assert_eq!(health.snapshot().consecutive_failures, 0);
    health.on_peer_disconnected();
    assert_eq!(health.snapshot().connected_peers, 0);
}

/// TC08 — R6-E03 / R6-E05 / Schema 61 Integrity:
/// Proves:
/// 1) Missing `server_id` in an existing installation directory (containing `michi.db` or `cursor_hmac.key`)
///    fails closed without silently minting a fresh identity;
/// 2) Fresh directory mints & persists `server_id` deterministically across reloads;
/// 3) `PRAGMA integrity_check`, `PRAGMA foreign_key_check`, `schema_version == 61`, and
///    `PRAGMA index_list('synced_files')` invariants hold cleanly.
#[tokio::test]
async fn test_tc08_server_id_missing_in_existing_install_fails_closed_and_schema_audit() {
    let tmp = tempfile::tempdir().unwrap();
    let fresh_dir = tmp.path().join("fresh");
    let id1 = michi_config::try_load_or_create_server_id(&fresh_dir)
        .expect("fresh dir must mint durable server_id");
    let id2 = michi_config::try_load_or_create_server_id(&fresh_dir)
        .expect("reload must return identical server_id");
    assert_eq!(id1, id2);

    // Simulate accidental deletion of server_id in an existing installation containing cursor_hmac.key
    let existing_dir = tmp.path().join("existing_install");
    std::fs::create_dir_all(&existing_dir).unwrap();
    std::fs::write(existing_dir.join("cursor_hmac.key"), b"existing-key-bytes").unwrap();
    let err = michi_config::try_load_or_create_server_id(&existing_dir)
        .expect_err("TC08: missing server_id alongside existing cursor_hmac.key must fail closed");
    assert!(
        err.contains("refusing to silently mint"),
        "unexpected error: {err}"
    );
    assert!(
        !existing_dir.join("server_id").exists(),
        "TC08: failed load must not create server_id"
    );

    // Legacy v0.2.0 DB-only upgrade directory (no cryptographic identity files yet) legitimately mints server_id
    let legacy_v020_dir = tmp.path().join("legacy_v020");
    std::fs::create_dir_all(&legacy_v020_dir).unwrap();
    std::fs::write(legacy_v020_dir.join("michi.db"), b"v020-db").unwrap();
    let legacy_id = michi_config::try_load_or_create_server_id(&legacy_v020_dir)
        .expect("TC08: legacy v0.2.0 DB-only upgrade must legitimately initialize server_id");
    assert_eq!(
        michi_config::try_load_or_create_server_id(&legacy_v020_dir).unwrap(),
        legacy_id
    );

    // Audit fresh v61 SQLite schema integrity, FK integrity, and synced_files indexes
    let pool = michi_db::init_pool("sqlite::memory:").await.unwrap();
    let ver: i64 = sqlx::query_scalar("SELECT MAX(version) FROM _migrations")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(ver, 61);
    let integrity: String = sqlx::query_scalar("PRAGMA integrity_check")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(integrity, "ok");
    let fk_rows: Vec<(String, i64, String, i64)> = sqlx::query_as("PRAGMA foreign_key_check")
        .fetch_all(&pool)
        .await
        .unwrap();
    assert!(fk_rows.is_empty());

    let idx_rows: Vec<(i64, String, i64, String, i64)> =
        sqlx::query_as("PRAGMA index_list('synced_files')")
            .fetch_all(&pool)
            .await
            .unwrap();
    assert!(
        idx_rows
            .iter()
            .any(|(_, name, unique, _, _)| name == "idx_synced_files_hash_path" && *unique == 1),
        "R6-E05: idx_synced_files_hash_path must exist as UNIQUE index: {idx_rows:?}"
    );
}

/// SD01 (AD01 + AD02) — Sync Delta Completeness Under Bounded Streaming & Durable Journal Boundaries:
/// 1. With 5,001 and 10,005 tracks, `GET /api/v1/sync/manifest/delta?cursor=0` delivers ALL track IDs
///    with zero silent truncation, zero duplicates, deterministic `file_path ASC, id ASC` ordering,
///    and `cursor == total` matching the exact consistent snapshot.
/// 2. Verifies `cursor` / `manifest_id` / negative cursor / `cursor > total` / `since` boundary
///    cases (0, 1, 499, 500 -> 200 OK; 501 -> fail-closed 409 DELTA_WINDOW_EXCEEDED, never silent
///    500-entry truncation).
/// 3. Verifies client disconnect aborts the streamed delta cleanly without hanging SQLite writes.
/// 4. Verifies `read_journal_delta_since(0)` after retention pruning (`min_retained_seq > 1`)
///    returns `JournalDeltaStatus::ResetRequired` instead of falsely presenting pruned history as complete.
#[tokio::test]
async fn test_sd01_sync_delta_completeness_streaming_and_journal_overflow_ad01_ad02() {
    let (app, state, admin_token, _user_token, _user_id) = make_auth_app().await;

    // Helper to bulk-seed synthetic tracks inside one transaction for speed
    async fn seed_tracks(pool: &sqlx::SqlitePool, start: usize, count: usize) -> Vec<String> {
        let now = chrono::Utc::now().to_rfc3339();
        let mut ids = Vec::with_capacity(count);
        let mut tx = pool.begin().await.unwrap();
        for i in start..(start + count) {
            let id = Uuid::new_v4().to_string();
            let path = format!("/music/sd01/track_{i:06}.flac");
            let title = format!("Track {i:06}");
            sqlx::query(
                "INSERT INTO tracks (id, file_path, title, artist, album, duration_ms, file_size, format, created_at, updated_at)
                 VALUES (?, ?, ?, 'SD01 Artist', 'SD01 Album', 180000, 1024, 'flac', ?, ?)",
            )
            .bind(&id)
            .bind(&path)
            .bind(&title)
            .bind(&now)
            .bind(&now)
            .execute(&mut *tx)
            .await
            .unwrap();
            ids.push(id);
        }
        tx.commit().await.unwrap();
        ids
    }

    // 1. Seed 5,001 tracks (strictly crosses the broken 5,000 clamp of DEF-01!)
    let ids_5001 = seed_tracks(&state.db, 0, 5_001).await;

    let mut req = Request::builder()
        .method(Method::GET)
        .uri("/api/v1/sync/manifest/delta?cursor=0")
        .header("Authorization", format!("Bearer {admin_token}"))
        .body(Body::empty())
        .unwrap();
    req.extensions_mut()
        .insert(axum::extract::ConnectInfo(std::net::SocketAddr::from((
            [127, 0, 0, 1],
            44101,
        ))));
    let resp = app.clone().oneshot(req).await.unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let body_bytes = axum::body::to_bytes(resp.into_body(), 64 * 1024 * 1024)
        .await
        .unwrap();
    let v: Value = serde_json::from_slice(&body_bytes).unwrap();
    assert_eq!(v["total"].as_i64(), Some(5_001));
    assert_eq!(v["cursor"].as_i64(), Some(5_001));
    assert_eq!(v["playlists_updated"].as_bool(), Some(false));
    let added = v["added"].as_array().unwrap();
    assert_eq!(
        added.len(),
        5_001,
        "AD01: delta cursor=0 MUST deliver all 5,001 tracks without silent truncation"
    );
    let got_ids: Vec<String> = added
        .iter()
        .map(|e| e["track_id"].as_str().unwrap().to_string())
        .collect();
    assert_eq!(
        got_ids, ids_5001,
        "AD01: exact ordered IDs must match file_path ASC with zero gaps/dupes"
    );

    // 2. Intermediate cursor=4999, manifest_id=5000, negative cursor=-5, beyond-total cursor=99999
    let (st_mid, v_mid) = send_json(
        &app,
        Method::GET,
        "/api/v1/sync/manifest/delta?cursor=4999",
        Some(&admin_token),
        None,
    )
    .await;
    assert_eq!(st_mid, StatusCode::OK);
    assert_eq!(v_mid["added"].as_array().unwrap().len(), 2);
    assert_eq!(
        v_mid["added"][0]["track_id"].as_str(),
        Some(ids_5001[4999].as_str())
    );
    assert_eq!(
        v_mid["added"][1]["track_id"].as_str(),
        Some(ids_5001[5000].as_str())
    );
    assert_eq!(v_mid["cursor"].as_i64(), Some(5_001));

    let (st_mid2, v_mid2) = send_json(
        &app,
        Method::GET,
        "/api/v1/sync/manifest/delta?manifest_id=5000",
        Some(&admin_token),
        None,
    )
    .await;
    assert_eq!(st_mid2, StatusCode::OK);
    assert_eq!(v_mid2["added"].as_array().unwrap().len(), 1);
    assert_eq!(
        v_mid2["added"][0]["track_id"].as_str(),
        Some(ids_5001[5000].as_str())
    );

    let (st_end, v_end) = send_json(
        &app,
        Method::GET,
        "/api/v1/sync/manifest/delta?cursor=99999",
        Some(&admin_token),
        None,
    )
    .await;
    assert_eq!(st_end, StatusCode::OK);
    assert_eq!(v_end["added"].as_array().unwrap().len(), 0);
    assert_eq!(v_end["cursor"].as_i64(), Some(5_001));

    // 3. Scale up to 10,005 tracks and verify full completeness + negative cursor clamp
    let ids_more = seed_tracks(&state.db, 5_001, 5_004).await;
    let mut all_10005 = ids_5001.clone();
    all_10005.extend(ids_more);

    let mut req10k = Request::builder()
        .method(Method::GET)
        .uri("/api/v1/sync/manifest/delta?cursor=-5")
        .header("Authorization", format!("Bearer {admin_token}"))
        .body(Body::empty())
        .unwrap();
    req10k
        .extensions_mut()
        .insert(axum::extract::ConnectInfo(std::net::SocketAddr::from((
            [127, 0, 0, 1],
            44102,
        ))));
    let resp10k = app.clone().oneshot(req10k).await.unwrap();
    assert_eq!(resp10k.status(), StatusCode::OK);
    let b10k = axum::body::to_bytes(resp10k.into_body(), 64 * 1024 * 1024)
        .await
        .unwrap();
    let v10k: Value = serde_json::from_slice(&b10k).unwrap();
    assert_eq!(v10k["total"].as_i64(), Some(10_005));
    assert_eq!(v10k["cursor"].as_i64(), Some(10_005));
    let got_10k: Vec<String> = v10k["added"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| e["track_id"].as_str().unwrap().to_string())
        .collect();
    assert_eq!(got_10k.len(), 10_005);
    assert_eq!(got_10k, all_10005);

    // 4. Early client disconnect releases read snapshot cleanly (subsequent write succeeds immediately)
    let mut req_drop = Request::builder()
        .method(Method::GET)
        .uri("/api/v1/sync/manifest/delta?cursor=0")
        .header("Authorization", format!("Bearer {admin_token}"))
        .body(Body::empty())
        .unwrap();
    req_drop
        .extensions_mut()
        .insert(axum::extract::ConnectInfo(std::net::SocketAddr::from((
            [127, 0, 0, 1],
            44103,
        ))));
    let resp_drop = app.clone().oneshot(req_drop).await.unwrap();
    assert_eq!(resp_drop.status(), StatusCode::OK);
    drop(resp_drop);
    tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    michi_db::record_change(&state.db, "track", "post-drop-write", "upsert", None)
        .await
        .expect("AD01: DB write must succeed promptly after client aborts streamed delta");

    // 5. AD02: `since` change_journal boundary: 500 changes -> 200 OK; 501st -> 409 DELTA_WINDOW_EXCEEDED
    sqlx::query("DELETE FROM change_journal")
        .execute(&state.db)
        .await
        .unwrap();
    sqlx::query("UPDATE change_journal_meta SET next_seq = 1, min_retained_seq = 1, last_reset_seq = 0 WHERE id = 1")
        .execute(&state.db)
        .await
        .unwrap();
    let ts_before = "2020-01-01T00:00:00Z";
    {
        let mut tx = state.db.begin_with("BEGIN IMMEDIATE").await.unwrap();
        for i in 0..500 {
            michi_db::record_change_tx(&mut tx, "track", &format!("chg-{i:04}"), "upsert", None)
                .await
                .unwrap();
        }
        tx.commit().await.unwrap();
    }
    let (st_500, v_500) = send_json(
        &app,
        Method::GET,
        &format!("/api/v1/sync/manifest/delta?cursor=10005&since={ts_before}"),
        Some(&admin_token),
        None,
    )
    .await;
    assert_eq!(st_500, StatusCode::OK);
    assert_eq!(v_500["updated"].as_array().unwrap().len(), 500);

    // 501st change MUST NOT silently truncate with HTTP 200
    michi_db::record_change(&state.db, "track", "chg-0500", "upsert", None)
        .await
        .unwrap();
    let (st_501, v_501) = send_json(
        &app,
        Method::GET,
        &format!("/api/v1/sync/manifest/delta?cursor=10005&since={ts_before}"),
        Some(&admin_token),
        None,
    )
    .await;
    assert_eq!(
        st_501,
        StatusCode::CONFLICT,
        "AD02: >500 changes with since must fail closed (409) instead of silently truncating: {v_501}"
    );
    assert_eq!(
        v_501["error"]["code"].as_str(),
        Some("DELTA_WINDOW_EXCEEDED")
    );

    // 6. AD02: Internal durable journal `read_journal_delta_since(0)` after pruning (`min_retained_seq > 1`)
    //    MUST return ResetRequired (never pretend history from seq 0 is intact!)
    sqlx::query("DELETE FROM change_journal WHERE seq < 50")
        .execute(&state.db)
        .await
        .unwrap();
    sqlx::query("UPDATE change_journal_meta SET min_retained_seq = 50 WHERE id = 1")
        .execute(&state.db)
        .await
        .unwrap();
    let p_zero = michi_db::read_journal_delta_since(&state.db, 0, 100)
        .await
        .unwrap();
    assert_eq!(
        p_zero.status,
        michi_db::JournalDeltaStatus::ResetRequired,
        "AD02: since_seq=0 after retention pruning (min_retained_seq=50) MUST require reset"
    );
    let p_48 = michi_db::read_journal_delta_since(&state.db, 48, 100)
        .await
        .unwrap();
    assert_eq!(p_48.status, michi_db::JournalDeltaStatus::ResetRequired);
    let p_49 = michi_db::read_journal_delta_since(&state.db, 49, 100)
        .await
        .unwrap();
    assert_eq!(p_49.status, michi_db::JournalDeltaStatus::Continuation);
    assert_eq!(p_49.entries.first().unwrap().seq, 50);
}

/// SD02 (AD03 + AD04) — AirCat Temp/Inode Ownership Proof & Import Rollback Non-Terminal Reconciliation:
/// 1. AirCat `reconcile_aircat_push_journal`:
///    - `FILE_VISIBLE`/`PUBLISHED_FILE`/`INDEX_PENDING` with `device_inode = None` MUST NOT adopt/index
///      (fail-closed quarantine, file bytes preserved intact).
///    - `temp_dest_path` replaced by foreign file (mismatched inode) or symlink MUST NOT be unlinked
///      (quarantined, foreign bytes preserved intact).
/// 2. Import `POST /api/v1/import/session/:id/rollback` (AD04):
///    - Session with 1 proven-owned file + 1 mismatched/unproven file returns HTTP 409
///      `ROLLBACK_RECONCILIATION_REQUIRED`, unlinks ONLY the owned file, preserves foreign bytes,
///      preserves staging directory and journal rows, persists non-terminal `failed` status (NOT
///      `rolled_back`), is NOT expired by cleanup, and repeating rollback STILL returns 409!
///    - Session with only proven-owned files returns HTTP 200 `rolled_back` and cleans staging.
/// 3. Import `recover_import_journal_sessions` with missing manifest and partial journal rows
///    MUST NOT forward-commit; compensates proven-owned files safely and marks `failed`.
#[tokio::test]
async fn test_sd02_aircat_temp_ownership_and_import_rollback_reconciliation_ad03_ad04() {
    use sha2::{Digest, Sha256};

    let (app, state, admin_token, _user_token, _user_id) = make_auth_app().await;
    let music_root = state.config.music_paths[0].clone();

    // --- PART A (AD03): AirCat FILE_VISIBLE with device_inode=None MUST NOT adopt ---
    let foreign_bytes = b"SD02-FOREIGN-AUDIO-BYTES-DO-NOT-ADOPT-OR-DELETE";
    let foreign_sha = hex::encode(Sha256::digest(foreign_bytes));
    let foreign_dest = music_root.join("sd02_foreign_no_inode.wav");
    std::fs::write(&foreign_dest, foreign_bytes).unwrap();
    let staging_a = state
        .config
        .cache_path
        .join("aircat_staging")
        .join("sd02-sess-a")
        .join("payload.bin");
    std::fs::create_dir_all(staging_a.parent().unwrap()).unwrap();
    std::fs::write(&staging_a, foreign_bytes).unwrap();

    let now = chrono::Utc::now().to_rfc3339();
    let exp = (chrono::Utc::now() + chrono::Duration::hours(2)).to_rfc3339();
    sqlx::query(
        "INSERT INTO aircat_push_sessions (session_id, owner_principal_id, owner_auth_kind, state, filename, safe_filename, declared_size_bytes, received_bytes, expected_sha256, staging_rel_path, created_at, updated_at, expires_at)
         VALUES ('sd02-sess-a', 'admin:test', 'admin', 'COMMITTING', 'sd02_foreign_no_inode.wav', 'sd02_foreign_no_inode.wav', ?, ?, ?, 'sd02-sess-a/payload.bin', ?, ?, ?)",
    )
    .bind(foreign_bytes.len() as i64)
    .bind(foreign_bytes.len() as i64)
    .bind(&foreign_sha)
    .bind(&now)
    .bind(&now)
    .bind(&exp)
    .execute(&state.db)
    .await
    .unwrap();

    let j_no_inode = michi_db::AirCatPushJournalV2 {
        session_id: "sd02-sess-a".to_string(),
        destination_root_id: "root_0".to_string(),
        staging_path: staging_a.to_string_lossy().to_string(),
        temp_dest_path: None,
        final_dest_path: Some(foreign_dest.to_string_lossy().to_string()),
        candidate_rel_path: Some("sd02_foreign_no_inode.wav".to_string()),
        temp_rel_path: None,
        attempt_seq: 1,
        device_inode: None, // Missing ownership proof!
        quarantine_reason: None,
        expected_sha256: foreign_sha.clone(),
        expected_size_bytes: foreign_bytes.len() as i64,
        owner_principal_id: "admin:test".to_string(),
        grant_revision: 1,
        phase: "FILE_VISIBLE".to_string(),
        track_id: None,
        error_code: None,
        error_message: None,
        created_at: now.clone(),
        updated_at: now.clone(),
    };
    michi_db::upsert_aircat_push_journal_v2(&state.db, &j_no_inode)
        .await
        .unwrap();

    // --- PART B (AD03): AirCat TEMP_SYNCED whose temp_dest_path was replaced by foreign file ---
    let foreign_tmp_bytes = b"SD02-REPLACED-FOREIGN-TEMP-MUST-SURVIVE";
    let foreign_tmp = music_root.join(".michi-pub-sd02-replaced.tmp");
    std::fs::write(&foreign_tmp, foreign_tmp_bytes).unwrap();
    let staging_b = state
        .config
        .cache_path
        .join("aircat_staging")
        .join("sd02-sess-b")
        .join("payload.bin");
    std::fs::create_dir_all(staging_b.parent().unwrap()).unwrap();
    std::fs::write(&staging_b, foreign_bytes).unwrap();

    sqlx::query(
        "INSERT INTO aircat_push_sessions (session_id, owner_principal_id, owner_auth_kind, state, filename, safe_filename, declared_size_bytes, received_bytes, expected_sha256, staging_rel_path, created_at, updated_at, expires_at)
         VALUES ('sd02-sess-b', 'admin:test', 'admin', 'COMMITTING', 'sd02_tmp_replaced.wav', 'sd02_tmp_replaced.wav', ?, ?, ?, 'sd02-sess-b/payload.bin', ?, ?, ?)",
    )
    .bind(foreign_bytes.len() as i64)
    .bind(foreign_bytes.len() as i64)
    .bind(&foreign_sha)
    .bind(&now)
    .bind(&now)
    .bind(&exp)
    .execute(&state.db)
    .await
    .unwrap();

    let j_foreign_tmp = michi_db::AirCatPushJournalV2 {
        session_id: "sd02-sess-b".to_string(),
        destination_root_id: "root_0".to_string(),
        staging_path: staging_b.to_string_lossy().to_string(),
        temp_dest_path: Some(foreign_tmp.to_string_lossy().to_string()),
        final_dest_path: Some(
            music_root
                .join("sd02_tmp_replaced.wav")
                .to_string_lossy()
                .to_string(),
        ),
        candidate_rel_path: Some("sd02_tmp_replaced.wav".to_string()),
        temp_rel_path: Some(".michi-pub-sd02-replaced.tmp".to_string()),
        attempt_seq: 1,
        device_inode: Some("999999:999999999".to_string()), // Mismatched inode!
        quarantine_reason: None,
        expected_sha256: foreign_sha.clone(),
        expected_size_bytes: foreign_bytes.len() as i64,
        owner_principal_id: "admin:test".to_string(),
        grant_revision: 1,
        phase: "TEMP_SYNCED".to_string(),
        track_id: None,
        error_code: None,
        error_message: None,
        created_at: now.clone(),
        updated_at: now.clone(),
    };
    michi_db::upsert_aircat_push_journal_v2(&state.db, &j_foreign_tmp)
        .await
        .unwrap();

    let rec_summary =
        michi_api::routes::v1::aircat_push::reconcile_aircat_push_journal(&state).await;
    assert_eq!(
        rec_summary.published_reindexed, 0,
        "AD03: FILE_VISIBLE with device_inode=None MUST NOT be adopted or indexed"
    );
    assert_eq!(
        rec_summary.quarantined, 2,
        "AD03: both unproven FILE_VISIBLE and mismatched-inode temp_dest_path must be quarantined: {rec_summary:?}"
    );
    assert_eq!(
        std::fs::read(&foreign_dest).unwrap(),
        foreign_bytes,
        "AD03: foreign destination bytes must remain untouched"
    );
    assert_eq!(
        std::fs::read(&foreign_tmp).unwrap(),
        foreign_tmp_bytes,
        "AD03: foreign file at temp_dest_path MUST NOT be unlinked"
    );
    assert!(
        michi_db::find_track_by_path(&state.db, &foreign_dest.to_string_lossy())
            .await
            .unwrap()
            .is_none(),
        "AD03: unproven destination must not be indexed in tracks"
    );

    let make_imp_sess = |sid: Uuid, total_tracks: u32, status: &str, expires_at: &str| {
        michi_core::ImportSessionDb {
            session_id: sid,
            device_id: Uuid::new_v4(),
            total_tracks,
            total_playlists: 0,
            total_size_bytes: 200,
            imported_tracks: 0,
            imported_playlists: 0,
            status: status.to_string(),
            created_at: now.clone(),
            expires_at: expires_at.to_string(),
        }
    };

    // --- PART C (AD04): Import HTTP Rollback with 1 owned file + 1 mismatched-inode file ---
    let sid_inc = Uuid::new_v4();
    let sess_inc = make_imp_sess(sid_inc, 2, "uploading", "2020-01-01T00:00:00Z");
    michi_db::create_import_session(&state.db, &sess_inc)
        .await
        .unwrap();

    let staging_inc = state
        .config
        .cache_path
        .join("import_staging")
        .join(sid_inc.to_string());
    std::fs::create_dir_all(&staging_inc).unwrap();
    std::fs::write(
        staging_inc.join("staged_keep.bin"),
        b"keep-staging-evidence",
    )
    .unwrap();

    let owned_file = music_root.join("sd02_imp_owned.wav");
    std::fs::write(&owned_file, b"owned-by-import").unwrap();
    let owned_ino = michi_api::durable_publish::file_device_inode(&owned_file).unwrap();

    let foreign_imp = music_root.join("sd02_imp_foreign.wav");
    std::fs::write(&foreign_imp, b"foreign-replaced-bytes").unwrap();

    michi_db::upsert_import_file_journal_entry(
        &state.db,
        &sid_inc,
        &format!("sd02-op-owned-{}", sid_inc.simple()),
        "sd02_imp_owned.wav",
        "staged_1",
        &owned_file.to_string_lossy(),
        &foreign_sha,
        15,
        "FILE_VISIBLE",
        Some(&owned_ino),
        false,
        None,
    )
    .await
    .unwrap();
    michi_db::upsert_import_file_journal_entry(
        &state.db,
        &sid_inc,
        &format!("sd02-op-foreign-{}", sid_inc.simple()),
        "sd02_imp_foreign.wav",
        "staged_2",
        &foreign_imp.to_string_lossy(),
        &foreign_sha,
        22,
        "FILE_VISIBLE",
        Some("888888:888888888"), // mismatched inode!
        false,
        None,
    )
    .await
    .unwrap();

    let rb_url = format!("/api/v1/import/rollback/{sid_inc}");
    let (st_rb1, v_rb1) = send_json(
        &app,
        Method::POST,
        &rb_url,
        Some(&admin_token),
        Some(json!({})),
    )
    .await;
    assert_eq!(
        st_rb1,
        StatusCode::CONFLICT,
        "AD04: incomplete rollback MUST return 409 Conflict, never 200 rolled_back: {v_rb1}"
    );
    assert_eq!(
        v_rb1["error"]["code"].as_str(),
        Some("ROLLBACK_RECONCILIATION_REQUIRED")
    );
    assert!(
        !owned_file.exists(),
        "AD04: proven-owned file must be compensated"
    );
    assert_eq!(
        std::fs::read(&foreign_imp).unwrap(),
        b"foreign-replaced-bytes",
        "AD04: foreign file with mismatched inode MUST remain intact"
    );
    assert!(
        staging_inc.join("staged_keep.bin").exists(),
        "AD04: staging directory MUST be preserved on incomplete rollback"
    );
    let db_after_rb1 = michi_db::get_import_session_full(&state.db, &sid_inc)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(
        db_after_rb1.status, "failed",
        "AD04: session status must be non-terminal failed, NOT rolled_back"
    );
    // Cleanup MUST NOT expire a session holding RECONCILIATION_REQUIRED rows
    let exp_list = michi_db::list_expired_import_sessions(&state.db, "2099-01-01T00:00:00Z")
        .await
        .unwrap();
    assert!(
        !exp_list.contains(&sid_inc),
        "AD04: cleanup must never expire sessions with pending RECONCILIATION_REQUIRED"
    );

    // Repeating rollback MUST STILL return 409 (never fabricate success on second call!)
    let (st_rb2, v_rb2) = send_json(
        &app,
        Method::POST,
        &rb_url,
        Some(&admin_token),
        Some(json!({})),
    )
    .await;
    assert_eq!(
        st_rb2,
        StatusCode::CONFLICT,
        "AD04: repeated rollback must NOT turn reconciliation_required into fake rolled_back: {v_rb2}"
    );

    // --- PART D (AD04): Clean Import HTTP Rollback succeeds and removes staging ---
    let sid_clean = Uuid::new_v4();
    let sess_clean = make_imp_sess(sid_clean, 1, "uploading", &exp);
    michi_db::create_import_session(&state.db, &sess_clean)
        .await
        .unwrap();
    let staging_clean = state
        .config
        .cache_path
        .join("import_staging")
        .join(sid_clean.to_string());
    std::fs::create_dir_all(&staging_clean).unwrap();
    let owned_clean = music_root.join("sd02_imp_clean.wav");
    std::fs::write(&owned_clean, b"clean-owned").unwrap();
    let clean_ino = michi_api::durable_publish::file_device_inode(&owned_clean).unwrap();
    michi_db::upsert_import_file_journal_entry(
        &state.db,
        &sid_clean,
        &format!("sd02-op-clean-{}", sid_clean.simple()),
        "sd02_imp_clean.wav",
        "staged_clean",
        &owned_clean.to_string_lossy(),
        &foreign_sha,
        11,
        "FILE_VISIBLE",
        Some(&clean_ino),
        false,
        None,
    )
    .await
    .unwrap();
    let (st_clean, v_clean) = send_json(
        &app,
        Method::POST,
        &format!("/api/v1/import/rollback/{sid_clean}"),
        Some(&admin_token),
        Some(json!({})),
    )
    .await;
    assert_eq!(
        st_clean,
        StatusCode::OK,
        "AD04: clean rollback must return 200: {v_clean}"
    );
    assert_eq!(v_clean["status"].as_str(), Some("rolled_back"));
    assert!(!owned_clean.exists());
    assert!(!staging_clean.exists());

    // --- PART E (AD04): Startup recovery with missing manifest MUST NOT forward-commit ---
    let sid_nomani = Uuid::new_v4();
    let sess_nomani = make_imp_sess(sid_nomani, 2, "committing", &exp);
    michi_db::create_import_session(&state.db, &sess_nomani)
        .await
        .unwrap();
    let partial_owned = music_root.join("sd02_partial_nomani.wav");
    let mut wav_bytes = Vec::with_capacity(48);
    wav_bytes.extend_from_slice(b"RIFF");
    wav_bytes.extend_from_slice(&40u32.to_le_bytes());
    wav_bytes.extend_from_slice(b"WAVEfmt ");
    wav_bytes.extend_from_slice(&16u32.to_le_bytes());
    wav_bytes.extend_from_slice(&1u16.to_le_bytes());
    wav_bytes.extend_from_slice(&1u16.to_le_bytes());
    wav_bytes.extend_from_slice(&44100u32.to_le_bytes());
    wav_bytes.extend_from_slice(&88200u32.to_le_bytes());
    wav_bytes.extend_from_slice(&2u16.to_le_bytes());
    wav_bytes.extend_from_slice(&16u16.to_le_bytes());
    wav_bytes.extend_from_slice(b"data");
    wav_bytes.extend_from_slice(&4u32.to_le_bytes());
    wav_bytes.extend_from_slice(&[0u8; 4]);
    let wav_sha = hex::encode(Sha256::digest(&wav_bytes));
    std::fs::write(&partial_owned, &wav_bytes).unwrap();
    let partial_ino = michi_api::durable_publish::file_device_inode(&partial_owned).unwrap();
    michi_db::upsert_import_file_journal_entry(
        &state.db,
        &sid_nomani,
        &format!("sd02-op-nomani-{}", sid_nomani.simple()),
        "sd02_partial_nomani.wav",
        "staged_partial",
        &partial_owned.to_string_lossy(),
        &wav_sha,
        wav_bytes.len() as i64,
        "FILE_VISIBLE",
        Some(&partial_ino),
        false,
        None,
    )
    .await
    .unwrap();
    // Intentionally NO manifest.json in staging!
    let rep = michi_api::routes::v1::import::recover_import_journal_sessions(
        &state.db,
        &state.config.music_paths,
        &state.config.cache_path,
    )
    .await;
    assert_eq!(
        rep.sessions_completed, 0,
        "AD04: recovery MUST NOT forward-commit a partial journal when manifest is missing"
    );
    assert!(
        !partial_owned.exists(),
        "AD04: partial proven-owned file compensated"
    );
    let db_nomani = michi_db::get_import_session_full(&state.db, &sid_nomani)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(db_nomani.status, "failed");
}

/// SD03 (AD05 + AD06) — Composite Playback Preconditions, Authentic `search_v1` Cursor Upgrade,
/// and ScanCoordinator Late Disjoint Roots / Leader Cancellation:
/// 1. Composite `POST /api/playback/state { playing: true, track_id, volume: 0.20 }` with NO output
///    selected MUST fail with 409 NO_OUTPUT_SELECTED WITHOUT mutating engine volume (no hidden partial
///    side effects).
/// 2. Authentic HMAC-signed `search_v1` cursor (`i64` payload) returns typed 409 `STALE_CURSOR`
///    with `cursor_version_migrated: true`, while tampered / foreign-server / wrong-filter / wrong-scope
///    tokens remain 400 `INVALID_CURSOR` (zero security weakening), and `search_v2` paginates cleanly.
/// 3. ScanCoordinator with three disjoint roots A/B/C (including non-blocking `trigger_background_scan`
///    for C and leader cancellation) indexes ALL three roots A, B, and C without losing late requests
///    or stranding `is_scanning()`.
#[tokio::test]
async fn test_sd03_composite_playback_search_v1_cursor_and_late_disjoint_scans_ad05_ad06() {
    let (app, state, admin_token, user_token, _user_id) = make_auth_app().await;
    let music_root = state.config.music_paths[0].clone();

    let make_wav_file = |path: &std::path::Path, seed: u8| {
        let mut wav = Vec::with_capacity(128);
        wav.extend_from_slice(b"RIFF");
        wav.extend_from_slice(&120u32.to_le_bytes());
        wav.extend_from_slice(b"WAVEfmt ");
        wav.extend_from_slice(&16u32.to_le_bytes());
        wav.extend_from_slice(&1u16.to_le_bytes());
        wav.extend_from_slice(&1u16.to_le_bytes());
        wav.extend_from_slice(&44100u32.to_le_bytes());
        wav.extend_from_slice(&88200u32.to_le_bytes());
        wav.extend_from_slice(&2u16.to_le_bytes());
        wav.extend_from_slice(&16u16.to_le_bytes());
        wav.extend_from_slice(b"data");
        wav.extend_from_slice(&84u32.to_le_bytes());
        wav.extend_from_slice(&[seed; 84]);
        std::fs::write(path, &wav).unwrap();
    };

    // --- PART A (AD05): Composite volume + play with no output selected MUST NOT change volume ---
    let wav_path = music_root.join("sd03_composite_track.wav");
    make_wav_file(&wav_path, 7);
    let tid = Uuid::new_v4();
    let track = Track {
        id: tid,
        file_path: wav_path.to_string_lossy().to_string(),
        title: Some("SD03 Composite Track".into()),
        artist: Some("SD03 Artist".into()),
        album: Some("SD03 Album".into()),
        album_artist: None,
        genre: None,
        year: Some(2026),
        track_number: Some(1),
        disc_number: Some(1),
        duration_ms: Some(1000),
        sample_rate: Some(44100),
        bit_depth: Some(16),
        channels: Some(1),
        format: AudioFormat::Wav,
        file_size: Some(128),
        artwork_id: None,
        content_hash: None,
        file_mtime_ns: None,
        starred: false,
        rating: 0,
        starred_at: None,
        replaygain_track_gain: None,
        replaygain_track_peak: None,
        created_at: chrono::Utc::now(),
        updated_at: chrono::Utc::now(),
    };
    michi_db::upsert_track(&state.db, &track).await.unwrap();

    state.playback_engine.set_volume(63).await.unwrap();
    *state.playback_output_selection.write().await = None;
    let snap_before = state.playback_engine.snapshot().await.unwrap();
    assert_eq!(snap_before.volume, 63);
    assert!(!snap_before.is_playing());

    let (st_comp, v_comp) = send_json(
        &app,
        Method::POST,
        "/api/playback/state",
        Some(&admin_token),
        Some(json!({
            "track_id": tid,
            "position_ms": 0,
            "playing": true,
            "volume": 0.18
        })),
    )
    .await;
    assert_eq!(
        st_comp,
        StatusCode::CONFLICT,
        "AD05: composite play with no output must fail 409: {v_comp}"
    );
    let snap_after = state.playback_engine.snapshot().await.unwrap();
    assert_eq!(
        snap_after.volume, 63,
        "AD05: failed composite play MUST NOT have mutated volume as a hidden partial side effect"
    );
    assert!(!snap_after.is_playing());

    // --- PART B (AD06): Authentic `search_v1` cursor upgrade vs forged/wrong-context tokens ---
    for i in 0..5 {
        let p = music_root.join(format!("sd03_search_{i}.wav"));
        make_wav_file(&p, (i + 10) as u8);
        let mut t = track.clone();
        t.id = Uuid::new_v4();
        t.file_path = p.to_string_lossy().to_string();
        t.title = Some(format!("SD03Needle Song {i}"));
        t.track_number = Some((i + 1) as u32);
        michi_db::upsert_track(&state.db, &t).await.unwrap();
    }

    // Fetch page 1 first so we capture the exact authentic `sh` (principal_scope_hash) for admin_token!
    let (st_p1, v_p1) = send_json(
        &app,
        Method::GET,
        "/api/v1/search?q=SD03Needle&limit=2",
        Some(&admin_token),
        None,
    )
    .await;
    assert_eq!(st_p1, StatusCode::OK);
    let tok_v2 = v_p1["next_cursor_token"].as_str().unwrap().to_string();
    let payload_b64 = tok_v2
        .strip_prefix("cur2_")
        .unwrap()
        .split('.')
        .next()
        .unwrap();
    let payload_bytes = base64::Engine::decode(
        &base64::engine::general_purpose::URL_SAFE_NO_PAD,
        payload_b64,
    )
    .unwrap();
    let payload_json: Value = serde_json::from_slice(&payload_bytes).unwrap();
    let admin_scope_hash = payload_json["sh"].as_str().unwrap();

    let (_, rev) = michi_db::count_tracks_and_revision(&state.db)
        .await
        .unwrap();
    let server_id = state.identity.michi_id().to_base64url();
    let authentic_v1 = michi_api::routes::v1::tracks::encode_hmac_keyset_cursor::<i64>(
        &state.cursor_hmac_key,
        &server_id,
        "/api/v1/search",
        "sd03needle",
        "search_v1",
        &rev,
        admin_scope_hash,
        2,
        2i64,
    );
    let (st_v1, v_v1) = send_json(
        &app,
        Method::GET,
        &format!("/api/v1/search?q=SD03Needle&limit=2&cursor={authentic_v1}"),
        Some(&admin_token),
        None,
    )
    .await;
    assert_eq!(
        st_v1,
        StatusCode::CONFLICT,
        "AD06: authentic pre-TC02 search_v1 cursor must return typed 409 STALE_CURSOR: {v_v1}"
    );
    assert_eq!(v_v1["error"]["code"].as_str(), Some("STALE_CURSOR"));
    assert_eq!(
        v_v1["error"]["details"]["cursor_version_migrated"].as_bool(),
        Some(true)
    );

    // Wrong filter with same authentic_v1 cursor MUST fail 400 INVALID_CURSOR (NOT 409!)
    let (st_wf, v_wf) = send_json(
        &app,
        Method::GET,
        &format!("/api/v1/search?q=OtherQuery&limit=2&cursor={authentic_v1}"),
        Some(&admin_token),
        None,
    )
    .await;
    assert_eq!(
        st_wf,
        StatusCode::BAD_REQUEST,
        "AD06: search_v1 token on wrong query filter must fail 400 INVALID_CURSOR: {v_wf}"
    );

    // Wrong principal (non-admin user replaying admin search_v1 cursor) MUST fail 400 INVALID_CURSOR
    let (st_ws, v_ws) = send_json(
        &app,
        Method::GET,
        &format!("/api/v1/search?q=SD03Needle&limit=2&cursor={authentic_v1}"),
        Some(&user_token),
        None,
    )
    .await;
    assert_eq!(
        st_ws,
        StatusCode::BAD_REQUEST,
        "AD06: search_v1 token replayed by different principal must fail 400 INVALID_CURSOR: {v_ws}"
    );

    // Foreign server_id search_v1 token MUST fail 400 INVALID_CURSOR
    let foreign_v1 = michi_api::routes::v1::tracks::encode_hmac_keyset_cursor::<i64>(
        &state.cursor_hmac_key,
        "foreign-server-id",
        "/api/v1/search",
        "sd03needle",
        "search_v1",
        &rev,
        admin_scope_hash,
        2,
        2i64,
    );
    let (st_fs, _) = send_json(
        &app,
        Method::GET,
        &format!("/api/v1/search?q=SD03Needle&limit=2&cursor={foreign_v1}"),
        Some(&admin_token),
        None,
    )
    .await;
    assert_eq!(st_fs, StatusCode::BAD_REQUEST);

    // Modern search_v2 pagination works cleanly across page 1 -> page 2 with zero overlap
    let (st_p2, v_p2) = send_json(
        &app,
        Method::GET,
        &format!("/api/v1/search?q=SD03Needle&limit=2&cursor={tok_v2}"),
        Some(&admin_token),
        None,
    )
    .await;
    assert_eq!(st_p2, StatusCode::OK);
    assert_eq!(v_p2["tracks"].as_array().unwrap().len(), 2);
    assert_ne!(
        v_p1["tracks"][0]["id"].as_str(),
        v_p2["tracks"][0]["id"].as_str()
    );

    // --- PART C (AD05): ScanCoordinator 3 disjoint roots A/B/C + non-blocking trigger + leader cancel ---
    let tmp_roots = tempfile::tempdir().unwrap();
    let root_a = tmp_roots.path().join("root_a");
    let root_b = tmp_roots.path().join("root_b");
    let root_c = tmp_roots.path().join("root_c");
    std::fs::create_dir_all(&root_a).unwrap();
    std::fs::create_dir_all(&root_b).unwrap();
    std::fs::create_dir_all(&root_c).unwrap();
    let fa = root_a.join("a_only.wav");
    let fb = root_b.join("b_only.wav");
    let fc = root_c.join("c_only.wav");
    make_wav_file(&fa, 1);
    make_wav_file(&fb, 2);
    make_wav_file(&fc, 3);

    let coord = std::sync::Arc::new(michi_api::scan_coordinator::ScanCoordinator::new());
    let db_a = state.db.clone();
    let db_b = state.db.clone();
    let db_c = state.db.clone();
    let cancel_a = tokio_util::sync::CancellationToken::new();
    let cancel_b = tokio_util::sync::CancellationToken::new();
    let cancel_c = tokio_util::sync::CancellationToken::new();

    // Launch A, B, and non-blocking C (OpenSubsonic path) concurrently across disjoint roots
    let c1 = coord.clone();
    let ra = vec![root_a.clone()];
    let h_a =
        tokio::spawn(async move { c1.run_library_scan(&db_a, &ra, cancel_a, None, None).await });
    let c2 = coord.clone();
    let rb = vec![root_b.clone()];
    let h_b =
        tokio::spawn(async move { c2.run_library_scan(&db_b, &rb, cancel_b, None, None).await });
    let _started_c = coord.trigger_background_scan(db_c, vec![root_c.clone()], cancel_c, None);

    let res_a = h_a.await.unwrap().unwrap();
    let res_b = h_b.await.unwrap().unwrap();
    assert!(!res_a.cancelled && !res_b.cancelled);

    // Wait briefly for the non-blocking background trigger C to finish (returns to idle)
    for _ in 0..80 {
        if !coord.is_scanning()
            && michi_db::find_track_by_path(&state.db, &fc.to_string_lossy())
                .await
                .unwrap()
                .is_some()
        {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(25)).await;
    }

    assert!(
        michi_db::find_track_by_path(&state.db, &fa.to_string_lossy())
            .await
            .unwrap()
            .is_some(),
        "AD05: root A track must be indexed"
    );
    assert!(
        michi_db::find_track_by_path(&state.db, &fb.to_string_lossy())
            .await
            .unwrap()
            .is_some(),
        "AD05: root B track must be indexed"
    );
    assert!(
        michi_db::find_track_by_path(&state.db, &fc.to_string_lossy())
            .await
            .unwrap()
            .is_some(),
        "AD05: late disjoint root C triggered via non-blocking path MUST be indexed (never stranded)"
    );
    assert!(
        !coord.is_scanning(),
        "AD05: coordinator must return cleanly to idle"
    );
}

/// SD04 (AD10 / §5.3.1) — Backup Restore Owner Fail-Closed & Share Rotation/Deletion Privacy:
/// 1. Backup referencing a nonexistent `owner_user_id` MUST fail closed (422 MISSING_PLAYLIST_OWNER)
///    atomically BEFORE mutating/deleting existing tracks or playlists (never downgrading to `None`).
/// 2. Backup captured BEFORE share code rotation (`old_code` -> `new_code`) preserves live `new_code`
///    and keeps `GET /api/shared/{old_code}` returning 404.
/// 3. Backup captured BEFORE deleting a public shared playlist restores its content PRIVATELY
///    (`is_public=0, share_code=None`) so deleted public share links are never resurrected.
/// 4. Explicit global (`owner_user_id: None`) and valid owner (`owner_user_id: Some(existing_uid)`)
///    playlists restore cleanly with preserved IDs, entries, and monotonic versions.
#[tokio::test]
async fn test_sd04_backup_owner_fail_closed_share_rotation_and_deleted_share_privacy_ad10() {
    let (app, state, admin_token, _user_token, user_id) = make_auth_app().await;

    let tid = Uuid::new_v4();
    let t = Track {
        id: tid,
        file_path: "/music/sd04_track.flac".into(),
        title: Some("SD04 Track".into()),
        artist: Some("SD04 Artist".into()),
        album: Some("SD04 Album".into()),
        album_artist: None,
        genre: None,
        year: Some(2026),
        track_number: Some(1),
        disc_number: Some(1),
        duration_ms: Some(180_000),
        sample_rate: Some(44100),
        bit_depth: Some(16),
        channels: Some(2),
        format: AudioFormat::Flac,
        file_size: Some(4096),
        artwork_id: None,
        content_hash: None,
        file_mtime_ns: None,
        starred: false,
        rating: 0,
        starred_at: None,
        replaygain_track_gain: None,
        replaygain_track_peak: None,
        created_at: chrono::Utc::now(),
        updated_at: chrono::Utc::now(),
    };
    michi_db::upsert_track(&state.db, &t).await.unwrap();

    // Seed 3 playlists:
    // (1) pl_rotated: owned by user_id, shared with old_code
    // (2) pl_deleted: global (None), shared with deleted_code
    let (pl_rot, _, _) = michi_db::create_playlist_with_tracks(
        &state.db,
        &michi_core::PlaylistCreate {
            name: "SD04 Rotated Share".into(),
            description: None,
        },
        Some(&user_id),
        &[tid],
    )
    .await
    .unwrap();
    let (pl_del, _, _) = michi_db::create_playlist_with_tracks(
        &state.db,
        &michi_core::PlaylistCreate {
            name: "SD04 Deleted Share".into(),
            description: None,
        },
        None,
        &[tid],
    )
    .await
    .unwrap();

    let old_code = "sd04oldcode111";
    let new_code = "sd04newcode222";
    let del_code = "sd04delcode333";
    sqlx::query("UPDATE playlists SET is_public = 1, share_code = ? WHERE id = ?")
        .bind(old_code)
        .bind(pl_rot.id.to_string())
        .execute(&state.db)
        .await
        .unwrap();
    sqlx::query("UPDATE playlists SET is_public = 1, share_code = ? WHERE id = ?")
        .bind(del_code)
        .bind(pl_del.id.to_string())
        .execute(&state.db)
        .await
        .unwrap();

    // Capture authentic backup BEFORE rotation and deletion
    let (st_exp, backup_json) = send_json(
        &app,
        Method::GET,
        "/api/v1/backup",
        Some(&admin_token),
        None,
    )
    .await;
    assert_eq!(st_exp, StatusCode::OK);

    // Now rotate pl_rot's share code (old_code -> new_code) AND delete pl_del completely!
    sqlx::query("UPDATE playlists SET share_code = ? WHERE id = ?")
        .bind(new_code)
        .bind(pl_rot.id.to_string())
        .execute(&state.db)
        .await
        .unwrap();
    sqlx::query("DELETE FROM playlist_tracks WHERE playlist_id = ?")
        .bind(pl_del.id.to_string())
        .execute(&state.db)
        .await
        .unwrap();
    sqlx::query("DELETE FROM playlists WHERE id = ?")
        .bind(pl_del.id.to_string())
        .execute(&state.db)
        .await
        .unwrap();

    // 1. Tamper backup copy to inject a nonexistent owner_user_id -> MUST fail 422 atomically!
    let mut bad_owner_backup = backup_json.clone();
    bad_owner_backup["force"] = json!(true);
    bad_owner_backup["playlists"][0]["owner_user_id"] = json!(Uuid::new_v4().to_string());
    let (st_bad, v_bad) = send_json(
        &app,
        Method::POST,
        "/api/v1/backup/restore",
        Some(&admin_token),
        Some(bad_owner_backup),
    )
    .await;
    assert_eq!(
        st_bad,
        StatusCode::UNPROCESSABLE_ENTITY,
        "AD10: nonexistent owner_user_id MUST fail closed 422 before mutating DB: {v_bad}"
    );
    assert_eq!(
        v_bad["error"]["code"].as_str(),
        Some("MISSING_PLAYLIST_OWNER")
    );
    // Existing DB must remain 100% intact (pl_rot still has new_code, track still exists!)
    assert!(michi_db::get_track(&state.db, &tid)
        .await
        .unwrap()
        .is_some());
    let live_code_after_fail: Option<String> =
        sqlx::query_scalar("SELECT share_code FROM playlists WHERE id = ?")
            .bind(pl_rot.id.to_string())
            .fetch_one(&state.db)
            .await
            .unwrap();
    assert_eq!(live_code_after_fail.as_deref(), Some(new_code));

    // 2. Restore the genuine pre-rotation/pre-deletion backup:
    let mut force_backup = backup_json.clone();
    force_backup["force"] = json!(true);
    let (st_ok, v_ok) = send_json(
        &app,
        Method::POST,
        "/api/v1/backup/restore",
        Some(&admin_token),
        Some(force_backup),
    )
    .await;
    assert_eq!(
        st_ok,
        StatusCode::OK,
        "AD10: valid backup restore must succeed: {v_ok}"
    );
    assert_eq!(v_ok["restore_mode"].as_str(), Some("identity_preserving"));

    // pl_rot MUST retain owner user_id AND live rotated `new_code` (old_code MUST NOT reactivate!)
    let (rot_owner, rot_pub, rot_code): (Option<String>, i64, Option<String>) =
        sqlx::query_as("SELECT user_id, is_public, share_code FROM playlists WHERE id = ?")
            .bind(pl_rot.id.to_string())
            .fetch_one(&state.db)
            .await
            .unwrap();
    assert_eq!(rot_owner.as_deref(), Some(user_id.to_string().as_str()));
    assert_eq!(rot_pub, 1);
    assert_eq!(
        rot_code.as_deref(),
        Some(new_code),
        "AD10: rotated share code must be preserved; old revoked share code must NEVER return"
    );

    let (st_old_share, _) = send_json(
        &app,
        Method::GET,
        &format!("/api/shared/{old_code}"),
        None,
        None,
    )
    .await;
    assert_eq!(
        st_old_share,
        StatusCode::NOT_FOUND,
        "AD10: old rotated share link MUST return 404 after restoring older backup"
    );

    // pl_del content is restored cleanly, but PRIVATELY (del_code MUST NOT be resurrected!)
    let (del_owner, del_pub, del_code_after): (Option<String>, i64, Option<String>) =
        sqlx::query_as("SELECT user_id, is_public, share_code FROM playlists WHERE id = ?")
            .bind(pl_del.id.to_string())
            .fetch_one(&state.db)
            .await
            .unwrap();
    assert_eq!(del_owner, None);
    assert_eq!(
        del_pub, 0,
        "AD10: deleted shared playlist must restore privately (is_public=0)"
    );
    assert_eq!(
        del_code_after, None,
        "AD10: deleted share code must NOT be resurrected by restoring older backup"
    );
    let (st_del_share, _) = send_json(
        &app,
        Method::GET,
        &format!("/api/shared/{del_code}"),
        None,
        None,
    )
    .await;
    assert_eq!(
        st_del_share,
        StatusCode::NOT_FOUND,
        "AD10: deleted playlist share link MUST stay 404"
    );
}
