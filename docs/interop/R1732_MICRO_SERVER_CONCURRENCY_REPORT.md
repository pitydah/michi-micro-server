# Michi Micro Server — R1.7.3.2 Concurrency & Home TOCTOU Report

- **Objetivo (Fase C):** Auditar y cerrar cualquier ventana TOCTOU entre lectura SQLite (`home_members`/`home_revocations`), validación criptográfica Ed25519, revocación/re-enrolación concurrente y publicación de sesiones Home (`michi_home_*`) en RAM.

---

## 1. Vulnerabilidades Reales Identificadas en `6b2dc75e`

1. **TOCTOU Revocación vs Emisión de Sesión (elevada a P0):**
   - `home_auth_session_handler` verificaba revocación y `home_members` *antes* de `verify_device_auth_challenge`, y al final llamaba a `record_home_session`, que **no verificaba `inner.revoked_members`**.
   - Una revocación ejecutada entre la consulta SQLite y `record_home_session` dejaba publicada en RAM una sesión recién creada para un miembro ya revocado.
2. **TOCTOU Re-enrolación / Cambio de Roles vs Emisión de Sesión (P1):**
   - Si el administrador aprobaba una re-enrolación (`serial = N+1`, ej. degradando roles) y ejecutaba `expire_home_sessions_for_member` mientras una autenticación con `serial = N` estaba en vuelo, la publicación tardía de `serial = N` sobrevivía en RAM durante 3600 s.
3. **Cast Numérico Inseguro (`body.membership.serial as i64`) (P1):**
   - Un serial `u64 > i64::MAX` envolvía a negativo en la comparación con `member_rec.serial: i64`, y un valor negativo corrupto en SQLite no se rechazaba con fallo cerrado.

---

## 2. Mecanismo de Cierre Implementado (Cero Locks Globales en I/O, Cero Deadlocks)

Se implementó un protocolo de **generación de autorización monotónica por miembro + piso de serial en RAM + revalidación DB pre-publicación**:

1. **Captura inicial (sin lock en I/O):** Al inicio de `home_auth_session_handler`, se lee `observed_generation = state.aircat_security.member_auth_generation(&client_michi_id)`.
2. **Validación segura de serial:** `u64::try_from(member_rec.serial)` rechaza filas corruptas (`< 0`) con `503 MEMBERSHIP_STORE_CORRUPT` y seriales inferiores con `403 MEMBERSHIP_STALE`. Si no existe fila en `home_members` (`None`), se respeta el modelo criptográfico canónico de Michi Home (membresía firmada por Root Authority válida salvo revocación).
3. **Revalidación pre-publicación:** Inmediatamente tras verificar la firma Ed25519 del challenge y antes de insertar la sesión, se re-verifican `check_home_member_authorization` y `validate_persisted_member_anti_rollback`.
4. **Publicación atómica CAS en RAM (`try_record_home_session_checked`):** Bajo el mutex interno de `AirCatProducerSecurityState` (puro RAM, nanosegundos):
   - Rechaza `Revoked` si `revoked_members` contiene al miembro.
   - Rechaza `StaleGeneration` si `member_auth_generation != observed_generation` (hubo revocación, re-enrolación o expiración concurrente).
   - Rechaza `StaleSerial` si `membership_serial < member_min_serial`.
   - Eleva monotónicamente `member_min_serial = max(floor, membership_serial)` y aplica rotación single-session (R15-09).
5. **Invalidación coordinada en escritores:**
   - `home_revoke_handler`: invoca `revoke_member` inmediatamente tras persistir la revocación (bloqueando RAM + subiendo generación + purgando sesiones y snapshots).
   - `home_enrollment_approve_handler` y `home_members_direct_enroll_handler`: invocan `advance_member_serial_and_expire(device_michi_id, serial)` tras `COMMIT` SQLite.
6. **Doble defensa en lectura (`lookup_home_session`):** Verifica `!revoked_members`, `rec.auth_generation == current_gen` y `rec.membership_serial >= member_min_serial`.

---

## 3. Matriz de Pruebas Deterministas Ejecutadas (`interop_r1_7_3_2_convergence_tests.rs`)

| # | Escenario exigido (§8) | Técnica de prueba | Resultado |
|---|---|---|---|
| 1 | Revocación durante autenticación | `tokio::sync::Barrier` en `AirCatProducerSecurityState` + 10 carreras HTTP concurrentes `auth/session` vs `home/revoke` | **PASS** (`Err(Revoked)` / token nunca usable) |
| 2 | Re-enrollment durante autenticación | `tokio::sync::Barrier` entre lectura de gen y `advance_member_serial_and_expire` | **PASS** (`Err(StaleGeneration)` y `Err(StaleSerial)`) |
| 3 | Cambio de roles durante emisión | Re-enrolación con roles reducidos + barrera + rechazo de certificado v1 | **PASS** (`403 MEMBERSHIP_STALE`) |
| 4 | Dos aprobaciones concurrentes | `tokio::join!` + `Barrier` sobre mismo `request_id` (`BEGIN IMMEDIATE`) | **PASS** (1× `200 OK`, 1× `409 CONFLICT`) |
| 5 | Dos emisiones simultáneas de sesión | `tokio::join!` + `Barrier` con 2 challenges válidos | **PASS** (R15-09: exactamente 1 sesión activa) |
| 6 | Serial anterior (`< persisted`) | Certificado v1 tras aprobar v2 | **PASS** (`403 MEMBERSHIP_STALE`) |
| 7 | Serial duplicado (`== persisted`) | Re-autenticación con certificado v2 vigente | **PASS** (`200 OK`) |
| 8 | Serial inesperadamente superior (`> persisted`) | Certificado válido firmado por Root Authority con `serial = v2 + 50` | **PASS** (`200 OK` y eleva piso RAM a `v2 + 50`) |
| 9 | Conversión segura de tipos numéricos | `serial = (i64::MAX as u64) + 7` (sin wraparound) y DB corrupta `serial = -5` | **PASS** (`200 OK` / `503 MEMBERSHIP_STORE_CORRUPT`) |
| 10 | Registro persistente inexistente (`None`) | Certificado Root-firmado sin fila en `home_members` | **PASS** (`200 OK` según modelo criptográfico canónico) |
| 11 | Base de datos temporalmente inaccesible | `state.db.close().await` antes de `POST /api/v1/auth/session` | **PASS** (`503 REVOCATION_STORE_UNAVAILABLE` / `MEMBERSHIP_STORE_UNAVAILABLE`) |
| 12 | Reinicio durante transición | Nuevo `AppState` sobre el mismo SQLite tras re-enrolación | **PASS** (v1 sigue rechazado `403 MEMBERSHIP_STALE`) |
| 13 | Restauración de estado obsoleto | Intento de volver a `v2` cuando RAM observó `v2 + 50` (en proceso bloqueado; post-reinicio la fuente autoritativa es el SQLite restaurado) | **PASS** (bloqueo en proceso verificado; límite post-backup documentado) |
