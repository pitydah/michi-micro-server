# Michi Ecosystem — Source-Verified Compatibility Matrix (R1.7.2)

> **Historical record.** This matrix documents the R1.7.2 audit window
> (2026-11-28). It is retained for traceability, not as a statement of the
> current release, open PRs or current client adoption. See
> [PROJECT_STATUS.md](PROJECT_STATUS.md) for the current status.

> Grounded in direct audit on 2026-11-28 (frozen scope: `michi-micro-server`, `michi-link`, and read-only `michi-music-mobile`; Player, Stream, and Michi Music Server (historically `Michi Big Server`) are frozen out of R1.7.2 implementation scope):
> - `pitydah/michi-link`: `main` @ `c21692c8a47e6d141df8d3a26fed619a1cc531ff` (CI `46214512743` **6/6 PASS** — `LINK_CONTRACT_LOCKED`)
> - `pitydah/michi-micro-server`: `refactor/killcritic-interop-r1` (historical R1.7.2 lockdown branch; not a current release or open-PR statement)
> - `pitydah/michi-music-mobile`: `master` @ `f07e53e8e07d84e25cf63e962f837842ed6cd3c1` (LOTE 05 CI `46203961122` 9/9 PASS; LOTE 06 in progress by OpenCode, read-only)
> - `pitydah/michi-music-player`, `pitydah/michi-music-stream`, `pitydah/michi-big-server`: excluded from R1.7.2 implementation scope (preserved read-only reference below).

---

## 1. Component Role & Capability Profiles

| Component | Protocol | Identity | Canonical Roles | `device_type` | Whisker | mDNS | Auth Model | Home Member | Library Server | Audio Receiver |
|---|---|---|---|---|---|---|---|---|---|---|
| **Michi Micro Server** | `v1` | Ed25519/BLAKE3 (`ed25519-blake3-v1`) | `music_server`, `library_host`, `playback_host` | `server` | Publisher + Listener (`224.0.0.167:53318`, fast probe) | Publisher + Resolver (`_michi-link._tcp.local.`) | Home Authority + Mutual Auth (HTTPS/SPKI) + Legacy `SERVER_CODE` | Authority + Self-Member | **YES** | No (routes to outputs/receivers) |
| **Michi Music Mobile** | `v1` | Ed25519/BLAKE3 (`ed25519-blake3-v1`) | `mobile_player`, `remote_controller`, `sync_client` | `mobile` | Listener (active surface lifecycle) | `NsdManager` (`_michi-link._tcp.`) | Home Enrollment + Mutual Auth (HTTPS/SPKI) + Legacy fallback | Client Member | No (never requires permanent HTTP server) | No |
| **Michi Music Player** | `v1` | Ed25519/BLAKE3 (`michi_ecosystem`) | `desktop_player`, `library_master`, `sync_host` | `desktop` | Listener (`transport.py`) | Listener (`_michi-link._tcp.local`) | Bearer / Legacy Receiver Pairing; **Micro Home/AirCat consumer NOT yet wired** | Local Authority for Stream; **Micro enrollment pending** | Local desktop library | No |
| **Michi Music Stream** | `v1-lite` (frozen) | Ed25519/BLAKE3 (`michi_identity` ESP-IDF) | `audio_receiver` (strictly single role) | `stream` | Signed Announce (`<= 1200B`, TTL 1) | `_michi-link._tcp.local` (`v1-lite` TXT) | `HOME_MEMBERSHIP` + `SERVER_CODE` pairing | Enrolled Receiver | **NO (strictly forbidden)** | **YES** |
| **Michi Music Server** (historically `Michi Big Server`) | Scaffold `v0.1.0` | None yet | Scaffold-only (not in `michi-link` v1 enum) | N/A | None | None | None | None | Scaffold (`library: false`) | No |

---

## 2. Pairwise Ecosystem Interoperability Matrix (R17-13)

