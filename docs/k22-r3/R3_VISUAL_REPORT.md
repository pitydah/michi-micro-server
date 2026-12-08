# K22-R3 WebUI Visual and Modularization Report (R3-D01..D06)

## 1. Visual and Structural Changes Delivered

1. **Hero 10-State Deterministic Machine & Dead DOM/CSS Removal (`R3-D01`)**
   - Pure selector `qhSelectHeroState()` drives `data-qh-hero-state` across all 10 explicit states: `offline`, `checking`, `anonymous`, `loading`, `error`, `empty_library`, `ready_idle`, `playing`, `paused`, `stopped`.
   - Removed 14 dead decorative DOM spans (`.hero-atmosphere`, `.hero-equalizer`, `.hero-rings`) and associated unused CSS rules.
   - Preserved `michi-hero-cat.webp` bit-for-bit (`SHA-256: e6f37d05ef747f5e1004cb14dc9b30e2c51b53d0ba0c0b1e3e63060a633b410d`) and all 49 canonical Fluent SVG icons with zero emojis.

2. **Adaptive Slim Mini-Player on Inactive Admin Views (`R3-D03`)**
   - When playback is inactive on administrative views (`settings`, `status`, `devices`, `scan`, `sync`, `chains`), `#mini-player` transitions to `data-qh-mini-compact="slim"`.
   - Measured real vertical workspace reclaimed: **28 px** (`768 px` on library normal mode -> `796 px` on settings slim mode).
   - Preserved `>= 44 px` minimum interactive touch targets and `0 px` horizontal overflow at `320 px` viewport width.

3. **Real MSH Access Grants, Requests, and Global Policies Panel (`R3-D04`)**
   - Replaced legacy hardcoded preset options in `#msh-access-grants-panel` with the 5 canonical presets (`library_only`, `music_control`, `playlist_collab`, `transfers`, `limited_manage`), CAS `expected_revision`, pending Access Requests approve/reject workflow, and 6 Global Hub Policy toggles (`crates/michi-api/webui-js/08b-link-msh-access.js`).

4. **Static Caching and JS Hotspot Modularization (`R3-D05`, `R3-D06`)**
   - `crates/michi-api/src/static_files.rs` serves deterministic SHA-256 `ETag`, conditional `If-None-Match` -> `304 Not Modified`, and `Vary: Accept-Encoding`.
   - Split JS hotspots into 2 new single-owner modules (`08b-link-msh-access.js`, `12b-settings-peers.js`; 17 ordered modules total in `scripts/build_webui_qh_js.py`, 0 foreign writes, 0 foreign identifiers in `scripts/webui_qh_dependency_edges.json`).

## 2. Browser Engine Matrix (Honest Reporting)

Raw JSON: `target/release-evidence/k22-r3/visual/K22_BROWSER_ENGINE_MATRIX.json`

| Engine | Platform | Version | Viewports | Locales | 200% Zoom / Reduced Motion | Status |
|---|---|---|---|---|---|---|
| Chromium | Linux x86_64 | `151.0.7922.34` | 10 | 9 | PASS | `PASS` |
| Firefox | Linux x86_64 | `153.0` | 10 | 9 | PASS | `PASS` |
| WebKit Linux | Linux x86_64 | Playwright | N/A | N/A | N/A | `ENV_MISSING_SHARED_LIBS` (`libicu74`/`libflite1` absent on host; no host `sudo` mutation) |
| Native Safari | macOS / iOS | N/A | N/A | N/A | N/A | `NOT_RUN_EXTERNAL_PLATFORM` (requires Apple hardware) |

## 3. BEFORE/AFTER Visual Diff & ROI Protection (12/12 Scenes PASS)

Raw JSON: `target/release-evidence/k22-r3/visual/K22_VISUAL_DIFF_REPORT.json`  
Mosaics: `target/release-evidence/k22-r3/visual/mosaics/`  
Thresholds: `min_protected_ratio >= 0.15`, `max_outside_roi_diff_pct <= 0.50%`, R08 negative controls `PASS`.

| Scene ID | Protected Ratio | Outside-ROI Diff (%) | Inside-ROI Diff (%) | Status |
|---|---:|---:|---:|---|
| `K22_V01_dashboard_dark_desktop` | `0.7770` | `0.1783` | `0.0000` | `PASS` |
| `K22_V02_dashboard_light_desktop` | `0.7770` | `0.2104` | `0.0000` | `PASS` |
| `K22_V03_dashboard_dark_mobile` | `0.4927` | `0.0000` | `8.8434` | `PASS` |
| `K22_V04_dashboard_light_mobile` | `0.4927` | `0.0000` | `8.8278` | `PASS` |
| `K22_V05_library_dark_desktop` | `1.0000` | `0.1386` | `0.0000` | `PASS` |
| `K22_V06_playlists_dark_desktop` | `0.9620` | `0.1441` | `28.3563` | `PASS` |
| `K22_V07_michilink_dark_desktop` | `0.3968` | `0.0000` | `4.7953` | `PASS` |
| `K22_V08_michilink_light_desktop` | `0.3968` | `0.0280` | `4.7875` | `PASS` |
| `K22_V09_michilink_dark_mobile` | `0.4274` | `0.0000` | `6.7859` | `PASS` |
| `K22_V10_settings_library_desktop` | `0.5651` | `0.0000` | `4.8843` | `PASS` |
| `K22_V11_status_dark_desktop` | `0.9329` | `0.0055` | `50.7680` | `PASS` |
| `K22_V12_history_dark_desktop` | `1.0000` | `0.1386` | `0.0000` | `PASS` |

Summary bounds: `min_observed_protected_ratio = 0.3968` (>= `0.15`), `max_observed_outside_roi_diff_pct = 0.2104%` (<= `0.50%`).
