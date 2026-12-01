use std::path::PathBuf;
use std::sync::Arc;
use tokio::sync::Barrier;

struct TempDbGuard(PathBuf);

impl TempDbGuard {
    fn new(prefix: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("{prefix}_{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).expect("create temp db dir");
        Self(dir)
    }

    fn db_url(&self, file: &str) -> String {
        format!("sqlite://{}", self.0.join(file).display())
    }
}

impl Drop for TempDbGuard {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// Fase B1: Deterministic reproduction of SQLite extended error code 517
/// (`SQLITE_BUSY_SNAPSHOT`) on a real file-backed WAL SQLite database using two
/// independent pool connections synchronized by barriers.
#[tokio::test]
async fn b1_deterministic_repro_sqlite_517_deferred_snapshot_upgrade() {
    let tmp = TempDbGuard::new("michi_b1_517");
    let db_url = tmp.db_url("michi_b1.db");

    let pool = michi_db::init_pool_with_size(&db_url, 5)
        .await
        .expect("init WAL pool");

    let jm: String = sqlx::query_scalar("PRAGMA journal_mode")
        .fetch_one(&pool)
        .await
        .expect("pragma journal_mode");
    eprintln!("B1 journal_mode={jm}");
    assert_eq!(jm.to_ascii_lowercase(), "wal");

    let home_id = "home-b1-test";
    let dev_id = "dev-b1-target";
    let now = chrono::Utc::now().to_rfc3339();

    michi_db::upsert_home_member(
        &pool,
        &michi_db::PersistedHomeMember {
            device_michi_id: dev_id.to_string(),
            home_id: home_id.to_string(),
            device_public_key: "pk-b1".to_string(),
            device_name: "Mobile B1".to_string(),
            device_type: "mobile".to_string(),
            roles_json: "[\"mobile_player\"]".to_string(),
            membership_json: "{}".to_string(),
            serial: 1,
            issued_at: now.clone(),
            revoked: false,
            last_seen_at: now.clone(),
            created_at: now.clone(),
        },
    )
    .await
    .expect("seed home member");

    let b_after_select = Arc::new(Barrier::new(2));
    let b_after_commit = Arc::new(Barrier::new(2));

    let pool_a = pool.clone();
    let pool_b = pool.clone();
    let b1_a = b_after_select.clone();
    let b2_a = b_after_commit.clone();
    let b1_b = b_after_select.clone();
    let b2_b = b_after_commit.clone();
    let now_a = now.clone();
    let now_b = "2099-01-01T00:00:00Z".to_string();

    let (res_a, res_b) = tokio::join!(
        async move {
            // Replicates the exact buggy pattern in pre-fix `persist_home_revocation_transaction`:
            let mut tx = pool_a.begin().await.expect("begin deferred");
            let _existing: Option<(String,)> = sqlx::query_as(
                "SELECT id FROM home_revocations WHERE home_id = ? AND revoked_device_michi_id = ?",
            )
            .bind(home_id)
            .bind(dev_id)
            .fetch_optional(&mut *tx)
            .await
            .expect("select in deferred tx");

            // Snapshot S1 is now pinned on Conn A. Let Conn B mutate and commit.
            b1_a.wait().await;
            b2_a.wait().await;

            // Upgrading stale snapshot S1 -> write MUST fail with SQLite 517!
            let insert_res = sqlx::query(
                "INSERT INTO home_revocations (id, home_id, revoked_device_michi_id, revoked_at, reason, version, signature, signed_payload, created_at)
                 VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?)",
            )
            .bind("rev-b1-id")
            .bind(home_id)
            .bind(dev_id)
            .bind(&now_a)
            .bind("b1-repro")
            .bind(1i64)
            .bind("sig-b1")
            .bind("payload-b1")
            .bind(&now_a)
            .execute(&mut *tx)
            .await;

            drop(tx);
            insert_res
        },
        async move {
            b1_b.wait().await;
            let upd = michi_db::touch_home_member_last_seen(&pool_b, home_id, dev_id, &now_b).await;
            b2_b.wait().await;
            upd
        }
    );

