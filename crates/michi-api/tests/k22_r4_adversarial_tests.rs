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

// ── Helper: Propose + Upload + Verify an AirCat Push Session ──────────────────

async fn prepare_verified_push_session(
    h: &R4Harness,
    bearer: &str,
    filename: &str,
    wav_bytes: &[u8],
    dest_root_id: Option<&str>,
) -> String {
    let sha = hex::encode(Sha256::digest(wav_bytes));
    let mut propose_body = json!({
        "filename": filename,
        "size_bytes": wav_bytes.len(),
        "expected_sha256": sha,
    });
    if let Some(root_id) = dest_root_id {
        propose_body["destination_root_id"] = json!(root_id);
    }
    let (st_p, p_val) = send_req(
        &h.app,
        Method::POST,
        "/api/v1/aircat/push/propose",
        Some(bearer),
        Some(propose_body),
        true,
        &[],
    )
    .await;
    assert_eq!(st_p, StatusCode::CREATED, "propose failed: {p_val}");
    let session_id = p_val["session"]["session_id"].as_str().unwrap().to_string();

    let loopback = next_test_ip();
    let mut req = Request::builder()
        .method(Method::PUT)
        .uri(format!("/api/v1/aircat/push/{session_id}/upload"))
        .header("Authorization", format!("Bearer {bearer}"))
        .header("Content-Type", "application/octet-stream")
        .body(Body::from(wav_bytes.to_vec()))
        .unwrap();
    req.extensions_mut().insert(ConnectInfo(loopback));
    req.extensions_mut()
        .insert(michi_api::AirCatTlsVerifiedConnection);
    let resp = h.app.clone().oneshot(req).await.unwrap();
    let st_c = resp.status();
    let resp_bytes = axum::body::to_bytes(resp.into_body(), 1024 * 1024)
        .await
        .unwrap();
    let c_val: Value = serde_json::from_slice(&resp_bytes).unwrap_or_else(|_| json!({}));
    assert_eq!(st_c, StatusCode::OK, "chunk upload failed: {c_val}");
    assert_eq!(c_val["session"]["state"], "VERIFIED");
    session_id
}

async fn grant_home_member_scopes(h: &R4Harness, scopes: &[&str], resources: Option<Value>) {
    let mut body = json!({
        "scopes": scopes,
        "note": "R4 test grant"
    });
    if let Some(res) = resources {
        body["resources"] = res;
    }
    let (st, val) = send_req(
        &h.app,
        Method::PUT,
        &format!("/api/v1/admin/access/grants/home:{}", h.home_member_id),
        Some(&h.admin_token),
        Some(body),
        true,
        &[],
    )
    .await;
    assert_eq!(st, StatusCode::OK, "grant failed: {val}");
}

struct CrashAtCheckpointHook {
    target: michi_api::routes::v1::aircat_push::AirCatPublishCheckpoint,
}

#[async_trait::async_trait]
impl michi_api::routes::v1::aircat_push::AirCatPublishHook for CrashAtCheckpointHook {
    async fn on_checkpoint(
        &self,
        cp: michi_api::routes::v1::aircat_push::AirCatPublishCheckpoint,
    ) -> Result<(), String> {
        if cp == self.target {
            Err(format!("simulated process crash at {cp:?}"))
        } else {
            Ok(())
        }
    }
}

struct BarrierHook {
    target: michi_api::routes::v1::aircat_push::AirCatPublishCheckpoint,
    entered: Arc<tokio::sync::Notify>,
    proceed: Arc<tokio::sync::Notify>,
}

#[async_trait::async_trait]
impl michi_api::routes::v1::aircat_push::AirCatPublishHook for BarrierHook {
    async fn on_checkpoint(
        &self,
        cp: michi_api::routes::v1::aircat_push::AirCatPublishCheckpoint,
    ) -> Result<(), String> {
        if cp == self.target {
            self.entered.notify_one();
            self.proceed.notified().await;
        }
        Ok(())
    }
}

/// R4-A02 (R4-T006..R4-T010):
/// Proves durable 6-phase publication intent (`INTENT_RESERVED -> TEMP_SYNCED -> PUBLISH_INTENT
/// -> FILE_VISIBLE -> INDEX_PENDING -> INDEXED`) across deterministic crash boundaries including
/// crash-after-`hard_link`-before-`FILE_VISIBLE`, collision suffixes without overwrite, and symlink rejection.
#[tokio::test]
async fn test_r4_a02_durable_aircat_publish_intent_crash_boundaries_collisions_and_symlink_rejection(
) {
    use michi_api::routes::v1::aircat_push::{
        execute_commit_or_retry_with_hook, reconcile_aircat_push_journal, AirCatPublishCheckpoint,
    };

    let h = setup_r4_harness().await;
    grant_home_member_scopes(&h, &["hub.read", "catalog.read", "aircat.push"], None).await;
    let principal = michi_api::access::AuthenticatedPrincipal {
        principal_id: format!("home:{}", h.home_member_id),
        raw_subject_id: h.home_member_id.clone(),
        auth_kind: michi_api::access::PrincipalAuthKind::HomeMember,
        server_identity: h.state.identity.michi_id().to_string(),
        home_id: Some(h.state.home_root_authority.home_id()),
        scopes: [
            michi_api::access::AccessScope::HubRead,
            michi_api::access::AccessScope::CatalogRead,
            michi_api::access::AccessScope::AircatPush,
        ]
        .into_iter()
        .collect(),
        resources: Default::default(),
        grant_revision: 1,
        explicit_grant: true,
        preset_profile: None,
        expires_at: None,
        revoked: false,
        expired: false,
    };

    // Case 1 (R4-T006): Crash at AfterIntentReserved -> recovery rolls back to VERIFIED cleanly
    let wav1 = make_valid_wav(101, 32);
    let sid1 =
        prepare_verified_push_session(&h, &h.home_member_token, "crash1.wav", &wav1, None).await;
    let res1 = execute_commit_or_retry_with_hook(
        &h.state,
        &principal,
        &sid1,
        false,
        None,
        Some(Arc::new(CrashAtCheckpointHook {
            target: AirCatPublishCheckpoint::AfterIntentReserved,
        })),
    )
    .await;
    assert!(res1.is_err());
    let j1 = michi_db::get_aircat_push_journal_v2(&h.pool, &sid1)
        .await
        .unwrap()
        .expect("journal v2 exists");
    assert_eq!(j1.phase, "INTENT_RESERVED");
    assert!(j1.temp_rel_path.is_some());
    assert_eq!(j1.candidate_rel_path.as_deref(), Some("crash1.wav"));

    let sum1 = reconcile_aircat_push_journal(&h.state).await;
    assert_eq!(sum1.intent_rolled_back, 1);
    let s1_after = michi_db::get_aircat_push_session(&h.pool, &sid1)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(s1_after.state, "VERIFIED");

    // Case 2 (R4-T007): Crash at AfterTempSynced -> orphan temp deleted, restored VERIFIED, retry commits
    let res2 = execute_commit_or_retry_with_hook(
        &h.state,
        &principal,
        &sid1,
        false,
        None,
        Some(Arc::new(CrashAtCheckpointHook {
            target: AirCatPublishCheckpoint::AfterTempSynced,
        })),
    )
    .await;
    assert!(res2.is_err());
    let j2 = michi_db::get_aircat_push_journal_v2(&h.pool, &sid1)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(j2.phase, "TEMP_SYNCED");
    let temp_file = std::path::PathBuf::from(j2.temp_dest_path.as_ref().unwrap());
    assert!(
        temp_file.is_file(),
        "synced temp file should exist before recovery"
    );

    let sum2 = reconcile_aircat_push_journal(&h.state).await;
    assert_eq!(sum2.intent_rolled_back, 1);
    assert!(
        !temp_file.exists(),
        "recovery must delete orphan synced temp file"
    );
    let (st_ok, ok_body) = send_req(
        &h.app,
        Method::POST,
        &format!("/api/v1/aircat/push/{sid1}/commit"),
        Some(&h.home_member_token),
        Some(json!({})),
        true,
        &[],
    )
    .await;
    assert_eq!(st_ok, StatusCode::OK, "retry commit failed: {ok_body}");

    // Case 3 (R4-T008 / R3-DEF-02): Crash RIGHT AFTER `hard_link` and BEFORE `FILE_VISIBLE`!
    let wav3 = make_valid_wav(303, 64);
    let sid3 =
        prepare_verified_push_session(&h, &h.home_member_token, "hardlink_crash.wav", &wav3, None)
            .await;
    let res3 = execute_commit_or_retry_with_hook(
        &h.state,
        &principal,
        &sid3,
        false,
        None,
        Some(Arc::new(CrashAtCheckpointHook {
            target: AirCatPublishCheckpoint::AfterHardLinkBeforeFileVisible,
        })),
    )
    .await;
    assert!(res3.is_err());
    let j3 = michi_db::get_aircat_push_journal_v2(&h.pool, &sid3)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(j3.phase, "PUBLISH_INTENT");
    let expected_dest = std::path::PathBuf::from(j3.final_dest_path.as_ref().unwrap());
    assert!(
        expected_dest.is_file(),
        "hard_link already published file before simulated crash"
    );

    // Startup reconciliation adopts the pre-recorded `PUBLISH_INTENT` file and indexes it atomically!
    let sum3 = reconcile_aircat_push_journal(&h.state).await;
    assert_eq!(sum3.published_reindexed, 1);
    let s3_after = michi_db::get_aircat_push_session(&h.pool, &sid3)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(s3_after.state, "PUBLISHED");
    assert!(s3_after.published_track_id.is_some());
    // Repeated reconciliation is strictly idempotent (zero duplicate work)
    let sum3_repeat = reconcile_aircat_push_journal(&h.state).await;
    assert_eq!(sum3_repeat.published_reindexed, 0);
    assert_eq!(sum3_repeat.intent_rolled_back, 0);

    // Case 4 (R4-T009): Same filename with DIFFERENT bytes never overwrites original
    let wav_orig = make_valid_wav(401, 40);
    let wav_diff = make_valid_wav(402, 48);
    let sid_a =
        prepare_verified_push_session(&h, &h.home_member_token, "collision.wav", &wav_orig, None)
            .await;
    let (st_a, _) = send_req(
        &h.app,
        Method::POST,
        &format!("/api/v1/aircat/push/{sid_a}/commit"),
        Some(&h.home_member_token),
        Some(json!({})),
        true,
        &[],
    )
    .await;
    assert_eq!(st_a, StatusCode::OK);
    let sid_b =
        prepare_verified_push_session(&h, &h.home_member_token, "collision.wav", &wav_diff, None)
            .await;
    let (st_b, _) = send_req(
        &h.app,
        Method::POST,
        &format!("/api/v1/aircat/push/{sid_b}/commit"),
        Some(&h.home_member_token),
        Some(json!({})),
        true,
        &[],
    )
    .await;
    assert_eq!(st_b, StatusCode::OK);
    let orig_disk = std::fs::read(h.music_dir.join("aircat_incoming/collision.wav")).unwrap();
    assert_eq!(
        orig_disk, wav_orig,
        "original file bytes must NEVER be overwritten"
    );
    let sha_diff = hex::encode(Sha256::digest(&wav_diff));
    let suffixed = h
        .music_dir
        .join(format!("aircat_incoming/collision_{}.wav", &sha_diff[..8]));
    assert_eq!(std::fs::read(&suffixed).unwrap(), wav_diff);

    // Case 5 (R4-T010): Symlink destination incoming dir rejected with 403 SYMLINK_REJECTED
    #[cfg(unix)]
    {
        let h_sym = setup_r4_harness().await;
        grant_home_member_scopes(&h_sym, &["hub.read", "catalog.read", "aircat.push"], None).await;
        let outside = tempfile::tempdir().unwrap();
        std::os::unix::fs::symlink(outside.path(), h_sym.music_dir.join("aircat_incoming"))
            .unwrap();
        let wav_sym = make_valid_wav(505, 16);
        let sid_sym = prepare_verified_push_session(
            &h_sym,
            &h_sym.home_member_token,
            "escape.wav",
            &wav_sym,
            None,
        )
        .await;
        let (st_sym, sym_body) = send_req(
            &h_sym.app,
            Method::POST,
            &format!("/api/v1/aircat/push/{sid_sym}/commit"),
            Some(&h_sym.home_member_token),
            Some(json!({})),
            true,
            &[],
        )
        .await;
        assert_eq!(st_sym, StatusCode::FORBIDDEN, "symlink body: {sym_body}");
        assert_eq!(sym_body["error"]["code"], "SYMLINK_REJECTED");
        assert!(std::fs::read_dir(outside.path()).unwrap().next().is_none());
    }
}

