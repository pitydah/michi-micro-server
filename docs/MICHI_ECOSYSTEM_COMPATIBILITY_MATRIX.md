# Michi Ecosystem — Source-Verified Compatibility Matrix (R1.7)

> Grounded in direct read-only audit of every repository on 2026-11-28:
> - `pitydah/michi-link`: `main` @ `29694930925a423d87912810759f4275da707e41` (CI `46182646555` 6/6 PASS)
> - `pitydah/michi-micro-server`: `refactor/killcritic-interop-r1` (PR #26)
> - `pitydah/michi-music-mobile`: `master` @ `bebba958f1e6bcf979ced3804e31d2a9958af57d` (CI `46175477719` PASS, read-only)
> - `pitydah/michi-music-player`: `main` @ `bbf08d2a0300e6db75cb9ff5ae708a18c072bc8d` (read-only)
> - `pitydah/michi-music-stream`: `main` @ `c7b80f588369cb02179ebbc987944ff40eb9248b` (contract `1.0.0-alpha.5`, read-only)
> - `pitydah/michi-big-server`: `main` @ `54fa3ed53197590109b9239ebcd6ce5084861f31` (`v0.1.0` early scaffold, read-only)

---

## 1. Component Role & Capability Profiles

| Component | Protocol | Identity | Canonical Roles | `device_type` | Whisker | mDNS | Auth Model | Home Member | Library Server | Audio Receiver |
|---|---|---|---|---|---|---|---|---|---|---|
| **Michi Micro Server** | `v1` | Ed25519/BLAKE3 (`ed25519-blake3-v1`) | `music_server`, `library_host`, `playback_host` | `server` | Publisher + Listener (`224.0.0.167:53318`, fast probe) | Publisher + Resolver (`_michi-link._tcp.local.`) | Home Authority + Mutual Auth (HTTPS/SPKI) + Legacy `SERVER_CODE` | Authority + Self-Member | **YES** | No (routes to outputs/receivers) |
| **Michi Music Mobile** | `v1` | Ed25519/BLAKE3 (`ed25519-blake3-v1`) | `mobile_player`, `remote_controller`, `sync_client` | `mobile` | Listener (active surface lifecycle) | `NsdManager` (`_michi-link._tcp.`) | Home Enrollment + Mutual Auth (HTTPS/SPKI) + Legacy fallback | Client Member | No (never requires permanent HTTP server) | No |
| **Michi Music Player** | `v1` | Ed25519/BLAKE3 (`michi_ecosystem`) | `desktop_player`, `library_master`, `sync_host` | `desktop` | Listener (`transport.py`) | Listener (`_michi-link._tcp.local`) | Bearer / Legacy Receiver Pairing; **Micro Home/AirCat consumer NOT yet wired** | Local Authority for Stream; **Micro enrollment pending** | Local desktop library | No |
| **Michi Music Stream** | `v1-lite` (frozen) | Ed25519/BLAKE3 (`michi_identity` ESP-IDF) | `audio_receiver` (strictly single role) | `stream` | Signed Announce (`<= 1200B`, TTL 1) | `_michi-link._tcp.local` (`v1-lite` TXT) | `HOME_MEMBERSHIP` + `SERVER_CODE` pairing | Enrolled Receiver | **NO (strictly forbidden)** | **YES** |
| **Michi Big Server** | Scaffold `v0.1.0` | None yet | Scaffold-only (not in `michi-link` v1 enum) | N/A | None | None | None | None | Scaffold (`library: false`) | No |

---

## 2. Pairwise Ecosystem Interoperability Matrix (R17-13)

| Relationship | Supported Functions | Out of Scope | Min Contract | Verification Evidence | Status |
|---|---|---|---|---|---|
| **Mobile → Micro** | Zero-config discovery (Whisker + mDNS + `/server/info` + `/discovery/status` + optional `/identity/prove`), HTTPS/SPKI Home enrollment & mutual auth, Michi Control (atomic jump/add-next/preconditions/mute/reconcile), AirCat Strict v1 lossless download & Range resume | Mobile as library server; Home over HTTP; AirCat transcoding | Michi Link `v1` (`2969493`) | Server: `interop_r1_5..7` + 19-phase Reference Client + Docker Level C PASS. Mobile: JVM/Instrumented CI `46175477719` PASS. **Live Android ↔ Micro physical E2E not yet run.** | **`NETWORK_TESTED`** (Producer/RefClient) / **`NOT_RUN`** (`PHYSICAL_TESTED` Android+ZimaOS) |
| **Micro → Mobile** | Passive observation of signed Mobile announces into `ecosystem_peers` with orthogonal states (`discovered`, `verified`, `home_member`, `authenticated`, `controller_available`), Home roster tracking | Treating Mobile as `audio_receiver`; requiring permanent HTTP listener on Android | Michi Link `v1` (`2969493`) | `interop_r1_6_discovery_cert_tests::test_r16_09_and_10` PASS | **`CONTRACT_TESTED`** |
| **Player → Micro** | Basic LAN discovery + `/api/v1/server/info`, `/status`, `/diagnostics`, `/receivers`, `/playback/state`, `/playback/control`, receiver pairing (`MicroServerClient`) | — | Michi Link `v1` (`2969493`) | Audited in `michi-music-player/src/michi_ecosystem/infrastructure/micro_server/client.py`. **Missing R1.5/R1.6/R1.7 atomic queue, Home HTTPS/SPKI enrollment, AirCat, and `/discovery/status`.** | **`BLOCKED_CONSUMER`** *(handoff in `15_R17_PLAYER_HANDOFF.md`)* |
| **Micro → Player** | Observes signed `michi-music-player` announces in `ecosystem_peers` (`controller_available: true, receiver_available: false`); accepts `device_type: "desktop"` & `"player"` in Home enrollment & roster | Treating desktop player as `audio_receiver` | Michi Link `v1` (`2969493`) | `interop_r1_5_tests::test_r15_08_and_09` + `interop_r1_6::test_r16_09_and_10` PASS | **`CONTRACT_TESTED`** |
| **Micro → Stream** | Whisker `v1-lite` signed discovery + `ScentStore` presence + `ReceiverRegistry` + Home Trust V2 mutual auth + revocation + receiver session create/heartbeat/Snapcast audio routing | Treating Stream as library host or full `v1` server | Receiver `v1-lite` (`1.0.0-alpha.5`) | `true_cross_repo_certification_test` (3/3 PASS against real `receiver_sim.py`) + `test_stream_contract_drift.py` (44/44 PASS) + `ci-snapserver-real` PASS. **Physical ESP32 E2E not run in R1.7.** | **`NETWORK_TESTED`** (Real Simulator) / **`NOT_RUN`** (`PHYSICAL_TESTED` ESP32) |
| **Player → Stream** | ESP32 flashing/bootstrap, Home authority, discovery, receiver management (`stream_factory_orchestrator.py`, `stream_management_service.py`) | Handled natively in Player repo; not modified in R1.7 | Receiver `v1-lite` (`1.0.0-alpha.5`) | Audited read-only in `michi-music-player` & `michi-music-stream` | **`IMPLEMENTED`** *(external repos; not re-run in R1.7)* |
| **Mobile → Stream** | Discovery of `michi-stream-*` as `audio_receiver` peers; indirect playback control via Micro Server output selection | Treating Stream as library server; AirCat transfers from Stream | Receiver `v1-lite` (`1.0.0-alpha.5`) | Contractually defined in `michi-link`; Mobile enforces receiver-only role guard | **`CONTRACT_TESTED`** / **`NOT_RUN`** (Physical) |
| **Any → Big Server** | None (early scaffold `v0.1.0` without identity/discovery/library/auth) | All R1.7 interop flows | N/A | Read-only audit of `michi-big-server/server/src/api/server.rs` | **`NOT_APPLICABLE`** |
