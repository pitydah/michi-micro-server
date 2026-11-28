# Michi Micro Server — Installation, TLS, Lab & Upgrade Runbook (R1.7)

---

## 1. Zero-Configuration Production Installation (ZimaOS / CasaOS / Linux Docker)

### Recommended Topology: `network_mode: host` (NO `--privileged`)

1. **Docker Compose (Linux)**: use [`docker-compose.yml`](../docker-compose.yml) (`network_mode: host`, persistent `/config`, `/cache`, `/music:ro`, healthcheck `/health/ready`).
2. **ZimaOS**: use [`casaos/docker-compose.zimaos.yml`](../casaos/docker-compose.zimaos.yml) or the generated App Store package under `zimaos-store/Apps/MichiMicroServer/` (`dist/`).
3. **CasaOS**: use [`casaos/docker-compose.casaos.yml`](../casaos/docker-compose.casaos.yml) (`network_mode: host`).
4. **Bridge Topology (Limited / No Multicast)**: [`docker-compose.bridge.yml`](../docker-compose.bridge.yml) is supported only with explicit manual URL / QR onboarding (`MICHI_ADVERTISE_HOST=<lan_ip>`). The server automatically sets `bridge_isolation_detected: true` in `GET /api/v1/discovery/status` so operators never misdiagnose Docker bridge NAT as an Android bug.

> **GHCR Image Publication Honesty**: Do NOT assume `ghcr.io/pitydah/michi-micro-server:latest` contains R1.7 until PR #26 is merged and the release workflow publishes a new digest. Until then, build an immutable SHA-tagged image directly from this branch using Section 2.

---

## 2. Building an Immutable SHA-Tagged OCI Release Candidate Image (R17-10)

```fish
cd ~/michi-micro-server

# Build immutable OCI image (labels: git revision, contract pin, build timestamp)
# Add --export-tar to generate an offline-importable tarball for ZimaOS (`docker load -i ...`)
bash scripts/build_r17_release_image.sh --export-tar

# Inspect generated digest, labels, and tarball SHA-256
cat target/release-evidence/r17-image-manifest.json
```

---

## 3. Isolated Joint Laboratory Setup for OpenCode / Mobile Testing (R17-12)

Runs on ports `19090` (HTTP) and `19443` (HTTPS) with completely isolated volumes and synthetic WAV fixtures (**NEVER touches production containers, identity keys, or private user music**):

```fish
cd ~/michi-micro-server

# 1. Provision isolated synthetic WAV library + Lab CA + CA-chained TLS cert + SPKI pin
bash scripts/setup_interop_lab.sh

# 2. Launch isolated lab container with the exact built SHA-tagged image
set -lx MICHI_LAB_IMAGE (python3 -c "import json; print(json.load(open('target/release-evidence/r17-image-manifest.json'))['image_tag'])")
docker compose --env-file deploy/lab/lab-data/lab.env -f deploy/lab/docker-compose.lab.yml up -d

# 3. Verify zero-config LAN discovery + Ed25519 endpoint PoP from OUTSIDE the container (ZERO manual IP)
cargo run --package michi-connect --bin michi-discovery-probe -- --timeout 8 --format markdown

# 4. Inspect lab trust anchor (HTTPS URL, OkHttp SPKI pin, Lab Root CA path)
cat deploy/lab/lab-data/lab-trust-summary.json
```

### Teardown Isolated Lab (Zero Impact on Production)

```fish
docker compose -f deploy/lab/docker-compose.lab.yml down
rm -rf deploy/lab/lab-data
```

---

## 4. First Installation → TLS → Home Trust Transition (R17-06)

1. **Stage 1 — Fresh Install (No TLS Yet)**:
   - Server starts, creates persistent Ed25519 identity + Home Root + SQLite in `/config`.
   - Immediately discoverable on LAN via Whisker (`224.0.0.167:53318`) and mDNS (`_michi-link._tcp.local.`).
   - `GET /api/v1/server/info` returns `ready: true, tls_ready: false, tls_port: null`.
   - Home & AirCat endpoints fail closed (`503 TLS_NOT_CONFIGURED`).
2. **Stage 2 — Enable Authorized HTTPS (Choose One Supported Option)**:
   - **Option A (Recommended — Zero Android CA Install)**: Reverse proxy (Caddy/Traefik/Nginx) with Let's Encrypt DNS-01 certificate OR Tailscale HTTPS (`*.ts.net`), setting `MICHI_TRUST_PROXY=true`, `MICHI_TRUSTED_PROXIES=<proxy_ip>`, `MICHI_PUBLIC_HTTPS_URL=https://<domain>`.
   - **Option B (Direct Native TLS with Private LAN CA)**: Place CA-chained `fullchain.pem` + `server.key` (with SAN `DNS:<host>,IP:<lan_ip>` and EKU `serverAuth`) into `/config/tls/`, set `MICHI_TLS_CERT_PATH`, `MICHI_TLS_KEY_PATH`, `MICHI_PUBLIC_HTTPS_URL=https://<lan_ip>:9443`, and install the issuing CA certificate into the Android device / debug Network Security Config.
   - **FORBIDDEN**: Trust-all `X509TrustManager`, disabled `HostnameVerifier`, or trusting self-signed certificates solely because an SPKI pin matches.
3. **Stage 3 — Home Enrollment & Auth**:
   - Open WebUI (`http://<lan_ip>:9090` or HTTPS), log in as admin, open **Michi Home / AirCat QR** (`GET /api/v1/aircat/enrollment-qr` over HTTPS), scan in Michi Music Mobile, approve the pending enrollment request in WebUI → Mobile completes mutual auth and activates Michi Control + AirCat Strict v1.

---

## 5. Safe Production Upgrade & Rollback (Preserving User Data)

1. **Pre-upgrade backup**: copy `/DATA/AppData/michi-micro-server/config/` (SQLite DB + `identity.json` + Home Root key) to a timestamped backup folder — NEVER delete `/config`.
2. **Update image**: load/pull the exact immutable digest tag, update `image:` in compose, run `docker compose up -d` (existing persistent `michi_id`, `michi_home_id`, and `home_members` remain intact; only `server_boot_id` rotates).
3. **Rollback**: revert `image:` to the previous immutable tag and run `docker compose up -d` (restoring `/config` backup only if schema rollback is required).

---

## 6. CachyOS / Linux Desktop Firewall Note

- mDNS (`224.0.0.251:5353/udp`) works out of the box on CachyOS.
- If `ufw` is active on a Linux desktop running `michi-discovery-probe` or Player and filters inbound Whisker UDP `53318`, allow it with:
  ```fish
  sudo ufw allow 53318/udp
  ```
