# Michi Ecosystem — Final Interoperability Closure Specification (KILLCRITIC R1.7)

**Status:** Producer & Contract Freeze (`pitydah/michi-link` @ `29694930925a423d87912810759f4275da707e41`, CI `46182646555` 6/6 PASS; `pitydah/michi-micro-server` `refactor/killcritic-interop-r1`, PR #26).

---

## 1. Architectural Mandate Closed in R1.7

Michi Micro Server and Michi Link are closed as an installable, zero-configuration discoverable, cryptographically verifiable interoperability producer stack:

1. **Zero-Configuration First-Boot Discovery (`R16-01..03`, `R17-01`)**:
   - Fresh installations immediately advertise over **Whisker UDP multicast (`224.0.0.167:53318`)** and **idempotent single-daemon mDNS (`_michi-link._tcp.local.`)** with deterministic physical LAN IPv4 selection (`Ethernet > Wi-Fi > LAN`), excluding Docker/VM bridges, VPN/Tailscale, link-local, and loopback.
   - **R1.7 Bounded Fast Discovery Probe**: late-joining clients on networks without mDNS may transmit a bounded probe (`<= 256 bytes`, `schemas/discovery-probe.schema.json`) to `224.0.0.167:53318`; Micro Server triggers ONLY its standard link-local signed multicast `Announce` under a strict **5-second global cooldown** plus per-source throttling (**zero UDP reflection/amplification**).
2. **Cryptographic Identity Verification Ladder (`R17-03`)**:
   - Strictly separates **Identity Claim** (unsigned mDNS TXT) → **Identity Coherence** (`BLAKE3(public_key) == michi_id` on `/api/v1/server/info`) → **Signed Announcement** (Ed25519 Whisker + UDP source binding) → **Endpoint Proof-of-Possession** (`POST /api/v1/identity/prove`, `michi-link-endpoint-proof-v1`, public, rate-limited `10/min/IP`, grants ZERO permissions) → **Home Trust Anchor** (out-of-band `AirCatTrustedEnrollmentQr` + X.509 + SPKI pin) → **Authenticated Session** (`michi_home_*`, RAM-only, per-server scoped).
3. **Immutable Contract Freeze (`R17-04`)**:
   - All 5 Home domains (`michi-link-membership-v1`, `michi-link-home-enrollment-pop-v1`, `michi-link-device-auth-v1`, `michi-link-server-auth-v1`, `michi-link-revocation-v1`) and `MICHI-AIRCAT-GRANT-V1` are **immutable**.
   - Optional capabilities are negotiated strictly via boolean flags in `/api/v1/server/info` & `/api/v1/capabilities` (e.g., `endpoint_identity_proof_v1: true`, 5-flag AirCat gate), never commercial version strings.
   - `receiver-v1-lite` (`1.0.0-alpha.5`, Michi Stream) remains frozen and byte-for-byte reproducible.
4. **Home Runtime, TLS & First Installation (`R17-05`, `R17-06`)**:
   - Fresh servers without TLS remain publicly discoverable (`ready: true, tls_ready: false`) while Home/AirCat routes fail closed (`503 TLS_NOT_CONFIGURED` / `403 TLS_REQUIRED`).
   - Dual-layer TLS verification (standard X.509 chain + SAN + RFC 7469 SPKI pin); trust-all and hostname bypass are strictly forbidden.
   - Multi-server isolation: `michi_home_*` sessions minted by Server A are unconditionally rejected (`401`) by Server B even within the same Home Root; normal restarts preserve `michi_id`/`michi_home_id` and allow clean re-authentication with persisted membership without re-enrollment.
5. **AirCat Strict Producer (`R17-07`)**:
   - Zero transcoding on AirCat Strict path; supports concurrent transfers, `Range`/`If-Range`, `ETag`, SHA-256 verification, mid-stream file mutation detection, and immediate revocation enforcement.
   - **Honest HTTP Stream Semantics**: once a `200`/`206` response header has been flushed, HTTP cannot retroactively alter its status code; revocation before start returns `403 MEMBER_REVOKED`/`401`, whereas revocation during an active stream aborts body transmission cleanly (truncated body fails client SHA-256 verification and subsequent `Range` resume returns `403`/`401`).
6. **Michi Control & Playback Handoff (`R17-08`, `R17-09`)**:
   - `ActiveQueueCoordinator` `RwLock` barrier covers both `GET /api/v1/queue` and `GET /api/v1/playback/state`.
   - `expected_queue_version = 0` is enforced as a valid precondition on fresh queues.
   - Queue-dependent controls fail closed (`503 QUEUE_DEGRADED`) when degraded while `pause`, `stop`, `set_volume`, `mute`, `unmute`, and `seek` remain operational until `POST /api/v1/queue/reconcile`.
   - Handoff (`prepare` → `commit` / `abort` + `POST /api/v1/queue/transfer`) provides explicit server-side target confirmation and rollback on local sink failure, without falsely claiming distributed two-phase atomicity across independent devices.

---

## 2. Definition of Done Separation (Zero Inflation)

| Milestone Flag | Status | Basis |
|---|---|---|
| `LINK_CONTRACT_COMPLETE` | **COMPLETE** | `pitydah/michi-link` @ `2969493`, CI `46182646555` 6/6 PASS, deterministic `receiver-v1-lite` bundle |
| `SERVER_IMPLEMENTATION_COMPLETE` | **COMPLETE** | `pitydah/michi-micro-server` R1–R1.7, all Rust/contract/network/AirCat/Control/WebUI suites PASS |
| `DISTRIBUTION_READY` | **COMPLETE (Local OCI + ZimaOS Store; GHCR awaiting release authorization)** | Immutable SHA-tagged OCI image builder (`scripts/build_r17_release_image.sh`), isolated lab kit (`deploy/lab/docker-compose.lab.yml` + `scripts/setup_interop_lab.sh`), ZimaOS package validated |
| `CONSUMER_INTEGRATION_TESTED` | **PARTIAL (`Mobile` JVM/CI + Reference Client E2E + Stream Sim PASS; `Player` & physical `Mobile` live LAN pending)** | Mobile LOTE 04 CI `46175477719` PASS; 19-phase Reference Client E2E PASS; Stream simulator cross-repo E2E PASS |
| `ECOSYSTEM_PHYSICAL_CERTIFIED` | **`NOT_RUN`** | Requires physical Android phone + physical ZimaOS hardware + physical ESP32 Stream node on live LAN |
