# K21 Development Bunker — Explicit Out-of-Scope & External Blockers

The following items are strictly out of scope or externally blocked during K21 and are NOT claimed as passed:

1. **Production Release / Public Publication (`READY_FOR_PRODUCTION = false`):**
   - No GHCR publication, no GitHub Release, no `v*` tag creation, no re-enabling of `publish-zima.yml`, no promotion of README to GA.
2. **Physical Hardware Acceptance (`H20 = NO-GO`, `MS-PH10 = ROOT_CAUSE_PENDING`):**
   - No automated SSH/Docker deployment to ZimaOS (`192.168.31.69`) and no automated ADB install to Android phone (`26dfb91d`).
   - Physical pairing closure requires operator execution of `docs/interop/k21/K21_H20_OPERATOR_CAPTURE_RUNBOOK.md`.
3. **External Contract Sign-Off (`SB-01 / features.pair_start_v1 = BLOCKED_CONTRACT`):**
   - `vendor/michi-link` (`c21692c8a47e6d141df8d3a26fed619a1cc531ff`) and `vendor/michi-music-stream` (`c7b80f588369cb02179ebbc987944ff40eb9248b`) were NOT mutated unilaterally.
   - `pitydah/michi-music-mobile` (`695791ee`) was inspected strictly read-only.
4. **Native macOS / iOS Safari (`NOT_RUN_EXTERNAL_PLATFORM`):**
   - Linux host and CI verify real Chromium, real Firefox, and real Playwright WebKit Linux (`mcr.microsoft.com/playwright/python@sha256:678457c4c323b981d8b4befc57b95366bb1bb6aa30057b1269f6b171e8d9975a`); native Apple Safari requires external Apple hardware.
5. **Human Visual Aesthetic Sign-Off:**
   - Automated R08 `>= 15%` pixel ROI diffs and BEFORE/AFTER/DIFF mosaics are generated for operator review, not a substitute for human aesthetic sign-off.
