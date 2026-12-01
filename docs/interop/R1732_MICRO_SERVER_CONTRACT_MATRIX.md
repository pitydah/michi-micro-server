# Michi Micro Server — R1.7.3.2 Contract Matrix (Micro ↔ Mobile ↔ Michi Link)

- **Micro Server:** `pitydah/michi-micro-server`, rama `fix/r173-pairing-recovery`, commit funcional definitivo **`cb10dc36c67da7e3058f7a5b623facec877bb714`**
- **Mobile Definitivo (solo lectura):** `pitydah/michi-music-mobile`, HEAD `c01631d9ec088e4a21534214fa0a93b4b3255d40`, código funcional **`b5c9af5f2dd4f2914c15d400b38df9e1322f0c9b`** (PR #33, commits `62a4e6d0` + `b5c9af5f`, APK `versionCode 841` SHA-256 `09bdb91f4f23b09ea7b29d0d5035790702d7a25838e3d58ffb26d63624ed52d3`)
- **Michi Link Canónico (solo lectura):** `c21692c8a47e6d141df8d3a26fed619a1cc531ff` (`v1+r1.7.2+ml006-locked`)

---

## 1. Matriz Completa de Endpoints, Esquemas y Capacidades

| Dominio | Endpoint / Transporte | Método | Contrato Michi Link / Mobile `b5c9af5f` | Micro Server R1.7.3.2 (`cb10dc36c6`) | Estado |
|---|---|---|---|---|---|
| **Discovery mDNS** | `_michi-link._tcp.local.` | UDP 5353 | `MichiNsdDiscovery` | `MdnsPublisher` + `discovery/status` (`--network host`) | **ALINEADO** |
| **Discovery Whisker** | `224.0.0.167:53318` | UDP Multicast | `LinkDiscovery` | Anuncio firmado Ed25519 + `transcoding=false` | **ALINEADO** |
| **Server Info** | `/api/v1/server/info` | `GET` | `LinkClient.getServerInfo`, `commit`, `michi_id`, `michi_home_id`, `tls_ready`, `tls_port`, `features` | Público, sin secretos, SHA real `cb10dc36c67da7e3058f7a5b623facec877bb714` embebido en build | **ALINEADO** |
| **Endpoint PoP** | `/api/v1/identity/prove` | `POST` | `endpoint_identity_proof_v1` | Firma Ed25519 ligada a `server_boot_id` + nonce | **ALINEADO** |
| **Home QR Admin** | `/api/v1/aircat/enrollment-qr` + `/svg` | `GET` / `POST` | `michi.aircat.home.enrollment.v1` (10 campos camelCase, `ignoreUnknownKeys=false`) | Admin + HTTPS obligatorio + procedencia de nonce (cap 128) | **ALINEADO** |
| **Home Enrollment** | `/api/v1/home/enrollment/{challenge,request,:id/status}` | `POST` / `GET` | `purpose="home_enrollment"`, PoP Ed25519, `X-Michi-Enrollment-Claim` | SQLite durable + evento seguro `home_enrollments_updated` | **ALINEADO** |
| **Home Approve/Reject** | `/api/v1/home/enrollment/:id/{approve,reject}` | `POST` | Admin WebUI HTTPS | `BEGIN IMMEDIATE` + serial monotónico + `MemberSessionInvalidationGuard` RAII + `advance_member_serial_and_expire` | **ALINEADO** |
| **Home Mutual Auth** | `/api/v1/auth/{challenge,session}` | `POST` | `HomeSessionAuthority.kt` (`62a4e6d0`): distingue `MEMBER_REVOKED`, `MEMBERSHIP_STALE` y `503 *_STORE_UNAVAILABLE` | `u64::try_from`, cero TOCTOU (`try_record_home_session_checked`), bump transitorio → `503 SESSION_STORE_UNAVAILABLE`, serial obsoleto → `403 MEMBERSHIP_STALE`, lock envenenado → fail-closed `503` | **ALINEADO** |
| **Home Revocation** | `/api/v1/home/revoke`, `/api/v1/home/revocations` | `POST` / `GET` | Revocación durable + corte inmediato de sesiones y SSE | `revoke_member` inmediato + SQLite `home_revocations` + cierre inmediato de SSE/AirCat/Control | **ALINEADO** |
| **SERVER_CODE PIN** | `/api/v1/pair/{start,confirm}`, `/api/v1/pair/sessions` | `POST` / `GET` | `ED25519_CHALLENGE`, `PAIRING_PIN_MISMATCH`, replay refusal, `429 Retry-After: 60` (`R1732PinLabTest`) | Anti-replay 600s, body 4 KiB, `Retry-After: 60`, PIN solo admin HTTPS, 0 PIN en WSS/logs | **ALINEADO** |
| **Legacy QR** | `/api/v1/pair/qr`, `/:code/{status,svg,claim}` | `POST` / `GET` | `{"michi":"v1","url":"...","code":"<uuid>"}`, `QrClaimRequest { client_device_id }` (`M71LabMicroTest`) | Single-use (`BEGIN IMMEDIATE`), `410 ALREADY_USED`, `device_id` autoritativo servidor (ignora `client_device_id`) | **ALINEADO (D1 acotada)** |
| **SSE Mobile** | `/api/v1/events/sse` | `GET` | `EventClient` (`Authorization: Bearer`, HTTPS para Home) | Revalidación auth cada 2s y pre-evento + cierre inmediato al revocar (verificado en `M71HomeLabTest`) | **ALINEADO** |
| **WSS WebUI / Link** | `/api/v1/events`, `/api/ws` | `GET` (WS) | WebUI cookie `HttpOnly` + clientes Bearer/primera trama | `validate_ws_cookie_origin_strict` (exento solo con Bearer verificado, coherencia de esquema `http`/`https`, rechazo multi-`Origin`/multi-`Host`/`Host` malformado, IPv6 `[::1]`), cero fallback Bearer→Cookie (`401 INVALID_TOKEN`), cap 32, timeout 10s unificado | **ALINEADO** |
| **AirCat Original** | `/api/v1/aircat/{manifest,authorize,download/:id,status}` | `GET` / `POST` | Solo sesión Home HTTPS (`403 HOME_SESSION_REQUIRED` a `Device`) + `AirCatSignedGrantSecurity` | Bytes originales (`transcoding=false`), SHA-256 bit-exacto, `Range` 206, replay refusal, anti-symlink, `409 FILE_REVISION_CHANGED`, corte post-revocación | **ALINEADO** |
| **Michi Control / Queue** | `/api/v1/playback/*`, `/api/v1/queue/*` | `GET` / `POST` / `DELETE` | Sesión Home o Device autorizada; `NO_OUTPUT_SELECTED` honesto si no hay salida pareada | Volumen, stop, mutaciones atómicas de cola (`queue_version`), corte inmediato post-revocación | **ALINEADO** |

---

## 2. Resolución Formal de Divergencia QR Legacy (`client_device_id`)

- `QrClaimRequest` de Mobile envía `{"client_device_id": "..."}`; `QrClaimBody` en Micro ignora campos desconocidos y genera siempre `device_id = Uuid::new_v4()` en el servidor (evitando spoofing/colisiones). Propuesta ML-007 diferida para versión futura sin modificar `vendor/michi-link`.

---

## 3. Semántica de Códigos de Error Convergente con Mobile `62a4e6d0` (Fase E)

| HTTP | Código | Comportamiento Mobile (`HomeSessionAuthority.kt`) | Emisión exacta en Micro Server (`cb10dc36c6`) |
|---|---|---|---|
| `400` | `INVALID_REQUEST` | Error de solicitud / protocolo | Nonce repetido o challenge inválido |
| `401` | `PAIRING_PIN_MISMATCH` / `INVALID_TOKEN` | Reintenta PIN / reautentica sesión | PIN incorrecto, Bearer inválido/malformado (cero fallback a cookie) o sesión expirada |
| `403` | `MEMBER_REVOKED` | Revocado terminal (borra membresía) | Miembro revocado en RAM o `home_revocations` |
| `403` | `MEMBERSHIP_STALE` | Membresía superada (borra cert local y pide nuevo QR) | **Únicamente** cuando `body.membership.serial < persisted_serial` o `< member_min_serial` |
| `403` | `HOME_SESSION_REQUIRED` / `TLS_REQUIRED` / `CSWSH_ORIGIN_MISMATCH` | Rechaza escalada / HTTP claro / CSWSH | Escalada desde Device, HTTP claro en Home/AirCat o WebSocket cross-origin/esquema inconsistente con cookie |
| `404` | `PAIRING_NOT_FOUND` | Sesión PIN cancelada o inexistente | Sesión PIN no encontrada |
| `409` | `PAIRING_ALREADY_CONSUMED` / `ALREADY_RESOLVED` / `CONCURRENT_CLAIM` / `FILE_REVISION_CHANGED` | Conflicto atómico | Conflicto en pairing, enrollment, QR o cambio de archivo original |
| `410` | `PAIRING_EXPIRED` / `ALREADY_USED` | Sesión/QR caducado o consumido | Sesión PIN o QR legacy expirado/consumido |
| `429` | `RATE_LIMITED` / `WS_UNAUTH_LIMIT` | `LinkException.RateLimited(retryAfterSeconds)` | Header `Retry-After: 60` (pairing) o `Retry-After: 5` (cap WS no autenticado) |
| `503` | `SESSION_STORE_UNAVAILABLE` / `REVOCATION_STORE_UNAVAILABLE` / `MEMBERSHIP_STORE_UNAVAILABLE` | **`BACKOFF` no destructivo (conserva cert local y reintenta)** | Bump transitorio de generación (`serial >= member_min_serial`), lock envenenado o SQLite temporalmente inaccesible |
| `503` | `MEMBERSHIP_STORE_CORRUPT` / `TLS_NOT_CONFIGURED` | Estado de almacén corrupto / sin TLS | Serial `< 0` corrupto en SQLite o listener TLS ausente |
