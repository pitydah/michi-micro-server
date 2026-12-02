# Michi Micro Server — R1.7.3.2 Operational E2E Lab Guide & Handoff (Freeze Guard v2.1)

> **Guía operacional autocontenida para OpenCode (§6–§10):** permite iniciar, identificar, controlar, resetear y detener el laboratorio aislado de Micro Server sin reconstruir el servidor congelado, y clasifica cualquier defecto que aparezca durante la certificación pendiente de Mobile.

- **Candidato Funcional Congelado (`FROZEN_CANDIDATE`, preservado):** `d8b9aaafa64b78b347ea49a86d1515c9db75d760` (`michi-micro-server:r1.7.3.2-d8b9aaafa6`, CI Run `46766172279` **23/23 PASS**, tarball SHA-256 `0e2cdc674e7f3bf28f70ef9363443fd4f8f7fe8ed44f75630cbe00c3f6d10754`)
- **Arnés de Laboratorio Freeze Guard v2.1 (`LAB_ONLY`):** `scripts/r1732_opencode_lab_harness.py` (`lab_harness_sha: d32df39b9f76c52182ea1cd6e442989f5cff59bb`, `lab_fixture_version: r1.7.3.2-freeze-guard-v2.1`)
- **Manifiestos JSON autoritativos (cero secretos):**
  - `docs/interop/R1732_SERVER_FREEZE_HANDOFF.json`
  - `docs/interop/R1732_ZIMAOS_TLS_TRUST_HANDOFF.json`

---

## 1. Arranque Operacional, Identificación de Instancia y Ciclo de Vida (Fase C)

### 1.1 Dependencias y Comando de Arranque

- **Dependencias en host:** Docker (`michi-micro-server:r1.7.3.2-d8b9aaafa6` cargada), `python3` con `blake3` y `cryptography`, `openssl`, `ffmpeg`, `curl`.
- **Arranque autónomo desde OpenCode (preflight automático de puertos; nunca mata contenedores ajenos):**
  ```bash
  python3 /home/cristian/michi-micro-server/scripts/r1732_opencode_lab_harness.py \
    --mode serve \
    --image michi-micro-server:r1.7.3.2-d8b9aaafa6 \
    --env-out /tmp/michi-r1732-lab.json
  ```
- **Readiness y archivo efímero (`/tmp/michi-r1732-lab.json`, permisos `0600`, excluido de Git):**
  - El laboratorio está listo cuando aparece `/tmp/michi-r1732-lab.json` (y `curl -fsS --cacert <ca_cert_path> https://127.0.0.1:19743/health/ready` devuelve `200`).
  - Campos clave emitidos:
    - `lab_instance_id`: identificador único de esta ejecución (`r1732-lab-YYYYMMDDTHHMMSSZ-<hex8>`).
    - `ca_scope`: `"EPHEMERAL_LAB_ONLY_NOT_FOR_ZIMAOS"`, `ca_bound_to_instance_id == lab_instance_id`, `ca_cert_path`, `ca_pem_sha256`, `ca_der_sha256`, `server_san` (`IP:127.0.0.1`, `DNS:localhost`, `IP:10.0.2.2`, `IP:<LAN>`), `tls_spki_sha256`.
    - `https_url`: `https://127.0.0.1:19743` (directo).
    - `aircat_proxy_url` (`https_proxy_url`): `https://127.0.0.1:19744` (proxy TCP passthrough TLS para AirCat; **sin terminación TLS**, mismo cert/CA/SPKI).
    - `sse_proxy_url`: `https://127.0.0.1:19745` (proxy TCP passthrough TLS **aislado** para SSE; nunca afectado por cortes de AirCat).
    - `lab_control_url`: `http://127.0.0.1:19689` (solo loopback `127.0.0.1`, externo a Micro Server).
    - `michi_id`, `michi_home_id`, `server_boot_id`, `receiver_output_id` (`550e8400-...0000`), `receiver_secondary_output_id` (`550e8400-...0001`), `flac_sha256`, `mp3_sha256`, `stop_command` (`kill -TERM <pid>`).
- **Regla estricta de CA por instancia:** Si se compila un APK lab-CA contra `ca_cert_path`, ese APK pertenece **exclusivamente** a ese `lab_instance_id`.
  - **Reinicio de Micro Server dentro del arnés (`POST /lab/server/restart`):** conserva `/config`, `michi_id`, `michi_home_id`, CA de instancia, SPKI, catálogo y revocaciones (cambia únicamente `server_boot_id`).
  - **Reset entre escenarios (`POST /lab/reset`):** restaura fixtures FLAC/MP3, pone throttle a `0`, limpia fallos de ambos receptores, detiene reproducción y re-selecciona salida primaria **sin cambiar `lab_instance_id` ni la CA**.
  - **Reinicio completo del arnés (`kill -TERM <pid>` + nueva ejecución):** crea un **nuevo `lab_instance_id`**, **nueva identidad** y **nueva CA** — invalida cualquier APK o evidencia TLS ligada a la instancia anterior.
