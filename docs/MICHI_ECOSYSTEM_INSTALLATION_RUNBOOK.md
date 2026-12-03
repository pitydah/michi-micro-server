# Michi Micro Server — Installation, TLS, Lab & Upgrade Runbook (R1.7.2)

---

## 1. Zero-Configuration Production Installation (ZimaOS / CasaOS / Linux Docker)

### Recommended Topology: `network_mode: host` (NO `--privileged`)

1. **ZimaOS Independent Test / Lab (Modality A — Recommended First Step)**: use [`deploy/zimaos/docker-compose.zimaos-r172-lab.yml`](../deploy/zimaos/docker-compose.zimaos-r172-lab.yml) with the exact imported R1.7.2 immutable image tag (`michi-micro-server:r1.7.2-<shortsha>`) and strictly isolated `/DATA/AppData/michi-r172-lab/{config,cache,music}` volumes (ports `19090` / `19443`). Run [`scripts/zimaos_preflight_r172.sh`](../scripts/zimaos_preflight_r172.sh) first. **NEVER mount production `/DATA/AppData/michi` or `/DATA/Media/Music` in the lab stack.**
2. **Safe Upgrade & Rollback Runbook (Modality B)**: see [`docs/ZIMAOS_ROLLBACK.md`](ZIMAOS_ROLLBACK.md) — always stop the container cleanly before copying `/config`, tag the previous `PREV_IMAGE_ID` locally, and **NEVER run `docker compose down -v`**.
3. **Docker Compose (Linux)**: use [`docker-compose.yml`](../docker-compose.yml) (`network_mode: host`, persistent `/config`, `/cache`, `/music:ro`, healthcheck `/health/ready`).
4. **ZimaOS App Store Package**: [`casaos/docker-compose.zimaos.yml`](../casaos/docker-compose.zimaos.yml) / `zimaos-store/Apps/MichiMicroServer/`.
5. **Bridge Topology (Limited / No Multicast)**: [`docker-compose.bridge.yml`](../docker-compose.bridge.yml) requires explicit manual URL / QR onboarding (`MICHI_ADVERTISE_HOST=<lan_ip>`). `GET /api/v1/discovery/status` surfaces `bridge_isolation_detected: true` automatically.

> **GHCR Image Publication Honesty**: Do NOT assume `ghcr.io/pitydah/michi-micro-server:latest`, `1.0.0-rc.3`, or `1.0.0-rc.4` contain R1.7.2 until PR #26 is merged and a release digest is published with explicit user authorization. Until then, use the immutable clean-tree OCI tarball built from the verified R1.7.2 SHA (`scripts/build_r17_release_image.sh --series r1.7.2 --export-tar`).

---

## 2. Building a Canonical Clean-Tree OCI Image (R172-10)

`scripts/build_r17_release_image.sh` enforces strict fail-closed provenance BEFORE running Docker build: clean Git checkout, zero untracked build-context files, recursive submodule verification (`git submodule status --recursive`), `Cargo.lock` presence, and `ML-006` contract presence. It materializes the build context via recursive `git archive HEAD` so the source input is provably derived from the committed SHA (`binary_reproducibility: "source_provenance_canonical_only"`), and emits both the `.tar` archive and a companion `.tar.sha256` file.

```fish
# CachyOS (Fish shell)
cd ~/michi-micro-server
bash scripts/build_r17_release_image.sh --series r1.7.2 --export-tar
cat target/release-evidence/r172-image-manifest.json
```

> **Image ID vs Published RepoDigest**: `image_id` in `r172-image-manifest.json` is the local Docker image config SHA-256. `published_repo_digest` remains `null` (`published_to_ghcr: false`) until an authorized push to an OCI registry (GHCR). Experimental dirty-tree builds require `--allow-dirty-experimental` and are explicitly tagged `*-non-canonical-*` (`"canonical": false`).

---

## 3. Hardened Isolated Joint Laboratory for OpenCode / Mobile (R172)

Runs on ports `19090` (HTTP) and `19443` (HTTPS) with isolated volumes, synthetic WAV fixtures, a random generated admin password (`lab.env` mode `0600` — **zero hardcoded defaults**), and a Lab Private CA + OkHttp SPKI pin:

```fish
# CachyOS (Fish shell)
cd ~/michi-micro-server

# 1. Provision isolated synthetic WAV library + Lab CA + CA-chained TLS + random password (0600)
bash scripts/setup_interop_lab.sh

# 2. Launch isolated lab container using the exact canonical R1.7.2 image
set -lx MICHI_LAB_IMAGE (python3 -c "import json; print(json.load(open('target/release-evidence/r172-image-manifest.json'))['image_tag'])")
docker compose --env-file deploy/lab/lab-data/lab.env -f deploy/lab/docker-compose.lab.yml up -d

# 3. Verify automatic LAN discovery + Ed25519 endpoint PoP from OUTSIDE the container (ZERO IP input)
cargo run --package michi-connect --bin michi-discovery-probe -- --timeout 8 --format markdown

# 4. Inspect lab trust anchor (HTTPS URL, SAN, OkHttp SPKI pin, Android debug-only NSC template)
cat deploy/lab/lab-data/lab-trust-summary.json
```

> **Host Networking Isolation Honesty**: Storage, SQLite, identities, and synthetic music are 100% isolated under `deploy/lab/lab-data/`. Because `network_mode: host` shares the host LAN network namespace (for UDP multicast `224.0.0.167:53318` and mDNS `5353`), `setup_interop_lab.sh` checks for TCP port conflicts (`19090`/`19443`) and documents shared multicast/mDNS coexistence. Never expose the lab to the Internet and never trust the Lab CA in release APKs (use `deploy/lab/lab-data/android-debug-trust/network_security_config.debug-only.xml` in `src/debug/` ONLY).

### Teardown Isolated Lab (Zero Impact on Production)

```fish
docker compose -f deploy/lab/docker-compose.lab.yml down
rm -rf deploy/lab/lab-data
```

---

## 4. First Installation User Journey (Stages A–E — R171-09)

### Stage A — Zero-Config Discovery (Before Enrollment & Before TLS)
1. Import exact R1.7.2 tarball (`docker load -i michi-micro-server-r1.7.2-<shortsha>-amd64.tar`) and start Micro Server (`network_mode: host`).
2. Confirm readiness: `curl -fsS http://127.0.0.1:<PORT>/health/ready` and `curl -fsS http://127.0.0.1:<PORT>/api/v1/discovery/status`.
3. Confirm Whisker (`224.0.0.167:53318`) and mDNS (`_michi-link._tcp.local.`) are active.
4. Open Michi Music Mobile on the same LAN → server appears automatically without typing an IP address (`ready: true, tls_ready: false`).

