# Michi Micro Server R1.7.3.1 — Procedimiento Real de Actualización y Rollback en ZimaOS (`docker run`)

> **REGLAS DE SEGURIDAD OBLIGATORIAS:**
> - Nuestra instalación física real en `192.168.31.69` utiliza **`docker run`** (NO Docker Compose).
> - **NUNCA** ejecutes `docker compose down -v`.
> - **NUNCA** uses `curl -k` ni dependas de `openssl` en ZimaOS (comprobado: OpenSSL no está instalado en ZimaOS).
> - **NUNCA** imprimas contraseñas, tokens de sesión ni volcados completos de `docker inspect` en pantalla o logs.
> - **NUNCA** regeneres `/config/tls/fullchain.pem`, `/config/tls/server.key`, `identity.msgpack` ni `home_root_authority.key`.
> - **NUNCA** toques ni elimines el contenedor antiguo de producción fuera de este laboratorio.
> - **NUNCA** utilices comodines ambiguos (`*`) para seleccionar el tarball a desplegar.

---

## 1. Entorno Físico Confirmado (`192.168.31.69`)

| Parámetro | Valor Real Confirmado |
|---|---|
| Host ZimaOS | `192.168.31.69` |
| Usuario SSH de transferencia | `server` |
| Administración Docker en ZimaOS | `root` |
| Shell origen (CachyOS) | `fish` |
| Shell destino (ZimaOS) | `bash` / POSIX `sh` |
| Contenedor lab activo | `michi-micro-server-r172-lab` (`--network host`) |
| Puertos | HTTP `19090`, HTTPS `19443` |
| Zona horaria / UID / GID | `TZ=America/Santiago`, `PUID=1000`, `PGID=1000` |
| Volúmenes preservados | `/DATA/AppData/michi-r172-lab/config:/config`, `/DATA/AppData/michi-r172-lab/cache:/cache`, `/DATA/AppData/michi-r172-lab/music:/music:ro` |
| Variables clave preservadas | `MICHI_PORT=19090`, `MICHI_TLS_PORT=19443`, `MICHI_TLS_CERT_PATH=/config/tls/fullchain.pem`, `MICHI_TLS_KEY_PATH=/config/tls/server.key`, `MICHI_PUBLIC_HTTPS_URL=https://192.168.31.69:19443`, `MICHI_MUSIC_PATH=/music`, `MICHI_CONFIG_PATH=/config`, `MICHI_CACHE_PATH=/cache`, `MICHI_DATABASE=sqlite:///config/michi.db`, `MICHI_AUTH_USERNAME=labadmin`, `MICHI_DEPLOYMENT_PLATFORM=zimaos`, `RUST_LOG=info` (+ contraseña existente preservada sin imprimirla) |
| CA pública en ZimaOS | `/DATA/AppData/michi-r172-artifacts/ca.crt` |
| CA pública en CachyOS | `~/MICHI-R172-TLS/ca.crt` |
| Compatibilidad de esquema SQLite | Schema `v55` → `v55` (sin migraciones incompatibles entre R1.7.2 y R1.7.3.1; aun así se crea backup consistente de `/config` tras `docker stop`) |

---

## 2. Paso 1 — Verificar y transferir artefactos exactos desde CachyOS (`fish`)

Sustituye `<SHORT_SHA>` por el SHA exacto publicado en `target/release-evidence/r1731-image-manifest.json` (sin comodines):

