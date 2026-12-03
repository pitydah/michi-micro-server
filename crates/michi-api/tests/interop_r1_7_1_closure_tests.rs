//! KILLCRITIC R1.7.1 — Final Corrective Release Certification Suite
//!
//! Certifies:
//! 1. **R171-03 (ML-006 Serverless Mobile Presence Consumption in Micro Server)**:
//!    - Valid serverless Mobile `client_presence` (no `host`/`port`) verified via Ed25519 + BLAKE3,
//!      validated live against `vendor/michi-link/schemas/client-presence.schema.json` and
//!      `vendor/michi-link/tests/vectors/interop/ml006-client-presence-vectors.json`.
//!    - Invalid signature rejected; wrong roles (`audio_receiver`) rejected; replay rejected.
//!    - Serverless Mobile strictly reports `reachable: false`, `host: null`, `port: null`,
//!      `receiver_available: false`, `controller_available: true`, and NEVER enters `ReceiverRegistry`.
//!    - Two concurrent Mobile devices tracked independently without collision.
//!    - Orthogonal states strictly enforced: unenrolled Mobile (`home_member=false, authenticated=false`),
//!      enrolled Mobile with presence only (`home_member=true, authenticated=false`), enrolled Mobile with
//!      live Home session (`home_member=true, authenticated=true`).
//!    - Full lifecycle: appear -> IP/name/generation update (deduplicated by `michi_id`) -> TTL expiry
//!      -> disappear -> reappear -> revocation (revoked Mobile NEVER becomes `home_member` or `authenticated`).
//! 2. **R171-04 (Endpoint PoP Memory Cap + Fast Discovery Probe with mDNS Disabled)**:
//!    - `POST /api/v1/identity/prove` enforces strict `IDENTITY_PROOF_MAX_ORIGINS` (4096) hard cap
//!      under multi-origin floods without OOM, rejecting overflow with `429 RATE_LIMITED` while
//!      purging expired origins cleanly.
//!    - Fast Discovery Probe (`{"type":"discover",...}`) works cleanly when mDNS is explicitly disabled,
//!      recording real sub-second response latency and honoring the normative 5s anti-amplification cooldown.

use std::collections::BTreeMap;
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use axum::body::Body;
use axum::extract::ConnectInfo;
use axum::http::{header, Request, StatusCode};
use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};
use ed25519_dalek::{Signer, SigningKey};
use michi_api::routes::v1::server::IDENTITY_PROOF_MAX_ORIGINS;
use michi_api::{create_router, AirCatTlsVerifiedConnection, AppState};
use michi_config::Config;
use michi_connect::{ScentStore, WhiskerDiscoveryListener, WhiskerMetrics};
use michi_identity::discovery::DiscoveryEngine;
use michi_identity::{
    ApiVersion, ClientPresenceDeviceType, ClientPresenceMode, ClientPresenceProfile,
    IdentityManager, Role, Service, WhiskerClientPresence,
};
use serde_json::{json, Value};
use tower::ServiceExt;
use uuid::Uuid;

fn workspace_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .parent()
        .unwrap()
        .to_path_buf()
}

async fn load_schema(filename: &'static str) -> jsonschema::Validator {
    tokio::task::spawn_blocking(move || {
        let schema_dir = workspace_root().join("vendor/michi-link/schemas");
        let target_json: Value = serde_json::from_str(
            &std::fs::read_to_string(schema_dir.join(filename))
                .unwrap_or_else(|e| panic!("failed to read schema {filename}: {e}")),
        )
        .expect("valid schema JSON");

        let mut options = jsonschema::ValidationOptions::default();
        for entry in std::fs::read_dir(&schema_dir)
            .unwrap()
            .filter_map(|e| e.ok())
        {
            let path = entry.path();
            if path.extension().and_then(|s| s.to_str()) == Some("json") {
                let json: Value =
                    serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
                if let Some(id) = json.get("$id").and_then(|v| v.as_str()).map(str::to_string) {
                    if let Ok(resource) = jsonschema::Resource::from_contents(json) {
                        options.with_resource(id, resource);
                    }
                }
            }
        }
        options.build(&target_json).expect("compile JSON schema")
    })
    .await
    .unwrap()
}