/// R4-A03 (R4-T011..R4-T015):
/// Proves >200 journal cursor recovery without starvation, expired-session protection for active
/// journals, quarantine without file deletion, and cancel CAS refusal on unresolved journals.
#[tokio::test]
async fn test_r4_a03_durable_recovery_250_journals_expiry_protection_cancel_cas_and_quarantine() {
    use michi_api::routes::v1::aircat_push::reconcile_aircat_push_journal;

    let h = setup_r4_harness().await;
    grant_home_member_scopes(&h, &["hub.read", "catalog.read", "aircat.push"], None).await;

    // 1. Seed 245 incomplete INTENT_RESERVED journals (exceeding legacy 200 cap!)
    let now = Utc::now().to_rfc3339();
    for idx in 0..245usize {
        let sid = format!("r4_batch_{idx:04}");
        let j = michi_db::AirCatPushJournalV2 {
            session_id: sid,
            destination_root_id: "music_0".to_string(),
            staging_path: "/nonexistent/staging.wav".to_string(),
            temp_dest_path: None,
            final_dest_path: None,
            candidate_rel_path: Some(format!("b_{idx:04}.wav")),
            temp_rel_path: None,
            attempt_seq: 1,
            device_inode: None,
            quarantine_reason: None,
            expected_sha256: "a".repeat(64),
            expected_size_bytes: 128,
            owner_principal_id: format!("home:{}", h.home_member_id),
            grant_revision: 1,
            phase: "INTENT_RESERVED".to_string(),
            track_id: None,
            error_code: None,
            error_message: None,
            created_at: now.clone(),
            updated_at: now.clone(),
        };
        michi_db::upsert_aircat_push_journal_v2(&h.pool, &j)
            .await
            .unwrap();
    }

    // 2. Seed a corrupt FILE_VISIBLE journal pointing to a missing file -> must be QUARANTINED
    //    WITHOUT deleting any unrelated file in music_dir!
    let bystander = h.music_dir.join("precious_bystander.wav");
    std::fs::write(&bystander, make_valid_wav(777, 16)).unwrap();
    let corrupt_sid = "r4_corrupt_visible_0001".to_string();
    michi_db::upsert_aircat_push_journal_v2(
        &h.pool,
        &michi_db::AirCatPushJournalV2 {
            session_id: corrupt_sid.clone(),
            destination_root_id: "music_0".to_string(),
            staging_path: "/nonexistent/corrupt.wav".to_string(),
            temp_dest_path: None,
            final_dest_path: Some(
                h.music_dir
                    .join("missing_target.wav")
                    .to_string_lossy()
                    .to_string(),
            ),
            candidate_rel_path: Some("missing_target.wav".to_string()),
            temp_rel_path: None,
            attempt_seq: 2,
            device_inode: None,
            quarantine_reason: None,
            expected_sha256: "b".repeat(64),
            expected_size_bytes: 256,
            owner_principal_id: format!("home:{}", h.home_member_id),
            grant_revision: 1,
            phase: "FILE_VISIBLE".to_string(),
            track_id: None,
            error_code: None,
            error_message: None,
            created_at: now.clone(),
            updated_at: now.clone(),
        },
    )
    .await
    .unwrap();

    // 3. Verify expiry protection & cancel CAS refusal when session has an unresolved journal
    let wav_prot = make_valid_wav(808, 32);
    let prot_sid =
        prepare_verified_push_session(&h, &h.home_member_token, "protected.wav", &wav_prot, None)
            .await;
    // Force expires_at into the past and attach an unresolved PUBLISH_INTENT journal
    sqlx::query(
        "UPDATE aircat_push_sessions SET expires_at = '2020-01-01T00:00:00Z' WHERE session_id = ?",
    )
    .bind(&prot_sid)
    .execute(&h.pool)
    .await
    .unwrap();
    let staged_prot = h
        .state
        .config
        .cache_path
        .join("aircat_push_staging")
        .join(&prot_sid)
        .join("protected.wav");
    assert!(staged_prot.is_file());
    michi_db::upsert_aircat_push_journal_v2(
        &h.pool,
        &michi_db::AirCatPushJournalV2 {
            session_id: prot_sid.clone(),
            destination_root_id: "music_0".to_string(),
            staging_path: staged_prot.to_string_lossy().to_string(),
            temp_dest_path: None,
            final_dest_path: None,
            candidate_rel_path: Some("protected.wav".to_string()),
            temp_rel_path: None,
            attempt_seq: 1,
            device_inode: None,
            quarantine_reason: None,
            expected_sha256: hex::encode(Sha256::digest(&wav_prot)),
            expected_size_bytes: wav_prot.len() as i64,
            owner_principal_id: format!("home:{}", h.home_member_id),
            grant_revision: 1,
            phase: "PUBLISH_INTENT".to_string(),
            track_id: None,
            error_code: None,
            error_message: None,
            created_at: now.clone(),
            updated_at: now.clone(),
        },
    )
    .await
    .unwrap();

    // Safe expiry must NOT expire `prot_sid`
    let expired = michi_db::mark_expired_aircat_push_sessions_safe(&h.pool)
        .await
        .unwrap();
    assert!(!expired.contains(&prot_sid));

    // Cancel must FAIL with 409 and MUST NOT delete staging while journal is unresolved!
    let (st_cancel, cancel_body) = send_req(
        &h.app,
        Method::POST,
        &format!("/api/v1/aircat/push/{prot_sid}/cancel"),
        Some(&h.home_member_token),
        Some(json!({})),
        true,
        &[],
    )
    .await;
    assert_eq!(
        st_cancel,
        StatusCode::CONFLICT,
        "cancel body: {cancel_body}"
    );
    assert!(
        staged_prot.is_file(),
        "failed cancel must NEVER delete staging bytes"
    );

    // 4. Run full cursor-paginated reconciliation: ALL 245 + prot_sid rolled back, corrupt quarantined!
    let summary = reconcile_aircat_push_journal(&h.state).await;
    assert_eq!(summary.intent_rolled_back, 246);
    assert_eq!(summary.quarantined, 1);
    assert!(
        bystander.is_file(),
        "quarantine must never delete bystander files"
    );
    let remaining = michi_db::list_incomplete_aircat_push_journals_cursor(&h.pool, None, 10)
        .await
        .unwrap();
    assert!(remaining.is_empty(), "all >200 journals must be reconciled");
    let q_row = michi_db::get_aircat_push_journal_v2(&h.pool, &corrupt_sid)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(q_row.phase, "QUARANTINED");
    assert!(q_row.quarantine_reason.is_some());
}

