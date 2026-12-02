# Michi Micro Server — R1.7.3.2 ZimaOS Deployment, TLS Trust & Rollback Runbook (`d8b9aaafa6`)

- **Entorno físico objetivo:** ZimaOS x86_64 (`192.168.31.69`), Docker (`--network host`), HTTP `19090`, HTTPS `19443`.
- **Estado de despliegue físico:** **`NOT_RUN`** *(prohibido modificar el contenedor físico desde estos sprints sin ejecución explícita del operador; verificación TLS solo lectura realizada el 2026-12-02 UTC sobre `be9785cac5d1a464a9405d18d8516dc5f264e94a`)*.
- **Candidato congelado (`FROZEN_CANDIDATE`):** `michi-micro-server:r1.7.3.2-d8b9aaafa6` (`git_revision: d8b9aaafa64b78b347ea49a86d1515c9db75d760`, CI Run `46766172279` 23/23 PASS).
- **Directorio persistente preservado:** `/DATA/AppData/michi-r172-lab/` (`config/`, `cache/`, `music/`, `backups/`).
- **Contenedor histórico:** `michi-micro-server-r172-lab` (actualmente ejecutando `be9785cac5d1a464a9405d18d8516dc5f264e94a`, `michi_id: FmGWJIXvU8JDHAZSC7G4Nv8h6If_4EmcyLR5IWK_B8M`, `michi_home_id: 480pF7XZH_9vDXIYq3wWgIefqA5E2SaqCU48xJy5bwE`).
- **CA física autoritativa (verificada en vivo solo lectura, NO regenerar):**
  - CachyOS: `/home/cristian/MICHI-R172-TLS/ca.crt`
  - ZimaOS: `/DATA/AppData/michi-r172-artifacts/ca.crt`
  - Subject: `CN=Michi Lab Root CA`, vigente `2026-11-29T18:21:08Z` → `2027-11-29T18:21:08Z`
  - PEM SHA-256: `43f51795d079d28788a7e597acbfdfb5c29f118b14d041f83ce86daeec931438`
  - DER SHA-256: `3d595303a8183e11d4f6e17f7c7086075bd99b2c226bce8ee0477cc16310d8a4`
  - Certificado hoja ZimaOS: `CN=192.168.31.69`, SAN **`IP Address:192.168.31.69`**, SPKI `sha256/0PuN3hPVTvr+mG0DQPHYna+lhNJJLjoYSRKc0m0dnXs=`, vigente hasta `2027-02-27T18:21:08Z`.
  - **Manifiesto de confianza TLS completo:** `docs/interop/R1732_ZIMAOS_TLS_TRUST_HANDOFF.json` *(advertencia P0: el APK 851 `app-normal-debug-labca.apk` embebe la CA efímera de laboratorio `3d2d904b...` y NO valida ZimaOS físico; OpenCode debe emitir un APK debug ZimaOS dedicado con la CA `43f51795...`)*.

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

*(Crear previamente `/DATA/AppData/michi-r1732-artifacts/` en ZimaOS si no existe. Nunca usar `curl -k`, nunca copiar `server.key`/`ca.key` ni regenerar identidad o certificados.)*

---

## 2. Actualización Segura en ZimaOS (POSIX `sh`, 18 pasos / 20 controles + SSE + cero secretos en logs)

Todas las opciones han sido auditadas directamente contra `scripts/zimaos_upgrade_r1731_docker_run.sh` (`sh -n` OK, `test_zimaos_verifier.py` `6/6 PASS`). El script verifica SHA-256 (`0e2cdc674e7f3bf28f70ef9363443fd4f8f7fe8ed44f75630cbe00c3f6d10754`), manifiesto `canonical: true`, `docker load`, labels OCI, tag rollback, extracción `0600` del env sin imprimir secretos, captura pre-upgrade de `michi_id`/`michi_home_id`/`tls_spki_sha256`, parada controlada (`docker stop -t 30` checkpoint WAL), backup consistente de `/config`, renombrado rollback del contenedor anterior, arranque `--network host`, readiness HTTP+HTTPS con `--cacert`, persistencia de identidad + SPKI + commit exacto `d8b9aaafa64b78b347ea49a86d1515c9db75d760`, AirCat 401/200, SSE `200 text/event-stream` y descubrimiento:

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
- `"michi_id": "FmGWJIXvU8JDHAZSC7G4Nv8h6If_4EmcyLR5IWK_B8M"` y `"michi_home_id": "480pF7XZH_9vDXIYq3wWgIefqA5E2SaqCU48xJy5bwE"` idénticos al pre-upgrade.

