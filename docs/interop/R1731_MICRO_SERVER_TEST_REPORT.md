# Michi Micro Server — R1.7.3.1 Final Verification & Test Report (`R1731_MICRO_SERVER_TEST_REPORT.md`)

## 1. Automated Verification Matrix

| Category | Command / Suite | Verification Scope | Status |
|---|---|---|---|
| **Formatting** | `cargo fmt --all -- --check` | Full Rust workspace formatting | **PASS** |
| **Static Analysis** | `cargo clippy --workspace --all-targets -- -D warnings` | Zero warnings across all crates, bins, and tests | **PASS** |
| **Full Rust Workspace** | `cargo test --workspace` | All unit, DB, sync, discovery, AirCat, security, WebUI integrity, and interop suites | **PASS** (0 failed) |
| **R1.7.3.1 Security & Concurrency** | `cargo test -p michi-api --test interop_r1_7_3_1_security_tests` (`12/12`) | `S731-T01..T25` + `s731_fase_b_real_https_and_wss_upgrade_with_rustls_client` + `s731_fase_c_retry_after_header_on_429_rate_limit` + `s731_fase_e_home_membership_anti_rollback_and_session_invalidation` | **PASS** (`12/12`) |
| **R1.7.3 Pairing Recovery** | `cargo test -p michi-api --test interop_r1_7_3_pairing_recovery_tests` (`3/3`) | `MS01..MS23` PIN lifecycle, Home QR SVG, legacy QR, revocation | **PASS** (`3/3`) |
| **Prior Interop & AirCat Suites** | `aircat_tests`, `interop_r1_5_tests`, `interop_r1_6_discovery_cert_tests`, `interop_r1_7_1_closure_tests`, `interop_r1_7_2_lockdown_tests` | TLS/SPKI, original bytes, discovery, ML-006 presence, queue barriers, SSE revocation | **PASS** (`27/27`) |
| **WebUI Integrity & Contracts** | `web_ui_integrity_tests` (`34/34`) + `scripts/check_webui_action_contracts.py` (`88/88` actions, `9/9` locales, 192 keys) | Static AST, HTML/JS symbols, 300 Axum routes, i18n parity, zero silent catches | **PASS** |
| **Stream Contract Drift Gate** | `python3 scripts/test_stream_contract_drift.py` | OpenAPI & Michi Link JSON Schema parity | **PASS** (`44/44`) |
| **Chromium Browser E2E (HTTPS + WSS + QR + Visual Identity)** | `pytest -v tests/e2e/test_r173_pairing_browser_e2e.py` | Live `michi-server` binary HTTPS + real `wss://.../api/v1/events` auto-push PIN display without clicking Refresh + Home QR & Legacy QR `zbarimg`/`cv2` decode + Kotlin policy + visual identity check (favicon, cat logo, hero cat across 1440px, collapsed sidebar, 390px) | **PASS** (`1/1`) |
| **ZimaOS Verifier Suite** | `pytest -v tests/e2e/test_zimaos_verifier.py` | Store metadata, compose tag integrity, auth & adversarial verifier | **PASS** (`6/6`) |
| **POSIX Script Syntax** | `sh -n scripts/zimaos_upgrade_r1731_docker_run.sh scripts/zimaos_rollback_r1731_docker_run.sh` | ZimaOS shell compatibility | **PASS** |
| **Real Docker `docker run` Upgrade & Rollback (`S731-T22`, `S731-T23`)** | Live `R1.7.2 → R1.7.3.1` upgrade + `wss://` smoke + `full-with-config` rollback to `R1.7.2` | Tarball `sha256sum -c`, `docker load`, 18-step upgrade, persistent identity/SPKI, authenticated HTTPS `/aircat/status`, `wss://` upgrade inside container, rollback verification | **PASS** |
| **Remote GitHub Actions CI** | `ci.yml` (`workflow_dispatch` on `fix/r173-pairing-recovery`) | Full 23-job matrix (`ci-rust`, `ci-docker-amd64`, `ci-arm64-qemu`, `ci-web-ui-browser-e2e`, `ci-three-way-ecosystem`, `ci-upgrade-backup-restore`, `ci-release-gate`) | Recorded on final committed SHA |
| **Frontend Node (23/23) & Quiet Hi-Fi Chromium (216/216)** | N/A in this repo | Not part of `michi-micro-server` codebase (`crates/michi-api/static/` has no Node/Quiet Hi-Fi harness) | **NOT_APPLICABLE_IN_THIS_REPO** |
| **Physical ZimaOS (`192.168.31.69`) + Physical Android (`26dfb91d`) E2E** | Operator physical test | Blocked by absence of physical handset & read-only policy on live ZimaOS | **NOT_RUN** |

## 2. Honesty & Separation of Verification Domains
- `NOT_RUN` and `NOT_APPLICABLE_IN_THIS_REPO` are **never** counted as `PASS`.
- All TLS, WSS, QR, and Docker results come from real live processes, real ECDSA CA chains, real Chromium, real `zbarimg`, and real `docker run` containers — zero mocked TLS or fabricated pass outcomes.