### Stage B — Authorized TLS Configuration (Zero Cloud Required for LAN)
Mobile shows `tls_ready: false` and refuses Home/AirCat over cleartext HTTP (`503 TLS_NOT_CONFIGURED`). Choose ONE supported HTTPS mode (never open router ports to the Internet):
- **Option 1 (Native TLS + Trusted Private LAN CA / Debug Lab CA)**: Mount CA-chained `fullchain.pem` + `server.key` (SAN = `DNS:<host>,IP:<lan_ip>`, EKU = `serverAuth`) into `/config/tls/`, set `MICHI_TLS_CERT_PATH`, `MICHI_TLS_KEY_PATH`, `MICHI_PUBLIC_HTTPS_URL=https://<lan_ip>:<TLS_PORT>`, and install the issuing CA on Android (or debug-only NSC for Lab).
- **Option 2 (Authorized Reverse Proxy — Zero Android CA Install)**: Caddy/Traefik/Nginx with Let's Encrypt DNS-01 cert + `MICHI_TRUST_PROXY=true`, `MICHI_TRUSTED_PROXIES=<proxy_ip>`, `MICHI_PUBLIC_HTTPS_URL=https://<domain>`.
- **Option 3 (Tailscale HTTPS)**: `tailscale cert <machine>.<tailnet>.ts.net` (Let's Encrypt trusted by Android system store) with `MICHI_PUBLIC_HTTPS_URL=https://<machine>.<tailnet>.ts.net:<TLS_PORT>`.

### Stage C — Home Enrollment & Approval
1. Log in to WebUI as admin (`MICHI_AUTH_USERNAME` / `MICHI_AUTH_PASSWORD`).
2. Open **Michi Home / AirCat QR** (served over HTTPS at `GET /api/v1/aircat/enrollment-qr`) and verify `homeId`, `sourceMichiId`, `pinnedBaseUrl`, and `tlsSpkiSha256`.
3. Scan QR in Mobile → confirm trust anchor → request enrollment → approve in WebUI → Mobile establishes mutual-auth Home session and advertises `ML-006` foreground presence (`reachable: false`, `home_member: true`, `authenticated: true`).

### Stage D — Ecosystem Services
- Remote Library browsing/search, Michi Control (atomic `queue_item_id`, `queue_version=0`, playback lifecycle, mute/repeat/shuffle), and AirCat Strict v1 (`manifest → authorize → grant → Range/If-Range/ETag → SHA-256 original download`).

### Stage E — Recovery
- Server restart preserves `michi_id`, `michi_home_id`, and `home_members` while rotating `server_boot_id` → Mobile rediscovers automatically and re-authenticates via `/api/v1/auth/challenge` → `/api/v1/auth/session` without re-enrollment.
- Revoking Mobile via WebUI (`/api/v1/home/revoke`) immediately invalidates Home sessions (`403 MEMBER_REVOKED`), blocks AirCat, and keeps `revoked: true` even if Mobile emits fresh `ML-006` presence packets.

---

## 5. Safe Upgrade of an Existing ZimaOS Installation (Modality B — R171-08)

> **STRICT SAFETY RULES**: NEVER execute `docker compose down -v`. NEVER delete `/config`. NEVER modify a live ZimaOS host without explicit operator execution.

```sh
# 1. Detect the ACTUAL installed compose path & mounted volumes (do NOT assume a fixed path!)
docker ps --filter "name=michi" --format "table {{.ID}}\t{{.Names}}\t{{.Image}}\t{{.Status}}"
docker inspect michi-micro-server --format '{{index .Config.Labels "com.docker.compose.project.config_files"}}'
docker inspect michi-micro-server --format '{{range .Mounts}}{{.Source}} -> {{.Destination}} ({{.RW}}){{"\n"}}{{end}}'

# 2. Record previous image tag/ID for rollback
PREV_IMAGE="$(docker inspect michi-micro-server --format '{{.Config.Image}}')"
echo "Previous image: ${PREV_IMAGE}"

# 3. Consistent pre-upgrade backup (stop container cleanly first so SQLite WAL flushes!)
COMPOSE_FILE="$(docker inspect michi-micro-server --format '{{index .Config.Labels "com.docker.compose.project.config_files"}}')"
CONFIG_SRC="$(docker inspect michi-micro-server --format '{{range .Mounts}}{{if eq .Destination "/config"}}{{.Source}}{{end}}{{end}}')"
BACKUP_DIR="${CONFIG_SRC}.backup-$(date -u +%Y%m%dT%H%M%SZ)"

docker compose -f "${COMPOSE_FILE}" stop
cp -a "${CONFIG_SRC}" "${BACKUP_DIR}"
ls -la "${BACKUP_DIR}"   # Verify michi.db + identity.json + home root key exist!

# 4. Import exact R1.7.2 tarball and verify loaded tag
docker load -i /DATA/AppData/michi-r172-artifacts/michi-micro-server-r1.7.2-<shortsha>-amd64.tar

# 5. Update `image:` in "${COMPOSE_FILE}" to exact tag `michi-micro-server:r1.7.2-<shortsha>` and start
docker compose -f "${COMPOSE_FILE}" up -d
curl -fsS http://127.0.0.1:9090/health/ready
curl -fsS http://127.0.0.1:9090/api/v1/server/info   # Confirm michi_id & michi_home_id preserved!

# 6. Safe Rollback (if needed)
# docker compose -f "${COMPOSE_FILE}" stop
# # Restore previous image tag in "${COMPOSE_FILE}" (and restore "${BACKUP_DIR}" only if DB rollback needed)
# docker compose -f "${COMPOSE_FILE}" up -d
```

---

## 6. CachyOS / Linux Desktop Firewall Note

- mDNS (`224.0.0.251:5353/udp`) passes inbound on CachyOS by default.
- If `ufw` filters inbound Whisker UDP `53318` on a Linux desktop client running `michi-discovery-probe`:
  ```fish
  sudo ufw allow 53318/udp
  ```
