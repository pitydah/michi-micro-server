# Michi Micro Server — R1.7.3.2 Stability Lock Test & Regression Report

- **Candidato funcional congelado:** `d8b9aaafa64b78b347ea49a86d1515c9db75d760`
- **Rama:** `fix/r173-pairing-recovery`
- **Política de conteo:** Cada suite se reporta por separado con denominador explícito, conservando el fallo histórico de CI `46703467209` (8/9 convergencia por SQLite 517) y diferenciando estrictamente resultados locales, resultados remotos y `NOT_RUN`.

---

## 1. Evolución Histórica y Matriz Completa de Pruebas

| Suite / Gate | Histórico `cb10dc36c6` (Local vs CI `46703467209`) | Resultado Congelado `d8b9aaafa6` (Local + CI `46766172279`) | Estado |
|---|---|---|---|
| Formato Rust (`cargo fmt --all -- --check`) | Local PASS / CI PASS | Local PASS / CI PASS | **PASS** |
| `cargo check --workspace --all-targets` | Local PASS / CI PASS | Local PASS / CI PASS | **PASS** |
| Clippy `-D warnings` | Local PASS / CI skipped tras fallo test | Local PASS (crates tocados Rust 1.96) / **CI PASS workspace completo (Rust 1.88.0)** | **PASS** |
| Workspace Rust completo (`cargo test --workspace`) | Local `688 passed, 0 failed, 24 ignored` / CI **FAIL** (1 fallo SQLite `517`) | Local **`697 passed, 0 failed, 24 ignored`** / **CI PASS** | **PASS** |
| — SQLite 517 & Concurrencia DB (`sqlite_517_revocation_concurrency_tests`) | *(nueva; pre-fix B2 fallaba `31/40` con código `517`)* | **7/7 PASS** (`0.32s`) | **PASS** |
| — Convergencia R1.7.3.2 (`interop_r1_7_3_2_convergence_tests`) | Local `9/9` / **CI `8/9` FAIL** (línea 758, SQLite `517`) | **11/11 PASS** × 3 paralelas (`5.52s`/`5.68s`/`6.06s`) + 1 serial (`--test-threads=1`, `26.88s`) + **CI PASS** | **PASS** |
| — Campaña Stress E2 (`r1732_stability_lock_e2_controlled_revocation_auth_stress_120_iterations`) | *(nueva)* | **120/120 PASS** por corrida (`480/480` en 4 corridas), `0` fallos, `0` agotados, `sqlite_retries=0`, `p50=10ms`, `p95=22ms`, `max=43ms` | **PASS** |
| — Seguridad R1.7.3.1 (`interop_r1_7_3_1_security_tests`) | 12/12 PASS | **12/12 PASS** | **PASS** |
| — Pairing recovery R1.7.3 (`interop_r1_7_3_pairing_recovery_tests`) | 3/3 PASS | **3/3 PASS** | **PASS** |
| — AirCat (`aircat_tests`) | 11/11 PASS | **11/11 PASS** | **PASS** |
| — API (`api`) | 177/177 PASS | **177/177 PASS** | **PASS** |
| — Descubrimiento R1.6 (`interop_r1_6_discovery_cert_tests`) | 5/5 PASS | **5/5 PASS** | **PASS** |
| — Home Trust V2 (`home_trust_v2_tests`) | 4/4 PASS | **4/4 PASS** | **PASS** |
| Debounce / anti-starvation / post-logout WebUI (Node) | 14/14 PASS | **14/14 PASS** | **PASS** |
| Contrato acciones WebUI + i18n | 88/88, 300 rutas, 9/9 | **88/88 acciones, 300 rutas, 9/9 locales** | **PASS** |
| Contrato Stream drift | 44/44 PASS | **44/44 PASS** | **PASS** |
| Chromium pairing E2E + ZimaOS verifier (`pytest`) | 7/7 PASS | **7/7 PASS** (`12.78s`) | **PASS** |
| Receiver Simulator + `ReceiverAudioSink` E2E (`scripts/test_receiver_e2e.sh`) | — | **24/24 PASS** (`23` `receiver_simulator_integration` + `1` `test_autonomous_playback_to_production_receiver_sink_e2e`) | **PASS** |
| Arnés Lab Docker Congelado (`scripts/r1732_opencode_lab_harness.py --mode verify`) | — | **PASS** sobre `r1.7.3.2-d8b9aaafa6` (Fase G Control real + Fase H AirCat FLAC/MP3 + Fase I SSE) | **PASS** |
| Upgrade ZimaOS + Rollback `--mode container-only` sobre imagen congelada | — | **PASS** (`cb10dc36c6` → `d8b9aaafa6`, 20 controles + SSE + preservación SQLite `home_revocations=1` / `home_members.revoked=1` / `403 MEMBER_REVOKED`) | **PASS** |
| **CI Remoto GitHub Actions** | Run `46703467209`: **FAIL** (`ci-rust` FAIL, `ci-release-gate` FAIL, 21 skipped) | **Run `46766172279`: `23/23 PASS`** (0 fallos, 3 publish skipped) | **PASS** |
| Certificación conjunta Mobile (`a3bced8a` / APK `843`) contra `d8b9aaafa6` | *(histórico JVM contra `cb10dc36c6` en working tree mutable)* | **Diferida a próximo sprint de OpenCode** usando `R1732_SERVER_FREEZE_HANDOFF.json` (no repetir sobre árbol mutable) | **`NOT_RUN`** |
| Ejecución real APK `841` / `843` en emulador o Android físico (`26dfb91d`) | `NOT_RUN` | **`NOT_RUN`** | **`NOT_RUN`** |
| Despliegue y certificación física ZimaOS (`192.168.31.69`) | `NOT_RUN` | **`NOT_RUN`** | **`NOT_RUN`** |
