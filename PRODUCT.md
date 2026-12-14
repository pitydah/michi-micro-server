# Product

<!-- impeccable:product-schema 1 -->

## Platform

web

## Users

- **Primary — the self-hosting home music owner.** Runs Michi Micro Server on a
  Raspberry Pi, NAS or mini PC (CasaOS/ZimaOS, Docker or systemd/Debian). Their
  job in the WebUI is to listen to their own library and occasionally administer
  the server, from a desktop browser or a phone.
- **Secondary — the Michi ecosystem.** Michi Music Player, future Michi clients
  and Home Assistant pair with the server through Michi Link. They consume the
  API, while the WebUI is where pairing, device visibility and grants live.

## Product Purpose

A self-hosted, lightweight, audio-first music server written in Rust. It
centralizes the local library, streams it over the home network, manages
playlists, coordinates playback and receivers, transfers original files through
AirCat and synchronizes state with the Michi ecosystem. The WebUI is its control
surface: listen first, administer second.

## Positioning

Michi Micro Server is the compact server of the Michi ecosystem: local-first,
modular, headless-friendly and built around explicit playback authority. Its
differentiators are the Michi Link contract, Signal Truth transparency, AirCat
original-file transfer, granular access control and a quiet, music-first WebUI.
It is distinct from Michi Music Server, the larger companion server concept
(historically called Michi Big Server).

## Operating Context

- **Deployment:** Docker (host networking recommended for mDNS/Whisker), CasaOS/
  ZimaOS app store, systemd + Debian package. HTTP on 9090 and HTTPS on 9443 when
  TLS is configured.
- **Use:** LAN, VPN or Tailscale; desktop browser and responsive/mobile WebUI;
  browser audio, autonomous server playback and compatible Michi receivers.
- **Workflows:** scan library, browse/search, play, manage queues, route playback
  to receivers/rooms, pair devices, review history, manage AirCat transfers,
  configure backups and diagnostics.
- **Resource profiles:** Eco / Balanced / Performance.
- **UI languages:** 9 (en, es, pt, de, fr, it, ru, zh, ja).

## Capabilities and Constraints

**Confirmed capabilities**

- Library scanning and indexing; metadata, artwork, search, advanced search,
  playlists, smart playlists, M3U, favorites, ratings, bookmarks, history,
  duplicate inspection and health.
- HTTP Range streaming, direct play, FFmpeg transcoding and HLS VOD.
- Browser playback, autonomous playback, queues, shuffle/repeat, sessions,
  restore, handoff and PawPass transfer endpoints.
- Michi Link identity, mDNS/Whisker discovery, PIN/QR pairing, sessions,
  permissions, Home membership and revocation.
- AirCat pull/push with signed grants, SHA-256, resumable chunks, durable
  journal, no-overwrite publication and `IMPORT_PENDING`.
- Michi Sync manifests, deltas, chunked uploads, SHA-256 dedupe and playback
  state.
- Receivers, receiver groups, room routing and per-device volume.
- Hub backend, safe settings, activity and sanitized diagnostics.
- Radio, podcasts/RSS, external sources and SSRF-safe ingest.
- Ed25519, Argon2, TLS, SPKI pinning, ACL, rate limiting, idempotency and audit.
- Home Assistant/MQTT, OpenSubsonic JSON-only subset, ListenBrainz/Last.fm.
- Quiet Hi-Fi WebUI with dark/light themes, nine locales and responsive layout.

**Constraints**

- SQLite persistence and per-machine Ed25519 identity.
- Audio formats: MP3, FLAC, Ogg, Opus, AAC, M4A, WAV, AIFF, DSF and DFF.
- Receiver baseline: PCM S16LE, 48 kHz, 16-bit stereo, 10 ms RTP payload.
- No bit-perfect, hardware-DAC or Hi-Res certification claim.
- Michi Hub backend exists; mobile client adoption is pending.
- Pairing endpoints exist; `features.pair_start_v1` is not advertised until
  cross-repository sign-off.
- OpenSubsonic is a JSON-only, opt-in, authentication-required subset.
- Synchronized hardware multiroom is pending physical qualification; the rooms
  API currently reports `snapcast_available: false`.

## Brand Commitments

- **Name:** Michi Micro Server; short form "Michi".
- **Primary tagline:** "Your music. Your network. Your control."
- **Secondary tagline:** "A lightweight, self-hosted music server and distributed
  audio hub for the Michi ecosystem, built in Rust."
- **Mascot:** the orange tabby cat wearing headphones, used in moments of rest
  (empty states, pairing, welcome), not in the daily operational path.
- **Assets:** `static/assets/michi-logo.svg`, `michi-micro-server.svg`/`.png`,
  PWA icons and `michi-hero-cat.webp`.
- **Voice:** technical, sober, understated. "Micro" is communicated through
  execution and restraint, not boastful copy.

## Evidence on Hand

- Current architecture, API, Michi Link, AirCat, status, roadmap and screenshot
  documentation under `docs/`.
- Real K22-R4 WebUI captures from a live HTTPS instance with synthetic demo data,
  stored in `docs/screenshots/`.
- K22-R3/K22-R4 evidence under `docs/k22-r3/`, `docs/k22-r4/` and
  `target/release-evidence/`.
- Docker multi-arch packaging, CasaOS/ZimaOS metadata and systemd/Debian
  packaging.

**Documented absences — do not fabricate:** no bit-perfect/Hi-Res hardware
certification, no synchronized multiroom hardware certification, no commercial
streaming integrations, no Michi Fortress/Slap/Account products and no complete
Michi Hub mobile adoption.

## Product Principles

1. **Ecosystem story, micro soul.** The UI presents the hub of a music ecosystem;
   weightlessness (speed, calm, low friction) is how "micro" shows up.
2. **Listen first, administer behind.** Browsing and playing are the front door;
   technical control folds away and is never loud.
3. **Local-first trust.** Private, personal, self-owned; no cloud theater and no
   SaaS patterns.
4. **Personality without noise.** The cat and the warmth live in moments of rest,
   never in the operational path.
5. **One voice at every scale.** The same visual language serves desktop, mobile,
   dashboard and deep settings.

## Accessibility & Inclusion

- `prefers-reduced-motion`, visible focus rings, a skip link and keyboard-operable
  navigation are part of the baseline.
- Nine-language i18n is a maintained product requirement, not a stretch goal.

## Canonical Product Truth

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
