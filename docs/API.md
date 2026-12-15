# API Reference

Michi Micro Server exposes an HTTP API through Axum. The router in
`crates/michi-api/src/lib.rs` is the authoritative source for paths, methods,
body limits and middleware. This document describes the public contract by
domain; it does not replace the router.

- Base URL: `http://<server>:9090`
- HTTPS: `https://<server>:9443` when TLS is configured
- v1 prefix: `/api/v1`
- Legacy prefix: `/api`
- WebSocket events: `/api/v1/events`
- Server-Sent Events: `/api/v1/events/sse`
- OpenAPI UI: `/api/docs`
- OpenAPI document: `/api-docs/openapi.json`

## Versioning and authentication

`/api/v1` is the integration surface for native clients and new integrations.
Legacy `/api/*` routes remain for existing clients and are not the preferred
contract.

Authentication is not uniform:

| Surface | Authentication |
| --- | --- |
| Public discovery/health (`/server/info`, `/capabilities`, `/status`, `/health/*`, `/discovery/status`) | None |
| `/api/v1/*` application routes | Bearer token; v1 middleware always enforces it |
| `/api/v1/auth/challenge`, `/auth/session`, `/auth/session/token/refresh` | No bearer; TLS required where applicable |
| `/api/v1/pair/start`, `/pair/confirm`, QR claim/status | No bearer; rate-limited and bounded |
| Legacy `/api/*` | Bearer only when `MICHI_AUTH_USERNAME` enables auth; destructive mutations have additional checks |
| Home enrollment, Home authorization, strict AirCat | TLS required; fail closed when TLS is unavailable |

A missing `features.pair_start_v1` flag means **unknown**, not unsupported. The
flag is intentionally omitted while the cross-repository sign-off is pending.

## Errors and identifiers

`/api/v1` errors use:

```json
{
  "error": {
    "code": "TRACK_NOT_FOUND",
    "message": "Track not found"
  }
}
```

Legacy `/api/*` errors may use:

```json
{
  "status": "error",
  "message": "description"
}
```

Common v1 codes include `TRACK_NOT_FOUND`, `INVALID_ID`, `NOT_FOUND`,
`FORBIDDEN`, `BAD_REQUEST`, `STREAM_ERROR`, `TLS_REQUIRED`,
`TLS_NOT_CONFIGURED`, `GRANT_REVISION_CONFLICT`, `STALE_CURSOR` and
`INTERNAL_ERROR`.

Server identity is a persisted UUID in `{MICHI_CONFIG_PATH}/server_id`. Michi
Link identity and Michi ID are separate cryptographic concepts; see
[MICHI_LINK.md](MICHI_LINK.md).

## Pagination, cursors and idempotency

- Collection endpoints accept `limit` (and sometimes `pageSize`). Supplying both
  with different values returns `400`.
- Large catalogs use HMAC-signed keyset cursors (`cur2_*`) bound to the server,
  endpoint, sort, filters and principal scope. A stale or mismatched cursor
  returns `409 STALE_CURSOR` with recovery guidance.
- Bare numeric offsets remain accepted for compatibility.
- Limits are endpoint-specific; catalog pages are capped, search is capped lower
  than the full catalog, and history/playlists have their own caps.
- Mutating queue, playlist-play and playback-control operations require an
  idempotency key/operation ID. Reusing a key with a different body is a
  conflict, not a replay.

## Public and bootstrap

| Method | Path | Purpose |
| --- | --- | --- |
| GET | `/api/v1/server/info` | Server identity, version, API version and capability projection |
| GET | `/api/v1/capabilities` | Capability maturity and evidence projection |
| GET | `/api/v1/status` | Public status/health summary |
| GET | `/api/v1/health/live` | Liveness probe |
| GET | `/api/v1/health/ready` | Readiness probe |
| GET | `/api/v1/discovery/status` | Discovery/presence status |
| GET | `/api/v1/policy` | Public policy/capability policy surface |
| POST | `/api/v1/identity/prove` | Bounded identity proof (≤512 B) |

## Authentication

| Method | Path | Notes |
| --- | --- | --- |
| POST | `/api/v1/auth/challenge` | Begin login; no bearer |
| POST | `/api/v1/auth/session` | Create a session; no bearer |
| POST | `/api/v1/auth/session/token/refresh` | Refresh a session token |
| POST | `/api/auth/login` | Legacy login |
| POST | `/api/auth/register` | Legacy registration, only when enabled |
| POST | `/api/auth/logout` | Legacy logout |
| GET | `/api/auth/check` | Legacy auth status |

