# Michi Micro Server — K22-R4 WebUI Performance & Asset Audit Report

## Measurement Environment & Methodology (`CL07`)

- **Source Evidence**:
  - Pre-GW baseline: `target/release-evidence/k22-r4/webui_perf_before_r4.json`
  - Final Closure (`n=20` per condition + 100k catalog + active WS stress): `target/release-evidence/k22-r4/webui_perf_r4.json`
- **Host / Engine**: Linux x86_64 (16 CPUs), Chromium `151.0.7922.34`, live HTTPS `michi-server` with strict SPKI trust (`--ignore-certificate-errors-spki-list`, `ignore_https_errors=False`) so Chromium HTTP/ServiceWorker cache operates identically to trusted production TLS.

## Multi-Sample Performance Summary (`n=20` per Condition)

| Condition | Metric | p50 | p95 | min | max | stdev |
| --- | --- | ---: | ---: | ---: | ---: | ---: |
| Cold Anonymous (`n=20`) | FCP | 144.0 ms | 156.0 ms | 128.0 ms | 168.0 ms | 9.82 ms |
| Cold Anonymous (`n=20`) | LCP | 160.0 ms | 172.0 ms | 128.0 ms | 172.0 ms | 15.22 ms |
| Cold Anonymous (`n=20`) | CLS | 0.044 | 0.044 | 0.044 | 0.044 | 0.000 |
| Cold Anonymous (`n=20`) | Transfer Bytes | 278,605 B | 278,606 B | 278,603 B | 278,606 B | 0.91 B |
| Cold Anonymous (`n=20`) | Long Tasks (>50 ms) | 0 | 0 | 0 | 0 | 0.00 |
| Warm Anonymous (`n=20`) | FCP / LCP | 52.0 ms | 56.0 ms | 44.0 ms | 56.0 ms | 2.87 ms |
| Warm Anonymous (`n=20`) | Cache Hits (Subresources) | 29 / 29 | 29 / 29 | 29 / 29 | 29 / 29 | 0.00 |
| Warm Anonymous (`n=20`) | Transfer Bytes | 119,529 B | 119,529 B | 119,529 B | 119,529 B | 0.00 B |
| Warm Anonymous (`n=20`) | Long Tasks (>50 ms) | 0 | 0 | 0 | 0 | 0.00 |
| Warm Authenticated (`n=20`) | FCP / LCP | 52.0 ms | 76.0 ms | 52.0 ms | 76.0 ms | 7.21 ms |
| Warm Authenticated (`n=20`) | Cache Hits (Subresources) | 41 / 41 | 41 / 41 | 41 / 41 | 41 / 41 | 0.00 |
| Warm Authenticated (`n=20`) | CLS | 0.062 | 0.137 | 0.062 | 0.137 | 0.037 |
| Warm Authenticated (`n=20`) | DOM Nodes | 1,749 | 1,749 | 1,749 | 1,749 | 0.00 |
| Warm Authenticated (`n=20`) | Used JS Heap | 3.07 MB | 3.18 MB | 3.06 MB | 3.18 MB | 50.9 KB |
| Warm Authenticated (`n=20`) | Long Tasks (>50 ms) | 0 | 0 | 0 | 0 | 0.00 |

Notes:
- **Warm Cache Truth**: Under SPKI-trusted HTTPS, 100% of static subresources (`29/29` anon, `41/41` auth) hit browser cache (`transferSize === 0`). Direct HTTP `If-None-Match` conditional revalidation returns `304 Not Modified` on `/static/app.js`, `/static/styles.css`, `/static/assets/michi-hero-cat.webp`, and `/static/i18n/es.json`.
- **CLS Observation**: Cold and warm anonymous CLS remain flat at `0.044` (well under `0.10` Good threshold). Authenticated warm CLS p50 is `0.062`, with occasional `p95 = 0.137` caused by async stats hydration of `#library-health` and `.listening-actions` after initial paint (preserved without modifying the R08 protected hero ROI).

## Before GW vs Final Closure Delta

| Metric | Before GW | Final Closure (`n=20` p50) | Delta / Notes |
| --- | ---: | ---: | --- |
| Cold FCP | 176 ms | 144.0 ms | -32 ms (-18.2%) |
| Cold LCP | 176 ms | 160.0 ms | -16 ms (-9.1%) |
| Warm Auth FCP / LCP | 116 ms | 52.0 ms | -64 ms (-55.2%) under SPKI-trusted cache |
| Legacy PNG Footprint (`michi-micro-server.png`) | 1,447,448 B | 92,438 B | -1,355,010 B (-93.6% embedded binary & asset reduction) |
| Static ETag Per-Request SHA-256 Hashing | Every request | 0 (`OnceLock`) | Precomputed once at process startup across all static assets, 49 Fluent icons, and 9 locales |
| Max Horizontal Overflow (320px-1920px) | 0 px | 0 px | Verified across all 12 visual captures & 5 viewports |

## 100,000-Track / 5,000-Album Catalog & Active WebSocket Stress (`CL07`)

- **Seeded Dataset**: `100,009` tracks and `5,000` albums in SQLite (`1.99 s` seed time).
- **WebSocket Continuity**: `ws_connected_during_stress = true` across 10 full navigation + overlapping cancelable search cycles (`library` -> double overlapping search -> `michilink` -> `settings` -> `dashboard`).
- **DOM Boundedness**: `50` rendered track rows (`dom_bounded_below_500_rows = true`), confirming keyset pagination prevents unbounded DOM growth at 100k scale.
- **Zero Listener Leak**: `jsEventListeners = 255` before stress -> `255` after stress (`+0` leaked listeners).
- **Post-GC Heap Boundedness**: `3,006,504 B` before -> `3,414,232 B` after (`+407,728 B`, bounded after forced `HeapProfiler.collectGarbage`).
- **Navigation Cycle Latency**: `p50 = 516.6 ms`, `p95 = 519.7 ms` (includes `480 ms` scripted settle sleeps -> `~36.6 ms` active work per 4-view + double-search cycle).

## Minification & Architecture Trade-Off Evaluation (`R4-D09`, `R4-D10`)

- `static/app.js`: `529,870 B` raw -> `124,705 B` gzip (`-76.5%`). Comment-stripped gzip measures `117,758 B` (only `6,947 B` additional savings).
- `static/styles.css`: `123,889 B` raw -> `24,724 B` gzip (`-80.0%`).
- **Decision (`KEEP_UNMINIFIED_DETERMINISTIC_BUNDLE_WITH_GZIP_AND_ONCELOCK_ETAG`)**: Keep the deterministic unminified bundle with Axum `CompressionLayer` gzip and `OnceLock` ETags rather than introducing a heavy JS minifier/sourcemap build chain for a 6.9 KB wire delta.
- **JS Architecture Modularization**: 22 ordered single-owner modules (`07b-playback-transport.js`, `08c-link-pin-diag.js`, `11a-sha256.js`, `11b-discovery-receivers.js`, `12a-settings-finder.js`), `scripts/audit_webui_qh_dependencies.cjs --check` PASS (0 foreign writes, 0 foreign identifiers), `scripts/build_webui_qh_js.py --check` & `scripts/build_webui_qh_css.py --check` PASS.
