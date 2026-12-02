# Michi Micro Server — R1.7.3.2 ZimaOS Deployment, Preflight, TLS Trust & Rollback Runbook (`d8b9aaafa6`)

- **Entorno físico objetivo:** ZimaOS x86_64 (`192.168.31.69`), Docker (`--network host`), HTTP `19090`, HTTPS `19443`.
- **Estado de despliegue físico:** **`NOT_RUN`** *(prohibido modificar el ZimaOS físico sin ejecución explícita del operador; última sonda TLS solo lectura: 2026-12-02 UTC sobre `be9785cac5d1a464a9405d18d8516dc5f264e94a` — confirma cadena TLS R1.7.2, NO certificación física R1.7.3.2)*.
- **Candidato congelado (`FROZEN_CANDIDATE`, preservado):** `michi-micro-server:r1.7.3.2-d8b9aaafa6` (`git_revision: d8b9aaafa64b78b347ea49a86d1515c9db75d760`, CI Run `46766172279` 23/23 PASS, tarball SHA-256 `0e2cdc674e7f3bf28f70ef9363443fd4f8f7fe8ed44f75630cbe00c3f6d10754`).
- **Directorio persistente preservado:** `/DATA/AppData/michi-r172-lab/` (`config/`, `cache/`, `music/`, `backups/`).
- **Contenedor histórico:** `michi-micro-server-r172-lab` (`michi_id: FmGWJIXvU8JDHAZSC7G4Nv8h6If_4EmcyLR5IWK_B8M`, `michi_home_id: 480pF7XZH_9vDXIYq3wWgIefqA5E2SaqCU48xJy5bwE`).
- **CA física autoritativa (NO regenerar; NO usar CA efímera de laboratorio):**
  - CachyOS: `/home/cristian/MICHI-R172-TLS/ca.crt` | ZimaOS: `/DATA/AppData/michi-r172-artifacts/ca.crt`
  - `CN=Michi Lab Root CA` | PEM SHA-256 `43f51795d079d28788a7e597acbfdfb5c29f118b14d041f83ce86daeec931438` | DER SHA-256 `3d595303a8183e11d4f6e17f7c7086075bd99b2c226bce8ee0477cc16310d8a4` | Vigencia `2026-11-29` → `2027-11-29`.
  - Hoja ZimaOS: `CN=192.168.31.69` | SAN **`IP Address:192.168.31.69`** | SPKI `sha256/0PuN3hPVTvr+mG0DQPHYna+lhNJJLjoYSRKc0m0dnXs=` | Vigencia `2026-11-29` → `2027-02-27`.
  - Manifiesto completo (cero secretos): `docs/interop/R1732_ZIMAOS_TLS_TRUST_HANDOFF.json`.

---

## 1. Preflight Obligatorio en ZimaOS (Solo Lectura — Antes de Copiar o Detener)

Ejecutar en ZimaOS (`root@192.168.31.69`) para verificar arquitectura, espacio, contenedor, puertos, volúmenes, identidad, CA y esquema SQLite sin modificar nada:

```sh
# 1. Arquitectura y espacio disponible (>= 2 GiB libres en /DATA y /var/lib/docker)
uname -m
df -h /DATA /var/lib/docker

# 2. Estado actual del contenedor, imagen, mounts y puertos (sin imprimir secretos env)
docker inspect --format 'State={{.State.Status}} Image={{.Config.Image}} Net={{.HostConfig.NetworkMode}}' michi-micro-server-r172-lab
docker inspect --format '{{range .Mounts}}{{.Source}} -> {{.Destination}} ({{.RW}}){{"\n"}}{{end}}' michi-micro-server-r172-lab
ss -tlnp | grep -E ':19090|:19443'

# 3. Verificación TLS estricta sin curl -k + identidad, commit actual y CA física
sha256sum /DATA/AppData/michi-r172-artifacts/ca.crt
# Esperado: 43f51795d079d28788a7e597acbfdfb5c29f118b14d041f83ce86daeec931438
curl -fsS --cacert /DATA/AppData/michi-r172-artifacts/ca.crt https://192.168.31.69:19443/api/v1/server/info

# 4. Verificar existencia de config/DB/certificados y compatibilidad de esquema (sin nuevas migraciones en R1.7.3.2)
ls -la /DATA/AppData/michi-r172-lab/config/
```

