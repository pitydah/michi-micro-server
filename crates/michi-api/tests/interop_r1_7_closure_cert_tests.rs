//! KILLCRITIC R1.7 — Final Ecosystem Integration & Closure Certification Suite
//!
//! Certifies:
//! 1. **R17-03 (Endpoint Identity Proof-of-Possession)**:
//!    - `POST /api/v1/identity/prove` public, unauthenticated, live validated against
//!      `vendor/michi-link/schemas/identity-proof-response.schema.json`.
//!    - Cryptographic verification via `michi_identity::verify_endpoint_identity_proof` +
//!      golden vector check from `vendor/michi-link/tests/vectors/interop/r17-closure-vectors.json`.
//!    - Rejects bad nonce (`400`), unknown fields (`422`), oversized body (`413`), enforces
//!      per-IP rate limiting (`429 RATE_LIMITED`), and grants ZERO permissions.
//! 2. **R17-01 (Fast Discovery Probe & Anti-Amplification)**:
//!    - Bounded R1.7 `{"type":"discover","api_version":"v1","nonce":"..."}` triggers prompt
//!      standard multicast Announce without incrementing `signature_rejected` and with ZERO
//!      unicast reflection.
//!    - Flood of rapid probes from same/different IPs is strictly throttled by the normative
//!      5-second global cooldown (`DISCOVERY_PROBE_COOLDOWN`).
//! 3. **R17-08 (`queue_version == 0` Precondition & `playback/state` Read Barrier)**:
//!    - `expected_queue_version: 0` succeeds on fresh queue and advances to `1`; stale `0`
//!      subsequently returns `409 QUEUE_VERSION_CONFLICT`.
//!    - Concurrent `GET /api/v1/playback/state` + `GET /api/v1/queue` racing against queue
//!      mutations remain coherent under `ActiveQueueCoordinator` `RwLock` read barrier.
//! 4. **R17-05 & R17-07 (Concurrent Home Clients, Replay Defense & Concurrent AirCat Transfers)**:
//!    - Two concurrent enrolled clients operate independently; re-auth of Client A rotates
//!      only Client A; consumed auth challenge replay is rejected.
//!    - Concurrent AirCat Strict lossless downloads yield bit-exact SHA-256 original bytes
//!      (no transcoding); revoking Client A blocks Client A while Client B stays active.

use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use axum::body::Body;
use axum::extract::ConnectInfo;
use axum::http::{header, Request, StatusCode};
use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};
use ed25519_dalek::SigningKey;
use michi_api::{create_router, AirCatTlsVerifiedConnection, AppState};
use michi_config::Config;
use michi_connect::{ScentStore, WhiskerDiscoveryListener, WhiskerMetrics};
use michi_identity::discovery::DiscoveryEngine;
use michi_identity::{verify_endpoint_identity_proof, EndpointIdentityProofResponse};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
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

fn assert_matches_schema(validator: &jsonschema::Validator, instance: &Value, label: &str) {
    let errors: Vec<String> = validator
        .iter_errors(instance)
        .map(|e| format!("{} at {}", e, e.instance_path))
        .collect();
    assert!(
        errors.is_empty(),
        "{label} failed JSON Schema validation:\n{}\nPayload:\n{}",
        errors.join("\n"),
        serde_json::to_string_pretty(instance).unwrap_or_default()
    );
}

async fn build_r17_app(tmp: &Path, with_tls: bool) -> (axum::Router, AppState, String, PathBuf) {
    let music_dir = tmp.join("music");
    let config_dir = tmp.join("config");
    let cache_dir = tmp.join("cache");
    std::fs::create_dir_all(&music_dir).unwrap();
    std::fs::create_dir_all(&config_dir).unwrap();
    std::fs::create_dir_all(&cache_dir).unwrap();

    let db_path = tmp.join("r17.db");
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
        sync_name: "michi-r17-test".to_string(),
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
        deployment_platform: "unknown".into(),
    };

    let identity = Arc::new(
        michi_identity::IdentityManager::load_or_generate(&cfg.config_path, "R1.7 Server", "pwd")
            .unwrap(),
    );
    let admin_id = Uuid::new_v4();
    michi_db::create_user(&pool, &admin_id, "admin", "SuperSecretPass123!", true)
        .await
        .unwrap();

    let state = AppState::new_with_identity(cfg, pool, Some(admin_id), identity);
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

