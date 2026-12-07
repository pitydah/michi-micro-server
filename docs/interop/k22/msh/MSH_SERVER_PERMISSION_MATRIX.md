# MSH Server Permission Matrix (G0/G1)

## Five Separated Authorization Decisions

1. **Discovery**: mDNS / Whisker / `/api/v1/server/info` — NEVER grants authorization.
2. **Transport & Identity**: Direct TLS / verified trusted proxy HTTPS + Ed25519/SPKI/PoP where required.
3. **Trust / Membership**: Home membership certificate + revocation store OR PIN device pairing record.
4. **Authenticated Session**: Active admin/user session, PIN device token, or HTTPS Home session (`michi_home_*`).
5. **Effective Permission**: `identity_verified AND active_session AND network_policy AND service_enabled AND granted_scope AND resource_allowed`.

## Principal Kinds

| Principal Kind | Source Credential | Default Scopes (when no explicit DB grant row exists) | Can Escalate to Admin? |
| --- | --- | --- | --- |
| `AdminUser` | Verified `auth_sessions` cookie/bearer where `users.is_admin = 1` | Full admin + all Hub scopes | Native admin |
| `NonAdminUser` | Verified `auth_sessions` cookie/bearer where `users.is_admin = 0` | Conservative: `catalog.read`, `playlist.read`, `playback.read`, `hub.read` (plus explicit grants) | NO |
| `PinDevice` | Verified `michi_link::TokenStore` `Device` token | Conservative compatibility set controlled by policy + explicit grants (never admin, never `aircat.push`, never `settings.write.safe`, never `device.manage`, never `security.admin`, never `maintenance.admin`) | NO |
| `HomeMember` | Verified HTTPS `michi_home_*` session + active `home_members` + unrevoked | Explicit DB grants (or conservative initial Hub defaults: `catalog.read`, `playlist.read`, `playback.read`, `playback.control`, `queue.write`, `aircat.pull`, `hub.read` unless narrowed/revoked by admin grant row) | NO |

## Canonical Scopes

