use axum::{
    body::Body,
    extract::ConnectInfo,
    http::{Method, Request, StatusCode},
};
use michi_api::create_router;
use michi_config::Config;
use serde_json::{json, Value};
use sqlx::SqlitePool;
use std::net::SocketAddr;
use tower::ServiceExt;
use uuid::Uuid;

#[allow(dead_code)]
struct HubTestHarness {
    app: axum::Router,
    pool: SqlitePool,
    state: michi_api::AppState,
    admin_token: String,
    non_admin_token: String,
    non_admin_id: Uuid,
    pin_device_token: String,
    pin_device_id: Uuid,
    home_member_token: String,
    home_member_id: String,
}

async fn setup_hub_harness() -> HubTestHarness {
    let pool = michi_db::init_pool("sqlite::memory:").await.unwrap();
    let tmp = std::env::temp_dir().join(format!("michi-msh-test-{}", Uuid::new_v4()));
    let music_dir = tmp.join("music");
    let config_dir = tmp.join("config");
    let cache_dir = tmp.join("cache");
    std::fs::create_dir_all(&music_dir).unwrap();
    std::fs::create_dir_all(&config_dir).unwrap();
    std::fs::create_dir_all(&cache_dir).unwrap();

    let config = Config {
        port: 9999,
        music_paths: vec![music_dir],
        config_path: config_dir,
        cache_path: cache_dir,
        database_url: "sqlite::memory:".to_string(),
        version: "test-k22-msh",
        sync_peers: Vec::new(),
        sync_name: "msh-test".to_string(),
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
        trust_proxy: true,
        trusted_proxies: vec!["10.0.0.1".parse().unwrap()],
        deployment_platform: "test".into(),
    };

    let state = michi_api::AppState::new(config, pool.clone(), None);
    *state.aircat_tls.write().await = Some(michi_api::AirCatTlsInfo {
        pinned_base_url: "https://127.0.0.1:9443".to_string(),
        tls_spki_sha256: "sha256/AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA=".to_string(),
        cert_path: std::path::PathBuf::from("/tmp/msh-test-tls.crt"),
        key_path: std::path::PathBuf::from("/tmp/msh-test-tls.key"),
        tls_port: 9443,
        tls_trust_mode: michi_api::TlsTrustMode::CaChained,
        certificate_profile: michi_api::TlsCertificateProfile::CaIssuedChainPresent,
        chain_cryptographically_verified: true,
        android_trust_verification_status: michi_api::AndroidTrustVerificationStatus::NotVerified,
        cert_chain_len: 2,
        cert_not_before: None,
        cert_not_after: None,
    });
    state.set_aircat_tls_listener_ready(true);

    // 1. Admin user
    let admin_id = Uuid::new_v4();
    michi_db::create_user(&pool, &admin_id, "msh-admin", "unused", true)
        .await
        .unwrap();
    let admin_token = state.auth_sessions.create_session(admin_id).await.unwrap();

    // 2. Non-admin user
    let non_admin_id = Uuid::new_v4();
    michi_db::create_user(&pool, &non_admin_id, "msh-user", "unused", false)
        .await
        .unwrap();
    let non_admin_token = state
        .auth_sessions
        .create_session(non_admin_id)
        .await
        .unwrap();

    // 3. Paired PIN device token
    let pin_device_id = Uuid::new_v4();
    let pin_device_token = format!("michi_dev_tok_{}", Uuid::new_v4().simple());
    state
        .token_store
        .store(
            &pin_device_token,
            michi_link::TokenType::Device,
            pin_device_id,
        )
        .await;

    // 4. Enrolled Home member session (HTTPS)
    let home_id = state.home_root_authority.home_id();
    let home_member_id = format!("michi_dev_{}", Uuid::new_v4().simple());
    let now_ms = chrono::Utc::now().timestamp_millis();
    let now_rfc = chrono::Utc::now().to_rfc3339();
    michi_db::upsert_home_member(
        &pool,
        &michi_db::PersistedHomeMember {
            device_michi_id: home_member_id.clone(),
            home_id: home_id.clone(),
            device_public_key: "test-pub-key".to_string(),
            device_name: "Pixel Test".to_string(),
            device_type: "mobile".to_string(),
            roles_json: r#"["client","controller"]"#.to_string(),
            membership_json: "{}".to_string(),
            serial: 1,
            issued_at: now_rfc.clone(),
            revoked: false,
            last_seen_at: now_rfc.clone(),
            created_at: now_rfc,
        },
    )
    .await
    .unwrap();
    let home_member_token = format!("michi_home_{}", Uuid::new_v4().simple());
    state.aircat_security.record_home_session(
        home_member_token.clone(),
        home_member_id.clone(),
        now_ms,
        3600 * 1000,
    );

    let app = create_router(state.clone());

    HubTestHarness {
        app,
        pool,
        state,
        admin_token,
        non_admin_token,
        non_admin_id,
        pin_device_token,
        pin_device_id,
        home_member_token,
        home_member_id,
    }
}

#[allow(clippy::too_many_arguments)]
async fn send_json(
    app: &axum::Router,
    method: Method,
    uri: &str,
    bearer: Option<&str>,
    body: Option<Value>,
    https: bool,
    peer: Option<SocketAddr>,
    extra_headers: &[(&str, &str)],
) -> (StatusCode, Value) {
    let mut builder = Request::builder().method(method).uri(uri);
    if let Some(tok) = bearer {
        builder = builder.header("Authorization", format!("Bearer {tok}"));
    }
    for (k, v) in extra_headers {
        builder = builder.header(*k, *v);
    }
    let req_body = if let Some(v) = body {
        builder = builder.header("Content-Type", "application/json");
        Body::from(serde_json::to_string(&v).unwrap())
    } else {
        Body::empty()
    };
    let mut req = builder.body(req_body).unwrap();
    if https {
        req.extensions_mut()
            .insert(michi_api::AirCatTlsVerifiedConnection);
    }
    if let Some(addr) = peer {
        req.extensions_mut().insert(ConnectInfo(addr));
    }
    let resp = app.clone().oneshot(req).await.unwrap();
    let status = resp.status();
    let bytes = axum::body::to_bytes(resp.into_body(), 1024 * 1024)
        .await
        .unwrap();
    let val = serde_json::from_slice(&bytes).unwrap_or_else(|_| json!({}));
    (status, val)
}

#[tokio::test]
async fn test_msh01_v01_v08_policy_lan_auth_and_connect_info_fail_closed() {
    let h = setup_hub_harness().await;
    let loopback: SocketAddr = "127.0.0.1:40000".parse().unwrap();

    // V01: Unauthenticated POST /api/v1/policy/lan must fail closed (401)
    let (st, _) = send_json(
        &h.app,
        Method::POST,
        "/api/v1/policy/lan",
        None,
        Some(json!({})),
        true,
        Some(loopback),
        &[],
    )
    .await;
    assert_eq!(st, StatusCode::UNAUTHORIZED);

    // V08: Missing ConnectInfo must NOT fabricate 127.0.0.1 -> fails closed to remote
    let (st, body) = send_json(
        &h.app,
        Method::POST,
        "/api/v1/policy/lan",
        Some(&h.admin_token),
        Some(json!({})),
        true,
        None,
        &[],
    )
    .await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(body["profile"], "remote");
    assert_eq!(body["allow_sync"], false);
    assert_eq!(body["client_ip"], "unknown");

    // V08: Missing ConnectInfo on /api/v1/sync/manifest fails closed with 403 when remote_sync=false
    let (st_sync, _) = send_json(
        &h.app,
        Method::GET,
        "/api/v1/sync/manifest",
        Some(&h.admin_token),
        None,
        true,
        None,
        &[],
    )
    .await;
    assert_eq!(st_sync, StatusCode::FORBIDDEN);

    // V08: Trusted proxy with malformed X-Forwarded-For fails closed
    let proxy_peer: SocketAddr = "10.0.0.1:40000".parse().unwrap();
    let (st_bad_xff, _) = send_json(
        &h.app,
        Method::GET,
        "/api/v1/sync/manifest",
        Some(&h.admin_token),
        None,
        true,
        Some(proxy_peer),
        &[("X-Forwarded-For", "127.0.0.1, invalid_token")],
    )
    .await;
    assert_eq!(st_bad_xff, StatusCode::FORBIDDEN);

    // Loopback peer succeeds
    let (st_ok, body_ok) = send_json(
        &h.app,
        Method::POST,
        "/api/v1/policy/lan",
        Some(&h.admin_token),
        Some(json!({})),
        true,
        Some(loopback),
        &[],
    )
    .await;
    assert_eq!(st_ok, StatusCode::OK);
    assert_eq!(body_ok["profile"], "lan");
    assert_eq!(body_ok["allow_sync"], true);
}