- **Cómo enrolar un miembro Home de prueba desde Mobile:** escanear `home_qr` de `/tmp/michi-r1732-lab.json` (o ejecutar `POST /api/v1/home/enrollment/challenge` → `/request` → aprobar con `admin_token` vía `POST /api/v1/home/enrollment/{id}/approve` → autenticar con `POST /api/v1/auth/challenge` + `POST /api/v1/auth/session`).
- **Detención selectiva:** ejecutar el `stop_command` (`kill -TERM <pid>`) registrado en `/tmp/michi-r1732-lab.json`; elimina únicamente el contenedor etiquetado con `org.michi.lab.instance_id` y el directorio temporal.

---

## 2. Procedimientos AirCat Adversarial (Fase D)

### 2.1 Semántica Contractual de `Range`, Grants y Nonces (D3)
- **`POST /api/v1/aircat/authorize` (`clientNonceBase64Url`):** estrictamente **single-use** por `(destinationMichiId, clientNonceBase64Url)` → reenvío devuelve `409 NONCE_REPLAY`.
- **`X-Michi-AirCat-Grant`:** válido hasta `expiresAtMillis` (`<= 10 min`) dentro de la misma ejecución del servidor (snapshot en memoria `AirCatProducerSecurityState`).
  - Para **reanudar tras interrupción TCP** mientras el grant no haya expirado, el miembro siga activo y el archivo no haya cambiado: enviar `GET /api/v1/aircat/download/{remote_id}` con el mismo `X-Michi-AirCat-Grant` y `Range: bytes=<offset>-` (opcionalmente `If-Range: <strong_etag>`) → servidor responde **`206 Partial Content`**, `Content-Range: bytes <start>-<end>/<total>`, `Content-Length: <restante>`, `ETag`, `Cache-Control: no-store, no-transform`, `X-Michi-AirCat-Authorized-Grant-SHA256`.
  - Si el grant expiró (`403 GRANT_EXPIRED`) o el servidor reinició (snapshot en memoria limpiado → `403`/`404`/`409`): Mobile debe negociar un nuevo `manifest` + `authorize` con **nuevo `clientNonceBase64Url` y `transferId`**.
  - Rango inválido: `416 Range Not Satisfiable` (`Content-Range: bytes */<file_len>`).

### 2.2 Semántica de Revocación Activa (D4)
- Revalidación en memoria (`is_member_revoked_in_memory`) antes de cada chunk de **`64 KiB`** (`AIRCAT_CHUNK_BYTES = 65536`) + recheck SQLite cada `2 s`.
- Bytes ya escritos al buffer TCP/TLS pueden llegar tras la revocación; en la siguiente frontera de `64 KiB`, el servidor aborta el cuerpo con `PermissionDenied` (evidencia verificada en vivo: `3,145,728 B < 3,402,072 B`). Todo nuevo request o `Range` resume posterior se rechaza inmediatamente con `401`/`403 MEMBER_REVOKED`.

### 2.3 Secuencia Reproducible para OpenCode
1. **Cancelación y corte TCP aislados de SSE:** conectar AirCat a `https://127.0.0.1:19744` y SSE a `https://127.0.0.1:19745`.
   - Throttle: `curl -X POST http://127.0.0.1:19689/lab/tcp/throttle -d '{"channel":"aircat","kbps":256}'` (o iniciar el arnés con `--aircat-duration-secs 90` para ~12 MiB FLAC).
   - Iniciar descarga en Mobile → confirmar recepción parcial (`>64 KiB`) → cancelar desde Mobile o disparar `POST /lab/tcp/drop {"channel":"aircat"}` (SSE en `:19745` permanece intacto).
   - Quitar throttle (`{"channel":"aircat","kbps":0}`), reanudar con `Range: bytes=<offset>-` (`206`) y verificar SHA-256 bit-exacto (`transcoding=false`).
2. **Revocación mid-stream:** limitar `{"channel":"aircat","kbps":192}` → iniciar descarga → tras recibir `>= 64 KiB`, ejecutar `POST /api/v1/home/revoke` → verificar truncado, descarte de archivo parcial y rechazo `401`/`403` al intentar reanudar.
3. **TOCTOU archivo modificado (D5):** autorizar → `POST /lab/fixture/corrupt-flac` → descargar (esperar `409 FILE_REVISION_CHANGED`) → `POST /lab/fixture/restore` (restaura SHA-256 original sin tocar música real).

---

## 3. Procedimientos Michi Control y Matriz de 8 Casos de Handoff (Fase E)

> **Separación contractual:** cambiar entre `receiver_sim` `standard` (`19680`) y `hifi` (`19681`) verifica cambio de salida del servidor; **no** sustituye la reproducción Android de origen de Mobile en un handoff Mobile→servidor.

