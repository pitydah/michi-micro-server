# K22-R3 Security, Authorization, and Adversarial Findings Report (R3-B01..B03, R3-NEW-01..04)

## 1. Authorization Hardening Summary

K22-R3 closes all authorization, default-privilege, resource-scoping, and event-leakage gaps discovered in K22-R2 (`DEF-07`, `DEF-08`, `ADV-01..ADV-03`, `ADV-06`, `ADV-07`, and new findings `R3-NEW-01..R3-NEW-04`):

1. **Conservative Read-Only Defaults (`R3-B01`)**
   - Fresh PIN-paired devices and fresh Home-enrolled principals receive ONLY conservative read-only scopes:
     - `catalog.read`, `playback.read`, `queue.read`, `playlists.read`, `hub.read`.
   - Zero mutating scopes (`playback.control`, `queue.write`, `playlists.write`, `output.control`, `settings.safe.write`, `sync.run`, `aircat.pull`, `aircat.push`, `stream.read`, `admin.delegate`) are granted automatically on pairing or enrollment.
   - `stream.read` is strictly separated from `catalog.read`: browsing catalog metadata never grants raw audio byte streaming or AirCat file pull.
   - Migration 059 preserves proven legacy grants explicitly recorded in the database without escalating ungranted principals.

2. **Multi-Scope Route Policies and Fail-Closed Resource Allowlists (`R3-B02`)**
   - `RoutePolicy::RequireAllScopes(&[MshScope])` enforces AND-semantics for compound operations:
     - `POST /api/v1/rooms/:id/play` requires both `playback.control` AND `output.control`.
     - `POST /api/v1/playlists/:id/play` requires both `playback.control` AND `queue.write`.
     - `POST /api/v1/playback/output` requires `output.control` (`R3-NEW-03`).
     - `POST /api/v1/policy/lan` requires `AdminOnly`.
   - `ResourceAllowlist` fails closed: unknown keys, malformed structures, and wildcard bypasses (`*`) are rejected with `400 INVALID_ALLOWLIST`. Allowed playlists/outputs/roots are enforced against every resource-scoped endpoint.
   - `GlobalHubPolicies` (`GET/PUT /api/v1/admin/access/policies`, `#[serde(deny_unknown_fields)]`) provides server-wide kill switches (`allow_remote_playback_control`, `allow_remote_queue_write`, `allow_remote_playlist_write`, `allow_aircat_pull`, `allow_aircat_push`, `allow_sync`) evaluated before per-principal grants. Disabling a global policy immediately blocks non-admin principals even if they hold the per-principal scope.

3. **Principal Isolation, CAS Grants, and Revocation Fencing (`R3-B02`, `R3-B03`)**
   - `GET /api/v1/access/requests` exposes ONLY the calling principal's own pending/resolved requests (or all requests for admin); approval uses atomic subset-only validation so an approval cannot silently escalate beyond requested scopes.
   - Grant mutations and revocations (`PUT /api/v1/admin/access/grants/:principal_id`, `POST /api/v1/admin/access/grants/:principal_id/revoke`) require `expected_revision` CAS (`409 GRANT_REVISION_CONFLICT` on stale revision) and bump `grant_revision`, emitting `access.grant.updated` / `access.grant.revoked` events.
   - **WebSocket / SSE Event Filtering (`R3-NEW-01`)**: `/api/v1/events` and SSE streams filter outbound events by principal identity, active scopes, and resource allowlist; revoked principals are evicted immediately and never receive subsequent events or sensitive admin/pairing payloads.
   - **Legacy `/api/*` Hardening (`R3-NEW-02`)**: non-admin tokens cannot bypass `/api/v1/` scope checks via legacy `/api/*` aliases.
   - **Artwork Cache Privacy (`R3-C04`)**: `/api/v1/tracks/:id/artwork` and `/api/v1/artwork/:id` emit `Vary: Authorization` on both `200 OK` and `304 Not Modified`.
   - **Sync Payload Bounds (`R3-C04`)**: `/api/v1/sync` enforces a 16 MiB base64 payload ceiling (`413 PAYLOAD_TOO_LARGE`) and privacy-safe deduplication.

4. **Canonical 5-Preset Access Vocabulary (`R3-B04`)**
   - Single source of truth in `docs/k22-r3/R3_CONTRACT_BUNDLE/canonical_scopes_presets.json`, enforced against Rust enum definitions by `crates/michi-api/tests/k22_r3_contract_drift_tests.rs` and wired into WebUI `crates/michi-api/webui-js/08b-link-msh-access.js`:
     - `library_only`
     - `music_control`
     - `playlist_collab`
     - `transfers`
     - `limited_manage`

## 2. Security Constraints Preserved Without Weakening

- TLS/HTTPS strict verification preserved; zero insecure `-k` bypasses; SPKI pinning unchanged.
- Ed25519 / BLAKE3 identity and ML-006 Michi Link invariants unchanged (`vendor/michi-link` pinned at `c21692c8a47e6d141df8d3a26fed619a1cc531ff`).
- PIN pairing rate limits, expiry, single-use confirmation, and non-logging of raw PINs/tokens preserved.
- Test-only routes (`/test_pcm`, etc.) disabled in production router (`404 Not Found` verified in release/container smoke).

## 3. Residual Risks and External Dependencies

- **Mobile client adoption (`BLOCKED_CLIENT`)**: Current Mobile `master` (`8f526bc2`) does not yet call `/api/v1/access/me`, `/api/v1/access/requests`, or scoped MSH push/playlist endpoints. Server defaults protect the hub fail-closed until Mobile adopts the contract in `K22_R3_MOBILE_HANDOFF.md`.
- **Michi Link contract sign-off (`SIGNOFF_PENDING`)**: Proposed additive MSH/SB-01 contract patch is exported outside the submodule (`target/release-evidence/k22-r3/michi_link_r3_proposal.patch`) and validated against Link's `contract-policy.py`, awaiting explicit cross-repo approval before updating `vendor/michi-link`.
