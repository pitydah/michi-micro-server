# Michi Micro Server R1.7.3.2 — Canonical Main Docker Delivery

- **Status:** `MAIN_INTEGRATED_CI_PASS` · `FROZEN_MAIN_CANDIDATE` · `PUBLICATION_WORKFLOW_DISABLED_PENDING_OPERATOR_AUTHORIZATION`
- **Build Branch / Commit (`main`):** `3511ecbdececd58ef68d1035aa75838cf807d1dd` (PR #26 merge commit; parents `9f198504303df27aef8024c6bf2c494168db3694` + `d7f7c54432ad5f90d01de64cd48bcd016597d64a`; tree diff vs `refactor/killcritic-interop-r1`: `0` lines)
- **Main CI Certification:** Run [`47003289233`](https://github.com/pitydah/michi-micro-server/actions/runs/47003289233) — **23/23 technical jobs PASS**, `0` failed, `3` publish jobs skipped (`release-ghcr`, `ci-ghcr-public-release`, `release-github`)
- **Contract Pin:** `vendor/michi-link @ c21692c8a47e6d141df8d3a26fed619a1cc531ff` (`v1+r1.7.2+ml006-locked`)
- **Package Version:** `1.0.0-rc.4`
- **External Publication:** `published_to_ghcr: false` · `published_repo_digest: null` · `.github/workflows/publish-zima.yml` (`id: 340784730`) verified `disabled_manually` · GHCR `r3.1-zima` digest unchanged at `sha256:c23541f093cb829b9a4e1f33aafcc000e23f083499d88d889f6eac1779931386`.

---

## 1. Definitive Main Artifact (`3511ecbdec`)

Built locally on `linux/amd64` from clean checkout `3511ecbdececd58ef68d1035aa75838cf807d1dd` via:

```bash
bash scripts/build_r17_release_image.sh \
  --series r1.7.3.2 \
  --export-tar \
  --expected-sha 3511ecbdececd58ef68d1035aa75838cf807d1dd
```

| Field | Value |
|---|---|
| **Git SHA (`main`)** | `3511ecbdececd58ef68d1035aa75838cf807d1dd` |
| **Image Tag** | `michi-micro-server:r1.7.3.2-3511ecbdec` |
| **Architecture / OS** | `linux/amd64` |
| **Canonical Provenance** | `true` (`dirty_reasons: []`, `source_provenance_canonical_only`) |
| **Docker Image ID / OCI Index Digest** | `sha256:4e94e8ae283196d1f91723fa8159ea943b3b4c48cdd4dad9fbd0c9cba183efc3` |
| **OCI Config Digest** | `sha256:3d5c6b59fdc5a821da6a2aacc16d0d6892cd1d8efce1dd123d653f5f6307d465` |
| **Image Size (unpacked)** | `838849344` bytes |
| **OCI Tarball Path** | `target/release-evidence/michi-micro-server-r1.7.3.2-3511ecbdec-amd64.tar` |
| **OCI Tarball Size** | `224925696` bytes |
| **OCI Tarball SHA-256** | `8ad03bf5ef41d528f9736dd663736ec9577609d5c725d9bfcaf55e2b0fd85671` |
| **Companion Checksum File** | `target/release-evidence/michi-micro-server-r1.7.3.2-3511ecbdec-amd64.tar.sha256` |
| **Manifest File** | `target/release-evidence/r1732-image-manifest.json` |
| **Base Builder / Runtime** | `rust:1.96.0-bookworm` → `debian:bookworm-slim` |
| **Built At (UTC)** | `2026-12-03T02:05:28Z` |

### Verified OCI Labels (`docker image inspect`)
- `org.michi.canonical = "true"`
- `org.michi.release_stage = "r1.7.3.2-canonical"`
- `org.michi.link.contract_pin = "c21692c8a47e6d141df8d3a26fed619a1cc531ff"`
- `org.michi.link.contract_version = "v1+r1.7.2+ml006-locked"`
- `org.opencontainers.image.revision = "3511ecbdececd58ef68d1035aa75838cf807d1dd"`
- `org.opencontainers.image.version = "1.0.0-rc.4"`

---

## 2. Artifact Lineage (All Prior Artifacts Preserved Untouched)

| Artifact Role | Git SHA | Image Tag | Tarball SHA-256 | Preserved Manifest |
|---|---|---|---|---|
| **Definitive `main` Candidate** | `3511ecbdececd58ef68d1035aa75838cf807d1dd` | `michi-micro-server:r1.7.3.2-3511ecbdec` | `8ad03bf5ef41d528f9736dd663736ec9577609d5c725d9bfcaf55e2b0fd85671` | `r1732-image-manifest.json` |
| Integrated `refactor/killcritic-interop-r1` | `d7f7c54432ad5f90d01de64cd48bcd016597d64a` | `michi-micro-server:r1.7.3.2-d7f7c54432` | `93356a0ddf24f1d9c14c870febecd859b544cd04b63e1a168f52f7f9a69a60eb` | `r1732-image-manifest-d7f7c54432.json` |
| Historical Functional Freeze | `d8b9aaafa64b78b347ea49a86d1515c9db75d760` | `michi-micro-server:r1.7.3.2-d8b9aaafa6` | `0e2cdc674e7f3bf28f70ef9363443fd4f8f7fe8ed44f75630cbe00c3f6d10754` | `r1732-image-manifest-d8b9aaafa6.json` |

---

## 3. Runtime Certification Summary (Server & Contract Scope)

- **Freeze Guard v2.1 (`scripts/r1732_opencode_lab_harness.py --mode verify`):** **PASSED 100%** (instance `r1732-lab-20261203T020736Z-24babe66`, `commit=3511ecbdececd58ef68d1035aa75838cf807d1dd`).
- **Live HTTP/WebUI Check:** `GET /api/v1/server/info` returns `"commit": "3511ecbdececd58ef68d1035aa75838cf807d1dd"` and `"version": "1.0.0-rc.4"`; `/static/styles.css?v=1.0.0-rc.4-83ee5e083284` (`50626` bytes) confirms `FUNCTIONAL_PAIRING_CSS=PRESENT` and `VISUAL_ONLY_CSS=ABSENT`.
- **Scope Boundary:** This certifies Micro Server and its contract. Cross-certification against Michi Music Mobile (`043a5178` / APK 868) awaits OpenCode execution, and physical ZimaOS (`192.168.31.69`) deployment remains `PHYSICAL_VALIDATION_NOT_RUN`.
