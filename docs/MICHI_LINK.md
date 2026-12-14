# Michi Link

Michi Link is the stable interoperability contract between Michi Micro Server
and native clients such as Michi Music Player and future Michi clients.

Michi Micro Server is an **implementation** of the contract. The canonical
contract and its identity primitives live in the vendored Michi Link project;
Micro Server does not modify the contract unilaterally.

> `/api/v1` is the contract surface for native clients. Legacy `/api/*` routes
> remain for older clients and are not the preferred integration path.

## What is stable

The stable core covers discovery, identity, catalog access and streaming:

| Method | Path | Auth | Purpose |
| --- | --- | --- | --- |
| GET | `/api/v1/server/info` | No | Server identity, version, API version and capabilities |
| GET | `/api/v1/capabilities` | No | Capability maturity/evidence projection |
| GET | `/api/v1/status` | No | Public health/status |
| GET | `/api/v1/library/stats` | Bearer | Library summary |
| GET | `/api/v1/tracks` | Bearer | Paginated catalog |
| GET | `/api/v1/tracks/:id` | Bearer | Track metadata |
| GET | `/api/v1/search` | Bearer | Search |
| GET | `/api/v1/stream/:id` | Bearer | Range streaming |
| GET | `/api/v1/playlists` | Bearer | Playlist access |
| GET | `/api/v1/events` | Bearer | Realtime events (WebSocket) |

The broader v1 surface is documented in [API.md](API.md). It includes pairing,
Home, ACL, playback, queue, handoff, receivers, rooms, AirCat, Sync, Hub,
settings, backup and diagnostics. Not every route is part of the frozen Link
contract yet; the capability projection is the authoritative way for clients to
discover what the server supports.

## Server identity

Two identifiers are different:

- `server_id` is a persisted UUID generated on first startup and stored under
  `{MICHI_CONFIG_PATH}/server_id`. It is stable across restarts and lets a client
  detect that it is talking to a different server instance.
- **Michi ID** is the cryptographic identity derived from the server's Ed25519
  key material. It is used for signed presence, pairing and Home trust.

Example `server/info` projection (fields are capability-driven, not a fixed
literal):

```json
{
  "name": "Michi Micro Server",
  "server_id": "550e8400-e29b-41d4-a716-446655440000",
  "version": "1.0.0-rc.4",
  "api_version": "v1",
  "auth": { "required": true },
  "features": {
    "library": true,
    "search": true,
    "streaming": true,
    "web_ui": true,
    "playlists": true,
    "artwork": true,
    "sync": true,
    "transcoding": true,
    "websocket": true,
    "playback": true,
    "queue": true,
    "receivers": true,
    "rooms": true,
    "multiroom": true,
    "events": true,
    "token_refresh": true,
    "aircat_original_v1": true
  }
}
```

Clients must not assume a feature is absent simply because their build predates
it, and must not assume every advertised server feature is fully adopted by every
client. The `multiroom` flag refers to room-group routing, not to a synchronized
hardware multiroom certification.

## Capability negotiation and gating

- Capability flags are additive. A client should ignore unknown flags.
- An absent flag means **unknown**, not `false`.
- `features.pair_start_v1` is intentionally **not advertised** while the
  inter-repository sign-off remains `SIGNOFF_PENDING`. The pairing endpoints are
  implemented; the capability flag is a contract decision, not a code accident.
- `features.aircat_original_v1` and `features.home_tls_spki_pinned` are
  advertised only when the corresponding configuration is real.
- A client that sees a non-boolean or malformed capability should treat it as
  `contract_mismatch`, not silently coerce it.

## Discovery

Discovery has two layers:

1. **Whisker multicast** at `224.0.0.167:53318`. Signed announcements are
   verified for signature, timestamp, nonce, role and service profile before
   entering the Scent presence store.