| Relationship | Supported Functions | Out of Scope | Min Contract | Verification Evidence | Status |
|---|---|---|---|---|---|
| **Mobile → Micro** | Zero-config discovery (Whisker + mDNS + `/server/info` + `/discovery/status` + optional `/identity/prove`), HTTPS/SPKI Home enrollment & mutual auth, Michi Control (atomic jump/add-next/preconditions/mute/reconcile + R1.7.2 full playback rollback), AirCat Strict v1 lossless download & Range resume, SSE/WS live revocation termination | Mobile as library server; Home over HTTP; AirCat transcoding | Michi Link `v1` (`c21692c8`) | Server: `interop_r1_5..7_2` + 19-phase RefClient + canonical R1.7.2 OCI Lab PASS. Mobile: LOTE 06 `LinkClient` TLS+SPKI+PoP against R1.7.1 canonical container PASS (`13_MIM06_LAB_RESULTS.md`). **Physical Android ↔ ZimaOS E2E not yet run.** | **`NETWORK_TESTED`** (Producer/RefClient + Mobile Lab TLS/PoP) / **`NOT_RUN`** (`PHYSICAL_TESTED` Android+ZimaOS) |
| **Micro → Mobile** | Passive observation of signed ML-006 `client_presence` (`serverless_client`) with deterministic temporal/generation ordering (`evaluate_client_presence_order`), orthogonal `endpoint_advertised` vs `reachable`, fail-closed diagnostics on DB errors, bounded memory (`1024`), Home roster tracking | Treating Mobile as `audio_receiver`; requiring permanent HTTP listener on Android | Michi Link `v1` (`c21692c8`) | `interop_r1_7_1_closure_tests` + `interop_r1_7_2_lockdown_tests` (12 ML-006 ordering scenarios + orthogonality + fail-closed) PASS | **`CONTRACT_TESTED`** |
| **Player → Micro** | Basic LAN discovery + `/api/v1/server/info`, `/status`, `/diagnostics`, `/receivers`, `/playback/state`, `/playback/control`, receiver pairing (`MicroServerClient`) | — | Michi Link `v1` (`2969493`) | Audited in `michi-music-player/src/michi_ecosystem/infrastructure/micro_server/client.py`. **Missing R1.5/R1.6/R1.7 atomic queue, Home HTTPS/SPKI enrollment, AirCat, and `/discovery/status`.** | **`BLOCKED_CONSUMER`** *(handoff in `15_R17_PLAYER_HANDOFF.md`)* |
| **Micro → Player** | Observes signed `michi-music-player` announces in `ecosystem_peers` (`controller_available: true, receiver_available: false`); accepts `device_type: "desktop"` & `"player"` in Home enrollment & roster | Treating desktop player as `audio_receiver` | Michi Link `v1` (`2969493`) | `interop_r1_5_tests::test_r15_08_and_09` + `interop_r1_6::test_r16_09_and_10` PASS | **`CONTRACT_TESTED`** |
| **Micro → Stream** | Whisker `v1-lite` signed discovery + `ScentStore` presence + `ReceiverRegistry` + Home Trust V2 mutual auth + revocation + receiver session create/heartbeat/Snapcast audio routing | Treating Stream as library host or full `v1` server | Receiver `v1-lite` (`1.0.0-alpha.5`) | `true_cross_repo_certification_test` (3/3 PASS against real `receiver_sim.py`) + `test_stream_contract_drift.py` (44/44 PASS) + `ci-snapserver-real` PASS. **Physical ESP32 E2E not run in R1.7.** | **`NETWORK_TESTED`** (Real Simulator) / **`NOT_RUN`** (`PHYSICAL_TESTED` ESP32) |
| **Player → Stream** | ESP32 flashing/bootstrap, Home authority, discovery, receiver management (`stream_factory_orchestrator.py`, `stream_management_service.py`) | Handled natively in Player repo; not modified in R1.7 | Receiver `v1-lite` (`1.0.0-alpha.5`) | Audited read-only in `michi-music-player` & `michi-music-stream` | **`IMPLEMENTED`** *(external repos; not re-run in R1.7)* |
| **Mobile → Stream** | Discovery of `michi-stream-*` as `audio_receiver` peers; indirect playback control via Micro Server output selection | Treating Stream as library server; AirCat transfers from Stream | Receiver `v1-lite` (`1.0.0-alpha.5`) | Contractually defined in `michi-link`; Mobile enforces receiver-only role guard | **`CONTRACT_TESTED`** / **`NOT_RUN`** (Physical) |
| **Any → Michi Music Server** (historically `Michi Big Server`) | None (early scaffold `v0.1.0` without identity/discovery/library/auth) | All R1.7 interop flows | N/A | Read-only audit of `michi-big-server/server/src/api/server.rs` | **`NOT_APPLICABLE`** |
