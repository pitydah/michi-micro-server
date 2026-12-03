# Michi Micro Server R1.7.3 — Pairing Recovery & Mobile LOTE 07 Compatibility

**Rama correctiva:** `fix/r173-pairing-recovery` (derivada del baseline R1.7.2 `be9785cac5d1a464a9405d18d8516dc5f264e94a`)  
**Contrato Michi Link:** `c21692c8a47e6d141df8d3a26fed619a1cc531ff` (`v1+r1.7.2+ml006-locked`, sin cambios breaking)

---

## 1. Diagnóstico Raíz de los Dos Fallos Físicos en ZimaOS (`192.168.31.69`)

1. **Fallo de visualización y apertura de PIN (`SERVER_CODE`):**
   - `link_pair_start()` registraba el PIN únicamente en los observadores internos `state.pairing_display` y `state.pairing_sessions_display`, sin ninguna interfaz administrativa funcional para que el operador viera o cancelara sesiones pendientes.
   - Además, `POST /api/v1/pair/start` había quedado detrás de `is_admin_route` en `auth.rs`, lo que habría devuelto `401 missing authorization header` a cualquier cliente Mobile sin emparejar al iniciar `SERVER_CODE` sobre un servidor con `auth_enabled = true`.
   - En paralelo, Mobile solicitaba el PIN antes de invocar `pairStart` (corregido por OpenCode en LOTE 07).
2. **Fallo de vinculación mediante QR:**
   - El panel `QR Pairing` de la WebUI llamaba a `POST /api/v1/pair/qr`, generando el payload legacy `{"michi":"v1","url":...,"code":...}` incompatible con el escáner Home de Android (`AirCatTrustedEnrollmentQr`) y con `QrPairingParser` (`michi://pair?...`).
   - En paralelo, `loadAirCatStatus()` llamaba silenciosamente a `GET /api/v1/aircat/enrollment-qr` pero descartaba el payload y solo imprimía `qrPayload.homeId` sin renderizar ningún QR escaneable.

---

## 2. Arquitectura Correctiva R1.7.3 (Sin Reversiones de Seguridad)

### 2.1 Administración Segura del PIN (`SERVER_CODE`)
- `SERVER_CODE` sigue soportado conforme a `vendor/michi-link/docs/AUTH_PROFILES.md` y `docs/PAIRING.md`.
- `POST /api/v1/pair/start` se expone en `v1_public_routes()` junto a `/api/v1/pair/confirm`, protegido por verificación criptográfica Ed25519 sobre el nonce (`>= 16` bytes), coherencia `BLAKE3(public_key) == michi_id`, rate limit por IP (`10/min`), límite `DefaultBodyLimit(4096)` y límites acotados de `PairingRegistry` (`1024` global, `8/source`, `4/identity`). **Nunca devuelve el PIN.**
- Nuevo almacén acotado `PairingSessionDisplayStore` (`MAX_PAIRING_DISPLAY_ENTRIES = 64`, limpieza automática de expirados, borrado inmediato del PIN al confirmar/cancelar/expirar/agotar intentos, y bloqueo fail-closed en `link_pair_confirm` para sesiones canceladas).
- Nuevos endpoints administrativos **estrictamente HTTPS + Admin** (`HomeTlsTransportPolicy::enforce` + `is_admin_route` + `Cache-Control: no-store`):
  - `GET /api/v1/pair/sessions`
  - `POST /api/v1/pair/sessions/:session_id/cancel`
- El PIN **nunca** aparece en logs ordinarios, endpoints públicos, `/api/v1/diagnostics` ni discovery.

