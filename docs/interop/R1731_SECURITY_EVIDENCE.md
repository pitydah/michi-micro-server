# Michi Micro Server — R1.7.3.1 Security & Linearizability Evidence

## 1. Pre-Fix Empirical Reproduction on R1.7.3 (`9c6232c5e7fea4584e6590476c38aa5311b84e16`)

Before applying any corrective code changes, a targeted reproduction test was executed against the unmodified R1.7.3 HTTP router (`9c6232c5e7`) to empirically prove or refute each audited risk:

```text
REPRO-A (S731-01 Tombstone Eviction): confirm_cancelled status=200 OK has_token=true
REPRO-B (S731-03 Invisible Active Session): admin_cancel_status=404 Not Found confirm_evicted_status=200 OK
REPRO-C (S731-04 Challenge Nonce Replay): first_status=200 OK replay_status=200 OK
```

### Empirical Pre-Fix Verdicts
1. **S731-01 (Tombstone Eviction) — CONFIRMED VULNERABLE (P0):** Cancelling session `S0`, then opening and cancelling 258 subsequent sessions across distinct peer IPs, evicted `S0` from `cancelled_until` (`MAX_CANCELLED_PAIRING_SESSIONS = 256`) while `PairingRegistry` still held `S0`. A subsequent `POST /api/v1/pair/confirm` for `S0` returned `200 OK` with live `device_token` and `refresh_token`.
2. **S731-03 (Observer Eviction) — CONFIRMED VULNERABLE (P0/P1):** Opening 69 active sessions (`> MAX_PAIRING_DISPLAY_ENTRIES = 64`) evicted session `Sb` from `PairingSessionDisplayStore` while leaving it active in `PairingRegistry`. Admin cancel returned `404 Not Found`, yet `POST /api/v1/pair/confirm` succeeded with `200 OK` (invisible, uncancellable active session).
3. **S731-04 (Challenge Nonce Replay) — CONFIRMED VULNERABLE (P1→P0):** Submitting the exact same signed `(challenge_nonce, challenge_signature)` payload twice to `POST /api/v1/pair/start` returned `200 OK` on the replay, violating `vendor/michi-link/docs/PAIRING.md:77`.
4. **S731-04 (AirCat Status Privilege Boundary) — CONFIRMED BY AUDIT:** `GET /api/v1/aircat/status` invoked `resolve_webui_or_bearer_caller(..., false)`, which permitted legacy `TokenType::Device` credentials from `SERVER_CODE` or legacy QR pairing.
5. **S731-07 (Home QR SVG Nonce Provenance) — CONFIRMED BY AUDIT:** `POST /api/v1/aircat/enrollment-qr/svg` checked base64url length/syntax (16..64 bytes) rather than verifying that the nonce was actually issued by `GET /api/v1/aircat/enrollment-qr` on this server.

---

## 2. Linearizable State Machine & Authority Model (`S731-01`, `S731-02`, `S731-03`)

### Single-Authority Coordinator Architecture (`crates/michi-api/src/routes/v1/pair.rs`)

| State Store | Role | Hard Memory Bound | Security Impact of Eviction |
|---|---|---|---|
| `PairingSessionDisplayStore::active` + `active_pubkeys` | **Authoritative allowlist** for live pending `SERVER_CODE` sessions | `MAX_PAIRING_DISPLAY_ENTRIES = 64` (unexpired) | **Zero eviction of live sessions** — saturating `active` rejects new `pair/start` fail-closed (`429 RATE_LIMITED`). |
| `PairingRegistry` (`vendor/michi-link`) | Canonical Ed25519/BLAKE3 challenge & constant-time PIN verifier | `MAX_ACTIVE_SESSIONS = 1024`, `8/source`, `4/identity` | Synchronized under coordinator lock; cancelled sessions are **immediately purged** from `PairingRegistry` via invalid non-numeric PIN exhaustion (`"______"`), freeing all registry slots and zeroing secrets. |
| `PairingSessionDisplayStore::resolved` | **Pure UI/observability history** (`Confirming`, `Confirmed`, `Cancelled`, `Expired`, `Exhausted`, `Failed`) | `MAX_RESOLVED_PAIRING_HISTORY = 64`, TTL `120s`, PIN strictly `""` | Evicting a resolved UI entry **never** weakens security (except in-flight `Confirming`, which is never evicted until SQLite finishes). |
| `PairingSessionDisplayStore::seen_challenge_nonces` | Anti-replay registry for `POST /api/v1/pair/start` | `MAX_SEEN_CHALLENGE_NONCES = 4096`, TTL `600s` | **Never evicts unexpired nonces** — saturating rejects new starts fail-closed (`429 RATE_LIMITED`). Invalid signatures are never inserted. |
| `pairing_display` & `pairing_sessions_display` | Legacy testability observers | Strictly subset of `active`, cleared immediately on resolve/cancel/expire | Pure projections; never consulted for authorization. |

