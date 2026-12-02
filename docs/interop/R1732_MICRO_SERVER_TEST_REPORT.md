# Michi Micro Server — R1.7.3.2 Stability Lock & Freeze Guard Test Report

- **Candidato funcional congelado (`FROZEN_CANDIDATE`, preservado):** `d8b9aaafa64b78b347ea49a86d1515c9db75d760`
- **SHA del arnés de laboratorio (`LAB_ONLY` / `TEST_ONLY`):** `b8d74848bd06710829601c83d072ffe274143a2d`
- **Política de conteo:** Cada suite se reporta por separado con denominador explícito, conservando el fallo histórico de CI `46703467209` (8/9 convergencia por SQLite 517) y diferenciando estrictamente servidor, cliente Mobile, emulador y físico (`NOT_RUN`).

---

## 1. Matriz Completa de Pruebas de Micro Server (Candidato Congelado `d8b9aaafa6`)

| Suite / Gate | Histórico `cb10dc36c6` (CI `46703467209`) | Resultado Vigente sobre `d8b9aaafa6` (Local + CI `46766172279`) | Estado |
|---|---|---|---|
| Formato Rust (`cargo fmt --all -- --check`) | Local PASS / CI PASS | Local PASS / CI PASS | **PASS** |
| `cargo check --workspace --all-targets` | Local PASS / CI PASS | Local PASS / CI PASS | **PASS** |
| Clippy `-D warnings` | Local PASS / CI skipped | Local PASS (crates tocados Rust 1.96) / **CI PASS workspace completo (Rust 1.88.0)** | **PASS** |
| Workspace Rust completo (`cargo test --workspace`) | Local `688/688` / CI **FAIL** (SQLite `517`) | Local **`697 passed, 0 failed, 24 ignored`** / **CI PASS** | **PASS** |
| — SQLite 517 & Concurrencia DB (`sqlite_517_revocation_concurrency_tests`) | *(pre-fix B2 fallaba `31/40` con código `517`)* | **7/7 PASS** (`0.32–0.35 s`) | **PASS** |
| — Convergencia R1.7.3.2 (`interop_r1_7_3_2_convergence_tests`) | Local `9/9` / **CI `8/9` FAIL** (línea 758, SQLite `517`) | **11/11 PASS** × 4 corridas paralelas + 1 serial + **CI PASS** | **PASS** |
| — Campaña Stress E2 (`120` iteraciones/corrida) | — | **120/120 PASS** por corrida (**480/480** en 4 corridas), `0` fallos, `0` agotados, `p50=10ms`, `p95=22ms`, `max=43ms` | **PASS** |
| **Contención prolongada SQLite en imagen congelada (`scripts/r1732_sqlite_budget_verifier.py`)** | — | **7/7 escenarios PASS**: `400ms→200 (432.5ms)`, `2.0s→200 (2035.0ms)`, `6.0s→200 (6040.2ms)`, `31.5s→503 REVOCATION_STORE_UNAVAILABLE Retry-After:1 (30028.0ms, 0 parciales)`, recovery `3.7ms`, cancel HTTP durante `BEGIN IMMEDIATE` limpio, `docker restart` `5/5` revocaciones intactas | **PASS** |
| **Sondas SQLx Pool B4 sobre `michi-db` congelado** | — | **4/4 PASS**: agotamiento reintentos (`1561ms`, `7` retries), cancelación futuro Tokio (`251ms`, reuso `1ms`), saturación pool (`2422ms`, `7` retries, recovery), pool cerrado (`0ms`, `0` retries) | **PASS** |
| Debounce / anti-starvation / post-logout WebUI (Node) | 14/14 PASS | **14/14 PASS** | **PASS** |
| Contrato acciones WebUI + i18n | 88/88, 300 rutas, 9/9 | **88/88 acciones, 300 rutas, 9/9 locales** | **PASS** |
| Contrato Stream drift | 44/44 PASS | **44/44 PASS** | **PASS** |
| Verificador ZimaOS + Browser pairing E2E (`pytest`) | 7/7 PASS | ZimaOS verifier **6/6 PASS** (`3.60 s`) + browser E2E (`7/7` combinados) | **PASS** |
| Receiver Simulator + `ReceiverAudioSink` E2E (`scripts/test_receiver_e2e.sh`) | — | **24/24 PASS** (`23` `receiver_simulator_integration` + `1` sink producción) | **PASS** |
| **Arnés Lab v2 (`scripts/r1732_opencode_lab_harness.py --mode verify`, `b8d74848`)** | — | **100 % PASS** sobre `r1.7.3.2-d8b9aaafa6`: doble output `standard`+`hifi`, `play/seek/pause/resume/next/volume/queue/stop`, **`POST /api/v1/playback/handoff`**, switch output, fault offline/reset, proxy passthrough TLS TCP-drop + Range `206` resume, **corte real mid-stream por revocación (`3145728B < 3402072B`)**, TOCTOU `409`+restore, SSE proxy TCP-drop/R15-09/revoke/`docker restart` con identidad persistente | **PASS** |
| **Arnés Lab v2 `--mode serve --env-out` smoke** | — | **PASS** (`r1.7.3.2-freeze-guard-v2`, `ca_scope: EPHEMERAL_LAB_ONLY_NOT_FOR_ZIMAOS`, proxy `:19744`, control `:19689`, 2 salidas pareadas) | **PASS** |
| Upgrade ZimaOS + Rollback `--mode container-only` sobre imagen congelada | — | **PASS** (`cb10dc36c6` → `d8b9aaafa6`, 20 controles + SSE + preservación SQLite `home_revocations=1` / `403 MEMBER_REVOKED`) | **PASS** |
| **Auditoría TLS solo lectura contra ZimaOS vivo (`https://192.168.31.69:19443`)** | — | **PASS** con `$HOME/MICHI-R172-TLS/ca.crt` (`Verify return code: 0 (ok)`, PEM `43f51795...`, DER `3d595303...`, cero `curl -k`, cero escritura en ZimaOS) | **PASS** |
| **CI Remoto GitHub Actions (código congelado `d8b9aaafa6`)** | Run `46703467209`: **FAIL** | **Run `46766172279`: `23/23 PASS`** (0 fallos, 3 publish skipped) | **PASS** |

---

## 2. Estado de Referencia del Cliente Mobile (Solo Lectura — Reportado por OpenCode)

- **Mobile HEAD:** `6803bb0904d4e73bbd7b363078dd2eb8c4e2c53d` (código funcional `b5e23e28c84699b83e9aebc6c6f422bfae709021`, pruebas `0f746a0d2ff8029ee8e0baf3adf9a9ff52eac089`, CI `46787606232` **9/9 PASS**).
- **APK referenciado (`versionCode 851`):** `app-normal-debug-labca.apk` (`7562e3bb...`, embebe CA efímera de laboratorio `CN=MichiR1732LabCA` `3d2d904b...` — **NO válida para ZimaOS físico**).
- **Ejecutado por OpenCode contra `d8b9aaafa6` (según manifiesto de Mobile):** PIN/QR/Home/TLS Android en emulador + AirCat original + SSE event/revoke + Control commands (`PASS`).
- **Pendiente de ejecutar por OpenCode desde cliente Mobile (usando el arnés v2 `b8d74848`):** AirCat cancel/resume/mid-stream revoke, Control handoff/output-switch, SSE reconnect/reauth/restart (`NOT_RUN` en Mobile).
- **Certificación física ZimaOS (`192.168.31.69`) + Android (`26dfb91d`):** **`NOT_RUN` (`0 %`)**.
