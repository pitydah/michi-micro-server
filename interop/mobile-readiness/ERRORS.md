# Error Handling Contract (R1.5)

All v1 error responses follow `vendor/michi-link/schemas/error.schema.json`:

```json
{
  "error": {
    "code": "ERROR_CODE",
    "message": "Human-readable diagnostic",
    "details": {}
  }
}
```

## Mandatory Client Handling Matrix

| HTTP | Error Code | Meaning | Required Mobile Action |
| --- | --- | --- | --- |
| `400` | `INVALID_REQUEST` / `COUNT_MISMATCH` / `DUPLICATE_ITEM_ID` / `UNKNOWN_ITEM_ID` / `CONFLICTING_SELECTORS` | Invalid payload (e.g. leading-zero volume `"075"`, forbidden command params, conflicting `command`/`action`, `position: "end"` + `after_item_id`, invalid QR host) | Do not retry verbatim; fix request or refresh queue/form state |
| `401` | `UNAUTHORIZED` / `INVALID_TOKEN` / `SESSION_EXPIRED` | Missing, malformed, rotated (superseded by newer session for same `client_michi_id`), or post-restart invalidated bearer token | Trigger mutual re-authentication (`POST /api/v1/auth/challenge` → `/api/v1/auth/session`) using persisted `membership`; replace stored token atomically |
| `403` | `TLS_REQUIRED` | Sensitive Home/AirCat route or `michi_home_*` token sent over cleartext HTTP or contradictory proxy headers | **FATAL transport guard**: abort cleartext, switch strictly to verified HTTPS `pinnedBaseUrl` |
| `403` | `MEMBER_REVOKED` / `DEVICE_REVOKED` | Device was revoked by Home Root Authority (persisted across server restarts) | **Immediately wipe** cached `michi_home_*` token AND persisted `membership`; show revoked UX requiring fresh enrollment |
| `403` | `HOME_SESSION_REQUIRED` | Legacy `SERVER_CODE` token sent to Home/AirCat endpoint | Prompt user to complete Home Enrollment (do not retry with legacy token) |
| `403` | `IDENTITY_MISMATCH` / `HOME_ID_MISMATCH` | Key/Michi ID or Home ID mismatch | Abort connection and alert user to possible server identity change |
| `404` | `QUEUE_ITEM_NOT_FOUND` / `TRACK_NOT_FOUND` | Targeted `queue_item_id`, `after_item_id`, or `track_id` does not exist in active queue/library | Refresh `GET /api/v1/queue` (item was already removed by another controller) |
| `409` | `SERVER_BOOT_MISMATCH` | Client sent stale `server_boot_id` from a previous server process boot (`details.actual_server_boot_id` provided) | Refresh `GET /api/v1/server/info`, `GET /api/v1/queue`, and `GET /api/v1/playback/state` before re-issuing intent |
| `409` | `QUEUE_ID_MISMATCH` | Client sent `queue_id` not matching active queue (`details.actual_queue_id` provided) | Refresh `GET /api/v1/queue` and reconcile local queue ID |
| `409` | `QUEUE_VERSION_CONFLICT` | Optimistic concurrency failure (`expected_queue_version != actual_queue_version`, `details` included) | Refresh `GET /api/v1/queue`, merge UI state, and retry with fresh `queue_version` if user intent still applies |
| `409` | `CONFLICTING_SELECTORS` | `POST /api/v1/queue/jump` received both `queue_item_id` and `index` pointing to different items | Send ONLY `queue_item_id` (drop legacy `index` fallback) |
| `409` | `NONCE_REPLAY` / `ALREADY_RESOLVED` / `CONFLICT` | AirCat authorize nonce reused or enrollment request already resolved | For AirCat: generate fresh 24-byte `client_nonce_base64_url` and retry once; for enrollment: poll status |
| `410` | `GONE` | Legacy QR pairing code expired | Request a new QR code from server UI |
| `415` | `UNSUPPORTED_MEDIA_TYPE` | Missing `Content-Type: application/json` on `POST`/`PUT` | Always set `Content-Type: application/json` on every mutating request (even with `{}` body, e.g. `/api/v1/queue/reconcile`) |
| `416` | `RANGE_NOT_SATISFIABLE` | AirCat `Range` offset exceeds file size | Restart file download from byte `0` |
| `429` | `RATE_LIMITED` / Too Many Requests | Per-IP rate limit exceeded | Respect `Retry-After` / exponential backoff (never tight-loop retries) |
| `503` | `TLS_NOT_CONFIGURED` | Server has no valid HTTPS listener configured for Home/AirCat | Show server setup guidance (configure TLS or trusted HTTPS reverse proxy) |
| `503` | `REVOCATION_STORE_UNAVAILABLE` | Server cannot verify revocation status fail-closed | Treat as temporary outage; retry with backoff; never assume device is authorized |
| `503` | `QUEUE_DEGRADED` | Server queue storage & PlaybackEngine diverged after rollback failure | Display degraded queue banner and offer explicit reconcile (`POST /api/v1/queue/reconcile` with `{}`) |
| `503` | `MODULE_DISABLED` | Requested module (e.g. `playback`) disabled on server | Refresh `/api/v1/capabilities` & `/api/v1/server/info` and disable corresponding UI action |
