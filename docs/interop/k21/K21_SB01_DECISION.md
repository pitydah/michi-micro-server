# K21 SB-01 / MS-PH02 / R11 — Explicit Capability Negotiation Decision (`features.pair_start_v1`)

## Decision

- **Status:** `BLOCKED_CONTRACT` (waiting for formal `michi-link` contract owner sign-off).
- **Wire emission on `GET /api/v1/server/info`:** **NOT emitted unilaterally in K21** (`features.pair_start_v1` remains absent on the wire until formally adopted in `michi-link` beyond frozen `c21692c8a47e6d141df8d3a26fed619a1cc531ff`).
- **Frozen submodules:** `vendor/michi-link` (`c21692c8a47e6d141df8d3a26fed619a1cc531ff`) and `vendor/michi-music-stream` (`c7b80f588369cb02179ebbc987944ff40eb9248b`) remain strictly untouched.

## Technical Evidence & Cross-Repo Alignment

1. **Schema compatibility already proven:** `vendor/michi-link/schemas/server-info.schema.json` specifies `"features": { "additionalProperties": { "type": "boolean" } }`. The proposal fixture `docs/interop/ms-physical-pairing-k201/CONTRACT_FIXTURES/server_info_pair_start_v1_proposal.json` (`features.pair_start_v1: true`) validates cleanly against the vendored JSON Schema, while malformed non-boolean values (e.g. `"yes"`, `1`, `{}`, `[]`) are rejected fail-closed.
2. **Mobile D-011 compatibility verified (read-only against `michi-music-mobile @ 695791ee`):**
   - `ServerInfoDto.featureDeclaration("pair_start_v1")` and `ServerPinCapabilityPolicy.evaluate(...)` implement strict tri-state parsing:
     - `true` -> `SUPPORTED` (attemptable)
     - `false` -> `UNSUPPORTED` (not attemptable)
     - absent -> `UNKNOWN` (attemptable by explicit user choice; NEVER automatic fallback)
     - invalid / non-boolean -> `CONTRACT_MISMATCH` (fail closed, not attemptable)
   - Mobile's `docs/interop/ms-ph10-mobile/MICHI_LINK_HANDOFF.md` explicitly confirms: *"No contract mutation is performed from this repository."*
3. **Micro Server WebUI & Regression Alignment:**
   - `crates/michi-api/webui-js/05-live-status.js` (`qhEvaluatePinCapability`) mirrors Mobile D-011's exact four-state contract (`supported`, `unsupported`, `unknown`, `contract_mismatch`) and surfaces truthful localized status in `#qh-pin-capability-note` across all 9 locales.
   - `tests/e2e/test_ms_ph10_pairing_recovery.py::test_gph02_mandatory_schema_and_honest_sb01_wire_boundary` continues to assert zero unilateral wire mutation (`"pair_start_v1" not in live_info["features"]`).
4. **Adoption Path (Post-Sign-Off):**
   - Once `michi-link` formally approves `features.pair_start_v1: boolean` in a new contract revision, Micro Server adopts it in a single additive boolean field on `V1Features` without breaking existing Mobile APKs (`945`, `947`, `950`, `952+`).
