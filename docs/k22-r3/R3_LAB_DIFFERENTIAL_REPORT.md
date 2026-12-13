# K22-R3 Differential Lab Report (Mobile - Micro Server - Michi Link)

## 1. Exact Repository Provenance (Read-Only External Repos Verified Clean)

| Repository | Path | Branch / Ref | Commit SHA | Write Policy |
|---|---|---|---|---|
| Michi Micro Server (candidate) | `/home/cristian/michi-micro-server` | `k22-r3/main-integration-gate` | `97432be4ecbe7d7655fef34daa16aee719a14035` (tree `a207893579ae2942ea1aebb6ccf407d6f1962018`) | Primary write target |
| Michi Micro Server (baseline) | `/home/cristian/michi-micro-server` | `main` (pre-R3) | `b55573fdd3d596bc917a9433cdda5f85d291c6af` (tree `31fca5c125dd082d7685a4ec32ca2a13e59e277e`) | Baseline |
| Michi Music Mobile | `/home/cristian/michi-music-mobile` | `master` (`fix/r1732-physical-pairing-recovery` at `953c178c`, functional `2e6cce12`) | `8f526bc211e692d5bb6cba2f65f9fc2950d53f11` | Strictly READ-ONLY (`git status` clean) |
| Michi Link | `/home/cristian/michi-link` (`vendor/michi-link`) | `main` (`v1+r1.7.2+ml006-locked`) | `c21692c8a47e6d141df8d3a26fed619a1cc531ff` | Strictly READ-ONLY (`git status` clean; pin frozen) |
| Michi Music Stream | `/home/cristian/michi-music-stream` (`vendor/michi-music-stream`) | submodule pin | `c7b80f588369cb02179ebbc987944ff40eb9248b` | Strictly READ-ONLY |

## 2. Executed Mobile Contract and Live HTTPS Lab Matrix

### 2.1 Mobile Read-Only Unit and Contract Suites (`master 8f526bc2`)

| Suite | Module | Executed | Passed | Failed | Skipped | Log Artifact |
|---|---|---:|---:|---:|---:|---|
| `ServerPinCapabilityPolicyTest` | `:app` | 7 | 7 | 0 | 0 | `target/release-evidence/k22-r3/mobile_unit_tests.log` |
| `PairingDiagnosticsTest` | `:app` | 8 | 8 | 0 | 0 | `target/release-evidence/k22-r3/mobile_unit_tests.log` |
| `AirCatEligibilityPolicyTest` | `:app` | 14 | 14 | 0 | 0 | `target/release-evidence/k22-r3/mobile_unit_tests.log` |
| `AirCatSecurityTokenBindingTest` | `:app` | 6 | 6 | 0 | 0 | `target/release-evidence/k22-r3/mobile_unit_tests.log` |
| `:michi-link-client:testDebugUnitTest` | `:michi-link-client` | 312 | 312 | 0 | 2 (opt-in external `M71LabMicroTest`, `Michi06LabTlsTest`) | `target/release-evidence/k22-r3/mobile_link_client_tests.log` |

### 2.2 Live Isolated HTTPS Lab: Real Mobile Gradle Tests Against Staged AMD64 Docker Container (`michi-micro-server:k22-r3-staging`, commit `97432be4`)

Transport: Real `tokio_rustls` HTTPS on `https://127.0.0.1:19943`, synthetic OpenSSL Root CA + leaf cert (`SAN=IP:127.0.0.1,DNS:localhost`), strict OkHttp `CertificatePinner` SPKI pin (`sha256/...`), ZERO `-k` or trust bypasses, `/music:ro` + persistent `/cache:rw`.
Raw log: `target/release-evidence/k22-r3/docker_smoke_strict_tls.log`

| Live Lab Suite | Scenario Verified Against Live K22-R3 Container | Executed | Passed | Failed | Skipped | Result |
|---|---|---:|---:|---:|---:|---|
| `org.michimusic.mobile.sync.R1732PinLabTest` | Ed25519 challenge `pair/start` -> admin HTTPS reads real PIN -> wrong PIN rejected (`PAIRING_PIN_MISMATCH`) -> correct PIN confirms once -> replay rejected | 1 | 1 | 0 | 0 | `PASS` |
| `org.michimusic.mobile.devices.home.R1732HomeMembershipLabTest` | (1) Approved Home membership -> verified offline membership -> Home auth -> protected `GET /api/v1/playback/state` read; (2) Administrative rejection is terminal and yields no membership | 2 | 2 | 0 | 0 | `PASS` |

### 2.3 Real Wire Defect Caught and Resolved by Live Lab (`R3-NEW-05`)

- **First run against `cb5b2348`**: `R1732HomeMembershipLabTest > approved membership becomes a verified Home session and authorizes a protected read` **FAILED** with `io.ktor.serialization.JsonConvertException: Expected string literal but 'null' literal was found at path: $.queue_id`.
- **Root cause**: K22-R2 `MSH05` made `GET /api/v1/playback/state` strictly read-only (`get_active_queue_readonly` returning `Option<Uuid>::None` on a fresh server with no queue), which serialized `"queue_id": null`. Frozen Mobile `PlaybackStateDto` declares `@SerialName("queue_id") val queueId: String = ""` without `coerceInputValues = true`.
- **Fix verified in `97432be4`**: `crates/michi-api/src/routes/v1/playback.rs` now serializes `"queue_id": active_queue_id.map(|id| id.to_string()).unwrap_or_default()` (strictly read-only, emits `""` string when no queue exists), covered by regression test in `crates/michi-api/tests/k22_r3_adversarial_tests.rs`, rebuilt into `michi-micro-server:k22-r3-staging`, and re-verified **3/3 PASS (0 failures, 0 skipped)** in the live Mobile Gradle HTTPS lab.

## 3. Michi Link Unpublished Proposal Validation

- Generated in an isolated detached worktree from `c21692c8a47e6d141df8d3a26fed619a1cc531ff` (removed after export; `/home/cristian/michi-link` untouched).
- Validated with Michi Link's own `scripts/contract-policy.py`: **PASS (196 files scanned, 0 violations)**.
- Exported patch: `target/release-evidence/k22-r3/michi_link_r3_proposal.patch` (`SHA-256: 3d22e93a4ad3a0b9c34b39a7a2cd1483eea8b76224563ac57537379e54a89499`).
- Sign-off status: **`SB01 = SIGNOFF_PENDING`** (`vendor/michi-link` pin unchanged).

## 4. Explicit External Boundaries (Zero Extrapolation)

- **`H20_PHYSICAL = NO-GO`**: Isolated HTTPS lab does NOT substitute for physical ZimaOS + physical Android device testing (see `docs/k22-r3/K22_R3_OPERATOR_RUNBOOK.md`).
- **`MS_PH10 = ROOT_CAUSE_PENDING`**: Physical D002 first-divergence capture on operator hardware remains pending; no attribution without physical request/response capture.
- **`MOBILE_MSH = BLOCKED_CLIENT`**: Mobile `8f526bc2` has not yet adopted `/api/v1/access/me`, cursor-paginated `/api/v1/tracks`, `alb_v2_*`, CAS playlists, AirCat Push resumable chunks, or decoupled multi-server `RemoteViewModel` (V20-V22). See `docs/k22-r3/K22_R3_MOBILE_HANDOFF.md`.
- **`READY_FOR_PRODUCTION = false`**: Final verdict is `PARTIAL_WITH_EXTERNAL_BLOCKERS`.
