# Contract Index (R1.7.2 Locked)

All schemas and signed golden vectors below live in the pinned `vendor/michi-link` submodule (`c21692c8a47e6d141df8d3a26fed619a1cc531ff`, CI run `46214512743` 6/6 PASS). **Do not duplicate or re-sign vectors** — consume directly from `vendor/michi-link`.

## 1. Normative Contract Document & Rust Reference

- `vendor/michi-link/docs/CONTRACT_FREEZE_R1_7.md` (R1.7 normative contract freeze: mandatory vs optional contracts, capability negotiation, identity verification ladder, nullability, and legacy boundary).
- `vendor/michi-link/docs/UNIVERSAL_DISCOVERY_CONTRACT.md` (R1.6/R1.7 universal discovery contract: Whisker UDP multicast `224.0.0.167:53318`, optional fast discovery probe, mDNS `_michi-link._tcp.local.`, secret-free TXT schema, endpoint PoP, Docker host vs bridge, diagnostics, and ecosystem roles).
- `vendor/michi-link/docs/MICHI_INTEROP_CONTRACT.md` (normative v1 interop rules, versioning policy, volume grammar, Home Roster v1, queue coordinator, QR origin policy).
- `vendor/michi-link/crates/michi-identity/src/discovery.rs` (normative Whisker discovery engine, `MDNS_SERVICE_FQDN`, `ALLOWED_MDNS_TXT_KEYS`, and `MdnsTxtRecord` fail-closed validator).
- `vendor/michi-link/crates/michi-identity/src/home.rs` (normative byte-exact Home crypto transcript constants & builders).
- `vendor/michi-link/crates/michi-identity/src/aircat.rs` (normative `MICHI-AIRCAT-GRANT-V1` length-prefixed canonical bytes).
- `vendor/michi-link/crates/michi-identity/src/types.rs` (canonical `HomeDeviceRosterDto`, `HomeDeviceRosterEntry`, and R1.5 queue/precondition DTOs).

## 2. Authoritative JSON Schemas (`vendor/michi-link/schemas/`)

| Domain | Schema File | Live Server Endpoint |
| --- | --- | --- |
| Server Identity, Readiness & Discovery Summary | `server-info.schema.json` (R1.6 additive `device_type`, `ready`, `tls_ready`, `tls_port`, `discovery`; `server_boot_id`) | `GET /api/v1/server/info` |
| Discovery Announce | `discovery-announce.schema.json` | UDP `224.0.0.167:53318` |
| mDNS / DNS-SD TXT Record (R1.6, zero secrets) | `mdns-txt-record.schema.json` | mDNS `_michi-link._tcp.local.` |
| Discovery Publisher Diagnostics (R1.6, zero secrets) | `discovery-diagnostics.schema.json` | `GET /api/v1/discovery/status` |
| Whisker Fast Discovery Probe (R1.7 optional, anti-amp) | `discovery-probe.schema.json` | UDP `224.0.0.167:53318` |
| Endpoint Identity Proof-of-Possession (R1.7 optional) | `identity-proof-request.schema.json`, `identity-proof-response.schema.json` | `POST /api/v1/identity/prove` |
| Serverless Mobile / Client Presence (`ML-006`, R1.7.1/R1.7.2) | `client-presence.schema.json` | UDP `224.0.0.167:53318` (`type: "client_presence"`, max 2048 B) |
| Home Identity | `michi-home.schema.json` | `GET /api/v1/home/info` |
| Home Membership (`desktop` + `player` aligned) | `michi-membership.schema.json` | Enrollment status / Auth / Roster |
| Home Device Roster (v1 complete, `ML-001`) | `home-device-roster.schema.json` | `GET /api/v1/home/roster` |
| Home Revocation | `home-device-revocation.schema.json` | `GET /api/v1/home/revocations`, `POST /api/v1/home/revoke` |
| Enrollment Challenge Req/Resp | `home-enrollment-challenge-request.schema.json`, `home-enrollment-challenge-response.schema.json` | `POST /api/v1/home/enrollment/challenge` |
| Enrollment Request (`desktop` + `player` aligned) | `home-enrollment-request.schema.json` | `POST /api/v1/home/enrollment/request` |
| Enrollment Status | `home-enrollment-status-response.schema.json` | `GET /api/v1/home/enrollment/{request_id}/status` |
| Device Auth Challenge Req/Resp | `device-auth-challenge-request.schema.json`, `device-auth-challenge-response.schema.json` | `POST /api/v1/auth/challenge` |
| Device Auth Session Req/Resp | `device-auth-session-request.schema.json`, `device-auth-session-response.schema.json` | `POST /api/v1/auth/session` |
| AirCat TLS Status | `aircat-tls-status.schema.json` | `GET /api/v1/aircat/status` |
| AirCat Enrollment QR | `aircat-enrollment-qr.schema.json` | `GET /api/v1/aircat/enrollment-qr` |
| AirCat Manifest | `aircat-manifest.schema.json` | `GET /api/v1/aircat/manifest` |
| AirCat Grant Request | `aircat-grant-request.schema.json` | `POST /api/v1/aircat/authorize` |
| AirCat Signed Grant | `aircat-signed-grant.schema.json` | `POST /api/v1/aircat/authorize` response & `X-Michi-AirCat-Grant` |
| Playback Control (R1.5 parity + strict vol) | `playback-control.schema.json` | `POST /api/v1/playback/control` |
| Playback State (R1.5 lifecycle + nullable + mute) | `playback-state.schema.json` | `GET /api/v1/playback/state` |
| Queue Snapshot & Mutators (R1.5 atomic + preconditions) | `queue.schema.json`, `queue-add-request.schema.json`, `queue-jump-request.schema.json`, `queue-reorder-request.schema.json`, `queue-transfer.schema.json` | `/api/v1/queue*` |
| Queue Repeat & Shuffle Responses (canonical + aliases) | `queue-repeat-response.schema.json`, `queue-shuffle-response.schema.json` | `POST /api/v1/queue/repeat`, `POST /api/v1/queue/shuffle` |
| Legacy Pairing | `pair-start.schema.json`, `pair-start-response.schema.json`, `pair-confirm.schema.json`, `pair-confirm-response.schema.json`, `qr-pairing.schema.json` | `/api/v1/pair/*` |
| Error Envelope (incl. R1.5 conflict codes) | `error.schema.json` | All 4xx/5xx API responses |

