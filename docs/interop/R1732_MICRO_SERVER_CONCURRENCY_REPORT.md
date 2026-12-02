# Michi Micro Server — R1.7.3.2 Concurrency, SQLite 517 & Linearization Report

- **Commit funcional congelado (`FROZEN_CANDIDATE`):** `d8b9aaafa64b78b347ea49a86d1515c9db75d760`
- **CI remoto verificado:** Run `46766172279` (`23/23 PASS`), recuperando el fallo histórico de SQLite `517` registrado en Run `46703467209` (job `142843084097`, `8/9` convergencia).

---

## 1. Causa Raíz Demostrada de SQLite 517 (`SQLITE_BUSY_SNAPSHOT`)

En WAL mode (`max_connections = 5`, `busy_timeout = 30s`, `synchronous = FULL`), `persist_home_revocation_transaction` ejecutaba:
1. `let mut tx = pool.begin().await?;` (`BEGIN DEFERRED`).
2. `SELECT id, version, signature FROM home_revocations ...` → fija snapshot WAL S1.
3. Concurrentemente, otra conexión (`POST /api/v1/auth/session` vía `touch_home_member_last_seen`, o aprobación/enrolación/outbox) ejecuta `UPDATE home_members SET last_seen_at = ?` y confirma snapshot WAL S2.
4. `persist_home_revocation_transaction` intenta ejecutar `INSERT`/`UPDATE` en `home_revocations` → SQLite detecta intento de ascenso a escritor sobre snapshot obsoleto S1 y aborta **de inmediato** con código extendido **`517` (`SQLITE_BUSY_SNAPSHOT`)** sin esperar `busy_timeout`.

### Evidencia Antes vs Después
- **Antes (B1 determinista, `b1_deterministic_repro_sqlite_517_deferred_snapshot_upgrade`):** Reproducción 100 % determinista en 0.10 s: `sqlite extended code=Some("517"), message=database is locked`.
- **Antes (B2 escritores concurrentes, `b2_persist_home_revocation_under_concurrent_writers` pre-fix):** **31/40 revocaciones fallaron** en 0.07 s con `(code: 517) database is locked`.
- **Después (`d8b9aaafa6`):**
  - `b2_persist_home_revocation_under_concurrent_writers`: **40/40 PASS** (0 fallos).
  - `sqlite_517_revocation_concurrency_tests`: **7/7 PASS** en 0.32 s.
  - `interop_r1_7_3_2_convergence_tests`: **11/11 PASS** en 3 corridas paralelas consecutivas (`5.52s`, `5.68s`, `6.06s`) + 1 corrida serial diagnóstica (`--test-threads=1`, `26.88s`) + CI GitHub Actions Run `46766172279` (`PASS`).

---

## 2. Corrección Estructural Implementada

1. **Transacciones SQLx gestionadas con `BEGIN IMMEDIATE`:** `pool.begin_with("BEGIN IMMEDIATE").await` adquiere el lock `RESERVED` antes de cualquier `SELECT` (honrando `busy_timeout` y evitando `SQLITE_BUSY_SNAPSHOT`) y garantiza rollback automático si Tokio cancela el futuro HTTP. Aplicado en: `persist_home_revocation_transaction`, `persist_or_issue_home_revocation_transaction`, `create_home_enrollment_request_db`, `approve_home_enrollment_atomic_db`, `direct_enroll_home_member_atomic_db`, `persist_paired_receiver_transaction` y `upsert_env_admin`.
2. **Reintentos acotados y clasificados:** Solo sobre códigos transitorios (`5`, `261`, `517`, `773`, `6`, `262`, `PoolTimedOut`), siempre reintentando la transacción completa con snapshot nuevo, máximo `8` intentos / presupuesto `5000 ms`, backoff exponencial (`10ms..500ms`) + jitter, cero locks RAM retenidos durante esperas. Nunca reintenta `DbError::InvalidData`, errores de integridad o corrupción.
3. **Unidad atómica de revocación (sin nuevas migraciones):** `home_revocations` + `home_members.revoked = 1` + rechazo de `home_enrollment_requests` (`status = 'rejected'`) + `revocation_outbox` confirmados en una sola transacción `BEGIN IMMEDIATE`.
4. **Idempotencia, no-equivocación y preservación ACK:**
   - `version < existing.version` → `Err(DbError::InvalidData)`.
   - `version == existing.version` con firma y payload idénticos → idempotente `Ok(())`, preservando `status = 'acknowledged'` y `acknowledged_at` en `revocation_outbox`.
   - `version == existing.version` con firma o payload distintos → `Err(DbError::InvalidData)` (cero sobrescritura).
   - `version > existing.version` → actualización monotónica + re-encolado de `revocation_outbox`.
   - En `revoke_device` administrativo (`persist_or_issue_home_revocation_transaction`): preserva `version = 1` canónico de Michi Link v1 en duplicados, garantizando que `load_persisted_revocations()` siempre verifique con `TrustState::Ready` tras reinicio.

