# Michi Micro Server — K22-R4 Live HTTPS Bilateral Lab & TP04 Differential Report (`R4-E03`, `CL08`, `TP04`)

## Observed Ecosystem Baseline (Read-Only External Repos)

| Repository | Role | Audited Commit / Pin | Write Status |
| --- | --- | --- | --- |
| `michi-micro-server` | Server candidate (`main` PR #36 + `k22-r4/terminal-product-refinement`) | `3f327c19cd4456f288a71725d174d0df11e789e8` -> refinement branch | Primary write repo |
| `michi-music-mobile` | Android client reference (`origin/master`) | `425a22074d4e5c550791470930269f0eca379ae5` (detached RO worktree; local `ae66a4f8` untouched) | Read-only (untouched) |
| `michi-link` | Frozen protocol contract | `c21692c8a47e6d141df8d3a26fed619a1cc531ff` (`main`, `v1+r1.7.2+ml006-locked`) | Read-only (untouched) |
| `vendor/michi-music-stream` | Frozen audio stream crate | `c7b80f588369cb02179ebbc987944ff40eb9248b` | Read-only (untouched) |

## Scope-Separated Mobile Gradle Execution (`CL08` against `michi-micro-server:k22-r4-3f327c19cd44`)

Executed from a detached read-only worktree of `michi-music-mobile` at `425a22074d4e5c550791470930269f0eca379ae5` against isolated strict-TLS + SPKI-pinned staging container `michi-micro-server:k22-r4-3f327c19cd44` (`target/release-evidence/k22-r4/cl08_mobile_gradle_lab.json`). **Scopes are strictly separated** (JVM unit/fixture suites are NOT presented as live network tests, and global skips are reported transparently):

| Suite | Module | Execution Scope | Passed | Failed | Skipped |
| --- | --- | --- | ---: | ---: | ---: |
| `:michi-link-client:testDebugUnitTest` (55 unit/contract suites) | `michi-link-client` | JVM unit / fixture DTO / mock HTTP | 366 | 0 | 0 |
| `:michi-link-client:testDebugUnitTest` (`M71LabMicroTest`, `Michi06LabTlsTest`) | `michi-link-client` | Legacy opt-in lab probes (different env props) | 0 | 0 | 2 |
| `org.michimusic.mobile.devices.home.R1732HomeMembershipLabTest` | `app` | **Live HTTPS + SPKI Robolectric lab** | 2 | 0 | 0 |
| `org.michimusic.mobile.sync.R1732PinLabTest` | `app` | **Live HTTPS + SPKI Robolectric lab** | 1 | 0 | 0 |
| `org.michimusic.mobile.diagnostics.PairingDiagnosticsTest` | `app` | JVM / Robolectric unit | 8 | 0 | 0 |
| `org.michimusic.mobile.devices.home.HomePairingDecisionTest` | `app` | JVM / Robolectric unit | 7 | 0 | 0 |

Scope limit: zero producer divergences were observed **within the exercised Home enrollment, PIN confirmation, SB01 omission, and UI9 queue/pairing scenarios**. This suite does **not** by itself certify full Sync execution, Mobile MSH adoption, or physical APK behavior.

## TP04 Reproduced Sync, Catalog & DTO Divergences (`P10`)

Reproduced directly against the live Axum router in `k22_r4_adversarial_tests::test_tp04_sync_manifest_delta_state_catalog_and_dto_reproduction` and validated against frozen `vendor/michi-link/schemas/*.json` (`c21692c8`) and Mobile `425a2207` DTOs (`target/release-evidence/k22-r4/tp04_sync_dto_differential.json`):

| Case | Classification | Reproduced Wire Behavior & Schema/Client Impact | Authorized Disposition |
| --- | --- | --- | --- |
| `F-SYNC-01` | `CONTRACT_PENDING`, `CLIENT_REQUIRED` | `GET /api/v1/sync/manifest` paginates losslessly at `limit=1000` (`1000 + 5 = 1005`, `has_more: true -> false`), emitting numeric `cursor` and omitting `generated_at` (vs `sync-manifest.schema.json` string `cursor` + required `generated_at`). Mobile `SyncManifestDto` lacks `has_more` (silent truncation >1000) and `ManifestTrackDto` expects `duration`/`size`/`cover_id` instead of `duration_ms`/`artwork_id`. | Preserve server pagination cap and wire compatibility; coordinate `michi-link` + Mobile adoption for paginated manifest & schema fields. |
| `F-SYNC-02` | `CONTRACT_PENDING`, `CLIENT_REQUIRED` | `GET /api/v1/sync/manifest/delta` emits `updated: [String]`, `playlists_updated: false` (bool), and numeric `cursor`. Mobile `SyncManifestDto` expects `updated: List<ManifestTrackDto>` and `playlists_updated: List<ManifestPlaylistDto>` (`JsonDecodingException` on bool/string mismatch). Frozen `sync-delta.schema.json` requires `{type, id, data}` envelopes and `{playlist_id}` array (**3-way divergence**). | Do not mutate field types unilaterally; requires coordinated `michi-link` + Mobile + Server schema decision. |
| `F-SYNC-03` | `CLIENT_REQUIRED`, `CONTRACT_PENDING` | Mobile `LinkClient.syncState(entries)` sends `{tracks:[{track_id, play_count, favorite}]}` (`0` production call sites in `app/src/main`). Server `POST /api/v1/sync/state` rejects it with HTTP `422` (never misinterprets favorites as playback commands) and requires `device_id` (`400 DEVICE_ID_REQUIRED`). Frozen `sync-state-request.schema.json` has `additionalProperties: false` and forbids `{tracks:[...]}`. | Keep strict semantic separation; if Mobile needs play_count/favorite sync, define a dedicated contract rather than overloading `/api/v1/sync/state`. |
| `F-CAT-01` | `CLIENT_REQUIRED` | `GET /api/v1/tracks` enforces default cap `500` (`total=1005, has_more=true, next_cursor_token=cur2_*`, tested at 499/500/1005). Mobile `LinkClient.fetchLibrary()` (`LibraryResponseDto`) retains only `tracks` and `total`, dropping `has_more` and `next_cursor_token`. | Keep server cap `500` and keyset pagination; Mobile must adopt paginated `cur2_*` loop (`K22_R4_MOBILE_HANDOFF.md`). |
| `F-DTO-01` | `CONTRACT_PENDING`, `CLIENT_REQUIRED` | `GET /api/v1/tracks` emits `duration_ms`, both `artwork_id` and `cover_id` aliases, and omits `size`/`size_bytes` and `duration`. `GET /api/v1/sync/manifest` emits `track_id`, `duration_ms`, `artwork_id` (omitting `cover_id`, `size`, `duration`). Frozen `track.schema.json` specifies `size_bytes` and `additionalProperties: false`. | Preserve existing consumed aliases (`artwork_id`/`cover_id`); do not invent arbitrary duplicates or convert missing fields to zero. |

## Honest External Gaps (Preserved)

- **`H20_PHYSICAL = NO-GO`**: No physical Android device or ZimaOS host modified or tested in this sprint.
- **`SB01 = SIGNOFF_PENDING`**: `features.pair_start_v1` remains omitted until explicit bilateral sign-off in `michi-link`.
- **`MS_PH10 = ROOT_CAUSE_PENDING`**: Physical phone repro/root-cause closure remains pending physical device run.
- **`MOBILE_MSH = BLOCKED_CLIENT`**: Mobile `origin/master` `425a2207` has integrated UI9 versioned queue & R1.7.3.2 Home/PIN pairing, but has not yet implemented `cur2_*` catalog pagination, `/api/v1/aircat/push/*`, MSH grant request UI, or harmonized Sync Delta DTOs.
