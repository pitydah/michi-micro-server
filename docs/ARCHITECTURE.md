# Architecture

Michi Micro Server is a Rust workspace built around one server binary, a
framework-free domain layer and a set of focused infrastructure crates. The
architecture optimizes for local-first operation, explicit state ownership and
the ability to run headless on small hardware.

> **Control ≠ Server ≠ Audio Endpoint.**
>
> Controllers request. Micro Server owns catalog, session and orchestration
> state. Michi Music Stream reproduces audio.

## Workspace layout

```text
michi-micro-server/
├── apps/
│   └── michi-server/              # Binary: bootstrap, TLS, watchdog, shutdown
├── crates/
│   ├── michi-core/                # Domain models and targets
│   ├── michi-api/                 # Axum HTTP/WS/SSE, WebUI static assets
│   ├── michi-config/              # Environment config, server_id
│   ├── michi-db/                  # SQLite pool and in-code migrations
│   ├── michi-metadata/            # Lofty metadata and artwork extraction
│   ├── michi-scanner/             # Recursive scan, watcher, content hashing
│   ├── michi-streaming/           # Range math, transcode/HLS decisions
│   ├── michi-m3u/                 # M3U/CUE parsing and serialization
│   ├── michi-sync/                # Peer sync, uploads, playback state
│   ├── michi-homeassistant/       # MQTT discovery and state bridge
│   ├── michi-tui/                 # Terminal client (ratatui)
│   ├── michi-client/              # HTTP client SDK
│   ├── michi-opensubsonic/        # OpenSubsonic JSON subset
│   ├── michi-rooms/               # Snapcast room/client/group model
│   ├── michi-link/                # Link protocol, roles, events, tokens
│   ├── michi-receivers/           # Receiver sessions, authority, PawPass
│   ├── michi-security/            # Rate limiting, idempotency, validation
│   ├── michi-ingest/              # URL/stream ingest, RSS, SSRF guard
│   ├── michi-connect/             # Whisker/mDNS discovery, Scent presence
│   ├── michi-onboard/             # First-run setup wizard
│   └── michi-playback/            # Autonomous playback engine
├── vendor/
│   └── michi-link/
│       └── crates/michi-identity/ # Canonical identity contract (excluded)
├── docs/
├── Dockerfile
└── docker-compose.yml
```

The workspace has 21 library crates plus the `michi-server` binary. The canonical
identity crate is vendored from Michi Link and intentionally excluded from the
workspace (`Cargo.toml`). It is the cryptographic contract authority; the local
`michi-link` crate is the protocol/authorization layer built on top of it.

## Layering

```mermaid
flowchart TB
    subgraph Interface["Interface layer"]
        API["michi-api\nAxum HTTP / WS / SSE / WebUI"]
        TUI["michi-tui"]
        OS["michi-opensubsonic"]
        HA["michi-homeassistant"]
    end

    subgraph Contract["Contract and domain"]
        Link["michi-link\nroles · events · tokens"]
        Identity["michi-identity\nEd25519 · Michi ID · Home"]
        Core["michi-core\nmodels · targets · zones"]
    end

    subgraph Orchestration["Orchestration"]
        Playback["michi-playback"]
        Receivers["michi-receivers"]
        Rooms["michi-rooms"]
        Sync["michi-sync"]
    end

    subgraph Infrastructure["Infrastructure"]
        DB["michi-db\nSQLite · migrations"]
        Scanner["michi-scanner"]
        Streaming["michi-streaming"]
        Security["michi-security"]
        Connect["michi-connect\ndiscovery · Scent"]
        Ingest["michi-ingest"]
        Config["michi-config"]
        Metadata["michi-metadata"]
        M3U["michi-m3u"]
        Onboard["michi-onboard"]
        Client["michi-client"]
    end

    Interface --> Contract
    Interface --> Orchestration
    Orchestration --> Contract
    Orchestration --> Infrastructure
    Contract --> Core
```

Dependency rules:

1. `michi-core` must not depend on Axum, SQLx or any interface crate.
2. `michi-link` defines the interoperability contract and token/permission
   model; it does not own HTTP handlers.
3. `michi-receivers` owns endpoint orchestration and transport abstractions; it
   does not contain UI or library logic.
4. `michi-api` is a transport/router layer that composes the domain and
   infrastructure crates.
5. `michi-identity` is the vendored contract authority and must not be forked
   into a second identity implementation.

## Crate responsibilities

