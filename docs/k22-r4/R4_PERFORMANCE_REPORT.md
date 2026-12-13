# Michi Micro Server — K22-R4 WebUI Performance & Asset Audit Report

## Measurement Environment & Methodology (`CL07` + `TP07`)

- **Source Evidence**:
  - Pre-GW baseline: `target/release-evidence/k22-r4/webui_perf_before_r4.json`
  - Terminal Product Refinement (`TP07`, `n=20` per condition + 100k catalog + 50-cycle active WS stress + server RSS): `target/release-evidence/k22-r4/webui_perf_r4.json`
- **Host / Engine**: Linux x86_64 (16 CPUs), Chromium `151.0.7922.34`, live HTTPS `michi-server` with strict SPKI trust (`--ignore-certificate-errors-spki-list`, `ignore_https_errors=False`) so Chromium HTTP/ServiceWorker cache operates identically to trusted production TLS.

## Multi-Sample Performance Summary (`n=20` per Condition — `TP07` After CLS Elimination)

| Condition | Metric | p50 | p95 | min | max | stdev |
| --- | --- | ---: | ---: | ---: | ---: | ---: |
| Cold Anonymous (`n=20`) | FCP | 152.0 ms | 164.0 ms | 132.0 ms | 176.0 ms | 9.49 ms |
| Cold Anonymous (`n=20`) | LCP | 156.0 ms | 180.0 ms | 132.0 ms | 192.0 ms | 14.07 ms |
| Cold Anonymous (`n=20`) | CLS | 0.037 | 0.037 | 0.037 | 0.037 | 0.000 |
| Cold Anonymous (`n=20`) | Transfer Bytes | 281,853 B | 281,853 B | 281,852 B | 281,853 B | 0.47 B |
| Cold Anonymous (`n=20`) | Long Tasks (>50 ms) | 0 | 0 | 0 | 0 | 0.00 |
| Warm Anonymous (`n=20`) | FCP / LCP | 64.0 ms | 76.0 ms | 56.0 ms | 80.0 ms | 6.68 ms |
| Warm Anonymous (`n=20`) | CLS | 0.037 | 0.037 | 0.037 | 0.037 | 0.000 |
| Warm Anonymous (`n=20`) | Transfer Bytes | 119,796 B | 119,796 B | 119,796 B | 119,796 B | 0.00 B |
| Warm Anonymous (`n=20`) | Long Tasks (>50 ms) | 0 | 0 | 0 | 0 | 0.00 |
| Warm Authenticated (`n=20`) | FCP / LCP | 72.0 ms | 152.0 ms | 56.0 ms | 188.0 ms | 30.90 ms |
| Warm Authenticated (`n=20`) | CLS | 0.050 | 0.062 | 0.045 | 0.062 | 0.006 |
| Warm Authenticated (`n=20`) | Transfer Bytes | 119,796 B | 119,796 B | 119,796 B | 119,796 B | 0.00 B |
| Warm Authenticated (`n=20`) | DOM Nodes | 1,752 | 1,752 | 1,752 | 1,752 | 0.00 |
| Warm Authenticated (`n=20`) | Long Tasks (>50 ms) | 0 | 0 | 0 | 0 | 0.00 |

Notes:
- **CLS Elimination (`TP07` Before `3f327c19` vs After)**:
  - `warm_auth` CLS p95 reduced from **`0.137`** (exceeding `0.10` Good threshold) to **`0.062`** (**-54.7%**, `max = 0.062 <= 0.10` across all `n=20` samples; `p50 = 0.050`).
  - `cold_anon` and `warm_anon` CLS reduced from `0.044` to **`0.037`** (`stdev = 0.000`).
  - Root fixes applied without violating R08 protected ROIs (`max_outside_roi_diff_pct = 0.2954% <= 0.5%` across 12/12 scenes on Chromium & Firefox): reserved `.hero-dashboard .dashboard-meta` line box (`min-height: 1.5em`) matching K21 settled height and replaced mismatched loading empty-state in `#dashboard-cards` with 5 quiet `98px` `.qh-card-skeleton` cards rendered synchronously on warm authenticated reload (`michi_ui_cards_hint` non-secret layout flag, cleared immediately on logout/401).
