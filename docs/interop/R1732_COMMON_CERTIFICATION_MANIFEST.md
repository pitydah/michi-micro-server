# Michi Ecosystem — R1.7.3.2 Common Final Certification Manifest (Server Freeze Supervisor)

- **Fecha de emisión:** `2026-12-02 UTC`
- **Estado Micro Server:** **`FROZEN_CANDIDATE`** (`d8b9aaafa64b78b347ea49a86d1515c9db75d760`, preservado intacto)
- **Estado Certificación Cruzada Mobile:** **`AWAITING_MOBILE_CERTIFICATION`** *(OpenCode ya cerró TLS/ZimaOS CA split APK `856` + PIN/QR/Home/AirCat original/Control commands/SSE event+revoke contra `d8b9aaafa6`; quedan `NOT_RUN` en Mobile los 4 escenarios adversariales habilitados por Freeze Guard v2.1)*
- **Manifiestos JSON autoritativos (cero secretos):**
  - `docs/interop/R1732_SERVER_FREEZE_HANDOFF.json`
  - `docs/interop/R1732_ZIMAOS_TLS_TRUST_HANDOFF.json`
- **Veredicto global Micro Server:** **`CONDITIONAL GO`**

---

## 1. Identidad Exacta de Repositorios, Artefactos y Auditoría Cruzada Mobile (Fase J)

