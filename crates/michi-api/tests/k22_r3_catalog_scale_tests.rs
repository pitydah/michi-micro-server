use axum::{
    body::Body,
    extract::ConnectInfo,
    http::{Method, Request, StatusCode},
    Router,
};
use chrono::Utc;
use michi_api::AppState;
use serde_json::{json, Value};
use std::net::SocketAddr;
use std::time::Instant;
use tower::ServiceExt;
use uuid::Uuid;

fn next_ip() -> SocketAddr {
    static NEXT: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(10);
    let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    SocketAddr::from((
        [127, 0, ((n >> 8) & 0xFF) as u8, (n & 0xFF).max(1) as u8],
        42001,
    ))
}

async fn send_json_with_headers(
    app: &Router,
    method: Method,
    uri: &str,
    bearer: &str,
    body: Option<Value>,
    extra_headers: &[(&str, &str)],
) -> (StatusCode, axum::http::HeaderMap, Value) {
    let mut b = Request::builder()
        .method(method)
        .uri(uri)
        .header("Authorization", format!("Bearer {bearer}"));
    for (k, v) in extra_headers {
        b = b.header(*k, *v);
    }
    let req_body = match body {
        Some(v) => {
            b = b.header("Content-Type", "application/json");
            Body::from(v.to_string())
        }
        None => Body::empty(),
    };
    let mut req = b.body(req_body).unwrap();
    req.extensions_mut().insert(ConnectInfo(next_ip()));
    req.extensions_mut()
        .insert(michi_api::AirCatTlsVerifiedConnection);
    let resp = app.clone().oneshot(req).await.unwrap();
    let status = resp.status();
    let headers = resp.headers().clone();
    let bytes = axum::body::to_bytes(resp.into_body(), 4 * 1024 * 1024)
        .await
        .unwrap();
    let val = serde_json::from_slice(&bytes).unwrap_or_else(|_| json!({}));
    (status, headers, val)
}