| Scope | Routes / Operations |
| --- | --- |
| `catalog.read` | `GET /api/v1/tracks`, `GET /api/v1/tracks/:id`, `GET /api/v1/albums`, `GET /api/v1/albums/:id`, `GET /api/v1/search`, `GET /api/v1/search/advanced`, `GET /api/v1/artwork/:id`, `GET /api/v1/library/stats`, `GET /api/v1/library/health`, `GET /api/v1/starred`, `GET /api/v1/history`, `GET /api/v1/history/stats`, `GET /api/v1/bookmarks`, `GET /api/v1/bookmarks/:track_id`, `GET /api/v1/artists/:name/insights`, `GET /api/v1/albums/:key/health`, `GET /api/v1/tracks/:id/stream`, `GET /api/v1/stream/:id`, `GET /api/v1/hls/:id/:segment` |
| `playlist.read` | `GET /api/v1/playlists`, `GET /api/v1/playlists/:id`, `GET /api/v1/playlists/:id/tracks`, `GET /api/v1/playlists/:id/export/m3u` |
| `playlist.write` | `POST /api/v1/playlists`, `PUT/POST /api/v1/playlists/:id`, `DELETE /api/v1/playlists/:id`, `POST /api/v1/playlists/:id/tracks`, `POST/DELETE /api/v1/playlists/:playlist_id/tracks/:track_id`, `PUT /api/v1/playlists/:id/reorder`, `POST /api/v1/playlists/smart`, `POST /api/v1/star/:id`, `POST /api/v1/rate/:id`, `POST /api/v1/bookmarks`, `DELETE /api/v1/bookmarks/:track_id` |
| `playback.read` | `GET /api/v1/playback/state`, `GET /api/v1/playback/session/:session_id`, `GET /api/v1/queue`, `GET /api/v1/queue/saved`, `GET /api/v1/sessions/active`, `GET /api/v1/events`, `GET /api/v1/events/sse` |
| `playback.control` | `POST /api/v1/playback/control`, `POST /api/v1/playback/seek`, `POST /api/v1/playback/session`, `POST /api/v1/playback/session/restore`, `POST /api/v1/playback/restore`, `POST /api/v1/playback/record`, `POST /api/v1/playback/handoff`, `POST /api/v1/player/handoff`, `POST /api/v1/player/announce`, `POST /api/v1/stream/handoff/offer`, `POST /api/v1/playback-transfer/*` |
| `queue.write` | `POST /api/v1/queue/items`, `DELETE /api/v1/queue/items/:item_id`, `POST /api/v1/queue/repeat`, `POST /api/v1/queue/shuffle`, `POST /api/v1/queue/jump`, `POST /api/v1/queue/transfer`, `PUT /api/v1/queue/reorder`, `DELETE /api/v1/queue/:queue_id`, `POST /api/v1/queue/save`, `POST /api/v1/queue/reconcile` |
| `output.read` | `GET /api/v1/playback/output`, `GET /api/v1/receivers`, `GET /api/v1/receivers/:id`, `GET /api/v1/receivers/groups`, `GET /api/v1/rooms`, `GET /api/v1/rooms/groups`, `GET /api/v1/rooms/groups/:id`, `GET /api/v1/discovery/whisker` |
| `output.control` | `PUT/POST /api/v1/playback/output`, `POST /api/v1/receivers/:id/session/start`, `POST /api/v1/receivers/:id/session/stop`, `POST /api/v1/receivers/:id/volume`, `POST /api/v1/receivers/:id/heartbeat`, `POST /api/v1/rooms/:id/play` |
| `rooms.manage` | `POST /api/v1/rooms`, `POST /api/v1/receivers/groups`, `POST /api/v1/receivers/groups/:group_id/sync`, `POST /api/v1/rooms/groups`, `PUT/DELETE /api/v1/rooms/groups/:id`, `POST /api/v1/rooms/groups/:id/activate`, `POST /api/v1/rooms/groups/:id/deactivate`, `POST /api/v1/rooms/groups/:id/mode` |
| `aircat.pull` | `GET /api/v1/aircat/manifest`, `POST /api/v1/aircat/authorize`, `GET /api/v1/aircat/download/:remote_id`, `GET /api/v1/aircat/status`, `GET /api/v1/tracks/:id/download`, `GET /api/v1/download/:id` |
| `aircat.push` | `POST /api/v1/aircat/push/propose`, `POST /api/v1/aircat/push/:session_id/upload`, `POST /api/v1/aircat/push/:session_id/commit`, `POST /api/v1/aircat/push/:session_id/cancel`, `GET /api/v1/aircat/push/:session_id` |
| `sync.read` | `GET /api/v1/sync/manifest`, `GET /api/v1/sync/manifest/delta`, `GET /api/v1/sync/upload/:file_id/status`, `GET /api/v1/changes`, `GET /api/v1/activity/my` |
| `sync.write` | `POST /api/v1/sync/state`, `POST /api/v1/sync/upload/init`, `POST /api/v1/sync/upload/:file_id/chunk`, `POST /api/v1/sync/upload/file`, `POST /api/v1/sync/playlist` |
| `hub.read` | `GET /api/v1/access/me`, `POST /api/v1/access/requests`, `GET /api/v1/hub/summary`, `POST /api/v1/policy/lan`, `GET /api/v1/home/dashboard`, `GET /api/v1/activity/my` |
| `library.maintenance` | `POST /api/v1/library/scan`, `GET /api/v1/library/duplicates` |
| `settings.read` | `GET /api/v1/settings/safe` |
| `settings.write.safe` | `PUT /api/v1/settings/safe` (whitelisted safe fields only, CAS revision required) |
| `admin` (`device.manage`, `security.admin`, `maintenance.admin`) | All `/api/v1/admin/*`, `/api/v1/home/*` (except `/home/dashboard`), `/api/v1/pair/sessions*`, `/api/v1/pair/qr` (create), `/api/v1/devices/*`, `/api/v1/link/devices`, `/api/v1/settings`, `/api/v1/backup*`, `/api/v1/audit*`, `/api/v1/config*`, `/api/v1/diagnostics*`, `/api/v1/health/*`, `/api/v1/import*`, `/api/v1/jobs*`, `/api/v1/modules*`, `/api/v1/setup*`, `/api/v1/sources*`, `/api/v1/webhook*`, `/api/v1/transcode*`, `/api/v1/update*`, `/api/v1/aircat/enrollment-qr*`, `/api/v1/receivers/pair/*`, `/api/v1/receivers/discover/pair`, `/api/v1/receivers/:id/auth`, `/api/v1/receivers/:id/takeover`, `DELETE /api/v1/receivers/:id`, `/api/v1/receivers/:id/stream/test_pcm` |

## Preset Profiles (Expand to Explicit Scope Lists)

| Profile | Explicit Scopes |
| --- | --- |
| `library_only` | `hub.read`, `catalog.read`, `playlist.read`, `playback.read` |
| `music_control` | `hub.read`, `catalog.read`, `playlist.read`, `playback.read`, `playback.control`, `queue.write`, `output.read`, `output.control` |
| `playlist_collab` | `hub.read`, `catalog.read`, `playlist.read`, `playlist.write`, `playback.read` |
| `transfers` | `hub.read`, `catalog.read`, `playlist.read`, `aircat.pull`, `aircat.push`, `sync.read`, `sync.write` |
| `limited_manage` | `hub.read`, `catalog.read`, `playlist.read`, `playback.read`, `output.read`, `output.control`, `rooms.manage`, `library.maintenance`, `settings.read`, `settings.write.safe` |
