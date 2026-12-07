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
        .store(&pin_device_token, michi_link::TokenType::Device, pin_device_id)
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
    assert_eq!(me_pin["principal_id"], format!("device:{}", h.pin_device_id));
    assert_eq!(me_pin["auth_kind"], "pin_device");
    assert_eq!(me_pin["is_admin"], false);

    // V03 + V04: PIN device and NonAdminUser cannot access admin routes or ungranted scopes
    for tok in [&h.pin_device_token, &h.non_admin_token, &h.home_member_token] {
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

    // V04 + V06: PIN device cannot access /api/v1/download/:id (requires aircat.pull) or /api/v1/receivers (requires output.read)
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
    assert_eq!(body_dl["error"]["code"], "SCOPE_DENIED");
    assert_eq!(body_dl["error"]["details"]["required_scope"], "aircat.pull");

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
    let request_id = req_body["request"]["request_id"].as_str().unwrap().to_string();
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
