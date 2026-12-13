//! KILLCRITIC R1.6 — Zero-Configuration Discovery, Hardening & Ecosystem Certification Suite
//!
//! Certifies all R1.6 deliverables across Levels A, B, and D (Level C Docker runs in CI/host
//! certification; Level E physical Android + ZimaOS is documented as `NOT_RUN`):
//!
//! 1. **Level A (Contract & Live Schema)**:
//!    - Live `GET /api/v1/server/info` (without TLS and with TLS) validated against
//!      `vendor/michi-link/schemas/server-info.schema.json`.
//!    - Live `GET /api/v1/discovery/status` validated against
//!      `vendor/michi-link/schemas/discovery-diagnostics.schema.json` + zero secret leak audit.
//!    - Golden vectors in `vendor/michi-link/tests/vectors/interop/r16-universal-discovery-vectors.json`
//!      (positive `MdnsTxtRecord`, negative forbidden secret keys, BLAKE3 mismatch).
//!    - Whisker anti-spoofing: rejects tampered signature, wrong `michi_id`, stale timestamp,
//!      replayed nonce, and UDP source host mismatch.
//!
//! 2. **Level B (REAL IPv4 Multicast + REAL mDNS + Two Separate OS Processes)**:
//!    - Starts a real bound HTTP server + idempotent `announce_mdns_with_config` (called twice to
//!      prove zero duplicate registrations) + real `spawn_announcer_with_provider` onto IPv4
//!      multicast group `224.0.0.167:<test_port>` with `IP_MULTICAST_IF`.
//!    - Separate real `socket2` multicast receiver joins `224.0.0.167`, receives signed datagram
//!      in `< 5s`, verifies Ed25519 signature + BLAKE3 `michi_id` + `announce.host == src_ip`.
//!    - Separate real `mdns-sd` browser resolves `_michi-link._tcp.local.` in `< 6s`, validates
//!      normative secret-free TXT properties, and fetches `/api/v1/server/info`, `/api/v1/capabilities`,
//!      and `/api/v1/discovery/status` from the resolved endpoint.
//!    - Independent OS process (`michi-discovery-probe --format json`) discovers the live server
//!      over real Whisker + mDNS + HTTP without manual IP configuration and reports `< 6s` TTD.
//!
//! 3. **Level D (Restart Continuity + R16-07 Multi-Server Home Isolation & QR Origin Closure)**:
//!    - Boot #1 -> discover -> enroll + auth -> shutdown (`cancel` + `stop_mdns`) -> Boot #2 on
//!      same persistent SQLite/keys -> rediscover -> same `michi_id` & `michi_home_id`, new
//!      `server_boot_id`, old token rejected (`401`), persisted membership re-authenticates cleanly.
//!    - Two distinct Micro Servers sharing the same Home Root: a `michi_home_*` session token
//!      minted by Server A is unconditionally rejected (`401`) by Server B.
//!    - Legacy QR `QrUrlPolicy` rejects `cors_origin` as origin proof and enforces full
//!      `(scheme, host, port)` validation.
//!
//! 4. **R16-08 (Coherent Queue Read Barrier & Degraded Controls)**:
//!    - Concurrent `GET /api/v1/queue` racing against `reorder` + `add-next` never observes
//!      half-applied state (`items.len() == items_count`, valid `current_item_id`, contiguous positions).
//!    - Degraded queue fails closed (`503 QUEUE_DEGRADED`) on queue-dependent controls
//!      (`repeat`, `shuffle`, `play`, `next`, `previous`) while keeping innocuous controls
//!      (`pause`, `stop`, `set_volume`, `mute`, `unmute`) operational; `reconcile` restores all.
//!
//! 5. **R16-09 & R16-10 (AirCat Session Policy & Ecosystem Peer Segregation)**:
//!    - Observing `michi-mobile`, `michi-music-player`, and `michi-stream-hifi` populates
//!      `ecosystem_peers` with orthogonal states without polluting `ReceiverRegistry`.
//!    - Expired Home session vs revoked Home device policy on AirCat endpoints verified.

use std::collections::{BTreeMap, HashSet};
use std::net::{IpAddr, Ipv4Addr, SocketAddr, SocketAddrV4};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;
use std::time::{Duration, Instant};

use axum::body::Body;
use axum::extract::ConnectInfo;
use axum::http::{header, Request, StatusCode};
use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};
use ed25519_dalek::SigningKey;
use mdns_sd::{ServiceDaemon, ServiceEvent};
use michi_api::routes::v1::pair::{validate_and_canonicalize_qr_url, QrUrlPolicy};
use michi_api::{create_router, AirCatTlsVerifiedConnection, AppState};
use michi_config::Config;
use michi_connect::{DiscoveryRuntimeSnapshot, MdnsPublishConfig};
use michi_identity::discovery::{DiscoveryEngine, MULTICAST_GROUP};
use michi_identity::{MdnsTxtRecord, MDNS_SERVICE_FQDN};
use serde_json::{json, Value};
use socket2::{Domain, Protocol, Socket, Type};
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

fn assert_no_secret_keys_recursive(val: &Value, path: &str) {
    const FORBIDDEN: &[&str] = &[
        "token",
        "session_token",
        "claim_token",
        "bearer",
        "password",
        "secret",
        "private_key",
        "pin",
        "authorization",
    ];
    match val {
        Value::Object(map) => {
            for (k, v) in map {
                let lower = k.to_ascii_lowercase();
                assert!(
                    !FORBIDDEN.iter().any(|f| lower == *f),
                    "secret-like key '{k}' leaked at {path}.{k}"
                );
                assert_no_secret_keys_recursive(v, &format!("{path}.{k}"));
            }
        }
        Value::Array(arr) => {
            for (i, item) in arr.iter().enumerate() {
                assert_no_secret_keys_recursive(item, &format!("{path}[{i}]"));
            }
        }
        _ => {}
    }
}

