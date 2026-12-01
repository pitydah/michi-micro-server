# Michi Micro Server — R1.7.3.2 Contract Matrix (Micro ↔ Mobile ↔ Michi Link)

- **Micro Server Rama:** `fix/r173-pairing-recovery`
- **Mobile Certificado (solo lectura):** `97a327d619f12d9f4a2574934e6844525e1b19d6` (código funcional `26e46e2f39f3fa235b9bd766b8382361ba5ab140`, PR #33)
- **Michi Link Canónico (solo lectura):** `c21692c8a47e6d141df8d3a26fed619a1cc531ff` (`v1+r1.7.2+ml006-locked`)

---

## 1. Matriz Completa de Endpoints, Esquemas y Capacidades (Fase A)

| Dominio | Endpoint / Transporte | Método | Contrato Michi Link / Mobile `26e46e2f` | Micro Server R1.7.3.2 | Estado |
|---|---|---|---|---|---|
| **Discovery mDNS** | `_michi-link._tcp.local.` | UDP 5353 | `MichiNsdDiscovery` | `MdnsPublisher` + `discovery/status` (`--network host`) | **ALINEADO** |
| **Discovery Whisker** | `224.0.0.167:53318` | UDP Multicast | `LinkDiscovery` | Anuncio firmado Ed25519 + `transcoding=false` | **ALINEADO** |
| **Server Info** | `/api/v1/server/info` | `GET` | `LinkClient.getServerInfo`, `commit`, `michi_id`, `michi_home_id`, `tls_ready`, `tls_port`, `features` | Público, sin secretos, SHA real embebido en build (`MICHI_BUILD_COMMIT`) | **ALINEADO** |
| **Endpoint PoP** | `/api/v1/identity/prove` | `POST` | `endpoint_identity_proof_v1` | Firma Ed25519 ligada a `server_boot_id` + nonce | **ALINEADO** |
| **Home QR Admin** | `/api/v1/aircat/enrollment-qr` + `/svg` | `GET` / `POST` | `michi.aircat.home.enrollment.v1` (10 campos camelCase, `ignoreUnknownKeys=false`) | Admin + HTTPS obligatorio + procedencia de nonce (cap 128) | **ALINEADO** |
| **Home Enrollment** | `/api/v1/home/enrollment/{challenge,request,:id/status}` | `POST` / `GET` | `purpose="home_enrollment"`, PoP Ed25519, `X-Michi-Enrollment-Claim` | SQLite durable + evento seguro `home_enrollments_updated` | **ALINEADO** |
| **Home Approve/Reject** | `/api/v1/home/enrollment/:id/{approve,reject}` | `POST` | Admin WebUI HTTPS | Transacción `BEGIN IMMEDIATE` + serial monotónico + `advance_member_serial_and_expire` | **ALINEADO** |
| **Home Mutual Auth** | `/api/v1/auth/{challenge,session}` | `POST` | `DeviceAuthChallengeRequest` / `DeviceAuthSessionRequest` (`version=1`, `roles=[]` `@EncodeDefault`) | Anti-rollback `u64::try_from`, cero TOCTOU (`try_record_home_session_checked`), R15-09 rotación | **ALINEADO** |
| **Home Revocation** | `/api/v1/home/revoke`, `/api/v1/home/revocations` | `POST` / `GET` | Revocación durable + corte inmediato de sesiones | `revoke_member` inmediato + SQLite `home_revocations` + `home_members.revoked=1` | **ALINEADO** |
| **SERVER_CODE PIN** | `/api/v1/pair/{start,confirm}`, `/api/v1/pair/sessions` | `POST` / `GET` | `ED25519_CHALLENGE` + `pin: String` no-nulo (`2a4d31a9`), `Retry-After` en `429` | Público con anti-replay 600s, body 4 KiB, `Retry-After: 60`, PIN solo admin HTTPS, 0 PIN en WSS/logs | **ALINEADO** |
| **Legacy QR** | `/api/v1/pair/qr`, `/:code/{status,svg,claim}` | `POST` / `GET` | `{"michi":"v1","url":"...","code":"<uuid>"}`, `QrClaimRequest { client_device_id }` | Single-use (`BEGIN IMMEDIATE`), `410 ALREADY_USED`, `device_id` autoritativo servidor (ignora `client_device_id`) | **ALINEADO (D1 acotada)** |
| **SSE Mobile** | `/api/v1/events/sse` | `GET` | `EventClient` (`Authorization: Bearer`, HTTPS para Home) | Revalidación auth cada 2s y pre-evento + corte inmediato tras revocación | **ALINEADO** |
| **WSS WebUI / Link** | `/api/v1/events`, `/api/ws` | `GET` (WS) | WebUI cookie `HttpOnly` + clientes Bearer/primera trama | `serve_connection_with_upgrades` + ALPN `http/1.1` + CSWSH `Origin` check + cap 32 + timeout 10s | **ALINEADO** |
| **AirCat Original** | `/api/v1/aircat/{manifest,authorize,download/:id,status}` | `GET` / `POST` | Solo sesión Home HTTPS (`403 HOME_SESSION_REQUIRED` a `Device`) | Bytes originales (`transcoding=false`), SHA-256, `Range` 206, anti-symlink, anti-TOCTOU `409 FILE_REVISION_CHANGED`, corte mid-stream por revocación | **ALINEADO** |
| **Michi Control** | `/api/v1/playback/state`, `/api/v1/playback/*`, `/api/v1/queue/*` | `GET` / `POST` | Sesión Home o Device autorizada | Preservado intacto, verificado con cliente Mobile real | **ALINEADO** |

---

## 2. Resolución Formal de Divergencia QR Legacy (`client_device_id`, Fase F)

- **Observado:** `QrClaimRequest` de Mobile envía `{"client_device_id": "..."}`, mientras `QrClaimBody` en Micro Server define `device_name: Option<String>` y `device_type: Option<String>`.
- **Decisión arquitectónica:**
  1. **NO** aceptar `client_device_id` como `device_id` autoritativo: el servidor genera siempre `Uuid::new_v4()` para evitar spoofing/colisión de identidades en `link_devices`.
  2. **NO** añadir `#[serde(deny_unknown_fields)]` a `QrClaimBody`: ignorar `client_device_id` mantiene compatibilidad 100% con Mobile `26e46e2f` (`M71LabMicroTest`).
  3. **Propuesta futura coordinada (candidata ML-007, sin modificar `vendor/michi-link` en este sprint):** estandarizar en Michi Link `QrClaimRequest { device_name?: String, device_type?: String }` y deprecar `client_device_id` en el cliente cuando ambos repos coordinen la versión siguiente.

---

## 3. Semántica de Errores Verificada

| HTTP | Código | Semántica confirmada |
|---|---|---|
| `400` | `INVALID_REQUEST` | Nonce repetido o challenge inválido en `/pair/start` |
| `401` | `PAIRING_PIN_MISMATCH` / `INVALID_TOKEN` | PIN incorrecto o sesión Home/Device expirada o purgada |
| `403` | `MEMBER_REVOKED` / `MEMBERSHIP_STALE` / `HOME_SESSION_REQUIRED` / `TLS_REQUIRED` / `CSWSH_ORIGIN_MISMATCH` | Revocación, rollback de serial, escalada desde Device, HTTP claro o WebSocket cross-origin con cookie |
| `404` | `PAIRING_NOT_FOUND` | Sesión PIN cancelada o inexistente |
| `409` | `PAIRING_ALREADY_CONSUMED` / `ALREADY_RESOLVED` / `CONCURRENT_CLAIM` / `FILE_REVISION_CHANGED` | Conflicto atómico en pairing, enrollment, QR o archivo original |
| `410` | `PAIRING_EXPIRED` / `ALREADY_USED` | Sesión PIN o QR legacy caducado/consumido |
| `429` | `RATE_LIMITED` / `WS_UNAUTH_LIMIT` | Con header `Retry-After` (`60` en pairing, `5` en cap WS no autenticado) |
| `503` | `TLS_NOT_CONFIGURED` / `REVOCATION_STORE_UNAVAILABLE` / `MEMBERSHIP_STORE_UNAVAILABLE` / `MEMBERSHIP_STORE_CORRUPT` | Fallo cerrado ante ausencia de TLS o fallo/corrupción de SQLite |
