# Michi Ecosystem — R1.7.3.2 Common Final Certification Manifest (Freeze Guard & Deployment Readiness)

> Manifiesto común de cierre R1.7.3.2 (§15–§18) alineando `pitydah/michi-micro-server` (`FROZEN_CANDIDATE` preservado), `pitydah/michi-music-mobile` (solo lectura) y `pitydah/michi-link` (solo lectura) junto con la confianza TLS verificada de ZimaOS físico.

- **Fecha de emisión:** `2026-12-02 UTC`
- **Estado Micro Server:** **`FROZEN_CANDIDATE`** (`server_functional_sha: d8b9aaafa64b78b347ea49a86d1515c9db75d760`, preservado intacto)
- **Manifiestos JSON autoritativos (cero secretos):**
  - `docs/interop/R1732_SERVER_FREEZE_HANDOFF.json`
  - `docs/interop/R1732_ZIMAOS_TLS_TRUST_HANDOFF.json`
- **Veredicto global Micro Server:** **`CONDITIONAL GO`**
  - **GO** para que OpenCode ejecute los casos pendientes de Mobile (AirCat adversarial, Control handoff/dual-output, SSE reconnect/restart) usando el arnés v2 (`b8d74848`) contra el candidato congelado `d8b9aaafa6`, y para compilar el APK debug ZimaOS dedicado con la CA física `43f51795...`.
  - **HOLD** para merge de Draft PR #27 y publicación GHCR hasta completar certificación integral Mobile (`PASS`) y certificación física ZimaOS + Android (`PASS`).

---

## 1. Identidad Exacta de Repositorios, Artefactos y Confianza TLS

