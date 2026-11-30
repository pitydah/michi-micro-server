# Michi Micro Server — R1.7.3.1 Final Interoperability Audit (`R1731_MICRO_SERVER_AUDIT.md`)

- **Target Repository:** `pitydah/michi-micro-server`
- **Branch:** `fix/r173-pairing-recovery`
- **Baseline Audited:** `a1d04ec7a696521452f5c5069e4bc82fd43dc5bb` (derived from `9c6232c` → `063e053` → `a1d04ec`)
- **Read-Only Reference — Mobile:** `pitydah/michi-music-mobile` @ `a427f22f3c1f17db7a69ec4a9ff1a2945091a727` (LOTE 07.1, PR #33, CI `46341682989` 9/9 PASS)
- **Read-Only Reference — Michi Link:** `pitydah/michi-link` @ `c21692c8a47e6d141df8d3a26fed619a1cc531ff` (`v1+r1.7.2+ml006-locked`)

---

## 1. Skills Inventory & Methodology Execution (§4)

| Requested Area | Environment Status | Execution Applied |
|---|---|---|
| `modern-web-guidance` (Frontend HTML/CSS/Accessibility/Responsive) | **Installed skill** | Executed `search` & `retrieve` (`responsive-design`, `accessibility`) before modifying `styles.css`/`app.js`. |
| `code-review` (CodeRabbit) | **Installed skill** | Consulted skill instructions; applied structured code/security review discipline across all modified files. |
| Systematic debugging, TDD, Verification before completion, Executing plans, Rust, Docker, Security, Networking, Architecture audit | **Not installed as standalone skills** | Recorded truthfully per §4 and applied full manual methodology (repro-first, fail-closed design, real TLS/WSS/Docker/Playwright verification). |

---

## 2. Prioritized Findings Summary (P0 / P1 / P2 / P3)

### P0 — Critical Blocking Findings (ALL FIXED)
1. **P0-B1 (`apps/michi-server/src/main.rs:346-350`) — HTTPS Listener Broke All `wss://` WebSocket Upgrades:**
   - The `tokio-rustls` accept loop invoked `hyper_util::server::conn::auto::Builder::new(...).serve_connection(io, svc)` instead of `.serve_connection_with_upgrades(io, svc)`, and did not pin `tls_cfg.alpn_protocols = vec![b"http/1.1".to_vec()]`.
   - Impact: Every `wss://` upgrade (`/api/v1/events`, `/api/ws`, `/api/sync`) over HTTPS failed.
2. **P0-B2 (`crates/michi-api/Cargo.toml:29, 82` & `Cargo.lock`) — `tokio-tungstenite` Compiled Without TLS Features:**
   - `tokio-tungstenite = "0.24"` had only `["connect", "handshake"]` (zero `rustls` / `webpki-roots`), causing outbound `wss://` connections (sync peers & real WSS tests) to fail at runtime with unsupported URL scheme / missing TLS backend.
   - Additionally, `crates/michi-api/src/lib.rs:2507` hardcoded `ws://{peer}/api/sync`, silently downgrading or mangling `wss://`/`https://` sync peers.
3. **P0-B3 (`crates/michi-api/src/routes/v1/events.rs:44-96` & `app.js:1333`) — WebUI Live Events WebSocket Auth Deadlock:**
   - `events_handler` ignored the already-authenticated `michi_web_session` `HttpOnly` cookie (and `Authorization: Bearer` header) on the WebSocket HTTP Upgrade handshake, waiting indefinitely for a first-frame `{"token":"..."}` that the browser WebUI cannot read from an `HttpOnly` cookie and never sent.

### P1 — High-Priority Interoperability & Security Findings (ALL FIXED)
4. **P1-C1 (`crates/michi-api/src/routes/v1/pair.rs`, `aircat.rs`, `app.js`) — No Live Zero-PIN Pairing / Home Enrollment Push to WebUI:**
   - `POST /api/v1/pair/start`, `POST /api/v1/pair/confirm`, `POST /api/v1/pair/sessions/:id/cancel`, and Home enrollment `request`/`approve`/`reject` never broadcast safe metadata-only update notifications on `state.tx`. Admins had to manually click Refresh to see incoming Mobile PIN or Home requests.
5. **P1-C2 (`crates/michi-api/src/routes/v1/pair.rs`) — Missing `Retry-After` Header on HTTP `429`:**
   - Mobile LOTE 07.1 (`b4697305`, `LinkClient.kt:538`) parses `headers["Retry-After"]` into typed `LinkException.RateLimited(retryAfterSeconds)`. Added `Retry-After: 60` on all `429` responses in `pair/start` and `pair/confirm`.
6. **P1-E1 (`crates/michi-api/src/routes/v1/aircat.rs:1737` & `crates/michi-db/src/lib.rs`) — Home Membership Serial Rollback Risk:**
   - `home_auth_session_handler` verified cryptographic signature and `home_revocations`, but did not compare `body.membership.serial` against the durable `home_members.serial` in SQLite. A client re-enrolled with narrowed roles (`serial = N + 1`) could present an older signed certificate (`serial = N`). Fixed with monotonic serial verification (`403 MEMBERSHIP_STALE`) and automatic invalidation of prior in-RAM `michi_home_*` sessions on serial advance.
7. **P1-G1 (`crates/michi-api/static/styles.css:585-594`) — Collapsed Sidebar Branding Overflow:**
   - Collapsed sidebar rules hid `.sidebar-brand span` but left `<h1>Michi</h1>` visible inside a `60px` sidebar, squeezing `.brand-mark`. Fixed so `.brand-mark` / `.sidebar-logo-img` (`michi-micro-server.svg`) remains centered and visible across all viewports while text hides cleanly, and added `aspect-ratio` to prevent CLS.

### P2 — Medium / Continuity Observations (Audited & Documented Truthfully)
8. **P2-G2 (Quiet Hi-Fi v0.7.0 Continuity Fact):**
   - "Quiet Hi-Fi v0.7.0" (68 routes, Node 23/23, Chromium 216/216) does **not** exist in `pitydah/michi-micro-server` (`fix/r173-pairing-recovery` or any other branch in this repository). The embedded WebUI in `michi-micro-server` lives in `crates/michi-api/static/` with **88 declared WebUI actions**, **300 active Axum routes**, and **9 i18n locales**. All visual identity assets (`michi-micro-server.svg`, `michi-hero-cat.webp`, `michi-micro-server-{180,192,512}.png`) are intact and verified by Playwright regression tests.

### P3 — Operational / External Environment Limits
9. **P3-Z1 (Physical Certification Boundary):**
   - No physical Android handset (`26dfb91d` absent) and no direct deployment execution on live ZimaOS (`192.168.31.69`). Physical certification remains explicitly `NOT_RUN`.
