# MS-PH10 Physical Pairing Root Cause & Laboratory Audit Report

- **Incident ID:** `MS-PH10`
- **Base Commit Audited:** `9e9ca6a15579634e9a01871d080a6f9d7e6d3fd6` (K20.1)
- **Physical Incident Status:** `ROOT_CAUSE_PENDING` (`H20_NO_GO`, `BLOCKED_EXTERNAL_PHYSICAL`)
- **Mobile Reference (Read-Only Audit):** APK 945, `fix/r1732-physical-pairing-recovery` @ `cef2f985` (functional `7993ad5d`), PR #36 Draft
- **Backend Delta vs Mobile Lab Baseline (`3511ecbd..9e9ca6a1`):** Zero changes in `pair.rs`, `aircat.rs`, `home_tls_policy.rs`, `auth.rs`, `events.rs`, `ws.rs`, or `server.rs`. Wire DTOs between Mobile `LinkClient.kt` and Micro Server `michi-identity` match field-for-field.

## 1. Local Defects Confirmed & Fixed (RED -> GREEN on Real HTTPS Server + Chromium)

Although the Dec 6 physical field failure lacks ZimaOS server logs and Android logcat (so physical causality remains `ROOT_CAUSE_PENDING`), systematic forensic audit of the exact K20.1 `9e9ca6a1` candidate uncovered **four concrete functional defects** in Micro Server's WebUI pairing boundary that directly prevent pending Mobile requests from appearing or behaving reliably in the admin UI:

1. **B-01 (`PH10-04` / `P36` — Stale Admin Gate After Login on Michi Link):**
   - **Boundary:** `crates/michi-api/webui-js/04-shell-lifecycle.js` (`bootstrapProtected()`).
   - **Failure on `9e9ca6a1` (RED proven):** If the operator opens `Michi Link` while unauthenticated/checking and then signs in as admin, `bootstrapProtected()` never invoked the active section loader (`michilink`: `loadEcosystemDevices(); scheduleLivePairingRefresh('all')`). Both `#home-pending-enrollments-list` and `#pin-sessions-list` stayed stuck on `"Inicia sesion como administrador por HTTPS..."`, hiding any pending Mobile PIN session or Home enrollment request already created in the backend.
   - **Minimal Fix:** Extracted `qhLoadProtectedSection(section)` and invoked it after `setupLiveEvents()` in `bootstrapProtected()`.

2. **B-02 (`PH10-07` — Initial WebSocket Connect Bootstrap Race):**
   - **Boundary:** `crates/michi-api/webui-js/05-live-status.js` (`setupLiveEvents()`).
   - **Failure on `9e9ca6a1`:** `socket.onopen` only triggered `scheduleLivePairingRefresh('all')` when `State.eventWsEverDisconnected` was `true`. Events emitted by Mobile during the 5-request bootstrap window before initial WebSocket open were missed.
   - **Minimal Fix:** Trigger coalesced `scheduleLivePairingRefresh('all')` on `socket.onopen` whenever `#page-michilink` is visible (first connect or reconnect), preserving the 150ms debounce coordinator and zero new module edges.

3. **B-03 (`PH10-04` / `R03` — Hung Refresh Cancelling PIN Expiry & Sibling PIN Wipe):**
   - **Boundary:** `crates/michi-api/webui-js/08-link.js` (`loadPairingSessions()`).
   - **Failure on `9e9ca6a1` (RED proven):** `loadPairingSessions()` cancelled `_pinExpiryTimer` before the HTTP request settled (so a stalled refresh left an expired PIN visible indefinitely), and the timer callback wiped `.pin-code-display` from all cards rather than only expired sessions.
   - **Minimal Fix:** Track authoritative per-session expiry timestamps in `_pinExpiryBySession`; never cancel an active expiry timer until a newer response commits (or auth invalidates); purge only cards whose `expiresAtMs <= Date.now()` while preserving unexpired sibling PINs.

4. **B-04 (`PH10-04` / `R03` — Auth Generation Fencing & Unfocused Keyed Reconciliation):**
   - **Boundary:** `crates/michi-api/webui-js/08-link.js` (`refreshHomeEnrollmentRequests()` and `loadPairingSessions()`).
   - **Failure on `9e9ca6a1` (RED proven):** Requests fenced on `_authEpoch` without `AuthSession.generation` and rebuilt DOM nodes whenever unfocused.
   - **Minimal Fix:** Fence on BOTH `_authEpoch` and `AuthSession.generation`, reject missing/duplicate IDs fail-closed, and reconcile keyed DOM nodes consistently with and without focus.

## 2. Why Physical MS-PH10 Remains `ROOT_CAUSE_PENDING` (`H20_NO_GO`)

- No physical ZimaOS container logs, HTTP status codes, browser DevTools network traces, or Android APK 945 logcat from the Dec 6 physical test were available in the workspace.
- Laboratory passes (`test_ms_ph10_pairing_recovery.py`, `test_r173_pairing_browser_e2e.py`, Rust `interop_r1_7_3_pairing_recovery_tests` / `home_trust_v2_tests`) prove Micro Server backend + WebUI convergence in a controlled HTTPS lab, **NOT** physical LAN/Android closure.
- Next physical action: operator executes `MS_PH10_OPERATOR_CAPTURE_RUNBOOK.md` on the existing ZimaOS container + APK 945 without wiping data, filling `MS_PH10_ATTEMPT_TEMPLATE.json` to pinpoint the first divergent physical transition.
