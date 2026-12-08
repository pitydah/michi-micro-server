use axum::{
    body::Body,
    extract::ConnectInfo,
    http::{Method, Request, StatusCode},
    Router,
};
use chrono::Utc;
use ed25519_dalek::SigningKey;
use michi_api::AppState;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::net::SocketAddr;
use std::sync::Arc;
use tokio::sync::Barrier;
use tower::ServiceExt;
use uuid::Uuid;

struct R4Harness {
    app: Router,
    state: AppState,
    pool: sqlx::SqlitePool,
    admin_token: String,
    non_admin_token: String,
    pin_device_token: String,
    legacy_qr_token: String,
    home_member_id: String,
    home_member_token: String,
    music_dir: std::path::PathBuf,
    _tempdir: tempfile::TempDir,
}

fn make_valid_wav(marker: u16, extra_samples: u32) -> Vec<u8> {
    let num_samples = 64u32 + extra_samples;
    let data_size = num_samples * 4;
    let riff_size = 36 + data_size;
    let mut out = Vec::with_capacity((44 + data_size) as usize);
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&riff_size.to_le_bytes());
    out.extend_from_slice(b"WAVE");
    out.extend_from_slice(b"fmt ");
    out.extend_from_slice(&16u32.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&2u16.to_le_bytes());
    out.extend_from_slice(&44100u32.to_le_bytes());
    out.extend_from_slice(&(44100u32 * 4).to_le_bytes());
    out.extend_from_slice(&4u16.to_le_bytes());
    out.extend_from_slice(&16u16.to_le_bytes());
    out.extend_from_slice(b"data");
    out.extend_from_slice(&data_size.to_le_bytes());
    for i in 0..num_samples {
        let sample = ((i as u16).wrapping_mul(31).wrapping_add(marker)) as i16;
        out.extend_from_slice(&sample.to_le_bytes());
        out.extend_from_slice(&sample.to_le_bytes());
    }
    out
}

fn next_test_ip() -> SocketAddr {
    static NEXT_IP: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(1);
    let n = NEXT_IP.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let b = ((n >> 8) & 0xFF) as u8;
    let c = (n & 0xFF) as u8;
    SocketAddr::from(([127, 0, b, c.max(1)], 42001))
}

async fn send_req(
    app: &Router,
    method: Method,
    uri: &str,
    bearer: Option<&str>,
    body: Option<Value>,
    tls: bool,
    extra_headers: &[(&str, &str)],
) -> (StatusCode, Value) {
    let loopback = next_test_ip();
    let mut builder = Request::builder().method(method).uri(uri);
    if let Some(tok) = bearer {
        builder = builder.header("Authorization", format!("Bearer {tok}"));
    }
    for (k, v) in extra_headers {
        builder = builder.header(*k, *v);
    }
    let req_body = match body {
        Some(v) => {
            builder = builder.header("Content-Type", "application/json");
            Body::from(v.to_string())
        }
        None => Body::empty(),
    };
    let mut req = builder.body(req_body).unwrap();
    req.extensions_mut().insert(ConnectInfo(loopback));
    if tls {
        req.extensions_mut()
            .insert(michi_api::AirCatTlsVerifiedConnection);
    }
    let resp = app.clone().oneshot(req).await.unwrap();
    let status = resp.status();
    let bytes = axum::body::to_bytes(resp.into_body(), 4 * 1024 * 1024)
        .await
        .unwrap();
    let json = serde_json::from_slice(&bytes).unwrap_or_else(|_| json!({}));
    (status, json)
}

