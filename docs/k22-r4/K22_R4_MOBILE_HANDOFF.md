# K22-R4 OpenCode Handoff — Michi Music Mobile (`425a2207`)

## Scope & Guardrails

- `michi-music-mobile` was inspected strictly read-only at `origin/master` HEAD `425a22074d4e5c550791470930269f0eca379ae5` (`docs(audit): close MB4-R4 and classify interoperability backlog`; note local checkout `ae66a4f8` was left untouched). No files in `michi-music-mobile` were modified.
- Real Gradle JVM/Robolectric bilateral HTTPS tests from a detached read-only worktree at `425a2207` were executed directly against an isolated strict-TLS + SPKI-pinned `michi-micro-server` staging container (`target/release-evidence/k22-r4/cl08_mobile_gradle_lab.json`).
- All endpoints and JSON schemas below match the live R4 Axum router (`docs/k22-r4/R4_CONTRACT_BUNDLE/`).

## Verified Server Capabilities Ready for Mobile Adoption

1. **Keyset Cursor Pagination (`cur2_*` HMAC-SHA256) & Atomic Snapshot (`R4-B01`, `R4-B02`)**:
   - Endpoints: `GET /api/v1/tracks`, `GET /api/v1/albums`, `GET /api/v1/albums/:id`, `GET /api/v1/search`.
   - Pass `cursor=<next_cursor_token>` returned by the previous page; legacy `offset` remains accepted for backward compatibility.
   - Handle HTTP `409` with `error.code == "STALE_CURSOR"` by clearing the cursor stack and reloading from page 1.
   - Album IDs use canonical `alb_v2_*` identifiers backed by indexed `catalog_albums`.
2. **Versioned Queue & Linearizable Idempotency (`R4-A05`, aligned with UI9-46)**:
   - `GET /api/v1/queue` returns `queue_version`, `server_boot_id`, `queue_degraded`, and `current_item_id`.
   - `POST /api/v1/queue/items`, `POST /api/v1/queue/jump`, `PUT /api/v1/queue/reorder` enforce `expected_queue_version` + `server_boot_id` CAS and `Idempotency-Key` deduplication.
3. **Granular MSH Access Grants & Requests (`R4-A01`, `R4-D06`)**:
   - `GET /api/v1/access/me` returns effective scopes, resource restrictions, and grant revision.
   - `GET /api/v1/aircat/status` is accessible to `HomeMember` (`HubRead`) with redacted `home_member_minimal` projection; `aircat.pull` remains gated by explicit grant + global policy.
   - Canonical presets (`crates/michi-api/src/access.rs::PresetProfile::expand_scopes()`):
     - `library_only`: `catalog.read`, `playlist.read`, `playback.read`
     - `music_control`: `catalog.read`, `playlist.read`, `playback.read`, `playback.control`, `queue.read`, `queue.write`, `output.read`, `output.control`
     - `playlist_collab`: `catalog.read`, `playlist.read`, `playlist.write`, `playback.read`
     - `transfers`: `catalog.read`, `playlist.read`, `aircat.pull`, `aircat.push`, `sync.read`, `sync.write`
     - `limited_manage`: `catalog.read`, `playlist.read`, `playlist.write`, `playback.read`, `playback.control`, `queue.read`, `queue.write`, `output.read`, `output.control`, `rooms.manage`, `library.maintenance`, `settings.read`, `settings.write.safe`
   - Client access-request endpoint: `POST /api/v1/access/requests` with `requested_scopes`, `requested_preset`, `reason`.
   - Admin grant mutation CAS: `PUT /api/v1/admin/access/grants/:principal_id` requires `expected_grant_revision` and returns HTTP `409 GRANT_REVISION_CONFLICT` on stale revision.
4. **Durable AirCat Push & Admin Session Listing (`R4-A02..A04`, `CL04`)**:
   - Client flow: `POST /api/v1/aircat/push/propose` -> `PUT /api/v1/aircat/push/:id/chunks/:offset` -> `POST /api/v1/aircat/push/:id/commit`.
   - HTTP `202` (`state: "IMPORT_PENDING"`) means staged on a read-only library root (`/music:ro`), NOT published. Client must surface `IMPORT_PENDING` honestly and offer explicit retry via `POST /api/v1/aircat/push/:id/retry` with JSON body `{"destination_root_id": "import_0"}` (using writable roots returned by `GET /api/v1/admin/aircat/roots`).
   - Admin-only operational listing: `GET /api/v1/admin/aircat/push/sessions?state=<state>&owner_principal_id=<id>&limit=<n>&offset=<n>` returns sanitized session DTOs + available destination roots (zero host filesystem paths or secrets).
5. **PIN Pairing & SB01 Boundary (`RESUME-01`)**:
   - `features.pair_start_v1` remains omitted while `SB01 = SIGNOFF_PENDING`. Mobile must preserve its tri-state evaluator (`absent -> unknown`, `true -> supported`, `false -> unsupported`, non-boolean -> `contract_mismatch`).
   - Do not reuse expired/cancelled Home enrollment request IDs (`HOME_REQUEST_REUSED` is classified as `CLIENT_REUSED_REQUEST`).
   - Confirmed green against real `origin/master` `425a2207` `R1732HomeMembershipLabTest`, `R1732PinLabTest`, `PairingDiagnosticsTest`, `HomePairingDecisionTest`, and `:michi-link-client:testDebugUnitTest`.