Local accounts use Argon2. Pairing and login have dedicated per-IP rate limits;
general API rate limiting is token-bucket based.

## Pairing, Link, Home and access control

| Method | Path | Purpose / policy |
| --- | --- | --- |
| POST | `/api/v1/pair/start` | Start a pairing session (bounded, 10/min/IP) |
| POST | `/api/v1/pair/confirm` | Confirm a pairing PIN |
| GET | `/api/v1/pair/sessions` | List pairing sessions (admin) |
| POST | `/api/v1/pair/sessions/:id/cancel` | Cancel a pairing session (admin) |
| POST | `/api/v1/pair/qr` | Generate a Home QR (admin, TLS) |
| GET | `/api/v1/pair/qr/:code/status` | QR claim status |
| POST | `/api/v1/pair/qr/:code/claim` | Claim a QR (public, bounded) |
| GET | `/api/v1/pair/qr/:code/svg` | QR SVG |
| GET | `/api/v1/link/devices` | Linked devices (admin) |
| POST | `/api/v1/devices/revoke` | Revoke a device (admin) |
| POST | `/api/v1/devices/discover` | Trigger/return discovery snapshot (admin) |
| GET | `/api/v1/discovery/whisker` | Whisker presence snapshot |
| GET | `/api/v1/home/dashboard` | Home dashboard (`hub.read`) |
| GET | `/api/v1/home/info` | Home information (admin) |
| GET | `/api/v1/home/roster` | Home roster (admin) |
| GET | `/api/v1/home/revocations` | Revocation state (admin) |
| POST | `/api/v1/home/revoke` | Revoke a Home principal (admin, TLS) |
| GET/POST | `/api/v1/home/outbox`, `/outbox/retry` | Revocation outbox |
| GET | `/api/v1/home/enrollment/pending` | Pending enrollment requests (admin, TLS) |
| POST | `/api/v1/home/enrollment/:id/approve` | Approve enrollment (admin, TLS) |
| POST | `/api/v1/home/enrollment/:id/reject` | Reject enrollment (admin, TLS) |
| POST | `/api/v1/home/members/enroll` | Enroll a Home member (admin, TLS) |
| GET | `/api/v1/access/me` | Effective access for the caller |
| GET | `/api/v1/access/requests` | Caller's permission requests |
| GET/POST | `/api/v1/admin/access/policies` | Global policies (admin) |
| GET/POST | `/api/v1/admin/access/grants` | Grants (admin) |
| GET/PUT/DELETE | `/api/v1/admin/access/grants/:id` | Grant lifecycle (admin) |
| GET/POST | `/api/v1/admin/access/requests`, `/approve`, `/reject` | Permission requests (admin) |
| GET | `/api/v1/admin/access/audit` | Access audit (admin) |

Home enrollment endpoints (`/api/v1/home/enrollment/challenge`,
`/api/v1/home/enrollment/request` and `/api/v1/home/enrollment/:id/status`) are
TLS-only and deliberately do not rely on the general v1 bearer middleware.
They fail closed when TLS is not configured.

## Library, catalog and search

| Method | Path | Policy |
| --- | --- | --- |
| GET | `/api/v1/library/stats` | `catalog.read` |
| GET | `/api/v1/library/health` | `catalog.read` |
| POST | `/api/v1/library/scan` | `library.maintenance` |
| GET | `/api/v1/library/duplicates` | `library.maintenance` |
| GET | `/api/v1/tracks` | `catalog.read`; keyset paginated |
| GET | `/api/v1/tracks/:id` | `catalog.read` |
| GET | `/api/v1/albums` | `catalog.read` |
| GET | `/api/v1/albums/:id` | `catalog.read` |
| GET | `/api/v1/albums/:key/health` | `catalog.read` |
| GET | `/api/v1/artists/:name/insights` | `catalog.read` |
| GET | `/api/v1/search` | `catalog.read` |
| GET | `/api/v1/search/advanced` | `catalog.read` |
| GET | `/api/v1/artwork/:id` | `catalog.read` |

There is no `/api/v1/artists` collection endpoint and no
`/api/v1/albums/:id/tracks` endpoint; artist and album track views are derived
through the catalog/search APIs. The WebUI and clients should use the registered
routes rather than assuming a CRUD-shaped catalog.

## Streaming and downloads