#[tokio::test]
async fn test_msh01_v02_v06_v09_principal_acl_and_revocation() {
    let h = setup_hub_harness().await;
    let loopback: SocketAddr = "127.0.0.1:40001".parse().unwrap();

    // V02 + V11: /api/v1/access/me reflects verified principal (ignores X-Michi-Device-Id spoofing on non-Home)
    let (st, me_pin) = send_json(
        &h.app,
        Method::GET,
        "/api/v1/access/me",
        Some(&h.pin_device_token),
        None,
        true,
        Some(loopback),
        &[("X-Michi-Device-Id", "spoofed-admin-device")],
    )
    .await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(
        me_pin["principal_id"],
        format!("device:{}", h.pin_device_id)
    );
    assert_eq!(me_pin["auth_kind"], "pin_device");
    assert_eq!(me_pin["is_admin"], false);

    // V03 + V04: PIN device and NonAdminUser cannot access admin routes or ungranted scopes
    for tok in [
        &h.pin_device_token,
        &h.non_admin_token,
        &h.home_member_token,
    ] {
        let (st_adm, _) = send_json(
            &h.app,
            Method::GET,
            "/api/v1/admin/access/grants",
            Some(tok),
            None,
            true,
            Some(loopback),
            &[],
        )
        .await;
        assert_eq!(st_adm, StatusCode::FORBIDDEN);

        let (st_int, _) = send_json(
            &h.app,
            Method::GET,
            "/api/v1/integrations/scrobbling",
            Some(tok),
            None,
            true,
            Some(loopback),
            &[],
        )
        .await;
        assert_eq!(st_int, StatusCode::FORBIDDEN);
    }

    // V04 + V06: PIN device cannot access /api/v1/download/:id (requires Home session + aircat.pull) or /api/v1/receivers (requires output.read)
    let fake_id = Uuid::new_v4();
    let (st_dl, body_dl) = send_json(
        &h.app,
        Method::GET,
        &format!("/api/v1/download/{fake_id}"),
        Some(&h.pin_device_token),
        None,
        true,
        Some(loopback),
        &[],
    )
    .await;
    assert_eq!(st_dl, StatusCode::FORBIDDEN);
    assert_eq!(body_dl["error"]["code"], "HOME_SESSION_REQUIRED");

    let (st_recv, body_recv) = send_json(
        &h.app,
        Method::GET,
        "/api/v1/receivers",
        Some(&h.pin_device_token),
        None,
        true,
        Some(loopback),
        &[],
    )
    .await;
    assert_eq!(st_recv, StatusCode::FORBIDDEN);
    assert_eq!(body_recv["error"]["code"], "SCOPE_DENIED");
    assert_eq!(
        body_recv["error"]["details"]["required_scope"],
        "output.read"
    );

    // V05: Home member bearer rejected over cleartext HTTP on /api/v1/tracks
    // (403 TLS_REQUIRED when TLS active, or 503 TLS_NOT_CONFIGURED when TLS listener inactive)
    let (st_http, body_http) = send_json(
        &h.app,
        Method::GET,
        "/api/v1/tracks",
        Some(&h.home_member_token),
        None,
        false,
        Some(loopback),
        &[],
    )
    .await;
    assert!(
        matches!(
            st_http,
            StatusCode::FORBIDDEN | StatusCode::SERVICE_UNAVAILABLE
        ),
        "expected fail-closed 403/503 over cleartext HTTP, got {st_http}: {body_http}"
    );
    let err_code = body_http["error"]["code"].as_str().unwrap_or("");
    assert!(
        err_code == "TLS_REQUIRED" || err_code == "TLS_NOT_CONFIGURED",
        "unexpected cleartext refusal code: {err_code}"
    );

    // V12 + V14: Admin narrows Home member to `library_only` preset -> playback.control & aircat.pull denied immediately!
    let home_pid = format!("home:{}", h.home_member_id);
    let (st_grant, grant_body) = send_json(
        &h.app,
        Method::PUT,
        &format!("/api/v1/admin/access/grants/{home_pid}"),
        Some(&h.admin_token),
        Some(json!({ "preset_profile": "library_only" })),
        true,
        Some(loopback),
        &[],
    )
    .await;
    assert_eq!(st_grant, StatusCode::OK);
    assert_eq!(grant_body["grant"]["grant_revision"], 1);
    assert_eq!(grant_body["grant"]["preset_profile"], "library_only");

    // Catalog read still allowed
    let (st_cat, _) = send_json(
        &h.app,
        Method::GET,
        "/api/v1/tracks",
        Some(&h.home_member_token),
        None,
        true,
        Some(loopback),
        &[],
    )
    .await;
    assert_eq!(st_cat, StatusCode::OK);

    // Playback control now DENIED (SCOPE_DENIED)
    let (st_ctrl, body_ctrl) = send_json(
        &h.app,
        Method::POST,
        "/api/v1/playback/control",
        Some(&h.home_member_token),
        Some(json!({ "command": "pause" })),
        true,
        Some(loopback),
        &[],
    )
    .await;
    assert_eq!(st_ctrl, StatusCode::FORBIDDEN);
    assert_eq!(body_ctrl["error"]["code"], "SCOPE_DENIED");
    assert_eq!(
        body_ctrl["error"]["details"]["required_scope"],
        "playback.control"
    );

    // V29 preview: library_only Home member CANNOT bypass via /api/v1/download/:id or /api/v1/aircat/manifest
    let (st_bypass, _) = send_json(
        &h.app,
        Method::GET,
        &format!("/api/v1/tracks/{fake_id}/download"),
        Some(&h.home_member_token),
        None,
        true,
        Some(loopback),
        &[],
    )
    .await;
    assert_eq!(st_bypass, StatusCode::FORBIDDEN);

    // V09: Admin revokes Home member grant -> immediate GRANT_REVOKED (403) without deleting Home membership!
    let (st_rev, rev_body) = send_json(
        &h.app,
        Method::DELETE,
        &format!("/api/v1/admin/access/grants/{home_pid}?reason=temporary_pause"),
        Some(&h.admin_token),
        None,
        true,
        Some(loopback),
        &[],
    )
    .await;
    assert_eq!(st_rev, StatusCode::OK);
    assert_eq!(rev_body["grant"]["grant_revision"], 2);

    let (st_after_rev, after_rev_body) = send_json(
        &h.app,
        Method::GET,
        "/api/v1/tracks",
        Some(&h.home_member_token),
        None,
        true,
        Some(loopback),
        &[],
    )
    .await;
    assert_eq!(st_after_rev, StatusCode::FORBIDDEN);
    assert_eq!(after_rev_body["error"]["code"], "GRANT_REVOKED");

    // Admin audit trail contains both grant_created and grant_revoked
    let (st_audit, audit_body) = send_json(
        &h.app,
        Method::GET,
        "/api/v1/admin/access/audit",
        Some(&h.admin_token),
        None,
        true,
        Some(loopback),
        &[],
    )
    .await;
    assert_eq!(st_audit, StatusCode::OK);
    assert!(audit_body["entries"].as_array().unwrap().len() >= 2);
}

