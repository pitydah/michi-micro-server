# Michi Micro Server — R1.7.3.2 Concurrency, Home TOCTOU & Rollback Security Report

- **Objetivo (Fases C, D y E):** Cerrar todas las ventanas TOCTOU entre SQLite (`home_members`/`home_revocations`), verificación Ed25519, revocación/re-enrolación/cancelación concurrente, lock envenenado y publicación en RAM de sesiones Home (`michi_home_*`), y declarar con precisión el límite estructural ante restauración externa de `/config`.
- **Commits de cierre:** `64d831a1425ae7dfeb70c2094a0172502c9984f9` + **`cb10dc36c67da7e3058f7a5b623facec877bb714`**.

---

## 1. Vulnerabilidades Cerradas

1. **TOCTOU Revocación / Re-enrolación vs Emisión de Sesión (`64d831a142`):**
   - Protocolo sin locks globales en I/O: generación monotónica por miembro (`member_auth_generation`) + piso de serial en RAM (`member_min_serial`) + revalidación DB pre-publicación + publicación atómica CAS (`try_record_home_session_checked`) + verificación espejo en `lookup_home_session`.
2. **Cast Numérico Inseguro (`64d831a142`):**
   - `u64::try_from(member_rec.serial)` evita wraparound para `u64 > i64::MAX` y falla cerrado (`503 MEMBERSHIP_STORE_CORRUPT`) ante filas corruptas `< 0`.
3. **Lock Envenenado Fail-Closed (`cb10dc36c6`):**
   - `AirCatProducerSecurityState::is_lock_poisoned()` y `is_member_revoked_in_memory()` (`unwrap_or(true)`) garantizan fallo cerrado; `check_home_member_authorization` comprueba `is_lock_poisoned()` antes de consultar SQLite y devuelve `HomeMemberAuthorizationState::Indeterminate` (`503 REVOCATION_STORE_UNAVAILABLE`).
4. **Cancelación de Futuro HTTP entre `COMMIT` y Expiración RAM (`cb10dc36c6`):**
   - `MemberSessionInvalidationGuard` (RAII síncrono, cero locks retenidos a través de `.await`) en `home_enrollment_approve_handler` y `home_members_direct_enroll_handler` garantiza que, si el handler Axum es cancelado justo tras el `COMMIT` SQLite y antes de llegar a `advance_member_serial_and_expire`, `Drop` ejecuta `expire_home_sessions_for_member` de forma inmediata y sin deadlock.
5. **Convergencia de Semántica de Error con Mobile `62a4e6d0` (`cb10dc36c6`):**
   - En `home_auth_session_handler`, cuando `try_record_home_session_checked` retorna `HomeSessionPublishError::StaleGeneration`:
     - Si el miembro fue revocado → `403 MEMBER_REVOKED`.
     - Si `body.membership.serial < member_min_serial` → `403 MEMBERSHIP_STALE` (Mobile `HomeSessionAuthority.kt` borra el certificado local superado y exige nuevo QR).
     - Si `body.membership.serial >= member_min_serial` (bump transitorio de generación sin reemplazo de serial) → **`503 SESSION_STORE_UNAVAILABLE`** (Mobile conserva el certificado vigente y entra en `BACKOFF`/reintento sin destruir la membresía).

---

## 2. Límite Estructural Honesto ante Restauración Externa de Backups (Fase D)

- En un contenedor ZimaOS de volumen único (`/config`), cualquier archivo o base de datos almacenado dentro de `/config` se restaura simultáneamente cuando el operador ejecuta `--mode full-with-config` o restaura externamente el directorio `/config` completo.
- Sin un almacén monotónico externo fuera del volumen (fuera del alcance de ZimaOS single-volume y Michi Link `v1+r1.7.2+ml006-locked`), es **estructuralmente imposible** garantizar persistencia anti-rollback frente a la sobreescritura arbitraria de `/config` por un backup antiguo.
- **Política operativa implementada (`scripts/zimaos_rollback_r1731_docker_run.sh`):**
  1. **`--mode container-only` es el rollback seguro por defecto** siempre que `/config/michi.db` esté íntegro: preserva todas las revocaciones Home, cambios de rol y seriales monotónicos ocurridos tras el upgrade (verificado en contenedor vivo).
  2. **`--mode full-with-config` queda restringido a corrupción confirmada de SQLite**, imprime advertencia explícita de seguridad y obliga a auditar/re-aplicar revocaciones Home inmediatamente tras restaurar.

---

## 3. Matriz de Pruebas Deterministas Ejecutadas (`interop_r1_7_3_2_convergence_tests.rs`, 9/9 PASS)

| # | Escenario | Técnica | Resultado |
|---|---|---|---|
| 1 | Revocación durante autenticación | `tokio::sync::Barrier` + 10 carreras HTTP concurrentes | **PASS** (`Err(Revoked)`, token jamás usable) |
| 2 | Re-enrolación / degradación de roles durante emisión | `Barrier` entre lectura de gen y `advance_member_serial_and_expire` | **PASS** (`403 MEMBERSHIP_STALE`) |
| 3 | Bump transitorio de generación con serial vigente | `expire_home_sessions_for_member` concurrente sin subir serial | **PASS** (`503 SESSION_STORE_UNAVAILABLE`, preserva cert Mobile) |
| 4 | Cancelación de futuro HTTP tras `COMMIT` SQLite | `MemberSessionInvalidationGuard` drop sin disarm | **PASS** (expira sesiones RAM síncronamente) |
| 5 | Dos aprobaciones concurrentes del mismo `request_id` | `tokio::join!` + `Barrier` (`BEGIN IMMEDIATE`) | **PASS** (1× `200 OK`, 1× `409 CONFLICT`) |
| 6 | Dos emisiones simultáneas de sesión | `tokio::join!` + `Barrier` (R15-09) | **PASS** (exactamente 1 sesión activa) |
| 7 | Serial anterior / duplicado / superior / `> i64::MAX` / corrupto `< 0` | Casos límite directos sobre SQLite y RAM | **PASS** (`403` / `200` / `200` / `200` / `503 MEMBERSHIP_STORE_CORRUPT`) |
| 8 | Registro `home_members` inexistente (`None`) y DB cerrada | Modelo Root Authority + `state.db.close().await` | **PASS** (`200 OK` / `503 *_STORE_UNAVAILABLE`) |
| 9 | Reinicio durante transición + rollback seguro `--mode container-only` | Nuevo `AppState` + prueba real Docker con SQLite vivo | **PASS** (`403 MEMBERSHIP_STALE` / `403 MEMBER_REVOKED`) |