    res_b.expect("Conn B touch_home_member_last_seen must commit");
    let err = res_a
        .expect_err("Conn A deferred write upgrade after WAL advance MUST fail with SQLite 517");
    let db_err = err
        .as_database_error()
        .expect("must be a SQLite database error");
    eprintln!(
        "B1 REPRODUCED: sqlite extended code={:?}, message={}",
        db_err.code(),
        db_err.message()
    );
    assert_eq!(
        db_err.code().as_deref(),
        Some("517"),
        "expected SQLITE_BUSY_SNAPSHOT (517), got code={:?} msg={}",
        db_err.code(),
        db_err.message()
    );
}

/// Fase B1b: Verify that `BEGIN IMMEDIATE` via SQLx `pool.begin_with("BEGIN IMMEDIATE")`
/// eliminates the 517 snapshot upgrade failure under the exact same concurrent writer barrier.
#[tokio::test]
async fn b1_begin_immediate_prevents_sqlite_517_under_concurrent_writer() {
    let tmp = TempDbGuard::new("michi_b1_imm");
    let db_url = tmp.db_url("michi_b1_imm.db");

    let pool = michi_db::init_pool_with_size(&db_url, 5)
        .await
        .expect("init WAL pool");

    let jm: String = sqlx::query_scalar("PRAGMA journal_mode")
        .fetch_one(&pool)
        .await
        .expect("pragma journal_mode");
    eprintln!("B1 journal_mode={jm}");
    assert_eq!(jm.to_ascii_lowercase(), "wal");

    let home_id = "home-b1-imm";
    let dev_id = "dev-b1-imm";
    let now = chrono::Utc::now().to_rfc3339();

    michi_db::upsert_home_member(
        &pool,
        &michi_db::PersistedHomeMember {
            device_michi_id: dev_id.to_string(),
            home_id: home_id.to_string(),
            device_public_key: "pk-b1".to_string(),
            device_name: "Mobile B1 Imm".to_string(),
            device_type: "mobile".to_string(),
            roles_json: "[\"mobile_player\"]".to_string(),
            membership_json: "{}".to_string(),
            serial: 1,
            issued_at: now.clone(),
            revoked: false,
            last_seen_at: now.clone(),
            created_at: now.clone(),
        },
    )
    .await
    .expect("seed home member");

    let b_after_select = Arc::new(Barrier::new(2));
    let pool_a = pool.clone();
    let pool_b = pool.clone();
    let b1_a = b_after_select.clone();
    let b1_b = b_after_select.clone();
    let now_a = now.clone();
    let now_b = "2099-01-01T00:00:00Z".to_string();

    let (res_a, res_b) = tokio::join!(
        async move {
            let mut tx = pool_a
                .begin_with("BEGIN IMMEDIATE")
                .await
                .expect("BEGIN IMMEDIATE");
            let _existing: Option<(String,)> = sqlx::query_as(
                "SELECT id FROM home_revocations WHERE home_id = ? AND revoked_device_michi_id = ?",
            )
            .bind(home_id)
            .bind(dev_id)
            .fetch_optional(&mut *tx)
            .await
            .expect("select under immediate lock");

            b1_a.wait().await;
            tokio::time::sleep(std::time::Duration::from_millis(25)).await;

            sqlx::query(
                "INSERT INTO home_revocations (id, home_id, revoked_device_michi_id, revoked_at, reason, version, signature, signed_payload, created_at)
                 VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?)",
            )
            .bind("rev-b1-imm-id")
            .bind(home_id)
            .bind(dev_id)
            .bind(&now_a)
            .bind("b1-imm")
            .bind(1i64)
            .bind("sig-b1-imm")
            .bind("payload-b1-imm")
            .bind(&now_a)
            .execute(&mut *tx)
            .await
            .expect("insert under immediate lock MUST NOT hit 517");

            tx.commit().await.expect("commit immediate tx");
        },
        async move {
            b1_b.wait().await;
            michi_db::touch_home_member_last_seen(&pool_b, home_id, dev_id, &now_b)
                .await
                .expect("Conn B waits for RESERVED lock and commits cleanly");
        }
    );

    let _ = (res_a, res_b);
}

