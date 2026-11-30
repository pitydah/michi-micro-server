# Michi Micro Server R1.7.3.1 — Final E2E Physical Verification Handoff (`R1731_MICRO_SERVER_E2E_HANDOFF.md`)

- **Micro Server Branch:** `fix/r173-pairing-recovery` (Draft PR #27 → `refactor/killcritic-interop-r1`)
- **Mobile LOTE 07.1 Reference (Read-Only):** `pitydah/michi-music-mobile` @ `a427f22f3c1f17db7a69ec4a9ff1a2945091a727` (PR #33, CI `46341682989` 9/9 PASS)
- **Michi Link Contract Pin (Unchanged):** `c21692c8a47e6d141df8d3a26fed619a1cc531ff` (`v1+r1.7.2+ml006-locked`)

---

## 1. Readiness Status Before Physical Execution

All server-side P0/P1 interoperability blockers with Mobile LOTE 07.1 are **CLOSED** and verified in local lab & CI:
1. **HTTPS + WSS (`wss://192.168.31.69:19443/api/v1/events`)**: Real `serve_connection_with_upgrades` + `http/1.1` ALPN + `tokio-tungstenite` `rustls-tls-webpki-roots` + WebUI `HttpOnly` cookie pre-auth.
2. **Pairing & Live PIN**: Atomic, irreversible cancellation (direct `PairingRegistry` purge), linearizable confirm/cancel, `challenge_nonce` replay protection, `Retry-After: 60` on `429`, and automatic zero-PIN live WebUI refresh over `wss://`.
3. **Home Enrollment, Anti-Rollback & Revocation**: Exact 10-field Home QR (`ignoreUnknownKeys = false`) + server-issued nonce provenance, `purpose="home_enrollment"`, `membership.version=1`, `roles`, monotonic `serial` anti-rollback (`403 MEMBERSHIP_STALE`), immediate session invalidation on re-enrollment and permanent fail-closed revocation (`403 MEMBER_REVOKED`).
4. **Legacy QR (`michi/v1`)**: Exact `{"michi":"v1","url":"...","code":"<uuid>"}` aligned with Mobile LOTE 07.1 `PairingQrClassifier.kt` (`b4697305`), `BEGIN IMMEDIATE` atomic single-use claim, strictly blocked from AirCat/Home (`403 HOME_SESSION_REQUIRED`).
5. **Discovery & AirCat**: Zero-config Whisker (`224.0.0.167:53318`) + mDNS (`_michi-link._tcp.local.`), strict `O_NOFOLLOW`/anti-traversal original-file AirCat transfers (`transcoding=false`), mid-stream revocation abort.
6. **Visual Identity**: Canonical cat logo (`michi-micro-server.svg`), hero cat (`michi-hero-cat.webp`), and favicons verified across desktop, collapsed sidebar, and mobile viewports.

---

## 2. Physical E2E Acceptance Protocol (Operator Execution on `192.168.31.69` + Physical Android)

1. **Upgrade ZimaOS lab container** using `scripts/zimaos_upgrade_r1731_docker_run.sh` (verify persistent `michi_id = FmGWJIXvU8JDHAZSC7G4Nv8h6If_4EmcyLR5IWK_B8M`, `michi_home_id = 480pF7XZH_9vDXIYq3wWgIefqA5E2SaqCU48xJy5bwE`, and unchanged `tls_spki_sha256`).
2. **Open WebUI over HTTPS** at `https://192.168.31.69:19443/`, log in as `labadmin`, confirm DevTools Network shows `101 Switching Protocols` on `wss://192.168.31.69:19443/api/v1/events`.
3. **Install Mobile LOTE 07.1 lab-CA APK** via `adb install -r` (without uninstalling or clearing user data).
4. **Discover & Verify Identity:** Open Michi Devices on Android → confirm ZimaOS appears automatically via Whisker/mDNS → tap Vincular → confirm Mobile prioritizes **Michi Home** (never forces PIN dialog).
5. **Home Enrollment QR:** In WebUI **Michi Link → Michi Home**, click **Generar QR Home** → scan with Mobile → confirm pending request appears live in WebUI without manual Refresh → approve in WebUI → verify Mobile reaches `CONNECTED` and authenticates Home session.
6. **Control & AirCat:** Control playback/volume from Mobile; list AirCat manifest and transfer an original lossless track (`transcoding=false`) verifying byte-exact integrity.
7. **Restart Reconnection:** Restart container (`docker restart michi-micro-server-r172-lab`) → verify Mobile reconnects cleanly using persisted Home membership without re-scanning QR.
8. **Revocation:** Revoke device from WebUI Home Roster → verify immediate `401`/`403 MEMBER_REVOKED` block on Mobile and inability to re-authenticate.

## 3. Physical Certification Status
- **`PHYSICAL_ZIMAOS_AND_ANDROID_E2E`:** **`NOT_RUN`** (pending operator execution above; zero simulated claims).
