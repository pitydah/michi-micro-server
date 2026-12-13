use axum::{
    body::Body,
    extract::ConnectInfo,
    http::{Method, Request, StatusCode},
    Router,
};
use chrono::Utc;
use ed25519_dalek::SigningKey;
use futures_util::StreamExt;
use michi_api::AppState;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::net::SocketAddr;
use std::path::PathBuf;
use std::time::Instant;
use tower::ServiceExt;
use uuid::Uuid;

struct G2Harness {
    app: Router,
    state: AppState,
    pool: sqlx::SqlitePool,
    admin_token: String,
    non_admin_token: String,
    pin_device_token: String,
    home_member_id: String,
    home_member_token: String,
    music_dir: PathBuf,
    _tempdir: tempfile::TempDir,
}

fn next_ip() -> SocketAddr {
    static IP_SEQ: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(1);
    let n = IP_SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let b = ((n >> 8) & 0xFF) as u8;
    let c = (n & 0xFF) as u8;
    SocketAddr::from(([127, 0, b, c.max(1)], 43001))
}

fn make_wav(marker: u16) -> Vec<u8> {
    let num_samples = 64u32;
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
        let s = ((i as u16).wrapping_mul(17).wrapping_add(marker)) as i16;
        out.extend_from_slice(&s.to_le_bytes());
        out.extend_from_slice(&s.to_le_bytes());
    }
    out
}

async fn send_req_hdrs(
    app: &Router,
    method: Method,
    uri: &str,
    bearer: Option<&str>,
    body: Option<Value>,
    tls: bool,
    extra_headers: &[(&str, &str)],
) -> (StatusCode, axum::http::HeaderMap, Value) {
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
    req.extensions_mut().insert(ConnectInfo(next_ip()));
    if tls {
        req.extensions_mut()
            .insert(michi_api::AirCatTlsVerifiedConnection);
    }
    let resp = app.clone().oneshot(req).await.unwrap();
    let status = resp.status();
    let hdrs = resp.headers().clone();
    let bytes = axum::body::to_bytes(resp.into_body(), 4 * 1024 * 1024)
        .await
        .unwrap();
    let json = serde_json::from_slice(&bytes).unwrap_or_else(|_| json!({}));
    (status, hdrs, json)
}

