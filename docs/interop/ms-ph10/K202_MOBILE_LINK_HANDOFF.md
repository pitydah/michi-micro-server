# K20.2 Inter-Repository Handoff — OpenCode (Mobile PR #36) & Michi Link

## 1. Handoff to OpenCode / Michi Music Mobile (PR #36, APK 945 Preserved)
- **Do NOT generate a new APK or modify PR #36 preemptively.** Keep APK 945 (`7993ad5d` / `cef2f985`) as the reference binary until the operator captures a correlated physical attempt using `MS_PH10_OPERATOR_CAPTURE_RUNBOOK.md`.
- **Server-Side Findings Verified Against `9e9ca6a1`:**
  - All backend wire contracts (`POST /api/v1/pair/start`, `POST /api/v1/pair/confirm`, `POST /api/v1/home/enrollment/*`) match Mobile's `LinkClient.kt` DTOs field-for-field and had zero Rust edits since Mobile's lab server `3511ecbd`.
  - Four real WebUI pairing boundary defects (B-01..B-04) were reproduced RED and fixed GREEN in Micro Server (`fix/ms-ph10-pairing-root-cause`): post-login auto-load on `#page-michilink`, initial WS open sync, per-session PIN expiry isolation under hung refresh, and unfocused/focused keyed reconciliation fenced on `AuthSession.generation`.
- **Requested Mobile Action Upon Operator Capture:** If `first_divergent_transition` in the operator's `MS_PH10_ATTEMPT_*.json` points to Mobile (e.g., PH10-01 wrong origin/route or PH10-10 local state diverging from server), apply the minimal fix on existing PR #36 branch `fix/r1732-physical-pairing-recovery`.

## 2. Handoff to Michi Link (`c21692c8a47e6d141df8d3a26fed619a1cc531ff`)
- **SB-01 / MS-PH02 (`features.pair_start_v1`):** Remains `BLOCKED_CONTRACT`. No unilateral wire or submodule pin change was made in K20.2.
- Schema-validated additive proposal remains ready in `docs/interop/ms-physical-pairing-k201/CONTRACT_FIXTURES/server_info_pair_start_v1_proposal.json` and validated strictly with `jsonschema` in `test_gph02_mandatory_schema_and_honest_sb01_wire_boundary`.
- Once Michi Link approves `features.pair_start_v1` in `server-info.schema.json`, Micro Server will emit the boolean and Mobile will wire `explicitCapability` in `ServerPinCapabilityPolicy.kt`.
