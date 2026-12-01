# Michi Micro Server — R1.7.3.2 Final Closure Test & Regression Report

- **Commit de código probado:** `cb10dc36c67da7e3058f7a5b623facec877bb714`
- **Rama:** `fix/r173-pairing-recovery`
- **Política de conteo:** Cada suite se reporta por separado con su denominador explícito, sin sumar pruebas superpuestas, sin inflar cifras y sin contabilizar `NOT_RUN` como `PASS`.

---

## 1. Resumen de Suites Ejecutadas Localmente y Comparación

| Suite / Gate | Comando | Baseline R1.7.3.2 inicial (`64d831a142`) | Resultado R1.7.3.2 Final (`cb10dc36c6`) | Estado |
|---|---|---:|---:|---|
| Formato Rust | `cargo fmt --all -- --check` | PASS | PASS | **PASS** |
| Lint Rust | `cargo clippy --workspace --all-targets -- -D warnings` | PASS (0 warnings) | PASS (0 warnings) | **PASS** |
| Sintaxis scripts ZimaOS | `sh -n scripts/zimaos_upgrade_r1731_docker_run.sh scripts/zimaos_rollback_r1731_docker_run.sh` | PASS | PASS | **PASS** |
| Workspace Rust completo | `cargo test --workspace --no-fail-fast` | `686 passed, 0 failed, 24 ignored` | **`688 passed, 0 failed, 24 ignored`** | **PASS** |
| — Convergencia R1.7.3.2 | `cargo test -p michi-api --test interop_r1_7_3_2_convergence_tests` | 7/7 PASS | **9/9 PASS** | **PASS** |
| — Seguridad R1.7.3.1 | `cargo test -p michi-api --test interop_r1_7_3_1_security_tests` | 12/12 PASS | **12/12 PASS** | **PASS** |
| — Pairing recovery R1.7.3 | `cargo test -p michi-api --test interop_r1_7_3_pairing_recovery_tests` | 3/3 PASS | **3/3 PASS** | **PASS** |
| — AirCat | `cargo test -p michi-api --test aircat_tests` | 11/11 PASS | **11/11 PASS** | **PASS** |
| — Descubrimiento R1.6 | `cargo test -p michi-api --test interop_r1_6_discovery_cert_tests` | 5/5 PASS | **5/5 PASS** | **PASS** |
| — API unit/route (`michi-api` lib) | `cargo test -p michi-api --lib` | 177/177 PASS | **177/177 PASS** | **PASS** |
| Debounce / anti-starvation / post-logout WebUI (Node) | `node --test tests/e2e/test_r1732_live_refresh_debounce.mjs` | 10/10 PASS | **14/14 PASS** | **PASS** |
| Contrato acciones WebUI + i18n | `python3 scripts/check_webui_action_contracts.py` | 88/88, 300 rutas, 9/9 | **88/88 acciones, 300 rutas, 9/9 locales** | **PASS** |
| Contrato Stream drift | `python3 scripts/test_stream_contract_drift.py` | 44/44 | **44/44 PASS** | **PASS** |
| Chromium pairing E2E + ZimaOS verifier | `pytest -v tests/e2e/test_r173_pairing_browser_e2e.py tests/e2e/test_zimaos_verifier.py` | 7/7 (1 E2E + 6 verifier) | **7/7 PASS (1 E2E + 6 verifier)** | **PASS** |
| Upgrade Docker + WSS/CSWSH + AirCat FLAC/Range 206 + Queue + Rollback `container-only` | `zimaos_upgrade_r1731_docker_run.sh` + live HTTPS/WSS + `zimaos_rollback_r1731_docker_run.sh --mode container-only` | PASS | **7/7 pasos PASS** | **PASS** |
| Certificación cruzada Mobile real (Gradle JVM contra contenedor `cb10dc36c6`) | `M71LabMicroTest` + `M71HomeLabTest` + `R1732PinLabTest` | 3/3 PASS | **3/3 PASS (`skipped=0`)** | **PASS** |
| Ejecución real del APK (`versionCode 841`) en emulador Android | — | `NOT_RUN` | **`NOT_RUN`** | **`NOT_RUN`** |
| Certificación física ZimaOS (`192.168.31.69`) + Android (`26dfb91d`) | — | `NOT_RUN` | **`NOT_RUN`** | **`NOT_RUN`** |
| CI Remoto GitHub Actions | `fix/r173-pairing-recovery` | Run `46543780800`: **23/23 PASS** (3 publish skipped) | Disparado tras push final de `cb10dc36c6` + docs | **VER REPORTE FINAL** |

---

## 2. Detalle de Pruebas Añadidas en el Cierre Final (`cb10dc36c6`)

1. **`tests/e2e/test_r1732_live_refresh_debounce.mjs` (14/14 PASS):**
   - 10 pruebas base (wiring real sin nombres muertos, coalescencia `pairing`/`home_enrollment`/`all`, reconexión, respuestas fuera de orden, cancelación/dirty, sesión expirada) **+ 4 nuevas pruebas**:
     - `maxWaitMs` anti-starvation bajo ráfagas continuas de eventos.
     - Guard post-logout impidiendo renderizado tardío de PINs en vuelo.
     - Fencing `_authEpoch` ante cambio de usuario/sesión.
     - Reset completo del coordinador en `teardownProtected()` suprimiendo `dirty` pendientes.
2. **`crates/michi-api/tests/interop_r1_7_3_2_convergence_tests.rs` (9/9 PASS):**
   - 7 pruebas base (TOCTOU determinista con barreras, carreras HTTP concurrentes, límites de serial/corrupción/DB cerrada, política CSWSH, TLS/WSS/SSE/CA privada, QR legacy `client_device_id`, AirCat descarga/Range/symlink/TOCTOU) **+ 2 nuevas pruebas**:
     - `r1732_fase_c_e_transient_generation_bump_and_raii_cancellation_guard`: valida `503 SESSION_STORE_UNAVAILABLE` en bump transitorio de generación con serial vigente (preservando el cert en Mobile `62a4e6d0`), `403 MEMBERSHIP_STALE` cuando el serial quedó superado, `403 MEMBER_REVOKED` cuando está revocado, y expiración síncrona en `Drop` del RAII `MemberSessionInvalidationGuard`.
     - `r1732_fase_f_ws_bearer_no_cookie_fallback_scheme_coherence_and_multi_headers`: valida cero fallback Bearer→Cookie (`401 INVALID_TOKEN`), exigencia de Bearer **verificado** para eximir CSWSH, coherencia de esquema `http`/`https`, rechazo de múltiples headers `Origin`/`Host` y `Host` malformado, y soporte IPv6 `[::1]:19443`.
