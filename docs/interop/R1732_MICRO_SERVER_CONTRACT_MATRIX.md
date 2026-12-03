# Michi Micro Server — R1.7.3.2 Contract Matrix (Micro ↔ Mobile ↔ Michi Link)

- **Micro Server (`FROZEN_CANDIDATE`):** `pitydah/michi-micro-server`, rama `fix/r173-pairing-recovery`, commit funcional congelado **`d8b9aaafa64b78b347ea49a86d1515c9db75d760`** (CI Run `46766172279`: **23/23 PASS**).
- **Mobile Referenciado (solo lectura, sin modificar):** `pitydah/michi-music-mobile`, HEAD `9aefe0371ff5b23ad5d0f82ee0b869879f0321cb`, funcional `a3bced8a02d5fbf587665e6b89e10339e776ca69` (CI código `46746783142` 9/9 PASS, CI docs `46757233378` 9/9 PASS; APK `versionCode 843` SHA-256 `5ff682d3b0160b3ee4aa35ac510f4532a0e9f6b2c04d28eb7d40188e757d41a1`).
- **Michi Link Canónico (solo lectura, intacto):** `c21692c8a47e6d141df8d3a26fed619a1cc531ff` (`v1+r1.7.2+ml006-locked`).

---

## 1. Matriz de Contratos Verificados

| Dominio | Endpoint / Transporte | Método | Contrato Michi Link / Mobile | Micro Server (`d8b9aaafa6`) | Estado |
|---|---|---|---|---|---|
| **Discovery mDNS / Whisker** | `_michi-link._tcp.local.` / `224.0.0.167:53318` | UDP | `MichiNsdDiscovery` / `LinkDiscovery` | Anuncio firmado Ed25519 + `transcoding=false` | **ALINEADO** |
| **Server Info & PoP** | `/api/v1/server/info`, `/api/v1/identity/prove` | `GET` / `POST` | `commit`, `michi_id`, `michi_home_id`, `tls_ready`, `endpoint_identity_proof_v1` | SHA real `d8b9aaafa64b78b347ea49a86d1515c9db75d760` embebido en build | **ALINEADO** |
| **Home QR & Enrollment** | `/api/v1/aircat/enrollment-qr`, `/api/v1/home/enrollment/*` | `GET` / `POST` | `michi.aircat.home.enrollment.v1`, PoP Ed25519 | SQLx `BEGIN IMMEDIATE` + retry acotado + `MemberSessionInvalidationGuard` con reconciliación serial | **ALINEADO** |
| **Home Mutual Auth** | `/api/v1/auth/{challenge,session}` | `POST` | `HomeSessionAuthority.kt` (`MEMBER_REVOKED`, `MEMBERSHIP_STALE`, `503 *_STORE_UNAVAILABLE`) | `u64::try_from`, CAS RAM `try_record_home_session_checked`, bump transitorio → `503 SESSION_STORE_UNAVAILABLE` | **ALINEADO** |
| **Home Revocation** | `/api/v1/home/revoke`, `/api/v1/home/revocations` | `POST` / `GET` | Revocación durable, idempotente, monotónica, fail-closed | Atómica 4 tablas en `BEGIN IMMEDIATE` + retry acotado + preservación ACK + `HomeRevocationCancelGuard` + **`503 REVOCATION_STORE_UNAVAILABLE` (`Retry-After: 1`)** ante fallo DB | **ALINEADO** |
| **SERVER_CODE PIN & Legacy QR** | `/api/v1/pair/{start,confirm,sessions,qr}` | `POST` / `GET` | `ED25519_CHALLENGE`, `PAIRING_PIN_MISMATCH`, `429 Retry-After: 60`, `QrClaimRequest { client_device_id }` | `BEGIN IMMEDIATE`, anti-replay 600 s, `device_id` autoritativo servidor (D1 acotada) | **ALINEADO** |
| **SSE Mobile** | `/api/v1/events/sse` | `GET` | `EventClient` (`Authorization: Bearer`, HTTPS) | Revalidación auth + cierre inmediato por rotación R15-09 o revocación + reconexión/restart verificados | **ALINEADO** |
| **WSS WebUI / Link** | `/api/v1/events`, `/api/ws` | `GET` (WS) | Cookie `HttpOnly` same-origin o Bearer verificado | `validate_ws_cookie_origin_strict`, cero fallback Bearer→Cookie (`401`), cap 32, timeout 10 s | **ALINEADO** |
| **AirCat Original** | `/api/v1/aircat/{manifest,authorize,download/:id,status}` | `GET` / `POST` | Solo Home HTTPS + `AirCatSignedGrantSecurity` | FLAC/MP3 originales (`transcoding=false`), SHA-256 bit-exacto, `Range` 206, abort+resume, replay refusal, expired `422`, TOCTOU `409`, corte post-revocación | **ALINEADO** |
| **Michi Control / Queue** | `/api/v1/playback/*`, `/api/v1/queue/*` | `GET` / `POST` / `DELETE` | Output seleccionado (`409 NO_OUTPUT_SELECTED` si no hay salida) | Verificado con `scripts/receiver_sim.py` + pipeline real `michi-playback` (`play/seek/pause/resume/next/volume/queue/stop`) | **ALINEADO** |

---

## 2. Semántica de Códigos de Error Convergente

| HTTP | Código | Semántica confirmada en `d8b9aaafa6` |
|---|---|---|
| `400` | `INVALID_REQUEST` / `REVOCATION_FAILED` | Nonce/challenge inválido o `device_michi_id` vacío (nunca para contención interna DB) |
| `401` | `PAIRING_PIN_MISMATCH` / `INVALID_TOKEN` | PIN erróneo, Bearer inválido/malformado (cero fallback a cookie) o sesión expirada |
| `403` | `MEMBER_REVOKED` / `MEMBERSHIP_STALE` / `HOME_SESSION_REQUIRED` / `TLS_REQUIRED` / `CSWSH_ORIGIN_MISMATCH` | Revocación terminal, serial superado (`< persisted`), escalada Device, HTTP claro o CSWSH |
| `409` | `NO_OUTPUT_SELECTED` / `REVOCATION_FAILED` / `ALREADY_RESOLVED` / `PAIRING_ALREADY_CONSUMED` / `FILE_REVISION_CHANGED` | Sin salida seleccionada, conflicto de versión/payload en revocación, conflicto atómico o archivo mutado |
| `410` | `PAIRING_EXPIRED` / `ALREADY_USED` | Sesión PIN o QR legacy expirado/consumido |
| `422` | `INVALID_REQUEST` / `INVALID_ROLES` | Intent AirCat expirado o roles inválidos |
| `429` | `RATE_LIMITED` / `WS_UNAUTH_LIMIT` | Con header `Retry-After` (`60` en pairing, `5` en cap WS no autenticado) |
| `503` | `REVOCATION_STORE_UNAVAILABLE` (`Retry-After: 1`) / `SESSION_STORE_UNAVAILABLE` / `MEMBERSHIP_STORE_UNAVAILABLE` / `MEMBERSHIP_STORE_CORRUPT` / `TLS_NOT_CONFIGURED` | Fail-closed ante contención/indisponibilidad SQLite, bump transitorio de generación, lock envenenado o ausencia TLS |
