# Home Authentication & Membership State Machine (R1.5)

> **Normative Authority**: `vendor/michi-link/crates/michi-identity/src/home.rs`, `vendor/michi-link/schemas/*.schema.json`, and `vendor/michi-link/tests/vectors/interop/micro-mobile-interop-vectors.json`.
> **R15-01 / MS-001 Notice**: R1.4 prose previously misstated domain prefixes (`michi-home-*`), newline separators, and an `expires_at` membership field. This document is now byte-exact with the immutable v1 cryptographic implementation verified by both `michi-identity` and Michi Music Mobile (`HomeAuthCrypto.kt`), and is guarded by automated CI tests.

## 1. Identity Primitives (Ed25519 + BLAKE3)

- Scheme: `ed25519-blake3-v1`
- Key encoding: 32-byte raw Ed25519 public key → strict unpadded Base64URL (`^[A-Za-z0-9_-]{43}$`, no `+`, `/`, or `=`, canonical trailing bits)
- `michi_id = base64urlNoPad(BLAKE3-256(raw_public_key_32_bytes))` (43 chars)
- Signatures: 64-byte raw Ed25519 signature → strict unpadded Base64URL (`^[A-Za-z0-9_-]{86}$`)
- Timestamps: RFC 3339 UTC strings (e.g. `2026-10-04T12:00:00Z`)
- **Identity separation invariant**:
  - `michi_id` (43-char base64url): persistent cryptographic device identity.
  - `michi_home_id` / `home_id` (43-char base64url): persistent cryptographic Home Root Authority identity.
  - `server_id` (UUID): administrative instance ID — NEVER substitutes for `michi_id`.
  - `server_boot_id` (UUID v4): ephemeral per-process runtime generation — changes on every server restart.
  - `receiver_id` (string): administrative receiver registry key — NEVER substitutes for `device_michi_id`.

## 2. State Machine Transitions

```
DISCOVERED (provisional)
  │  1. Verify GET /api/v1/server/info (identity_scheme == "ed25519-blake3-v1" && BLAKE3(public_key) == michi_id)
  │  2. Obtain Home trust anchor (scan AirCat Enrollment QR over local UI)
  ▼
TLS_PINNED (pinnedBaseUrl + tlsSpkiSha256 + authorityPublicKeyBase64Url)
  │  3. POST /api/v1/home/enrollment/challenge (HTTPS ONLY)
  │  4. Sign canonical PoP (`michi-link-home-enrollment-pop-v1`) with client Ed25519 key
  │  5. POST /api/v1/home/enrollment/request (HTTPS ONLY) → 202 Accepted (request_id, claim_token)
  ▼
ENROLLMENT_PENDING
  │  6. Admin approves via WebUI / POST /api/v1/home/enrollment/{id}/approve (HTTPS ONLY)
  │  7. Poll GET /api/v1/home/enrollment/{id}/status with X-Michi-Enrollment-Claim (HTTPS ONLY)
  │  8. Verify Home Root signature over DeviceMembershipDto (`michi-link-membership-v1`, with `serial >= 1`)
  ▼
ENROLLED_OFFLINE (membership persisted; NOT yet authenticated or online!)
  │  9. POST /api/v1/auth/challenge (HTTPS ONLY)
  │ 10. Sign canonical challenge (`michi-link-device-auth-v1`) with client Ed25519 key
  │ 11. POST /api/v1/auth/session (HTTPS ONLY) with membership + client_signature
  │ 12. Verify server_membership against Home Root AND server_signature (`michi-link-server-auth-v1`) BEFORE storing token
  ▼
AUTHENTICATED_ONLINE (`michi_home_*` bearer token, RAM-only, TTL 3600s + optional `X-Michi-Device-Id: <client_michi_id>`)
  │  • Re-authentication policy (R15-09): Single active Home session per `client_michi_id`.
  │    A fresh successful `POST /api/v1/auth/session` atomically invalidates any older `michi_home_*` token for that identity.
  │  • Server restart clears all RAM-only Home sessions (`401 INVALID_TOKEN`) and rotates `server_boot_id` → return to step 9.
  │  • On token expiry (3600s) → `401 INVALID_TOKEN` → return to step 9 (re-challenge with persisted membership).
  │  • On `403 MEMBER_REVOKED` → immediately wipe session + membership → REVOKED (terminal until re-enrolled).
  │  • On `403 TLS_REQUIRED` → fatal client transport error (never downgrade to HTTP).
  │  • On `503 REVOCATION_STORE_UNAVAILABLE` → temporary fail-closed server error (retry with backoff).
```

## 3. Canonical Signed Byte Formats (Immutable v1 — Byte-Exact)

All strings are encoded as UTF-8 bytes. Unless explicitly shown as `:` below, fields are **directly concatenated with ZERO separators and ZERO newlines (`\n`)**.

1. **Enrollment Proof-of-Possession** (`michi_identity::home::HOME_ENROLLMENT_POP_DOMAIN_V1`):
   - Domain constant: `"michi-link-home-enrollment-pop-v1"`
   - Exact byte concatenation (NO separators):
     ```
     "michi-link-home-enrollment-pop-v1" || home_id || server_michi_id || client_michi_id || client_public_key || challenge_id || challenge_nonce
     ```
   - `challenge_id` is lowercase canonical hyphenated UUID string.