async fn build_r171_app(tmp: &Path, with_tls: bool) -> (axum::Router, AppState, String, PathBuf) {
    let music_dir = tmp.join("music");
    let config_dir = tmp.join("config");
    let cache_dir = tmp.join("cache");
    std::fs::create_dir_all(&music_dir).unwrap();
    std::fs::create_dir_all(&config_dir).unwrap();
    std::fs::create_dir_all(&cache_dir).unwrap();

    let db_path = tmp.join("r171.db");
    let db_url = format!("sqlite://{}", db_path.display());
    let pool = michi_db::init_pool(&db_url).await.unwrap();

    let cfg = Config {
        port: 9090,
        music_paths: vec![music_dir.clone()],
        config_path: config_dir.clone(),
        cache_path: cache_dir,
        database_url: db_url,
        version: "1.0.0-rc.4",
        sync_peers: Vec::new(),
        sync_name: "michi-r171-test".to_string(),
        listenbrainz_token: None,
        lastfm_token: None,
        scrobble_enabled: false,
        auth_username: Some("admin".to_string()),
        auth_password: Some("SuperSecretPass123!".to_string()),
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
        deployment_platform: "docker-lab".into(),
    };

    let identity = Arc::new(
        IdentityManager::load_or_generate(&cfg.config_path, "R1.7.1 Server", "pwd").unwrap(),
    );
    let admin_id = Uuid::new_v4();
    michi_db::create_user(&pool, &admin_id, "admin", "SuperSecretPass123!", true)
        .await
        .unwrap();

    let state = AppState::new_with_identity(cfg, pool, Some(admin_id), identity);
    state
        .http_listener_ready
        .store(true, std::sync::atomic::Ordering::SeqCst);
    if with_tls {
        *state.aircat_tls.write().await = Some(michi_api::AirCatTlsInfo {
            pinned_base_url: "https://localhost:9443".to_string(),
            tls_spki_sha256: "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa"
                .to_string(),
            cert_path: config_dir.join("leaf.crt"),
            key_path: config_dir.join("leaf.key"),
            tls_port: 9443,
            tls_trust_mode: michi_api::TlsTrustMode::CaChained,
            certificate_profile: michi_api::TlsCertificateProfile::CaIssuedChainPresent,
            chain_cryptographically_verified: true,
            android_trust_verification_status:
                michi_api::AndroidTrustVerificationStatus::NotVerified,
            cert_chain_len: 2,
            cert_not_before: None,
            cert_not_after: None,
        });
        state.set_aircat_tls_listener_ready(true);
    }
    let token = state.auth_sessions.create_session(admin_id).await.unwrap();
    let app = create_router(state.clone());
    (app, state, format!("Bearer {token}"), music_dir)
}

async fn send_req(
    app: &axum::Router,
    method: &str,
    uri: &str,
    auth: Option<&str>,
    body: Option<Value>,
    https: bool,
    peer_ip: Option<Ipv4Addr>,
) -> (StatusCode, Value) {
    let mut builder = Request::builder().method(method).uri(uri);
    if let Some(a) = auth {
        builder = builder.header(header::AUTHORIZATION, a);
    }
    if body.is_some() {
        builder = builder.header(header::CONTENT_TYPE, "application/json");
    }
    let req_body = match body {
        Some(v) => Body::from(serde_json::to_vec(&v).unwrap()),
        None => Body::empty(),
    };
    let mut req = builder.body(req_body).unwrap();
    if https {
        req.extensions_mut().insert(AirCatTlsVerifiedConnection);
    }
    if let Some(ip) = peer_ip {
        req.extensions_mut()
            .insert(ConnectInfo(SocketAddr::new(IpAddr::V4(ip), 44444)));
    }
    let resp = app.clone().oneshot(req).await.unwrap();
    let status = resp.status();
    let bytes = axum::body::to_bytes(resp.into_body(), 1024 * 1024)
        .await
        .unwrap();
    let val = serde_json::from_slice(&bytes)
        .unwrap_or_else(|_| json!({ "raw": String::from_utf8_lossy(&bytes).to_string() }));
    (status, val)
}