async fn establish_home_member(app: &Router, state: &AppState) -> (String, String) {
    let client_sk = SigningKey::generate(&mut rand::rngs::OsRng);
    let client_vk = client_sk.verifying_key();
    let client_pk = michi_identity::encode_base64url(&client_vk.to_bytes());
    let client_michi_id = michi_identity::MichiId::from_public_key(&client_vk).to_base64url();
    let home_id = state.home_root_authority.home_id();
    let membership = state.home_root_authority.issue_membership(
        &home_id,
        &client_michi_id,
        &client_pk,
        "mobile",
        vec![michi_identity::Role::MobilePlayer],
        &Utc::now().to_rfc3339(),
        100,
    );
    let (st_ch, ch_val) = send_req(
        app,
        Method::POST,
        "/api/v1/auth/challenge",
        None,
        Some(json!({
            "client_michi_id": client_michi_id,
            "client_public_key": client_pk,
            "home_id": home_id,
        })),
        true,
        &[],
    )
    .await;
    assert_eq!(st_ch, StatusCode::OK);
    let chal: michi_identity::DeviceAuthChallengeResponse = serde_json::from_value(ch_val).unwrap();
    let sig = michi_identity::home::sign_device_auth_challenge(
        &client_sk,
        &home_id,
        &chal.server_michi_id,
        &client_michi_id,
        &chal.challenge_id.to_string(),
        &chal.challenge_nonce,
    );
    let (st_s, s_val) = send_req(
        app,
        Method::POST,
        "/api/v1/auth/session",
        None,
        Some(
            serde_json::to_value(&michi_identity::DeviceAuthSessionRequest {
                challenge_id: chal.challenge_id,
                client_michi_id: client_michi_id.clone(),
                membership,
                client_signature: sig,
            })
            .unwrap(),
        ),
        true,
        &[],
    )
    .await;
    assert_eq!(st_s, StatusCode::OK);
    let token = s_val["session_token"].as_str().unwrap().to_string();
    (client_michi_id, token)
}

