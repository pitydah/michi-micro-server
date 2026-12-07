# K22 WebUI Performance, Asset Hygiene, and Modular Architecture Audit (W10 / W11)

- Series: K22-R2 (`Track W — Signature WebUI`)
- Base Certified HEAD: `00fd9faa925bf826a2d98bd132f8c748203f8ef0`
- Scope: `crates/michi-api/static/`, `crates/michi-api/webui-css/`, `crates/michi-api/webui-js/`, `crates/michi-api/src/lib.rs`

## 1. W10 — Static Asset Inventory, Compression, and Caching Audit

The HTTP server enables `tower_http::compression::CompressionLayer` in `crates/michi-api/src/lib.rs:3932` for compressible responses (HTML, CSS, JS, JSON, SVG), keeping initial transfer budgets bounded without external build toolchains or bundlers.

| Asset (under `crates/michi-api/static/`) | Raw Bytes | Gzip-6 Bytes | Reduction | Role & Audit Status |
| --- | ---: | ---: | ---: | --- |
| `index.html` | 112,554 | 16,979 | 84.9% | Entrypoint document; verified zero invalid `src=""` attributes (`#home-qr-img` cleaned in W09). |
| `styles.css` | 119,776 | 24,171 | 79.8% | Assembled deterministically from 9 ordered modules via `scripts/build_webui_qh_css.py`. |
| `app.js` | 473,382 | 111,993 | 76.3% | Assembled deterministically from 15 ordered modules via `scripts/build_webui_qh_js.py`. |
| `hero-cat.css` | 667 | 385 | 42.3% | Companion hero art stylesheet; aligned to production Quiet Hi-Fi dark/light blend in W04. |
| `assets/michi-hero-cat.webp` | 65,606 | 65,465 | 0.2% | Preserved byte-for-byte (`sha256: e6f37d05ef747f5e1004cb14dc9b30e2c51b53d0ba0c0b1e3e63060a633b410d`). |
| `assets/michi-micro-server.svg` | 29,720 | 10,656 | 64.1% | Canonical brand mark rendered in sidebar and favicon; decoded cleanly at 1108x1118. |
| `assets/michi-micro-server-180.png` | 27,347 | 27,375 | 0.0% | Apple touch icon (180x180). |
| `assets/michi-micro-server-192.png` | 29,416 | 29,444 | 0.0% | PWA manifest icon (192x192). |
| `assets/michi-micro-server-512.png` | 92,889 | 92,920 | 0.0% | PWA manifest icon (512x512). |
| `assets/michi-micro-server.png` | 1,459,123 | 1,459,534 | 0.0% | Legacy full-res PNG wired to `static_files::favicon_png` (`GET /static/assets/michi-micro-server.png`). Not requested by `index.html` on page load. Preserved in K22 for route/test compatibility; scheduled for replacement with 512px PNG in K23 after confirming no external shortcut pins its exact hash. |
| `assets/icons/fluent/LICENSE.txt` | 1,082 | 659 | 39.1% | MIT license attribution for all 49 Fluent SVG icons. Preserved intact; never loaded on runtime UI render. |
| `assets/icons/fluent/SOURCES.md` | 3,858 | 968 | 74.9% | Upstream provenance inventory for all 49 Fluent SVG icons. Preserved intact; never loaded on runtime UI render. |

### Critical Transfer Budget (Initial Uncached Render)

- HTML + CSS + JS + Hero WebP + Brand SVG (gzip-6): `16,979 + 24,171 + 111,993 + 65,465 + 10,656 = 229,264 B` (~223.9 KiB total critical payload).
- Artwork endpoint (`/api/v1/artwork/:id`) upgraded in MSH Gate G2 (`ec4e73c`) with strong SHA-256 `ETag`, `If-None-Match` -> `304 Not Modified`, strict MIME allowlist (`image/jpeg`, `image/png`, `image/webp`, `image/gif`), 10 MiB bound, and `X-Content-Type-Options: nosniff`.