### 2.2 Panel de Primera Clase: **Michi Home — Vincular dispositivo** (`michi.aircat.home.enrollment.v1`)
- Ubicado en la parte superior de **Michi Link** (`#home-pairing-panel`).
- Flujo explícito: botón **Generar QR Home** → `GET /api/v1/aircat/enrollment-qr` sobre HTTPS autenticado → `POST /api/v1/aircat/enrollment-qr/svg` (HTTPS + Admin + validación estricta de que todos los campos pertenecen a la autoridad Home/TLS activa de ESTE servidor; imposible usarlo como oráculo QR genérico).
- Renderizado SVG local de alto contraste (`qrcode` crate, `EcLevel::L`, zona silenciosa de 4 módulos, `shape-rendering="crispEdges"`, cero CDN/terceros), inyectado como `Blob` URL efímero en `<img>` (revocado al cerrar, regenerar, expirar o cerrar sesión; cero `localStorage`/`sessionStorage`).
- Refrescar solicitudes pendientes (`refreshHomeEnrollmentRequests()`) y `loadAirCatStatus()` **nunca** regeneran el QR Home.
- Administración completa integrada en **Michi Link**: generar/regenerar/cerrar/copiar QR → listar solicitudes pendientes con roles y expiración → aprobar/rechazar explícitamente → ver dispositivo autorizado/autenticado en el Home Roster → revocar desde la misma vista.

### 2.3 Demarcación Honesta del QR Legacy (`/api/v1/pair/qr`)
- Mantenido por compatibilidad de API y tests legacy, pero claramente rotulado en la WebUI como **`LEGACY · NO HOME / NO AIRCAT`** con aviso explícito de que es incompatible con el escáner Home de Mobile y nunca concede permisos Home ni AirCat.
- SVG legacy mejorado a alto contraste (`EcLevel::H`) + `Cache-Control: no-store` para decodificación determinista.

---

## 3. Matriz de Compatibilidad con Michi Music Mobile (LOTE 06 / LOTE 07)

| Flujo / Artefacto | Micro Server R1.7.3 | Mobile LOTE 06 / LOTE 07 | Estado |
|---|---|---|---|
| **QR Administrativo Home (`michi.aircat.home.enrollment.v1`)** | Exactamente 10 campos camelCase (`type`, `homeId`, `authorityMichiId`, `authorityPublicKeyBase64Url`, `sourceMichiId`, `pinnedBaseUrl`, `tlsSpkiSha256`, `nonceBase64Url`, `issuedAtMillis`, `expiresAtMillis`), SVG local de alto contraste | `AirCatTrustedEnrollmentQr` (`Json { ignoreUnknownKeys = false }`) + `AirCatTrustedEnrollmentPolicy.validate(...)` + `AirCatTlsPinPolicy.validPin(...)` | **VERIFICADO (pixel-decoded con `zbarimg` + `cv2` + política Kotlin exacta)** |
| **Enrollment Home (`challenge → request → pending → approve/reject → status`)** | HTTPS-only, aprobación explícita en WebUI `#home-pairing-panel`, claim token + `DeviceMembershipDto` | `HomeEnrollmentCoordinator` + `HomeMembershipStore` | **VERIFICADO (Rust + Playwright Chromium E2E)** |
| **Auth Mutua Home + AirCat + Revocación** | `/api/v1/auth/challenge` → `/api/v1/auth/session` (`michi_home_*`), revocación inmediata en WebUI + corte SSE/WS | `HomeSessionAuthority` + `AirCatOperationCoordinator` | **VERIFICADO (Rust + Playwright Chromium E2E)** |
| **PIN Numérico `SERVER_CODE`** | `POST /api/v1/pair/start` abierto con Ed25519 challenge + rate limit (sin PIN en respuesta); PIN visible/cancelable solo en WebUI HTTPS Admin (`GET /api/v1/pair/sessions`) | Mobile LOTE 07 corrige orden `pairStart` → pedir PIN → `pairConfirm` | **VERIFICADO EN SERVER (prueba física con APK LOTE 07: `NOT_RUN`)** |
| **QR Legacy (`/api/v1/pair/qr`)** | Payload `{"michi":"v1","url":...,"code":...}`; marcado `LEGACY · NO HOME / NO AIRCAT`; nunca otorga acceso Home/AirCat | Escáner Home/Link de Mobile lo rechaza explícitamente (`QrPairingParser` exige `michi://pair` o `michi.aircat.home.enrollment.v1`) | **DEMARCADO HONESTAMENTE (NO usar para Home)** |
| **ML-006 Presence & Zero-Config Discovery** | Preservados al 100% desde R1.7.2 (`c21692c8`) | `MichiClientPresence` + `NsdManager` + Whisker | **SIN REGRESIONES** |
