# K21 MS-PH10 Root Cause & Interoperability Status Report

## Honest Classification

- **MS-PH10 physical incident status:** `ROOT_CAUSE_PENDING`
- **H20 physical acceptance gate:** `NO-GO`
- **READY_FOR_PRODUCTION:** `false`

No laboratory test, WebUI fix, or CI green run is substituted for physical Android + ZimaOS trace evidence.

## What Is Proven (Separated by Evidence Layer)

1. **`REAL_BACKEND` + `REAL_BROWSER` (Micro Server K20.2 / K21):**
   - B01 (`qhLoadProtectedSection`), B02 (`setupLiveEvents` coalesced refresh), B03 (per-session `_pinExpiryBySession` sweep), and B04 (keyed DOM reconciliation with/without focus + `AuthSession.generation` fencing) remain verified and regression-protected.
   - Real HTTPS Rust backend cleanly handles full PIN lifecycle (`start -> admin HTTPS list -> confirm -> protected read -> revoke -> 401`, wrong PIN `401`, admin cancel `404 PAIRING_NOT_FOUND`, replay `400`, per-identity/per-source concurrency caps vs IP `429`), and full Home enrollment lifecycle (`QR -> challenge -> request -> pending -> admin approve -> member cert -> auth challenge -> auth session -> protected AirCat read -> server restart persistence -> admin revoke -> 401`).
   - K21 Phase B adds minimal, zero-secret structured boundary logs (`target: "michi_pairing_boundary"`) with 8-hex-char SHA-256 pseudonyms (`id#<8hex>`) on `pin_start`, `pin_confirm`, `pin_cancel`, `home_request`, `home_approve`, and `home_reject` so the very first physical operator run immediately locates any divergent boundary without leaking PINs, bearer tokens, claim tokens, or headers.
2. **`PRODUCTION_CLIENT_LAB` (Mobile PR #36 @ `695791ee`, read-only context):**
   - `R1732PairingViewModelLabTest` 6/6 PASS and `R1732HomeMembershipLabTest` 2/2 PASS against frozen `3511ecbdec`.
   - Mobile resolved `D-001`, `D-008`, `D-009`, `D-010`, `D-011`, and `C01/KR-01`.
3. **`PHYSICAL` (2026-12-06 ZimaOS `9e9ca6a1` + Android APK `945`):**
   - Home QR scan saved the local anchor (`michi_aircat_home_anchors_secure.xml`) with exact TLS/SPKI match (`0PuN3hPVTvr+mG0DQPHYna+lhNJJLjoYSRKc0m0dnXs=`).
   - No `POST /api/v1/home/enrollment/request` was observed on the physical server because the operator had not tapped "Solicitar membresia" after scanning the QR (D-002).
   - K21 WebUI (`P38-res`) now explicitly guides the operator through all 3 steps (Scan QR to save anchor -> Tap "Request membership" in Mobile -> Refresh & approve on server -> Complete mutual authentication).

## Remaining Required Physical Closure

Execute `docs/interop/k21/K21_H20_OPERATOR_CAPTURE_RUNBOOK.md` on operator hardware (ZimaOS staging container + Android phone) and correlate `michi_pairing_boundary` server logs with Android `logcat` before changing `MS-PH10` or `H20`.
