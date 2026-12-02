# Michi Micro Server — R1.7.3.2 Cross-Repo Certification & Joint Freeze Status

- **Fecha de actualización:** `2026-12-01 UTC`
- **Candidato congelado de Micro Server:** `d8b9aaafa64b78b347ea49a86d1515c9db75d760` (`FROZEN_CANDIDATE`, CI Run `46766172279` **23/23 PASS**, imagen `michi-micro-server:r1.7.3.2-d8b9aaafa6`)
- **Regla §19 (Congelamiento y Separación de Responsabilidades):** Durante `R1.7.3.2 STABILITY LOCK KILLCRITIC` **no se repitió la suite Gradle de Mobile** sobre un árbol mutable ni se modificó `pitydah/michi-music-mobile`. La **certificación conjunta final** entre Mobile definitivo y el candidato congelado `d8b9aaafa6` corresponde a **OpenCode** utilizando `docs/interop/R1732_SERVER_FREEZE_HANDOFF.json` y `scripts/r1732_opencode_lab_harness.py`.

---

## 1. Matriz de Procedencia Exacta

| Componente | Identificador / SHA Completo | Estado / Notas de Procedencia |
|---|---|---|
| **Micro Server (candidato congelado)** | `d8b9aaafa64b78b347ea49a86d1515c9db75d760` | Rama `fix/r173-pairing-recovery` (Draft PR #27 → `refactor/killcritic-interop-r1`); CI Run `46766172279` **23/23 PASS** (3 publish skipped). |
| **Imagen Docker OCI (`linux/amd64`)** | `michi-micro-server:r1.7.3.2-d8b9aaafa6` | `canonical: true`, `dirty_reasons: []`, `image_id` / `oci_manifest_or_index_digest`: `sha256:48568dbed57a1b3c60e3e70a3635078a092808c008b3cd0dac05a2dd139e48ac`, `oci_config_digest`: `sha256:263cb279e108b66c60838c4011328900f82eb428877c5826edb3262c98161a75`, `published_repo_digest`: `null` (`published_to_ghcr: false`). |
| **Tarball OCI SHA-256** | `0e2cdc674e7f3bf28f70ef9363443fd4f8f7fe8ed44f75630cbe00c3f6d10754` | `target/release-evidence/michi-micro-server-r1.7.3.2-d8b9aaafa6-amd64.tar` (`224,925,696` bytes). |
| **Mobile Último Estado Conocido (solo lectura)** | HEAD `9aefe0371ff5b23ad5d0f82ee0b869879f0321cb`, funcional `a3bced8a02d5fbf587665e6b89e10339e776ca69` | PR #33 `fix/lote07-pairing-recovery`; CI código Run `46746783142` (`9/9 PASS`), CI docs Run `46757233378` (`9/9 PASS`). **Checkout local intacto, cero escrituras desde Micro Server.** |
| **APK Mobile Último Conocido (`app-normal-debug-labca.apk`)** | `5ff682d3b0160b3ee4aa35ac510f4532a0e9f6b2c04d28eb7d40188e757d41a1` (`org.michimusic.mobile.debug`, `versionCode 843`) | **NO ejecutado en emulador ni en dispositivo físico (`NOT_RUN`).** *(Supera al APK previo `versionCode 841`, también `NOT_RUN`.)* |
| **Michi Link Canónico (solo lectura)** | `c21692c8a47e6d141df8d3a26fed619a1cc531ff` | Contrato `v1+r1.7.2+ml006-locked` (intacto). |

---

## 2. Verificación Ejecutada sobre el Candidato Congelado `d8b9aaafa6`

1. **Laboratorios reproducibles de servidor sobre imagen congelada (`scripts/r1732_opencode_lab_harness.py --mode verify --image michi-micro-server:r1.7.3.2-d8b9aaafa6`):** **100% PASS**
   - **Fase G (Michi Control con salida real `scripts/receiver_sim.py`):** `play`, `seek`, `pause`, `resume`, `next`, `volume=62`, `queue` (`v1 -> v2`), `stop` + eventos SSE sin `NO_OUTPUT_SELECTED`.
   - **Fase H (AirCat adversarial):** `FLAC` (`3,402,072` B) y `MP3` (`1,002,357` B) SHA-256 bit-exacto (`transcoding=false`), aborto + Range `206` resume, replay refusal, expired intent `422`, active-transfer revocation refusal, TOCTOU file mismatch `409`.
   - **Fase I (SSE y resiliencia):** evento real, corte TCP + reconexión, rotación de token R15-09 cerrando SSE previo, revocación viva cerrando SSE + rechazo de reconexión, `docker restart` + resync preservando identidad y revocaciones.
2. **Certificación conjunta Mobile ↔ `d8b9aaafa6` (OpenCode):** **`READY_FOR_OPENCODE_CERTIFICATION` (pendiente de ejecución por OpenCode)**.
   - OpenCode puede levantar el entorno completo de laboratorio (Micro Server `d8b9aaafa6` + CA privada + fixture FLAC/MP3 + `receiver_sim.py` pareado + miembro Home enrolado) con un único comando:
     ```bash
     python3 scripts/r1732_opencode_lab_harness.py --mode serve --image michi-micro-server:r1.7.3.2-d8b9aaafa6
     ```

---

## 3. Registro Histórico (Corrida Previa sobre `cb10dc36c6` — Superado)

Con fines de trazabilidad histórica (sin sustituir la certificación final contra `d8b9aaafa6`), el 2026-12-01 14:05–14:07 -03 se ejecutó la suite Gradle JVM/Robolectric contra la imagen histórica `michi-micro-server:r1.7.3.2-cb10dc36c6` (anterior al parche SQLite `517`):

| Test Real de Mobile (Corrida Histórica contra `cb10dc36c6`) | JUnit XML (`tests / skipped / failures`) | Tiempo |
|---|---|---|
| `org.michimusic.link.M71LabMicroTest` | `1 / 0 / 0 (PASS)` | `0.786s` |
| `org.michimusic.mobile.devices.home.M71HomeLabTest` | `1 / 0 / 0 (PASS)` | `4.993s` |
| `org.michimusic.mobile.sync.R1732PinLabTest` | `1 / 0 / 0 (PASS)` | `0.438s` |

*(Esa corrida histórica corrió sobre `/home/cristian/michi-music-mobile` en `HEAD c01631d9` mientras OpenCode iteraba hacia `9aefe037`/`a3bced8a`; no sustituye la corrida conjunta definitiva de OpenCode contra el candidato congelado `d8b9aaafa6`.)*

---

## 4. Separación Honesta de Niveles de Verificación

| Nivel | Estado | Evidencia / Motivo |
|---|---|---|
| **Laboratorios en vivo sobre imagen congelada `d8b9aaafa6` (Control + AirCat + SSE + Upgrade/Rollback)** | **PASS (100%)** | `scripts/r1732_opencode_lab_harness.py --mode verify` + Fases F/O sobre `michi-micro-server:r1.7.3.2-d8b9aaafa6`. |
| **Certificación conjunta Mobile (`9aefe037` / `a3bced8a`) ↔ `d8b9aaafa6`** | **`PENDING_OPENCODE`** | Asignada a OpenCode contra el candidato congelado usando `docs/interop/R1732_SERVER_FREEZE_HANDOFF.json` (§19). |
| **APK Android (`versionCode 841` o `versionCode 843`) en emulador Android** | **`NOT_RUN`** | No se ejecutó emulador Android en este entorno; jamás se presenta Gradle JVM ni pruebas de servidor como ejecución de APK. |
| **Certificación física ZimaOS (`192.168.31.69`) + Android (`26dfb91d`)** | **`NOT_RUN` (`0%`)** | Hardware físico no conectado (`BLOCKED_HARDWARE`) y despliegue físico prohibido sin ejecución explícita del operador. |
