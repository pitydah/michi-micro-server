# Discovery & Provisional Trust Rules (R1.6 — Zero-Configuration Discovery)

## 1. Zero-Configuration Discovery Transports Advertised by Michi Micro Server

A fresh installation of Michi Micro Server is **automatically discoverable on a supported LAN without manual IP configuration, enrollment, pairing, or authentication**:

1. **Whisker UDP Multicast (Production Announcer — R16-02)**:
   - Group: `224.0.0.167`, Port: `53318`
   - Payload: JSON matching `vendor/michi-link/schemas/discovery-announce.schema.json`
   - Signed with the server's persistent Ed25519 key (`michi_id`, `public_key`, `signature`, `michi_home_id`, `host`, `port`, `roles`, `features`).
   - **Bootstrap burst + steady jitter**: Immediately broadcasts at `0s`, `2s`, `5s` once HTTP listener + SQLite are ready (targeting `< 5s` LAN detection), then every `30s ± 2s` deterministic identity-seeded jitter (`90s` peer offline TTL).
   - **Per-interface `IP_MULTICAST_IF` & source binding**: Binds each send socket to the exact selected LAN IPv4 address (`Ethernet > Wi-Fi > LAN`), excluding Docker bridges (`docker0`, `br-*`, `veth*`), VPN/Tailscale (`tailscale*`, `wg*`, `100.64.0.0/10`), link-local, and loopback so `announce.host == UDP source IP` (natively satisfying Android `LinkAnnounceSourceBindingPolicy`).
   - **Dynamic IP & TLS refresh**: Automatically detects LAN IP or `tls_ready` changes and re-publishes mDNS + updates Whisker feature flags without requiring server restart.

2. **mDNS / DNS-SD (Idempotent Single-Daemon Publisher — R16-03)**:
   - Service type: `_michi-link._tcp.local.`
   - Instance name: collision-safe `Michi Micro Server (<8-char-michi_id>)` with explicit selected LAN IPv4 addresses (never `.enable_addr_auto()` advertising `docker0`/`172.17.0.1` or Tailscale IPs).
   - **Normative secret-free TXT records** (`vendor/michi-link/schemas/mdns-txt-record.schema.json`, enforced by `michi_identity::MdnsTxtRecord`):
     - `identity_scheme=ed25519-blake3-v1`
     - `michi_id=<43-char-base64url>`
     - `public_key=<43-char-base64url>`
     - `api_version=v1`
     - `service=michi-micro-server`
     - `device_type=server`
     - `version=<semver>`
     - `roles=music_server,library_host,playback_host`
     - `michi_home_id=<43-char-base64url>` (optional)
     - `server_boot_id=<uuid-v4>` (optional)
     - `tls_ready=true|false`
     - `tls_port=<port>` (only when `tls_ready=true`)
     - `capabilities=<csv>` (bounded, secret-free)
   - **Zero secrets guaranteed**: `token`, `session_token`, `claim_token`, `password`, `secret`, `private_key`, `pin` are strictly forbidden at both schema and Rust publisher layers.
   - **Clean shutdown**: Unregisters service and shuts down the single `ServiceDaemon` on `SIGINT`/`SIGTERM`.

3. **Public Unauthenticated Identity & Diagnostics Endpoints (R16-06)**:
   - `GET /api/v1/server/info` — public, unauthenticated; includes `device_type`, `ready`, `tls_ready`, `tls_port`, and `discovery { whisker_enabled, mdns_enabled, multicast_group, multicast_port, mdns_service_type }` (`server-info.schema.json`).
   - `GET /api/v1/capabilities` — public, unauthenticated runtime feature list.
   - `GET /api/v1/discovery/status` — public, unauthenticated publisher diagnostics (`discovery-diagnostics.schema.json`): Whisker/mDNS status, evaluated interfaces, `advertised_addresses`, `bridge_isolation_detected`, and actionable `warnings` (zero secrets).

4. **Manual URL / Trusted QR Fallback**:
   - Direct LAN IP/hostname entry or scanning `AirCatTrustedEnrollmentQr` (`michi.aircat.home.enrollment.v1`) when AP isolation or routed subnets block multicast.

## 2. Provisional-Until-Verified Rule (CRITICAL)

