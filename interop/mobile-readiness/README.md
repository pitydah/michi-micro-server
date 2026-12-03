# Michi Mobile Readiness Package (`interop/mobile-readiness/`)

**Version:** KILLCRITIC R1.7.2 — Final Lockdown, Implementation Closure & ZimaOS Delivery (preserving R1–R1.7.1)  
**Normative Authority:** `pitydah/michi-link` (`c21692c8a47e6d141df8d3a26fed619a1cc531ff`, pinned in `vendor/michi-link`, CI run `46214512743` 6/6 PASS)  
**Server Target:** `pitydah/michi-micro-server` (`1.0.0-rc.4` / branch `refactor/killcritic-interop-r1`, PR #26)  
**Consumer Target:** `pitydah/michi-music-mobile` (read-only audited LOTE 05 `f07e53e8e07d84e25cf63e962f837842ed6cd3c1`, CI `46203961122` 9/9 PASS; OpenCode sole implementer)

This directory is the **self-contained technical handoff pack** for OpenCode / Android engineers implementing and closing real Michi Music Mobile interoperability against Michi Micro Server.

## Contents

| File | Purpose |
| --- | --- |
| [`CONTRACT_INDEX.md`](CONTRACT_INDEX.md) | Frozen R1.5 JSON Schemas, Rust identity crate APIs, and golden vector paths (zero duplication). |
| [`ENDPOINT_MATRIX.md`](ENDPOINT_MATRIX.md) | Authoritative HTTP/HTTPS route table with auth modes, headers, preconditions, status codes, and response shapes. |
| [`AUTH_STATE_MACHINE.md`](AUTH_STATE_MACHINE.md) | Byte-exact Home crypto transcripts (`michi-link-*`, `serial`, zero `expires_at`), single-session rotation, enrollment approval serialization, revocation, and multi-boot reconnect. |
| [`TLS_TRUST.md`](TLS_TRUST.md) | HTTPS enforcement, SPKI pinning (`sha256/<base64>`), cert renewal vs key rotation, Android trust verification boundary, and reverse-proxy rules. |
| [`DISCOVERY.md`](DISCOVERY.md) | Whisker UDP multicast, mDNS `_michi-link._tcp.local.`, IP/port change continuity, Android Wi-Fi/NSD caveats, and provisional trust rules. |
| [`AIRCAT.md`](AIRCAT.md) | AirCat Strict v1 (`michi.aircat.original.v1`) 5-flag eligibility, manifest, signed grant, replay defense, full transfer, and `Range`/`If-Range` resume. |
| [`MICHI_CONTROL.md`](MICHI_CONTROL.md) | R1.5 Playback Control parity (`resume`, `play`+`track_id`, `shuffle`+`enabled`, `repeat`+`mode`, strict `set_volume`, deterministic `mute`/`unmute`), truthful lifecycle, atomic `ActiveQueueCoordinator` (`queue_item_id`, `position: "next"`, `server_boot_id` preconditions), and Home Roster v1. |
| [`ERRORS.md`](ERRORS.md) | Canonical error envelope, R1.5 conflict/precondition codes, and mandatory client recovery behaviors. |
| [`ANDROID_IMPLEMENTATION_HANDOFF.md`](ANDROID_IMPLEMENTATION_HANDOFF.md) | Concrete Kotlin target files in `pitydah/michi-music-mobile`, R1.5 workaround removal plan, and verification checklist. |
| [`vectors/r1_4_reference_vectors.json`](vectors/r1_4_reference_vectors.json) | Index of canonical golden vectors in `vendor/michi-link` (`micro-mobile-interop-vectors.json` + `r15-queue-playback-vectors.json`). |

## Verification Status Boundary

- **Verified by CI & Local Evidence:**
  - `pitydah/michi-link` contracts, schemas, cross-layer vectors, Rust `michi-identity` crate, and `receiver-v1-lite` bundle (CI run `46084279830` PASS).
  - `pitydah/michi-micro-server` R1–R1.5 suites including:
    - `crates/michi-api/tests/interop_r1_5_tests.rs` (6/6 PASS: doc/vector gate, atomic jump, atomic add-next, preconditions, concurrency, sink-failure rollback, playback control parity, lifecycle/mute, roster segregation, desktop membership, session rotation).
    - `crates/michi-api/tests/interop_r1_5_network_cert_tests.rs` (3/3 PASS: real UDP loopback discovery + IP change, 8-case strict TLS/SPKI matrix without trust-all, 3-boot server restart + persistent revocation + live JSON Schema validation).
    - `crates/michi-api/tests/pre_mobile_reference_client_e2e.rs` (19-phase real TCP HTTP + real `tokio-rustls` HTTPS reference client).
- **Not Yet Verified (Requires Mobile Consumer Completion + Physical Hardware):**
  - `ANDROID_REAL_DEVICE_E2E = NOT_RUN`
  - `ZIMAOS_ANDROID_PHYSICAL_E2E = NOT_RUN`