```fish
# En CachyOS (Fish shell)
set -l ZIMAOS_HOST "192.168.31.69"
set -l ZIMAOS_SSH_USER "server"
set -l EVIDENCE_DIR "/home/cristian/michi-micro-server/target/release-evidence"
set -l SHORT_SHA "<SHORT_SHA>"

set -l TAR_NAME "michi-micro-server-r1.7.3.1-$SHORT_SHA-amd64.tar"
set -l SHA_NAME "$TAR_NAME.sha256"
set -l MANIFEST_NAME "r1731-image-manifest.json"

cd "$EVIDENCE_DIR"
sha256sum -c "$SHA_NAME"

ssh "$ZIMAOS_SSH_USER@$ZIMAOS_HOST" "mkdir -p /DATA/AppData/michi-r1731-artifacts"
scp \
  "$EVIDENCE_DIR/$TAR_NAME" \
  "$EVIDENCE_DIR/$SHA_NAME" \
  "$EVIDENCE_DIR/$MANIFEST_NAME" \
  "/home/cristian/michi-micro-server/scripts/zimaos_upgrade_r1731_docker_run.sh" \
  "/home/cristian/michi-micro-server/scripts/zimaos_rollback_r1731_docker_run.sh" \
  "$ZIMAOS_SSH_USER@$ZIMAOS_HOST:/DATA/AppData/michi-r1731-artifacts/"
```

---

## 3. Paso 2 — Ejecutar la actualización atómica en ZimaOS como `root` (POSIX `sh`)

El script `scripts/zimaos_upgrade_r1731_docker_run.sh` ejecuta los 18 pasos obligatorios:
1. Valida el tarball exacto y su `.sha256`.
2. Valida `r1731-image-manifest.json` (`canonical=true`, `architecture=amd64`, hash del tarball).
3. Ejecuta `docker load` **antes** de detener el servicio actual.
4. Verifica arquitectura y etiquetas OCI (`org.opencontainers.image.revision`, `org.michi.canonical`, `org.michi.link.contract_pin`).
5. Etiqueta la imagen anterior como `michi-micro-server:rollback-pre-r1731-<STAMP>`.
6. Extrae el entorno del contenedor a un archivo `0600` dentro de un directorio `0700` **sin imprimir secretos**.
7. Registra `/api/v1/server/info` y `/api/v1/aircat/status` **autenticado por HTTPS con `--cacert /DATA/AppData/michi-r172-artifacts/ca.crt`** (comprobando antes que sin autenticación devuelve `401`).
8. Detiene limpiamente `michi-micro-server-r172-lab` (`docker stop -t 30`, vaciando WAL de SQLite).
9. Crea copia de seguridad protegida de `/DATA/AppData/michi-r172-lab/config`.
10. Renombra el contenedor detenido como `michi-micro-server-r172-lab-rollback-<STAMP>`.
11. Crea y arranca el nuevo `michi-micro-server-r172-lab` con `docker run --network host` preservando identidad, certificados, volúmenes y variables.
12. Verifica readiness HTTP (`19090`) y HTTPS (`19443` con `--cacert`), identidad persistente (`michi_id`, `public_key`, `michi_home_id`, `server_id`), SPKI persistente (`tls_spki_sha256`), commit exacto R1.7.3.1 y `/api/v1/discovery/status`.

```sh
# En ZimaOS como root (POSIX sh)
SHORT_SHA="<SHORT_SHA>"
ART="/DATA/AppData/michi-r1731-artifacts"

sh "${ART}/zimaos_upgrade_r1731_docker_run.sh" \
  --tar "${ART}/michi-micro-server-r1.7.3.1-${SHORT_SHA}-amd64.tar" \
  --sha256 "${ART}/michi-micro-server-r1.7.3.1-${SHORT_SHA}-amd64.tar.sha256" \
  --manifest "${ART}/r1731-image-manifest.json" \
  --container michi-micro-server-r172-lab \
  --config-dir /DATA/AppData/michi-r172-lab/config \
  --cache-dir /DATA/AppData/michi-r172-lab/cache \
  --music-dir /DATA/AppData/michi-r172-lab/music \
  --ca-cert /DATA/AppData/michi-r172-artifacts/ca.crt \
  --http-port 19090 \
  --https-port 19443 \
  --https-host 192.168.31.69
```

---

## 4. Paso 3 — Verificación externa desde CachyOS con CA real (`fish`, sin `curl -k`)

