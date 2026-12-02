# Michi Micro Server — R1.7.3.2 Terminal E2E Handoff (OpenCode Lab v2 + Physical ZimaOS/Android)

- **Candidato Congelado Micro Server (`FROZEN_CANDIDATE`, preservado):** `michi-micro-server:r1.7.3.2-d8b9aaafa6` (`server_functional_sha: d8b9aaafa64b78b347ea49a86d1515c9db75d760`)
- **CI Remoto Verificado:** GitHub Actions Run **`46766172279`** (**`23/23 PASS`**, 0 fallos, 3 publish skipped)
- **Tarball OCI SHA-256:** `0e2cdc674e7f3bf28f70ef9363443fd4f8f7fe8ed44f75630cbe00c3f6d10754` (`224,925,696` bytes)
- **SHA Arnés de Laboratorio v2 (`LAB_ONLY` / `TEST_ONLY`):** `b8d74848bd06710829601c83d072ffe274143a2d` (`lab_fixture_version: r1.7.3.2-freeze-guard-v2`)
- **Manifiestos JSON Autoritativos (cero secretos):**
  - Freeze Handoff: `docs/interop/R1732_SERVER_FREEZE_HANDOFF.json`
  - Confianza TLS ZimaOS: `docs/interop/R1732_ZIMAOS_TLS_TRUST_HANDOFF.json`
- **Mobile Referenciado (solo lectura):** HEAD `6803bb0904d4e73bbd7b363078dd2eb8c4e2c53d`, funcional `b5e23e28c84699b83e9aebc6c6f422bfae709021`, pruebas `0f746a0d2ff8029ee8e0baf3adf9a9ff52eac089` (CI `46787606232` 9/9 PASS; APK `versionCode 851` con CA efímera de lab `3d2d904b...`)
- **Michi Link Pin:** `c21692c8a47e6d141df8d3a26fed619a1cc531ff` (`v1+r1.7.2+ml006-locked`)
- **Certificación física ZimaOS + Android:** **`NOT_RUN` (0 %)**

---

## 1. Procedimiento Reproducible para OpenCode (Casos Pendientes en Mobile sobre `d8b9aaafa6`)

### 1.1 Arranque del Laboratorio Aislado v2

```bash
python3 /home/cristian/michi-micro-server/scripts/r1732_opencode_lab_harness.py \
  --mode serve \
  --image michi-micro-server:r1.7.3.2-d8b9aaafa6 \
  --env-out /tmp/michi-r1732-lab.json
```

Puertos aislados (cero colisiones con ZimaOS `19090/19443`, cero escritura en `$HOME/MICHI-R172-TLS/ca.crt`):
- **Micro Server HTTP / HTTPS directo:** `http://127.0.0.1:19390` / `https://127.0.0.1:19743`
- **Proxy TCP transparente passthrough TLS (mismo cert/CA/SPKI extremo a extremo):** `https://127.0.0.1:19744`
- **API de control del orquestador de laboratorio (solo loopback `127.0.0.1`, externo a Micro Server):** `http://127.0.0.1:19689`
- **Salidas de audio canónicas pareadas (`scripts/receiver_sim.py`):**
  - Primaria (`standard`, seleccionada inicialmente): `http://127.0.0.1:19680` (`id: 550e8400-e29b-41d4-a716-446655440000`)
  - Secundaria (`hifi`, lista para switch): `http://127.0.0.1:19681` (`id: 550e8400-e29b-41d4-a716-446655440001`)
- **Audio sintético opcional más grande:** añadir `--aircat-duration-secs 90` (~12 MiB FLAC) o regular tasa en caliente con `POST /lab/tcp/throttle`.

### 1.2 Semántica Exacta y Receta AirCat Adversarial (Fase F)

**Semántica contractual verificada en `crates/michi-api/src/routes/v1/aircat.rs` (`d8b9aaafa6`):**
- **Unidad de streaming:** chunks de `64 KiB` (`AIRCAT_CHUNK_BYTES = 65536`) con revalidación en memoria (`is_member_revoked_in_memory`) antes de cada chunk y recheck durable SQLite cada `2 s` (`DB_REVOCATION_RECHECK_INTERVAL`).
- **Bytes ya en vuelo / buffers TCP:** bytes ya escritos al socket TLS antes de la revocación pueden llegar al cliente; en la siguiente frontera de `64 KiB`, el servidor aborta el cuerpo HTTP con `PermissionDenied` produciendo una descarga truncada (`recibidos < Content-Length`) que el cliente debe descartar (verificado en vivo: corte en `3,145,728 B < 3,402,072 B`).
- **Post-revocación:** toda nueva solicitud (`manifest`, `authorize`, `download` con grant vigente o sin usar, o reanudación `Range`) se rechaza inmediatamente con `401`/`403 MEMBER_REVOKED`.
- **Receta reproducible para OpenCode:**
  1. Fijar velocidad externa: `curl -X POST http://127.0.0.1:19689/lab/tcp/throttle -d '{"kbps": 256}'` y conectar Mobile a `https://127.0.0.1:19744` (mismo cert/SPKI que `:19743`).
  2. Iniciar descarga FLAC → verificar recepción parcial (`>64 KiB`) → cancelar desde Mobile o disparar corte TCP externo (`POST /lab/tcp/drop`).
  3. Reanudar con `Range: bytes=<offset>-` → comparar SHA-256 final contra `flac_sha256` en `/tmp/michi-r1732-lab.json`.
  4. Repetir con revocación en vuelo (`POST /api/v1/home/revoke` mientras el proxy limita a `192 KiB/s`) → confirmar truncado + rechazo `401/403` al reanudar y cleanup de archivo parcial.
  5. Para TOCTOU `409`: autorizar → `POST /lab/fixture/corrupt-flac` → descargar (esperar `409 FILE_REVISION_CHANGED`) → `POST /lab/fixture/restore` para dejar el fixture limpio.

