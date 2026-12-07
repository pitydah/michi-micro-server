# K21 H20 Operator Physical Capture Runbook (ZimaOS + Android)

> This runbook is executed manually by the operator on physical hardware. Automated agents do NOT write to ZimaOS or install APKs on Android devices.

## Prerequisites

1. Verify exact Micro Server staging container digest/SHA on ZimaOS (`docker inspect` OCI revision + `/api/v1/server/info`).
2. Verify exact Android APK `versionCode`, signer SHA-256 (`ffc9339e690a0e54979afe2a438f259db6bca0ffc8cfad255e4590adc63b1fcf`), and embedded ZimaOS CA fingerprint (`aapt dump badging` / `apksigner verify`). Confirm whether an APK built from `695791ee` (post-952 `C01/KR-01`) is available before choosing between 952 and a newer build.
3. Open HTTPS WebUI (`https://<ZIMAOS_IP>:<HTTPS_PORT>/`) and sign in as administrator.

## Live Capture Commands (Zero Secrets)

1. **Server boundary log capture (ZimaOS host):**
   ```bash
   docker logs -f --timestamps <michi-container> 2>&1 | grep -E "michi_pairing_boundary|Pairing|home_enrollment" | tee k21_server_boundary.log
   ```
2. **Android logcat capture (workstation with ADB):**
   ```bash
   adb -s <DEVICE_SERIAL> logcat -v time | grep -Ei "Michi|AirCat|LinkClient|SyncViewModel|HomeEnrollment" | tee k21_android_pairing.log
   ```

## Physical Verification Checklist (H20)

1. **Home Enrollment (D-002):**
   - WebUI -> Michi Link -> `Generate Home QR` over HTTPS.
   - Android -> Scan Home QR -> verify TLS SPKI matches WebUI -> verify anchor persisted.
   - Android -> explicitly tap **"Request membership" / "Solicitar membresia"**.
   - Verify `phase=home_request status=202` in `k21_server_boundary.log` and pending card appears in WebUI.
   - WebUI -> click **Approve** -> verify `phase=home_approve status=200`.
   - Android -> verify authenticated Home session completes and executes a protected AirCat/library read.
   - Test process death / reboot persistence and admin revocation (`401` on next protected read).
2. **Numeric PIN Pairing (`SERVER_CODE`):**
   - Android -> start PIN pairing -> verify `phase=pin_start status=200` and 6-digit PIN appears in WebUI HTTPS PIN panel.
   - Test wrong PIN (`401`, retryable), correct PIN (`200`, `phase=pin_confirm`), protected read, admin cancel (`404 PAIRING_NOT_FOUND` -> terminal `EXPIRED`), 5-min expiry, and admin revocation (`401`, no silent re-pair).
3. **Honest Reporting:**
   - Only after ALL physical checks pass with correlated server + Android traces may the operator promote `H20` from `NO-GO` and resolve `MS-PH10` from `ROOT_CAUSE_PENDING`.