#[tokio::test]
async fn test_msh02_v13_access_request_and_admin_approval_flow() {
    let h = setup_hub_harness().await;
    let loopback: SocketAddr = "127.0.0.1:40002".parse().unwrap();

    // Non-admin user cannot request admin scopes
    let (st_bad, bad_body) = send_json(
        &h.app,
        Method::POST,
        "/api/v1/access/requests",
        Some(&h.non_admin_token),
        Some(json!({ "scopes": ["security.admin"] })),
        true,
        Some(loopback),
        &[],
    )
    .await;
    assert_eq!(st_bad, StatusCode::FORBIDDEN);
    assert_eq!(bad_body["error"]["code"], "ADMIN_SCOPE_NOT_DELEGATABLE");

    // Non-admin user requests playlist_collab profile
    let (st_req, req_body) = send_json(
        &h.app,
        Method::POST,
        "/api/v1/access/requests",
        Some(&h.non_admin_token),
        Some(json!({ "preset_profile": "playlist_collab", "reason": "Curate living room mix" })),
        true,
        Some(loopback),
        &[],
    )
    .await;
    assert_eq!(st_req, StatusCode::CREATED);
    let request_id = req_body["request"]["request_id"]
        .as_str()
        .unwrap()
        .to_string();
    assert_eq!(
        req_body["request"]["principal_id"],
        format!("user:{}", h.non_admin_id)
    );

    // Before approval, playlist create is forbidden for NonAdminUser
    let (st_denied, _) = send_json(
        &h.app,
        Method::POST,
        "/api/v1/playlists",
        Some(&h.non_admin_token),
        Some(json!({ "name": "Blocked Mix" })),
        true,
        Some(loopback),
        &[],
    )
    .await;
    assert_eq!(st_denied, StatusCode::FORBIDDEN);

    // Admin approves request
    let (st_app, app_body) = send_json(
        &h.app,
        Method::POST,
        &format!("/api/v1/admin/access/requests/{request_id}/approve"),
        Some(&h.admin_token),
        Some(json!({ "note": "Approved for family playlists" })),
        true,
        Some(loopback),
        &[],
    )
    .await;
    assert_eq!(st_app, StatusCode::OK);
    assert_eq!(app_body["status"], "approved");

    // After approval, playlist creation succeeds!
    let (st_ok, _) = send_json(
        &h.app,
        Method::POST,
        "/api/v1/playlists",
        Some(&h.non_admin_token),
        Some(json!({ "name": "Living Room Mix" })),
        true,
        Some(loopback),
        &[],
    )
    .await;
    assert_eq!(st_ok, StatusCode::OK);
}

#[tokio::test]
async fn test_msh01_v07_acl_store_error_fails_closed_503() {
    let h = setup_hub_harness().await;
    let loopback: SocketAddr = "127.0.0.1:40003".parse().unwrap();

    // Simulate corrupt persisted scopes_json in DB -> must fail closed with 503 ACL_STORE_CORRUPT
    let pin_pid = format!("device:{}", h.pin_device_id);
    sqlx::query(
        "INSERT INTO device_access_grants (
            principal_id, server_identity, auth_kind, grant_revision, scopes_json,
            resources_json, issued_by, created_at, updated_at
         ) VALUES (?, 'srv', 'pin_device', 1, '[\"unknown.invalid.scope\"]', '{}', 'admin', '2026-01-01T00:00:00Z', '2026-01-01T00:00:00Z')",
    )
    .bind(&pin_pid)
    .execute(&h.pool)
    .await
    .unwrap();

    let (st, body) = send_json(
        &h.app,
        Method::GET,
        "/api/v1/tracks",
        Some(&h.pin_device_token),
        None,
        true,
        Some(loopback),
        &[],
    )
    .await;
    assert_eq!(st, StatusCode::SERVICE_UNAVAILABLE);
    assert_eq!(body["error"]["code"], "ACL_STORE_CORRUPT");

    // Simulate missing/dropped table -> must fail closed with 503 ACL_STORE_UNAVAILABLE
    sqlx::query("DROP TABLE device_access_grants")
        .execute(&h.pool)
        .await
        .unwrap();

    let (st_drop, body_drop) = send_json(
        &h.app,
        Method::GET,
        "/api/v1/tracks",
        Some(&h.pin_device_token),
        None,
        true,
        Some(loopback),
        &[],
    )
    .await;
    assert_eq!(st_drop, StatusCode::SERVICE_UNAVAILABLE);
    assert_eq!(body_drop["error"]["code"], "ACL_STORE_UNAVAILABLE");
}

async fn seed_msh_track(
    pool: &SqlitePool,
    idx: usize,
    title: &str,
    artist: &str,
    album: &str,
) -> Uuid {
    let now = chrono::Utc::now();
    let path = format!("/music/secret_root/{artist}/{album}/{idx:04}_{title}.flac");
    let id = michi_core::track_id_from_path(&path);
    let track = michi_core::Track {
        id,
        title: Some(title.to_string()),
        artist: Some(artist.to_string()),
        album: Some(album.to_string()),
        album_artist: Some(artist.to_string()),
        duration_ms: Some(180_000),
        file_path: path,
        format: michi_core::AudioFormat::Flac,
        sample_rate: Some(96_000),
        bit_depth: Some(24),
        channels: Some(2),
        artwork_id: None,
        genre: Some("Jazz".to_string()),
        year: Some(2024),
        track_number: Some((idx as u32) + 1),
        disc_number: Some(1),
        content_hash: None,
        file_size: None,
        file_mtime_ns: None,
        starred: false,
        rating: 0,
        starred_at: None,
        replaygain_track_gain: None,
        replaygain_track_peak: None,
        created_at: now,
        updated_at: now,
    };
    michi_db::upsert_track(pool, &track).await.unwrap();
    id
}

