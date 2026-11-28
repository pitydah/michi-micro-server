# MICHI MICRO SERVER ↔ MICHI MUSIC MOBILE — START HERE (R1.5)

> **HONESTY BOUNDARY — READ FIRST**
> - `MICHI_MUSIC_MOBILE_INTEROP_IMPLEMENTATION = PARTIAL_IN_PROGRESS` (baseline audited read-only at `pitydah/michi-music-mobile` @ `64db675e9f64dfc0148d0ef9fa5fe6e394d2895e`, CI `46068074299` 9/9 PASS; OpenCode is the sole authorized implementer for Mobile).
> - `ANDROID_REAL_DEVICE_E2E = NOT_RUN`
> - `ZIMAOS_ANDROID_PHYSICAL_E2E = NOT_RUN`
>
> **Michi Micro Server** and **Michi Link** are frozen and certified at **KILLCRITIC R1.5 (`Server-First Hardening & Mobile Consumer Contract Closure`)**. Every divergence reported by OpenCode (`MS-001..MS-004`, `ML-001..ML-004`) has been resolved at the server and contract origin so Mobile never needs permanent workarounds.
>
> All server-side identity, Home crypto transcripts, strict TLS/SPKI, Home Membership, Home Roster v1, Michi Control parity, atomic Queue Coordinator (`queue_item_id` jump, atomic `position: "next"` / `after_item_id`, optimistic preconditions with `server_boot_id` / `queue_id` / `expected_queue_version`), failure recovery, session rotation, and AirCat Strict v1 contracts are implemented, live JSON-Schema-validated, and proven over real UDP loopback + real TCP HTTP + real `tokio-rustls` HTTPS sockets (`crates/michi-api/tests/pre_mobile_reference_client_e2e.rs`, `crates/michi-api/tests/interop_r1_5_tests.rs`, `crates/michi-api/tests/interop_r1_5_network_cert_tests.rs`).

---

## 1. Authoritative Reading Order for OpenCode

1. **[`interop/mobile-readiness/README.md`](interop/mobile-readiness/README.md)** — Package map, non-negotiable security invariants, and R1.5 verification boundary.
2. **[`interop/mobile-readiness/CONTRACT_INDEX.md`](interop/mobile-readiness/CONTRACT_INDEX.md)** — Exact JSON Schemas and golden vectors pinned in `vendor/michi-link` (`ea76ee0e3ffabf23c921db71454cd6294b7ae960`).
3. **[`interop/mobile-readiness/ENDPOINT_MATRIX.md`](interop/mobile-readiness/ENDPOINT_MATRIX.md)** — Every HTTP/HTTPS endpoint, transport requirement, auth mode, headers, preconditions, and status codes.
4. **[`interop/mobile-readiness/AUTH_STATE_MACHINE.md`](interop/mobile-readiness/AUTH_STATE_MACHINE.md)** — **Corrected R1.5** byte-exact Home crypto transcripts (`michi-link-*`, direct concatenation, `serial` without `expires_at`), single-active-session rotation per `client_michi_id`, concurrent approval serialization, revocation, and multi-boot reconnect.
5. **[`interop/mobile-readiness/TLS_TRUST.md`](interop/mobile-readiness/TLS_TRUST.md)** — Mandatory HTTPS (`pinnedBaseUrl`), OkHttp SPKI pinning (`sha256/<44-char-base64>`), cert renewal vs key rotation, Android Network Security Config, and dual-CA truth semantics.
6. **[`interop/mobile-readiness/DISCOVERY.md`](interop/mobile-readiness/DISCOVERY.md)** — Whisker UDP multicast (`224.0.0.167:53318`), mDNS (`_michi-link._tcp.local.`), IP/port change continuity, Android `MulticastLock` / NSD, and provisional-until-verified rules.
7. **[`interop/mobile-readiness/AIRCAT.md`](interop/mobile-readiness/AIRCAT.md)** — AirCat Strict v1 (`michi.aircat.original.v1`): 5-flag capability gate, manifest, signed grant (`MICHI-AIRCAT-GRANT-V1`), replay defense, original download, and `Range`/`If-Range` resume.
8. **[`interop/mobile-readiness/MICHI_CONTROL.md`](interop/mobile-readiness/MICHI_CONTROL.md)** — R1.5 Playback Control parity (`resume`, `play`+`track_id`, `shuffle`+`enabled`, `repeat`+`mode`, strict `set_volume`, deterministic `mute`/`unmute` restoring `previous_volume`), truthful lifecycle (`stopped`, `preparing`, `playing`, `paused`, `ended`, `error`), unified `ActiveQueueCoordinator` (atomic `queue_item_id` jump, atomic `position: "next"`/`after_item_id`, `server_boot_id` + `expected_queue_version` preconditions), and Home Roster v1 (`ML-001`, `ML-002`).
9. **[`interop/mobile-readiness/ERRORS.md`](interop/mobile-readiness/ERRORS.md)** — Complete error envelope and client handling rules (`409 SERVER_BOOT_MISMATCH`, `409 QUEUE_ID_MISMATCH`, `409 QUEUE_VERSION_CONFLICT`, `409 CONFLICTING_SELECTORS`, `404 QUEUE_ITEM_NOT_FOUND`, `403 TLS_REQUIRED`, `403 MEMBER_REVOKED`, `503 REVOCATION_STORE_UNAVAILABLE`, `503 QUEUE_DEGRADED`).
10. **[`interop/mobile-readiness/ANDROID_IMPLEMENTATION_HANDOFF.md`](interop/mobile-readiness/ANDROID_IMPLEMENTATION_HANDOFF.md)** — Delta checklist for OpenCode to remove temporary workarounds in `pitydah/michi-music-mobile` and wire R1.5 endpoints.
11. **[`docs/ANDROID_INTEROP_READINESS_R1_4.md`](docs/ANDROID_INTEROP_READINESS_R1_4.md)** — Architecture, ZimaOS/Docker deployment runbook, physical LAN test recipe, and R1.5 closure addendum.
12. **[`docs/MICHI_MICRO_MOBILE_HANDOFF.md`](docs/MICHI_MICRO_MOBILE_HANDOFF.md)** — Detailed DTO & cryptographic canonical byte reference (updated for R1.5).

