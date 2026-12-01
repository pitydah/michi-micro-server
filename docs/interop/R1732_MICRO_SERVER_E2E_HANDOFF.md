# Michi Micro Server — R1.7.3.2 E2E Handoff (ZimaOS + Android Physical Certification)

- **Micro Server Imagen Canónica:** `michi-micro-server:r1.7.3.2-64d831a142` (`git_revision`: `64d831a1425ae7dfeb70c2094a0172502c9984f9`)
- **Tarball SHA-256:** `318df52493131ce35bd1374ce84a57e354c1f9dcab42c999d68d4a4a6cc211cf`
- **Mobile APK R1.7.3.2 (`app-normal-debug-labca.apk`, `versionCode 839`):** `9eabd39937c496fe818a14205a2deaf0ded32d95e8cde42f9378989072bc35cd`
- **Michi Link Pin:** `c21692c8a47e6d141df8d3a26fed619a1cc531ff` (`v1+r1.7.2+ml006-locked`)
- **Estado de certificación física:** **`NOT_RUN` (0%)**

---

## 1. Checklist Físico del Operador (ZimaOS `192.168.31.69` + Android `26dfb91d`)

1. **Actualizar ZimaOS** siguiendo `R1732_MICRO_SERVER_ZIMAOS_DEPLOYMENT.md` y confirmar `commit == 64d831a1425ae7dfeb70c2094a0172502c9984f9` en `https://192.168.31.69:19443/api/v1/server/info`.
2. **Instalar APK sin pérdida de datos** en `26dfb91d`:
   ```bash
   adb -s 26dfb91d install -r build/verification/lote0732-apk/app-normal-debug-labca.apk
   ```
3. **Descubrimiento LAN real:** Abrir Michi Devices en Wi-Fi LAN y verificar descubrimiento automático (`_michi-link._tcp.local.` / Whisker `224.0.0.167:53318`) sin ingresar IP manual.
4. **Home QR + Aprobación live sin refresco manual:**
   - Abrir WebUI HTTPS `https://192.168.31.69:19443/` → iniciar sesión admin → generar QR Home.
   - Escanear desde Mobile → verificar que la solicitud pendiente aparece automáticamente en WebUI vía `wss://` (ahora con `refreshHomeEnrollmentRequests` cableado y debounce seguro).
   - Aprobar en WebUI → verificar que Mobile pasa a `PAIRED` y luego `CONNECTED` tras operación protegida (`/api/v1/playback/state`).
5. **PIN en vivo (`SERVER_CODE` / `ED25519_CHALLENGE`):** Probar inicio de sesión PIN y confirmar que el PIN aparece automáticamente en WebUI sin pulsar refrescar, y desaparece al cancelar/confirmar/expirar (sin respuestas fuera de orden).
6. **AirCat transferencia real:** Autorizar y descargar un archivo FLAC/original real a Mobile verificando SHA-256 idéntico (`transcoding=false`) y corte inmediato al revocar.
7. **Revocación durable:** Revocar el teléfono en WebUI → confirmar corte inmediato de SSE y rechazo inmediato de operaciones protegidas sin resurrección.

---

## 2. Propuesta de Integración Separada (§19 — Post-Certificación Física)

- **PR #27** permanece en estado Draft apuntando a `refactor/killcritic-interop-r1` para preservar trazabilidad completa.
- **No cambiar destino arbitrariamente a `main`** ni publicar en GHCR hasta que:
  1. Concluya en verde el CI de GitHub Actions sobre el HEAD final de `fix/r173-pairing-recovery`.
  2. El operador complete el checklist físico anterior con `PASS`.
- Una vez certificado físicamente, integrar la línea de interoperabilidad vía PR #27 (manteniendo `docs/interop/patches/r1731_webui_visual_only.patch` documentado por separado para la línea WebUI).