| Campo Común | Valor Verificado |
|---|---|
| **`micro_repo` / rama / PR** | `pitydah/michi-micro-server` / `fix/r173-pairing-recovery` / Draft PR #27 → `refactor/killcritic-interop-r1` |
| **`micro_functional_sha` (`FROZEN_CANDIDATE`)** | `d8b9aaafa64b78b347ea49a86d1515c9db75d760` *(0 cambios en TODOS los inputs Docker desde este SHA)* |
| **`micro_lab_harness_sha` (`LAB_ONLY`)** | `d32df39b9f76c52182ea1cd6e442989f5cff59bb` (`r1.7.3.2-freeze-guard-v2.1`) |
| **`micro_ci_run_id`** | `46766172279` (**`23/23 PASS`**, 0 fallos, 3 publish skipped) |
| **`micro_oci_image_tag` / `image_id`** | `michi-micro-server:r1.7.3.2-d8b9aaafa6` / `sha256:48568dbed57a1b3c60e3e70a3635078a092808c008b3cd0dac05a2dd139e48ac` (`canonical: true`, `published_to_ghcr: false`) |
| **`micro_oci_tarball_sha256`** | `0e2cdc674e7f3bf28f70ef9363443fd4f8f7fe8ed44f75630cbe00c3f6d10754` (`224,925,696` bytes, verificado `sha256sum -c`) |
| **`zimaos_physical_ca_pem_sha256` / `der_sha256`** | `43f51795d079d28788a7e597acbfdfb5c29f118b14d041f83ce86daeec931438` / `3d595303a8183e11d4f6e17f7c7086075bd99b2c226bce8ee0477cc16310d8a4` (`CN=Michi Lab Root CA`, verificado en vivo contra `192.168.31.69:19443`) |
| **`mobile_repo` (solo lectura, auditado 2026-12-02)** | `pitydah/michi-music-mobile` (`fix/lote07-pairing-recovery`, PR #33) |
| **`mobile_head_sha` / `functional_sha`** | `1d22f8f1e9fce6b483f3dfe4793b8309d17dfa90` / `749a6b70c6d852b87c06e5af44734f8f94a02455` |
| **`mobile_ci_runs`** | Funcional `46798891625` (`9/9 PASS`), Docs `46801215905` (`9/9 PASS`), HEAD `46804927389` (`9/9 PASS`) |
| **`mobile_apk_856_zimaos_ca`** | `app-normal-debug-zimaos-ca.apk` (`ccc54794...`, embebe `43f51795...`, `zimaos_emulator_tls: PASS`; nota auditoría: manifest JSON de Mobile tiene `signed_debug: false` como posible errata metadata pese a instalación/ejecución en emulador — verificar con `apksigner` antes de `adb install` físico) |
| **`mobile_apk_856_frozen_lab`** | `app-normal-debug-frozen-labca.apk` (`627feea6...`, embebe CA efímera `dd69b57f...`, `frozen_lab_emulator_tls: PASS`) |
| **`michi_link_repo` (solo lectura, intacto)** | `pitydah/michi-link` @ `c21692c8a47e6d141df8d3a26fed619a1cc531ff` (`v1+r1.7.2+ml006-locked`) |

---

## 2. Separación Estricta de Resultados (Servidor vs Cliente Mobile vs Físico)

| Escenario | Servidor Real + Arnés v2.1 (`d8b9aaafa6` / `d32df39b`) | Cliente Mobile Real (`1d22f8f1` / APK `856`, auditado Fase J) | Físico ZimaOS + Android |
|---|---|---|---|
| **PIN / QR / Home Enroll / Auth / Revoke** | **PASS** | **PASS** (Kotlin + emulador APK `856`) | `NOT_RUN` |
| **TLS Estricto (Lab CA & ZimaOS CA)** | **PASS** | **PASS** (`frozen_lab_emulator_tls` + `zimaos_emulator_tls` contra `192.168.31.69` R1.7.2) | `NOT_RUN` (ZimaOS aún en `be9785cac5`) |
| **AirCat Original (FLAC/MP3 SHA-256)** | **PASS** | **PASS** | `NOT_RUN` |
| **AirCat Cancel / TCP-Drop / Range 206 / Mid-Stream Revoke / TOCTOU** | **PASS** *(disponible en arnés v2.1)* | **`NOT_RUN`** (`AWAITING_MOBILE_CERTIFICATION`) | `NOT_RUN` |
| **Michi Control Commands** | **PASS** | **PASS** | `NOT_RUN` |
| **Control Handoff (`POST /api/v1/playback/handoff`) & Dual Output** | **PASS** *(8 casos verificados en arnés v2.1)* | **`NOT_RUN`** (`AWAITING_MOBILE_CERTIFICATION`) | `NOT_RUN` |
| **SSE Event + Live Revoke** | **PASS** | **PASS** | `NOT_RUN` |
| **SSE TCP-Drop Reconnect / Home R15-09 Reauth / Docker Restart** | **PASS** *(disponible en arnés v2.1)* | **`NOT_RUN`** (`AWAITING_MOBILE_CERTIFICATION`) | `NOT_RUN` |

---

## 3. Indicadores de Avance (§17 — Sin Mezclar Denominadores)

- **16 Criterios Históricos STABILITY LOCK:** **`16.0 / 16 (100 %)`** (sin regresiones).
- **8 Gates Terminales FREEZE GUARD:** **`8.0 / 8 (100 %)`** (sin regresiones).
- **Certificación Física ZimaOS + Android:** **`0 % NOT_RUN`** (excluida de ambos denominadores).
- **Supervisión E2E (control informativo separado, no sumado a denominadores históricos):**
  - Freeze verificado (`d8b9aaafa6`): **OK**
  - Arnés v2.1 ejecutable (`d32df39b`): **OK** (`--mode verify` + `--mode serve` + `test_receiver_e2e.sh` 24/24 PASS)
  - AirCat adversarial disponible (proxy `:19744` aislado de SSE `:19745`): **OK**
  - Handoff y Control dual-output disponibles (matriz 8 casos verificada): **OK**
  - SSE recovery + `docker restart` preservando identidad disponibles: **OK**
  - CA física ZimaOS preservada (`43f51795...` / `3d595303...`) + procedimiento renovación 2027 documentado: **OK**
  - Procedimiento definitivo ZimaOS (Preflight/Backup/Upgrade/Rollback) preparado: **OK**
  - Certificación cruzada Mobile: **`AWAITING_MOBILE_CERTIFICATION`** (auditoría de `1d22f8f1` completada; 0 defectos servidor reportados; 4 casos adversariales pendientes en Mobile).