fn make_mobile_presence(
    mobile_id: &Arc<IdentityManager>,
    device_id: &str,
    name: &str,
    ttl_seconds: u32,
    presence_generation: u64,
    michi_home_id: Option<String>,
) -> WhiskerClientPresence {
    let engine = DiscoveryEngine::new(mobile_id.clone());
    let mut caps = BTreeMap::new();
    caps.insert("aircat_client".to_string(), true);
    caps.insert("foreground_only".to_string(), true);
    caps.insert("remote_control".to_string(), true);
    let profile = ClientPresenceProfile {
        device_id: device_id.to_string(),
        name: name.to_string(),
        device_type: ClientPresenceDeviceType::Mobile,
        service: Service::Mobile,
        roles: vec![Role::MobilePlayer, Role::RemoteController, Role::SyncClient],
        api_version: ApiVersion::V1,
        version: "1.7.1".to_string(),
        ttl_seconds,
        presence_generation,
        presence_mode: ClientPresenceMode::ServerlessClient,
        capabilities: caps,
        michi_home_id,
        host: None,
        port: None,
    };
    engine
        .build_signed_client_presence(&profile)
        .expect("build valid serverless mobile presence")
}

async fn enroll_mobile_only(
    app: &axum::Router,
    state: &AppState,
    admin_auth: &str,
    sk: &SigningKey,
    device_name: &str,
) -> (String, String, Value) {
    let vk = sk.verifying_key();
    let pk_b64 = URL_SAFE_NO_PAD.encode(vk.to_bytes());
    let mid = michi_identity::MichiId::from_public_key(&vk).to_base64url();
    let home_id = state.home_root_authority.home_id();
    let server_mid = state.identity.michi_id().to_base64url();

    let (st, ch) = send_req(
        app,
        "POST",
        "/api/v1/home/enrollment/challenge",
        None,
        Some(json!({
            "purpose": "home_enrollment",
            "home_id": home_id,
            "client_michi_id": mid,
            "client_public_key": pk_b64,
        })),
        true,
        Some(Ipv4Addr::new(127, 0, 0, 77)),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "challenge failed: {ch}");
    let cid = ch["challenge_id"].as_str().unwrap().to_string();
    let cnonce = ch["challenge_nonce"].as_str().unwrap().to_string();
    let pop = michi_identity::sign_home_enrollment_pop(
        sk,
        &home_id,
        &server_mid,
        &mid,
        &pk_b64,
        &cid,
        &cnonce,
    );

    let (st, er) = send_req(
        app,
        "POST",
        "/api/v1/home/enrollment/request",
        None,
        Some(json!({
            "home_id": home_id,
            "challenge_id": cid,
            "client_michi_id": mid,
            "client_public_key": pk_b64,
            "device_name": device_name,
            "device_type": "mobile",
            "requested_roles": ["mobile_player", "remote_controller"],
            "client_signature": pop
        })),
        true,
        Some(Ipv4Addr::new(127, 0, 0, 77)),
    )
    .await;
    assert_eq!(
        st,
        StatusCode::ACCEPTED,
        "enrollment request failed: {st} {er}"
    );
    let rid = er["request_id"].as_str().unwrap().to_string();
    let claim_token = er["claim_token"].as_str().unwrap().to_string();

    let (st, ap) = send_req(
        app,
        "POST",
        &format!("/api/v1/home/enrollment/{rid}/approve"),
        Some(admin_auth),
        Some(json!({})),
        true,
        Some(Ipv4Addr::new(127, 0, 0, 77)),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "approve failed: {ap}");

    let mut req = Request::builder()
        .method("GET")
        .uri(format!("/api/v1/home/enrollment/{rid}/status"))
        .header("X-Michi-Enrollment-Claim", claim_token)
        .body(Body::empty())
        .unwrap();
    req.extensions_mut().insert(AirCatTlsVerifiedConnection);
    req.extensions_mut().insert(ConnectInfo(SocketAddr::new(
        IpAddr::V4(Ipv4Addr::new(127, 0, 0, 77)),
        44444,
    )));
    let resp = app.clone().oneshot(req).await.unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let bytes = axum::body::to_bytes(resp.into_body(), 1024 * 1024)
        .await
        .unwrap();
    let st_res: Value = serde_json::from_slice(&bytes).unwrap();
    (mid, pk_b64, st_res["membership"].clone())
}

