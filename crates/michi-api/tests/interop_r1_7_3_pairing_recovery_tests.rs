//! KILLCRITIC R1.7.3 — Physical Interoperability & Pairing Recovery Suite
//!
//! Certifies mandatory regression matrix:
//! - MS01: Unauthenticated canonical `POST /api/v1/pair/start` with Ed25519 challenge
//! - MS02: PIN associated with exact session, device metadata, identity, and expiry
//! - MS03: Authorized HTTPS-only admin PIN display policy (`GET /api/v1/pair/sessions`)
//! - MS04: Absence of public PIN exposure (`/pair/start`, `/server/info`, `/discovery/status`, `/diagnostics`)
//! - MS05: Isolation of simultaneous pairing sessions + admin cancellation enforcement
//! - MS06: Single-use consumption + PIN wiping after confirm + replay rejection
//! - MS07: Garbage collection of expired sessions + bounded display store (`MAX_PAIRING_DISPLAY_ENTRIES`)
//! - MS08: Home Enrollment QR generation (`GET /api/v1/aircat/enrollment-qr`) + local SVG rendering (`POST /api/v1/aircat/enrollment-qr/svg`) + forged-payload rejection
//! - MS09: Rejection of unauthenticated and non-admin QR/PIN requests
//! - MS10: Rejection of cleartext HTTP and unconfigured-TLS QR/PIN requests (`403 TLS_REQUIRED` / `503 TLS_NOT_CONFIGURED`)
//! - MS13–MS17: Full Home enrollment request -> pending -> explicit approve/reject -> mutual auth -> revocation & access block
//! - MS21: Absence of secret leakage across public & diagnostic endpoints and QR payloads
//! - MS23: Legacy `/api/v1/pair/qr` compatibility, explicit non-Home/non-AirCat segregation, and scannable SVG generation

use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::path::Path;
use std::sync::Arc;

use axum::body::Body;
use axum::extract::ConnectInfo;
use axum::http::{header, Request, StatusCode};
use base64::Engine;
use ed25519_dalek::{Signer, SigningKey};
use michi_api::routes::v1::pair::{
    cleanup_expired_pairing_state, PairingSessionDisplayStatus, PendingPairingSessionRecord,
    MAX_PAIRING_DISPLAY_ENTRIES,
};
use michi_api::{
    create_router, AirCatTlsInfo, AirCatTlsVerifiedConnection, AndroidTrustVerificationStatus,
    AppState, TlsCertificateProfile, TlsTrustMode,
};
use michi_config::Config;
use michi_identity::{IdentityManager, MichiId};
use serde_json::{json, Value};
use tower::ServiceExt;
use uuid::Uuid;

fn gen_client() -> (SigningKey, String, String) {
    let sk = SigningKey::generate(&mut rand::rngs::OsRng);
    let vk = sk.verifying_key();
    let pk = michi_identity::encode_base64url(&vk.to_bytes());
    let mid = MichiId::from_public_key(&vk).to_base64url();
    (sk, pk, mid)
}

fn pair_start_body(sk: &SigningKey, pk: &str, mid: &str, name: &str) -> Value {
    let mut nonce_raw = [0u8; 24];
    use rand::RngCore;
    rand::rngs::OsRng.fill_bytes(&mut nonce_raw);
    let nonce = michi_identity::encode_base64url(&nonce_raw);
    let sig = michi_identity::encode_base64url(&sk.sign(&nonce_raw).to_bytes());
    json!({
        "device_name": name,
        "device_type": "mobile",
        "roles": ["mobile_player", "remote_controller"],
        "auth_strategy": "SERVER_CODE",
        "michi_id": mid,
        "public_key": pk,
        "challenge_nonce": nonce,
        "challenge_signature": sig,
    })
}

