# Michi Micro Server — R1.7.3.2 ZimaOS Deployment & Rollback Runbook (Frozen Candidate `d8b9aaafa6`)

- **Entorno físico objetivo:** ZimaOS x86_64 (`192.168.31.69`), Docker (`--network host`), HTTP `19090`, HTTPS `19443`.
- **Estado de despliegue físico:** **`NOT_RUN`** (prohibido modificar el ZimaOS físico sin ejecución explícita del operador).
- **Candidato congelado:** `michi-micro-server:r1.7.3.2-d8b9aaafa6` (`git_revision: d8b9aaafa64b78b347ea49a86d1515c9db75d760`, CI Run `46766172279` 23/23 PASS).
- **Directorio persistente preservado:** `/DATA/AppData/michi-r172-lab/` (`config/`, `cache/`, `music/`, `backups/`).
- **Contenedor histórico:** `michi-micro-server-r172-lab`.
- **CA privada existente:** `/DATA/AppData/michi-r172-artifacts/ca.crt` (nunca usar `curl -k`, nunca regenerar certificados ni Link ID, nunca borrar volúmenes).

---

## 1. Copia de Artefactos Exactos desde CachyOS (Fish)

```fish
scp /home/cristian/michi-micro-server/target/release-evidence/michi-micro-server-r1.7.3.2-d8b9aaafa6-amd64.tar \
    /home/cristian/michi-micro-server/target/release-evidence/michi-micro-server-r1.7.3.2-d8b9aaafa6-amd64.tar.sha256 \
    /home/cristian/michi-micro-server/target/release-evidence/r1732-image-manifest.json \
    /home/cristian/michi-micro-server/scripts/zimaos_upgrade_r1731_docker_run.sh \
    /home/cristian/michi-micro-server/scripts/zimaos_rollback_r1731_docker_run.sh \
    root@192.168.31.69:/DATA/AppData/michi-r1732-artifacts/
```

*(Crear previamente `/DATA/AppData/michi-r1732-artifacts/` en ZimaOS si no existe.)*

---

## 2. Actualización Segura en ZimaOS (POSIX `sh`, 20 controles + SSE + cero secretos en logs)

El script `scripts/zimaos_upgrade_r1731_docker_run.sh` ejecuta los 20 controles obligatorios: SHA-256 del tarball (`0e2cdc674e7f3bf28f70ef9363443fd4f8f7fe8ed44f75630cbe00c3f6d10754`), manifiesto JSON, `docker load`, validación de commit/arch/labels OCI, tag rollback, extracción `0600` del env sin imprimir secretos, captura pre-upgrade de `michi_id`/`michi_home_id`/`tls_spki_sha256`, parada controlada (`docker stop -t 30` con checkpoint SQLite WAL), backup consistente de `/config`, renombrado rollback del contenedor anterior, arranque con `--network host`, readiness HTTP+HTTPS con `--cacert`, validación de identidad persistente + SPKI + commit exacto `d8b9aaafa64b78b347ea49a86d1515c9db75d760`, AirCat 401/200, SSE `200 text/event-stream` y descubrimiento.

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

### Verificación Rápida Post-Upgrade (Sin `curl -k`)

```sh
curl -fsS --cacert /DATA/AppData/michi-r172-artifacts/ca.crt \
  https://192.168.31.69:19443/api/v1/server/info
```

Confirmar:
- `"commit": "d8b9aaafa64b78b347ea49a86d1515c9db75d760"`
- `"tls_ready": true`, `"tls_port": 19443`
- `"michi_id"` y `"michi_home_id"` idénticos al pre-upgrade.

---

## 3. Procedimiento de Rollback Seguro y Política Anti-Rollback de Seguridad (Fase F)

> **Política obligatoria de seguridad en rollback:**
> - **Modo por defecto recomendado (`--mode container-only`):** Revierte únicamente la imagen/contenedor conservando `/config/michi.db` intacto. De este modo **se preservan todas las revocaciones Home, degradaciones de rol y seriales monotónicos emitidos tras el upgrade**. Verificado en laboratorio vivo en Fase F/O (`home_revocations=1`, `home_members.revoked=1`, `403 MEMBER_REVOKED` intactos tras rollback).
> - **Límite estructural de `--mode full-with-config`:** Un contenedor ZimaOS de volumen único no dispone de almacenamiento monotónico externo fuera de `/config`. Restaurar una copia completa de `/config` previa al upgrade **puede revertir revocaciones Home, cambios de rol y seriales ocurridos después del backup**. Utilizar `--mode full-with-config` **exclusivamente** ante corrupción confirmada de SQLite y siguiendo obligatoriamente el procedimiento de aislamiento abajo detallado.

### Caso A — RECOMENDADO POR DEFECTO (`--mode container-only`, conserva `/config` y revocaciones Home)

```sh
sh /DATA/AppData/michi-r1732-artifacts/zimaos_rollback_r1731_docker_run.sh \
  --mode container-only \
  --container michi-micro-server-r172-lab \
  --rollback-container michi-micro-server-r172-lab-rollback-<STAMP> \
  --ca-cert /DATA/AppData/michi-r172-artifacts/ca.crt \
  --http-port 19090 --https-port 19443 --https-host 192.168.31.69
```

### Caso B — SOLO CORRUPCIÓN CONFIRMADA DE SQLite (`--mode full-with-config` + Aislamiento Obligatorio)

Si es imprescindible restaurar `/config` desde backup previo al upgrade, el operador **DEBE** aislar el servicio frente a clientes LAN durante toda la ventana de recuperación hasta reconciliar el estado de seguridad Home:

1. **Aislar tráfico LAN entrante** antes de levantar el contenedor restaurado (bloquear temporalmente los puertos `19090/tcp` y `19443/tcp` en firewall hacia la LAN o iniciar en modo bind `127.0.0.1` únicamente).
2. **Ejecutar la restauración:**
   ```sh
   sh /DATA/AppData/michi-r1732-artifacts/zimaos_rollback_r1731_docker_run.sh \
     --mode full-with-config \
     --container michi-micro-server-r172-lab \
     --rollback-container michi-micro-server-r172-lab-rollback-<STAMP> \
     --config-dir /DATA/AppData/michi-r172-lab/config \
     --config-backup /DATA/AppData/michi-r172-lab/backups/pre-r1732-<STAMP>/config \
     --ca-cert /DATA/AppData/michi-r172-artifacts/ca.crt \
     --http-port 19090 --https-port 19443 --https-host 127.0.0.1
   ```
3. **Auditar y reaplicar seguridad Home en local (`127.0.0.1`) antes de reexponer el servicio:**
   - Consultar miembros actuales (`GET /api/v1/home/members` o inspección de `home_members` / `home_revocations`).
   - Re-emitir mediante `POST /api/v1/home/revoke` cualquier dispositivo revocado después del timestamp `<STAMP>`.
   - Re-aplicar cualquier cambio/degradación de rol (`PATCH /api/v1/home/members/{device_id}/role`) ocurrido después de `<STAMP>`, verificando que los seriales mínimos queden por encima de cualquier credencial anterior.
   - Rotar credenciales de sesión WebUI/admin si existió exposición o duda sobre sesiones emitidas en la ventana.
4. **Re-habilitar acceso LAN** solo después de confirmar que `home_revocations` y `home_members` reflejan el estado vigente.