- **Warm Cache Truth**: Direct HTTP `If-None-Match` conditional revalidation returns `304 Not Modified` on `/static/app.js`, `/static/styles.css`, `/static/assets/michi-hero-cat.webp`, and `/static/i18n/es.json`.

## Before GW vs Final Closure Delta

| Metric | Before GW | Final Closure (`n=20` p50) | Delta / Notes |
| --- | ---: | ---: | --- |
| Cold FCP | 176 ms | 144.0 ms | -32 ms (-18.2%) |
| Cold LCP | 176 ms | 160.0 ms | -16 ms (-9.1%) |
| Warm Auth FCP / LCP | 116 ms | 52.0 ms | -64 ms (-55.2%) under SPKI-trusted cache |
| Legacy PNG Footprint (`michi-micro-server.png`) | 1,447,448 B | 92,438 B | -1,355,010 B (-93.6% embedded binary & asset reduction) |
| Static ETag Per-Request SHA-256 Hashing | Every request | 0 (`OnceLock`) | Precomputed once at process startup across all static assets, 49 Fluent icons, and 9 locales |
| Max Horizontal Overflow (320px-1920px) | 0 px | 0 px | Verified across all 12 visual captures & 5 viewports |

## 100,000-Track / 5,000-Album Catalog & 50-Cycle Active WebSocket Stress (`CL07` + `TP07`)

- **Seeded Dataset**: `100,009` tracks and `5,000` albums in SQLite (`1.8 s` seed time).
- **50-Cycle Sustained Navigation + Mid-Session Catalog Revision Bump**: `stress_cycles = 50`, `mid_session_catalog_revision_bump = true` (new WAV scanned at cycle 25), `ws_connected_during_stress = true` across all 50 full navigation + overlapping cancelable search cycles (`library` -> double overlapping search -> `michilink` -> `settings` -> `dashboard`).
- **DOM Boundedness**: `50` rendered track rows (`dom_bounded_below_500_rows = true`), confirming keyset pagination prevents unbounded DOM growth at 100k scale.
- **Periodic Stability Snapshots (`cycle 0 -> 10 -> 25 -> 50`)**:
  - `jsEventListeners`: `255 -> 256 -> 255 -> 256` (`+1` total across 50 cycles — zero listener leak).
  - `dom_nodes`: `4,833 -> 5,878 -> 4,921 -> 5,958` (bounded oscillating plateau).
  - Post-GC JS Heap: `3,017,148 B -> 3,370,740 B -> 3,383,800 B -> 3,531,296 B` (`+514,148 B` bounded plateau after forced `HeapProfiler.collectGarbage`).
  - Server RSS (`VmRSS`): `112,324 KB -> 143,904 KB -> 147,952 KB -> 152,876 KB` (bounded SQLite page cache plateau under 100k FTS queries + mid-session scan).
- **Navigation Cycle Latency**: `p50 = 405.0 ms`, `p95 = 417.8 ms` (includes `360 ms` scripted settle sleeps -> `~45 ms` active work per 4-view + double-search cycle).

## Minification & Architecture Trade-Off Evaluation (`R4-D09`, `R4-D10`)

- `static/app.js`: `529,870 B` raw -> `124,705 B` gzip (`-76.5%`). Comment-stripped gzip measures `117,758 B` (only `6,947 B` additional savings).
- `static/styles.css`: `123,889 B` raw -> `24,724 B` gzip (`-80.0%`).
- **Decision (`KEEP_UNMINIFIED_DETERMINISTIC_BUNDLE_WITH_GZIP_AND_ONCELOCK_ETAG`)**: Keep the deterministic unminified bundle with Axum `CompressionLayer` gzip and `OnceLock` ETags rather than introducing a heavy JS minifier/sourcemap build chain for a 6.9 KB wire delta.
- **JS Architecture Modularization**: 22 ordered single-owner modules (`07b-playback-transport.js`, `08c-link-pin-diag.js`, `11a-sha256.js`, `11b-discovery-receivers.js`, `12a-settings-finder.js`), `scripts/audit_webui_qh_dependencies.cjs --check` PASS (0 foreign writes, 0 foreign identifiers), `scripts/build_webui_qh_js.py --check` & `scripts/build_webui_qh_css.py --check` PASS.
