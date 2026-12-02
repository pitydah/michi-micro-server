# Michi Micro Server — R1.7.3.2 Stability Lock Execution Status

- **Sprint:** `R1.7.3.2 STABILITY LOCK KILLCRITIC`
- **Repositorio:** `pitydah/michi-micro-server` (`/home/cristian/michi-micro-server`)
- **Rama:** `fix/r173-pairing-recovery` (Draft PR #27 → `refactor/killcritic-interop-r1`)
- **Estado del candidato:** **`FROZEN_CANDIDATE`**
- **SHA funcional congelado:** `d8b9aaafa64b78b347ea49a86d1515c9db75d760`
- **CI remoto verificado:** Run **`46766172279`** (**`23/23 PASS`**, 0 fallos, 3 publish skipped)

---

## 1. Baseline y Evolución

| Referencia | Valor Verificado |
|---|---|
| HEAD inicial del sprint | `598f61a80efa3a9342c1ef065892905008af4539` (código `cb10dc36c67da7e3058f7a5b623facec877bb714`) |
| CI fallido histórico | Run `46703467209` (job `ci-rust` `142843084097`, SQLite `517` en línea 758, `8/9` convergencia) |
| **Candidato funcional congelado** | **`d8b9aaafa64b78b347ea49a86d1515c9db75d760`** |
| **CI final aprobado** | **Run `46766172279`** — **23/23 trabajos técnicos PASS** (3 publish skipped) |
| Imagen Docker OCI AMD64 canónica | `michi-micro-server:r1.7.3.2-d8b9aaafa6` (`canonical: true`, `dirty_reasons: []`, tarball SHA-256 `0e2cdc674e7f3bf28f70ef9363443fd4f8f7fe8ed44f75630cbe00c3f6d10754`) |
| Mobile referencia (solo lectura) | HEAD `9aefe0371ff5b23ad5d0f82ee0b869879f0321cb`, funcional `a3bced8a02d5fbf587665e6b89e10339e776ca69`, APK `versionCode 843` (`5ff682d3...`) |
| Michi Link (solo lectura, intacto) | `c21692c8a47e6d141df8d3a26fed619a1cc531ff` (`v1+r1.7.2+ml006-locked`) |

---

## 2. Evaluación de los 16 Gates de Aceptación (§21)

| # | Gate | Estado | Puntos | Evidencia Principal |
|---|---|---|---:|---|
| 1 | Reproducción determinista de SQLite 517 | **PASS** | 1.0 | `b1_deterministic_repro_sqlite_517_deferred_snapshot_upgrade` (`code=517`) + B2 pre-fix (`31/40` fallos `517`) |
| 2 | Corrección estructural de la transacción | **PASS** | 1.0 | `pool.begin_with("BEGIN IMMEDIATE")` en `persist_home_revocation_transaction` y todas las tx Home de `michi-db` |
| 3 | Manejo acotado de contención | **PASS** | 1.0 | Reintentos clasificados (`MAX_ATTEMPTS=8`, `5000ms`, backoff+jitter, cero locks RAM) verificados en `e1_transient_sqlite_busy_retry_and_closed_pool_classification` + HTTP `503 REVOCATION_STORE_UNAVAILABLE` (`Retry-After: 1`) |
| 4 | Atomicidad e idempotencia de revocaciones | **PASS** | 1.0 | 4 tablas en una tx sin migración + preservación ACK + rechazo equivocación + monotonicidad tras reinicio (`e1_atomic_*`, `e1_idempotency_*`) |
| 5 | Linearización y cancelación segura | **PASS** | 1.0 | `HomeRevocationCancelGuard` + `MemberSessionInvalidationGuard` con reconciliación durable de piso de serial + fail-closed `503` |
| 6 | Pruebas deterministas de concurrencia | **PASS** | 1.0 | `sqlite_517_revocation_concurrency_tests` (`7/7`) + `interop_r1_7_3_2_convergence_tests` (`11/11`, 3x paralelo + 1x serial) |
| 7 | Campaña stress de revocación | **PASS** | 1.0 | `120/120` iteraciones (`480/480` en 4 corridas, `tiers=[2x40,4x40,8x40]`, `0` fallos, `0` agotados, `p50=10ms`, `p95=22ms`, `max=43ms`) |
| 8 | Persistencia y rollback seguro | **PASS** | 1.0 | Upgrade `cb10dc36c6` → `d8b9aaafa6` + rollback `--mode container-only` preservando `home_revocations=1`, `home_members.revoked=1`, identidad y `403 MEMBER_REVOKED`; límite `full-with-config` documentado |
| 9 | Laboratorio Control con salida operativa | **PASS** | 1.0 | `scripts/r1732_opencode_lab_harness.py` con `scripts/receiver_sim.py` + pipeline real `michi-playback` (`play/seek/pause/resume/next/volume/queue/stop` + SSE, 0 `NO_OUTPUT_SELECTED`) + `scripts/test_receiver_e2e.sh` (`24/24 PASS`) |
| 10 | Laboratorio AirCat adversarial reproducible | **PASS** | 1.0 | FLAC 3.40 MiB + MP3 1.00 MiB SHA-256 bit-exacto, `transcoding=false`, abort + Range 206 resume, replay refusal, expired `422`, active revoke refusal, TOCTOU `409` |
| 11 | Laboratorio SSE y reconexión preparado | **PASS** | 1.0 | Evento real, corte TCP + reconexión, rotación R15-09, revocación viva cerrando SSE + rechazo, `docker restart` + resync |
| 12 | Regresión completa del servidor | **PASS** | 1.0 | Rust `697/697` (`0` failed, `24` ignored), Node `14/14`, WebUI `88/88` (`300` rutas, `9/9` locales), Stream `44/44`, pytest `7/7`, Receiver E2E `24/24` |
| 13 | CI técnico 23/23 | **PASS** | 1.0 | GitHub Actions Run **`46766172279`**: **23/23 PASS**, 0 failed, 3 publish skipped |
| 14 | Commit funcional congelado | **PASS** | 1.0 | `d8b9aaafa64b78b347ea49a86d1515c9db75d760` (`FROZEN_CANDIDATE`, cero cambios de código posteriores) |
| 15 | Artefacto Docker canónico | **PASS** | 1.0 | `michi-micro-server:r1.7.3.2-d8b9aaafa6` (`canonical: true`, `dirty_reasons: []`, `sha256sum -c` OK, `published_to_ghcr: false`) |
| 16 | Handoff autoritativo y documentación | **PASS** | 1.0 | `docs/interop/R1732_SERVER_FREEZE_HANDOFF.json` + 11 reportes `R1732_*.md` reconciliados + handoff OpenCode |
| — | **TOTAL (16 gates realizables, excl. certificación física)** | **16/16 PASS** | **16.0 / 16 (100 %)** | Certificación física ZimaOS + Android permanece **`NOT_RUN` (0 %)** fuera de este denominador |
