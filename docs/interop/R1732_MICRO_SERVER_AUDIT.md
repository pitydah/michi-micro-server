# Michi Micro Server — R1.7.3.2 Stability Lock & Freeze Guard Audit

- **Fecha:** 2026-12-01 / 2026-12-02 UTC
- **Repositorio:** `pitydah/michi-micro-server`
- **Rama:** `fix/r173-pairing-recovery` (Draft PR #27 → `refactor/killcritic-interop-r1`)
- **Candidato funcional congelado (`FROZEN_CANDIDATE`, preservado intacto):** `d8b9aaafa64b78b347ea49a86d1515c9db75d760`
- **SHA del arnés de laboratorio (`LAB_ONLY` / `TEST_ONLY`, cero cambios en `apps/`/`crates/`):** `b8d74848bd06710829601c83d072ffe274143a2d`
- **Historial de CI preservado (sin borrar fallos):**
  - Run `46543780800` (histórico sobre `6c65f7ca` / código `64d831a142`): **23/23 PASS** (3 publish skipped).
  - Run `46703467209` (histórico sobre `598f61a8` / código `cb10dc36c6`, job `ci-rust` `142843084097`): **FAIL** — `8/9` en `interop_r1_7_3_2_convergence_tests` por `SQLite error: 517 database is locked` (`SQLITE_BUSY_SNAPSHOT`) en línea 758 (HTTP `400 REVOCATION_FAILED`); `ci-release-gate` FAIL; 21 jobs dependientes skipped.
  - **Run `46766172279` (vigente sobre `d8b9aaafa64b78b347ea49a86d1515c9db75d760`): `23/23 PASS`** (0 fallos, 3 publish skipped).
- **Referencias externas (estrictamente solo lectura, sin modificar):**
  - `pitydah/michi-music-mobile`: HEAD `6803bb0904d4e73bbd7b363078dd2eb8c4e2c53d`, código funcional `b5e23e28c84699b83e9aebc6c6f422bfae709021`, commit de pruebas `0f746a0d2ff8029ee8e0baf3adf9a9ff52eac089` (CI `46787606232` 9/9 PASS; APK `versionCode 851` con CA efímera de lab `3d2d904b...`).
  - `pitydah/michi-link`: `c21692c8a47e6d141df8d3a26fed619a1cc531ff` (`v1+r1.7.2+ml006-locked`).

---

## 1. Skills y Metodologías Aplicadas (§3)

| Disciplina | Estado | Aplicación real |
|---|---|---|
| `code-review` | Instalada (`/home/cristian/.gemini/config/plugins/coderabbit/skills/code-review/SKILL.md`) | Revisión de diffs, auditoría de preservación del freeze (`apps/`/`crates/` intactos), clasificación de errores HTTP/SQLite y verificación sin fugas visuales. |
| Systematic Debugging & Root Cause Analysis | Aplicada manualmente | Diagnóstico de `SQLITE_BUSY_SNAPSHOT` (517), auditoría semántica del presupuesto de reintentos SQLite (`5000 ms` vs `busy_timeout = 30 s` / `acquire_timeout = 30 s`) y comparación criptográfica PEM/DER de la CA física de ZimaOS vs la CA embebida en APK 851. |
| TDD & Concurrency / Contention Testing | Aplicada manualmente | Reproducción determinista roja (B1/B2) → cierre `d8b9aaafa6` → pruebas empíricas de contención prolongada (`400ms`, `2.0s`, `6.0s`, `31.5s > busy_timeout`, cancelación HTTP/Tokio, saturación/cierre de pool) contra la imagen congelada sin modificar código productivo. |
| Security Review, TLS & Reliability | Aplicada manualmente | Verificación TLS en vivo solo lectura contra `https://192.168.31.69:19443` sin `curl -k`, detección de incompatibilidad de SAN `192.168.31.69` en documentación de rollback Case B y entrega de `R1732_ZIMAOS_TLS_TRUST_HANDOFF.json` libre de secretos. |
| Estética WebUI / Quiet Hi-Fi | **EXCLUIDA POR MANDATO (§2)** | Cero cambios CSS/HTML/JS/branding/favicon; `docs/interop/patches/r1731_webui_visual_only.patch` preservado intacto. |

---

## 2. Hallazgos Confirmados y Cerrados en Stability Lock (`d8b9aaafa6`)

| ID | Sev. | Fase | Causa raíz confirmada | Cierre implementado |
|---|---|---|---|---|
| **SL-P0-01** | **P0** | B / C1 | `persist_home_revocation_transaction` abría `pool.begin()` (`BEGIN DEFERRED`), fijaba snapshot WAL con `SELECT` e intentaba ascender a escritor tras `touch_home_member_last_seen`, disparando `SQLITE_BUSY_SNAPSHOT` (517) sin esperar `busy_timeout`. | Migrado a `pool.begin_with("BEGIN IMMEDIATE")` con rollback automático SQLx en `persist_home_revocation_transaction`, `persist_or_issue_home_revocation_transaction` y todas las transacciones Home de escritura en `michi-db`. |
| **SL-P0-02** | **P0** | C2 | Sin reintento acotado y clasificado ante contención transitoria `SQLITE_BUSY`/`SQLITE_BUSY_SNAPSHOT`. | Reintento sobre la transacción completa con snapshot nuevo (`MAX_ATTEMPTS = 8`, **presupuesto de inicio de reintentos entre intentos de `5000 ms`** — *no* un deadline total de 5 s; las conexiones conservan `busy_timeout = 30 s` y `acquire_timeout = 30 s`, acotando un bloqueo prolongado `>30 s` a `~30.03 s` sin tormenta de reintentos y cota teórica `~60 s`), backoff exponencial + jitter, cero locks RAM durante espera, contador `sqlite_write_retry_count()`. Nunca reintenta `InvalidData`/integridad/corrupción. |
| **SL-P0-03** | **P0** | C3 | `home_revoke_handler` escribía `home_members.revoked = 1` y rechazaba `home_enrollment_requests` fuera de la transacción de `home_revocations`. | Las 4 tablas (`home_revocations`, `home_members`, `home_enrollment_requests`, `revocation_outbox`) se actualizan en una única transacción atómica `BEGIN IMMEDIATE` sin migraciones. |
| **SL-P0-04** | **P0** | C4 | Posible sobrescritura en misma versión y reseteo de `acknowledged` en `revocation_outbox`. | Equivocación misma versión rechazada (`DbError::InvalidData`), duplicado idéntico preserva `acknowledged` en outbox, y `persist_or_issue_home_revocation_transaction` preserva `version = 1` para `verify_revocation` tras reinicio (`TrustState::Ready`). |
| **SL-P0-05** | **P0** | C5 | Contención/indisponibilidad DB mapeada a HTTP `400 REVOCATION_FAILED`. | `RevokeDeviceError`: indisponibilidad/contención → **`503 REVOCATION_STORE_UNAVAILABLE`** + **`Retry-After: 1`**; conflicto → `409`; entrada inválida → `400`. |
| **SL-P1-06** | **P1** | D2 / D3 | Ventana de cancelación HTTP entre `COMMIT` SQLite e invalidación RAM / serial mínimo. | `HomeRevocationCancelGuard` RAII + `MemberSessionInvalidationGuard` con reconciliación durable contra SQLite sin falsos bloqueos si hubo rollback. |

---

## 3. Hallazgos de Freeze Guard & Deployment Readiness (Resueltos sin Descongelar `d8b9aaafa6`)

| ID | Sev. | Clasificación | Hallazgo confirmado | Resolución verificada |
|---|---|---|---|---|
| **FG-P0-TLS** | **P0 operativo** | `DOCS_ONLY` + `LAB_ONLY` | APK Mobile `851` embebió la CA efímera de laboratorio (`CN=MichiR1732LabCA`, PEM `3d2d904b...`, DER `4bfa2cca...`, válida 7 días), criptográficamente distinta de la CA física real de ZimaOS (`CN=Michi Lab Root CA`, PEM `43f51795...`, DER `3d595303...`, verificada en vivo contra `https://192.168.31.69:19443`). `$HOME/MICHI-R172-TLS/ca.crt` **nunca fue sobrescrita**. | Entregado manifiesto `docs/interop/R1732_ZIMAOS_TLS_TRUST_HANDOFF.json` (verificación en vivo solo lectura, 0 secretos), blindado el arnés con `ca_scope: EPHEMERAL_LAB_ONLY_NOT_FOR_ZIMAOS` + referencia explícita a la CA física, e instruido construir un APK debug ZimaOS dedicado con la CA `43f51795...`. |
| **FG-P1-SQLITE** | **P1** | `TEST_ONLY` + `DOCS_ONLY` | Discrepancia redaccional entre `SQLITE_WRITE_MAX_BUDGET_MS = 5_000` y `busy_timeout = 30 s`. | Verificado empíricamente contra la imagen congelada (`scripts/r1732_sqlite_budget_verifier.py`) y `michi-db` sin modificar: `5000 ms` es presupuesto para iniciar reintentos entre intentos, no deadline total; bloqueo de `31.5 s` falla determinísticamente a `30,028.0 ms` con `503 REVOCATION_STORE_UNAVAILABLE` + `Retry-After: 1` (0 tormenta de reintentos, 0 escrituras parciales, recuperación en `3.7 ms`). Freeze `d8b9aaafa6` preservado. |
| **FG-P1-LAB** | **P1** | `LAB_ONLY` | Faltaban facilidades externas reproducibles para que OpenCode ejecutara AirCat adversarial (cancel/TCP-drop/mid-stream revoke), Control dual-output + `playback/handoff` y SSE TCP-drop/restart. | Arnés actualizado a `r1.7.3.2-freeze-guard-v2` (`b8d74848...`) con doble `receiver_sim.py` (`standard`+`hifi`), proxy TCP transparente passthrough TLS (`:19744`) + API local de control de laboratorio (`:19689`), verificado 100 % contra la imagen congelada `d8b9aaafa6`. |
| **FG-P2-SAN** | **P2** | `DEPLOYMENT_ONLY` / `DOCS_ONLY` | El procedimiento documentado de rollback Case B (`--mode full-with-config`) indicaba `--https-host 127.0.0.1`, que fallaría validación SAN frente al certificado físico cuyo SAN es únicamente `IP Address:192.168.31.69`. | Corregido en `R1732_MICRO_SERVER_ZIMAOS_DEPLOYMENT.md`: mantener `--https-host 192.168.31.69` con aislamiento LAN por firewall host durante recuperación y documentado el significado exacto de `<STAMP>`. |