/// Fase B2-DB: Prove that `persist_home_revocation_transaction` itself hits SQLite 517
/// under concurrent `touch_home_member_last_seen` writers (before Fase C fix) and succeeds
/// cleanly with zero 517 errors after Fase C fix.
#[tokio::test]
async fn b2_persist_home_revocation_under_concurrent_writers() {
    let tmp = TempDbGuard::new("michi_b2_writers");
    let db_url = tmp.db_url("michi_b2.db");

    let pool = michi_db::init_pool_with_size(&db_url, 5)
        .await
        .expect("init WAL pool");

    let home_id = "home-b2-writers";
    let base_now = chrono::Utc::now().to_rfc3339();
    for idx in 0..40 {
        let dev_id = format!("dev-b2-{idx}");
        michi_db::upsert_home_member(
            &pool,
            &michi_db::PersistedHomeMember {
                device_michi_id: dev_id,
                home_id: home_id.to_string(),
                device_public_key: format!("pk-{idx}"),
                device_name: format!("Mobile {idx}"),
                device_type: "mobile".to_string(),
                roles_json: "[\"mobile_player\"]".to_string(),
                membership_json: "{}".to_string(),
                serial: (idx + 1) as i64,
                issued_at: base_now.clone(),
                revoked: false,
                last_seen_at: base_now.clone(),
                created_at: base_now.clone(),
            },
        )
        .await
        .expect("seed member");
    }

    let stop = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let mut writer_handles = Vec::new();
    for w in 0..3 {
        let p = pool.clone();
        let s = stop.clone();
        writer_handles.push(tokio::spawn(async move {
            let mut tick = 0u64;
            while !s.load(std::sync::atomic::Ordering::Relaxed) {
                let target = format!("dev-b2-{}", (tick as usize + w) % 40);
                let ts = format!(
                    "2026-12-01T19:{:02}:{:02}.{:06}Z",
                    w,
                    (tick / 1000) % 60,
                    tick % 1_000_000
                );
                let _ = michi_db::touch_home_member_last_seen(&p, home_id, &target, &ts).await;
                tick += 1;
            }
        }));
    }

    let mut errors = Vec::new();
    for idx in 0..40 {
        let rev = michi_db::PersistedHomeRevocation {
            id: uuid::Uuid::new_v4().to_string(),
            home_id: home_id.to_string(),
            revoked_device_michi_id: format!("dev-b2-{idx}"),
            revoked_at: chrono::Utc::now().to_rfc3339(),
            reason: format!("concurrent-rev-{idx}"),
            version: 1,
            signature: format!("sig-{idx}"),
            signed_payload: format!("payload-{idx}"),
            created_at: chrono::Utc::now().to_rfc3339(),
        };
        if let Err(e) = michi_db::persist_home_revocation_transaction(&pool, &rev, &[]).await {
            errors.push((idx, e.to_string()));
        }
    }

    stop.store(true, std::sync::atomic::Ordering::Relaxed);
    for h in writer_handles {
        let _ = h.await;
    }

    assert!(
        errors.is_empty(),
        "persist_home_revocation_transaction failed under concurrent writers ({}/40 failed): {:?}",
        errors.len(),
        &errors[..errors.len().min(5)]
    );
}

