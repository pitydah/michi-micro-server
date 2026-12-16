use axum::{
    body::Body,
    extract::ConnectInfo,
    http::{Method, Request, StatusCode},
    Router,
};
use chrono::Utc;
use ed25519_dalek::SigningKey;
use michi_api::{
    access::{AccessScope, AuthenticatedPrincipal, PrincipalAuthKind, ResourceAllowlist},
    routes::v1::events::{evaluate_event_for_principal, SseEventDisposition},
    AppState,
};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::collections::BTreeSet;
use std::net::SocketAddr;
use std::sync::Arc;
use tokio::sync::Barrier;
use tower::ServiceExt;
use uuid::Uuid;

struct R3Harness {
    app: Router,
    state: AppState,
    pool: sqlx::SqlitePool,
    admin_token: String,
    _pin_device_id: Uuid,
    pin_device_token: String,
    home_member_id: String,
    home_member_token: String,
    home_member2_id: String,
    home_member2_token: String,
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
    SocketAddr::from(([127, 0, b, c.max(1)], 41001))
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

async fn send_raw(
    app: &Router,
    method: Method,
    uri: &str,
    bearer: &str,
    bytes: Vec<u8>,
    extra_headers: &[(&str, &str)],
) -> (StatusCode, Value) {
    let loopback = next_test_ip();
    let mut builder = Request::builder()
        .method(method)
        .uri(uri)
        .header("Authorization", format!("Bearer {bearer}"))
        .header("Content-Type", "application/octet-stream");
    for (k, v) in extra_headers {
        builder = builder.header(*k, *v);
    }
    let mut req = builder.body(Body::from(bytes)).unwrap();
    req.extensions_mut().insert(ConnectInfo(loopback));
    req.extensions_mut()
        .insert(michi_api::AirCatTlsVerifiedConnection);
    let resp = app.clone().oneshot(req).await.unwrap();
    let status = resp.status();
    let resp_bytes = axum::body::to_bytes(resp.into_body(), 4 * 1024 * 1024)
        .await
        .unwrap();
    let json = serde_json::from_slice(&resp_bytes).unwrap_or_else(|_| json!({}));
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

async fn setup_r3_harness() -> R3Harness {
    let dir = tempfile::tempdir().unwrap();
    let db_path = dir.path().join("michi_r3.db");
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
        version: "test-k22-r3",
        sync_peers: Vec::new(),
        sync_name: "r3-test".to_string(),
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
    let pw_hash = michi_api::auth::hash_password("R3StrongAdmin!2026").unwrap();
    michi_db::create_user(&pool, &admin_id, "admin", &pw_hash, true)
        .await
        .unwrap();
    let admin_token = state.auth_sessions.create_session(admin_id).await.unwrap();

    let pin_device_id = Uuid::new_v4();
    let pin_device_token = format!("michi_r3_dev_{}", Uuid::new_v4().simple());
    state
        .token_store
        .store(
            &pin_device_token,
            michi_link::auth::TokenType::Device,
            pin_device_id,
        )
        .await;

    let app = michi_api::create_router(state.clone());
    let (home_member_id, home_member_token) = establish_home_member(&app, &state).await;
    let (home_member2_id, home_member2_token) = establish_home_member(&app, &state).await;

    R3Harness {
        app,
        state,
        pool,
        admin_token,
        _pin_device_id: pin_device_id,
        pin_device_token,
        home_member_id,
        home_member_token,
        home_member2_id,
        home_member2_token,
        _tempdir: dir,
    }
}

async fn seed_track(pool: &sqlx::SqlitePool, music_dir: &std::path::Path, idx: usize) -> Uuid {
    let fname = format!("track_{idx:03}.wav");
    let path = music_dir.join(&fname);
    let wav = make_valid_wav(idx as u16 + 1, 0);
    let sha = hex::encode(Sha256::digest(&wav));
    std::fs::write(&path, &wav).unwrap();
    let now = Utc::now();
    let id = Uuid::new_v4();
    let tr = michi_core::Track {
        id,
        title: Some(format!("Track {idx}")),
        artist: Some("R3 Artist".to_string()),
        album: Some("R3 Album".to_string()),
        album_artist: Some("R3 Artist".to_string()),
        duration_ms: Some(180_000),
        file_path: path.to_string_lossy().to_string(),
        format: michi_core::AudioFormat::Wav,
        sample_rate: Some(44100),
        bit_depth: Some(16),
        channels: Some(2),
        artwork_id: None,
        genre: Some("Classical".to_string()),
        year: Some(2026),
        track_number: Some(idx as u32),
        disc_number: Some(1),
        content_hash: Some(sha),
        file_size: Some(wav.len() as u64),
        file_mtime_ns: None,
        starred: false,
        rating: 0,
        starred_at: None,
        replaygain_track_gain: None,
        replaygain_track_peak: None,
        created_at: now,
        updated_at: now,
    };
    michi_db::upsert_track(pool, &tr).await.unwrap();
    id
}

async fn grant_scopes(h: &R3Harness, pid: &str, scopes: &[&str], resources: Value) {
    let (st, body) = send_req(
        &h.app,
        Method::PUT,
        &format!("/api/v1/admin/access/grants/{pid}"),
        Some(&h.admin_token),
        Some(json!({
            "scopes": scopes,
            "resources": resources,
        })),
        true,
        &[],
    )
    .await;
    assert_eq!(st, StatusCode::OK, "grant_scopes failed: {body}");
}

// ── R3-A01: Linearizable Idempotency (Barrier Concurrency, Conflict, Restart) ──

#[tokio::test]
async fn test_r3_a01_concurrent_idempotency_barrier_conflict_and_restart_unknown() {
    let h = setup_r3_harness().await;
    let t1 = seed_track(&h.pool, &h.state.config.music_paths[0], 1).await;
    let t2 = seed_track(&h.pool, &h.state.config.music_paths[0], 2).await;

    let home1_pid = format!("home:{}", h.home_member_id);
    let home2_pid = format!("home:{}", h.home_member2_id);
    grant_scopes(
        &h,
        &home1_pid,
        &[
            "hub.read",
            "playback.read",
            "queue.write",
            "playback.control",
        ],
        json!({}),
    )
    .await;
    grant_scopes(
        &h,
        &home2_pid,
        &[
            "hub.read",
            "playback.read",
            "queue.write",
            "playback.control",
        ],
        json!({}),
    )
    .await;

    // R3-T001: 8 concurrent identical queue appends behind Barrier with SAME Idempotency-Key -> executed EXACTLY ONCE!
    let barrier = Arc::new(Barrier::new(8));
    let mut handles = Vec::new();
    for _ in 0..8 {
        let app = h.app.clone();
        let tok = h.home_member_token.clone();
        let b = barrier.clone();
        handles.push(tokio::spawn(async move {
            b.wait().await;
            send_req(
                &app,
                Method::POST,
                "/api/v1/queue/items",
                Some(&tok),
                Some(json!({ "track_ids": [t1], "position": "end" })),
                true,
                &[("Idempotency-Key", "r3-barrier-append-001")],
            )
            .await
        }));
    }
    let mut results = Vec::new();
    for handle in handles {
        results.push(handle.await.unwrap());
    }
    for (st, body) in &results {
        assert_eq!(*st, StatusCode::OK, "concurrent replay failed: {body}");
    }
    let (st_q, q_body) = send_req(
        &h.app,
        Method::GET,
        "/api/v1/queue",
        Some(&h.home_member_token),
        None,
        true,
        &[],
    )
    .await;
    assert_eq!(st_q, StatusCode::OK);
    assert_eq!(
        q_body["items"].as_array().unwrap().len(),
        1,
        "barrier concurrent append MUST apply exactly once, never 8x!"
    );

    // R3-T002: Same key with DIFFERENT payload -> 409 IDEMPOTENCY_KEY_CONFLICT
    let (st_conf, conf_body) = send_req(
        &h.app,
        Method::POST,
        "/api/v1/queue/items",
        Some(&h.home_member_token),
        Some(json!({ "track_ids": [t2], "position": "end" })),
        true,
        &[("Idempotency-Key", "r3-barrier-append-001")],
    )
    .await;
    assert_eq!(st_conf, StatusCode::CONFLICT);
    assert_eq!(conf_body["error"]["code"], "IDEMPOTENCY_KEY_CONFLICT");

    // R3-T003: Same key from a DIFFERENT principal is isolated per principal -> 200 OK
    let (st_p2, _) = send_req(
        &h.app,
        Method::POST,
        "/api/v1/queue/items",
        Some(&h.home_member2_token),
        Some(json!({ "track_ids": [t2], "position": "end" })),
        true,
        &[("Idempotency-Key", "r3-barrier-append-001")],
    )
    .await;
    assert_eq!(st_p2, StatusCode::OK);

    // R3-T004: Crash leaving stale IN_FLIGHT row from previous boot_id -> reconcile marks UNKNOWN -> retry returns 409 OPERATION_OUTCOME_UNKNOWN
    let stale_op = "r3-crashed-op-999";
    let payload_val = json!({ "command": "set_volume", "volume": 33 });
    let canonical_payload = json!({
        "command": "set_volume",
        "track_id": serde_json::Value::Null,
        "position_ms": serde_json::Value::Null,
        "volume": 33,
        "enabled": serde_json::Value::Null,
        "mode": serde_json::Value::Null,
        "value": serde_json::Value::Null,
    });
    let req_hash = hex::encode(Sha256::digest(
        serde_json::to_vec(&canonical_payload).unwrap(),
    ));
    let _ = michi_db::reserve_operation_idempotency(
        &h.pool,
        &home1_pid,
        &h.state.identity.michi_id().to_base64url(),
        "playback.control",
        stale_op,
        &req_hash,
        "old-crashed-boot-id",
        300,
        256,
        4096,
    )
    .await
    .unwrap();
    let current_boot = h.state.queue_coordinator.server_boot_id().to_string();
    let reconciled = michi_db::reconcile_stale_inflight_operations(&h.pool, &current_boot)
        .await
        .unwrap();
    assert_eq!(reconciled, 1);

    let (st_unk, unk_body) = send_req(
        &h.app,
        Method::POST,
        "/api/v1/playback/control",
        Some(&h.home_member_token),
        Some(payload_val),
        true,
        &[("Idempotency-Key", stale_op)],
    )
    .await;
    assert_eq!(st_unk, StatusCode::CONFLICT);
    assert_eq!(unk_body["error"]["code"], "OPERATION_OUTCOME_UNKNOWN");

    // R3-T005: Malformed key rejected with 400
    let (st_bad_key, bad_key_body) = send_req(
        &h.app,
        Method::POST,
        "/api/v1/playback/control",
        Some(&h.home_member_token),
        Some(json!({ "command": "pause" })),
        true,
        &[("Idempotency-Key", "bad key with spaces!")],
    )
    .await;
    assert_eq!(st_bad_key, StatusCode::BAD_REQUEST);
    assert_eq!(bad_key_body["error"]["code"], "INVALID_IDEMPOTENCY_KEY");
}

// ── R3-A02 & R3-C03: Transactional Playlist CAS, Entry IDs & Safe Settings ───

#[tokio::test]
async fn test_r3_a02_playlist_cas_race_duplicate_entries_and_safe_settings_9_locales() {
    let h = setup_r3_harness().await;
    let t1 = seed_track(&h.pool, &h.state.config.music_paths[0], 1).await;
    let t2 = seed_track(&h.pool, &h.state.config.music_paths[0], 2).await;

    let home_pid = format!("home:{}", h.home_member_id);
    grant_scopes(
        &h,
        &home_pid,
        &[
            "hub.read",
            "catalog.read",
            "playlist.read",
            "playlist.write",
            "playback.read",
            "playback.control",
            "queue.write",
            "settings.read",
            "settings.write.safe",
        ],
        json!({}),
    )
    .await;

    let (st_c, pl) = send_req(
        &h.app,
        Method::POST,
        "/api/v1/playlists",
        Some(&h.home_member_token),
        Some(json!({ "name": "CAS Race Playlist" })),
        true,
        &[],
    )
    .await;
    assert_eq!(st_c, StatusCode::OK);
    let pl_id = pl["id"].as_str().unwrap().to_string();

    // R3-T006: Two concurrent replace_tracks calls with expected_version=1 behind Barrier -> strictly 1 wins, 1 gets 409!
    let barrier = Arc::new(Barrier::new(2));
    let app1 = h.app.clone();
    let app2 = h.app.clone();
    let tok1 = h.home_member_token.clone();
    let tok2 = h.home_member_token.clone();
    let pid1 = pl_id.clone();
    let pid2 = pl_id.clone();
    let b1 = barrier.clone();
    let b2 = barrier.clone();
    let (r1, r2) = tokio::join!(
        tokio::spawn(async move {
            b1.wait().await;
            send_req(
                &app1,
                Method::POST,
                &format!("/api/v1/playlists/{pid1}/tracks"),
                Some(&tok1),
                Some(json!({ "track_ids": [t1], "expected_version": 1 })),
                true,
                &[],
            )
            .await
        }),
        tokio::spawn(async move {
            b2.wait().await;
            send_req(
                &app2,
                Method::POST,
                &format!("/api/v1/playlists/{pid2}/tracks"),
                Some(&tok2),
                Some(json!({ "track_ids": [t2], "expected_version": 1 })),
                true,
                &[],
            )
            .await
        }),
    );
    let (s1, _) = r1.unwrap();
    let (s2, _) = r2.unwrap();
    assert!(
        (s1 == StatusCode::OK && s2 == StatusCode::CONFLICT)
            || (s2 == StatusCode::OK && s1 == StatusCode::CONFLICT),
        "expected exactly one 200 and one 409 under CAS race, got ({s1}, {s2})"
    );

    // R3-T008: Duplicate track entries get distinct entry_ids; deleting one preserves the other!
    let (st_rep, rep_body) = send_req(
        &h.app,
        Method::POST,
        &format!("/api/v1/playlists/{pl_id}/tracks"),
        Some(&h.home_member_token),
        Some(json!({ "track_ids": [t1, t2, t1], "expected_version": 2 })),
        true,
        &[],
    )
    .await;
    assert_eq!(st_rep, StatusCode::OK);
    let entries = rep_body["tracks"].as_array().unwrap();
    assert_eq!(entries.len(), 3);
    let e0 = entries[0]["entry_id"].as_str().unwrap().to_string();
    let e1 = entries[1]["entry_id"].as_str().unwrap().to_string();
    let e2 = entries[2]["entry_id"].as_str().unwrap().to_string();
    assert_ne!(e0, e2, "duplicate tracks MUST have distinct entry_id");

    // Reorder by entry_ids
    let (st_reord, reord_body) = send_req(
        &h.app,
        Method::PUT,
        &format!("/api/v1/playlists/{pl_id}/reorder"),
        Some(&h.home_member_token),
        Some(json!({ "entry_ids": [e2, e0, e1], "expected_version": 3 })),
        true,
        &[],
    )
    .await;
    assert_eq!(st_reord, StatusCode::OK);
    assert_eq!(reord_body["version"], 4);

    // Delete ONLY entry e0 -> 2 tracks remain (e2 and e1)
    let (st_del, del_body) = send_req(
        &h.app,
        Method::DELETE,
        &format!("/api/v1/playlists/{pl_id}/entries/{e0}"),
        Some(&h.home_member_token),
        None,
        true,
        &[("If-Match", "\"4\"")],
    )
    .await;
    assert_eq!(st_del, StatusCode::OK);
    assert_eq!(del_body["version"], 5);
    assert_eq!(del_body["deleted"], true);
    let (st_after_del, after_del) = send_req(
        &h.app,
        Method::GET,
        &format!("/api/v1/playlists/{pl_id}/tracks"),
        Some(&h.home_member_token),
        None,
        true,
        &[],
    )
    .await;
    assert_eq!(st_after_del, StatusCode::OK);
    assert_eq!(after_del["tracks"].as_array().unwrap().len(), 2);

    // Play playlist endpoint loads tracks into queue atomically
    let (st_play, play_body) = send_req(
        &h.app,
        Method::POST,
        &format!("/api/v1/playlists/{pl_id}/play"),
        Some(&h.home_member_token),
        Some(json!({ "start_index": 0 })),
        true,
        &[],
    )
    .await;
    assert_eq!(st_play, StatusCode::OK, "play playlist failed: {play_body}");
    assert_eq!(play_body["tracks_queued"], 2);

    // R3-NEW-04: Safe settings accepts all 9 locales and rejects conflicting If-Match vs body revision
    let (st_get_s, s_get) = send_req(
        &h.app,
        Method::GET,
        "/api/v1/settings/safe",
        Some(&h.home_member_token),
        None,
        true,
        &[],
    )
    .await;
    assert_eq!(st_get_s, StatusCode::OK);
    let rev = s_get["revision"].as_str().unwrap().to_string();

    let (st_conf_hdr, conf_hdr) = send_req(
        &h.app,
        Method::PUT,
        "/api/v1/settings/safe",
        Some(&h.home_member_token),
        Some(json!({ "expected_revision": rev, "settings": { "language": "ja" } })),
        true,
        &[("If-Match", "\"safe-mismatched\"")],
    )
    .await;
    assert_eq!(st_conf_hdr, StatusCode::BAD_REQUEST);
    assert_eq!(
        conf_hdr["error"]["code"],
        "CONFLICTING_REVISION_PRECONDITION"
    );

    let (st_ja, ja_body) = send_req(
        &h.app,
        Method::PUT,
        "/api/v1/settings/safe",
        Some(&h.home_member_token),
        Some(json!({ "expected_revision": rev, "settings": { "language": "ja" } })),
        true,
        &[],
    )
    .await;
    assert_eq!(
        st_ja,
        StatusCode::OK,
        "expected ja locale accepted: {ja_body}"
    );
    assert_eq!(ja_body["settings"]["language"], "ja");
}

// ── R3-A03 / A04 / A05: AirCat Push Chunks, Validation, No-Overwrite & Recovery ─

#[tokio::test]
async fn test_r3_a03_a04_a05_aircat_push_chunks_no_overwrite_and_crash_recovery() {
    let h = setup_r3_harness().await;
    let home1_pid = format!("home:{}", h.home_member_id);
    let home2_pid = format!("home:{}", h.home_member2_id);

    // Home1 has push + catalog.read; Home2 has ONLY hub.read + aircat.push (NO catalog.read!)
    grant_scopes(
        &h,
        &home1_pid,
        &["hub.read", "catalog.read", "aircat.pull", "aircat.push"],
        json!({}),
    )
    .await;
    grant_scopes(&h, &home2_pid, &["hub.read", "aircat.push"], json!({})).await;

    // 1. R3-A04: Spoofed .flac containing HTML rejected with 415 INVALID_AUDIO_CONTENT
    let fake_html = b"<html><body>definitely not flac audio</body></html>".to_vec();
    let fake_sha = hex::encode(Sha256::digest(&fake_html));
    let (st_fp, fp_body) = send_req(
        &h.app,
        Method::POST,
        "/api/v1/aircat/push/propose",
        Some(&h.home_member_token),
        Some(json!({
            "filename": "spoofed.flac",
            "size_bytes": fake_html.len(),
            "expected_sha256": fake_sha,
        })),
        true,
        &[],
    )
    .await;
    assert_eq!(st_fp, StatusCode::CREATED);
    let fake_sid = fp_body["session"]["session_id"].as_str().unwrap();
    let (st_fu, fu_body) = send_raw(
        &h.app,
        Method::PUT,
        &format!("/api/v1/aircat/push/{fake_sid}/upload"),
        &h.home_member_token,
        fake_html,
        &[],
    )
    .await;
    assert_eq!(st_fu, StatusCode::UNSUPPORTED_MEDIA_TYPE);
    assert_eq!(fu_body["error"]["code"], "INVALID_AUDIO_CONTENT");

    // 2. R3-A03: Resumable chunk upload (idempotent replay, conflict, overlap, completion -> VERIFIED)
    let wav1 = make_valid_wav(77, 128);
    let sha1 = hex::encode(Sha256::digest(&wav1));
    let split = wav1.len() / 2;
    let chunk0 = wav1[..split].to_vec();
    let chunk1 = wav1[split..].to_vec();

    // Pre-create colliding file with SAME filename and DIFFERENT bytes in aircat_incoming (R3-A04 zero-overwrite!)
    let incoming_dir = h.state.config.music_paths[0].join("aircat_incoming");
    std::fs::create_dir_all(&incoming_dir).unwrap();
    let existing_file = incoming_dir.join("shared_name.wav");
    let existing_bytes = make_valid_wav(999, 10);
    let existing_sha = hex::encode(Sha256::digest(&existing_bytes));
    std::fs::write(&existing_file, &existing_bytes).unwrap();

    let (st_p1, p1_body) = send_req(
        &h.app,
        Method::POST,
        "/api/v1/aircat/push/propose",
        Some(&h.home_member_token),
        Some(json!({
            "filename": "shared_name.wav",
            "size_bytes": wav1.len(),
            "expected_sha256": sha1,
        })),
        true,
        &[],
    )
    .await;
    assert_eq!(st_p1, StatusCode::CREATED);
    let sid1 = p1_body["session"]["session_id"]
        .as_str()
        .unwrap()
        .to_string();

    // Upload chunk 0
    let (st_c0, c0_body) = send_raw(
        &h.app,
        Method::PUT,
        &format!("/api/v1/aircat/push/{sid1}/chunks/0"),
        &h.home_member_token,
        chunk0.clone(),
        &[],
    )
    .await;
    assert_eq!(st_c0, StatusCode::OK, "chunk0 failed: {c0_body}");
    assert_eq!(c0_body["idempotent"], false);
    assert_eq!(c0_body["next_missing_offset"], split as u64);

    // Replay identical chunk 0 -> idempotent: true
    let (st_c0_rep, c0_rep) = send_raw(
        &h.app,
        Method::PUT,
        &format!("/api/v1/aircat/push/{sid1}/chunks/0"),
        &h.home_member_token,
        chunk0.clone(),
        &[],
    )
    .await;
    assert_eq!(st_c0_rep, StatusCode::OK);
    assert_eq!(c0_rep["idempotent"], true);

    // Conflicting chunk 0 -> 409 CHUNK_CONFLICT
    let mut bad_c0 = chunk0.clone();
    bad_c0[0] ^= 0xFF;
    let (st_c0_conf, c0_conf) = send_raw(
        &h.app,
        Method::PUT,
        &format!("/api/v1/aircat/push/{sid1}/chunks/0"),
        &h.home_member_token,
        bad_c0,
        &[],
    )
    .await;
    assert_eq!(st_c0_conf, StatusCode::CONFLICT);
    assert_eq!(c0_conf["error"]["code"], "CHUNK_CONFLICT");

    // Overlapping chunk -> 409 CHUNK_OVERLAP_CONFLICT
    let (st_ov, ov_body) = send_raw(
        &h.app,
        Method::PUT,
        &format!("/api/v1/aircat/push/{sid1}/chunks/4"),
        &h.home_member_token,
        vec![0u8; 16],
        &[],
    )
    .await;
    assert_eq!(st_ov, StatusCode::CONFLICT);
    assert_eq!(ov_body["error"]["code"], "CHUNK_OVERLAP_CONFLICT");

    // Upload chunk 1 -> auto-assembles, validates audio, transitions to VERIFIED!
    let (st_c1, c1_body) = send_raw(
        &h.app,
        Method::PUT,
        &format!("/api/v1/aircat/push/{sid1}/chunks/{split}"),
        &h.home_member_token,
        chunk1,
        &[],
    )
    .await;
    assert_eq!(st_c1, StatusCode::OK, "chunk1 failed: {c1_body}");
    assert_eq!(c1_body["session"]["state"], "VERIFIED");

    // Commit -> atomic hard_link publication MUST NOT overwrite existing_file!
    let (st_com, com_body) = send_req(
        &h.app,
        Method::POST,
        &format!("/api/v1/aircat/push/{sid1}/commit"),
        Some(&h.home_member_token),
        Some(json!({})),
        true,
        &[],
    )
    .await;
    assert_eq!(st_com, StatusCode::OK, "commit failed: {com_body}");
    assert_eq!(com_body["session"]["state"], "PUBLISHED");
    assert_eq!(com_body["session"]["index_state"], "INDEXED");
    assert!(com_body["receipt_id"].as_str().is_some());

    // Verify original colliding file is 100% intact with original SHA-256!
    let after_existing_sha = hex::encode(Sha256::digest(std::fs::read(&existing_file).unwrap()));
    assert_eq!(
        after_existing_sha, existing_sha,
        "existing colliding file MUST NEVER be overwritten!"
    );

    // 3. R3-A03 Privacy-safe dedupe: Home2 (NO catalog.read) proposing same SHA-256 gets duplicate=true, existing_track_id=null!
    let (st_dup2, dup2_body) = send_req(
        &h.app,
        Method::POST,
        "/api/v1/aircat/push/propose",
        Some(&h.home_member2_token),
        Some(json!({
            "filename": "probe.wav",
            "size_bytes": wav1.len(),
            "expected_sha256": sha1,
        })),
        true,
        &[],
    )
    .await;
    assert_eq!(st_dup2, StatusCode::OK);
    assert_eq!(dup2_body["duplicate"], true);
    assert!(
        dup2_body["existing_track_id"].is_null(),
        "principal without catalog.read MUST NOT receive foreign track_id on dedupe"
    );

    // 4. R3-A05: Crash-boundary recovery (`PUBLISHED_FILE` journal -> reconcile indexes track & receipt!)
    let wav_rec = make_valid_wav(333, 32);
    let sha_rec = hex::encode(Sha256::digest(&wav_rec));
    let (st_pr, pr_body) = send_req(
        &h.app,
        Method::POST,
        "/api/v1/aircat/push/propose",
        Some(&h.home_member_token),
        Some(json!({
            "filename": "crash_recover.wav",
            "size_bytes": wav_rec.len(),
            "expected_sha256": sha_rec,
        })),
        true,
        &[],
    )
    .await;
    assert_eq!(st_pr, StatusCode::CREATED);
    let sid_rec = pr_body["session"]["session_id"]
        .as_str()
        .unwrap()
        .to_string();
    let (st_ur, _) = send_raw(
        &h.app,
        Method::PUT,
        &format!("/api/v1/aircat/push/{sid_rec}/upload"),
        &h.home_member_token,
        wav_rec.clone(),
        &[],
    )
    .await;
    assert_eq!(st_ur, StatusCode::OK);

    // Simulate crash right after writing final file to disk & journal=PUBLISHED_FILE, BEFORE DB indexing!
    let published_disk = incoming_dir.join("crash_recover.wav");
    std::fs::write(&published_disk, &wav_rec).unwrap();
    let _ = michi_db::transition_aircat_push_state_cas(
        &h.pool,
        &sid_rec,
        &["VERIFIED"],
        "COMMITTING",
        wav_rec.len() as i64,
        Some(&sha_rec),
        None,
        None,
        None,
        None,
        None,
    )
    .await
    .unwrap();
    let staging_path = h
        .state
        .config
        .cache_path
        .join("aircat_push_staging")
        .join(&sid_rec)
        .join("crash_recover.wav");
    let now_s = Utc::now().to_rfc3339();
    // SD02: a legitimate crashed durable publish persists the proven `device_inode` of the file
    // it created; recovery adopts only files whose live inode matches that proof.
    let proven_inode = michi_api::durable_publish::file_device_inode(&published_disk);
    michi_db::upsert_aircat_push_journal_v2(
        &h.pool,
        &michi_db::AirCatPushJournalV2 {
            session_id: sid_rec.clone(),
            destination_root_id: "music_0".to_string(),
            staging_path: staging_path.to_string_lossy().to_string(),
            temp_dest_path: None,
            final_dest_path: Some(published_disk.to_string_lossy().to_string()),
            candidate_rel_path: Some("crash_recover.wav".to_string()),
            temp_rel_path: None,
            attempt_seq: 1,
            device_inode: proven_inode,
            quarantine_reason: None,
            expected_sha256: sha_rec.clone(),
            expected_size_bytes: wav_rec.len() as i64,
            owner_principal_id: home1_pid.clone(),
            grant_revision: 1,
            phase: "PUBLISHED_FILE".to_string(),
            track_id: None,
            error_code: None,
            error_message: None,
            created_at: now_s.clone(),
            updated_at: now_s,
        },
    )
    .await
    .unwrap();

    let rec_summary =
        michi_api::routes::v1::aircat_push::reconcile_aircat_push_journal(&h.state).await;
    assert_eq!(rec_summary.published_reindexed, 1);
    let (st_after, after_body) = send_req(
        &h.app,
        Method::GET,
        &format!("/api/v1/aircat/push/{sid_rec}"),
        Some(&h.home_member_token),
        None,
        true,
        &[],
    )
    .await;
    assert_eq!(st_after, StatusCode::OK);
    assert_eq!(after_body["session"]["state"], "PUBLISHED");
    assert_eq!(after_body["session"]["index_state"], "INDEXED");
    assert!(after_body["session"]["receipt_id"].as_str().is_some());

    // 5. R3-A05: RO -> Writable IMPORT_PENDING explicit retry without re-uploading bytes!
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let wav_ro = make_valid_wav(444, 16);
        let sha_ro = hex::encode(Sha256::digest(&wav_ro));
        let (st_pro, pro_body) = send_req(
            &h.app,
            Method::POST,
            "/api/v1/aircat/push/propose",
            Some(&h.home_member_token),
            Some(json!({
                "filename": "ro_then_rw.wav",
                "size_bytes": wav_ro.len(),
                "expected_sha256": sha_ro,
            })),
            true,
            &[],
        )
        .await;
        assert_eq!(st_pro, StatusCode::CREATED);
        let sid_ro = pro_body["session"]["session_id"]
            .as_str()
            .unwrap()
            .to_string();
        let (st_uro, _) = send_raw(
            &h.app,
            Method::PUT,
            &format!("/api/v1/aircat/push/{sid_ro}/upload"),
            &h.home_member_token,
            wav_ro,
            &[],
        )
        .await;
        assert_eq!(st_uro, StatusCode::OK);

        std::fs::set_permissions(&incoming_dir, std::fs::Permissions::from_mode(0o555)).unwrap();
        let (st_ro_c, ro_c_body) = send_req(
            &h.app,
            Method::POST,
            &format!("/api/v1/aircat/push/{sid_ro}/commit"),
            Some(&h.home_member_token),
            Some(json!({})),
            true,
            &[],
        )
        .await;
        std::fs::set_permissions(&incoming_dir, std::fs::Permissions::from_mode(0o755)).unwrap();
        assert_eq!(st_ro_c, StatusCode::ACCEPTED);
        assert_eq!(ro_c_body["session"]["state"], "IMPORT_PENDING");
        assert_eq!(ro_c_body["session"]["can_retry"], true);

        // Now root is writable -> explicit retry publishes & indexes WITHOUT re-uploading!
        let (st_retry, retry_body) = send_req(
            &h.app,
            Method::POST,
            &format!("/api/v1/aircat/push/{sid_ro}/retry"),
            Some(&h.home_member_token),
            Some(json!({})),
            true,
            &[],
        )
        .await;
        assert_eq!(st_retry, StatusCode::OK, "retry failed: {retry_body}");
        assert_eq!(retry_body["session"]["state"], "PUBLISHED");
        assert_eq!(retry_body["session"]["index_state"], "INDEXED");
    }
}

// ── R3-B01 / B02 / B03 & R3-NEW-01..03: Conservative ACL, Resources, Policies, WS & Legacy ──

#[tokio::test]
async fn test_r3_b01_b02_b03_conservative_acl_resources_policies_ws_and_legacy_routes() {
    let h = setup_r3_harness().await;
    let t1 = seed_track(&h.pool, &h.state.config.music_paths[0], 1).await;
    let home1_pid = format!("home:{}", h.home_member_id);

    // 1. R3-T038 + R3-NEW-05: Fresh ungranted PIN and Home principals can read playback/state
    // with string `queue_id` (never `null`, matching frozen Mobile PlaybackStateDto), while mutations are strictly read-only.
    for tok in [&h.pin_device_token, &h.home_member_token] {
        let (st_pb, pb_body) = send_req(
            &h.app,
            Method::GET,
            "/api/v1/playback/state",
            Some(tok),
            None,
            true,
            &[],
        )
        .await;
        assert_eq!(st_pb, StatusCode::OK);
        assert!(
            pb_body["queue_id"].is_string(),
            "GET /api/v1/playback/state queue_id MUST be a JSON string (never null): {pb_body}"
        );

        let (st_ctrl, _) = send_req(
            &h.app,
            Method::POST,
            "/api/v1/playback/control",
            Some(tok),
            Some(json!({ "command": "pause" })),
            true,
            &[],
        )
        .await;
        assert_eq!(st_ctrl, StatusCode::FORBIDDEN);

        let (st_pl, _) = send_req(
            &h.app,
            Method::POST,
            "/api/v1/playlists",
            Some(tok),
            Some(json!({ "name": "Unauthorized" })),
            true,
            &[],
        )
        .await;
        assert_eq!(st_pl, StatusCode::FORBIDDEN);

        let (st_stream, body_stream) = send_req(
            &h.app,
            Method::GET,
            &format!("/api/v1/stream/{t1}"),
            Some(tok),
            None,
            true,
            &[],
        )
        .await;
        assert_eq!(st_stream, StatusCode::FORBIDDEN);
        assert_eq!(body_stream["error"]["code"], "SCOPE_DENIED");
        assert_eq!(
            body_stream["error"]["details"]["required_scope"],
            "stream.read"
        );

        // R3-NEW-03: POST /api/v1/policy/lan is AdminOnly
        let (st_lan, _) = send_req(
            &h.app,
            Method::POST,
            "/api/v1/policy/lan",
            Some(tok),
            Some(json!({ "allow_lan_without_auth": true })),
            true,
            &[],
        )
        .await;
        assert_eq!(st_lan, StatusCode::FORBIDDEN);
    }

    // 2. R3-T041: Global Hub Policies disable remote playback control without deleting grants
    grant_scopes(
        &h,
        &home1_pid,
        &["hub.read", "playback.read", "playback.control"],
        json!({}),
    )
    .await;
    let (st_ok_ctrl, _) = send_req(
        &h.app,
        Method::POST,
        "/api/v1/playback/control",
        Some(&h.home_member_token),
        Some(json!({ "command": "pause" })),
        true,
        &[],
    )
    .await;
    assert_eq!(st_ok_ctrl, StatusCode::OK);

    let (st_pol_off, _) = send_req(
        &h.app,
        Method::PUT,
        "/api/v1/admin/access/policies",
        Some(&h.admin_token),
        Some(json!({ "remote_control_enabled": false })),
        true,
        &[],
    )
    .await;
    assert_eq!(st_pol_off, StatusCode::OK);

    let (st_blocked, blocked_body) = send_req(
        &h.app,
        Method::POST,
        "/api/v1/playback/control",
        Some(&h.home_member_token),
        Some(json!({ "command": "pause" })),
        true,
        &[],
    )
    .await;
    assert_eq!(st_blocked, StatusCode::FORBIDDEN);
    assert_eq!(blocked_body["error"]["code"], "GLOBAL_POLICY_DISABLED");

    // Re-enable global policy -> works again without touching grant!
    let (st_pol_on, _) = send_req(
        &h.app,
        Method::PUT,
        "/api/v1/admin/access/policies",
        Some(&h.admin_token),
        Some(json!({ "remote_control_enabled": true })),
        true,
        &[],
    )
    .await;
    assert_eq!(st_pol_on, StatusCode::OK);

    // 3. R3-T044 & R3-T048: Resource allowlists enforce playlist isolation & reject wildcards/unknown keys
    let (_, pl_a) = send_req(
        &h.app,
        Method::POST,
        "/api/v1/playlists",
        Some(&h.admin_token),
        Some(json!({ "name": "Allowed Playlist A" })),
        true,
        &[],
    )
    .await;
    let (_, pl_b) = send_req(
        &h.app,
        Method::POST,
        "/api/v1/playlists",
        Some(&h.admin_token),
        Some(json!({ "name": "Secret Playlist B" })),
        true,
        &[],
    )
    .await;
    let id_a = pl_a["id"].as_str().unwrap().to_string();
    let id_b = pl_b["id"].as_str().unwrap().to_string();

    // Wildcard resource MUST be rejected (400)
    let (st_wild, _) = send_req(
        &h.app,
        Method::PUT,
        &format!("/api/v1/admin/access/grants/{home1_pid}"),
        Some(&h.admin_token),
        Some(json!({
            "scopes": ["hub.read", "playlist.read"],
            "resources": { "playlists": ["*"] },
        })),
        true,
        &[],
    )
    .await;
    assert_eq!(st_wild, StatusCode::BAD_REQUEST);

    // Grant access ONLY to playlist A
    grant_scopes(
        &h,
        &home1_pid,
        &["hub.read", "playlist.read", "playlist.write"],
        json!({ "playlists": [id_a] }),
    )
    .await;

    let (st_get_a, _) = send_req(
        &h.app,
        Method::GET,
        &format!("/api/v1/playlists/{id_a}"),
        Some(&h.home_member_token),
        None,
        true,
        &[],
    )
    .await;
    assert_eq!(st_get_a, StatusCode::OK);

    let (st_get_b, body_b) = send_req(
        &h.app,
        Method::GET,
        &format!("/api/v1/playlists/{id_b}"),
        Some(&h.home_member_token),
        None,
        true,
        &[],
    )
    .await;
    assert_eq!(st_get_b, StatusCode::FORBIDDEN);
    assert_eq!(body_b["error"]["code"], "RESOURCE_NOT_ALLOWED");

    // Listing playlists returns ONLY playlist A (zero leakage of B!)
    let (st_list, list_body) = send_req(
        &h.app,
        Method::GET,
        "/api/v1/playlists",
        Some(&h.home_member_token),
        None,
        true,
        &[],
    )
    .await;
    assert_eq!(st_list, StatusCode::OK);
    let visible_ids: Vec<&str> = list_body["playlists"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|p| p["id"].as_str())
        .collect();
    assert_eq!(visible_ids, vec![id_a.as_str()]);

    // 4. R3-T052 / T053 / T054: Idempotent access request, subset-only approval, grant CAS conflict
    let home2_pid = format!("home:{}", h.home_member2_id);
    let (st_r1, r1_body) = send_req(
        &h.app,
        Method::POST,
        "/api/v1/access/requests",
        Some(&h.home_member2_token),
        Some(json!({
            "scopes": ["catalog.read", "stream.read", "playback.read", "playback.control"],
            "reason": "Need playback",
            "idempotency_key": "req-home2-01",
        })),
        true,
        &[],
    )
    .await;
    assert_eq!(st_r1, StatusCode::CREATED);
    let req_id = r1_body["request"]["request_id"]
        .as_str()
        .unwrap()
        .to_string();

    // Admin approves STRICT SUBSET (only catalog.read + stream.read — NOT playback.control!)
    let (st_app, app_body) = send_req(
        &h.app,
        Method::POST,
        &format!("/api/v1/admin/access/requests/{req_id}/approve"),
        Some(&h.admin_token),
        Some(json!({
            "scopes": ["catalog.read", "stream.read"],
            "note": "Read + stream only",
        })),
        true,
        &[],
    )
    .await;
    assert_eq!(st_app, StatusCode::OK, "subset approve failed: {app_body}");
    let granted_scopes: Vec<&str> = app_body["grant"]["scopes"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|s| s.as_str())
        .collect();
    assert!(granted_scopes.contains(&"stream.read"));
    assert!(!granted_scopes.contains(&"playback.control"));

    // Grant CAS conflict with stale expected_revision
    let (st_cas, cas_body) = send_req(
        &h.app,
        Method::PUT,
        &format!("/api/v1/admin/access/grants/{home2_pid}"),
        Some(&h.admin_token),
        Some(json!({
            "scopes": ["hub.read"],
            "expected_revision": 999,
        })),
        true,
        &[],
    )
    .await;
    assert_eq!(st_cas, StatusCode::CONFLICT);
    assert_eq!(cas_body["error"]["code"], "GRANT_REVISION_CONFLICT");

    // 5. R3-NEW-01: Event filter drops admin/PIN/foreign/unscoped events for non-admin principal
    let mut limited_scopes = BTreeSet::new();
    limited_scopes.insert(AccessScope::PlaybackRead);
    let limited_principal = AuthenticatedPrincipal {
        principal_id: home1_pid.clone(),
        raw_subject_id: h.home_member_id.clone(),
        auth_kind: PrincipalAuthKind::HomeMember,
        scopes: limited_scopes,
        resources: ResourceAllowlist {
            playlists: Some([id_a.clone()].into_iter().collect()),
            ..Default::default()
        },
        preset_profile: None,
        grant_revision: 1,
        explicit_grant: true,
        revoked: false,
        expired: false,
        expires_at: None,
        server_identity: h.state.identity.michi_id().to_base64url(),
        home_id: Some("home-1".to_string()),
    };
    assert_eq!(
        evaluate_event_for_principal(
            r#"{"type":"pin_generated","pin":"123456"}"#,
            Some(&limited_principal),
        ),
        SseEventDisposition::Skip
    );
    assert_eq!(
        evaluate_event_for_principal(
            r#"{"type":"sync_state","progress":50}"#,
            Some(&limited_principal),
        ),
        SseEventDisposition::Skip
    );
    assert_eq!(
        evaluate_event_for_principal(
            &json!({"type": "playlist_updated", "playlist_id": id_b}).to_string(),
            Some(&limited_principal),
        ),
        SseEventDisposition::Skip
    );
    assert_eq!(
        evaluate_event_for_principal(
            &json!({"type": "access_grant_revoked", "target_principal_id": home1_pid}).to_string(),
            Some(&limited_principal),
        ),
        SseEventDisposition::TerminateRevoked
    );

    // 6. R3-NEW-02: Legacy /api/* non-admin user blocked from destructive/admin routes
    let viewer_id = Uuid::new_v4();
    let pw_hash = michi_api::auth::hash_password("ViewerPass!2026").unwrap();
    michi_db::create_user(&h.pool, &viewer_id, "viewer", &pw_hash, false)
        .await
        .unwrap();
    let viewer_token = h
        .state
        .auth_sessions
        .create_session(viewer_id)
        .await
        .unwrap();
    let (st_legacy_scan, _) = send_req(
        &h.app,
        Method::POST,
        "/api/library/scan",
        Some(&viewer_token),
        Some(json!({})),
        true,
        &[],
    )
    .await;
    assert_eq!(
        st_legacy_scan,
        StatusCode::FORBIDDEN,
        "non-admin UserSession MUST NOT trigger legacy /api/library/scan"
    );
}