---

## 2. Copia de Artefactos Exactos desde CachyOS (Fish)

```fish
ssh root@192.168.31.69 'mkdir -p /DATA/AppData/michi-r1732-artifacts'
scp /home/cristian/michi-micro-server/target/release-evidence/michi-micro-server-r1.7.3.2-d8b9aaafa6-amd64.tar \
    /home/cristian/michi-micro-server/target/release-evidence/michi-micro-server-r1.7.3.2-d8b9aaafa6-amd64.tar.sha256 \
    /home/cristian/michi-micro-server/target/release-evidence/r1732-image-manifest.json \
    /home/cristian/michi-micro-server/scripts/zimaos_upgrade_r1731_docker_run.sh \
    /home/cristian/michi-micro-server/scripts/zimaos_rollback_r1731_docker_run.sh \
    root@192.168.31.69:/DATA/AppData/michi-r1732-artifacts/
```

*(Nunca copiar `server.key`/`ca.key` entre equipos, nunca usar `curl -k`, nunca borrar volúmenes ni tocar otros contenedores.)*

---

## 3. Backup y Actualización Segura en ZimaOS (POSIX `sh`, 18 pasos / 20 controles)

Opciones reales verificadas contra `scripts/zimaos_upgrade_r1731_docker_run.sh` (`sh -n` OK, `test_zimaos_verifier.py` `6/6 PASS`):
- **Preflight & Integridad (`[1-5/18]`):** verifica SHA-256 tarball (`0e2cdc674e7f3bf28f70ef9363443fd4f8f7fe8ed44f75630cbe00c3f6d10754`), manifiesto `canonical: true`, `docker load` ANTES de parar el servicio, labels OCI (`amd64`, `d8b9aaafa6...`, `c21692c8...`), y crea tag rollback de la imagen previa.
- **Backup consistente (`[6-10/18]`):** extrae el env a `0600` sin imprimir secretos, captura `michi_id`/`michi_home_id`/`tls_spki_sha256` pre-upgrade, detiene limpiamente (`docker stop -t 30` ejecutando checkpoint SQLite WAL), copia íntegro `/config` (SQLite, identidad, certificados, revocaciones, outbox, roles y seriales) en `/DATA/AppData/michi-r172-lab/backups/pre-r1732-<STAMP>/config` (`chmod 700`), y renombra el contenedor previo a `michi-micro-server-r172-lab-rollback-<STAMP>`.
- **Upgrade y verificación (`[11-18/18]`):** arranca `--network host` preservando `/config`, `/cache`, `/music:ro`, verifica `/health/ready` HTTP+HTTPS con `--cacert`, confirma persistencia exacta de `michi_id`/`public_key`/`michi_home_id`/`server_id`/`tls_spki_sha256`, `commit == d8b9aaafa64b78b347ea49a86d1515c9db75d760`, AirCat `401`/`200`, SSE `200 text/event-stream`, descubrimiento `ready: true`, e imprime los comandos exactos de rollback con el `<STAMP>` real generado.

```sh
sh /DATA/AppData/michi-r1732-artifacts/zimaos_upgrade_r1731_docker_run.sh \
  --tar /DATA/AppData/michi-r1732-artifacts/michi-micro-server-r1.7.3.2-d8b9aaafa6-amd64.tar \
  --sha256 /DATA/AppData/michi-r1732-artifacts/michi-micro-server-r1.7.3.2-d8b9aaafa6-amd64.tar.sha256 \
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

### Comprobación Post-Upgrade (Sin `curl -k`)

```sh
curl -fsS --cacert /DATA/AppData/michi-r172-artifacts/ca.crt \
  https://192.168.31.69:19443/api/v1/server/info
