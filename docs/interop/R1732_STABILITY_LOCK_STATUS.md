# Michi Micro Server — R1.7.3.2 Stability Lock & Freeze Guard Status

- **Sprints acumulados:** `R1.7.3.2 STABILITY LOCK KILLCRITIC` + `R1.7.3.2 FREEZE GUARD & DEPLOYMENT READINESS`
- **Repositorio:** `pitydah/michi-micro-server` (`/home/cristian/michi-micro-server`)
- **Rama:** `fix/r173-pairing-recovery` (Draft PR #27 → `refactor/killcritic-interop-r1`)
- **Estado del candidato:** **`FROZEN_CANDIDATE`** *(preservado intacto; cero cambios en `apps/`, `crates/`, `vendor/`, `Cargo.toml`, `Cargo.lock`, `Dockerfile`, `entrypoint.sh`)*
- **SHA funcional congelado (`server_functional_sha`):** `d8b9aaafa64b78b347ea49a86d1515c9db75d760`
- **SHA del arnés de laboratorio (`lab_harness_sha`, `LAB_ONLY`):** `b8d74848bd06710829601c83d072ffe274143a2d`
- **CI remoto verificado sobre `d8b9aaafa6`:** Run **`46766172279`** (**`23/23 PASS`**, 0 fallos, 3 publish skipped)

---

## 1. Evaluación de los 16 Criterios Originales de STABILITY LOCK (§18)

> **Trazabilidad de reevaluación:** La auditoría externa previa asignó **`15.5 / 16 (96.875 %)`**, dejando parcialmente aprobado el criterio #3 (*Manejo acotado de contención*) por la ambigüedad entre `SQLITE_WRITE_MAX_BUDGET_MS = 5_000` y `busy_timeout = 30 s`. Tras completar la auditoría semántica (Fase B1), la reproducción empírica en vivo contra `michi-micro-server:r1.7.3.2-d8b9aaafa6` (Fase B2/B4: `400ms`, `2.0s`, `6.0s`, `31.5s → 30.028s 503`, recovery `3.7ms`, cancelación HTTP) y las 4 sondas SQLx de pool, el criterio #3 queda reevaluado a **`1.0 / 1.0`** (**`16.0 / 16 = 100 %`**). El denominador histórico de 16 criterios se conserva sin cambios.

| # | Criterio Original STABILITY LOCK | Auditoría Externa Previa | Estado Actual | Puntos | Evidencia Principal |
|---|---|---:|---|---:|---|
| 1 | Reproducción determinista de SQLite 517 | 1.0 | **PASS** | 1.0 | `b1_deterministic_repro_sqlite_517_deferred_snapshot_upgrade` (`code=517`) + B2 pre-fix (`31/40` fallos `517`) |
| 2 | Corrección estructural de la transacción | 1.0 | **PASS** | 1.0 | `pool.begin_with("BEGIN IMMEDIATE")` en `persist_home_revocation_transaction` y todas las tx Home de `michi-db` |
| 3 | Manejo acotado de contención | **0.5** | **PASS** | **1.0** | Reevaluado tras Fase B1–B4: `5000 ms` documentado como presupuesto de inicio de reintentos entre intentos (`busy_timeout = 30 s`, `acquire_timeout = 30 s`, cota máx. `~60 s`), verificado en vivo contra `d8b9aaafa6` (`31.5 s` → `503 REVOCATION_STORE_UNAVAILABLE` + `Retry-After: 1` a `30,028.0 ms`, 0 tormenta de reintentos, 0 parciales, recovery `3.7 ms`) + 4 sondas SQLx pool PASS |
| 4 | Atomicidad e idempotencia de revocaciones | 1.0 | **PASS** | 1.0 | 4 tablas en una tx sin migración + preservación ACK + rechazo equivocación + monotonicidad tras reinicio |
| 5 | Linearización y cancelación segura | 1.0 | **PASS** | 1.0 | `HomeRevocationCancelGuard` + `MemberSessionInvalidationGuard` + cancelación HTTP en vivo sobre `BEGIN IMMEDIATE` (0 tx huérfanas) |
| 6 | Pruebas deterministas de concurrencia | 1.0 | **PASS** | 1.0 | `sqlite_517_revocation_concurrency_tests` (`7/7`) + `interop_r1_7_3_2_convergence_tests` (`11/11`) |
| 7 | Campaña stress de revocación | 1.0 | **PASS** | 1.0 | `120/120` por corrida (`480/480` en 4 corridas, `0` fallos, `p50=10ms`, `p95=22ms`, `max=43ms`) |
| 8 | Persistencia y rollback seguro | 1.0 | **PASS** | 1.0 | Upgrade `cb10dc36c6` → `d8b9aaafa6` + rollback `--mode container-only` preservando `home_revocations=1` y `403 MEMBER_REVOKED`; SAN corregido en Case B |
| 9 | Laboratorio Control con salida operativa | 1.0 | **PASS** | 1.0 | Doble `receiver_sim.py` (`standard`+`hifi`) + `playback/handoff` + switch output + `test_receiver_e2e.sh` (`24/24`) |
| 10 | Laboratorio AirCat adversarial reproducible | 1.0 | **PASS** | 1.0 | FLAC/MP3 SHA-256, proxy passthrough TLS + TCP-drop + Range `206`, corte real mid-stream por revocación (`3145728B < 3402072B`), replay, expired, TOCTOU `409`+restore |
| 11 | Laboratorio SSE y reconexión preparado | 1.0 | **PASS** | 1.0 | Evento real, proxy TCP-drop + reconexión, R15-09, revocación viva, `docker restart` preservando identidad |
| 12 | Regresión completa del servidor | 1.0 | **PASS** | 1.0 | Rust `697/697`, Node `14/14`, WebUI `88/88`, Stream `44/44`, pytest `6/6`+`1/1`, Receiver E2E `24/24` |
| 13 | CI técnico 23/23 | 1.0 | **PASS** | 1.0 | GitHub Actions Run **`46766172279`**: **23/23 PASS** (3 publish skipped) |
| 14 | Commit funcional congelado | 1.0 | **PASS** | 1.0 | `d8b9aaafa64b78b347ea49a86d1515c9db75d760` (`FROZEN_CANDIDATE`, preservado intacto) |
| 15 | Artefacto Docker canónico | 1.0 | **PASS** | 1.0 | `michi-micro-server:r1.7.3.2-d8b9aaafa6` (`canonical: true`, `0e2cdc67...` OK, `published_to_ghcr: false`) |
| 16 | Handoff autoritativo y documentación | 1.0 | **PASS** | 1.0 | `R1732_SERVER_FREEZE_HANDOFF.json` + `R1732_ZIMAOS_TLS_TRUST_HANDOFF.json` + reportes reconciliados |
| — | **TOTAL 16 CRITERIOS ORIGINALES** | **15.5 / 16 (96.875 %)** | **16/16 PASS** | **16.0 / 16 (100 %)** | Certificación física excluida (`NOT_RUN`, `0 %`) |

---

## 2. Evaluación Separada de los 8 Gates Terminales (FREEZE GUARD & DEPLOYMENT READINESS, §18)

| # | Gate Terminal | Estado | Puntos | Evidencia Principal |
|---|---|---|---:|---|
| **T1** | Semántica temporal SQLite determinada | **PASS** | 1.0 | `5000 ms` = presupuesto de inicio de reintentos entre intentos; `busy_timeout = 30 s`, `acquire_timeout = 30 s`, cota máx. `~60 s`; sin deadline contractual de 5 s. |
| **T2** | Contención prolongada verificada | **PASS** | 1.0 | `scripts/r1732_sqlite_budget_verifier.py` (`400ms`, `2.0s`, `6.0s`, `31.5s → 30.028s 503`, recovery `3.7ms`, cancelación HTTP, restart) + 4 sondas SQLx pool B4 PASS. |
| **T3** | Freeze preservado o sustituido correctamente | **PASS** | 1.0 | `FROZEN_CANDIDATE` `d8b9aaafa6` preservado 100 % intacto (`git diff d8b9aaaf..HEAD -- apps/ crates/ vendor/ Cargo.toml Cargo.lock Dockerfile entrypoint.sh` vacío); tarball `0e2cdc67...` verificado. |
| **T4** | CA física auditada o bloqueo documentado | **PASS** | 1.0 | Verificación en vivo solo lectura contra `https://192.168.31.69:19443` con `$HOME/MICHI-R172-TLS/ca.crt` (`Verify return code: 0 (ok)`, PEM `43f51795...`, DER `3d595303...`); discrepancia PEM/DER con APK `851` (`3d2d904b...` / `4bfa2cca...`) probada y entregada en `R1732_ZIMAOS_TLS_TRUST_HANDOFF.json`. |
| **T5** | Arnés AirCat adversarial preparado | **PASS** | 1.0 | Arnés v2 (`b8d74848`) con proxy passthrough TLS (`:19744`), throttling dinámico, `/lab/tcp/drop`, `/lab/fixture/corrupt-flac`+`restore`, semántica exacta de revocación por chunks de 64 KiB y corte real mid-stream verificado (`3145728B < 3402072B`). |
| **T6** | Arnés Control/handoff preparado según contrato | **PASS** | 1.0 | Doble `receiver_sim.py` (`standard` + `hifi`), `POST /api/v1/playback/handoff`, switch `POST /api/v1/playback/output`, fault injection (`offline`/`reset`) y SSE verificados 100 %. |
| **T7** | Arnés SSE y reinicio preparado | **PASS** | 1.0 | Proxy TCP drop, R15-09 rotation, live revoke, `/lab/server/restart` preservando `michi_id`, `michi_home_id`, SPKI y revocaciones verificados 100 %. |
| **T8** | Handoff y documentación reconciliados | **PASS** | 1.0 | `R1732_SERVER_FREEZE_HANDOFF.json`, `R1732_ZIMAOS_TLS_TRUST_HANDOFF.json`, 8 reportes `R1732_*.md` y handoff de Escritorio reconciliados sin secretos y publicados en `origin`. |
| — | **TOTAL 8 GATES TERMINALES** | **8/8 PASS** | **8.0 / 8 (100 %)** | Certificación física ZimaOS + Android permanece **`NOT_RUN` (0 %)** fuera de este denominador. |
