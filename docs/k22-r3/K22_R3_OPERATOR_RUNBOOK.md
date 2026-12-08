# K22-R3 Operator Runbook (ZimaOS Staging, Backup/Rollback, and Unexecuted Physical Matrix H20)

## 1. Execution Status and Safety Boundaries

- **Lab staging verification**: EXECUTED AND VERIFIED in isolated Docker/HTTPS lab (synthetic CA, synthetic audio, zero production credentials).
- **Physical ZimaOS / Android H20 matrix**: **NO-GO (NOT EXECUTED)** — requires explicit operator execution with physical hardware. Do NOT treat lab results as physical H20 clearance.
- **Hard prohibitions**:
  - Never disable TLS verification (`curl -k` is forbidden; always use `--cacert <CA_PEM>`).
  - Never expose or export admin tokens, raw PINs, TLS private keys, QR raw payloads, or personal music filenames in logs or reports.
  - Never delete, overwrite, or reset existing `/music` files or production SQLite databases without a verified pre-upgrade backup and SHA-256 checksum.

## 2. Pre-Deployment Verification Checklist (Staging -> Physical Candidate)

1. **Verify Artifact Provenance**
   - Verify exact Docker tar SHA-256 against `target/release-evidence/k22-r3/SHA256SUMS`:
     ```bash
     sha256sum -c target/release-evidence/k22-r3/SHA256SUMS
     ```
   - Load image and inspect labels/arch:
     ```bash
     docker load -i target/release-evidence/k22-r3/michi-micro-server-k22-r3-amd64.tar
     docker inspect michi-micro-server:k22-r3-staging --format '{{.Architecture}} {{json .Config.Labels}}'
     ```
   - Confirm `Architecture == amd64` and `MICHI_BUILD_COMMIT` matches the certified commit in `docs/k22-r3/R3_CERTIFICATION_MANIFEST.json`.
   - Record Mobile APK provenance before physical run: exact `versionCode`, APK SHA-256, signing certificate fingerprint, and CA bundle fingerprint.

2. **Mandatory Configuration and Database Backup**
   - Stop the running Micro Server container cleanly so SQLite WAL flushes:
     ```bash
     docker stop michi-micro-server
     ```
   - Back up the SQLite database (`michi.db`, `-wal`, `-shm`) and TLS/identity directory into a timestamped backup directory and record checksums:
     ```bash
     BACKUP_DIR="/var/backups/michi-pre-k22-r3-$(date -u +%Y%m%dT%H%M%SZ)"
     mkdir -p "$BACKUP_DIR"
     cp -a /data/michi/* "$BACKUP_DIR/"
     sha256sum "$BACKUP_DIR"/* > "$BACKUP_DIR/SHA256SUMS"
     sqlite3 "$BACKUP_DIR/michi.db" "PRAGMA integrity_check;"
     ```
   - Confirm `PRAGMA integrity_check;` outputs `ok` before proceeding.

3. **Volume Mounts and AirCat Push Root Configuration (ZimaOS)**
   - Keep the primary library mount read-only (`/music:/music:ro`) to protect original audio files, and mount `/cache:/cache:rw` persistently so staged `IMPORT_PENDING` AirCat Push payloads survive container restarts.
   - If AirCat Push publishing is desired on ZimaOS without making `/music` writable, mount a dedicated writable import volume and configure `MICHI_AIRCAT_IMPORT_ROOT` (exposed as root `import_0` via `GET /api/v1/admin/aircat/roots`):
     ```bash
     -v /DATA/AppData/michi/config:/config:rw \
     -v /DATA/AppData/michi/cache:/cache:rw \
     -v /DATA/Media/Music:/music:ro \
     -v /DATA/Media/MichiInbox:/music-inbox:rw \
     -e MICHI_AIRCAT_IMPORT_ROOT=/music-inbox
     ```
   - To retry a previously staged `IMPORT_PENDING` session against the authorized writable import root, explicitly pass `{"destination_root_id": "import_0"}` to `POST /api/v1/aircat/push/:session_id/retry`. Without an explicit writable target root, retry stays fail-closed (`202 IMPORT_PENDING`) and never silently reroutes files.

## 3. Lab-Verified Strict-TLS Smoke Procedure