### Exact Linearization Points (Zero Locks Across Async I/O)

All state transitions serialize on `state.pairing_session_store.write().await` ONLY for pure in-memory operations (< 50 µs, zero `.await` inside the guard):

1. **`POST /api/v1/pair/start` Linearization Point:**
   - Clean expired entries across `PairingRegistry` and `store`.
   - Check `seen_challenge_nonces` (reject replay with `400 INVALID_REQUEST`; fail closed `429` if saturated).
   - Check `active.len() < 64` (fail closed `429 RATE_LIMITED` if full).
   - Invoke `PairingRegistry::start_server(...)` (Ed25519 signature + `michi_id`/`public_key` coherence + per-source/per-identity bounds).
   - Insert into `active`, `active_pubkeys`, and `seen_challenge_nonces`; release lock.
2. **`POST /api/v1/pair/sessions/:session_id/cancel` Linearization Point:**
   - Enforce verified HTTPS (`403`/`503`) + Admin session (`401`/`403`).
   - Acquire `store` write lock -> clean expired -> if `session_id` is in `active`:
     - Remove from `active` and `active_pubkeys`, wipe PIN (`std::mem::take`).
     - **Immediately purge from `PairingRegistry`** via `purge_session_from_registry` while still holding the lock.
     - Insert wiped `Cancelled` into `resolved`; release lock; return `200 { status: "cancelled" }`.
   - If NOT in `active` and `resolved[session_id]` is `Confirming` or `Confirmed`:
     - Release lock and return **`409 CONFLICT` (`PAIRING_ALREADY_CONSUMED`)** — never falsely reports `"cancelled"`.
   - Otherwise return `404 PAIRING_NOT_FOUND`.
3. **`POST /api/v1/pair/confirm` Linearization Point:**
   - Enforce per-IP rate limit (5/min) and 4 KiB body limit.
   - Acquire `store` write lock -> clean expired -> require `session_id` in `active`:
     - If absent: return `409` (`Confirming`/`Confirmed`), `410` (`Expired`), `429` (`Exhausted`), or `404` (`Cancelled`/`Failed`/unknown).
     - If present: invoke `PairingRegistry::confirm(&body, &client_ip)`:
       - On `Ok(session)`: remove from `active`, wipe PIN, record **`Confirming`** in `resolved`, **drop write lock BEFORE SQLite I/O**.
       - On `Err`: decrement attempts or remove & mark `Exhausted`/`Expired`; drop lock; return canonical error.
   - **Outside the lock (async I/O):** persist `michi_db::create_link_device(&state.db, &core_device).await`.
     - **If SQLite fails:** store **ZERO tokens** in `state.token_store`, mark `resolved[session_id] = Failed`, return `500`. Consumed session cannot be replayed (`404`).
     - **ONLY after SQLite succeeds:** store `device_token` (`TokenType::Device`) & `refresh_token` (`TokenType::Refresh`) in `state.token_store`, mark `resolved[session_id] = Confirmed`, return `200`.

---

## 3. Public `POST /api/v1/pair/start` & Privilege Boundary Audit (`S731-04`)

| Security Control | Status | Implementation Detail |
|---|---|---|
| Ed25519 challenge signature | **ENFORCED** | Raw `challenge_nonce` bytes (>= 16B base64url) verified against `public_key` (`PairingRegistry::start_server`). |
| `public_key` ↔ `michi_id` coherence | **ENFORCED** | BLAKE3 domain-separated derivation verified on both `start` and `confirm` (`403 PAIRING_KEY_MISMATCH`). |
| Challenge nonce replay protection | **ENFORCED (NEW)** | `seen_challenge_nonces` (`MAX = 4096`, `600s` TTL, fail-closed `429`, replay rejected `400 INVALID_REQUEST`). |
| Rate limits (IP / identity / source / global) | **ENFORCED** | Per-IP 10/min (`start`) & 5/min (`confirm`); `PairingRegistry` 8/source & 4/identity; coordinator global cap 64 active. |
| Body size limit | **ENFORCED (HARDENED)** | `DefaultBodyLimit::max(4 * 1024)` on BOTH `/api/v1/pair/start` and `/api/v1/pair/confirm` (`413`). |
| Proxy trust | **ENFORCED** | `extract_client_ip` honors `X-Forwarded-For` strictly when `config.trust_proxy && config.is_trusted_proxy(&peer_ip)`. |
| PIN secrecy | **ENFORCED** | Never returned by `/pair/start`; never persisted to SQLite/disk; never logged; admin display requires verified HTTPS + admin auth + `Cache-Control: no-store`; wiped immediately on confirm/cancel/expire/exhaust/fail. |
| Privilege delimitation | **ENFORCED (HARDENED)** | `SERVER_CODE` and legacy QR issue `TokenType::Device` ONLY (`playback`, `queue`, `library_read`; `settings: false`). Strictly rejected from `/api/v1/aircat/status` (`403 HOME_SESSION_REQUIRED`), `/api/v1/aircat/manifest`, `/api/v1/aircat/authorize`, `/api/v1/aircat/download/*`, `/api/v1/aircat/enrollment-qr`, `/api/v1/home/*`, `/api/v1/pair/sessions`, and `/api/v1/link/devices`. |