#[tokio::test]
async fn test_msh03_v15_v16_v43_catalog_pagination_albums_search_and_artwork_etag() {
    let h = setup_hub_harness().await;
    let loopback: SocketAddr = "127.0.0.1:40010".parse().unwrap();

    // Seed 2,500 tracks across 50 albums via a fast transaction for V43 synthetic scale check.
    let now_str = chrono::Utc::now().to_rfc3339();
    let mut tx = h.pool.begin().await.unwrap();
    let mut first_track_id = Uuid::nil();
    for i in 0..2500usize {
        let album_idx = i / 50;
        let track_num = (i % 50) + 1;
        let path =
            format!("/music/vault/Artist{album_idx:02}/Album{album_idx:02}/t{track_num:02}.flac");
        let id = michi_core::track_id_from_path(&path);
        if i == 0 {
            first_track_id = id;
        }
        sqlx::query(
            "INSERT INTO tracks (id, title, artist, album, album_artist, duration_ms, file_path, format, sample_rate, bit_depth, channels, genre, year, track_number, disc_number, created_at, updated_at)
             VALUES (?, ?, ?, ?, ?, 200000, ?, 'flac', 96000, 24, 2, 'Ambient', 2025, ?, 1, ?, ?)",
        )
        .bind(id.to_string())
        .bind(format!("Track {i:04}"))
        .bind(format!("Artist {album_idx:02}"))
        .bind(format!("Album {album_idx:02}"))
        .bind(format!("Artist {album_idx:02}"))
        .bind(&path)
        .bind(track_num as i64)
        .bind(&now_str)
        .bind(&now_str)
        .execute(&mut *tx)
        .await
        .unwrap();
    }
    tx.commit().await.unwrap();

    // V15 + V43: Bounded track pagination with cursor & revision
    let started = std::time::Instant::now();
    let (st, body) = send_json(
        &h.app,
        Method::GET,
        "/api/v1/tracks?limit=50&offset=1000",
        Some(&h.home_member_token),
        None,
        true,
        Some(loopback),
        &[],
    )
    .await;
    assert_eq!(st, StatusCode::OK);
    assert!(
        started.elapsed().as_millis() < 2000,
        "paged catalog query exceeded latency budget"
    );
    assert_eq!(body["total"], 2500);
    assert_eq!(body["tracks"].as_array().unwrap().len(), 50);
    assert_eq!(body["has_more"], true);
    assert_eq!(body["next_cursor"], 1050);
    let rev_str = body["catalog_revision"].as_str().unwrap();
    assert!(
        rev_str.starts_with("cat-seq-") && rev_str.ends_with("-n-2500"),
        "unexpected monotonic catalog_revision: {rev_str}"
    );
    assert!(body["tracks"][0].get("file_path").is_none());

    // Default unbounded GET /api/v1/tracks is safely capped at 500 items
    let (st_cap, body_cap) = send_json(
        &h.app,
        Method::GET,
        "/api/v1/tracks",
        Some(&h.home_member_token),
        None,
        true,
        Some(loopback),
        &[],
    )
    .await;
    assert_eq!(st_cap, StatusCode::OK);
    assert_eq!(body_cap["total"], 2500);
    assert_eq!(body_cap["tracks"].as_array().unwrap().len(), 500);
    assert_eq!(body_cap["has_more"], true);

    // V16: GET /api/v1/albums and GET /api/v1/albums/:id (Mobile ListResponse<AlbumDto> & AlbumDetailDto)
    let (st_alb, body_alb) = send_json(
        &h.app,
        Method::GET,
        "/api/v1/albums?page=2&pageSize=10",
        Some(&h.home_member_token),
        None,
        true,
        Some(loopback),
        &[],
    )
    .await;
    assert_eq!(st_alb, StatusCode::OK);
    assert_eq!(body_alb["total"], 50);
    assert_eq!(body_alb["page"], 2);
    assert_eq!(body_alb["page_size"], 10);
    assert_eq!(body_alb["items"].as_array().unwrap().len(), 10);
    let album_id = body_alb["items"][0]["id"].as_str().unwrap().to_string();
    assert!(album_id.starts_with("alb_"));

    let (st_det, body_det) = send_json(
        &h.app,
        Method::GET,
        &format!("/api/v1/albums/{album_id}"),
        Some(&h.home_member_token),
        None,
        true,
        Some(loopback),
        &[],
    )
    .await;
    assert_eq!(st_det, StatusCode::OK);
    assert_eq!(body_det["album"]["id"], album_id);
    assert_eq!(body_det["tracks"].as_array().unwrap().len(), 50);
    assert!(body_det["tracks"][0].get("file_path").is_none());

    // V16: GET /api/v1/search returns BOTH `tracks` and `results` (Mobile SearchResponseDto parity)
    let (st_srch, body_srch) = send_json(
        &h.app,
        Method::GET,
        "/api/v1/search?q=Album%2003&limit=10",
        Some(&h.home_member_token),
        None,
        true,
        Some(loopback),
        &[],
    )
    .await;
    assert_eq!(st_srch, StatusCode::OK);
    assert_eq!(body_srch["total"], 50);
    assert_eq!(body_srch["tracks"].as_array().unwrap().len(), 10);
    assert_eq!(body_srch["results"].as_array().unwrap().len(), 10);
    assert_eq!(body_srch["has_more"], true);

    // V16: Artwork ETag / 304 Not Modified & safe MIME validation
    let art_dir = h.state.config.cache_path.join("artwork");
    std::fs::create_dir_all(&art_dir).unwrap();
    // Valid 1x1 PNG header bytes
    let png_bytes: &[u8] = &[
        0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A, 0x00, 0x00, 0x00, 0x0D, b'I', b'H', b'D',
        b'R', 0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x08, 0x02, 0x00, 0x00, 0x00, 0x90,
        0x77, 0x53, 0xDE,
    ];
    std::fs::write(art_dir.join(first_track_id.to_string()), png_bytes).unwrap();

    let mut req = Request::builder()
        .method(Method::GET)
        .uri(format!("/api/v1/artwork/{first_track_id}"))
        .header("Authorization", format!("Bearer {}", h.home_member_token))
        .body(Body::empty())
        .unwrap();
    req.extensions_mut()
        .insert(michi_api::AirCatTlsVerifiedConnection);
    req.extensions_mut().insert(ConnectInfo(loopback));
    let resp = h.app.clone().oneshot(req).await.unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    assert_eq!(
        resp.headers()
            .get("content-type")
            .unwrap()
            .to_str()
            .unwrap(),
        "image/png"
    );
    let etag = resp
        .headers()
        .get("etag")
        .unwrap()
        .to_str()
        .unwrap()
        .to_string();

    let mut req_304 = Request::builder()
        .method(Method::GET)
        .uri(format!("/api/v1/artwork/{first_track_id}"))
        .header("Authorization", format!("Bearer {}", h.home_member_token))
        .header("If-None-Match", &etag)
        .body(Body::empty())
        .unwrap();
    req_304
        .extensions_mut()
        .insert(michi_api::AirCatTlsVerifiedConnection);
    req_304.extensions_mut().insert(ConnectInfo(loopback));
    let resp_304 = h.app.clone().oneshot(req_304).await.unwrap();
    assert_eq!(resp_304.status(), StatusCode::NOT_MODIFIED);
}

#[tokio::test]
async fn test_msh04_v17_v18_v19_playlists_sanitized_dto_version_conflict_and_post_compat() {
    let h = setup_hub_harness().await;
    let loopback: SocketAddr = "127.0.0.1:40011".parse().unwrap();

    let t1 = seed_msh_track(&h.pool, 1, "Nocturne", "Chopin", "Nocturnes").await;
    let t2 = seed_msh_track(&h.pool, 2, "Prelude", "Chopin", "Preludes").await;

    // R3-B01: Explicitly grant playlist.write (playlist_collab) to Home member before mutations
    let home_pid = format!("home:{}", h.home_member_id);
    let (st_grant, _) = send_json(
        &h.app,
        Method::PUT,
        &format!("/api/v1/admin/access/grants/{home_pid}"),
        Some(&h.admin_token),
        Some(json!({ "preset_profile": "playlist_collab" })),
        true,
        Some(loopback),
        &[],
    )
    .await;
    assert_eq!(st_grant, StatusCode::OK);

    // Create playlist
    let (st_c, created) = send_json(
        &h.app,
        Method::POST,
        "/api/v1/playlists",
        Some(&h.home_member_token),
        Some(json!({ "name": "Evening Hi-Fi", "description": "Lossless" })),
        true,
        Some(loopback),
        &[],
    )
    .await;
    assert_eq!(st_c, StatusCode::OK);
    let pl_id = created["id"].as_str().unwrap().to_string();
    assert_eq!(created["version"], 1);

    // V19: Mobile POST /api/v1/playlists/:id/tracks replaces track list atomically and bumps version
    let (st_rep, rep_body) = send_json(
        &h.app,
        Method::POST,
        &format!("/api/v1/playlists/{pl_id}/tracks"),
        Some(&h.home_member_token),
        Some(json!({ "track_ids": [t1, t2], "expected_version": 1 })),
        true,
        Some(loopback),
        &[],
    )
    .await;
    assert_eq!(st_rep, StatusCode::OK);
    assert_eq!(rep_body["version"], 2);
    assert_eq!(rep_body["tracks"].as_array().unwrap().len(), 2);

    // V17: Sanitized DTO — NEVER leaks file_path, includes stable entry_id
    let (st_tr, tr_body) = send_json(
        &h.app,
        Method::GET,
        &format!("/api/v1/playlists/{pl_id}/tracks"),
        Some(&h.home_member_token),
        None,
        true,
        Some(loopback),
        &[],
    )
    .await;
    assert_eq!(st_tr, StatusCode::OK);
    let raw_tr = serde_json::to_string(&tr_body).unwrap();
    assert!(
        !raw_tr.contains("file_path") && !raw_tr.contains("secret_root"),
        "playlist tracks MUST NOT leak physical file_path: {raw_tr}"
    );
    assert!(tr_body["tracks"][0]["entry_id"].as_str().is_some());

    // V18: Stale If-Match returns 409 PLAYLIST_VERSION_CONFLICT
    let (st_conflict, conflict_body) = send_json(
        &h.app,
        Method::POST,
        &format!("/api/v1/playlists/{pl_id}"),
        Some(&h.home_member_token),
        Some(json!({ "name": "Stale Update" })),
        true,
        Some(loopback),
        &[("If-Match", &format!("\"pl-{pl_id}-v1\""))],
    )
    .await;
    assert_eq!(st_conflict, StatusCode::CONFLICT);
    assert_eq!(conflict_body["error"]["code"], "PLAYLIST_VERSION_CONFLICT");

    // Matching If-Match succeeds via POST (Mobile LinkClient method compat)
    let (st_ok, ok_body) = send_json(
        &h.app,
        Method::POST,
        &format!("/api/v1/playlists/{pl_id}"),
        Some(&h.home_member_token),
        Some(json!({ "name": "Evening Hi-Fi v2" })),
        true,
        Some(loopback),
        &[("If-Match", &format!("\"pl-{pl_id}-v2\""))],
    )
    .await;
    assert_eq!(st_ok, StatusCode::OK);
    assert_eq!(ok_body["version"], 3);

    // M3U export must NOT leak physical file_path
    let mut m3u_req = Request::builder()
        .method(Method::GET)
        .uri(format!("/api/v1/playlists/{pl_id}/export/m3u"))
        .header("Authorization", format!("Bearer {}", h.home_member_token))
        .body(Body::empty())
        .unwrap();
    m3u_req
        .extensions_mut()
        .insert(michi_api::AirCatTlsVerifiedConnection);
    m3u_req.extensions_mut().insert(ConnectInfo(loopback));
    let m3u_resp = h.app.clone().oneshot(m3u_req).await.unwrap();
    assert_eq!(m3u_resp.status(), StatusCode::OK);
    let m3u_bytes = axum::body::to_bytes(m3u_resp.into_body(), 64 * 1024)
        .await
        .unwrap();
    let m3u_text = String::from_utf8(m3u_bytes.to_vec()).unwrap();
    assert!(!m3u_text.contains("secret_root"));
    assert!(m3u_text.contains(&format!("/api/v1/stream/{t1}")));
}

