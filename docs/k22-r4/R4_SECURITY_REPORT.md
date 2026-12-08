# K22-R4 Security & Authorization Verification Report (`R4-B05`)

## 1. Security Invariants Verified

1. **Conservative Fresh Defaults (`R4-A01` / `R4-T002`)**:
   - Freshly enrolled Home members and PIN-paired devices receive read-only defaults (`hub.read`, `catalog.read`, `playlist.read`, `playback.read`).
   - Implicit role-to-transfer auto-escalation (`materialize_home_role_grant`) has been removed completely.
   - `aircat.pull`, `aircat.push`, `stream.read`, `playback.control`, `queue.write`, `playlist.write`, `output.control`, `sync.write`, and `settings.write.safe` require explicit administrator grants AND enabled global Hub policies.
2. **AirCat Status vs Transfer Separation (`R4-A01`)**:
   - `GET /api/v1/aircat/status` enforces `HomeMember | AdminUser` auth kind (blocking `SERVER_CODE` PIN, `LEGACY_QR`, and `NonAdminUser` with `403 HOME_SESSION_REQUIRED`) and redacts `stats` and `pending_enrollments` to `null` for non-admin Home members.
3. **Linearizable Revocation / Publication Fence (`R4-A04`)**:
   - `PublicationFence` serializes grant upsert/revoke, global policy changes, and Home member revocation against the brief atomic AirCat Push `hard_link` + `FILE_VISIBLE` window.
4. **Server-Keyed Authenticated Cursors (`R4-B02`)**:
   - Dedicated 32-byte `cursor_hmac.key` (`0600` perms, strictly separate from Home/Link Ed25519 keys) authenticates `cur2_*` tokens via constant-time `ring::hmac::HMAC_SHA256`, binding server ID, endpoint, query filter, sort order, principal scope hash, and catalog revision.
   - Forged, tampered, legacy `cur1_*`, cross-server, cross-endpoint, cross-filter, and cross-principal tokens fail closed with `400 INVALID_CURSOR`.
5. **Transport, TLS, SPKI, Symlink & CSWSH Protections Preserved**:
   - Zero weakening of TLS/HTTPS enforcement, SPKI pinning, Ed25519/BLAKE3 identity proofs, anti-rollback serial checks, WebSocket CSWSH `Origin` validation, `O_NOFOLLOW` + symlink-free path checks, or zero-host-path-leakage sanitization.

## 2. Verification Suites

- `k22_r4_adversarial_tests::test_r4_a01_home_aircat_status_minimal_projection_conservative_defaults_and_concurrent_grants`
- `k22_r4_adversarial_tests::test_r4_a04_linearizable_revocation_publication_fence_barriers_and_no_deadlock`
- `k22_r4_gate_g2_g3_tests::test_r4_b01_b02_keyset_hmac_cursors_atomic_snapshot_and_100k_deep_page_benchmark`
- `k22_r4_gate_g2_g3_tests::test_r4_b03_b05_live_router_contract_capture_and_full_acl_matrix`
- `interop_r1_7_3_1_security_tests` (12/12) & `interop_r1_7_3_2_convergence_tests` (11/11)