---

## 4. Home Enrollment QR Provenance vs Structure (`S731-07`)

- **Structure validation:** `POST /api/v1/aircat/enrollment-qr/svg` verifies all 10 camelCase fields (`type`, `homeId`, `authorityMichiId`, `authorityPublicKeyBase64Url`, `sourceMichiId`, `pinnedBaseUrl`, `tlsSpkiSha256`, `nonceBase64Url`, `issuedAtMillis`, `expiresAtMillis`) against this server's live `HomeRootAuthority` and `AirCatTlsInfo`.
- **Server-issued nonce provenance (NEW in R1.7.3.1):** `GET /api/v1/aircat/enrollment-qr` registers `(nonce_base64_url, expires_at_millis)` in bounded RAM (`issued_enrollment_qr_nonces`, `MAX = 128`). `POST /api/v1/aircat/enrollment-qr/svg` requires that the submitted `nonceBase64Url` exists in `issued_enrollment_qr_nonces` with an exact matching unexpired `expiresAtMillis` — rejecting arbitrary client-invented nonces with `422 INVALID_ENROLLMENT_QR_PAYLOAD`.
- **Reuse & trust semantics (documented truthfully):** Rendering the SVG does not consume the nonce (so the WebUI can re-render during the 10-minute window); scanning the QR **never** grants trust or Home membership by itself. Actual Home enrollment executes a separate single-use Ed25519 PoP challenge (`POST /api/v1/home/enrollment/challenge` → `POST /api/v1/home/enrollment/request`, 120s TTL) plus explicit administrator approval (`POST /api/v1/home/enrollment/:request_id/approve`).

---

## 5. Mandatory Regression Matrix Mapping (`S731-T01` .. `S731-T25`)

| Test ID | Verification Target | Implementation |
|---|---|---|
| `S731-T01` | Irreversible admin cancellation + `PairingRegistry` purge | `s731_t01_t02_irreversible_cancellation_under_tombstone_pressure` |
| `S731-T02` | Pressure > 256 cancellations (265 cycles) | `s731_t01_t02_irreversible_cancellation_under_tombstone_pressure` |
| `S731-T03` | Concurrent cancellation of 6/12 simultaneous sessions | `s731_t03_concurrent_cancellation_of_multiple_sessions` |
| `S731-T04` | 50x `Barrier` cancel-vs-confirm race + deterministic SQLite `BEGIN IMMEDIATE` in-flight `Confirming` race | `s731_t04_linearizable_cancel_vs_confirm_races` |
| `S731-T05`, `S731-T06` | SQLite trigger-injected persistence failure -> zero orphan tokens, zero replay | `s731_t05_t06_db_persistence_failure_zero_orphan_tokens_and_no_replay` |
| `S731-T07`, `S731-T08`, `S731-T09` | Fail-closed active saturation (65th rejected `429`), expiry cleanup, RAM bounds | `s731_t07_t08_t09_fail_closed_saturation_expiry_and_memory_bounds` |
| `S731-T10`..`S731-T14` | Nonce replay, rate limits, 4 KiB body limit, key mismatch, wrong PIN, zero public PIN leak | `s731_t10_to_t14_public_start_hardening_replay_ratelimit_and_zero_pin_leak` |
| `S731-T15`, `S731-T16`, `S731-T17`, `S731-T20` | SERVER_CODE & legacy QR privilege delimitation, legacy QR SVG & single-use claim, revocation | `s731_t15_t16_t17_t20_privilege_delimitation_legacy_qr_and_revocation` |
| `S731-T18`, `S731-T19` | Home QR 10-field Kotlin contract + server-issued nonce provenance + Playwright/`zbarimg` decode | `s731_t18_t19_home_qr_kotlin_contract_and_nonce_provenance` + `test_r173_pairing_browser_e2e.py` |
| `S731-T21`, `S731-T24`, `S731-T25` | Restart persistence of identity/Home/SPKI, ML-006 schema, discovery status | `s731_t21_t24_t25_persistence_ml006_and_discovery_regression` |
| `S731-T22`, `S731-T23` | Real `docker run` R1.7.2 → R1.7.3.1 upgrade & rollback smoke | Executed with `scripts/zimaos_upgrade_r1731_docker_run.sh` & `scripts/zimaos_rollback_r1731_docker_run.sh` |