```fish
# En CachyOS (Fish shell) — endpoints públicos + comprobación 401 en /aircat/status
set -l CA "$HOME/MICHI-R172-TLS/ca.crt"
set -l BASE "https://192.168.31.69:19443"

curl -fsS --cacert "$CA" "$BASE/health/ready"
curl -fsS --cacert "$CA" "$BASE/api/v1/server/info"
curl -fsS --cacert "$CA" "$BASE/api/v1/discovery/status"

# Confirmar que /api/v1/aircat/status sin autenticación sigue devolviendo 401
curl -sS --cacert "$CA" -o /dev/null -w "aircat_unauth_http=%{http_code}\n" "$BASE/api/v1/aircat/status"
```

### Validación autenticada de `/api/v1/aircat/status` desde CachyOS (S731-11, sin imprimir credenciales ni token)

```fish
# En CachyOS (Fish shell) — pide contraseña interactivamente sin eco y limpia cookies al salir
set -l CA "$HOME/MICHI-R172-TLS/ca.crt"
set -l BASE "https://192.168.31.69:19443"
set -l TMPDIR_AUTH (mktemp -d)
chmod 700 "$TMPDIR_AUTH"
set -l COOKIE_JAR "$TMPDIR_AUTH/cookies.txt"
set -l LOGIN_JSON "$TMPDIR_AUTH/login.json"
touch "$COOKIE_JAR" "$LOGIN_JSON"
chmod 600 "$COOKIE_JAR" "$LOGIN_JSON"

read -s -P "Password de labadmin: " ADMIN_PASS
python3 -c 'import json, os, sys; open(sys.argv[1], "w").write(json.dumps({"username": "labadmin", "password": os.environ["P"]}))' "$LOGIN_JSON" (set -x P "$ADMIN_PASS")
set -e ADMIN_PASS

curl -fsS --cacert "$CA" -c "$COOKIE_JAR" -H "Content-Type: application/json" --data-binary "@$LOGIN_JSON" "$BASE/api/auth/login" >/dev/null
rm -f "$LOGIN_JSON"
curl -fsS --cacert "$CA" -b "$COOKIE_JAR" "$BASE/api/v1/aircat/status"
rm -rf "$TMPDIR_AUTH"
```

---

## 5. Rollback Explícito (`scripts/zimaos_rollback_r1731_docker_run.sh`)

> El script de actualización imprime al finalizar los comandos exactos con el `<STAMP>` real generado.

### Caso A — Rollback de contenedor/imagen únicamente (compatible cuando SQLite sigue en schema `v55`)

```sh
# En ZimaOS como root (POSIX sh)
sh /DATA/AppData/michi-r1731-artifacts/zimaos_rollback_r1731_docker_run.sh \
  --mode container-only \
  --container michi-micro-server-r172-lab \
  --rollback-container "michi-micro-server-r172-lab-rollback-<STAMP>" \
  --ca-cert /DATA/AppData/michi-r172-artifacts/ca.crt \
  --http-port 19090 \
  --https-port 19443 \
  --https-host 192.168.31.69
```

### Caso B — Rollback completo (contenedor anterior + restauración consistente de `/config`)

Obligatorio si se sospecha corrupción de configuración o si en futuras versiones hubiera migraciones de esquema SQLite no retrocompatibles:

```sh
# En ZimaOS como root (POSIX sh)
sh /DATA/AppData/michi-r1731-artifacts/zimaos_rollback_r1731_docker_run.sh \
  --mode full-with-config \
  --container michi-micro-server-r172-lab \
  --rollback-container "michi-micro-server-r172-lab-rollback-<STAMP>" \
  --config-dir /DATA/AppData/michi-r172-lab/config \
  --config-backup "/DATA/AppData/michi-r172-lab/backups/pre-r1731-<STAMP>/config" \
  --ca-cert /DATA/AppData/michi-r172-artifacts/ca.crt \
  --http-port 19090 \
  --https-port 19443 \
  --https-host 192.168.31.69
```

---

## 6. Nota sobre Docker Compose (Alternativa Opcional únicamente)

Docker Compose **NO** es necesario ni debe usarse para nuestro laboratorio físico `michi-micro-server-r172-lab`. Únicamente en instalaciones independientes que ya utilicen Compose (`deploy/zimaos/docker-compose.yml`), actualice la imagen editando exclusivamente el tag y ejecutando `docker compose up -d` (**nunca** `docker compose down -v`).
