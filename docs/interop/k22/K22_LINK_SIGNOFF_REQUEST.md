# K22 Michi Link Protocol Signoff Request (I05 / SB-01 & MSH Schema Proposal)

- Frozen Submodule Pin: `vendor/michi-link` @ `c21692c8a47e6d141df8d3a26fed619a1cc531ff` (NOT modified in K22)
- Frozen Submodule Pin: `vendor/michi-music-stream` @ `c7b80f588369cb02179ebbc987944ff40eb9248b` (NOT modified in K22)
- Status: **SIGNOFF_PENDING (External Protocol Governance Required)**

## 1. Proposal SB-01: Explicit `features.pair_start_v1` Wire Declaration

### Background
- `POST /api/v1/pair/start` is implemented and publicly reachable on Micro Server R1.7.3+ and K22.
- Both Mobile (`ServerPinCapabilityPolicy.kt`) and Micro Server WebUI (`05-live-status.js::qhEvaluatePinCapability`) currently treat an absent `features.pair_start_v1` key on `/api/v1/server/info` as `UNKNOWN` (attemptable only by explicit user action, never asserted as `SUPPORTED`).
- Per K22 governance, Micro Server MUST NOT unilaterally emit `features.pair_start_v1` until `michi-link` adopts the key in the shared protocol spec.

### Requested Change in `michi-link`
1. Add optional boolean field `pair_start_v1: bool` to the `ServerInfo.features` capability registry.
2. Specify tri-state client interpretation:
   - `true` (or legacy string `"true"`) -> `SUPPORTED`
   - `false` (or legacy string `"false"`) -> `UNSUPPORTED`
   - absent -> `UNKNOWN`
   - any other JSON type (`null`, number, object, array, arbitrary string) -> `CONTRACT_MISMATCH`
3. Adopt `tests/e2e/fixtures/k22_capability_matrix.json` as the cross-repo golden fixture shared by `michi-link`, `michi-micro-server`, and `michi-music-mobile`.

## 2. Proposal MSH-01: Michi Hub Server Additive Contract Extensions

Requesting formal adoption into the next `michi-link` minor protocol revision for the additive endpoints implemented and verified in Micro Server K22-R2:

1. **Granular Access Introspection & Requests:** `GET /api/v1/access/me`, `POST /api/v1/access/requests`, and 20 canonical scopes (`library:read`, `library:artwork`, `stream:play`, `playlists:read`, `playlists:write`, `playback:read`, `playback:control`, `queue:read`, `queue:write`, `events:subscribe`, `outputs:read`, `outputs:control`, `aircat:pull`, `aircat:push`, `sync:read`, `sync:write`, `activity:read_own`, `settings:safe_read`, `settings:safe_write`, `admin:access`).
2. **Catalog & Album Pagination Envelope:** `limit`/`offset`/`page`/`pageSize`/`cursor`, `total`, `has_more`, `next_cursor`, `catalog_revision`, deterministic `alb_<16hex>` album IDs.
3. **Versioned Sanitized Playlists:** `version` + `ETag` + `If-Match`/`expected_version` (`409 PLAYLIST_VERSION_CONFLICT`), strict exclusion of host `file_path` from JSON and M3U exports.
4. **Idempotent Playback Commands:** Optional `Idempotency-Key` header / `operation_id` field (`409 IDEMPOTENCY_KEY_CONFLICT` on payload mismatch).
5. **Bidirectional AirCat Push State Machine:** `/api/v1/aircat/push/{propose,:session_id,:session_id/upload,:session_id/commit,:session_id/cancel}` including `202 Accepted` `IMPORT_PENDING` (`MUSIC_ROOT_READ_ONLY`) when `/music` is read-only.
6. **Hub Summary & Safe Delegatable Settings:** `GET /api/v1/hub/summary`, `GET /api/v1/activity/my`, `GET/PUT /api/v1/settings/safe` (`403 FIELD_NOT_DELEGATABLE`, `409 SETTINGS_REVISION_CONFLICT`).
