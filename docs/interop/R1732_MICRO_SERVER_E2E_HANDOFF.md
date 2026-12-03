# Michi Micro Server R1.7.3.2 — Definitive E2E Handoff for OpenCode (`main @ 3511ecbdec`)

- **Server Status:** `MAIN_INTEGRATED_CI_PASS` · `FROZEN_MAIN_CANDIDATE` · `READY_FOR_MOBILE_CERTIFICATION`
- **Publication Status:** `PUBLICATION_WORKFLOW_DISABLED_PENDING_OPERATOR_AUTHORIZATION`
- **Physical Status:** `PHYSICAL_VALIDATION_NOT_RUN`
- **Unblocks Mobile State:** `BLOCKED_WAITING_SERVER_FREEZE`
- **Canonical Build SHA (`main`):** `3511ecbdececd58ef68d1035aa75838cf807d1dd` (PR #26 MERGED; PR #27 MERGED `d7f7c54432ad5f90d01de64cd48bcd016597d64a`)
- **Main CI Run:** [`47003289233`](https://github.com/pitydah/michi-micro-server/actions/runs/47003289233) (**23/23 PASS**, `0` fail, `3` publish skipped)
- **Definitive Docker Image:** `michi-micro-server:r1.7.3.2-3511ecbdec` (`linux/amd64`, tarball SHA-256 `8ad03bf5ef41d528f9736dd663736ec9577609d5c725d9bfcaf55e2b0fd85671`)
- **Freeze Guard v2.1 Harness:** `scripts/r1732_opencode_lab_harness.py` (commit `d32df39b9f76c52182ea1cd6e442989f5cff59bb`, file SHA-256 `1d608f41687fa36a549b5d3a0b09b6aff937f48b681e38eae71adc39c3f1bffc`)
- **Mobile Baseline (Read-Only):** `pitydah/michi-music-mobile @ 043a5178f58c4cd8db5724ccfbc8cb1fed979302` (PR #33 merge `16f2d63b7a48b1b1d8d5d92e51560c3160439f8a`, CI `46989433109` 9/9 PASS, APK `versionCode 868`)
- **Michi Link Contract (Read-Only):** `c21692c8a47e6d141df8d3a26fed619a1cc531ff` (`v1+r1.7.2+ml006-locked`)

---

## 1. Exact OpenCode Lab Commands (Freeze Guard v2.1)

```bash
cd /home/cristian/michi-micro-server

# 1. Server-only full Freeze Guard v2.1 self-verification
python3 scripts/r1732_opencode_lab_harness.py \
  --mode verify \
  --image michi-micro-server:r1.7.3.2-3511ecbdec

# 2. Launch interactive isolated lab for Mobile adversarial cross-certification
python3 scripts/r1732_opencode_lab_harness.py \
  --mode serve \
  --image michi-micro-server:r1.7.3.2-3511ecbdec \
  --env-out /tmp/michi-r1732-main-lab.json
```

> **Port Isolation Note:** If an older lab instance occupies the default ports (`19390/19743/19744/19745/19689/19680/19681`), either stop that instance via its recorded `stop_command` or pass custom `--http-port`, `--https-port`, `--proxy-port`, `--sse-proxy-port`, `--control-port`, `--receiver-sim-port`, and `--receiver-sim-hifi-port` flags. Never kill unrelated containers.

## 2. TLS & Lab Control Verification Rules

1. Use strictly the `ca_cert_path` and `tls_spki_sha256` emitted into `/tmp/michi-r1732-main-lab.json` (mode `0600`, ephemeral per-instance CA — never for physical ZimaOS; never `curl -k`).
2. Control adversarial fault injection exclusively via the loopback Lab Control API (`GET /lab/status`, `POST /lab/tcp/drop`, `POST /lab/tcp/throttle`, `POST /lab/fixture/corrupt-flac`, `POST /lab/fixture/restore`, `POST /lab/receiver/fault`, `POST /lab/reset`, `POST /lab/server/restart`).
3. Confirm `GET /api/v1/server/info` returns `"commit": "3511ecbdececd58ef68d1035aa75838cf807d1dd"` before executing Mobile scenarios.

## 3. Certification Honesty Boundary

- **Server + Contract (`3511ecbdec`):** Certified via CI `47003289233` (23/23 PASS) and Freeze Guard v2.1 (`PASSED 100%`, instance `r1732-lab-20261203T020736Z-24babe66`).
- **Mobile Cross-Certification (`043a5178` / APK 868 vs `3511ecbdec`):** `AWAITING_OPENCODE_EXECUTION`.
- **Physical ZimaOS (`192.168.31.69`) + Physical Android LAN:** `PHYSICAL_VALIDATION_NOT_RUN`.
