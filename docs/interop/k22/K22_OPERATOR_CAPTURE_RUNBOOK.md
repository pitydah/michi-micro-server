# K22 Operator Physical Capture & Correlation Runbook (I07 / MS-PH10)

Use this runbook during physical ZimaOS + Android testing (`H20`) to capture synchronized, zero-secret boundary evidence and pinpoint the first failed transition of `MS-PH10`.

## 1. Pre-Capture Hygiene

1. Synchronize clocks (NTP) on ZimaOS and Android, and note approximate offset in milliseconds (`server_epoch_ms - android_epoch_ms`).
2. Confirm ZimaOS container is running with `RUST_LOG=info,michi_pairing_boundary=info` and strict TLS enabled (`/config` persistent, `/music:ro`, `/cache:rw`).
3. Confirm Android device is running Michi Music Mobile APK 967 (`7f98a046e307a3262d526f0ba61d078006387fad`) on the same LAN subnet.
4. NEVER pass `-k` / `--insecure` to `curl`; always pass `--cacert /path/to/michi-ca.pem`.

## 2. Synchronized Capture Commands

Start both captures BEFORE initiating QR scan or PIN pairing:

```bash
# Terminal 1 (ZimaOS / SSH): capture server boundary logs
docker logs -f --timestamps michi-micro-server 2>&1 | tee /tmp/k22_server_capture.log

# Terminal 2 (Workstation with adb): capture Android allowlist-only MichiInterop diagnostics
adb logcat -c
adb logcat -v time -s MichiInterop:I | tee /tmp/k22_mobile_capture.log
```

Fetch the server's non-secret `michi_id` via strict TLS (for origin hash verification):

```bash
curl --fail --cacert /path/to/michi-ca.pem https://<ZIMAOS_IP>:<HTTPS_PORT>/api/v1/server/info | jq -r '.michi_id'
```

## 3. Execute Pairing Sequence (`PH-02` / `PH-03`)

1. Open Micro Server WebUI over HTTPS (`https://<ZIMAOS_IP>:<HTTPS_PORT>`), sign in as admin, open Michi Link, and generate a fresh Home Enrollment QR.
2. Scan QR on Android Mobile, submit enrollment request, and approve/inspect in WebUI.
3. Wait 10 seconds after the failure or completion, then stop both `tee` captures (`Ctrl+C`).

## 4. Correlate Offline (`I03`)

```bash
python3 scripts/correlate_pairing_diagnostics.py \
  --mobile-log /tmp/k22_mobile_capture.log \
  --server-log /tmp/k22_server_capture.log \
  --server-michi-id "<SERVER_MICHI_ID>" \
  --skew-ms 3000 \
  --clock-offset-ms 0 \
  --json > /tmp/k22_correlation_report.json
```

Inspect `first_failure` in `/tmp/k22_correlation_report.json`:
- `CLIENT_ONLY` failure -> defect occurred on Android before HTTP transmission (e.g., QR parse, anchor persistence, TLS trust).
- `UNMATCHED_RESPONSE_LOST` -> Android timed out or TLS handshake failed before reaching Micro Server handler.
- `MATCHED_RESPONSE_LOST` -> Server processed request and logged status, but Android lost the HTTP response on wire.
- `MATCHED` with `status >= 400` -> Exact server boundary `reason` code (`IDENTITY_MISMATCH`, `BAD_SIGNATURE`, `HOME_ID_MISMATCH`, `MEMBER_REVOKED`, `PIN_MISMATCH`, etc.) identifies the root cause deterministically.
- `AMBIGUOUS` -> Re-run with a single client attempt or narrower `--skew-ms`.

## 5. Post-Capture Redaction Check

Verify zero raw PINs, bearer tokens, passwords, or private keys appear in `/tmp/k22_mobile_capture.log`, `/tmp/k22_server_capture.log`, and `/tmp/k22_correlation_report.json` before archiving evidence.