2. **mDNS** for endpoint resolution (`_michi-link._tcp.local`). mDNS provides
   endpoint candidates, not identity. A resolved endpoint is trusted only after
   `GET /api/v1/server/info` returns the same Michi ID as the signed presence.

Presence expires after the canonical window (90 seconds without a valid signed
announcement). Expiry marks the peer offline; it does not delete pairing
credentials. Endpoint changes (DHCP) update the endpoint for the same Michi ID.

Host networking is recommended for Docker. Bridge NAT breaks multicast and mDNS
unless the environment provides explicit forwarding.

## Pairing

Pairing establishes a device relationship; discovery alone does not grant
access.

| Method | Path | Notes |
| --- | --- | --- |
| POST | `/api/v1/pair/start` | Start a pairing session; bounded body, 10/min/IP |
| POST | `/api/v1/pair/confirm` | Confirm the PIN; bounded sessions and nonce anti-replay |
| POST | `/api/v1/pair/qr` | Generate a Home QR (admin, TLS) |
| GET | `/api/v1/pair/qr/:code/status` | QR claim status |
| POST | `/api/v1/pair/qr/:code/claim` | Claim a QR |
| GET | `/api/v1/pair/qr/:code/svg` | QR image |
| GET | `/api/v1/pair/sessions` | List sessions (admin) |
| POST | `/api/v1/pair/sessions/:id/cancel` | Cancel a session (admin) |

The WebUI exposes a guided flow: Discover → Method → Verify → Approve →
Permissions. The “Active” step is gated on an actual active, non-revoked Home
member, not on the existence of a QR alone.

A self-signed TLS certificate may require a trusted CA or a debug build with the
lab CA on Android. Document that operational requirement instead of silently
downgrading to cleartext.

## Sessions, tokens and permissions

- Pairing creates a device credential; authenticated sessions use bearer tokens.
- Refresh tokens are available through `/api/v1/auth/session/token/refresh`.
- Revocation is explicit (`/api/v1/devices/revoke` and Home revocation flows).
- Scoped permissions use typed scopes and presets. A grant can further restrict
  resources (playlists, outputs, rooms, destination roots, AirCat assets).
- Unknown scopes, unknown resource keys and malformed allowlists fail closed.
- Home membership is not the same as an administrator grant. An authorized device
  can have a narrow scope without Home membership.

## Home authority

The Home root authority is persisted under `/config` and is never silently
regenerated. Loss of the key is an explicit fatal condition, because regenerating
it would invalidate trust established with paired devices.

Home enrollment and strict AirCat routes require TLS. When TLS is not configured
or a trusted proxy is not validated, they return `TLS_NOT_CONFIGURED` or
`TLS_REQUIRED` rather than falling back to cleartext.

## Errors

`/api/v1` errors:

```json
{
  "error": {
    "code": "TRACK_NOT_FOUND",
    "message": "Track not found"
  }
}
```

Common codes include `TRACK_NOT_FOUND`, `INVALID_ID`, `NOT_FOUND`, `FORBIDDEN`,
`BAD_REQUEST`, `STALE_CURSOR`, `GRANT_REVISION_CONFLICT`, `TLS_REQUIRED`,
`TLS_NOT_CONFIGURED` and `INTERNAL_ERROR`.

## Versioning policy

- `/api/v1` is the stable integration surface. Breaking changes require a new
  API version.
- Legacy `/api/*` routes are compatibility surfaces; they are not the Michi Link
  contract.
- Capability flags and additive fields are preferred over breaking changes.
- The contract's canonical pin is defined by the vendored `vendor/michi-link`
  submodule and `crates/michi-link/src/version.rs`. Do not copy a commit hash into
  client code without checking both.
- The W3C-style `api_version` string is the contract version; internal
  workstream labels (R1.7.3.2, K22-R4) are not.

## Related documents

- [API reference](API.md)
- [Client integration spec](CLIENT_INTEGRATION_SPEC.md)
- [Architecture](ARCHITECTURE.md)
- [Project status](PROJECT_STATUS.md)