- Any LAN announcement (UDP multicast or mDNS) is **STRICTLY PROVISIONAL**.
- Mobile MUST NEVER transmit bearer tokens, admin credentials, or Home auth material to a discovered IP until:
  1. Ed25519 signature on `Announce` verifies (for Whisker) AND `BLAKE3(public_key) == michi_id`.
  2. `GET /api/v1/server/info` returns matching `michi_id`, `public_key`, `identity_scheme == "ed25519-blake3-v1"`, and `michi_home_id`.
  3. For Home/AirCat operations, connection switches to `pinnedBaseUrl` verified with X.509 + SPKI pin (`tlsSpkiSha256`).
- A fresh server with `tls_ready: false` IS discoverable and inspectable via `/api/v1/server/info`, `/api/v1/capabilities`, and `/api/v1/discovery/status`, while Home/AirCat routes remain fail-closed (`503 TLS_NOT_CONFIGURED` / `403 TLS_REQUIRED`) until HTTPS is configured.

## 3. Orthogonal Ecosystem Peer States & ML-006 Client Presence (R1.7.1 / R1.7.2)

Michi Micro Server tracks observed LAN peers across all roles (`michi-mobile`, `michi-music-player`, `michi-stream-*`, peer `michi-micro-server`) in `ecosystem_peers` (bounded to `MAX_ECOSYSTEM_PEERS = 1024`) with strictly orthogonal fields:
- `discovered`, `endpoint_advertised` (whether the peer advertised an `host:port`), `reachable` (verified HTTP reachability — always `false` for `serverless_client` / unprobed UDP announces), `verified`, `home_member` (nullable when revocation/membership DB is degraded — fail-closed), `authenticated`, `revoked` (nullable when degraded), `receiver_available`, `controller_available`, `presence_generation`, `signed_timestamp_ms`.
- **ML-006 Serverless Mobile Presence (`client_presence`)**: Mobile advertises foreground-only signed presence without binding an HTTP server (`endpoint_mode: "serverless_client"`, `endpoint_advertised: false`, `reachable: false`, `receiver_available: false`). Temporal ordering per `michi_id` is enforced deterministically via `michi_identity::evaluate_client_presence_order`: strictly higher `presence_generation` advances state; same generation requires strictly greater `timestamp_ms`; lower generation is rejected unless the previous generation expired or a legitimate restart/storage-wipe occurred (`timestamp_ms >= last_signed_ts + 15_000` with `new_gen == 1` or `15s` past last receipt). Nonce replay is rejected, and `ReceiverRegistry` is never polluted.

## 4. Android, Linux Firewall & Docker Deployment Caveats

- **Android UDP Multicast**: Acquire `WifiManager.MulticastLock` ONLY while the discovery screen is active (release in `onStop()` to preserve battery); verify `CHANGE_WIFI_MULTICAST_STATE` permission in `AndroidManifest.xml`.
- **Android mDNS / NSD**: Android `NsdManager` (`_michi-link._tcp.`) works reliably even on networks or Linux hosts where custom UDP ports are filtered. Queue `resolveService` calls serially on older API levels and validate `BLAKE3(public_key) == michi_id` from TXT records before HTTP verification.
- **Linux Desktop Firewall (e.g., CachyOS `ufw`)**: mDNS (`224.0.0.251:5353/udp`) is typically permitted by default, while inbound Whisker (`53318/udp`) on a Linux client host may require `sudo ufw allow 53318/udp`. Use `michi-discovery-probe` to diagnose both transports in one pass.
- **Docker Host vs Bridge Network (R16-05)**:
  - **Recommended zero-config LAN topology**: `network_mode: host` (default in `docker-compose.yml`, `casaos/docker-compose.zimaos.yml`, `casaos/docker-compose.casaos.yml`, and `zimaos-store/Apps/MichiMicroServer/docker-compose.yml`) — zero `--privileged` required; enables real LAN Whisker multicast and mDNS out of the box.
  - **Bridge topology (`docker-compose.bridge.yml`)**: Docker bridge blocks LAN multicast/mDNS; the server detects this automatically (`bridge_isolation_detected: true` in `/api/v1/discovery/status`) and emits an explicit operator warning to switch to `network_mode: host` or use manual URL / QR.
- **QR Origin Security (R16-07)**: Legacy QR (`POST /api/v1/pair/qr`) enforces full `(scheme, host, port)` validation against this server's real NIC IPs, real advertised `.local` hostnames, loopback, active HTTP/TLS ports, and explicit operator allowlists (`MICHI_PUBLIC_URL`, `MICHI_PUBLIC_HTTPS_URL`, `MICHI_ALLOWED_QR_HOSTS`, `MICHI_ADVERTISE_HOST`, `MICHI_TAILSCALE_HOST`). `MICHI_CORS_ORIGIN` is NEVER accepted as origin proof.
