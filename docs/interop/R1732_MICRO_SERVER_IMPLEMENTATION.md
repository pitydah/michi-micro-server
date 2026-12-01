# Michi Micro Server — R1.7.3.2 Final Convergence Implementation Summary

- **Rama:** `fix/r173-pairing-recovery`
- **Baseline de partida:** `6b2dc75e02dc1889c8b9a7e24f9557ddef7f4920`
- **Alcance estricto:** Exclusivamente interoperabilidad, concurrencia, seguridad TLS/WSS/SSE y convergencia contractual (cero cambios estéticos WebUI/CSS/HTML/Quiet Hi-Fi).

---

## 1. Cambios Implementados por Archivo

1. **[crates/michi-api/static/app.js](../../crates/michi-api/static/app.js)** *(Fase B — funcional mínimo, cero cambios visuales)*
   - Reemplazado `_livePairingRefreshTimer` único por `createLiveRefreshCoordinator(handlers, options)` con acumulación de categorías pendientes (`pairing`, `home_enrollment`, `all`), coalescencia de repetidos, control `inFlight`/`dirty` y manejo de errores sin bloqueo.
   - Corregidos nombres de funciones muertas hacia los loaders reales: `loadPairingSessions`, `loadEcosystemDevices`, `refreshHomeEnrollmentRequests`, `refreshHomeRoster`, `loadHomeTrustInfo`.
   - Añadido fencing por secuencia monotónica (`_pairingSessionsReqSeq`, `_homeEnrollmentsReqSeq`) en `loadPairingSessions()` y `refreshHomeEnrollmentRequests()` para descartar respuestas fuera de orden (tanto `try` como `catch`).

2. **[crates/michi-api/src/aircat_producer_security.rs](../../crates/michi-api/src/aircat_producer_security.rs)** *(Fase C — Home TOCTOU & anti-rollback)*
   - Reemplazado mapa `(String, i64)` de `home_sessions` por `HomeSessionRecord { client_michi_id, expires_at_ms, membership_serial, auth_generation }`.
   - Añadidos `member_auth_generation` y `member_min_serial` por miembro en `Inner`.
   - Implementados `member_auth_generation`, `member_min_serial`, `advance_member_serial_and_expire` y `try_record_home_session_checked` (`HomeSessionPublishError::{Revoked, StaleGeneration, StaleSerial, LockPoisoned}`).
   - Endurecidos `revoke_member`, `expire_home_sessions_for_member`, `lookup_home_session` y `has_active_home_session` para comprobar generación, serial y revocación atómicamente bajo el lock en RAM (nanosegundos, cero I/O bajo lock).

3. **[crates/michi-api/src/routes/v1/aircat.rs](../../crates/michi-api/src/routes/v1/aircat.rs)** *(Fase C)*
   - Extraído `validate_persisted_member_anti_rollback` con conversión segura `u64::try_from(member_rec.serial)` (`503 MEMBERSHIP_STORE_CORRUPT` si `< 0`, `403 MEMBER_REVOKED`, `403 MEMBERSHIP_STALE`) y preservando aceptación de certificados válidos firmados por la Home Root Authority cuando no existe fila persistida (`None`).
   - En `home_auth_session_handler`: captura de `observed_generation` antes de leer SQLite, revalidación de `home_revocations` y `home_members` inmediatamente antes de publicar, y publicación atómica vía `try_record_home_session_checked`.
   - En `home_enrollment_approve_handler` y `home_members_direct_enroll_handler`: uso de `advance_member_serial_and_expire(&membership.device_michi_id, membership.serial)`.

4. **[crates/michi-api/src/routes/v1/receivers.rs](../../crates/michi-api/src/routes/v1/receivers.rs)** *(Fase C)*
   - En `home_revoke_handler`: llamada inmediata a `state.aircat_security.revoke_member(&body.device_michi_id)` apenas persiste `revoke_device`, antes de las actualizaciones SQLite secundarias, con logging explícito ante cualquier error de SQLite.

5. **[crates/michi-api/src/routes/v1/events.rs](../../crates/michi-api/src/routes/v1/events.rs)** y **[crates/michi-api/src/ws.rs](../../crates/michi-api/src/ws.rs)** *(Fase E — CSWSH, timeout, cap, cleanup)*
   - Implementado `validate_ws_cookie_origin(&headers)` en `/api/v1/events` y `/api/ws` (`403 CSWSH_ORIGIN_MISMATCH` en upgrades cross-origin con cookie; exento para `Authorization: Bearer` y same-origin).
   - Añadido semáforo acotado `MAX_UNAUTH_WS_HANDSHAKES = 32` (`429 WS_UNAUTH_LIMIT`) y timeout de primera trama (`10s`, `AUTH_TIMEOUT`) con liberación inmediata del permiso tras autenticación.
   - Añadido `.abort()` de la tarea hermana al terminar `send_task` o `recv_task` en `tokio::select!`.

6. **[crates/michi-api/Cargo.toml](../../crates/michi-api/Cargo.toml)** y **[crates/michi-api/src/lib.rs](../../crates/michi-api/src/lib.rs)** *(Fase E — TLS saliente con CA privada)*
   - Añadido `webpki-roots = "0.26"` (ya bloqueado en `Cargo.lock`).
   - Implementado `build_outbound_ws_tls_connector(extra_ca_pem_path)` con validación X.509 estricta (`rustls` + `ring`, raíces WebPKI + CA privada PEM opcional vía `MICHI_SYNC_CA_CERT_PATH` / `MICHI_TLS_CA_CERT_PATH`, cero bypass inseguro) y cableado en `start_sync_peers`.

7. **[crates/michi-api/src/routes/v1/pair.rs](../../crates/michi-api/src/routes/v1/pair.rs)** *(Fase F)*
   - Documentado explícitamente en `QrClaimBody` la decisión contractual de ignorar `client_device_id` manteniendo `device_id` estrictamente autoritativo del servidor.

8. **[scripts/zimaos_upgrade_r1731_docker_run.sh](../../scripts/zimaos_upgrade_r1731_docker_run.sh)** *(Fase L — adaptación sin duplicación)*
   - Lectura dinámica de `release_series` desde el manifiesto JSON (compatible con `r1.7.3.1` y `r1.7.3.2`) y verificación post-upgrade de HTTPS SSE autenticado (`GET /api/v1/events/sse` → `200 text/event-stream`).

9. **Suites de pruebas añadidas:**
   - [tests/e2e/test_r1732_live_refresh_debounce.mjs](../../tests/e2e/test_r1732_live_refresh_debounce.mjs) — 10 pruebas deterministas (Node) de Fase B.
   - [crates/michi-api/tests/interop_r1_7_3_2_convergence_tests.rs](../../crates/michi-api/tests/interop_r1_7_3_2_convergence_tests.rs) — 7 pruebas integrales Rust cubriendo Fases C, E, F y H.
   - [docs/interop/patches/r1731_webui_visual_only.patch](patches/r1731_webui_visual_only.patch) — patch trazable no destructivo de separación visual R1.7.3.1.