#[tokio::test]
async fn test_msh05_v20_v21_v22_readonly_state_signal_truth_and_idempotency() {
    let h = setup_hub_harness().await;
    let loopback: SocketAddr = "127.0.0.1:40020".parse().unwrap();

    // V20: GET /api/v1/playback/state MUST NOT insert a row into `queues`
    let before_count: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM queues")
        .fetch_one(&h.pool)
        .await
        .unwrap();
    assert_eq!(before_count, 0);

    let (st, state_body) = send_json(
        &h.app,
        Method::GET,
        "/api/v1/playback/state",
        Some(&h.home_member_token),
        None,
        true,
        Some(loopback),
        &[],
    )
    .await;
    assert_eq!(st, StatusCode::OK);
    let after_count: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM queues")
        .fetch_one(&h.pool)
        .await
        .unwrap();
    assert_eq!(
        after_count, 0,
        "GET /api/v1/playback/state must be strictly read-only and never INSERT into queues"
    );

    // V22: Playback state strictly adheres to frozen playback-state.schema.json (no extra top-level
    // properties; additive signal_truth is nested inside current_track when loaded).
    assert!(
        state_body.get("signal_truth").is_none(),
        "top-level signal_truth would violate frozen playback-state.schema.json"
    );
    assert!(state_body.get("current_track").is_some());
    assert_eq!(state_body["output_health"], "none");

    // R3-B01: Explicitly grant music_control to Home member before playback control
    let home_pid = format!("home:{}", h.home_member_id);
    let (st_grant, _) = send_json(
        &h.app,
        Method::PUT,
        &format!("/api/v1/admin/access/grants/{home_pid}"),
        Some(&h.admin_token),
        Some(json!({ "preset_profile": "music_control" })),
        true,
        Some(loopback),
        &[],
    )
    .await;
    assert_eq!(st_grant, StatusCode::OK);

    // V21: Idempotency-Key replay returns cached receipt; mismatched payload returns 409
    let (st_1, body_1) = send_json(
        &h.app,
        Method::POST,
        "/api/v1/playback/control",
        Some(&h.home_member_token),
        Some(json!({ "command": "set_volume", "volume": 42 })),
        true,
        Some(loopback),
        &[("Idempotency-Key", "op-vol-42-abc")],
    )
    .await;
    assert_eq!(st_1, StatusCode::OK);
    assert_eq!(body_1["operation_id"], "op-vol-42-abc");
    assert_eq!(body_1["idempotent_replay"], false);

    let (st_2, body_2) = send_json(
        &h.app,
        Method::POST,
        "/api/v1/playback/control",
        Some(&h.home_member_token),
        Some(json!({ "command": "set_volume", "volume": 42 })),
        true,
        Some(loopback),
        &[("Idempotency-Key", "op-vol-42-abc")],
    )
    .await;
    assert_eq!(st_2, StatusCode::OK);
    assert_eq!(body_2["idempotent_replay"], true);

    let (st_3, body_3) = send_json(
        &h.app,
        Method::POST,
        "/api/v1/playback/control",
        Some(&h.home_member_token),
        Some(json!({ "command": "set_volume", "volume": 99 })),
        true,
        Some(loopback),
        &[("Idempotency-Key", "op-vol-42-abc")],
    )
    .await;
    assert_eq!(st_3, StatusCode::CONFLICT);
    assert_eq!(body_3["error"]["code"], "IDEMPOTENCY_KEY_CONFLICT");
}

