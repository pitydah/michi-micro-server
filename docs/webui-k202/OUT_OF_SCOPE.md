# WUI-K20.2 Explicit Out-of-Scope Boundaries

The following items are strictly outside WUI-K20.2 scope and MUST NOT be claimed or modified in this sprint:

1. **No Unilateral Protocol / Wire / API Changes:**
   Zero edits to Rust backend pairing routes (`pair.rs`, `home.rs`, `aircat.rs`, `auth.rs`, `events.rs`, `ws.rs`, `server.rs`) or DTO contracts without physical field evidence proving a server wire defect.
2. **No Edits to Read-Only Repositories or Submodules:**
   - `/home/cristian/michi-music-mobile` (read-only reference, PR #36 `cef2f985`).
   - `vendor/michi-link` (`c21692c8a47e6d141df8d3a26fed619a1cc531ff`).
   - `vendor/michi-music-stream` (`c7b80f588369cb02179ebbc987944ff40eb9248b`).
3. **No Physical Hardware Certification (`H20_NO_GO`):**
   - Physical Android phone + ZimaOS NAS live pairing (`MS-PH10`) remains `ROOT_CAUSE_PENDING` until real physical field captures are executed per `docs/interop/ms-ph10/MS_PH10_OPERATOR_CAPTURE_RUNBOOK.md`.
   - Native Safari on macOS/iOS remains `NOT_EXECUTED_EXTERNAL` (Linux WebKit in Playwright Docker provides engine coverage only).
4. **No Production Merge, Deploy, or Publication:**
   - No merge or push to `main`.
   - No closing of PR #29, PR #30, or Mobile PR #36.
   - No GHCR or GitHub Releases publication.
   - No remote write or deployment to ZimaOS or Android devices.
5. **No Asset Replacement or Emoji Usage:**
   - `michi-hero-cat.webp` and all 49 Fluent SVG icons remain untouched byte-for-byte.
   - Zero emojis permitted anywhere in UI assets, code, or documentation.