---

## 3. Linearización, Cancelación Segura y Fail-Closed (Fase D)

1. **Punto de linearización de revocación:**
   - *(1) Solicitada* (`home_revoke_handler` arma `HomeRevocationCancelGuard`) → *(2) En ejecución* (`BEGIN IMMEDIATE` en SQLite) → *(3) Persistida* (`tx.commit()` atómico en las 4 tablas) → *(4) Aplicada a autoridad RAM* (`aircat_security.revoke_member` + `token_store.revoke_all_by_device`, desarmando el guard) → *(5) Confirmada al administrador* (`200 OK`).
   - Toda operación nueva posterior al commit/aplicación RAM es rechazada; las sesiones SSE/WSS/AirCat activas se cortan conforme al contrato.
2. **Cancelación con commit incierto (D2 & D3):**
   - `HomeRevocationCancelGuard`: si el futuro HTTP se cancela antes de desarmar, `Drop` ejecuta síncronamente `expire_home_sessions_for_member` y lanza una reconciliación no bloqueante contra `is_home_device_revoked_db` (si SQLite confirmó, aplica `revoke_member` + purga tokens; si SQLite hizo rollback, no bloquea falsamente a un miembro no revocado).
   - `MemberSessionInvalidationGuard`: armada incluso desde dentro de la closure `sign_membership` antes del `COMMIT`; en `Drop` expira sesiones RAM síncronamente y reconcilia el piso de serial `member_min_serial` desde `get_home_member_by_id` en SQLite (sin elevar falsamente el piso si hubo rollback).
3. **Indisponibilidad fail-closed (C5 & D4):** SQLite cerrado o lock agotado devuelve `503 REVOCATION_STORE_UNAVAILABLE` con header `Retry-After: 1` (nunca `400`, nunca falso `200`), manteniendo compatibilidad con el backoff no destructivo de Mobile (`HomeSessionAuthority.kt`).

---

## 4. Campaña Stress Controlada (Fase E2)

- **Escenario:** `r1732_stability_lock_e2_controlled_revocation_auth_stress_120_iterations` sobre SQLite WAL real en archivo temporal, combinando autenticación Home, revocación, revocación duplicada y escritores `touch_home_member_last_seen`.
- **Niveles y semillas reproducibles:** `40 × c=2` (`0x000A_11CE_0001`), `40 × c=4` (`0x000B_0B00_0002`), `40 × c=8` (`0x000C_0FFE_0003`) = **120 iteraciones por corrida** (`480` iteraciones acumuladas en 4 corridas completas: 3 paralelas + 1 serial).
- **Métricas observadas (Run 1 paralelo):** `iterations=120`, `passes=120`, `failures=0`, `exhausted=0`, `sqlite_retries=0`, `p50=10 ms`, `p95=22 ms`, `max=43 ms`.
- **Nota honesta (§8 E2):** 120 iteraciones sin fallos no constituyen demostración matemática de imposibilidad; la garantía proviene de combinar eliminación estructural del ascenso de snapshot diferido (`BEGIN IMMEDIATE`), reintento acotado verificado con bloqueo externo real (`e1_transient_sqlite_busy_retry_and_closed_pool_classification`, `retries_delta >= 1`), pruebas deterministas con barreras y la campaña estadística.