2. **Home Membership Certificate** (`michi_identity::home::MEMBERSHIP_DOMAIN_V1`):
   - Domain constant: `"michi-link-membership-v1"`
   - Exact byte concatenation (colon `:` prefix before each sorted role, before `issued_at`, and before decimal `serial`):
     ```
     "michi-link-membership-v1" || home_id || device_michi_id || device_public_key || device_type || (":" || sorted_role)* || ":" || issued_at || ":" || serial_decimal
     ```
   - `device_type` canonical enum: `"player" | "desktop" | "server" | "stream" | "mobile"`.
   - `roles` are sorted lexicographically by canonical snake_case ASCII name before signing (`desktop_player`, `library_master`, `sync_host`, `music_server`, `library_host`, `playback_host`, `mobile_player`, `remote_controller`, `sync_client`, `audio_receiver`).
   - `issued_at`: RFC 3339 UTC timestamp string.
   - `serial`: unsigned base-10 integer (`>= 1`). **Membership certificates have NO `expires_at` field.**
   - Signed by `home_root_public_key` (`authorityPublicKeyBase64Url`).

3. **Client Device Authentication Challenge** (`michi_identity::home::DEVICE_AUTH_DOMAIN_V1`):
   - Domain constant: `"michi-link-device-auth-v1"`
   - Exact byte concatenation (NO separators):
     ```
     "michi-link-device-auth-v1" || home_id || server_michi_id || client_michi_id || challenge_id || challenge_nonce
     ```

4. **Server Mutual Authentication Confirmation** (`michi_identity::home::SERVER_AUTH_DOMAIN_V1`):
   - Domain constant: `"michi-link-server-auth-v1"`
   - Exact byte concatenation (NO separators):
     ```
     "michi-link-server-auth-v1" || home_id || server_michi_id || client_michi_id || challenge_id || session_token
     ```
   - Client MUST verify `server_membership` against `home_root_public_key` AND verify `server_signature` against `server_membership.device_public_key` BEFORE storing or using `session_token`.

5. **Device Revocation Record** (`michi_identity::home::REVOCATION_DOMAIN_V1`):
   - Domain constant: `"michi-link-revocation-v1"`
   - Exact byte concatenation (colon `:` before `revoked_at` and before `reason`):
     ```
     "michi-link-revocation-v1" || home_id || revoked_device_michi_id || ":" || revoked_at || ":" || reason
     ```
   - Signed by `home_root_public_key`.

6. **AirCat v1 Signed Grant** (`michi_identity::aircat::canonical_aircat_grant_bytes_v1`):
   - Domain prefix: `"MICHI-AIRCAT-GRANT-V1"` (u32 big-endian length-prefixed canonical binary encoding; see `vendor/michi-link/crates/michi-identity/src/aircat.rs`).

## 4. Reproducible Golden Vectors

Verified byte-for-byte in Rust (`michi-identity` + `michi-api`) and Kotlin (`HomeAuthCryptoTest`):

- Source file: `vendor/michi-link/tests/vectors/interop/micro-mobile-interop-vectors.json`
- Enrollment PoP signature: `aPjc7KhYzS5WiexMph2QLGAtZkGEmZDw62i1Xip203XgSYlZpaFcsHxkZ_5iBp25yatLRlQ4T0ptaguS925FDQ`
- Device auth signature: `BJtkvwhY-jRK_uM1wKGOSWZuG7ocJ9eukBdrkHYS5vSlTWCQEkG_1qNvv9Ni8dq03mWQmcrlukbmONrQ7oUjAg`
- Server confirm signature: `9dc8fk0sVb3TdZdqElA72asiPDhAW8tDcz7HbnlnLtxoV4-K_SUvEp6GCca5yotTK7TewjYeP_0FBb9W2wLjAw`

## 5. Session Lifecycle, TTLs & Error Codes

| Item | Value / Behavior |
|---|---|
| Enrollment challenge TTL | `120` seconds, single-use nonce |
| Pending enrollment approval TTL | Durable in SQLite, expires per `expires_at` (`410 ENROLLMENT_EXPIRED` on approve, `404 ENROLLMENT_NOT_FOUND` on status) |
| Home auth challenge TTL | `120` seconds, single-use nonce |
| Home session bearer TTL | `3600` seconds (`michi_home_*`), RAM-only (never persisted to SQLite or legacy `TokenStore`) |
| Multi-session policy (same `client_michi_id`) | **Single active session**: new `POST /api/v1/auth/session` invalidates older `michi_home_*` tokens for that identity |
| Multi-server isolation (same Home Root — R16-07) | **Server-scoped sessions**: `michi_home_*` tokens are RAM-only per server instance and audience-bound via `server_michi_id`; a token minted by Server A is unconditionally rejected (`401`) by Server B even within the same Home |
| AirCat session expiry vs revocation (R16-09) | **Explicit policy**: an already-authorized HTTP response body finishes streaming unless the device is revoked (revocation aborts mid-stream immediately); any new `Range`/`If-Range` chunk or manifest/authorize call after `michi_home_*` expiry returns `401`, requiring clean re-auth via `POST /api/v1/auth/challenge` → `/api/v1/auth/session` before resuming |
| Revocation enforcement | Checked against durable SQLite + memory cache on every request (`403 MEMBER_REVOKED`) and mid-stream on AirCat chunks |
| Revocation DB failure | Fail-closed (`503 REVOCATION_STORE_UNAVAILABLE`) |
| Cleartext HTTP on Home token | Fail-closed (`403 TLS_REQUIRED`) |
| Legacy `SERVER_CODE` token on AirCat | Rejected (`403 HOME_SESSION_REQUIRED`) |

## 6. Strict Separation from Legacy `SERVER_CODE`

- Legacy `/api/v1/pair/start`, `/api/v1/pair/confirm`, and `/api/v1/pair/qr` (`legacy_server_code_v1`) issue device tokens for legacy LAN players ONLY.
- `SERVER_CODE` tokens are **rejected** on AirCat endpoints (`403 HOME_SESSION_REQUIRED`).
- Legacy QR codes NEVER contain `authorityPublicKeyBase64Url`, `homeId`, or `tlsSpkiSha256`.