async fn build_r173_app(tmp: &Path, with_tls: bool) -> (axum::Router, AppState, String, String) {
    let music_dir = tmp.join("music");
    let config_dir = tmp.join("config");
    let cache_dir = tmp.join("cache");
    std::fs::create_dir_all(&music_dir).unwrap();
    std::fs::create_dir_all(&config_dir).unwrap();
    std::fs::create_dir_all(&cache_dir).unwrap();

    let db_path = tmp.join("r173.db");
    let db_url = format!("sqlite://{}", db_path.display());
    let pool = michi_db::init_pool(&db_url).await.unwrap();

    let cfg = Config {
        port: 19090,
        music_paths: vec![music_dir],
        config_path: config_dir.clone(),
        cache_path: cache_dir,
        database_url: db_url,
        version: "1.0.0-rc.4",
        sync_peers: Vec::new(),
        sync_name: "michi-r173-test".to_string(),
        listenbrainz_token: None,
        lastfm_token: None,
        scrobble_enabled: false,
        auth_username: Some("admin".to_string()),
        auth_password: Some("AdminSecretPass123!".to_string()),
        auth_enabled: true,
        allow_registration: false,
        server_id: Uuid::new_v4(),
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
        trusted_proxies: vec![IpAddr::V4(Ipv4Addr::LOCALHOST)],
        deployment_platform: "zimaos".into(),
    };

    let identity =
        Arc::new(IdentityManager::load_or_generate(&cfg.config_path, "R1.7.3 Server", "").unwrap());
    let admin_id = Uuid::new_v4();
    michi_db::create_user(&pool, &admin_id, "admin", "AdminSecretPass123!", true)
        .await
        .unwrap();
    let user_id = Uuid::new_v4();
    michi_db::create_user(&pool, &user_id, "listener", "UserPass123!", false)
        .await
        .unwrap();

    let state = AppState::new_with_identity(cfg, pool, Some(admin_id), identity);
    let admin_token = state.auth_sessions.create_session(admin_id).await.unwrap();
    let user_token = state.auth_sessions.create_session(user_id).await.unwrap();

    if with_tls {
        let fake_spki = format!(
            "sha256/{}",
            base64::engine::general_purpose::STANDARD.encode([0x5Au8; 32])
        );
        *state.aircat_tls.write().await = Some(AirCatTlsInfo {
            pinned_base_url: "https://192.168.31.69:19443".to_string(),
            tls_spki_sha256: fake_spki,
            cert_path: config_dir.join("tls/fullchain.pem"),
            key_path: config_dir.join("tls/server.key"),
            tls_port: 19443,
            tls_trust_mode: TlsTrustMode::CaChained,
            certificate_profile: TlsCertificateProfile::CaIssuedChainPresent,
            chain_cryptographically_verified: true,
            android_trust_verification_status:
                AndroidTrustVerificationStatus::VerifiedWithExplicitTrustRoots,
            cert_chain_len: 2,
            cert_not_before: None,
            cert_not_after: Some("2028-01-01T00:00:00Z".to_string()),
        });
        state.set_aircat_tls_listener_ready(true);
    }

    let app = create_router(state.clone());
    (app, state, admin_token, user_token)
}

async fn json_body(res: axum::response::Response) -> Value {
    let bytes = axum::body::to_bytes(res.into_body(), 1024 * 1024)
        .await
        .unwrap();
    serde_json::from_slice(&bytes).unwrap_or(Value::Null)
}

fn https_req(
    method: &str,
    uri: &str,
    token: Option<&str>,
    body: Option<Value>,
    peer_ip: Ipv4Addr,
) -> Request<Body> {
    let mut builder = Request::builder()
        .method(method)
        .uri(uri)
        .extension(AirCatTlsVerifiedConnection)
        .extension(ConnectInfo(SocketAddr::new(IpAddr::V4(peer_ip), 50123)));
    if let Some(tok) = token {
        builder = builder.header(header::AUTHORIZATION, format!("Bearer {tok}"));
    }
    if let Some(val) = body {
        builder = builder.header(header::CONTENT_TYPE, "application/json");
        builder.body(Body::from(val.to_string())).unwrap()
    } else {
        builder.body(Body::empty()).unwrap()
    }
}

fn http_req(
    method: &str,
    uri: &str,
    token: Option<&str>,
    body: Option<Value>,
    peer_ip: Ipv4Addr,
) -> Request<Body> {
    let mut builder = Request::builder()
        .method(method)
        .uri(uri)
        .extension(ConnectInfo(SocketAddr::new(IpAddr::V4(peer_ip), 50124)));
    if let Some(tok) = token {
        builder = builder.header(header::AUTHORIZATION, format!("Bearer {tok}"));
    }
    if let Some(val) = body {
        builder = builder.header(header::CONTENT_TYPE, "application/json");
        builder.body(Body::from(val.to_string())).unwrap()
    } else {
        builder.body(Body::empty()).unwrap()
    }
}

