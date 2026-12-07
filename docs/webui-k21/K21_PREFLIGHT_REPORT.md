# K21 Development Bunker — Preflight & Phase M Consolidation Report

## 1. Canonical Baseline & Safety Controls (M00–M02)

| Element | Verified Value |
|---|---|
| Repository | `pitydah/michi-micro-server` |
| Canonical branch | `main` (development bunker mode authorized) |
| Pre-merge `main` HEAD | `05f1835d93ebeb7bda481c3ea10604eb9c350f5f` |
| Pre-merge `main` tree | `a22e687831c6d59d95a6fc2bf15543ae0df82688` |
| Private Git backup bundle | `/home/cristian/.local/backups/michi-micro-server-pre-k21-20261206T215653Z.bundle` |
| Backup bundle SHA-256 | `c106d240fdf1f9b01d54a5f2b9319ea23065334c26aee0bb7293a3a2d1759548` |
| PR #31 merged HEAD (`MAIN_K202_MERGED_HEAD`) | `cb5919fd4d92d3fc76cd1708ef105d02c050fbd3` |
| `MAIN_K202_MERGED_TREE` | `858f4b27403829eea5a5f385193590c62f8a6399` (`git diff 3ae87ea4 origin/main` = empty) |
| M02 `main` CI Run | `47707108669` — 24/24 technical PASS, 0 FAIL, 3 publish jobs SKIPPED |
| `publish-zima.yml` workflow state | `disabled_manually` (0 runs triggered) |
| Submodule `vendor/michi-link` | `c21692c8a47e6d141df8d3a26fed619a1cc531ff` (untouched) |
| Submodule `vendor/michi-music-stream` | `c7b80f588369cb02179ebbc987944ff40eb9248b` (untouched) |

## 2. Historical Ancestry Preserved on `main`

- K19 (`5f854b06f9e1dda82e9dd18db977f70859edc1c9`): verified ancestor of `main` (PR #29 auto-merged).
- K20 (`47eec818473aea0eea80449af7c12be987b5a848`): verified ancestor of `main`.
- K20.1 (`9e9ca6a15579634e9a01871d080a6f9d7e6d3fd6`): verified ancestor of `main` (PR #30 auto-merged).
- K20.2 A (`09157241c127722ac0603e6a655b08e5fdde2f1d`): verified ancestor of `main`.
- K20.2 C (`3ae87ea40e0be2e153d6481e75c66679b0da9367`): verified ancestor of `main` (PR #31 merged).

## 3. Active Branch & PR Reconciliation (M03–M04)

- **27 remote branches audited** in `K21_BRANCH_CONSOLIDATION_LEDGER.json` (0 branches deleted, 0 force-pushes).
- **`origin/fix/ms-ph10-pairing-root-cause` (`e81e7374`)**: proven `PATCH_EQUIVALENT_ALREADY_INTEGRATED` against `f74f3179` already on `main` via identical `git patch-id --stable` (`51d33a933579b7537ca3bf2a6bcbfe574208b3fd`).
- **`origin/style/r1731-webui-branding-protection` (`4bcdd6ab`)**: reconciled semantically on `main` in commit `068de09dc0a82bc3972b1a69c0ff72235aae6f03` (square `.sidebar-logo-img` `aspect-ratio: 1 / 1; object-fit: contain;` + collapsed-sidebar 40x40 branding test without reverting K20.2 full-bleed hero-cat).
- **PR #11 (`origin/fix/transcoding-capability-truth` @ `285f002d`)**: real runtime truth defect confirmed in `crates/michi-api/src/server_caps.rs` (`ResourceProfile::Eco` with `max_transcodes() == 0` and `AudioFormatPolicy::DirectPlay` still reported `transcoding: true`). Reconciled on `main` in commit `b128ca7982b2b4f5b1532f557b3c1fe402410d8d` (`effective_transcode_available` + unit and API integration tests + `interop_r1_1_tests` 7/7 PASS + `clippy -D warnings` 0 warnings).
- **9 historical stabilization/rc2 branches** (`01-audit-contract`..`05-metadata`, `closure-patch-2`, `feat/v1-stabilization`, `fix/rc2-auth-settings-updates`): verified superseded by consolidated `main` history; preserved read-only without deletion.
