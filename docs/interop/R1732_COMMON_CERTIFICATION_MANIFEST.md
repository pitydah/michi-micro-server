# Michi Ecosystem — R1.7.3.2 Common Final Certification Manifest (Stability Lock)

> Manifiesto común de cierre R1.7.3.2 Stability Lock (§16–§21) para alinear exactamente `pitydah/michi-micro-server` (`FROZEN_CANDIDATE`), `pitydah/michi-music-mobile` y `pitydah/michi-link` antes de la certificación conjunta final de OpenCode y la instalación física en ZimaOS (`192.168.31.69`) con Android físico (`26dfb91d`).

- **Fecha de emisión:** `2026-12-01 UTC`
- **Estado Micro Server:** **`FROZEN_CANDIDATE`** (`d8b9aaafa64b78b347ea49a86d1515c9db75d760`)
- **Manifiesto JSON autoritativo:** `docs/interop/R1732_SERVER_FREEZE_HANDOFF.json`
- **Veredicto global:** **`CONDITIONAL GO`**
  - **GO** para certificación conjunta de OpenCode contra `michi-micro-server:r1.7.3.2-d8b9aaafa6` y posterior instalación/prueba física del operador en ZimaOS (`192.168.31.69`) con Mobile APK `versionCode 843` (`26dfb91d`).
  - **HOLD** para merge de PR #27 y publicación en GHCR hasta completar certificación conjunta Mobile ↔ `d8b9aaafa6` (`PASS`) y certificación física del operador (`PASS`).

---

## 1. Identidad Exacta de Repositorios y Artefactos