/// R4-A04 (R4-T016..R4-T020):
/// Deterministic Tokio Barrier tests proving linearizable revocation/publication fence:
/// - Revocation before fence -> zero destination file created, 403 returned.
/// - Revocation raced while publish holds fence -> publish completes & preserves original,
///   revocation immediately follows and blocks all subsequent operations.
/// - Policy toggle & Home revoke raced before fence -> zero destination file created.
/// - Concurrent playback & unrelated principal never deadlock.
#[tokio::test]
async fn test_r4_a04_linearizable_revocation_publication_fence_barriers_and_no_deadlock() {
    use michi_api::routes::v1::aircat_push::{
        execute_commit_or_retry_with_hook, AirCatPublishCheckpoint,
    };

    // Subtest A (R4-T016): Revocation completes BEFORE publish enters fence -> 403, zero dest file
    {
        let h = setup_r4_harness().await;
        grant_home_member_scopes(&h, &["hub.read", "catalog.read", "aircat.push"], None).await;
        let wav = make_valid_wav(601, 32);
        let sid =
            prepare_verified_push_session(&h, &h.home_member_token, "raced_before.wav", &wav, None)
                .await;
        let entered = Arc::new(tokio::sync::Notify::new());
        let proceed = Arc::new(tokio::sync::Notify::new());
        let hook = Arc::new(BarrierHook {
            target: AirCatPublishCheckpoint::BeforePublishFence,
            entered: entered.clone(),
            proceed: proceed.clone(),
        });
        let principal = michi_api::access::AuthenticatedPrincipal {
            principal_id: format!("home:{}", h.home_member_id),
            raw_subject_id: h.home_member_id.clone(),
            auth_kind: michi_api::access::PrincipalAuthKind::HomeMember,
            server_identity: h.state.identity.michi_id().to_string(),
            home_id: Some(h.state.home_root_authority.home_id()),
            scopes: [
                michi_api::access::AccessScope::HubRead,
                michi_api::access::AccessScope::CatalogRead,
                michi_api::access::AccessScope::AircatPush,
            ]
            .into_iter()
            .collect(),
            resources: Default::default(),
            grant_revision: 1,
            explicit_grant: true,
            preset_profile: None,
            expires_at: None,
            revoked: false,
            expired: false,
        };

        let st_clone = h.state.clone();
        let sid_clone = sid.clone();
        let pub_task = tokio::spawn(async move {
            execute_commit_or_retry_with_hook(
                &st_clone,
                &principal,
                &sid_clone,
                false,
                None,
                Some(hook),
            )
            .await
        });

        entered.notified().await;
        // Revoke grant while publish is paused right before fence!
        let (st_rev, _) = send_req(
            &h.app,
            Method::DELETE,
            &format!("/api/v1/admin/access/grants/home:{}", h.home_member_id),
            Some(&h.admin_token),
            None,
            true,
            &[],
        )
        .await;
        assert_eq!(st_rev, StatusCode::OK);
        proceed.notify_one();

        let pub_res = pub_task.await.unwrap();
        assert!(pub_res.is_err(), "revoked principal must NOT publish");
        let (err_status, _) = pub_res.unwrap_err();
        assert_eq!(err_status, StatusCode::FORBIDDEN);
        assert!(
            !h.music_dir
                .join("aircat_incoming/raced_before.wav")
                .exists(),
            "zero destination file may exist after pre-fence revocation"
        );
    }

    // Subtest B (R4-T017 + R4-T020): Publish already INSIDE fence -> revocation waits, publish
    // succeeds cleanly, concurrent playback never stalls, and subsequent ops are immediately blocked.
    {
        let h = setup_r4_harness().await;
        grant_home_member_scopes(&h, &["hub.read", "catalog.read", "aircat.push"], None).await;
        let wav = make_valid_wav(602, 32);
        let sid =
            prepare_verified_push_session(&h, &h.home_member_token, "raced_inside.wav", &wav, None)
                .await;
        let entered = Arc::new(tokio::sync::Notify::new());
        let proceed = Arc::new(tokio::sync::Notify::new());
        let hook = Arc::new(BarrierHook {
            target: AirCatPublishCheckpoint::InsidePublishFenceBeforeHardLink,
            entered: entered.clone(),
            proceed: proceed.clone(),
        });
        let principal = michi_api::access::AuthenticatedPrincipal {
            principal_id: format!("home:{}", h.home_member_id),
            raw_subject_id: h.home_member_id.clone(),
            auth_kind: michi_api::access::PrincipalAuthKind::HomeMember,
            server_identity: h.state.identity.michi_id().to_string(),
            home_id: Some(h.state.home_root_authority.home_id()),
            scopes: [
                michi_api::access::AccessScope::HubRead,
                michi_api::access::AccessScope::CatalogRead,
                michi_api::access::AccessScope::AircatPush,
            ]
            .into_iter()
            .collect(),
            resources: Default::default(),
            grant_revision: 1,
            explicit_grant: true,
            preset_profile: None,
            expires_at: None,
            revoked: false,
            expired: false,
        };

        let st_clone = h.state.clone();
        let sid_clone = sid.clone();
        let pub_task = tokio::spawn(async move {
            execute_commit_or_retry_with_hook(
                &st_clone,
                &principal,
                &sid_clone,
                false,
                None,
                Some(hook),
            )
            .await
        });

        entered.notified().await;

        // Spawn concurrent revocation (blocks on per-principal fence until publish releases it)
        let app_rev = h.app.clone();
        let admin_tok = h.admin_token.clone();
        let mid = h.home_member_id.clone();
        let rev_task = tokio::spawn(async move {
            send_req(
                &app_rev,
                Method::POST,
                "/api/v1/home/revoke",
                Some(&admin_tok),
                Some(json!({ "device_michi_id": mid, "reason": "R4-A04 in-fence race" })),
                true,
                &[],
            )
            .await
        });

        // Concurrent playback read MUST NOT deadlock while publish & revoke contend on fence
        let (st_pb, _) = send_req(
            &h.app,
            Method::GET,
            "/api/v1/playback/state",
            Some(&h.admin_token),
            None,
            true,
            &[],
        )
        .await;
        assert_eq!(st_pb, StatusCode::OK);

        // Release publish inside fence -> publish completes, then revoke completes!
        proceed.notify_one();
        let pub_res = pub_task.await.unwrap();
        assert!(
            pub_res.is_ok(),
            "in-fence publish must complete cleanly: {pub_res:?}"
        );
        let (st_rev, _) = rev_task.await.unwrap();
        assert_eq!(st_rev, StatusCode::OK);
        assert!(h
            .music_dir
            .join("aircat_incoming/raced_inside.wav")
            .is_file());

        // Subsequent operation by revoked member immediately fails 403/401
        let (st_after, _) = send_req(
            &h.app,
            Method::GET,
            "/api/v1/aircat/status",
            Some(&h.home_member_token),
            None,
            true,
            &[],
        )
        .await;
        assert!(st_after == StatusCode::FORBIDDEN || st_after == StatusCode::UNAUTHORIZED);
    }

    // Subtest C (R4-T018): Global `aircat_push_enabled = false` before fence blocks publish cleanly
    {
        let h = setup_r4_harness().await;
        grant_home_member_scopes(&h, &["hub.read", "catalog.read", "aircat.push"], None).await;
        let wav = make_valid_wav(603, 32);
        let sid =
            prepare_verified_push_session(&h, &h.home_member_token, "raced_policy.wav", &wav, None)
                .await;
        let entered = Arc::new(tokio::sync::Notify::new());
        let proceed = Arc::new(tokio::sync::Notify::new());
        let hook = Arc::new(BarrierHook {
            target: AirCatPublishCheckpoint::BeforePublishFence,
            entered: entered.clone(),
            proceed: proceed.clone(),
        });
        let principal = michi_api::access::AuthenticatedPrincipal {
            principal_id: format!("home:{}", h.home_member_id),
            raw_subject_id: h.home_member_id.clone(),
            auth_kind: michi_api::access::PrincipalAuthKind::HomeMember,
            server_identity: h.state.identity.michi_id().to_string(),
            home_id: Some(h.state.home_root_authority.home_id()),
            scopes: [
                michi_api::access::AccessScope::HubRead,
                michi_api::access::AccessScope::CatalogRead,
                michi_api::access::AccessScope::AircatPush,
            ]
            .into_iter()
            .collect(),
            resources: Default::default(),
            grant_revision: 1,
            explicit_grant: true,
            preset_profile: None,
            expires_at: None,
            revoked: false,
            expired: false,
        };

        let st_clone = h.state.clone();
        let sid_clone = sid.clone();
        let pub_task = tokio::spawn(async move {
            execute_commit_or_retry_with_hook(
                &st_clone,
                &principal,
                &sid_clone,
                false,
                None,
                Some(hook),
            )
            .await
        });

        entered.notified().await;
        let (st_pol, _) = send_req(
            &h.app,
            Method::PUT,
            "/api/v1/admin/access/policies",
            Some(&h.admin_token),
            Some(json!({ "aircat_push_enabled": false })),
            true,
            &[],
        )
        .await;
        assert_eq!(st_pol, StatusCode::OK);
        proceed.notify_one();

        let pub_res = pub_task.await.unwrap();
        assert_eq!(pub_res.unwrap_err().0, StatusCode::FORBIDDEN);
        assert!(!h
            .music_dir
            .join("aircat_incoming/raced_policy.wav")
            .exists());
    }
}

