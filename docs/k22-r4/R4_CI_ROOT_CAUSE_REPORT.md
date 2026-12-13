# K22-R4 CI Root-Cause Report (`R4-A01`)

## 1. Incident Summary

- **PR**: [#35](https://github.com/pitydah/michi-micro-server/pull/35) (`k22-r3/main-integration-gate` -> `main`)
- **Failed GitHub Actions Run**: `47990415289` (Job `ci-rust` / ID `147221043756`, merge commit `75e470c9` with tree `69f57331` identical to branch commit `43f9989`)
- **Failing Test**: `interop_r1_7_3_1_security_tests::s731_fase_e_home_membership_anti_rollback_and_session_invalidation` at `crates/michi-api/tests/interop_r1_7_3_1_security_tests.rs:1947`
- **Observed Symptom**: `GET /api/v1/aircat/status` called by a freshly enrolled and authenticated Home member returned `403 Forbidden` instead of `200 OK`.

## 2. Root-Cause Analysis (`R3-DEF-01` + `R4-NEW-01`)

Two distinct defects interacted under GitHub Actions 2-vCPU runner contention:

1. **Conflation of Status Observation with Transfer Authority (`R3-DEF-01`)**:
   - `crates/michi-api/src/access.rs` mapped `GET /api/v1/aircat/status` to `RoutePolicy::RequireScope(AccessScope::AircatPull)` alongside transfer endpoints (`/api/v1/aircat/manifest`, `/api/v1/aircat/authorize`, `/api/v1/aircat/download/*`).
   - To make legacy tests pass, `home_enrollment_approve_handler` and `home_members_direct_enroll_handler` in `crates/michi-api/src/routes/v1/aircat.rs` called `materialize_home_role_grant(...)`, which silently auto-escalated freshly enrolled Home members to `aircat.pull`, `aircat.push`, `stream.read`, `playback.control`, and `queue.write` — violating conservative default grants (`R4-T002`) and hiding the authorization boundary defect.
   - Moreover, `GET /api/v1/aircat/status` returned global catalog `stats` and `pending_enrollments` counts even to non-admin Home members.

2. **Silent SQLite WAL Read-to-Write Upgrade Deadlock (`R4-NEW-01`)**:
   - `michi_db::upsert_device_access_grant` and `michi_db::revoke_device_access_grant` in `crates/michi-db/src/lib.rs` opened a deferred SQLite transaction (`pool.begin().await`), executed a `SELECT`, and then executed `INSERT ... ON CONFLICT DO UPDATE`.
   - Under SQLite WAL mode, upgrading a deferred read transaction to a write transaction while another connection holds a write lock (such as background startup tasks spawned by `AppState::new_with_identity` on a 2-vCPU CI runner) returns `SQLITE_BUSY` **immediately**, bypassing `busy_timeout`.
   - `materialize_home_role_grant` discarded the error with `let _ = michi_db::upsert_device_access_grant(...)`, leaving the freshly approved member with zero persisted grant rows and causing `GET /api/v1/aircat/status` to fail with `403 SCOPE_DENIED`.

## 3. Normative Resolution (Zero Security Weakening)

1. **Strict Separation of Status Observation vs Transfer Authority (`crates/michi-api/src/access.rs`, `auth.rs`, `routes/v1/aircat.rs`)**:
   - `GET /api/v1/aircat/status` now requires `AccessScope::HubRead` **AND** explicit `PrincipalAuthKind::HomeMember | PrincipalAuthKind::AdminUser` authentication in `v1_auth_middleware`.
   - `SERVER_CODE` (PIN), `LEGACY_QR`, and `NonAdminUser` remain strictly rejected with `403 HOME_SESSION_REQUIRED`, preserving `S731-T15/T16/T17/T20` and anti-rollback session invalidation (`s731_fase_e`).
   - `aircat_status_handler` returns a redacted minimal projection (`"projection": "home_member_minimal"`, `stats: null`, `pending_enrollments: null`) for non-admin Home members, exposing only `effective_aircat_pull_allowed` and `effective_aircat_push_allowed` (computed from both device scopes and live `GlobalHubPolicies`). Admins continue to receive `"projection": "admin_full"`.
   - Transfer routes (`/api/v1/aircat/manifest`, `/api/v1/aircat/authorize`, `/api/v1/aircat/download/*`) remain strictly gated by `AccessScope::AircatPull`, and AirCat Push remains strictly gated by `AccessScope::AircatPush`.

2. **Elimination of Implicit Role-to-Transfer Auto-Escalation (`R4-T002`)**:
   - Removed `materialize_home_role_grant` from `home_enrollment_approve_handler` and `home_members_direct_enroll_handler`.
   - Freshly enrolled Home members receive only conservative read defaults (`hub.read`, `catalog.read`, `playlist.read`, `playback.read`) until an admin explicitly assigns a grant via `PUT /api/v1/admin/access/grants/:principal_id`.
   - Updated the 9 legacy end-to-end integration tests (`interop_r1_tests.rs`, `interop_r1_1_tests.rs`, `interop_r1_4_tests.rs`, `interop_r1_5_network_cert_tests.rs`, `interop_r1_6_discovery_cert_tests.rs`, `interop_r1_7_3_pairing_recovery_tests.rs`, `interop_r1_7_3_2_convergence_tests.rs`, `interop_r1_7_closure_cert_tests.rs`, `pre_mobile_reference_client_e2e.rs`) that exercise AirCat downloads/playback/queue writes after enrollment to assert conservative pre-grant denial and issue explicit admin grants.

3. **SQLite WAL Write-Lock Serialization (`R4-NEW-01`)**:
   - Upgraded `upsert_device_access_grant` and `revoke_device_access_grant` in `crates/michi-db/src/lib.rs` to use `pool.begin_with("BEGIN IMMEDIATE").await` so SQLite respects `busy_timeout` cleanly under concurrent writes.

## 4. Verification Evidence

- `cargo test -p michi-api --test k22_r4_adversarial_tests test_r4_a01_home_aircat_status_minimal_projection_conservative_defaults_and_concurrent_grants`
- `cargo test -p michi-api --test interop_r1_7_3_1_security_tests`
- Full workspace `cargo fmt --all -- --check`, `cargo clippy --workspace --all-targets -- -D warnings`, and `cargo test --workspace`.
