# Michi Micro Server — R1.7.3.2 E2E Handoff (ZimaOS + Android Physical Certification)

- **Micro Server Imagen Canónica:** `michi-micro-server:r1.7.3.2-cb10dc36c6` (`git_revision`: `cb10dc36c67da7e3058f7a5b623facec877bb714`)
- **Tarball OCI SHA-256:** `811b648862378f891162151f63f314d8f9f889c28437ff40ff6c4daccf8a1f90` (`224,867,328` bytes)
- **Mobile Definitivo (solo lectura):** HEAD `c01631d9ec088e4a21534214fa0a93b4b3255d40`, código funcional `b5c9af5f2dd4f2914c15d400b38df9e1322f0c9b` (PR #33)
- **Mobile APK Definitivo (`app-normal-debug-labca.apk`, `org.michimusic.mobile.debug`, `versionCode 841`):** SHA-256 `09bdb91f4f23b09ea7b29d0d5035790702d7a25838e3d58ffb26d63624ed52d3`
- **Michi Link Pin:** `c21692c8a47e6d141df8d3a26fed619a1cc531ff` (`v1+r1.7.2+ml006-locked`)
- **Estado de certificación física:** **`NOT_RUN` (0%)**

---

## 1. Checklist Físico del Operador (ZimaOS `192.168.31.69` + Android `26dfb91d`)

1. **Actualizar ZimaOS** siguiendo `R1732_MICRO_SERVER_ZIMAOS_DEPLOYMENT.md` y confirmar `commit == cb10dc36c67da7e3058f7a5b623facec877bb714` en `https://192.168.31.69:19443/api/v1/server/info`.
2. **Instalar APK definitivo (`versionCode 841`) sin pérdida de datos** en `26dfb91d`:
   ```bash
   sha256sum app-normal-debug-labca.apk   # debe coincidir con 09bdb91f4f23b09ea7b29d0d5035790702d7a25838e3d58ffb26d63624ed52d3
   adb -s 26dfb91d install -r app-normal-debug-labca.apk
   ```
3. **Descubrimiento LAN real:** Abrir Michi Devices en Wi-Fi LAN y verificar descubrimiento automático (`_michi-link._tcp.local.` / Whisker `224.0.0.167:53318`) sin ingresar IP manual.
4. **Home QR + Aprobación live sin refresco manual:**
   - Abrir WebUI HTTPS `https://192.168.31.69:19443/` → iniciar sesión admin → generar QR Home.
   - Escanear desde Mobile → verificar que la solicitud pendiente aparece automáticamente en WebUI vía `wss://` (sin inanición bajo ráfagas y sin fuga post-logout).
   - Aprobar en WebUI → verificar que Mobile pasa a `PAIRED` y `CONNECTED` tras operación protegida (`/api/v1/playback/state`).
5. **PIN en vivo (`SERVER_CODE` / `ED25519_CHALLENGE`):** Probar inicio de sesión PIN, confirmar rechazo de PIN incorrecto (`PAIRING_PIN_MISMATCH`), confirmación single-use, ausencia de PIN tras cerrar sesión WebUI y `429 Retry-After: 60` si se excede el límite.
6. **AirCat transferencia real:** Autorizar y descargar un archivo FLAC original real a Mobile verificando SHA-256 bit-exacto (`transcoding=false`), reanudación `Range` `206` y corte inmediato al revocar.
7. **Michi Control / Cola + Revocación durable:** Probar control de volumen/cola y revocar el teléfono en WebUI → confirmar cierre inmediato del canal SSE y rechazo inmediato de AirCat y Control sin resurrección. Si requiere rollback, usar **`--mode container-only`** por defecto para preservar las revocaciones Home en SQLite.

---

## 2. Política de Integración y Publicación (Post-Certificación Física)

- **PR #27** permanece en estado Draft apuntando a `refactor/killcritic-interop-r1`.
- **No cambiar destino a `main` ni publicar en GHCR** hasta que:
  1. Concluya en verde el CI de GitHub Actions sobre el HEAD definitivo de `fix/r173-pairing-recovery`.
  2. El operador complete el checklist físico anterior con `PASS` (ZimaOS `192.168.31.69` + Android `26dfb91d` con APK `versionCode 841`).
- `docs/interop/patches/r1731_webui_visual_only.patch` se mantiene intacto para la línea visual separada.
