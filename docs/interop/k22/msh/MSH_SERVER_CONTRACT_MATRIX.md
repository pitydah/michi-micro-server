# MSH Server Contract Matrix (G0 Audit)

Baseline verified against:
- Micro Server `main` @ `00fd9faa925bf826a2d98bd132f8c748203f8ef0`
- Mobile (read-only) `fix/r1732-physical-pairing-recovery` @ `7f98a046e307a3262d526f0ba61d078006387fad` (`LinkClient.kt`)
- Frozen Michi Link @ `c21692c8a47e6d141df8d3a26fed619a1cc531ff`

| Domain | Endpoint | Method | Mobile LinkClient Expectation | Current Micro Server (G0) | Target K22 MSH Contract |
| --- | --- | --- | --- | --- | --- |
| Access | `/api/v1/access/me` | GET | Future Hub consumer | Missing | Effective principal, scopes, revision, services, deny reasons |
| Access Admin | `/api/v1/admin/access/grants` | GET, POST | Admin WebUI / operator | Missing | List / upsert explicit device grants (admin only, audited) |
| Access Admin | `/api/v1/admin/access/grants/:principal_id` | GET, PUT, DELETE | Admin WebUI / operator | Missing | Inspect / update / revoke explicit device grants |
| Access Request | `/api/v1/access/requests` | POST | Authenticated device | Missing | Submit scope request bound to authenticated principal |
| Access Admin | `/api/v1/admin/access/requests` | GET | Admin WebUI / operator | Missing | List pending requests; approve/reject endpoints |
| Policy | `/api/v1/policy/lan` | POST | Authenticated policy probe | Public (`v1_public_routes`), fallback IP `127.0.0.1` | Authenticated (`v1_link_routes_with_auth`), fail-closed IP |
| Catalog | `/api/v1/tracks` | GET | `TrackListResponseDto` (`tracks`/`total`) | Unbounded when `limit` omitted; no `total`/`has_more` | Bounded pagination (`limit`/`offset`/`cursor`), `total`, `has_more`, `next_cursor`, `catalog_revision` |
| Catalog | `/api/v1/albums` | GET | `ListResponse<AlbumDto>` (`items`,`total`,`page`,`page_size`) | Missing in v1 | Implemented with stable deterministic album IDs, `items`+`albums`, pagination |
| Catalog | `/api/v1/albums/:id` | GET | `AlbumDetailDto` (`album`, `tracks`) | Missing in v1 | Implemented returning `{album, tracks}` with sanitized Track DTOs |
| Catalog | `/api/v1/search` | GET | `SearchResponseDto` (`results`) | Returns `{tracks: [...]}` only | Returns BOTH `tracks` and `results`, bounded pagination, sanitized DTO |
| Artwork | `/api/v1/artwork/:id` | GET | Binary image | No ETag/304, no size/MIME hardening | `catalog.read`, ETag/If-None-Match 304, safe MIME allowlist |
| Playlists | `/api/v1/playlists` | GET, POST | `ListResponse<PlaylistDetailDto>` / `PlaylistDetailDto` | `{playlists: [...]}` / `{playlist: ...}` | Backwards-compatible `playlists` + `items` + pagination + `version` |
| Playlists | `/api/v1/playlists/:id` | GET, PUT, POST, DELETE | Mobile calls `POST` for update; WebUI calls `PUT` | `GET`, `PUT`, `DELETE` only | Support `PUT` and `POST` update, `If-Match`/version `409` concurrency |
| Playlists | `/api/v1/playlists/:id/tracks` | GET, POST | `TrackListResponseDto`, `POST` with `track_ids` | `GET` leaks `file_path`; no `POST` | Sanitized tracks (zero `file_path`), `entry_id`, `version`, `POST` batch update |
| Playback | `/api/v1/playback/state` | GET | `PlaybackStateDto` | Calls `get_or_create_active_queue` (writes DB on GET), minimal `current_track` | Strictly read-only, additive Signal Truth (`artwork_id`, `sample_rate`, `bit_depth`, `channels`) |
| Playback | `/api/v1/playback/control` | POST | `PlaybackControlRequestDto` | No idempotency receipt | Optional `Idempotency-Key`/`operation_id` receipt + 409 mismatch |
| Events | `/api/v1/events/sse` | GET | SSE stream, no redirect | 64-slot `try_send` silently drops events & lag notice | Guaranteed lag/resync delivery or disconnect, scope filtering, targeted revocation |
| AirCat Pull | `/api/v1/aircat/*` & `/download` | GET, POST | Pinned HTTPS + signed grant | `/download` & `/stream` lack `aircat.pull` scope check | `aircat.pull` scope enforced; `/download` cannot bypass AirCat grant |
| AirCat Push | `/api/v1/aircat/push/*` | POST, PUT, GET | Future bidirectional AirCat | Missing | Durable state machine (`PROPOSED->...->PUBLISHED/IMPORT_PENDING`), streaming SHA-256, `/music:ro` honest |
| Sync | `/api/v1/sync/*` | GET, POST | `SyncManifestDto`, `syncState` | Trusts body `uploaded_by`/`original_path`; `None` ConnectInfo treated as loopback | Owner bound to `AuthenticatedPrincipal`, `sync.read`/`sync.write`, fail-closed ConnectInfo |
| Activity | `/api/v1/activity/my` | GET | Device own jobs | Missing | Returns only authenticated principal's own transfer/sync jobs |
| Hub | `/api/v1/hub/summary` | GET | Sanitized operational status | Missing | `hub.read` sanitized operational summary without paths/secrets |
| Delegated Settings | `/api/v1/settings/safe` | GET, PUT | Limited management | Missing | `settings.read`/`settings.write.safe`, whitelisted fields + CAS revision |
