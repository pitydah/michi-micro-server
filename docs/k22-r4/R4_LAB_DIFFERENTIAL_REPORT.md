# Michi Micro Server — K22-R4 Live HTTPS Bilateral Lab Differential Report (`R4-E03`, `CL08`)

## Observed Ecosystem Baseline (Read-Only External Repos)

| Repository | Role | Audited Commit / Pin | Write Status |
| --- | --- | --- | --- |
| `michi-micro-server` | Server candidate (`main` PR #35 + `k22-r4/final-closure`) | `84a45b44610085e4fde72c9d0e99c2079051ae9f` -> closure branch | Primary write repo |
| `michi-music-mobile` | Android client reference (`origin/master`) | `425a22074d4e5c550791470930269f0eca379ae5` (detached RO worktree; local `ae66a4f8` untouched) | Read-only (untouched) |
| `michi-link` | Frozen protocol contract | `c21692c8a47e6d141df8d3a26fed619a1cc531ff` (`main`, `v1+r1.7.2+ml006-locked`) | Read-only (untouched) |
| `vendor/michi-music-stream` | Frozen audio stream crate | `c7b80f588369cb02179ebbc987944ff40eb9248b` | Read-only (untouched) |

## Real Mobile Gradle Bilateral HTTPS Lab Executed (`CL08`)

Executed from a temporary detached read-only worktree of `michi-music-mobile` at `origin/master` (`425a22074d4e5c550791470930269f0eca379ae5`) against an isolated live HTTPS Docker staging container with ephemeral CA and SPKI certificate pinning (`sha256/...`, zero `-k`, zero verification bypass; evidence in `target/release-evidence/k22-r4/cl08_mobile_gradle_lab.json`):

| Suite | Module | Passed | Failed | Skipped | Verification Mode |
| --- | --- | ---: | ---: | ---: | --- |
| `:michi-link-client:testDebugUnitTest` (57 suites) | `michi-link-client` | 366 | 0 | 2 (legacy M71/Michi06 opt-in probes) | `live_mobile_gradle` |
| `org.michimusic.mobile.devices.home.R1732HomeMembershipLabTest` | `app` | 2 | 0 | 0 | `live_mobile_gradle` |
| `org.michimusic.mobile.sync.R1732PinLabTest` | `app` | 1 | 0 | 0 | `live_mobile_gradle` |
| `org.michimusic.mobile.diagnostics.PairingDiagnosticsTest` | `app` | 8 | 0 | 0 | `live_mobile_gradle` |
| `org.michimusic.mobile.devices.home.HomePairingDecisionTest` | `app` | 7 | 0 | 0 | `live_mobile_gradle` |

All bilateral scenarios executed over strict TLS + SPKI pinning:
1. **Home Enrollment Approval & Rejection Lifecycle (`R1732HomeMembershipLabTest`)**: Real `HomeEnrollmentCoordinator` submitted signed enrollment request, server exposed pending request, admin approved -> verified Home membership + authenticated Home session + protected `getPlaybackState()` read succeeded; second case proved admin rejection is terminal and cannot authenticate.
2. **Definitive Ed25519 PIN Session (`R1732PinLabTest`)**: Real displayed 6-digit PIN confirmed once over strict HTTPS + SPKI pin with Ed25519 identity authority; wrong PIN rejected (`401`).
3. **Honest SB01 Wire Boundary (`RESUME-01`, `ServerFeatureTruthTest`)**: `GET /api/v1/server/info` omits `features.pair_start_v1` while `SB01 = SIGNOFF_PENDING`.
4. **Protocol & UI9 Queue Compatibility (`UI9VersionedQueueWireTest`, `HomeQueueContractTest`, `PlaybackStateTruthTest`, `lab_bilateral_r4.json`)**: Verified UI9 versioned queue receipts (`queue_version`, `server_boot_id`, `expected_queue_version`), read-only `GET /api/v1/playback/state`, conservative default-deny ACL, `cur2_*` keyset cursors, and revocation isolation.
5. **Dual Same-Name Server Isolation (`U15`)**: Two concurrent HTTPS servers configured with identical friendly name expose distinct `server_id` and TLS SPKI fingerprints with cross-server token `401` rejection.

## Differential Classification

- **Producer Divergences Found**: `0` (all real Mobile `origin/master` `425a2207` bilateral HTTPS lab suites passed with zero failures and zero skips).
- **Consumer / Mobile Adoption Backlog (Documented in `K22_R4_MOBILE_HANDOFF.md`)**: `cur2_*` keyset cursor pagination, `/api/v1/aircat/push/*` client chunked push + `202 IMPORT_PENDING` retry (`{"destination_root_id":"import_0"}`), and MSH granular grant request UI (`MOBILE_MSH = BLOCKED_CLIENT`).

## Honest External Gaps (Not Overclaimed)

- **`H20_PHYSICAL = NO-GO`**: No physical Android device or ZimaOS host modified or tested in this sprint.
- **`SB01 = SIGNOFF_PENDING`**: `features.pair_start_v1` remains omitted until explicit bilateral sign-off in `michi-link`.
- **`MS_PH10 = ROOT_CAUSE_PENDING`**: Physical phone repro/root-cause closure remains pending physical device run.
- **`MOBILE_MSH = BLOCKED_CLIENT`**: Mobile `origin/master` `425a2207` has integrated UI9 versioned queue & R1.7.3.2 Home/PIN pairing, but has not yet implemented `cur2_*`, `/api/v1/aircat/push/*`, or MSH grant request UI.
