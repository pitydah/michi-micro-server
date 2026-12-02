# Michi Micro Server — R1.7.3.2 E2E Handoff (OpenCode Joint Lab + Physical ZimaOS/Android Certification)

- **Candidato Congelado Micro Server:** `FROZEN_CANDIDATE` — `michi-micro-server:r1.7.3.2-d8b9aaafa6` (`git_revision: d8b9aaafa64b78b347ea49a86d1515c9db75d760`)
- **CI Remoto Verificado:** GitHub Actions Run **`46766172279`** (**`23/23 PASS`**, 0 fallos, 3 publish skipped)
- **Tarball OCI SHA-256:** `0e2cdc674e7f3bf28f70ef9363443fd4f8f7fe8ed44f75630cbe00c3f6d10754` (`224,925,696` bytes)
- **Manifiesto JSON Autoritativo para OpenCode:** `docs/interop/R1732_SERVER_FREEZE_HANDOFF.json`
- **Mobile Referenciado (solo lectura):** HEAD `9aefe0371ff5b23ad5d0f82ee0b869879f0321cb`, funcional `a3bced8a02d5fbf587665e6b89e10339e776ca69` (PR #33; CI código `46746783142` 9/9 PASS, CI docs `46757233378` 9/9 PASS)
- **Mobile APK Último Conocido (`app-normal-debug-labca.apk`, `org.michimusic.mobile.debug`, `versionCode 843`):** SHA-256 `5ff682d3b0160b3ee4aa35ac510f4532a0e9f6b2c04d28eb7d40188e757d41a1` (**`NOT_RUN`**)
- **Michi Link Pin:** `c21692c8a47e6d141df8d3a26fed619a1cc531ff` (`v1+r1.7.2+ml006-locked`)
- **Estado de certificación física:** **`NOT_RUN` (0%)**

---

## 1. Handoff Inmediato para OpenCode (Certificación Conjunta contra `d8b9aaafa6`)

1. Leer `docs/interop/R1732_SERVER_FREEZE_HANDOFF.json` (fuente única de verdad de SHAs, digests, puertos y contratos de laboratorio; cero secretos).
2. Verificar integridad del tarball si se carga desde disco:
   ```bash
   (cd target/release-evidence && sha256sum -c michi-micro-server-r1.7.3.2-d8b9aaafa6-amd64.tar.sha256)
   docker load -i target/release-evidence/michi-micro-server-r1.7.3.2-d8b9aaafa6-amd64.tar
   ```
3. Levantar laboratorio completo reproducible (Micro Server `d8b9aaafa6` en HTTP `19390` / HTTPS `19743` con CA efímera + `scripts/receiver_sim.py` pareado en `19680` + biblioteca FLAC 3.40 MiB / MP3 1.00 MiB):
   ```bash
   python3 scripts/r1732_opencode_lab_harness.py \
     --mode serve \
     --image michi-micro-server:r1.7.3.2-d8b9aaafa6
   ```
   *(El harness genera credenciales, PIN y CA efímeros por ejecución y emite el resumen JSON de endpoints y ruta del `ca.crt` efímero.)*
4. Para re-ejecutar el autochequeo completo de servidor (Fases G/H/I):
   ```bash
   python3 scripts/r1732_opencode_lab_harness.py \
     --mode verify \
     --image michi-micro-server:r1.7.3.2-d8b9aaafa6
   ```

---

## 2. Checklist Físico del Operador (ZimaOS `192.168.31.69` + Android `26dfb91d`)

1. **Actualizar ZimaOS** siguiendo `R1732_MICRO_SERVER_ZIMAOS_DEPLOYMENT.md` y confirmar `commit == d8b9aaafa64b78b347ea49a86d1515c9db75d760` en `https://192.168.31.69:19443/api/v1/server/info`.
2. **Instalar APK definitivo (`versionCode 843`) sin pérdida de datos** en `26dfb91d`:
   ```bash
   sha256sum app-normal-debug-labca.apk   # debe coincidir con 5ff682d3b0160b3ee4aa35ac510f4532a0e9f6b2c04d28eb7d40188e757d41a1
   adb -s 26dfb91d install -r app-normal-debug-labca.apk
   ```
3. **Descubrimiento LAN real:** Abrir Michi Devices en Wi-Fi LAN y verificar descubrimiento automático (`_michi-link._tcp.local.` / Whisker `224.0.0.167:53318`) sin ingresar IP manual.
4. **Home QR + Aprobación live sin refresco manual:**
   - Abrir WebUI HTTPS `https://192.168.31.69:19443/` → iniciar sesión admin → generar QR Home.
   - Escanear desde Mobile → verificar que la solicitud pendiente aparece automáticamente en WebUI vía `wss://` (sin inanición bajo ráfagas y sin fuga post-logout).
   - Aprobar en WebUI → verificar que Mobile pasa a `PAIRED` y `CONNECTED` tras operación protegida (`/api/v1/playback/state`).
5. **PIN en vivo (`SERVER_CODE` / `ED25519_CHALLENGE`):** Probar inicio de sesión PIN, confirmar rechazo de PIN incorrecto (`PAIRING_PIN_MISMATCH`), confirmación single-use, ausencia de PIN tras cerrar sesión WebUI y `429 Retry-After: 60` si se excede el límite.
6. **AirCat transferencia real:** Autorizar y descargar un archivo FLAC original real a Mobile verificando SHA-256 bit-exacto (`transcoding=false`), reanudación `Range` `206` y corte inmediato al revocar.
7. **Michi Control / Cola + Revocación durable:** Probar control de volumen/cola y revocar el teléfono en WebUI → confirmar cierre inmediato del canal SSE y rechazo inmediato de AirCat y Control sin resurrección ni errores transitorios SQLite. Si requiere rollback, usar **`--mode container-only`** por defecto para preservar las revocaciones Home en SQLite.

---

## 3. Política de Integración y Publicación (Post-Certificación)

- **PR #27** permanece en estado Draft apuntando a `refactor/killcritic-interop-r1`.
- **No cambiar destino a `main`, no hacer merge y no publicar en GHCR** hasta completar:
  1. Certificación conjunta de OpenCode contra el candidato congelado `d8b9aaafa6` (`PASS`).
  2. Certificación física del operador (ZimaOS `192.168.31.69` + Android `26dfb91d` con APK `versionCode 843`, `PASS`).
- `docs/interop/patches/r1731_webui_visual_only.patch` se mantiene intacto para la línea visual separada.
