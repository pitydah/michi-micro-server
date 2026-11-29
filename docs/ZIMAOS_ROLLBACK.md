# Michi Micro Server — ZimaOS Safe Upgrade & Rollback Procedure (R1.7.2)

> **MANDATORY SAFETY RULES**
> - **NEVER** run `docker compose down -v`.
> - **NEVER** delete `/config`, `/DATA/AppData/michi`, or `/DATA/Media/Music`.
> - **NEVER** rely solely on a mutable tag (`:latest`, `:1.0.0-rc.4`) for rollback — always record the exact **Docker Image ID** (`sha256:...`) of the running container BEFORE touching anything.
> - **NEVER** print or paste private keys (`identity.json`, `home_root*`, `server.key`) into reports or logs.

---

## 1. Pre-Upgrade Discovery & Consistent Backup (Modality B)

Run on ZimaOS (`sh` / `bash`) before modifying any production container:

```sh
# 1. Detect ACTUAL running container, compose file, mounted volumes, and previous Image ID
docker ps --filter "name=michi" --format "table {{.ID}}\t{{.Names}}\t{{.Image}}\t{{.Status}}"

PROD_CONTAINER="michi-micro-server"
COMPOSE_FILE="$(docker inspect "${PROD_CONTAINER}" --format '{{index .Config.Labels "com.docker.compose.project.config_files"}}')"
CONFIG_SRC="$(docker inspect "${PROD_CONTAINER}" --format '{{range .Mounts}}{{if eq .Destination "/config"}}{{.Source}}{{end}}{{end}}')"
PREV_IMAGE_TAG="$(docker inspect "${PROD_CONTAINER}" --format '{{.Config.Image}}')"
PREV_IMAGE_ID="$(docker inspect "${PROD_CONTAINER}" --format '{{.Image}}')"

echo "Compose file     : ${COMPOSE_FILE}"
echo "Config host path : ${CONFIG_SRC}"
echo "Previous tag     : ${PREV_IMAGE_TAG}"
echo "Previous ImageID : ${PREV_IMAGE_ID}"

# 2. Tag the previous immutable Image ID locally so rollback works offline even if registry changes
docker tag "${PREV_IMAGE_ID}" "michi-micro-server:rollback-pre-r172"

# 3. Record live identity before stopping (verify these stay identical after upgrade!)
curl -fsS http://127.0.0.1:9090/api/v1/server/info | grep -E '"michi_id"|"michi_home_id"|"server_id"|"version"|"commit"'

# 4. Stop cleanly BEFORE copying /config so SQLite WAL flushes completely
STAMP="$(date -u +%Y%m%dT%H%M%SZ)"
BACKUP_DIR="${CONFIG_SRC}.backup-pre-r172-${STAMP}"
docker compose -f "${COMPOSE_FILE}" stop

# 5. Copy full /config (SQLite DB + WAL/SHM if any + Ed25519 identity + Home Root + memberships + revocations)
cp -a "${CONFIG_SRC}" "${BACKUP_DIR}"
cp -a "${COMPOSE_FILE}" "${COMPOSE_FILE}.pre-r172-${STAMP}.bak"

# Verify backup contains critical files (names & sizes only — NEVER dump key contents!)
ls -lh "${BACKUP_DIR}"
```

---

## 2. Coexistence Warning (`network_mode: host`)

When running **Modality A** (`michi-micro-server-r172-lab` on ports `19090`/`19443`) on the same ZimaOS host as a production `michi-micro-server` (ports `9090`/`9443`):
- Storage, SQLite, identities, Home Roots, and music libraries are **100% isolated**.
- However, `network_mode: host` shares UDP `53318` (Whisker multicast, bound with `SO_REUSEADDR`/`SO_REUSEPORT`) and UDP `5353` (mDNS). Both instances advertise distinct `michi_id`s (`Michi Micro Server (<id8>)`), so Mobile sees **two separate servers** on the LAN.
- If you want Mobile to see ONLY the R1.7.2 lab server during initial testing (or if Snapcast/MQTT ports `1704`/`1705`/`1883` are enabled on production), stop the production container cleanly first WITHOUT deleting any data:
  ```sh
  docker compose -f "${COMPOSE_FILE}" stop
  # Restart production later anytime with: docker compose -f "${COMPOSE_FILE}" start
  ```

---

## 3. Safe Rollback Procedure (Zero Data Loss)

### Case A — Code/Behavior Rollback (Database Schema Compatible)
```sh
docker compose -f "${COMPOSE_FILE}" stop
cp -a "${COMPOSE_FILE}.pre-r172-${STAMP}.bak" "${COMPOSE_FILE}"
# Confirm compose points back to michi-micro-server:rollback-pre-r172 (or exact PREV_IMAGE_ID)
docker compose -f "${COMPOSE_FILE}" up -d
curl -fsS http://127.0.0.1:9090/health/ready
```

### Case B — Full Rollback Including SQLite Schema Restoration
```sh
docker compose -f "${COMPOSE_FILE}" stop
mv "${CONFIG_SRC}" "${CONFIG_SRC}.r172-aborted-${STAMP}"
cp -a "${BACKUP_DIR}" "${CONFIG_SRC}"
cp -a "${COMPOSE_FILE}.pre-r172-${STAMP}.bak" "${COMPOSE_FILE}"
docker compose -f "${COMPOSE_FILE}" up -d
curl -fsS http://127.0.0.1:9090/health/ready
curl -fsS http://127.0.0.1:9090/api/v1/server/info
# Confirm michi_id, michi_home_id, and track count match pre-upgrade snapshot!
```
