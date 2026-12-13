# K22-R4 OpenCode Handoff — Michi Music Mobile (`ae66a4f8`)

## Scope & Guardrails

- `michi-music-mobile` was inspected strictly read-only at `master` HEAD `ae66a4f854d22ea62cb9dab92612fbdd0e5c0852` (post UI9-46 import). No files in `michi-music-mobile` were modified.
- All endpoints and JSON schemas below were captured from the live R4 Axum router (`docs/k22-r4/R4_CONTRACT_BUNDLE/`).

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
   - `GET /api/v1/access/me` returns effective scopes and grant revision.
   - `GET /api/v1/aircat/status` is accessible to `HomeMember` (`HubRead`) with redacted `home_member_minimal` projection; `aircat.pull` remains gated by explicit grant + global policy.
   - Canonical presets: `library_only`, `music_control`, `playlist_collab`, `transfers`, `limited_manage`.
4. **Durable AirCat Push (`R4-A02..A04`)**:
   - `POST /api/v1/aircat/push/propose` -> `PUT /api/v1/aircat/push/:id/chunks/:offset` -> `POST /api/v1/aircat/push/:id/commit`.
   - HTTP `202` (`status: "IMPORT_PENDING"`) means staged on read-only library root, NOT published. Client must surface `IMPORT_PENDING` honestly and offer explicit retry via `POST /api/v1/aircat/push/:id/retry` targeting a writable root alias (e.g., `import_0`).
5. **PIN Pairing & SB01 Boundary (`RESUME-01`)**:
   - `features.pair_start_v1` remains omitted while `SB01 = SIGNOFF_PENDING`. Mobile must preserve its tri-state evaluator (`absent -> unknown`, `true -> supported`, `false -> unsupported`, non-boolean -> `contract_mismatch`).
   - Do not reuse expired/cancelled Home enrollment request IDs (`HOME_REQUEST_REUSED` is classified as `CLIENT_REUSED_REQUEST`).
