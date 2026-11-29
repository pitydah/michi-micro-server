# Michi Micro Server R1.7.3 — Procedimiento de Actualización Segura en ZimaOS (`192.168.31.69`)

> **REGLAS DE SEGURIDAD OBLIGATORIAS:**
> - **NUNCA** ejecutes `docker compose down -v`.
> - **NUNCA** borres `/DATA/AppData/michi-r172-lab/config`, `/DATA/AppData/michi-r172-lab/cache` ni `/DATA/AppData/michi-r172-lab/music`.
> - **NUNCA** regeneres los certificados TLS (`/config/tls/fullchain.pem` y `/config/tls/server.key`) ni la identidad Michi (`identity.msgpack`, `home_root_authority.key`).
> - **NUNCA** toques ni elimines el contenedor antiguo de producción que opera fuera de este laboratorio.
> - **NUNCA** expongas contraseñas ni tokens en comandos copiados a logs o documentación.

---

## 1. Contexto Físico Confirmado a Preservar

- Host ZimaOS: `192.168.31.69`
- Contenedor existente: `michi-micro-server-r172-lab` (`network_mode: host`)
- Puertos preservados: HTTP `19090`, HTTPS `19443`
- Volúmenes preservados sin cambios:
  - `/DATA/AppData/michi-r172-lab/config` → `/config` (SQLite schema 55, identidad Michi, autoridad Home, `/config/tls/fullchain.pem`, `/config/tls/server.key`)
  - `/DATA/AppData/michi-r172-lab/cache` → `/cache`
  - `/DATA/AppData/michi-r172-lab/music` → `/music`
- Imagen previa para rollback inmediato: `michi-micro-server:r1.7.2-be9785cac5`

---

## 2. Paso 1 — Verificar y copiar el tarball R1.7.3 desde CachyOS (Fish shell)

Sustituye `<R173_SHORT_SHA>` por el tag exacto entregado en `r173-image-manifest.json` y `ZIMAOS_USER` por tu usuario SSH:

```fish
# CachyOS (Fish shell)
set -l ZIMAOS_USER "casaos"
set -l ZIMAOS_HOST "192.168.31.69"
set -l R173_TAR (ls /home/cristian/michi-micro-server/target/release-evidence/michi-micro-server-r1.7.3-*-amd64.tar | tail -n 1)
set -l R173_SHA_FILE "$R173_TAR.sha256"

cd /home/cristian/michi-micro-server/target/release-evidence
sha256sum -c (basename "$R173_SHA_FILE")

ssh "$ZIMAOS_USER@$ZIMAOS_HOST" "mkdir -p /DATA/AppData/michi-r173-artifacts"
scp "$R173_TAR" "$R173_SHA_FILE" "$ZIMAOS_USER@$ZIMAOS_HOST:/DATA/AppData/michi-r173-artifacts/"
```

---

## 3. Paso 2 — Backup consistente de `/config` e importación en ZimaOS (POSIX `sh`)

```sh
# En ZimaOS (192.168.31.69 — POSIX sh)
set -eu

# 1. Verificar integridad del tarball R1.7.3 antes de tocar nada
cd /DATA/AppData/michi-r173-artifacts
sha256sum -c michi-micro-server-r1.7.3-*-amd64.tar.sha256

# 2. Inspeccionar contenedor lab actual y preservar su imagen previa con tag de rollback
docker inspect michi-micro-server-r172-lab --format 'image={{.Config.Image}} id={{.Image}}'
PREV_ID="$(docker inspect michi-micro-server-r172-lab --format '{{.Image}}')"
docker tag "${PREV_ID}" michi-micro-server:rollback-r172-lab

COMPOSE_FILE="$(docker inspect michi-micro-server-r172-lab --format '{{index .Config.Labels "com.docker.compose.project.config_files"}}')"
echo "COMPOSE_FILE=${COMPOSE_FILE}"

# 3. Registrar identidad y SPKI previos para verificación posterior
curl -fsS http://127.0.0.1:19090/api/v1/server/info > /DATA/AppData/michi-r173-artifacts/pre-upgrade-server-info.json
curl -fsS http://127.0.0.1:19090/api/v1/aircat/status > /DATA/AppData/michi-r173-artifacts/pre-upgrade-aircat-status.json

# 4. Detener limpiamente el contenedor lab (vacía SQLite WAL) y hacer copia consistente de /config
docker stop michi-micro-server-r172-lab
BACKUP_DIR="/DATA/AppData/michi-r172-lab/config.backup-pre-r173-$(date -u +%Y%m%dT%H%M%SZ)"
cp -a /DATA/AppData/michi-r172-lab/config "${BACKUP_DIR}"
ls -la "${BACKUP_DIR}" "${BACKUP_DIR}/tls"

# 5. Cargar la imagen canónica AMD64 R1.7.3
docker load -i michi-micro-server-r1.7.3-*-amd64.tar
```

