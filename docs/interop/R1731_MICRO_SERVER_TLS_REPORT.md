# Michi Micro Server — TLS & WebSocket (`HTTPS` + `WSS`) Closure Report (`R1731_MICRO_SERVER_TLS_REPORT.md`)

## 1. P0 Audit Findings & Resolutions (Fase B)

| Component | State Before (`a1d04ec7`) | Defect / Risk | State After R1.7.3.1 Closure |
|---|---|---|---|
| **HTTPS Server Loop** (`apps/michi-server/src/main.rs`) | `hyper_util::server::conn::auto::Builder::new(...).serve_connection(io, svc)` without ALPN | **P0:** HTTP/1.1 `Upgrade: websocket` disabled on TLS listener; all `wss://` connections failed. | **`serve_connection_with_upgrades(io, svc)`** + explicit **`tls_cfg.alpn_protocols = vec![b"http/1.1".to_vec()]`** on `tokio-rustls` acceptor. |
| **WebSocket Client Crate** (`crates/michi-api/Cargo.toml`, `Cargo.lock`) | `tokio-tungstenite = "0.24"` (default features only: `connect`, `handshake`) | **P0:** Zero TLS features compiled into `tokio-tungstenite`; any `wss://` client connect failed. | **`tokio-tungstenite = { version = "0.24", features = ["rustls-tls-webpki-roots"] }`** (uses existing `rustls 0.23` + `ring`, zero native OpenSSL runtime dependency). |
| **Outbound Sync Peer URLs** (`crates/michi-api/src/lib.rs:2507`) | `format!("ws://{peer}/api/sync")` | Hardcoded cleartext `ws://` even when peer configured as `wss://` or `https://`. | Preserves `wss://` and maps `https://` → `wss://` cleanly; never downgrades `wss://` to `ws://`. |
| **Events WS Auth** (`crates/michi-api/src/routes/v1/events.rs`) | Required first-frame `{"token":"..."}` even when HTTP Upgrade carried valid `michi_web_session` cookie | **P0:** Browser WebUI over `wss://` with `HttpOnly` cookie connected and hung silently forever. | Extracts and validates `Cookie: michi_web_session` or `Authorization: Bearer` on upgrade handshake; falls back to first-frame `{"token":"..."}` for Link clients; enforces 2-second revocation check on all active sockets. |

## 2. TLS Configuration, Trust & Security Invariants

- **Certificate & Key Loading:** `MICHI_TLS_CERT_PATH` (`/config/tls/fullchain.pem`) and `MICHI_TLS_KEY_PATH` (`/config/tls/server.key`), validated via `validate_x509_for_home_tls`:
  - Cryptographic cert↔key match verified via `rustls::ServerConfig`.
  - Leaf validity window (`notBefore <= now <= notAfter`), X.509 v3 SAN matching `MICHI_PUBLIC_HTTPS_URL`, and EKU `serverAuth` enforced fail-closed.
  - RFC 7469 SPKI SHA-256 computed from leaf SubjectPublicKeyInfo (`sha256/<base64>`).
  - Chain ordering, CA `BasicConstraints`, and signatures verified cryptographically via `rustls-webpki`.
  - `android_default_trust_compatible` remains truthfully `false` (no false positive from private lab CA).
- **Zero Security Weakening:**
  - TLS is never disabled or silently degraded to HTTP (`403 TLS_REQUIRED` on cleartext HTTP for Home/AirCat/PIN admin endpoints, `503 TLS_NOT_CONFIGURED` if TLS listener is inactive).
  - No lab CA certificates or private keys are embedded in the binary or repository; runtime container includes Debian `ca-certificates` only.
  - Zero OpenSSL dependency on ZimaOS runtime (`rustls` + `ring` pure Rust TLS stack).

## 3. Real Non-Simulated Verification Evidence

1. **Rust Real TLS + WSS Integration Test (`s731_fase_b_real_https_and_wss_upgrade_with_rustls_client`):**
   - Live `tokio-rustls` TCP listener (`alpn = http/1.1` + `serve_connection_with_upgrades`) with generated ECDSA CA + leaf cert (`SAN IP:127.0.0.1`).
   - Real `tokio_tungstenite::connect_async_tls_with_config` (`Connector::Rustls` trusting ONLY test CA) upgrades `wss://127.0.0.1:<port>/api/v1/events` (`101 Switching Protocols`), authenticates via `Cookie: michi_web_session`, receives immediate `ServerStatus`, receives live zero-PIN `pairing_sessions_updated` broadcast upon HTTPS `POST /api/v1/pair/start`, and **rejects untrusted CA fail-closed**.
2. **Real Chromium Playwright HTTPS + WSS Browser E2E (`tests/e2e/test_r173_pairing_browser_e2e.py`):**
   - Live `michi-server` binary serving HTTPS + WSS on real ephemeral ports with lab CA.
   - Real Chromium connects `wss://127.0.0.1:<tls_port>/api/v1/events` using its `HttpOnly` cookie and **automatically renders the incoming 6-digit PIN in the DOM without clicking Refresh**.
3. **Real Docker Container HTTPS Smoke (`S731-T22` / `S731-T23`):**
   - Verified with `curl --cacert` (zero `curl -k`) on `https://127.0.0.1:<port>/health/ready`, `/api/v1/server/info`, `/api/v1/discovery/status`, unauthenticated `/api/v1/aircat/status` (`401`), and authenticated `/api/v1/aircat/status` (`200` with persistent `tls_spki_sha256`).
