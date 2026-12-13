# K22-R4 Operator Runbook — Michi Micro Server

## Pre-Deployment Status

- **`READY_FOR_PRODUCTION = false`** (staging candidate only; **`H20_PHYSICAL = NO-GO`** until physical Android + ZimaOS verification is executed by the owner).
- **Schema Version**: SQLite Migration `060` (strictly additive on top of `001..059`; rollback tested in `test_r4_a06_migration_v59_to_v60_rollback_and_keyset_query_plan` and documented in `docs/k22-r4/R4_MIGRATION_ROLLBACK.md`).

## Staging Container Verification Procedure (Strict TLS, Zero `-k`)

1. Load the certified AMD64 staging archive from `target/release-evidence/k22-r4/`:
   ```bash
   sha256sum -c target/release-evidence/k22-r4/SHA256SUMS
   docker load -i target/release-evidence/k22-r4/michi-micro-server-k22-r4-staging.tar
   ```
2. Mount `/music:ro` (read-only music library), `/import` (writable import root `import_0`), `/config`, and `/cache` with valid TLS certificate & key (`MICHI_TLS_CERT_PATH`, `MICHI_TLS_KEY_PATH`).
3. Verify strict TLS health and static caching:
   ```bash
   curl --cacert /path/to/ca.crt -fsS https://127.0.0.1:<tls_port>/api/v1/server/info
   curl --cacert /path/to/ca.crt -sSI https://127.0.0.1:<tls_port>/static/app.js
   ```
4. Confirm debug/test endpoints are absent in release builds: `GET /test_pcm` must return `404`.
5. For AirCat Push into a read-only `/music` mount: expect HTTP `202 IMPORT_PENDING`; use Michi Link -> Transfers & Activity Center (or `POST /api/v1/aircat/push/:id/retry` with `{"target_root_alias":"import_0"}`) to publish permanently (`200 PUBLISHED`).

## Emergency Rollback (v60 -> v59)

1. Stop `michi-server` cleanly and back up `michi.db` (`sqlite3 michi.db ".backup michi.db.pre-rollback"`).
2. Follow `docs/k22-r4/R4_MIGRATION_ROLLBACK.md` (Migration 060 only adds nullable columns on `aircat_push_journal`, `VIRTUAL` generated sort columns on `tracks`/`catalog_albums`, and non-destructive secondary indexes; zero existing rows or columns are altered).
3. Restart previous container image and verify `GET /health/ready` and `POST /api/v1/backup/verify`.
