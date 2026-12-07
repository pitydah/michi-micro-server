# K22 Lab Differential Interoperability Report (I08 / I10)

- Micro Server Repo: `/home/cristian/michi-micro-server` (`main`, K22-R2)
- Mobile Repo (read-only): `/home/cristian/michi-music-mobile` (`7f98a046e307a3262d526f0ba61d078006387fad`, APK 967 / `4257549c`, verified clean `git status`)
- Frozen Submodules: `vendor/michi-link` (`c21692c8a47e6d141df8d3a26fed619a1cc531ff`), `vendor/michi-music-stream` (`c7b80f588369cb02179ebbc987944ff40eb9248b`)

## 1. Fresh Executed Test Matrix (Lab-Verified)

### 1.1 Micro Server Rust Interop & MSH Integration Suites (53/53 PASS)

| Suite | Passed | Failed | Scope Verified |
| --- | ---: | ---: | --- |
| `home_trust_v2_tests` | 4 | 0 | Home Trust v2 roster, double-revocation idempotency, outbox targeting, fail-closed recovery |
| `interop_r1_6_discovery_cert_tests` | 5 | 0 | Multicast/mDNS TXT guards, queue read barrier, peer segregation, restart rediscovery |
| `interop_r1_7_2_lockdown_tests` | 3 | 0 | ML006 temporal ordering (12 scenarios), presence orthogonality, SSE revocation termination |
| `interop_r1_7_3_1_security_tests` | 12 | 0 | Real rustls HTTPS/WSS, linearizable cancel vs confirm races, replay/saturation, zero PIN leak |
| `interop_r1_7_3_2_convergence_tests` | 11 | 0 | CSWSH origin matrix, deterministic TOCTOU revocation, 120-iter auth stress, AirCat download Range/symlink |
| `interop_r1_7_3_pairing_recovery_tests` | 3 | 0 | MS01–MS17, MS21, MS23 full PIN & Home QR enrollment/approval/rejection/revocation lifecycle |
| `k22_interop_boundary_telemetry_tests` | 1 | 0 | K22 `I02`/`V42` rejection boundary telemetry + adversarial sentinel zero-secret-leakage proof |
| `msh_hub_server_tests` | 10 | 0 | K22 `MSH01`–`MSH10` (`V01`–`V43`): granular ACL, 2,500-track scale, albums, versioned playlists, read-only state, idempotency, scoped SSE, AirCat pull/push (`/music:ro`), sync isolation, hub summary, safe settings CAS |
| `pre_mobile_reference_client_e2e` | 1 | 0 | 19-phase reference client E2E |
| `true_cross_repo_certification_test` | 3 | 0 | Cross-repo simulator certification & fail-closed launcher checks |

### 1.2 Cross-Repo Parity & Correlator Python Suites (26/26 PASS)

| Suite | Passed | Failed | Scope Verified |
| --- | ---: | ---: | --- |
| `scripts/tests/test_k22_capability_parity.py` | 21 | 0 | 1:1 parity between WebUI `qhEvaluatePinCapability` and Mobile `ServerInfoDto` + `ServerPinCapabilityPolicy` across `tests/e2e/fixtures/k22_capability_matrix.json` |
| `scripts/tests/test_correlate_pairing_diagnostics.py` | 5 | 0 | Mobile `o_<12hex>` origin hash, clock offset/skew, concurrent `AMBIGUOUS` classification, lost responses, CLI JSON mode |

### 1.3 Mobile JVM Interop Unit Suites Executed Read-Only Against `7f98a046` (63/63 PASS)

Command executed read-only (`--no-daemon --offline`, zero edits to Mobile):
`./gradlew --no-daemon --offline :michi-link-client:testDebugUnitTest --tests "org.michimusic.link.ServerFeatureTruthTest" --tests "org.michimusic.link.LinkClientTest" :app:testFdroidDebugUnitTest --tests "org.michimusic.mobile.sync.ServerPinCapabilityPolicyTest" --tests "org.michimusic.mobile.diagnostics.PairingDiagnosticsTest"`

| Mobile Suite | Passed | Failed | Skipped |
| --- | ---: | ---: | ---: |
| `org.michimusic.link.ServerFeatureTruthTest` | 7 | 0 | 0 |
| `org.michimusic.link.LinkClientTest` | 44 | 0 | 0 |
| `org.michimusic.mobile.sync.ServerPinCapabilityPolicyTest` | 7 | 0 | 0 |
| `org.michimusic.mobile.diagnostics.PairingDiagnosticsTest` | 5 | 0 | 0 |

## 2. Explicit Scope & Non-Lab Boundaries

- **Lab Convergence:** PASS (53 Rust + 26 Python + 63 Mobile JVM = 142/142 lab tests green).
- **Physical Convergence (`H20` / `MS-PH10`):** **NO-GO / ROOT_CAUSE_PENDING** — lab tests NEVER substitute for real ZimaOS + physical Android LAN captures.
- **Protocol Adoption (`SB-01`):** **SIGNOFF_PENDING** — frozen `vendor/michi-link` not modified.
- **Production Readiness:** **`READY_FOR_PRODUCTION = false`**.
