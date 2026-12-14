# Michi Micro Server

[![CI](https://github.com/pitydah/michi-micro-server/actions/workflows/ci.yml/badge.svg)](https://github.com/pitydah/michi-micro-server/actions/workflows/ci.yml)
[![Latest release](https://img.shields.io/github/v/release/pitydah/michi-micro-server?include_prereleases&label=release)](https://github.com/pitydah/michi-micro-server/releases)
[![License: GPL-3.0-only](https://img.shields.io/badge/license-GPL--3.0--only-blue)](LICENSE)
[![Rust 1.88](https://img.shields.io/badge/rust-1.88-000?logo=rust)](rust-toolchain.toml)

> **Your music. Your network. Your control.**
>
> A lightweight, self-hosted music server and distributed audio hub for the
> Michi ecosystem, built in Rust.

![Michi Micro Server dashboard](docs/screenshots/dashboard-dark.png)

Michi Micro Server brings your music library, listening devices, playback
sessions and server administration together in one local, audio-first platform.
It is designed for a home network or a small private deployment: the library
stays on your storage, the server stays on your hardware, and playback can move
between the browser, the server itself and compatible Michi audio endpoints.

It is not a generic media server and it is not a cloud service. Micro Server is
the compact server in the Michi ecosystem: local-first, headless-friendly and
built to coordinate music without taking ownership away from the listener.

## Why Michi Micro Server

- **Local-first and self-hosted.** Library, database, identity and configuration
  live on your hardware.
- **Audio-only by design.** No video pipeline, no general-purpose media
  transcoder, no unrelated background services.
- **Lightweight enough to live on a small box.** A Rust workspace with a single
  server binary, SQLite persistence and a static WebUI.
- **Modular, not monolithic.** Library, metadata, streaming, playback, sync,
  receivers, discovery and security are separate crates.
- **Distributed playback, with honest boundaries.** Browser playback, autonomous
  server playback and receiver playback are distinct modes with distinct
  guarantees.
- **Transparent audio processing.** Signal Truth exposes what is known about the
  source, transport and output instead of implying a bit-perfect chain.
- **Secure interoperability.** Cryptographic identity, pairing, scoped access,
  revocation and TLS-aware Home operations are part of the product, not bolt-ons.
- **Native to the Michi ecosystem.** Michi Link is the contract; AirCat handles
  original-file transfer; Michi Sync coordinates state and uploads; receivers
  and rooms route audio.

## Product surface at a glance

| Area | What you get |
| --- | --- |
| **Library** | Multi-root scanning, metadata, artwork, search, playlists, favorites, ratings, bookmarks, history, M3U, duplicate inspection and library health. |
| **Playback** | Browser playback, autonomous server playback, queues, shuffle/repeat, sessions, handoff and saved queues. |
| **Audio** | HTTP Range streaming, direct play, FFmpeg transcoding, single-rendition HLS VOD and explicit capability negotiation. |
| **Signal Truth** | Source, format, processing, output and verification reported separately; hardware DAC and bit-perfect claims remain `Unverified`. |
| **Michi Link** | Server identity, mDNS/Whisker discovery, PIN and QR pairing, device authorization, Home membership, permissions and revocation. |
| **AirCat** | Authorized transfer of original music files, manifest and grant validation, SHA-256 integrity, resumable chunks and controlled publication. |
| **Michi Sync** | State synchronization, manifests, chunked uploads, peer coordination, Lamport/epoch conflict handling and recovery. |
| **Michi Hub** | Server-side remote catalog, delegated administration, grants, safe settings, activity and real-time events. Client adoption is pending. |
| **Distributed audio** | Receiver discovery/negotiation, receiver sessions, playback chains and room-group routing. Synchronized hardware multiroom remains a physical-validation item. |
| **Broadcast** | Internet radio stations, external stream sources, podcasts/RSS and SSRF-protected ingest. |
| **Security** | Ed25519 identity, Argon2 passwords, TLS, SPKI pinning, Home Root Authority, ACL scopes, rate limiting, idempotency and audit. |
| **Administration** | Modules, storage, diagnostics, services, jobs, backups, restore, transfer center, version checks and update detection. |
| **Integrations** | Home Assistant/MQTT, OpenSubsonic subset, Snapcast library support, ListenBrainz/Last.fm scrobbling, HTTP API, CLI and TUI. |

## Documentation map

- [Architecture](docs/ARCHITECTURE.md) — crates, boundaries, state authorities and data flow.
- [API reference](docs/API.md) — `/api/v1`, legacy routes, auth, pagination and errors.
- [Michi Link](docs/MICHI_LINK.md) — the interoperability contract and current gating.
- [AirCat runbook](docs/AIRCAT_RUNBOOK.md) — transfer operations and troubleshooting.
- [Project status](docs/PROJECT_STATUS.md) — maturity, evidence and open limitations.
- [Roadmap](docs/ROADMAP.md) — the canonical capability state and next work.
- [Deployment notes](docs/CASAOS_ZIMAOS.md) — CasaOS/ZimaOS packaging.
- [Screenshots](docs/screenshots/README.md) — provenance of the WebUI captures.

## The Michi ecosystem

```mermaid
flowchart TB
    subgraph Control["Control plane"]
        Mobile["Michi Music Mobile\n(client integration pending)"]
        Player["Michi Music Player"]
        Web["WebUI"]
    end

    subgraph Server["Server plane"]
        Micro["Michi Micro Server\nRust · Axum · SQLite"]
        Peer["Michi Sync peer"]
    end

    subgraph Audio["Audio plane"]
        Stream["Michi Music Stream\nreceiver"]
        DAC["DAC / speakers"]
    end

    Mobile -->|"Michi Link"| Micro
    Player -->|"Michi Link"| Micro
    Web -->|"/api/v1"| Micro
    Micro <-->|"Michi Sync"| Peer
    Micro -->|"Perch / PawPass / TailSync"| Stream
    Micro -->|"room routing (beta)"| Stream
    Stream -->|"RTP PCM"| DAC
    Micro -->|"MQTT"| HA["Home Assistant"]
    Micro -->|"AirCat"| Import["Authorized import root"]
```

The architectural rule is deliberate:

> **Control ≠ Server ≠ Audio Endpoint.**

A controller asks for something. The server owns the catalog, session and
orchestration state. The audio endpoint reproduces the signal. Michi Micro
Server is the server plane; it is not a remote control and not a DAC.

Michi Micro Server is also distinct from **Michi Music Server**, the larger
companion server concept in the ecosystem (referred to as *Michi Big Server* in
older planning notes). Micro Server is the lightweight, audio-focused member.

## Music Library Engine

Micro Server indexes local music and keeps a stable catalog on disk:

- Recursive scanning of one or more library roots, with a filesystem watcher for
  changes after the initial scan.
- Metadata extraction through Lofty: title, artist, album, album artist, track
  and disc numbers, year, genre, duration, bitrate, sample rate, bit depth,
  channels and embedded artwork.
- Stable track identity derived from the relative path inside the library, so
  mount-point changes do not rewrite the catalog. Album and artist views are
  derived from the same catalog.
- Full-text search plus field filters such as `artist:`, `album:`, `year:>` and
  `format:`; an advanced search endpoint is also available.
- Conventional playlists, smart playlists, M3U import/export and playlist
  sharing.
- Favorites, ratings, bookmarks, play history and listening statistics.
- Library health: missing files, unreadable files, format breakdown, lossless
  counts and duplicate inspection.
- Paginated catalog access with keyset cursors for large libraries; legacy
  offset pagination remains available for compatibility.

The scanner skips symlinks, continues past unreadable files and records unknown
metadata instead of aborting the scan. The library API is intentionally
read-mostly: destructive maintenance operations are scoped and authenticated.

## Playback Engine

Playback is a first-class server capability, not a side effect of the WebUI:

- **Browser playback** uses the WebUI and the streaming API.
- **Autonomous playback** lets the server maintain a playback projection and
  continue without a controller attached.
- **Remote control** exposes play, pause, seek, queue, output selection, shuffle
  and repeat through the API.
- **Playback sessions** persist the active queue and position, restore after a
  restart where the persisted state allows it, and expose an explicit handoff
  path.
- **Handoff and transfer** move playback between server, browser and compatible
  peers using the Michi Link/PawPass vocabulary. Perch represents the remote
  stream authority; TailSync carries the playback state payload.
- **Output selection** distinguishes browser playback, local server output and
  receiver output. Room groups route playback to multiple receivers.

Michi Micro Server does not claim that receiver fanout is synchronized
multiroom. Native receiver sessions are orchestrated individually; synchronized
hardware multiroom remains subject to physical clock-sync qualification.

## Audio Engine and Streaming

- HTTP Range streaming with `200`, `206` and `416` semantics.
- Direct play of the original file when the client can consume it.
- On-demand transcoding to MP3, Ogg or Opus through FFmpeg when configured.
- Single-rendition HLS VOD for clients that need segmented audio.
- Explicit format handling: MP3, FLAC, Ogg, Opus, AAC, M4A, WAV, AIFF, DSF and
  DFF are recognized by the scanner and metadata layer.
- Capability negotiation between server, client and receiver; the server
  advertises only what the current build and configuration actually support.
- Playback destinations are selected explicitly: browser, local engine or a
  registered receiver.

Keep these layers separate when reading the product:

1. **Source format** — what the file contains.
2. **Transported format** — what the stream carries.
3. **Processing** — direct play, remux or transcode.
4. **Output** — the selected sink and its negotiated capabilities.
5. **Verification** — what was actually observed or measured.

An absence of transcoding is not proof of bit-perfect output. Michi Micro Server
does not claim bit-perfect, hardware-DAC-verified or Hi-Res-certified playback.
Signal Truth reports `Unverified` where the chain has not been physically
confirmed.

## Signal Truth

Signal Truth is the transparency surface for the playback chain. It separates:

| Layer | Meaning |
| --- | --- |
| **Source** | Track identity and original file format. |
| **Format** | Sample rate, bit depth and channels known from metadata. |
| **Processing** | Whether direct play, remux or transcoding is selected. |
| **Output** | The chosen sink or receiver and the number of active sinks. |
| **Verification** | What is observed, declared or still unverified. |

The distinction between *observed*, *declared*, *negotiated* and *physically
verified* is intentional. A receiver advertising a capability is not the same as
a measurement proving the signal reached the DAC unchanged.

## Michi Link

Michi Link is the stable interoperability contract between Michi Micro Server
and native clients. Micro Server is an implementation of that contract; it does
not change the contract unilaterally.

- Persistent server identity and `server_id`.
- Ed25519 identity, Michi ID and signed presence.
- mDNS endpoint resolution (`_michi-link._tcp.local`) and Whisker multicast
  discovery (`224.0.0.167:53318`).
- PIN and QR pairing flows, bounded pairing sessions, nonce replay protection
  and per-IP rate limits.
- Authenticated device sessions, token refresh, capability negotiation,
  authorized-device listings and revocation.
- Home membership, permission requests and scoped grants for delegated access.

`POST /api/v1/pair/start` and `/pair/confirm` are implemented. The
`features.pair_start_v1` capability flag is deliberately **not advertised** in
`server/info` while the cross-repository sign-off remains pending. Clients must
treat an absent flag as `unknown`, not as `false`.

## AirCat

AirCat is the authorized transfer path for **original music files**, not a
generic streaming shortcut.

- **Pull:** a paired client requests a manifest, receives a time-bounded signed
  grant and downloads the original file with Range support and inode-integrity
  checks at chunk boundaries.
- **Push:** a client proposes a transfer, uploads resumable chunks, and the
  server verifies size and SHA-256 before publication.
- Manifests are bounded; grants are scoped, expiring and signed by the Home root
  authority.
- Publication is controlled and no-overwrite: staging, hard-link publication,
  fsync and a durable journal prevent a partially published file from appearing
  as a finished import.
- Permissions are granular (`aircat.pull`, `aircat.push`, destination-root
  restrictions), and revocation is checked during transfer.
- Transfer states distinguish **received**, **verified**, **prepared** and
  **published**.

The critical state is `IMPORT_PENDING`. A `202 Accepted` with
`IMPORT_PENDING` means the file was staged and validated but **not published**
because the destination library root is read-only. Clients must not render it as
success. An operator can retry against an authorized writable import root; only
a backend-confirmed `PUBLISHED` state means the file is in the library.

## Michi Sync

Michi Sync coordinates peers and state; it is not AirCat and not playback
handoff:

- Manifest exchange with paged results and explicit `has_more`/cursor semantics.
- Chunked, resumable uploads with SHA-256 content identity and privacy-safe
  deduplication.
- Playback state synchronization using Lamport logical clocks, boot identity and
  epoch precedence to resolve conflicts.
- Peer coordination, retry and recovery for interrupted transfers.
- Remote sync traffic is fail-closed behind the configured network policy.

Do not confuse Sync with AirCat (original-file transfer), Handoff (playback
authority), PawPass (cooperative transfer), TailSync (playback payload) or
remote library browsing. Each has a different responsibility.

## Michi Hub

The Hub surface exposes server-side capabilities for remote clients:

- Remote catalog and album browsing.
- Playlist access and delegated administration.
- Playback control and queue inspection.
- Permission requests, access profiles and scoped grants.
- Safe settings, activity and real-time events.
- Sanitized diagnostics that do not expose paths, secrets or other principals.

The backend is implemented and tested. Michi Music Mobile client adoption is
still pending; do not read the presence of Hub endpoints as proof that every
mobile screen is integrated.

## Distributed Audio and Multiroom

- Michi Music Stream is the audio endpoint; Michi Micro Server is the server.
- Receivers are discovered, paired, capability-negotiated and supervised with a
  heartbeat/session lifecycle.
- Playback chains and room groups route playback to multiple destinations.
- Snapcast support exists in the rooms layer, but the current rooms API reports
  `snapcast_available: false`; synchronized multiroom is not advertised as
  production-ready.
- Per-device volume and output routing are available through receiver and room
  APIs.
- Home Assistant can observe and control playback through MQTT.

Physical multiroom synchronization has not been certified on hardware. Lab and
simulator evidence is useful, but it is not the same as a measured multi-device
clock-sync qualification.

## Broadcast: Radio, Podcasts and External Sources

- Internet radio stations with favorites, search and stream URLs.
- External stream sources for direct URLs and HLS.
- Podcast/RSS sources with episode ingestion.
- URL validation with SSRF protection: private, link-local, ULA and
  IPv4-mapped ranges are rejected, DNS is pinned per hop and redirects are
  handled explicitly.
- Source management and connection diagnostics in the WebUI.

Commercial music streaming services are not integrated. There is no Spotify,
Apple Music, Tidal or similar connector in this server.

## Identity, Security and Access Control

- Ed25519 server identity and signed presence; the persistent Home root key is
  created once and never silently regenerated.
- Argon2 password hashing for local accounts.
- TLS with SPKI pinning for Home/AirCat transport; Home and strict AirCat routes
  fail closed when TLS is not configured.
- Token-based device sessions, refresh tokens and revocation.
- Typed ACL scopes and presets (`catalog.read`, `playlist.write`,
  `output.control`, `rooms.manage`, `library.maintenance`, `settings.write.safe`
  and others), plus per-resource allowlists.
- Permission requests and approval flows for delegated access.
- Rate limiting, idempotency keys for mutations, bounded request bodies and
  route-level authorization.
- Audit log for security-relevant actions.
- SSRF protection for outbound source/ingest traffic.

Three roles are different: an **administrator** manages the server; an
**authorized device** has a scoped grant; a **Home member** has a membership
relationship with the Home authority. Do not treat one as a synonym for another.

Michi Fortress, Michi Slap and Michi Account are not implemented products in this
server and must not be presented as available integrations.

## Server Administration

- Module status and configuration.
- Storage, mount health and library maintenance.
- Diagnostics, service status and structured logs.
- Activity, jobs and audit views.
- Backup and restore of the configuration/database state.
- Device, permission and transfer management.
- Version information and update detection.
- Docker installation and upgrade guidance for Linux, ZimaOS, CasaOS and
  compatible NAS systems.

The updater detects published releases using SemVer and reports available
versions. It **does not automatically replace a running Docker image**. Upgrades
remain an explicit operator action.

## WebUI

The WebUI is the native surface of the server, not a separate product. It is
built around the **Quiet Hi-Fi** visual system and the Michi **Feline Hi-Fi
Atelier** identity, with the Micro Server ice-blue accent, self-hosted Fluent
icons, tabular numerals for musical data and a responsive layout.

| Dashboard (dark) | Dashboard (light) |
| --- | --- |
| ![Dashboard dark](docs/screenshots/dashboard-dark.png) | ![Dashboard light](docs/screenshots/dashboard-light.png) |

| Library | Playlists |
| --- | --- |
| ![Library](docs/screenshots/library-dark.png) | ![Playlists](docs/screenshots/playlists-dark.png) |

| Settings |
| --- |
| ![Settings](docs/screenshots/settings-dark.png) |

Real surfaces include Dashboard, Library (Songs/Albums), Playlists (Browse,
Smart, Backup), Broadcast, Scan, Michi Link (pairing, authorized devices,
permissions, Transfer Center), Status, Settings (appearance, music/storage,
playback, devices/rooms, integrations, updates/backups, advanced), History and
Chains. Now Playing, Signal Truth and the queue live in the persistent right
rail and mini-player.

The UI supports nine locales (`en`, `es`, `pt`, `de`, `fr`, `it`, `ru`, `zh`,
`ja`), keyboard navigation, visible focus, reduced motion and responsive
breakpoints. Screenshot provenance is documented in
[docs/screenshots/README.md](docs/screenshots/README.md).

## Integrations

| Integration | Scope |
| --- | --- |
| **Home Assistant / MQTT** | Discovery of sensors and buttons, now-playing state, playback commands and volume. MQTT transport is plaintext; use it on a trusted network. |
| **OpenSubsonic** | Deliberate JSON-only subset (22 endpoints), opt-in and authentication-required. No XML parity, no Subsonic podcast/radio/bookmark/user-management parity; some endpoints are stubs. |
| **Snapcast** | Room/client/group model in the rooms crate. The current API advertises `snapcast_available: false`; synchronized multiroom remains pending. |
| **ListenBrainz / Last.fm** | Scrobbling through play-history recording when configured. |
| **HTTP clients** | `/api/v1` is the integration surface; legacy `/api/*` remains for existing clients. |
| **CLI / TUI** | `michi-client` SDK, `michi-tui` terminal client and the server binary. |

## Architecture

```mermaid
flowchart TB
    subgraph Interface["Interface layer"]
        API["michi-api\nAxum HTTP / WebSocket / SSE / WebUI"]
        TUI["michi-tui"]
        OS["michi-opensubsonic"]
        HA["michi-homeassistant"]
    end

    subgraph Contract["Contract and domain"]
        Link["michi-link\nprotocol, roles, events, tokens"]
        Identity["michi-identity\nvendored Ed25519 / Michi ID"]
        Core["michi-core\ndomain models and targets"]
    end

    subgraph Orchestration["Orchestration"]
        Playback["michi-playback"]
        Receivers["michi-receivers"]
        Rooms["michi-rooms"]
        Sync["michi-sync"]
    end

    subgraph Infrastructure["Infrastructure"]
        DB["michi-db\nSQLite / migrations"]
        Scanner["michi-scanner"]
        Streaming["michi-streaming"]
        Security["michi-security"]
        Connect["michi-connect\ndiscovery / Scent"]
        Ingest["michi-ingest"]
    end

    Interface --> Contract
    Interface --> Orchestration
    Orchestration --> Contract
    Orchestration --> Infrastructure
    Contract --> Core
```

The workspace contains 21 library crates plus the `michi-server` binary. The
canonical identity crate is vendored from Michi Link and is intentionally
excluded from the workspace. See [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md) for
the full crate inventory, state authorities, persistence and recovery model.

## Quick start

### Docker Compose (current source)

```bash
git clone https://github.com/pitydah/michi-micro-server.git
cd michi-micro-server
mkdir -p music config cache
docker compose build
docker compose up -d
```

Open `http://localhost:9090`. The default compose file uses host networking so
mDNS and Whisker discovery reach the LAN. Mount your music read-only and keep
`config/` and `cache/` persistent.

### Published image

The latest public GitHub release at the time of this documentation update is
`v1.0.0-rc.2`. The GHCR tags `1.0.0-rc.1` and `1.0.0-rc.2` were verified as
available; `rc.3`, `rc.4` and `latest` were not. Verify a tag before pinning it:

```bash
docker manifest inspect ghcr.io/pitydah/michi-micro-server:1.0.0-rc.2
docker run -d --name michi --network host \
  -v "$PWD/music:/music:ro" \
  -v "$PWD/config:/config" \
  -v "$PWD/cache:/cache" \
  ghcr.io/pitydah/michi-micro-server:1.0.0-rc.2
```

### From source

```bash
rustup toolchain install 1.88.0
cargo build --release -p michi-server
MICHI_MUSIC_PATH=/path/to/music \
MICHI_CONFIG_PATH=./config \
MICHI_CACHE_PATH=./cache \
./target/release/michi-server
```

Set `MICHI_AUTH_USERNAME` and `MICHI_AUTH_PASSWORD` before exposing the server
outside a trusted network, and review the TLS/Home configuration if you use
pairing, AirCat or delegated access.

## Configuration

| Variable | Default | Purpose |
| --- | --- | --- |
| `MICHI_PORT` | `9090` | HTTP port |
| `MICHI_TLS_PORT` | `9443` | HTTPS port when TLS is configured |
| `MICHI_PUBLIC_HTTPS_URL` | — | Public HTTPS base URL for clients and discovery |
| `MICHI_ADVERTISE_HOST` | — | Host/IP advertised on the LAN |
| `MICHI_MUSIC_PATH` | `/music` | Library root(s), comma-separated |
| `MICHI_CONFIG_PATH` | `/config` | Persistent configuration, database and identity |
| `MICHI_CACHE_PATH` | `/cache` | Artwork, HLS and staging cache |
| `MICHI_DATABASE` | `sqlite:///config/michi.db` | SQLite database URL |
| `MICHI_SYNC_NAME` | `michiserver` | Peer/display name |
| `MICHI_AUTH_USERNAME` | — | Enables local authentication when set |
| `MICHI_AUTH_PASSWORD` | — | Admin password |
| `MICHI_ALLOW_REGISTRATION` | `false` | Allow self-registration |
| `MICHI_MQTT_HOST` | — | Home Assistant MQTT broker |
| `MICHI_AIRCAT_IMPORT_ROOT` | — | Writable destination root for AirCat publication |
| `MICHI_DEPLOYMENT_PLATFORM` | `docker` | Deployment context (`docker`, `zimaos`, `casaos`) |
| `PUID` / `PGID` | `1000` | Runtime file ownership |

The complete configuration and API reference is in [docs/API.md](docs/API.md).

## Deployment notes

- **Networking:** host networking is recommended. Bridge NAT breaks mDNS and
  Whisker discovery; if you must use bridge mode, document the trade-off and
  provide explicit endpoints.
- **Ports:** `9090/tcp` HTTP, `9443/tcp` HTTPS, `53318/udp` Whisker,
  `5353/udp` mDNS.
- **Volumes:** mount `/config`, `/cache` and `/music`; keep `/music` read-only
  unless you use an explicit writable import root for AirCat.
- **Permissions:** set `PUID`/`PGID` to the owner of the music library and the
  persistent volumes.
- **Health:** `GET /health/ready` is the container health probe.
- **Backup:** back up `/config` (database, server identity, Home root key, TLS
  material and settings). Back up `/cache` only if you need staging or generated
  artifacts.
- **Upgrade:** back up `/config`, pull or build the new image, keep the volumes,
  and pin the previous image tag for rollback.
- **Rollback:** restoring the previous image with the same `/config` preserves
  identity, database, linked devices and certificates.
- **ZimaOS/CasaOS/NAS:** see [docs/CASAOS_ZIMAOS.md](docs/CASAOS_ZIMAOS.md) and
  the ecosystem installation runbook for store packaging and upgrade details.

## Capability status

The matrix below is generated from `spec/v1/product-truth.json` by
`scripts/generate_product_truth.py`. Do not edit it by hand.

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

### Honest limitations

- **Release availability:** the source tree declares `1.0.0-rc.4`; the latest
  public GitHub release and verified GHCR tags are `v1.0.0-rc.2`.
- **Pairing capability:** the pairing endpoints exist, but
  `features.pair_start_v1` is intentionally absent until cross-repository
  sign-off.
- **Bit-perfect and Hi-Res:** not claimed. The receiver baseline is PCM S16LE,
  48 kHz, 16-bit stereo, and Signal Truth reports hardware DAC/bit-perfect as
  `Unverified`.
- **Multiroom:** synchronized hardware multiroom is pending physical
  qualification; the rooms API currently reports `snapcast_available: false`.
- **Michi Hub:** backend implemented, mobile client adoption pending.
- **Client adoption:** Michi Music Player and Michi Music Mobile consume the
  backend at different stages; available server endpoints do not imply that
  every client screen is integrated.
- **OpenSubsonic:** JSON-only, opt-in and authentication-required subset; not
  full protocol parity.
- **Physical validation:** hardware receiver and synchronized multiroom
  qualification remain incomplete; the current certification state is
  external-only, not production-ready.
- **Updater:** detects releases; does not replace Docker images automatically.
- **Commercial streaming:** no Spotify/Apple Music/Tidal integrations.

## Project status

Michi Micro Server is in the `1.0.0-rc` line. The current `main` includes the
K22-R3 and K22-R4 convergence work (PRs #35, #36 and #37): AirCat durability and
ownership, Sync/Handoff parity, granular ACL, keyset pagination, WebUI Signature
UX, Transfer Center and real E2E coverage.

This is **not a GA declaration**. The latest public GitHub release is
`v1.0.0-rc.2`; the source tree is `1.0.0-rc.4`. Hardware receiver and
synchronized multiroom qualification are still open, and the current R4
certification state is external-only. See
[docs/PROJECT_STATUS.md](docs/PROJECT_STATUS.md) for the evidence-backed status
and [docs/ROADMAP.md](docs/ROADMAP.md) for the canonical capability state.

## License

GPL-3.0-only. See [LICENSE](LICENSE).