### 1.3 Contrato Exacto de Michi Control y Handoff (Fase G)

- **Control remoto (`POST /api/v1/playback/control`):** `play`, `pause`, `resume`, `stop`, `next`, `previous`, `seek` (`position_ms`), `set_volume` (`volume` `0..100`), `repeat`, `shuffle` + cola REST (`/api/v1/queue/items`, `/api/v1/queue/items/{id}`). Exige salida seleccionada (`409 NO_OUTPUT_SELECTED` preservado).
- **Cambio de salida (`POST /api/v1/playback/output`):** alternar entre `{"kind":"receiver","id":"550e8400-e29b-41d4-a716-446655440000"}` y `{"kind":"receiver","id":"550e8400-e29b-41d4-a716-446655440001"}`.
- **Fallo y reconexión de receptor:** `POST http://127.0.0.1:19689/lab/receiver/fault` con `{"target":"primary","mode":"offline"}` y luego `{"target":"primary","mode":"reset"}`.
- **Handoff contractual (`POST /api/v1/playback/handoff`, alias `/api/v1/player/handoff` — distinto de un simple `play`):**
  - **Payload:** `{ "track_id": "<uuid>", "position_ms": 4200, "playing": true, "volume": 0.55, "playlist_id": null, "queue_position": null, "from_device": "<origin_device_id>" }`.
  - **Origen / Destino / Autoridad:** transfiere propiedad de reproducción desde `from_device` hacia el servidor (`"server"`) sobre el output actualmente seleccionado (`playback_output_selection`). No muta `homeId`, membresía ni grants AirCat.
  - **Punto de compromiso y confirmación:** resuelve pista y salida (`409 OUTPUT_REQUIRED` si falta salida cuando `playing=true`, `502 BAD_GATEWAY` si falla resolución de salida) → aplica volumen y ejecuta `playback_engine.play(track, sinks, description, position_ms)` (o `load_track` si `playing=false`) → emite `SyncMessage::handoff_request(from, "server")` → responde `200 {"status":"handoff_accepted","track_id":...,"position_ms":...,"playing":...}`. El estado `playing: true` converge en `GET /api/v1/playback/state` y eventos SSE.

### 1.4 Receta SSE y Recuperación con Identidad Persistente (Fase H)

1. Conectar cliente SSE de Mobile a `https://127.0.0.1:19744/api/v1/events/sse` (sin introducir WSS en Mobile).
2. Disparar evento real (`POST /api/library/scan` o comando Control).
3. Corte TCP determinista: `POST http://127.0.0.1:19689/lab/tcp/drop` → verificar reconexión SSE de Mobile.
4. Rotación R15-09: re-autenticar vía `POST /api/v1/auth/session` → verificar cierre del stream anterior y continuidad con el nuevo token.
5. Reinicio de contenedor preservando identidad (`/config` intacto): `POST http://127.0.0.1:19689/lab/server/restart` → confirmar `michi_id`, `michi_home_id`, SPKI y revocaciones idénticos + resincronización SSE.
6. Revocación en vivo (`POST /api/v1/home/revoke`) → confirmar cierre inmediato del SSE y rechazo en reconexión.

---

## 2. Separación Obligatoria de CA TLS y Checklist Físico (ZimaOS `192.168.31.69` + Android `26dfb91d`)

- **CA de laboratorio (`ca_scope: EPHEMERAL_LAB_ONLY_NOT_FOR_ZIMAOS`, `CN=MichiR1732LabCA`):** válida **exclusivamente** para pruebas locales Docker/emulador. **NO usar contra ZimaOS físico.**
- **CA física autoritativa de ZimaOS (`docs/interop/R1732_ZIMAOS_TLS_TRUST_HANDOFF.json`):** `/home/cristian/MICHI-R172-TLS/ca.crt` (`CN=Michi Lab Root CA`, PEM `43f51795d079d28788a7e597acbfdfb5c29f118b14d041f83ce86daeec931438`, DER `3d595303a8183e11d4f6e17f7c7086075bd99b2c226bce8ee0477cc16310d8a4`).
- **Acción previa obligatoria para OpenCode antes de la prueba física:** Compilar un APK debug ZimaOS dedicado embebiendo `/home/cristian/MICHI-R172-TLS/ca.crt` (manteniendo estándar/F-Droid/release sin CA privada).
- **Orden físico del operador:**
  1. Actualizar ZimaOS siguiendo `R1732_MICRO_SERVER_ZIMAOS_DEPLOYMENT.md` y confirmar `commit == d8b9aaafa64b78b347ea49a86d1515c9db75d760` con `--cacert /DATA/AppData/michi-r172-artifacts/ca.crt`.
  2. Instalar el APK debug ZimaOS dedicado en `26dfb91d` (`adb -s 26dfb91d install -r ...`).
  3. Validar descubrimiento LAN, QR Home + aprobación live, PIN live, AirCat FLAC + Range `206`, Control/Cola + handoff y revocación durable.

---

## 3. Política de Integración y Publicación

- **Draft PR #27** permanece abierto apuntando a `refactor/killcritic-interop-r1`.
- **HOLD** para merge y publicación GHCR hasta completar certificación integral de OpenCode (`PASS`) y certificación física del operador (`PASS`).