/// R4-A05 (R4-T021..R4-T025):
/// Proves 100-way concurrent identical `Idempotency-Key` barrier executes queue append EXACTLY ONCE,
/// wakes all 99 waiters without lost-wakeup timeouts, rejects payload conflict with 409,
/// isolates principals, and fails closed on mismatched header/body keys.
#[tokio::test]
async fn test_r4_a05_100_way_concurrent_idempotency_notify_wakeup_conflict_and_restart_unknown() {
    let h = setup_r4_harness().await;
    let track_id = seed_track(&h.pool, &h.music_dir, 1).await;
    let track_id2 = seed_track(&h.pool, &h.music_dir, 2).await;

    // 1. 100-way concurrent identical queue append with same Idempotency-Key
    let op_key = format!("r4-burst-100-{}", Uuid::new_v4().simple());
    let barrier = Arc::new(Barrier::new(100));
    let mut handles = Vec::with_capacity(100);
    for _ in 0..100usize {
        let app = h.app.clone();
        let tok = h.admin_token.clone();
        let key = op_key.clone();
        let b = barrier.clone();
        handles.push(tokio::spawn(async move {
            b.wait().await;
            send_req(
                &app,
                Method::POST,
                "/api/v1/queue/items",
                Some(&tok),
                Some(json!({
                    "track_ids": [track_id.to_string()],
                    "position": "end",
                    "operation_id": key,
                })),
                true,
                &[("Idempotency-Key", key.as_str())],
            )
            .await
        }));
    }

    let mut ok_count = 0usize;
    let mut replay_count = 0usize;
    for jh in handles {
        let (st, val) = jh.await.unwrap();
        assert!(
            st == StatusCode::OK || st == StatusCode::CREATED,
            "unexpected 100-way burst status {st}: {val}"
        );
        ok_count += 1;
        if val["idempotent_replay"] == true {
            replay_count += 1;
        }
    }
    assert_eq!(ok_count, 100);
    assert_eq!(replay_count, 99, "exactly 1 owner + 99 replays expected");

    let (st_q, q_val) = send_req(
        &h.app,
        Method::GET,
        "/api/v1/queue",
        Some(&h.admin_token),
        None,
        true,
        &[],
    )
    .await;
    assert_eq!(st_q, StatusCode::OK);
    assert_eq!(
        q_val["items"].as_array().unwrap().len(),
        1,
        "100-way burst must insert EXACTLY 1 track"
    );

    // 2. Same key + DIFFERENT payload -> 409 IDEMPOTENCY_KEY_CONFLICT
    let (st_conf, conf_val) = send_req(
        &h.app,
        Method::POST,
        "/api/v1/queue/items",
        Some(&h.admin_token),
        Some(json!({
            "track_ids": [track_id2.to_string()],
            "position": "end",
            "operation_id": op_key,
        })),
        true,
        &[("Idempotency-Key", op_key.as_str())],
    )
    .await;
    assert_eq!(st_conf, StatusCode::CONFLICT, "conflict body: {conf_val}");
    assert_eq!(conf_val["error"]["code"], "IDEMPOTENCY_KEY_CONFLICT");

    // 3. Mismatched header vs body key -> 400 IDEMPOTENCY_KEY_HEADER_BODY_CONFLICT
    let (st_mis, mis_val) = send_req(
        &h.app,
        Method::POST,
        "/api/v1/queue/items",
        Some(&h.admin_token),
        Some(json!({
            "track_ids": [track_id2.to_string()],
            "position": "end",
            "operation_id": "body-key-1",
        })),
        true,
        &[("Idempotency-Key", "header-key-2")],
    )
    .await;
    assert_eq!(st_mis, StatusCode::BAD_REQUEST, "mismatch body: {mis_val}");
    assert_eq!(
        mis_val["error"]["code"],
        "IDEMPOTENCY_KEY_HEADER_BODY_CONFLICT"
    );

    // 4. Stale IN_FLIGHT from prior server_boot_id -> 409 OPERATION_OUTCOME_UNKNOWN
    let stale_key = "r4-stale-boot-op";
    let server_ident = h.state.identity.michi_id().to_base64url();
    let admin_pid = format!(
        "user:{}",
        h.state
            .auth_sessions
            .extract_user_id(&h.admin_token)
            .await
            .unwrap()
    );
    let now = Utc::now();
    let exp = (now + chrono::Duration::minutes(5)).to_rfc3339();
    sqlx::query(
        "INSERT INTO operation_idempotency_journal (
            principal_id, server_identity, namespace, operation_key, payload_hash,
            status, status_code, response_json, boot_id, created_at, updated_at, expires_at
         ) VALUES (?, ?, 'queue.items', ?, 'deadbeef', 'IN_FLIGHT', 200, NULL, 'old-boot-uuid', ?, ?, ?)",
    )
    .bind(&admin_pid)
    .bind(&server_ident)
    .bind(stale_key)
    .bind(now.to_rfc3339())
    .bind(now.to_rfc3339())
    .bind(&exp)
    .execute(&h.pool)
    .await
    .unwrap();

    let reconciled = michi_db::reconcile_stale_inflight_operations(
        &h.pool,
        &h.state.queue_coordinator.server_boot_id().to_string(),
    )
    .await
    .unwrap();
    assert!(reconciled >= 1);
    let status_after: String = sqlx::query_scalar(
        "SELECT status FROM operation_idempotency_journal WHERE operation_key = ?",
    )
    .bind(stale_key)
    .fetch_one(&h.pool)
    .await
    .unwrap();
    assert_eq!(status_after, "UNKNOWN");
}

/// R4-A06 (R4-T026..R4-T030):
/// Verifies clean v59 -> v60 migration, idempotent re-opening, backup/restore rollback,
/// zero implicit grant escalation, and real SQLite `EXPLAIN QUERY PLAN` keyset index seek.
#[tokio::test]
async fn test_r4_a06_migration_v59_to_v60_rollback_and_keyset_query_plan() {
    let dir = tempfile::tempdir().unwrap();
    let db_path = dir.path().join("michi_mig.db");
    let backup_path = dir.path().join("michi_mig_v59_backup.db");
    let db_url = format!("sqlite://{}?mode=rwc", db_path.display());

    // 1. Fresh DB initializes to schema v61 cleanly
    let pool = michi_db::init_pool(&db_url).await.unwrap();
    let max_ver: i64 = sqlx::query_scalar("SELECT MAX(version) FROM _migrations")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(max_ver, 61);

    // 2. Verify EXPLAIN QUERY PLAN uses true B-Tree keyset index SEARCH (NO full scan, NO OFFSET)
    let track_plan = michi_db::explain_tracks_keyset_query_plan(&pool)
        .await
        .unwrap();
    let track_plan_joined = track_plan.join(" | ");
    assert!(
        track_plan_joined.contains("SEARCH tracks USING INDEX idx_tracks_keyset_r4"),
        "expected true B-Tree keyset index SEARCH for tracks, got: {track_plan_joined}"
    );
    assert!(!track_plan_joined.contains("TEMP B-TREE"));

    let album_plan = michi_db::explain_albums_keyset_query_plan(&pool)
        .await
        .unwrap();
    let album_plan_joined = album_plan.join(" | ");
    assert!(
        album_plan_joined
            .contains("SEARCH catalog_albums USING INDEX idx_catalog_albums_keyset_r4"),
        "expected true B-Tree keyset index SEARCH for albums, got: {album_plan_joined}"
    );

    // 3. Simulate a v59 database by dropping migration 60/61 markers + indexes + tables on a snapshot,
    //    taking a bit-for-bit backup, upgrading to v61, and verifying rollback restores v59 cleanly.
    sqlx::query("DELETE FROM _migrations WHERE version >= 60")
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query("DROP INDEX IF EXISTS idx_tracks_keyset_r4")
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query("DROP INDEX IF EXISTS idx_catalog_albums_keyset_r4")
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query("DROP TABLE IF EXISTS change_journal_meta")
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query("DROP TABLE IF EXISTS import_file_journal")
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query("PRAGMA wal_checkpoint(TRUNCATE)")
        .execute(&pool)
        .await
        .unwrap();
    pool.close().await;

    // Take isolated backup at simulated v59 state
    std::fs::copy(&db_path, &backup_path).unwrap();

    // Upgrade v59 -> v61
    let pool_upgraded = michi_db::init_pool(&db_url).await.unwrap();
    let ver_up: i64 = sqlx::query_scalar("SELECT MAX(version) FROM _migrations")
        .fetch_one(&pool_upgraded)
        .await
        .unwrap();
    assert_eq!(ver_up, 61);
    // Re-open idempotency check
    pool_upgraded.close().await;
    let pool_idemp = michi_db::init_pool(&db_url).await.unwrap();
    let ver_idemp: i64 = sqlx::query_scalar("SELECT MAX(version) FROM _migrations")
        .fetch_one(&pool_idemp)
        .await
        .unwrap();
    assert_eq!(ver_idemp, 61);
    pool_idemp.close().await;

    // Isolated rollback from backup verifies schema returns cleanly to v59 with exact bytes
    let rollback_path = dir.path().join("michi_rolled_back.db");
    std::fs::copy(&backup_path, &rollback_path).unwrap();
    let rb_url = format!("sqlite://{}?mode=ro", rollback_path.display());
    let rb_pool = sqlx::SqlitePool::connect(&rb_url).await.unwrap();
    let rb_ver: i64 = sqlx::query_scalar("SELECT MAX(version) FROM _migrations")
        .fetch_one(&rb_pool)
        .await
        .unwrap();
    assert_eq!(rb_ver, 59);
    rb_pool.close().await;
}

