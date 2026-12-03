# Michi Micro Server — R1.7.3.2 Concurrency, SQLite 517 & Temporal Budget Report

- **Commit funcional congelado (`FROZEN_CANDIDATE`, preservado):** `d8b9aaafa64b78b347ea49a86d1515c9db75d760`
- **CI remoto verificado:** Run `46766172279` (`23/23 PASS`), recuperando el fallo histórico de SQLite `517` registrado en Run `46703467209` (job `142843084097`, `8/9` convergencia).
- **Verificador de contención prolongada (`LAB_ONLY` / `TEST_ONLY`):** `scripts/r1732_sqlite_budget_verifier.py` (`lab_harness_sha: b8d74848bd06710829601c83d072ffe274143a2d`).

---

## 1. Causa Raíz Demostrada de SQLite 517 (`SQLITE_BUSY_SNAPSHOT`)

En WAL mode (`max_connections = 5`, `busy_timeout = 30s`, `synchronous = FULL`), `persist_home_revocation_transaction` ejecutaba `pool.begin()` (`BEGIN DEFERRED`) + `SELECT` (fijando snapshot WAL S1) antes de `INSERT`/`UPDATE`, mientras `POST /api/v1/auth/session` ejecutaba concurrentemente `touch_home_member_last_seen` (`UPDATE home_members SET last_seen_at = ?`). Al intentar ascender a escritor sobre un snapshot obsoleto, SQLite abortaba de inmediato con código extendido **`517` (`SQLITE_BUSY_SNAPSHOT`)** sin esperar `busy_timeout`.

- **Antes (B1 determinista):** `sqlite extended code=Some("517"), message=database is locked` en `0.10 s`.
- **Antes (B2 pre-fix):** **31/40 revocaciones fallaron** en `0.07 s` con `(code: 517) database is locked`.
- **Después (`d8b9aaafa6`):** `b2` **40/40 PASS**, `sqlite_517_revocation_concurrency_tests` **7/7 PASS** (`0.32–0.35 s`), `interop_r1_7_3_2_convergence_tests` **11/11 PASS** (múltiples corridas paralelas + serial + CI `46766172279`).

---

## 2. Corrección Estructural y Linearización (Preservada en `d8b9aaafa6`)

1. **Transacciones SQLx gestionadas con `BEGIN IMMEDIATE`:** `pool.begin_with("BEGIN IMMEDIATE").await` adquiere el lock `RESERVED` antes de cualquier `SELECT` (honrando `busy_timeout` y eliminando `SQLITE_BUSY_SNAPSHOT`) con rollback automático ante error o cancelación Tokio.
2. **Unidad atómica de revocación en 4 tablas (sin migraciones):** `home_revocations` + `home_members.revoked = 1` + rechazo de `home_enrollment_requests` + `revocation_outbox` en una sola transacción `BEGIN IMMEDIATE`.
3. **Idempotencia, no-equivocación y preservación ACK:** rechaza downgrade (`version < existing`) y equivocación en misma versión (`DbError::InvalidData`), preserva `acknowledged` en duplicados y mantiene `version = 1` canónico en `persist_or_issue_home_revocation_transaction` para `verify_revocation` tras reinicio (`TrustState::Ready`).
4. **Cancelación segura y linearización:** `HomeRevocationCancelGuard` RAII (`receivers.rs`) y `MemberSessionInvalidationGuard` (`aircat.rs`) expiran sesiones RAM síncronamente y reconcilian contra SQLite en `Drop` (cero pérdida de revocación confirmada, cero falso blacklist si hubo rollback).
5. **Indisponibilidad fail-closed:** `RevokeDeviceError::TransientStorage` / `NotConfigured` → **`503 REVOCATION_STORE_UNAVAILABLE`** con header **`Retry-After: 1`** (nunca `400 REVOCATION_FAILED`, nunca falso `200`).

---

## 3. Auditoría Semántica y Verificación Empírica del Presupuesto Temporal SQLite (Freeze Guard — Fase B)

### 3.1 Semántica Real de las Constantes y Timeouts

En `crates/michi-db/src/lib.rs` (`d8b9aaafa6`):
- `SQLITE_WRITE_MAX_ATTEMPTS = 8` y `SQLITE_WRITE_MAX_BUDGET_MS = 5_000` se evalúan en `should_retry_sqlite_attempt(&err, attempt, started)` **entre intentos** (`if elapsed_ms >= 5_000 { return None; }`).
- **Garantía real:** `5_000 ms` es el **presupuesto para iniciar nuevos reintentos de aplicación** tras errores transitorios rápidos (`SQLITE_BUSY_SNAPSHOT`, `SQLITE_LOCKED`, o pools con `busy_timeout` corto). **NO** es un deadline absoluto de pared de 5 segundos para una operación individual.
- **Timeouts efectivos del pool de producción (`init_pool`):**
  - `SqliteConnectOptions::busy_timeout`: **`30 s`** por conexión.
  - `SqlitePoolOptions::acquire_timeout` (default SQLx `0.8.6`): **`30 s`**, `max_connections = 5`.