| Method | Path | Policy |
| --- | --- | --- |
| GET | `/api/v1/stream/:id` | `stream.read`; Range `200/206/416` |
| GET | `/api/v1/hls/:id/:segment` | `stream.read`; HLS VOD |
| GET | `/api/v1/stream/proxy/:source`, `/stream/proxy/:source/episode/:id` | `stream.read` |
| GET | `/api/v1/tracks/:id/stream` | `catalog.read` (legacy-compatible path) |
| GET | `/api/v1/tracks/:id/download` | `aircat.pull` |
| GET | `/api/v1/download/:id` | `aircat.pull` |

The two streaming paths intentionally expose different scopes:
`/stream/:id` requires `stream.read`, while `/tracks/:id/stream` is authorized by
`catalog.read`. New integrations should use `/stream/:id` unless they require
the legacy download/stream behavior.

## Playlists, favorites, shares and chains

| Method | Path | Policy |
| --- | --- | --- |
| GET/POST | `/api/v1/playlists` | `playlist.read` / `playlist.write` |
| GET/PUT/DELETE | `/api/v1/playlists/:id` | `playlist.read` / `playlist.write` |
| GET/POST | `/api/v1/playlists/:id/tracks` | `playlist.read` / `playlist.write` |
| POST/DELETE | `/api/v1/playlists/:pid/tracks/:tid` | `playlist.write` |
| PUT/DELETE | `/api/v1/playlists/:pid/entries/:eid` | `playlist.write` |
| POST | `/api/v1/playlists/:id/play` | `playlist.read` + `playback.control` + `queue.write` |
| PUT | `/api/v1/playlists/:id/reorder` | `playlist.write` |
| GET | `/api/v1/playlists/:id/export/m3u` | `playlist.read` |
| GET/POST | `/api/v1/playlists/smart` | `playlist.read` / `playlist.write` |
| GET/POST | `/api/v1/shares` | Playlist sharing |
| GET/DELETE | `/api/v1/shares/:id` | Playlist sharing |
| GET | `/api/v1/starred` | `catalog.read` |
| POST | `/api/v1/star/:id` | `playlist.write` |
| POST | `/api/v1/rate/:id` | `playlist.write` |
| GET/POST | `/api/v1/chains` | `playback.read` / `playback.control` |
| GET | `/api/v1/chains/:id` | `playback.read` |
| POST | `/api/v1/chains/:id/play` | `playback.control` + `output.control` |
| POST | `/api/v1/chains/:id/stop` | `playback.control` + `output.control` |

Bookmarks are exposed through the v1 bookmark routes and are part of the
library/playback model.

## History and bookmarks

| Method | Path | Policy |
| --- | --- | --- |
| GET | `/api/v1/history` | `catalog.read`; paginated |
| DELETE | `/api/v1/history` | `playlist.write` |
| GET | `/api/v1/history/stats` | `catalog.read` |
| GET | `/api/v1/history/export` | `catalog.read` |
| GET | `/api/v1/bookmarks` | `catalog.read` |
| POST | `/api/v1/bookmarks` | `playlist.write` |
| GET | `/api/v1/bookmarks/:track_id` | `catalog.read` |
| DELETE | `/api/v1/bookmarks/:track_id` | `playlist.write` |

## Playback, queue and handoff

| Method | Path | Notes |
| --- | --- | --- |
| GET/POST | `/api/v1/playback/state` | Read/update playback projection |
| GET/POST | `/api/v1/playback/output` | Read/select output target |
| POST | `/api/v1/playback/control` | Idempotent play/pause/seek/next |
| POST | `/api/v1/playback/seek` | Seek |
| GET/POST | `/api/v1/playback/session` | Current session |
| POST | `/api/v1/playback/session/restore` | Restore a session |
| POST | `/api/v1/playback/restore` | Recovery path |
| POST | `/api/v1/playback/handoff` | Handoff request |
| POST | `/api/v1/playback/record` | Record play/scrobble |
| GET | `/api/v1/playback/sessions/active` | Active sessions |
| POST | `/api/v1/player/handoff` | Player-originated handoff |
| POST | `/api/v1/player/announce` | Player announcement |
| GET | `/api/v1/queue` | Read queue |
| POST/PUT/DELETE | `/api/v1/queue/items`, `/repeat`, `/shuffle`, `/jump`, `/transfer`, `/reorder`, `/save`, `/reconcile`, `/:queue_id` | Queue mutation; idempotency required |
| GET/POST | `/api/v1/queue/saved` | Saved queues |
| GET | `/api/v1/players` | Known players |
| GET | `/api/v1/queues` | Known queues |
| POST | `/api/v1/stream/handoff/offer` | Direct stream handoff |
| POST | `/api/v1/playback-transfer/prepare` | PawPass prepare |
| POST | `/api/v1/playback-transfer/commit` | PawPass commit |
| POST | `/api/v1/playback-transfer/abort` | PawPass abort |

