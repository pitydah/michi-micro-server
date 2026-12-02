# Michi Micro Server — R1.7.3.2 Stability Lock Implementation Summary

- **Rama:** `fix/r173-pairing-recovery` (Draft PR #27 → `refactor/killcritic-interop-r1`)
- **Commit funcional congelado (`FROZEN_CANDIDATE`):** `d8b9aaafa64b78b347ea49a86d1515c9db75d760`
- **Cadena funcional R1.7.3.2:** `64d831a142` (convergencia base) → `cb10dc36c6` (endurecimiento WS/Home/eventos) → **`d8b9aaafa6`** (Stability Lock: cierre SQLite 517, atomicidad/idempotencia revocaciones, guards RAII y arnés reproducible Fases G/H/I).
- **Alcance estricto (§2):** 0 cambios CSS, HTML, JS, branding, iconografía, Quiet Hi-Fi, `r1731_webui_visual_only.patch`, Mobile o Michi Link; 0 migraciones SQLite nuevas.

---

## 1. Archivos Modificados en `d8b9aaafa64b78b347ea49a86d1515c9db75d760`

1. **[crates/michi-db/src/lib.rs](../../crates/michi-db/src/lib.rs):**
   - Clasificación SQLite (`sqlite_extended_error_code`, `is_sqlite_transient_busy_error`, `is_db_error_transient_storage`) y contador de observabilidad `sqlite_write_retry_count()`.
   - Reintento acotado (`SQLITE_WRITE_MAX_ATTEMPTS = 8`, `SQLITE_WRITE_MAX_BUDGET_MS = 5000`, backoff exponencial + jitter) sobre transacciones `pool.begin_with("BEGIN IMMEDIATE")`.
   - `persist_home_revocation_transaction`: atómica sobre las 4 tablas (`home_revocations`, `home_members`, `home_enrollment_requests`, `revocation_outbox`), idempotente con preservación de `status = 'acknowledged'`, rechazo de equivocación misma versión (`DbError::InvalidData`) y actualización monotónica en versiones superiores.
   - `persist_or_issue_home_revocation_transaction`: emisión o reutilización idempotente v1 atómica para `revoke_device` administrativo.
   - `is_home_device_revoked_db`: consulta rápida para reconciliación post-cancelación.
   - Migración de `create_home_enrollment_request_db`, `approve_home_enrollment_atomic_db`, `direct_enroll_home_member_atomic_db`, `persist_paired_receiver_transaction`, `touch_home_member_last_seen` y `upsert_env_admin` a transacciones SQLx gestionadas `BEGIN IMMEDIATE` + reintento transitorio acotado.
2. **[crates/michi-receivers/src/session_manager.rs](../../crates/michi-receivers/src/session_manager.rs)** y **[crates/michi-receivers/src/lib.rs](../../crates/michi-receivers/src/lib.rs):**
   - Tipo estructurado `RevokeDeviceError { NotConfigured, InvalidRequest, Conflict, TransientStorage }`.
   - `revoke_device`: captura authority y targets sin retener locks async durante DB/reintentos, ejecuta `persist_or_issue_home_revocation_transaction` y reconstruye `HomeDeviceRevocationDto` desde el registro persistido.
3. **[crates/michi-api/src/routes/v1/receivers.rs](../../crates/michi-api/src/routes/v1/receivers.rs):**
   - `HomeRevocationCancelGuard` RAII en `home_revoke_handler` (expiración RAM síncrona + reconciliación durable contra SQLite ante cancelación).
   - Mapeo HTTP preciso: `503 REVOCATION_STORE_UNAVAILABLE` + `Retry-After: 1` para `TransientStorage`/`NotConfigured`, `409 REVOCATION_FAILED` para `Conflict`, `400 REVOCATION_FAILED` para `InvalidRequest`.
4. **[crates/michi-api/src/routes/v1/aircat.rs](../../crates/michi-api/src/routes/v1/aircat.rs):**
   - `MemberSessionInvalidationGuard` endurecido con handle compartido armado desde dentro de `sign_membership` antes del `COMMIT` y reconciliación durable del piso de serial `member_min_serial` desde SQLite en `Drop`.
5. **Nuevas pruebas y arnés reproducible de laboratorios:**
   - [crates/michi-db/tests/sqlite_517_revocation_concurrency_tests.rs](../../crates/michi-db/tests/sqlite_517_revocation_concurrency_tests.rs) — 7 pruebas deterministas de reproducción `517`, atomicidad, idempotencia/ACK/equivocación, carrera con aprobación, bloqueo externo + retry y pool cerrado.
   - [crates/michi-api/tests/interop_r1_7_3_2_convergence_tests.rs](../../crates/michi-api/tests/interop_r1_7_3_2_convergence_tests.rs) — 2 nuevas pruebas HTTP (`r1732_stability_lock_e1_http_revocation_matrix_cancel_unavailable_and_restart` y `r1732_stability_lock_e2_controlled_revocation_auth_stress_120_iterations`), elevando la suite a `11/11`.
   - [scripts/r1732_opencode_lab_harness.py](../../scripts/r1732_opencode_lab_harness.py) — arnés reproducible `--mode verify` y `--mode serve` para Fases G (Control con `scripts/receiver_sim.py`), H (AirCat FLAC/MP3 adversarial) e I (SSE/reconexión/rotación/revocación/restart).