| Campo Común | Valor Exacto |
|---|---|
| **`micro_repo`** | `pitydah/michi-micro-server` |
| **`micro_branch`** | `fix/r173-pairing-recovery` (Draft PR #27 → `refactor/killcritic-interop-r1`) |
| **`micro_functional_sha` (`FROZEN_CANDIDATE`)** | `d8b9aaafa64b78b347ea49a86d1515c9db75d760` *(intacto en `apps/`/`crates/`/`vendor/`/`Cargo.*`/`Dockerfile`)* |
| **`micro_lab_harness_sha` (`LAB_ONLY`)** | `b8d74848bd06710829601c83d072ffe274143a2d` (`r1.7.3.2-freeze-guard-v2`) |
| **`micro_ci_run_id`** | `46766172279` (**`23/23 PASS`**, 0 fallos, 3 publish skipped) |
| **`micro_prior_failed_ci_run` (histórico)** | `46703467209` (job `142843084097` sobre `cb10dc36c6`, SQLite `517` — resuelto en `d8b9aaafa6`) |
| **`micro_oci_image_tag`** | `michi-micro-server:r1.7.3.2-d8b9aaafa6` (`linux/amd64`, `canonical: true`, `dirty_reasons: []`) |
| **`micro_oci_image_id` / `oci_manifest_or_index_digest`** | `sha256:48568dbed57a1b3c60e3e70a3635078a092808c008b3cd0dac05a2dd139e48ac` |
| **`micro_oci_config_digest`** | `sha256:263cb279e108b66c60838c4011328900f82eb428877c5826edb3262c98161a75` |
| **`micro_published_repo_digest`** | `null` (`published_to_ghcr: false`) |
| **`micro_oci_tarball_sha256`** | `0e2cdc674e7f3bf28f70ef9363443fd4f8f7fe8ed44f75630cbe00c3f6d10754` (`224,925,696` bytes) |
| **`zimaos_physical_ca_pem_sha256`** | `43f51795d079d28788a7e597acbfdfb5c29f118b14d041f83ce86daeec931438` (`CN=Michi Lab Root CA`, verificado en vivo contra `https://192.168.31.69:19443`) |
| **`zimaos_physical_ca_der_sha256`** | `3d595303a8183e11d4f6e17f7c7086075bd99b2c226bce8ee0477cc16310d8a4` |
| **`mobile_repo` (solo lectura)** | `pitydah/michi-music-mobile` (`fix/lote07-pairing-recovery`, PR #33) |
| **`mobile_head_sha`** | `6803bb0904d4e73bbd7b363078dd2eb8c4e2c53d` |
| **`mobile_functional_sha` / `tests_sha`** | `b5e23e28c84699b83e9aebc6c6f422bfae709021` / `0f746a0d2ff8029ee8e0baf3adf9a9ff52eac089` |
| **`mobile_ci_run`** | `46787606232` (`9/9 PASS`) |
| **`mobile_apk_referenced`** | `app-normal-debug-labca.apk` (`versionCode 851`, SHA-256 `7562e3bb...`, embebe CA efímera de lab `3d2d904b...` / DER `4bfa2cca...` — **incompatible con ZimaOS físico**) |
| **`michi_link_repo` (solo lectura)** | `pitydah/michi-link` @ `c21692c8a47e6d141df8d3a26fed619a1cc531ff` (`v1+r1.7.2+ml006-locked`) |

---

## 2. Separación Estricta de Evaluaciones (§18)

| Dimensión | Resultado | Denominador Explícito |
|---|---|---|
| **16 Criterios Originales STABILITY LOCK** | **100 % (`16.0 / 16`)** *(previa auditoría externa: `15.5 / 16 = 96.875 %`)* | Reevaluación del criterio #3 tras auditoría semántica SQLite y pruebas empíricas de contención prolongada (`400ms / 2.0s / 6.0s / 31.5s → 30.028s 503` + B4 SQLx pool probes). |
| **8 Gates Terminales FREEZE GUARD** | **100 % (`8.0 / 8`)** | T1 semántica SQLite, T2 contención prolongada, T3 freeze preservado, T4 CA física auditada en vivo, T5 arnés AirCat v2, T6 arnés Control/handoff v2, T7 arnés SSE/restart v2, T8 handoff/docs reconciliados. |
| **Certificación Cliente Mobile (`6803bb09` / APK `851`) ↔ `d8b9aaafa6`** | **Parcial en OpenCode (`PENDING` casos adversariales)** | OpenCode certificó PIN/QR/Home/TLS emulador/AirCat original/SSE event+revoke/Control commands; quedan `NOT_RUN` en Mobile AirCat cancel/resume/mid-stream, Control handoff y SSE reconnect/restart (ahora habilitados por arnés v2 `b8d74848`). |
| **Certificación Física ZimaOS (`192.168.31.69`) + Android (`26dfb91d`)** | **`0 % NOT_RUN`** | Excluida de todos los porcentajes de desarrollo; requiere APK debug ZimaOS dedicado con CA `43f51795...` y ejecución explícita del operador. |

---

## 3. Riesgos Residuales y Bloqueos Declarados

1. **Incompatibilidad CA APK 851 vs ZimaOS físico:** APK `851` embebe CA efímera de lab (`3d2d904b...`); OpenCode debe emitir un APK debug ZimaOS dedicado con `/home/cristian/MICHI-R172-TLS/ca.crt` (`43f51795...`, DER `3d595303...`) antes de instalar en `26dfb91d`.
2. **Garantía temporal SQLite real:** `SQLITE_WRITE_MAX_BUDGET_MS = 5_000` es presupuesto de inicio de reintentos entre intentos, no deadline total; ante bloqueo externo WAL sostenido `>30 s`, el endpoint `POST /api/v1/home/revoke` responde `503 REVOCATION_STORE_UNAVAILABLE` (`Retry-After: 1`) a `~30.03 s` (cota teórica máx. `~60 s` si además se satura el pool).
3. **Límite estructural de `--mode full-with-config`:** Usar siempre `--mode container-only` por defecto; si se restaura `/config` por corrupción SQLite, aislar tráfico LAN por firewall manteniendo `--https-host 192.168.31.69` (SAN real) hasta reconciliar `home_revocations`, roles y seriales.
4. **Certificación física pendiente:** `NOT_RUN` hasta ejecución del operador con hardware físico conectado.
