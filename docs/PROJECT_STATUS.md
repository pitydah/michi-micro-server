# Project Status

| Field | Value |
| --- | --- |
| Status date | 2026-12-13 |
| Source branch | `main` at `118283f` |
| Source version | `1.0.0-rc.4` (`Cargo.toml`) |
| Latest public GitHub release | `v1.0.0-rc.2` (pre-release, 2026-09-17) |
| Latest verified GHCR tags | `1.0.0-rc.1`, `1.0.0-rc.2` |

Michi Micro Server is in the `1.0.0-rc` line. The source tree is ahead of the
last public release. Internal identifiers such as R1.7.3.2, K22-R3 and K22-R4
describe engineering workstreams, not SemVer releases.

## Release truth

| Artifact | State |
| --- | --- |
| `Cargo.toml` workspace version | `1.0.0-rc.4` |
| Latest git tag | `v1.0.0-rc.2` |
| Latest GitHub release | `v1.0.0-rc.2` (pre-release) |
| GHCR `1.0.0-rc.2` | Available |
| GHCR `1.0.0-rc.3` / `rc.4` / `latest` | Not published at audit time |
| `docker-compose.yml` image reference | `1.0.0-rc.4` (source build; verify before publishing) |
| `spec/v1/product-truth.json` | Still declares the rc.2 product line |

Do not describe rc.4 as a published release, and do not pin an unpublished tag
in installation instructions without verifying it first.

## What is implemented

The current codebase includes:

- **Library:** multi-root scan, metadata, artwork, search, advanced search,
  playlists, smart playlists, M3U, favorites, ratings, bookmarks, history,
  duplicate inspection, health and watcher.
- **Playback:** browser playback, autonomous playback, queue, shuffle/repeat,
  sessions, restore, output selection, handoff and PawPass transfer endpoints.
- **Audio:** HTTP Range streaming, direct play, FFmpeg transcoding, HLS VOD,
  capability negotiation and format detection.
- **Michi Link:** server identity, mDNS/Whisker discovery, pairing, token
  sessions, Home membership, permissions and revocation.
- **AirCat:** pull grants, original downloads, resumable push, SHA-256
  verification, durable journal, no-overwrite publication and `IMPORT_PENDING`.
- **Michi Sync:** manifests, deltas, chunked uploads, SHA-256 dedupe, playback
  state and peer coordination.
- **Michi Hub:** summary, activity, safe settings, grants and sanitized
  diagnostics on the server side.
- **Distributed audio:** receiver discovery/pairing/session lifecycle, receiver
  groups, room groups and per-device volume.
- **Broadcast:** radio stations, external sources, podcasts/RSS and SSRF-safe
  ingest.
- **Security:** Ed25519, Argon2, TLS, SPKI pinning, Home Root Authority, ACL,
  rate limiting, idempotency and audit.
- **Administration:** modules, storage, diagnostics, jobs, backup/restore,
  transfer center, update detection and Docker deployment.
- **WebUI:** Quiet Hi-Fi surfaces, dark/light themes, nine locales, responsive
  layout, accessibility affordances and Signal Truth.

## Maturity classification

The canonical feature matrix is generated into [ROADMAP.md](ROADMAP.md) from
`spec/v1/product-truth.json`. Summary:

| Class | Features |
| --- | --- |
| **Stable** | library, search, stream, transcode, HLS VOD, playlists, playback history, sync, backup, security |
| **Beta** | autonomous playback, handoff, receivers, rooms, PawPass, Perch, TailSync, OpenSubsonic subset |
| **Unavailable** | adaptive HLS/ABR/DASH, sample-perfect gapless |
| **Experimental** | none currently labelled experimental in the canonical matrix |
| **Client integration pending** | Michi Hub mobile screens, parts of Michi Music Player's Micro consumer |
| **Physical validation pending** | ESP32-S3/PCM5122 receiver, synchronized hardware multiroom |
| **Planned** | hardware certification closure and future post-v1 work |

## K22-R3 / K22-R4 convergence

PRs #35, #36 and #37 integrated:

- AirCat durability, ownership guards, six-phase journal and recovery.
- Sync/Handoff parity and revocation proofs.
- Granular ACL, resource allowlists and grant revision conflicts.
- Keyset pagination (`cur2_*`) with stale-cursor recovery.
- WebUI Signature UX, Transfer Center, honest `IMPORT_PENDING` progress.
- Real HTTPS E2E journeys (15/15), 100k-track/5k-album scale checks and
  authenticated CLS/performance work.
- Strict-TLS staging and Mobile lab handoff documentation.

These are meaningful product and engineering results. They are not a GA
declaration.

## Open external blockers

| Blocker | State | Impact |
| --- | --- | --- |
| `features.pair_start_v1` | `SIGNOFF_PENDING` | Pairing endpoints work, but the capability flag is intentionally absent; clients must treat it as unknown. |
| Physical receiver validation | `H20_PHYSICAL = NO-GO`; ESP32 hardware `NOT_RUN` | No claim of physical receiver or DAC certification. |
| Synchronized multiroom | pending physical clock-sync qualification | Native receiver fanout is not synchronized multiroom; rooms API reports `snapcast_available: false`. |
| Michi Hub mobile adoption | `BLOCKED_CLIENT` | Server endpoints exist; mobile screens and cursor/DTO adoption remain pending. |
| Michi Music Player consumer | `BLOCKED_CONSUMER` | Player-side Micro integration is not complete. |
| OpenSubsonic parity | deliberate JSON-only subset | No XML, podcasts, radio, bookmarks or user-management parity; lyrics/now-playing are stubs. |
| Release publication | rc.3/rc.4 not published | Source is ahead of the public release and image channels. |
| Production readiness | `READY_FOR_PRODUCTION = false` | R4 closure is external-only, not a production certification. |

## Evidence

The repository keeps detailed evidence under `docs/k22-r3/`, `docs/k22-r4/` and
`target/release-evidence/`. Representative results:

- Real-server WebUI journeys `U01..U15`: 15/15 PASS.
- Strict-TLS AirCat/Sync/Handoff E2E paths with real cryptography.
- 100k-track / 5k-album pagination and WebSocket stress checks.
- AirCat durability and `IMPORT_PENDING` retry proofs.
- ACL revision-conflict and revocation tests.

Lab and simulator evidence must not be presented as physical hardware
certification.

## Next steps

1. Close the inter-repository `pair_start_v1` sign-off without mutating the
   frozen contract unilaterally.
2. Publish or explicitly withdraw the pending rc.3/rc.4 release artifacts, and
   align `Cargo.toml`, tags, compose files, product truth and docs.
3. Complete physical receiver and multiroom qualification on real hardware.
4. Finish Mobile Hub and Player consumer adoption against the current v1
   cursors, AirCat push states and Sync DTOs.
5. Refresh OpenSubsonic documentation and keep the subset boundary explicit.

See [ROADMAP.md](ROADMAP.md) for the canonical capability state and
[CHANGELOG.md](../CHANGELOG.md) for release history.
