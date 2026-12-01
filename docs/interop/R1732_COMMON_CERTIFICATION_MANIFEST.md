# Michi Ecosystem — R1.7.3.2 Common Final Certification Manifest

> Manifiesto común de cierre R1.7.3.2 (§18) para alinear exactamente `pitydah/michi-micro-server`, `pitydah/michi-music-mobile` y `pitydah/michi-link` antes de la instalación física en ZimaOS (`192.168.31.69`) y prueba con Android físico (`26dfb91d`).

- **Fecha de emisión:** `2026-12-01 UTC`
- **Veredicto global:** **`CONDITIONAL GO`**
  - **GO** para despliegue en ZimaOS (`192.168.31.69`) e instalación/prueba física con Mobile APK `versionCode 841` (`26dfb91d`).
  - **HOLD** para merge de PR #27 y publicación en GHCR hasta completar CI verde sobre el HEAD definitivo + certificación física del operador (`PASS`).

---

## 1. Identidad Exacta de Repositorios y Artefactos

| Campo Común | Valor Exacto |
|---|---|
| **`micro_repo`** | `pitydah/michi-micro-server` |
| **`micro_branch`** | `fix/r173-pairing-recovery` (Draft PR #27 → `refactor/killcritic-interop-r1`) |
| **`micro_functional_sha`** | `cb10dc36c67da7e3058f7a5b623facec877bb714` |
| **`micro_prior_ci_baseline`** | `64d831a1425ae7dfeb70c2094a0172502c9984f9` / `6c65f7ca92061f7615176e0b687d33bc0f4efdd9` (CI Run `46543780800`: **23/23 PASS**, 3 publish skipped) |
| **`micro_oci_image_tag`** | `michi-micro-server:r1.7.3.2-cb10dc36c6` (`linux/amd64`, `canonical: true`, `dirty_reasons: []`) |
| **`micro_oci_image_id`** | `sha256:d6704f689479c19f60219596ea721ae576ce21f591b4e8a8c4057a02ac6971c7` |
| **`micro_oci_manifest_or_index_digest`** | `sha256:d6704f689479c19f60219596ea721ae576ce21f591b4e8a8c4057a02ac6971c7` |
| **`micro_oci_config_digest`** | `sha256:96db400b72011f6eff2f0b863253b54d9188c96ad5dab3f9417c4db3c5a87e99` |
| **`micro_published_repo_digest`** | `null` (`published_to_ghcr: false`) |
| **`micro_oci_tarball`** | `target/release-evidence/michi-micro-server-r1.7.3.2-cb10dc36c6-amd64.tar` (`224,867,328` bytes) |
| **`micro_oci_tarball_sha256`** | `811b648862378f891162151f63f314d8f9f889c28437ff40ff6c4daccf8a1f90` |
| **`mobile_repo`** | `pitydah/michi-music-mobile` (solo lectura) |
| **`mobile_branch`** | `fix/lote07-pairing-recovery` (PR #33) |
| **`mobile_head_sha`** | `c01631d9ec088e4a21534214fa0a93b4b3255d40` |
| **`mobile_functional_sha`** | `b5c9af5f2dd4f2914c15d400b38df9e1322f0c9b` (incluye `62a4e6d0` + `b5c9af5f`) |
| **`mobile_ci_runs`** | Código Run `46544195795` (`9/9 PASS`), Docs Run `46548541776` (`9/9 PASS`) |
| **`mobile_apk_package`** | `org.michimusic.mobile.debug` (`app-normal-debug-labca.apk`) |
| **`mobile_apk_version_code`** | `841` |
| **`mobile_apk_sha256`** | `09bdb91f4f23b09ea7b29d0d5035790702d7a25838e3d58ffb26d63624ed52d3` |
| **`michi_link_repo`** | `pitydah/michi-link` (solo lectura, intacto) |
| **`michi_link_sha`** | `c21692c8a47e6d141df8d3a26fed619a1cc531ff` |
| **`michi_link_contract`** | `v1+r1.7.2+ml006-locked` |

---

## 2. Separación Estricta de Dimensiones de Avance

| # | Dimensión | Resultado | Denominador Explícito |
|---|---|---|---|
| **1** | **Desarrollo realizable (Micro Server R1.7.3.2 Final Closure)** | **100%** | `9/9` bloques técnicos realizables cerrados (`C`, `D`, `E`, `F`, `G`, `H`, `I`, `Docker OCI`, `Docs/Manifest`), `0` cambios estéticos WebUI/CSS/HTML |
| **2** | **Pruebas automatizadas locales (Micro Server `cb10dc36c6`)** | **100%** | Rust `688/688 passed` (`0 failed`, `24 ignored`; convergencia `9/9`), Node `14/14`, WebUI/i18n `88/88` + `300` rutas + `9/9` locales, Stream `44/44`, pytest/Playwright `7/7`, `fmt` PASS, `clippy -D warnings` PASS |
| **3** | **Certificación cruzada en laboratorio (Micro Docker `cb10dc36c6` ↔ Mobile real)** | **PASS en JVM / `NOT_RUN` en APK** | Gradle JVM/Robolectric `3/3 PASS` (`skipped=0`: `M71LabMicroTest`, `M71HomeLabTest` [Home+AirCat FLAC+Control+SSE+Revoke], `R1732PinLabTest` [PIN+wrong+replay+429]); Live Docker AirCat Range `206` + Queue + `container-only` rollback `7/7 PASS`; **APK `841` en emulador: `NOT_RUN`** |
| **4** | **Preparación Docker / ZimaOS (`linux/amd64`)** | **100%** | Imagen canónica `cb10dc36c6` construida (`canonical: true`), tarball SHA-256 verificado, upgrade en vivo + WSS/CSWSH + SSE + rollback seguro `--mode container-only` verificados; `published_to_ghcr: false` |
| **5** | **Certificación física (ZimaOS `192.168.31.69` + Android `26dfb91d`)** | **`0% NOT_RUN`** | `0/7` pasos físicos ejecutados (hardware físico no conectado / pendiente de operador) |

---

## 3. Riesgos Residuales y Límites Declarados Honestamente

1. **Restauración externa de `/config` (`--mode full-with-config`):** Un backup anterior de `/config/michi.db` puede revertir revocaciones Home, cambios de rol y seriales ocurridos tras el backup. Política obligatoria: usar **`--mode container-only`** por defecto y restringir `--mode full-with-config` a corrupción confirmada de SQLite con re-auditoría obligatoria de revocaciones.
2. **Checkout concurrente de Mobile durante Gradle lab:** Los 3 tests Gradle (`3/3 PASS`) corrieron sobre `/home/cristian/michi-music-mobile` en `HEAD c01631d9` con cambios locales no commiteados de OpenCode en el árbol de trabajo (sin modificación alguna por parte de Micro Server). Cuando OpenCode fije su commit final, los mismos 3 comandos Gradle son reproducibles en ~2 minutos contra `michi-micro-server:r1.7.3.2-cb10dc36c6`.
3. **Certificación física:** Pendiente de ejecución por el operador con ZimaOS (`192.168.31.69`) y Android (`26dfb91d`, APK `versionCode 841`).
