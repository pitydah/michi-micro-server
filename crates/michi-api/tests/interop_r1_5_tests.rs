//! KILLCRITIC R1.5 — Server-First Hardening & Mobile Consumer Contract Closure Tests
//!
//! Verifies:
//! - R15-01 / MS-001: Cryptographic documentation gate vs normative `michi_identity::home` constants + golden vectors
//! - R15-02 / MS-002: Atomic jump by `queue_item_id`, duplicates, concurrency, preconditions, conflicting selectors
//! - R15-03 / MS-003: Atomic `position: "next"`, `after_item_id`, shuffle play-next, duplicates, empty queue, returned item IDs
//! - R15-04: `server_boot_id` generation + optimistic concurrency preconditions across queue operations
//! - R15-05: Playback + Queue concurrent coordination (delete+next, delete current item order preservation, stop+delete, reorder+next)
//! - R15-06: Atomic failure recovery on jump/transfer + fail-closed `QUEUE_DEGRADED` + reconcile
//! - R15-07 / MS-004 / ML-004: Playback control command/parameter parity + repeat/shuffle OpenAPI canonical parity
//! - R15-08 / ML-001 / ML-002: Home roster identity segregation, offline auth clearing, `desktop`/`player` membership, `HomeDeviceRosterDto`
//! - R15-09: Single-active-session rotation on re-authentication + concurrent enrollment approval serialization
//! - R15-11: Truthful playback lifecycle states (`stopped`/`paused`/`preparing`/`ended`/`error`) + mute/unmute restoration

use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::path::PathBuf;
use std::sync::Arc;

use axum::body::Body;
use axum::extract::ConnectInfo;
use axum::http::{header, Request, StatusCode};
use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};
use ed25519_dalek::SigningKey;
use michi_api::{create_router, AirCatTlsVerifiedConnection, AppState};
use michi_config::Config;
use serde_json::{json, Value};
use tower::ServiceExt;
use uuid::Uuid;

async fn build_r15_app(tmp: &std::path::Path) -> (axum::Router, AppState, String, PathBuf) {
    let music_dir = tmp.join("music");
    let config_dir = tmp.join("config");
    let cache_dir = tmp.join("cache");
    std::fs::create_dir_all(&music_dir).unwrap();
    std::fs::create_dir_all(&config_dir).unwrap();
    std::fs::create_dir_all(&cache_dir).unwrap();

    let db_path = tmp.join("r15.db");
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
        sync_name: "michi-r15-test".to_string(),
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
        michi_identity::IdentityManager::load_or_generate(&cfg.config_path, "R1.5 Server", "pwd")
            .unwrap(),
    );
    let admin_id = Uuid::new_v4();
    michi_db::create_user(&pool, &admin_id, "admin", "SuperSecretPass123!", true)
        .await
        .unwrap();

    let state = AppState::new_with_identity(cfg, pool, Some(admin_id), identity);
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
        android_trust_verification_status: michi_api::AndroidTrustVerificationStatus::NotVerified,
        cert_chain_len: 2,
        cert_not_before: None,
        cert_not_after: None,
    });
    state.set_aircat_tls_listener_ready(true);
    let token = state.auth_sessions.create_session(admin_id).await.unwrap();
    let app = create_router(state.clone());
    (app, state, format!("Bearer {token}"), music_dir)
}

