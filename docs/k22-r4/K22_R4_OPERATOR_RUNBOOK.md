# K22-R4 & Sprint Definitivo R1.1 Operator Runbook — Michi Micro Server (ZimaOS Staging Lab)

## Pre-Deployment Status & Scope

- **`READY_FOR_PRODUCTION = false`** (staging lab candidate only; **`H20_PHYSICAL = NO-GO`** until the owner runs physical Android + ZimaOS verification; **`SB01 = SIGNOFF_PENDING`**; **`MOBILE_MSH = BLOCKED_CLIENT`**; **`NATIVE_SAFARI = NOT_RUN_EXTERNAL_PLATFORM`**).
- **Target Architecture**: `linux/amd64` container archive built from the exact merged `main` commit (`michi-micro-server-terminal-<COMMIT12>-amd64.tar` under `target/release-evidence/k22-r4/final/` with `SHA256SUMS`).
- **Schema Version**: SQLite Migration **`061`** (strictly additive on top of `001..060`: `change_journal.seq`, `change_journal_meta`, `import_file_journal`). **Schema 61 cannot downgrade in-place onto a schema 60 binary** — the fail-closed migration guard (`R6-E02`) intentionally refuses startup on `61 > 60`.
- **Security Posture**: Strict TLS CA verification (`curl --cacert`), zero `-k` / zero verification bypass, zero `chmod 777`, zero hardcoded operator credentials in scripts or manifests, read-only library mount (`/music:ro`), explicit writable import root (`MICHI_AIRCAT_IMPORT_ROOT=/import`), and strict preservation of `/config/server_id` and `/config/cursor_hmac.key`.

## 1. Pre-Flight Backup (Before Loading or Upgrading Staging)

Perform a clean backup of existing server state **without modifying or copying over your original audio files**:

1. Export an authenticated backup bundle while the current instance is healthy:
   ```bash
   STAMP="$(date -u +%Y%m%dT%H%M%SZ)"
   mkdir -p "/DATA/AppData/michi-backups/${STAMP}"
   curl --cacert /path/to/zimaos-ca.crt -fsSL \
     -H "Authorization: Bearer ${MICHI_ADMIN_TOKEN}" \
     "https://<ZIMAOS_LAN_IP>:19443/api/v1/backup/bundle" \
     -o "/DATA/AppData/michi-backups/${STAMP}/michi-backup-pre-schema61.tar.gz"
   ```
2. Stop any existing test instance cleanly (`docker stop -t 15`) so SQLite WAL checkpoints completely (or use completely isolated staging paths in Step 3 so existing volumes remain untouched).
3. Back up `/config` (preserving `michi.db`, `server_id`, `cursor_hmac.key`, Ed25519 identity, Home root, TLS material, grants, and revocations) and `/cache`:
   ```bash
   sqlite3 /DATA/AppData/michi-micro-server/config/michi.db \
     ".backup '/DATA/AppData/michi-backups/${STAMP}/michi.db'"
   tar -C /DATA/AppData/michi-micro-server -czf \
     "/DATA/AppData/michi-backups/${STAMP}/config-and-cache.tar.gz" config cache
   sha256sum "/DATA/AppData/michi-backups/${STAMP}/michi.db" \
     "/DATA/AppData/michi-backups/${STAMP}/michi-backup-pre-schema61.tar.gz" \
     "/DATA/AppData/michi-backups/${STAMP}/config-and-cache.tar.gz" \
     > "/DATA/AppData/michi-backups/${STAMP}/BACKUP.SHA256SUMS"
   ```
4. Verify your audio library directory remains untouched and will be mounted strictly read-only (`/music:ro`). **Never delete `/config/server_id` or `/config/cursor_hmac.key`** to troubleshoot pairing or upgrades; startup fails closed if `server_id` is missing alongside existing installation markers (`R6-E03`).

## 2. Verify SHA-256 Integrity, Load Image, and Inspect Provenance

Copy the certified AMD64 TAR and `SHA256SUMS` to ZimaOS, then verify before loading:

```bash
# Replace <COMMIT12> with the exact merged main commit prefix from SHA256SUMS
sha256sum -c SHA256SUMS --ignore-missing
docker load -i "michi-micro-server-terminal-<COMMIT12>-amd64.tar"
docker image inspect "michi-micro-server:terminal-<COMMIT12>" \
  --format 'Id={{.Id}} Arch={{.Architecture}}/{{.Os}} Revision={{index .Config.Labels "org.opencontainers.image.revision"}}'
```

Confirm:
- `Arch=amd64/linux`
- `Revision` matches the exact 40-char merged `main` commit SHA.

## 3. Isolated Staging Launch on ZimaOS

Run on isolated staging ports (`19090`/`19443`) and isolated staging volumes (`/DATA/AppData/michi-staging-r4/{config,cache,import}`) while mounting your music library strictly read-only (`/music:ro`). Provide operator credentials only via local environment or ZimaOS secret fields — never commit credentials to disk or runbooks:

```bash
mkdir -p /DATA/AppData/michi-staging-r4/{config,cache,import}
# Place your ZimaOS CA-signed server.crt and server.key in /DATA/AppData/michi-staging-r4/config/tls/
# Export MICHI_STAGING_ADMIN_USER and MICHI_STAGING_ADMIN_PASS in your interactive shell only.

docker run -d \
  --name michi-micro-server-terminal-staging \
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
  "michi-micro-server:terminal-<COMMIT12>"
```

## 4. Strict-TLS Readiness, Security, and Functional Verification (Zero `-k`)

1. Verify readiness, persistent `server_id`, and strict TLS chain:
   ```bash
   curl --cacert /path/to/zimaos-ca.crt -fsS "https://<ZIMAOS_LAN_IP>:19443/api/v1/server/info"
   curl --cacert /path/to/zimaos-ca.crt -fsS "https://<ZIMAOS_LAN_IP>:19443/health/ready"
   ```
   Confirm `ready: true`, `tls_ready: true`, exact `commit`, unchanged `server_id`, and `features.pair_start_v1` omitted (`SB01 = SIGNOFF_PENDING`).
2. Confirm release hardening and static asset ETag caching:
   ```bash
   # Must return HTTP 404 in release builds
   curl --cacert /path/to/zimaos-ca.crt -sS -o /dev/null -w '%{http_code}\n' \
     "https://<ZIMAOS_LAN_IP>:19443/test_pcm"
   # Must return strong ETag and 304 on conditional If-None-Match
   curl --cacert /path/to/zimaos-ca.crt -sSI "https://<ZIMAOS_LAN_IP>:19443/static/app.js"
   ```
3. Verify WebUI functional flows over HTTPS in your browser:
   - Sign in with your staging credentials, verify Dashboard Hero, Library (`Songs | Albums` with editorial Album Detail Header + Play + focus-return), Smart Playlist provenance badges, and Now Playing + Queue hierarchy (active + Up Next + Signal Truth).
   - Open **Michi Link**: confirm single primary CTA (`btn-home-qr-generate`), 5-step stepper, Access Grants CAS, and Transfer Center (`PUBLISHED` / `IMPORT_PENDING` / `FAILED`/`QUARANTINED` states and selection persistence).
   - Open **Settings -> Maintenance**: confirm Schema `60 -> 61` rollback advisory (`#qh-backup-schema-advisory`), Backup/Restore, and Database Integrity check.
   - Verify AirCat Push into `/music:ro` yields HTTP `202 IMPORT_PENDING` and succeeds (`200 PUBLISHED`) when retried via Transfer Center (or `POST /api/v1/aircat/push/:id/retry` with `{"destination_root_id":"import_0"}`) targeting the writable `/import` root.
   - If an Import rollback encounters an unproven or tampered published file, the server fails closed with HTTP `409 ROLLBACK_RECONCILIATION_REQUIRED` preserving staging and `import_file_journal` rows for manual inspection.
4. Physical H20 gate (owner-executed on real Android phone + ZimaOS LAN):
   - Pair Michi Music Mobile over LAN HTTPS with SPKI pin, verify Home enrollment, AirCat transfer, playback/queue control, and revocation. Only after owner-recorded physical evidence passes may `H20_PHYSICAL` move from `NO-GO`.

## 5. Safe Rollback from Schema 61 to Schema 60 with Isolated Revocation Reconciliation

> **CRITICAL SECURITY INVARIANT**: Rolling back `/config/michi.db` from a pre-upgrade schema 60 snapshot could otherwise resurrect any client, API key, Home device, or playlist share that was revoked while running schema 61. **NEVER expose a rolled-back snapshot to the LAN until revocations and rotated shares from the schema 61 interval have been reconciled in isolation.**

1. Before stopping the schema 61 instance, export the list of revocations, deleted users/keys, and revoked/rotated playlist shares performed after the upgrade.
2. Stop and remove the schema 61 container cleanly:
   ```bash
   docker stop -t 15 michi-micro-server-terminal-staging
   docker rm michi-micro-server-terminal-staging
   ```
3. Verify the pre-upgrade schema 60 backup checksum (`sha256sum -c BACKUP.SHA256SUMS`) and restore `/config` from `/DATA/AppData/michi-backups/${STAMP}/config-and-cache.tar.gz` (preserving the original `server_id` and `cursor_hmac.key`). Do **not** point a schema 60 binary at a schema 61 database (it will fail closed).
4. Start or inspect the restored schema 60 state **in complete network isolation** (`--network none` or loopback-only `127.0.0.1`) and reconcile every revocation and unshared/rotated playlist recorded in Step 1 so revoked principals and old share codes remain permanently denied.
5. Only after confirming in isolation that:
   - `server_id` matches the original installation identity,
   - every revoked principal/token/share from the schema 61 window is denied (`401`/`403`/`404`), and
   - legitimate non-revoked clients still authenticate and `POST /api/v1/backup/verify` passes,
   re-expose the schema 60 container on its LAN staging ports.
6. Original audio files under `/music` are never altered by staging (`:ro` mount).
