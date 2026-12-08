# K22-R3 Mobile Handoff for OpenCode (Michi Music Mobile)

## 1. Provenance and Read-Only Boundary

- **Target consumer repository**: `/home/cristian/michi-music-mobile` (STRICTLY READ-ONLY during K22-R3).
- **Mobile HEAD inspected**: `master` at `8f526bc211e692d5bb6cba2f65f9fc2950d53f11` (historical R1.7.3.2 branch `fix/r1732-physical-pairing-recovery` at `953c178c645f86eceb1dd44b7de27656d84556c3`; functional commit `2e6cce12421b946de5afef0695c7d81ae39845d9`).
- **Michi Link pin**: `c21692c8a47e6d141df8d3a26fed619a1cc531ff` (`v1+r1.7.2+ml006-locked`, untouched; unpublished additive proposal exported in `target/release-evidence/k22-r3/michi_link_r3_proposal.patch`, `SB01 = SIGNOFF_PENDING`).
- **Do NOT regress KR-15..KR-24**: Existing strict PIN capability policy (`ServerPinCapabilityPolicy.kt`), 22-phase `PairingDiagnostics.kt`, Ed25519/BLAKE3 trust, durable registry, and late-activation fencing are verified and preserved.
- **Protected Mobile branches/work**: UI9, Metadata Editor, Artist Enrichment, Michi Intelligence, Atlas, and Kitty AI remain out-of-scope for remote MSH catalogs; do NOT fuse remote tracks into local library or enrich remote metadata on the phone.

## 2. Dependency Matrix and Status Classification

Status legend:
- `VERIFIED_BILATERAL`: Proven working end-to-end between Mobile code and K22-R3 Micro Server in isolated HTTPS lab.
- `SERVER_FIXED`: Implemented and verified on Micro Server; backward-compatible or immediately effective without breaking current Mobile.
- `CLIENT_ACTION_REQUIRED`: Micro Server provides the canonical endpoint/contract, but Mobile `8f526bc2` does not yet consume it (`BLOCKED_CLIENT`).
- `CONTRACT_PENDING`: Requires explicit cross-repo Michi Link sign-off (`SB01 = SIGNOFF_PENDING`) before updating `vendor/michi-link`.