/// Fase C3 + E1 (#16, #17): Atomic revocation updates `home_revocations`, `home_members.revoked = 1`,
/// `home_enrollment_requests.status = 'rejected'`, and `revocation_outbox` in one BEGIN IMMEDIATE tx,
/// and rolls back cleanly with ZERO partial writes on invalid input.
#[tokio::test]
async fn e1_atomic_revocation_and_zero_partial_writes_on_rollback() {
    let tmp = TempDbGuard::new("michi_e1_atomic");
    let db_url = tmp.db_url("michi_e1_atomic.db");
    let pool = michi_db::init_pool_with_size(&db_url, 5).await.unwrap();

    let home_id = "home-e1-atomic";
    let dev_id = "dev-e1-atomic";
    let now = chrono::Utc::now().to_rfc3339();
    let now_ms = chrono::Utc::now().timestamp_millis();

    michi_db::upsert_home_member(
        &pool,
        &michi_db::PersistedHomeMember {
            device_michi_id: dev_id.to_string(),
            home_id: home_id.to_string(),
            device_public_key: "pk-atomic".to_string(),
            device_name: "Mobile Atomic".to_string(),
            device_type: "mobile".to_string(),
            roles_json: "[\"mobile_player\"]".to_string(),
            membership_json: "{}".to_string(),
            serial: 2,
            issued_at: now.clone(),
            revoked: false,
            last_seen_at: now.clone(),
            created_at: now.clone(),
        },
    )
    .await
    .unwrap();

    let req_id = uuid::Uuid::new_v4().to_string();
    michi_db::create_home_enrollment_request_db(
        &pool,
        &michi_db::PersistedHomeEnrollment {
            request_id: req_id.clone(),
            home_id: home_id.to_string(),
            client_michi_id: dev_id.to_string(),
            client_public_key: "pk-atomic".to_string(),
            device_name: "Mobile Atomic".to_string(),
            device_type: "mobile".to_string(),
            requested_roles_json: "[\"mobile_player\"]".to_string(),
            claim_token_hash: "claim-hash".to_string(),
            status: "pending".to_string(),
            membership_json: None,
            created_at: now.clone(),
            expires_at: now.clone(),
            expires_at_ms: now_ms + 300_000,
            resolved_at: None,
        },
        now_ms,
        32,
    )
    .await
    .unwrap();

    let targets = vec![(
        "rx-living".to_string(),
        "rx-michi-1".to_string(),
        "http://127.0.0.1:8080".to_string(),
    )];

    // Invalid version (0) MUST fail before mutating any table (zero partial writes).
    let invalid_rev = michi_db::PersistedHomeRevocation {
        id: uuid::Uuid::new_v4().to_string(),
        home_id: home_id.to_string(),
        revoked_device_michi_id: dev_id.to_string(),
        revoked_at: now.clone(),
        reason: "invalid-v0".to_string(),
        version: 0,
        signature: "sig-0".to_string(),
        signed_payload: "payload-0".to_string(),
        created_at: now.clone(),
    };
    let err = michi_db::persist_home_revocation_transaction(&pool, &invalid_rev, &targets)
        .await
        .expect_err("version 0 must fail");
    assert!(!michi_db::is_db_error_transient_storage(&err));

    let member_before = michi_db::get_home_member_by_id(&pool, home_id, dev_id)
        .await
        .unwrap()
        .unwrap();
    assert!(
        !member_before.revoked,
        "failed tx must not mark member revoked"
    );
    let enroll_before = michi_db::get_home_enrollment_by_id_db(&pool, &req_id)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(enroll_before.status, "pending");
    assert!(michi_db::list_revocation_outbox_db(&pool, home_id)
        .await
        .unwrap()
        .is_empty());

    // Valid revocation MUST atomically update all 4 tables in one commit.
    let valid_rev = michi_db::PersistedHomeRevocation {
        id: uuid::Uuid::new_v4().to_string(),
        home_id: home_id.to_string(),
        revoked_device_michi_id: dev_id.to_string(),
        revoked_at: now.clone(),
        reason: "lost-phone".to_string(),
        version: 1,
        signature: "sig-v1".to_string(),
        signed_payload: "payload-v1".to_string(),
        created_at: now.clone(),
    };
    michi_db::persist_home_revocation_transaction(&pool, &valid_rev, &targets)
        .await
        .unwrap();

    assert!(michi_db::is_home_device_revoked_db(&pool, home_id, dev_id)
        .await
        .unwrap());
    let member_after = michi_db::get_home_member_by_id(&pool, home_id, dev_id)
        .await
        .unwrap()
        .unwrap();
    assert!(
        member_after.revoked,
        "home_members.revoked must be atomically set to 1"
    );
    let enroll_after = michi_db::get_home_enrollment_by_id_db(&pool, &req_id)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(
        enroll_after.status, "rejected",
        "pending enrollment must be atomically rejected"
    );
    let outbox = michi_db::list_revocation_outbox_db(&pool, home_id)
        .await
        .unwrap();
    assert_eq!(outbox.len(), 1);
    assert_eq!(outbox[0].status, "pending");
}

