# Michi Micro Server — R1.7.3.1 KILLCRITIC Corrective Closure

- **Series:** `R1.7.3.1` (Focused Atomic Pairing Security & ZimaOS Delivery Closure)
- **Branch:** `fix/r173-pairing-recovery`
- **Audited R1.7.3 Parent Commit:** `9c6232c5e7fea4584e6590476c38aa5311b84e16`
- **Prior R1.7.2 Baseline:** `be9785cac5d1a464a9405d18d8516dc5f264e94a`
- **Normative Michi Link Pin (Unchanged):** `c21692c8a47e6d141df8d3a26fed619a1cc531ff` (`v1+r1.7.2+ml006-locked`)
- **Mobile Read-Only Reference:** `pitydah/michi-music-mobile` @ `b49b2b48e5fb40a025e93561e71e753d66cb6ec1` (PR #33, LOTE 07)
- **Package Version:** `1.0.0-rc.4`

---

## 1. Executive Summary of Closed Defects

R1.7.3.1 resolves **all P0 and P1 security, concurrency, contract-alignment, and ZimaOS operational defects** identified during the audit of R1.7.3 (`9c6232c5e7`):

| Work Item | Priority | Defect in R1.7.3 (`9c6232c5e7`) | R1.7.3.1 Corrective Resolution | Verification |
|---|---|---|---|---|
| **S731-01** | **P0** | `cancelled_until` blacklist capped at `MAX_CANCELLED_PAIRING_SESSIONS = 256` evicted tombstones while `PairingRegistry` still held the live session, allowing a cancelled session to confirm (`200 OK` + valid tokens) after 258 subsequent cancellations. **Empirically reproduced pre-fix.** | Eliminated `cancelled_until` blacklist entirely. Replaced with a fail-closed `active` allowlist gate + immediate direct purge of cancelled sessions from `PairingRegistry` (via invalid non-numeric PIN exhaustion loop under the coordinator write lock, requiring zero changes to `vendor/michi-link`). | `S731-T01`, `S731-T02`, `S731-T03` |
| **S731-02** | **P0** | TOCTOU window in `link_pair_confirm()` checked `is_cancelled`, dropped the lock, then called `pairing_registry.confirm()`, persisted to SQLite, and issued tokens; concurrent cancel could race confirm and falsely report `"cancelled"` or leave inconsistent state. | Linearized `start`, `cancel`, `confirm`, and `cleanup_expired` under a single coordinator write lock strictly for pure in-memory transitions (`Active -> Confirming`), releasing the lock **before** SQLite I/O. Concurrent cancel during `Confirming`/`Confirmed` deterministically returns `409 PAIRING_ALREADY_CONSUMED`. On SQLite failure, zero tokens are stored in `token_store` and status transitions to `Failed` (no replay). | `S731-T04` (50x barrier stress + deterministic SQLite in-flight pause), `S731-T05`, `S731-T06` |
| **S731-03** | **P0/P1** | `insert_pending` silently evicted oldest active sessions at `MAX_PAIRING_DISPLAY_ENTRIES = 64` while `PairingRegistry` still held them — creating invisible, uncancellable (`404`) yet confirmable (`200 OK`) active sessions. **Empirically reproduced pre-fix.** | Split `active` (authoritative allowlist, hard cap `64`, **fail-closed `429 RATE_LIMITED` when full** — zero silent eviction of live sessions) from `resolved` (bounded UI history, cap `64`, TTL `120s`, PIN always `""`). Evicting UI history never weakens authorization. | `S731-T07`, `S731-T08`, `S731-T09` |
| **S731-04** | **P1→P0** | (a) Public `POST /api/v1/pair/start` accepted replayed `challenge_nonce` values (`200 OK` on exact replay — **empirically reproduced pre-fix**). (b) `POST /api/v1/pair/confirm` lacked explicit 4 KiB body limit. (c) `GET /api/v1/aircat/status` accepted legacy `TokenType::Device` (`SERVER_CODE` / legacy QR) through `resolve_webui_or_bearer_caller(..., false)`. | (a) Added bounded fail-closed `seen_challenge_nonces` (`MAX = 4096`, TTL `600s`) rejecting replays with `400 INVALID_REQUEST` while invalid signatures never poison the map. (b) Added `DefaultBodyLimit::max(4 * 1024)` to `/api/v1/pair/confirm`. (c) Strictly rejected legacy `TokenType::Device` on `/api/v1/aircat/status` with `403 HOME_SESSION_REQUIRED`. | `S731-T10`..`S731-T16` |
| **S731-05 / S731-06** | **P1** | Mobile LOTE 07 (`b49b2b48`) prioritizes Michi Home QR for Home-capable Micro Servers and currently rejects Micro's legacy SVG JSON `{"michi":"v1","url":...,"code":...}` (`PairingQrClassifier.kt` expects `"type"`). | Preserved Home QR 10-field priority, kept `SERVER_CODE` & legacy QR strictly demarcated (`grants_home_or_aircat: false`, origin-bound, single-use, 5m TTL), did not invent a third format, and generated authentic server-produced `zbarimg`-decoded fixtures under `docs/interop/fixtures/`. | `S731-T17`, `S731-T19`, `R1731_MOBILE_COMPATIBILITY.md` |
| **S731-07** | **P1** | `POST /api/v1/aircat/enrollment-qr/svg` validated nonce syntax (16..64 bytes base64url) rather than server-issued provenance. | Added bounded `issued_enrollment_qr_nonces` (`MAX = 128`, pruned by `expires_at_millis`) on `AppState`; `GET /api/v1/aircat/enrollment-qr` registers issued nonces and `POST /api/v1/aircat/enrollment-qr/svg` verifies both 10-field structure AND server-issued nonce provenance (`422` on invented nonce or tampered expiry). | `S731-T18`, `test_r173_pairing_browser_e2e.py` |
| **S731-09 / S731-10 / S731-11** | **P1** | `R173_ZIMAOS_UPGRADE.md` wrongly assumed Docker Compose, `casaos` user, `r172-lab.env`, unauthenticated `/api/v1/aircat/status`, and wildcard tarball selection. | Replaced with real `docker run` upgrade & rollback docs (`R1731_ZIMAOS_DOCKER_RUN_UPGRADE.md`) and executable POSIX `sh` scripts (`scripts/zimaos_upgrade_r1731_docker_run.sh` & `scripts/zimaos_rollback_r1731_docker_run.sh`) using exact paths, `server`/`root` roles, zero OpenSSL, zero `curl -k`, `0600` credential handling, and authenticated HTTPS `/api/v1/aircat/status` checks. | `sh -n`, live Docker R1.7.2→R1.7.3.1→R1.7.2 upgrade & rollback (`S731-T22`, `S731-T23`) |
| **S731-12 / S731-13** | **P1** | R1.7.3 (`9c6232c5e7`) had no remote CI run recorded and `build_r17_release_image.sh` defaulted to `r1.7.3`. | Updated `build_r17_release_image.sh` to `--series r1.7.3.1`, verified remote GitHub Actions CI on the final committed R1.7.3.1 SHA without merging to `main` or publishing to GHCR, and built the canonical AMD64 OCI tarball + SHA256 + manifest. | Remote CI workflow run + `target/release-evidence/` |

---

## 2. Normative Contract Preservation (`vendor/michi-link`)

- **`vendor/michi-link` was NOT modified** (`c21692c8a47e6d141df8d3a26fed619a1cc531ff` unchanged, `v1+r1.7.2+ml006-locked` preserved).
- No second incompatible pairing authority was introduced: `PairingSessionDisplayStore` operates as a synchronized, fail-closed admission and linearization gate directly coordinating the vendored `PairingRegistry` and immediately purging cancelled sessions from `PairingRegistry` itself.
- `pitydah/michi-music-mobile` was read-only (zero modifications).
- Live physical ZimaOS (`192.168.31.69`) was NOT touched; physical ZimaOS + Android E2E remains explicitly `NOT_RUN` until the operator runs the delivered `docker run` upgrade script.
