# Michi Micro Server — K22-R4 Gate GW WebUI Signature UX Evolution Report

## Executive Summary

Gate GW (`R4-D01` through `R4-D10`) delivered substantive, user-visible product improvements across the entire Michi Micro Server WebUI while strictly preserving the Quiet Hi-Fi / Feline Hi-Fi Atelier identity, the original `michi-hero-cat.webp` artwork (byte-for-byte unchanged), the 49 Fluent SVG icons, all 9 locale catalogs (`en, es, pt, de, fr, it, ru, zh, ja`, 914 keys at 100% parity), and zero emojis.

## Tickets Delivered (`R4-D01..R4-D10`)

| Ticket | Scope | Concrete Product Improvements Delivered |
| --- | --- | --- |
| `R4-D01` | Editorial Home & Real Orientation | Synchronized `qhSelectHeroState` with active browser playback (`Now Playing · This browser`) so the Dashboard Hero never contradicts the active Mini-Player; elevated Library Health cards with visible Fluent icon badges, tabular numerals, and structured status pills without duplicating controls. |
| `R4-D02` | Coherent Navigation & Visual System | Added desktop sidebar collapse/expand control (`#sidebar-collapse-btn`, `toggleSidebarCollapse`) with persistent preference sync; fixed broken escaped IDs (`settings-tab-*`) on Settings rail buttons and fixed `.settings-rail-nav[role="tablist"]` keyboard navigation selector. |
| `R4-D03` | Library, Albums, Keyset Cursors & Search | Added `Songs | Albums` segmented switcher (`#qh-library-view-tabs`) backed by live `/api/v1/albums` (`alb_v2_*`) and `/api/v1/albums/:id`; wired `cur2_*` cursor pagination stack + honest `409 STALE_CURSOR` recovery banner (`#qh-library-stale-banner`); added cancelable search via `cancelKey: 'library-search'`. |
| `R4-D04` | Now Playing, Signal Truth & Queue | Fixed critical `.np-info`/`.np-progress` flexbox collapse overlap bug; added progressive Signal Truth disclosure (`#qh-signal-truth`: Source, Format, Processing, Output, Verification — strictly reporting `Unverified` for hardware DAC / bit-perfect); added playback action feedback badge (`#qh-playback-action-status`), Move Up / Move Down queue reordering (buttons + `Alt+ArrowUp`/`Alt+ArrowDown`), and confirmed Clear Queue modal. |
| `R4-D05` | Guided Michi Link & Honest PIN Flow | Added 5-step guided orientation stepper (`#qh-link-stepper`: Discover -> Method -> Verify -> Approve -> Permissions) tracking live QR/pending state; preserved strict single-primary-CTA hierarchy and honest SB01 `pair_start_v1` capability projection (`unknown` / `supported` / `unsupported` / `contract_mismatch`). |
| `R4-D06` | Full Devices & Permissions Center | Upgraded `08b-link-msh-access.js` with credential kind badges (`Home identity` / `PIN device` / `Legacy credential`), domain-grouped effective scopes, per-scope subset approval checkboxes on pending access requests, live Grant Diff Preview before Save, and `409 GRANT_REVISION_CONFLICT` reload banner. |
| `R4-D07` | Operational Transfer & Activity Center | Added `#qh-transfer-center-panel` inspecting real AirCat Push sessions (`GET /api/v1/aircat/push/:session_id`), truthfully distinguishing `202 IMPORT_PENDING` (staged on read-only library root) from `200 PUBLISHED`, with explicit Retry to writable root (`import_0`) and Cancel controls. |
| `R4-D08` | Settings, Services & Maintenance | Added live `#qh-settings-save-status` banner (`saving` / `saved` / `error` / `409 conflict` with Reload Latest preserving draft on failure) and visually separated destructive database restore into `.qh-danger-panel`. |
| `R4-D09` | Performance & Asset Audit | Precomputed strong SHA-256 ETags once per process via `std::sync::OnceLock` in `crates/michi-api/src/static_files.rs` (zero per-request hashing across all static assets, 49 Fluent icons, and 9 i18n catalogs); optimized unused 1.4 MB `michi-micro-server.png` down to 91 KB (-93.6% binary/asset footprint). |
| `R4-D10` | JS Hotspot Modularization | Decomposed the 4 largest JS hotspots (`07-playback.js`, `08-link.js`, `11-sync-handoff.js`, `12-settings.js`) into 22 cohesive ordered single-owner modules verified by `audit_webui_qh_dependencies.cjs --check` (0 foreign writes, 0 foreign identifiers, 0 unauthorized effects). |

## Real-Server User Journeys (`U01..U15`)

Executed `scripts/test_webui_k22_r4_journeys.py` against a live HTTPS `michi-server` with synthetic audio fixtures: **15/15 journeys PASS** (`target/release-evidence/k22-r4/webui_journeys_r4.json`).