/// Fase C4 + E1 (#4, #5, #7, #18): Strict idempotency, ACK preservation on duplicate,
/// same-version equivocation rejection (different payload OR different signature),
/// monotonic version upgrade, non-monotonic downgrade rejection, and persistence across restart.
#[tokio::test]
async fn e1_idempotency_equivocation_ack_preservation_and_restart_monotonicity() {
    let tmp = TempDbGuard::new("michi_e1_idem");
    let db_url = tmp.db_url("michi_e1_idem.db");
    let pool = michi_db::init_pool_with_size(&db_url, 5).await.unwrap();

    let home_id = "home-e1-idem";
    let dev_id = "dev-e1-idem";
    let now = chrono::Utc::now().to_rfc3339();
    let targets = vec![(
        "rx-1".to_string(),
        "rx-michi-1".to_string(),
        "http://127.0.0.1:8080".to_string(),
    )];

    let rev_v1 = michi_db::PersistedHomeRevocation {
        id: uuid::Uuid::new_v4().to_string(),
        home_id: home_id.to_string(),
        revoked_device_michi_id: dev_id.to_string(),
        revoked_at: now.clone(),
        reason: "initial-v1".to_string(),
        version: 1,
        signature: "sig-v1".to_string(),
        signed_payload: "payload-v1".to_string(),
        created_at: now.clone(),
    };
    michi_db::persist_home_revocation_transaction(&pool, &rev_v1, &targets)
        .await
        .unwrap();

    // Mark outbox row acknowledged by receiver
    let outbox_before = michi_db::list_revocation_outbox_db(&pool, home_id)
        .await
        .unwrap();
    assert_eq!(outbox_before.len(), 1);
    michi_db::mark_revocation_outbox_acknowledged_db(&pool, &outbox_before[0].id)
        .await
        .unwrap();

    // 1. Identical duplicate v1 MUST succeed AND MUST NOT reset ACKed outbox status!
    let targets_with_second = vec![
        (
            "rx-1".to_string(),
            "rx-michi-1".to_string(),
            "http://127.0.0.1:8080".to_string(),
        ),
        (
            "rx-2".to_string(),
            "rx-michi-2".to_string(),
            "http://127.0.0.1:8081".to_string(),
        ),
    ];
    michi_db::persist_home_revocation_transaction(&pool, &rev_v1, &targets_with_second)
        .await
        .expect("identical duplicate must succeed");
    let outbox_after_dup = michi_db::list_revocation_outbox_db(&pool, home_id)
        .await
        .unwrap();
    assert_eq!(
        outbox_after_dup.len(),
        2,
        "must not duplicate rx-1, must add rx-2"
    );
    let rx1 = outbox_after_dup
        .iter()
        .find(|e| e.receiver_id == "rx-1")
        .unwrap();
    assert_eq!(
        rx1.status, "acknowledged",
        "idempotent duplicate MUST preserve receiver ACK state"
    );
    assert!(rx1.acknowledged_at.is_some());
    let rx2 = outbox_after_dup
        .iter()
        .find(|e| e.receiver_id == "rx-2")
        .unwrap();
    assert_eq!(rx2.status, "pending");

    // 2. Same version with DIFFERENT signature MUST be rejected (equivocation)
    let mut bad_sig = rev_v1.clone();
    bad_sig.signature = "sig-v1-tampered".to_string();
    let err_sig = michi_db::persist_home_revocation_transaction(&pool, &bad_sig, &targets)
        .await
        .expect_err("same version with different signature must fail");
    assert!(matches!(err_sig, michi_db::DbError::InvalidData(_)));

    // 3. Same version with DIFFERENT payload MUST be rejected (equivocation)
    let mut bad_payload = rev_v1.clone();
    bad_payload.signed_payload = "payload-v1-tampered".to_string();
    let err_payload = michi_db::persist_home_revocation_transaction(&pool, &bad_payload, &targets)
        .await
        .expect_err("same version with different payload must fail");
    assert!(matches!(err_payload, michi_db::DbError::InvalidData(_)));

    // 4. Higher version v2 MUST update monotonically and re-queue outbox
    let rev_v2 = michi_db::PersistedHomeRevocation {
        id: uuid::Uuid::new_v4().to_string(),
        home_id: home_id.to_string(),
        revoked_device_michi_id: dev_id.to_string(),
        revoked_at: now.clone(),
        reason: "upgraded-v2".to_string(),
        version: 2,
        signature: "sig-v2".to_string(),
        signed_payload: "payload-v2".to_string(),
        created_at: now.clone(),
    };
    michi_db::persist_home_revocation_transaction(&pool, &rev_v2, &targets)
        .await
        .expect("monotonic v2 upgrade must succeed");
    let outbox_after_v2 = michi_db::list_revocation_outbox_db(&pool, home_id)
        .await
        .unwrap();
    let rx1_v2 = outbox_after_v2
        .iter()
        .find(|e| e.receiver_id == "rx-1")
        .unwrap();
    assert_eq!(
        rx1_v2.status, "pending",
        "newer version must re-queue outbox"
    );
    assert!(rx1_v2.acknowledged_at.is_none());

    // 5. Simulate restart (close pool & reopen): v1 downgrade MUST still be rejected!
    pool.close().await;
    let pool2 = michi_db::init_pool_with_size(&db_url, 5).await.unwrap();
    let downgrade = michi_db::persist_home_revocation_transaction(&pool2, &rev_v1, &targets)
        .await
        .expect_err("older version v1 must remain rejected after restart");
    assert!(matches!(downgrade, michi_db::DbError::InvalidData(_)));
    let persisted = michi_db::list_home_revocations_db(&pool2, home_id)
        .await
        .unwrap();
    assert_eq!(persisted.len(), 1);
    assert_eq!(persisted[0].version, 2);
    assert_eq!(persisted[0].signature, "sig-v2");
}

