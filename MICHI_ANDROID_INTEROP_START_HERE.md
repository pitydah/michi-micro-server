# MICHI MICRO SERVER ↔ MICHI MUSIC MOBILE — START HERE (R1.7.2 Final Lockdown)

> **HONESTY BOUNDARY — READ FIRST**
> - `LINK_IMPLEMENTATION_COMPLETE = YES` | `LINK_CONTRACT_LOCKED = YES` | `LINK_CI_PASS = YES` (`pitydah/michi-link` `main` @ `c21692c8a47e6d141df8d3a26fed619a1cc531ff`, CI `46214512743` **6/6 PASS** — includes `ML-006` serverless Mobile presence, Kotlin–Rust Unicode canonicalization vectors, and deterministic temporal ordering).
> - `SERVER_IMPLEMENTATION_COMPLETE = YES` (`pitydah/michi-micro-server` `refactor/killcritic-interop-r1`, PR #26 — `MS-009` + RepeatAll/Shuffle EOF/Next/Previous/Jump rollback, `ML-006` temporal ordering + orthogonal `endpoint_advertised`/`reachable`, fail-closed diagnostics on revocation-store failure, SSE/WS revocation termination, PoP 4096-origin cap, recursive clean-tree `MS-010` OCI provenance, hardened Lab & ZimaOS R1.7.2 Modality A/B + preflight + rollback).
> - `MICHI_MUSIC_MOBILE_INTEROP_IMPLEMENTATION = LOTE_05_CI_GREEN_LOTE_06_IN_PROGRESS` (read-only baseline `pitydah/michi-music-mobile` @ `f07e53e8e07d84e25cf63e962f837842ed6cd3c1`, CI `46203961122` 9/9 PASS; OpenCode is sole authorized Mobile developer).
> - `ANDROID_REAL_DEVICE_E2E = NOT_RUN`
> - `ZIMAOS_ANDROID_PHYSICAL_E2E = NOT_RUN`
>
> **Michi Micro Server** and **Michi Link** are hardened and certified at **KILLCRITIC R1.6 (`Zero-Configuration Discovery, Deployment & Ecosystem Readiness`)** while preserving 100% of R1–R1.5 contracts. A fresh Michi Micro Server installation starts advertising automatically on a supported LAN via **Whisker UDP multicast (`224.0.0.167:53318`)** and **idempotent mDNS/DNS-SD (`_michi-link._tcp.local.`)** with zero manual IP setup and zero authentication required for discovery, while keeping mandatory HTTPS/SPKI + Home Membership + AirCat Strict fail-closed for protected operations.

---

## 1. Authoritative Reading Order for OpenCode

1. **[`interop/mobile-readiness/README.md`](interop/mobile-readiness/README.md)** — Package map, non-negotiable security invariants, and verification boundary.
2. **[`interop/mobile-readiness/CONTRACT_INDEX.md`](interop/mobile-readiness/CONTRACT_INDEX.md)** — Exact JSON Schemas and golden vectors pinned in `vendor/michi-link` (`29694930925a423d87912810759f4275da707e41`, CI `46182646555` 6/6 PASS).
3. **[`interop/mobile-readiness/DISCOVERY.md`](interop/mobile-readiness/DISCOVERY.md)** — **R1.6 Zero-Configuration Discovery**: production Whisker announcer (`0s/2s/5s` burst, `IP_MULTICAST_IF`, LAN NIC selection), idempotent mDNS `_michi-link._tcp.local.` secret-free TXT, `/api/v1/discovery/status`, Docker `network_mode: host` vs bridge, and orthogonal ecosystem peer states.
4. **[`interop/mobile-readiness/ENDPOINT_MATRIX.md`](interop/mobile-readiness/ENDPOINT_MATRIX.md)** — Every HTTP/HTTPS endpoint, transport requirement, auth mode, headers, preconditions, and status codes (incl. R1.6 `GET /api/v1/discovery/status` and extended `/api/v1/server/info`).
5. **[`interop/mobile-readiness/AUTH_STATE_MACHINE.md`](interop/mobile-readiness/AUTH_STATE_MACHINE.md)** — Byte-exact Home crypto transcripts (`michi-link-*`), single-active-session rotation, R1.6 multi-server same-Home session isolation, AirCat session expiry vs revocation policy, and multi-boot reconnect.
6. **[`interop/mobile-readiness/TLS_TRUST.md`](interop/mobile-readiness/TLS_TRUST.md)** — Public HTTP discovery vs mandatory HTTPS (`pinnedBaseUrl`), OkHttp SPKI pinning (`sha256/<44-char-base64>`), cert renewal vs key rotation, and dual-CA truth semantics.
7. **[`interop/mobile-readiness/AIRCAT.md`](interop/mobile-readiness/AIRCAT.md)** — AirCat Strict v1 (`michi.aircat.original.v1`): 5-flag capability gate, manifest, signed grant (`MICHI-AIRCAT-GRANT-V1`), replay defense, original download, and `Range`/`If-Range` resume.
8. **[`interop/mobile-readiness/MICHI_CONTROL.md`](interop/mobile-readiness/MICHI_CONTROL.md)** — Playback Control parity, truthful lifecycle, unified `ActiveQueueCoordinator` (`RwLock` coherent read barrier + degraded control guards), and Home Roster v1.
9. **[`interop/mobile-readiness/ERRORS.md`](interop/mobile-readiness/ERRORS.md)** — Complete error envelope and client handling rules.
10. **[`interop/mobile-readiness/ANDROID_IMPLEMENTATION_HANDOFF.md`](interop/mobile-readiness/ANDROID_IMPLEMENTATION_HANDOFF.md)** — Delta checklist for OpenCode (Whisker + Android `NsdManager` mDNS + R1.5/R1.6 consumer adoption).
11. **[`docs/ANDROID_INTEROP_READINESS_R1_6.md`](docs/ANDROID_INTEROP_READINESS_R1_6.md)** — R1.6 zero-config discovery architecture, CachyOS Fish-shell `michi-discovery-probe` CLI guide, and Level E physical acceptance recipe.
12. **[`docs/MICHI_ECOSYSTEM_INTEROP_FINAL.md`](docs/MICHI_ECOSYSTEM_INTEROP_FINAL.md)**, **[`docs/MICHI_ECOSYSTEM_COMPATIBILITY_MATRIX.md`](docs/MICHI_ECOSYSTEM_COMPATIBILITY_MATRIX.md)**, **[`docs/MICHI_ECOSYSTEM_INSTALLATION_RUNBOOK.md`](docs/MICHI_ECOSYSTEM_INSTALLATION_RUNBOOK.md)**, and **[`docs/MICHI_ECOSYSTEM_ACCEPTANCE_REPORT.md`](docs/MICHI_ECOSYSTEM_ACCEPTANCE_REPORT.md)** — R1.7 Final Ecosystem Closure, Compatibility Matrix, Isolated Lab/ZimaOS Installation Runbook, and Acceptance Report.

---

## 2. Frozen Baseline Commits & Artifacts (R1.7.2 Lockdown)

| Component | Repository / Path | Status |
| --- | --- | --- |
| Normative Contracts & Schemas | `pitydah/michi-link` (`main` @ `c21692c8a47e6d141df8d3a26fed619a1cc531ff`, vendored at `vendor/michi-link`) | Locked R1.7.2 (CI `46214512743` 6/6 PASS) |
| Server Implementation | `pitydah/michi-micro-server` (`refactor/killcritic-interop-r1`, PR #26) | Locked R1.7.2 Server-Ready |
| Independent LAN Diagnostic CLI | `crates/michi-connect/src/bin/michi-discovery-probe.rs` | Real Whisker + mDNS + HTTP + Ed25519 PoP probe (`json`/`markdown`) |
| R1.7.2 Final Lockdown Suite | `crates/michi-api/tests/interop_r1_7_2_lockdown_tests.rs` | 3/3 PASS (12 ML-006 ordering scenarios, orthogonal reachability & fail-closed diagnostics, SSE revocation termination) |
| R1.7.1 Closure Suite | `crates/michi-api/tests/interop_r1_7_1_closure_tests.rs` | 2/2 PASS (9 ML-006 presence scenarios + PoP 4096-origin cap + mDNS-disabled fast probe) |
| R1.7 Closure Certification Suite | `crates/michi-api/tests/interop_r1_7_closure_cert_tests.rs` | 4/4 PASS (Endpoint PoP, Fast Probe Anti-Amp, `queue_version=0`, Concurrent Home/AirCat) |
| R1.6 Discovery, Multi-Process, Multi-Boot & Consistency Suite | `crates/michi-api/tests/interop_r1_6_discovery_cert_tests.rs` | 5/5 PASS (Levels A, B, D + R16-07..10) |
| R1.5 Contract Closure, Preconditions, Parity & Recovery Suite | `crates/michi-api/tests/interop_r1_5_tests.rs` | 6/6 PASS (+ 30x MS-009 stress regression) |
| R1.5 Real Network, Strict TLS/SPKI Matrix & Multi-Boot Suite | `crates/michi-api/tests/interop_r1_5_network_cert_tests.rs` | 3/3 PASS (live JSON Schema validated) |
| Independent 19-Phase Network Reference Client | `crates/michi-api/tests/pre_mobile_reference_client_e2e.rs` | Emits `target/release-evidence/pre-mobile-reference-client-receipt.json` |
| Isolated Joint Lab, ZimaOS R1.7.2 Compose & OCI Builder | `deploy/lab/docker-compose.lab.yml`, `deploy/zimaos/docker-compose.zimaos-r172-lab.yml`, `scripts/setup_interop_lab.sh`, `scripts/zimaos_preflight_r172.sh`, `scripts/build_r17_release_image.sh`, `docs/ZIMAOS_ROLLBACK.md` | Canonical clean-tree OCI image + tarball + `.sha256` + preflight + rollback |
| Consumer Android App | `pitydah/michi-music-mobile` (`f07e53e8e07d84e25cf63e962f837842ed6cd3c1`, read-only) | LOTE 05 CI `46203961122` 9/9 PASS (OpenCode LOTE 06 active) |

---

## 3. Non-Negotiable Client Rules (Zero Exceptions)

1. **Identity First**: Always verify `identity_scheme == "ed25519-blake3-v1"` and `base64urlNoPad(BLAKE3(base64urlDecode(public_key))) == michi_id` before trusting any server. Never confuse `server_id` (UUID), `server_boot_id` (ephemeral runtime UUID v4), `michi_home_id` (43-char Home Root ID), `receiver_id`, and `michi_id` (43-char Base64URL).
2. **HTTPS Only for Home & AirCat**: Never send enrollment, Home auth, `michi_home_*` bearer tokens, or AirCat traffic over cleartext HTTP. Never use trust-all `X509TrustManager` or permissive `HostnameVerifier`. Always combine standard X.509 validation with SPKI pinning (`sha256/<44-char-base64>`) and reject HTTPS→HTTP redirects.
3. **Canonical Headers**: Send the client's 43-char `client_michi_id` in `X-Michi-Device-Id` (never a random UUID).
4. **Atomic Queue Targeting**: Always target queue items by `queue_item_id` (`POST /api/v1/queue/jump`, `DELETE /api/v1/queue/items/{id}`, `after_item_id`) and send `server_boot_id` / `expected_queue_version` preconditions to prevent TOCTOU races across concurrent controllers.
5. **Single Active Home Session per Device**: Re-authenticating a device via `POST /api/v1/auth/session` deterministically invalidates prior `michi_home_*` tokens for the same `client_michi_id`. Always replace stored session tokens atomically.
6. **Fail-Closed Handling**: On `403 MEMBER_REVOKED`, immediately wipe cached Home session + membership and transition to revoked UX. On `409 SERVER_BOOT_MISMATCH` / `QUEUE_ID_MISMATCH` / `QUEUE_VERSION_CONFLICT`, refresh `GET /api/v1/server/info` + `GET /api/v1/queue` before retrying. On `503 REVOCATION_STORE_UNAVAILABLE` or `503 QUEUE_DEGRADED`, surface degraded status and never fabricate success.