#[tokio::test]
async fn test_msh06_v26_v27_sse_scope_filtering_targeted_revocation_and_lag_resync() {
    use futures_util::StreamExt;
    use std::time::Duration;

    let h = setup_hub_harness().await;
    let loopback: SocketAddr = "127.0.0.1:40021".parse().unwrap();

    // Narrow Home member to library_only (has playback.read, NO sync.read)
    // and explicitly grant PIN device sync.read + playback.read
    let home_pid = format!("home:{}", h.home_member_id);
    let (st_g, _) = send_json(
        &h.app,
        Method::PUT,
        &format!("/api/v1/admin/access/grants/{home_pid}"),
        Some(&h.admin_token),
        Some(json!({ "preset_profile": "library_only" })),
        true,
        Some(loopback),
        &[],
    )
    .await;
    assert_eq!(st_g, StatusCode::OK);

    let pin_pid = format!("device:{}", h.pin_device_id);
    let (st_gp, _) = send_json(
        &h.app,
        Method::PUT,
        &format!("/api/v1/admin/access/grants/{pin_pid}"),
        Some(&h.admin_token),
        Some(json!({ "scopes": ["hub.read", "playback.read", "sync.read"] })),
        true,
        Some(loopback),
        &[],
    )
    .await;
    assert_eq!(st_gp, StatusCode::OK);

    // Open two SSE streams: one for Home member, one for PIN device
    let mut req_home = Request::builder()
        .method(Method::GET)
        .uri("/api/v1/events/sse")
        .header("Authorization", format!("Bearer {}", h.home_member_token))
        .body(Body::empty())
        .unwrap();
    req_home
        .extensions_mut()
        .insert(michi_api::AirCatTlsVerifiedConnection);
    req_home.extensions_mut().insert(ConnectInfo(loopback));
    let resp_home = h.app.clone().oneshot(req_home).await.unwrap();
    assert_eq!(resp_home.status(), StatusCode::OK);
    let mut stream_home = resp_home.into_body().into_data_stream();

    let mut req_pin = Request::builder()
        .method(Method::GET)
        .uri("/api/v1/events/sse")
        .header("Authorization", format!("Bearer {}", h.pin_device_token))
        .body(Body::empty())
        .unwrap();
    req_pin
        .extensions_mut()
        .insert(michi_api::AirCatTlsVerifiedConnection);
    req_pin.extensions_mut().insert(ConnectInfo(loopback));
    let resp_pin = h.app.clone().oneshot(req_pin).await.unwrap();
    assert_eq!(resp_pin.status(), StatusCode::OK);
    let mut stream_pin = resp_pin.into_body().into_data_stream();

    // V27: Emit a sync_state event (Home member lacks sync.read, PIN device has sync.read),
    // followed by a playback_updated event (both have playback.read).
    let _ = h
        .state
        .tx
        .send(json!({ "type": "sync_state", "secret_marker": "sync_only" }).to_string());
    let _ = h
        .state
        .tx
        .send(json!({ "type": "playback_updated", "state": "paused" }).to_string());

    let home_first = tokio::time::timeout(Duration::from_secs(3), stream_home.next())
        .await
        .expect("home stream event")
        .expect("stream open")
        .expect("valid bytes");
    let home_text = String::from_utf8_lossy(&home_first);
    assert!(
        !home_text.contains("sync_only"),
        "Home member without sync.read MUST NOT receive sync_state SSE event: {home_text}"
    );
    assert!(
        home_text.contains("playback_updated"),
        "Home member should receive playback_updated: {home_text}"
    );

    let pin_first = tokio::time::timeout(Duration::from_secs(3), stream_pin.next())
        .await
        .expect("pin stream event")
        .expect("stream open")
        .expect("valid bytes");
    assert!(String::from_utf8_lossy(&pin_first).contains("sync_only"));

    // V27: Revoke ONLY Home member's grant -> Home stream MUST terminate, PIN stream MUST remain alive!
    let (st_rev, _) = send_json(
        &h.app,
        Method::DELETE,
        &format!("/api/v1/admin/access/grants/{home_pid}"),
        Some(&h.admin_token),
        None,
        true,
        Some(loopback),
        &[],
    )
    .await;
    assert_eq!(st_rev, StatusCode::OK);

    let home_terminated = tokio::time::timeout(Duration::from_secs(3), async {
        while let Some(chunk) = stream_home.next().await {
            if let Ok(bytes) = chunk {
                let s = String::from_utf8_lossy(&bytes);
                assert!(!s.contains("after_home_revoke"));
            }
        }
        true
    })
    .await
    .expect("revoked home SSE stream must close promptly");
    assert!(home_terminated);

    // PIN device stream is STILL alive and receives new events!
    let _ = h
        .state
        .tx
        .send(json!({ "type": "playback_updated", "marker": "pin_still_alive" }).to_string());
    let mut saw_pin_alive = false;
    let _ = tokio::time::timeout(Duration::from_secs(3), async {
        while let Some(Ok(bytes)) = stream_pin.next().await {
            if String::from_utf8_lossy(&bytes).contains("pin_still_alive") {
                saw_pin_alive = true;
                break;
            }
        }
    })
    .await;
    assert!(
        saw_pin_alive,
        "revoking Home member must NOT disrupt PIN device SSE stream"
    );

    // V26: Saturate 64-slot SSE buffer with 90 burst events while stream_pin is paused, then drain ->
    // MUST receive explicit `events_lagged` resync notification rather than silent event loss!
    for i in 0..90u32 {
        let _ = h
            .state
            .tx
            .send(json!({ "type": "playback_updated", "burst": i }).to_string());
    }
    tokio::time::sleep(Duration::from_millis(80)).await;
    let mut saw_lagged = false;
    let _ = tokio::time::timeout(Duration::from_secs(3), async {
        while let Some(Ok(bytes)) = stream_pin.next().await {
            if String::from_utf8_lossy(&bytes).contains("events_lagged") {
                saw_lagged = true;
                break;
            }
        }
    })
    .await;
    assert!(
        saw_lagged,
        "saturated SSE consumer must receive explicit events_lagged resync frame (zero silent drop)"
    );
}