| Area | Mobile Symbol / File (`8f526bc2`) | Server Endpoint / Contract | Classification | Action / Acceptance Criterion |
|---|---|---|---|---|
| Link / PIN Capability Truth (MS-PH10.4) | `app/src/main/java/org/michimusic/mobile/sync/ServerPinCapabilityPolicy.kt` (`ServerPinCapabilityPolicy.evaluate`), `SyncViewModel.kt:806,905` | `GET /api/v1/server/info` -> `capabilities.pair_start_v1` strict JSON boolean (`true`/`false`), never `"true"`/`0`/`1` | `VERIFIED_BILATERAL` | Keep strict boolean rejection (`contract_mismatch`). Never accept coerced strings/ints. |
| Pairing Diagnostics Correlation | `app/src/main/java/org/michimusic/mobile/diagnostics/PairingDiagnostics.kt` (22 phases) | Server boundary events + `scripts/correlate_pairing_diagnostics.py` | `VERIFIED_BILATERAL` | Preserve `MichiInterop` tag and operation IDs; never log raw PINs or bearer tokens. |
| Home Enrollment and Auth | `app/src/main/java/org/michimusic/mobile/devices/home/HomeEnrollmentCoordinator.kt` | `POST /api/v1/home/enrollment/request`, `GET /api/v1/home/enrollment/status`, `POST /api/v1/home/auth/*` | `VERIFIED_BILATERAL` | Membership proves identity only; fresh devices receive conservative read-only grants (`catalog.read`, `playback.read`, `queue.read`, `playlists.read`, `hub.read`). |
| Effective Access and Grants | Missing in `michi-link-client/src/main/java/org/michimusic/link/LinkClient.kt` | `GET /api/v1/access/me`, `GET/POST /api/v1/access/requests`, `PUT /api/v1/admin/access/grants/:principal_id` (5 presets: `library_only`, `music_control`, `playlist_collab`, `transfers`, `limited_manage`, CAS `expected_revision`) | `CLIENT_ACTION_REQUIRED` | Call `GET /api/v1/access/me` immediately after auth and on `access.grant.updated`/`revoked` SSE events. Gate UI controls strictly by effective scopes and `global_policies`. Never assume admin or mutation rights. |
| Scalable Remote Library Pagination | `michi-link-client/src/main/java/org/michimusic/link/LinkClient.kt:978` (`fetchLibrary()` calls bare `GET /api/v1/tracks` without pagination!) | `GET /api/v1/tracks?cursor=<cur1_...>&limit=<1..500>&q=...`; headers `X-Michi-Pagination-Truncated`, `X-Michi-Total-Tracks`, `X-Michi-Catalog-Revision`; `409 STALE_CURSOR`, `400 INVALID_CURSOR` | `CLIENT_ACTION_REQUIRED` | Replace bare `fetchLibrary()` for remote browsing with cursor-paginated `fetchTracksPage(cursor, limit, query)`. Handle `409 STALE_CURSOR` by resetting to page 1. Namespace track IDs per `server_michi_id`. Never auto-download full library on pairing. |
| Remote Albums (`alb_v2_*`) | `LinkClient.kt:1015,1025` (`GET /api/v1/albums?page=...`) | `GET /api/v1/albums?cursor=...&limit=...` and `GET /api/v1/albums/:id`; canonical collision-free `alb_v2_<24hex>` IDs; `409 AMBIGUOUS_ALBUM_ALIAS` on legacy ambiguous titles | `CLIENT_ACTION_REQUIRED` | Persist and request opaque `alb_v2_*` album IDs; handle `409 AMBIGUOUS_ALBUM_ALIAS` without arbitrary title fallback. |
| Remote Playlists CRUD & CAS | Not wired for CAS entry reorder/play | `GET/POST /api/v1/playlists`, `POST /api/v1/playlists/:id/entries/reorder`, `DELETE /api/v1/playlists/:id/entries/:entry_id`, `POST /api/v1/playlists/:id/play`; `expected_version` CAS -> `409 PLAYLIST_VERSION_CONFLICT` | `CLIENT_ACTION_REQUIRED` | Send `expected_version` on reorder/remove; reload playlist on `409`. Respect `playlists.write` read-only state. Deleting a playlist entry never touches audio files. |
| Multi-Server Authority Isolation (V20-V22) | `app/src/main/java/org/michimusic/mobile/remote/RemoteViewModel.kt:60,162` (binds single global `PlaybackSessionManager`, calls `sessionManager.selectLocalEndpoint()` on disconnect!) | Scoped `POST /api/v1/playback/command`, `POST /api/v1/queue/*`, `POST /api/v1/playlists/:id/play`, `POST /api/v1/rooms/:id/play` | `CLIENT_ACTION_REQUIRED` | Decouple 3 independent authorities: (1) Library Context (one source at a time: Local or Server A/B), (2) Now Playing Badge (attaching observes state/SSE without mutating server; ONLY Android pauses local phone audio when validated target is selected), (3) Remote Control per server (controlling Server B while Badge observes A and Library browses C; disconnecting B must NOT call global `selectLocalEndpoint()`). Tapping a remote track/album/playlist triggers server-side engine playback, NEVER `GET /stream` or audio transfer to phone. |
| Linearizable Queue & Playback Receipts | Missing `operation_key` / `expected_boot_id` / `expected_queue_revision` in `LinkClient.kt` | `POST /api/v1/playback/command`, `POST/DELETE /api/v1/queue/*`; `409 IDEMPOTENCY_KEY_CONFLICT`, `409 OPERATION_OUTCOME_UNKNOWN`, `409 QUEUE_REVISION_CONFLICT`, `409 STALE_BOOT_ID` | `CLIENT_ACTION_REQUIRED` | Generate stable UUID `operation_key` per user gesture. Include `expected_boot_id` / `expected_queue_revision`. On `409 OPERATION_OUTCOME_UNKNOWN`, reconcile from authoritative state snapshot rather than blindly retrying `NEXT`/`TOGGLE`/`APPEND`/`CLEAR`. |
| SSE / Events Stream | Single host connection management | `GET /api/v1/events` (filtered by principal/scopes/allowlist; lag resync; `boot_id`; immediate eviction on revoke; no bearer redirects) | `CLIENT_ACTION_REQUIRED` | Maintain at most one SSE/WS subscription per connected host with active observers; on lag/reconnect reload full snapshot + `/api/v1/access/me`. |
| AirCat Pull (Explicit Selection Only) | `app/src/main/java/org/michimusic/mobile/devices/aircat/*` | `GET /api/v1/tracks/:id/stream` / AirCat pull requires explicit `stream.read` or `aircat.pull` (separated from `catalog.read`!) + global policy `allow_aircat_pull` | `SERVER_FIXED` / `CLIENT_ACTION_REQUIRED` | Only trigger pull on explicit user selection; handle `403` cleanly when only `catalog.read` is granted; preserve Range resume and byte-for-byte hash verification. |
| AirCat Push (Resumable + `/music:ro`) | Missing in `LinkClient.kt` | `POST /api/v1/aircat/push/propose`, `PUT /api/v1/aircat/push/:sid/chunks/:offset` (`application/octet-stream`), `POST /api/v1/aircat/push/:sid/commit` (`200 PUBLISHED` vs `202 IMPORT_PENDING` with `MUSIC_ROOT_READ_ONLY`), `POST /api/v1/aircat/push/:sid/retry` | `CLIENT_ACTION_REQUIRED` | Implement explicit user-selected push with resumable chunks and SHA-256 verification. Display `IMPORT_PENDING` honestly (never show as indexed when `202`). Offer explicit retry; never delete original phone audio file. |
| Sync & Activity | `AutoSyncScheduler.kt` | `POST /api/v1/sync` (16 MiB cap `413`, privacy-safe dedupe, requires `sync.run` + `allow_sync`) | `SERVER_FIXED` / `CLIENT_ACTION_REQUIRED` | Keep Sync strictly opt-in; never auto-start sync on pairing, browsing, or badge attach; scheduling errors must never invalidate pairing/membership. |
| Native Hub & Safe Settings | Missing Hub summary / safe settings screen | `GET /api/v1/hub/summary`, `GET/PUT /api/v1/settings/safe` (CAS `If-Match`, 9 locales), `GET /api/v1/hub/signal-truth` | `CLIENT_ACTION_REQUIRED` | Linked server card opens dedicated Hub view for that server (grants, outputs/rooms, services, activity, whitelisted safe settings, sanitized diagnostics). Keep sensitive admin actions in WebUI. Render `unknown` Signal Truth explicitly; never fabricate DAC/bit-perfect claims. |
| Michi Link Shared DTOs | `vendor/michi-link` (`c21692c8`) | Additive MSH DTOs + SB-01 strict bool | `CONTRACT_PENDING` | Review `docs/k22-r3/K22_R3_LINK_SIGNOFF.md` and `target/release-evidence/k22-r3/michi_link_r3_proposal.patch`; approve before updating pins. |

