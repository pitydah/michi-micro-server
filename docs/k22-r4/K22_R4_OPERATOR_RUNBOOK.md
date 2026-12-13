# K22-R4 Operator Runbook — Michi Micro Server (ZimaOS Staging Lab)

## Pre-Deployment Status & Scope

- **`READY_FOR_PRODUCTION = false`** (staging lab candidate only; **`H20_PHYSICAL = NO-GO`** until the owner runs physical Android + ZimaOS verification).
- **Target Architecture**: `linux/amd64` container archive built from the exact certified `main` commit (see `target/release-evidence/k22-r4/SHA256SUMS` and `target/release-evidence/k22-r4/R4_CERTIFICATION_MANIFEST.json`).
- **Schema Version**: SQLite Migration `060` (strictly additive on top of `001..059`; verified upgrade and rollback in `test_r4_a06_migration_v59_to_v60_rollback_and_keyset_query_plan` and `docs/k22-r4/R4_MIGRATION_ROLLBACK.md`).
- **Security Posture**: Strict TLS CA verification (`curl --cacert`), zero `-k` / zero verification bypass, zero hardcoded operator credentials in scripts or manifests, and read-only library mount (`/music:ro`).

## 1. Pre-Flight Backup (Before Loading or Starting Staging)

Perform a clean backup of existing server state **without modifying or copying over your original audio files**:

1. Stop any existing test instance cleanly if upgrading an existing staging volume (or use completely isolated staging paths in Step 3 so production/existing volumes remain untouched).
2. Back up `/config` (including `michi.db`, `cursor_hmac.key`, TLS material, and identity keys) and `/cache`:
   ```bash
   STAMP="$(date -u +%Y%m%dT%H%M%SZ)"
   mkdir -p "/DATA/AppData/michi-backups/${STAMP}"
   sqlite3 /DATA/AppData/michi-micro-server/config/michi.db \
     ".backup '/DATA/AppData/michi-backups/${STAMP}/michi.db'"
   tar -C /DATA/AppData/michi-micro-server -czf \
     "/DATA/AppData/michi-backups/${STAMP}/config-and-cache.tar.gz" config cache
   sha256sum "/DATA/AppData/michi-backups/${STAMP}/michi.db" \
     "/DATA/AppData/michi-backups/${STAMP}/config-and-cache.tar.gz" \
     > "/DATA/AppData/michi-backups/${STAMP}/BACKUP.SHA256SUMS"
   ```
3. Verify your audio library directory remains untouched and will be mounted strictly read-only (`:ro`).

## 2. Verify SHA-256 Integrity, Load Image, and Inspect Provenance

Copy the certified AMD64 TAR and `SHA256SUMS` to ZimaOS, then verify before loading:

```bash
# Replace <COMMIT12> with the exact certified commit prefix from R4_CERTIFICATION_MANIFEST.json
sha256sum -c SHA256SUMS --ignore-missing
docker load -i "michi-micro-server-k22-r4-<COMMIT12>-amd64.tar"
docker image inspect "michi-micro-server:k22-r4-<COMMIT12>" \
  --format 'Id={{.Id}} Arch={{.Architecture}}/{{.Os}} Revision={{index .Config.Labels "org.opencontainers.image.revision"}}'
```

Confirm:
- `Arch=amd64/linux`
- `Revision` matches the exact 40-char `certified_commit` in `R4_CERTIFICATION_MANIFEST.json`.

## 3. Isolated Staging Launch on ZimaOS

Run on isolated staging ports (`19090`/`19443`) and isolated staging volumes (`/DATA/AppData/michi-staging-r4/{config,cache,import}`) while mounting your music library strictly read-only (`/music:ro`). Provide operator credentials only via local environment or ZimaOS secret fields — never commit credentials to disk or runbooks:

```bash
mkdir -p /DATA/AppData/michi-staging-r4/{config,cache,import}
# Place your ZimaOS CA-signed server.crt and server.key in /DATA/AppData/michi-staging-r4/config/tls/
# Export MICHI_STAGING_ADMIN_USER and MICHI_STAGING_ADMIN_PASS in your interactive shell only.

docker run -d \
  --name michi-micro-server-k22-r4-staging \
  --restart unless-stopped \
  -p 19090:9090 \
  -p 19443:9443 \
  -v /DATA/AppData/michi-staging-r4/config:/config \
  -v /DATA/AppData/michi-staging-r4/cache:/cache \
  -v /DATA/AppData/michi-staging-r4/import:/import \
  -v /DATA/Media/Music:/music:ro \
  -e MICHI_TLS_CERT_PATH=/config/tls/server.crt \
  -e MICHI_TLS_KEY_PATH=/config/tls/server.key \
  -e MICHI_ADVERTISE_HOST="<ZIMAOS_LAN_IP>" \
  -e MICHI_PUBLIC_HTTPS_URL="https://<ZIMAOS_LAN_IP>:19443" \
  -e MICHI_MUSIC_PATH=/music \
  -e MICHI_AIRCAT_IMPORT_ROOT=/import \
  -e MICHI_AUTH_ENABLED=true \
  -e MICHI_AUTH_USERNAME="${MICHI_STAGING_ADMIN_USER}" \
  -e MICHI_AUTH_PASSWORD="${MICHI_STAGING_ADMIN_PASS}" \
  "michi-micro-server:k22-r4-<COMMIT12>"
```

## 4. Strict-TLS Readiness, Security, and Functional Verification (Zero `-k`)

1. Verify readiness and strict TLS chain:
   ```bash
   curl --cacert /path/to/zimaos-ca.crt -fsS "https://<ZIMAOS_LAN_IP>:19443/api/v1/server/info"
   curl --cacert /path/to/zimaos-ca.crt -fsS "https://<ZIMAOS_LAN_IP>:19443/health/ready"
   ```
   Confirm `ready: true`, `tls_ready: true`, exact `commit`, and `features.pair_start_v1` omitted (`SB01 = SIGNOFF_PENDING`).
2. Confirm release hardening and static asset ETag caching:
   ```bash
   # Must return HTTP 404 in release builds
   curl --cacert /path/to/zimaos-ca.crt -sS -o /dev/null -w '%{http_code}\n' \
     "https://<ZIMAOS_LAN_IP>:19443/test_pcm"
   # Must return strong ETag and 304 on conditional If-None-Match
   curl --cacert /path/to/zimaos-ca.crt -sSI "https://<ZIMAOS_LAN_IP>:19443/static/app.js"
   ```
3. Verify WebUI functional flows over HTTPS in your browser:
   - Sign in with your staging credentials, verify Dashboard Hero + Library (`Songs | Albums`), and verify Now Playing + Signal Truth.
   - Open **Michi Link**: confirm 5-step stepper starts prior to Step 5 ("Active") until an external Home member is enrolled; generate Home QR, test enrollment approval/rejection, and verify Access Grants + Transfer Center.
   - Verify AirCat Push into `/music:ro` yields HTTP `202 IMPORT_PENDING` and succeeds (`200 PUBLISHED`) when retried via Transfer Center (or `POST /api/v1/aircat/push/:id/retry` with `{"destination_root_id":"import_0"}`) targeting the writable `/import` root.
4. Physical H20 gate (owner-executed on real Android phone + ZimaOS LAN):
   - Pair Michi Music Mobile over LAN HTTPS with SPKI pin, verify Home enrollment, AirCat transfer, playback/queue control, and revocation. Only after owner-recorded physical evidence passes may `H20_PHYSICAL` move from `NO-GO`.

## 5. Safe Backup-Restore Rollback (v60 -> v59 or Clean Removal)

If staging fails or you need to restore a prior instance:

1. Stop and remove the staging container:
   ```bash
   docker stop michi-micro-server-k22-r4-staging
   docker rm michi-micro-server-k22-r4-staging
   ```
2. If you upgraded an existing volume and need to roll back SQLite from v60 to v59:
   - Verify your pre-flight backup checksum (`sha256sum -c BACKUP.SHA256SUMS`).
   - Restore `michi.db` from `/DATA/AppData/michi-backups/${STAMP}/michi.db` (or follow `docs/k22-r4/R4_MIGRATION_ROLLBACK.md` — Migration 060 only adds nullable columns on `aircat_push_journal`, `VIRTUAL` sort columns on `tracks`/`catalog_albums`, and secondary indexes without altering existing data).
3. Restart the previous known-good container image and confirm `GET /health/ready` returns `200` and `POST /api/v1/backup/verify` passes.
4. Original files under `/music` are never altered by staging (`:ro` mount).