---

## 4. Paso 3 — Actualizar únicamente la etiqueta `image:` y arrancar

Reemplaza `<R173_IMAGE_TAG>` por el valor exacto de `image_tag` en `r173-image-manifest.json` (por ejemplo `michi-micro-server:r1.7.3-<shortsha>`):

```sh
# En ZimaOS (POSIX sh) — ajusta ENV_FILE si guardaste r172-lab.env en otra ruta
ENV_FILE="/DATA/AppData/michi-r172-artifacts/r172-lab.env"
cp -a "${ENV_FILE}" "${ENV_FILE}.backup-pre-r173"
sed -i 's|^MICHI_R172_IMAGE=.*|MICHI_R172_IMAGE=<R173_IMAGE_TAG>|' "${ENV_FILE}"

# Recrear el contenedor preservando TODOS los volúmenes, certificados, identidad y puertos
docker compose --env-file "${ENV_FILE}" -f "${COMPOSE_FILE}" up -d

# Verificar salud, commit R1.7.3, misma identidad Michi y mismo SPKI TLS
curl -fsS http://127.0.0.1:19090/health/ready
curl -fsS http://127.0.0.1:19090/api/v1/server/info
curl -fsS http://127.0.0.1:19090/api/v1/aircat/status
```

### Verificaciones Obligatorias Post-Actualización
1. `commit` en `/api/v1/server/info` coincide con el SHA R1.7.3.
2. `michi_id`, `public_key`, `michi_home_id`, `server_id` y `tls_spki_sha256` son **idénticos** a `pre-upgrade-server-info.json` y `pre-upgrade-aircat-status.json`.
3. `tls_ready: true` y `tls_port: 19443`.
4. Abrir la WebUI en **`https://192.168.31.69:19443/`**, iniciar sesión con las mismas credenciales administrativas, abrir **Michi Link → Michi Home — Vincular dispositivo** y pulsar **Generar QR Home**.

---

## 5. Rollback Seguro a R1.7.2 (Sin `docker compose down -v`)

### Caso A — Rollback de Imagen únicamente (conservando datos actuales)
```sh
docker stop michi-micro-server-r172-lab
cp -a "${ENV_FILE}.backup-pre-r173" "${ENV_FILE}"
docker compose --env-file "${ENV_FILE}" -f "${COMPOSE_FILE}" up -d
curl -fsS http://127.0.0.1:19090/health/ready
```

### Caso B — Rollback Completo (Imagen R1.7.2 + Restauración de `/config`)
```sh
docker stop michi-micro-server-r172-lab
mv /DATA/AppData/michi-r172-lab/config "/DATA/AppData/michi-r172-lab/config.failed-r173-$(date -u +%Y%m%dT%H%M%SZ)"
cp -a "${BACKUP_DIR}" /DATA/AppData/michi-r172-lab/config
cp -a "${ENV_FILE}.backup-pre-r173" "${ENV_FILE}"
docker compose --env-file "${ENV_FILE}" -f "${COMPOSE_FILE}" up -d
curl -fsS http://127.0.0.1:19090/health/ready
curl -fsS http://127.0.0.1:19090/api/v1/server/info
```