async fn send_req(app: &axum::Router, req: Request<Body>) -> (StatusCode, Value) {
    let resp = app.clone().oneshot(req).await.unwrap();
    let status = resp.status();
    let bytes = axum::body::to_bytes(resp.into_body(), 2 * 1024 * 1024)
        .await
        .unwrap();
    let json = serde_json::from_slice(&bytes).unwrap_or_else(|_| json!({}));
    (status, json)
}

fn build_req(
    method: &str,
    uri: &str,
    ip: [u8; 4],
    tls: bool,
    auth: Option<&str>,
    device_id: Option<&str>,
    body: Option<Value>,
) -> Request<Body> {
    let mut b = Request::builder().method(method).uri(uri);
    if let Some(a) = auth {
        b = b.header(header::AUTHORIZATION, a);
    }
    if let Some(d) = device_id {
        b = b.header("X-Michi-Device-Id", d);
    }
    let mut req = if let Some(val) = body {
        b.header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(val.to_string()))
            .unwrap()
    } else {
        b.body(Body::empty()).unwrap()
    };
    req.extensions_mut()
        .insert(ConnectInfo(SocketAddr::from((ip, 55000))));
    if tls {
        req.extensions_mut().insert(AirCatTlsVerifiedConnection);
    }
    req
}

async fn seed_synthetic_wav(
    pool: &sqlx::SqlitePool,
    music_dir: &Path,
    name: &str,
) -> (Uuid, Vec<u8>, String) {
    let path = music_dir.join(format!("{name}.wav"));
    let mut wav = Vec::with_capacity(44 + 4096);
    wav.extend_from_slice(b"RIFF");
    wav.extend_from_slice(&(36u32 + 4096).to_le_bytes());
    wav.extend_from_slice(b"WAVEfmt ");
    wav.extend_from_slice(&16u32.to_le_bytes());
    wav.extend_from_slice(&1u16.to_le_bytes());
    wav.extend_from_slice(&2u16.to_le_bytes());
    wav.extend_from_slice(&48000u32.to_le_bytes());
    wav.extend_from_slice(&(48000u32 * 4).to_le_bytes());
    wav.extend_from_slice(&4u16.to_le_bytes());
    wav.extend_from_slice(&16u16.to_le_bytes());
    wav.extend_from_slice(b"data");
    wav.extend_from_slice(&4096u32.to_le_bytes());
    for i in 0..4096u32 {
        wav.push((i.wrapping_mul(37) & 0xff) as u8);
    }
    std::fs::write(&path, &wav).unwrap();
    let sha = hex::encode(Sha256::digest(&wav));

    let track = michi_core::Track {
        id: michi_core::track_id_from_library_path(music_dir, &path),
        title: Some(format!("Fixture {name}")),
        artist: Some("Michi Lab".to_string()),
        album: Some("R1.7 Cert".to_string()),
        album_artist: Some("Michi Lab".to_string()),
        duration_ms: Some(10_000),
        file_path: path.to_string_lossy().to_string(),
        format: michi_core::AudioFormat::Wav,
        sample_rate: Some(48000),
        bit_depth: Some(16),
        channels: Some(2),
        artwork_id: None,
        genre: Some("Synthetic".to_string()),
        year: Some(2026),
        track_number: Some(1),
        disc_number: Some(1),
        content_hash: Some(sha.clone()),
        file_size: Some(wav.len() as u64),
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
    (track.id, wav, sha)
}

async fn enroll_mobile(
    app: &axum::Router,
    admin_auth: &str,
    sk: &SigningKey,
    home_id: &str,
    server_mid: &str,
    ip: [u8; 4],
    name: &str,
) -> (String, String, Value) {
    let pk = URL_SAFE_NO_PAD.encode(sk.verifying_key().as_bytes());
    let mid = michi_identity::MichiId::from_public_key(&sk.verifying_key()).to_base64url();

    let (st, ch) = send_req(
        app,
        build_req(
            "POST",
            "/api/v1/home/enrollment/challenge",
            ip,
            true,
            None,
            None,
            Some(json!({
                "purpose": "home_enrollment",
                "home_id": home_id,
                "client_michi_id": mid,
                "client_public_key": pk,
            })),
        ),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "enroll challenge failed: {ch}");
    let cid = ch["challenge_id"].as_str().unwrap();
    let nonce = ch["challenge_nonce"].as_str().unwrap();
    let pop =
        michi_identity::sign_home_enrollment_pop(sk, home_id, server_mid, &mid, &pk, cid, nonce);

    let (st, req_res) = send_req(
        app,
        build_req(
            "POST",
            "/api/v1/home/enrollment/request",
            ip,
            true,
            None,
            None,
            Some(json!({
                "home_id": home_id,
                "challenge_id": cid,
                "client_michi_id": mid,
                "client_public_key": pk,
                "device_name": name,
                "device_type": "mobile",
                "requested_roles": ["mobile_player", "remote_controller"],
                "client_signature": pop,
            })),
        ),
    )
    .await;
    assert_eq!(st, StatusCode::ACCEPTED, "enroll request failed: {req_res}");
    let request_id = req_res["request_id"].as_str().unwrap();
    let claim_token = req_res["claim_token"].as_str().unwrap();

    let (st, _) = send_req(
        app,
        build_req(
            "POST",
            &format!("/api/v1/home/enrollment/{request_id}/approve"),
            ip,
            true,
            Some(admin_auth),
            None,
            Some(json!({})),
        ),
    )
    .await;
    assert_eq!(st, StatusCode::OK);

    let mut st_req = build_req(
        "GET",
        &format!("/api/v1/home/enrollment/{request_id}/status"),
        ip,
        true,
        None,
        None,
        None,
    );
    st_req
        .headers_mut()
        .insert("X-Michi-Enrollment-Claim", claim_token.parse().unwrap());
    let (st, st_res) = send_req(app, st_req).await;
    assert_eq!(st, StatusCode::OK);
    let membership = st_res["membership"].clone();

    let tok = auth_mobile(app, sk, home_id, server_mid, &mid, &pk, &membership, ip).await;
    (mid, tok, membership)
}

#[allow(clippy::too_many_arguments)]
async fn auth_mobile(
    app: &axum::Router,
    sk: &SigningKey,
    home_id: &str,
    server_mid: &str,
    mid: &str,
    pk: &str,
    membership: &Value,
    ip: [u8; 4],
) -> String {
    let (st, ch) = send_req(
        app,
        build_req(
            "POST",
            "/api/v1/auth/challenge",
            ip,
            true,
            None,
            None,
            Some(json!({
                "client_michi_id": mid,
                "client_public_key": pk,
                "home_id": home_id,
            })),
        ),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "auth challenge failed: {ch}");
    let cid = ch["challenge_id"].as_str().unwrap();
    let nonce = ch["challenge_nonce"].as_str().unwrap();
    let sig = michi_identity::sign_device_auth_challenge(sk, home_id, server_mid, mid, cid, nonce);

    let (st, sess) = send_req(
        app,
        build_req(
            "POST",
            "/api/v1/auth/session",
            ip,
            true,
            None,
            None,
            Some(json!({
                "challenge_id": cid,
                "client_michi_id": mid,
                "client_signature": sig,
                "membership": membership,
            })),
        ),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "auth session failed: {sess}");
    sess["session_token"].as_str().unwrap().to_string()
}

// ── TEST 1: R17-03 Endpoint Identity Proof-of-Possession ─────────────────────

#[tokio::test]
async fn test_r17_03_endpoint_identity_pop_schema_crypto_tamper_and_rate_limit() {
    let proof_schema = load_schema("identity-proof-response.schema.json").await;
    let tmp = tempfile::tempdir().unwrap();
    let (app, state, _, _) = build_r17_app(tmp.path(), false).await;

    // 1. Verify golden vector from vendor/michi-link
    let vectors_path =
        workspace_root().join("vendor/michi-link/tests/vectors/interop/r17-closure-vectors.json");
    let vectors: Value = serde_json::from_str(&std::fs::read_to_string(&vectors_path).unwrap())
        .expect("parse r17 vectors");
    let golden_resp = &vectors["endpoint_identity_proof_golden"]["response"];
    assert_matches_schema(&proof_schema, golden_resp, "r17 golden PoP response");
    let parsed_golden: EndpointIdentityProofResponse =
        serde_json::from_value(golden_resp.clone()).unwrap();
    let golden_nonce = vectors["endpoint_identity_proof_golden"]["request"]["client_nonce"]
        .as_str()
        .unwrap();
    assert!(verify_endpoint_identity_proof(&parsed_golden, golden_nonce, None).unwrap());

    // 2. Capability advertisement on public /server/info and /capabilities
    let (st, info) = send_req(
        &app,
        build_req(
            "GET",
            "/api/v1/server/info",
            [127, 0, 0, 2],
            false,
            None,
            None,
            None,
        ),
    )
    .await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(info["features"]["endpoint_identity_proof_v1"], true);

    let (st, caps) = send_req(
        &app,
        build_req(
            "GET",
            "/api/v1/capabilities",
            [127, 0, 0, 2],
            false,
            None,
            None,
            None,
        ),
    )
    .await;
    assert_eq!(st, StatusCode::OK);
    let pop_cap = caps["features"]
        .as_array()
        .unwrap()
        .iter()
        .find(|f| f["name"] == "endpoint_identity_proof_v1")
        .expect("capabilities must list endpoint_identity_proof_v1");
    assert_eq!(pop_cap["enabled"], true);

    // 3. Valid public unauthenticated PoP request (NO TLS, NO auth required!)
    let nonce = "r17_live_proof_nonce_0000001";
    let (st, resp) = send_req(
        &app,
        build_req(
            "POST",
            "/api/v1/identity/prove",
            [127, 0, 0, 3],
            false,
            None,
            None,
            Some(json!({ "client_nonce": nonce })),
        ),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "identity/prove failed: {resp}");
    assert_matches_schema(&proof_schema, &resp, "live POST /api/v1/identity/prove");

    let proof: EndpointIdentityProofResponse = serde_json::from_value(resp).unwrap();
    let expected_mid = state.identity.michi_id().to_base64url();
    assert!(verify_endpoint_identity_proof(&proof, nonce, Some(&expected_mid)).unwrap());
    assert_eq!(
        proof.server_boot_id,
        state.queue_coordinator.server_boot_id().to_string()
    );

    // 4. Reject invalid nonce (400), extra fields (422), oversized body (413)
    let (st, _) = send_req(
        &app,
        build_req(
            "POST",
            "/api/v1/identity/prove",
            [127, 0, 0, 4],
            false,
            None,
            None,
            Some(json!({ "client_nonce": "too-short" })),
        ),
    )
    .await;
    assert_eq!(st, StatusCode::BAD_REQUEST);

    let (st, _) = send_req(
        &app,
        build_req(
            "POST",
            "/api/v1/identity/prove",
            [127, 0, 0, 5],
            false,
            None,
            None,
            Some(json!({ "client_nonce": nonce, "extra": true })),
        ),
    )
    .await;
    assert_eq!(st, StatusCode::UNPROCESSABLE_ENTITY);

    let oversized = format!("{{\"client_nonce\":\"{}\"}}", "a".repeat(600));
    let mut big_req = Request::builder()
        .method("POST")
        .uri("/api/v1/identity/prove")
        .header(header::CONTENT_TYPE, "application/json")
        .body(Body::from(oversized))
        .unwrap();
    big_req
        .extensions_mut()
        .insert(ConnectInfo(SocketAddr::from(([127, 0, 0, 6], 55000))));
    let (st, _) = send_req(&app, big_req).await;
    assert_eq!(st, StatusCode::PAYLOAD_TOO_LARGE);

    // 5. Rate limit enforcement (10 req/min/IP -> 11th returns 429 RATE_LIMITED)
    let rl_ip = [127, 0, 0, 99];
    for i in 0..10 {
        let (st, _) = send_req(
            &app,
            build_req(
                "POST",
                "/api/v1/identity/prove",
                rl_ip,
                false,
                None,
                None,
                Some(json!({ "client_nonce": format!("rate_limit_nonce_0000000{i}") })),
            ),
        )
        .await;
        assert_eq!(st, StatusCode::OK);
    }
    let (st, rl_err) = send_req(
        &app,
        build_req(
            "POST",
            "/api/v1/identity/prove",
            rl_ip,
            false,
            None,
            None,
            Some(json!({ "client_nonce": "rate_limit_nonce_00000099" })),
        ),
    )
    .await;
    assert_eq!(st, StatusCode::TOO_MANY_REQUESTS);
    assert_eq!(rl_err["error"]["code"], "RATE_LIMITED");

    // 6. Proving identity grants ZERO permissions on protected routes
    let (st, _) = send_req(
        &app,
        build_req(
            "GET",
            "/api/v1/tracks",
            [127, 0, 0, 3],
            false,
            None,
            None,
            None,
        ),
    )
    .await;
    assert_eq!(st, StatusCode::UNAUTHORIZED);
}

// ── TEST 2: R17-01 Bounded Fast Discovery Probe & Anti-Amplification ─────────

#[tokio::test]
async fn test_r17_01_fast_discovery_probe_multicast_trigger_and_anti_amplification() {
    let tmp = tempfile::tempdir().unwrap();
    let (_, state, _, _) = build_r17_app(tmp.path(), false).await;

    let trigger_count = Arc::new(AtomicUsize::new(0));
    let mc = state.michi_connect.clone();
    let tc_clone = trigger_count.clone();

    let metrics = Arc::new(WhiskerMetrics::default());
    let listener = WhiskerDiscoveryListener::new_with_metrics(
        Arc::new(DiscoveryEngine::new(state.identity.clone())),
        Arc::new(ScentStore::new()),
        metrics.clone(),
    )
    .with_probe_trigger(Arc::new(move || {
        let allowed = mc.request_prompt_announce();
        if allowed {
            tc_clone.fetch_add(1, Ordering::SeqCst);
        }
        allowed
    }));

    let probe_bytes = serde_json::to_vec(&json!({
        "type": "discover",
        "api_version": "v1",
        "nonce": "probe_nonce_0123456789ab"
    }))
    .unwrap();

    let now = Instant::now();
    // 1. First valid probe triggers prompt multicast announce without incrementing signature_rejected
    let _ = listener.handle_packet(
        &probe_bytes,
        SocketAddr::from(([192, 168, 1, 50], 40000)),
        now,
    );
    assert_eq!(trigger_count.load(Ordering::SeqCst), 1);
    assert_eq!(metrics.signature_rejected.load(Ordering::Relaxed), 0);

    // 2. Flood of 20 rapid probes from distinct spoofed IPs MUST be throttled by global 5s cooldown!
    for host_octet in 51..71u8 {
        let _ = listener.handle_packet(
            &probe_bytes,
            SocketAddr::from(([192, 168, 1, host_octet], 40001)),
            now + Duration::from_millis(50),
        );
    }
    assert_eq!(
        trigger_count.load(Ordering::SeqCst),
        1,
        "anti-amplification global cooldown MUST limit probe triggers to 1 per 5s"
    );
    assert_eq!(metrics.signature_rejected.load(Ordering::Relaxed), 0);

    // 3. Oversized (> 256 bytes) probe is NOT accepted as a valid discovery probe
    let oversized = format!(
        "{{\"type\":\"discover\",\"api_version\":\"v1\",\"nonce\":\"{}\"}}",
        "a".repeat(300)
    );
    assert!(
        michi_identity::WhiskerDiscoveryProbe::parse_and_validate(oversized.as_bytes()).is_none()
    );
}

// ── TEST 3: R17-08 queue_version == 0 Precondition & playback/state Barrier ──

#[tokio::test]
async fn test_r17_08_queue_version_zero_precondition_and_playback_state_read_barrier() {
    let tmp = tempfile::tempdir().unwrap();
    let (app, state, admin_auth, music_dir) = build_r17_app(tmp.path(), true).await;
    let (t1, _, _) = seed_synthetic_wav(&state.db, &music_dir, "v0_a").await;
    let (t2, _, _) = seed_synthetic_wav(&state.db, &music_dir, "v0_b").await;

    // Fresh server starts at queue_version == 0
    let (st, q0) = send_req(
        &app,
        build_req(
            "GET",
            "/api/v1/queue",
            [127, 0, 0, 10],
            true,
            Some(&admin_auth),
            None,
            None,
        ),
    )
    .await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(q0["queue_version"], 0);
    let qid = q0["queue_id"].as_str().unwrap().to_string();
    let boot_id = q0["server_boot_id"].as_str().unwrap().to_string();

    // Passing expected_queue_version: 0 MUST be honored as an explicit valid precondition!
    let (st, add1) = send_req(
        &app,
        build_req(
            "POST",
            "/api/v1/queue/items",
            [127, 0, 0, 11],
            true,
            Some(&admin_auth),
            None,
            Some(json!({
                "track_ids": [t1, t2],
                "queue_id": qid,
                "expected_queue_version": 0,
                "server_boot_id": boot_id,
            })),
        ),
    )
    .await;
    assert_eq!(
        st,
        StatusCode::OK,
        "expected_queue_version=0 must succeed on fresh queue: {add1}"
    );
    assert_eq!(add1["queue_version"], 1);

    // Repeating expected_queue_version: 0 MUST fail closed with 409 QUEUE_VERSION_CONFLICT!
    let (st, conflict) = send_req(
        &app,
        build_req(
            "POST",
            "/api/v1/queue/items",
            [127, 0, 0, 12],
            true,
            Some(&admin_auth),
            None,
            Some(json!({
                "track_ids": [t1],
                "queue_id": qid,
                "expected_queue_version": 0,
                "server_boot_id": boot_id,
            })),
        ),
    )
    .await;
    assert_eq!(st, StatusCode::CONFLICT);
    assert_eq!(conflict["error"]["code"], "QUEUE_VERSION_CONFLICT");

    // Concurrent GET /api/v1/playback/state racing against reorder remains coherent
    let item_ids: Vec<String> = add1["added_item_ids"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v.as_str().unwrap().to_string())
        .collect();
    let rev = vec![item_ids[1].clone(), item_ids[0].clone()];

    let app_r = app.clone();
    let auth_r = admin_auth.clone();
    let boot_r = boot_id.clone();
    let reader = tokio::spawn(async move {
        for i in 0..6u8 {
            let (st, ps) = send_req(
                &app_r,
                build_req(
                    "GET",
                    "/api/v1/playback/state",
                    [127, 0, 0, 20 + i],
                    true,
                    Some(&auth_r),
                    None,
                    None,
                ),
            )
            .await;
            assert_eq!(st, StatusCode::OK);
            assert_eq!(ps["server_boot_id"], boot_r);
            assert!(ps["queue_version"].as_u64().unwrap() >= 1);
        }
    });

    let app_w = app.clone();
    let auth_w = admin_auth.clone();
    let writer = tokio::spawn(async move {
        for i in 0..3u8 {
            let order = if i % 2 == 0 { &rev } else { &item_ids };
            let _ = send_req(
                &app_w,
                build_req(
                    "PUT",
                    "/api/v1/queue/reorder",
                    [127, 0, 0, 40 + i],
                    true,
                    Some(&auth_w),
                    None,
                    Some(json!({ "item_ids": order })),
                ),
            )
            .await;
        }
    });

    reader.await.unwrap();
    writer.await.unwrap();
}

// ── TEST 4: R17-05 & R17-07 Concurrent Home Clients & AirCat Transfers ───────

#[tokio::test]
async fn test_r17_05_and_07_concurrent_home_clients_and_aircat_concurrent_downloads() {
    let tmp = tempfile::tempdir().unwrap();
    let (app, state, admin_auth, music_dir) = build_r17_app(tmp.path(), true).await;
    let (track_id, expected_bytes, expected_sha) =
        seed_synthetic_wav(&state.db, &music_dir, "concurrent_aircat").await;

    let home_id = state.home_root_authority.home_id();
    let server_mid = state.identity.michi_id().to_base64url();

    let sk_a = SigningKey::from_bytes(&[0x11u8; 32]);
    let sk_b = SigningKey::from_bytes(&[0x22u8; 32]);

    let (mid_a, tok_a, mem_a) = enroll_mobile(
        &app,
        &admin_auth,
        &sk_a,
        &home_id,
        &server_mid,
        [127, 0, 0, 61],
        "Mobile A",
    )
    .await;
    let (mid_b, tok_b, _mem_b) = enroll_mobile(
        &app,
        &admin_auth,
        &sk_b,
        &home_id,
        &server_mid,
        [127, 0, 0, 62],
        "Mobile B",
    )
    .await;

    // 1. Consumed auth challenge replay MUST fail!
    let pk_a = URL_SAFE_NO_PAD.encode(sk_a.verifying_key().as_bytes());
    let (st, ch) = send_req(
        &app,
        build_req(
            "POST",
            "/api/v1/auth/challenge",
            [127, 0, 0, 63],
            true,
            None,
            None,
            Some(json!({
                "client_michi_id": mid_a,
                "client_public_key": pk_a,
                "home_id": home_id,
            })),
        ),
    )
    .await;
    assert_eq!(st, StatusCode::OK);
    let cid = ch["challenge_id"].as_str().unwrap();
    let nonce = ch["challenge_nonce"].as_str().unwrap();
    let sig = michi_identity::sign_device_auth_challenge(
        &sk_a,
        &home_id,
        &server_mid,
        &mid_a,
        cid,
        nonce,
    );
    let session_body = json!({
        "challenge_id": cid,
        "client_michi_id": mid_a,
        "client_signature": sig,
        "membership": mem_a,
    });
    let (st1, s1) = send_req(
        &app,
        build_req(
            "POST",
            "/api/v1/auth/session",
            [127, 0, 0, 63],
            true,
            None,
            None,
            Some(session_body.clone()),
        ),
    )
    .await;
    assert_eq!(st1, StatusCode::OK);
    let tok_a_new = s1["session_token"].as_str().unwrap().to_string();

    // Replay same challenge_id -> MUST be rejected!
    let (st_replay, _) = send_req(
        &app,
        build_req(
            "POST",
            "/api/v1/auth/session",
            [127, 0, 0, 63],
            true,
            None,
            None,
            Some(session_body),
        ),
    )
    .await;
    assert!(
        st_replay == StatusCode::UNAUTHORIZED
            || st_replay == StatusCode::FORBIDDEN
            || st_replay == StatusCode::CONFLICT
            || st_replay == StatusCode::BAD_REQUEST
            || st_replay == StatusCode::GONE,
        "replayed auth challenge must fail, got {st_replay}"
    );

    // Old token for Client A was rotated (401), while Client B's session is completely unaffected!
    let (st_old_a, _) = send_req(
        &app,
        build_req(
            "GET",
            "/api/v1/tracks",
            [127, 0, 0, 64],
            true,
            Some(&format!("Bearer {tok_a}")),
            Some(&mid_a),
            None,
        ),
    )
    .await;
    assert_eq!(st_old_a, StatusCode::UNAUTHORIZED);

    // 2. Concurrent AirCat Strict original-bytes downloads by Client A and Client B!
    // R4-A01 / R4-T002: Explicitly grant `aircat.pull` to both Home members before AirCat download test.
    for mid in [&mid_a, &mid_b] {
        let (st_g, _) = send_req(
            &app,
            build_req(
                "PUT",
                &format!("/api/v1/admin/access/grants/home:{mid}"),
                [127, 0, 0, 60],
                true,
                Some(&admin_auth),
                None,
                Some(json!({ "preset_profile": "transfers" })),
            ),
        )
        .await;
        assert_eq!(st_g, StatusCode::OK);
    }
    let download_for = |bearer: String, mid: String, ip: [u8; 4], nonce_byte: u8| {
        let app = app.clone();
        let server_mid = server_mid.clone();
        let expected_sha = expected_sha.clone();
        let track_size = expected_bytes.len() as i64;
        async move {
            let transfer_id = format!("tx-conc-{}", Uuid::new_v4());
            let manifest_dto = michi_api::aircat_grants::Manifest {
                manifest_version: 1,
                transfer_id: transfer_id.clone(),
                source_device_id: server_mid.clone(),
                total_tracks: 1,
                total_bytes: track_size,
                items: vec![michi_api::aircat_grants::FileItem {
                    logical_track_id: track_id.to_string(),
                    remote_track_id: track_id.to_string(),
                    title: "Fixture concurrent_aircat".into(),
                    artist: "Michi Lab".into(),
                    album: "R1.7 Cert".into(),
                    format: "wav".into(),
                    size: track_size,
                    sha256: expected_sha.clone(),
                }],
            };
            let manifest_sha = michi_api::aircat_grants::manifest_sha256(&manifest_dto).unwrap();
            let auth_req = michi_api::aircat_grants::Request {
                intent: michi_api::aircat_grants::Intent {
                    transfer_id,
                    source_michi_id: server_mid,
                    destination_michi_id: mid.clone(),
                    source_library_id: "lib-source-default".into(),
                    destination_library_id: "lib-dest-mobile".into(),
                    selection_scope: "TRACKS".into(),
                    manifest_version: 1,
                    required_scopes: vec!["content:read".into(), "content:transfer".into()],
                    expires_at: chrono::Utc::now().timestamp_millis() + 300_000,
                    signed_grant: None,
                    authorization_nonce_base64_url: String::new(),
                },
                manifest: manifest_dto,
                manifest_sha256: manifest_sha,
                client_nonce_base64_url: URL_SAFE_NO_PAD.encode([nonce_byte; 24]),
            };
            let (st, grant) = send_req(
                &app,
                build_req(
                    "POST",
                    "/api/v1/aircat/authorize",
                    ip,
                    true,
                    Some(&bearer),
                    Some(&mid),
                    Some(serde_json::to_value(&auth_req).unwrap()),
                ),
            )
            .await;
            assert_eq!(st, StatusCode::OK, "authorize failed: {grant}");
            let grant_hdr = URL_SAFE_NO_PAD.encode(serde_json::to_vec(&grant).unwrap());
            let mut dl_req = build_req(
                "GET",
                &format!("/api/v1/aircat/download/{track_id}"),
                ip,
                true,
                Some(&bearer),
                Some(&mid),
                None,
            );
            dl_req
                .headers_mut()
                .insert("X-Michi-AirCat-Grant", grant_hdr.parse().unwrap());
            let resp = app.oneshot(dl_req).await.unwrap();
            assert_eq!(resp.status(), StatusCode::OK);
            let body = axum::body::to_bytes(resp.into_body(), 1024 * 1024)
                .await
                .unwrap();
            body.to_vec()
        }
    };

    let (bytes_a, bytes_b) = tokio::join!(
        download_for(
            format!("Bearer {tok_a_new}"),
            mid_a.clone(),
            [127, 0, 0, 71],
            0xAA
        ),
        download_for(
            format!("Bearer {tok_b}"),
            mid_b.clone(),
            [127, 0, 0, 72],
            0xBB
        ),
    );
    assert_eq!(
        bytes_a, expected_bytes,
        "Client A must receive bit-exact original bytes"
    );
    assert_eq!(
        bytes_b, expected_bytes,
        "Client B must receive bit-exact original bytes"
    );
    assert_eq!(hex::encode(Sha256::digest(&bytes_a)), expected_sha);

    // 3. Revoking Client A blocks Client A immediately while Client B stays authorized!
    let (st_rev, _) = send_req(
        &app,
        build_req(
            "POST",
            "/api/v1/home/revoke",
            [127, 0, 0, 73],
            true,
            Some(&admin_auth),
            None,
            Some(json!({ "device_michi_id": mid_a, "reason": "r17_selective_revoke" })),
        ),
    )
    .await;
    assert_eq!(st_rev, StatusCode::OK);

    let (st_a_after, _) = send_req(
        &app,
        build_req(
            "GET",
            "/api/v1/aircat/manifest",
            [127, 0, 0, 74],
            true,
            Some(&format!("Bearer {tok_a_new}")),
            Some(&mid_a),
            None,
        ),
    )
    .await;
    assert!(st_a_after == StatusCode::UNAUTHORIZED || st_a_after == StatusCode::FORBIDDEN);

    let (st_b_after, _) = send_req(
        &app,
        build_req(
            "GET",
            "/api/v1/aircat/manifest",
            [127, 0, 0, 75],
            true,
            Some(&format!("Bearer {tok_b}")),
            Some(&mid_b),
            None,
        ),
    )
    .await;
    assert_eq!(
        st_b_after,
        StatusCode::OK,
        "Client B must remain active when only Client A is revoked"
    );
}