/// MS01–MS07: Safe SERVER_CODE PIN lifecycle, HTTPS-only admin viewing, isolation,
/// single-use consumption, cancellation, expiry GC, and bounded memory.
#[tokio::test]
async fn test_r173_ms01_to_ms07_pin_session_lifecycle_security_and_bounds() {
    let tmp = tempfile::tempdir().unwrap();
    let (app, state, admin_token, user_token) = build_r173_app(tmp.path(), true).await;

    let (sk_a, pk_a, mid_a) = gen_client();
    let (sk_b, pk_b, mid_b) = gen_client();

    // MS01: Real unpaired client starts pairing WITHOUT any bearer token
    let start_a_res = app
        .clone()
        .oneshot(http_req(
            "POST",
            "/api/v1/pair/start",
            None,
            Some(pair_start_body(&sk_a, &pk_a, &mid_a, "Pixel 8 Pro")),
            Ipv4Addr::new(192, 168, 31, 41),
        ))
        .await
        .unwrap();
    assert_eq!(start_a_res.status(), StatusCode::OK);
    let start_a = json_body(start_a_res).await;
    let sid_a = start_a["session_id"].as_str().unwrap().to_string();

    // MS04: PIN MUST NEVER appear in /pair/start response
    assert!(start_a.get("pin").is_none());

    // MS05: Simultaneous second client from different IP
    let start_b_res = app
        .clone()
        .oneshot(http_req(
            "POST",
            "/api/v1/pair/start",
            None,
            Some(pair_start_body(&sk_b, &pk_b, &mid_b, "Galaxy S24")),
            Ipv4Addr::new(192, 168, 31, 42),
        ))
        .await
        .unwrap();
    assert_eq!(start_b_res.status(), StatusCode::OK);
    let start_b = json_body(start_b_res).await;
    let sid_b = start_b["session_id"].as_str().unwrap().to_string();
    assert_ne!(sid_a, sid_b);

    // MS03 / MS09 / MS10: GET /api/v1/pair/sessions rejects cleartext HTTP, unauth, and non-admin
    let cleartext = app
        .clone()
        .oneshot(http_req(
            "GET",
            "/api/v1/pair/sessions",
            Some(&admin_token),
            None,
            Ipv4Addr::LOCALHOST,
        ))
        .await
        .unwrap();
    assert_eq!(cleartext.status(), StatusCode::FORBIDDEN);
    assert_eq!(json_body(cleartext).await["error"]["code"], "TLS_REQUIRED");

    let unauth = app
        .clone()
        .oneshot(https_req(
            "GET",
            "/api/v1/pair/sessions",
            None,
            None,
            Ipv4Addr::LOCALHOST,
        ))
        .await
        .unwrap();
    assert_eq!(unauth.status(), StatusCode::UNAUTHORIZED);

    let non_admin = app
        .clone()
        .oneshot(https_req(
            "GET",
            "/api/v1/pair/sessions",
            Some(&user_token),
            None,
            Ipv4Addr::LOCALHOST,
        ))
        .await
        .unwrap();
    assert_eq!(non_admin.status(), StatusCode::FORBIDDEN);

    // MS02 + MS03: Authenticated HTTPS admin receives both sessions with distinct PINs & Cache-Control: no-store
    let admin_list = app
        .clone()
        .oneshot(https_req(
            "GET",
            "/api/v1/pair/sessions",
            Some(&admin_token),
            None,
            Ipv4Addr::LOCALHOST,
        ))
        .await
        .unwrap();
    assert_eq!(admin_list.status(), StatusCode::OK);
    let cc = admin_list
        .headers()
        .get(header::CACHE_CONTROL)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("");
    assert!(
        cc.contains("no-store"),
        "PIN list must be Cache-Control: no-store"
    );
    let list_json = json_body(admin_list).await;
    assert_eq!(list_json["active_count"], 2);
    let sessions = list_json["sessions"].as_array().unwrap();
    let rec_a = sessions.iter().find(|s| s["session_id"] == sid_a).unwrap();
    let rec_b = sessions.iter().find(|s| s["session_id"] == sid_b).unwrap();
    assert_eq!(rec_a["device_name"], "Pixel 8 Pro");
    assert_eq!(rec_a["client_michi_id"], mid_a);
    assert_eq!(rec_a["source_ip"], "192.168.31.41");
    assert_eq!(rec_a["status"], "pending");
    let pin_a = rec_a["pin"].as_str().unwrap().to_string();
    let pin_b = rec_b["pin"].as_str().unwrap().to_string();
    assert_eq!(pin_a.len(), 6);
    assert_eq!(pin_b.len(), 6);

    // MS04 / MS21: PIN MUST NEVER appear in /server/info, /discovery/status, or /diagnostics
    for (uri, auth) in [
        ("/api/v1/server/info", None),
        ("/api/v1/discovery/status", None),
        ("/api/v1/diagnostics", Some(admin_token.as_str())),
    ] {
        let resp = app
            .clone()
            .oneshot(https_req("GET", uri, auth, None, Ipv4Addr::LOCALHOST))
            .await
            .unwrap();
        assert_eq!(resp.status(), StatusCode::OK);
        let text = json_body(resp).await.to_string();
        assert!(!text.contains(&pin_a), "PIN leaked in {uri}");
        assert!(!text.contains(&pin_b), "PIN leaked in {uri}");
    }

    // MS05: Cross-session PIN mismatch fails cleanly (confirm A with wrong PIN)
    let wrong_pin = if pin_a == "000000" {
        "111111"
    } else {
        "000000"
    };
    let mismatch = app
        .clone()
        .oneshot(http_req(
            "POST",
            "/api/v1/pair/confirm",
            None,
            Some(json!({
                "session_id": sid_a,
                "pin": wrong_pin,
                "michi_id": mid_a,
                "public_key": pk_a,
            })),
            Ipv4Addr::new(192, 168, 31, 41),
        ))
        .await
        .unwrap();
    assert_eq!(mismatch.status(), StatusCode::UNAUTHORIZED);

    // MS06: Single-use confirm succeeds for A, wipes PIN, and rejects replay
    let confirm_a = app
        .clone()
        .oneshot(http_req(
            "POST",
            "/api/v1/pair/confirm",
            None,
            Some(json!({
                "session_id": sid_a,
                "pin": pin_a,
                "michi_id": mid_a,
                "public_key": pk_a,
            })),
            Ipv4Addr::new(192, 168, 31, 41),
        ))
        .await
        .unwrap();
    assert_eq!(confirm_a.status(), StatusCode::OK);
    let confirm_a_json = json_body(confirm_a).await;
    assert!(confirm_a_json["token"].as_str().is_some());

    let replay_a = app
        .clone()
        .oneshot(http_req(
            "POST",
            "/api/v1/pair/confirm",
            None,
            Some(json!({
                "session_id": sid_a,
                "pin": pin_a,
                "michi_id": mid_a,
                "public_key": pk_a,
            })),
            Ipv4Addr::new(192, 168, 31, 41),
        ))
        .await
        .unwrap();
    assert_eq!(replay_a.status(), StatusCode::CONFLICT);

    // MS05: Admin cancels session B -> PIN wiped and confirm fails closed
    let cancel_b = app
        .clone()
        .oneshot(https_req(
            "POST",
            &format!("/api/v1/pair/sessions/{sid_b}/cancel"),
            Some(&admin_token),
            Some(json!({})),
            Ipv4Addr::LOCALHOST,
        ))
        .await
        .unwrap();
    assert_eq!(cancel_b.status(), StatusCode::OK);

    let confirm_b_after_cancel = app
        .clone()
        .oneshot(http_req(
            "POST",
            "/api/v1/pair/confirm",
            None,
            Some(json!({
                "session_id": sid_b,
                "pin": pin_b,
                "michi_id": mid_b,
                "public_key": pk_b,
            })),
            Ipv4Addr::new(192, 168, 31, 42),
        ))
        .await
        .unwrap();
    assert_eq!(confirm_b_after_cancel.status(), StatusCode::NOT_FOUND);

    // Verify PINs for both confirmed A and cancelled B are wiped (`null`)
    let post_list = app
        .clone()
        .oneshot(https_req(
            "GET",
            "/api/v1/pair/sessions",
            Some(&admin_token),
            None,
            Ipv4Addr::LOCALHOST,
        ))
        .await
        .unwrap();
    let post_json = json_body(post_list).await;
    assert_eq!(post_json["active_count"], 0);
    for s in post_json["sessions"].as_array().unwrap() {
        assert!(s["pin"].is_null(), "Resolved session must wipe PIN: {s}");
    }

    // MS07: Expired session garbage collection & strict memory cap
    {
        let mut store = state.pairing_session_store.write().await;
        let past = chrono::Utc::now() - chrono::Duration::minutes(10);
        for i in 0..(MAX_PAIRING_DISPLAY_ENTRIES + 25) {
            store.insert_pending(PendingPairingSessionRecord {
                session_id: Uuid::new_v4(),
                device_name: format!("Flood {i}"),
                device_type: "mobile".into(),
                roles: vec!["mobile_player".into()],
                client_michi_id: mid_a.clone(),
                source_ip: "192.168.31.99".into(),
                pin: "999999".into(),
                created_at: past,
                expires_at: past + chrono::Duration::minutes(1),
                attempts_remaining: 5,
                status: PairingSessionDisplayStatus::Pending,
                resolved_at: None,
            });
        }
        assert!(store.record_count() <= MAX_PAIRING_DISPLAY_ENTRIES);
    }
    cleanup_expired_pairing_state(&state).await;
    {
        let store = state.pairing_session_store.read().await;
        assert_eq!(store.active_pending_count(), 0);
    }
}

