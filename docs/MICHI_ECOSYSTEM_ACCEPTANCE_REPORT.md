# Michi Ecosystem — Final Acceptance Report (KILLCRITIC R1.7.2)

**Date:** 2026-11-28  
**Author:** Antigravity / Gemini Neon (`pitydah/michi-micro-server` & `pitydah/michi-link`)

---

## 1. Frozen Baselines & CI Evidence

| Repository | Branch | Final SHA | CI Status |
|---|---|---|---|
| `pitydah/michi-link` | `main` | `c21692c8a47e6d141df8d3a26fed619a1cc531ff` | Run `46214512743`: **6/6 PASS** (`LINK_CONTRACT_LOCKED`) |
| `pitydah/michi-micro-server` | `refactor/killcritic-interop-r1` (PR #26, open) | *(R1.7.2 lockdown commit)* | R1.7.1 baseline `f7d0923e`: Run `46202484333` **23/23 PASS**; R1.7.2 remote CI & canonical OCI evidence recorded in Desktop report `30_R172_CI_FINAL_EVIDENCE.md` & `36_R172_FINAL_ACCEPTANCE_REPORT.md` |
| `pitydah/michi-music-mobile` (read-only) | `master` | `f07e53e8e07d84e25cf63e962f837842ed6cd3c1` | LOTE 05 CI `46203961122`: **9/9 PASS**; LOTE 06 in progress by OpenCode (not modified by Antigravity) |

---

## 2. Automated Verification Evidence (`pitydah/michi-micro-server`)

| Suite / Gate | Scope | Result |
|---|---|---|
| `interop_r1_7_2_lockdown_tests` | **R1.7.2 Lockdown**: all 12 ML-006 temporal/generation ordering scenarios, orthogonal `endpoint_advertised` vs `reachable`, `ScentStore` 1024 memory cap, fail-closed `/api/v1/diagnostics` on DB error, SSE/WS live revocation termination, remote library auth enforcement | **PASS** |
| `interop_r1_7_1_closure_tests` | **R1.7.1 Closure**: ML-006 serverless presence consumption, golden vector verification, strict anti-spoofing, Home revocation preservation | **PASS** |
| `michi-playback` unit & rollback tests + 30x stress | `MS-009` concurrent controllers + `R172-05` full `(play_order, play_order_pos, queue_index)` rollback on `RepeatMode::All` + `Shuffle` EOF, `Next`, `Previous`, `JumpToIndex` (30 consecutive stress runs under CPU contention) | **PASS** |
| `interop_r1_7_closure_cert_tests` | Endpoint PoP (`POST /api/v1/identity/prove`, golden vector, rate limit, zero perms), Whisker fast probe + 5s global anti-amplification cooldown, `queue_version == 0` precondition, `playback/state` `RwLock` barrier, concurrent Home clients + AirCat concurrent downloads + selective revocation | **PASS** |
| `interop_r1_6_discovery_cert_tests` | Live JSON Schema validation (`server-info`, `discovery-diagnostics`, `mdns-txt-record`), real IPv4 multicast `224.0.0.167`, real idempotent mDNS `_michi-link._tcp.local.`, two-process `michi-discovery-probe`, multi-boot restart, Server A vs Server B Home isolation, QR full origin & no-CORS, degraded queue controls, ecosystem peers | **PASS** |
| `interop_r1_5_tests` & `interop_r1_5_network_cert_tests` | Crypto doc gate, atomic jump/add-next, preconditions, playback parity/mute, strict TLS/SPKI matrix, multi-boot live schema validation | **PASS** |
| `interop_r1_4_tests` & `interop_r1_3_tests` | Unified queue coordinator, roster schema, receiver/device segregation, QR origin, volume grammar | **PASS** |
| `aircat_tests` | Real TLS/SPKI TCP handshake, manifest, authorize, Range/If-Range, mid-stream revocation, symlink/mutation rejection | **PASS** |
| `pre_mobile_reference_client_e2e` & `true_cross_repo_certification_test` | 19-phase independent network reference client + real Stream simulator cross-repo E2E | **PASS** |
| `web_ui_integrity_tests` & `check_webui_action_contracts.py` | WebUI integrity tests + action contract checks + i18n keys | **PASS** |
| `test_stream_contract_drift.py` & `test_zimaos_verifier.py` | Receiver `v1-lite` drift checks + ZimaOS App Store validation + compose validation | **PASS** |
| `cargo fmt --check` & `cargo clippy --workspace --all-targets -- -D warnings` | Full workspace formatting and zero-warning static analysis | **PASS** |
| **R1.7.2 Canonical OCI Container & Export Certification** | Immutable SHA-tagged `r1.7.2` OCI image built via recursive `git archive` from CI-green SHA, `.tar` + `.tar.sha256` checksum + real `docker load` verification, Stage A (no TLS) & Stage B (Lab TLS/SPKI) container smoke + multi-sample external `michi-discovery-probe` latency stats | **PASS** *(recorded in `31_R172_NETWORK_CERTIFICATION.md` & `32_R172_CANONICAL_IMAGE_MANIFEST.md`)* |

---

## 3. Explicit Non-Certified Physical Boundaries (Honesty Gate)

- `ANDROID_REAL_DEVICE_E2E = NOT_RUN` — physical Android phone against live LAN/ZimaOS Micro Server awaits operator physical run.
- `ZIMAOS_ANDROID_PHYSICAL_E2E = NOT_RUN` — physical ZimaOS appliance + physical Android phone awaits live hardware run.
- `ESP32_STREAM_PHYSICAL_E2E = NOT_RUN` — out of frozen R1.7.2 scope (simulator certified in R1.7).
- `PLAYER_LIVE_MICRO_R17_E2E = OUT_OF_SCOPE` — excluded from R1.7.2 frozen scope.
- `GHCR_PUBLIC_IMAGE_R172 = NOT_PUBLISHED` — canonical local OCI image + exportable `.tar` + `.tar.sha256` built and verified (`published_repo_digest: null`); publishing to GHCR and merging PR #26 await explicit user authorization.
