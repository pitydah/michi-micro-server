# Michi Micro Server — R1.7.3.2 Final Closure Implementation Summary

- **Rama:** `fix/r173-pairing-recovery` (Draft PR #27 → `refactor/killcritic-interop-r1`)
- **Línea de commits R1.7.3.2:**
  - `64d831a1425ae7dfeb70c2094a0172502c9984f9` — Convergencia inicial R1.7.3.2 (CI Run `46543780800`: **23/23 PASS**, 3 publish skipped).
  - `6c65f7ca92061f7615176e0b687d33bc0f4efdd9` — Evidencia documental intermedia.
  - **`cb10dc36c67da7e3058f7a5b623facec877bb714`** — Cierre definitivo R1.7.3.2 de defectos residuales (9 archivos, `+893 / -142`, **cero cambios estéticos WebUI/CSS/HTML/Quiet Hi-Fi**).
- **Alcance estricto:** Exclusivamente interoperabilidad, concurrencia, seguridad TLS/WSS/SSE, compatibilidad Mobile `62a4e6d0`/`b5c9af5f`, y entrega OCI canónica AMD64.

---

## 1. Cambios Implementados en `64d831a142` (Convergencia Base R1.7.3.2)

1. **[crates/michi-api/static/app.js](../../crates/michi-api/static/app.js):** `createLiveRefreshCoordinator` acumulando categorías (`pairing`, `home_enrollment`, `all`), corrección de loaders reales (`loadPairingSessions`, `loadEcosystemDevices`, `refreshHomeEnrollmentRequests`, `refreshHomeRoster`, `loadHomeTrustInfo`) y fencing por secuencia monotónica (`_pairingSessionsReqSeq`, `_homeEnrollmentsReqSeq`).
2. **[crates/michi-api/src/aircat_producer_security.rs](../../crates/michi-api/src/aircat_producer_security.rs):** `HomeSessionRecord { client_michi_id, expires_at_ms, membership_serial, auth_generation }`, `member_auth_generation`, `member_min_serial`, `advance_member_serial_and_expire` y publicación atómica `try_record_home_session_checked`.
3. **[crates/michi-api/src/routes/v1/aircat.rs](../../crates/michi-api/src/routes/v1/aircat.rs):** `validate_persisted_member_anti_rollback` con `u64::try_from(member_rec.serial)` (`503 MEMBERSHIP_STORE_CORRUPT` si `< 0`), revalidación DB pre-publicación y publicación CAS en RAM.
4. **[crates/michi-api/src/routes/v1/receivers.rs](../../crates/michi-api/src/routes/v1/receivers.rs):** `home_revoke_handler` invoca `revoke_member` inmediatamente tras persistir la revocación.
5. **[crates/michi-api/src/routes/v1/events.rs](../../crates/michi-api/src/routes/v1/events.rs)** y **[crates/michi-api/src/ws.rs](../../crates/michi-api/src/ws.rs):** Validación `Origin` anti-CSWSH, semáforo `MAX_UNAUTH_WS_HANDSHAKES = 32` (`429 WS_UNAUTH_LIMIT`), timeout `10s` (`AUTH_TIMEOUT`) y `.abort()` de tareas hermanas.
6. **[crates/michi-api/Cargo.toml](../../crates/michi-api/Cargo.toml)** y **[crates/michi-api/src/lib.rs](../../crates/michi-api/src/lib.rs):** `build_outbound_ws_tls_connector` con raíces WebPKI + CA privada PEM opcional (`MICHI_SYNC_CA_CERT_PATH` / `MICHI_TLS_CA_CERT_PATH`) con validación X.509 estricta.
7. **[crates/michi-api/src/routes/v1/pair.rs](../../crates/michi-api/src/routes/v1/pair.rs):** Decisión contractual `QrClaimBody` (ignora `client_device_id`, `device_id` autoritativo del servidor).
8. **[scripts/zimaos_upgrade_r1731_docker_run.sh](../../scripts/zimaos_upgrade_r1731_docker_run.sh):** Lectura de `release_series` del manifiesto y verificación HTTPS SSE `200 text/event-stream`.

---

## 2. Cierre Definitivo de Defectos Residuales en `cb10dc36c6` (Fases C–G)

1. **Fase C — Poisoned Lock Fail-Closed + Cancelación RAII en Handlers Home:**
   - **[crates/michi-api/src/aircat_producer_security.rs](../../crates/michi-api/src/aircat_producer_security.rs):** Añadido `is_lock_poisoned()` y endurecido `is_member_revoked_in_memory()` para fallar cerrado (`unwrap_or(true)`) ante mutex envenenado.
   - **[crates/michi-api/src/routes/v1/aircat.rs](../../crates/michi-api/src/routes/v1/aircat.rs):**
     - `check_home_member_authorization` comprueba `is_lock_poisoned()` primero y devuelve `HomeMemberAuthorizationState::Indeterminate` (`503 REVOCATION_STORE_UNAVAILABLE`).
     - Añadido `MemberSessionInvalidationGuard` (RAII síncrono, cero locks a través de `.await`) en `home_enrollment_approve_handler` y `home_members_direct_enroll_handler` para garantizar `expire_home_sessions_for_member` incluso si el futuro HTTP se cancela entre `COMMIT` SQLite y `advance_member_serial_and_expire`.
2. **Fase E — Convergencia de Códigos de Error con Mobile `62a4e6d0` (`HomeSessionAuthority.kt`):**
   - **[crates/michi-api/src/routes/v1/aircat.rs](../../crates/michi-api/src/routes/v1/aircat.rs):** En `home_auth_session_handler`, cuando `try_record_home_session_checked` retorna `HomeSessionPublishError::StaleGeneration`:
     - Devuelve `403 MEMBER_REVOKED` si el miembro está revocado en RAM.
     - Devuelve `403 MEMBERSHIP_STALE` **únicamente** si `body.membership.serial < member_min_serial` (certificado realmente superado; Mobile borra el certificado local y pide nuevo QR).
     - Devuelve **`503 SESSION_STORE_UNAVAILABLE`** si ocurrió un bump transitorio de generación mientras `body.membership.serial >= member_min_serial` (Mobile mantiene el certificado válido y entra en backoff/reintento sin forzar re-enrolación destructiva).
3. **Fase F — Endurecimiento Residual de WebSocket CSWSH, Esquema, Múltiples Headers y Cero Fallback a Cookie:**
   - **[crates/michi-api/src/auth.rs](../../crates/michi-api/src/auth.rs):** Añadidos `has_authorization_header`, `extract_bearer_token_from_headers` y `extract_cookie_token`. `extract_token_from_headers` **nunca** cae a `Cookie: michi_web_session` si existe cualquier header `Authorization` (ni válido ni malformado).
   - **[crates/michi-api/src/routes/v1/events.rs](../../crates/michi-api/src/routes/v1/events.rs)** y **[crates/michi-api/src/ws.rs](../../crates/michi-api/src/ws.rs):**
     - `validate_ws_cookie_origin_strict(headers, is_https, has_verified_bearer)`: exime verificación de `Origin` **únicamente** cuando `has_verified_bearer == true` (nunca con `Authorization: Bearer invalido`), exige coherencia de esquema (`https://` sobre TLS, `http://` sobre HTTP), rechaza múltiples headers `Origin` o `Host`, rechaza `Host` malformado (`@`, `/`, `?`, `#`, `\`, espacios) y soporta IPv4, DNS e IPv6 con corchetes (`[::1]:19443`).
     - Tanto `events_handler` como `ws_handler` rechazan `Authorization` inválido/malformado con `401 INVALID_TOKEN` sin degradar a cookie.
     - En `handle_events_socket`, un único `tokio::time::timeout(ws_first_frame_auth_timeout(), ...)` cubre tanto la recepción de la primera trama como `is_event_token_still_valid()`.
4. **Fase G — Anti-Starvation y Guard Post-Logout en Eventos WebUI (Cero Cambios Visuales):**
   - **[crates/michi-api/static/app.js](../../crates/michi-api/static/app.js):** Añadido `maxWaitMs` (1000 ms por defecto + reloj `now` inyectable) a `createLiveRefreshCoordinator` para evitar inanición bajo ráfagas continuas, más `_authEpoch` incrementado en `teardownProtected()` (logout) y `submitAuth()` (login/cambio de usuario) junto con `_liveRefreshCoordinator.reset()` y revalidación de `reqSeq`, `authEpoch` y `canPerformProtectedAction()` tras cada `await` en `loadPairingSessions()` y `refreshHomeEnrollmentRequests()`.
5. **Fase D — Política Explícita de Rollback Seguro:**
   - **[scripts/zimaos_rollback_r1731_docker_run.sh](../../scripts/zimaos_rollback_r1731_docker_run.sh):** Aviso explícito de seguridad en `--mode full-with-config` advirtiendo la posible reversión de revocaciones Home/roles/seriales y recomendando `--mode container-only` siempre que SQLite esté íntegro.
6. **Pruebas ampliadas:**
   - `crates/michi-api/tests/interop_r1_7_3_2_convergence_tests.rs`: **9/9 PASS** (+2 pruebas integrales para Fases C/E/F: `r1732_fase_c_e_transient_generation_bump_and_raii_cancellation_guard` y `r1732_fase_f_ws_bearer_no_cookie_fallback_scheme_coherence_and_multi_headers`).
   - `tests/e2e/test_r1732_live_refresh_debounce.mjs`: **14/14 PASS** (+4 pruebas deterministas: `maxWaitMs` anti-starvation, guard post-logout contra fuga de PIN, fencing `_authEpoch` en cambio de usuario, reset en logout).
