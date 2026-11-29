# Endpoint Matrix (Michi Micro Server v1 — R1.6)

Transport legend:
- **HTTP or HTTPS**: Public discovery/readiness or admin/legacy routes.
- **HTTPS ONLY (Fail-Closed)**: Cleartext HTTP is unconditionally rejected with `403 TLS_REQUIRED` (or `503 TLS_NOT_CONFIGURED` if TLS is not configured), even if spoofed `X-Forwarded-Proto: https` headers are sent.

| Method | Path | Transport | Auth | Required Headers / R1.6 Contract Notes |
| --- | --- | --- | --- | --- |
| `GET` | `/health/live` | HTTP or HTTPS | Public | Liveness probe (`200 OK`) |
| `GET` | `/health/ready` | HTTP or HTTPS | Public | SQLite readiness probe (`200` / `503`) |
| `GET` | `/api/v1/server/info` | HTTP or HTTPS | Public | Canonical identity + R1.6 readiness (`michi_id`, `public_key`, `identity_scheme`, `michi_home_id`, `server_boot_id`, `device_type`, `ready`, `tls_ready`, `tls_port`, `discovery`, `roles`, `features`) |
| `GET` | `/api/v1/capabilities` | HTTP or HTTPS | Public | Runtime feature array and protocol list |
| `GET` | `/api/v1/discovery/status` | HTTP or HTTPS | Public | R1.6 publisher diagnostics (`discovery-diagnostics.schema.json`): Whisker/mDNS status, selected/excluded NICs, `advertised_addresses`, `bridge_isolation_detected`, `warnings` (zero secrets) |
| `POST` | `/api/v1/identity/prove` | HTTP or HTTPS | Public (rate-limited `10/min/IP`, body `<= 512B`) | R1.7 optional Ed25519 endpoint proof-of-possession (`michi-link-endpoint-proof-v1`), capability-gated by `features.endpoint_identity_proof_v1`; proves live private-key possession ONLY, grants ZERO trust/permissions |
| `POST` | `/api/auth/login` | HTTP or HTTPS (HTTPS strongly recommended) | Admin username/password | Returns admin bearer token (`Content-Type: application/json`) |
| `GET` | `/api/v1/aircat/status` | HTTP or HTTPS | Public / Admin | TLS profile, `tls_trust_mode`, `certificate_profile`, `chain_cryptographically_verified`, `android_trust_verification_status`, SPKI pin |
| `GET` | `/api/v1/aircat/enrollment-qr` | **HTTPS ONLY** | Admin Bearer | Returns `AirCatTrustedEnrollmentQr` (`homeId`, `authorityPublicKeyBase64Url`, `sourceMichiId`, `pinnedBaseUrl`, `tlsSpkiSha256`) |
| `POST` | `/api/v1/home/enrollment/challenge` | **HTTPS ONLY** | Public (rate-limited) | Issues single-use enrollment challenge nonce |
| `POST` | `/api/v1/home/enrollment/request` | **HTTPS ONLY** | Ed25519 PoP (`michi-link-home-enrollment-pop-v1`) | Accepts `device_type` ∈ `{mobile, desktop, player, server, stream}` → `202 Accepted` (`request_id`, `claim_token`) |
| `GET` | `/api/v1/home/enrollment/{id}/status` | **HTTPS ONLY** | `X-Michi-Enrollment-Claim` | Polls pending/approved/rejected status; returns signed `membership` (with `serial`, no `expires_at`) + `home_root_public_key` when approved |
| `GET` | `/api/v1/home/enrollment/pending` | **HTTPS ONLY** | Admin Bearer | Lists pending enrollment requests |
| `POST` | `/api/v1/home/enrollment/{id}/approve` | **HTTPS ONLY** | Admin Bearer | Atomically resolves pending enrollment (concurrent duplicate returns `409 ALREADY_RESOLVED`), signs `DeviceMembershipDto`, persists in SQLite |
| `POST` | `/api/v1/home/enrollment/{id}/reject` | **HTTPS ONLY** | Admin Bearer | Atomically rejects pending enrollment request |
| `POST` | `/api/v1/auth/challenge` | **HTTPS ONLY** | Public (rate-limited) | Starts Home mutual challenge-response (`403 MEMBER_REVOKED` if revoked) |
| `POST` | `/api/v1/auth/session` | **HTTPS ONLY** | Ed25519 (`michi-link-device-auth-v1`) + Membership | Verifies client sig + membership + revocation → rotates/invalidates any older `michi_home_*` session for same `client_michi_id` → returns `session_token` + `server_signature` (`michi-link-server-auth-v1`) |
| `GET` | `/api/v1/home/roster` | HTTP or HTTPS | Admin Bearer | Canonical `HomeDeviceRoster` v1 (`version: 1`, `home_id`, `devices`, `updated_at`, `total`, `presence_ttl_seconds`); strict `receiver_id` vs `device_michi_id` segregation; fail-closed `503 REVOCATION_STORE_UNAVAILABLE` |
| `GET` | `/api/v1/home/revocations` | HTTP or HTTPS | Admin Bearer | Lists signed Home device revocations (`michi-link-revocation-v1`) |
| `POST` | `/api/v1/home/revoke` | HTTP or HTTPS | Admin Bearer | Revokes device immediately (invalidates active sessions + persists signed revocation across restarts) |
| `GET` | `/api/v1/tracks` | **HTTPS** (for `michi_home_*`) | Home / Admin / Device Bearer | Library track listing (`X-Michi-Device-Id: <client_michi_id>` for Home sessions) |
| `GET` | `/api/v1/playback/state` | **HTTPS** (for `michi_home_*`) | Home / Admin / Device Bearer | Truthful lifecycle (`stopped\|preparing\|playing\|paused\|ended\|error`), nullable `track_id`/`current_track`/`duration_ms`/`current_index`, `muted`, `previous_volume`, `server_boot_id`, `generation_id`, `queue_id`, `queue_version`, `current_item_id` |
| `POST` | `/api/v1/playback/control` | **HTTPS** (for `michi_home_*`) | Home / Admin / Device Bearer | Canonical `command` (`play` [+opt `track_id`, `position_ms`], `resume`, `pause`, `toggle`, `stop`, `next`, `previous`, `seek`, `set_volume`, `mute`, `unmute`, `shuffle` [+`enabled`], `repeat` [+`mode`]); R16-08: queue-dependent commands (`play`, `next`, `previous`, `shuffle`, `repeat`) fail closed (`503 QUEUE_DEGRADED`) when degraded while `pause`/`stop`/`set_volume`/`mute`/`unmute` remain operational |
| `GET` | `/api/v1/queue` | **HTTPS** (for `michi_home_*`) | Home / Admin / Device Bearer | Coherent active queue snapshot under `ActiveQueueCoordinator` `RwLock` read barrier (R16-08): `queue_id`, `queue_version`, `server_boot_id`, `queue_degraded`, `current_item_id`, `shuffle_enabled`/`shuffle`, `repeat_mode`/`repeat`, `items[{id, track_id, position}]` |
| `POST` | `/api/v1/queue/items` | **HTTPS** (for `michi_home_*`) | Home / Admin / Device Bearer | Atomic add (`position: "end" \| "next"`, optional `after_item_id`, optional preconditions `queue_id`, `expected_queue_version`, `server_boot_id`); returns `added_item_ids`, `added_items`, `queue_version`, `server_boot_id` |
| `PUT` | `/api/v1/queue/reorder` | **HTTPS** (for `michi_home_*`) | Home / Admin / Device Bearer | Reorder active queue by `item_ids` + optional preconditions |
| `DELETE` | `/api/v1/queue/items/{item_id}` | **HTTPS** (for `michi_home_*`) | Home / Admin / Device Bearer | Delete single queue item by `queue_item_id` (+ optional query preconditions); preserves playback/shuffle order when deleting current item |
| `POST` | `/api/v1/queue/jump` | **HTTPS** (for `michi_home_*`) | Home / Admin / Device Bearer | Atomic jump by `queue_item_id` (canonical) or `index` (legacy) + optional `position_ms` & preconditions (`409 CONFLICTING_SELECTORS` on mismatch, `404 QUEUE_ITEM_NOT_FOUND` if missing, internal rollback on sink failure) |
| `POST` | `/api/v1/queue/transfer` | **HTTPS** (for `michi_home_*`) | Home / Admin / Device Bearer | Atomic replace active queue + seek (`SetQueueAndSeek` with rollback) + optional preconditions; returns `item_ids`, `queue_version`, `server_boot_id` |
| `POST` | `/api/v1/queue/shuffle` | **HTTPS** (for `michi_home_*`) | Home / Admin / Device Bearer | Toggle shuffle; emits equal `shuffle_enabled`, `shuffle`, `enabled` + `queue_version`, `server_boot_id` |
| `POST` | `/api/v1/queue/repeat` | **HTTPS** (for `michi_home_*`) | Home / Admin / Device Bearer | Set repeat mode (`off`, `one`, `all`); emits equal `repeat_mode`, `repeat`, `mode` + `queue_version`, `server_boot_id` |
| `POST` | `/api/v1/queue/reconcile` | **HTTPS** (for `michi_home_*`) | Home / Admin / Device Bearer | Explicitly reconciles SQLite active queue into PlaybackEngine and clears `QUEUE_DEGRADED` (`Content-Type: application/json`, body `{}`) |
| `GET` | `/api/v1/aircat/manifest` | **HTTPS ONLY** | Home Bearer (`michi_home_*`) | Returns `AirCatCatalogManifest` (`X-Michi-AirCat-Protocol: michi.aircat.original.v1`, `Cache-Control: no-store`) |
| `POST` | `/api/v1/aircat/authorize` | **HTTPS ONLY** | Home Bearer (`michi_home_*`) | Issues signed `Grant` v1 (`409` on nonce replay) |
| `GET` | `/api/v1/aircat/download/{remote_id}` | **HTTPS ONLY** | Home Bearer + `X-Michi-AirCat-Grant` | Original lossless bytes (`200 OK` or `206 Partial Content` with `Range` + `If-Range: <ETag>`) |
| `POST` | `/api/v1/pair/qr` | HTTP or HTTPS | Admin Bearer | Legacy `SERVER_CODE` QR ONLY (R16-07: full `(scheme, host, port)` validation bound strictly to THIS server's NICs / mDNS / active ports / explicit allowlist; `MICHI_CORS_ORIGIN` is NEVER trusted; never Home anchor) |
| `GET` | `/api/v1/events` (SSE) & `/api/v1/events/ws` (WS) | **HTTPS** (for `michi_home_*`) | Home / Admin / Device Bearer | Real-time playback/queue events. R1.7.2 enforces continuous session/revocation revalidation: Home revocation, session rotation, or expiration terminates open SSE/WS streams cleanly; slow-consumer broadcast lag is handled without crashing. |
| `GET` | `/api/v1/diagnostics` | HTTP or HTTPS | Admin Bearer | Ecosystem peer diagnostics with orthogonal `endpoint_advertised` vs `reachable`, `signed_timestamp_ms`, `presence_generation`, and fail-closed `degraded: true` when Home revocation/membership DB is unavailable. |