async fn setup_r4_harness() -> R4Harness {
    let dir = tempfile::tempdir().unwrap();
    let db_path = dir.path().join("michi_r4.db");
    let music_dir = dir.path().join("music");
    let cache_dir = dir.path().join("cache");
    let cfg_dir = dir.path().join("config");
    std::fs::create_dir_all(&music_dir).unwrap();
    std::fs::create_dir_all(&cache_dir).unwrap();
    std::fs::create_dir_all(&cfg_dir).unwrap();

    let db_url = format!("sqlite://{}?mode=rwc", db_path.display());
    let cfg = michi_config::Config {
        port: 9090,
        music_paths: vec![music_dir.clone()],
        config_path: cfg_dir.clone(),
        cache_path: cache_dir.clone(),
        database_url: db_url.clone(),
        version: "test-k22-r4",
        sync_peers: Vec::new(),
        sync_name: "r4-test".to_string(),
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

    let pool = michi_db::init_pool(&db_url).await.unwrap();
    let state = AppState::new(cfg, pool.clone(), None);

    *state.aircat_tls.write().await = Some(michi_api::AirCatTlsInfo {
        pinned_base_url: "https://127.0.0.1:9443".to_string(),
        tls_spki_sha256: "AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA=".to_string(),
        cert_path: cfg_dir.join("tls.crt"),
        key_path: cfg_dir.join("tls.key"),
        tls_port: 9443,
        tls_trust_mode: michi_api::TlsTrustMode::CaChained,
        certificate_profile: michi_api::TlsCertificateProfile::CaIssuedChainPresent,
        chain_cryptographically_verified: true,
        android_trust_verification_status: michi_api::AndroidTrustVerificationStatus::NotVerified,
        cert_chain_len: 2,
        cert_not_before: Some((Utc::now() - chrono::Duration::days(1)).to_rfc3339()),
        cert_not_after: Some((Utc::now() + chrono::Duration::days(90)).to_rfc3339()),
    });
    state.set_aircat_tls_listener_ready(true);

    let admin_id = Uuid::new_v4();
    let pw_hash = michi_api::auth::hash_password("R4StrongAdmin!2026").unwrap();
    michi_db::create_user(&pool, &admin_id, "admin", &pw_hash, true)
        .await
        .unwrap();
    let admin_token = state.auth_sessions.create_session(admin_id).await.unwrap();

    let non_admin_id = Uuid::new_v4();
    michi_db::create_user(&pool, &non_admin_id, "listener", &pw_hash, false)
        .await
        .unwrap();
    let non_admin_token = state
        .auth_sessions
        .create_session(non_admin_id)
        .await
        .unwrap();

    let pin_device_id = Uuid::new_v4();
    let pin_device_token = format!("michi_r4_pin_{}", Uuid::new_v4().simple());
    state
        .token_store
        .store(
            &pin_device_token,
            michi_link::auth::TokenType::Device,
            pin_device_id,
        )
        .await;

    let legacy_qr_id = Uuid::new_v4();
    let legacy_qr_token = format!("michi_r4_qr_{}", Uuid::new_v4().simple());
    state
        .token_store
        .store(
            &legacy_qr_token,
            michi_link::auth::TokenType::Device,
            legacy_qr_id,
        )
        .await;

    let app = michi_api::create_router(state.clone());
    let (home_member_id, home_member_token) = establish_home_member(&app, &state).await;

    R4Harness {
        app,
        state,
        pool,
        admin_token,
        non_admin_token,
        pin_device_token,
        legacy_qr_token,
        home_member_id,
        home_member_token,
        music_dir,
        _tempdir: dir,
    }
}

async fn seed_track(pool: &sqlx::SqlitePool, music_dir: &std::path::Path, idx: usize) -> Uuid {
    let fname = format!("r4_track_{idx:03}.wav");
    let path = music_dir.join(&fname);
    let wav = make_valid_wav(idx as u16 + 1, 0);
    let sha = hex::encode(Sha256::digest(&wav));
    std::fs::write(&path, &wav).unwrap();

    let id = Uuid::new_v4();
    let now = Utc::now();
    let track = michi_core::Track {
        id,
        title: Some(format!("Track {idx:03}")),
        artist: Some("R4 Artist".to_string()),
        album: Some("R4 Album".to_string()),
        album_artist: Some("R4 Artist".to_string()),
        duration_ms: Some(180_000),
        file_path: path.to_string_lossy().to_string(),
        format: michi_core::AudioFormat::Wav,
        sample_rate: Some(44_100),
        bit_depth: Some(16),
        channels: Some(2),
        artwork_id: None,
        genre: Some("Electronic".to_string()),
        year: Some(2026),
        track_number: Some(idx as u32),
        disc_number: Some(1),
        content_hash: Some(sha),
        file_size: Some(wav.len() as u64),
        file_mtime_ns: Some(1_700_000_000_000_000_000),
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

/// R4-A01 (R4-T001..R4-T005):
/// Verifies minimal projection on `GET /api/v1/aircat/status` for fresh Home members,
/// zero implicit transfer/playback grant escalation, strict rejection of PIN/QR/NonAdmin/Revoked,
/// full admin projection, global policy override, and 20-way concurrent SQLite WAL grant writes
/// without SQLITE_BUSY (`R4-NEW-01`).
#[tokio::test]
async fn test_r4_a01_home_aircat_status_minimal_projection_conservative_defaults_and_concurrent_grants(
) {
    let h = setup_r4_harness().await;
    let track_id = seed_track(&h.pool, &h.music_dir, 1).await;

    // 1. Fresh Home member: GET /api/v1/aircat/status -> 200 with minimal projection (no admin stats)
    let (st_fresh, fresh_body) = send_req(
        &h.app,
        Method::GET,
        "/api/v1/aircat/status",
        Some(&h.home_member_token),
        None,
        true,
        &[],
    )
    .await;
    assert_eq!(
        st_fresh,
        StatusCode::OK,
        "fresh Home status body: {fresh_body}"
    );
    assert_eq!(fresh_body["projection"], "home_member_minimal");
    assert_eq!(fresh_body["effective_aircat_pull_allowed"], false);
    assert_eq!(fresh_body["effective_aircat_push_allowed"], false);
    assert!(
        fresh_body["stats"].is_null(),
        "non-admin Home member must not receive global catalog stats: {fresh_body}"
    );
    assert!(
        fresh_body["pending_enrollments"].is_null(),
        "non-admin Home member must not receive pending enrollment counts: {fresh_body}"
    );

    // 2. Fresh Home member must be denied on transfer/playback/stream endpoints (conservative defaults)
    for (method, path, body) in [
        (Method::GET, "/api/v1/aircat/manifest".to_string(), None),
        (
            Method::POST,
            "/api/v1/aircat/authorize".to_string(),
            Some(json!({ "track_ids": [track_id.to_string()] })),
        ),
        (
            Method::POST,
            "/api/v1/aircat/push/sessions".to_string(),
            Some(json!({
                "filename": "probe.wav",
                "size_bytes": 100,
                "sha256": "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa"
            })),
        ),
        (Method::GET, format!("/api/v1/stream/{track_id}"), None),
        (
            Method::POST,
            "/api/v1/playback/control".to_string(),
            Some(json!({ "action": "pause" })),
        ),
    ] {
        let (st, err_body) = send_req(
            &h.app,
            method.clone(),
            &path,
            Some(&h.home_member_token),
            body,
            true,
            &[],
        )
        .await;
        assert_eq!(
            st,
            StatusCode::FORBIDDEN,
            "fresh Home member must be denied on {method} {path}, got {st} ({err_body})"
        );
    }

    // 3. Explicit admin grant of ONLY `aircat.pull` enables pull & updates status projection,
    //    while keeping push and playback strictly denied.
    let grant_uri = format!("/api/v1/admin/access/grants/home:{}", h.home_member_id);
    let (st_grant, grant_body) = send_req(
        &h.app,
        Method::PUT,
        &grant_uri,
        Some(&h.admin_token),
        Some(json!({
            "scopes": ["hub.read", "catalog.read", "aircat.pull"],
            "note": "R4-A01 explicit pull-only grant"
        })),
        true,
        &[],
    )
    .await;
    assert_eq!(st_grant, StatusCode::OK, "grant body: {grant_body}");

    let (st_pull_status, pull_status_body) = send_req(
        &h.app,
        Method::GET,
        "/api/v1/aircat/status",
        Some(&h.home_member_token),
        None,
        true,
        &[],
    )
    .await;
    assert_eq!(st_pull_status, StatusCode::OK);
    assert_eq!(pull_status_body["projection"], "home_member_minimal");
    assert_eq!(pull_status_body["effective_aircat_pull_allowed"], true);
    assert_eq!(pull_status_body["effective_aircat_push_allowed"], false);

    let (st_manifest, _) = send_req(
        &h.app,
        Method::GET,
        "/api/v1/aircat/manifest",
        Some(&h.home_member_token),
        None,
        true,
        &[],
    )
    .await;
    assert_eq!(st_manifest, StatusCode::OK);

    let (st_push_denied, _) = send_req(
        &h.app,
        Method::POST,
        "/api/v1/aircat/push/sessions",
        Some(&h.home_member_token),
        Some(json!({
            "filename": "probe.wav",
            "size_bytes": 100,
            "sha256": "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa"
        })),
        true,
        &[],
    )
    .await;
    assert_eq!(st_push_denied, StatusCode::FORBIDDEN);

    // 4. Global policy toggle `aircat_pull_enabled = false` overrides device grant
    let (st_pol, pol_body) = send_req(
        &h.app,
        Method::PUT,
        "/api/v1/admin/access/policies",
        Some(&h.admin_token),
        Some(json!({
            "aircat_pull_enabled": false,
            "aircat_push_enabled": true
        })),
        true,
        &[],
    )
    .await;
    assert_eq!(st_pol, StatusCode::OK, "policy body: {pol_body}");

    let (st_pol_status, pol_status_body) = send_req(
        &h.app,
        Method::GET,
        "/api/v1/aircat/status",
        Some(&h.home_member_token),
        None,
        true,
        &[],
    )
    .await;
    assert_eq!(st_pol_status, StatusCode::OK);
    assert_eq!(pol_status_body["effective_aircat_pull_allowed"], false);

    let (st_manifest_blocked, _) = send_req(
        &h.app,
        Method::GET,
        "/api/v1/aircat/manifest",
        Some(&h.home_member_token),
        None,
        true,
        &[],
    )
    .await;
    assert_eq!(st_manifest_blocked, StatusCode::FORBIDDEN);

    // Re-enable global pull policy
    let (st_pol2, _) = send_req(
        &h.app,
        Method::PUT,
        "/api/v1/admin/access/policies",
        Some(&h.admin_token),
        Some(json!({ "aircat_pull_enabled": true })),
        true,
        &[],
    )
    .await;
    assert_eq!(st_pol2, StatusCode::OK);

    // 5. Strict privilege boundaries on `/api/v1/aircat/status`:
    //    Unauthenticated -> 401; PIN / LEGACY_QR / NonAdmin -> 403; Admin -> 200 full projection.
    let (st_unauth, _) = send_req(
        &h.app,
        Method::GET,
        "/api/v1/aircat/status",
        None,
        None,
        true,
        &[],
    )
    .await;
    assert_eq!(st_unauth, StatusCode::UNAUTHORIZED);

    let (st_pin, pin_body) = send_req(
        &h.app,
        Method::GET,
        "/api/v1/aircat/status",
        Some(&h.pin_device_token),
        None,
        true,
        &[],
    )
    .await;
    assert_eq!(
        st_pin,
        StatusCode::FORBIDDEN,
        "PIN must be forbidden: {pin_body}"
    );

    let (st_qr, qr_body) = send_req(
        &h.app,
        Method::GET,
        "/api/v1/aircat/status",
        Some(&h.legacy_qr_token),
        None,
        true,
        &[],
    )
    .await;
    assert_eq!(
        st_qr,
        StatusCode::FORBIDDEN,
        "LEGACY_QR must be forbidden: {qr_body}"
    );

    let (st_non_admin, na_body) = send_req(
        &h.app,
        Method::GET,
        "/api/v1/aircat/status",
        Some(&h.non_admin_token),
        None,
        true,
        &[],
    )
    .await;
    assert_eq!(
        st_non_admin,
        StatusCode::FORBIDDEN,
        "NonAdminUser must be forbidden: {na_body}"
    );

    let (st_admin, admin_body) = send_req(
        &h.app,
        Method::GET,
        "/api/v1/aircat/status",
        Some(&h.admin_token),
        None,
        true,
        &[],
    )
    .await;
    assert_eq!(st_admin, StatusCode::OK, "Admin status body: {admin_body}");
    assert_eq!(admin_body["projection"], "admin_full");
    assert!(admin_body["stats"].is_object());
    assert!(admin_body["pending_enrollments"].is_number());

    // 6. Revoking Home member invalidates `/api/v1/aircat/status` (401/403)
    let (st_rev, rev_body) = send_req(
        &h.app,
        Method::POST,
        "/api/v1/home/revoke",
        Some(&h.admin_token),
        Some(json!({
            "device_michi_id": h.home_member_id,
            "reason": "R4-A01 revocation check"
        })),
        true,
        &[],
    )
    .await;
    assert_eq!(st_rev, StatusCode::OK, "revoke body: {rev_body}");

    let (st_after_rev, after_rev_body) = send_req(
        &h.app,
        Method::GET,
        "/api/v1/aircat/status",
        Some(&h.home_member_token),
        None,
        true,
        &[],
    )
    .await;
    assert!(
        st_after_rev == StatusCode::UNAUTHORIZED || st_after_rev == StatusCode::FORBIDDEN,
        "revoked Home member must fail on /aircat/status, got {st_after_rev}: {after_rev_body}"
    );

    // 7. R4-NEW-01 regression proof: 20-way concurrent `upsert_device_access_grant` under WAL
    //    must complete with ZERO `SQLITE_BUSY` errors thanks to `BEGIN IMMEDIATE`.
    let barrier = Arc::new(Barrier::new(20));
    let mut handles = Vec::with_capacity(20);
    for idx in 0..20usize {
        let pool = h.pool.clone();
        let b = barrier.clone();
        handles.push(tokio::spawn(async move {
            b.wait().await;
            let pid = format!("home:concurrent-worker-{idx:02}");
            let input = michi_db::UpsertDeviceAccessGrantInput {
                principal_id: pid,
                server_identity: "r4-test-server".to_string(),
                auth_kind: "home_member".to_string(),
                scopes_json: r#"["hub.read","catalog.read"]"#.to_string(),
                resources_json: "{}".to_string(),
                preset_profile: Some("custom".to_string()),
                issued_by: "r4-a01-stress".to_string(),
                expires_at: None,
                audit_details_json: r#"{"note":"BEGIN IMMEDIATE concurrency check"}"#.to_string(),
            };
            michi_db::upsert_device_access_grant(&pool, &input).await
        }));
    }
    for (idx, jh) in handles.into_iter().enumerate() {
        let res = jh.await.expect("join handle");
        assert!(
            res.is_ok(),
            "concurrent upsert_device_access_grant #{idx} failed (SQLITE_BUSY regression): {:?}",
            res.err()
        );
    }

    // Verify clean direct enrollment with real Ed25519 PoP does NOT implicitly escalate scopes
    let client_sk = SigningKey::generate(&mut rand::rngs::OsRng);
    let client_vk = client_sk.verifying_key();
    let client_pk = michi_identity::encode_base64url(&client_vk.to_bytes());
    let client_id = michi_identity::MichiId::from_public_key(&client_vk).to_base64url();
    let home_id = h.state.home_root_authority.home_id();
    let (st_ech, ech_val) = send_req(
        &h.app,
        Method::POST,
        "/api/v1/home/enrollment/challenge",
        None,
        Some(json!({
            "purpose": "home_enrollment",
            "client_michi_id": client_id,
            "client_public_key": client_pk,
            "home_id": home_id,
        })),
        true,
        &[],
    )
    .await;
    assert_eq!(st_ech, StatusCode::OK, "enroll challenge body: {ech_val}");
    let ech: michi_identity::HomeEnrollmentChallengeResponse =
        serde_json::from_value(ech_val).unwrap();
    let pop_sig = michi_identity::home::sign_home_enrollment_pop(
        &client_sk,
        &home_id,
        &ech.server_michi_id,
        &client_id,
        &client_pk,
        &ech.challenge_id.to_string(),
        &ech.challenge_nonce,
    );
    let (st_enr, enr_body) = send_req(
        &h.app,
        Method::POST,
        "/api/v1/home/members/enroll",
        Some(&h.admin_token),
        Some(
            serde_json::to_value(&michi_identity::HomeEnrollmentRequest {
                home_id,
                challenge_id: ech.challenge_id,
                client_michi_id: client_id.clone(),
                client_public_key: client_pk,
                device_name: "Fresh Direct Mobile".to_string(),
                device_type: "mobile".to_string(),
                requested_roles: vec![michi_identity::Role::MobilePlayer],
                client_signature: pop_sig,
            })
            .unwrap(),
        ),
        true,
        &[],
    )
    .await;
    assert_eq!(st_enr, StatusCode::OK, "direct enroll body: {enr_body}");
    let grant_row = michi_db::get_device_access_grant(&h.pool, &format!("home:{client_id}"))
        .await
        .unwrap();
    assert!(
        grant_row.is_none(),
        "direct enrollment must not materialize implicit transfer/playback grant: {grant_row:?}"
    );
    let _ = h.state.config.version;
}