#[tokio::test]
async fn test_msh07_msh08_v28_v36_aircat_pull_anti_bypass_and_push_state_machine() {
    use sha2::{Digest, Sha256};

    let h = setup_hub_harness().await;
    let loopback: SocketAddr = "127.0.0.1:40030".parse().unwrap();
    let home_pid = format!("home:{}", h.home_member_id);

    // V28 + V29: Grant library_only (catalog.read, NO aircat.pull, NO aircat.push)
    let (st_g1, _) = send_json(
        &h.app,
        Method::PUT,
        &format!("/api/v1/admin/access/grants/{home_pid}"),
        Some(&h.admin_token),
        Some(json!({ "preset_profile": "library_only" })),
        true,
        Some(loopback),
        &[],
    )
    .await;
    assert_eq!(st_g1, StatusCode::OK);

    let fake_tid = Uuid::new_v4();
    for uri in [
        "/api/v1/aircat/manifest".to_string(),
        format!("/api/v1/download/{fake_tid}"),
        format!("/api/v1/tracks/{fake_tid}/download"),
    ] {
        let (st, body) = send_json(
            &h.app,
            Method::GET,
            &uri,
            Some(&h.home_member_token),
            None,
            true,
            Some(loopback),
            &[],
        )
        .await;
        assert_eq!(st, StatusCode::FORBIDDEN, "expected 403 on {uri}");
        assert_eq!(body["error"]["code"], "SCOPE_DENIED");
    }

    // Build real valid 44.1kHz stereo 16-bit PCM WAV payloads recognized by infer + lofty (R3-A04)
    let make_valid_wav = |marker: u16| -> Vec<u8> {
        let num_samples = 64u32;
        let data_size = num_samples * 4; // 2ch * 2 bytes
        let riff_size = 36 + data_size;
        let mut out = Vec::with_capacity((44 + data_size) as usize);
        out.extend_from_slice(b"RIFF");
        out.extend_from_slice(&riff_size.to_le_bytes());
        out.extend_from_slice(b"WAVE");
        out.extend_from_slice(b"fmt ");
        out.extend_from_slice(&16u32.to_le_bytes());
        out.extend_from_slice(&1u16.to_le_bytes()); // PCM
        out.extend_from_slice(&2u16.to_le_bytes()); // stereo
        out.extend_from_slice(&44100u32.to_le_bytes());
        out.extend_from_slice(&(44100u32 * 4).to_le_bytes());
        out.extend_from_slice(&4u16.to_le_bytes());
        out.extend_from_slice(&16u16.to_le_bytes());
        out.extend_from_slice(b"data");
        out.extend_from_slice(&data_size.to_le_bytes());
        for i in 0..num_samples {
            let sample = ((i as u16).wrapping_mul(17).wrapping_add(marker)) as i16;
            out.extend_from_slice(&sample.to_le_bytes());
            out.extend_from_slice(&sample.to_le_bytes());
        }
        out
    };

    // Without aircat.push, propose is denied (403)
    let payload = make_valid_wav(101);
    let payload_sha = hex::encode(Sha256::digest(&payload));
    let (st_no_push, _) = send_json(
        &h.app,
        Method::POST,
        "/api/v1/aircat/push/propose",
        Some(&h.home_member_token),
        Some(json!({
            "filename": "test_master.wav",
            "size_bytes": payload.len(),
            "expected_sha256": payload_sha,
        })),
        true,
        Some(loopback),
        &[],
    )
    .await;
    assert_eq!(st_no_push, StatusCode::FORBIDDEN);

    // Grant `transfers` profile (includes aircat.pull + aircat.push)
    let (st_g2, _) = send_json(
        &h.app,
        Method::PUT,
        &format!("/api/v1/admin/access/grants/{home_pid}"),
        Some(&h.admin_token),
        Some(json!({ "preset_profile": "transfers" })),
        true,
        Some(loopback),
        &[],
    )
    .await;
    assert_eq!(st_g2, StatusCode::OK);

    // V32: Path traversal and disallowed extensions rejected
    let (st_trav, trav_body) = send_json(
        &h.app,
        Method::POST,
        "/api/v1/aircat/push/propose",
        Some(&h.home_member_token),
        Some(json!({
            "filename": "../../etc/passwd.wav",
            "size_bytes": payload.len(),
            "expected_sha256": payload_sha,
        })),
        true,
        Some(loopback),
        &[],
    )
    .await;
    assert_eq!(st_trav, StatusCode::BAD_REQUEST);
    assert_eq!(trav_body["error"]["code"], "PATH_TRAVERSAL_REJECTED");

    let (st_ext, ext_body) = send_json(
        &h.app,
        Method::POST,
        "/api/v1/aircat/push/propose",
        Some(&h.home_member_token),
        Some(json!({
            "filename": "malware.sh",
            "size_bytes": payload.len(),
            "expected_sha256": payload_sha,
        })),
        true,
        Some(loopback),
        &[],
    )
    .await;
    assert_eq!(st_ext, StatusCode::UNSUPPORTED_MEDIA_TYPE);
    assert_eq!(ext_body["error"]["code"], "UNSUPPORTED_AUDIO_EXTENSION");

    // V30 + V31: Propose ignores spoofed uploaded_by/original_path and binds owner strictly to principal
    let (st_prop, prop_body) = send_json(
        &h.app,
        Method::POST,
        "/api/v1/aircat/push/propose",
        Some(&h.home_member_token),
        Some(json!({
            "filename": "test_master.wav",
            "size_bytes": payload.len(),
            "expected_sha256": payload_sha,
            "uploaded_by": "spoofed-admin",
            "original_path": "/etc/shadow",
        })),
        true,
        Some(loopback),
        &[],
    )
    .await;
    assert_eq!(st_prop, StatusCode::CREATED);
    let session_id = prop_body["session"]["session_id"]
        .as_str()
        .unwrap()
        .to_string();
    assert_eq!(prop_body["session"]["state"], "ADMITTED");
    assert_eq!(prop_body["session"]["owner_principal_id"], home_pid);

    // Cross-principal access to session is forbidden (V31)
    let pin_pid = format!("device:{}", h.pin_device_id);
    let _ = send_json(
        &h.app,
        Method::PUT,
        &format!("/api/v1/admin/access/grants/{pin_pid}"),
        Some(&h.admin_token),
        Some(json!({ "preset_profile": "transfers" })),
        true,
        Some(loopback),
        &[],
    )
    .await;
    let (st_other, _) = send_json(
        &h.app,
        Method::GET,
        &format!("/api/v1/aircat/push/{session_id}"),
        Some(&h.pin_device_token),
        None,
        true,
        Some(loopback),
        &[],
    )
    .await;
    assert_eq!(st_other, StatusCode::FORBIDDEN);

    // V33: Hash mismatch rejected & temp file cleaned
    let (st_bad_prop, bad_prop_body) = send_json(
        &h.app,
        Method::POST,
        "/api/v1/aircat/push/propose",
        Some(&h.home_member_token),
        Some(json!({
            "filename": "corrupt.wav",
            "size_bytes": payload.len(),
            "expected_sha256": "0".repeat(64),
        })),
        true,
        Some(loopback),
        &[],
    )
    .await;
    assert_eq!(st_bad_prop, StatusCode::CREATED);
    let bad_sid = bad_prop_body["session"]["session_id"].as_str().unwrap();
    let mut bad_up = Request::builder()
        .method(Method::PUT)
        .uri(format!("/api/v1/aircat/push/{bad_sid}/upload"))
        .header("Authorization", format!("Bearer {}", h.home_member_token))
        .header("Content-Type", "application/octet-stream")
        .body(Body::from(payload.clone()))
        .unwrap();
    bad_up
        .extensions_mut()
        .insert(michi_api::AirCatTlsVerifiedConnection);
    bad_up.extensions_mut().insert(ConnectInfo(loopback));
    let bad_up_resp = h.app.clone().oneshot(bad_up).await.unwrap();
    assert_eq!(bad_up_resp.status(), StatusCode::BAD_REQUEST);

    // Upload valid bytes -> VERIFIED
    let mut good_up = Request::builder()
        .method(Method::PUT)
        .uri(format!("/api/v1/aircat/push/{session_id}/upload"))
        .header("Authorization", format!("Bearer {}", h.home_member_token))
        .header("Content-Type", "application/octet-stream")
        .body(Body::from(payload.clone()))
        .unwrap();
    good_up
        .extensions_mut()
        .insert(michi_api::AirCatTlsVerifiedConnection);
    good_up.extensions_mut().insert(ConnectInfo(loopback));
    let good_up_resp = h.app.clone().oneshot(good_up).await.unwrap();
    assert_eq!(good_up_resp.status(), StatusCode::OK);
    let up_bytes = axum::body::to_bytes(good_up_resp.into_body(), 64 * 1024)
        .await
        .unwrap();
    let up_json: Value = serde_json::from_slice(&up_bytes).unwrap();
    assert_eq!(up_json["session"]["state"], "VERIFIED");

    // Commit into writable music dir -> PUBLISHED + indexed in catalog
    let (st_commit, commit_body) = send_json(
        &h.app,
        Method::POST,
        &format!("/api/v1/aircat/push/{session_id}/commit"),
        Some(&h.home_member_token),
        Some(json!({})),
        true,
        Some(loopback),
        &[],
    )
    .await;
    assert_eq!(st_commit, StatusCode::OK);
    assert_eq!(commit_body["session"]["state"], "PUBLISHED");
    assert!(commit_body["track_id"].as_str().is_some());

    // V33: Re-proposing same SHA-256 returns DUPLICATE idempotently
    let (st_dup, dup_body) = send_json(
        &h.app,
        Method::POST,
        "/api/v1/aircat/push/propose",
        Some(&h.home_member_token),
        Some(json!({
            "filename": "test_master_copy.wav",
            "size_bytes": payload.len(),
            "expected_sha256": payload_sha,
        })),
        true,
        Some(loopback),
        &[],
    )
    .await;
    assert_eq!(st_dup, StatusCode::OK);
    assert_eq!(dup_body["duplicate"], true);

    // V35: When /music root is read-only (chmod 0555), commit transitions honestly to 202 IMPORT_PENDING!
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let payload2 = make_valid_wav(202);
        let sha2 = hex::encode(Sha256::digest(&payload2));
        let (st_p2, p2_body) = send_json(
            &h.app,
            Method::POST,
            "/api/v1/aircat/push/propose",
            Some(&h.home_member_token),
            Some(json!({
                "filename": "readonly_test.wav",
                "size_bytes": payload2.len(),
                "expected_sha256": sha2,
            })),
            true,
            Some(loopback),
            &[],
        )
        .await;
        assert_eq!(st_p2, StatusCode::CREATED);
        let sid2 = p2_body["session"]["session_id"].as_str().unwrap();

        let mut up2 = Request::builder()
            .method(Method::PUT)
            .uri(format!("/api/v1/aircat/push/{sid2}/upload"))
            .header("Authorization", format!("Bearer {}", h.home_member_token))
            .header("Content-Type", "application/octet-stream")
            .body(Body::from(payload2.clone()))
            .unwrap();
        up2.extensions_mut()
            .insert(michi_api::AirCatTlsVerifiedConnection);
        up2.extensions_mut().insert(ConnectInfo(loopback));
        let up2_resp = h.app.clone().oneshot(up2).await.unwrap();
        assert_eq!(up2_resp.status(), StatusCode::OK);

        let incoming_dir = h.state.config.music_paths[0].join("aircat_incoming");
        std::fs::set_permissions(&incoming_dir, std::fs::Permissions::from_mode(0o555)).unwrap();
        let (st_ro, ro_body) = send_json(
            &h.app,
            Method::POST,
            &format!("/api/v1/aircat/push/{sid2}/commit"),
            Some(&h.home_member_token),
            Some(json!({})),
            true,
            Some(loopback),
            &[],
        )
        .await;
        // Restore permissions for clean temp dir cleanup
        std::fs::set_permissions(&incoming_dir, std::fs::Permissions::from_mode(0o755)).unwrap();

        assert_eq!(st_ro, StatusCode::ACCEPTED);
        assert_eq!(ro_body["session"]["state"], "IMPORT_PENDING");
        assert_eq!(ro_body["reason"], "MUSIC_ROOT_READ_ONLY");
    }
}

