# Michi Micro Server — K22-R4 Visual Verification Report

## Before / After Visual Evidence

Paired screenshots were captured against a live HTTPS `michi-server` using `scripts/capture_k22_r4_visual_and_perf.py`:
- Baseline (`before`): `target/release-evidence/k22-r4/visual/before/` (12 captures across Desktop 1440x900, Tablet 768x1024, Mobile 390x844, Narrow Mobile 320x720, Dark & Light themes).
- Post-GW (`after`): `target/release-evidence/k22-r4/visual/after/` (12 matching captures).

## Key Visual Defects Identified & Resolved

1. **Now Playing Control Overlap (CRITICAL — Resolved)**: Baseline `07_desktop_dark_nowplaying.png` showed `.np-info` shrinking inside `.now-playing` flexbox so `#qh-player-seek` and `0:00` painted directly over the artist label and format badge. Fixed via `flex-shrink: 0` across Now Playing structural blocks; verified programmatically (`infoBottom <= progTop` in `U05`) and visually in `after/07_desktop_dark_nowplaying.png`.
2. **Hero vs Mini-Player State Contradiction (CRITICAL — Resolved)**: Baseline `09_mobile390_dark_dashboard.png` displayed `"No track selected"` in the Hero while the Mini-Player was actively playing `01_Nocturne_in_Slate`. Fixed by projecting active browser playback into `qhSelectHeroState` (`Now Playing · This browser`); verified in `after/09_mobile390_dark_dashboard.png`.
3. **Queue Mid-Word Letter Wrapping (Resolved)**: Baseline queue items wrapped single trailing letters next to a wide text button. Replaced with compact 44px icon controls (`Move up`, `Move down`, `Play`) and clean word wrapping.
4. **Quiet Hi-Fi Craft & Brand Canon (Preserved)**: `michi-hero-cat.webp` SHA-256 unchanged, R08 protected ROI preserved, 49 Fluent SVG icons verified, zero emojis across DOM/HTML/JS/i18n, and `0px` horizontal overflow across all 12 captures and 5 responsive breakpoints (320px to 1920px).
