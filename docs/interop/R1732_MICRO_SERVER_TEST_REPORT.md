# Michi Micro Server R1.7.3.2 — Final Main Integration Test & Certification Report

- **Frozen Canonical Build SHA (`main`):** `3511ecbdececd58ef68d1035aa75838cf807d1dd`
- **PR #27 Merge SHA (`refactor/killcritic-interop-r1`):** `d7f7c54432ad5f90d01de64cd48bcd016597d64a` (`fix/r173-pairing-recovery` clean HEAD `a9df2bf6b5e8119feb89dd38dd24e89d155cf4e6`)
- **Historical Functional Freeze Preserved:** `d8b9aaafa64b78b347ea49a86d1515c9db75d760`
- **Visual WebUI Branch Preserved (Excluded from `main`):** `style/r1731-webui-branding-protection` (`4bcdd6ab1afb2f8d64ad9ef8189713415d0afbaa`)

---

## 1. GitHub Actions CI Evidence Ledger

| Stage | Branch / PR | Exact SHA | CI Run | Technical Jobs | Publish Jobs |
|---|---|---|---|---|---|
| Historical Freeze | `fix/r173-pairing-recovery` | `d8b9aaafa64b78b347ea49a86d1515c9db75d760` | [`46766172279`](https://github.com/pitydah/michi-micro-server/actions/runs/46766172279) | **23/23 PASS** | 3 skipped |
| Post-Visual Separation | `fix/r173-pairing-recovery` (PR #27) | `a9df2bf6b5e8119feb89dd38dd24e89d155cf4e6` | [`46962840787`](https://github.com/pitydah/michi-micro-server/actions/runs/46962840787) | **23/23 PASS** | 3 skipped |
| Integrated Interop Branch | `refactor/killcritic-interop-r1` (PR #26) | `d7f7c54432ad5f90d01de64cd48bcd016597d64a` | [`46986419056`](https://github.com/pitydah/michi-micro-server/actions/runs/46986419056) | **23/23 PASS** | 3 skipped |
| **Definitive `main` Merge** | **`main` (`push`)** | **`3511ecbdececd58ef68d1035aa75838cf807d1dd`** | [`47003289233`](https://github.com/pitydah/michi-micro-server/actions/runs/47003289233) | **23/23 PASS** | **3 skipped** |

---

## 2. Freeze Guard v2.1 Verification on `michi-micro-server:r1.7.3.2-3511ecbdec`

Executed in isolated laboratory ports (`29390/29743/29744/29745/29689/29680/29681`), instance `r1732-lab-20261203T020736Z-24babe66`:

- **Server Identity & Startup:** `commit=3511ecbdececd58ef68d1035aa75838cf807d1dd`, `version=1.0.0-rc.4`, SQLite initialized, TLS + SPKI strict validation PASS.
- **Pairing & Auth:** PIN Ed25519, Legacy QR, Home QR, Enrollment, Approval, Membership, Auth, Atomic Revocation — **PASS**.
- **Fase D (AirCat Adversarial):** Channel-isolated TCP drop (SSE unaffected), Range 206 exact resume, mid-stream revoke abort (`3145728 B < 3402074 B`) + resume refusal, revoked handoff (`401`), TOCTOU `409` + restore — **PASS**.
- **Fase E (Control + 8-Case Handoff Matrix):** `409 OUTPUT_REQUIRED`, unpaired (`400`), offline (`500 OUTPUT_UNAVAILABLE`), accepted, latency (`350ms`), dual-output switch (`standard <-> hifi`), `/lab/reset` recovery, play/seek/pause/resume/next/volume/queue/stop + SSE events — **PASS**.
- **Fase F (SSE & Restart Recovery):** Isolated SSE TCP drop + reconnect, Home R15-09 auth rotation, live revoke, `docker restart` (`boot 0dbda51f -> f942a8d0`, identity + catalog + revocations preserved, post-restart SSE events delivered) — **PASS**.
- **Live WebUI Check:** `/static/styles.css?v=1.0.0-rc.4-83ee5e083284` (`50626` bytes): `FUNCTIONAL_PAIRING_CSS=PRESENT`, `VISUAL_ONLY_CSS=ABSENT`.
- **Verdict:** **`ALL LABS (r1.7.3.2-freeze-guard-v2.1) PASSED 100%`** (Server & Contract Scope).

---

## 3. Historical Blocker & Non-Publication Audit

- Previously active blocker `BLOCKED_AUTOMATIC_PUBLICATION` was resolved per explicit operator authorization by disabling `.github/workflows/publish-zima.yml` (`id: 340784730`, state `disabled_manually`) prior to merging PR #26.
- Post-`main` CI audit confirmed: `publish-zima.yml` remains `disabled_manually`, `0` new publish runs, `0` new GitHub releases, and GHCR `r3.1-zima` manifest index digest unchanged (`sha256:c23541f093cb829b9a4e1f33aafcc000e23f083499d88d889f6eac1779931386`).
