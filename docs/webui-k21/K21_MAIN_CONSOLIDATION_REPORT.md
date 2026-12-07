# K21 Development Bunker — Main Consolidation Report (Phase M00–M06)

## Executive Summary

Phase M transformed `main` of `pitydah/michi-micro-server` into the canonical development bunker branch while preserving 100% of historical ancestry (`K19 -> K20 -> K20.1 -> K20.2`), auditing all 27 remote branches with 0 deletions and 0 force-pushes, reconciling all active non-merged contributions (`style/r1731-webui-branding-protection` and PR #11 `fix/transcoding-capability-truth`), and strictly respecting GitHub's branch protection ruleset (`GH006`: `required_status_checks: ["ci-rust", "ci-release-gate"]`, `enforce_admins: true`) with zero `--admin` bypasses.

## Verified Commit & Tree Progression

| Milestone | Commit SHA | Git Tree SHA | Remote CI Run | Result |
|---|---|---|---|---|
| Pre-merge `main` | `05f1835d93ebeb7bda481c3ea10604eb9c350f5f` | `a22e687831c6d59d95a6fc2bf15543ae0df82688` | Historical baseline | Preserved + private backup bundle (`c106d240...`) |
| M01/M02 PR #31 Merge (`MAIN_K202_MERGED_HEAD`) | `cb5919fd4d92d3fc76cd1708ef105d02c050fbd3` | `858f4b27403829eea5a5f385193590c62f8a6399` | `47707108669` (`push` on `main`) | **24/24 technical PASS**, 0 FAIL, 3 publish SKIPPED |
| M03 Branding Protection | `068de09dc0a82bc3972b1a69c0ff72235aae6f03` | — | Covered by `47718510744` | Square `.sidebar-logo-img` `1/1` + 40x40 collapsed logo test |
| M04 PR #11 Transcoding Truth | `b128ca7982b2b4f5b1532f557b3c1fe402410d8d` | — | Covered by `47718510744` | `effective_transcode_available()` + unit/API/interop tests; PR #11 closed as `integrated by b128ca79` |
| M05 K21 Certifier & R09 Guard | `d6f37077199fcffeb3a4eed3a1cd8518a9310f58` | `935d97089a6c73c6a1ab4d76feb6e2d81792ec97` | `47718510744` (PR #32 gate) | **24/24 technical PASS**, 0 FAIL, 3 publish SKIPPED |
| M06 `MAIN_CONSOLIDATED_HEAD` | `a8aab73c6a2ce99dc64b70ee0b947fe98fb0624a` | `935d97089a6c73c6a1ab4d76feb6e2d81792ec97` | `47731846821` (`push` on `main`) | Exact tree parity with `d6f37077`, `K21_MAIN_CONSOLIDATION.patch` exact tree verified (`12dc4337...`) |

## Branch Protection Transparency (`GH006`)

Direct `git push origin main` returned `GH006: Protected branch update failed for refs/heads/main (- 2 of 2 required status checks are expected)` because `main` enforces `required_status_checks: ["ci-rust", "ci-release-gate"]` with `enforce_admins: true`. Rather than modifying protection rules or bypassing checks, consolidation commits authored on `main` were gated through standard PR #32 (`k21/m05-main-consolidation-gate`) until all 24/24 technical checks passed, then merged cleanly into `origin/main` without `--admin` and without deleting any branch.

## Release Safety Verification

- `publish-zima.yml` remained `disabled_manually` (0 runs triggered).
- `release-ghcr`, `ci-ghcr-public-release`, and `release-github` were all `skipped`.
- Zero `v*` tags or GitHub Releases created.
