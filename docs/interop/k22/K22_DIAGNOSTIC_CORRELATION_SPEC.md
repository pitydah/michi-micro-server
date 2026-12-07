# K22 Diagnostic Correlation Specification (I02 / I03)

- Correlator CLI: `scripts/correlate_pairing_diagnostics.py`
- Automated Test Suite: `scripts/tests/test_correlate_pairing_diagnostics.py`
- Rust Boundary Telemetry & Secret-Leakage Test: `crates/michi-api/tests/k22_interop_boundary_telemetry_tests.rs`

## 1. Non-Secret Telemetry Contract (Zero New Wire Headers)

Both Mobile and Micro Server emit strictly allowlist-only structured events without transmitting raw secrets, PINs, tokens, cookies, passwords, Authorization headers, or free-form request bodies:

1. **Mobile (`MichiInterop`, `PairingDiagnostics.kt`):**
   - Fields: `op`, `phase`, `modality`, `result`, optional `origin=o_<12hex>` (`"o_" + sha256(sourceMichiId)[0..12]`), `epoch`, `method`, sanitized `path`, `status`, `code`, `durationMs`, `attempt`, `persistence`, `crypto`.
2. **Micro Server (`target: "michi_pairing_boundary"`):**
   - Success events (`pair.rs`, `aircat.rs`): `phase`, `route`, `status`, pseudonymized `session_ref`/`request_ref`/`client_ref` (`"id#" + sha256(raw)[0..8]`).
   - Rejection events (added in K22 `I02` via `emit_pairing_boundary_rejection`): `phase`, `route`, `status`, allowlisted static `reason` (`RATE_LIMITED`, `NONCE_REPLAYED`, `NONCE_STORE_SATURATED`, `ACTIVE_CAPACITY_FULL`, `START_REJECTED`, `ALREADY_CONSUMED`, `SESSION_EXPIRED`, `ATTEMPTS_EXCEEDED`, `SESSION_CANCELLED`, `SESSION_NOT_FOUND`, `PIN_MISMATCH`, `CONFIRM_REJECTED`, `IDENTITY_MISMATCH`, `BAD_SIGNATURE`, `MEMBER_REVOKED`, `ENROLLMENT_QUEUE_FULL`, `ENROLLMENT_STORE_UNAVAILABLE`), pseudonymized `entity_ref` (`id#<8hex>`).
   - Fixed in K22 `I02`: raw `X-Michi-Device-Id` and `device_name`/`session_id` logs in `pair.rs` replaced with pseudonymized refs (`device_ref`, `session_ref`).

## 2. Correlation Algorithm & Classifications

Given `--mobile-log`, `--server-log`, `--skew-ms` (default 3000), optional `--clock-offset-ms` (server minus mobile), and optional `--server-michi-id`:

1. **Origin Verification:** When `--server-michi-id` is supplied, compute `o_<12hex>`. Any Mobile event carrying a different `origin=` is classified `ORIGIN_MISMATCH` and never falsely matched to this server.
2. **Local-Only Mobile Phases:** `DISCOVERY`, `SERVER_SELECTION`, `PREPARATION`, `QR_RECEIVED`, `QR_VALIDATED`, `ANCHOR_REGISTERED`, `HOME_PERSISTED`, `PERSISTENCE`, `RECONCILIATION` (with no HTTP path) are classified `CLIENT_ONLY`.
3. **Candidate Matching:** Server events match a Mobile event iff phase maps cleanly, normalized route matches (`/uuid` -> `/:id`), HTTP status matches (when present on both sides), and `|server_ts - (mobile_ts + clock_offset_ms)| <= skew_ms`.
4. **Disambiguation Policy (Fail-Closed):**
   - `1` candidate + both statuses present -> `MATCHED`
   - `1` candidate + Mobile `status=None` & `result=FAILED` -> `MATCHED_RESPONSE_LOST`
   - `>= 2` candidates -> `AMBIGUOUS` (explicitly reported; NEVER guesses which concurrent session matched)
   - `0` candidates -> `UNMATCHED_RESPONSE_LOST` (no Mobile status) or `UNMATCHED_SERVER_SILENT` (Mobile got HTTP status from another hop/proxy)
5. **First Failure Detection:** The correlator records the earliest event where `result=FAILED`, `status >= 400`, or classification indicates response loss.