Playback-transfer routes are beta. The current commit path validates the
transfer state and requires a non-empty grant, but does not independently
re-verify the grant cryptographically. Do not treat PawPass as a security
boundary; the receiver authority is the final arbiter.

## Receivers and rooms

| Method | Path | Notes |
| --- | --- | --- |
| GET | `/api/v1/receivers` | List receivers (`output.read`) |
| GET/DELETE | `/api/v1/receivers/:id` | Receiver details/removal |
| POST | `/api/v1/receivers/pair/start` | Start pairing (admin) |
| POST | `/api/v1/receivers/pair/confirm` | Confirm pairing (admin) |
| POST | `/api/v1/receivers/discover/pair` | Pair a discovered receiver |
| POST | `/api/v1/receivers/:id/auth` | Receiver authorization |
| POST | `/api/v1/receivers/:id/takeover` | Explicit takeover (admin) |
| POST | `/api/v1/receivers/:id/session/start` | Start session (`output.control`) |
| POST | `/api/v1/receivers/:id/session/stop` | Stop session |
| POST | `/api/v1/receivers/:id/volume` | Per-device volume |
| POST | `/api/v1/receivers/:id/heartbeat` | Session heartbeat |
| GET/POST | `/api/v1/receivers/groups` | Receiver groups |
| POST | `/api/v1/receivers/groups/:id/sync` | Group routing |
| GET | `/api/v1/rooms` | Room list |
| POST | `/api/v1/rooms/:id/play` | Play in a room (`playback.control` + `output.control`) |
| GET | `/api/v1/rooms/status` | Room status |
| POST | `/api/v1/rooms/:id/volume`, `/mute` | Room volume/mute |
| GET/POST | `/api/v1/rooms/groups`, `/groups/:id` | Room groups (`rooms.manage`) |

Receiver group fanout is not advertised as synchronized multiroom. The rooms
API currently reports `snapcast_available: false`; Snapcast support exists in
the rooms layer but is not a production claim.

## Michi Sync

| Method | Path | Notes |
| --- | --- | --- |
| GET | `/api/v1/sync/capabilities` | Sync capability projection |
| GET | `/api/v1/sync/devices` | Sync peers |
| GET/DELETE | `/api/v1/sync/devices/:id` | Peer details/removal |
| POST | `/api/v1/sync/pair/start`, `/pair/confirm` | Peer pairing (admin) |
| GET | `/api/v1/sync/manifest` | Paged manifest, `has_more`/cursor |
| GET | `/api/v1/sync/manifest/delta` | Delta manifest |
| GET/POST | `/api/v1/sync/state` | Playback state sync |
| POST | `/api/v1/sync/upload/init` | Start resumable upload |
| PUT | `/api/v1/sync/upload/:id/chunk` | Upload a chunk |
| GET | `/api/v1/sync/upload/:id/status` | Upload status |
| POST | `/api/v1/sync/upload/file` | Upload file (bounded base64 path) |
| POST | `/api/v1/sync/playlist` | Playlist sync |
| GET | `/api/v1/changes` | Change feed |

Remote sync traffic is fail-closed behind the configured network policy. A
Mobile client that does not consume `has_more` must not assume a complete
manifest.

## AirCat

| Method | Path | Notes |
| --- | --- | --- |
| GET | `/api/v1/aircat/manifest` | Original-file manifest (`aircat.pull`) |
| POST | `/api/v1/aircat/authorize` | Signed, time-bounded pull grant (≤64 KiB) |
| GET | `/api/v1/aircat/download/:remote_id` | Original download with grant |
| GET | `/api/v1/aircat/status` | Transfer/authorization status (`hub.read` + Home/admin check) |
| GET | `/api/v1/aircat/enrollment-qr`, `/svg` | Admin enrollment QR (TLS) |
| POST | `/api/v1/aircat/push/propose` | Propose a push (≤8 KiB) |
| POST | `/api/v1/aircat/push/:id/upload` | Upload/continue staged bytes |
| PUT | `/api/v1/aircat/push/:id/chunks/:offset` | Resumable chunk (bounded) |
| POST | `/api/v1/aircat/push/:id/commit` | Verify and publish |
| POST | `/api/v1/aircat/push/:id/retry` | Retry `IMPORT_PENDING` against a writable root |
| POST | `/api/v1/aircat/push/:id/cancel` | Cancel a session atomically |
| GET | `/api/v1/admin/aircat/roots` | Authorized destination roots (admin) |
| GET | `/api/v1/admin/aircat/push/sessions` | Push sessions for Transfer Center (admin) |