## 3. Canonical Golden Vectors (`vendor/michi-link/tests/vectors/`)

- `tests/vectors/interop/micro-mobile-interop-vectors.json` — Immutable v1 Ed25519 identity, Home Membership, enrollment PoP, mutual device auth, and AirCat grant golden vectors.
- `tests/vectors/interop/r15-queue-playback-vectors.json` — R1.5 queue (`jump` by `queue_item_id`, `add-next`, `after_item_id`, preconditions), playback control parity (`resume`, `play`+`track_id`, `shuffle`, `repeat`, `mute`/`unmute`), repeat/shuffle canonical responses, desktop membership, and negative rejection vectors.
- `tests/vectors/interop/r16-universal-discovery-vectors.json` — R1.6 valid/invalid mDNS TXT records (secret-key rejection, BLAKE3 binding), `server/info` with and without TLS, and `discovery/status` diagnostics vectors.
- `tests/vectors/interop/r17-closure-vectors.json` — R1.7 deterministic signed Ed25519 golden vector for `POST /api/v1/identity/prove` (`michi-link-endpoint-proof-v1`) and valid/invalid Whisker fast-discovery probes.
- `tests/vectors/interop/ml006-client-presence-vectors.json` — R1.7.1/R1.7.2 deterministic signed Ed25519 golden vectors for `ML-006` serverless Mobile presence (incl. Unicode/escapes, `endpoint_client`, canonicalization rules, and temporal ordering test cases).
- `tests/vectors/aircat/aircat-golden-v1.json`, `aircat-golden-v1.manifest.json`, `aircat-golden-v1.receipt.json` — AirCat Strict v1 manifest SHA-256, signed grant, and receipt vectors.
- `tests/vectors/generated/announce-micro.generated.json` — Canonical signed UDP multicast announce for Michi Micro Server.

## 4. Compatibility & Versioning Rules (v1 Frozen)

- All R1.5 changes are strictly additive or tightening of contradictory/invalid inputs (never breaking valid v1 payloads or Mobile's existing `HomeAuthCryptoTest` vectors).
- Clients MUST ignore unknown additive JSON fields on response objects.
- Canonical signed byte domains (`michi-link-membership-v1`, `michi-link-home-enrollment-pop-v1`, `michi-link-device-auth-v1`, `michi-link-server-auth-v1`, `michi-link-revocation-v1`, `MICHI-AIRCAT-GRANT-V1`) are **immutable** across all v1.x releases and automatically enforced by `crates/michi-api/tests/interop_r1_5_tests.rs::test_r15_01_crypto_docs_match_normative_michi_identity_constants_and_vectors`.