/// MS08–MS10 + MS13–MS17 + MS21: Home Enrollment QR, local SVG renderer, fail-closed TLS/auth,
/// full pending -> approve/reject -> mutual auth -> revocation & access block.
#[tokio::test]
async fn test_r173_ms08_to_ms17_home_qr_svg_approval_rejection_auth_and_revocation() {
    let tmp = tempfile::tempdir().unwrap();

    // MS10 (TLS not configured): fail-closed 503 TLS_NOT_CONFIGURED on both QR and PIN sessions
    let (no_tls_app, _no_tls_state, no_tls_admin, _) =
        build_r173_app(&tmp.path().join("notls"), false).await;
    for uri in ["/api/v1/aircat/enrollment-qr", "/api/v1/pair/sessions"] {
        let r = no_tls_app
            .clone()
            .oneshot(http_req(
                "GET",
                uri,
                Some(&no_tls_admin),
                None,
                Ipv4Addr::LOCALHOST,
            ))
            .await
            .unwrap();
        assert_eq!(r.status(), StatusCode::SERVICE_UNAVAILABLE);
        assert_eq!(json_body(r).await["error"]["code"], "TLS_NOT_CONFIGURED");
    }

    // TLS configured instance
    let (app, state, admin_token, user_token) = build_r173_app(&tmp.path().join("tls"), true).await;

    // MS10 (cleartext HTTP when TLS configured): 403 TLS_REQUIRED
    let qr_http = app
        .clone()
        .oneshot(http_req(
            "GET",
            "/api/v1/aircat/enrollment-qr",
            Some(&admin_token),
            None,
            Ipv4Addr::LOCALHOST,
        ))
        .await
        .unwrap();
    assert_eq!(qr_http.status(), StatusCode::FORBIDDEN);
    assert_eq!(json_body(qr_http).await["error"]["code"], "TLS_REQUIRED");

    // MS09: Unauthenticated & non-admin rejected on enrollment-qr and enrollment-qr/svg
    let qr_unauth = app
        .clone()
        .oneshot(https_req(
            "GET",
            "/api/v1/aircat/enrollment-qr",
            None,
            None,
            Ipv4Addr::LOCALHOST,
        ))
        .await
        .unwrap();
    assert_eq!(qr_unauth.status(), StatusCode::UNAUTHORIZED);

    let qr_non_admin = app
        .clone()
        .oneshot(https_req(
            "GET",
            "/api/v1/aircat/enrollment-qr",
            Some(&user_token),
            None,
            Ipv4Addr::LOCALHOST,
        ))
        .await
        .unwrap();
    assert_eq!(qr_non_admin.status(), StatusCode::FORBIDDEN);

    // MS08: Authenticated HTTPS admin generates canonical AirCatTrustedEnrollmentQr (exact 10 camelCase fields)
    let qr_res = app
        .clone()
        .oneshot(https_req(
            "GET",
            "/api/v1/aircat/enrollment-qr",
            Some(&admin_token),
            None,
            Ipv4Addr::LOCALHOST,
        ))
        .await
        .unwrap();
    assert_eq!(qr_res.status(), StatusCode::OK);
    assert_eq!(
        qr_res
            .headers()
            .get(header::CACHE_CONTROL)
            .and_then(|v| v.to_str().ok()),
        Some("no-store")
    );
    let qr_json = json_body(qr_res).await;
    let obj = qr_json.as_object().unwrap();
    // Exact 10 fields required by Kotlin `Json { ignoreUnknownKeys = false }`
    assert_eq!(
        obj.len(),
        10,
        "QR payload must have EXACTLY 10 fields for Kotlin ignoreUnknownKeys=false"
    );
    assert_eq!(qr_json["type"], "michi.aircat.home.enrollment.v1");
    assert_eq!(qr_json["homeId"], state.home_root_authority.home_id());
    assert_eq!(
        qr_json["authorityMichiId"],
        state.home_root_authority.home_id()
    );
    assert_eq!(
        qr_json["authorityPublicKeyBase64Url"],
        state.home_root_authority.public_key_base64url()
    );
    assert_eq!(
        qr_json["sourceMichiId"],
        state.identity.michi_id().to_base64url()
    );
    assert_eq!(qr_json["pinnedBaseUrl"], "https://192.168.31.69:19443");
    assert!(qr_json["tlsSpkiSha256"]
        .as_str()
        .unwrap()
        .starts_with("sha256/"));
    let issued = qr_json["issuedAtMillis"].as_i64().unwrap();
    let expires = qr_json["expiresAtMillis"].as_i64().unwrap();
    assert!(expires > issued && expires - issued <= 600_000);

    // MS08: Local SVG renderer accepts valid server payload and rejects forged foreign URL/homeId
    let svg_res = app
        .clone()
        .oneshot(https_req(
            "POST",
            "/api/v1/aircat/enrollment-qr/svg",
            Some(&admin_token),
            Some(qr_json.clone()),
            Ipv4Addr::LOCALHOST,
        ))
        .await
        .unwrap();
    assert_eq!(svg_res.status(), StatusCode::OK);
    assert!(svg_res
        .headers()
        .get(header::CONTENT_TYPE)
        .unwrap()
        .to_str()
        .unwrap()
        .contains("image/svg+xml"));
    let svg_bytes = axum::body::to_bytes(svg_res.into_body(), 1024 * 1024)
        .await
        .unwrap();
    let svg_str = String::from_utf8(svg_bytes.to_vec()).unwrap();
    assert!(svg_str.contains("<svg") && svg_str.contains("shape-rendering=\"crispEdges\""));

    let mut forged = qr_json.clone();
    forged["pinnedBaseUrl"] = json!("https://evil.attacker.invalid:443");
    let forged_res = app
        .clone()
        .oneshot(https_req(
            "POST",
            "/api/v1/aircat/enrollment-qr/svg",
            Some(&admin_token),
            Some(forged),
            Ipv4Addr::LOCALHOST,
        ))
        .await
        .unwrap();
    assert_eq!(forged_res.status(), StatusCode::UNPROCESSABLE_ENTITY);

    // MS13: Two Mobile clients submit Home enrollment requests
    let home_id = qr_json["homeId"].as_str().unwrap().to_string();
    let (sk1, pk1, mid1) = gen_client();
    let (sk2, pk2, mid2) = gen_client();

    let submit_enrollment =
        |sk: &SigningKey, pk: &str, mid: &str, name: &str, app_c: axum::Router, hid: String| {
            let pk_s = pk.to_string();
            let mid_s = mid.to_string();
            let name_s = name.to_string();
            let sk_c = sk.clone();
            async move {
                let ch_res = app_c
                    .clone()
                    .oneshot(https_req(
                        "POST",
                        "/api/v1/home/enrollment/challenge",
                        None,
                        Some(json!({
                            "home_id": hid,
                            "client_michi_id": mid_s,
                            "client_public_key": pk_s,
                            "purpose": "home_enrollment",
                        })),
                        Ipv4Addr::new(192, 168, 31, 50),
                    ))
                    .await
                    .unwrap();
                assert_eq!(ch_res.status(), StatusCode::OK);
                let ch = json_body(ch_res).await;
                let challenge_id = ch["challenge_id"].as_str().unwrap();
                let nonce = ch["challenge_nonce"].as_str().unwrap();
                let server_mid = ch["server_michi_id"].as_str().unwrap();
                let sig = michi_identity::sign_home_enrollment_pop(
                    &sk_c,
                    &hid,
                    server_mid,
                    &mid_s,
                    &pk_s,
                    challenge_id,
                    nonce,
                );

                let req_res = app_c
                    .clone()
                    .oneshot(https_req(
                        "POST",
                        "/api/v1/home/enrollment/request",
                        None,
                        Some(json!({
                            "challenge_id": challenge_id,
                            "home_id": hid,
                            "client_michi_id": mid_s,
                            "client_public_key": pk_s,
                            "device_name": name_s,
                            "device_type": "mobile",
                            "requested_roles": ["mobile_player", "remote_controller"],
                            "client_signature": sig,
                        })),
                        Ipv4Addr::new(192, 168, 31, 50),
                    ))
                    .await
                    .unwrap();
                assert_eq!(req_res.status(), StatusCode::ACCEPTED);
                let body = json_body(req_res).await;
                (
                    body["request_id"].as_str().unwrap().to_string(),
                    body["claim_token"].as_str().unwrap().to_string(),
                )
            }
        };

    let (req1_id, claim1) = submit_enrollment(
        &sk1,
        &pk1,
        &mid1,
        "Pixel Approved",
        app.clone(),
        home_id.clone(),
    )
    .await;
    let (req2_id, claim2) = submit_enrollment(
        &sk2,
        &pk2,
        &mid2,
        "Pixel Rejected",
        app.clone(),
        home_id.clone(),
    )
    .await;

    // Pending list shows both
    let pending_res = app
        .clone()
        .oneshot(https_req(
            "GET",
            "/api/v1/home/enrollment/pending",
            Some(&admin_token),
            None,
            Ipv4Addr::LOCALHOST,
        ))
        .await
        .unwrap();
    assert_eq!(pending_res.status(), StatusCode::OK);
    let pending_json = json_body(pending_res).await;
    assert_eq!(pending_json["total"], 2);

    // MS14: Approve client 1
    let approve_res = app
        .clone()
        .oneshot(https_req(
            "POST",
            &format!("/api/v1/home/enrollment/{req1_id}/approve"),
            Some(&admin_token),
            Some(json!({})),
            Ipv4Addr::LOCALHOST,
        ))
        .await
        .unwrap();
    assert_eq!(approve_res.status(), StatusCode::OK);

    // MS15: Reject client 2
    let reject_res = app
        .clone()
        .oneshot(https_req(
            "POST",
            &format!("/api/v1/home/enrollment/{req2_id}/reject"),
            Some(&admin_token),
            Some(json!({})),
            Ipv4Addr::LOCALHOST,
        ))
        .await
        .unwrap();
    assert_eq!(reject_res.status(), StatusCode::OK);

    // Client 2 status reports rejected and NO membership
    let status2_res = app
        .clone()
        .oneshot(
            Request::builder()
                .method("GET")
                .uri(format!("/api/v1/home/enrollment/{req2_id}/status"))
                .header("X-Michi-Enrollment-Claim", &claim2)
                .extension(AirCatTlsVerifiedConnection)
                .extension(ConnectInfo(SocketAddr::new(
                    IpAddr::V4(Ipv4Addr::new(192, 168, 31, 50)),
                    50125,
                )))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(status2_res.status(), StatusCode::OK);
    let status2 = json_body(status2_res).await;
    assert_eq!(status2["status"], "rejected");
    assert!(status2["membership"].is_null());

    // Client 1 fetches approved membership
    let status1_res = app
        .clone()
        .oneshot(
            Request::builder()
                .method("GET")
                .uri(format!("/api/v1/home/enrollment/{req1_id}/status"))
                .header("X-Michi-Enrollment-Claim", &claim1)
                .extension(AirCatTlsVerifiedConnection)
                .extension(ConnectInfo(SocketAddr::new(
                    IpAddr::V4(Ipv4Addr::new(192, 168, 31, 50)),
                    50125,
                )))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(status1_res.status(), StatusCode::OK);
    let status1 = json_body(status1_res).await;
    assert_eq!(status1["status"], "approved");
    let membership1 = status1["membership"].clone();

    // MS16: Client 1 completes mutual cryptographic authentication
    let auth_ch_res = app
        .clone()
        .oneshot(https_req(
            "POST",
            "/api/v1/auth/challenge",
            None,
            Some(json!({
                "home_id": home_id,
                "client_michi_id": mid1,
                "client_public_key": pk1,
            })),
            Ipv4Addr::new(192, 168, 31, 50),
        ))
        .await
        .unwrap();
    assert_eq!(auth_ch_res.status(), StatusCode::OK);
    let auth_ch = json_body(auth_ch_res).await;
    let challenge_id = auth_ch["challenge_id"].as_str().unwrap();
    let challenge_nonce = auth_ch["challenge_nonce"].as_str().unwrap();
    let server_michi_id = auth_ch["server_michi_id"].as_str().unwrap();
    let auth_sig = michi_identity::sign_device_auth_challenge(
        &sk1,
        &home_id,
        server_michi_id,
        &mid1,
        challenge_id,
        challenge_nonce,
    );

    let auth_sess_res = app
        .clone()
        .oneshot(https_req(
            "POST",
            "/api/v1/auth/session",
            None,
            Some(json!({
                "challenge_id": challenge_id,
                "home_id": home_id,
                "client_michi_id": mid1,
                "client_public_key": pk1,
                "membership": membership1,
                "client_signature": auth_sig,
            })),
            Ipv4Addr::new(192, 168, 31, 50),
        ))
        .await
        .unwrap();
    assert_eq!(auth_sess_res.status(), StatusCode::OK);
    let auth_sess = json_body(auth_sess_res).await;
    let home_bearer = auth_sess["session_token"].as_str().unwrap().to_string();
    assert!(home_bearer.starts_with("michi_home_"));

    // R4-A01 / R4-T002: Fresh Home session starts conservative (manifest denied until explicit admin grant)
    let manifest_pre = app
        .clone()
        .oneshot(https_req(
            "GET",
            "/api/v1/aircat/manifest",
            Some(&home_bearer),
            None,
            Ipv4Addr::new(192, 168, 31, 50),
        ))
        .await
        .unwrap();
    assert_eq!(manifest_pre.status(), StatusCode::FORBIDDEN);

    let grant_res = app
        .clone()
        .oneshot(https_req(
            "PUT",
            &format!("/api/v1/admin/access/grants/home:{mid1}"),
            Some(&admin_token),
            Some(json!({
                "scopes": ["hub.read", "catalog.read", "aircat.pull"],
                "note": "R4-A01 explicit grant for MS16 AirCat manifest test"
            })),
            Ipv4Addr::LOCALHOST,
        ))
        .await
        .unwrap();
    assert_eq!(grant_res.status(), StatusCode::OK);

    // Authenticated Home session with explicit grant can read AirCat manifest
    let manifest_ok = app
        .clone()
        .oneshot(https_req(
            "GET",
            "/api/v1/aircat/manifest",
            Some(&home_bearer),
            None,
            Ipv4Addr::new(192, 168, 31, 50),
        ))
        .await
        .unwrap();
    assert_eq!(manifest_ok.status(), StatusCode::OK);

    // MS17: Revoke client 1 -> immediate access block (403/401)
    let revoke_res = app
        .clone()
        .oneshot(https_req(
            "POST",
            "/api/v1/home/revoke",
            Some(&admin_token),
            Some(json!({
                "device_michi_id": mid1,
                "reason": "R1.7.3 revocation test"
            })),
            Ipv4Addr::LOCALHOST,
        ))
        .await
        .unwrap();
    assert_eq!(revoke_res.status(), StatusCode::OK);

    let manifest_revoked = app
        .clone()
        .oneshot(https_req(
            "GET",
            "/api/v1/aircat/manifest",
            Some(&home_bearer),
            None,
            Ipv4Addr::new(192, 168, 31, 50),
        ))
        .await
        .unwrap();
    assert!(
        manifest_revoked.status() == StatusCode::UNAUTHORIZED
            || manifest_revoked.status() == StatusCode::FORBIDDEN
    );
}

/// MS23: Legacy `/api/v1/pair/qr` preserves backwards compatibility, produces high-contrast SVG,
/// marks itself non-Home/non-AirCat, and its claimed device token CANNOT access AirCat/Home.
#[tokio::test]
async fn test_r173_ms23_legacy_qr_segregation_and_scannable_svg() {
    let tmp = tempfile::tempdir().unwrap();
    let (app, _state, admin_token, _) = build_r173_app(tmp.path(), true).await;

    let gen_res = app
        .clone()
        .oneshot(https_req(
            "POST",
            "/api/v1/pair/qr",
            Some(&admin_token),
            Some(json!({ "server_url": "https://192.168.31.69:19443" })),
            Ipv4Addr::LOCALHOST,
        ))
        .await
        .unwrap();
    assert_eq!(gen_res.status(), StatusCode::OK);
    let gen_json = json_body(gen_res).await;
    assert_eq!(gen_json["qr_protocol"], "legacy_server_code_v1");
    assert_eq!(gen_json["grants_home_or_aircat"], false);
    assert_eq!(gen_json["mobile_home_scanner_compatible"], false);
    let qr_code = gen_json["qr_code"].as_str().unwrap();

    // SVG is clean high-contrast XML with Cache-Control: no-store
    let svg_res = app
        .clone()
        .oneshot(https_req(
            "GET",
            &format!("/api/v1/pair/qr/{qr_code}/svg"),
            None,
            None,
            Ipv4Addr::LOCALHOST,
        ))
        .await
        .unwrap();
    assert_eq!(svg_res.status(), StatusCode::OK);
    assert!(svg_res
        .headers()
        .get(header::CACHE_CONTROL)
        .unwrap()
        .to_str()
        .unwrap()
        .contains("no-store"));
    let svg_bytes = axum::body::to_bytes(svg_res.into_body(), 512 * 1024)
        .await
        .unwrap();
    let svg_text = String::from_utf8(svg_bytes.to_vec()).unwrap();
    assert!(svg_text.contains("<svg") && svg_text.contains("shape-rendering=\"crispEdges\""));

    // Claim legacy QR once -> yields legacy device token
    let claim_res = app
        .clone()
        .oneshot(https_req(
            "POST",
            &format!("/api/v1/pair/qr/{qr_code}/claim"),
            None,
            Some(json!({ "device_name": "Legacy Client", "device_type": "mobile" })),
            Ipv4Addr::new(192, 168, 31, 60),
        ))
        .await
        .unwrap();
    assert_eq!(claim_res.status(), StatusCode::OK);
    let legacy_token = json_body(claim_res).await["device_token"]
        .as_str()
        .unwrap()
        .to_string();

    // Second claim fails with 410 GONE (single use)
    let claim_again = app
        .clone()
        .oneshot(https_req(
            "POST",
            &format!("/api/v1/pair/qr/{qr_code}/claim"),
            None,
            Some(json!({ "device_name": "Legacy Replay" })),
            Ipv4Addr::new(192, 168, 31, 60),
        ))
        .await
        .unwrap();
    assert_eq!(claim_again.status(), StatusCode::GONE);

    // CRITICAL: Legacy QR token MUST NOT grant AirCat or Home admin privileges!
    let aircat_denied = app
        .clone()
        .oneshot(https_req(
            "GET",
            "/api/v1/aircat/manifest",
            Some(&legacy_token),
            None,
            Ipv4Addr::new(192, 168, 31, 60),
        ))
        .await
        .unwrap();
    assert!(
        aircat_denied.status() == StatusCode::UNAUTHORIZED
            || aircat_denied.status() == StatusCode::FORBIDDEN,
        "Legacy QR token must NEVER access AirCat manifest (got {})",
        aircat_denied.status()
    );
}