/// Fase E1 (#3, #4, #7): 8-way concurrent `persist_or_issue_home_revocation_transaction`
/// racing with `approve_home_enrollment_atomic_db` and outbox updates.
#[tokio::test]
async fn e1_concurrent_duplicate_admin_revocations_and_approval_race() {
    let tmp = TempDbGuard::new("michi_e1_race");
    let db_url = tmp.db_url("michi_e1_race.db");
    let pool = michi_db::init_pool_with_size(&db_url, 5).await.unwrap();

    let home_id = "home-e1-race";
    let dev_id = "dev-e1-race";
    let now = chrono::Utc::now().to_rfc3339();
    let now_ms = chrono::Utc::now().timestamp_millis();
    let req_id = uuid::Uuid::new_v4().to_string();

    michi_db::create_home_enrollment_request_db(
        &pool,
        &michi_db::PersistedHomeEnrollment {
            request_id: req_id.clone(),
            home_id: home_id.to_string(),
            client_michi_id: dev_id.to_string(),
            client_public_key: "pk-race".to_string(),
            device_name: "Mobile Race".to_string(),
            device_type: "mobile".to_string(),
            requested_roles_json: "[\"mobile_player\"]".to_string(),
            claim_token_hash: "claim-race".to_string(),
            status: "pending".to_string(),
            membership_json: None,
            created_at: now.clone(),
            expires_at: now.clone(),
            expires_at_ms: now_ms + 300_000,
            resolved_at: None,
        },
        now_ms,
        32,
    )
    .await
    .unwrap();

    let targets = vec![(
        "rx-race".to_string(),
        "rx-michi-race".to_string(),
        "http://127.0.0.1:8080".to_string(),
    )];
    let barrier = Arc::new(Barrier::new(9));

    let mut handles = Vec::new();
    for i in 0..8 {
        let p = pool.clone();
        let b = barrier.clone();
        let t = targets.clone();
        handles.push(tokio::spawn(async move {
            b.wait().await;
            michi_db::persist_or_issue_home_revocation_transaction(
                &p,
                home_id,
                dev_id,
                &t,
                |version| {
                    let ts = chrono::Utc::now().to_rfc3339();
                    michi_db::PersistedHomeRevocation {
                        id: uuid::Uuid::new_v4().to_string(),
                        home_id: home_id.to_string(),
                        revoked_device_michi_id: dev_id.to_string(),
                        revoked_at: ts.clone(),
                        reason: format!("dup-admin-{i}"),
                        version,
                        signature: format!("sig-dup-{i}"),
                        signed_payload: format!("payload-dup-{i}"),
                        created_at: ts,
                    }
                },
            )
            .await
        }));
    }

    // 9th concurrent task: approve enrollment for the SAME device racing with the 8 revocations
    let p_app = pool.clone();
    let b_app = barrier.clone();
    let req_app = req_id.clone();
    let now_app = now.clone();
    let approve_handle = tokio::spawn(async move {
        b_app.wait().await;
        michi_db::approve_home_enrollment_atomic_db(
            &p_app,
            home_id,
            &req_app,
            now_ms,
            &now_app,
            300_000,
            |_row, serial| Ok((serial, "[\"mobile_player\"]".to_string(), "{}".to_string())),
        )
        .await
    });

    let mut canonical_sig: Option<String> = None;
    for h in handles {
        let res = h
            .await
            .expect("join")
            .expect("concurrent admin revocation must succeed without 517");
        assert_eq!(res.version, 1);
        match &canonical_sig {
            None => canonical_sig = Some(res.signature),
            Some(sig) => assert_eq!(
                sig, &res.signature,
                "all duplicate calls must converge on one canonical revocation"
            ),
        }
    }

    let approve_res = approve_handle.await.expect("join approve");
    // Approval either saw the revocation and failed with MemberRevoked/AlreadyResolved,
    // OR committed right before revocation and was immediately superseded by revoked=1!
    match approve_res {
        Ok(_) => {
            let m = michi_db::get_home_member_by_id(&pool, home_id, dev_id)
                .await
                .unwrap()
                .unwrap();
            assert!(
                m.revoked,
                "if approve won first, revocation must still mark member revoked=1"
            );
        }
        Err(michi_db::HomeEnrollmentDbError::MemberRevoked)
        | Err(michi_db::HomeEnrollmentDbError::AlreadyResolved) => {}
        Err(other) => panic!("unexpected approve error in race: {other:?}"),
    }

    let revs = michi_db::list_home_revocations_db(&pool, home_id)
        .await
        .unwrap();
    assert_eq!(revs.len(), 1);
    let outbox = michi_db::list_revocation_outbox_db(&pool, home_id)
        .await
        .unwrap();
    assert_eq!(
        outbox.len(),
        1,
        "must never create duplicate outbox entries"
    );
}

