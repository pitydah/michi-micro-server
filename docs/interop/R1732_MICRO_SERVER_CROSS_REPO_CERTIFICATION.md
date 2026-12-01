# Michi Micro Server — R1.7.3.2 Final Closure Cross-Repo Certification Report

- **Fecha de ejecución:** 2026-12-01 UTC (2026-12-01 14:05–14:26 -03)
- **Entorno de ejecución:** Contenedor Docker aislado (`--network host`) en Linux x86_64 (`PC`), CA privada de laboratorio (EC P-256, SAN `IP:127.0.0.1,DNS:localhost`, pin SPKI real). **ZimaOS físico (`192.168.31.69`) y Android físico (`26dfb91d`) NO tocados (`NOT_RUN`).**

---

## 1. Matriz de Procedencia Exacta

| Componente | Identificador / SHA Completo | Notas de procedencia |
|---|---|---|
| **Micro Server (código + binario OCI)** | `cb10dc36c67da7e3058f7a5b623facec877bb714` | Rama `fix/r173-pairing-recovery`; verificado en vivo vía `GET /api/v1/server/info` (`commit == cb10dc36c67da7e3058f7a5b623facec877bb714`). |
| **Imagen Docker OCI (`linux/amd64`)** | `michi-micro-server:r1.7.3.2-cb10dc36c6` | `canonical: true`, `dirty_reasons: []`, `image_id` / `oci_manifest_or_index_digest`: `sha256:d6704f689479c19f60219596ea721ae576ce21f591b4e8a8c4057a02ac6971c7`; `oci_config_digest`: `sha256:96db400b72011f6eff2f0b863253b54d9188c96ad5dab3f9417c4db3c5a87e99`; `published_repo_digest`: `null` (`published_to_ghcr: false`). |
| **Tarball OCI SHA-256** | `811b648862378f891162151f63f314d8f9f889c28437ff40ff6c4daccf8a1f90` | `target/release-evidence/michi-micro-server-r1.7.3.2-cb10dc36c6-amd64.tar` (`224,867,328` bytes). |
| **Mobile Definitivo (solo lectura)** | HEAD `c01631d9ec088e4a21534214fa0a93b4b3255d40`, código funcional `b5c9af5f2dd4f2914c15d400b38df9e1322f0c9b` | PR #33 `fix/lote07-pairing-recovery` (commits `62a4e6d0` + `b5c9af5f`, CI código Run `46544195795` 9/9 PASS, CI docs Run `46548541776` 9/9 PASS). Nota transparente: durante la ejecución Gradle del 2026-12-01 14:05–14:07 -03, el checkout local de solo lectura `/home/cristian/michi-music-mobile` tenía cambios concurrentes no commiteados de OpenCode sobre `c01631d9` (que ampliaron `M71HomeLabTest` con AirCat FLAC + Control + SSE y `R1732PinLabTest` con PIN erróneo + 429); Micro Server jamás modificó Mobile. |
| **APK Mobile Definitivo (`app-normal-debug-labca.apk`)** | `09bdb91f4f23b09ea7b29d0d5035790702d7a25838e3d58ffb26d63624ed52d3` (`org.michimusic.mobile.debug`, `versionCode 841`) | Artefacto definitivo publicado por OpenCode para el baseline `c01631d9`/`b5c9af5f`. **NO ejecutado en emulador ni en teléfono físico (`NOT_RUN`).** *(Reemplaza completamente al APK previo `versionCode 839`.)* |
| **Michi Link Canónico (solo lectura)** | `c21692c8a47e6d141df8d3a26fed619a1cc531ff` | Contrato `v1+r1.7.2+ml006-locked` (intacto). |

---

## 2. Resultados Reales de Certificación Cruzada (Cliente Kotlin de Producción ↔ Contenedor Docker `cb10dc36c6`)

### 2.1 Suite Oficial de Laboratorio Mobile (Gradle JVM / Robolectric — NO ejecución de APK)

Ejecutada contra el contenedor Docker vivo `michi-micro-server:r1.7.3.2-cb10dc36c6` con TLS real + CA privada + SPKI pin real + verificación estricta de `commit == cb10dc36c67da7e3058f7a5b623facec877bb714`:

| Test Real de Mobile | Comando Exacto | JUnit XML (`tests / skipped / failures`) | Tiempo | Flujo Verificado en Vivo |
|---|---|---|---|---|
| `org.michimusic.link.M71LabMicroTest` | `./gradlew :michi-link-client:testDebugUnitTest --tests "org.michimusic.link.M71LabMicroTest" --rerun-tasks` | **1 / 0 / 0 (PASS)** | `0.786s` | `GET /api/v1/server/info` (SHA exacto `cb10dc36c6...`), QR legacy `{michi:"v1",url,code}`, `POST /api/v1/pair/qr/:code/claim` (`client_device_id` ignorado, `device_id` autoritativo servidor), `GET /api/v1/playback/state`. |
| `org.michimusic.mobile.devices.home.M71HomeLabTest` | `./gradlew :app:testNormalDebugUnitTest --tests "org.michimusic.mobile.devices.home.M71HomeLabTest" --rerun-tasks` | **1 / 0 / 0 (PASS)** | `4.993s` | `HomeEnrollmentCoordinator` real + Ed25519 + OkHttp SPKI pin: enrollment → approve → auth → **AirCat manifest + signed grant + replay refusal + `AirCatSignedGrantSecurity.verify` (firma/nonce/pin) + descarga FLAC bit-exacta SHA-256** → **Michi Control** (`getPlaybackState`, `NO_OUTPUT_SELECTED` honesto en `play_track` sin salida pareada, `setVolume(35)` convergido, `stop`) → **SSE live** (`CONNECTED` → `scan_start`/`scan_done` → revocación admin cerrando el stream SSE en vivo) → rechazo inmediato post-revocación en AirCat y `getPlaybackState`. |
| `org.michimusic.mobile.sync.R1732PinLabTest` | `./gradlew :app:testNormalDebugUnitTest --tests "org.michimusic.mobile.sync.R1732PinLabTest" --rerun-tasks` | **1 / 0 / 0 (PASS)** | `0.438s` | `GET /api/v1/server/info` (SHA exacto `cb10dc36c6...`), `POST /api/v1/pair/start` (`ED25519_CHALLENGE`), rechazo de PIN erróneo (`PAIRING_PIN_MISMATCH`), `pairConfirm` con PIN real admin HTTPS, rechazo de replay single-use y `429 RateLimited(retryAfterSeconds = 60)`. |

### 2.2 Verificación Complementaria en Contenedor Docker Vivo (`cb10dc36c6`)

1. **Upgrade en vivo + Matriz WSS/CSWSH:** Upgrade `r1.7.3.2-64d831a142` → `r1.7.3.2-cb10dc36c6` preservando `michi_id`, `michi_home_id` y `tls_spki_sha256`; WSS same-origin HTTPS `101`, cross-origin `403 CSWSH_ORIGIN_MISMATCH`, `http://` sobre HTTPS `403 CSWSH_ORIGIN_MISMATCH`, cookie válida + Bearer inválido + cross-origin `401` (cero fallback a cookie) — **PASS**.
2. **AirCat FLAC Original + Range Resume `206` + Mutaciones de Cola + Rollback Seguro `--mode container-only`:**
   - 2 archivos FLAC reales escaneados, Home enrollment/auth Ed25519, AirCat full download (`200`, `39,039 B`, SHA-256 bit-exacto), AirCat Range resume (`206 Partial Content`, `Content-Range: bytes 4096-39038/39039`, `34,943 B` exactos), replay refusal en `/api/v1/aircat/authorize`.
   - Cola Michi Control: `POST /api/v1/queue/items` (2 pistas, `queue_version=1`) → `DELETE /api/v1/queue/items/{id}` (`queue_version=2`, 1 pista).
   - Revocación Home → rechazo inmediato (`401`) en AirCat y Queue → rollback seguro **`--mode container-only`** → SQLite `/config/michi.db` preserva `home_revocations` y el miembro revocado continúa rechazado con `403 MEMBER_REVOKED` — **PASS**.

---

## 3. Separación Honesta de Niveles de Verificación

| Nivel | Estado | Evidencia / Motivo |
|---|---|---|
| **Cliente Kotlin de producción en Gradle JVM/Robolectric ↔ Contenedor Docker `cb10dc36c6`** | **PASS (`3/3`, `skipped=0`)** | `M71LabMicroTest`, `M71HomeLabTest`, `R1732PinLabTest` ejecutados con TLS/SPKI/FLAC/SSE reales. |
| **APK Android (`versionCode 841`) en emulador Android** | **`NOT_RUN`** | No se ejecutó emulador Android en este entorno; jamás se presenta Gradle JVM como ejecución de APK. |
| **Certificación física ZimaOS (`192.168.31.69`) + Android (`26dfb91d`, APK `841`)** | **`NOT_RUN` (`0%`)** | Teléfono no conectado (`BLOCKED_HARDWARE`) y despliegue físico prohibido sin ejecución explícita del operador. |