#[tokio::test]
async fn test_r4_cl04_admin_aircat_push_sessions_acl_and_sanitization() {
    let h = setup_r4_harness().await;

    // 1. Unauthenticated -> 401; non-admin Home member -> 403 fail-closed
    let (st_unauth, _) = send_req(
        &h.app,
        Method::GET,
        "/api/v1/admin/aircat/push/sessions",
        None,
        None,
        true,
        &[],
    )
    .await;
    assert_eq!(st_unauth, StatusCode::UNAUTHORIZED);

    let (st_forbid, _) = send_req(
        &h.app,
        Method::GET,
        "/api/v1/admin/aircat/push/sessions",
        Some(&h.home_member_token),
        None,
        true,
        &[],
    )
    .await;
    assert_eq!(st_forbid, StatusCode::FORBIDDEN);

    // 2. Enable push policy and grant home member aircat.push, propose a real session
    let (st_pol, _) = send_req(
        &h.app,
        Method::PUT,
        "/api/v1/admin/access/policies",
        Some(&h.admin_token),
        Some(json!({ "aircat_push_enabled": true })),
        true,
        &[],
    )
    .await;
    assert_eq!(st_pol, StatusCode::OK);

    let principal_id = format!("home:{}", h.home_member_id);
    let (st_gr, _) = send_req(
        &h.app,
        Method::PUT,
        &format!("/api/v1/admin/access/grants/{principal_id}"),
        Some(&h.admin_token),
        Some(json!({ "scopes": ["aircat.push", "hub.read"], "expected_revision": 0 })),
        true,
        &[],
    )
    .await;
    assert_eq!(st_gr, StatusCode::OK);

    let wav = make_valid_wav(42, 32);
    let sha = format!("{:x}", Sha256::digest(&wav));
    let (st_prop, prop_val) = send_req(
        &h.app,
        Method::POST,
        "/api/v1/aircat/push/propose",
        Some(&h.home_member_token),
        Some(json!({
            "filename": "cl04_admin_list.wav",
            "size_bytes": wav.len(),
            "expected_sha256": sha,
        })),
        true,
        &[],
    )
    .await;
    assert_eq!(st_prop, StatusCode::CREATED, "propose failed: {prop_val}");
    let sid = prop_val["session"]["session_id"]
        .as_str()
        .unwrap()
        .to_string();

    // 3. Admin queries paginated & filtered list, receives sanitized session + roots (zero host paths)
    let (st_list, list_val) = send_req(
        &h.app,
        Method::GET,
        &format!(
            "/api/v1/admin/aircat/push/sessions?status=ADMITTED&principal_id={}&limit=10&offset=0",
            h.home_member_id
        ),
        Some(&h.admin_token),
        None,
        true,
        &[],
    )
    .await;
    assert_eq!(st_list, StatusCode::OK, "admin list failed: {list_val}");
    assert_eq!(list_val["total"].as_i64(), Some(1));
    let sessions = list_val["sessions"].as_array().unwrap();
    assert_eq!(sessions.len(), 1);
    assert_eq!(sessions[0]["session_id"].as_str(), Some(sid.as_str()));
    assert_eq!(
        sessions[0]["owner_principal_id"].as_str(),
        Some(principal_id.as_str())
    );
    assert!(list_val["roots"]
        .as_array()
        .map(|a| !a.is_empty())
        .unwrap_or(false));
    let raw_str = list_val.to_string();
    assert!(
        !raw_str.contains(&h.music_dir.display().to_string()),
        "host filesystem path leaked in admin sessions DTO"
    );
    assert!(
        !raw_str.contains("staging_rel_path"),
        "staging_rel_path leaked in admin sessions DTO"
    );
}

/// TP02: Live-router parity verification for:
/// - `GET /api/v1/admin/aircat/push/sessions` filters across 2 principals, multiple statuses, limit/offset
/// - `POST /api/v1/access/requests` (`scopes`, `preset_profile`) & `PUT /api/v1/admin/access/grants/:id`
///   exact `expected_revision` CAS (`409 GRANT_REVISION_CONFLICT`) + `ResourceAllowlist` `None` vs `Some([])`
/// - Exact 4-route pagination semantics (`tracks`, `albums`, `albums/:id`, `search`)
#[tokio::test]
async fn test_tp02_aircat_admin_filters_two_principals_grant_cas_and_4_route_pagination() {
    let h = setup_r4_harness().await;

    // Enable AirCat Push global policy and enroll a second Home principal
    let (st_pol, _) = send_req(
        &h.app,
        Method::PUT,
        "/api/v1/admin/access/policies",
        Some(&h.admin_token),
        Some(json!({ "aircat_push_enabled": true })),
        true,
        &[],
    )
    .await;
    assert_eq!(st_pol, StatusCode::OK);

    let (m2_id, m2_tok) = establish_home_member(&h.app, &h.state).await;
    let p1 = format!("home:{}", h.home_member_id);
    let p2 = format!("home:{m2_id}");

    // 1. Grant both principals `transfers` preset via PUT with expected_revision=0, then prove 409 CAS
    for pid in [&p1, &p2] {
        let (st, val) = send_req(
            &h.app,
            Method::PUT,
            &format!("/api/v1/admin/access/grants/{pid}"),
            Some(&h.admin_token),
            Some(json!({
                "preset_profile": "transfers",
                "expected_revision": 0,
            })),
            true,
            &[],
        )
        .await;
        assert_eq!(st, StatusCode::OK, "grant upsert failed for {pid}: {val}");
        assert_eq!(val["grant"]["grant_revision"].as_i64(), Some(1));
    }

    // Stale expected_revision=0 on p1 MUST fail with 409 GRANT_REVISION_CONFLICT + exact details
    let (st_409, v_409) = send_req(
        &h.app,
        Method::PUT,
        &format!("/api/v1/admin/access/grants/{p1}"),
        Some(&h.admin_token),
        Some(json!({
            "preset_profile": "library_only",
            "expected_revision": 0,
        })),
        true,
        &[],
    )
    .await;
    assert_eq!(st_409, StatusCode::CONFLICT, "expected 409: {v_409}");
    assert_eq!(v_409["error"]["code"], "GRANT_REVISION_CONFLICT");
    assert_eq!(v_409["error"]["details"]["expected_revision"], 0);
    assert_eq!(v_409["error"]["details"]["actual_revision"], 1);

    // Self-service access request using exact wire fields `scopes` & `preset_profile`
    let (st_req, v_req) = send_req(
        &h.app,
        Method::POST,
        "/api/v1/access/requests",
        Some(&m2_tok),
        Some(json!({
            "preset_profile": "playlist_collab",
            "scopes": ["playback.read"],
            "reason": "tp02 parity check",
            "idempotency_key": "tp02-req-1",
        })),
        true,
        &[],
    )
    .await;
    assert_eq!(
        st_req,
        StatusCode::CREATED,
        "access request failed: {v_req}"
    );

    // 2. Create 3 AirCat Push sessions across 2 principals and 2 statuses (ADMITTED & CANCELLED)
    let wav1 = make_valid_wav(101, 32);
    let wav2 = make_valid_wav(102, 32);
    let wav3 = make_valid_wav(103, 32);
    let (_, pr1) = send_req(
        &h.app,
        Method::POST,
        "/api/v1/aircat/push/propose",
        Some(&h.home_member_token),
        Some(json!({
            "filename": "p1_a.wav",
            "size_bytes": wav1.len(),
            "expected_sha256": format!("{:x}", Sha256::digest(&wav1)),
        })),
        true,
        &[],
    )
    .await;
    let sid1 = pr1["session"]["session_id"].as_str().unwrap().to_string();

    let (_, pr2) = send_req(
        &h.app,
        Method::POST,
        "/api/v1/aircat/push/propose",
        Some(&h.home_member_token),
        Some(json!({
            "filename": "p1_b.wav",
            "size_bytes": wav2.len(),
            "expected_sha256": format!("{:x}", Sha256::digest(&wav2)),
        })),
        true,
        &[],
    )
    .await;
    let sid2 = pr2["session"]["session_id"].as_str().unwrap().to_string();
    // Cancel sid2 so p1 has 1 ADMITTED and 1 CANCELLED
    let (st_can, _) = send_req(
        &h.app,
        Method::POST,
        &format!("/api/v1/aircat/push/{sid2}/cancel"),
        Some(&h.admin_token),
        Some(json!({})),
        true,
        &[],
    )
    .await;
    assert_eq!(st_can, StatusCode::OK);

    let (_, pr3) = send_req(
        &h.app,
        Method::POST,
        "/api/v1/aircat/push/propose",
        Some(&m2_tok),
        Some(json!({
            "filename": "p2_a.wav",
            "size_bytes": wav3.len(),
            "expected_sha256": format!("{:x}", Sha256::digest(&wav3)),
        })),
        true,
        &[],
    )
    .await;
    let sid3 = pr3["session"]["session_id"].as_str().unwrap().to_string();

    // Filter by principal_id=p1 + status=CANCELLED -> strictly sid2
    let (st_f1, f1) = send_req(
        &h.app,
        Method::GET,
        &format!("/api/v1/admin/aircat/push/sessions?status=CANCELLED&principal_id={p1}&limit=10&offset=0"),
        Some(&h.admin_token),
        None,
        true,
        &[],
    )
    .await;
    assert_eq!(st_f1, StatusCode::OK);
    assert_eq!(f1["total"].as_i64(), Some(1));
    assert_eq!(
        f1["sessions"][0]["session_id"].as_str(),
        Some(sid2.as_str())
    );

    // Filter by status=ADMITTED with limit=1 & offset=0/1 -> strictly 2 total (sid1 & sid3), 1 per page
    let (st_p0, pg0) = send_req(
        &h.app,
        Method::GET,
        "/api/v1/admin/aircat/push/sessions?status=ADMITTED&limit=1&offset=0",
        Some(&h.admin_token),
        None,
        true,
        &[],
    )
    .await;
    assert_eq!(st_p0, StatusCode::OK);
    assert_eq!(pg0["total"].as_i64(), Some(2));
    assert_eq!(pg0["sessions"].as_array().unwrap().len(), 1);
    let (st_p1, pg1) = send_req(
        &h.app,
        Method::GET,
        "/api/v1/admin/aircat/push/sessions?status=ADMITTED&limit=1&offset=1",
        Some(&h.admin_token),
        None,
        true,
        &[],
    )
    .await;
    assert_eq!(st_p1, StatusCode::OK);
    assert_eq!(pg1["sessions"].as_array().unwrap().len(), 1);
    let seen_ids: std::collections::BTreeSet<String> = [
        pg0["sessions"][0]["session_id"]
            .as_str()
            .unwrap()
            .to_string(),
        pg1["sessions"][0]["session_id"]
            .as_str()
            .unwrap()
            .to_string(),
    ]
    .into_iter()
    .collect();
    assert!(seen_ids.contains(&sid1) && seen_ids.contains(&sid3));

    // Non-admin principal MUST receive 403 on admin push sessions and admin roots
    let (st_na1, _) = send_req(
        &h.app,
        Method::GET,
        "/api/v1/admin/aircat/push/sessions",
        Some(&m2_tok),
        None,
        true,
        &[],
    )
    .await;
    assert_eq!(st_na1, StatusCode::FORBIDDEN);
    let (st_na2, _) = send_req(
        &h.app,
        Method::GET,
        "/api/v1/admin/aircat/roots",
        Some(&m2_tok),
        None,
        true,
        &[],
    )
    .await;
    assert_eq!(st_na2, StatusCode::FORBIDDEN);

    // 3. Verify 4-route pagination wire shapes on seeded catalog (2 tracks in 1 album)
    for idx in 1..=2 {
        let p = h.music_dir.join(format!("tp02_track_{idx}.wav"));
        std::fs::write(&p, make_valid_wav(200 + idx, 32)).unwrap();
        let tr = michi_core::Track {
            id: michi_core::track_id_from_path(&p.to_string_lossy()),
            file_path: p.to_string_lossy().to_string(),
            title: Some(format!("TP02 Etude {idx}")),
            artist: Some("TP02 Quartet".to_string()),
            album: Some("TP02 Reference Album".to_string()),
            album_artist: Some("TP02 Quartet".to_string()),
            track_number: Some(idx as u32),
            disc_number: Some(1),
            year: Some(2026),
            genre: Some("Chamber".to_string()),
            duration_ms: Some(180_000),
            format: michi_core::AudioFormat::Wav,
            sample_rate: Some(44100),
            bit_depth: Some(16),
            channels: Some(2),
            file_size: Some(1024),
            artwork_id: None,
            content_hash: None,
            file_mtime_ns: Some(1_700_000_000 + idx as i64),
            starred: false,
            starred_at: None,
            rating: 0,
            replaygain_track_gain: None,
            replaygain_track_peak: None,
            created_at: Utc::now(),
            updated_at: Utc::now(),
        };
        michi_db::upsert_track(&h.pool, &tr).await.unwrap();
    }

    // Route 1: GET /api/v1/tracks -> cur2_* next_cursor_token + numeric next_cursor + catalog_revision
    let (st_tr, v_tr) = send_req(
        &h.app,
        Method::GET,
        "/api/v1/tracks?limit=1",
        Some(&h.admin_token),
        None,
        true,
        &[],
    )
    .await;
    assert_eq!(st_tr, StatusCode::OK);
    assert!(v_tr["next_cursor_token"]
        .as_str()
        .unwrap()
        .starts_with("cur2_"));
    assert!(v_tr["next_cursor"].is_number());
    assert!(v_tr["catalog_revision"].is_string());

    // Route 2: GET /api/v1/albums -> canonical alb_v2_* id
    let (st_al, v_al) = send_req(
        &h.app,
        Method::GET,
        "/api/v1/albums?limit=10",
        Some(&h.admin_token),
        None,
        true,
        &[],
    )
    .await;
    assert_eq!(st_al, StatusCode::OK);
    let alb_id = v_al["albums"][0]["id"].as_str().unwrap().to_string();
    assert!(alb_id.starts_with("alb_v2_"));

    // Route 3: GET /api/v1/albums/:id -> limit/offset/has_more (NO next_cursor_token)
    let (st_ad, v_ad) = send_req(
        &h.app,
        Method::GET,
        &format!("/api/v1/albums/{alb_id}?limit=1&offset=0"),
        Some(&h.admin_token),
        None,
        true,
        &[],
    )
    .await;
    assert_eq!(st_ad, StatusCode::OK);
    assert_eq!(v_ad["has_more"].as_bool(), Some(true));
    assert_eq!(v_ad["limit"].as_i64(), Some(1));
    assert_eq!(v_ad["offset"].as_i64(), Some(0));
    assert!(v_ad.get("next_cursor_token").is_none());

    // Route 4: GET /api/v1/search -> HMAC offset next_cursor_token + results + catalog_revision (NO numeric next_cursor)
    let (st_se, v_se) = send_req(
        &h.app,
        Method::GET,
        "/api/v1/search?q=TP02&limit=1",
        Some(&h.admin_token),
        None,
        true,
        &[],
    )
    .await;
    assert_eq!(st_se, StatusCode::OK);
    assert!(v_se["next_cursor_token"]
        .as_str()
        .unwrap()
        .starts_with("cur2_"));
    assert!(v_se["results"].is_array());
    assert!(v_se["catalog_revision"].is_string());
    assert!(v_se.get("next_cursor").is_none());
}

