# Michi Micro Server R1.7.3.2 — Definitive ZimaOS Deployment Runbook (`main @ 3511ecbdec`)

- **Physical Deployment Status:** `PHYSICAL_VALIDATION_NOT_RUN` (prepared for operator execution; NOT executed during this sprint)
- **Target Host:** ZimaOS `x86_64` (`192.168.31.69`), Docker `--network host`
- **Endpoints:** HTTP `19090` · HTTPS `https://192.168.31.69:19443`
- **Historical Container / Data Root:** `michi-micro-server-r172-lab` · `/DATA/AppData/michi-r172-lab/` (`config`, `cache`, `music`, `backups`)
- **Historical Running Version:** `be9785cac5d1a464a9405d18d8516dc5f264e94a`
- **Definitive Target Image:** `michi-micro-server:r1.7.3.2-3511ecbdec` (`main` merge SHA `3511ecbdececd58ef68d1035aa75838cf807d1dd`)
- **Tarball SHA-256:** `8ad03bf5ef41d528f9736dd663736ec9577609d5c725d9bfcaf55e2b0fd85671`
- **Physical CA (DO NOT REGENERATE):**
  - Path on workstation: `$HOME/MICHI-R172-TLS/ca.crt` (copied on ZimaOS at `/DATA/AppData/michi-r172-artifacts/ca.crt`)
  - SHA-256 PEM: `43f51795d079d28788a7e597acbfdfb5c29f118b14d041f83ce86daeec931438`
  - SHA-256 DER: `3d595303a8183e11d4f6e17f7c7086075bd99b2c226bce8ee0477cc16310d8a4`

---

## 1. Strict Invariants (Mandatory Before & During Upgrade)

1. **NEVER** regenerate CA, TLS certificates, `michi_id`, `michi_home_id`, or `link_id`.
2. **NEVER** use `curl -k`; always verify strictly with `--cacert /DATA/AppData/michi-r172-artifacts/ca.crt`.
3. **NEVER** touch `/DATA/AppData/michi-r172-lab/music` or unrelated containers.
4. **NEVER** publish or pull from GHCR during this offline canonical upgrade; use the local verified tarball.
5. **NEVER** restore an older SQLite DB automatically during rollback without security reconciliation (revocations, serials, roles, outbox).

---

## 2. Step 1 — Transfer Canonical Artifacts & Scripts to ZimaOS

```bash
ssh <ZIMAOS_USER>@192.168.31.69 "mkdir -p /DATA/AppData/michi-r1732-artifacts"

scp \
  /home/cristian/michi-micro-server/target/release-evidence/michi-micro-server-r1.7.3.2-3511ecbdec-amd64.tar \
  /home/cristian/michi-micro-server/target/release-evidence/michi-micro-server-r1.7.3.2-3511ecbdec-amd64.tar.sha256 \
  /home/cristian/michi-micro-server/target/release-evidence/r1732-image-manifest.json \
  /home/cristian/michi-micro-server/scripts/zimaos_preflight_r172.sh \
  /home/cristian/michi-micro-server/scripts/zimaos_upgrade_r1731_docker_run.sh \
  /home/cristian/michi-micro-server/scripts/zimaos_rollback_r1731_docker_run.sh \
  <ZIMAOS_USER>@192.168.31.69:/DATA/AppData/michi-r1732-artifacts/
```

---

## 3. Step 2 — Read-Only Host Preflight (On ZimaOS)

Verify tarball integrity, physical CA fingerprint, architecture, ports (`19090/19443`), volumes, and disk space without modifying the running container:

```sh
cd /DATA/AppData/michi-r1732-artifacts

# 1. Verify tarball SHA-256 (must equal 8ad03bf5ef41d528f9736dd663736ec9577609d5c725d9bfcaf55e2b0fd85671)
sha256sum -c michi-micro-server-r1.7.3.2-3511ecbdec-amd64.tar.sha256

# 2. Verify physical CA PEM hash (must equal 43f51795d079d28788a7e597acbfdfb5c29f118b14d041f83ce86daeec931438)
sha256sum /DATA/AppData/michi-r172-artifacts/ca.crt

# 3. Run read-only host preflight (verified script flags)
sh /DATA/AppData/michi-r1732-artifacts/zimaos_preflight_r172.sh \
  --image michi-micro-server:r1.7.3.2-3511ecbdec \
  --tar /DATA/AppData/michi-r1732-artifacts/michi-micro-server-r1.7.3.2-3511ecbdec-amd64.tar \
  --lab-dir /DATA/AppData/michi-r172-lab \
  --port 19090 \
  --tls-port 19443
```