- **Acotamiento efectivo (sin tormentas de reintentos):** Si un único intento espera `30 s` en `busy_timeout` (o en `acquire_timeout`) y falla con `SQLITE_BUSY (5)` o `PoolTimedOut`, `should_retry_sqlite_attempt` detecta inmediatamente `elapsed_ms (~30_000) >= 5_000` y ejecuta **0 reintentos adicionales** (jamás bucla `8 × 30 s = 240 s`). La cota teórica peor caso (pool saturado `~30 s` + lock WAL `~30 s`) es **`~60 s`**, estrictamente acotada y sin cancelar inseguramente un `COMMIT` con `tokio::time::timeout`.
- **Decisión arquitectónica (Fase B3):** Ningún contrato de Michi Link (`v1+r1.7.2+ml006-locked`) ni de Mobile exige un deadline total de `5 s` en el endpoint administrativo `POST /api/v1/home/revoke`. Por tanto, **se conserva el candidato congelado `d8b9aaafa6`** y se documenta con precisión la garantía real.

### 3.2 Reproducción Determinista en Vivo contra la Imagen Congelada (`michi-micro-server:r1.7.3.2-d8b9aaafa6`)

Ejecutado mediante `python3 scripts/r1732_sqlite_budget_verifier.py --image michi-micro-server:r1.7.3.2-d8b9aaafa6` sobre SQLite WAL real en disco con un escritor externo independiente sosteniendo `BEGIN IMMEDIATE`:

| Escenario (Escritor Externo WAL) | Lock Sostenido | HTTP Status | Latencia HTTP | Header / Código Error | Estado Final SQLite |
|---|---:|---:|---:|---|---|
| **Contención `< 1 s`** (`400 ms`) | `400.2 ms` | **`200`** | **`432.5 ms`** | — | `home_revocations=1`, `revoked=1`, `quick_check=ok` |
| **Contención `< 5 s`** (`2.0 s`) | `2000.2 ms` | **`200`** | **`2035.0 ms`** | — | `home_revocations=1`, `revoked=1`, `quick_check=ok` |
| **Contención `> 5 s`** (`6.0 s`) | `6000.2 ms` | **`200`** | **`6040.2 ms`** | — *(resuelve en intento 1 dentro de `busy_timeout=30s`)* | `home_revocations=1`, `revoked=1`, `quick_check=ok` |
| **Contención `> busy_timeout`** (`31.5 s`) | `31500.2 ms` | **`503`** | **`30028.0 ms`** | **`Retry-After: 1`**, **`REVOCATION_STORE_UNAVAILABLE`** | `home_revocations=0`, `revoked=0` **(0 escrituras parciales, 0 HTTP 400, 0 tormenta de reintentos)** |
| **Recuperación inmediata post-liberación** | `0 ms` | **`200`** | **`3.7 ms`** | — | `home_revocations=1`, `revoked=1`, pool sano |
| **Cancelación HTTP durante espera `BEGIN IMMEDIATE`** | `2500 ms` (socket cortado a `450 ms`) | desconectado | — | rollback limpio | `home_revocations=0`, `revoked=0` **(0 tx huérfanas, 0 parciales)**; revocación posterior **`200`** |
| **Persistencia tras `docker restart`** | — | **`200`** | — | — | `michi_id` preservado, `5/5` revocaciones intactas |

### 3.3 Pruebas de Aceptación SQLx a Nivel de Pool (Fase B4 sobre `michi-db` congelado sin modificar)

Ejecutado mediante sonda aislada Rust/SQLx apuntando al crate `crates/michi-db` intacto de `d8b9aaafa6`:
- **Agotamiento de reintentos (`busy_timeout = 50 ms` vs lock externo):** `PASS` en `1561 ms`, `retries = 7` (8 intentos totales), `is_db_error_transient_storage = true`, `SQLITE_BUSY (5)`.
- **Cancelación de futuro Tokio durante espera `BEGIN IMMEDIATE` + reutilización de conexión:** `PASS`, cancelado a `251 ms`, `0` transacciones huérfanas, `0` escrituras parciales, commit inmediato posterior en `1 ms`.
- **Saturación de pool (`max_connections = 2`, `acquire_timeout = 150 ms`, 2 conexiones retenidas):** `PASS` en `2422 ms`, `retries = 7`, `DbError::Sqlx(PoolTimedOut)` clasificado transitorio (`503`), recuperación limpia al devolver conexiones.
- **Pool cerrado (`pool.close().await`):** `PASS` en `0 ms`, `retries = 0`, `DbError::Sqlx(PoolClosed)` clasificado transitorio (`503`).

---

## 4. Campaña Stress Controlada (Fase E2 — `d8b9aaafa6`)

- **Escenario:** `r1732_stability_lock_e2_controlled_revocation_auth_stress_120_iterations` (`40 × c=2`, `40 × c=4`, `40 × c=8` = **120 iteraciones por corrida**, **480/480** en 4 corridas completas).
- **Métricas observadas:** `passes=120`, `failures=0`, `exhausted=0`, `sqlite_retries=0`, `p50=10 ms`, `p95=22 ms`, `max=43 ms`.
