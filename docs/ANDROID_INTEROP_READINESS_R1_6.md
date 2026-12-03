# Michi Micro Server — KILLCRITIC R1.6 Readiness & Zero-Configuration Discovery Runbook

> **HONESTY BOUNDARY**
> - **Michi Link (`main`)**: Frozen at `710cc1753ed2534883469d72981dbaf7f99b766f` (docs alignment over `7c5eef8` CI run `46150399392` 6/6 PASS).
> - **Michi Micro Server (`refactor/killcritic-interop-r1`, PR #26)**: Certified at R1.6 (Levels A, B, C, D).
> - **Michi Music Mobile (`master` @ `31fd1477e54242e2fbe0fd40ce4aadda8774166c`, read-only)**: `PARTIAL_IN_PROGRESS` (OpenCode is sole authorized implementer).
> - **`ANDROID_REAL_DEVICE_E2E = NOT_RUN`** — physical Android verification on LAN awaits OpenCode + physical phone execution (see Section 5).
> - **`ZIMAOS_ANDROID_PHYSICAL_E2E = NOT_RUN`** — physical ZimaOS hardware + physical Android verification awaits execution on real hardware (see Section 5).

---

## 1. Zero-Configuration Discovery Architecture (R16-01..R16-04)

Starting a fresh Michi Micro Server binds HTTP (`MICHI_PORT`, default `9090`) + SQLite + persistent Ed25519/BLAKE3 identity + Home Root, marks readiness, and immediately activates both LAN discovery publishers without requiring enrollment, pairing, TLS, or manual IP setup:

1. **Whisker UDP Multicast (`224.0.0.167:53318`)**:
   - Deterministic LAN IPv4 selection (`crates/michi-connect/src/interface_policy.rs`): prioritizes physical `Ethernet > Wi-Fi > LAN` and excludes `lo`, link-local `169.254.0.0/16`, Docker/VM bridges (`docker*`, `br-*`, `veth*`, `virbr*`, `cni*`, `podman*`, container `eth0` in `172.17-31/16`), and VPN/Tailscale (`tailscale*`, `wg*`, `tun*`, CGNAT `100.64.0.0/10`).
   - Per-interface `socket2` binding (`bind(iface_ip)` + `IP_MULTICAST_IF(iface_ip)` + `TTL=2` + `MULTICAST_LOOP=true`) guarantees `announce.host == UDP source IP`, natively satisfying Android `LinkAnnounceSourceBindingPolicy`.
   - Fast bootstrap burst (`0s`, `2s`, `5s`) achieves `< 5s` LAN detection; steady state uses `30s ± 2s` identity-seeded deterministic jitter (`90s` peer offline timeout).
   - Automatically detects LAN IP or `tls_ready` transitions and refreshes mDNS + Whisker capabilities.

2. **mDNS / DNS-SD (`_michi-link._tcp.local.`)**:
   - Single-daemon idempotent lifecycle (`MichiConnect::announce_mdns_with_config`, zero leaked daemons, zero duplicate registrations).
   - Collision-safe instance name `Michi Micro Server (<8-char-michi_id>)`, clean `.local.` hostname, explicit selected LAN IPv4 addresses (never `.enable_addr_auto()`).
   - Normative secret-free TXT properties validated against `vendor/michi-link/schemas/mdns-txt-record.schema.json` and `michi_identity::MdnsTxtRecord`.
   - Clean service unregistration and daemon shutdown on `SIGINT`/`SIGTERM`.

3. **Public Unauthenticated Identity & Diagnostics (`R16-06`)**:
   - `GET /api/v1/server/info` — public identity + `device_type`, `ready`, `tls_ready`, `tls_port`, `discovery`.
   - `GET /api/v1/capabilities` — public runtime capabilities.
   - `GET /api/v1/discovery/status` — public publisher diagnostics (`discovery-diagnostics.schema.json`), including `bridge_isolation_detected` and operator `warnings` (zero secrets).
   - Lightweight Discovery Readiness panel in WebUI (`index.html` + `app.js`) backed directly by `/api/v1/discovery/status`.

---

## 2. Deployment Topologies (Docker / ZimaOS / CasaOS — R16-05)

| File | Network Mode | Zero-Config LAN Multicast & mDNS | `privileged` | Notes |
| --- | --- | --- | --- | --- |
| `docker-compose.yml` | `network_mode: host` | **YES** (Whisker + mDNS work directly on host LAN NICs) | **NO** | Default recommended LAN topology; healthcheck `/health/ready` |
| `casaos/docker-compose.zimaos.yml` | `network_mode: host` | **YES** | **NO** | ZimaOS standard package; includes `MICHI_TLS_PORT` & `MICHI_PUBLIC_HTTPS_URL` |
| `casaos/docker-compose.casaos.yml` | `network_mode: host` | **YES** | **NO** | Updated from bridge to `host` in R1.6 for automatic LAN discovery |
| `zimaos-store/Apps/MichiMicroServer/docker-compose.yml` | `network_mode: host` | **YES** | **NO** | Validated by `scripts/build_zimaos_store.py` |
| `docker-compose.bridge.yml` | `bridge` (`ports: 9090, 9443`) | **NO** (Docker bridge drops LAN multicast/mDNS) | **NO** | Explicitly documented non-multicast topology; server sets `bridge_isolation_detected: true` in `/api/v1/discovery/status`; use manual URL/QR or `MICHI_ADVERTISE_HOST` |

> **Image Publication Honesty**: `docker-compose*.yml` references `ghcr.io/pitydah/michi-micro-server:latest` (or local `build: .`). Locally certified Docker builds use `docker build` from this branch — do NOT assume R1.6 changes are published to GHCR until a release tag / merge workflow publishes the image.
>
> **Level C Real Docker Certification Evidence (`Dockerfile` `rust:${RUST_VERSION}-bookworm` → `debian:bookworm-slim`)**:
> - `--network host` (no `--privileged`), `MICHI_PORT=19090`: external host `michi-discovery-probe` discovered the container in **`1838 ms`** (`host=192.168.31.224:19090`, excluding `docker0`/`br-*`/`lo`), `mdns_txt_valid=true`, `http_info_ok=true`, `http_identity_verified=true`, `http_capabilities_ok=true`, `http_discovery_status_ok=true`, `duplicates_detected=0`, `bridge_isolation_detected=false`, `whisker.announces_sent=3`.
> - `docker restart` continuity: `michi_id` persisted identically, `michi_home_id` persisted identically, `server_boot_id` rotated (`1498274c-...` → `12451ece-...`).
> - `--network bridge` (`-p 19091:19091`): server detected `172.17.0.3` as `excluded_docker_bridge_container_eth0`, reported `bridge_isolation_detected: true`, and surfaced actionable operator guidance in `/api/v1/discovery/status`.

---

## 3. Running `michi-discovery-probe` on CachyOS (Fish Shell — R16-12)

From any Linux machine on the same LAN (e.g., CachyOS with **Fish shell**), verify real zero-configuration discovery without manual IP input or credentials:

```fish
# Navigate to michi-micro-server repository
cd ~/michi-micro-server

# Run live LAN discovery probe (Markdown output, 8s window)
cargo run --package michi-connect --bin michi-discovery-probe -- --timeout 8 --format markdown

# Or machine-readable JSON output for automation / bug reports
cargo run --package michi-connect --bin michi-discovery-probe -- --timeout 8 --format json

# Fail-fast CI/LAN gate expecting a specific persistent michi_id
set -lx TARGET_MID "<43-char-michi-id>"
cargo run --package michi-connect --bin michi-discovery-probe -- --timeout 10 --format markdown --expect-michi-id $TARGET_MID
```

### Linux Desktop Firewall Note (CachyOS `ufw`)

- **mDNS (`224.0.0.251:5353/udp`)** is permitted by default on CachyOS and resolves `_michi-link._tcp.local.` in `< 1s` without any firewall changes.
- **Whisker UDP (`224.0.0.167:53318/udp`)** inbound packets on a firewalled Linux desktop client may be blocked locally by `ufw`/`firewalld`. If `michi-discovery-probe` resolves the server via mDNS while showing `whisker_packets_seen: 0`, allow inbound UDP 53318 on your desktop probe host:

```fish
sudo ufw allow 53318/udp
```

---

## 4. Hardening Closures Preserved & Added in R1.6

- **R16-07 (Home Auth & QR Origin Closure)**:
  - `michi_home_*` sessions are RAM-only per server instance and audience-bound (`server_michi_id`); a token minted by Server A is unconditionally rejected (`401`) by Server B even within the same Home Root.
  - Legacy `POST /api/v1/pair/qr` enforces full `(scheme, host, port)` validation and NEVER trusts `MICHI_CORS_ORIGIN`.
- **R16-08 (Queue Coherent Snapshot & Degraded Controls)**:
  - `ActiveQueueCoordinator` uses an `RwLock` barrier: `GET /api/v1/queue` acquires a shared read lock so concurrent mutations (`reorder`, `add-next`, `delete`, `jump`, `transfer`) never expose torn snapshots.
  - When `queue_degraded == true`, queue-dependent operations (`repeat`, `shuffle`, `play`, `next`, `previous`) fail closed with `503 QUEUE_DEGRADED`, while innocuous controls (`pause`, `stop`, `set_volume`, `mute`, `unmute`) remain operational until `POST /api/v1/queue/reconcile`.
- **R16-09 (AirCat Session Policy)**:
  - Mid-stream revocation aborts active downloads immediately (`403 MEMBER_REVOKED`).
  - Session expiry (`michi_home_*` TTL) allows an already-authorized HTTP response stream to complete unless revoked, while rejecting any new `Range`/`If-Range` resume or `/manifest`/`/authorize` request with `401` so Mobile re-authenticates cleanly before resuming.
- **R16-10 (Ecosystem Peer Discovery)**:
  - Observed `michi-mobile`, `michi-music-player`, `michi-stream-*`, and peer `michi-micro-server` announces are tracked in `ecosystem_peers` with orthogonal booleans (`discovered`, `reachable`, `verified`, `home_member`, `authenticated`, `receiver_available`, `controller_available`) without polluting `ReceiverRegistry`.

---

## 5. Level E Physical Acceptance Runbook (`ANDROID_REAL_DEVICE_E2E` & `ZIMAOS_ANDROID_PHYSICAL_E2E` — Currently `NOT_RUN`)

To promote Level E from `NOT_RUN` to verified on real physical hardware:

1. **Deploy Micro Server on Physical ZimaOS** using `casaos/docker-compose.zimaos.yml` (`network_mode: host`, persistent `/DATA/AppData/michi-micro-server/{config,cache}`).
2. **Verify from CachyOS LAN Host (Fish)**:
   ```fish
   cargo run --package michi-connect --bin michi-discovery-probe -- --timeout 10 --format markdown
   ```
   Confirm `< 10s` detection, `http_identity_verified: true`, `bridge_isolation_detected: false`, and zero duplicate endpoints.
3. **Verify from Physical Android Phone (Same Wi-Fi/LAN, AP Isolation OFF)**:
   - Open Michi Music Mobile discovery screen (no manual IP entered).
   - Confirm server appears automatically in `< 10s` via Whisker UDP (`224.0.0.167:53318`) and/or `NsdManager` (`_michi-link._tcp.`).
   - Confirm fresh-server discovery succeeds even before TLS is configured (`tls_ready: false`), while Home/AirCat stays locked until TLS is enabled.
4. **Enable HTTPS/TLS** (Caddy/Traefik Let's Encrypt OR CA-chained `/config/tls.crt` + `/config/tls.key` + `MICHI_PUBLIC_HTTPS_URL`), scan `AirCatTrustedEnrollmentQr`, approve enrollment in WebUI, authenticate via Home mutual auth, test Michi Control (`jump` by `queue_item_id`, `add-next`, `mute`/`unmute`) and AirCat lossless download + `Range` resume.
5. **Restart ZimaOS Container**: confirm Mobile sees same `michi_id`/`michi_home_id`, detects new `server_boot_id`, re-authenticates cleanly with persisted membership (no re-enrollment), and verify revocation immediately blocks playback/AirCat.