| Campo Común | Valor Exacto |
|---|---|
| **`micro_repo`** | `pitydah/michi-micro-server` |
| **`micro_branch`** | `fix/r173-pairing-recovery` (Draft PR #27 → `refactor/killcritic-interop-r1`) |
| **`micro_functional_sha`** | `d8b9aaafa64b78b347ea49a86d1515c9db75d760` (`FROZEN_CANDIDATE`) |
| **`micro_ci_run_id`** | `46766172279` (**`23/23 PASS`**, 0 fallos, 3 publish skipped) |
| **`micro_prior_failed_ci_run`** | `46703467209` (job `ci-rust` `142843084097` sobre `cb10dc36c6`, fallo SQLite `517` en línea 758 — resuelto definitivamente en `d8b9aaafa6`) |
| **`micro_oci_image_tag`** | `michi-micro-server:r1.7.3.2-d8b9aaafa6` (`linux/amd64`, `canonical: true`, `dirty_reasons: []`) |
| **`micro_oci_image_id`** | `sha256:48568dbed57a1b3c60e3e70a3635078a092808c008b3cd0dac05a2dd139e48ac` |
| **`micro_oci_manifest_or_index_digest`** | `sha256:48568dbed57a1b3c60e3e70a3635078a092808c008b3cd0dac05a2dd139e48ac` |
| **`micro_oci_config_digest`** | `sha256:263cb279e108b66c60838c4011328900f82eb428877c5826edb3262c98161a75` |
| **`micro_published_repo_digest`** | `null` (`published_to_ghcr: false`) |
| **`micro_oci_tarball`** | `target/release-evidence/michi-micro-server-r1.7.3.2-d8b9aaafa6-amd64.tar` (`224,925,696` bytes) |
| **`micro_oci_tarball_sha256`** | `0e2cdc674e7f3bf28f70ef9363443fd4f8f7fe8ed44f75630cbe00c3f6d10754` |
| **`mobile_repo`** | `pitydah/michi-music-mobile` (solo lectura, intacto) |
| **`mobile_branch`** | `fix/lote07-pairing-recovery` (PR #33) |
| **`mobile_head_sha`** | `9aefe0371ff5b23ad5d0f82ee0b869879f0321cb` |
| **`mobile_functional_sha`** | `a3bced8a02d5fbf587665e6b89e10339e776ca69` |
| **`mobile_ci_runs`** | Código Run `46746783142` (`9/9 PASS`), Docs Run `46757233378` (`9/9 PASS`) |
| **`mobile_apk_package`** | `org.michimusic.mobile.debug` (`app-normal-debug-labca.apk`) |
| **`mobile_apk_version_code`** | `843` (`NOT_RUN`) |
| **`mobile_apk_sha256`** | `5ff682d3b0160b3ee4aa35ac510f4532a0e9f6b2c04d28eb7d40188e757d41a1` |
| **`michi_link_repo`** | `pitydah/michi-link` (solo lectura, intacto) |
| **`michi_link_sha`** | `c21692c8a47e6d141df8d3a26fed619a1cc531ff` |
| **`michi_link_contract`** | `v1+r1.7.2+ml006-locked` |

---

## 2. Separación Estricta de Dimensiones de Avance

| # | Dimensión | Resultado | Denominador Explícito |
|---|---|---|---|
| **1** | **Gates de aceptación R1.7.3.2 Stability Lock (Micro Server)** | **100 % (`16.0 / 16`)** | 16/16 gates realizables cerrados (Fases A–P; SQLite 517 reproducido y resuelto, atomicidad/idempotencia/linearización, stress 120/120, laboratorios Control/AirCat/SSE, CI 23/23, freeze `d8b9aaafa6`, Docker canónico, handoff JSON). Cero cambios estéticos WebUI/CSS/HTML. |
| **2** | **Pruebas automatizadas locales (Micro Server `d8b9aaafa6`)** | **100 %** | Rust `697/697 passed` (`0 failed`, `24 ignored`; SQLite 517 `7/7`, convergencia `11/11` × 3 paralelo + 1 serial, stress `120/120` × 4 = `480/480`), Node `14/14`, WebUI/i18n `88/88` + `300` rutas + `9/9` locales, Stream `44/44`, pytest/Playwright `7/7`, Receiver E2E `24/24`, `fmt` PASS, `clippy -D warnings` PASS. |
| **3** | **GitHub Actions CI (`d8b9aaafa6`)** | **100 % (`23/23`)** | Run `46766172279`: `23` trabajos técnicos `PASS`, `0` fallos, `3` trabajos de publicación (`release-ghcr`, `ci-ghcr-public-release`, `release-github`) `skipped` según política. |
| **4** | **Preparación Docker / ZimaOS + Laboratorios Reproducibles (`linux/amd64`)** | **100 %** | Imagen canónica `michi-micro-server:r1.7.3.2-d8b9aaafa6` (`canonical: true`, `dirty_reasons: []`), tarball SHA-256 OK, Fases F/O (upgrade + rollback seguro `--mode container-only`) PASS, Fases G/H/I (`r1732_opencode_lab_harness.py --mode verify`) PASS; `published_to_ghcr: false`. |
| **5** | **Certificación conjunta Mobile (`9aefe037`/`a3bced8a`) ↔ `d8b9aaafa6`** | **`PENDING_OPENCODE`** | Delegada a OpenCode contra el candidato congelado mediante `docs/interop/R1732_SERVER_FREEZE_HANDOFF.json` (§19). *(APK `841`/`843`: `NOT_RUN`.)* |
| **6** | **Certificación física (ZimaOS `192.168.31.69` + Android `26dfb91d`)** | **`0 % NOT_RUN`** | `0/7` pasos físicos ejecutados (hardware físico no conectado / pendiente de operador; excluido del denominador de los 16 gates). |

---

## 3. Riesgos Residuales y Límites Declarados Honestamente

1. **Restauración externa de `/config` (`--mode full-with-config`):** Un backup anterior de `/config/michi.db` puede revertir revocaciones Home, cambios de rol y seriales ocurridos tras el backup. Política obligatoria: usar **`--mode container-only`** por defecto y restringir `--mode full-with-config` a corrupción confirmada de SQLite con aislamiento LAN obligatorio y re-auditoría de revocaciones/roles/seriales antes de reexponer el servidor.
2. **Certificación conjunta Mobile ↔ `d8b9aaafa6`:** Pendiente de ejecución por OpenCode contra la imagen congelada `michi-micro-server:r1.7.3.2-d8b9aaafa6` (sin mezclar con la corrida histórica previa sobre `cb10dc36c6`).
3. **Certificación física:** Pendiente de ejecución por el operador en ZimaOS (`192.168.31.69`) + Android (`26dfb91d`, APK `versionCode 843`).