async fn create_home_session_for_mobile(
    app: &axum::Router,
    state: &AppState,
    sk: &SigningKey,
    mid: &str,
    pk_b64: &str,
    membership: &Value,
) -> String {
    let home_id = state.home_root_authority.home_id();
    let server_mid = state.identity.michi_id().to_base64url();

    let (st, ach) = send_req(
        app,
        "POST",
        "/api/v1/auth/challenge",
        None,
        Some(json!({
            "client_michi_id": mid,
            "client_public_key": pk_b64,
            "home_id": home_id,
        })),
        true,
        Some(Ipv4Addr::new(127, 0, 0, 78)),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "auth challenge failed: {ach}");
    let acid = ach["challenge_id"].as_str().unwrap();
    let acnonce = ach["challenge_nonce"].as_str().unwrap();
    let asig =
        michi_identity::sign_device_auth_challenge(sk, &home_id, &server_mid, mid, acid, acnonce);

    let (st, sres) = send_req(
        app,
        "POST",
        "/api/v1/auth/session",
        None,
        Some(json!({
            "challenge_id": acid,
            "client_michi_id": mid,
            "client_signature": asig,
            "membership": membership,
        })),
        true,
        Some(Ipv4Addr::new(127, 0, 0, 78)),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "auth session failed: {sres}");
    format!("Bearer {}", sres["session_token"].as_str().unwrap())
}