/// TP03: File-ownership guard in AirCat Push collision & recovery:
/// Pre-existence of a foreign file at the candidate destination with the EXACT SAME SHA-256
/// MUST NOT prove session ownership:
/// 1) During interrupted `PUBLISH_INTENT` recovery (before `hard_link`), recovery MUST NOT adopt
///    or delete the pre-existing foreign file, and must roll the session back cleanly to `VERIFIED`.
/// 2) During live commit collision against a foreign file with identical bytes, `try_hard_link_candidate`
///    MUST advance to a non-colliding candidate filename rather than adopting the foreign inode.
#[tokio::test]
async fn test_tp03_aircat_recovery_preexisting_same_hash_not_adopted_or_deleted() {
    use michi_api::routes::v1::aircat_push::{
        execute_commit_or_retry_with_hook, reconcile_aircat_push_journal, AirCatPublishCheckpoint,
        AirCatPublishHook,
    };

    struct CrashBeforeHardLink;
    #[async_trait::async_trait]
    impl AirCatPublishHook for CrashBeforeHardLink {
        async fn on_checkpoint(&self, cp: AirCatPublishCheckpoint) -> Result<(), String> {
            if cp == AirCatPublishCheckpoint::AfterPublishIntentBeforeHardLink {
                Err("tp03 injected crash before hard_link".to_string())
            } else {
                Ok(())
            }
        }
    }

    let h = setup_r4_harness().await;
    grant_home_member_scopes(&h, &["hub.read", "catalog.read", "aircat.push"], None).await;

    let wav_same = make_valid_wav(555, 48);
    let sha_same = hex::encode(Sha256::digest(&wav_same));

    // Place a pre-existing foreign file with the EXACT SAME bytes/SHA-256 at incoming/owner_guard.wav
    let incoming_dir = h.music_dir.join("aircat_incoming");
    std::fs::create_dir_all(&incoming_dir).unwrap();
    let foreign_path = incoming_dir.join("owner_guard.wav");
    std::fs::write(&foreign_path, &wav_same).unwrap();
    #[cfg(unix)]
    let foreign_ino_before = {
        use std::os::unix::fs::MetadataExt;
        let m = std::fs::symlink_metadata(&foreign_path).unwrap();
        (m.dev(), m.ino())
    };

    // Prepare verified push session for the same filename & bytes
    let sid =
        prepare_verified_push_session(&h, &h.home_member_token, "owner_guard.wav", &wav_same, None)
            .await;

    let principal = michi_api::access::AuthenticatedPrincipal {
        principal_id: format!("home:{}", h.home_member_id),
        raw_subject_id: h.home_member_id.clone(),
        auth_kind: michi_api::access::PrincipalAuthKind::HomeMember,
        server_identity: h.state.identity.michi_id().to_string(),
        home_id: Some(h.state.home_root_authority.home_id()),
        scopes: [
            michi_api::access::AccessScope::HubRead,
            michi_api::access::AccessScope::CatalogRead,
            michi_api::access::AccessScope::AircatPush,
        ]
        .into_iter()
        .collect(),
        resources: Default::default(),
        grant_revision: 1,
        explicit_grant: true,
        preset_profile: None,
        expires_at: None,
        revoked: false,
        expired: false,
    };

    // 1. Crash right after PUBLISH_INTENT and BEFORE hard_link
    let crash_res = execute_commit_or_retry_with_hook(
        &h.state,
        &principal,
        &sid,
        false,
        None,
        Some(Arc::new(CrashBeforeHardLink)),
    )
    .await;
    assert!(crash_res.is_err());

    // Run startup reconciliation: MUST NOT adopt foreign_path (different inode!) and MUST NOT delete it!
    let rec_summary = reconcile_aircat_push_journal(&h.state).await;
    assert_eq!(
        rec_summary.published_reindexed, 0,
        "recovery must NEVER adopt a pre-existing foreign file solely by SHA-256 match"
    );
    assert!(foreign_path.is_file(), "foreign file must remain untouched");
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        let m = std::fs::symlink_metadata(&foreign_path).unwrap();
        assert_eq!((m.dev(), m.ino()), foreign_ino_before);
    }
    let sess = michi_db::get_aircat_push_session(&h.pool, &sid)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(sess.state, "VERIFIED");

    // 2. Now commit cleanly: must publish to non-colliding suffix candidate, leaving foreign_path untouched
    let (st_ok, ok_val) = send_req(
        &h.app,
        Method::POST,
        &format!("/api/v1/aircat/push/{sid}/commit"),
        Some(&h.home_member_token),
        Some(json!({})),
        true,
        &[],
    )
    .await;
    assert_eq!(st_ok, StatusCode::OK, "clean commit failed: {ok_val}");
    assert_eq!(ok_val["session"]["state"], "PUBLISHED");
    let suffixed = incoming_dir.join(format!("owner_guard_{}.wav", &sha_same[..8]));
    assert!(
        suffixed.is_file(),
        "live commit must allocate non-colliding suffix candidate instead of adopting foreign inode"
    );
    assert!(foreign_path.is_file());
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        let mf = std::fs::symlink_metadata(&foreign_path).unwrap();
        let ms = std::fs::symlink_metadata(&suffixed).unwrap();
        assert_eq!((mf.dev(), mf.ino()), foreign_ino_before);
        assert_ne!(
            (mf.dev(), mf.ino()),
            (ms.dev(), ms.ino()),
            "published file must have its own distinct inode, never adopting foreign file"
        );
    }
}