| Crate | Responsibility | Key modules / types |
| --- | --- | --- |
| `michi-core` | Framework-free domain model and DTOs | `Track`, `PlaybackChain`, `PlaybackTarget`, `AudioEndpoint`, `Zone`, `LibrarySource`, `ResourceProfile`, stable track IDs |
| `michi-config` | Environment-driven configuration and persistent `server_id` | `Config`, `UiConfig`, `load_or_create_server_id` |
| `michi-db` | SQLite/SQLx pool, schema and migrations | `init_pool_with_size`, `run_migrations`, in-code migration set, durability helpers |
| `michi-metadata` | Tag and artwork extraction | `read_metadata`, `read_metadata_safe`, `extract_artwork` |
| `michi-scanner` | Library scan, watcher and content hashing | `scan_single_file`, `ScanResult`, filesystem watcher |
| `michi-streaming` | Range math, path validation, transcode/HLS decisions | `parse_range`, `validate_track_path`, `resolve_stream_decision` |
| `michi-m3u` | M3U/CUE import and export | `parse_m3u`, `serialize_m3u`, `parse_cue` |
| `michi-sync` | Peer state, manifests, uploads and playback transfer payloads | `SyncManager`, `SyncMessage`, `PlaybackState`, `playback_transfer`, `content_identity` |
| `michi-homeassistant` | MQTT discovery, state publishing and command handling | `run`, `HaRuntimeStatus`, `MqttAckTracker` |
| `michi-tui` | Terminal client | `api`, `app`, `ui` |
| `michi-client` | Reusable HTTP client SDK | `MichiClient`, `ConnectionState`, `ClientError` |
| `michi-opensubsonic` | OpenSubsonic JSON-only adapter | `router`, `OsAppState`, `ScanStatusProvider` |
| `michi-rooms` | Snapcast room/client/group model | `Room`, `SnapClient`, `parse_groups_from_value` |
| `michi-link` | Link protocol contract, roles, events, tokens and permissions | `TokenStore`, `DevicePermissions`, `ServerRole`, `LinkEvent` |
| `michi-receivers` | Receiver discovery bridge, pairing, sessions, authority and PawPass | `ReceiverAdapter`, `ReceiverSessionManager`, authority client, session supervisor |
| `michi-security` | Rate limiting, idempotency and validation | `SecurityConfig`, `SecurityState`, `IdempotencyStore` |
| `michi-ingest` | URL/stream sniffing, RSS, SSRF guard | `validate_url_and_resolve`, `parse_rss_episodes`, `StreamType` |
| `michi-connect` | Whisker/mDNS discovery and verified presence | `MichiConnect`, `ScentStore`, `WhiskerDiscoveryListener`, `MdnsResolver` |
| `michi-onboard` | First-run setup wizard | `SetupStep`, `SetupStatus`, `discover_music_paths_wrapper` |
| `michi-playback` | Autonomous playback engine | `PlaybackEngine`, `PlaybackEngineHandle`, decoder/resolver/sink |
| `michi-server` | Binary bootstrap, TLS, watchdog and shutdown | `Watchdog`, `WorkerState`, `async_main` |
| `michi-identity` (vendored) | Canonical Ed25519/Michi ID/Home contract | `IdentityManager`, `HomeRootAuthority`, `PairingRegistry`, `DiscoveryEngine` |

`michi-db` uses in-code SQL migrations; there is no separate `migrations/`
directory. Migration numbers are implementation details and are not repeated in
public documentation.

## State authorities

| State | Authority | Persistence |
| --- | --- | --- |
| Library catalog | `michi-scanner` + `michi-db` | SQLite |
| Queue and current item | Queue coordinator with server boot identity and idempotent commits | SQLite + in-memory projection |
| Playback truth | Single-writer playback projection coordinator | In-memory engine reconciled into SQLite session state |
| Identity and Home trust | `HomeRootAuthority` and vendored identity manager | `/config` key material |
| Pairing sessions | Link pairing registry | RAM only, bounded |
| Discovery presence | Scent store | RAM only, with expiry |
| Sync uploads | `michi-sync` finalization lease and recovery | SQLite + cache staging |
| AirCat push | Durable journal | SQLite + staging + published file |
| Pending playback transfer | PawPass coordinator | RAM only, bounded TTL |

Rules:

- Do not derive playback truth from a successful socket write. A receiver is
  playing only when the session, authority, heartbeat and transport evidence
  agree.
- Do not reconstruct receiver capabilities with invented defaults after a
  restart. Persist the last verified evidence, mark it stale and revalidate.
- Do not silently regenerate the Home root key. Missing key material is a
  fatal, explicit condition.
- Do not key persistent credentials by URL alone; use the stable Michi ID and
  update the endpoint after verified discovery.

## Concurrency and events