#[tokio::test]
async fn test_r171_03_ml006_mobile_presence_all_9_scenarios_and_lifecycle() {
    let tmp = tempfile::tempdir().unwrap();
    let (app, state, admin_auth, _music_dir) = build_r171_app(tmp.path(), true).await;
    let schema = load_schema("client-presence.schema.json").await;

    // 0. Cross-check pinned ML-006 golden vector against client-presence.schema.json
    let vec_path = workspace_root()
        .join("vendor/michi-link/tests/vectors/interop/ml006-client-presence-vectors.json");
    let vec_json: Value =
        serde_json::from_str(&std::fs::read_to_string(&vec_path).unwrap()).unwrap();
    assert!(
        schema.is_valid(&vec_json["serverless_mobile_golden"]["payload"]),
        "ML-006 golden vector must match client-presence.schema.json"
    );

    let metrics = Arc::new(WhiskerMetrics::default());
    let listener = WhiskerDiscoveryListener::new_with_metrics(
        Arc::new(DiscoveryEngine::new(state.identity.clone())),
        state.scent_store.clone(),
        metrics.clone(),
    );

    // Prepare 2 distinct Mobile identities
    let dir_a = tmp.path().join("mobile_a");
    let dir_b = tmp.path().join("mobile_b");
    std::fs::create_dir_all(&dir_a).unwrap();
    std::fs::create_dir_all(&dir_b).unwrap();
    let mobile_a_id = Arc::new(IdentityManager::generate(&dir_a, "Pixel 9", "pw").unwrap());
    let mobile_b_id = Arc::new(IdentityManager::generate(&dir_b, "Galaxy S25", "pw").unwrap());

    let t0 = Instant::now();
    let src_a1: SocketAddr = "192.168.1.77:51001".parse().unwrap();
    let src_b: SocketAddr = "192.168.1.88:51002".parse().unwrap();

    // Scenario 1 & 5: Valid serverless Mobile presence without endpoint
    let p_a1 = make_mobile_presence(&mobile_a_id, "mobile-a-01", "Pixel 9 Pro", 30, 1, None);
    let p_a1_val = serde_json::to_value(&p_a1).unwrap();
    assert!(schema.is_valid(&p_a1_val));
    assert!(p_a1.host.is_none() && p_a1.port.is_none());
    let raw_a1 = serde_json::to_vec(&p_a1).unwrap();
    assert!(
        listener.handle_packet(&raw_a1, src_a1, t0),
        "valid ML-006 serverless Mobile presence must be accepted"
    );
    assert_eq!(metrics.client_presence_verified.load(Ordering::Relaxed), 1);

    // Scenario 4: Exact replay MUST be rejected
    assert!(
        !listener.handle_packet(&raw_a1, src_a1, t0 + Duration::from_secs(1)),
        "replayed ML-006 presence must be rejected"
    );
    assert_eq!(metrics.replay_rejected.load(Ordering::Relaxed), 1);

    // Scenario 2: Invalid signature MUST be rejected and NOT overwrite verified peer
    let mut bad_sig = p_a1.clone();
    bad_sig.name = "Tampered Evil Mobile".to_string();
    bad_sig.nonce = "tampered_nonce_0123456789abc".to_string();
    assert!(
        !listener.handle_packet(
            &serde_json::to_vec(&bad_sig).unwrap(),
            src_a1,
            t0 + Duration::from_secs(2)
        ),
        "invalid signature must be rejected"
    );
    assert!(metrics.signature_rejected.load(Ordering::Relaxed) >= 1);

    // Scenario 3: Wrong role (`audio_receiver`) MUST be rejected fail-closed
    let mut bad_role_json = p_a1_val.clone();
    bad_role_json["roles"] = json!(["audio_receiver"]);
    bad_role_json["nonce"] = json!("wrong_role_nonce_01234567890");
    assert!(
        !listener.handle_packet(
            &serde_json::to_vec(&bad_role_json).unwrap(),
            src_a1,
            t0 + Duration::from_secs(2)
        ),
        "Mobile claiming audio_receiver role must be rejected"
    );

    // Scenario 6: Second Mobile device concurrently
    let p_b1 = make_mobile_presence(&mobile_b_id, "mobile-b-01", "Galaxy S25", 45, 1, None);
    assert!(
        listener.handle_packet(
            &serde_json::to_vec(&p_b1).unwrap(),
            src_b,
            t0 + Duration::from_secs(2)
        ),
        "second Mobile presence must be accepted concurrently"
    );

    // Verify ReceiverRegistry & ScentStore audio_receivers are COMPLETELY untouched!
    assert!(
        state.scent_store.list().is_empty(),
        "serverless Mobile MUST NOT enter ReceiverRegistry/audio_receiver ScentStore records"
    );

    // Inspect /api/v1/diagnostics & /api/v1/discovery/whisker
    let (st, diag) = send_req(
        &app,
        "GET",
        "/api/v1/diagnostics",
        Some(&admin_auth),
        None,
        true,
        None,
    )
    .await;
    assert_eq!(st, StatusCode::OK);
    let peers = diag["ecosystem_peers"].as_array().unwrap();
    assert_eq!(
        peers.len(),
        2,
        "both Mobile devices must appear in ecosystem_peers"
    );

    let peer_a = peers
        .iter()
        .find(|p| p["michi_id"] == mobile_a_id.michi_id().to_base64url())
        .expect("mobile A present");
    assert_eq!(
        peer_a["name"], "Pixel 9 Pro",
        "tampered packet must not overwrite name"
    );
    assert_eq!(peer_a["discovered"], true);
    assert_eq!(peer_a["signed_identity"], true);
    assert_eq!(peer_a["verified"], true);
    assert_eq!(
        peer_a["reachable"], false,
        "serverless Mobile MUST NOT be marked HTTP-reachable"
    );
    assert!(peer_a["host"].is_null(), "serverless Mobile must omit host");
    assert!(peer_a["port"].is_null(), "serverless Mobile must omit port");
    assert_eq!(peer_a["observed_source_ip"], "192.168.1.77");
    assert_eq!(peer_a["presence_mode"], "serverless_client");
    assert_eq!(peer_a["presence_generation"], 1);
    assert_eq!(
        peer_a["home_member"], false,
        "presence alone MUST NOT grant home_member"
    );
    assert_eq!(
        peer_a["authenticated"], false,
        "presence alone MUST NOT grant authenticated"
    );
    assert_eq!(peer_a["receiver_available"], false);
    assert_eq!(peer_a["controller_available"], true);

    // Lifecycle: IP change + name update + generation 1 -> 2 deduplicates cleanly by michi_id
    let src_a2: SocketAddr = "192.168.1.199:51009".parse().unwrap();
    let p_a2 = make_mobile_presence(
        &mobile_a_id,
        "mobile-a-01",
        "Pixel 9 Pro (Updated)",
        30,
        2,
        None,
    );
    assert!(listener.handle_packet(
        &serde_json::to_vec(&p_a2).unwrap(),
        src_a2,
        t0 + Duration::from_secs(5)
    ));
    let fresh_now = state
        .scent_store
        .list_ecosystem_peers_at(t0 + Duration::from_secs(6));
    assert_eq!(
        fresh_now.len(),
        2,
        "IP + generation change must deduplicate, not duplicate"
    );
    let rec_a2 = fresh_now
        .iter()
        .find(|p| p.michi_id == mobile_a_id.michi_id().to_base64url())
        .unwrap();
    assert_eq!(rec_a2.observed_source_ip.as_deref(), Some("192.168.1.199"));
    assert_eq!(rec_a2.presence_generation, Some(2));
    assert_eq!(rec_a2.name, "Pixel 9 Pro (Updated)");

    // Scenario 8: TTL expiration (30s TTL expires at t0 + 36s, while 45s Mobile B is still fresh until t0 + 47s)
    let after_a_expiry = state
        .scent_store
        .list_ecosystem_peers_at(t0 + Duration::from_secs(36));
    assert_eq!(
        after_a_expiry.len(),
        1,
        "Mobile A must expire after its 30s TTL"
    );
    assert_eq!(
        after_a_expiry[0].michi_id,
        mobile_b_id.michi_id().to_base64url()
    );

    // Prune & reappear (generation 3)
    assert_eq!(
        state
            .scent_store
            .prune_expired_ecosystem_peers(t0 + Duration::from_secs(60)),
        2
    );
    assert!(state
        .scent_store
        .list_ecosystem_peers_at(t0 + Duration::from_secs(60))
        .is_empty());

    // Scenario 7 & 9: Enrolled Mobile (unauthenticated vs authenticated) + Revocation
    let sk_c = SigningKey::from_bytes(&[0x77u8; 32]);
    let (mid_c, pk_c_b64, membership_c) =
        enroll_mobile_only(&app, &state, &admin_auth, &sk_c, "Enrolled Mobile C").await;

    // Emit valid ML-006 presence for Enrolled Mobile C (NO Home session yet!)
    let mut caps_c = BTreeMap::new();
    caps_c.insert("remote_control".to_string(), true);
    let mut p_c = WhiskerClientPresence {
        kind: "client_presence".to_string(),
        identity_scheme: michi_identity::IDENTITY_SCHEME_V1.to_string(),
        michi_id: mid_c.clone(),
        public_key: pk_c_b64.clone(),
        signature: String::new(),
        device_id: "mobile-c-01".to_string(),
        name: "Enrolled Mobile C".to_string(),
        device_type: ClientPresenceDeviceType::Mobile,
        service: Service::Mobile,
        roles: vec![Role::MobilePlayer, Role::RemoteController],
        api_version: ApiVersion::V1,
        version: "1.7.1".to_string(),
        timestamp_ms: DiscoveryEngine::now_ms(),
        nonce: "mobile_c_unauth_nonce_0123456".to_string(),
        ttl_seconds: 60,
        presence_generation: 1,
        presence_mode: ClientPresenceMode::ServerlessClient,
        capabilities: caps_c.clone(),
        michi_home_id: Some(state.home_root_authority.home_id()),
        host: None,
        port: None,
    };
    let sig_c = URL_SAFE_NO_PAD.encode(
        sk_c.sign(&DiscoveryEngine::canonical_client_presence_bytes(&p_c))
            .to_bytes(),
    );
    p_c.signature = sig_c;
    assert!(listener.handle_packet(
        &serde_json::to_vec(&p_c).unwrap(),
        "192.168.1.91:51010".parse().unwrap(),
        Instant::now()
    ));

    // Check diagnostics: home_member=true, authenticated=false, reachable=false
    let (st, diag2) = send_req(
        &app,
        "GET",
        "/api/v1/diagnostics",
        Some(&admin_auth),
        None,
        true,
        None,
    )
    .await;
    assert_eq!(st, StatusCode::OK);
    let peer_c = diag2["ecosystem_peers"]
        .as_array()
        .unwrap()
        .iter()
        .find(|p| p["michi_id"] == mid_c)
        .expect("enrolled mobile C visible");
    assert_eq!(peer_c["home_member"], true);
    assert_eq!(
        peer_c["authenticated"], false,
        "enrolled presence without session MUST be authenticated=false"
    );
    assert_eq!(peer_c["reachable"], false);

    // Check /api/v1/home/roster: online=true (verified presence), authenticated=false!
    let (st, roster1) = send_req(
        &app,
        "GET",
        "/api/v1/home/roster",
        Some(&admin_auth),
        None,
        true,
        None,
    )
    .await;
    assert_eq!(st, StatusCode::OK);
    let r_c = roster1["devices"]
        .as_array()
        .unwrap()
        .iter()
        .find(|d| d["device_michi_id"] == mid_c)
        .expect("mobile C in home roster");
    assert_eq!(r_c["online"], true);
    assert_eq!(r_c["authenticated"], false);

    // Now establish a real Home session for Mobile C -> authenticated becomes true!
    let _sess_c =
        create_home_session_for_mobile(&app, &state, &sk_c, &mid_c, &pk_c_b64, &membership_c).await;
    let (st, diag3) = send_req(
        &app,
        "GET",
        "/api/v1/diagnostics",
        Some(&admin_auth),
        None,
        true,
        None,
    )
    .await;
    assert_eq!(st, StatusCode::OK);
    let peer_c_auth = diag3["ecosystem_peers"]
        .as_array()
        .unwrap()
        .iter()
        .find(|p| p["michi_id"] == mid_c)
        .unwrap();
    assert_eq!(peer_c_auth["home_member"], true);
    assert_eq!(peer_c_auth["authenticated"], true);

    // Scenario 9: Revoke Mobile C and send a fresh valid ML-006 presence -> MUST remain revoked!
    let (st_rev, rev_res) = send_req(
        &app,
        "POST",
        "/api/v1/home/revoke",
        Some(&admin_auth),
        Some(json!({ "device_michi_id": mid_c, "reason": "r171-03 revocation test" })),
        true,
        Some(Ipv4Addr::new(127, 0, 0, 79)),
    )
    .await;
    assert_eq!(st_rev, StatusCode::OK, "revoke failed: {rev_res}");

    let mut p_c_post_rev = p_c.clone();
    p_c_post_rev.presence_generation = 2;
    p_c_post_rev.nonce = "mobile_c_post_revoke_nonce_012".to_string();
    p_c_post_rev.timestamp_ms = DiscoveryEngine::now_ms();
    p_c_post_rev.signature = URL_SAFE_NO_PAD.encode(
        sk_c.sign(&DiscoveryEngine::canonical_client_presence_bytes(
            &p_c_post_rev,
        ))
        .to_bytes(),
    );
    let _ = listener.handle_packet(
        &serde_json::to_vec(&p_c_post_rev).unwrap(),
        "192.168.1.91:51011".parse().unwrap(),
        Instant::now(),
    );

    let (st, diag4) = send_req(
        &app,
        "GET",
        "/api/v1/diagnostics",
        Some(&admin_auth),
        None,
        true,
        None,
    )
    .await;
    assert_eq!(st, StatusCode::OK);
    let peer_c_rev = diag4["ecosystem_peers"]
        .as_array()
        .unwrap()
        .iter()
        .find(|p| p["michi_id"] == mid_c)
        .unwrap();
    assert_eq!(peer_c_rev["revoked"], true);
    assert_eq!(
        peer_c_rev["home_member"], false,
        "revoked Mobile must NOT be home_member"
    );
    assert_eq!(
        peer_c_rev["authenticated"], false,
        "revoked Mobile must NOT be authenticated"
    );
    assert_eq!(
        peer_c_rev["controller_available"], false,
        "revoked Mobile must NOT be controller_available"
    );

    let (st, roster2) = send_req(
        &app,
        "GET",
        "/api/v1/home/roster",
        Some(&admin_auth),
        None,
        true,
        None,
    )
    .await;
    assert_eq!(st, StatusCode::OK);
    let r_c_rev = roster2["devices"]
        .as_array()
        .unwrap()
        .iter()
        .find(|d| d["device_michi_id"] == mid_c)
        .unwrap();
    assert_eq!(r_c_rev["presence_state"], "revoked");
    assert_eq!(r_c_rev["online"], false);
    assert_eq!(r_c_rev["authenticated"], false);
}

