# Michi Micro Server — ZimaOS `docker run` Deployment & Rollback Guide (`R1731_MICRO_SERVER_ZIMAOS_DEPLOYMENT.md`)

> Canonical operational guide for deploying R1.7.3.1 onto the confirmed ZimaOS lab environment (`192.168.31.69`) via **`docker run`** (zero Docker Compose requirement, zero OpenSSL on ZimaOS, zero `curl -k`, zero secret logging, zero volume deletion).

---

## 1. Confirmed Target Environment (`192.168.31.69`)

- **Host:** `192.168.31.69` (ZimaOS, `linux/amd64`)
- **Transfer SSH User:** `server` | **Docker Admin:** `root`
- **Container Name:** `michi-micro-server-r172-lab` (`--network host`, `--restart unless-stopped`)
- **Ports:** HTTP `19090`, HTTPS & WSS `19443`, Whisker UDP `53318`, mDNS UDP `5353`
- **Persistent Mounts (NEVER delete or wipe):**
  - `/DATA/AppData/michi-r172-lab/config:/config` (SQLite `michi.db` schema v55, `identity.msgpack`, `home_root_authority.key`, `/config/tls/fullchain.pem`, `/config/tls/server.key`)
  - `/DATA/AppData/michi-r172-lab/cache:/cache`
  - `/DATA/AppData/michi-r172-lab/music:/music:ro`
- **Runtime Alignment:** `TZ=America/Santiago`, `PUID=1000`, `PGID=1000`, `MICHI_AUTH_USERNAME=labadmin`, `MICHI_DEPLOYMENT_PLATFORM=zimaos`
- **Lab CA Certificate:** `/DATA/AppData/michi-r172-artifacts/ca.crt` (ZimaOS) / `~/MICHI-R172-TLS/ca.crt` (CachyOS)
- **Production Safety:** Never touch unrelated production containers; never regenerate TLS certs or Michi identity; never use `docker compose down -v`.

---

## 2. Canonical Build & Export Procedure

```bash
bash scripts/build_r17_release_image.sh \
  --series r1.7.3.1 \
  --export-tar \
  --expected-sha <FINAL_COMMIT_SHA>
```

Artifacts emitted to `/home/cristian/michi-micro-server/target/release-evidence/`:
- `michi-micro-server-r1.7.3.1-<SHORT10>-amd64.tar`
- `michi-micro-server-r1.7.3.1-<SHORT10>-amd64.tar.sha256`
- `r1731-image-manifest.json` (`schema: michi.release.image_manifest.v4`, `binary_reproducibility: source_provenance_canonical_only`, `published_to_ghcr: false`, `published_repo_digest: null`)

---

## 3. Transfer (CachyOS `fish`) & Upgrade (ZimaOS `root`, POSIX `sh`)

See exact step-by-step commands and executable scripts:
- [`scripts/zimaos_upgrade_r1731_docker_run.sh`](../../scripts/zimaos_upgrade_r1731_docker_run.sh) (18 verified steps: SHA-256 verification, manifest validation, `docker load` pre-stop, OCI label check, rollback image tagging, `0600` secretless env extraction, pre-upgrade identity + authenticated HTTPS `/api/v1/aircat/status` check, clean stop, `/config` backup, container preservation, `docker run` launch, post-upgrade HTTP/HTTPS/identity/SPKI/commit/discovery verification).
- [`scripts/zimaos_rollback_r1731_docker_run.sh`](../../scripts/zimaos_rollback_r1731_docker_run.sh) (`--mode container-only` and `--mode full-with-config`).
- Detailed reference: [`docs/interop/R1731_ZIMAOS_DOCKER_RUN_UPGRADE.md`](./R1731_ZIMAOS_DOCKER_RUN_UPGRADE.md).

## 4. Cold-Start `docker run` Reference (Fresh Non-Existing Container Only)

For a brand-new host without an existing `michi-micro-server-r172-lab` container (replace `<ENV_FILE_0600>` with a root-only `0600` file containing `MICHI_AUTH_PASSWORD` and environment variables, never passing passwords on CLI argv):

```sh
docker run -d \
  --name michi-micro-server-r172-lab \
  --network host \
  --restart unless-stopped \
  --env-file "<ENV_FILE_0600>" \
  -v /DATA/AppData/michi-r172-lab/config:/config \
  -v /DATA/AppData/michi-r172-lab/cache:/cache \
  -v /DATA/AppData/michi-r172-lab/music:/music:ro \
  "michi-micro-server:r1.7.3.1-<SHORT10>"
```
