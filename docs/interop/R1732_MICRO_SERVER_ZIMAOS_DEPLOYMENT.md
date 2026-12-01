# Michi Micro Server — R1.7.3.2 ZimaOS Deployment & Rollback Runbook

- **Entorno físico objetivo:** ZimaOS x86_64 (`192.168.31.69`), Docker (`--network host`), HTTP `19090`, HTTPS `19443`.
- **Estado de despliegue físico:** **`NOT_RUN`** (prohibido tocar el ZimaOS físico sin autorización explícita del operador).
- **Directorio persistente preservado:** `/DATA/AppData/michi-r172-lab/` (`config/`, `cache/`, `music/`, `backups/`).
- **Contenedor histórico:** `michi-micro-server-r172-lab`.
- **CA privada existente:** `/DATA/AppData/michi-r172-artifacts/ca.crt` (nunca usar `curl -k`, nunca regenerar certificados ni Link ID, nunca borrar volúmenes).

---

## 1. Copia de Artefactos Exactos desde CachyOS (Fish)

```fish
scp /home/cristian/michi-micro-server/target/release-evidence/michi-micro-server-r1.7.3.2-cb10dc36c6-amd64.tar \
    /home/cristian/michi-micro-server/target/release-evidence/michi-micro-server-r1.7.3.2-cb10dc36c6-amd64.tar.sha256 \
    /home/cristian/michi-micro-server/target/release-evidence/r1732-image-manifest.json \
    /home/cristian/michi-micro-server/scripts/zimaos_upgrade_r1731_docker_run.sh \
    /home/cristian/michi-micro-server/scripts/zimaos_rollback_r1731_docker_run.sh \
    root@192.168.31.69:/DATA/AppData/michi-r1732-artifacts/
```

*(Crear previamente `/DATA/AppData/michi-r1732-artifacts/` en ZimaOS si no existe.)*

---

## 2. Actualización Segura en ZimaOS (POSIX `sh`, 20 controles + SSE + cero secretos en logs)

El script `scripts/zimaos_upgrade_r1731_docker_run.sh` ejecuta los 20 controles obligatorios: SHA-256 del tarball (`811b648862378f891162151f63f314d8f9f889c28437ff40ff6c4daccf8a1f90`), manifiesto JSON, `docker load`, validación de commit/arch/labels OCI, tag rollback, extracción `0600` del env sin imprimir secretos, captura pre-upgrade de `michi_id`/`michi_home_id`/`tls_spki_sha256`, parada controlada (`docker stop -t 30` checkpoint SQLite WAL), backup consistente de `/config`, renombrado rollback del contenedor anterior, arranque con `--network host`, readiness HTTP+HTTPS con `--cacert`, validación de identidad persistente + SPKI + commit exacto `cb10dc36c67da7e3058f7a5b623facec877bb714`, AirCat 401/200, SSE `200 text/event-stream` y descubrimiento.

```sh
sh /DATA/AppData/michi-r1732-artifacts/zimaos_upgrade_r1731_docker_run.sh \
  --tar /DATA/AppData/michi-r1732-artifacts/michi-micro-server-r1.7.3.2-cb10dc36c6-amd64.tar \
  --sha256 /DATA/AppData/michi-r1732-artifacts/michi-micro-server-r1.7.3.2-cb10dc36c6-amd64.tar.sha256 \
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

### Verificación Rápida Post-Upgrade (Sin `curl -k`)

```sh
curl -fsS --cacert /DATA/AppData/michi-r172-artifacts/ca.crt \
  https://192.168.31.69:19443/api/v1/server/info
```

Confirmar:
- `"commit": "cb10dc36c67da7e3058f7a5b623facec877bb714"`
- `"tls_ready": true`, `"tls_port": 19443`
- `"michi_id"` y `"michi_home_id"` idénticos al pre-upgrade.

---

## 3. Procedimiento de Rollback Seguro y Política Anti-Rollback de Seguridad (Fase D)

> **Política obligatoria de seguridad en rollback:**
> - **Modo por defecto recomendado (`--mode container-only`):** Revierte únicamente la imagen/contenedor conservando `/config/michi.db` intacto. De este modo **se preservan todas las revocaciones Home, degradaciones de rol y seriales monotónicos emitidos tras el upgrade**.
> - **Límite estructural de `--mode full-with-config`:** Un contenedor ZimaOS de volumen único no dispone de almacenamiento monotónico externo fuera de `/config`. Restaurar una copia completa de `/config` previa al upgrade **puede revertir revocaciones Home, cambios de rol y seriales ocurridos después del backup**. Utilizar `--mode full-with-config` **exclusivamente** ante corrupción confirmada de SQLite y auditar/re-aplicar inmediatamente `home_revocations` y el roster Home tras restaurar.

El script de upgrade imprime los comandos exactos con el `<STAMP>` del respaldo recién creado:

- **Caso A — RECOMENDADO POR DEFECTO (solo contenedor, conservando `/config` y revocaciones Home):**
```sh
sh /DATA/AppData/michi-r1732-artifacts/zimaos_rollback_r1731_docker_run.sh \
  --mode container-only \
  --container michi-micro-server-r172-lab \
  --rollback-container michi-micro-server-r172-lab-rollback-<STAMP> \
  --ca-cert /DATA/AppData/michi-r172-artifacts/ca.crt \
  --http-port 19090 --https-port 19443 --https-host 192.168.31.69
```

- **Caso B — SOLO CORRUPCIÓN DE DB (contenedor + restauración completa de `/config` y SQLite; requiere auditoría post-restauración de revocaciones Home):**
```sh
sh /DATA/AppData/michi-r1732-artifacts/zimaos_rollback_r1731_docker_run.sh \
  --mode full-with-config \
  --container michi-micro-server-r172-lab \
  --rollback-container michi-micro-server-r172-lab-rollback-<STAMP> \
  --config-dir /DATA/AppData/michi-r172-lab/config \
  --config-backup /DATA/AppData/michi-r172-lab/backups/pre-r1732-<STAMP>/config \
  --ca-cert /DATA/AppData/michi-r172-artifacts/ca.crt \
  --http-port 19090 --https-port 19443 --https-host 192.168.31.69
```
