# K22-R3 Michi Link Contractual Proposal & Sign-Off (`SB01 = SIGNOFF_PENDING`)

- **Base Frozen Pin**: `vendor/michi-link` @ `c21692c8a47e6d141df8d3a26fed619a1cc531ff` (`v1+r1.7.2+ml006-locked`)
- **Repository Integrity**: `/home/cristian/michi-link` was NOT modified (`HEAD == c21692c8a47e6d141df8d3a26fed619a1cc531ff`, clean working tree, zero branches added, `vendor/michi-link` pin unchanged).
- **Approval Gate**: `SB01 = SIGNOFF_PENDING` (requires explicit cross-repo maintainer approval before merging into `michi-link` or repinning `vendor/michi-link`).
- **Unpublished Proposal Patch**: `target/release-evidence/k22-r3/michi_link_r3_proposal.patch`
  - Size: `7990` bytes
  - SHA-256: `3d22e93a4ad3a0b9c34b39a7a2cd1483eea8b76224563ac57537379e54a89499`
  - Automated Michi Link Policy Check (`scripts/contract-policy.py` in isolated detached worktree): **PASS (196 files scanned, zero forbidden host path keys)**.

## Proposed Additive Changes (Non-Breaking)

1. **`schemas/server-info.schema.json`**:
   - Explicitly documents `features.pair_start_v1` as a strict JSON `boolean` (`true`/`false`), aligning 1:1 with Mobile MS-PH10.4 (`ServerInfoDto.kt` / `ServerPinCapabilityPolicy.kt`) where non-boolean values (`"true"`, `"false"`, `0`, `1`, `null`, objects, arrays) classify as `contract_mismatch`.
2. **`schemas/msh-access-me.schema.json` (new additive schema)**:
   - Formalizes `GET /api/v1/access/me` effective capability projection (`principal_id`, `auth_kind`, `grant_revision`, `grant_status`, `preset_profile`, `scopes`, fail-closed `resources`, `effective_capabilities`, `denied_reasons`).
3. **`schemas/msh-aircat-push-session.schema.json` (new additive schema)**:
   - Formalizes durable AirCat Push session DTO (`state`, `index_state`, `destination_root_id`, `receipt_id`, `can_retry`) with zero physical host filesystem path leakage.

## Backwards Compatibility Assessment

- Existing frozen schemas (`playback-state.schema.json`, `error.schema.json`, `server-info.schema.json`, `track.schema.json`, `album.schema.json`, `playlist.schema.json`) remain 100% backwards-compatible.
- Micro Server does NOT emit top-level non-schema fields (e.g. `signal_truth`) on frozen endpoints, and preserves `vendor/michi-link` pinned at `c21692c8a47e6d141df8d3a26fed619a1cc531ff` until explicit `SB01` sign-off.
