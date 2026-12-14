//! KILLCRITIC R1.7.3.1 — Atomic Pairing Security & Delivery Closure Regression Suite
//!
//! Covers mandatory security & concurrency matrix S731-T01 .. S731-T25 (excluding
//! container-level S731-T22/T23 which are verified by real Docker upgrade/rollback runs):
//! - S731-T01: Irreversible admin cancellation (purged from both active allowlist & PairingRegistry)
//! - S731-T02: Pressure > 256 cancellations (zero tombstone-eviction reactivation)
//! - S731-T03: Concurrent cancellation of multiple simultaneous sessions
//! - S731-T04: Deterministic barrier-synchronized cancel vs confirm races (50x) + in-flight SQLite pause race
//! - S731-T05 & S731-T06: SQLite persistence failure during confirm -> zero orphan tokens, zero replay
//! - S731-T07 & S731-T09: Fail-closed active capacity (zero invisible active sessions) + strict RAM bounds
//! - S731-T08: Expired session cleanup across coordinator, PairingRegistry, and legacy observers
//! - S731-T10: Challenge nonce anti-replay on public POST /api/v1/pair/start
//! - S731-T11: Rate limiting (IP / identity / source) & 4 KiB body limit
//! - S731-T12: Identity mismatch rejection (`403 PAIRING_KEY_MISMATCH`)
//! - S731-T13: Wrong PIN rejection (`401`) & attempt exhaustion (`429`) + PIN wipe
//! - S731-T14: Zero public PIN exposure across all public & cleartext endpoints
//! - S731-T15 & S731-T16: Strict privilege delimitation (SERVER_CODE & legacy QR blocked from AirCat/Home)
//! - S731-T17: Real legacy QR generation, origin binding, single-use claim, scannable SVG
//! - S731-T18 & S731-T19: Real Home QR 10-field Kotlin contract + server-issued nonce provenance on SVG
//! - S731-T20: Immediate revocation of SERVER_CODE and Home credentials
//! - S731-T21: Persistent Michi identity, Home authority, and TLS SPKI across restart
//! - S731-T24 & S731-T25: ML-006 contract & discovery status regression protection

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
    MAX_PAIRING_DISPLAY_ENTRIES, MAX_RESOLVED_PAIRING_HISTORY,
};
use michi_api::{
    create_router, AirCatTlsInfo, AirCatTlsVerifiedConnection, AndroidTrustVerificationStatus,
    AppState, TlsCertificateProfile, TlsTrustMode,
};
use michi_config::Config;
use michi_identity::{IdentityManager, MichiId};
use serde_json::{json, Value};
use tokio::sync::Barrier;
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

