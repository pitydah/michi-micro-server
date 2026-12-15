## Canonical v1 Capability State

<!-- BEGIN GENERATED V1 FEATURE MATRIX -->
| Feature | Release Scope | Maturity | Description |
| :--- | :---: | :---: | :--- |
| **adaptive_hls** | `post-v1` | ⚪ `unavailable` | Multi-bitrate adaptive ABR / DASH streaming |
| **autonomous_playback** | `v1-beta` | 🟡 `beta` | Server-side autonomous playback projection |
| **backup** | `core` | 🟢 `stable` | Database backup, export and restoration |
| **gapless** | `post-v1` | ⚪ `unavailable` | Sample-perfect gapless audio playback |
| **handoff** | `v1-beta` | 🟡 `beta` | Direct stream handoff between peers |
| **hls_vod** | `core` | 🟢 `stable` | Single-rendition HLS VOD audio streaming |
| **library** | `core` | 🟢 `stable` | Library scanning, indexing and browsing with watcher |
| **opensubsonic** | `subset` | 🟡 `beta` | OpenSubsonic compatible subset layer (JSON-only) |
| **pawpass_v1** | `v1-beta` | 🟡 `beta` | PawPass distributed playback transfer target and source |
| **perch_client_v1** | `v1-beta` | 🟡 `beta` | Perch authority client, gate and takeover |
| **playback_history** | `core` | 🟢 `stable` | Play history tracking, stats and scrobbling |
| **playlists** | `core` | 🟢 `stable` | CRUD playlists, smart playlists and M3U import/export |
| **receivers** | `v1-beta` | 🟡 `beta` | Michi Link v1-lite receiver playback plane |
| **rooms** | `v1-beta` | 🟡 `beta` | Multi-room group playback routing |
| **search** | `core` | 🟢 `stable` | Full-text library search with field filters |
| **security** | `core` | 🟢 `stable` | Argon2 auth, bearer tokens, rate limiting and security headers |
| **stream** | `core` | 🟢 `stable` | HTTP Range streaming (200/206/416) and direct play |
| **sync** | `core` | 🟢 `stable` | State sync with Lamport logical clocks and epoch precedence |
| **tailsync_v1** | `v1-beta` | 🟡 `beta` | TailSync playback state synchronization |
| **transcode** | `core` | 🟢 `stable` | On-demand transcoding to MP3/Ogg/Opus via FFmpeg |
<!-- END GENERATED V1 FEATURE MATRIX -->

This matrix is generated from `spec/v1/product-truth.json` by
`scripts/generate_product_truth.py`. Edit the specification, not the table.

# Roadmap

Michi Micro Server has completed its foundational product work: library,
streaming, playback, Link, AirCat, Sync, receivers, Hub backend, security and
the WebUI are implemented. The remaining work is not a greenfield feature list;
it is closure of interoperability, release, client-adoption and physical-
validation gaps.

## Current focus

### 1. Release truth and distribution

- Align `Cargo.toml`, git tags, GitHub releases, GHCR tags, compose manifests,
  CasaOS/ZimaOS metadata and `spec/v1/product-truth.json`.
- Decide whether the rc.3/rc.4 source line is published, withdrawn or superseded.
- Keep installation docs pinned only to tags whose availability is verified.

### 2. Interoperability sign-off

- Close the cross-repository `pair_start_v1` decision. The endpoint exists, but
  the capability flag must remain absent until the contract sign-off is complete.
- Keep the frozen Michi Link contract as the source of truth; do not mutate it
  unilaterally.
- Reconcile the documented Link pin with the vendored submodule and
  `crates/michi-link/src/version.rs`.

### 3. Physical and multiroom validation

- Qualify the receiver path on real ESP32-S3/PCM5122 hardware.
- Measure synchronized multiroom clock behavior; until then, do not advertise
  native receiver fanout as synchronized multiroom.
- Keep `snapcast_available: false` in the rooms API until Snapcast availability
  is real and tested.

### 4. Client adoption

- Complete Michi Hub adoption in Michi Music Mobile (cursors, AirCat push states,
  grant UI and Sync DTOs).
- Complete the Micro consumer in Michi Music Player.
- Keep the backend, client and contract release notes in sync.

### 5. Documentation and evidence

- Keep `docs/API.md` aligned with the router, especially the v1 surface and the
  legacy-only OpenAPI coverage.
- Refresh WebUI captures for Now Playing and mobile from a clean isolated
  instance without error toasts or TLS warnings.
- Maintain the capability matrix, project status and release truth together.

## Post-v1 and explicitly deferred

| Item | State |
| --- | --- |
| Adaptive HLS / ABR / DASH | post-v1, unavailable |
| Sample-perfect gapless playback | post-v1, unavailable |
| Bit-perfect / hardware-DAC certification | not claimed |
| Commercial streaming integrations | out of scope |
| Video/media-server features | out of scope |
| Michi Fortress / Michi Slap / Michi Account | not implemented in this server |

## How to read maturity

- **Stable** — implemented, exercised by the normal test/CI surface and intended
  for current integrations.
- **Beta** — implemented but still subject to contract, client or physical
  validation. Do not treat as production-certified.
- **Unavailable** — deliberately not implemented.
- **Client integration pending** — server capability exists, but the client
  screen or consumer is not complete.
- **Physical validation pending** — simulator/lab evidence exists, hardware
  evidence does not.
- **Planned** — future work, not a current capability.

Do not convert a lab result into a hardware claim, and do not convert a merged
PR into a published release.