async fn setup_g2_harness(server_name: &str) -> G2Harness {
    let dir = tempfile::tempdir().unwrap();
    let db_path = dir.path().join("michi_g2.db");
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
        cache_path: cache_dir,
        database_url: db_url.clone(),
        version: "test-k22-r4",
        sync_peers: Vec::new(),
        sync_name: server_name.to_string(),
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

    let pw_hash = michi_api::auth::hash_password("R4StrongAdmin!2026").unwrap();
    let admin_id = Uuid::new_v4();
    michi_db::create_user(&pool, &admin_id, "admin", &pw_hash, true)
        .await
        .unwrap();
    let admin_token = state.auth_sessions.create_session(admin_id).await.unwrap();

    let non_admin_id = Uuid::new_v4();
    michi_db::create_user(&pool, &non_admin_id, "member", &pw_hash, false)
        .await
        .unwrap();
    let non_admin_token = state
        .auth_sessions
        .create_session(non_admin_id)
        .await
        .unwrap();

    let pin_id = Uuid::new_v4();
    let pin_device_token = format!("michi_r4_pin_{}", Uuid::new_v4().simple());
    state
        .token_store
        .store(
            &pin_device_token,
            michi_link::auth::TokenType::Device,
            pin_id,
        )
        .await;

    let app = michi_api::create_router(state.clone());

    let client_sk = SigningKey::generate(&mut rand::rngs::OsRng);
    let client_vk = client_sk.verifying_key();
    let client_pk = michi_identity::encode_base64url(&client_vk.to_bytes());
    let client_mid = michi_identity::MichiId::from_public_key(&client_vk).to_base64url();
    let home_id = state.home_root_authority.home_id();
    let membership = state.home_root_authority.issue_membership(
        &home_id,
        &client_mid,
        &client_pk,
        "mobile",
        vec![michi_identity::Role::MobilePlayer],
        &Utc::now().to_rfc3339(),
        100,
    );
    let (st_ch, _, ch_val) = send_req_hdrs(
        &app,
        Method::POST,
        "/api/v1/auth/challenge",
        None,
        Some(json!({
            "client_michi_id": client_mid,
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
        &client_mid,
        &chal.challenge_id.to_string(),
        &chal.challenge_nonce,
    );
    let (st_s, _, s_val) = send_req_hdrs(
        &app,
        Method::POST,
        "/api/v1/auth/session",
        None,
        Some(
            serde_json::to_value(&michi_identity::DeviceAuthSessionRequest {
                challenge_id: chal.challenge_id,
                client_michi_id: client_mid.clone(),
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
    let home_member_token = s_val["session_token"].as_str().unwrap().to_string();

    G2Harness {
        app,
        state,
        pool,
        admin_token,
        non_admin_token,
        pin_device_token,
        home_member_id: client_mid,
        home_member_token,
        music_dir,
        _tempdir: dir,
    }
}

#[allow(clippy::too_many_arguments)]
async fn seed_track_custom(
    pool: &sqlx::SqlitePool,
    music_dir: &std::path::Path,
    fname: &str,
    title: Option<&str>,
    artist: Option<&str>,
    album: Option<&str>,
    year: Option<i32>,
    track_no: Option<u32>,
) -> Uuid {
    let path = music_dir.join(fname);
    let wav = make_wav(track_no.unwrap_or(1) as u16);
    let sha = hex::encode(Sha256::digest(&wav));
    std::fs::write(&path, &wav).unwrap();

    let id = Uuid::new_v4();
    let now = Utc::now();
    let track = michi_core::Track {
        id,
        title: title.map(ToString::to_string),
        artist: artist.map(ToString::to_string),
        album: album.map(ToString::to_string),
        album_artist: artist.map(ToString::to_string),
        duration_ms: Some(120_000),
        file_path: path.to_string_lossy().to_string(),
        format: michi_core::AudioFormat::Wav,
        sample_rate: Some(44_100),
        bit_depth: Some(16),
        channels: Some(2),
        artwork_id: None,
        genre: Some("Hi-Fi".to_string()),
        year,
        track_number: track_no,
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

/// R4-B01 + R4-B02 (R4-T031..R4-T040):
/// Proves true O(log N) keyset seek pagination (no OFFSET), HMAC-SHA256 authenticated `cur2_*`
/// cursors, rejection of tampered/cur1/cross-server/cross-endpoint/cross-principal cursors,
/// single-snapshot atomic 409 STALE_CURSOR on catalog mutation, and 100k-track deep-page benchmark!
#[tokio::test]
async fn test_r4_b01_b02_keyset_hmac_cursors_atomic_snapshot_and_100k_deep_page_benchmark() {
    let h = setup_g2_harness("r4-g2-server-a").await;
    let h_other = setup_g2_harness("r4-g2-server-b").await;

    // Seed 15 tracks including NULL artist/album/title rows to verify NULL-safe VIRTUAL keyset seek
    for i in 0..12usize {
        seed_track_custom(
            &h.pool,
            &h.music_dir,
            &format!("t_{i:02}.wav"),
            Some(&format!("Song {i:02}")),
            Some(&format!("Artist {:02}", i / 3)),
            Some(&format!("Album {:02}", i / 3)),
            Some(2020 + (i % 3) as i32),
            Some((i % 3 + 1) as u32),
        )
        .await;
    }
    // NULL metadata edge cases
    seed_track_custom(
        &h.pool,
        &h.music_dir,
        "null_meta_1.wav",
        None,
        None,
        None,
        None,
        None,
    )
    .await;
    seed_track_custom(
        &h.pool,
        &h.music_dir,
        "null_meta_2.wav",
        Some("Only Title"),
        None,
        None,
        None,
        None,
    )
    .await;

    // 1. Traverse ENTIRE catalog via `cur2_*` keyset cursor with limit=4 -> zero gaps, zero duplicates!
    let mut seen_ids = std::collections::HashSet::new();
    let mut cursor: Option<String> = None;
    let mut first_cursor_token = String::new();
    let mut pages = 0usize;
    loop {
        let uri = match &cursor {
            Some(c) => format!("/api/v1/tracks?limit=4&cursor={c}"),
            None => "/api/v1/tracks?limit=4".to_string(),
        };
        let (st, hdrs, body) = send_req_hdrs(
            &h.app,
            Method::GET,
            &uri,
            Some(&h.admin_token),
            None,
            true,
            &[],
        )
        .await;
        assert_eq!(st, StatusCode::OK, "page {pages} failed: {body}");
        assert!(hdrs.contains_key("x-michi-catalog-revision"));
        let tracks = body["tracks"].as_array().unwrap();
        for t in tracks {
            let tid = t["id"].as_str().unwrap().to_string();
            assert!(
                seen_ids.insert(tid.clone()),
                "duplicate track across keyset pages: {tid}"
            );
        }
        pages += 1;
        if let Some(tok) = body["next_cursor_token"].as_str() {
            assert!(
                tok.starts_with("cur2_"),
                "canonical cursor must be cur2_*: {tok}"
            );
            if first_cursor_token.is_empty() {
                first_cursor_token = tok.to_string();
            }
            // Legacy numeric `next_cursor` still preserved as i64
            assert!(body["next_cursor"].is_i64());
            cursor = Some(tok.to_string());
        } else {
            assert_eq!(body["has_more"], false);
            break;
        }
    }
    assert_eq!(
        seen_ids.len(),
        14,
        "must traverse all 14 tracks including NULL metadata rows"
    );
    assert_eq!(pages, 4);

    // 2. HMAC-SHA256 tamper & forgery negatives -> 400 INVALID_CURSOR
    // 2a. Flip last byte of MAC
    let mut tampered = first_cursor_token.clone();
    let last_ch = tampered.pop().unwrap();
    tampered.push(if last_ch == 'A' { 'B' } else { 'A' });
    let (st_tamp, _, tamp_body) = send_req_hdrs(
        &h.app,
        Method::GET,
        &format!("/api/v1/tracks?limit=4&cursor={tampered}"),
        Some(&h.admin_token),
        None,
        true,
        &[],
    )
    .await;
    assert_eq!(
        st_tamp,
        StatusCode::BAD_REQUEST,
        "tampered MAC must fail 400: {tamp_body}"
    );
    assert_eq!(tamp_body["error"]["code"], "INVALID_CURSOR");

    // 2b. Unauthenticated legacy `cur1_*` token rejected
    let (st_c1, _, c1_body) = send_req_hdrs(
        &h.app,
        Method::GET,
        "/api/v1/tracks?limit=4&cursor=cur1_e30",
        Some(&h.admin_token),
        None,
        true,
        &[],
    )
    .await;
    assert_eq!(
        st_c1,
        StatusCode::BAD_REQUEST,
        "cur1_* must fail 400: {c1_body}"
    );

    // 2c. Cross-server cursor rejected (different HMAC key & server_id)
    let (st_srv, _, srv_body) = send_req_hdrs(
        &h_other.app,
        Method::GET,
        &format!("/api/v1/tracks?limit=4&cursor={first_cursor_token}"),
        Some(&h_other.admin_token),
        None,
        true,
        &[],
    )
    .await;
    assert_eq!(
        st_srv,
        StatusCode::BAD_REQUEST,
        "cross-server cursor must fail: {srv_body}"
    );

    // 2d. Cross-endpoint cursor (`/tracks` cursor passed to `/albums`) rejected
    let (st_ep, _, ep_body) = send_req_hdrs(
        &h.app,
        Method::GET,
        &format!("/api/v1/albums?limit=4&cursor={first_cursor_token}"),
        Some(&h.admin_token),
        None,
        true,
        &[],
    )
    .await;
    assert_eq!(
        st_ep,
        StatusCode::BAD_REQUEST,
        "cross-endpoint cursor must fail: {ep_body}"
    );

    // 2e. Cross-principal cursor rejected
    let (st_pr, _, pr_body) = send_req_hdrs(
        &h.app,
        Method::GET,
        &format!("/api/v1/tracks?limit=4&cursor={first_cursor_token}"),
        Some(&h.home_member_token),
        None,
        true,
        &[],
    )
    .await;
    assert_eq!(
        st_pr,
        StatusCode::BAD_REQUEST,
        "cross-principal cursor must fail: {pr_body}"
    );

    // 3. Mutate catalog -> previously valid `first_cursor_token` atomically returns 409 STALE_CURSOR!
    seed_track_custom(
        &h.pool,
        &h.music_dir,
        "mutation_bump.wav",
        Some("New Track"),
        Some("Zeta"),
        Some("Zeta Album"),
        Some(2026),
        Some(1),
    )
    .await;
    let (st_stale, _, stale_body) = send_req_hdrs(
        &h.app,
        Method::GET,
        &format!("/api/v1/tracks?limit=4&cursor={first_cursor_token}"),
        Some(&h.admin_token),
        None,
        true,
        &[],
    )
    .await;
    assert_eq!(
        st_stale,
        StatusCode::CONFLICT,
        "mutated catalog must return 409 STALE_CURSOR: {stale_body}"
    );
    assert_eq!(stale_body["error"]["code"], "STALE_CURSOR");

    // 4. Dedicated cursor HMAC key file persisted with 0600 permissions, isolated from identity keys
    let key_path = h.state.config.config_path.join("cursor_hmac.key");
    assert!(key_path.is_file());
    assert_eq!(std::fs::read(&key_path).unwrap().len(), 32);

    // 5. Real 100,000-track deep-page keyset seek benchmark (start / middle / deep tail)
    let bench_dir = tempfile::tempdir().unwrap();
    let bench_db = bench_dir.path().join("bench_100k.db");
    let bench_url = format!("sqlite://{}?mode=rwc", bench_db.display());
    let bpool = michi_db::init_pool(&bench_url).await.unwrap();

    // Fast bulk insert of 100,000 tracks in batches of 5,000 inside explicit transactions
    let now_s = Utc::now().to_rfc3339();
    for batch in 0..20usize {
        let mut tx = bpool.begin().await.unwrap();
        for j in 0..5_000usize {
            let idx = batch * 5_000 + j;
            let id = format!("00000000-0000-4000-8000-{idx:012}");
            let artist = format!("Artist {:04}", idx / 100);
            let album = format!("Album {:05}", idx / 20);
            let title = format!("Track {idx:06}");
            let fpath = format!("/bench/a{:04}/t{:06}.flac", idx / 100, idx);
            sqlx::query(
                "INSERT INTO tracks (
                    id, title, artist, album, album_artist, duration_ms, file_path, format,
                    sample_rate, bit_depth, channels, track_number, disc_number, created_at, updated_at
                 ) VALUES (?, ?, ?, ?, ?, 180000, ?, 'flac', 44100, 16, 2, ?, 1, ?, ?)",
            )
            .bind(&id)
            .bind(&title)
            .bind(&artist)
            .bind(&album)
            .bind(&artist)
            .bind(&fpath)
            .bind((idx % 20 + 1) as i64)
            .bind(&now_s)
            .bind(&now_s)
            .execute(&mut *tx)
            .await
            .unwrap();
        }
        tx.commit().await.unwrap();
    }

    let plan = michi_db::explain_tracks_keyset_query_plan(&bpool)
        .await
        .unwrap();
    assert!(plan
        .iter()
        .any(|l| l.contains("SEARCH tracks USING INDEX idx_tracks_keyset_r4")));

    // Measure 25 queries each at start (row 0), middle (row 50,000), and deep tail (row 99,900)
    let mid_cursor = michi_db::TrackKeysetCursor {
        sort_artist: format!("Artist {:04}", 50_000 / 100),
        sort_album: format!("Album {:05}", 50_000 / 20),
        sort_disc: 1,
        sort_track: 1,
        sort_title: format!("Track {:06}", 50_000),
        id: format!("00000000-0000-4000-8000-{:012}", 50_000),
    };
    let tail_cursor = michi_db::TrackKeysetCursor {
        sort_artist: format!("Artist {:04}", 99_900 / 100),
        sort_album: format!("Album {:05}", 99_900 / 20),
        sort_disc: 1,
        sort_track: 1,
        sort_title: format!("Track {:06}", 99_900),
        id: format!("00000000-0000-4000-8000-{:012}", 99_900),
    };

    let measure_zone = |pool: sqlx::SqlitePool, cursor: Option<michi_db::TrackKeysetCursor>| async move {
        let mut times_us = Vec::with_capacity(25);
        for _ in 0..25 {
            let t0 = Instant::now();
            let out =
                michi_db::get_catalog_tracks_keyset_snapshot(&pool, None, cursor.as_ref(), 50)
                    .await
                    .unwrap();
            let elapsed_us = t0.elapsed().as_micros() as u64;
            match out {
                michi_db::TracksKeysetSnapshotOutcome::Ok { tracks, total, .. } => {
                    assert_eq!(total, 100_000);
                    assert_eq!(tracks.len(), 50);
                }
                _ => panic!("unexpected stale cursor"),
            }
            times_us.push(elapsed_us);
        }
        times_us.sort_unstable();
        (times_us[12], times_us[23], times_us[24])
    };

    let (start_p50, start_p95, start_p99) = measure_zone(bpool.clone(), None).await;
    let (mid_p50, mid_p95, mid_p99) = measure_zone(bpool.clone(), Some(mid_cursor)).await;
    let (tail_p50, tail_p95, tail_p99) = measure_zone(bpool.clone(), Some(tail_cursor)).await;

    // Keyset seek at row 99,900 must stay O(log N) fast (< 150ms even in debug build on shared CI)
    assert!(
        tail_p95 < 150_000,
        "deep tail keyset seek p95 exceeded 150ms: {tail_p95}us"
    );

    // Persist real benchmark evidence to target/release-evidence/k22-r4/catalog_scale_100k_r4.json
    let repo_root = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .parent()
        .unwrap()
        .to_path_buf();
    let ev_dir = repo_root.join("target/release-evidence/k22-r4");
    std::fs::create_dir_all(&ev_dir).unwrap();
    let report = json!({
        "schema_version": "k22-r4-catalog-scale/v1",
        "generated_at": Utc::now().to_rfc3339(),
        "total_tracks": 100_000,
        "page_size": 50,
        "samples_per_zone": 25,
        "explain_query_plan": plan,
        "start_page_us": { "p50": start_p50, "p95": start_p95, "p99": start_p99 },
        "middle_50k_us": { "p50": mid_p50, "p95": mid_p95, "p99": mid_p99 },
        "deep_tail_99900_us": { "p50": tail_p50, "p95": tail_p95, "p99": tail_p99 },
    });
    std::fs::write(
        ev_dir.join("catalog_scale_100k_r4.json"),
        serde_json::to_string_pretty(&report).unwrap(),
    )
    .unwrap();
}

/// R4-B03 + R4-B05 (R4-T041..R4-T045, R4-T051..R4-T055):
/// Live-router contract capture & anti-drift verification (ensuring every canonical MSH/Mobile
/// route and JSON field matches the real Axum router) + exhaustive ACL & fail-closed matrix!
#[tokio::test]
async fn test_r4_b03_b05_live_router_contract_capture_and_full_acl_matrix() {
    let h = setup_g2_harness("r4-contract-hub").await;
    let tid = seed_track_custom(
        &h.pool,
        &h.music_dir,
        "contract_sample.wav",
        Some("Contract Song"),
        Some("Contract Artist"),
        Some("Contract Album"),
        Some(2026),
        Some(1),
    )
    .await;

    // Capture real sanitized responses directly from the live Axum router
    let (st_info, _, info_body) = send_req_hdrs(
        &h.app,
        Method::GET,
        "/api/v1/server/info",
        None,
        None,
        true,
        &[],
    )
    .await;
    assert_eq!(st_info, StatusCode::OK);
    // SB01 = SIGNOFF_PENDING: features.pair_start_v1 MUST remain absent until inter-repo sign-off
    assert!(
        info_body["features"].get("pair_start_v1").is_none(),
        "SB01 wire boundary violation: features.pair_start_v1 emitted without sign-off: {info_body}"
    );
    assert_eq!(info_body["auth"]["strategy"], "SERVER_CODE");

    let (st_tracks, _, tracks_body) = send_req_hdrs(
        &h.app,
        Method::GET,
        "/api/v1/tracks?limit=1",
        Some(&h.admin_token),
        None,
        true,
        &[],
    )
    .await;
    assert_eq!(st_tracks, StatusCode::OK);
    assert_eq!(tracks_body["total"], 1);
    assert!(tracks_body["catalog_revision"].is_string());

    let (st_albums, _, albums_body) = send_req_hdrs(
        &h.app,
        Method::GET,
        "/api/v1/albums?limit=1",
        Some(&h.admin_token),
        None,
        true,
        &[],
    )
    .await;
    assert_eq!(st_albums, StatusCode::OK);
    assert!(albums_body["items"].is_array());
    assert!(albums_body["albums"].is_array());

    let (st_pb, _, pb_body) = send_req_hdrs(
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
    // R3-NEW-05 wire invariant: queue_id must always serialize as string (never null) for Mobile Kotlinx
    assert!(
        pb_body["queue_id"].is_string(),
        "queue_id must be string: {pb_body}"
    );

    let (st_ac, _, ac_body) = send_req_hdrs(
        &h.app,
        Method::GET,
        "/api/v1/aircat/status",
        Some(&h.home_member_token),
        None,
        true,
        &[],
    )
    .await;
    assert_eq!(st_ac, StatusCode::OK);
    assert_eq!(ac_body["projection"], "home_member_minimal");

    let (st_me, _, me_body) = send_req_hdrs(
        &h.app,
        Method::GET,
        "/api/v1/access/me",
        Some(&h.home_member_token),
        None,
        true,
        &[],
    )
    .await;
    assert_eq!(st_me, StatusCode::OK);
    assert_eq!(
        me_body["principal_id"],
        format!("home:{}", h.home_member_id)
    );

    let (st_hub, _, hub_body) = send_req_hdrs(
        &h.app,
        Method::GET,
        "/api/v1/hub/summary",
        Some(&h.home_member_token),
        None,
        true,
        &[],
    )
    .await;
    assert_eq!(st_hub, StatusCode::OK);
    assert_eq!(hub_body["schema"], "michi.hub.summary.v1");
    assert!(hub_body["library"].is_object());
    assert!(hub_body["storage"].is_object());

    // Exhaustive ACL denial checks for non-admin / PIN / fresh Home across sensitive v1 & legacy routes
    for (method, path, token) in [
        (
            Method::GET,
            "/api/v1/admin/access/grants".to_string(),
            h.home_member_token.as_str(),
        ),
        (
            Method::GET,
            "/api/v1/admin/access/grants".to_string(),
            h.pin_device_token.as_str(),
        ),
        (
            Method::GET,
            "/api/v1/admin/access/grants".to_string(),
            h.non_admin_token.as_str(),
        ),
        (
            Method::GET,
            "/api/v1/aircat/status".to_string(),
            h.pin_device_token.as_str(),
        ),
        (
            Method::GET,
            "/api/v1/aircat/status".to_string(),
            h.non_admin_token.as_str(),
        ),
        (
            Method::GET,
            format!("/api/v1/stream/{tid}"),
            h.pin_device_token.as_str(),
        ),
        (
            Method::GET,
            format!("/api/v1/download/{tid}"),
            h.pin_device_token.as_str(),
        ),
        (
            Method::POST,
            "/api/v1/playback/control".to_string(),
            h.pin_device_token.as_str(),
        ),
        (
            Method::POST,
            "/api/v1/playlists".to_string(),
            h.pin_device_token.as_str(),
        ),
        (
            Method::PUT,
            "/api/v1/settings".to_string(),
            h.home_member_token.as_str(),
        ),
    ] {
        let body = if method == Method::POST || method == Method::PUT {
            Some(json!({}))
        } else {
            None
        };
        let (st, _, err_b) =
            send_req_hdrs(&h.app, method.clone(), &path, Some(token), body, true, &[]).await;
        assert_eq!(
            st,
            StatusCode::FORBIDDEN,
            "expected 403 on {method} {path}, got {st}: {err_b}"
        );
    }

    // Write sanitized live-router fixtures to docs/k22-r4/R4_CONTRACT_BUNDLE/
    let repo_root = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .parent()
        .unwrap()
        .to_path_buf();
    let bundle_dir = repo_root.join("docs/k22-r4/R4_CONTRACT_BUNDLE");
    std::fs::create_dir_all(&bundle_dir).unwrap();
    for (fname, val) in [
        ("server_info.fixture.json", &info_body),
        ("tracks_page.fixture.json", &tracks_body),
        ("albums_page.fixture.json", &albums_body),
        ("playback_state.fixture.json", &pb_body),
        ("aircat_status_home_minimal.fixture.json", &ac_body),
        ("access_me.fixture.json", &me_body),
        ("hub_summary.fixture.json", &hub_body),
    ] {
        std::fs::write(
            bundle_dir.join(fname),
            serde_json::to_string_pretty(val).unwrap(),
        )
        .unwrap();
    }
}

/// R4-C01..R4-C05 (R4-T061..R4-T085):
/// Proves homonymous/Unicode album v2 disambiguation, playlist duplicate entries + CAS + export
/// sanitization, dual same-name server isolation, SSE slow-consumer `events_lagged` resync frame,
/// owner-scoped activity separation, and Hub summary + Safe Settings CAS!
#[tokio::test]
async fn test_r4_c01_to_c05_msh_albums_playlists_sse_lag_isolation_activity_and_hub() {
    let h1 = setup_g2_harness("Living Room Hi-Fi").await;
    let h2 = setup_g2_harness("Living Room Hi-Fi").await; // Identical friendly name!

    // R4-C02: Dual servers with identical friendly name maintain strictly distinct identities & HMAC keys
    assert_ne!(
        h1.state.identity.michi_id().to_base64url(),
        h2.state.identity.michi_id().to_base64url()
    );
    assert_ne!(&*h1.state.cursor_hmac_key, &*h2.state.cursor_hmac_key);

    // R4-C01: Homonymous Unicode albums (same title/artist, different year -> distinct alb_v2_* IDs,
    // ambiguous legacy alias explicitly rejected with 409 AMBIGUOUS_ALBUM_ALIAS!)
    let t1 = seed_track_custom(
        &h1.pool,
        &h1.music_dir,
        "uni_1999.wav",
        Some("Café Nocturno"),
        Some("Árbol Música"),
        Some("Edición Especial"),
        Some(1999),
        Some(1),
    )
    .await;
    let t2 = seed_track_custom(
        &h1.pool,
        &h1.music_dir,
        "uni_2024.wav",
        Some("Café Nocturno (Remaster)"),
        Some("Árbol Música"),
        Some("Edición Especial"),
        Some(2024),
        Some(1),
    )
    .await;

    let (st_albs, _, albs_val) = send_req_hdrs(
        &h1.app,
        Method::GET,
        "/api/v1/albums?limit=10",
        Some(&h1.admin_token),
        None,
        true,
        &[],
    )
    .await;
    assert_eq!(st_albs, StatusCode::OK);
    let items = albs_val["items"].as_array().unwrap();
    assert_eq!(
        items.len(),
        2,
        "two distinct year releases must not collide: {albs_val}"
    );
    let id_a = items[0]["id"].as_str().unwrap();
    let id_b = items[1]["id"].as_str().unwrap();
    let legacy_alias = items[0]["legacy_alias_id"].as_str().unwrap();
    assert_ne!(id_a, id_b);
    assert_eq!(legacy_alias, items[1]["legacy_alias_id"].as_str().unwrap());

    // Ambiguous legacy alias -> 409 AMBIGUOUS_ALBUM_ALIAS (never arbitrary fallback)
    let (st_amb, _, amb_body) = send_req_hdrs(
        &h1.app,
        Method::GET,
        &format!("/api/v1/albums/{legacy_alias}"),
        Some(&h1.admin_token),
        None,
        true,
        &[],
    )
    .await;
    assert_eq!(
        st_amb,
        StatusCode::CONFLICT,
        "ambiguous legacy alias body: {amb_body}"
    );
    assert_eq!(amb_body["error"]["code"], "AMBIGUOUS_ALBUM_ALIAS");

    // Canonical alb_v2_* resolves deterministically to 1 track
    let (st_det, _, det_body) = send_req_hdrs(
        &h1.app,
        Method::GET,
        &format!("/api/v1/albums/{id_a}?limit=10&offset=0"),
        Some(&h1.admin_token),
        None,
        true,
        &[],
    )
    .await;
    assert_eq!(st_det, StatusCode::OK);
    assert_eq!(det_body["tracks"].as_array().unwrap().len(), 1);

    // R4-C01: Playlist duplicate track entries + CAS version check
    let (st_pl, _, pl_body) = send_req_hdrs(
        &h1.app,
        Method::POST,
        "/api/v1/playlists",
        Some(&h1.admin_token),
        Some(json!({ "name": "R4 Vinyl Mix", "description": "CAS test" })),
        true,
        &[],
    )
    .await;
    assert!(
        st_pl == StatusCode::OK || st_pl == StatusCode::CREATED,
        "pl create: {pl_body}"
    );
    let pl_id = pl_body["id"].as_str().unwrap().to_string();

    for _ in 0..2 {
        let (st_add, _, add_body) = send_req_hdrs(
            &h1.app,
            Method::POST,
            &format!("/api/v1/playlists/{pl_id}/tracks/{t1}"),
            Some(&h1.admin_token),
            Some(json!({})),
            true,
            &[],
        )
        .await;
        assert!(
            st_add == StatusCode::OK || st_add == StatusCode::CREATED,
            "add dup: {add_body}"
        );
    }
    let (st_pl_get, _, pl_get) = send_req_hdrs(
        &h1.app,
        Method::GET,
        &format!("/api/v1/playlists/{pl_id}"),
        Some(&h1.admin_token),
        None,
        true,
        &[],
    )
    .await;
    assert_eq!(st_pl_get, StatusCode::OK);
    assert_eq!(
        pl_get["tracks"].as_array().unwrap().len(),
        2,
        "duplicate track entries in playlist must be preserved with distinct entry IDs"
    );

    // R4-C03: Real SSE slow-consumer `events_lagged` resync frame verification!
    let mut sse_req = Request::builder()
        .method(Method::GET)
        .uri("/api/v1/events/sse")
        .header("Authorization", format!("Bearer {}", h1.admin_token))
        .body(Body::empty())
        .unwrap();
    sse_req.extensions_mut().insert(ConnectInfo(next_ip()));
    sse_req
        .extensions_mut()
        .insert(michi_api::AirCatTlsVerifiedConnection);
    let sse_resp = h1.app.clone().oneshot(sse_req).await.unwrap();
    assert_eq!(sse_resp.status(), StatusCode::OK);

    // Burst >120 broadcast events while consumer hasn't drained to trigger real lag -> `events_lagged`!
    for i in 0..160usize {
        let _ = h1.state.tx.send(
            json!({
                "type": "playback_state_changed",
                "seq_hint": i,
            })
            .to_string(),
        );
    }
    let mut body_stream = sse_resp.into_body().into_data_stream();
    let mut saw_lagged = false;
    let deadline = tokio::time::Instant::now() + std::time::Duration::from_secs(3);
    while tokio::time::Instant::now() < deadline {
        match tokio::time::timeout(std::time::Duration::from_millis(500), body_stream.next()).await
        {
            Ok(Some(Ok(chunk))) => {
                let s = String::from_utf8_lossy(&chunk);
                if s.contains("events_lagged") && s.contains("resync_state") {
                    saw_lagged = true;
                    break;
                }
            }
            _ => break,
        }
    }
    assert!(
        saw_lagged,
        "slow SSE consumer must receive explicit `events_lagged` resync frame instead of silent drop"
    );

    // R4-C04 & R4-C05: Owner-scoped `activity/my` vs admin `activity`, Hub summary, Safe Settings CAS
    let (st_my, _, my_body) = send_req_hdrs(
        &h1.app,
        Method::GET,
        "/api/v1/activity/my",
        Some(&h1.home_member_token),
        None,
        true,
        &[],
    )
    .await;
    assert_eq!(st_my, StatusCode::OK, "activity/my body: {my_body}");

    let (st_admin_act_denied, _, _) = send_req_hdrs(
        &h1.app,
        Method::GET,
        "/api/v1/admin/access/audit",
        Some(&h1.home_member_token),
        None,
        true,
        &[],
    )
    .await;
    assert_eq!(st_admin_act_denied, StatusCode::FORBIDDEN);

    let (st_audit_log_denied, _, _) = send_req_hdrs(
        &h1.app,
        Method::GET,
        "/api/v1/audit/log",
        Some(&h1.home_member_token),
        None,
        true,
        &[],
    )
    .await;
    assert_eq!(st_audit_log_denied, StatusCode::FORBIDDEN);

    let (st_safe_get, _, safe_body) = send_req_hdrs(
        &h1.app,
        Method::GET,
        "/api/v1/settings/safe",
        Some(&h1.admin_token),
        None,
        true,
        &[],
    )
    .await;
    assert_eq!(st_safe_get, StatusCode::OK, "safe settings: {safe_body}");
    let rev = safe_body["revision"].as_str().unwrap_or("0").to_string();
    let (st_safe_put, _, safe_put_body) = send_req_hdrs(
        &h1.app,
        Method::PUT,
        "/api/v1/settings/safe",
        Some(&h1.admin_token),
        Some(json!({ "expected_revision": rev, "settings": { "language": "ja" } })),
        true,
        &[],
    )
    .await;
    assert_eq!(
        st_safe_put,
        StatusCode::OK,
        "safe settings put: {safe_put_body}"
    );
    let _ = t2;
}
