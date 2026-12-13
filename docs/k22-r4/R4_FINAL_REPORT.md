# Michi Micro Server -- K22-R4 Final Technical Closure Report

- **Date**: 2026-12-13
- **Verdict**: `NO_GO_EXTERNAL_ONLY` (`READY_FOR_PRODUCTION = false`, 0 internal technical P0/CI blockers)
- **Certified `main` Commit**: `84a45b44610085e4fde72c9d0e99c2079051ae9f`
- **Certified `main` Tree**: `c7c7e8a6cd4a1de6f32f66f71ad69cc7ad63c671`
- **Baseline (`main` prior to PR #35)**: `b55573fdd3d596bc917a9433cdda5f85d291c6af`
- **PR #35 Protected Merge**: `CLEAN` (`gh pr merge 35 --merge`, zero `--admin`, zero force-push)
- **PR #35 Terminal CI Run**: `49055527162` -- **24/24 PASS** (`0` failing, `0` cancelled)
- **`main` Push Terminal CI Run**: `49066647099` -- **24/24 PASS** (`0` failing, `0` cancelled)

## 1. Independent Denominators (Never Summed)

| Track / Sprint | Denominator | Verified Points | External Unclosed Scope |
|---|---:|---:|---|
| W (WebUI K22-R2) | 100 | 100 | None (Native Safari tracked separately) |
| I (Interop K22-R2) | 100 | 94 | `SB01=SIGNOFF_PENDING`, `H20_PHYSICAL=NO-GO` |
| MSH (Backend K22-R2) | 100 | 100 | Client adoption `MOBILE_MSH=BLOCKED_CLIENT` |
| C (Certification K22-R2) | 100 | 92 | `H20_PHYSICAL=NO-GO`, `NATIVE_SAFARI=NOT_RUN_EXTERNAL_PLATFORM` |
| K22-R3 Corrective | 100 | 100 | Reopened items (`R3-T112..T131`) closed and CI-verified in R4 |
| K22-R4 Terminal Hardening + Signature UX | 100 | 100 (95 pre-merge on `main` ledger + 5 post-merge `R4-E04`/`R4-E05`) | 0 internal technical blockers; external blockers preserved honestly |

## 2. CI Resumption Blockers Resolved (`RESUME-01..03` + Runner Isolation)

1. **`RESUME-01` (`d3a11de`)**: Removed unilateral `features.pair_start_v1` emission while `SB01 = SIGNOFF_PENDING`. `ci-web-ui-browser-e2e` and `test_k21_05_06` PASS.
2. **`RESUME-02` (`5b7495a`)**: Updated `tests/e2e/test_appliance_qualification.py` to exact SQLite schema v60 with full R4 column and index introspection (`aircat_push_journal` v2 + 4 keyset/journal indexes). `ci-generic-linux-appliance` PASS.
3. **`RESUME-03` (`ab083d6`)**: Fixed `qhSelectHeroState` in `06-library.js` to surface honest `qh.service.unknown` when dashboard observation is lost. `ci-web-ui-k19-48-gates` (Chromium + Firefox + WebKit Linux) PASS.
4. **Formatting & E2E Isolation (`acd83b8`, `17bb219`, `a48411f`)**: Formatted `static_files.rs`, replaced fixed timeouts with deterministic `wait_for_function`, and stripped inherited `MICHI_*` environment variables in `scripts/test_webui_k22_r4_journeys.py`. Full 24/24 CI PASS on both PR #35 and `main`.

## 3. Backend Hardening, Scale & Interop (`R4-A01..A06`, `R4-B01..B06`, `R4-C01..C05`)

- **Home/AirCat Separation (`R4-A01`)**: `GET /api/v1/aircat/status` uses minimal `HubRead` projection (`home_member_minimal`); implicit grant materialization removed; `BEGIN IMMEDIATE` grant writes; `interop_r1_7_3_1_security_tests` 12/12 PASS.
- **Durable AirCat Push & Inode Guard (`R4-A02..A03`)**: Additive Migration 060 (`r4_hardening.rs`), 6-phase `PUBLISH_INTENT` with `(dev, ino)` inode verification, non-overwriting publication, 250-journal bounded recovery, `/music:ro` -> HTTP `202 IMPORT_PENDING` -> explicit `import_0` retry -> HTTP `200 PUBLISHED`.
- **Linearizable Revocation & Idempotency (`R4-A04..A05`)**: Per-principal `PublicationFence` rwlock across revoke, grant updates, policies, and admin request approval; 100-way concurrent idempotency `Notify::notified()` wakeup eliminating lost-wakeup races.
- **100k Keyset Pagination & HMAC Cursors (`R4-B01..B02`)**: `cur2_*` HMAC-SHA256 cursors (`cursor_hmac.key`), atomic snapshot `BEGIN DEFERRED` reads, `409 STALE_CURSOR`, deep-tail 100k tracks / 5k albums p95 = **1.281 ms** (`catalog_scale_100k_r4.json`).
- **MSH & Bilateral Truth (`R4-B03..B06`, `R4-C01..C05`)**: Live-router contract capture, `alb_v2_*` albums, playlist CAS, SSE lag/revocation isolation, `HOME_REQUEST_REUSED` correlator, and isolated strict-TLS + SPKI lab verified against Mobile `master` `ae66a4f8` (`lab_bilateral_r4.json`).

## 4. Gate GW Signature UX Evolution (`R4-D01..D10`, `U01..U15`)

- **Real User Journeys**: **15/15 PASS** (`U01..U15` in `scripts/test_webui_k22_r4_journeys.py`, verified locally and in GitHub Actions `ci-web-ui-browser-e2e`).
- **Visual & Geometry Improvements (12 before / 12 after HTTPS captures)**:
  - Resolved `.np-info` / `.np-progress` flexbox overlap on Now Playing (`flex-shrink: 0`, geometrically verified).
  - Resolved Hero vs Mini-Player contradiction by projecting active browser playback into `qhSelectHeroState`.
  - Elevated Library Health cards with positioned Fluent SVG icons; added desktop sidebar collapse; fixed `index.html` settings tab IDs and keyboard tablist navigation.
  - Added `Songs | Albums` switcher (`alb_v2_*`), `cur2_*` cursor pagination + `409 STALE_CURSOR` recovery banner, cancelable search, progressive Signal Truth disclosure (honest `Unverified` hardware DAC/bit-perfect), 44px queue reorder + `Alt+Arrow` keyboard shortcuts + Clear Queue confirmation modal.
  - Added 5-step Michi Link guided stepper, credential kind badges, domain-grouped scopes, subset-scope approval checkboxes, live Grant Diff Preview, `409 GRANT_REVISION_CONFLICT` reload banner, Operational Transfer Center (`202 IMPORT_PENDING` vs `200 PUBLISHED` + `import_0` retry), Settings save/conflict status banner, and Restore Backup `.qh-danger-panel`.
- **Performance & Modularization (`R4-D09`, `R4-D10`)**:
  - Precomputed strong SHA-256 ETags via `OnceLock` in `static_files.rs` (`304 Not Modified` verified).
  - Legacy `michi-micro-server.png` reduced **1,447,448 B -> 92,438 B (-93.6%)** while keeping `michi-hero-cat.webp` untouched byte-for-byte (`e6f37d05ef747f5e1004cb14dc9b30e2c51b53d0ba0c0b1e3e63060a633b410d`).
  - Cold FCP/LCP improved **176 ms -> 152 ms**; warm authenticated FCP/LCP improved **116 ms -> 104 ms**; 0 long tasks; 0px horizontal overflow (320px..1920px and 200% zoom).
  - Split JS hotspots from 17 to **22 ordered single-owner modules** (`0 foreign writes`, `0 foreign identifiers`), 49 Fluent SVG icons preserved, 9 locales at 914 keys (100% parity), **0 emojis** across 63 audited files.
- **Browser Engines**: Real Chromium, Firefox, and WebKit Linux executed and passed in CI `ci-web-ui-k19-48-gates`; R08 strict 12/12 visual scenes PASS (min protected ratio 25.34% >= 15%, max outside diff 0.2954% <= 0.5%).

## 5. Certified Deliverables (`target/release-evidence/k22-r4/`)

| Artifact | SHA-256 | Verification |
|---|---|---|
| `michi-micro-server-k22-r4-staging.tar` (215M, linux/amd64) | `fff9a1bfbc2506044a747d14bc681c03def64caad5bc8a183b92fc119eb2d34d` | Built from `84a45b44610085e4fde72c9d0e99c2079051ae9f`; `docker load`, `docker inspect`, strict-TLS smoke (`docker_smoke_r4.json`) and bilateral HTTPS lab (`lab_bilateral_r4.json`) PASS |
| `k22_r4_cumulative.patch` (4.0M) | `a0e9e44a5a23354cad5e1c0f3edbe71dd6a75897da289fbdff6f7e27dd1d0825` | `git apply --check` + `write-tree` matches exact `c7c7e8a6cd4a1de6f32f66f71ad69cc7ad63c671` |
| `k22_r4_webui.patch` (2.6M) | `ca23b9c4a2500cf972dd0648a9e797c31294fc8330cc2e3ceba520fd45c1d2b5` | Separated WebUI track (`b55573f..84a45b4`) |
| `k22_r4_backend_interop_msh.patch` (688K) | `11de1005758e319660021576b5f20b57d85cd3356540025117470dfd1d1a522d` | Separated Backend/Interop/MSH track |
| `k22_r4_certification.patch` (755K) | `232b82e280bbb19344d67d0ce0d521384180f456dcfa70792e74b1355e36cc4a` | Separated Certification & CI track |
| `michi_link_r4_proposal.patch` (2.0K) | `7a5534ae3d09ab3ed1334537e0b17219f762f1b7ae17c50f49c6b5e9e5496bfa` | Validated proposal; `michi-link` pin frozen at `c21692c8` |
| `docker_smoke_r4.json` | `b8d74412bc8f4359bea871339888723978dc13411fad0aaa41871799c8c2577b` | Strict TLS `--cacert`, 0 `-k`, `/test_pcm` 404, 304 ETag, 202->200 retry, schema 60 |
| `lab_bilateral_r4.json` | `965eb3dffae5483d941739574c68ce024974c07d5e25c9c3b3e4db6408147456` | Strict CA + SPKI pin, Mobile `ae66a4f8` DTOs, default-deny 403, `cur2_*`, revoke 401 |
| `catalog_scale_100k_r4.json` | `b7e4dfc7b88479c18b28f13d2004e8032815ea1b7d055fef184d7774db040d41` | 100k tracks / 5k albums deep-tail p95 = 1.281 ms |
| `webui_journeys_r4.json` | `e144f7c112150db0961ae4e3edcd97e8debb00716c440bb28543eb82a638038d` | 15/15 `U01..U15` PASS |
| `R4_CERTIFICATION_MANIFEST.json` | Head-bound to `84a45b44610085e4fde72c9d0e99c2079051ae9f` | Verified under `python3` and `python3 -O` (`--check-head-bindings`) |

## 6. External Blockers Preserved Honestly (Unchanged)

- `H20_PHYSICAL = NO-GO` (no physical ZimaOS deployment or phone run performed).
- `READY_FOR_PRODUCTION = false`.
- `SB01 = SIGNOFF_PENDING` (`vendor/michi-link` untouched at `c21692c8a47e6d141df8d3a26fed619a1cc531ff`).
- `MS_PH10 = ROOT_CAUSE_PENDING` (pending physical device capture).
- `MOBILE_MSH = BLOCKED_CLIENT` (Mobile `master` `ae66a4f8` inspected read-only; handoff delivered in `docs/k22-r4/K22_R4_MOBILE_HANDOFF.md`).
- `NATIVE_SAFARI = NOT_RUN_EXTERNAL_PLATFORM` (WebKit Linux executed in CI; macOS/iOS Safari requires Apple hardware).

## 7. Next Owner Actions

1. **OpenCode (`michi-music-mobile`)**: Execute the implementation and verification tasks in `docs/k22-r4/K22_R4_MOBILE_HANDOFF.md` against `master` (`ae66a4f8`) and re-run bilateral lab validation.
2. **Michi Link Governance**: Review and explicitly sign off `target/release-evidence/k22-r4/michi_link_r4_proposal.patch` (`SB01`) before any pin update.
3. **Physical Staging (`H20`)**: Follow `docs/k22-r4/K22_R4_OPERATOR_RUNBOOK.md` to load `michi-micro-server-k22-r4-staging.tar` in isolated staging and capture physical phone + ZimaOS evidence before any production promotion or release publication.