## 2. W11 — JavaScript Module Ownership & Size Audit

All 15 ordered modules under `crates/michi-api/webui-js/` pass both `node --expose-internals scripts/audit_webui_qh_dependencies.cjs` (acyclic, declared edge graph only) and `node --expose-internals scripts/audit_webui_qh_ownership.cjs` (strict single-owner state mutations, 673 declarations audited, 0 violations).

| Module | Lines | Bytes | Primary Ownership Boundary |
| --- | ---: | ---: | --- |
| `01-api.js` | 540 | 23,311 | Typed `MichiAPI` HTTP client (including K22 MSH02 `/api/v1/access/me` and `/api/v1/admin/access/*` methods). |
| `02-session-locale.js` | 292 | 15,819 | `AuthSession`, `ConnectionStatus`, 9-catalog i18n loader (`QH_LOCALE_SCHEMA_SHA256`), Fluent icon helper. |
| `03-state-ui.js` | 550 | 29,083 | DOM selectors, `State`, modal lifecycle, auth modal state machine, toasts, escaping (`esc`). |
| `04-shell-lifecycle.js` | 410 | 18,630 | Navigation shell, responsive player mode (`data-qh-player`, `data-qh-has-track`), protected bootstrap. |
| `05-live-status.js` | 424 | 21,498 | SSE live refresh coordinator, `qhEvaluatePinCapability` truth matrix, status badges. |
| `06-library.js` | 395 | 31,566 | Dashboard contextual Hero state machine (`W04`), catalog pagination, track table rendering. |
| `07-playback.js` | 812 | 52,881 | `BrowserPlayback` and `ServerPlayback` coordinators, queue controls, output selector modal. |
| `08-link.js` | 1,322 | 70,779 | Michi Home QR enrollment, PIN pairing sessions, Home roster, and K22 MSH02 admin device access grants UI (`loadMshAccessGrants`). |
| `09-playlists-history.js` | 284 | 22,685 | Playlists browse/smart/backup tabs, M3U export, playback history table. |
| `10-rooms-sources.js` | 147 | 17,862 | Room groups and library sources CRUD. |
| `11-sync-handoff.js` | 741 | 60,182 | Receiver discovery, handoff transfer, streaming SHA-256 upload, Home trust classifier. |
| `12-settings.js` | 905 | 50,659 | Settings rail tabs (`switchSettingsTab`), CAS preference writes, scrobble/watcher/peer management. |
| `13-services.js` | 227 | 20,905 | Webhooks, backups/snapshots, integrity checks, background jobs. |
| `14-chains.js` | 113 | 19,421 | Audio chains builder and playback controls. |
| `15-startup-actions.js` | 234 | 18,101 | Frozen `QH_STATIC_ACTIONS` table (80 migrated DOM actions), `<form id="auth-form-container">` submit wiring, and WAI-ARIA tablist arrow-key handler. |

### Hotspots & Post-K22 Decomposition Plan

Four modules exceed 700 lines (`08-link.js` at 1,322 lines, `12-settings.js` at 905 lines, `07-playback.js` at 812 lines, and `11-sync-handoff.js` at 741 lines). In K22 we intentionally avoided splitting files across module indices to preserve `scripts/webui_qh_dependency_edges.json` and K19–K21 ownership contracts unchanged. Recommended K23 non-breaking split (updating `build_webui_qh_js.py` and `webui_qh_dependency_edges.json` together):

1. Extract `08a-link-home.js`, `08b-link-pin.js`, and `08c-link-grants.js` from `08-link.js`.
2. Extract `07a-playback-browser.js` and `07b-playback-server.js` from `07-playback.js`.
3. Extract `11a-discovery.js` and `11b-handoff-upload.js` from `11-sync-handoff.js`.
4. Extract `12a-settings-tabs.js` and `12b-settings-integrations.js` from `12-settings.js`.