## 3. Sanitized Reference Fixtures

### 3.1 `GET /api/v1/access/me` (Fresh Conservative Principal)
```json
{
  "principal_id": "home:michi_dev_example",
  "principal_kind": "home_member",
  "preset_profile": "library_only",
  "grant_revision": 1,
  "scopes": [
    "catalog.read",
    "playback.read",
    "queue.read",
    "playlists.read",
    "hub.read"
  ],
  "resource_allowlist": {},
  "global_policies": {
    "allow_remote_playback_control": true,
    "allow_remote_queue_write": true,
    "allow_remote_playlist_write": true,
    "allow_aircat_pull": true,
    "allow_aircat_push": true,
    "allow_sync": true
  }
}
```

### 3.2 `GET /api/v1/tracks?limit=50` (Cursor Pagination)
```json
{
  "tracks": [],
  "next_cursor": "cur1_eyJzIjoiLi4uIn0",
  "has_more": true,
  "total": 100000,
  "catalog_revision": "seq:100000",
  "truncated": true
}
```
Response headers:
- `X-Michi-Pagination-Truncated: true`
- `X-Michi-Total-Tracks: 100000`
- `X-Michi-Catalog-Revision: seq:100000`

### 3.3 `POST /api/v1/aircat/push/:sid/commit` under `/music:ro` (`202 Accepted`)
```json
{
  "session_id": "acpush_example",
  "status": "IMPORT_PENDING",
  "index_state": "IMPORT_PENDING",
  "reason": "MUSIC_ROOT_READ_ONLY",
  "retryable": true
}
```

## 4. Required Mobile Verification Scenarios (V20-V22 and Multi-Server Isolation)

Before closing `BLOCKED_CLIENT` on Mobile, OpenCode should add automated unit/UI tests verifying:
1. **V20 (Catalog Tap Isolation)**: Phone plays local audio -> user taps remote track on Server A -> Server A plays on its own engine, zero `GET /stream` to phone, phone local audio uninterrupted.
2. **V21 (Badge Attach Isolation)**: User attaches Now Playing badge to Server A -> Android validates target and pauses local phone audio ONLY on Android -> zero mutating `play`/`pause` request sent to Server A on attach.
3. **V22 (Independent Remote Control)**: Remote Control targets Server B while Badge observes Server A and Library browses Server C/Local -> disconnecting Server B does NOT call global `selectLocalEndpoint()` or alter Badge A / Library C.
4. **Identity Collision & Process Recreation**: Two servers with identical display name and overlapping local track IDs remain isolated by `server_michi_id`; endpoint IP change rebinds safely after SPKI/identity verification; late/cancelled responses never overwrite active server state; offline cached metadata never shows false live connection; app restore never auto-plays or auto-syncs.