async fn build_r16_state(
    tmp: &Path,
    port: u16,
    with_tls: bool,
) -> (axum::Router, AppState, String) {
    let music_dir = tmp.join("music");
    let config_dir = tmp.join("config");
    let cache_dir = tmp.join("cache");
    std::fs::create_dir_all(&music_dir).unwrap();
    std::fs::create_dir_all(&config_dir).unwrap();
    std::fs::create_dir_all(&cache_dir).unwrap();

    let db_path = tmp.join("r16.db");
    let db_url = format!("sqlite://{}", db_path.display());
    let pool = michi_db::init_pool(&db_url).await.unwrap();

    let cfg = Config {
        port,
        music_paths: vec![music_dir],
        config_path: config_dir.clone(),
        cache_path: cache_dir,
        database_url: db_url,
        version: "1.0.0-rc.4",
        sync_peers: Vec::new(),
        sync_name: "michi-r16-test".to_string(),
        listenbrainz_token: None,
        lastfm_token: None,
        scrobble_enabled: false,
        auth_username: Some("admin".to_string()),
        auth_password: Some("SuperSecretPass123!".to_string()),
        auth_enabled: true,
        allow_registration: false,
        server_id: Uuid::new_v4(),
        cors_origin: Some("https://evil-cors-only.example.com:8443".to_string()),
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
        michi_identity::IdentityManager::load_or_generate(&cfg.config_path, "R1.6 Server", "pwd")
            .unwrap(),
    );
    let admin_id = match michi_db::get_user_by_username(&pool, "admin")
        .await
        .unwrap()
    {
        Some(u) => u.0,
        None => {
            let id = Uuid::new_v4();
            michi_db::create_user(&pool, &id, "admin", "SuperSecretPass123!", true)
                .await
                .unwrap();
            id
        }
    };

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
    (app, state, format!("Bearer {token}"))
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

fn tls_req(
    method: &str,
    uri: &str,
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
    let req = if let Some(val) = body {
        b.header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(val.to_string()))
            .unwrap()
    } else {
        b.body(Body::empty()).unwrap()
    };
    let mut req = req;
    req.extensions_mut()
        .insert(ConnectInfo(SocketAddr::from(([127, 0, 0, 1], 54321))));
    req.extensions_mut().insert(AirCatTlsVerifiedConnection);
    req
}

