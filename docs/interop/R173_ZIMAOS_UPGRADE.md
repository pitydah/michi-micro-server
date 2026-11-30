# [SUPERSEDED BY R1.7.3.1] Michi Micro Server — Actualización en ZimaOS (`192.168.31.69`)

> **AVISO IMPORTANTE (`S731-09`):** Este documento de R1.7.3 contenía supuestos incorrectos para nuestra instalación física real (asumía Docker Compose, `COMPOSE_FILE`, `r172-lab.env`, usuario SSH `casaos`, consulta sin autenticación a `/api/v1/aircat/status` y selección con comodines `*`).
>
> **NO utilices el antiguo procedimiento de Compose en `192.168.31.69`.**
>
> Utiliza el procedimiento oficial y verificable basado en **`docker run`** de R1.7.3.1:
> - Documento normativo: [`docs/interop/R1731_ZIMAOS_DOCKER_RUN_UPGRADE.md`](./R1731_ZIMAOS_DOCKER_RUN_UPGRADE.md)
> - Script POSIX `sh` de actualización: [`scripts/zimaos_upgrade_r1731_docker_run.sh`](../../scripts/zimaos_upgrade_r1731_docker_run.sh)
> - Script POSIX `sh` de rollback: [`scripts/zimaos_rollback_r1731_docker_run.sh`](../../scripts/zimaos_rollback_r1731_docker_run.sh)
>
> Reglas críticas vigentes:
> - Usuario SSH de transferencia: `server`; administración Docker en ZimaOS: `root`.
> - Instalación física real: `docker run --network host` (`michi-micro-server-r172-lab`, HTTP `19090`, HTTPS `19443`).
> - CA pública: `/DATA/AppData/michi-r172-artifacts/ca.crt` (ZimaOS) / `~/MICHI-R172-TLS/ca.crt` (CachyOS).
> - Cero dependencia de OpenSSL en ZimaOS, cero `curl -k`, cero `docker compose down -v`, cero impresión de secretos, y verificación HTTPS autenticada de `/api/v1/aircat/status`.