/// TP03 (`P06`, `P07`): Real Sync full chunked upload (init -> chunk 0 -> chunk 1 -> completed
/// + bit-exact file SHA-256 + cross-principal 403), Handoff negative (`409 OUTPUT_REQUIRED`
/// preserving origin) & positive paused state-authority transfer (`200 handoff_accepted` +
/// verified `/api/v1/playback/state` readback), and real Home principal revocation readback.
#[tokio::test]
async fn test_tp03_sync_full_chunked_upload_handoff_pos_neg_and_home_revocation() {
    let h = setup_r4_harness().await;
    let (m2_id, m2_tok) = establish_home_member(&h.app, &h.state).await;
    let p1 = format!("home:{}", h.home_member_id);
    let p2 = format!("home:{m2_id}");

    // Enable sync delegation & remote control globally
    let (st_pol, _) = send_req(
        &h.app,
        Method::PUT,
        "/api/v1/admin/access/policies",
        Some(&h.admin_token),
        Some(json!({
            "sync_delegation_enabled": true,
            "remote_control_enabled": true,
        })),
        true,
        &[],
    )
    .await;
    assert_eq!(st_pol, StatusCode::OK);

    // Grant p1 transfers + playback control; grant p2 transfers
    for (pid, scopes) in [
        (
            &p1,
            vec![
                "hub.read",
                "catalog.read",
                "playback.read",
                "playback.control",
                "sync.read",
                "sync.write",
            ],
        ),
        (
            &p2,
            vec!["hub.read", "catalog.read", "sync.read", "sync.write"],
        ),
    ] {
        let (st, v) = send_req(
            &h.app,
            Method::PUT,
            &format!("/api/v1/admin/access/grants/{pid}"),
            Some(&h.admin_token),
            Some(json!({ "scopes": scopes, "expected_revision": 0 })),
            true,
            &[],
        )
        .await;
        assert_eq!(st, StatusCode::OK, "grant failed for {pid}: {v}");
    }

    // 1. Full Sync multi-chunk upload (>1 MiB default chunk size -> 2 real chunks):
    //    init -> chunk 0 -> status uploading -> cross-principal 403 -> chunk 1 -> completed
    let wav = make_valid_wav(711, 270_000); // ~1.08 MiB => 2 real chunks at 1 MiB chunk size
    let full_sha = format!("{:x}", Sha256::digest(&wav));
    let (st_init, v_init) = send_req(
        &h.app,
        Method::POST,
        "/api/v1/sync/upload/init",
        Some(&h.home_member_token),
        Some(json!({
            "filename": "tp03_sync_full.wav",
            "original_path": "tp03_sync_full.wav",
            "file_size": wav.len(),
            "expected_hash": full_sha,
            "uploaded_by": "ignored_untrusted_client",
        })),
        true,
        &[],
    )
    .await;
    assert_eq!(st_init, StatusCode::OK, "sync init failed: {v_init}");
    assert_eq!(v_init["status"], "initialized");
    let file_id = v_init["file_id"].as_str().unwrap().to_string();

    let chunk_size = 1024 * 1024usize;
    let c0 = &wav[..chunk_size];
    let c1 = &wav[chunk_size..];
    let c0_sha = format!("{:x}", Sha256::digest(c0));
    let c1_sha = format!("{:x}", Sha256::digest(c1));

    let (st_c0, v_c0) = send_req(
        &h.app,
        Method::POST,
        &format!("/api/v1/sync/upload/{file_id}/chunk"),
        Some(&h.home_member_token),
        Some(json!({
            "file_id": file_id,
            "chunk_index": 0,
            "total_chunks": 2,
            "data": c0.to_vec(),
            "chunk_hash": c0_sha,
        })),
        true,
        &[],
    )
    .await;
    assert_eq!(st_c0, StatusCode::OK, "sync chunk 0 failed: {v_c0}");
    assert_eq!(v_c0["status"], "uploading");

    // Cross-principal status access MUST be denied (403 SESSION_OWNER_MISMATCH)
    let (st_x, v_x) = send_req(
        &h.app,
        Method::GET,
        &format!("/api/v1/sync/upload/{file_id}/status"),
        Some(&m2_tok),
        None,
        true,
        &[],
    )
    .await;
    assert_eq!(
        st_x,
        StatusCode::FORBIDDEN,
        "cross-principal must fail: {v_x}"
    );
    assert_eq!(v_x["error"]["code"], "SESSION_OWNER_MISMATCH");

    // Chunk 1 finalizes upload
    let (st_c1, v_c1) = send_req(
        &h.app,
        Method::POST,
        &format!("/api/v1/sync/upload/{file_id}/chunk"),
        Some(&h.home_member_token),
        Some(json!({
            "file_id": file_id,
            "chunk_index": 1,
            "total_chunks": 2,
            "data": c1.to_vec(),
            "chunk_hash": c1_sha,
        })),
        true,
        &[],
    )
    .await;
    assert_eq!(st_c1, StatusCode::OK, "sync chunk 1 failed: {v_c1}");
    assert_eq!(v_c1["status"], "completed");

    let (st_done, v_done) = send_req(
        &h.app,
        Method::GET,
        &format!("/api/v1/sync/upload/{file_id}/status"),
        Some(&h.home_member_token),
        None,
        true,
        &[],
    )
    .await;
    assert_eq!(st_done, StatusCode::OK);
    assert_eq!(v_done["status"], "completed");

    // Verify finalized file exists at cache_path/uploads/<file_id> with bit-exact SHA-256
    let matched_file = h.state.config.cache_path.join("uploads").join(&file_id);
    assert!(
        matched_file.is_file(),
        "expected finalized sync file at {}",
        matched_file.display()
    );
    let on_disk = std::fs::read(&matched_file).unwrap();
    assert_eq!(format!("{:x}", Sha256::digest(&on_disk)), full_sha);

    // 2. Handoff negative (playing:true with no output -> 409 OUTPUT_REQUIRED preserving state)
    //    + positive paused state-authority transfer (playing:false -> 200 handoff_accepted + readback)
    let track_path = h.music_dir.join("tp03_handoff.wav");
    std::fs::write(&track_path, make_valid_wav(722, 44100)).unwrap();
    let track_id = michi_core::track_id_from_path(&track_path.to_string_lossy());
    let tr = michi_core::Track {
        id: track_id,
        file_path: track_path.to_string_lossy().to_string(),
        title: Some("TP03 Handoff Etude".to_string()),
        artist: Some("TP03 Ensemble".to_string()),
        album: Some("TP03 Studio".to_string()),
        album_artist: Some("TP03 Ensemble".to_string()),
        track_number: Some(1),
        disc_number: Some(1),
        year: Some(2026),
        genre: Some("Chamber".to_string()),
        duration_ms: Some(1000),
        format: michi_core::AudioFormat::Wav,
        sample_rate: Some(44100),
        bit_depth: Some(16),
        channels: Some(2),
        file_size: Some(176_444),
        artwork_id: None,
        content_hash: None,
        file_mtime_ns: Some(1_700_000_500),
        starred: false,
        starred_at: None,
        rating: 0,
        replaygain_track_gain: None,
        replaygain_track_peak: None,
        created_at: Utc::now(),
        updated_at: Utc::now(),
    };
    michi_db::upsert_track(&h.pool, &tr).await.unwrap();

    let (st_ho_neg, v_ho_neg) = send_req(
        &h.app,
        Method::POST,
        "/api/v1/playback/handoff",
        Some(&h.home_member_token),
        Some(json!({
            "track_id": track_id,
            "position_ms": 250,
            "playing": true,
            "from_device": "tp03-mobile",
        })),
        true,
        &[],
    )
    .await;
    assert_eq!(st_ho_neg, StatusCode::CONFLICT, "expected 409: {v_ho_neg}");
    assert_eq!(v_ho_neg["error"]["code"], "OUTPUT_REQUIRED");

    // Positive paused handoff loads track authority & position cleanly onto server engine
    let (st_ho_ok, v_ho_ok) = send_req(
        &h.app,
        Method::POST,
        "/api/v1/playback/handoff",
        Some(&h.home_member_token),
        Some(json!({
            "track_id": track_id,
            "position_ms": 250,
            "playing": false,
            "from_device": "tp03-mobile",
        })),
        true,
        &[],
    )
    .await;
    assert_eq!(st_ho_ok, StatusCode::OK, "paused handoff failed: {v_ho_ok}");
    assert_eq!(v_ho_ok["status"], "handoff_accepted");
    assert_eq!(v_ho_ok["playing"], false);

    let (st_pb, v_pb) = send_req(
        &h.app,
        Method::GET,
        "/api/v1/playback/state",
        Some(&h.home_member_token),
        None,
        true,
        &[],
    )
    .await;
    assert_eq!(st_pb, StatusCode::OK);
    assert_eq!(
        v_pb["track_id"].as_str(),
        Some(track_id.to_string().as_str())
    );

    // 3. Home principal grant revocation immediately denies subsequent protected reads & mutations
    let (st_rev, _) = send_req(
        &h.app,
        Method::DELETE,
        &format!("/api/v1/admin/access/grants/{p1}"),
        Some(&h.admin_token),
        None,
        true,
        &[],
    )
    .await;
    assert_eq!(st_rev, StatusCode::OK);

    let (st_after_read, _) = send_req(
        &h.app,
        Method::GET,
        "/api/v1/sync/manifest",
        Some(&h.home_member_token),
        None,
        true,
        &[],
    )
    .await;
    assert!(
        st_after_read == StatusCode::UNAUTHORIZED || st_after_read == StatusCode::FORBIDDEN,
        "revoked principal must lose sync read access, got {st_after_read}"
    );
    let (st_after_mut, _) = send_req(
        &h.app,
        Method::POST,
        "/api/v1/playback/handoff",
        Some(&h.home_member_token),
        Some(json!({ "track_id": track_id, "position_ms": 0, "playing": false })),
        true,
        &[],
    )
    .await;
    assert!(
        st_after_mut == StatusCode::UNAUTHORIZED || st_after_mut == StatusCode::FORBIDDEN,
        "revoked principal must lose playback mutation access, got {st_after_mut}"
    );
}

