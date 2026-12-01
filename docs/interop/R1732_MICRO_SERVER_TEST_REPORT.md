# Michi Micro Server — R1.7.3.2 Test & Regression Report

- **Commit de código probado:** `64d831a1425ae7dfeb70c2094a0172502c9984f9`
- **Rama:** `fix/r173-pairing-recovery`
- **Política de conteo (§15):** Cada suite se reporta por separado, sin sumar pruebas superpuestas ni contabilizar `NOT_RUN` como `PASS`.

---

## 1. Resumen de Suites Ejecutadas Localmente y Comparación con Baseline R1.7.3.1

| Suite / Gate | Comando | Baseline R1.7.3.1 (`6b2dc75e`) | Resultado R1.7.3.2 (`64d831a142`) | Estado |
|---|---|---:|---:|---|
| Formato Rust | `cargo fmt --all -- --check` | PASS | PASS | **PASS** |
| Lint Rust | `cargo clippy --workspace --all-targets -- -D warnings` | PASS (0 warnings) | PASS (0 warnings) | **PASS** |
| Sintaxis scripts ZimaOS | `sh -n scripts/zimaos_upgrade_r1731_docker_run.sh` | PASS | PASS | **PASS** |
| Workspace Rust completo | `cargo test --workspace --no-fail-fast` | `679 passed, 0 failed, 24 ignored` | **`686 passed, 0 failed, 24 ignored`** | **PASS** |
| — Convergencia R1.7.3.2 (nueva) | `cargo test -p michi-api --test interop_r1_7_3_2_convergence_tests` | *(nueva)* | **7/7 PASS** | **PASS** |
| — Seguridad R1.7.3.1 | `cargo test -p michi-api --test interop_r1_7_3_1_security_tests` | 12/12 PASS | **12/12 PASS** | **PASS** |
| — Pairing recovery R1.7.3 | `cargo test -p michi-api --test interop_r1_7_3_pairing_recovery_tests` | 3/3 PASS | **3/3 PASS** | **PASS** |
| — AirCat | `cargo test -p michi-api --test aircat_tests` | 11/11 PASS | **11/11 PASS** | **PASS** |
| — Descubrimiento R1.6 | `cargo test -p michi-api --test interop_r1_6_discovery_cert_tests` | 5/5 PASS | **5/5 PASS** | **PASS** |
| — Interop R1.1–R1.7.2 + Cross-Repo | `interop_r1_*` + `pre_mobile_reference_client_e2e` + `true_cross_repo_certification_test` | PASS | **48/48 PASS** | **PASS** |
| Debounce live events (nueva, Node) | `node --test tests/e2e/test_r1732_live_refresh_debounce.mjs` | *(nueva)* | **10/10 PASS** | **PASS** |
| Contrato acciones WebUI + i18n | `python3 scripts/check_webui_action_contracts.py` | 88/88, 9/9 | **88/88 acciones, 300 rutas, 9/9 locales** | **PASS** |
| Contrato Stream drift | `python3 scripts/test_stream_contract_drift.py` | 44/44 | **44/44 PASS** | **PASS** |
| Chromium pairing E2E + ZimaOS verifier | `pytest -v tests/e2e/test_r173_pairing_browser_e2e.py tests/e2e/test_zimaos_verifier.py` | 7/7 (1 E2E + 6 verifier) | **7/7 PASS (1 E2E + 6 verifier)** | **PASS** |
| Smoke Docker upgrade + WSS/CSWSH + SSE + rollback | `zimaos_upgrade_r1731_docker_run.sh` + handshake WSS/CSWSH + `zimaos_rollback_r1731_docker_run.sh` | PASS | **PASS** (incluye SSE + CSWSH 403 en contenedor vivo) | **PASS** |
| Certificación cruzada Mobile real (Gradle) | `M71LabMicroTest` + `M71HomeLabTest` + `R1732PinLabTest` contra `r1.7.3.2-64d831a142` | *(sobre `6b2dc75e`)* | **3/3 PASS (`skipped=0`)** | **PASS** |
| CI Remoto GitHub Actions | `fix/r173-pairing-recovery` | Run `46465240610`: `23/23 PASS` | Dispara al push de R1.7.3.2 | **VER REPORTE FINAL** |
| Certificación física ZimaOS + Android | `192.168.31.69` + `26dfb91d` | `NOT_RUN` | **`NOT_RUN`** | **`NOT_RUN`** |

---

## 2. Cobertura Detallada de Pruebas Nuevas en R1.7.3.2

1. **`tests/e2e/test_r1732_live_refresh_debounce.mjs` (10/10 PASS):**
   - Verificación de wiring real en `app.js` (cero nombres muertos `loadPairedDevices`/`loadHomeEnrollmentPending`/`loadHomeMembers`).
   - Pairing → Home, Home → Pairing, eventos concurrentes, repetidos coalescidos, desconexión/error sin bloqueo, reconexión con resync total `'all'`, respuestas fuera de orden en `loadPairingSessions`, cancelación en vuelo (`dirty` follow-up) y sesión expirada.
2. **`crates/michi-api/tests/interop_r1_7_3_2_convergence_tests.rs` (7/7 PASS):**
   - `r1732_fase_c_deterministic_barrier_toctou_revocation_and_reenroll`
   - `r1732_fase_c_concurrent_http_races_approvals_sessions_revocation_and_roles`
   - `r1732_fase_c_serial_boundaries_missing_row_corrupt_db_restart_and_inaccessible_db`
   - `r1732_fase_e_cswsh_origin_unit_policy`
   - `r1732_fase_e_real_tls_cswsh_wss_timeout_sse_revocation_and_outbound_private_ca`
   - `r1732_fase_f_legacy_qr_claim_client_device_id_compatibility_and_server_authority`
   - `r1732_fase_h_aircat_original_download_range_symlink_and_file_toctou`

*(Nota de separación §3/§15: Las pruebas de regresión visual existentes en `test_r173_pairing_browser_e2e.py` se conservan sin debilitar como protección del repositorio, pero no se contabilizan como entregable ni avance de interoperabilidad.)*