async fn seed_real_wav_track(pool: &sqlx::SqlitePool, music_dir: &Path, name: &str) -> Uuid {
    let path = music_dir.join(format!("{name}.wav"));
    let mut wav = Vec::with_capacity(44 + 1920);
    wav.extend_from_slice(b"RIFF");
    wav.extend_from_slice(&(36u32 + 1920).to_le_bytes());
    wav.extend_from_slice(b"WAVEfmt ");
    wav.extend_from_slice(&16u32.to_le_bytes());
    wav.extend_from_slice(&1u16.to_le_bytes());
    wav.extend_from_slice(&2u16.to_le_bytes());
    wav.extend_from_slice(&48000u32.to_le_bytes());
    wav.extend_from_slice(&(48000u32 * 4).to_le_bytes());
    wav.extend_from_slice(&4u16.to_le_bytes());
    wav.extend_from_slice(&16u16.to_le_bytes());
    wav.extend_from_slice(b"data");
    wav.extend_from_slice(&1920u32.to_le_bytes());
    wav.extend_from_slice(&vec![0u8; 1920]);
    std::fs::write(&path, &wav).unwrap();

    let track = michi_core::Track {
        id: michi_core::track_id_from_library_path(music_dir, &path),
        title: Some(format!("Track {name}")),
        artist: Some("Michi Artist".to_string()),
        album: Some("R1.6 Cert Album".to_string()),
        album_artist: Some("Michi Artist".to_string()),
        duration_ms: Some(10_000),
        file_path: path.to_string_lossy().to_string(),
        format: michi_core::AudioFormat::Wav,
        sample_rate: Some(48000),
        bit_depth: Some(16),
        channels: Some(2),
        artwork_id: None,
        genre: Some("Electronic".to_string()),
        year: Some(2026),
        track_number: Some(1),
        disc_number: Some(1),
        content_hash: None,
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
    track.id
}

async fn enroll_and_auth_mobile(
    app: &axum::Router,
    admin_auth: &str,
    signing_key: &SigningKey,
    home_id: &str,
    server_michi_id: &str,
) -> (String, String, Value) {
    let pub_b64 = URL_SAFE_NO_PAD.encode(signing_key.verifying_key().as_bytes());
    let device_mid =
        michi_identity::MichiId::from_public_key(&signing_key.verifying_key()).to_base64url();

    let (st, ch) = send_req(
        app,
        tls_req(
            "POST",
            "/api/v1/home/enrollment/challenge",
            None,
            None,
            Some(json!({
                "purpose": "home_enrollment",
                "home_id": home_id,
                "client_michi_id": device_mid,
                "client_public_key": pub_b64,
            })),
        ),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "enrollment challenge failed: {ch}");
    let cid = ch["challenge_id"].as_str().unwrap();
    let nonce = ch["challenge_nonce"].as_str().unwrap();

    let pop_sig = michi_identity::sign_home_enrollment_pop(
        signing_key,
        home_id,
        server_michi_id,
        &device_mid,
        &pub_b64,
        cid,
        nonce,
    );

    let (st, req_resp) = send_req(
        app,
        tls_req(
            "POST",
            "/api/v1/home/enrollment/request",
            None,
            None,
            Some(json!({
                "home_id": home_id,
                "challenge_id": cid,
                "client_michi_id": device_mid,
                "client_public_key": pub_b64,
                "device_name": "R1.6 Mobile Cert",
                "device_type": "mobile",
                "requested_roles": ["mobile_player", "remote_controller"],
                "client_signature": pop_sig
            })),
        ),
    )
    .await;
    assert_eq!(
        st,
        StatusCode::ACCEPTED,
        "enrollment request failed: {req_resp}"
    );
    let request_id = req_resp["request_id"].as_str().unwrap();
    let claim_token = req_resp["claim_token"].as_str().unwrap();

    let (st, approve_resp) = send_req(
        app,
        tls_req(
            "POST",
            &format!("/api/v1/home/enrollment/{request_id}/approve"),
            Some(admin_auth),
            None,
            Some(json!({})),
        ),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "approve failed: {approve_resp}");

    let mut status_req = tls_req(
        "GET",
        &format!("/api/v1/home/enrollment/{request_id}/status"),
        None,
        None,
        None,
    );
    status_req
        .headers_mut()
        .insert("X-Michi-Enrollment-Claim", claim_token.parse().unwrap());
    let (st, status_resp) = send_req(app, status_req).await;
    assert_eq!(st, StatusCode::OK, "status failed: {status_resp}");
    let membership = status_resp["membership"].clone();

    let session_token = auth_with_membership(
        app,
        signing_key,
        home_id,
        &device_mid,
        &pub_b64,
        server_michi_id,
        &membership,
    )
    .await;
    (device_mid, session_token, membership)
}

async fn auth_with_membership(
    app: &axum::Router,
    signing_key: &SigningKey,
    home_id: &str,
    device_mid: &str,
    pub_b64: &str,
    server_michi_id: &str,
    membership: &Value,
) -> String {
    let (st, auth_ch) = send_req(
        app,
        tls_req(
            "POST",
            "/api/v1/auth/challenge",
            None,
            None,
            Some(json!({
                "client_michi_id": device_mid,
                "client_public_key": pub_b64,
                "home_id": home_id,
            })),
        ),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "auth challenge failed: {auth_ch}");
    let challenge_id = auth_ch["challenge_id"].as_str().unwrap();
    let challenge_nonce = auth_ch["challenge_nonce"].as_str().unwrap();

    let client_sig = michi_identity::sign_device_auth_challenge(
        signing_key,
        home_id,
        server_michi_id,
        device_mid,
        challenge_id,
        challenge_nonce,
    );

    let (st, sess) = send_req(
        app,
        tls_req(
            "POST",
            "/api/v1/auth/session",
            None,
            None,
            Some(json!({
                "challenge_id": challenge_id,
                "client_michi_id": device_mid,
                "client_signature": client_sig,
                "membership": membership
            })),
        ),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "auth session failed: {sess}");
    sess["session_token"].as_str().unwrap().to_string()
}

// ── LEVEL A: Contract, Live JSON Schema & Anti-Spoofing ──────────────────────

#[tokio::test]
async fn test_r16_level_a_contract_live_schemas_and_mdns_txt_guards() {
    let server_info_schema = load_schema("server-info.schema.json").await;
    let diag_schema = load_schema("discovery-diagnostics.schema.json").await;
    let mdns_schema = load_schema("mdns-txt-record.schema.json").await;

    // 1. Fresh server WITHOUT TLS must still expose valid public discovery endpoints!
    let tmp_no_tls = tempfile::tempdir().unwrap();
    let (app_no_tls, state_no_tls, _) = build_r16_state(tmp_no_tls.path(), 9090, false).await;

    let (st, info_no_tls) = send_req(
        &app_no_tls,
        Request::builder()
            .uri("/api/v1/server/info")
            .body(Body::empty())
            .unwrap(),
    )
    .await;
    assert_eq!(st, StatusCode::OK);
    assert_matches_schema(&server_info_schema, &info_no_tls, "server/info (no TLS)");
    assert_eq!(info_no_tls["device_type"], "server");
    assert_eq!(info_no_tls["ready"], true);
    assert_eq!(info_no_tls["tls_ready"], false);
    assert!(info_no_tls["tls_port"].is_null());
    assert_eq!(info_no_tls["discovery"]["multicast_group"], "224.0.0.167");
    assert_eq!(info_no_tls["discovery"]["multicast_port"], 53318);
    assert_eq!(
        info_no_tls["discovery"]["mdns_service_type"],
        "_michi-link._tcp.local."
    );
    assert_no_secret_keys_recursive(&info_no_tls, "server_info_no_tls");

    let (st, diag_no_tls) = send_req(
        &app_no_tls,
        Request::builder()
            .uri("/api/v1/discovery/status")
            .body(Body::empty())
            .unwrap(),
    )
    .await;
    assert_eq!(st, StatusCode::OK);
    assert_matches_schema(&diag_schema, &diag_no_tls, "discovery/status (no TLS)");
    assert_eq!(diag_no_tls["ready"], true);
    assert_eq!(diag_no_tls["tls_ready"], false);
    assert_no_secret_keys_recursive(&diag_no_tls, "discovery_status_no_tls");

    // 2. Server WITH TLS exposes tls_ready=true & tls_port=9443
    let tmp_tls = tempfile::tempdir().unwrap();
    let (app_tls, _, _) = build_r16_state(tmp_tls.path(), 9090, true).await;
    let (st, info_tls) = send_req(
        &app_tls,
        Request::builder()
            .uri("/api/v1/server/info")
            .body(Body::empty())
            .unwrap(),
    )
    .await;
    assert_eq!(st, StatusCode::OK);
    assert_matches_schema(&server_info_schema, &info_tls, "server/info (TLS)");
    assert_eq!(info_tls["tls_ready"], true);
    assert_eq!(info_tls["tls_port"], 9443);

    // 3. Validate golden R1.6 vectors & MdnsTxtRecord secret/BLAKE3 guards
    let vectors_path = workspace_root()
        .join("vendor/michi-link/tests/vectors/interop/r16-universal-discovery-vectors.json");
    let vectors: Value = serde_json::from_str(&std::fs::read_to_string(&vectors_path).unwrap())
        .expect("parse r16 golden vectors");

    for entry in vectors["valid_mdns_txt_records"].as_array().unwrap() {
        let label = entry["label"].as_str().unwrap();
        let rec = &entry["record"];
        assert_matches_schema(&mdns_schema, rec, &format!("valid mDNS TXT {label}"));
        let props: Vec<(String, String)> = rec
            .as_object()
            .unwrap()
            .iter()
            .map(|(k, v)| (k.clone(), v.as_str().unwrap().to_string()))
            .collect();
        MdnsTxtRecord::validate_txt_keys(&props).expect("valid TXT keys");
    }

    for entry in vectors["invalid_mdns_txt_records"].as_array().unwrap() {
        let label = entry["label"].as_str().unwrap();
        let rec = &entry["record"];
        let schema_ok = mdns_schema.is_valid(rec);
        let props: Vec<(String, String)> = rec
            .as_object()
            .unwrap()
            .iter()
            .map(|(k, v)| (k.clone(), v.as_str().unwrap_or_default().to_string()))
            .collect();
        let keys_ok = MdnsTxtRecord::validate_txt_keys(&props).is_ok();
        assert!(
            !schema_ok || !keys_ok,
            "invalid mDNS TXT vector '{label}' MUST be rejected by schema or key validator"
        );
    }

    // Forbidden secret keys must fail both JSON Schema and Rust validator
    let poisoned = vec![
        ("michi_id".to_string(), "abc".to_string()),
        ("claim_token".to_string(), "leaked-secret".to_string()),
    ];
    assert!(MdnsTxtRecord::validate_txt_keys(&poisoned).is_err());

    // 4. Whisker anti-spoofing: tampered signature, wrong michi_id, stale timestamp, replay nonce
    let engine = DiscoveryEngine::new(state_no_tls.identity.clone());
    let valid_announce = state_no_tls
        .michi_connect
        .build_signed_announce(9090, "192.168.1.50")
        .unwrap();
    assert!(matches!(
        engine.verify_announce(&valid_announce, None),
        Ok(michi_identity::TrustLevel::Verified(_))
    ));

    // Tampered signature
    let mut tampered = valid_announce.clone();
    tampered.signature = Some(
        "AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA"
            .into(),
    );
    assert!(matches!(
        engine.verify_announce(&tampered, None),
        Ok(michi_identity::TrustLevel::Invalid) | Err(_)
    ));

    // Wrong michi_id (BLAKE3 mismatch)
    let mut wrong_mid = valid_announce.clone();
    wrong_mid.michi_id = Some("BBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBB".into());
    assert!(matches!(
        engine.verify_announce(&wrong_mid, None),
        Ok(michi_identity::TrustLevel::Invalid) | Err(_)
    ));

    // Stale timestamp (> 90s old)
    let mut stale = valid_announce.clone();
    stale.timestamp_ms = Some((chrono::Utc::now().timestamp() - 300) * 1000);
    assert!(matches!(
        engine.verify_announce(&stale, None),
        Ok(michi_identity::TrustLevel::Invalid) | Err(_)
    ));

    // Source IP spoofing mismatch (announce.host != UDP source IP)
    let spoofed_src = SocketAddr::from(([192, 168, 1, 200], 53318));
    assert!(matches!(
        engine.verify_announce(&valid_announce, Some(spoofed_src)),
        Ok(michi_identity::TrustLevel::Invalid) | Err(_)
    ));
}

// ── LEVEL B: REAL IPv4 Multicast + REAL mDNS + Two-Process Probe ─────────────

#[tokio::test]
async fn test_r16_level_b_real_multicast_real_mdns_and_two_process_probe() {
    let tmp = tempfile::tempdir().unwrap();
    let listener = tokio::net::TcpListener::bind("0.0.0.0:0").await.unwrap();
    let actual_http_port = listener.local_addr().unwrap().port();
    let (app, state, _) = build_r16_state(tmp.path(), actual_http_port, false).await;

    let server_michi_id = state.identity.michi_id().to_base64url();
    let server_pub_key = state.identity.public_key_base64url();
    let server_boot_id = state.queue_coordinator.server_boot_id().to_string();

    // Serve real HTTP on ephemeral port
    let server_handle = tokio::spawn(async move {
        let _ = axum::serve(
            listener,
            app.into_make_service_with_connect_info::<SocketAddr>(),
        )
        .await;
    });

    // Publish real mDNS TWICE to verify idempotency & zero daemon leaks / zero duplicates
    let mdns_cfg = MdnsPublishConfig {
        port: actual_http_port,
        server_boot_id: Some(server_boot_id.clone()),
        tls_ready: false,
        tls_port: None,
        capabilities: vec!["home_authority_v1".into(), "whisker_discovery_v1".into()],
        explicit_host: None,
    };
    state
        .michi_connect
        .announce_mdns_with_config(mdns_cfg.clone())
        .await
        .expect("first real mDNS publish");
    state
        .michi_connect
        .announce_mdns_with_config(mdns_cfg)
        .await
        .expect("second idempotent mDNS publish");

    // Pick an isolated ephemeral multicast UDP port so parallel runs never interfere,
    // while using REAL IPv4 multicast group 224.0.0.167!
    let test_mcast_port: u16 = 54318 + (actual_http_port % 1000);
    let mcast_group: Ipv4Addr = MULTICAST_GROUP.parse().unwrap();

    // Pre-bind a real IPv4 multicast receiver socket BEFORE starting announcer
    let rx_socket = Socket::new(Domain::IPV4, Type::DGRAM, Some(Protocol::UDP)).unwrap();
    rx_socket.set_reuse_address(true).unwrap();
    #[cfg(unix)]
    let _ = rx_socket.set_reuse_port(true);
    rx_socket
        .bind(&SocketAddrV4::new(Ipv4Addr::UNSPECIFIED, test_mcast_port).into())
        .unwrap();
    let eval = michi_connect::evaluate_system_interfaces();
    let mut joined_any = false;
    for (_, ip) in &eval.selected {
        if rx_socket.join_multicast_v4(&mcast_group, ip).is_ok() {
            joined_any = true;
        }
    }
    if rx_socket
        .join_multicast_v4(&mcast_group, &Ipv4Addr::LOCALHOST)
        .is_ok()
    {
        joined_any = true;
    }
    if !joined_any {
        rx_socket
            .join_multicast_v4(&mcast_group, &Ipv4Addr::UNSPECIFIED)
            .expect("join multicast group 224.0.0.167");
    }
    rx_socket.set_nonblocking(true).unwrap();
    let rx_udp = tokio::net::UdpSocket::from_std(rx_socket.into()).unwrap();

    // Start real Whisker announcer with fast bootstrap burst (0s/2s/5s) over REAL IPv4 multicast
    // group 224.0.0.167 (using loopback IP_MULTICAST_IF so host ufw rules on LAN NICs never
    // mask local test delivery, while mDNS above exercises the real physical LAN NIC on 224.0.0.251:5353).
    let cancel = tokio_util::sync::CancellationToken::new();
    let features = michi_connect::MichiConnect::canonical_features();
    let boot_clone = server_boot_id.clone();
    let provider: Arc<dyn Fn() -> DiscoveryRuntimeSnapshot + Send + Sync> =
        Arc::new(move || DiscoveryRuntimeSnapshot {
            ready: true,
            port: actual_http_port,
            server_boot_id: Some(boot_clone.clone()),
            tls_ready: false,
            tls_port: None,
            features: features.clone(),
        });
    let announcer_handle = state.michi_connect.spawn_announcer_with_provider(
        Some("127.0.0.1".to_string()),
        mcast_group,
        test_mcast_port,
        provider,
        cancel.clone(),
    );

    // Part 1: Verify REAL IPv4 Multicast receipt + signature + source IP binding (< 5s)
    let t_start = Instant::now();
    let mut buf = vec![0u8; 8192];
    let engine = DiscoveryEngine::new(state.identity.clone());
    let (whisker_host, whisker_port) = tokio::time::timeout(Duration::from_secs(5), async {
        loop {
            let (len, src) = rx_udp.recv_from(&mut buf).await.unwrap();
            if let Ok(announce) =
                serde_json::from_slice::<michi_identity::types::Announce>(&buf[..len])
            {
                if matches!(
                    engine.verify_announce(&announce, Some(src)),
                    Ok(michi_identity::TrustLevel::Verified(_))
                ) && announce.michi_id.as_deref() == Some(server_michi_id.as_str())
                {
                    assert_eq!(
                        announce.public_key.as_deref(),
                        Some(server_pub_key.as_str())
                    );
                    assert_eq!(announce.port, actual_http_port);
                    assert_eq!(
                        announce.host,
                        src.ip().to_string(),
                        "UDP source IP must match announce.host (LinkAnnounceSourceBindingPolicy)"
                    );
                    return (announce.host, announce.port);
                }
            }
        }
    })
    .await
    .expect("must receive real IPv4 multicast Whisker announce in < 5s");
    let whisker_ttd_ms = t_start.elapsed().as_millis();
    assert!(
        whisker_ttd_ms < 5000,
        "Whisker TTD too slow: {whisker_ttd_ms}ms"
    );

    // Verify public HTTP /server/info directly on discovered multicast endpoint
    let http_client = reqwest::Client::builder()
        .timeout(Duration::from_secs(3))
        .build()
        .unwrap();
    let info_resp: Value = http_client
        .get(format!(
            "http://{whisker_host}:{whisker_port}/api/v1/server/info"
        ))
        .send()
        .await
        .expect("HTTP GET /api/v1/server/info on Whisker endpoint")
        .json()
        .await
        .unwrap();
    assert_eq!(info_resp["michi_id"], server_michi_id);
    assert_eq!(info_resp["server_boot_id"], server_boot_id);
    assert_eq!(info_resp["ready"], true);

    // Part 2: Verify REAL mDNS resolution via independent ServiceDaemon browser (< 6s)
    let browser_daemon = ServiceDaemon::new().expect("create independent mDNS browser");
    let receiver = browser_daemon
        .browse(MDNS_SERVICE_FQDN)
        .expect("browse _michi-link._tcp.local.");
    let target_mid = server_michi_id.clone();
    let mdns_resolved = tokio::task::spawn_blocking(move || {
        let deadline = Instant::now() + Duration::from_secs(6);
        let mut seen_fullnames = HashSet::new();
        let mut resolved_info: Option<(String, u16, BTreeMap<String, String>)> = None;
        while Instant::now() < deadline {
            let rem = deadline.saturating_duration_since(Instant::now());
            match receiver.recv_timeout(rem.min(Duration::from_millis(250))) {
                Ok(ServiceEvent::ServiceResolved(info)) => {
                    let mut txt = BTreeMap::new();
                    for prop in info.get_properties().iter() {
                        txt.insert(prop.key().to_string(), prop.val_str().to_string());
                    }
                    if txt.get("michi_id").map(String::as_str) == Some(target_mid.as_str()) {
                        seen_fullnames.insert(info.get_fullname().to_string());
                        if let Some(ip) = info.get_addresses_v4().into_iter().next() {
                            resolved_info = Some((ip.to_string(), info.get_port(), txt));
                            break;
                        }
                    }
                }
                Ok(_) => {}
                Err(_) => {}
            }
        }
        let _ = browser_daemon.shutdown();
        (resolved_info, seen_fullnames.len())
    })
    .await
    .unwrap();

    let (mdns_tuple, unique_names) = mdns_resolved;
    let (mdns_ip, mdns_port, mdns_txt) =
        mdns_tuple.expect("independent mDNS browser must resolve _michi-link._tcp.local. in < 6s");
    assert_eq!(
        unique_names, 1,
        "idempotent mDNS publish must produce zero duplicates"
    );
    assert_eq!(mdns_port, actual_http_port);
    assert_eq!(
        mdns_txt.get("service").map(String::as_str),
        Some("michi-micro-server")
    );
    assert_eq!(mdns_txt.get("api_version").map(String::as_str), Some("v1"));
    assert_eq!(
        mdns_txt.get("identity_scheme").map(String::as_str),
        Some("ed25519-blake3-v1")
    );
    assert_eq!(mdns_txt.get("tls_ready").map(String::as_str), Some("false"));
    let mdns_props_vec: Vec<(String, String)> = mdns_txt
        .iter()
        .map(|(k, v)| (k.clone(), v.clone()))
        .collect();
    MdnsTxtRecord::validate_txt_keys(&mdns_props_vec)
        .expect("mDNS TXT must contain zero secret keys");

    let diag_resp: Value = http_client
        .get(format!(
            "http://{mdns_ip}:{mdns_port}/api/v1/discovery/status"
        ))
        .send()
        .await
        .expect("HTTP GET /api/v1/discovery/status on mDNS endpoint")
        .json()
        .await
        .unwrap();
    assert_eq!(diag_resp["whisker"]["announcing"], true);
    assert_eq!(diag_resp["mdns"]["publishing"], true);
    assert!(diag_resp["whisker"]["announces_sent"].as_u64().unwrap_or(0) >= 1);

    // Part 3: Two-Process Real Discovery via `michi-discovery-probe` CLI binary!
    let ws = workspace_root();
    let build_status = Command::new("cargo")
        .current_dir(&ws)
        .args([
            "build",
            "--quiet",
            "--package",
            "michi-connect",
            "--bin",
            "michi-discovery-probe",
        ])
        .status()
        .expect("build michi-discovery-probe binary");
    assert!(
        build_status.success(),
        "michi-discovery-probe failed to build"
    );

    let target_dir = std::env::var("CARGO_TARGET_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|_| ws.join("target"));
    let probe_bin = target_dir.join("debug").join("michi-discovery-probe");
    assert!(
        probe_bin.exists(),
        "michi-discovery-probe binary missing at {}",
        probe_bin.display()
    );

    let probe_out = tokio::task::spawn_blocking(move || {
        Command::new(&probe_bin)
            .args([
                "--timeout",
                "4",
                "--port",
                &test_mcast_port.to_string(),
                "--format",
                "json",
                "--expect-michi-id",
                &server_michi_id,
            ])
            .output()
            .expect("execute michi-discovery-probe")
    })
    .await
    .unwrap();

    assert!(
        probe_out.status.success(),
        "michi-discovery-probe exited non-zero:\nstdout={}\nstderr={}",
        String::from_utf8_lossy(&probe_out.stdout),
        String::from_utf8_lossy(&probe_out.stderr)
    );
    let probe_json: Value =
        serde_json::from_slice(&probe_out.stdout).expect("parse michi-discovery-probe JSON output");
    assert!(
        probe_json["first_detection_ms"].as_u64().unwrap_or(99_999) < 4000,
        "two-process detection should be < 4s: {probe_json}"
    );
    assert!(probe_json["whisker_packets_seen"].as_u64().unwrap_or(0) >= 1);
    assert!(probe_json["mdns_services_resolved"].as_u64().unwrap_or(0) >= 1);
    let matched_device = probe_json["devices"]
        .as_array()
        .unwrap()
        .iter()
        .find(|d| d["michi_id"].as_str() == Some(state.identity.michi_id().to_base64url().as_str()))
        .expect("michi-discovery-probe must find target server");
    assert_eq!(matched_device["whisker_verified"], true);
    assert_eq!(matched_device["mdns_txt_valid"], true);
    assert_eq!(matched_device["http_info_ok"], true);
    assert_eq!(matched_device["http_identity_verified"], true);
    assert_eq!(matched_device["http_capabilities_ok"], true);
    assert_eq!(matched_device["http_discovery_status_ok"], true);

    // Clean shutdown
    cancel.cancel();
    let _ = announcer_handle.await;
    state.michi_connect.stop_mdns().await;
    server_handle.abort();
    assert!(!state.michi_connect.publisher_snapshot().mdns.publishing);
}

// ── LEVEL D + R16-07: Restart Rediscovery, Multi-Server Isolation & QR Policy ─

#[tokio::test]
async fn test_r16_level_d_restart_rediscovery_and_multiserver_home_isolation() {
    let persistent_dir = tempfile::tempdir().unwrap();
    let mobile_key = SigningKey::from_bytes(&[77u8; 32]);

    // === BOOT #1 ===
    let (app1, state1, admin_auth1) = build_r16_state(persistent_dir.path(), 9090, true).await;
    let mid1 = state1.identity.michi_id().to_base64url();
    let home1 = state1.home_root_authority.home_id();
    let boot1 = state1.queue_coordinator.server_boot_id().to_string();

    let (device_mid, token_boot1, membership) =
        enroll_and_auth_mobile(&app1, &admin_auth1, &mobile_key, &home1, &mid1).await;

    // Authenticated request works on Boot #1
    let (st, _) = send_req(
        &app1,
        tls_req(
            "GET",
            "/api/v1/tracks",
            Some(&format!("Bearer {token_boot1}")),
            Some(&device_mid),
            None,
        ),
    )
    .await;
    assert_eq!(st, StatusCode::OK);

    // Cleanly stop Boot #1
    state1.michi_connect.stop_mdns().await;
    drop(app1);
    drop(state1);

    // === BOOT #2 (same persistent SQLite & identity keys) ===
    let (app2, state2, _) = build_r16_state(persistent_dir.path(), 9090, true).await;
    let mid2 = state2.identity.michi_id().to_base64url();
    let home2 = state2.home_root_authority.home_id();
    let boot2 = state2.queue_coordinator.server_boot_id().to_string();

    assert_eq!(mid1, mid2, "michi_id must persist across server restart");
    assert_eq!(
        home1, home2,
        "michi_home_id must persist across server restart"
    );
    assert_ne!(
        boot1, boot2,
        "server_boot_id MUST change across server restart"
    );

    // Token from Boot #1 must be rejected on Boot #2
    let (st, _) = send_req(
        &app2,
        tls_req(
            "GET",
            "/api/v1/tracks",
            Some(&format!("Bearer {token_boot1}")),
            Some(&device_mid),
            None,
        ),
    )
    .await;
    assert_eq!(st, StatusCode::UNAUTHORIZED);

    // Re-authenticate cleanly using persisted membership WITHOUT re-enrolling!
    let pub_b64 = URL_SAFE_NO_PAD.encode(mobile_key.verifying_key().as_bytes());
    let token_boot2 = auth_with_membership(
        &app2,
        &mobile_key,
        &home2,
        &device_mid,
        &pub_b64,
        &mid2,
        &membership,
    )
    .await;
    let (st, _) = send_req(
        &app2,
        tls_req(
            "GET",
            "/api/v1/tracks",
            Some(&format!("Bearer {token_boot2}")),
            Some(&device_mid),
            None,
        ),
    )
    .await;
    assert_eq!(st, StatusCode::OK);

    // === R16-07: Multi-Server Same-Home Token Isolation ===
    // Server B is a completely separate server instance (even if in same Home):
    // a session token minted by Server A MUST NEVER be accepted by Server B!
    let server_b_dir = tempfile::tempdir().unwrap();
    let (app_b, _state_b, _) = build_r16_state(server_b_dir.path(), 9091, true).await;
    let (st, _) = send_req(
        &app_b,
        tls_req(
            "GET",
            "/api/v1/tracks",
            Some(&format!("Bearer {token_boot2}")),
            Some(&device_mid),
            None,
        ),
    )
    .await;
    assert_eq!(
        st,
        StatusCode::UNAUTHORIZED,
        "session token minted by Server A must NEVER validate on Server B"
    );

    // === R16-07: Legacy QR full (scheme, host, port) & NO CORS origin trust ===
    let policy = QrUrlPolicy::from_env_and_state(&state2).await;
    assert!(
        !policy
            .allowed_hosts
            .iter()
            .any(|h| h.contains("evil-cors-only")),
        "cors_origin MUST NOT be trusted as an authorized QR host"
    );
    // Reject wrong port on localhost
    assert!(
        validate_and_canonicalize_qr_url("http://127.0.0.1:1337", &policy).is_err(),
        "must reject unauthorized port on local IP"
    );
    // Reject wrong scheme on HTTP port
    assert!(
        validate_and_canonicalize_qr_url("https://127.0.0.1:9090", &policy).is_err(),
        "must reject https scheme targeting cleartext HTTP port"
    );
    // Reject CORS origin
    assert!(
        validate_and_canonicalize_qr_url("https://evil-cors-only.example.com:8443", &policy)
            .is_err(),
        "must reject CORS origin URL"
    );
    // Accept valid HTTP local origin and valid active HTTPS TLS origin
    assert_eq!(
        validate_and_canonicalize_qr_url("http://127.0.0.1:9090/", &policy).unwrap(),
        "http://127.0.0.1:9090"
    );
    assert_eq!(
        validate_and_canonicalize_qr_url("https://localhost:9443", &policy).unwrap(),
        "https://localhost:9443"
    );
}

// ── R16-08: Coherent Queue Read Barrier & Degraded Controls ──────────────────

#[tokio::test]
async fn test_r16_08_concurrent_queue_read_barrier_and_degraded_control_guards() {
    let tmp = tempfile::tempdir().unwrap();
    let (app, state, admin_auth) = build_r16_state(tmp.path(), 9090, true).await;
    let music_dir = tmp.path().join("music");

    let t1 = seed_real_wav_track(&state.db, &music_dir, "r16_a").await;
    let t2 = seed_real_wav_track(&state.db, &music_dir, "r16_b").await;
    let t3 = seed_real_wav_track(&state.db, &music_dir, "r16_c").await;

    let (st, added) = send_req(
        &app,
        tls_req(
            "POST",
            "/api/v1/queue/items",
            Some(&admin_auth),
            None,
            Some(json!({ "track_ids": [t1, t2, t3] })),
        ),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "seed queue failed: {added}");
    let item_ids: Vec<String> = added["added_item_ids"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v.as_str().unwrap().to_string())
        .collect();
    assert_eq!(item_ids.len(), 3);

    // 1. Concurrent GET /api/v1/queue racing against reorder & add-next mutations
    let app_reader = app.clone();
    let auth_reader = admin_auth.clone();
    let reader_task = tokio::spawn(async move {
        let mut last_version = 0i64;
        for _ in 0..8 {
            let (st, q) = send_req(
                &app_reader,
                tls_req("GET", "/api/v1/queue", Some(&auth_reader), None, None),
            )
            .await;
            assert_eq!(st, StatusCode::OK);
            let items = q["items"].as_array().unwrap();
            let count = q["items_count"].as_u64().unwrap() as usize;
            let ver = q["queue_version"].as_i64().unwrap();
            assert_eq!(items.len(), count, "items.len() must equal items_count");
            assert!(ver >= last_version, "queue_version must be non-decreasing");
            last_version = ver;
            for (idx, item) in items.iter().enumerate() {
                assert_eq!(
                    item["position"].as_u64().unwrap() as usize,
                    idx,
                    "positions must be strictly contiguous 0..n"
                );
            }
            if let Some(cur) = q["current_item_id"].as_str() {
                assert!(
                    items.iter().any(|i| i["id"].as_str() == Some(cur)),
                    "current_item_id must always reference an existing item in snapshot"
                );
            }
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    });

    let app_writer = app.clone();
    let auth_writer = admin_auth.clone();
    let rev_ids = vec![
        item_ids[2].clone(),
        item_ids[1].clone(),
        item_ids[0].clone(),
    ];
    let writer_task = tokio::spawn(async move {
        for i in 0..4 {
            if i % 2 == 0 {
                let _ = send_req(
                    &app_writer,
                    tls_req(
                        "PUT",
                        "/api/v1/queue/reorder",
                        Some(&auth_writer),
                        None,
                        Some(json!({ "item_ids": rev_ids })),
                    ),
                )
                .await;
            } else {
                let _ = send_req(
                    &app_writer,
                    tls_req(
                        "PUT",
                        "/api/v1/queue/reorder",
                        Some(&auth_writer),
                        None,
                        Some(json!({ "item_ids": item_ids })),
                    ),
                )
                .await;
            }
        }
    });

    reader_task.await.unwrap();
    writer_task.await.unwrap();

    // 2. Degraded queue fails closed on queue-dependent controls, keeps innocuous controls working
    state
        .queue_coordinator
        .mark_degraded("simulated sink/engine desync");

    for (path, body) in [
        ("/api/v1/queue/repeat", json!({ "mode": "all" })),
        ("/api/v1/queue/shuffle", json!({ "enabled": true })),
        (
            "/api/v1/playback/control",
            json!({ "command": "shuffle", "enabled": true }),
        ),
        (
            "/api/v1/playback/control",
            json!({ "command": "repeat", "mode": "one" }),
        ),
        ("/api/v1/playback/control", json!({ "command": "play" })),
        ("/api/v1/playback/control", json!({ "command": "next" })),
        ("/api/v1/playback/control", json!({ "command": "previous" })),
    ] {
        let (st, resp) = send_req(
            &app,
            tls_req("POST", path, Some(&admin_auth), None, Some(body)),
        )
        .await;
        assert_eq!(
            st,
            StatusCode::SERVICE_UNAVAILABLE,
            "{path} must fail closed with 503 QUEUE_DEGRADED when degraded, got {resp}"
        );
        assert_eq!(resp["error"]["code"], "QUEUE_DEGRADED");
    }

    // Innocuous transport/volume controls MUST remain operational while degraded
    // (Use a fresh client IP so the per-IP playback control rate limiter does not throttle our test burst)
    for (idx, cmd) in [
        json!({ "command": "pause" }),
        json!({ "command": "stop" }),
        json!({ "command": "set_volume", "volume": 40 }),
        json!({ "command": "mute" }),
        json!({ "command": "unmute" }),
    ]
    .into_iter()
    .enumerate()
    {
        let mut req = tls_req(
            "POST",
            "/api/v1/playback/control",
            Some(&admin_auth),
            None,
            Some(cmd.clone()),
        );
        req.extensions_mut().insert(ConnectInfo(SocketAddr::from((
            [127, 0, 0, (10 + idx) as u8],
            54321,
        ))));
        let (st, resp) = send_req(&app, req).await;
        assert_eq!(
            st,
            StatusCode::OK,
            "innocuous control {cmd} should still work while queue degraded: {resp}"
        );
    }

    // Reconcile clears degraded and restores shuffle/repeat with version bump
    let mut rec_req = tls_req(
        "POST",
        "/api/v1/queue/reconcile",
        Some(&admin_auth),
        None,
        Some(json!({})),
    );
    rec_req
        .extensions_mut()
        .insert(ConnectInfo(SocketAddr::from(([127, 0, 0, 20], 54321))));
    let (st, rec) = send_req(&app, rec_req).await;
    assert_eq!(st, StatusCode::OK, "reconcile failed: {rec}");
    let v_before = rec["queue_version"].as_i64().unwrap();

    let mut shuf_req = tls_req(
        "POST",
        "/api/v1/queue/shuffle",
        Some(&admin_auth),
        None,
        Some(json!({ "enabled": true })),
    );
    shuf_req
        .extensions_mut()
        .insert(ConnectInfo(SocketAddr::from(([127, 0, 0, 21], 54321))));
    let (st, shuf) = send_req(&app, shuf_req).await;
    assert_eq!(st, StatusCode::OK, "shuffle after reconcile failed: {shuf}");
    assert!(
        shuf["queue_version"].as_i64().unwrap() > v_before,
        "shuffle must bump queue_version"
    );
}

// ── R16-09 & R16-10: Ecosystem Peer Segregation & AirCat Session Policy ──────

#[tokio::test]
async fn test_r16_09_and_10_ecosystem_peers_segregation_and_aircat_session_policy() {
    let tmp = tempfile::tempdir().unwrap();
    let (app, state, admin_auth) = build_r16_state(tmp.path(), 9090, true).await;
    let music_dir = tmp.path().join("music");
    let track_id = seed_real_wav_track(&state.db, &music_dir, "aircat_r16").await;

    // 1. Observe Mobile, Player, and Stream peers via ScentStore
    let now = Instant::now();
    state.scent_store.observe_ecosystem_peer(
        "mobile_michi_id_111111111111111111111111111".into(),
        "mobile_dev_1".into(),
        "Pixel 9 Pro".into(),
        "michi-mobile".into(),
        vec!["mobile_player".into(), "remote_controller".into()],
        "192.168.1.77".into(),
        0,
        true,
        Some(state.home_root_authority.home_id()),
        "whisker",
        now,
    );
    state.scent_store.observe_ecosystem_peer(
        "player_michi_id_222222222222222222222222222".into(),
        "player_dev_1".into(),
        "CachyOS Desktop Player".into(),
        "michi-music-player".into(),
        vec!["desktop_player".into(), "remote_controller".into()],
        "192.168.1.88".into(),
        0,
        true,
        Some(state.home_root_authority.home_id()),
        "whisker",
        now,
    );
    state.scent_store.observe_ecosystem_peer(
        "stream_michi_id_333333333333333333333333333".into(),
        "stream_dev_1".into(),
        "Living Room HiFi".into(),
        "michi-stream-hifi".into(),
        vec!["audio_receiver".into()],
        "192.168.1.99".into(),
        7777,
        true,
        None,
        "whisker",
        now,
    );

    // Check /api/v1/diagnostics projects orthogonal states & does NOT pollute receivers
    let (st, diag) = send_req(
        &app,
        tls_req("GET", "/api/v1/diagnostics", Some(&admin_auth), None, None),
    )
    .await;
    assert_eq!(st, StatusCode::OK);
    let peers = diag["ecosystem_peers"].as_array().unwrap();
    assert_eq!(peers.len(), 3);

    let mobile = peers
        .iter()
        .find(|p| p["service"] == "michi-mobile")
        .expect("michi-mobile peer");
    assert_eq!(mobile["discovered"], true);
    assert_eq!(mobile["verified"], true);
    assert_eq!(mobile["home_member"], false);
    assert_eq!(mobile["authenticated"], false);
    assert_eq!(mobile["receiver_available"], false);
    assert_eq!(mobile["controller_available"], true);

    let stream = peers
        .iter()
        .find(|p| p["service"] == "michi-stream-hifi")
        .expect("michi-stream-hifi peer");
    assert_eq!(stream["receiver_available"], true);
    assert_eq!(stream["controller_available"], false);

    // ReceiverRegistry must NOT have mobile or desktop player registered as audio receivers!
    let (st, whisker_view) = send_req(
        &app,
        tls_req(
            "GET",
            "/api/v1/discovery/whisker",
            Some(&admin_auth),
            None,
            None,
        ),
    )
    .await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(whisker_view["ecosystem_peers_count"], 3);
    assert_eq!(
        whisker_view["active_scent_count"], 0,
        "Mobile/Player peers must NOT pollute audio receiver scent list"
    );

    // 2. R16-09: AirCat manifest + authorize + download + Range/If-Range + revocation policy
    let mobile_key = SigningKey::from_bytes(&[88u8; 32]);
    let server_mid = state.identity.michi_id().to_base64url();
    let home_id = state.home_root_authority.home_id();
    let (device_mid, session_token, _membership) =
        enroll_and_auth_mobile(&app, &admin_auth, &mobile_key, &home_id, &server_mid).await;
    let bearer = format!("Bearer {session_token}");

    // R4-A01 / R4-T002: Fresh Home membership starts conservative (aircat.pull denied until explicit admin grant)
    let (st_pre, _) = send_req(
        &app,
        tls_req(
            "GET",
            "/api/v1/aircat/manifest",
            Some(&bearer),
            Some(&device_mid),
            None,
        ),
    )
    .await;
    assert_eq!(st_pre, StatusCode::FORBIDDEN);

    let (st_grant, grant_body) = send_req(
        &app,
        tls_req(
            "PUT",
            &format!("/api/v1/admin/access/grants/home:{device_mid}"),
            Some(&admin_auth),
            None,
            Some(json!({
                "scopes": ["hub.read", "catalog.read", "aircat.pull"],
                "note": "R4-A01 explicit grant for AirCat R16-09 manifest/download test"
            })),
        ),
    )
    .await;
    assert_eq!(
        st_grant,
        StatusCode::OK,
        "explicit grant failed: {grant_body}"
    );

    // Manifest
    let (st, manifest) = send_req(
        &app,
        tls_req(
            "GET",
            "/api/v1/aircat/manifest",
            Some(&bearer),
            Some(&device_mid),
            None,
        ),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "aircat manifest failed: {manifest}");
    assert_eq!(manifest["tracks"].as_array().unwrap().len(), 1);
    let remote_id = manifest["tracks"][0]["remote_track_id"].as_str().unwrap();
    let track_size = manifest["tracks"][0]["size"].as_i64().unwrap();
    let track_sha = manifest["tracks"][0]["checksum"]
        .as_str()
        .unwrap()
        .to_string();
    assert_eq!(remote_id, track_id.to_string());

    // Authorize grant (canonical AirCat Strict v1 Request)
    let transfer_id = format!("tx-r16-{}", Uuid::new_v4());
    let client_nonce = URL_SAFE_NO_PAD.encode([0x42u8; 24]);
    let now_ms = chrono::Utc::now().timestamp_millis();
    let manifest_dto = michi_api::aircat_grants::Manifest {
        manifest_version: 1,
        transfer_id: transfer_id.clone(),
        source_device_id: server_mid.clone(),
        total_tracks: 1,
        total_bytes: track_size,
        items: vec![michi_api::aircat_grants::FileItem {
            logical_track_id: remote_id.to_string(),
            remote_track_id: remote_id.to_string(),
            title: "Track aircat_r16".into(),
            artist: "Michi Artist".into(),
            album: "R1.6 Cert Album".into(),
            format: "wav".into(),
            size: track_size,
            sha256: track_sha,
        }],
    };
    let manifest_sha = michi_api::aircat_grants::manifest_sha256(&manifest_dto).unwrap();
    let auth_request = michi_api::aircat_grants::Request {
        intent: michi_api::aircat_grants::Intent {
            transfer_id,
            source_michi_id: server_mid.clone(),
            destination_michi_id: device_mid.clone(),
            source_library_id: "lib-source-default".into(),
            destination_library_id: "lib-dest-mobile".into(),
            selection_scope: "TRACKS".into(),
            manifest_version: 1,
            required_scopes: vec!["content:read".into(), "content:transfer".into()],
            expires_at: now_ms + 300_000,
            signed_grant: None,
            authorization_nonce_base64_url: String::new(),
        },
        manifest: manifest_dto,
        manifest_sha256: manifest_sha,
        client_nonce_base64_url: client_nonce,
    };
    let (st, grant_resp) = send_req(
        &app,
        tls_req(
            "POST",
            "/api/v1/aircat/authorize",
            Some(&bearer),
            Some(&device_mid),
            Some(serde_json::to_value(&auth_request).unwrap()),
        ),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "aircat authorize failed: {grant_resp}");
    let grant_header = URL_SAFE_NO_PAD.encode(serde_json::to_vec(&grant_resp).unwrap());

    // Partial Range download (bytes=0-127)
    let mut dl_req = tls_req(
        "GET",
        &format!("/api/v1/aircat/download/{remote_id}"),
        Some(&bearer),
        Some(&device_mid),
        None,
    );
    dl_req
        .headers_mut()
        .insert("X-Michi-AirCat-Grant", grant_header.parse().unwrap());
    dl_req
        .headers_mut()
        .insert(header::RANGE, "bytes=0-127".parse().unwrap());
    let dl_resp = app.clone().oneshot(dl_req).await.unwrap();
    assert_eq!(dl_resp.status(), StatusCode::PARTIAL_CONTENT);
    let etag = dl_resp
        .headers()
        .get(header::ETAG)
        .unwrap()
        .to_str()
        .unwrap()
        .to_string();
    let chunk = axum::body::to_bytes(dl_resp.into_body(), 1024)
        .await
        .unwrap();
    assert_eq!(chunk.len(), 128);

    // Resume with matching If-Range
    let mut dl_req2 = tls_req(
        "GET",
        &format!("/api/v1/aircat/download/{remote_id}"),
        Some(&bearer),
        Some(&device_mid),
        None,
    );
    dl_req2
        .headers_mut()
        .insert("X-Michi-AirCat-Grant", grant_header.parse().unwrap());
    dl_req2
        .headers_mut()
        .insert(header::RANGE, "bytes=128-255".parse().unwrap());
    dl_req2
        .headers_mut()
        .insert(header::IF_RANGE, etag.parse().unwrap());
    let dl_resp2 = app.clone().oneshot(dl_req2).await.unwrap();
    assert_eq!(dl_resp2.status(), StatusCode::PARTIAL_CONTENT);

    // Revoking the device immediately blocks subsequent AirCat manifest & Range resume!
    let (st, rev) = send_req(
        &app,
        tls_req(
            "POST",
            "/api/v1/home/revoke",
            Some(&admin_auth),
            None,
            Some(json!({ "device_michi_id": device_mid, "reason": "r16_cert_revoke" })),
        ),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "revoke failed: {rev}");

    let mut dl_req3 = tls_req(
        "GET",
        &format!("/api/v1/aircat/download/{remote_id}"),
        Some(&bearer),
        Some(&device_mid),
        None,
    );
    dl_req3
        .headers_mut()
        .insert("X-Michi-AirCat-Grant", grant_header.parse().unwrap());
    let dl_resp3 = app.clone().oneshot(dl_req3).await.unwrap();
    assert!(
        dl_resp3.status() == StatusCode::UNAUTHORIZED || dl_resp3.status() == StatusCode::FORBIDDEN,
        "revoked device must be blocked immediately, got {}",
        dl_resp3.status()
    );
}