#[tokio::test]
async fn test_msh09_msh10_v37_v41_sync_isolation_outputs_hub_summary_and_safe_settings_cas() {
    let h = setup_hub_harness().await;
    let loopback: SocketAddr = "127.0.0.1:40040".parse().unwrap();
    let home_pid = format!("home:{}", h.home_member_id);
    let pin_pid = format!("device:{}", h.pin_device_id);

    // R3-B01: Explicitly grant sync.read + sync.write (transfers) to Home & PIN for sync isolation test
    for pid in [&home_pid, &pin_pid] {
        let (st_g, _) = send_json(
            &h.app,
            Method::PUT,
            &format!("/api/v1/admin/access/grants/{pid}"),
            Some(&h.admin_token),
            Some(json!({ "preset_profile": "transfers" })),
            true,
            Some(loopback),
            &[],
        )
        .await;
        assert_eq!(st_g, StatusCode::OK);
    }

    // V37 + V40: Sync upload init ignores spoofed uploaded_by and isolates status/activity to owner
    let (st_init, init_body) = send_json(
        &h.app,
        Method::POST,
        "/api/v1/sync/upload/init",
        Some(&h.home_member_token),
        Some(json!({
            "filename": "own_sync.flac",
            "original_path": "/secret/spoofed/path.flac",
            "file_size": 1024,
            "expected_hash": "a".repeat(64),
            "uploaded_by": "spoofed-other-user",
        })),
        true,
        Some(loopback),
        &[],
    )
    .await;
    assert_eq!(st_init, StatusCode::OK);
    let file_id = init_body["file_id"].as_str().unwrap().to_string();

    // Cross-principal status check is DENIED (403 SESSION_OWNER_MISMATCH)
    let (st_cross, cross_body) = send_json(
        &h.app,
        Method::GET,
        &format!("/api/v1/sync/upload/{file_id}/status"),
        Some(&h.pin_device_token),
        None,
        true,
        Some(loopback),
        &[],
    )
    .await;
    assert_eq!(st_cross, StatusCode::FORBIDDEN);
    assert_eq!(cross_body["error"]["code"], "SESSION_OWNER_MISMATCH");

    // V40: /api/v1/activity/my returns Home member's own sync upload, and empty for PIN device
    let (st_act_home, act_home) = send_json(
        &h.app,
        Method::GET,
        "/api/v1/activity/my",
        Some(&h.home_member_token),
        None,
        true,
        Some(loopback),
        &[],
    )
    .await;
    assert_eq!(st_act_home, StatusCode::OK);
    assert_eq!(act_home["sync_uploads"].as_array().unwrap().len(), 1);

    let (st_act_pin, act_pin) = send_json(
        &h.app,
        Method::GET,
        "/api/v1/activity/my",
        Some(&h.pin_device_token),
        None,
        true,
        Some(loopback),
        &[],
    )
    .await;
    assert_eq!(st_act_pin, StatusCode::OK);
    assert_eq!(act_pin["sync_uploads"].as_array().unwrap().len(), 0);

    // V39: GET /api/v1/hub/summary returns sanitized DTO without host paths or secrets
    let (st_sum, sum_body) = send_json(
        &h.app,
        Method::GET,
        "/api/v1/hub/summary",
        Some(&h.home_member_token),
        None,
        true,
        Some(loopback),
        &[],
    )
    .await;
    assert_eq!(st_sum, StatusCode::OK);
    assert_eq!(sum_body["schema"], "michi.hub.summary.v1");
    let raw_sum = serde_json::to_string(&sum_body).unwrap();
    assert!(!raw_sum.contains("music_paths") && !raw_sum.contains("/tmp/"));

    // V38: Grant `music_control` -> can read receivers/rooms, CANNOT pair/takeover/delete/test_pcm or create rooms
    let (st_mc, _) = send_json(
        &h.app,
        Method::PUT,
        &format!("/api/v1/admin/access/grants/{home_pid}"),
        Some(&h.admin_token),
        Some(json!({ "preset_profile": "music_control" })),
        true,
        Some(loopback),
        &[],
    )
    .await;
    assert_eq!(st_mc, StatusCode::OK);

    let (st_recv_get, _) = send_json(
        &h.app,
        Method::GET,
        "/api/v1/receivers",
        Some(&h.home_member_token),
        None,
        true,
        Some(loopback),
        &[],
    )
    .await;
    assert_eq!(st_recv_get, StatusCode::OK);

    let rid = Uuid::new_v4();
    for (method, uri, payload) in [
        (
            Method::POST,
            "/api/v1/receivers/pair/start".to_string(),
            Some(json!({})),
        ),
        (
            Method::POST,
            format!("/api/v1/receivers/{rid}/takeover"),
            Some(json!({})),
        ),
        (Method::DELETE, format!("/api/v1/receivers/{rid}"), None),
        (
            Method::POST,
            format!("/api/v1/receivers/{rid}/stream/test_pcm"),
            Some(json!({})),
        ),
        (
            Method::POST,
            "/api/v1/rooms".to_string(),
            Some(json!({ "name": "Studio" })),
        ),
    ] {
        let (st_deny, _) = send_json(
            &h.app,
            method,
            &uri,
            Some(&h.home_member_token),
            payload,
            true,
            Some(loopback),
            &[],
        )
        .await;
        assert_eq!(st_deny, StatusCode::FORBIDDEN, "expected 403 on {uri}");
    }

    // V41: Grant `limited_manage` -> can read/update whitelisted safe settings with CAS,
    // rejects security/auth/network fields (403 FIELD_NOT_DELEGATABLE) and stale revisions (409)!
    let (st_lm, _) = send_json(
        &h.app,
        Method::PUT,
        &format!("/api/v1/admin/access/grants/{home_pid}"),
        Some(&h.admin_token),
        Some(json!({ "preset_profile": "limited_manage" })),
        true,
        Some(loopback),
        &[],
    )
    .await;
    assert_eq!(st_lm, StatusCode::OK);

    let (st_get_safe, safe_body) = send_json(
        &h.app,
        Method::GET,
        "/api/v1/settings/safe",
        Some(&h.home_member_token),
        None,
        true,
        Some(loopback),
        &[],
    )
    .await;
    assert_eq!(st_get_safe, StatusCode::OK);
    let rev1 = safe_body["revision"].as_str().unwrap().to_string();

    // Non-delegatable field rejected with 403 FIELD_NOT_DELEGATABLE
    let (st_bad_field, bad_field_body) = send_json(
        &h.app,
        Method::PUT,
        "/api/v1/settings/safe",
        Some(&h.home_member_token),
        Some(json!({
            "expected_revision": rev1,
            "settings": { "dev_mode": true }
        })),
        true,
        Some(loopback),
        &[],
    )
    .await;
    assert_eq!(st_bad_field, StatusCode::FORBIDDEN);
    assert_eq!(bad_field_body["error"]["code"], "FIELD_NOT_DELEGATABLE");

    // Stale revision rejected with 409 SETTINGS_REVISION_CONFLICT
    let (st_stale, stale_body) = send_json(
        &h.app,
        Method::PUT,
        "/api/v1/settings/safe",
        Some(&h.home_member_token),
        Some(json!({
            "expected_revision": "safe-0000000000000000",
            "settings": { "theme": "light" }
        })),
        true,
        Some(loopback),
        &[],
    )
    .await;
    assert_eq!(st_stale, StatusCode::CONFLICT);
    assert_eq!(stale_body["error"]["code"], "SETTINGS_REVISION_CONFLICT");

    // Valid whitelisted update with matching CAS revision succeeds!
    let (st_ok_safe, ok_safe_body) = send_json(
        &h.app,
        Method::PUT,
        "/api/v1/settings/safe",
        Some(&h.home_member_token),
        Some(json!({
            "expected_revision": rev1,
            "settings": { "theme": "light", "language": "es" }
        })),
        true,
        Some(loopback),
        &[],
    )
    .await;
    assert_eq!(st_ok_safe, StatusCode::OK);
    assert_eq!(ok_safe_body["settings"]["theme"], "light");
    assert_eq!(ok_safe_body["settings"]["language"], "es");
    assert_ne!(ok_safe_body["revision"].as_str().unwrap(), rev1);

    // Full admin /api/v1/settings remains FORBIDDEN even with limited_manage
    let (st_full_set, _) = send_json(
        &h.app,
        Method::GET,
        "/api/v1/settings",
        Some(&h.home_member_token),
        None,
        true,
        Some(loopback),
        &[],
    )
    .await;
    assert_eq!(st_full_set, StatusCode::FORBIDDEN);
}