---

## 3. Procedimiento de Rollback Seguro y Política Anti-Rollback de Seguridad

> **Identificador de sesión `<STAMP>`:** Al finalizar el paso `[17-18/18]`, `zimaos_upgrade_r1731_docker_run.sh` imprime los **comandos exactos listos para copiar** con el `<STAMP>` UTC real generado en formato `YYYYMMDDTHHMMSSZ` (ejemplo: `20261202T031500Z`, contenedor `michi-micro-server-r172-lab-rollback-20261202T031500Z`, backup `/DATA/AppData/michi-r172-lab/backups/pre-r1732-20261202T031500Z/config`). Sustituir `<STAMP>` únicamente si se invoca manualmente tras consultar `ls -1 /DATA/AppData/michi-r172-lab/backups/`.
>
> **Política obligatoria de seguridad en rollback:**
> - **Modo preferente por defecto (`--mode container-only`):** Revierte únicamente la imagen/contenedor conservando `/config/michi.db` intacto (**preserva revocaciones Home, roles, seriales monotónicos y outbox**). Verificado en laboratorio vivo contra `d8b9aaafa6`.
> - **Límite estructural de `--mode full-with-config`:** Un contenedor ZimaOS de volumen único no dispone de almacenamiento monotónico externo fuera de `/config`. Restaurar un backup de `/config` previo al upgrade **puede revertir revocaciones Home, cambios de rol y seriales posteriores al backup**. Usar **exclusivamente** ante corrupción confirmada de SQLite con aislamiento LAN obligatorio.

### Caso A — RECOMENDADO POR DEFECTO (`--mode container-only`, conserva `/config` y revocaciones Home)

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

> **Nota crítica de SAN TLS:** El certificado de servidor de ZimaOS tiene SAN únicamente `IP Address:192.168.31.69` (NO `127.0.0.1`). Para aislar el servicio frente a clientes LAN **sin romper la verificación estricta de hostname TLS**, el operador debe bloquear el tráfico entrante desde la LAN en el firewall del host permitiendo el acceso local desde el propio host hacia `192.168.31.69` y pasar `--https-host 192.168.31.69`:

1. **Aislar tráfico entrante desde clientes LAN en el host ZimaOS** (bloqueando temporalmente conexiones entrantes externas a TCP `19090` y `19443` en la interfaz LAN, manteniendo permitido `lo`/tráfico local del host).
2. **Ejecutar la restauración usando los flags verificados de `zimaos_rollback_r1731_docker_run.sh`:**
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
3. **Auditar y reconciliar autorizaciones Home localmente (`https://192.168.31.69:19443` con `--cacert`, desde el propio host ZimaOS) antes de reabrir el firewall LAN:**
   - Inspeccionar `GET /api/v1/home/members` (o `home_members` / `home_revocations`).
   - Re-emitir `POST /api/v1/home/revoke` para cualquier dispositivo revocado tras `<STAMP>`.
   - Re-aplicar degradaciones de rol (`PATCH /api/v1/home/members/{device_id}/role`) posteriores a `<STAMP>` confirmando seriales monotónicos actualizados.
   - Rotar sesiones WebUI/admin si hubo duda sobre sesiones emitidas durante la ventana.
4. **Reabrir acceso LAN en el firewall** solo tras confirmar reconciliación completa.