```

Confirmar `"commit": "d8b9aaafa64b78b347ea49a86d1515c9db75d760"`, `"tls_ready": true`, `"michi_id": "FmGWJIXvU8JDHAZSC7G4Nv8h6If_4EmcyLR5IWK_B8M"` y `"michi_home_id": "480pF7XZH_9vDXIYq3wWgIefqA5E2SaqCU48xJy5bwE"`.

---

## 4. Procedimiento de Rollback Seguro (Flags Reales Verificados)

> **`<STAMP>`:** Timestamp UTC `YYYYMMDDTHHMMSSZ` impreso por `zimaos_upgrade_r1731_docker_run.sh` en el paso `[17-18/18]` (o listado vía `ls -1 /DATA/AppData/michi-r172-lab/backups/`).
> **Política preferente:** Utilizar siempre **`--mode container-only`** cuando SQLite sea compatible/íntegro, preservando `home_revocations`, roles, seriales y outbox. Nunca restaurar una DB antigua automáticamente.

### Caso A — RECOMENDADO POR DEFECTO (`--mode container-only`)

```sh
sh /DATA/AppData/michi-r1732-artifacts/zimaos_rollback_r1731_docker_run.sh \
  --mode container-only \
  --container michi-micro-server-r172-lab \
  --rollback-container michi-micro-server-r172-lab-rollback-<STAMP> \
  --ca-cert /DATA/AppData/michi-r172-artifacts/ca.crt \
  --http-port 19090 \
  --https-port 19443 \
  --https-host 192.168.31.69
```

### Caso B — SOLO CORRUPCIÓN CONFIRMADA DE SQLite (`--mode full-with-config` + Aislamiento LAN Compatible con SAN)

1. **Aislar acceso LAN externo en el firewall del host** (bloquear tráfico entrante de clientes LAN a TCP `19090`/`19443`, manteniendo permitido tráfico local del propio host hacia `192.168.31.69` para cumplir el SAN `IP Address:192.168.31.69`).
2. **Restaurar con los flags exactos:**
   ```sh
   sh /DATA/AppData/michi-r1732-artifacts/zimaos_rollback_r1731_docker_run.sh \
     --mode full-with-config \
     --container michi-micro-server-r172-lab \
     --rollback-container michi-micro-server-r172-lab-rollback-<STAMP> \
     --config-dir /DATA/AppData/michi-r172-lab/config \
     --config-backup /DATA/AppData/michi-r172-lab/backups/pre-r1732-<STAMP>/config \
     --ca-cert /DATA/AppData/michi-r172-artifacts/ca.crt \
     --http-port 19090 \
     --https-port 19443 \
     --https-host 192.168.31.69
   ```
3. **Reconciliar revocaciones, roles y seriales localmente** (`GET /api/v1/home/members`, re-aplicar `POST /api/v1/home/revoke` y `PATCH /api/v1/home/members/{id}/role` ocurridos tras `<STAMP>`, rotar sesiones WebUI/admin si hay duda).
4. **Reabrir acceso LAN** solo tras confirmar recuperada la autoridad Home.

---

## 5. Procedimiento Futuro de Renovación de Certificados TLS (Fase H — NO Ejecutar en Este Sprint)

- **Caducidad verificada:** Certificado hoja ZimaOS (`CN=192.168.31.69`): **`2027-02-27T18:21:08Z`**; CA raíz (`CN=Michi Lab Root CA`): **`2027-11-29T18:21:08Z`**.
- **Renovación del certificado hoja (antes del `2027-02-27`) preservando SPKI e identidad Michi:**
  1. Mantener intactos `/DATA/AppData/michi-r172-lab/config/home_root_authority.key` y `/config/michi.db` (nunca cambiar `michi_id` ni `michi_home_id`).
  2. Si no hubo compromiso de clave privada, reutilizar el par EC P-256 existente (`/DATA/AppData/michi-r172-lab/config/tls/server.key`) para generar un nuevo CSR con SAN `IP:192.168.31.69` y firmarlo con la CA existente — preservando idéntico `SPKI sha256/0PuN3hPVTvr+mG0DQPHYna+lhNJJLjoYSRKc0m0dnXs=` sin romper el pinning de clientes.
  3. Si se rota la clave privada del servidor (nuevo SPKI), actualizar `fullchain.pem` + `server.key`, reiniciar el contenedor y re-pinnear los clientes Mobile mediante flujo autenticado Home/QR (nunca TOFU silencioso).
- **Renovación de CA raíz (antes del `2027-11-29`):** distribuir una ventana de transición con doble ancla en clientes, emitir hoja bajo la nueva CA con SAN `IP:192.168.31.69`, verificar con `openssl s_client -verify_return_error` y `curl --cacert`, y retirar la CA anterior.