---

## 4. Step 3 — Consistent Backup & Atomic Upgrade (`docker run`, No Compose Required)

`scripts/zimaos_upgrade_r1731_docker_run.sh` performs:
- Tarball SHA-256 verification and `docker load`
- Clean stop of `michi-micro-server-r172-lab` (preserving it as rollback container)
- Consistent filesystem backup of `/DATA/AppData/michi-r172-lab/config` (SQLite DB + WAL/SHM, identity, Home ID, TLS certs, revocations, serials, roles, outbox, config) under `/DATA/AppData/michi-r172-lab/backups`
- Launch of `michi-micro-server:r1.7.3.2-3511ecbdec` preserving existing `/config`, `/cache`, and `/music` mounts
- Strict TLS verification against `--ca-cert` (zero `curl -k`)

Run as `root` on ZimaOS (using verified script options):

```sh
sh /DATA/AppData/michi-r1732-artifacts/zimaos_upgrade_r1731_docker_run.sh \
  --tar /DATA/AppData/michi-r1732-artifacts/michi-micro-server-r1.7.3.2-3511ecbdec-amd64.tar \
  --sha256 /DATA/AppData/michi-r1732-artifacts/michi-micro-server-r1.7.3.2-3511ecbdec-amd64.tar.sha256 \
  --manifest /DATA/AppData/michi-r1732-artifacts/r1732-image-manifest.json \
  --container michi-micro-server-r172-lab \
  --config-dir /DATA/AppData/michi-r172-lab/config \
  --cache-dir /DATA/AppData/michi-r172-lab/cache \
  --music-dir /DATA/AppData/michi-r172-lab/music \
  --ca-cert /DATA/AppData/michi-r172-artifacts/ca.crt \
  --backup-root /DATA/AppData/michi-r172-lab/backups \
  --http-port 19090 \
  --https-port 19443 \
  --https-host 192.168.31.69
```

### Post-Upgrade Verification (Strict TLS, Zero `curl -k`)

```sh
curl --fail --silent --cacert /DATA/AppData/michi-r172-artifacts/ca.crt \
  https://192.168.31.69:19443/api/v1/server/info
```

Confirm:
- `"commit": "3511ecbdececd58ef68d1035aa75838cf807d1dd"`
- `"version": "1.0.0-rc.4"`
- Identical `michi_id`, `michi_home_id`, and TLS certificate/CA chain as before upgrade.

---

## 5. Step 4 — Controlled Rollback Procedure

### Preferred Mode: `container-only` (when SQLite schema remains compatible)
Preserves current `/config` (including any revocations/serials issued after upgrade) while reverting only the container binary:

```sh
sh /DATA/AppData/michi-r1732-artifacts/zimaos_rollback_r1731_docker_run.sh \
  --mode container-only \
  --container michi-micro-server-r172-lab \
  --rollback-container <PRESERVED_R172_ROLLBACK_CONTAINER_NAME> \
  --config-dir /DATA/AppData/michi-r172-lab/config \
  --ca-cert /DATA/AppData/michi-r172-artifacts/ca.crt \
  --http-port 19090 \
  --https-port 19443 \
  --https-host 192.168.31.69
```

### Emergency Mode: `full-with-config` (ONLY if schema or DB corruption requires backup restore)
> **SECURITY WARNING:** Do NOT run `full-with-config` automatically. Restoring an older SQLite snapshot can roll back device revocations, serial counters, or role changes. Before allowing clients to reconnect after `full-with-config`, audit and reconcile revoked devices/memberships and verify serial monotonicity.

```sh
sh /DATA/AppData/michi-r1732-artifacts/zimaos_rollback_r1731_docker_run.sh \
  --mode full-with-config \
  --container michi-micro-server-r172-lab \
  --rollback-container <PRESERVED_R172_ROLLBACK_CONTAINER_NAME> \
  --config-dir /DATA/AppData/michi-r172-lab/config \
  --config-backup /DATA/AppData/michi-r172-lab/backups/<PRE_UPGRADE_BACKUP_DIR> \
  --ca-cert /DATA/AppData/michi-r172-artifacts/ca.crt \
  --http-port 19090 \
  --https-port 19443 \
  --https-host 192.168.31.69
```
