# Michi Micro Server — R1.7.3.2 Stability Lock Audit

- **Fecha:** 2026-12-01 / 2026-12-02 UTC
- **Repositorio:** `pitydah/michi-micro-server`
- **Rama:** `fix/r173-pairing-recovery` (Draft PR #27 → `refactor/killcritic-interop-r1`)
- **Candidato funcional congelado (`FROZEN_CANDIDATE`):** `d8b9aaafa64b78b347ea49a86d1515c9db75d760`
- **Historial de CI preservado (sin borrar fallos):**
  - Run `46543780800` (sobre `6c65f7ca` / código `64d831a142`): **23/23 PASS** (3 publish skipped).
  - Run `46703467209` (sobre `598f61a8` / código `cb10dc36c6`, job `ci-rust` `142843084097`): **FAIL** — `8/9` en `interop_r1_7_3_2_convergence_tests` por `SQLite error: 517 database is locked` (`SQLITE_BUSY_SNAPSHOT`) en `r1732_fase_c_concurrent_http_races_approvals_sessions_revocation_and_roles` línea 758 (HTTP `400 REVOCATION_FAILED`); `ci-release-gate` FAIL; 21 jobs dependientes skipped.
  - **Run `46766172279` (sobre `d8b9aaafa64b78b347ea49a86d1515c9db75d760`): `23/23 PASS`** (0 fallos, 3 publish skipped; `ci-rust`, `ci-docker-amd64`, `ci-arm64-qemu`, `ci-release-gate` todos en verde).
- **Referencias externas (estrictamente solo lectura, sin modificar):**
  - `pitydah/michi-music-mobile`: HEAD `9aefe0371ff5b23ad5d0f82ee0b869879f0321cb`, código funcional `a3bced8a02d5fbf587665e6b89e10339e776ca69` (CI código `46746783142` 9/9 PASS, CI docs `46757233378` 9/9 PASS; APK `versionCode 843` SHA-256 `5ff682d3b0160b3ee4aa35ac510f4532a0e9f6b2c04d28eb7d40188e757d41a1`).
  - `pitydah/michi-link`: `c21692c8a47e6d141df8d3a26fed619a1cc531ff` (`v1+r1.7.2+ml006-locked`).

---

## 1. Skills y Metodologías Aplicadas (§3)

| Disciplina | Estado | Aplicación real |
|---|---|---|
| `code-review` | Instalada (`/home/cristian/.gemini/config/plugins/coderabbit/skills/code-review/SKILL.md`) | Revisión de diffs, clasificación de errores HTTP/SQLite y verificación de alcance sin fugas visuales. |
| Systematic Debugging & Root Cause Analysis | Aplicada manualmente | Diagnóstico de `SQLITE_BUSY_SNAPSHOT` (517) en `persist_home_revocation_transaction` (`BEGIN DEFERRED` + `SELECT` → upgrade tras `touch_home_member_last_seen`), más auditoría completa de transacciones `michi-db`. |
| TDD & Concurrency Testing | Aplicada manualmente | Reproducción determinista roja (B1 código `517` + B2 `31/40` fallos con `517`) → corrección estructural → verde (`7/7` DB + `11/11` convergencia × 4 corridas + `120/120` stress). |
| Verification Before Completion & Reliability | Aplicada manualmente | `fmt`, `check`, `clippy -D warnings`, `697/697` workspace Rust, Node `14/14`, WebUI `88/88`, Stream `44/44`, pytest `7/7`, Receiver E2E `24/24`, CI remoto `23/23`, build OCI canónico `linux/amd64` y laboratorios vivos G/H/I/F/O sobre la imagen congelada. |
| Estética WebUI / Quiet Hi-Fi | **EXCLUIDA POR MANDATO (§2)** | Cero cambios CSS/HTML/JS/branding/favicon; `docs/interop/patches/r1731_webui_visual_only.patch` preservado intacto. |

---

## 2. Hallazgos Confirmados y Cerrados en Stability Lock (`d8b9aaafa6`)

| ID | Sev. | Fase | Causa raíz confirmada | Cierre implementado |
|---|---|---|---|---|
| **SL-P0-01** | **P0** | B / C1 | `persist_home_revocation_transaction` abría `pool.begin()` (`BEGIN DEFERRED`), ejecutaba `SELECT` (fijando snapshot WAL S1) e intentaba ascender a escritura tras un `UPDATE home_members SET last_seen_at = ?` concurrente de `home_auth_session_handler` (`touch_home_member_last_seen`), disparando `SQLITE_BUSY_SNAPSHOT` (517) sin esperar `busy_timeout`. | Migrado a `pool.begin_with("BEGIN IMMEDIATE")` (transacción gestionada por SQLx con rollback automático en error/cancelación) + igual migración en `create_home_enrollment_request_db`, `approve_home_enrollment_atomic_db`, `direct_enroll_home_member_atomic_db`, `persist_paired_receiver_transaction` y `upsert_env_admin`. |
| **SL-P0-02** | **P0** | C2 | Sin reintento acotado y clasificado ante contención transitoria `SQLITE_BUSY`/`SQLITE_BUSY_SNAPSHOT`. | Reintento sobre la transacción completa con snapshot nuevo (`MAX_ATTEMPTS = 8`, presupuesto `5000 ms`, backoff exponencial + jitter, cero locks RAM durante espera, contador `sqlite_write_retry_count()`). Nunca reintenta `InvalidData`/integridad/corrupción. |
| **SL-P0-03** | **P0** | C3 | `home_revoke_handler` escribía `home_members.revoked = 1` y rechazaba `home_enrollment_requests` fuera de la transacción de `home_revocations`. | Las 4 tablas (`home_revocations`, `home_members`, `home_enrollment_requests`, `revocation_outbox`) se actualizan en una única transacción atómica `BEGIN IMMEDIATE` sin nuevas migraciones. |
| **SL-P0-04** | **P0** | C4 | `persist_home_revocation_transaction` permitía sobrescribir la misma versión con payload/firma distintos y el `ON CONFLICT` de `revocation_outbox` reseteaba `status = 'acknowledged'` a `'pending'` en duplicados idempotentes; además llamadas administrativas repetidas podían chocar al re-firmar con distinto timestamp. | Equivocación misma versión rechazada (`DbError::InvalidData`), duplicado idéntico preserva `acknowledged` en outbox, y `persist_or_issue_home_revocation_transaction` hace idempotente la revocación administrativa v1 preservando `version = 1` para `verify_revocation` tras reinicio (`TrustState::Ready`). |
| **SL-P0-05** | **P0** | C5 | `home_revoke_handler` mapeaba errores de contención/indisponibilidad DB a HTTP `400 REVOCATION_FAILED`. | Enum tipado `RevokeDeviceError`: indisponibilidad/contención → **`503 REVOCATION_STORE_UNAVAILABLE`** con header **`Retry-After: 1`**; conflicto → `409 REVOCATION_FAILED`; entrada inválida → `400 REVOCATION_FAILED`. |
| **SL-P1-06** | **P1** | D2 / D3 | Cancelación de futuro HTTP entre `COMMIT` SQLite e invalidación RAM en `home_revoke_handler` y actualización del piso de serial en `MemberSessionInvalidationGuard`. | `HomeRevocationCancelGuard` RAII en `home_revoke_handler` (expiración síncrona + reconciliación durable contra `is_home_device_revoked_db`) y `MemberSessionInvalidationGuard` en `aircat.rs` con reconciliación durable de `member_min_serial` desde SQLite sin falsos bloqueos si hubo rollback. |
| **SL-P1-07** | **P1** | G / H / I | El laboratorio anterior devolvía `409 NO_OUTPUT_SELECTED` en Control y carecía de arnés reproducible para Control, AirCat adversarial y SSE. | Creado `scripts/r1732_opencode_lab_harness.py` (`--mode verify` y `--mode serve`) con `scripts/receiver_sim.py` + pipeline real `michi-playback`, FLAC 3.40 MiB + MP3 1.00 MiB y suite SSE completa, verificado 100 % contra la imagen congelada `d8b9aaafa6`. |