- Tokio multi-thread runtime sized by the configured resource profile.
- `broadcast` channels for server events and sync messages.
- WebSocket at `/api/v1/events` and SSE at `/api/v1/events/sse`; legacy
  `/api/ws` remains for older clients.
- A cancellation tree (`shutdown_token`, per-module tokens, job tokens and
  task handles) owns background work. Shutdown cancels and joins discovery,
  heartbeat, session and transfer workers.
- Per-module transition mutexes and a global-to-principal publication lock
  order protect state transitions.
- The server watchdog runs on a fixed tick and reports hung workers instead of
  blocking request handling.
- Mutating playback, queue and playlist operations require idempotency keys.

## Session lifecycle and recovery

**Playback.** The playback engine resolves a track to an output target, drives
a decoder and writes to the selected sink. The queue coordinator commits queue
mutations idempotently and rehydrates the queue on boot, degrading explicitly
when persisted state cannot be reconciled.

**Receivers.** A receiver session is created only after discovery/identity
verification and capability negotiation. A heartbeat supervisor classifies
terminal authority/session errors as immediate teardown and transient errors as
bounded retries. Session loss stops the transport, marks the sink unhealthy and
updates the playback projection; it never leaves a zombie "playing" state.

**Transfers.** Sync uploads use a finalization lease and recover incomplete
staging on startup. AirCat uses a durable journal (`INTENT` → `PUBLISHED_FILE` →
`INDEXED`) and reconciles it on boot. A staged AirCat file that cannot be
published on a read-only library root remains `IMPORT_PENDING`; it is not
reported as indexed.

**Discovery.** Whisker announcements are verified (signature, timestamp, nonce,
role/profile) before entering the Scent store. mDNS resolves endpoints; it does
not establish identity. Presence expires after the canonical window and never
deletes pairing credentials.

## Security architecture

- Ed25519 identity, Michi ID and signed presence.
- Argon2 password hashing for local users.
- TLS listener and SPKI pinning for Home/AirCat transport. Home and strict
  AirCat routes fail closed when TLS is unavailable.
- Bearer-token sessions, refresh tokens and revocation.
- Typed ACL scopes, presets and per-resource allowlists. Unmapped routes are
  denied by default; ACL store failures return an error rather than opening
  access.
- Permission requests, approval flows and grant revision conflicts.
- Rate limiting, bounded request bodies, idempotency keys and route-level
  authorization.
- SSRF protection for outbound ingest: private/link-local/ULA/IPv4-mapped
  ranges rejected, DNS pinned per hop and redirects handled explicitly.
- Audit log for security-relevant actions.

The API has three distinct trust surfaces: public discovery/health, authenticated
`/api/v1`, and legacy `/api/*` compatibility routes. They do not share the same
authorization rules; see [API.md](API.md).

## Data flows

### Scan

```text
Library roots → scanner → metadata (Lofty) → SQLite catalog
                              └→ artwork cache
```

### Direct stream

```text
Client → /api/v1/stream/:id → catalog lookup → path validation
       → Range resolution → file I/O → HTTP 200/206/416
```

### Transcode / HLS VOD

```text
Client → stream decision → FFmpeg plan → segmented/transcoded output
```

### Playback

```text
Controller → playback/queue API → playback engine → output resolver
                                             ├→ browser stream
                                             ├→ receiver session → RTP
                                             └→ room/chain fanout
```

### AirCat Push

```text
Propose → ADMITTED → RECEIVING (staging) → VERIFIED (size+SHA-256+audio probe)
        → COMMITTING (journal) → PUBLISHED | IMPORT_PENDING
```

### Sync

```text
Manifest exchange → chunk upload → SHA-256 verification → finalization
                  → state reconciliation (Lamport/epoch)
```

### Discovery

```text
Whisker signed announce → signature/nonce/freshness verification → Scent
mDNS resolution → endpoint candidates → /server/info identity check → trusted URL
```

## WebUI architecture

The WebUI is served by `michi-api` from `crates/michi-api/static/`:

```text
index.html
styles.css
app.js
i18n/{en,es,pt,de,fr,it,ru,zh,ja}.json
assets/ (logo, hero cat, PWA icons, Fluent icons)
```

It is a static single-page application with no separate build step. The server
provides cache-busted asset URLs and ETags. The UI consumes `/api/v1` for
authenticated operations and the public health/discovery endpoints for
bootstrap.

## Related documents

- [Architecture boundaries](ARCHITECTURE_BOUNDARIES.md)
- [State authority](STATE_AUTHORITY.md)
- [Distributed playback](DISTRIBUTED_PLAYBACK_BIBLE.md)
- [Autonomous playback](AUTONOMOUS_PLAYBACK.md)
- [API reference](API.md)
- [Michi Link](MICHI_LINK.md)