- **Endpoint handoff:** `POST /api/v1/playback/handoff` (alias `/api/v1/player/handoff`).
- **Payload:** `{ "track_id": "<uuid>", "position_ms": 4200, "playing": true, "volume": null, "playlist_id": null, "queue_position": null, "from_device": "<mobile_device_id>" }`.
- **Nota empírica importante del servidor congelado `d8b9aaafa6`:** en `handoff_handler`, si `volume` no es `null`, se invoca `playback_engine.set_volume()` antes de `play()`. Si la reproducción acaba de detenerse (`NoActiveSession` en el sink previo), enviar `volume` no-nulo devuelve `500 ALL_OUTPUTS_FAILED`. En handoff en frío o post-`stop`, omitir `volume` (o `null`) y ajustar volumen luego con `POST /api/v1/playback/control {"command":"set_volume"}`.

| # | Caso de Matriz Handoff / Control | Precondición en Arnés v2.1 | Observable Exacto en `d8b9aaafa6` |
|---|---|---|---|
| 1 | **Handoff aceptado** | Salida seleccionada y online (`primary` o `secondary`) | `200 {"status":"handoff_accepted","track_id":...}`, `GET /api/v1/playback/state` converge a `playing: true` + eventos SSE |
| 2 | **Rechazado sin output** | Sin salida seleccionada (`playing: true`) | `409 {"error":{"code":"OUTPUT_REQUIRED"}}` (en `play` regular: `409 NO_OUTPUT_SELECTED`) |
| 3 | **Destino indisponible** | `POST /lab/receiver/fault {"target":"secondary","mode":"offline"}` (sin sesión previa) | `500 {"error":{"code":"OUTPUT_UNAVAILABLE"}}`; seleccionar ID no pareado devuelve `400` |
| 4 | **Fallo durante reproducción** | `offline` / `network_drop` mientras reproduce | Degradación de sesión/heartbeat en receptor hasta recuperación |
| 5 | **Respuesta tardía** | `POST /lab/receiver/fault {"target":"secondary","mode":"latency","latency_ms":350}` | `200 handoff_accepted` tras latencia controlada sin corrupción de estado |
| 6 | **Cambio de output** | `stop` → `POST /api/v1/playback/output {"kind":"receiver","id":"550e8400-...0001"}` | `200 status=output_selected`, handoff/play fluye al receptor Hi-Fi |
| 7 | **Revocación** | `POST /api/v1/home/revoke` del miembro | `401`/`403` inmediato en `handoff` y `control` |
| 8 | **Recuperación** | `POST /lab/reset` | Restaura receptores/fixtures, selecciona `primary` y siguiente `handoff` responde `200` + `playing: true` |

---

## 4. Procedimientos SSE, Reautenticación Home y Reinicio (Fase F)

- **Mecanismo exclusivo de renovación para clientes Home (Mobile):** `POST /api/v1/auth/challenge` + `POST /api/v1/auth/session` con membresía Ed25519 (rotación single-session R15-09 que cierra el stream SSE previo). **Nunca usar `/api/auth/login` (admin WebUI) ni refresh legacy como sustituto para Mobile. Nunca introducir WSS en Mobile.**
- **Secuencia reproducible:**
  1. Conectar Mobile SSE a `https://127.0.0.1:19745/api/v1/events/sse` (canal aislado).
  2. Evento real: disparar `POST /api/library/scan` (o comando Control) y verificar entrega en Mobile.
  3. Corte TCP + reconexión: `POST /lab/tcp/drop {"channel":"sse"}` → verificar reconexión automática de Mobile.
  4. Reautenticación Home (R15-09): renovar token vía `/api/v1/auth/challenge` + `/api/v1/auth/session` → verificar cierre del SSE anterior y continuidad con token nuevo.
  5. Reinicio Docker preservando identidad: `POST /lab/server/restart` → verificar nuevo `server_boot_id`, **idénticos** `michi_id`, `michi_home_id`, CA de instancia, SPKI, catálogo y revocaciones, y **entrega de eventos SSE nuevos** tras reconectar.
  6. Revocación en vivo: `POST /api/v1/home/revoke` → cierre inmediato del SSE y rechazo en reconexión.

---

## 5. Protocolo de Diagnóstico Independiente de Defectos (Fase G)

Si OpenCode reporta un fallo contra `d8b9aaafa6`, exigir evidencia mínima: SHA Mobile, SHA servidor (`d8b9aaafa6`), SHA arnés (`d32df39b`), `lab_instance_id`, escenario, endpoint, HTTP status, código contractual, logs saneados, esperado vs obtenido y pasos de reproducción. Clasificar estrictamente en:
`MOBILE_DEFECT` | `SERVER_DEFECT` | `LAB_FIXTURE_DEFECT` | `CONTRACT_MISMATCH` | `INFRASTRUCTURE_FAILURE` | `UNSUPPORTED_CAPABILITY` | `INSUFFICIENT_EVIDENCE`.
Solo un `SERVER_DEFECT` reproducido autoriza invalidar `FROZEN_CANDIDATE`.
