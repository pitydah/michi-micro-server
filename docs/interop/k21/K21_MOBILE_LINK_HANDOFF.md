# K21 Micro Server -> Mobile & Michi Link Handoff

## Context

- Micro Server canonical `main` consolidated at `a8aab73c6a2ce99dc64b70ee0b947fe98fb0624a` (PR #31 K20.2 + M03 branding + M04 PR #11 transcoding capability truth + M05 K21 certifier), followed by K21 Phase A/B/C commits directly on `main`.
- Mobile read-only reference audited: `pitydah/michi-music-mobile` PR #36 HEAD `695791ee735c999220269781626ed4d870f49394` (`APK 952` at `7208745f`, plus `C01/KR-01` at `695791ee`).
- Frozen submodules untouched: `vendor/michi-link @ c21692c8a47e6d141df8d3a26fed619a1cc531ff`, `vendor/michi-music-stream @ c7b80f588369cb02179ebbc987944ff40eb9248b`.

## Summary for Mobile Team (OpenCode)

1. **SB-01 (`features.pair_start_v1`):** Remains `BLOCKED_CONTRACT` pending `michi-link` sign-off. Mobile's D-011 behavior (`absent -> UNKNOWN`, explicit user-triggered PIN start allowed) remains 100% compatible with Micro Server `main`.
2. **D-002 (Home two-step UX):** Micro Server WebUI now explicitly instructs the operator across all 9 locales to scan the Home QR, tap "Request membership" in Mobile, and then refresh & approve in WebUI.
3. **D-004 (Boundary Observability):** Micro Server now emits `michi_pairing_boundary` structured logs (`phase`, `route`, `status`, `session_ref`/`request_ref`, `client_ref` as 8-hex-char SHA-256 pseudonyms; zero secrets) for immediate correlation against Android logcat during the physical H20 test.
4. **SB-04 (Session caps vs HTTP rate limit):** Documented explicitly: per-identity active cap = 4, per-source active cap = 8, IP `/pair/start` rate limit = 10/min (`429`), IP `/pair/confirm` rate limit = 5/min (`429`).
5. **PR #11 (`features.transcoding`):** Now truthfully reflects `ResourceProfile::Eco` (`max_transcodes() == 0` -> `false`) and `AudioFormatPolicy::DirectPlay` (`false`) across both `/api/v1/server/info` and `/api/v1/capabilities`.

## Summary for Michi Link Contract Owner

Pending formal sign-off items (no unilateral wire mutation performed):
1. Adoption of additive boolean `features.pair_start_v1` in `server-info.schema.json` / contract docs (`SB-01`).
2. Confirmation of Mobile's 4 handoff questions (`PAIRING_NOT_FOUND` terminal semantics on admin cancel, ambiguous confirm reconciliation, two-step Home enrollment operator sequence, accepted Mobile enrollment roles).
