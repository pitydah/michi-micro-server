# WUI-K20.2 Visual Decisions & Architectural Decision Record (ADR)

## 1. Visual Canon Preserved

WUI-K20.2 preserves the certified Quiet Hi-Fi / Feline Hi-Fi Atelier identity:
- Surface hierarchy, accent tokens (`--accent`, `--primary`), dark/light/auto polarity, Inter + JetBrains Mono typography, and responsive shell geometry.
- Original mascot photography `crates/michi-api/static/assets/images/michi-hero-cat.webp` preserved byte-for-byte (SHA-256 `e6f37d05ef747f5e1004cb14dc9b30e2c51b53d0ba0c0b1e3e63060a633b410d`).
- Canonical 49 Fluent SVG icons under `crates/michi-api/static/assets/icons/fluent/*.svg` preserved byte-for-byte.
- Zero emojis across all served HTML, CSS, JavaScript, i18n JSON catalogs, and documentation.

## 2. ADR — P49 Hero Media Integration (Option 1 vs Option 2)

### Context
In K20.1, `michi-hero-cat.webp` sat inside a dark rounded card border inside `.hero-cat-banner`, producing an abrupt rectangular contrast seam in Light theme and crowding narrow mobile viewports. Additionally, `crates/michi-api/static/hero-cat.css` carried inherited emoji `content` strings on `.hero-cat-badge::before` and `.hero-cat-tag::before` (P56).

### Options Considered
- **Option 1 (Selected): Seamless Full-Bleed Mask & Surface Fade Integration.**
  Keep `michi-hero-cat.webp` completely untouched on disk; remove the hard card frame around the media column; apply directional `mask-image` / `-webkit-mask-image` blending into `--surface` across Dark, Light, and Mobile (`<=1023px`, `<=767px`); provide a pure geometric CSS fallback (zero emojis) when the image is unavailable.
- **Option 2 (Rejected): Asset Re-Encoding / Cutout Alpha Replacement.**
  Replacing or re-encoding `michi-hero-cat.webp` with a new transparent cutout would violate the byte-for-byte mascot photography preservation mandate.

### Decision
Adopted **Option 1** in `crates/michi-api/webui-css/06-quiet-hifi-shell.css` (plus emoji removal in `crates/michi-api/static/hero-cat.css`, Commits A1 and A2). Verified at `320px`..`1920px`, Dark + Light themes, broken-image fallback, and computed contrast >= `6.12:1`.

## 3. P35–P56 Polish Summary

- **P35 / P37 / P38 / P41 / P50 / P51 (Michi Link Guided Connection Assistant):**
  Replaced dual simultaneous pairing cards with an accessible ARIA `tablist` (`#qh-link-method-home` / `#qh-link-method-pin`) showing one method at a time while preserving an always-visible pending summary (`#qh-link-pending-summary`) and auto-revealing any method that has active pending enrollments or PIN sessions (`data-qh-has-active="true"`). Replaced misleading all-green TLS copy with explicit `certificate_profile` / `android_trust_verification_status` honesty. Collapsed Legacy QR pairing inside `<details id="qh-legacy-compat-details">` (auto-opening on user request or `generateQR()`).
- **P36 (Auth Checking Gate):**
  Added a dedicated neutral loading gate (`data-qh-access="checking"`) in `04-shell-lifecycle.js` and `AuthSession.render()` in `02-session-locale.js` so `"Sign in required"` never flashes while `/api/auth/check` is in flight.
- **P39 / P40 / P42 / P52 / P53 / P54 / P55 (Copy Fields & Device Roster Parity):**
  Expanded `.copy-field input` to full flex width (`flex: 1 1 auto; width: 100%`). Shared `.qh-roster-list` / `.qh-roster-card` / `.qh-roster-header` / `.qh-roster-badges` layout across both `#michilink-home-roster-list` and `#home-roster-list`. Added canonical Fluent device-type icons (`fluent-server`, `fluent-phone`, `fluent-desktop`, `fluent-devices`), explicit local-server separation (`data-qh-local-server="true"` + `data-qh-external-count`), inline badge grouping above `<details>`, and collapsed empty revocation delivery outbox (`<details class="qh-revocation-summary">`).
- **P43 / P44 / P45 / P46 / P47 / P48 (Scan, Radio, Brand Copy, Upload Truth & Typography):**
  Removed repeated `"Scan"` heading on `#page-scan` and surfaced supported formats cleanly; removed duplicate empty-state `"Add"` button in `#sources-list`; replaced `"Michi Big Server"` with `"Michi Music Server"` across all 9 locales and HTML; kept WebUI chunked upload (`/api/v1/sync/upload/*` -> `/cache/uploads`) truthful under read-only `/music`; restricted `var(--font-mono)` to technical identifiers/codes/format tags while using `var(--font)` + `tabular-nums` for narrative badges and progress copy.
- **P56 (Zero Emojis):**
  Eliminated all Unicode emoji codepoints and CSS escape emojis across all served static assets, stylesheets, scripts, and locale files.