/// Fase C2 + E1 (#13, #14): External SQLite write lock held temporarily -> bounded retry succeeds
/// (incrementing `sqlite_write_retry_count()`); closed pool -> classified as transient storage error.
#[tokio::test]
async fn e1_transient_sqlite_busy_retry_and_closed_pool_classification() {
    use sqlx::sqlite::{SqliteConnectOptions, SqliteJournalMode, SqlitePoolOptions};
    use sqlx::Connection;
    use std::str::FromStr;

    let tmp = TempDbGuard::new("michi_e1_busy");
    let db_url = tmp.db_url("michi_e1_busy.db");

    // Initialize schema first
    let init = michi_db::init_pool_with_size(&db_url, 2).await.unwrap();
    init.close().await;

    // Create a short busy_timeout (20ms) pool so an external 120ms lock deterministically
    // triggers SQLITE_BUSY (5) and exercises our bounded retry loop!
    let short_opts = SqliteConnectOptions::from_str(&db_url)
        .unwrap()
        .journal_mode(SqliteJournalMode::Wal)
        .busy_timeout(std::time::Duration::from_millis(20));
    let short_pool = SqlitePoolOptions::new()
        .max_connections(2)
        .connect_with(short_opts.clone())
        .await
        .unwrap();

    // External connection acquires RESERVED write lock for 120ms
    let mut blocker = sqlx::SqliteConnection::connect_with(&short_opts)
        .await
        .unwrap();
    sqlx::query("BEGIN IMMEDIATE")
        .execute(&mut blocker)
        .await
        .unwrap();

    let retries_before = michi_db::sqlite_write_retry_count();
    let release_handle = tokio::spawn(async move {
        tokio::time::sleep(std::time::Duration::from_millis(120)).await;
        let _ = sqlx::query("ROLLBACK").execute(&mut blocker).await;
    });

    let now = chrono::Utc::now().to_rfc3339();
    let rev = michi_db::PersistedHomeRevocation {
        id: uuid::Uuid::new_v4().to_string(),
        home_id: "home-busy".to_string(),
        revoked_device_michi_id: "dev-busy".to_string(),
        revoked_at: now.clone(),
        reason: "busy-retry-test".to_string(),
        version: 1,
        signature: "sig-busy".to_string(),
        signed_payload: "payload-busy".to_string(),
        created_at: now,
    };
    michi_db::persist_home_revocation_transaction(&short_pool, &rev, &[])
        .await
        .expect("bounded retry must succeed once 120ms lock releases");
    release_handle.await.unwrap();

    let retries_after = michi_db::sqlite_write_retry_count();
    assert!(
        retries_after > retries_before,
        "expected bounded retry loop to execute at least once (before={retries_before}, after={retries_after})"
    );

    // Closed pool MUST fail closed and be classified as transient storage unavailability
    short_pool.close().await;
    let err = michi_db::persist_home_revocation_transaction(&short_pool, &rev, &[])
        .await
        .expect_err("closed pool must fail");
    assert!(
        michi_db::is_db_error_transient_storage(&err),
        "closed pool error must be classified as transient storage: {err}"
    );
}