---

## 2. Frozen Baseline Commits & Artifacts (R1.5)

| Component | Repository / Path | Status |
| --- | --- | --- |
| Normative Contracts & Schemas | `pitydah/michi-link` (`main` @ `ea76ee0e3ffabf23c921db71454cd6294b7ae960`, vendored at `vendor/michi-link`) | Frozen R1.5 (CI run `46084279830` PASS) |
| Server Implementation | `pitydah/michi-micro-server` (`refactor/killcritic-interop-r1`, PR #26) | Frozen R1.5 Server-Ready |
| Independent 19-Phase Network Reference Client | `crates/michi-api/tests/pre_mobile_reference_client_e2e.rs` | Emits `target/release-evidence/pre-mobile-reference-client-receipt.json` |
| R1.5 Contract Closure, Preconditions, Parity & Recovery Suite | `crates/michi-api/tests/interop_r1_5_tests.rs` | 6/6 PASS |
| R1.5 Real Network, Strict TLS/SPKI Matrix & Multi-Boot Suite | `crates/michi-api/tests/interop_r1_5_network_cert_tests.rs` | 3/3 PASS (live JSON Schema validated) |
| R1.4 Adversarial, Schema & Concurrency Suite | `crates/michi-api/tests/interop_r1_4_tests.rs` | Preserved PASS |
| Consumer Android App | `pitydah/michi-music-mobile` (`64db675e9f64dfc0148d0ef9fa5fe6e394d2895e`, read-only) | Partial consumer (OpenCode continues here) |

---

## 3. Non-Negotiable Client Rules (Zero Exceptions)

1. **Identity First**: Always verify `identity_scheme == "ed25519-blake3-v1"` and `base64urlNoPad(BLAKE3(base64urlDecode(public_key))) == michi_id` before trusting any server. Never confuse `server_id` (UUID), `server_boot_id` (ephemeral runtime UUID v4), `michi_home_id` (43-char Home Root ID), `receiver_id`, and `michi_id` (43-char Base64URL).
2. **HTTPS Only for Home & AirCat**: Never send enrollment, Home auth, `michi_home_*` bearer tokens, or AirCat traffic over cleartext HTTP. Never use trust-all `X509TrustManager` or permissive `HostnameVerifier`. Always combine standard X.509 validation with SPKI pinning (`sha256/<44-char-base64>`) and reject HTTPS→HTTP redirects.
3. **Canonical Headers**: Send the client's 43-char `client_michi_id` in `X-Michi-Device-Id` (never a random UUID).
4. **Atomic Queue Targeting**: Always target queue items by `queue_item_id` (`POST /api/v1/queue/jump`, `DELETE /api/v1/queue/items/{id}`, `after_item_id`) and send `server_boot_id` / `expected_queue_version` preconditions to prevent TOCTOU races across concurrent controllers.
5. **Single Active Home Session per Device**: Re-authenticating a device via `POST /api/v1/auth/session` deterministically invalidates prior `michi_home_*` tokens for the same `client_michi_id`. Always replace stored session tokens atomically.
6. **Fail-Closed Handling**: On `403 MEMBER_REVOKED`, immediately wipe cached Home session + membership and transition to revoked UX. On `409 SERVER_BOOT_MISMATCH` / `QUEUE_ID_MISMATCH` / `QUEUE_VERSION_CONFLICT`, refresh `GET /api/v1/server/info` + `GET /api/v1/queue` before retrying. On `503 REVOCATION_STORE_UNAVAILABLE` or `503 QUEUE_DEGRADED`, surface degraded status and never fabricate success.
