# K22-R4 Michi Link Sign-Off Proposal (`R4-B04`)

- **Gate Status**: `SB01 = SIGNOFF_PENDING` (external contract governance sign-off required before modifying `/home/cristian/michi-link` `main` or updating `vendor/michi-link` pin).
- **Frozen Pin**: `vendor/michi-link` remains strictly untouched at commit `c21692c8a47e6d141df8d3a26fed619a1cc531ff` (`v1+r1.7.2+ml006-locked`).
- **Read-Only Audit Confirmation**: `/home/cristian/michi-link` has ZERO local modifications, ZERO new branches, and ZERO commits.

## Proposed Additive Contract Extensions (Unpublished Patch)

Delivered as an unpublished, reviewable patch at `target/release-evidence/k22-r4/michi_link_r4_proposal.patch`:

1. **Strict PIN Capability Flag (`features.pair_start_v1`) — NOT Yet Emitted on Live Wire**:
   - While `SB01 = SIGNOFF_PENDING`, `GET /api/v1/server/info` intentionally omits `features.pair_start_v1` (verified by `test_gph02_mandatory_schema_and_honest_sb01_wire_boundary` and `test_k21_17_real_https_backend_pin_eco_directplay_and_sanitized_logs`).
   - Once approved via `SB01`, `michi-link` will standardize boolean `features.pair_start_v1` semantics (strict `=== true`, absent -> `UNKNOWN`, `false` -> `UNSUPPORTED`, non-boolean -> `CONTRACT_MISMATCH`) matching WebUI JS (`05-live-status.js`) and Michi Music Mobile.
2. **Home Status vs Transfer Separation (`R4-A01`)**:
   - Document `GET /api/v1/aircat/status` minimal Home projection (`projection: "home_member_minimal"`, `effective_aircat_pull_allowed`, `effective_aircat_push_allowed`) distinct from `aircat.pull` transfer authorization and admin full stats.
3. **Authenticated Keyset Pagination (`cur2_*`, `R4-B01`/`R4-B02`)**:
   - Document `next_cursor_token` (`cur2_<b64>.<mac>`), `X-Michi-Catalog-Revision`, `409 STALE_CURSOR`, and `X-Michi-Pagination-Truncated: true` alongside backward-compatible numeric `next_cursor`.
4. **MS-PH10.5 Diagnostics (`R4-B06`)**:
   - Record `HOME_REQUEST_REUSED` (`CLIENT_REUSED_REQUEST`) distinct from `HOME_REQUEST_SENT` in bilateral pairing diagnostic schemas.

## Action Required for Sign-Off (`SB01`)

1. Review `target/release-evidence/k22-r4/michi_link_r4_proposal.patch` against `/home/cristian/michi-link` (`c21692c8a47e6d141df8d3a26fed619a1cc531ff`).
2. Upon explicit maintainer approval, apply to `michi-link`, tag a new contract release, and bump `vendor/michi-link` in a dedicated follow-up PR.
