# Michi Micro Server — K22-R4 Live HTTPS Bilateral Lab Differential Report (`R4-E03`)

## Observed Ecosystem Baseline (Read-Only External Repos)

| Repository | Role | Audited Commit / Pin | Write Status |
| --- | --- | --- | --- |
| `michi-micro-server` | Server candidate (PR #35) | `k22-r3/main-integration-gate` | Primary write repo |
| `michi-music-mobile` | Android client reference | `ae66a4f854d22ea62cb9dab92612fbdd0e5c0852` (`master`, UI9-46) | Read-only (untouched) |
| `michi-link` | Frozen protocol contract | `c21692c8a47e6d141df8d3a26fed619a1cc531ff` (`main`, `v1+r1.7.2+ml006-locked`) | Read-only (untouched) |
| `vendor/michi-music-stream` | Frozen audio stream crate | `c7b80f588369cb02179ebbc987944ff40eb9248b` | Read-only (untouched) |

## Bilateral HTTPS Lab Scenarios Executed

All live HTTPS lab scenarios executed against the compiled R4 `michi-server` binary over strict TLS (`ssl.create_default_context(cafile=...)`, zero `-k` / zero verification bypass):

1. **Honest SB01 Wire Boundary (`RESUME-01`)**: `GET /api/v1/server/info` omits `features.pair_start_v1` while `SB01 = SIGNOFF_PENDING` (verified in `test_gph02_mandatory_schema_and_honest_sb01_wire_boundary` and `test_k21_17_real_https_backend_pin_eco_directplay_and_sanitized_logs`).
2. **Signed PIN Pairing + Cross-Identity Isolation + Admin Cancel**: Two distinct Ed25519/BLAKE3 identities verified (`POST /api/v1/pair/start` never leaks PIN in response; admin HTTPS `GET /api/v1/pair/sessions` observes 6-digit PIN; cancel yields `404 PAIRING_NOT_FOUND` on confirm; cross-identity confirm yields `403`).
3. **Michi Home QR & Enrollment Approval + Minimal Status Projection (`R4-A01`)**: `GET /api/v1/aircat/status` admits `HomeMember` via `HubRead` with redacted `home_member_minimal` projection without leaking admin internals or granting `aircat.pull`.
4. **Read-Only `GET /api/v1/playback/state` & UI9 Queue Compatibility**: Verified against Mobile `master` `ae66a4f8` (`PairingDiagnostics.kt` read-only `/api/v1/playback/state` + UI9 versioned queue receipts `queue_version` / `server_boot_id` / `expected_queue_version`).
5. **Dual Same-Name Server Isolation (`U15`)**: Two concurrent HTTPS servers configured with identical friendly name `"Atelier Home"` expose distinct `server_id` and TLS SPKI fingerprints.

## Honest External Gaps (Not Overclaimed)

- **`H20_PHYSICAL = NO-GO`**: No physical Android device or ZimaOS host modified or tested in this sprint.
- **`SB01 = SIGNOFF_PENDING`**: `features.pair_start_v1` remains omitted until explicit bilateral sign-off in `michi-link`.
- **`MS_PH10 = ROOT_CAUSE_PENDING`**: Physical phone repro/root-cause closure remains pending physical device run.
- **`MOBILE_MSH = BLOCKED_CLIENT`**: Mobile `master` `ae66a4f8` has integrated UI9 versioned queue & Home lease verification, but has not yet implemented `cur2_*` keyset cursors, `/api/v1/aircat/push/*` client flow, or MSH granular grant request UI.
