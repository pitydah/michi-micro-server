# Michi Link — Contractual Evolution Proposal (R6.1 Separate Track)

> **Status**: PROPOSAL ONLY — `vendor/michi-link` (`c21692c8a47e6d141df8d3a26fed619a1cc531ff`) and `/home/cristian/michi-link` remain **FROZEN / READ-ONLY**. No unilateral wire changes, pin updates, or protocol removals were performed during Micro Server Legacy Consolidation R6.1.

## Proposed Bilateral Contract Clarifications (CT-01 .. CT-04)

### CT-01 — Sync Manifest & Delta Wire Contract Alignment
- **Current Runtime Truth**:
  - `GET /api/v1/sync/manifest` returns `tracks` with safe track metadata (no `file_path`), `total`, `limit`, `offset`, `cursor`.
  - `GET /api/v1/sync/manifest/delta` returns `added` (safe track DTOs), `updated` (string track IDs), `deleted` (string track IDs), numeric `cursor`, `total`.
- **Proposal for Future Michi Link Spec**:
  - Formally specify the paginated delta envelope (`added`, `updated`, `deleted`, opaque/numeric `cursor`, `reset_required` flag after `restore_reset`) so Mobile and Micro Server share a single versioned schema.

### CT-02 — Catalog Pagination (`cur2_*`) & Artist Collection Parity
- **Current Runtime Truth**:
  - `/api/v1/tracks`, `/api/v1/albums`, `/api/v1/playlists`, `/api/v1/search` enforce bounded HMAC-authenticated keyset pagination (`cur2_*`) and `SafeTrack` DTOs without `file_path`.
  - `/api/artists` and `/api/artists/:artist` remain as retained bounded legacy compatibility adapters because `/api/v1/artists` list parity does not yet exist in the frozen contract.
- **Proposal for Future Michi Link Spec**:
  - Add `/api/v1/artists` (paginated) and `/api/v1/artists/:name/tracks` to allow retiring the last legacy artist adapter in `michi-client` / `michi-tui` after bilateral rollout.

### CT-03 — `POST /api/v1/sync/state` Principal Binding & Favorites/PlayCount Separation
- **Current Runtime Truth**:
  - Micro Server now enforces non-admin principal binding on `POST /api/v1/sync/state`: non-admin callers cannot submit a `device_id` belonging to another principal (`403 DEVICE_IDENTITY_MISMATCH`), and `{tracks: [...]}` metadata batches are rejected (`422`) rather than misinterpreted as playback commands.
- **Proposal for Future Michi Link Spec**:
  - Introduce a dedicated `POST /api/v1/sync/metadata` (or `POST /api/v1/library/activity/batch`) endpoint for Mobile favorites/play-count batch sync, keeping `POST /api/v1/sync/state` strictly for peer playback state reconciliation.

### CT-04 — QR `SERVER_CODE` / `pair_start_v1` Governance (`SB01`)
- **Current Runtime Truth**:
  - `SB01` remains `SIGNOFF_PENDING`; Micro Server retains `/api/v1/pair/qr*` compatibility adapters and does NOT unilaterally emit `pair_start_v1` or retire `SERVER_CODE` pairing.
- **Proposal for Future Michi Link Spec**:
  - Gate any `pair_start_v1` emission and `SERVER_CODE` sunset strictly behind joint `SB01` sign-off across Michi Link, Michi Music Mobile, and Michi Micro Server.