AirCat strict routes require TLS. `202 IMPORT_PENDING` is staged and verified,
not published. Only `PUBLISHED` means the file is indexed in the library.
`PROPOSED` is not a runtime state in the current push flow; a proposal enters
`ADMITTED`.

## Hub, settings and administration

| Method | Path | Notes |
| --- | --- | --- |
| GET | `/api/v1/hub/summary` | Sanitized Hub summary |
| GET | `/api/v1/hub/activity` | Own activity |
| GET | `/api/v1/settings/safe` | Safe settings (`settings.read`) |
| PUT | `/api/v1/settings/safe` | CAS update (`settings.write.safe`, `If-Match`) |
| GET/PUT | `/api/v1/settings` | Full settings (admin) |
| GET | `/api/v1/health/mounts`, `/storage`, `/verify`, `/self-test` | Health/diagnostics |
| GET | `/api/v1/diagnostics` | Sanitized diagnostics (admin) |
| GET | `/api/v1/audit/log` | Audit log (admin) |
| GET/POST | `/api/v1/backup`, `/backup/restore` | Backup/restore (admin) |
| GET | `/api/v1/config/validate` | Config validation |
| GET/POST | `/api/v1/modules`, `/modules/:name` | Module status/config (admin) |
| GET/POST | `/api/v1/setup/*` | First-run setup |
| GET/POST | `/api/v1/update/*` | Version/update detection (admin) |
| GET/POST | `/api/v1/jobs`, `/jobs/:id` | Background jobs |
| GET/POST | `/api/v1/webhook`, `/webhook/test` | Webhook config/test |
| GET/POST | `/api/v1/radio/stations`, `/stations/:id` | Radio stations |
| GET/POST | `/api/v1/sources`, `/sources/:id` | External/podcast sources |

The update checker queries GitHub releases and reports SemVer candidates. It
does not install or restart Docker images.

## Radio, sources and podcasts

| Method | Path | Notes |
| --- | --- | --- |
| GET/POST | `/api/v1/radio/stations` | List/create stations (`catalog.read` / `playlist.write`) |
| PUT/DELETE | `/api/v1/radio/stations/:id` | Update/delete a station |
| POST | `/api/v1/radio/stations/:id/test` | Test a station URL |
| POST | `/api/v1/radio/stations/:id/favorite` | Toggle favorite |
| GET/POST | `/api/v1/sources` | List/add external or podcast sources |
| DELETE | `/api/v1/sources/:id` | Remove a source |
| GET | `/api/v1/sources/:source_id/episodes` | Podcast episodes |
| PUT | `/api/v1/sources/episodes/:id` | Update episode state |
| GET | `/api/v1/stream/proxy/:source_id` | SSRF-safe source proxy |
| GET | `/api/v1/stream/proxy/episode/:episode_id` | SSRF-safe episode proxy |

## Events

| Method | Path | Notes |
| --- | --- | --- |
| GET | `/api/v1/events` | WebSocket; requires playback read scope |
| GET | `/api/v1/events/sse` | Server-Sent Events |
| GET | `/api/ws` | Legacy WebSocket only |

There is no `/api/v1/ws`. Clients that need v1 realtime must use
`/api/v1/events`.

## Legacy `/api/*`

Legacy routes remain registered for existing clients. They include status,
library scan/stats, tracks, search, albums/artists, artwork, playlists, shared
playlists, playback state/record, history, stream/HLS, auth and WebSocket.

Legacy behavior differs from v1:

- Bearer enforcement depends on whether local auth is enabled.
- Destructive library and playback mutations have additional admin/scope checks.
- Error envelopes and pagination are not identical to v1.
- OpenAPI coverage is legacy-only.

New integrations should target `/api/v1`; do not build new features against
legacy routes.

## OpenAPI and Swagger

Swagger UI is mounted at `/api/docs` and the document at
`/api-docs/openapi.json`.

Current coverage is intentionally limited: OpenAPI describes the legacy
handlers annotated with `#[utoipa::path]`. It does **not** describe `/api/v1`
routes, pairing, AirCat, sync, rooms, receivers, queue, Home or admin ACL. The
Swagger UI is therefore a legacy reference, not a complete v1 contract.

## Related documents

- [Michi Link contract](MICHI_LINK.md)
- [Architecture](ARCHITECTURE.md)
- [AirCat runbook](AIRCAT_RUNBOOK.md)
- [Client integration spec](CLIENT_INTEGRATION_SPEC.md)