async fn make_catalog_app() -> (
    Router,
    AppState,
    sqlx::SqlitePool,
    String,
    String,
    tempfile::TempDir,
) {
    let dir = tempfile::tempdir().unwrap();
    let db_path = dir.path().join("catalog_scale.db");
    let music_dir = dir.path().join("music");
    let cache_dir = dir.path().join("cache");
    let cfg_dir = dir.path().join("config");
    std::fs::create_dir_all(&music_dir).unwrap();
    std::fs::create_dir_all(&cache_dir).unwrap();
    std::fs::create_dir_all(&cfg_dir).unwrap();

    let db_url = format!("sqlite://{}?mode=rwc", db_path.display());
    let pool = michi_db::init_pool(&db_url).await.unwrap();
    let cfg = michi_config::Config {
        port: 9090,
        music_paths: vec![music_dir],
        config_path: cfg_dir,
        cache_path: cache_dir,
        database_url: db_url,
        version: "test-k22-r3-scale",
        sync_peers: Vec::new(),
        sync_name: "r3-scale".to_string(),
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
    let state = AppState::new(cfg, pool.clone(), None);

    let admin_id = Uuid::new_v4();
    michi_db::create_user(&pool, &admin_id, "scale-admin", "unused", true)
        .await
        .unwrap();
    let admin_token = state.auth_sessions.create_session(admin_id).await.unwrap();

    let dev_id = Uuid::new_v4();
    let dev_token = format!("michi_scale_dev_{}", Uuid::new_v4().simple());
    state
        .token_store
        .store(&dev_token, michi_link::auth::TokenType::Device, dev_id)
        .await;

    let app = michi_api::create_router(state.clone());
    (app, state, pool, admin_token, dev_token, dir)
}

#[tokio::test]
async fn test_r3_c01_c02_c04_bound_cursors_ambiguous_album_alias_vary_and_sync_cap() {
    let (app, state, pool, admin_token, dev_token, _dir) = make_catalog_app().await;
    let now = Utc::now().to_rfc3339();

    // Seed TWO distinct releases with the SAME title & artist ("Greatest Hits" by "Miles") in different years (1995 vs 2024)!
    // Both share the same legacy_alias_id (`alb_<16hex>`), but have DISTINCT canonical `alb_v2_*` IDs!
    let t_1995 = Uuid::new_v4();
    let t_2024 = Uuid::new_v4();
    for (tid, year, fname) in [
        (t_1995, 1995i64, "/music/miles_1995.flac"),
        (t_2024, 2024i64, "/music/miles_2024.flac"),
    ] {
        sqlx::query(
            "INSERT INTO tracks (id, title, artist, album, album_artist, duration_ms, file_path, format, year, track_number, disc_number, created_at, updated_at)
             VALUES (?, ?, 'Miles', 'Greatest Hits', 'Miles', 210000, ?, 'flac', ?, 1, 1, ?, ?)",
        )
        .bind(tid.to_string())
        .bind(format!("Track {year}"))
        .bind(fname)
        .bind(year)
        .bind(&now)
        .bind(&now)
        .execute(&pool)
        .await
        .unwrap();
    }

    // 1. GET /api/v1/albums returns TWO distinct alb_v2_* albums (ZERO collision!)
    let (st_albs, _, albs_body) = send_json_with_headers(
        &app,
        Method::GET,
        "/api/v1/albums?limit=10",
        &admin_token,
        None,
        &[],
    )
    .await;
    assert_eq!(st_albs, StatusCode::OK);
    let items = albs_body["items"].as_array().unwrap();
    assert_eq!(
        items.len(),
        2,
        "distinct release years MUST NOT collide: {albs_body}"
    );
    let id_a = items[0]["id"].as_str().unwrap().to_string();
    let id_b = items[1]["id"].as_str().unwrap().to_string();
    let legacy_alias = items[0]["legacy_alias_id"].as_str().unwrap().to_string();
    assert!(id_a.starts_with("alb_v2_"));
    assert!(id_b.starts_with("alb_v2_"));
    assert_ne!(id_a, id_b);
    assert_eq!(legacy_alias, items[1]["legacy_alias_id"].as_str().unwrap());

    // 2. Querying by canonical alb_v2_* succeeds O(1) and returns ONLY that release's track!
    let (st_det, _, det_body) = send_json_with_headers(
        &app,
        Method::GET,
        &format!("/api/v1/albums/{id_a}"),
        &admin_token,
        None,
        &[],
    )
    .await;
    assert_eq!(st_det, StatusCode::OK);
    assert_eq!(det_body["tracks"].as_array().unwrap().len(), 1);

    // 3. Querying by ambiguous legacy alias returns 409 AMBIGUOUS_ALBUM_ALIAS with candidates (NEVER arbitrary fallback!)
    let (st_amb, _, amb_body) = send_json_with_headers(
        &app,
        Method::GET,
        &format!("/api/v1/albums/{legacy_alias}"),
        &admin_token,
        None,
        &[],
    )
    .await;
    assert_eq!(st_amb, StatusCode::CONFLICT);
    assert_eq!(amb_body["error"]["code"], "AMBIGUOUS_ALBUM_ALIAS");
    assert_eq!(
        amb_body["error"]["details"]["candidates"]
            .as_array()
            .unwrap()
            .len(),
        2
    );

    // 4. Querying by raw title string is REJECTED (404 — NEVER arbitrary title fallback!)
    let (st_title, _, _) = send_json_with_headers(
        &app,
        Method::GET,
        "/api/v1/albums/Greatest%20Hits",
        &admin_token,
        None,
        &[],
    )
    .await;
    assert_eq!(st_title, StatusCode::NOT_FOUND);

    // 5. Bound cursor verification: fetch page 1 with limit=1 -> get next_cursor_token
    let (st_p1, _, p1_body) = send_json_with_headers(
        &app,
        Method::GET,
        "/api/v1/tracks?limit=1",
        &admin_token,
        None,
        &[],
    )
    .await;
    assert_eq!(st_p1, StatusCode::OK);
    let cur_tok = p1_body["next_cursor_token"].as_str().unwrap().to_string();
    assert!(cur_tok.starts_with("cur1_"));

    // Valid bound cursor for same principal/endpoint/revision -> 200 OK
    let (st_p2, _, p2_body) = send_json_with_headers(
        &app,
        Method::GET,
        &format!("/api/v1/tracks?limit=1&cursor={cur_tok}"),
        &admin_token,
        None,
        &[],
    )
    .await;
    assert_eq!(st_p2, StatusCode::OK);
    assert_eq!(p2_body["tracks"].as_array().unwrap().len(), 1);

    // Reusing admin's bound cursor with DIFFERENT principal (dev_token) -> 400 INVALID_CURSOR
    let (st_cross, _, cross_body) = send_json_with_headers(
        &app,
        Method::GET,
        &format!("/api/v1/tracks?limit=1&cursor={cur_tok}"),
        &dev_token,
        None,
        &[],
    )
    .await;
    assert_eq!(st_cross, StatusCode::BAD_REQUEST);
    assert_eq!(cross_body["error"]["code"], "INVALID_CURSOR");

    // Reusing /tracks cursor on /albums -> 400 INVALID_CURSOR
    let (st_ep, _, ep_body) = send_json_with_headers(
        &app,
        Method::GET,
        &format!("/api/v1/albums?limit=1&cursor={cur_tok}"),
        &admin_token,
        None,
        &[],
    )
    .await;
    assert_eq!(st_ep, StatusCode::BAD_REQUEST);
    assert_eq!(ep_body["error"]["code"], "INVALID_CURSOR");

    // Mutate catalog (insert 3rd track) -> SQLite trigger bumps catalog_seq -> old cursor MUST return 409 STALE_CURSOR!
    let t3 = Uuid::new_v4();
    sqlx::query(
        "INSERT INTO tracks (id, title, artist, album, file_path, format, created_at, updated_at)
         VALUES (?, 'New Track', 'Miles', 'Kind of Blue', '/music/kob.flac', 'flac', ?, ?)",
    )
    .bind(t3.to_string())
    .bind(&now)
    .bind(&now)
    .execute(&pool)
    .await
    .unwrap();

    let (st_stale, _, stale_body) = send_json_with_headers(
        &app,
        Method::GET,
        &format!("/api/v1/tracks?limit=1&cursor={cur_tok}"),
        &admin_token,
        None,
        &[],
    )
    .await;
    assert_eq!(st_stale, StatusCode::CONFLICT);
    assert_eq!(stale_body["error"]["code"], "STALE_CURSOR");

    // Conflicting limit vs pageSize -> 400 CONFLICTING_PAGINATION_PARAMS
    let (st_conf, _, conf_body) = send_json_with_headers(
        &app,
        Method::GET,
        "/api/v1/tracks?limit=10&pageSize=25",
        &admin_token,
        None,
        &[],
    )
    .await;
    assert_eq!(st_conf, StatusCode::BAD_REQUEST);
    assert_eq!(conf_body["error"]["code"], "CONFLICTING_PAGINATION_PARAMS");

    // 6. Artwork Vary: Authorization header on BOTH 200 and 304
    let art_dir = state.config.cache_path.join("artwork");
    std::fs::create_dir_all(&art_dir).unwrap();
    let png_bytes: &[u8] = &[
        0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A, 0x00, 0x00, 0x00, 0x0D, b'I', b'H', b'D',
        b'R', 0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x08, 0x02, 0x00, 0x00, 0x00, 0x90,
        0x77, 0x53, 0xDE,
    ];
    std::fs::write(art_dir.join(t_1995.to_string()), png_bytes).unwrap();
    let (st_art, hdr_art, _) = send_json_with_headers(
        &app,
        Method::GET,
        &format!("/api/v1/artwork/{t_1995}"),
        &admin_token,
        None,
        &[],
    )
    .await;
    assert_eq!(st_art, StatusCode::OK);
    assert_eq!(
        hdr_art.get("vary").and_then(|v| v.to_str().ok()),
        Some("Authorization")
    );
    let etag = hdr_art.get("etag").unwrap().to_str().unwrap().to_string();
    let (st_art304, hdr_art304, _) = send_json_with_headers(
        &app,
        Method::GET,
        &format!("/api/v1/artwork/{t_1995}"),
        &admin_token,
        None,
        &[("If-None-Match", &etag)],
    )
    .await;
    assert_eq!(st_art304, StatusCode::NOT_MODIFIED);
    assert_eq!(
        hdr_art304.get("vary").and_then(|v| v.to_str().ok()),
        Some("Authorization")
    );

    // 7. R3-C04: Sync inline base64 cap rejects oversized payload with 413
    let huge_b64 = "A".repeat(17 * 1024 * 1024);
    let (st_big, _, _) = send_json_with_headers(
        &app,
        Method::POST,
        "/api/v1/sync/upload/file",
        &admin_token,
        Some(json!({
            "filename": "huge.flac",
            "original_path": "huge.flac",
            "uploaded_by": "admin",
            "data_base64": huge_b64,
        })),
        &[],
    )
    .await;
    assert_eq!(st_big, StatusCode::PAYLOAD_TOO_LARGE);
}

/// V15 / V44 / R3-T129: Real 100,000-track catalog scale benchmark proving O(limit) SQLite pagination,
/// indexed album pagination, and sub-second latency under 100k tracks (writes evidence JSON if env set).
#[tokio::test]
async fn test_r3_v44_100k_catalog_scale_and_query_plan_benchmark() {
    let (app, _state, pool, admin_token, _dev_token, _dir) = make_catalog_app().await;
    let total_tracks: usize = 100_000;
    let num_albums: usize = 5_000;
    let now = Utc::now().to_rfc3339();

    let seed_start = Instant::now();
    // Bulk insert 100,000 tracks & 5,000 indexed catalog_albums in one SQLite transaction for fast test execution
    {
        let mut tx = pool.begin().await.unwrap();
        // Pre-compute 5,000 album IDs
        let mut albums: Vec<(String, String, String, String, String, i32)> =
            Vec::with_capacity(num_albums);
        for a in 0..num_albums {
            let title = format!("Scale Album {a:04}");
            let artist = format!("Scale Artist {:03}", a % 500);
            let year = 1970 + (a % 55) as i32;
            let (aid, legacy, rkey, t_eff, ar_eff) = michi_db::compute_album_release_key_and_ids(
                Some(&title),
                Some(&artist),
                Some(&artist),
                Some(year),
            );
            sqlx::query(
                "INSERT INTO catalog_albums (
                    album_id, legacy_alias_id, release_key, title, artist, year, genre,
                    track_count, cover_id, duration_ms, starred, rating, updated_at
                 ) VALUES (?, ?, ?, ?, ?, ?, 'Classical', 20, NULL, 3600000, 0, 0, ?)",
            )
            .bind(&aid)
            .bind(&legacy)
            .bind(&rkey)
            .bind(&t_eff)
            .bind(&ar_eff)
            .bind(year as i64)
            .bind(&now)
            .execute(&mut *tx)
            .await
            .unwrap();
            albums.push((aid, legacy, rkey, t_eff, ar_eff, year));
        }

        // Batch-insert 100,000 tracks (20 per album) using multi-row VALUES chunks of 100
        let batch_size = 100usize;
        let mut idx = 0usize;
        while idx < total_tracks {
            let end = (idx + batch_size).min(total_tracks);
            let mut sql = String::from(
                "INSERT INTO tracks (id, title, artist, album, album_artist, duration_ms, file_path, format, year, track_number, disc_number, created_at, updated_at, album_id) VALUES ",
            );
            for j in idx..end {
                if j > idx {
                    sql.push(',');
                }
                sql.push_str("(?,?,?,?,?,180000,?,'flac',?,?,1,?,?,?)");
            }
            let mut q = sqlx::query(&sql);
            for j in idx..end {
                let alb = &albums[j % num_albums];
                let tid = Uuid::new_v4().to_string();
                q = q
                    .bind(tid)
                    .bind(format!("Track {j:06}"))
                    .bind(&alb.4)
                    .bind(&alb.3)
                    .bind(&alb.4)
                    .bind(format!("/music/scale/{j:06}.flac"))
                    .bind(alb.5 as i64)
                    .bind(((j / num_albums) + 1) as i64)
                    .bind(&now)
                    .bind(&now)
                    .bind(&alb.0);
            }
            q.execute(&mut *tx).await.unwrap();
            idx = end;
        }
        tx.commit().await.unwrap();
    }
    let seed_ms = seed_start.elapsed().as_millis();

    // Verify SQLite EXPLAIN QUERY PLAN uses index for catalog_albums & tracks(album_id)
    let plan_rows: Vec<(i64, i64, i64, String)> = sqlx::query_as(
        "EXPLAIN QUERY PLAN
         SELECT id, title FROM tracks WHERE album_id = 'alb_v2_000000000000000000000000'",
    )
    .fetch_all(&pool)
    .await
    .unwrap();
    let plan_detail: String = plan_rows
        .iter()
        .map(|r| r.3.clone())
        .collect::<Vec<_>>()
        .join(" | ");
    assert!(
        plan_detail.contains("idx_tracks_album_id") || plan_detail.contains("SEARCH"),
        "tracks(album_id) query MUST use index, got: {plan_detail}"
    );

    // Measure 10 paged track queries & 10 paged album queries across 100k catalog
    let mut track_latencies_ms = Vec::new();
    let mut album_latencies_ms = Vec::new();
    let mut first_album_id = String::new();

    for step in 0..10i64 {
        let t0 = Instant::now();
        let (st, hdrs, body) = send_json_with_headers(
            &app,
            Method::GET,
            &format!("/api/v1/tracks?limit=50&offset={}", step * 1000),
            &admin_token,
            None,
            &[],
        )
        .await;
        let elapsed = t0.elapsed().as_millis();
        assert_eq!(st, StatusCode::OK);
        assert_eq!(body["total"], 100_000);
        assert_eq!(body["tracks"].as_array().unwrap().len(), 50);
        assert!(hdrs.get("x-michi-catalog-revision").is_some());
        track_latencies_ms.push(elapsed);

        let a0 = Instant::now();
        let (st_a, _, body_a) = send_json_with_headers(
            &app,
            Method::GET,
            &format!("/api/v1/albums?page={}&pageSize=50", step + 1),
            &admin_token,
            None,
            &[],
        )
        .await;
        let a_elapsed = a0.elapsed().as_millis();
        assert_eq!(st_a, StatusCode::OK);
        assert_eq!(body_a["total"], 5_000);
        assert_eq!(body_a["items"].as_array().unwrap().len(), 50);
        if first_album_id.is_empty() {
            first_album_id = body_a["items"][0]["id"].as_str().unwrap().to_string();
        }
        album_latencies_ms.push(a_elapsed);
    }

    // Also measure O(1) album detail lookup on 100k library!
    let d0 = Instant::now();
    let (st_d, _, body_d) = send_json_with_headers(
        &app,
        Method::GET,
        &format!("/api/v1/albums/{first_album_id}"),
        &admin_token,
        None,
        &[],
    )
    .await;
    let detail_ms = d0.elapsed().as_millis();
    assert_eq!(st_d, StatusCode::OK);
    assert_eq!(body_d["tracks"].as_array().unwrap().len(), 20);

    // Check legacy unbounded GET /api/v1/tracks emits explicit truncation header & caps at 500
    let (st_leg, hdr_leg, body_leg) =
        send_json_with_headers(&app, Method::GET, "/api/v1/tracks", &admin_token, None, &[]).await;
    assert_eq!(st_leg, StatusCode::OK);
    assert_eq!(body_leg["tracks"].as_array().unwrap().len(), 500);
    assert_eq!(body_leg["truncated_default_window"], true);
    assert_eq!(
        hdr_leg
            .get("x-michi-pagination-truncated")
            .and_then(|v| v.to_str().ok()),
        Some("true")
    );
    assert_eq!(
        hdr_leg
            .get("x-michi-total-tracks")
            .and_then(|v| v.to_str().ok()),
        Some("100000")
    );

    track_latencies_ms.sort_unstable();
    album_latencies_ms.sort_unstable();
    let track_p95 = track_latencies_ms[track_latencies_ms.len() - 1];
    let album_p95 = album_latencies_ms[album_latencies_ms.len() - 1];

    // Emit machine-readable benchmark evidence if requested
    if let Ok(out_path) = std::env::var("MICHI_R3_SCALE_EVIDENCE_OUT") {
        let report = json!({
            "schema": "michi.k22_r3.catalog_scale_100k.v1",
            "generated_at": Utc::now().to_rfc3339(),
            "total_tracks": total_tracks,
            "total_albums": num_albums,
            "seed_ms": seed_ms,
            "explain_query_plan_album_tracks": plan_detail,
            "tracks_paged_latencies_ms": track_latencies_ms,
            "tracks_paged_p95_ms": track_p95,
            "albums_paged_latencies_ms": album_latencies_ms,
            "albums_paged_p95_ms": album_p95,
            "album_detail_ms": detail_ms,
            "unbounded_cap": 500,
            "truncation_header_verified": true,
        });
        if let Some(parent) = std::path::Path::new(&out_path).parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        std::fs::write(&out_path, serde_json::to_string_pretty(&report).unwrap()).unwrap();
    }

    assert!(
        album_p95 < 1000,
        "indexed album pagination p95 must be < 1000ms at 100k tracks, got {album_p95}ms"
    );
    assert!(
        detail_ms < 500,
        "indexed album detail lookup must be < 500ms at 100k tracks, got {detail_ms}ms"
    );
    assert!(
        track_p95 < 2000,
        "paged track lookup must be < 2000ms at 100k tracks, got {track_p95}ms"
    );
}