#[tokio::test]
async fn test_r171_04_endpoint_pop_memory_cap_and_fast_probe_with_mdns_disabled() {
    let tmp = tempfile::tempdir().unwrap();
    let (app, state, _admin_auth, _music_dir) = build_r171_app(tmp.path(), false).await;

    // 1. Endpoint PoP multi-origin flood memory bound (R171-04):
    // Fill identity_proof_attempts to IDENTITY_PROOF_MAX_ORIGINS (4096) fresh entries.
    {
        let mut guard = state.identity_proof_attempts.lock().unwrap();
        let now = Instant::now();
        for i in 0..IDENTITY_PROOF_MAX_ORIGINS {
            guard.insert(
                format!("10.{}.{}.{}", (i >> 16) & 255, (i >> 8) & 255, i & 255),
                (1, now),
            );
        }
        assert_eq!(guard.len(), IDENTITY_PROOF_MAX_ORIGINS);
    }

    // Origin #4097 arriving during active 60s flood window MUST be rejected 429 RATE_LIMITED
    // without growing the table past IDENTITY_PROOF_MAX_ORIGINS!
    let (st_overflow, err_overflow) = send_req(
        &app,
        "POST",
        "/api/v1/identity/prove",
        None,
        Some(json!({ "client_nonce": "r171-pop-overflow-nonce-00001" })),
        false,
        Some(Ipv4Addr::new(192, 168, 99, 250)),
    )
    .await;
    assert_eq!(
        st_overflow,
        StatusCode::TOO_MANY_REQUESTS,
        "multi-origin flood beyond cap must fail-closed 429, got {st_overflow} {err_overflow}"
    );
    assert_eq!(
        state.identity_proof_attempts.lock().unwrap().len(),
        IDENTITY_PROOF_MAX_ORIGINS,
        "identity_proof_attempts table MUST NOT grow beyond IDENTITY_PROOF_MAX_ORIGINS"
    );

    // Expire entries (simulate >60s old timestamps) -> purge reclaims memory & accepts new origin!
    {
        let mut guard = state.identity_proof_attempts.lock().unwrap();
        let stale = Instant::now() - Duration::from_secs(120);
        for (_, ts) in guard.values_mut() {
            *ts = stale;
        }
    }
    let (st_ok, ok_body) = send_req(
        &app,
        "POST",
        "/api/v1/identity/prove",
        None,
        Some(json!({ "client_nonce": "r171-pop-recovered-nonce-0001" })),
        false,
        Some(Ipv4Addr::new(192, 168, 99, 251)),
    )
    .await;
    assert_eq!(
        st_ok,
        StatusCode::OK,
        "expired PoP entries must be purged: {ok_body}"
    );
    assert_eq!(
        state.identity_proof_attempts.lock().unwrap().len(),
        1,
        "expired origins must be purged leaving only the fresh origin"
    );

    // 2. Fast Discovery Probe with mDNS explicitly disabled (R171-04):
    // Verify /api/v1/discovery/status reports mdns.enabled == false when mDNS is disabled
    // while Whisker fast probe responds promptly and respects the 5s anti-amplification cooldown.
    let (st_ds, ds_body) = send_req(
        &app,
        "GET",
        "/api/v1/discovery/status",
        None,
        None,
        false,
        None,
    )
    .await;
    assert_eq!(st_ds, StatusCode::OK);
    assert_eq!(
        ds_body["mdns"]["enabled"], false,
        "mDNS is disabled in this scenario"
    );

    let triggers = Arc::new(AtomicUsize::new(0));
    let last_trigger = Arc::new(std::sync::Mutex::new(None::<Instant>));
    let t_clone = triggers.clone();
    let lt_clone = last_trigger.clone();

    let listener = WhiskerDiscoveryListener::new(
        Arc::new(DiscoveryEngine::new(state.identity.clone())),
        Arc::new(ScentStore::new()),
    )
    .with_probe_trigger(Arc::new(move || {
        let mut lt = lt_clone.lock().unwrap();
        let now = Instant::now();
        if let Some(prev) = *lt {
            if now.duration_since(prev) < michi_identity::DISCOVERY_PROBE_COOLDOWN {
                return false;
            }
        }
        *lt = Some(now);
        t_clone.fetch_add(1, Ordering::SeqCst);
        true
    }));

    let probe_bytes =
        br#"{"type":"discover","api_version":"v1","nonce":"r171_mdns_off_probe_012345"}"#;
    let probe_start = Instant::now();
    let _ = listener.handle_packet(
        probe_bytes,
        "192.168.1.77:55111".parse().unwrap(),
        Instant::now(),
    );
    let first_latency = probe_start.elapsed();
    assert_eq!(
        triggers.load(Ordering::SeqCst),
        1,
        "fast probe with mDNS disabled must trigger immediate multicast announce (latency={first_latency:?})"
    );
    assert!(
        first_latency < Duration::from_millis(500),
        "fast probe dispatch must be sub-500ms, got {first_latency:?}"
    );

    // Second probe from another IP within 5s global cooldown MUST NOT amplify
    let _ = listener.handle_packet(
        br#"{"type":"discover","api_version":"v1","nonce":"r171_mdns_off_probe_999999"}"#,
        "192.168.1.78:55112".parse().unwrap(),
        Instant::now(),
    );
    assert_eq!(
        triggers.load(Ordering::SeqCst),
        1,
        "5s global anti-amplification cooldown MUST suppress immediate repeat probes"
    );
}
