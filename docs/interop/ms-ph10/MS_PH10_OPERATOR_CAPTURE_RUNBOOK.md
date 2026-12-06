# MS-PH10 Operator Non-Destructive Capture Runbook

**Purpose:** Capture exact correlated evidence from the existing ZimaOS deployment and Android APK 945 **before** deploying any new container image or resetting credentials.

## Rules (Mandatory)
- Do **NOT** uninstall APK 945, clear app data, reset SQLite DB, revoke active Home membership, or regenerate CA/certificates.
- Do **NOT** use `curl -k`, print `.Config.Env`, or publish raw HAR / logcat / QR payloads / PIN codes / Bearer tokens / cookies.
- Test ONE modality per time window (Window 1: Home QR -> Request Membership -> Admin Approve -> Protected Op; Window 2: PIN with separate test identity if phone already has Home membership).

## Step 1 — ZimaOS Read-Only Provenance & Log Capture
```bash
docker ps --format 'table {{.Names}}\t{{.Image}}\t{{.Status}}'
CONTAINER=michi-micro-server-k201  # verify real container name first
docker inspect --format 'image={{.Image}} status={{.State.Status}}' "$CONTAINER"
docker image inspect "$(docker inspect --format '{{.Image}}' "$CONTAINER")" \
  --format 'id={{.Id}} revision={{index .Config.Labels "org.opencontainers.image.revision"}} arch={{.Architecture}}'
docker inspect --format '{{range .Mounts}}{{println .Destination "RW=" .RW}}{{end}}' "$CONTAINER"

# Verify HTTPS health and served asset hashes using existing trusted CA (NEVER -k)
CA=/DATA/AppData/michi-r172-artifacts/ca.crt
ORIGIN=https://192.168.31.69:19443
curl -fsS --cacert "$CA" --noproxy '*' "$ORIGIN/health/ready"
curl -fsS --cacert "$CA" --noproxy '*' "$ORIGIN/api/v1/server/info"
curl -fsS --cacert "$CA" --noproxy '*' "$ORIGIN/static/app.js" | sha256sum
curl -fsS --cacert "$CA" --noproxy '*' "$ORIGIN/static/styles.css" | sha256sum

# Private local log capture (sanitize before sharing!)
umask 077
docker logs --since 15m --timestamps "$CONTAINER" > /tmp/micro-server-pairing-local.log 2>&1
```

## Step 2 — Android APK 945 Verification & Logcat Capture (CachyOS)
```bash
adb devices -l
# Replace SERIAL if multiple devices are attached
adb -s "$SERIAL" shell dumpsys package org.michimusic.mobile.debug | grep -E 'versionCode=|versionName='
# Expected: versionCode=945

# Record UTC start time, run ONE pairing attempt, then capture window without clearing buffers:
umask 077
adb -s "$SERIAL" logcat -d -v time | grep -iE 'MichiLink|Pairing|HomeEnrollment|AirCat|SyncViewModel' > /tmp/mobile-pairing-local.log
```

## Step 3 — Browser DevTools Check (Admin HTTPS Session)
1. Confirm exact browser URL matches `https://192.168.31.69:19443/` (NOT `http://`).
2. Record only sanitized route templates + HTTP status + response timing for:
   - `/api/auth/check`, `/api/v1/aircat/status`, `/api/v1/home/enrollment/pending`, `/api/v1/pair/sessions`, `/api/v1/events` (WS upgrade 101 vs 401/403).
3. Populate a copy of `MS_PH10_ATTEMPT_TEMPLATE.json` with redacted IDs only and identify `first_divergent_transition`.