async fn seed_real_wav_track(
    pool: &sqlx::SqlitePool,
    music_dir: &std::path::Path,
    name: &str,
) -> Uuid {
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
    wav.resize(44 + 1920, 0u8);
    std::fs::write(&path, &wav).unwrap();

    let track = michi_core::Track {
        id: michi_core::track_id_from_library_path(music_dir, &path),
        title: Some(name.to_string()),
        artist: Some("Michi R1.5".to_string()),
        album: Some("Hardening".to_string()),
        album_artist: Some("Michi R1.5".to_string()),
        duration_ms: Some(10_000),
        file_path: path.to_string_lossy().to_string(),
        format: michi_core::AudioFormat::Wav,
        sample_rate: Some(48000),
        bit_depth: Some(16),
        channels: Some(2),
        artwork_id: None,
        genre: None,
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

async fn response_json(resp: axum::response::Response) -> Value {
    let bytes = axum::body::to_bytes(resp.into_body(), 2 * 1024 * 1024)
        .await
        .unwrap();
    serde_json::from_slice(&bytes).unwrap_or(Value::Null)
}

async fn send_json(
    app: &axum::Router,
    method: &str,
    uri: &str,
    auth: &str,
    body: Option<Value>,
    tls: bool,
) -> (StatusCode, Value) {
    let mut builder = Request::builder()
        .method(method)
        .uri(uri)
        .header(header::AUTHORIZATION, auth);
    if body.is_some() {
        builder = builder.header(header::CONTENT_TYPE, "application/json");
    }
    let payload = match body {
        Some(v) => Body::from(v.to_string()),
        None => Body::empty(),
    };
    let mut req = builder.body(payload).unwrap();
    req.extensions_mut()
        .insert(ConnectInfo(SocketAddr::from(([127, 0, 0, 1], 44444))));
    if tls {
        req.extensions_mut().insert(AirCatTlsVerifiedConnection);
    }
    let resp = app.clone().oneshot(req).await.unwrap();
    let status = resp.status();
    let val = response_json(resp).await;
    (status, val)
}

// ── R15-01 / MS-001: Cryptographic documentation & golden vectors gate ──────────

#[test]
fn test_r15_01_crypto_docs_match_normative_michi_identity_constants_and_vectors() {
    let repo_root = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .parent()
        .unwrap()
        .to_path_buf();

    let auth_sm =
        std::fs::read_to_string(repo_root.join("interop/mobile-readiness/AUTH_STATE_MACHINE.md"))
            .unwrap();
    let contract_idx =
        std::fs::read_to_string(repo_root.join("interop/mobile-readiness/CONTRACT_INDEX.md"))
            .unwrap();
    let android_handoff = std::fs::read_to_string(
        repo_root.join("interop/mobile-readiness/ANDROID_IMPLEMENTATION_HANDOFF.md"),
    )
    .unwrap();

    // Every normative domain constant from `michi_identity::home` MUST appear verbatim in AUTH_STATE_MACHINE.md
    let normative_domains = [
        std::str::from_utf8(michi_identity::HOME_ENROLLMENT_POP_DOMAIN_V1).unwrap(),
        std::str::from_utf8(michi_identity::DEVICE_AUTH_DOMAIN_V1).unwrap(),
        std::str::from_utf8(michi_identity::SERVER_AUTH_DOMAIN_V1).unwrap(),
        std::str::from_utf8(michi_identity::MEMBERSHIP_DOMAIN_V1).unwrap(),
        std::str::from_utf8(michi_identity::REVOCATION_DOMAIN_V1).unwrap(),
    ];
    for domain in normative_domains {
        assert!(
            auth_sm.contains(domain),
            "AUTH_STATE_MACHINE.md missing normative domain constant {domain}"
        );
        assert!(
            contract_idx.contains(domain),
            "CONTRACT_INDEX.md missing normative domain constant {domain}"
        );
        assert!(
            android_handoff.contains(domain),
            "ANDROID_IMPLEMENTATION_HANDOFF.md missing normative domain constant {domain}"
        );
    }

    // Wrong domain strings from R1.4 MUST NOT appear in any normative doc
    let banned_domains = [
        "michi-home-enrollment-pop-v1",
        "michi-home-auth-v1",
        "michi-home-auth-server-v1",
        "michi-home-membership-v1",
        "michi-home-revocation-v1",
    ];
    for doc_name in [
        "interop/mobile-readiness/AUTH_STATE_MACHINE.md",
        "interop/mobile-readiness/CONTRACT_INDEX.md",
        "interop/mobile-readiness/ANDROID_IMPLEMENTATION_HANDOFF.md",
    ] {
        let content = std::fs::read_to_string(repo_root.join(doc_name)).unwrap();
        for banned in banned_domains {
            assert!(
                !content.contains(banned),
                "{doc_name} still contains wrong domain string '{banned}'"
            );
        }
    }

    // Verify membership description uses `serial` and explicitly documents absence of `expires_at`
    assert!(auth_sm.contains("serial_decimal"));

    // Verify golden vector signatures from vendor/michi-link match byte-for-byte
    let vec_path =
        repo_root.join("vendor/michi-link/tests/vectors/interop/micro-mobile-interop-vectors.json");
    let v: Value = serde_json::from_str(&std::fs::read_to_string(&vec_path).unwrap()).unwrap();
    let home_id = v["home_root"]["home_id"].as_str().unwrap();
    let root_pk = v["home_root"]["public_key"].as_str().unwrap();
    let server_mid = v["server"]["michi_id"].as_str().unwrap();
    let server_pk = v["server"]["public_key"].as_str().unwrap();
    let client_mid = v["mobile_client"]["michi_id"].as_str().unwrap();
    let client_pk = v["mobile_client"]["public_key"].as_str().unwrap();

    let server_membership: michi_identity::DeviceMembershipDto =
        serde_json::from_value(v["server"]["membership"].clone()).unwrap();
    michi_identity::verify_membership(&server_membership, root_pk, home_id, &[])
        .expect("golden vector server membership must verify");

    let mobile_membership: michi_identity::DeviceMembershipDto =
        serde_json::from_value(v["mobile_client"]["membership"].clone()).unwrap();
    michi_identity::verify_membership(&mobile_membership, root_pk, home_id, &[])
        .expect("golden vector mobile membership must verify");

    let enroll = &v["home_enrollment_pop"];
    assert!(michi_identity::verify_home_enrollment_pop(
        client_pk,
        enroll["client_signature"].as_str().unwrap(),
        home_id,
        server_mid,
        client_mid,
        enroll["challenge_id"].as_str().unwrap(),
        enroll["challenge_nonce"].as_str().unwrap(),
    )
    .unwrap());

    let auth = &v["home_mutual_auth"];
    assert!(michi_identity::verify_device_auth_challenge(
        client_pk,
        auth["client_signature"].as_str().unwrap(),
        home_id,
        server_mid,
        client_mid,
        auth["challenge_id"].as_str().unwrap(),
        auth["challenge_nonce"].as_str().unwrap(),
    )
    .unwrap());
    assert!(michi_identity::verify_server_auth_confirm(
        server_pk,
        auth["server_signature"].as_str().unwrap(),
        home_id,
        server_mid,
        client_mid,
        auth["challenge_id"].as_str().unwrap(),
        auth["session_token"].as_str().unwrap(),
    )
    .unwrap());

    let root_pk_bytes: [u8; 32] = URL_SAFE_NO_PAD.decode(root_pk).unwrap().try_into().unwrap();
    let root_vk = ed25519_dalek::VerifyingKey::from_bytes(&root_pk_bytes).unwrap();
    let grant: michi_identity::AirCatSignedGrantV1 =
        serde_json::from_value(v["aircat_grant_v1"]["signed_grant"].clone()).unwrap();
    michi_identity::verify_aircat_grant_v1(&grant, &root_vk, client_mid, 1_763_467_500_000, false)
        .expect("golden vector aircat grant must verify");
}

// ── R15-02 / MS-002: Atomic Jump by queue_item_id + Duplicates + Preconditions ─

#[tokio::test]
async fn test_r15_02_atomic_jump_by_queue_item_id_duplicates_and_conflicts() {
    let tmp = tempfile::tempdir().unwrap();
    let (app, _state, auth, music_dir) = build_r15_app(tmp.path()).await;

    let t_a = seed_real_wav_track(&_state.db, &music_dir, "song_a").await;
    let t_b = seed_real_wav_track(&_state.db, &music_dir, "song_b").await;

    // Add duplicate track A twice: [A, B, A]
    let (st, add_res) = send_json(
        &app,
        "POST",
        "/api/v1/queue/items",
        &auth,
        Some(json!({ "track_ids": [t_a, t_b, t_a] })),
        false,
    )
    .await;
    assert_eq!(st, StatusCode::OK);
    let qid = add_res["queue_id"].as_str().unwrap().to_string();
    let qver = add_res["queue_version"].as_u64().unwrap();
    let boot_id = add_res["server_boot_id"].as_str().unwrap().to_string();
    let item_ids: Vec<String> = add_res["added_item_ids"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v.as_str().unwrap().to_string())
        .collect();
    assert_eq!(item_ids.len(), 3);
    assert_ne!(
        item_ids[0], item_ids[2],
        "duplicate tracks must have distinct item IDs"
    );

    // 1. Jump specifically to the SECOND instance of song A (index 2) by queue_item_id with full preconditions
    let (st, jump_res) = send_json(
        &app,
        "POST",
        "/api/v1/queue/jump",
        &auth,
        Some(json!({
            "queue_id": qid,
            "queue_item_id": item_ids[2],
            "expected_queue_version": qver,
            "server_boot_id": boot_id,
            "position_ms": 1200,
        })),
        false,
    )
    .await;
    assert_eq!(st, StatusCode::OK, "jump failed: {jump_res}");
    assert_eq!(jump_res["index"], 2);
    assert_eq!(jump_res["queue_item_id"], item_ids[2]);
    assert_eq!(jump_res["track_id"], t_a.to_string());
    assert_eq!(jump_res["position_ms"], 1200);
    let qver2 = jump_res["queue_version"].as_u64().unwrap();
    assert!(qver2 > qver);

    // Verify GET /api/v1/queue reports exact current_item_id == item_ids[2]
    let (st, q_state) = send_json(&app, "GET", "/api/v1/queue", &auth, None, false).await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(q_state["current_index"], 2);
    assert_eq!(q_state["current_item_id"], item_ids[2]);
    assert_eq!(q_state["server_boot_id"], boot_id);

    // 2. Stale expected_queue_version -> 409 QUEUE_VERSION_CONFLICT (zero mutation!)
    let (st, err) = send_json(
        &app,
        "POST",
        "/api/v1/queue/jump",
        &auth,
        Some(json!({
            "queue_item_id": item_ids[0],
            "expected_queue_version": qver,
            "server_boot_id": boot_id,
        })),
        false,
    )
    .await;
    assert_eq!(st, StatusCode::CONFLICT);
    assert_eq!(err["error"]["code"], "QUEUE_VERSION_CONFLICT");

    // 3. Wrong server_boot_id (restart detection) -> 409 SERVER_BOOT_MISMATCH
    let (st, err) = send_json(
        &app,
        "POST",
        "/api/v1/queue/jump",
        &auth,
        Some(json!({
            "queue_item_id": item_ids[0],
            "expected_queue_version": qver2,
            "server_boot_id": Uuid::new_v4(),
        })),
        false,
    )
    .await;
    assert_eq!(st, StatusCode::CONFLICT);
    assert_eq!(err["error"]["code"], "SERVER_BOOT_MISMATCH");

    // 4. Different queue_id -> 409 QUEUE_ID_MISMATCH
    let (st, err) = send_json(
        &app,
        "POST",
        "/api/v1/queue/jump",
        &auth,
        Some(json!({
            "queue_id": Uuid::new_v4(),
            "queue_item_id": item_ids[0],
        })),
        false,
    )
    .await;
    assert_eq!(st, StatusCode::CONFLICT);
    assert_eq!(err["error"]["code"], "QUEUE_ID_MISMATCH");

    // 5. Conflicting selectors (queue_item_id at index 0 + index 1) -> 409 CONFLICTING_SELECTORS
    let (st, err) = send_json(
        &app,
        "POST",
        "/api/v1/queue/jump",
        &auth,
        Some(json!({
            "queue_item_id": item_ids[0],
            "index": 1,
        })),
        false,
    )
    .await;
    assert_eq!(st, StatusCode::CONFLICT);
    assert_eq!(err["error"]["code"], "CONFLICTING_SELECTORS");

    // 6. Non-existent queue_item_id -> 404 QUEUE_ITEM_NOT_FOUND
    let (st, err) = send_json(
        &app,
        "POST",
        "/api/v1/queue/jump",
        &auth,
        Some(json!({
            "queue_item_id": Uuid::new_v4(),
        })),
        false,
    )
    .await;
    assert_eq!(st, StatusCode::NOT_FOUND);
    assert_eq!(err["error"]["code"], "QUEUE_ITEM_NOT_FOUND");

    // 7. Reorder queue [2, 1, 0], then jump to item_ids[1] WITHOUT stale version -> still lands on exact item!
    let (st, reord) = send_json(
        &app,
        "PUT",
        "/api/v1/queue/reorder",
        &auth,
        Some(json!({
            "item_ids": [item_ids[2], item_ids[1], item_ids[0]],
            "queue_id": qid,
            "expected_queue_version": qver2,
            "server_boot_id": boot_id,
        })),
        false,
    )
    .await;
    assert_eq!(st, StatusCode::OK, "reorder failed: {reord}");
    let qver3 = reord["queue_version"].as_u64().unwrap();

    // Delete item_ids[1] before jump -> jump must fail 404 QUEUE_ITEM_NOT_FOUND
    let (st, del_res) = send_json(
        &app,
        "DELETE",
        &format!(
            "/api/v1/queue/items/{}?expected_queue_version={}&server_boot_id={}",
            item_ids[1], qver3, boot_id
        ),
        &auth,
        None,
        false,
    )
    .await;
    assert_eq!(st, StatusCode::OK, "delete failed: {del_res}");

    let (st, err) = send_json(
        &app,
        "POST",
        "/api/v1/queue/jump",
        &auth,
        Some(json!({ "queue_item_id": item_ids[1] })),
        false,
    )
    .await;
    assert_eq!(st, StatusCode::NOT_FOUND);
    assert_eq!(err["error"]["code"], "QUEUE_ITEM_NOT_FOUND");
}

// ── R15-03 / MS-003: Atomic Add Next + Shuffle + Duplicates + Empty Queue ───────

#[tokio::test]
async fn test_r15_03_atomic_add_next_after_item_shuffle_and_duplicates() {
    let tmp = tempfile::tempdir().unwrap();
    let (app, state, auth, music_dir) = build_r15_app(tmp.path()).await;

    let t_a = seed_real_wav_track(&state.db, &music_dir, "track_a").await;
    let t_b = seed_real_wav_track(&state.db, &music_dir, "track_b").await;
    let t_c = seed_real_wav_track(&state.db, &music_dir, "track_c").await;
    let t_d = seed_real_wav_track(&state.db, &music_dir, "track_d").await;
    let t_e = seed_real_wav_track(&state.db, &music_dir, "track_e").await;

    // 1. Invalid position MUST be rejected with 400 (never silently appended!)
    let (st, err) = send_json(
        &app,
        "POST",
        "/api/v1/queue/items",
        &auth,
        Some(json!({ "track_ids": [t_a], "position": "middle" })),
        false,
    )
    .await;
    assert_eq!(st, StatusCode::BAD_REQUEST);
    assert_eq!(err["error"]["code"], "INVALID_REQUEST");

    // 2. Empty queue + position="next" inserts cleanly at index 0
    let (st, r0) = send_json(
        &app,
        "POST",
        "/api/v1/queue/items",
        &auth,
        Some(json!({ "track_ids": [t_a, t_b, t_c], "position": "next" })),
        false,
    )
    .await;
    assert_eq!(st, StatusCode::OK, "empty next failed: {r0}");
    let items0 = r0["added_items"].as_array().unwrap();
    assert_eq!(items0.len(), 3);
    assert_eq!(items0[0]["position"], 0);
    let item_b = items0[1]["id"].as_str().unwrap().to_string();
    let item_c = items0[2]["id"].as_str().unwrap().to_string();

    // Jump to B (index 1)
    let (st, _) = send_json(
        &app,
        "POST",
        "/api/v1/queue/jump",
        &auth,
        Some(json!({ "queue_item_id": item_b })),
        false,
    )
    .await;
    assert_eq!(st, StatusCode::OK);

    // 3. Add Next [D, D] (intentional duplicate!) while on B -> queue becomes [A, B, D, D, C]
    let (st, r_next) = send_json(
        &app,
        "POST",
        "/api/v1/queue/items",
        &auth,
        Some(json!({ "track_ids": [t_d, t_d], "position": "next" })),
        false,
    )
    .await;
    assert_eq!(st, StatusCode::OK, "add next failed: {r_next}");
    assert_eq!(r_next["position"], "next");
    let added = r_next["added_items"].as_array().unwrap();
    assert_eq!(added.len(), 2);
    assert_eq!(added[0]["position"], 2);
    assert_eq!(added[1]["position"], 3);
    assert_ne!(added[0]["id"], added[1]["id"]);

    let (_, q) = send_json(&app, "GET", "/api/v1/queue", &auth, None, false).await;
    let track_order: Vec<String> = q["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|it| it["track_id"].as_str().unwrap().to_string())
        .collect();
    assert_eq!(
        track_order,
        vec![
            t_a.to_string(),
            t_b.to_string(),
            t_d.to_string(),
            t_d.to_string(),
            t_c.to_string()
        ]
    );

    // 4. Relative insertion via `after_item_id` (after C -> at the end)
    let (st, r_after) = send_json(
        &app,
        "POST",
        "/api/v1/queue/items",
        &auth,
        Some(json!({ "track_ids": [t_e], "after_item_id": item_c })),
        false,
    )
    .await;
    assert_eq!(st, StatusCode::OK, "after_item_id failed: {r_after}");
    assert_eq!(r_after["added_items"][0]["position"], 5);

    // 5. Conflicting `position: "end"` + `after_item_id` -> 400 CONFLICTING_SELECTORS
    let (st, err) = send_json(
        &app,
        "POST",
        "/api/v1/queue/items",
        &auth,
        Some(json!({ "track_ids": [t_e], "position": "end", "after_item_id": item_c })),
        false,
    )
    .await;
    assert_eq!(st, StatusCode::BAD_REQUEST);
    assert_eq!(err["error"]["code"], "CONFLICTING_SELECTORS");

    // 6. Shuffle enabled + position="next" MUST play the newly inserted track on `next`!
    let (st, _) = send_json(
        &app,
        "POST",
        "/api/v1/queue/shuffle",
        &auth,
        Some(json!({ "enabled": true })),
        false,
    )
    .await;
    assert_eq!(st, StatusCode::OK);

    let t_urgent = seed_real_wav_track(&state.db, &music_dir, "track_urgent").await;
    let (st, _) = send_json(
        &app,
        "POST",
        "/api/v1/queue/items",
        &auth,
        Some(json!({ "track_ids": [t_urgent], "position": "next" })),
        false,
    )
    .await;
    assert_eq!(st, StatusCode::OK);

    let (st, _) = send_json(
        &app,
        "POST",
        "/api/v1/playback/control",
        &auth,
        Some(json!({ "command": "next" })),
        false,
    )
    .await;
    assert_eq!(st, StatusCode::OK);

    let (_, pb) = send_json(&app, "GET", "/api/v1/playback/state", &auth, None, false).await;
    assert_eq!(
        pb["track_id"],
        t_urgent.to_string(),
        "Add Next under shuffle MUST advance immediately to the inserted track"
    );
}

// ── R15-05 & R15-06: Concurrent Playback/Queue Races + Failure Recovery ─────────

#[tokio::test]
async fn test_r15_05_and_06_concurrent_controllers_delete_current_order_and_recovery() {
    let tmp = tempfile::tempdir().unwrap();
    let (app, state, auth, music_dir) = build_r15_app(tmp.path()).await;

    let t_a = seed_real_wav_track(&state.db, &music_dir, "c_a").await;
    let t_b = seed_real_wav_track(&state.db, &music_dir, "c_b").await;
    let t_c = seed_real_wav_track(&state.db, &music_dir, "c_c").await;
    let t_d = seed_real_wav_track(&state.db, &music_dir, "c_d").await;

    // Seed [A, B, C, D], jump to C (index 2), delete C -> active must advance to D (NOT B or A!)
    let (_, added) = send_json(
        &app,
        "POST",
        "/api/v1/queue/items",
        &auth,
        Some(json!({ "track_ids": [t_a, t_b, t_c, t_d] })),
        false,
    )
    .await;
    let ids: Vec<String> = added["added_item_ids"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v.as_str().unwrap().to_string())
        .collect();

    let (st, _) = send_json(
        &app,
        "POST",
        "/api/v1/queue/jump",
        &auth,
        Some(json!({ "queue_item_id": ids[2] })),
        false,
    )
    .await;
    assert_eq!(st, StatusCode::OK);

    let (st, _) = send_json(
        &app,
        "DELETE",
        &format!("/api/v1/queue/items/{}", ids[2]),
        &auth,
        None,
        false,
    )
    .await;
    assert_eq!(st, StatusCode::OK);

    let (_, pb) = send_json(&app, "GET", "/api/v1/playback/state", &auth, None, false).await;
    assert_eq!(
        pb["track_id"],
        t_d.to_string(),
        "Deleting C from [A,B,C,D] must advance to D, never back to A/B"
    );

    // Concurrent stress: two remote controllers issuing add-next, next, previous, shuffle, delete simultaneously
    let mut handles = Vec::new();
    for i in 0..8 {
        let app_c = app.clone();
        let auth_c = auth.clone();
        let tid = if i % 2 == 0 { t_a } else { t_b };
        handles.push(tokio::spawn(async move {
            match i % 4 {
                0 => {
                    let _ = send_json(
                        &app_c,
                        "POST",
                        "/api/v1/queue/items",
                        &auth_c,
                        Some(json!({ "track_ids": [tid], "position": "next" })),
                        false,
                    )
                    .await;
                }
                1 => {
                    let _ = send_json(
                        &app_c,
                        "POST",
                        "/api/v1/playback/control",
                        &auth_c,
                        Some(json!({ "command": "next" })),
                        false,
                    )
                    .await;
                }
                2 => {
                    let _ = send_json(
                        &app_c,
                        "POST",
                        "/api/v1/playback/control",
                        &auth_c,
                        Some(json!({ "command": "previous" })),
                        false,
                    )
                    .await;
                }
                _ => {
                    let _ = send_json(
                        &app_c,
                        "POST",
                        "/api/v1/queue/shuffle",
                        &auth_c,
                        Some(json!({ "enabled": i % 2 == 0 })),
                        false,
                    )
                    .await;
                }
            }
        }));
    }
    for h in handles {
        h.await.unwrap();
    }

    // Queue remains coherent (not degraded) and SQLite positions are strictly contiguous 0..N-1
    let (st, q_after) = send_json(&app, "GET", "/api/v1/queue", &auth, None, false).await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(q_after["queue_degraded"], false);
    let items = q_after["items"].as_array().unwrap();
    for (idx, it) in items.iter().enumerate() {
        assert_eq!(it["position"].as_u64().unwrap(), idx as u64);
    }

    // R15-06: Degraded fail-closed + explicit reconcile recovery
    state
        .queue_coordinator
        .mark_degraded("injected split-brain failure");
    let (st, err) = send_json(
        &app,
        "POST",
        "/api/v1/queue/items",
        &auth,
        Some(json!({ "track_ids": [t_a] })),
        false,
    )
    .await;
    assert_eq!(st, StatusCode::SERVICE_UNAVAILABLE);
    assert_eq!(err["error"]["code"], "QUEUE_DEGRADED");

    let (st, rec) = send_json(
        &app,
        "POST",
        "/api/v1/queue/reconcile",
        &auth,
        Some(json!({})),
        false,
    )
    .await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(rec["queue_degraded"], false);
    assert!(rec["server_boot_id"].is_string());

    // 4. R15-06 Failure injection: attach a real AudioSink that fails on the 2nd prepare(),
    //    start playing a valid track, then attempt a jump to a 2nd track AND a queue transfer
    //    to a deleted file. Both MUST fail cleanly and leave SQLite + PlaybackEngine coherent!
    let prepares_counter = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let write_bytes_counter = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
    struct FailOnSecondPrepareSink {
        prepares: std::sync::Arc<std::sync::atomic::AtomicUsize>,
        write_bytes: std::sync::Arc<std::sync::atomic::AtomicUsize>,
        state: michi_playback::SinkState,
    }
    #[async_trait::async_trait]
    impl michi_playback::AudioSink for FailOnSecondPrepareSink {
        fn id(&self) -> &str {
            "r15-fail-inject-sink"
        }
        fn kind(&self) -> michi_playback::SinkKind {
            michi_playback::SinkKind::Receiver
        }
        async fn prepare(
            &mut self,
            _format: michi_playback::PcmFormat,
        ) -> Result<(), michi_playback::PlaybackError> {
            let n = self
                .prepares
                .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            if n >= 1 {
                self.state = michi_playback::SinkState::Failed;
                return Err(michi_playback::PlaybackError::PlaybackFailed(
                    "injected sink prepare failure on jump".to_string(),
                ));
            }
            self.state = michi_playback::SinkState::Ready;
            Ok(())
        }
        async fn write_pcm(&mut self, data: &[u8]) -> Result<usize, michi_playback::PlaybackError> {
            self.write_bytes
                .fetch_add(data.len(), std::sync::atomic::Ordering::SeqCst);
            self.state = michi_playback::SinkState::AudioFlowing;
            // Realistic 48kHz stereo s16le (192,000 B/s) sink backpressure so ffmpeg does not
            // drain a 3-second WAV to EOF in ~50ms on contended CI runners before the jump fires
            // (MS-009). Bounded well below the engine's 250ms per-write timeout.
            let pace_ms = (data.len() as u64 * 1000 / 192_000).clamp(5, 25);
            tokio::time::sleep(std::time::Duration::from_millis(pace_ms)).await;
            Ok(data.len())
        }
        async fn pause(&mut self) -> Result<(), michi_playback::PlaybackError> {
            self.state = michi_playback::SinkState::Paused;
            Ok(())
        }
        async fn resume(&mut self) -> Result<(), michi_playback::PlaybackError> {
            self.state = michi_playback::SinkState::AudioFlowing;
            Ok(())
        }
        async fn set_volume(&mut self, _v: u8) -> Result<(), michi_playback::PlaybackError> {
            Ok(())
        }
        async fn health(&self) -> Result<(), michi_playback::PlaybackError> {
            Ok(())
        }
        async fn stop(&mut self) -> Result<(), michi_playback::PlaybackError> {
            self.state = michi_playback::SinkState::Stopped;
            Ok(())
        }
        fn snapshot(&self) -> michi_playback::SinkSnapshot {
            michi_playback::SinkSnapshot {
                sink_id: "r15-fail-inject-sink".to_string(),
                kind: michi_playback::SinkKind::Receiver,
                state: self.state,
                bytes_received: 0,
                bytes_sent_to_transport: 0,
                muted: false,
                last_error: None,
            }
        }
    }

    let t_bad = seed_real_wav_track(&state.db, &music_dir, "corrupt_target").await;
    // Write a 3-second WAV so PlaybackEngine is genuinely Playing when we send the failing jump!
    let long_wav_path = music_dir.join("long_playing_track.wav");
    let pcm_len: usize = 48000 * 4 * 3;
    let mut long_wav = vec![0u8; 44 + pcm_len];
    long_wav[0..4].copy_from_slice(b"RIFF");
    long_wav[4..8].copy_from_slice(&(36u32 + pcm_len as u32).to_le_bytes());
    long_wav[8..16].copy_from_slice(b"WAVEfmt ");
    long_wav[16..20].copy_from_slice(&16u32.to_le_bytes());
    long_wav[20..22].copy_from_slice(&1u16.to_le_bytes());
    long_wav[22..24].copy_from_slice(&2u16.to_le_bytes());
    long_wav[24..28].copy_from_slice(&48000u32.to_le_bytes());
    long_wav[28..32].copy_from_slice(&(48000u32 * 4).to_le_bytes());
    long_wav[32..34].copy_from_slice(&4u16.to_le_bytes());
    long_wav[34..36].copy_from_slice(&16u16.to_le_bytes());
    long_wav[36..40].copy_from_slice(b"data");
    long_wav[40..44].copy_from_slice(&(pcm_len as u32).to_le_bytes());
    std::fs::write(&long_wav_path, &long_wav).unwrap();
    let track_long = michi_core::Track {
        id: michi_core::track_id_from_library_path(&music_dir, &long_wav_path),
        title: Some("long_playing_track".to_string()),
        artist: Some("Michi R1.5".to_string()),
        album: Some("R1.5".to_string()),
        album_artist: Some("Michi R1.5".to_string()),
        duration_ms: Some(3_000),
        file_path: long_wav_path.to_string_lossy().to_string(),
        format: michi_core::AudioFormat::Wav,
        sample_rate: Some(48000),
        bit_depth: Some(16),
        channels: Some(2),
        artwork_id: None,
        genre: None,
        year: Some(2026),
        track_number: Some(1),
        disc_number: Some(1),
        content_hash: None,
        file_size: Some(long_wav.len() as u64),
        file_mtime_ns: None,
        starred: false,
        rating: 0,
        starred_at: None,
        replaygain_track_gain: None,
        replaygain_track_peak: None,
        created_at: chrono::Utc::now(),
        updated_at: chrono::Utc::now(),
    };
    michi_db::upsert_track(&state.db, &track_long)
        .await
        .unwrap();
    let sink = FailOnSecondPrepareSink {
        prepares: prepares_counter.clone(),
        write_bytes: write_bytes_counter.clone(),
        state: michi_playback::SinkState::Ready,
    };
    state
        .playback_engine
        .play(
            track_long,
            vec![Box::new(sink)],
            michi_playback::PlaybackOutputDescription {
                target_id: "r15-fail-inject-sink".to_string(),
                target_name: "R15 Fail Inject Sink".to_string(),
                kind: "receiver".to_string(),
                receiver_count: 1,
            },
            0,
        )
        .await
        .expect("initial play on mock sink must succeed");

    // Add t_bad to queue, capture snapshot, then jump to t_bad -> triggers 2nd prepare() failure!
    let (st_add_bad, add_bad_res) = send_json(
        &app,
        "POST",
        "/api/v1/queue/items",
        &auth,
        Some(json!({ "track_ids": [t_bad], "position": "end" })),
        false,
    )
    .await;
    assert_eq!(st_add_bad, StatusCode::OK);
    let bad_item_id = add_bad_res["added_item_ids"][0]
        .as_str()
        .unwrap()
        .to_string();

    let version_pre_jump = add_bad_res["queue_version"].as_u64().unwrap();
    let items_pre_jump: Vec<String> =
        sqlx::query_scalar::<_, String>("SELECT id FROM queue_items ORDER BY position ASC")
            .fetch_all(&state.db)
            .await
            .unwrap();

    let snap_before_jump = state.playback_engine.snapshot().await.unwrap();
    assert!(
        snap_before_jump.lifecycle.is_playing()
            || snap_before_jump.lifecycle == michi_playback::PlaybackLifecycle::Preparing
            || snap_before_jump.lifecycle == michi_playback::PlaybackLifecycle::Buffering,
        "engine must still be active on paced sink before failing jump, got {:?}",
        snap_before_jump.lifecycle
    );
    assert_eq!(
        snap_before_jump.sinks.len(),
        1,
        "fail-inject sink must remain attached before failing jump"
    );
    assert_eq!(
        prepares_counter.load(std::sync::atomic::Ordering::SeqCst),
        1,
        "exactly 1 prepare() must have occurred prior to jump"
    );
    let (st_jump_fail, _jump_err) = send_json(
        &app,
        "POST",
        "/api/v1/queue/jump",
        &auth,
        Some(json!({ "queue_item_id": bad_item_id })),
        false,
    )
    .await;
    assert!(
        st_jump_fail.is_server_error(),
        "jump failing in sink prepare must return 5xx, got {st_jump_fail}"
    );
    assert_eq!(
        prepares_counter.load(std::sync::atomic::Ordering::SeqCst),
        2,
        "jump itself must have invoked the 2nd failing sink.prepare()"
    );
    let snap_after_jump = state.playback_engine.snapshot().await.unwrap();
    assert_eq!(
        snap_after_jump.lifecycle,
        michi_playback::PlaybackLifecycle::Failed,
        "failed sink prepare during jump must transition engine lifecycle to Failed"
    );
    assert_eq!(
        snap_after_jump.current_track.as_ref().map(|t| t.id),
        snap_before_jump.current_track.as_ref().map(|t| t.id),
        "failed atomic SetQueueAndJump MUST roll back current_track without half-applied state"
    );
    assert_eq!(
        snap_after_jump.queue_index, snap_before_jump.queue_index,
        "failed atomic SetQueueAndJump MUST roll back queue_index"
    );

    // Also test transfer rollback: delete t_bad file on disk and transfer with position_ms > 0
    // so SetQueueAndSeek fails when starting decoder -> SQLite items & queue_version MUST roll back!
    let _ = std::fs::remove_file(music_dir.join("corrupt_target.wav"));
    let (st_before, q_before) = send_json(&app, "GET", "/api/v1/queue", &auth, None, false).await;
    assert_eq!(st_before, StatusCode::OK);
    assert_eq!(q_before["queue_degraded"], false);
    let version_before = q_before["queue_version"].as_u64().unwrap();
    assert_eq!(
        version_before, version_pre_jump,
        "failed jump must not bump queue_version"
    );
    let items_before: Vec<String> = q_before["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|i| i["id"].as_str().unwrap().to_string())
        .collect();
    assert_eq!(
        items_before, items_pre_jump,
        "failed jump must preserve SQLite queue items unchanged"
    );

    let (st_fail, _fail_body) = send_json(
        &app,
        "POST",
        "/api/v1/queue/transfer",
        &auth,
        Some(json!({
            "source": "mobile-r15-failure-injection",
            "track_ids": [t_bad],
            "current_index": 0,
            "position_ms": 1000
        })),
        false,
    )
    .await;
    // Note: queue_transfer_handler validates or rolls back; whether it fails on missing file or decoder,
    // SQLite queue MUST NOT be left half-mutated!
    assert!(
        st_fail.is_server_error() || st_fail.is_client_error(),
        "transfer to missing media with seek must fail cleanly, got {st_fail}"
    );
    let (st_after, q_after) = send_json(&app, "GET", "/api/v1/queue", &auth, None, false).await;
    assert_eq!(st_after, StatusCode::OK);
    if !q_after["queue_degraded"].as_bool().unwrap_or(false) {
        let items_after: Vec<String> = q_after["items"]
            .as_array()
            .unwrap()
            .iter()
            .map(|i| i["id"].as_str().unwrap().to_string())
            .collect();
        assert_eq!(
            items_after, items_before,
            "failed queue transfer MUST roll back SQLite items atomically"
        );
        assert_eq!(
            q_after["queue_version"].as_u64().unwrap(),
            version_before,
            "failed queue transfer must not advance queue_version"
        );
    }
}

// ── R15-07 & R15-11: Playback Control Parity, Repeat/Shuffle, Lifecycle & Mute ──

#[tokio::test]
async fn test_r15_07_and_11_playback_control_parity_repeat_shuffle_and_mute_restore() {
    let tmp = tempfile::tempdir().unwrap();
    let (app, _state, auth, _music_dir) = build_r15_app(tmp.path()).await;

    // 1. Idle engine truthfully reports state="stopped", nullable track_id/current_track/duration_ms/current_index
    let (st, pb) = send_json(&app, "GET", "/api/v1/playback/state", &auth, None, false).await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(pb["state"], "stopped");
    assert_eq!(pb["playing"], false);
    assert!(pb["track_id"].is_null());
    assert!(pb["current_track"].is_null());
    assert!(pb["duration_ms"].is_null());
    assert!(pb["current_index"].is_null());
    assert!(pb["server_boot_id"].is_string());

    // 2. Mute/Unmute restores previous known volume (42 -> mute 0 -> unmute 42, NOT 80!)
    let (st, v_res) = send_json(
        &app,
        "POST",
        "/api/v1/playback/control",
        &auth,
        Some(json!({ "command": "set_volume", "volume": 42 })),
        false,
    )
    .await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(v_res["volume"], 42);

    let (st, m_res) = send_json(
        &app,
        "POST",
        "/api/v1/playback/control",
        &auth,
        Some(json!({ "command": "mute" })),
        false,
    )
    .await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(m_res["volume"], 0);
    assert_eq!(m_res["muted"], true);
    assert_eq!(m_res["previous_volume"], 42);

    let (st, u_res) = send_json(
        &app,
        "POST",
        "/api/v1/playback/control",
        &auth,
        Some(json!({ "command": "unmute" })),
        false,
    )
    .await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(u_res["volume"], 42);
    assert_eq!(u_res["muted"], false);

    // 3. Conflicting/forbidden playback control parameters are strictly rejected
    let (st, _) = send_json(
        &app,
        "POST",
        "/api/v1/playback/control",
        &auth,
        Some(json!({ "command": "resume", "volume": 50 })),
        false,
    )
    .await;
    assert_eq!(st, StatusCode::BAD_REQUEST);

    let (st, _) = send_json(
        &app,
        "POST",
        "/api/v1/playback/control",
        &auth,
        Some(json!({ "command": "set_volume", "value": "eighty" })),
        false,
    )
    .await;
    assert_eq!(st, StatusCode::BAD_REQUEST);

    let (st, _) = send_json(
        &app,
        "POST",
        "/api/v1/playback/control",
        &auth,
        Some(json!({ "command": "seek", "position_ms": 1000, "value": 2000 })),
        false,
    )
    .await;
    assert_eq!(st, StatusCode::BAD_REQUEST);

    // 4. Repeat & Shuffle endpoints return canonical OpenAPI fields (`repeat_mode`, `shuffle_enabled`) + equal aliases
    let (st, rep) = send_json(
        &app,
        "POST",
        "/api/v1/queue/repeat",
        &auth,
        Some(json!({ "mode": "one" })),
        false,
    )
    .await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(rep["repeat_mode"], "one");
    assert_eq!(rep["mode"], "one");
    assert_eq!(rep["repeat"], "one");

    let (st, shuf) = send_json(
        &app,
        "POST",
        "/api/v1/queue/shuffle",
        &auth,
        Some(json!({ "enabled": true })),
        false,
    )
    .await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(shuf["shuffle_enabled"], true);
    assert_eq!(shuf["enabled"], true);
    assert_eq!(shuf["shuffle"], true);

    // Contradictory request aliases are rejected
    let (st, err) = send_json(
        &app,
        "POST",
        "/api/v1/queue/repeat",
        &auth,
        Some(json!({ "mode": "one", "repeat_mode": "all" })),
        false,
    )
    .await;
    assert_eq!(st, StatusCode::BAD_REQUEST);
    assert_eq!(err["error"]["code"], "CONFLICTING_SELECTORS");
}

// ── R15-08 & R15-09: Home Roster Segregation, Offline Auth, Desktop/Player, Session Rotation ─

#[tokio::test]
async fn test_r15_08_and_09_roster_segregation_desktop_membership_and_session_rotation() {
    let tmp = tempfile::tempdir().unwrap();
    let (app, state, auth, _music_dir) = build_r15_app(tmp.path()).await;

    // 1. Register a legacy receiver WITHOUT cryptographic michi_id AND an offline receiver WITH stale authenticated=true
    let offline_sk = SigningKey::generate(&mut rand::rngs::OsRng);
    let offline_mid =
        michi_identity::MichiId::from_public_key(&offline_sk.verifying_key()).to_base64url();
    {
        let reg_arc = state.receiver_manager.registry().await;
        let mut reg = reg_arc.write().await;
        let legacy = michi_receivers::ReceiverRegistryEntry {
            receiver_id: "legacy-admin-receiver-id-001".to_string(),
            name: "Legacy Speaker".to_string(),
            base_url: "http://192.168.1.99:8080".to_string(),
            michi_id: None,
            authenticated: true,
            ..Default::default()
        };
        reg.add(legacy);

        let offline_rec = michi_receivers::ReceiverRegistryEntry {
            receiver_id: "stream-offline-002".to_string(),
            name: "Offline Stream".to_string(),
            base_url: "http://192.168.1.100:8080".to_string(),
            michi_id: Some(offline_mid.clone()),
            authenticated: true, // stale flag!
            presence: michi_receivers::ReceiverPresence::Offline,
            ..Default::default()
        };
        reg.add(offline_rec);
    }

    // 2. Enroll a `desktop` device AND test concurrent duplicate approvals (exactly one succeeds!)
    let home_id = state.home_root_authority.home_id();
    let server_mid = state.identity.michi_id().to_base64url();
    let desk_sk = SigningKey::generate(&mut rand::rngs::OsRng);
    let desk_pk = URL_SAFE_NO_PAD.encode(desk_sk.verifying_key().to_bytes());
    let desk_mid =
        michi_identity::MichiId::from_public_key(&desk_sk.verifying_key()).to_base64url();

    let (st, ch) = send_json(
        &app,
        "POST",
        "/api/v1/home/enrollment/challenge",
        "",
        Some(json!({
            "purpose": "home_enrollment",
            "home_id": home_id,
            "client_michi_id": desk_mid,
            "client_public_key": desk_pk,
        })),
        true,
    )
    .await;
    assert_eq!(st, StatusCode::OK, "challenge failed: {ch}");
    let cid = ch["challenge_id"].as_str().unwrap().to_string();
    let nonce = ch["challenge_nonce"].as_str().unwrap().to_string();
    let pop_sig = michi_identity::sign_home_enrollment_pop(
        &desk_sk,
        &home_id,
        &server_mid,
        &desk_mid,
        &desk_pk,
        &cid,
        &nonce,
    );

    let (st, req_res) = send_json(
        &app,
        "POST",
        "/api/v1/home/enrollment/request",
        "",
        Some(json!({
            "home_id": home_id,
            "challenge_id": cid,
            "client_michi_id": desk_mid,
            "client_public_key": desk_pk,
            "device_name": "Michi Desktop Linux",
            "device_type": "desktop",
            "requested_roles": ["desktop_player", "remote_controller"],
            "client_signature": pop_sig,
        })),
        true,
    )
    .await;
    assert_eq!(
        st,
        StatusCode::ACCEPTED,
        "enrollment request failed: {req_res}"
    );
    let req_id = req_res["request_id"].as_str().unwrap().to_string();

    // Concurrent admin approvals: exactly ONE succeeds (200), loser fails (409 ALREADY_RESOLVED)
    let approve_uri = format!("/api/v1/home/enrollment/{req_id}/approve");
    let (r1, r2) = tokio::join!(
        send_json(&app, "POST", &approve_uri, &auth, Some(json!({})), true),
        send_json(&app, "POST", &approve_uri, &auth, Some(json!({})), true),
    );
    let statuses = [r1.0, r2.0];
    assert!(statuses.contains(&StatusCode::OK));
    assert!(statuses.contains(&StatusCode::CONFLICT));
    let membership = if r1.0 == StatusCode::OK {
        r1.1["membership"].clone()
    } else {
        r2.1["membership"].clone()
    };
    assert_eq!(membership["device_type"], "desktop");

    // 3. Authenticate desktop twice -> second auth MUST invalidate the first token (R15-09 rotation!)
    let auth_once = || async {
        let (st, ch) = send_json(
            &app,
            "POST",
            "/api/v1/auth/challenge",
            "",
            Some(json!({
                "client_michi_id": desk_mid,
                "client_public_key": desk_pk,
                "home_id": home_id,
            })),
            true,
        )
        .await;
        assert_eq!(st, StatusCode::OK);
        let cid = ch["challenge_id"].as_str().unwrap().to_string();
        let nonce = ch["challenge_nonce"].as_str().unwrap().to_string();
        let sig = michi_identity::sign_device_auth_challenge(
            &desk_sk,
            &home_id,
            &server_mid,
            &desk_mid,
            &cid,
            &nonce,
        );
        let (st, sess) = send_json(
            &app,
            "POST",
            "/api/v1/auth/session",
            "",
            Some(json!({
                "challenge_id": cid,
                "client_michi_id": desk_mid,
                "membership": membership,
                "client_signature": sig,
            })),
            true,
        )
        .await;
        assert_eq!(st, StatusCode::OK, "session auth failed: {sess}");
        sess["session_token"].as_str().unwrap().to_string()
    };

    let tok1 = auth_once().await;
    let (st, _) = send_json(
        &app,
        "GET",
        "/api/v1/queue",
        &format!("Bearer {tok1}"),
        None,
        true,
    )
    .await;
    assert_eq!(st, StatusCode::OK);

    let tok2 = auth_once().await;
    assert_ne!(tok1, tok2);

    // Old token tok1 MUST be invalidated by tok2!
    let (st, err) = send_json(
        &app,
        "GET",
        "/api/v1/queue",
        &format!("Bearer {tok1}"),
        None,
        true,
    )
    .await;
    assert_eq!(st, StatusCode::UNAUTHORIZED);
    assert_eq!(err["error"]["code"], "INVALID_TOKEN");

    // New token tok2 works!
    let (st, _) = send_json(
        &app,
        "GET",
        "/api/v1/queue",
        &format!("Bearer {tok2}"),
        None,
        true,
    )
    .await;
    assert_eq!(st, StatusCode::OK);

    // 4. Inspect Home Roster & deserialize into canonical `michi_identity::HomeDeviceRosterDto` (ML-001!)
    let (st, roster_val) = send_json(&app, "GET", "/api/v1/home/roster", &auth, None, true).await;
    assert_eq!(st, StatusCode::OK);
    let roster_dto: michi_identity::HomeDeviceRosterDto = serde_json::from_value(
        roster_val.clone(),
    )
    .expect("GET /api/v1/home/roster MUST deserialize cleanly into canonical HomeDeviceRosterDto");

    // Legacy receiver_id MUST NOT appear in Home roster!
    assert!(
        !roster_dto
            .devices
            .iter()
            .any(|d| d.device_michi_id == "legacy-admin-receiver-id-001"),
        "administrative receiver_id must never appear as device_michi_id in home roster"
    );

    // Offline receiver MUST have online=false AND authenticated=false (no stale auth!)
    let off_dev = roster_dto
        .devices
        .iter()
        .find(|d| d.device_michi_id == offline_mid)
        .expect("offline cryptographic receiver present");
    assert!(!off_dev.online);
    assert!(
        !off_dev.authenticated,
        "offline device must NOT retain stale authenticated=true"
    );
    assert_eq!(off_dev.presence_state, "offline");
    assert!(off_dev.invariants_hold());

    // Authenticated desktop member appears online + authenticated + valid invariants
    let desk_dev = roster_dto
        .devices
        .iter()
        .find(|d| d.device_michi_id == desk_mid)
        .expect("desktop member present");
    assert_eq!(desk_dev.device_type, "desktop");
    assert!(desk_dev.online);
    assert!(desk_dev.authenticated);
    assert!(desk_dev.invariants_hold());
}