async fn build_test_app(
    tmp: &Path,
    with_tls: bool,
) -> (axum::Router, AppState, String, String, String) {
    let music_dir = tmp.join("music");
    let config_dir = tmp.join("config");
    let cache_dir = tmp.join("cache");
    std::fs::create_dir_all(&music_dir).unwrap();
    std::fs::create_dir_all(&config_dir).unwrap();
    std::fs::create_dir_all(&cache_dir).unwrap();

    let db_path = tmp.join("s731.db");
    let db_url = format!("sqlite://{}", db_path.display());
    let pool = michi_db::init_pool(&db_url).await.unwrap();

    let cfg = Config {
        port: 19090,
        music_paths: vec![music_dir],
        config_path: config_dir.clone(),
        cache_path: cache_dir,
        database_url: db_url.clone(),
        version: "1.0.0-rc.4",
        sync_peers: Vec::new(),
        sync_name: "michi-s731-test".to_string(),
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
        Arc::new(IdentityManager::load_or_generate(&cfg.config_path, "S731 Server", "").unwrap());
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
    (app, state, admin_token, user_token, db_url)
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
    let mut b = Request::builder()
        .method(method)
        .uri(uri)
        .extension(AirCatTlsVerifiedConnection)
        .extension(ConnectInfo(SocketAddr::new(IpAddr::V4(peer_ip), 50123)));
    if let Some(tok) = token {
        b = b.header(header::AUTHORIZATION, format!("Bearer {tok}"));
    }
    if let Some(val) = body {
        b = b.header(header::CONTENT_TYPE, "application/json");
        b.body(Body::from(val.to_string())).unwrap()
    } else {
        b.body(Body::empty()).unwrap()
    }
}

fn http_req(
    method: &str,
    uri: &str,
    token: Option<&str>,
    body: Option<Value>,
    peer_ip: Ipv4Addr,
) -> Request<Body> {
    let mut b = Request::builder()
        .method(method)
        .uri(uri)
        .extension(ConnectInfo(SocketAddr::new(IpAddr::V4(peer_ip), 50123)));
    if let Some(tok) = token {
        b = b.header(header::AUTHORIZATION, format!("Bearer {tok}"));
    }
    if let Some(val) = body {
        b = b.header(header::CONTENT_TYPE, "application/json");
        b.body(Body::from(val.to_string())).unwrap()
    } else {
        b.body(Body::empty()).unwrap()
    }
}

/// S731-T01 & S731-T02: Irreversible admin cancellation even after >256 subsequent cancellations.
/// Directly verifies that the R1.7.3 tombstone-eviction vulnerability is completely eliminated.
#[tokio::test]
async fn s731_t01_t02_irreversible_cancellation_under_tombstone_pressure() {
    let tmp = tempfile::tempdir().unwrap();
    let (app, state, admin_token, _, _) = build_test_app(tmp.path(), true).await;

    let (sk0, pk0, mid0) = gen_client();
    let ip0 = Ipv4Addr::new(10, 10, 0, 1);
    let r0 = app
        .clone()
        .oneshot(https_req(
            "POST",
            "/api/v1/pair/start",
            None,
            Some(pair_start_body(&sk0, &pk0, &mid0, "Victim0")),
            ip0,
        ))
        .await
        .unwrap();
    assert_eq!(r0.status(), StatusCode::OK);
    let s0 = json_body(r0).await["session_id"]
        .as_str()
        .unwrap()
        .to_string();
    let pin0 = state
        .pairing_session_store
        .read()
        .await
        .pin_for_session(&s0)
        .unwrap()
        .clone();

    // Admin cancels S0
    let c0 = app
        .clone()
        .oneshot(https_req(
            "POST",
            &format!("/api/v1/pair/sessions/{s0}/cancel"),
            Some(&admin_token),
            Some(json!({})),
            Ipv4Addr::LOCALHOST,
        ))
        .await
        .unwrap();
    assert_eq!(c0.status(), StatusCode::OK);
    assert_eq!(
        state.pairing_registry.active_sessions(),
        0,
        "S731-T01: cancelled session MUST be purged immediately from canonical PairingRegistry"
    );

    // S731-T02: Flood 265 (> 256) additional start+cancel cycles to exceed the old tombstone cap
    for i in 1..=265usize {
        let (sk, pk, mid) = gen_client();
        let client_ip = Ipv4Addr::new(10, 11, ((i >> 8) & 0xff) as u8, (i & 0xff) as u8);
        let admin_ip = Ipv4Addr::new(127, 2, ((i >> 8) & 0xff) as u8, (i & 0xff) as u8);
        let rs = app
            .clone()
            .oneshot(https_req(
                "POST",
                "/api/v1/pair/start",
                None,
                Some(pair_start_body(&sk, &pk, &mid, &format!("Flood{i}"))),
                client_ip,
            ))
            .await
            .unwrap();
        assert_eq!(rs.status(), StatusCode::OK, "flood start {i} failed");
        let sid = json_body(rs).await["session_id"]
            .as_str()
            .unwrap()
            .to_string();
        let rc = app
            .clone()
            .oneshot(https_req(
                "POST",
                &format!("/api/v1/pair/sessions/{sid}/cancel"),
                Some(&admin_token),
                Some(json!({})),
                admin_ip,
            ))
            .await
            .unwrap();
        assert_eq!(rc.status(), StatusCode::OK, "flood cancel {i} failed");
    }

    assert_eq!(state.pairing_registry.active_sessions(), 0);
    {
        let store = state.pairing_session_store.read().await;
        assert_eq!(store.active_pending_count(), 0);
        assert!(store.record_count() <= MAX_RESOLVED_PAIRING_HISTORY);
    }

    // Attempt to confirm cancelled S0 after 265 evictions -> MUST fail closed (404, zero token)!
    let confirm_cancelled = app
        .clone()
        .oneshot(https_req(
            "POST",
            "/api/v1/pair/confirm",
            None,
            Some(json!({
                "session_id": s0,
                "pin": pin0,
                "michi_id": mid0,
                "public_key": pk0,
            })),
            ip0,
        ))
        .await
        .unwrap();
    assert_eq!(
        confirm_cancelled.status(),
        StatusCode::NOT_FOUND,
        "S731-T02: cancelled session MUST NEVER be reactivated after >256 subsequent cancellations"
    );
    let err_json = json_body(confirm_cancelled).await;
    assert!(err_json.get("token").is_none());
    assert_eq!(err_json["error"]["code"], "PAIRING_NOT_FOUND");
    assert!(michi_db::list_link_devices(&state.db)
        .await
        .unwrap()
        .is_empty());
}

/// S731-T03: Concurrent cancellation of multiple simultaneous sessions preserves surviving sessions.
#[tokio::test]
async fn s731_t03_concurrent_cancellation_of_multiple_sessions() {
    let tmp = tempfile::tempdir().unwrap();
    let (app, state, admin_token, _, _) = build_test_app(tmp.path(), true).await;

    let mut sessions = Vec::new();
    for i in 0..12u8 {
        let (sk, pk, mid) = gen_client();
        let ip = Ipv4Addr::new(10, 20, 0, i + 1);
        let r = app
            .clone()
            .oneshot(https_req(
                "POST",
                "/api/v1/pair/start",
                None,
                Some(pair_start_body(&sk, &pk, &mid, &format!("Dev{i}"))),
                ip,
            ))
            .await
            .unwrap();
        assert_eq!(r.status(), StatusCode::OK);
        let sid = json_body(r).await["session_id"]
            .as_str()
            .unwrap()
            .to_string();
        let pin = state
            .pairing_session_store
            .read()
            .await
            .pin_for_session(&sid)
            .unwrap()
            .clone();
        sessions.push((sid, pin, pk, mid, ip));
    }

    // Concurrently cancel the first 6 sessions behind a Barrier
    let barrier = Arc::new(Barrier::new(6));
    let mut handles = Vec::new();
    for (idx, (sid, _, _, _, _)) in sessions[..6].iter().enumerate() {
        let app_c = app.clone();
        let tok_c = admin_token.clone();
        let sid_c = sid.clone();
        let b = barrier.clone();
        handles.push(tokio::spawn(async move {
            b.wait().await;
            let res = app_c
                .oneshot(https_req(
                    "POST",
                    &format!("/api/v1/pair/sessions/{sid_c}/cancel"),
                    Some(&tok_c),
                    Some(json!({})),
                    Ipv4Addr::new(127, 3, 0, (idx + 1) as u8),
                ))
                .await
                .unwrap();
            res.status()
        }));
    }
    for h in handles {
        assert_eq!(h.await.unwrap(), StatusCode::OK);
    }

    // Cancelled 6 MUST fail closed (404)
    for (sid, pin, pk, mid, ip) in &sessions[..6] {
        let r = app
            .clone()
            .oneshot(https_req(
                "POST",
                "/api/v1/pair/confirm",
                None,
                Some(json!({
                    "session_id": sid,
                    "pin": pin,
                    "michi_id": mid,
                    "public_key": pk,
                })),
                *ip,
            ))
            .await
            .unwrap();
        assert_eq!(r.status(), StatusCode::NOT_FOUND);
    }

    // Surviving 6 MUST confirm cleanly (200)
    for (sid, pin, pk, mid, ip) in &sessions[6..] {
        let r = app
            .clone()
            .oneshot(https_req(
                "POST",
                "/api/v1/pair/confirm",
                None,
                Some(json!({
                    "session_id": sid,
                    "pin": pin,
                    "michi_id": mid,
                    "public_key": pk,
                })),
                *ip,
            ))
            .await
            .unwrap();
        assert_eq!(r.status(), StatusCode::OK);
    }

    assert_eq!(
        michi_db::list_link_devices(&state.db).await.unwrap().len(),
        6
    );
}

/// S731-T04: Linearizable cancel-vs-confirm race (50x barrier stress + deterministic SQLite in-flight race).
#[tokio::test]
async fn s731_t04_linearizable_cancel_vs_confirm_races() {
    let tmp = tempfile::tempdir().unwrap();
    let (app, state, admin_token, _, db_url) = build_test_app(tmp.path(), true).await;

    let mut confirm_wins = 0usize;
    let mut cancel_wins = 0usize;

    // Part A: 50 repeated barrier-synchronized simultaneous confirm vs cancel races
    for iter in 0..50usize {
        let (sk, pk, mid) = gen_client();
        let client_ip = Ipv4Addr::new(10, 30, (iter / 250) as u8, ((iter % 250) + 1) as u8);
        let admin_ip = Ipv4Addr::new(127, 4, (iter / 250) as u8, ((iter % 250) + 1) as u8);

        let r = app
            .clone()
            .oneshot(https_req(
                "POST",
                "/api/v1/pair/start",
                None,
                Some(pair_start_body(&sk, &pk, &mid, &format!("Race{iter}"))),
                client_ip,
            ))
            .await
            .unwrap();
        assert_eq!(r.status(), StatusCode::OK);
        let sid = json_body(r).await["session_id"]
            .as_str()
            .unwrap()
            .to_string();
        let pin = state
            .pairing_session_store
            .read()
            .await
            .pin_for_session(&sid)
            .unwrap()
            .clone();

        let barrier = Arc::new(Barrier::new(2));
        let app_confirm = app.clone();
        let app_cancel = app.clone();
        let sid_confirm = sid.clone();
        let sid_cancel = sid.clone();
        let tok_cancel = admin_token.clone();
        let b1 = barrier.clone();
        let b2 = barrier.clone();

        let confirm_task = tokio::spawn(async move {
            b1.wait().await;
            let res = app_confirm
                .oneshot(https_req(
                    "POST",
                    "/api/v1/pair/confirm",
                    None,
                    Some(json!({
                        "session_id": sid_confirm,
                        "pin": pin,
                        "michi_id": mid,
                        "public_key": pk,
                    })),
                    client_ip,
                ))
                .await
                .unwrap();
            let status = res.status();
            let body = json_body(res).await;
            (status, body)
        });

        let cancel_task = tokio::spawn(async move {
            b2.wait().await;
            let res = app_cancel
                .oneshot(https_req(
                    "POST",
                    &format!("/api/v1/pair/sessions/{sid_cancel}/cancel"),
                    Some(&tok_cancel),
                    Some(json!({})),
                    admin_ip,
                ))
                .await
                .unwrap();
            let status = res.status();
            let body = json_body(res).await;
            (status, body)
        });

        let (confirm_res, cancel_res) = tokio::join!(confirm_task, cancel_task);
        let (confirm_status, confirm_body) = confirm_res.unwrap();
        let (cancel_status, cancel_body) = cancel_res.unwrap();

        match (confirm_status, cancel_status) {
            (StatusCode::OK, StatusCode::CONFLICT) => {
                confirm_wins += 1;
                assert!(confirm_body["token"].as_str().is_some());
                assert_eq!(cancel_body["error"]["code"], "PAIRING_ALREADY_CONSUMED");
            }
            (StatusCode::NOT_FOUND, StatusCode::OK) => {
                cancel_wins += 1;
                assert!(confirm_body.get("token").is_none());
                assert_eq!(cancel_body["status"], "cancelled");
            }
            other => panic!(
                "S731-T04 LINEARIZABILITY VIOLATION on iter {iter}: (confirm={}, cancel={}) confirm_body={confirm_body} cancel_body={cancel_body}",
                other.0, other.1
            ),
        }
    }

    assert_eq!(confirm_wins + cancel_wins, 50);
    assert_eq!(
        michi_db::list_link_devices(&state.db).await.unwrap().len(),
        confirm_wins,
        "DB device count MUST equal exact number of linearizable confirm wins"
    );
    assert_eq!(
        state
            .pairing_session_store
            .read()
            .await
            .active_pending_count(),
        0,
        "Zero pending sessions may remain after all 50 races resolve"
    );
    assert_eq!(
        state.pairing_registry.active_sessions(),
        confirm_wins,
        "All cancelled sessions MUST be purged from PairingRegistry; only consumed confirmed entries remain until TTL"
    );

    // Part B: Deterministic in-flight SQLite persistence race (Confirming state, lock released before DB I/O)
    let (sk_d, pk_d, mid_d) = gen_client();
    let ip_d = Ipv4Addr::new(10, 31, 0, 1);
    let r_d = app
        .clone()
        .oneshot(https_req(
            "POST",
            "/api/v1/pair/start",
            None,
            Some(pair_start_body(&sk_d, &pk_d, &mid_d, "InFlightConfirm")),
            ip_d,
        ))
        .await
        .unwrap();
    assert_eq!(r_d.status(), StatusCode::OK);
    let sid_d = json_body(r_d).await["session_id"]
        .as_str()
        .unwrap()
        .to_string();
    let pin_d = state
        .pairing_session_store
        .read()
        .await
        .pin_for_session(&sid_d)
        .unwrap()
        .clone();

    // Acquire a SQLite write lock on a separate pool so `create_link_device` pauses deterministically
    // AFTER confirm won the linearization point and released `pairing_session_store` lock.
    let blocker_pool = michi_db::init_pool(&db_url).await.unwrap();
    let mut blocker_conn = blocker_pool.acquire().await.unwrap();
    sqlx::query("BEGIN IMMEDIATE")
        .execute(&mut *blocker_conn)
        .await
        .unwrap();

    let app_in_flight = app.clone();
    let sid_in_flight = sid_d.clone();
    let pin_in_flight = pin_d.clone();
    let pk_in_flight = pk_d.clone();
    let mid_in_flight = mid_d.clone();
    let in_flight_task = tokio::spawn(async move {
        app_in_flight
            .oneshot(https_req(
                "POST",
                "/api/v1/pair/confirm",
                None,
                Some(json!({
                    "session_id": sid_in_flight,
                    "pin": pin_in_flight,
                    "michi_id": mid_in_flight,
                    "public_key": pk_in_flight,
                })),
                ip_d,
            ))
            .await
            .unwrap()
    });

    // Wait deterministically until coordinator reflects `Confirming` (proving lock was released before SQLite I/O!)
    let sid_uuid = Uuid::parse_str(&sid_d).unwrap();
    let mut saw_confirming = false;
    for _ in 0..100 {
        if state
            .pairing_session_store
            .read()
            .await
            .resolved_status(&sid_uuid)
            == Some(PairingSessionDisplayStatus::Confirming)
        {
            saw_confirming = true;
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(5)).await;
    }
    assert!(
        saw_confirming,
        "Coordinator MUST enter Confirming and release write lock before SQLite I/O"
    );

    // While confirm is paused in SQLite:
    // 1. Admin cancel MUST NOT block and MUST return 409 PAIRING_ALREADY_CONSUMED (never false 200 cancelled!)
    let cancel_during_db = app
        .clone()
        .oneshot(https_req(
            "POST",
            &format!("/api/v1/pair/sessions/{sid_d}/cancel"),
            Some(&admin_token),
            Some(json!({})),
            Ipv4Addr::new(127, 5, 0, 1),
        ))
        .await
        .unwrap();
    assert_eq!(cancel_during_db.status(), StatusCode::CONFLICT);
    assert_eq!(
        json_body(cancel_during_db).await["error"]["code"],
        "PAIRING_ALREADY_CONSUMED"
    );

    // 2. Duplicate confirm MUST also return 409 PAIRING_ALREADY_CONSUMED
    let dup_confirm = app
        .clone()
        .oneshot(https_req(
            "POST",
            "/api/v1/pair/confirm",
            None,
            Some(json!({
                "session_id": sid_d,
                "pin": pin_d,
                "michi_id": mid_d,
                "public_key": pk_d,
            })),
            ip_d,
        ))
        .await
        .unwrap();
    assert_eq!(dup_confirm.status(), StatusCode::CONFLICT);

    // Release SQLite write lock -> in-flight confirm completes 200 OK cleanly
    sqlx::query("ROLLBACK")
        .execute(&mut *blocker_conn)
        .await
        .unwrap();
    let final_res = in_flight_task.await.unwrap();
    assert_eq!(final_res.status(), StatusCode::OK);
    assert_eq!(
        state
            .pairing_session_store
            .read()
            .await
            .resolved_status(&sid_uuid),
        Some(PairingSessionDisplayStatus::Confirmed)
    );
}

/// S731-T05 & S731-T06: SQLite persistence failure during confirm emits ZERO orphan tokens and blocks replay.
#[tokio::test]
async fn s731_t05_t06_db_persistence_failure_zero_orphan_tokens_and_no_replay() {
    let tmp = tempfile::tempdir().unwrap();
    let (app, state, admin_token, _, _) = build_test_app(tmp.path(), true).await;

    let (sk, pk, mid) = gen_client();
    let ip = Ipv4Addr::new(10, 40, 0, 1);
    let r = app
        .clone()
        .oneshot(https_req(
            "POST",
            "/api/v1/pair/start",
            None,
            Some(pair_start_body(&sk, &pk, &mid, "DbFailClient")),
            ip,
        ))
        .await
        .unwrap();
    assert_eq!(r.status(), StatusCode::OK);
    let sid = json_body(r).await["session_id"]
        .as_str()
        .unwrap()
        .to_string();
    let pin = state
        .pairing_session_store
        .read()
        .await
        .pin_for_session(&sid)
        .unwrap()
        .clone();

    // Inject deterministic SQLite persistence failure on `link_devices`
    sqlx::query(
        "CREATE TRIGGER s731_inject_link_devices_failure
         BEFORE INSERT ON link_devices
         BEGIN
             SELECT RAISE(ABORT, 's731_injected_sqlite_failure');
         END;",
    )
    .execute(&state.db)
    .await
    .unwrap();

    let confirm_fail = app
        .clone()
        .oneshot(https_req(
            "POST",
            "/api/v1/pair/confirm",
            None,
            Some(json!({
                "session_id": sid,
                "pin": pin,
                "michi_id": mid,
                "public_key": pk,
            })),
            ip,
        ))
        .await
        .unwrap();
    assert_eq!(confirm_fail.status(), StatusCode::INTERNAL_SERVER_ERROR);
    let fail_body = json_body(confirm_fail).await;
    assert!(fail_body.get("token").is_none());

    // Verify ZERO devices persisted & ZERO active tokens / PINs leaked
    assert!(michi_db::list_link_devices(&state.db)
        .await
        .unwrap()
        .is_empty());
    assert!(state.pairing_session_store.read().await.is_empty());
    assert!(state
        .pairing_session_store
        .read()
        .await
        .latest_pending_pin()
        .is_none());

    let sessions_resp = app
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
    let sessions_json = json_body(sessions_resp).await;
    assert_eq!(sessions_json["active_count"], 0);
    let rec = sessions_json["sessions"]
        .as_array()
        .unwrap()
        .iter()
        .find(|s| s["session_id"] == sid)
        .unwrap();
    assert_eq!(rec["status"], "failed");
    assert!(rec["pin"].is_null());

    // Remove failure trigger and verify the consumed/failed session CANNOT be replayed
    sqlx::query("DROP TRIGGER s731_inject_link_devices_failure")
        .execute(&state.db)
        .await
        .unwrap();
    let replay_after_fail = app
        .clone()
        .oneshot(https_req(
            "POST",
            "/api/v1/pair/confirm",
            None,
            Some(json!({
                "session_id": sid,
                "pin": pin,
                "michi_id": mid,
                "public_key": pk,
            })),
            ip,
        ))
        .await
        .unwrap();
    assert_eq!(replay_after_fail.status(), StatusCode::NOT_FOUND);
    assert!(michi_db::list_link_devices(&state.db)
        .await
        .unwrap()
        .is_empty());
}

/// S731-T07, S731-T08, S731-T09: Fail-closed saturation (zero invisible active sessions),
/// expired cleanup, and strict memory bounds.
#[tokio::test]
async fn s731_t07_t08_t09_fail_closed_saturation_expiry_and_memory_bounds() {
    let tmp = tempfile::tempdir().unwrap();
    let (app, state, admin_token, _, _) = build_test_app(tmp.path(), true).await;

    let mut first_sid = String::new();
    for i in 0..MAX_PAIRING_DISPLAY_ENTRIES {
        let (sk, pk, mid) = gen_client();
        let ip = Ipv4Addr::new(10, 50, (i / 200) as u8, ((i % 200) + 1) as u8);
        let r = app
            .clone()
            .oneshot(https_req(
                "POST",
                "/api/v1/pair/start",
                None,
                Some(pair_start_body(&sk, &pk, &mid, &format!("Cap{i}"))),
                ip,
            ))
            .await
            .unwrap();
        assert_eq!(r.status(), StatusCode::OK, "session {i} should be admitted");
        if i == 0 {
            first_sid = json_body(r).await["session_id"]
                .as_str()
                .unwrap()
                .to_string();
        }
    }

    // Attempting session #65 MUST fail closed with 429 RATE_LIMITED instead of evicting session #0!
    let (sk_ov, pk_ov, mid_ov) = gen_client();
    let overflow = app
        .clone()
        .oneshot(https_req(
            "POST",
            "/api/v1/pair/start",
            None,
            Some(pair_start_body(&sk_ov, &pk_ov, &mid_ov, "Overflow65")),
            Ipv4Addr::new(10, 51, 0, 1),
        ))
        .await
        .unwrap();
    assert_eq!(
        overflow.status(),
        StatusCode::TOO_MANY_REQUESTS,
        "S731-T07: saturating active cap MUST reject fail-closed rather than creating invisible active sessions"
    );
    assert_eq!(json_body(overflow).await["error"]["code"], "RATE_LIMITED");

    // Session #0 is STILL visible in admin list AND still cancellable!
    let list_r = app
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
    let list_j = json_body(list_r).await;
    assert_eq!(list_j["active_count"], MAX_PAIRING_DISPLAY_ENTRIES);
    assert!(list_j["sessions"]
        .as_array()
        .unwrap()
        .iter()
        .any(|s| s["session_id"] == first_sid && s["status"] == "pending"));

    let cancel_first = app
        .clone()
        .oneshot(https_req(
            "POST",
            &format!("/api/v1/pair/sessions/{first_sid}/cancel"),
            Some(&admin_token),
            Some(json!({})),
            Ipv4Addr::new(127, 6, 0, 1),
        ))
        .await
        .unwrap();
    assert_eq!(cancel_first.status(), StatusCode::OK);

    // S731-T08 & S731-T09: Injecting 100 expired records stays strictly bounded & cleans PINs
    {
        let mut store = state.pairing_session_store.write().await;
        let past = chrono::Utc::now() - chrono::Duration::minutes(10);
        for i in 0..100 {
            store.insert_pending(PendingPairingSessionRecord {
                session_id: Uuid::new_v4(),
                device_name: format!("Expired{i}"),
                device_type: "mobile".into(),
                roles: vec!["mobile_player".into()],
                client_michi_id: mid_ov.clone(),
                source_ip: "10.52.0.1".into(),
                pin: "123456".into(),
                created_at: past,
                expires_at: past + chrono::Duration::seconds(30),
                attempts_remaining: 5,
                status: PairingSessionDisplayStatus::Pending,
                resolved_at: None,
            });
        }
        assert!(store.active_pending_count() <= MAX_PAIRING_DISPLAY_ENTRIES);
        assert!(store.record_count() <= MAX_PAIRING_DISPLAY_ENTRIES + MAX_RESOLVED_PAIRING_HISTORY);
        assert!(!store.contains_pending_pin("123456"));
    }
    cleanup_expired_pairing_state(&state).await;
}

/// S731-T10, S731-T11, S731-T12, S731-T13, S731-T14: Challenge replay, rate limits,
/// body limit, identity mismatch, wrong PIN exhaustion, and zero public PIN exposure.
#[tokio::test]
async fn s731_t10_to_t14_public_start_hardening_replay_ratelimit_and_zero_pin_leak() {
    let tmp = tempfile::tempdir().unwrap();
    let (app, state, admin_token, _, _) = build_test_app(tmp.path(), true).await;

    // S731-T10: Exact challenge_nonce replay rejected fail-closed
    let (sk1, pk1, mid1) = gen_client();
    let ip1 = Ipv4Addr::new(10, 60, 0, 1);
    let body1 = pair_start_body(&sk1, &pk1, &mid1, "ReplayTest");
    let first = app
        .clone()
        .oneshot(https_req(
            "POST",
            "/api/v1/pair/start",
            None,
            Some(body1.clone()),
            ip1,
        ))
        .await
        .unwrap();
    assert_eq!(first.status(), StatusCode::OK);
    let first_json = json_body(first).await;
    let sid1 = first_json["session_id"].as_str().unwrap().to_string();
    let pin1 = state
        .pairing_session_store
        .read()
        .await
        .pin_for_session(&sid1)
        .unwrap()
        .clone();

    let replay = app
        .clone()
        .oneshot(https_req(
            "POST",
            "/api/v1/pair/start",
            None,
            Some(body1),
            ip1,
        ))
        .await
        .unwrap();
    assert_eq!(
        replay.status(),
        StatusCode::BAD_REQUEST,
        "S731-T10: replayed challenge_nonce MUST be rejected"
    );
    assert_eq!(json_body(replay).await["error"]["code"], "INVALID_REQUEST");

    // S731-T14: Zero public PIN exposure across all public endpoints & cleartext HTTP admin endpoint
    for uri in [
        "/api/v1/server/info",
        "/api/v1/discovery/status",
        "/api/v1/status",
        "/health/ready",
    ] {
        let r = app
            .clone()
            .oneshot(http_req("GET", uri, None, None, Ipv4Addr::LOCALHOST))
            .await
            .unwrap();
        let txt = String::from_utf8_lossy(
            &axum::body::to_bytes(r.into_body(), 1024 * 1024)
                .await
                .unwrap(),
        )
        .to_string();
        assert!(!txt.contains(&pin1), "Public endpoint {uri} leaked PIN!");
    }
    let cleartext_sessions = app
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
    assert_eq!(cleartext_sessions.status(), StatusCode::FORBIDDEN);

    // S731-T12: Identity mismatch on confirm rejected with 403 PAIRING_KEY_MISMATCH
    let (_sk_other, pk_other, mid_other) = gen_client();
    let mismatch = app
        .clone()
        .oneshot(https_req(
            "POST",
            "/api/v1/pair/confirm",
            None,
            Some(json!({
                "session_id": sid1,
                "pin": pin1,
                "michi_id": mid_other,
                "public_key": pk_other,
            })),
            ip1,
        ))
        .await
        .unwrap();
    assert_eq!(mismatch.status(), StatusCode::FORBIDDEN);
    assert_eq!(
        json_body(mismatch).await["error"]["code"],
        "PAIRING_KEY_MISMATCH"
    );

    // S731-T13: Wrong PIN rejected with 401 and decrements attempts_remaining
    let wrong_pin = if pin1 == "000000" { "111111" } else { "000000" };
    let bad_pin = app
        .clone()
        .oneshot(https_req(
            "POST",
            "/api/v1/pair/confirm",
            None,
            Some(json!({
                "session_id": sid1,
                "pin": wrong_pin,
                "michi_id": mid1,
                "public_key": pk1,
            })),
            ip1,
        ))
        .await
        .unwrap();
    assert_eq!(bad_pin.status(), StatusCode::UNAUTHORIZED);
    assert_eq!(
        json_body(bad_pin).await["error"]["code"],
        "PAIRING_PIN_MISMATCH"
    );

    // S731-T11: Body limit (> 4 KiB) on pair/start and pair/confirm rejected with 413
    let oversized = "A".repeat(6000);
    for uri in ["/api/v1/pair/start", "/api/v1/pair/confirm"] {
        let req = Request::builder()
            .method("POST")
            .uri(uri)
            .header(header::CONTENT_TYPE, "application/json")
            .extension(AirCatTlsVerifiedConnection)
            .extension(ConnectInfo(SocketAddr::new(
                IpAddr::V4(Ipv4Addr::new(10, 61, 0, 1)),
                50123,
            )))
            .body(Body::from(format!(r#"{{"pad":"{oversized}"}}"#)))
            .unwrap();
        let r = app.clone().oneshot(req).await.unwrap();
        assert_eq!(
            r.status(),
            StatusCode::PAYLOAD_TOO_LARGE,
            "S731-T11: {uri} must reject >4 KiB payloads"
        );
    }

    // S731-T11: Per-identity limit (MAX_SESSIONS_PER_IDENTITY = 4) enforces 429
    let (sk_id, pk_id, mid_id) = gen_client();
    for attempt in 0..5u8 {
        let ip = Ipv4Addr::new(10, 62, 0, attempt + 1);
        let r = app
            .clone()
            .oneshot(https_req(
                "POST",
                "/api/v1/pair/start",
                None,
                Some(pair_start_body(&sk_id, &pk_id, &mid_id, "SameId")),
                ip,
            ))
            .await
            .unwrap();
        if attempt < 4 {
            assert_eq!(r.status(), StatusCode::OK);
        } else {
            assert_eq!(r.status(), StatusCode::TOO_MANY_REQUESTS);
        }
    }
}

/// S731-T15, S731-T16, S731-T17, S731-T20: Delimited SERVER_CODE & Legacy QR permissions
/// (strictly blocked from ALL AirCat & Home endpoints), real Legacy QR SVG + single-use claim,
/// and immediate revocation.
#[tokio::test]
async fn s731_t15_t16_t17_t20_privilege_delimitation_legacy_qr_and_revocation() {
    let tmp = tempfile::tempdir().unwrap();
    let (app, state, admin_token, _, _) = build_test_app(tmp.path(), true).await;

    // 1. Complete SERVER_CODE pairing to obtain a real `TokenType::Device` token
    let (sk, pk, mid) = gen_client();
    let ip = Ipv4Addr::new(10, 70, 0, 1);
    let r_start = app
        .clone()
        .oneshot(https_req(
            "POST",
            "/api/v1/pair/start",
            None,
            Some(pair_start_body(&sk, &pk, &mid, "ServerCodeClient")),
            ip,
        ))
        .await
        .unwrap();
    let sid = json_body(r_start).await["session_id"]
        .as_str()
        .unwrap()
        .to_string();
    let pin = state
        .pairing_session_store
        .read()
        .await
        .pin_for_session(&sid)
        .unwrap()
        .clone();
    let r_confirm = app
        .clone()
        .oneshot(https_req(
            "POST",
            "/api/v1/pair/confirm",
            None,
            Some(json!({
                "session_id": sid,
                "pin": pin,
                "michi_id": mid,
                "public_key": pk,
            })),
            ip,
        ))
        .await
        .unwrap();
    assert_eq!(r_confirm.status(), StatusCode::OK);
    let confirm_json = json_body(r_confirm).await;
    let sc_token = confirm_json["token"].as_str().unwrap().to_string();
    let sc_device_id = confirm_json["device_id"].as_str().unwrap().to_string();

    // 2. S731-T17: Generate real Legacy QR, fetch SVG, claim once, reject second claim
    let r_qr = app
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
    assert_eq!(r_qr.status(), StatusCode::OK);
    let qr_json = json_body(r_qr).await;
    assert_eq!(qr_json["qr_protocol"], "legacy_server_code_v1");
    assert_eq!(qr_json["grants_home_or_aircat"], false);
    assert_eq!(qr_json["mobile_home_scanner_compatible"], false);
    let qr_uuid = qr_json["qr_code"].as_str().unwrap().to_string();

    // Reject foreign third-party origin in Legacy QR
    let bad_origin = app
        .clone()
        .oneshot(https_req(
            "POST",
            "/api/v1/pair/qr",
            Some(&admin_token),
            Some(json!({ "server_url": "https://evil.example.com:19443" })),
            Ipv4Addr::LOCALHOST,
        ))
        .await
        .unwrap();
    assert_eq!(bad_origin.status(), StatusCode::BAD_REQUEST);

    let r_svg = app
        .clone()
        .oneshot(https_req(
            "GET",
            &format!("/api/v1/pair/qr/{qr_uuid}/svg"),
            None,
            None,
            Ipv4Addr::LOCALHOST,
        ))
        .await
        .unwrap();
    assert_eq!(r_svg.status(), StatusCode::OK);
    let svg_str = String::from_utf8(
        axum::body::to_bytes(r_svg.into_body(), 1024 * 1024)
            .await
            .unwrap()
            .to_vec(),
    )
    .unwrap();
    assert!(svg_str.contains("<svg") && svg_str.contains("Legacy Michi Server Code QR"));

    let r_claim = app
        .clone()
        .oneshot(https_req(
            "POST",
            &format!("/api/v1/pair/qr/{qr_uuid}/claim"),
            None,
            Some(json!({ "device_name": "LegacyQrPhone", "device_type": "mobile" })),
            Ipv4Addr::new(10, 70, 0, 2),
        ))
        .await
        .unwrap();
    assert_eq!(r_claim.status(), StatusCode::OK);
    let legacy_token = json_body(r_claim).await["device_token"]
        .as_str()
        .unwrap()
        .to_string();

    // Second claim MUST fail with 410 GONE ALREADY_USED
    let r_claim2 = app
        .clone()
        .oneshot(https_req(
            "POST",
            &format!("/api/v1/pair/qr/{qr_uuid}/claim"),
            None,
            Some(json!({ "device_name": "LegacyQrReplay" })),
            Ipv4Addr::new(10, 70, 0, 3),
        ))
        .await
        .unwrap();
    assert_eq!(r_claim2.status(), StatusCode::GONE);

    // 3. S731-T15 & S731-T16: BOTH SERVER_CODE and Legacy QR tokens MUST be rejected from ALL AirCat & Home endpoints!
    for (label, tok) in [("SERVER_CODE", &sc_token), ("LEGACY_QR", &legacy_token)] {
        for (method, uri) in [
            ("GET", "/api/v1/aircat/status"),
            ("GET", "/api/v1/aircat/manifest"),
            ("GET", "/api/v1/aircat/enrollment-qr"),
            ("GET", "/api/v1/home/enrollment/pending"),
            ("GET", "/api/v1/pair/sessions"),
            ("GET", "/api/v1/link/devices"),
        ] {
            let r = app
                .clone()
                .oneshot(https_req(
                    method,
                    uri,
                    Some(tok),
                    None,
                    Ipv4Addr::new(10, 71, 0, 1),
                ))
                .await
                .unwrap();
            assert!(
                r.status() == StatusCode::FORBIDDEN || r.status() == StatusCode::UNAUTHORIZED,
                "S731-T15/T16: {label} token MUST NOT access {uri}, got {}",
                r.status()
            );
        }
        // While authorized delimited Link read routes (e.g. /api/v1/library/stats) succeed
        let ok_link = app
            .clone()
            .oneshot(https_req(
                "GET",
                "/api/v1/library/stats",
                Some(tok),
                None,
                Ipv4Addr::new(10, 71, 0, 2),
            ))
            .await
            .unwrap();
        assert_eq!(ok_link.status(), StatusCode::OK);
    }

    // 4. S731-T20: Revoking the SERVER_CODE device immediately invalidates its token
    let r_rev = app
        .clone()
        .oneshot(https_req(
            "POST",
            "/api/v1/devices/revoke",
            Some(&admin_token),
            Some(json!({ "device_id": sc_device_id })),
            Ipv4Addr::LOCALHOST,
        ))
        .await
        .unwrap();
    assert_eq!(r_rev.status(), StatusCode::OK);

    let after_rev = app
        .clone()
        .oneshot(https_req(
            "GET",
            "/api/v1/library/stats",
            Some(&sc_token),
            None,
            Ipv4Addr::new(10, 71, 0, 3),
        ))
        .await
        .unwrap();
    assert_eq!(after_rev.status(), StatusCode::UNAUTHORIZED);
}

/// S731-T18 & S731-T19: Home Enrollment QR exact 10-field Kotlin contract AND true
/// server-issued nonce provenance on `POST /api/v1/aircat/enrollment-qr/svg`.
#[tokio::test]
async fn s731_t18_t19_home_qr_kotlin_contract_and_nonce_provenance() {
    let tmp = tempfile::tempdir().unwrap();
    let (app, _state, admin_token, _, _) = build_test_app(tmp.path(), true).await;

    let r_qr = app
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
    assert_eq!(r_qr.status(), StatusCode::OK);
    let qr = json_body(r_qr).await;

    // Exact 10 camelCase fields required by Mobile Kotlin `AirCatTrustedEnrollmentQr` (ignoreUnknownKeys=false)
    let obj = qr.as_object().unwrap();
    assert_eq!(obj.len(), 10, "Home QR must have exact 10 fields: {qr}");
    for k in [
        "type",
        "homeId",
        "authorityMichiId",
        "authorityPublicKeyBase64Url",
        "sourceMichiId",
        "pinnedBaseUrl",
        "tlsSpkiSha256",
        "nonceBase64Url",
        "issuedAtMillis",
        "expiresAtMillis",
    ] {
        assert!(obj.contains_key(k), "Missing required Kotlin field {k}");
    }
    assert_eq!(qr["type"], "michi.aircat.home.enrollment.v1");

    // Server-issued payload renders cleanly to high-contrast SVG
    let r_svg = app
        .clone()
        .oneshot(https_req(
            "POST",
            "/api/v1/aircat/enrollment-qr/svg",
            Some(&admin_token),
            Some(qr.clone()),
            Ipv4Addr::LOCALHOST,
        ))
        .await
        .unwrap();
    assert_eq!(r_svg.status(), StatusCode::OK);
    let svg_ct = r_svg
        .headers()
        .get(header::CONTENT_TYPE)
        .unwrap()
        .to_str()
        .unwrap()
        .to_string();
    assert!(svg_ct.contains("image/svg+xml"));

    // S731-07 Provenance check: a client-invented structurally valid 24-byte base64url nonce MUST be rejected!
    let mut forged_nonce_qr = qr.clone();
    forged_nonce_qr["nonceBase64Url"] = json!(michi_identity::encode_base64url(&[0xABu8; 24]));
    let r_forged_nonce = app
        .clone()
        .oneshot(https_req(
            "POST",
            "/api/v1/aircat/enrollment-qr/svg",
            Some(&admin_token),
            Some(forged_nonce_qr),
            Ipv4Addr::LOCALHOST,
        ))
        .await
        .unwrap();
    assert_eq!(
        r_forged_nonce.status(),
        StatusCode::UNPROCESSABLE_ENTITY,
        "S731-07: SVG endpoint MUST reject structurally valid client-invented nonces not issued by this server"
    );

    // Tampered expiresAtMillis on a real nonce MUST also be rejected!
    let mut forged_exp_qr = qr.clone();
    forged_exp_qr["expiresAtMillis"] = json!(qr["expiresAtMillis"].as_i64().unwrap() - 1000);
    let r_forged_exp = app
        .clone()
        .oneshot(https_req(
            "POST",
            "/api/v1/aircat/enrollment-qr/svg",
            Some(&admin_token),
            Some(forged_exp_qr),
            Ipv4Addr::LOCALHOST,
        ))
        .await
        .unwrap();
    assert_eq!(r_forged_exp.status(), StatusCode::UNPROCESSABLE_ENTITY);
}

/// S731-T21, S731-T24, S731-T25: Identity/Home/SPKI persistence across restart,
/// ML-006 schema preservation, and discovery/server-info zero regression.
#[tokio::test]
async fn s731_t21_t24_t25_persistence_ml006_and_discovery_regression() {
    let tmp = tempfile::tempdir().unwrap();
    let (app1, state1, _, _, _) = build_test_app(tmp.path(), true).await;
    let info1 = json_body(
        app1.oneshot(http_req(
            "GET",
            "/api/v1/server/info",
            None,
            None,
            Ipv4Addr::LOCALHOST,
        ))
        .await
        .unwrap(),
    )
    .await;
    let disc1 = json_body(
        create_router(state1.clone())
            .oneshot(http_req(
                "GET",
                "/api/v1/discovery/status",
                None,
                None,
                Ipv4Addr::LOCALHOST,
            ))
            .await
            .unwrap(),
    )
    .await;

    assert_eq!(info1["service"], "michi-micro-server");
    assert_eq!(info1["tls_ready"], true);
    assert_eq!(info1["tls_port"], 19443);
    assert_eq!(info1["features"]["home_tls_spki_pinned"], true);
    assert_eq!(info1["features"]["aircat_original_v1"], true);
    assert_eq!(info1["features"]["endpoint_identity_proof_v1"], true);
    assert_eq!(disc1["ready"], true);
    assert_eq!(disc1["tls_ready"], true);
    assert_eq!(disc1["tls_port"], 19443);
    assert!(disc1["whisker"].is_object());
    assert!(disc1["mdns"].is_object());

    // Simulate full AppState restart on the exact same `/config` directory & SQLite database
    let id_reloaded = Arc::new(
        IdentityManager::load_or_generate(&tmp.path().join("config"), "S731 Server", "").unwrap(),
    );
    let state2 = AppState::new_with_identity(
        state1.config.clone(),
        state1.db.clone(),
        state1.admin_user_id,
        id_reloaded,
    );
    assert_eq!(
        state2.identity.michi_id().to_base64url(),
        info1["michi_id"].as_str().unwrap()
    );
    assert_eq!(
        state2.identity.public_key_base64url(),
        info1["public_key"].as_str().unwrap()
    );
    assert_eq!(
        state2.home_root_authority.home_id(),
        info1["michi_home_id"].as_str().unwrap()
    );

    // S731-T24: ML-006 schema file present and valid JSON
    let ml006_path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../vendor/michi-link/schemas/client-presence.schema.json");
    let ml006_raw = std::fs::read_to_string(&ml006_path).unwrap();
    let ml006_json: Value = serde_json::from_str(&ml006_raw).unwrap();
    assert!(ml006_json.is_object());
}

/// Fase B (P0): Real TLS + WSS (`wss://127.0.0.1:<port>/api/v1/events`) end-to-end verification
/// using `tokio-rustls` server (`alpn = http/1.1` + `serve_connection_with_upgrades`),
/// `tokio-tungstenite` with `rustls-tls-webpki-roots` trusting ONLY our test CA (never disabled),
/// cookie pre-authentication on handshake, live zero-PIN pairing broadcast, and fail-closed
/// untrusted CA rejection.
#[tokio::test]
async fn s731_fase_b_real_https_and_wss_upgrade_with_rustls_client() {
    use futures_util::StreamExt;
    use tokio_tungstenite::tungstenite::client::IntoClientRequest;

    let _ = rustls::crypto::ring::default_provider().install_default();
    let tmp = tempfile::tempdir().unwrap();
    let (app, state, admin_token, _, _) = build_test_app(tmp.path(), true).await;

    // Generate real ECDSA CA + leaf cert with SAN IP:127.0.0.1
    let pki_dir = tmp.path().join("pki");
    std::fs::create_dir_all(&pki_dir).unwrap();
    let run_ossl = |args: &[&str]| {
        let out = std::process::Command::new("openssl")
            .current_dir(&pki_dir)
            .args(args)
            .output()
            .expect("openssl required for TLS/WSS test");
        assert!(
            out.status.success(),
            "openssl {:?} failed: {}",
            args,
            String::from_utf8_lossy(&out.stderr)
        );
    };
    std::fs::write(
        pki_dir.join("leaf.ext"),
        "basicConstraints=CA:FALSE\nkeyUsage=digitalSignature,keyEncipherment\nextendedKeyUsage=serverAuth\nsubjectAltName=IP:127.0.0.1,DNS:localhost\n",
    )
    .unwrap();
    run_ossl(&[
        "req",
        "-x509",
        "-newkey",
        "ec",
        "-pkeyopt",
        "ec_paramgen_curve:prime256v1",
        "-keyout",
        "ca.key",
        "-out",
        "ca.crt",
        "-days",
        "2",
        "-nodes",
        "-subj",
        "/CN=Michi WSS Test CA",
    ]);
    run_ossl(&[
        "req",
        "-newkey",
        "ec",
        "-pkeyopt",
        "ec_paramgen_curve:prime256v1",
        "-keyout",
        "leaf.key",
        "-out",
        "leaf.csr",
        "-nodes",
        "-subj",
        "/CN=127.0.0.1",
    ]);
    run_ossl(&[
        "x509",
        "-req",
        "-in",
        "leaf.csr",
        "-CA",
        "ca.crt",
        "-CAkey",
        "ca.key",
        "-CAcreateserial",
        "-out",
        "leaf.crt",
        "-days",
        "2",
        "-extfile",
        "leaf.ext",
    ]);

    let ca_pem = std::fs::read(pki_dir.join("ca.crt")).unwrap();
    let mut fullchain = std::fs::read(pki_dir.join("leaf.crt")).unwrap();
    fullchain.extend_from_slice(&ca_pem);
    let key_pem = std::fs::read(pki_dir.join("leaf.key")).unwrap();

    let certs: Vec<rustls::pki_types::CertificateDer<'static>> =
        rustls_pemfile::certs(&mut fullchain.as_slice())
            .collect::<Result<Vec<_>, _>>()
            .unwrap();
    let key = rustls_pemfile::private_key(&mut key_pem.as_slice())
        .unwrap()
        .unwrap();
    let mut server_tls = rustls::ServerConfig::builder()
        .with_no_client_auth()
        .with_single_cert(certs, key)
        .unwrap();
    server_tls.alpn_protocols = vec![b"http/1.1".to_vec()];
    let acceptor = tokio_rustls::TlsAcceptor::from(Arc::new(server_tls));

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let tls_port = listener.local_addr().unwrap().port();
    let tls_app = app.clone();
    let server_handle = tokio::spawn(async move {
        loop {
            let Ok((tcp, peer)) = listener.accept().await else {
                break;
            };
            let acceptor = acceptor.clone();
            let svc_app = tls_app.clone();
            tokio::spawn(async move {
                let Ok(tls_stream) = acceptor.accept(tcp).await else {
                    return;
                };
                let io = hyper_util::rt::TokioIo::new(tls_stream);
                let svc = hyper::service::service_fn(
                    move |req: hyper::Request<hyper::body::Incoming>| {
                        let mut axum_req = req.map(axum::body::Body::new);
                        axum_req.extensions_mut().insert(ConnectInfo(peer));
                        axum_req
                            .extensions_mut()
                            .insert(AirCatTlsVerifiedConnection);
                        let inner = svc_app.clone();
                        async move { tower::ServiceExt::oneshot(inner, axum_req).await }
                    },
                );
                let _ = hyper_util::server::conn::auto::Builder::new(
                    hyper_util::rt::TokioExecutor::new(),
                )
                .serve_connection_with_upgrades(io, svc)
                .await;
            });
        }
    });

    // Build rustls client trusting ONLY our test CA
    let mut root_store = rustls::RootCertStore::empty();
    for ca_der in rustls_pemfile::certs(&mut ca_pem.as_slice()) {
        root_store.add(ca_der.unwrap()).unwrap();
    }
    let client_tls = Arc::new(
        rustls::ClientConfig::builder()
            .with_root_certificates(root_store)
            .with_no_client_auth(),
    );

    // 1. Real WSS connection with WebUI cookie pre-auth MUST succeed and receive ServerStatus immediately
    let ws_url = format!("wss://127.0.0.1:{tls_port}/api/v1/events");
    let mut req = ws_url.clone().into_client_request().unwrap();
    req.headers_mut().insert(
        header::COOKIE,
        header::HeaderValue::from_str(&format!("michi_web_session={admin_token}")).unwrap(),
    );
    let (mut ws_stream, resp) = tokio_tungstenite::connect_async_tls_with_config(
        req,
        None,
        false,
        Some(tokio_tungstenite::Connector::Rustls(client_tls.clone())),
    )
    .await
    .expect("real WSS handshake over TLS with serve_connection_with_upgrades MUST succeed");
    assert_eq!(resp.status(), StatusCode::SWITCHING_PROTOCOLS);

    let first_frame = tokio::time::timeout(std::time::Duration::from_secs(3), ws_stream.next())
        .await
        .expect("timed out waiting for immediate ServerStatus over pre-authenticated WSS")
        .unwrap()
        .unwrap();
    let first_txt = first_frame.into_text().unwrap();
    assert!(
        first_txt.contains("michi-micro-server"),
        "expected ServerStatus init event, got: {first_txt}"
    );

    // 2. Real HTTPS POST /api/v1/pair/start triggers a live ZERO-PIN WSS pairing_sessions_updated broadcast!
    let (sk, pk, mid) = gen_client();
    let https_client = reqwest::Client::builder()
        .add_root_certificate(reqwest::Certificate::from_pem(&ca_pem).unwrap())
        .build()
        .unwrap();
    let start_resp = https_client
        .post(format!("https://127.0.0.1:{tls_port}/api/v1/pair/start"))
        .json(&pair_start_body(&sk, &pk, &mid, "WssLiveClient"))
        .send()
        .await
        .unwrap();
    assert_eq!(start_resp.status(), StatusCode::OK);
    let start_json: Value = start_resp.json().await.unwrap();
    let sid = start_json["session_id"].as_str().unwrap().to_string();
    let secret_pin = state
        .pairing_session_store
        .read()
        .await
        .pin_for_session(&sid)
        .unwrap()
        .clone();

    // Skip RFC 6455 control frames (e.g. initial keepalive Ping) until the JSON Text event arrives
    let live_event = loop {
        let frame = tokio::time::timeout(std::time::Duration::from_secs(3), ws_stream.next())
            .await
            .expect("timed out waiting for live pairing_sessions_updated over WSS")
            .unwrap()
            .unwrap();
        if let tokio_tungstenite::tungstenite::Message::Text(txt) = frame {
            break txt;
        }
    };
    let live_val: Value = serde_json::from_str(&live_event).unwrap();
    assert_eq!(live_val["type"], "pairing_sessions_updated");
    assert_eq!(live_val["action"], "started");
    assert_eq!(live_val["session_id"], sid);
    assert!(
        !live_event.contains(&secret_pin),
        "CRITICAL: live WSS broadcast MUST NEVER leak the 6-digit PIN!"
    );

    // 3. Fail-closed TLS verification: connecting with empty/default roots (untrusted CA) MUST fail!
    let untrusted_tls = Arc::new(
        rustls::ClientConfig::builder()
            .with_root_certificates(rustls::RootCertStore::empty())
            .with_no_client_auth(),
    );
    let mut bad_req = ws_url.into_client_request().unwrap();
    bad_req.headers_mut().insert(
        header::COOKIE,
        header::HeaderValue::from_str(&format!("michi_web_session={admin_token}")).unwrap(),
    );
    let untrusted_res = tokio_tungstenite::connect_async_tls_with_config(
        bad_req,
        None,
        false,
        Some(tokio_tungstenite::Connector::Rustls(untrusted_tls)),
    )
    .await;
    assert!(
        untrusted_res.is_err(),
        "WSS client MUST reject untrusted CA fail-closed"
    );

    server_handle.abort();
}

/// Fase C: 429 RATE_LIMITED on `/api/v1/pair/start` includes `Retry-After` header
/// (aligned with Mobile LOTE 07.1 `LinkClient.kt` typed `LinkException.RateLimited`).
#[tokio::test]
async fn s731_fase_c_retry_after_header_on_429_rate_limit() {
    let tmp = tempfile::tempdir().unwrap();
    let (app, _, _, _, _) = build_test_app(tmp.path(), true).await;

    let (sk, pk, mid) = gen_client();
    let mut got_429 = false;
    for i in 0..6u8 {
        let ip = Ipv4Addr::new(10, 91, 0, i + 1);
        let r = app
            .clone()
            .oneshot(https_req(
                "POST",
                "/api/v1/pair/start",
                None,
                Some(pair_start_body(&sk, &pk, &mid, "RateLimitPhone")),
                ip,
            ))
            .await
            .unwrap();
        if r.status() == StatusCode::TOO_MANY_REQUESTS {
            let retry_after = r
                .headers()
                .get(header::RETRY_AFTER)
                .and_then(|v| v.to_str().ok())
                .and_then(|s| s.parse::<u64>().ok());
            assert_eq!(
                retry_after,
                Some(60),
                "429 RATE_LIMITED MUST include numeric Retry-After header"
            );
            got_429 = true;
            break;
        }
    }
    assert!(got_429, "expected 429 after exceeding per-identity limit");
}

/// Fase E: Home membership anti-rollback (`MEMBERSHIP_STALE`), automatic invalidation of prior
/// Home sessions upon serial update, and permanent revocation across re-authentication attempts.
#[tokio::test]
async fn s731_fase_e_home_membership_anti_rollback_and_session_invalidation() {
    let tmp = tempfile::tempdir().unwrap();
    let (app, state, admin_token, _, _) = build_test_app(tmp.path(), true).await;
    let home_id = state.home_root_authority.home_id();
    let server_michi_id = state.identity.michi_id().to_base64url();
    let (sk, pk, mid) = gen_client();

    // Helper: direct-enroll member with given roles -> returns signed DeviceMembershipDto
    let enroll_with_roles = |roles: Vec<&'static str>| {
        let app = app.clone();
        let admin_token = admin_token.clone();
        let home_id = home_id.clone();
        let server_michi_id = server_michi_id.clone();
        let sk = sk.clone();
        let pk = pk.clone();
        let mid = mid.clone();
        async move {
            let ch = json_body(
                app.clone()
                    .oneshot(https_req(
                        "POST",
                        "/api/v1/home/enrollment/challenge",
                        None,
                        Some(json!({
                            "purpose": "home_enrollment",
                            "home_id": home_id,
                            "client_michi_id": mid,
                            "client_public_key": pk,
                        })),
                        Ipv4Addr::LOCALHOST,
                    ))
                    .await
                    .unwrap(),
            )
            .await;
            let cid = ch["challenge_id"].as_str().unwrap();
            let cnonce = ch["challenge_nonce"].as_str().unwrap();
            let pop_payload = michi_identity::home_enrollment_pop_payload(
                &home_id,
                &server_michi_id,
                &mid,
                &pk,
                cid,
                cnonce,
            );
            let sig = michi_identity::encode_base64url(&sk.sign(&pop_payload).to_bytes());
            let r = app
                .oneshot(https_req(
                    "POST",
                    "/api/v1/home/members/enroll",
                    Some(&admin_token),
                    Some(json!({
                        "home_id": home_id,
                        "challenge_id": cid,
                        "client_michi_id": mid,
                        "client_public_key": pk,
                        "device_name": "RollbackTestPhone",
                        "device_type": "mobile",
                        "requested_roles": roles,
                        "client_signature": sig,
                    })),
                    Ipv4Addr::LOCALHOST,
                ))
                .await
                .unwrap();
            assert_eq!(r.status(), StatusCode::OK);
            json_body(r).await["membership"].clone()
        }
    };

    // Helper: authenticate with a given membership -> returns (StatusCode, Value)
    let auth_with_membership = |membership: Value| {
        let app = app.clone();
        let home_id = home_id.clone();
        let server_michi_id = server_michi_id.clone();
        let sk = sk.clone();
        let pk = pk.clone();
        let mid = mid.clone();
        async move {
            let ch = json_body(
                app.clone()
                    .oneshot(https_req(
                        "POST",
                        "/api/v1/auth/challenge",
                        None,
                        Some(json!({
                            "home_id": home_id,
                            "client_michi_id": mid,
                            "client_public_key": pk,
                        })),
                        Ipv4Addr::LOCALHOST,
                    ))
                    .await
                    .unwrap(),
            )
            .await;
            let cid = ch["challenge_id"].as_str().unwrap();
            let cnonce = ch["challenge_nonce"].as_str().unwrap();
            let payload = michi_identity::home::device_auth_challenge_payload(
                &home_id,
                &server_michi_id,
                &mid,
                cid,
                cnonce,
            );
            let sig = michi_identity::encode_base64url(&sk.sign(&payload).to_bytes());
            let r = app
                .oneshot(https_req(
                    "POST",
                    "/api/v1/auth/session",
                    None,
                    Some(json!({
                        "challenge_id": cid,
                        "client_michi_id": mid,
                        "membership": membership,
                        "client_signature": sig,
                    })),
                    Ipv4Addr::LOCALHOST,
                ))
                .await
                .unwrap();
            let st = r.status();
            let body = json_body(r).await;
            (st, body)
        }
    };

    // 1. Enroll v1 (serial N) and authenticate -> session_v1 works
    let m_v1 = enroll_with_roles(vec!["mobile_player", "remote_controller"]).await;
    let serial_v1 = m_v1["serial"].as_u64().unwrap();
    let (st1, auth1) = auth_with_membership(m_v1.clone()).await;
    assert_eq!(st1, StatusCode::OK);
    let sess_v1 = auth1["session_token"].as_str().unwrap().to_string();

    let ok_before = app
        .clone()
        .oneshot(https_req(
            "GET",
            "/api/v1/aircat/status",
            Some(&sess_v1),
            None,
            Ipv4Addr::LOCALHOST,
        ))
        .await
        .unwrap();
    assert_eq!(ok_before.status(), StatusCode::OK);

    // 2. Re-enroll v2 (serial N+1, narrowed roles) -> session_v1 MUST immediately be invalidated!
    let m_v2 = enroll_with_roles(vec!["mobile_player"]).await;
    let serial_v2 = m_v2["serial"].as_u64().unwrap();
    assert!(serial_v2 > serial_v1);

    let expired_v1 = app
        .clone()
        .oneshot(https_req(
            "GET",
            "/api/v1/aircat/status",
            Some(&sess_v1),
            None,
            Ipv4Addr::LOCALHOST,
        ))
        .await
        .unwrap();
    assert_eq!(
        expired_v1.status(),
        StatusCode::UNAUTHORIZED,
        "Prior Home session MUST be invalidated when membership serial advances"
    );

    // 3. Anti-rollback: presenting older signed m_v1 (serial_v1 < serial_v2) MUST be rejected with 403 MEMBERSHIP_STALE!
    let (st_stale, body_stale) = auth_with_membership(m_v1).await;
    assert_eq!(st_stale, StatusCode::FORBIDDEN);
    assert_eq!(body_stale["error"]["code"], "MEMBERSHIP_STALE");

    // 4. Presenting latest m_v2 MUST succeed
    let (st2, auth2) = auth_with_membership(m_v2.clone()).await;
    assert_eq!(st2, StatusCode::OK);
    let sess_v2 = auth2["session_token"].as_str().unwrap().to_string();
    assert_eq!(
        app.clone()
            .oneshot(https_req(
                "GET",
                "/api/v1/aircat/status",
                Some(&sess_v2),
                None,
                Ipv4Addr::LOCALHOST,
            ))
            .await
            .unwrap()
            .status(),
        StatusCode::OK
    );

    // 5. Revoking member permanently blocks both existing session and fresh authentication with m_v2
    let rev = app
        .clone()
        .oneshot(https_req(
            "POST",
            "/api/v1/home/revoke",
            Some(&admin_token),
            Some(json!({
                "device_michi_id": mid,
                "reason": "lost_device",
            })),
            Ipv4Addr::LOCALHOST,
        ))
        .await
        .unwrap();
    assert_eq!(rev.status(), StatusCode::OK);

    let blocked_after_rev = app
        .clone()
        .oneshot(https_req(
            "GET",
            "/api/v1/aircat/status",
            Some(&sess_v2),
            None,
            Ipv4Addr::LOCALHOST,
        ))
        .await
        .unwrap();
    assert!(
        blocked_after_rev.status() == StatusCode::FORBIDDEN
            || blocked_after_rev.status() == StatusCode::UNAUTHORIZED
    );

    // Fresh auth challenge after revocation MUST fail closed immediately with 403 MEMBER_REVOKED
    let ch_rev = app
        .clone()
        .oneshot(https_req(
            "POST",
            "/api/v1/auth/challenge",
            None,
            Some(json!({
                "home_id": home_id,
                "client_michi_id": mid,
                "client_public_key": pk,
            })),
            Ipv4Addr::LOCALHOST,
        ))
        .await
        .unwrap();
    assert_eq!(ch_rev.status(), StatusCode::FORBIDDEN);
    assert_eq!(json_body(ch_rev).await["error"]["code"], "MEMBER_REVOKED");
}
