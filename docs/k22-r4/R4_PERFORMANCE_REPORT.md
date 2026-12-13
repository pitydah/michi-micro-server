# Michi Micro Server — K22-R4 WebUI Performance & Asset Audit Report

## Measured Before vs After Comparison (Real HTTPS `michi-server`)

Source evidence:
- Before GW: `target/release-evidence/k22-r4/webui_perf_before_r4.json`
- After GW: `target/release-evidence/k22-r4/webui_perf_r4.json`

| Metric | Before GW | After GW | Notes |
| --- | ---: | ---: | --- |
| Cold FCP | 176 ms | 152 ms | -24 ms (-13.6%) |
| Cold LCP | 176 ms | 152 ms | -24 ms (-13.6%) |
| Warm Auth FCP / LCP | 116 ms | 104 ms | -12 ms (-10.3%) |
| Cold CLS | 0.0443 | 0.0442 | Well under 0.10 Good threshold |
| Long Tasks (>50 ms) | 0 | 0 | Zero main-thread stalls |
| Cold Transfer Bytes | 275,551 B | 285,946 B | +10.4 KB gzipped for Albums, Signal Truth, Transfer Center, Access Diff/CAS, 57 new 9-locale keys |
| Warm Auth DOM Nodes | 1,674 | 1,734 | Bounded (+60 nodes for new Panels/Signal Truth/Stepper) |
| Legacy PNG Footprint (`michi-micro-server.png`) | 1,447,448 B | 92,438 B | -1,355,010 B (-93.6% embedded binary & asset reduction) |
| Static ETag Per-Request SHA-256 Hashing | Every request | 0 (OnceLock) | Precomputed once at process startup across all static assets, 49 Fluent icons, and 9 locales |
| HTTP 304 Conditional Revalidation | PASS (304) | PASS (304) | Verified on `/static/app.js`, `/static/styles.css`, `/static/assets/michi-hero-cat.webp`, `/static/i18n/es.json` |
| Max Horizontal Overflow (320px-1920px) | 0 px | 0 px | Verified across all 12 visual captures & 5 viewports |

## JS Architecture Modularization (`R4-D10`)

- Ordered source modules expanded from 17 to 22 focused single-owner files (`07b-playback-transport.js`, `08c-link-pin-diag.js`, `11a-sha256.js`, `11b-discovery-receivers.js`, `12a-settings-finder.js`).
- `scripts/audit_webui_qh_dependencies.cjs --check`: **PASS** (0 foreign writes, 0 foreign identifiers, 0 unauthorized global effect sites).
- `scripts/build_webui_qh_js.py --check` & `scripts/build_webui_qh_css.py --check`: **PASS**.