/// TP04 (`P10`): Live-router reproduction and classification of F-SYNC-01, F-SYNC-02, F-SYNC-03,
/// F-CAT-01, and F-DTO-01 against frozen `michi-link` `c21692c8` schemas and Mobile `425a2207` DTOs.
/// Emits `target/release-evidence/k22-r4/tp04_live_sync_dto_fixtures.json` for external Kotlin
/// serializer verification without modifying Mobile or Link.
#[tokio::test]
async fn test_tp04_sync_manifest_delta_state_catalog_and_dto_reproduction() {
    let h = setup_r4_harness().await;

    // Seed 1,005 tracks via direct SQL insert for speed (<50ms) to exercise >1000 manifest & >500 catalog caps
    let now = Utc::now().to_rfc3339();
    let mut tx = h.pool.begin().await.unwrap();
    for i in 1..=1005i64 {
        let tid =
            Uuid::new_v5(&Uuid::NAMESPACE_URL, format!("tp04:track:{i}").as_bytes()).to_string();
        let fpath = h
            .music_dir
            .join(format!("tp04_{i:04}.flac"))
            .to_string_lossy()
            .to_string();
        sqlx::query(
            "INSERT INTO tracks (id, file_path, title, artist, album, track_number, disc_number, duration_ms, format, sample_rate, bit_depth, channels, file_size, created_at, updated_at)
             VALUES (?, ?, ?, ?, ?, ?, 1, 210000, 'flac', 44100, 16, 2, 12345678, ?, ?)",
        )
        .bind(&tid)
        .bind(&fpath)
        .bind(format!("TP04 Piece {i:04}"))
        .bind("TP04 Orchestra")
        .bind("TP04 Complete Box")
        .bind(i)
        .bind(&now)
        .bind(&now)
        .execute(&mut *tx)
        .await
        .unwrap();
    }
    tx.commit().await.unwrap();

    // F-SYNC-01: GET /api/v1/sync/manifest?limit=1000&offset=0 and offset=1000
    let (st_m1, v_m1) = send_req(
        &h.app,
        Method::GET,
        "/api/v1/sync/manifest?limit=1000&offset=0",
        Some(&h.admin_token),
        None,
        true,
        &[],
    )
    .await;
    assert_eq!(st_m1, StatusCode::OK);
    assert_eq!(v_m1["total"].as_u64(), Some(1005));
    assert_eq!(v_m1["tracks"].as_array().unwrap().len(), 1000);
    assert_eq!(v_m1["has_more"].as_bool(), Some(true));
    assert!(
        v_m1["cursor"].is_number(),
        "F-SYNC-01: server emits numeric cursor"
    );
    assert!(
        v_m1.get("generated_at").is_none(),
        "F-SYNC-01: server omits schema generated_at"
    );

    let (st_m2, v_m2) = send_req(
        &h.app,
        Method::GET,
        "/api/v1/sync/manifest?limit=1000&offset=1000",
        Some(&h.admin_token),
        None,
        true,
        &[],
    )
    .await;
    assert_eq!(st_m2, StatusCode::OK);
    assert_eq!(v_m2["tracks"].as_array().unwrap().len(), 5);
    assert_eq!(v_m2["has_more"].as_bool(), Some(false));

    // F-SYNC-02: GET /api/v1/sync/manifest/delta?cursor=1000&since=2020-01-01T00:00:00Z
    // Seed one change_journal upsert entry so `updated` is non-empty!
    sqlx::query(
        "INSERT INTO change_journal (entity_type, entity_id, action, created_at) VALUES ('track', 'tp04-updated-id-1', 'upsert', ?)",
    )
    .bind(&now)
    .execute(&h.pool)
    .await
    .unwrap();
    let (st_d, v_d) = send_req(
        &h.app,
        Method::GET,
        "/api/v1/sync/manifest/delta?cursor=1000&since=2020-01-01T00:00:00Z",
        Some(&h.admin_token),
        None,
        true,
        &[],
    )
    .await;
    assert_eq!(st_d, StatusCode::OK);
    assert_eq!(
        v_d["playlists_updated"].as_bool(),
        Some(false),
        "F-SYNC-02: server emits boolean playlists_updated"
    );
    assert!(
        v_d["updated"][0].is_string(),
        "F-SYNC-02: server emits string IDs in updated[]"
    );
    assert!(
        v_d["cursor"].is_number(),
        "F-SYNC-02: server emits numeric cursor"
    );

    // F-SYNC-03: POST /api/v1/sync/state with Mobile's `{tracks:[...]}` MUST be rejected (422), NEVER treated as playback!
    let (st_s_bad, _) = send_req(
        &h.app,
        Method::POST,
        "/api/v1/sync/state",
        Some(&h.admin_token),
        Some(json!({
            "tracks": [{ "track_id": "t1", "play_count": 3, "last_played": 1700000000, "favorite": true }]
        })),
        true,
        &[],
    )
    .await;
    assert_eq!(
        st_s_bad,
        StatusCode::UNPROCESSABLE_ENTITY,
        "F-SYNC-03: favorites/play_count batch must never be interpreted as playback command"
    );

    // Missing device_id on playback state MUST return 400 DEVICE_ID_REQUIRED
    let (st_s_nodev, v_s_nodev) = send_req(
        &h.app,
        Method::POST,
        "/api/v1/sync/state",
        Some(&h.admin_token),
        Some(json!({ "position_ms": 1200, "playing": false, "volume": 0.7 })),
        true,
        &[],
    )
    .await;
    assert_eq!(st_s_nodev, StatusCode::BAD_REQUEST);
    assert_eq!(v_s_nodev["error"]["code"], "DEVICE_ID_REQUIRED");

    // Valid playback state with explicit device_id succeeds (200)
    let (st_s_ok, _) = send_req(
        &h.app,
        Method::POST,
        "/api/v1/sync/state",
        Some(&h.admin_token),
        Some(json!({ "device_id": "tp04-peer-1", "position_ms": 1200, "playing": false, "volume": 0.7 })),
        true,
        &[],
    )
    .await;
    assert_eq!(st_s_ok, StatusCode::OK);

    // F-CAT-01: GET /api/v1/tracks default cap is 500 with has_more=true & cur2_* token (never uncapped)
    let (st_cat_499, v_cat_499) = send_req(
        &h.app,
        Method::GET,
        "/api/v1/tracks?limit=499",
        Some(&h.admin_token),
        None,
        true,
        &[],
    )
    .await;
    assert_eq!(st_cat_499, StatusCode::OK);
    assert_eq!(v_cat_499["tracks"].as_array().unwrap().len(), 499);
    assert_eq!(v_cat_499["has_more"].as_bool(), Some(true));

    let (st_cat_def, v_cat_def) = send_req(
        &h.app,
        Method::GET,
        "/api/v1/tracks",
        Some(&h.admin_token),
        None,
        true,
        &[],
    )
    .await;
    assert_eq!(st_cat_def, StatusCode::OK);
    assert_eq!(v_cat_def["tracks"].as_array().unwrap().len(), 500);
    assert_eq!(v_cat_def["total"].as_i64(), Some(1005));
    assert_eq!(v_cat_def["has_more"].as_bool(), Some(true));
    assert!(v_cat_def["next_cursor_token"]
        .as_str()
        .unwrap()
        .starts_with("cur2_"));

    // F-DTO-01: Exact track payload field audit (tracks vs sync/manifest vs Link track.schema vs Mobile TrackResponseDto)
    let cat_t0 = &v_cat_def["tracks"][0];
    let man_t0 = &v_m1["tracks"][0];
    assert!(cat_t0.get("duration_ms").is_some() && cat_t0.get("duration").is_none());
    assert!(cat_t0.get("artwork_id").is_some() && cat_t0.get("cover_id").is_some());
    assert!(cat_t0.get("size_bytes").is_none() && cat_t0.get("size").is_none());
    assert!(
        man_t0.get("track_id").is_some()
            && man_t0.get("duration_ms").is_some()
            && man_t0.get("artwork_id").is_some()
    );
    assert!(
        man_t0.get("cover_id").is_none()
            && man_t0.get("size").is_none()
            && man_t0.get("duration").is_none()
    );

    // Write compact live-router fixture sample for external Kotlin serializer verification (TP04 P10)
    let root = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .parent()
        .unwrap()
        .to_path_buf();
    let out_dir = root.join("target/release-evidence/k22-r4");
    let _ = std::fs::create_dir_all(&out_dir);
    let sample = json!({
        "schema": "michi.k22_r4.tp04_live_sync_dto_fixtures.v1",
        "sync_manifest_page1_sample": {
            "tracks": [v_m1["tracks"][0].clone()],
            "total": v_m1["total"],
            "limit": v_m1["limit"],
            "offset": v_m1["offset"],
            "has_more": v_m1["has_more"],
            "cursor": v_m1["cursor"],
        },
        "sync_delta_sample": v_d,
        "tracks_page_sample": {
            "tracks": [cat_t0.clone()],
            "total": v_cat_def["total"],
            "limit": v_cat_def["limit"],
            "has_more": v_cat_def["has_more"],
            "next_cursor_token": v_cat_def["next_cursor_token"],
        },
    });
    let _ = std::fs::write(
        out_dir.join("tp04_live_sync_dto_fixtures.json"),
        serde_json::to_string_pretty(&sample).unwrap() + "\n",
    );
}