Executed against the staged `linux/amd64` container with synthetic CA (`/tmp/.../ca.crt`, ZERO `-k`):
1. `GET https://127.0.0.1:<port>/health/live` -> `200 OK`.
2. `GET https://127.0.0.1:<port>/api/v1/server/info` -> `200 OK`, verify `capabilities.pair_start_v1` is JSON boolean (`true` or `false`), never string/number.
3. `GET https://127.0.0.1:<port>/test_pcm` -> `404 Not Found` (test endpoints disabled in production binary).
4. Static WebUI `GET /app.js` -> returns strong `ETag` and `Vary: Accept-Encoding`; conditional `If-None-Match` returns `304 Not Modified`.
5. Unauthenticated protected route `GET /api/v1/tracks` -> `401 Unauthorized`.
6. Freshly paired/enrolled principal:
   - Read-only routes (`/api/v1/access/me`, `/api/v1/tracks`, `/api/v1/playback/state`) -> `200 OK`.
   - Mutating routes (`/api/v1/playback/command`, `/api/v1/queue/items`, `/api/v1/tracks/:id/stream`) -> `403 Forbidden` until explicitly granted by admin.
7. AirCat Push under `/music:ro`:
   - Fake audio payload (`fake.flac` with non-audio bytes) -> `415 INVALID_AUDIO_CONTENT`.
   - Valid WAV/FLAC push commit with read-only `/music:ro` and no writable import root -> `202 IMPORT_PENDING` (`MUSIC_ROOT_READ_ONLY`).
   - Retry with authorized writable `MICHI_AIRCAT_IMPORT_ROOT` -> `200 PUBLISHED`, `index_state: INDEXED`, zero overwrite of existing files.

## 4. Rollback Procedure (Verified in Lab — See `R3_MIGRATION_ROLLBACK.md`)

Stop immediately upon any P0 defect (TLS/SPKI mismatch, data integrity error, unexpected 5xx, ACL bypass, or file corruption):
1. Stop the new container:
   ```bash
   docker stop michi-micro-server
   ```
2. Preserve failed container logs and sanitized diagnostics without deleting files:
   ```bash
   docker logs michi-micro-server > "$BACKUP_DIR/failed-k22-r3.log" 2>&1
   ```
3. Restore the pre-upgrade database backup (including removing any v59 `-wal`/`-shm` files):
   ```bash
   rm -f /data/michi/michi.db-wal /data/michi/michi.db-shm
   cp -a "$BACKUP_DIR/michi.db" /data/michi/michi.db
   sha256sum -c "$BACKUP_DIR/SHA256SUMS"
   sqlite3 /data/michi/michi.db "PRAGMA integrity_check;"
   ```
4. Restart the prior stable container image (`b55573fd` / K22-R2) and verify `/health/live`, `/api/v1/server/info`, and existing paired devices.

## 5. Physical H20 and V45 Verification Matrix (NOT EXECUTED — `H20_PHYSICAL = NO-GO`)

Capture ONLY observed request/response effects, filtered Android logcat (`adb logcat -s MichiInterop`), sanitized server boundary events, and wall-clock offset between phone and ZimaOS (do NOT clear unrelated system logs; do NOT attribute D002 without first-divergence request/response evidence).

| Step | Physical Check | Expected Observed Result | Current Status |
|---|---|---|---|
| H20-01 | Host identity, TLS CA/SPKI, wall-clock offset | Exact `michi_id`, `michi_home_id`, valid TLS chain, clock skew recorded | `NOT_EXECUTED (NO-GO)` |
| H20-02 | Home QR -> Anchor -> Enrollment Request -> Admin Approval -> Verified Membership -> Auth -> `/access/me` -> Protected Read | Approved membership authenticates; `/access/me` shows conservative read-only scopes; read succeeds, ungranted mutation `403` | `NOT_EXECUTED (NO-GO)` |
| H20-03 | PIN Start -> Admin HTTPS displays pending -> Wrong PIN rejected -> Real PIN confirms once -> Replay rejected -> Protected read -> Revoke | Single-use PIN succeeds; zero PINs in logs; post-revoke calls fail `401`/`403` | `NOT_EXECUTED (NO-GO)` |
| H20-04 | V45 MSH End-to-End (requires Mobile MSH adoption) | Read-only vs control scopes, paginated catalog & playlists, independent Badge/Remote/Library (V20-V22), Stream/DAC Signal Truth, AirCat pull/push selected, `/music:ro` `IMPORT_PENDING` + authorized root retry, restart/revoke resilience | `NOT_EXECUTED (NO-GO / BLOCKED_CLIENT)` |
