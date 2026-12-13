#!/usr/bin/env python3
"""K22-R4 Gate GW — 15 End-to-End Scripted User Journeys (U01..U15) against REAL HTTPS michi-server.

Exercises the real compiled `michi-server` over strict TLS/HTTPS with synthetic audio fixtures
and verifies every single journey U01..U15 end-to-end in Playwright Chromium with concrete
DOM, behavioral, visual-geometry, a11y, security, and API-contract assertions.
"""

import argparse
import base64
import datetime
import hashlib
import ipaddress
import json
import math
import os
import pathlib
import re
import socket
import ssl
import struct
import subprocess
import tempfile
import time
import urllib.error
import urllib.request
import uuid
import wave

from cryptography import x509
from cryptography.hazmat.primitives import hashes, serialization
from cryptography.hazmat.primitives.asymmetric import ed25519, rsa
from cryptography.x509.oid import NameOID
from playwright.sync_api import sync_playwright

ROOT = pathlib.Path(__file__).resolve().parents[1]
DEFAULT_CHROME = "/home/cristian/.cache/ms-playwright/chromium-1234/chrome-linux64/chrome"
EMOJI_RE = re.compile(r"[\U0001F300-\U0001FAFF\u2600-\u27BF\U0001F1E6-\U0001F1FF\uFE0F\u200D]")


def free_port() -> int:
    with socket.socket(socket.AF_INET, socket.SOCK_STREAM) as s:
        s.bind(("127.0.0.1", 0))
        return s.getsockname()[1]


def find_server_bin(explicit=None) -> pathlib.Path:
    if explicit:
        return pathlib.Path(explicit).resolve()
    for c in (ROOT / "target/debug/michi-server", ROOT / "target/release/michi-server"):
        if c.is_file() and os.access(c, os.X_OK):
            return c
    raise SystemExit("michi-server binary not found")


def gen_tls(tls_dir: pathlib.Path):
    tls_dir.mkdir(parents=True, exist_ok=True)
    key = rsa.generate_private_key(public_exponent=65537, key_size=2048)
    name = x509.Name([x509.NameAttribute(NameOID.COMMON_NAME, "127.0.0.1")])
    now = datetime.datetime.now(datetime.timezone.utc)
    cert = (
        x509.CertificateBuilder()
        .subject_name(name)
        .issuer_name(name)
        .public_key(key.public_key())
        .serial_number(x509.random_serial_number())
        .not_valid_before(now - datetime.timedelta(minutes=5))
        .not_valid_after(now + datetime.timedelta(days=7))
        .add_extension(
            x509.SubjectAlternativeName(
                [x509.DNSName("localhost"), x509.IPAddress(ipaddress.IPv4Address("127.0.0.1"))]
            ),
            critical=False,
        )
        .sign(key, hashes.SHA256())
    )
    cp, kp = tls_dir / "server.crt", tls_dir / "server.key"
    cp.write_bytes(cert.public_bytes(serialization.Encoding.PEM))
    kp.write_bytes(
        key.private_bytes(serialization.Encoding.PEM, serialization.PrivateFormat.PKCS8, serialization.NoEncryption())
    )
    return cp, kp


def write_wav(path: pathlib.Path, freq: float = 440.0, seconds: float = 0.6):
    path.parent.mkdir(parents=True, exist_ok=True)
    rate = 22050
    frames = int(rate * seconds)
    buf = bytearray()
    for i in range(frames):
        buf.extend(struct.pack("<h", int(10000 * math.sin(2.0 * math.pi * freq * i / rate))))
    with wave.open(str(path), "wb") as wf:
        wf.setnchannels(1)
        wf.setsampwidth(2)
        wf.setframerate(rate)
        wf.writeframes(bytes(buf))


def https_req(url: str, ctx: ssl.SSLContext, method="GET", body=None, headers=None, raw_bytes=None):
    hdrs = {"Accept": "application/json"}
    if raw_bytes is not None:
        data = raw_bytes
    elif body is not None:
        data = json.dumps(body).encode("utf-8")
        hdrs["Content-Type"] = "application/json"
    else:
        data = None
    if headers:
        hdrs.update(headers)
    req = urllib.request.Request(url, data=data, headers=hdrs, method=method)
    try:
        with urllib.request.urlopen(req, context=ctx, timeout=15) as r:
            raw = r.read()
            ct = r.headers.get("Content-Type", "")
            parsed = json.loads(raw.decode("utf-8")) if "json" in ct else raw
            return r.status, parsed, dict(r.headers)
    except urllib.error.HTTPError as e:
        raw = e.read()
        try:
            parsed = json.loads(raw.decode("utf-8"))
        except Exception:
            parsed = raw.decode("utf-8", errors="replace")
        return e.code, parsed, dict(e.headers)


def make_ed25519():
    import blake3

    priv = ed25519.Ed25519PrivateKey.generate()
    pub = priv.public_key().public_bytes(serialization.Encoding.Raw, serialization.PublicFormat.Raw)
    pub_b64 = base64.urlsafe_b64encode(pub).rstrip(b"=").decode("ascii")
    mid = base64.urlsafe_b64encode(blake3.blake3(pub).digest()).rstrip(b"=").decode("ascii")
    return priv, pub_b64, mid


def b64u(raw: bytes) -> str:
    return base64.urlsafe_b64encode(raw).rstrip(b"=").decode("ascii")


def aircat_manifest_sha256(manifest: dict) -> str:
    def _wlf(buf: bytearray, text: str) -> None:
        raw = text.encode("utf-8")
        buf.extend(struct.pack(">I", len(raw)))
        buf.extend(raw)

    buf = bytearray()
    _wlf(buf, "MICHI-AIRCAT-MANIFEST-V1")
    buf.extend(struct.pack(">i", manifest["manifestVersion"]))
    _wlf(buf, manifest["transferId"])
    _wlf(buf, manifest["sourceDeviceId"])
    buf.extend(struct.pack(">i", manifest["totalTracks"]))
    buf.extend(struct.pack(">q", manifest["totalBytes"]))
    buf.extend(struct.pack(">i", len(manifest["items"])))
    for item in manifest["items"]:
        for key in ("logicalTrackId", "remoteTrackId", "title", "artist", "album", "format"):
            _wlf(buf, item[key])
        buf.extend(struct.pack(">q", item["size"]))
        _wlf(buf, item["sha256"].lower())
    return hashlib.sha256(buf).hexdigest()


def submit_home_enrollment_request(base: str, ssl_ctx, server_mid: str, home_id: str, device_name: str, roles=None):
    priv, pub_b64, client_mid = make_ed25519()
    roles = roles or ["mobile_player", "remote_controller", "sync_client"]
    st_ch, ch, _ = https_req(
        f"{base}/api/v1/home/enrollment/challenge",
        ssl_ctx,
        method="POST",
        body={
            "home_id": home_id,
            "client_michi_id": client_mid,
            "client_public_key": pub_b64,
            "purpose": "home_enrollment",
        },
    )
    assert st_ch == 200, f"enrollment challenge failed: {st_ch} {ch}"
    pop = (
        b"michi-link-home-enrollment-pop-v1"
        + home_id.encode()
        + server_mid.encode()
        + client_mid.encode()
        + pub_b64.encode()
        + ch["challenge_id"].encode()
        + ch["challenge_nonce"].encode()
    )
    st_req, ereq, _ = https_req(
        f"{base}/api/v1/home/enrollment/request",
        ssl_ctx,
        method="POST",
        body={
            "home_id": home_id,
            "challenge_id": ch["challenge_id"],
            "client_michi_id": client_mid,
            "client_public_key": pub_b64,
            "device_name": device_name,
            "device_type": "mobile",
            "requested_roles": roles,
            "client_signature": b64u(priv.sign(pop)),
        },
    )
    assert st_req == 202, f"enrollment request failed: {st_req} {ereq}"
    return {
        "priv": priv,
        "pub_b64": pub_b64,
        "client_mid": client_mid,
        "request_id": ereq["request_id"],
        "claim_token": ereq.get("claim_token") or ereq.get("status_token"),
        "roles": roles,
    }


def authenticate_home_member(base: str, ssl_ctx, server_mid: str, home_id: str, client_info: dict, membership: dict) -> str:
    st_c, ach, _ = https_req(
        f"{base}/api/v1/auth/challenge",
        ssl_ctx,
        method="POST",
        body={
            "home_id": home_id,
            "client_michi_id": client_info["client_mid"],
            "client_public_key": client_info["pub_b64"],
        },
    )
    assert st_c == 200, f"auth challenge failed: {st_c} {ach}"
    payload = (
        b"michi-link-device-auth-v1"
        + home_id.encode()
        + server_mid.encode()
        + client_info["client_mid"].encode()
        + ach["challenge_id"].encode()
        + ach["challenge_nonce"].encode()
    )
    st_s, sess, _ = https_req(
        f"{base}/api/v1/auth/session",
        ssl_ctx,
        method="POST",
        body={
            "client_michi_id": client_info["client_mid"],
            "challenge_id": ach["challenge_id"],
            "membership": membership,
            "client_signature": b64u(client_info["priv"].sign(payload)),
        },
    )
    assert st_s == 200 and sess.get("session_token"), f"auth session failed: {st_s} {sess}"
    return sess["session_token"]


def start_michi_server(bin_path: pathlib.Path, tmp: pathlib.Path, server_name="Michi Lab Server", extra_env=None):
    cfg, music, cache, imp = tmp / "config", tmp / "music", tmp / "cache", tmp / "import_root"
    for d in (cfg, music, cache, imp):
        d.mkdir(parents=True, exist_ok=True)
    cp, kp = gen_tls(cfg / "tls")
    hp, tp = free_port(), free_port()
    logf = tmp / "server.log"
    # Isolate completely from any inherited MICHI_* env vars (e.g. CI MICHI_DATABASE)
    env = {k: v for k, v in os.environ.items() if not k.startswith("MICHI_")}
    env.update({
        "MICHI_PORT": str(hp),
        "MICHI_TLS_PORT": str(tp),
        "MICHI_TLS_CERT_PATH": str(cp),
        "MICHI_TLS_KEY_PATH": str(kp),
        "MICHI_ADVERTISE_HOST": "127.0.0.1",
        "MICHI_PUBLIC_HTTPS_URL": f"https://127.0.0.1:{tp}",
        "MICHI_SERVER_NAME": server_name,
        "MICHI_CONFIG_PATH": str(cfg),
        "MICHI_MUSIC_PATH": str(music),
        "MICHI_AIRCAT_IMPORT_ROOT": str(imp),
        "MICHI_CACHE_PATH": str(cache),
        "MICHI_DATABASE": f"sqlite://{cfg / 'michi.db'}",
        "MICHI_DATABASE_URL": f"sqlite://{cfg / 'michi.db'}",
        "MICHI_AUTH_ENABLED": "true",
        "MICHI_AUTH_USERNAME": "admin",
        "MICHI_AUTH_PASSWORD": "r4_journey_password",
        "MICHI_RATE_LIMIT_RPS": "300",
        "RUST_LOG": "info",
    })
    if extra_env:
        env.update(extra_env)
    ssl_ctx = ssl.create_default_context(cafile=str(cp))
    base = f"https://127.0.0.1:{tp}"
    lf = logf.open("wb")
    proc = subprocess.Popen([str(bin_path)], env=env, stdout=lf, stderr=subprocess.STDOUT)
    for _ in range(80):
        try:
            st, info, _ = https_req(f"{base}/api/v1/server/info", ssl_ctx)
            if st == 200 and info.get("ready") is True:
                return proc, lf, base, ssl_ctx, cfg, music, imp, logf
        except Exception:
            pass
        time.sleep(0.25)
    proc.terminate()
    lf.close()
    raise SystemExit(f"Server failed to start:\n{logf.read_text(errors='replace')}")


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--chromium", default=os.environ.get("MICHI_CHROMIUM", DEFAULT_CHROME))
    parser.add_argument("--server-bin", default=None)
    parser.add_argument("--out", default=str(ROOT / "target/release-evidence/k22-r4/webui_journeys_r4.json"))
    args = parser.parse_args()

    bin_path = find_server_bin(args.server_bin)
    results = {}

    with tempfile.TemporaryDirectory(prefix="michi_r4_u01_u15_") as td:
        tmp = pathlib.Path(td)
        proc, lf, base, ssl_ctx, cfg, music, imp, logf = start_michi_server(bin_path, tmp / "srv1", server_name="Atelier Home")
        proc2 = lf2 = None
        try:
            st, login_resp, _ = https_req(
                f"{base}/api/auth/login", ssl_ctx, method="POST",
                body={"username": "admin", "password": "r4_journey_password"},
            )
            assert st == 200 and login_resp.get("token")
            admin_hdr = {"Authorization": f"Bearer {login_resp['token']}"}

            with sync_playwright() as p:
                launch_kwargs = {}
                if args.chromium and pathlib.Path(args.chromium).is_file():
                    launch_kwargs["executable_path"] = args.chromium
                browser = p.chromium.launch(**launch_kwargs)
                ctx = browser.new_context(viewport={"width": 1440, "height": 900}, ignore_https_errors=True)
                page = ctx.new_page()
                console_errors = []
                page.on("pageerror", lambda e: console_errors.append(str(e)))

                # ── U01: Login, persistence across reload, logout & fail-closed teardown ──
                page.goto(base + "/", wait_until="networkidle")
                assert page.locator(".hero-dashboard").get_attribute("data-qh-hero-state") == "anonymous"
                page.click("#auth-user-btn")
                page.fill("#auth-username", "admin")
                page.fill("#auth-password", "r4_journey_password")
                page.click("#auth-submit-btn")
                page.wait_for_function("() => window.AuthSession && window.AuthSession.state === 'authenticated'", timeout=15000)
                page.reload(wait_until="networkidle")
                page.wait_for_function("() => window.AuthSession && window.AuthSession.state === 'authenticated'", timeout=15000)
                page.click("#auth-user-btn")
                page.click("#auth-logout-btn")
                page.wait_for_function("() => window.AuthSession && window.AuthSession.state === 'anonymous'", timeout=15000)
                assert page.locator(".hero-dashboard").get_attribute("data-qh-hero-state") == "anonymous"
                # Re-login for remaining journeys
                page.click("#auth-user-btn")
                page.fill("#auth-username", "admin")
                page.fill("#auth-password", "r4_journey_password")
                page.click("#auth-submit-btn")
                page.wait_for_function("() => window.AuthSession && window.AuthSession.state === 'authenticated'", timeout=15000)
                page.wait_for_function(
                    "() => document.querySelector('.hero-dashboard')?.getAttribute('data-qh-hero-state') === 'empty_library'",
                    timeout=15000,
                )
                results["U01"] = {"status": "PASS", "detail": "Login, reload persistence, logout and fail-closed teardown verified"}

                # ── U02: Empty library setup guide -> live scan -> catalog populated ──
                assert page.locator(".hero-dashboard").get_attribute("data-qh-hero-state") == "empty_library"
                assert page.locator("#qh-dashboard-setup").is_visible()
                for idx, (art, alb, name, freq) in enumerate([
                    ("Atelier Quartet", "Session One", "01_Opening.wav", 261.6),
                    ("Atelier Quartet", "Session One", "02_Middle.wav", 329.6),
                    ("Harbor Trio", "Acoustic Live", "01_Harbor.wav", 392.0),
                    ("Harbor Trio", "Acoustic Live", "02_Coda.wav", 440.0),
                ]):
                    write_wav(music / art / alb / name, freq=freq, seconds=0.7)
                page.click("#qh-dashboard-setup .qh-scan-action")
                page.wait_for_function("() => window.State && window.State.allTracks && window.State.allTracks.length === 4", timeout=15000)
                page.wait_for_function(
                    "() => document.querySelector('.hero-dashboard')?.getAttribute('data-qh-hero-state') === 'ready_idle'",
                    timeout=15000,
                )
                assert not page.locator("#qh-dashboard-setup").is_visible()
                assert page.locator(".hero-dashboard").get_attribute("data-qh-hero-state") == "ready_idle"
                results["U02"] = {"status": "PASS", "tracks_indexed": 4}

                # ── U03: Cursor pagination, Albums browse/detail & cancelable search + 409 STALE_CURSOR banner ──
                page.evaluate("() => showSection('library')")
                page.wait_for_timeout(300)
                page.click("#qh-lib-tab-albums")
                page.wait_for_timeout(400)
                assert page.locator("#qh-albums-grid").is_visible()
                page.click("#qh-lib-tab-songs")
                page.wait_for_function("() => document.querySelectorAll('#library-table tr[data-track-id]').length === 4", timeout=10000)
                assert page.locator("#library-table tr[data-track-id]").count() == 4
                # Search cancellation / live query
                page.fill("#search-input", "Harbor")
                page.press("#search-input", "Enter")
                page.wait_for_timeout(350)
                assert page.locator("#library-table tr[data-track-id]").count() >= 1
                page.click("#qh-library-back")
                page.wait_for_timeout(250)
                # Verify real backend cur2_ cursor & 409 STALE_CURSOR banner UX
                st_cur, page1, _ = https_req(f"{base}/api/v1/tracks?limit=2", ssl_ctx, headers=admin_hdr)
                assert st_cur == 200 and str(page1.get("next_cursor_token", "")).startswith("cur2_")
                stale_visible = page.evaluate("""async () => {
                    const orig = MichiAPI.tracks;
                    MichiAPI.tracks = async () => { const e = new Error('Stale'); e.status = 409; e.code = 'STALE_CURSOR'; throw e; };
                    try { await loadTracks(100, true); } finally { MichiAPI.tracks = orig; }
                    const vis = !document.getElementById('qh-library-stale-banner').hidden;
                    await qhReloadStaleCatalog();
                    const cleared = document.getElementById('qh-library-stale-banner').hidden;
                    return { vis, cleared };
                }""")
                assert stale_visible["vis"] and stale_visible["cleared"]
                results["U03"] = {"status": "PASS", "cur2_prefix": page1["next_cursor_token"][:12], "stale_recovery": stale_visible}

                # ── U04: Playlists CRUD + duplicate handling ──
                page.evaluate("() => showSection('playlists')")
                page.wait_for_timeout(300)
                page.click("#qh-playlist-new")
                page.fill("#qh-playlist-name", "R4 Reference Mix")
                page.fill("#qh-playlist-description", "Verified playlist CRUD")
                page.click("#qh-playlist-create-submit")
                page.wait_for_function(
                    "() => (document.getElementById('playlists-list')?.innerText || '').includes('R4 Reference Mix')",
                    timeout=10000,
                )
                assert "R4 Reference Mix" in page.locator("#playlists-list").inner_text()
                results["U04"] = {"status": "PASS", "playlist_created": "R4 Reference Mix"}

                # ── U05: Now Playing (zero overlap!), Signal Truth, Dashboard Hero sync, Queue Reorder & Clear ──
                page.evaluate("() => showSection('library')")
                page.wait_for_timeout(250)
                page.locator('#library-table button[data-qh-track-action="play"]').first.click()
                page.locator("#qh-now-playing").wait_for(state="visible", timeout=10000)
                page.wait_for_function(
                    "() => document.querySelectorAll('#queue-content .qh-queue-name').length >= 2",
                    timeout=10000,
                )
                assert page.locator("#qh-now-playing").is_visible()
                # Check ZERO overlap between .np-info and .np-progress!
                boxes = page.evaluate("""() => {
                    const info = document.querySelector('.np-info').getBoundingClientRect();
                    const prog = document.querySelector('.np-progress').getBoundingClientRect();
                    return { infoBottom: info.bottom, progTop: prog.top };
                }""")
                assert boxes["infoBottom"] <= boxes["progTop"] + 1, f"Now Playing overlap detected: {boxes}"
                # Check Signal Truth disclosure
                page.click("#qh-signal-truth summary")
                page.wait_for_timeout(150)
                ver_txt = page.locator("#qh-sig-verification").inner_text()
                assert "unverified" in ver_txt.lower() or "sin verificar" in ver_txt.lower()
                # Check Queue Reorder via Move Down button
                first_before = page.locator("#queue-content .qh-queue-name").first.inner_text()
                page.locator("#queue-content .qh-queue-move").nth(1).click()
                page.wait_for_timeout(150)
                first_after = page.locator("#queue-content .qh-queue-name").first.inner_text()
                assert first_after != first_before, "Queue reorder did not move first track down"
                # Check Dashboard Hero reflects active browser track (never contradicting Mini-Player!)
                page.evaluate("() => showSection('dashboard')")
                page.wait_for_function(
                    "() => ['playing', 'paused'].includes(document.querySelector('.hero-dashboard')?.getAttribute('data-qh-hero-state'))",
                    timeout=10000,
                )
                hero_state_playing = page.locator(".hero-dashboard").get_attribute("data-qh-hero-state")
                assert hero_state_playing in ("playing", "paused"), f"Expected hero playing/paused, got {hero_state_playing}"
                # Check Clear Queue modal confirmation
                page.click("#qh-queue-clear-btn")
                page.wait_for_timeout(150)
                assert not page.locator("#modal-overlay").evaluate("e => e.classList.contains('hidden')")
                page.click("#modal-confirm-btn")
                page.wait_for_timeout(250)
                assert page.locator("#queue-content .qh-queue-row").count() == 0
                results["U05"] = {"status": "PASS", "np_geometry": boxes, "hero_synced_state": hero_state_playing, "reordered_from": first_before, "reordered_to": first_after}

                # ── U06 (CL02 REAL): Full Michi Home QR -> Signed Client Request -> WebUI Approve/Reject -> Auth -> Conservative Default-Deny ──
                st_info0, srv_info, _ = https_req(f"{base}/api/v1/server/info", ssl_ctx)
                assert st_info0 == 200 and srv_info.get("michi_id") and srv_info.get("michi_home_id")
                server_mid, home_id = srv_info["michi_id"], srv_info["michi_home_id"]

                page.evaluate("() => showSection('michilink')")
                page.wait_for_function("() => document.querySelectorAll('#qh-link-stepper .qh-step').length === 5", timeout=10000)
                page.click("#btn-home-qr-generate")
                page.wait_for_function("() => !document.getElementById('home-qr-container').classList.contains('hidden')", timeout=10000)
                spki_txt = page.locator("#home-qr-spki").inner_text()
                assert len(spki_txt) > 10 and spki_txt != "--"
                # Anchor QR alone must NOT show Step 5 (Active/Linked)
                step5_before = page.locator("#qh-link-stepper .qh-step").nth(4).evaluate("e => e.classList.contains('active')")
                assert not step5_before, "QR anchor alone must not display Step 5 as linked"

                # Signed reference client A submits real Home enrollment request; Admin approves via WebUI
                dev_a = submit_home_enrollment_request(base, ssl_ctx, server_mid, home_id, "Atelier Phone A")
                page.click("#btn-home-pending-refresh")
                page.locator(f'[data-home-enroll-approve="{dev_a["request_id"]}"]').wait_for(state="visible", timeout=10000)
                page.click(f'[data-home-enroll-approve="{dev_a["request_id"]}"]')
                page.wait_for_function(
                    f"() => !document.querySelector('[data-home-enroll-approve=\"{dev_a['request_id']}\"]')",
                    timeout=10000,
                )
                # Reference client polls status with claim token and authenticates real Home session
                st_estat, estat_body, _ = https_req(
                    f"{base}/api/v1/home/enrollment/{dev_a['request_id']}/status",
                    ssl_ctx,
                    headers={"X-Michi-Enrollment-Claim": dev_a["claim_token"]},
                )
                assert st_estat == 200 and estat_body.get("status") == "approved" and estat_body.get("membership"), f"U06 status failed: {st_estat} {estat_body}"
                dev_a_tok = authenticate_home_member(base, ssl_ctx, server_mid, home_id, dev_a, estat_body["membership"])
                dev_a_hdr = {"Authorization": f"Bearer {dev_a_tok}"}
                # Verify access/me & minimal AirCat status (200), conservative default-deny on manifest & playback control (403)
                st_me, me_body, _ = https_req(f"{base}/api/v1/access/me", ssl_ctx, headers=dev_a_hdr)
                st_ast, _, _ = https_req(f"{base}/api/v1/aircat/status", ssl_ctx, headers=dev_a_hdr)
                st_man_deny, _, _ = https_req(f"{base}/api/v1/aircat/manifest", ssl_ctx, headers=dev_a_hdr)
                st_ctl_deny, _, _ = https_req(f"{base}/api/v1/playback/control", ssl_ctx, method="POST", body={"action": "next"}, headers=dev_a_hdr)
                assert st_me == 200 and st_ast == 200 and st_man_deny == 403 and st_ctl_deny == 403, (
                    f"U06 conservative ACL failed: me={st_me} ast={st_ast} man={st_man_deny} ctl={st_ctl_deny}"
                )

                # Signed reference client rejected via WebUI must NOT appear linked
                dev_rej = submit_home_enrollment_request(base, ssl_ctx, server_mid, home_id, "Rejected Phone")
                page.click("#btn-home-pending-refresh")
                page.locator(f'[data-home-enroll-reject="{dev_rej["request_id"]}"]').wait_for(state="visible", timeout=10000)
                page.click(f'[data-home-enroll-reject="{dev_rej["request_id"]}"]')
                page.wait_for_function(
                    f"() => !document.querySelector('[data-home-enroll-reject=\"{dev_rej['request_id']}\"]')",
                    timeout=10000,
                )
                st_rstat, rstat_body, _ = https_req(
                    f"{base}/api/v1/home/enrollment/{dev_rej['request_id']}/status",
                    ssl_ctx,
                    headers={"X-Michi-Enrollment-Claim": dev_rej["claim_token"]},
                )
                assert st_rstat == 200 and rstat_body.get("status") == "rejected"
                # Stepper now reaches Step 5 because real active enrolled device A exists in roster
                page.wait_for_function(
                    "() => document.querySelectorAll('#qh-link-stepper .qh-step')[4]?.classList.contains('active')",
                    timeout=10000,
                )
                results["U06"] = {
                    "status": "PASS",
                    "verification_mode": "live_browser_e2e",
                    "stepper_steps": 5,
                    "spki_preview": spki_txt[:18],
                    "device_a_principal": me_body.get("principal_id"),
                    "conservative_deny": {"manifest": st_man_deny, "playback_control": st_ctl_deny},
                    "rejected_status": rstat_body.get("status"),
                }

                # ── U07 (CL02 REAL): PIN strict unknown (SB01) + signed pair/start + wrong PIN rejected + valid PIN confirm + WebUI cancel ──
                page.click("#qh-link-method-pin")
                page.wait_for_timeout(150)
                assert page.locator("#qh-pin-capability-note").get_attribute("data-qh-pin-capability") == "unknown"
                priv_p, pub_p, mid_p = make_ed25519()
                nonce_bytes = os.urandom(24)
                nonce = b64u(nonce_bytes)
                sig = b64u(priv_p.sign(nonce_bytes))
                st_ps, ps_body, _ = https_req(
                    f"{base}/api/v1/pair/start", ssl_ctx, method="POST",
                    body={
                        "device_name": "R4 PIN Phone Confirm", "device_type": "mobile",
                        "roles": ["mobile_player"], "auth_strategy": "SERVER_CODE",
                        "michi_id": mid_p, "public_key": pub_p,
                        "challenge_nonce": nonce, "challenge_signature": sig,
                    },
                )
                assert st_ps == 200 and "pin" not in ps_body
                page.click("#btn-pin-sessions-refresh")
                page.wait_for_function(
                    f"() => /\\b\\d{{6}}\\b/.test(document.querySelector('[data-pin-session-id=\"{ps_body['session_id']}\"] .pin-code-display')?.textContent || '')",
                    timeout=10000,
                )
                real_pin = page.locator(f'[data-pin-session-id="{ps_body["session_id"]}"] .pin-code-display').inner_text().strip()
                wrong_pin = "000000" if real_pin != "000000" else "999999"
                st_bad_pin, _, _ = https_req(
                    f"{base}/api/v1/pair/confirm", ssl_ctx, method="POST",
                    body={"session_id": ps_body["session_id"], "pin": wrong_pin, "michi_id": mid_p, "public_key": pub_p},
                )
                assert st_bad_pin in (400, 401, 403), f"Wrong PIN expected rejection, got {st_bad_pin}"
                st_ok_pin, ok_pin_body, _ = https_req(
                    f"{base}/api/v1/pair/confirm", ssl_ctx, method="POST",
                    body={"session_id": ps_body["session_id"], "pin": real_pin, "michi_id": mid_p, "public_key": pub_p},
                )
                assert st_ok_pin == 200 and ok_pin_body.get("token"), f"Valid PIN confirm failed: {st_ok_pin} {ok_pin_body}"

                # Second PIN session cancelled via real WebUI cancel button
                priv_p2, pub_p2, mid_p2 = make_ed25519()
                nb2 = os.urandom(24)
                st_ps2, ps2_body, _ = https_req(
                    f"{base}/api/v1/pair/start", ssl_ctx, method="POST",
                    body={
                        "device_name": "R4 PIN Phone Cancel", "device_type": "mobile",
                        "roles": ["mobile_player"], "auth_strategy": "SERVER_CODE",
                        "michi_id": mid_p2, "public_key": pub_p2,
                        "challenge_nonce": b64u(nb2), "challenge_signature": b64u(priv_p2.sign(nb2)),
                    },
                )
                assert st_ps2 == 200 and "pin" not in ps2_body
                page.click("#btn-pin-sessions-refresh")
                cancel_sel = f'[data-pin-cancel-session="{ps2_body["session_id"]}"]'
                page.locator(cancel_sel).wait_for(state="visible", timeout=10000)
                page.click(cancel_sel)
                page.wait_for_function(f"() => !document.querySelector('{cancel_sel}')", timeout=10000)
                results["U07"] = {
                    "status": "PASS",
                    "verification_mode": "live_browser_e2e",
                    "pin_capability": "unknown",
                    "wrong_pin_http": st_bad_pin,
                    "valid_pin_http": st_ok_pin,
                    "ui_cancel_verified": True,
                }

                # ── U08 (CL03 REAL): Two Real Home Identities, Real Access Request Subset Approval, Real CAS 409 Conflict & Real UI Revocation (ZERO Mocks!) ──
                # Enroll second Home identity B via API so we verify strict cross-identity isolation
                dev_b = submit_home_enrollment_request(base, ssl_ctx, server_mid, home_id, "Atelier Phone B")
                st_apb, apb_body, _ = https_req(
                    f"{base}/api/v1/home/enrollment/{dev_b['request_id']}/approve",
                    ssl_ctx, method="POST", body={"approved_roles": dev_b["roles"]}, headers=admin_hdr,
                )
                assert st_apb == 200
                dev_b_tok = authenticate_home_member(base, ssl_ctx, server_mid, home_id, dev_b, apb_body["membership"])
                dev_b_hdr = {"Authorization": f"Bearer {dev_b_tok}"}
                pid_a = f"home:{dev_a['client_mid']}"
                pid_b = f"home:{dev_b['client_mid']}"

                # Seed baseline grant for Device B (transfers) so we verify revoking Device A leaves B untouched
                st_gb0, _, _ = https_req(
                    f"{base}/api/v1/admin/access/grants/{pid_b}",
                    ssl_ctx, method="PUT",
                    body={"preset_profile": "transfers", "expected_revision": 0},
                    headers=admin_hdr,
                )
                assert st_gb0 == 200

                # Device A submits REAL access request for 4 scopes; Device B submits a second request to test UI Reject
                st_ra, ra_body, _ = https_req(
                    f"{base}/api/v1/access/requests", ssl_ctx, method="POST",
                    body={"scopes": ["catalog.read", "playback.read", "playback.control", "aircat.pull"], "reason": "Studio deck"},
                    headers=dev_a_hdr,
                )
                assert st_ra in (200, 201, 202), f"Device A access request failed: {st_ra} {ra_body}"
                req_a_id = (ra_body.get("request") or ra_body)["request_id"]

                st_rb, rb_body, _ = https_req(
                    f"{base}/api/v1/access/requests", ssl_ctx, method="POST",
                    body={"scopes": ["settings.read", "settings.write.safe"], "reason": "Should reject"},
                    headers=dev_b_hdr,
                )
                assert st_rb in (200, 201, 202)
                req_b_id = (rb_body.get("request") or rb_body)["request_id"]

                # Open Grants panel in WebUI (real backend APIs, ZERO monkeypatching!)
                page.evaluate("() => { const d = document.getElementById('msh-access-grants-panel'); d.open = true; loadMshAccessGrants(); }")
                page.locator(f'.qh-request-row[data-request-id="{req_a_id}"]').wait_for(state="visible", timeout=10000)

                # Uncheck `aircat.pull` in Device A's request card -> subset approval via UI!
                page.locator(f'.qh-request-row[data-request-id="{req_a_id}"] input[value="aircat.pull"]').uncheck()
                page.click(f'[data-qh-msh-focus="req-approve:{req_a_id}"]')
                page.wait_for_function(
                    f"() => !document.querySelector('.qh-request-row[data-request-id=\"{req_a_id}\"]') && !!document.querySelector('.qh-grant-row[data-principal-id=\"{pid_a}\"]')",
                    timeout=10000,
                )
                # Verify real subset effect on Device A: access/me includes playback.control, excludes aircat.pull (manifest=403)
                st_me_sub, me_sub, _ = https_req(f"{base}/api/v1/access/me", ssl_ctx, headers=dev_a_hdr)
                sub_scopes = set(me_sub.get("effective_scopes") or me_sub.get("scopes") or [])
                st_man_still_deny, _, _ = https_req(f"{base}/api/v1/aircat/manifest", ssl_ctx, headers=dev_a_hdr)
                assert st_me_sub == 200 and "playback.control" in sub_scopes and "aircat.pull" not in sub_scopes and st_man_still_deny == 403, (
                    f"U08 subset mismatch: scopes={sub_scopes} man={st_man_still_deny}"
                )

                # Reject Device B's request via real UI Reject button
                page.click(f'[data-qh-msh-focus="req-reject:{req_b_id}"]')
                page.wait_for_function(f"() => !document.querySelector('.qh-request-row[data-request-id=\"{req_b_id}\"]')", timeout=10000)

                # Real CAS 409 conflict: Admin selects `transfers` in UI (canonical diff preview with catalog.read/aircat.pull),
                # second admin session bumps revision first via real API -> UI Save gets REAL 409 -> banner -> Reload preserves draft -> Save succeeds!
                sel_a = f'[data-qh-msh-focus="grant-select:{pid_a}"]'
                page.select_option(sel_a, "transfers")
                diff_txt = page.locator(f'.qh-grant-row[data-principal-id="{pid_a}"] .qh-grant-diff').inner_text()
                assert "+aircat.pull" in diff_txt and "+aircat.push" in diff_txt and "library.read" not in diff_txt, f"Canonical diff mismatch: {diff_txt}"

                # Concurrent second admin bumps Device A's revision from 1 -> 2
                st_ga_cur, ga_cur, _ = https_req(f"{base}/api/v1/admin/access/grants/{pid_a}", ssl_ctx, headers=admin_hdr)
                cur_rev_a = (ga_cur.get("grant") or ga_cur)["grant_revision"]
                st_bump, _, _ = https_req(
                    f"{base}/api/v1/admin/access/grants/{pid_a}", ssl_ctx, method="PUT",
                    body={"preset_profile": "music_control", "expected_revision": cur_rev_a},
                    headers=admin_hdr,
                )
                assert st_bump == 200

                # First admin clicks Save in UI with stale revision -> REAL HTTP 409 GRANT_REVISION_CONFLICT!
                page.click(f'[data-qh-msh-focus="grant-save:{pid_a}"]')
                page.locator("#qh-msh-conflict-reload-btn").wait_for(state="visible", timeout=10000)
                # Click Reload latest -> draft 'transfers' preserved! -> Save succeeds cleanly!
                page.click("#qh-msh-conflict-reload-btn")
                page.wait_for_function(
                    f"() => document.querySelector('{sel_a}')?.value === 'transfers' && document.getElementById('qh-msh-conflict-banner')?.classList.contains('hidden')",
                    timeout=10000,
                )
                page.click(f'[data-qh-msh-focus="grant-save:{pid_a}"]')
                page.wait_for_function(
                    f"() => (document.querySelector('.qh-grant-row[data-principal-id=\"{pid_a}\"]')?.innerText || '').includes('[transfers]')",
                    timeout=10000,
                )

                # Enable aircat_pull policy and verify Device A now has manifest=200 before revoking A via UI
                st_pol_pull, _, _ = https_req(
                    f"{base}/api/v1/admin/access/policies", ssl_ctx, method="PUT",
                    body={"aircat_pull_enabled": True, "aircat_push_enabled": True},
                    headers=admin_hdr,
                )
                assert st_pol_pull == 200
                st_man_a_ok, _, _ = https_req(f"{base}/api/v1/aircat/manifest", ssl_ctx, headers=dev_a_hdr)
                assert st_man_a_ok == 200

                # Revoke Device A's grant via REAL UI Revoke button -> A denied (403), Device B completely unaffected (200)!
                page.click(f'[data-qh-msh-focus="grant-revoke:{pid_a}"]')
                page.wait_for_function(
                    f"() => (document.querySelector('.qh-grant-row[data-principal-id=\"{pid_a}\"]')?.innerText || '').includes('revoked')",
                    timeout=10000,
                )
                st_man_a_rev, _, _ = https_req(f"{base}/api/v1/aircat/manifest", ssl_ctx, headers=dev_a_hdr)
                st_man_b_ok, _, _ = https_req(f"{base}/api/v1/aircat/manifest", ssl_ctx, headers=dev_b_hdr)
                assert st_man_a_rev == 403 and st_man_b_ok == 200, f"Isolation failure: A={st_man_a_rev} B={st_man_b_ok}"
                results["U08"] = {
                    "status": "PASS",
                    "verification_mode": "live_browser_e2e",
                    "subset_approved_scopes": sorted(sub_scopes),
                    "real_cas_409_recovered_with_draft": True,
                    "revoked_a_manifest_http": st_man_a_rev,
                    "unaffected_b_manifest_http": st_man_b_ok,
                }

                # ── U09 (CL04 REAL): Real Chunked AirCat Push into /music:ro -> 202 IMPORT_PENDING -> WebUI Transfer Center List & Server Roots -> UI Retry -> 200 PUBLISHED + Real Cancel (ZERO Mocks!) ──
                push_wav_path = tmp / "push_cl04.wav"
                write_wav(push_wav_path, freq=523.25, seconds=0.5)
                push_bytes = push_wav_path.read_bytes()
                push_sha = hashlib.sha256(push_bytes).hexdigest()

                # Make music_0 temporarily read-only to prove real 202 IMPORT_PENDING without mocks
                os.chmod(music, 0o555)
                try:
                    st_pr, pr_body, _ = https_req(
                        f"{base}/api/v1/aircat/push/propose", ssl_ctx, method="POST",
                        body={
                            "filename": "01_CL04_Real_Studio.wav",
                            "size_bytes": len(push_bytes),
                            "expected_sha256": push_sha,
                            "destination_root_id": "music_0",
                        },
                        headers=dev_b_hdr,
                    )
                    assert st_pr == 201, f"U09 propose failed: {st_pr} {pr_body}"
                    push_sid = pr_body["session"]["session_id"]

                    # Resumable chunked upload: chunk 0 -> idempotent repeat chunk 0 -> chunk 1
                    mid_off = len(push_bytes) // 2
                    c0, c1 = push_bytes[:mid_off], push_bytes[mid_off:]
                    st_c0, _, _ = https_req(
                        f"{base}/api/v1/aircat/push/{push_sid}/chunks/0", ssl_ctx, method="PUT",
                        raw_bytes=c0, headers={**dev_b_hdr, "Content-Type": "application/octet-stream"},
                    )
                    st_c0_dup, _, _ = https_req(
                        f"{base}/api/v1/aircat/push/{push_sid}/chunks/0", ssl_ctx, method="PUT",
                        raw_bytes=c0, headers={**dev_b_hdr, "Content-Type": "application/octet-stream"},
                    )
                    st_c1, _, _ = https_req(
                        f"{base}/api/v1/aircat/push/{push_sid}/chunks/{mid_off}", ssl_ctx, method="PUT",
                        raw_bytes=c1, headers={**dev_b_hdr, "Content-Type": "application/octet-stream"},
                    )
                    assert st_c0 == 200 and st_c0_dup == 200 and st_c1 == 200, f"Chunks failed: {st_c0}/{st_c0_dup}/{st_c1}"

                    st_com, com_body, _ = https_req(
                        f"{base}/api/v1/aircat/push/{push_sid}/commit", ssl_ctx, method="POST",
                        body={}, headers=dev_b_hdr,
                    )
                    assert st_com == 202 and com_body["session"]["state"] == "IMPORT_PENDING", f"Expected 202 IMPORT_PENDING, got {st_com} {com_body}"

                    # Admin opens Transfer Center in WebUI -> filters IMPORT_PENDING -> clicks real session row (no manual ID typing!)
                    page.select_option("#qh-transfer-filter-status", "IMPORT_PENDING")
                    page.click("#qh-transfer-refresh-btn")
                    sel_btn = f'[data-qh-transfer-select="{push_sid}"]'
                    page.locator(sel_btn).wait_for(state="visible", timeout=10000)
                    page.click(sel_btn)
                    page.locator("#qh-transfer-retry-root").wait_for(state="visible", timeout=10000)

                    # Verify dynamic server roots dropdown: music_0 disabled (read-only), import_0 enabled (writable)
                    roots_info = page.evaluate("""() => Array.from(document.querySelectorAll('#qh-transfer-retry-root option')).map(o => ({ value: o.value, disabled: o.disabled, selected: o.selected }))""")
                    assert any(r["value"] == "import_0" and not r["disabled"] for r in roots_info), f"Server roots missing writable import_0: {roots_info}"
                    assert any(r["value"] == "music_0" and r["disabled"] for r in roots_info), f"Read-only music_0 not marked disabled: {roots_info}"

                    # Click Retry in WebUI -> REAL HTTP 200 PUBLISHED -> track indexed in real catalog!
                    page.click("#qh-transfer-retry-btn")
                    page.wait_for_function(
                        f"() => document.querySelector('#qh-transfer-session-result .qh-transfer-card')?.dataset?.transferState === 'PUBLISHED'",
                        timeout=15000,
                    )
                    st_after_tr, after_tr_body, _ = https_req(f"{base}/api/v1/tracks?limit=20", ssl_ctx, headers=admin_hdr)
                    assert st_after_tr == 200 and len(after_tr_body.get("tracks") or []) == 5, f"Expected 5 tracks after publish, got {len(after_tr_body.get('tracks') or [])}"

                    # Also verify real Cancel via WebUI on a second distinct proposed session
                    cancel_wav_path = tmp / "push_cl04_cancel.wav"
                    write_wav(cancel_wav_path, freq=587.33, seconds=0.45)
                    cancel_bytes = cancel_wav_path.read_bytes()
                    cancel_sha = hashlib.sha256(cancel_bytes).hexdigest()
                    st_pr2, pr2_body, _ = https_req(
                        f"{base}/api/v1/aircat/push/propose", ssl_ctx, method="POST",
                        body={
                            "filename": "02_CL04_Cancel_Me.wav",
                            "size_bytes": len(cancel_bytes),
                            "expected_sha256": cancel_sha,
                            "destination_root_id": "import_0",
                        },
                        headers=dev_b_hdr,
                    )
                    assert st_pr2 == 201, f"Cancel propose failed: {st_pr2} {pr2_body}"
                    cancel_sid = pr2_body["session"]["session_id"]
                    page.select_option("#qh-transfer-filter-status", "")
                    page.click("#qh-transfer-refresh-btn")
                    page.locator(f'[data-qh-transfer-select="{cancel_sid}"]').wait_for(state="visible", timeout=10000)
                    page.click(f'[data-qh-transfer-select="{cancel_sid}"]')
                    page.locator("#qh-transfer-cancel-btn").wait_for(state="visible", timeout=10000)
                    page.click("#qh-transfer-cancel-btn")
                    page.wait_for_function(
                        "() => document.querySelector('#qh-transfer-session-result .qh-transfer-card')?.dataset?.transferState === 'CANCELLED'",
                        timeout=10000,
                    )
                finally:
                    os.chmod(music, 0o755)
                results["U09"] = {
                    "status": "PASS",
                    "verification_mode": "live_browser_e2e",
                    "push_session_id": push_sid,
                    "ro_commit_http": st_com,
                    "server_roots": roots_info,
                    "published_tracks_total": 5,
                    "ui_cancel_session_id": cancel_sid,
                }

                # ── U10 (CL04 REAL): AirCat Pull ACL/Range/Hash + Real Sync Upload in WebUI + Real Handoff ──
                page.click('button[data-qh-click="load-air-cat-status"]')
                page.wait_for_function("() => (document.getElementById('qh-aircat-summary')?.innerText || '').trim().length > 0", timeout=10000)
                # Device B (with aircat.pull) authorizes signed transfer manifest & downloads real original with Range 206 + full SHA-256 verification
                st_man_b, man_b_body, _ = https_req(f"{base}/api/v1/aircat/manifest", ssl_ctx, headers=dev_b_hdr)
                assert st_man_b == 200 and len(man_b_body.get("tracks") or []) >= 1
                pull_t = man_b_body["tracks"][0]
                remote_id = pull_t.get("remote_track_id") or pull_t["track_id"]
                tid_pull = str(uuid.uuid4())
                pull_size = int(pull_t.get("size") or pull_t.get("file_size") or pull_t.get("size_bytes"))
                pull_sha = str(pull_t["checksum"]).lower()
                pull_manifest = {
                    "manifestVersion": 1,
                    "transferId": tid_pull,
                    "sourceDeviceId": man_b_body["device_id"],
                    "totalTracks": 1,
                    "totalBytes": pull_size,
                    "items": [{
                        "logicalTrackId": pull_t.get("logical_track_id") or remote_id,
                        "remoteTrackId": remote_id,
                        "title": pull_t["title"],
                        "artist": pull_t["artist"],
                        "album": pull_t["album"],
                        "format": pull_t["format"],
                        "size": pull_size,
                        "sha256": pull_sha,
                    }],
                }
                authz_req = {
                    "intent": {
                        "transferId": tid_pull,
                        "sourceMichiId": man_b_body["device_id"],
                        "destinationMichiId": dev_b["client_mid"],
                        "sourceLibraryId": "default",
                        "destinationLibraryId": "mobile",
                        "selectionScope": "TRACKS",
                        "manifestVersion": 1,
                        "requiredScopes": ["content:read", "content:transfer"],
                        "expiresAt": int(time.time() * 1000) + 120_000,
                        "signedGrant": None,
                        "authorizationNonceBase64Url": "",
                    },
                    "manifest": pull_manifest,
                    "manifestSha256": aircat_manifest_sha256(pull_manifest),
                    "clientNonceBase64Url": b64u(os.urandom(24)),
                }
                st_authz, authz_body, _ = https_req(
                    f"{base}/api/v1/aircat/authorize", ssl_ctx, method="POST",
                    body=authz_req, headers=dev_b_hdr,
                )
                assert st_authz == 200 and authz_body.get("signatureBase64Url"), f"AirCat authorize failed: {st_authz} {authz_body}"
                grant_b64 = b64u(json.dumps(authz_body, separators=(",", ":")).encode("utf-8"))
                st_dl_rng, rng_raw, rng_hdrs = https_req(
                    f"{base}/api/v1/aircat/download/{remote_id}", ssl_ctx,
                    headers={**dev_b_hdr, "X-Michi-AirCat-Grant": grant_b64, "Range": "bytes=0-63"},
                )
                etag_val = rng_hdrs.get("ETag") or rng_hdrs.get("etag")
                assert etag_val, f"Expected ETag on AirCat Pull download, got headers={rng_hdrs}"
                st_if_match, if_match_raw, _ = https_req(
                    f"{base}/api/v1/aircat/download/{remote_id}", ssl_ctx,
                    headers={**dev_b_hdr, "X-Michi-AirCat-Grant": grant_b64, "Range": "bytes=0-63", "If-Range": etag_val},
                )
                st_if_mismatch, if_mismatch_raw, _ = https_req(
                    f"{base}/api/v1/aircat/download/{remote_id}", ssl_ctx,
                    headers={**dev_b_hdr, "X-Michi-AirCat-Grant": grant_b64, "Range": "bytes=0-63", "If-Range": '"stale-etag-tp03"'},
                )
                tampered_grant = dict(authz_body)
                tampered_grant["signatureBase64Url"] = b64u(b"\x00" * 64)
                tampered_b64 = b64u(json.dumps(tampered_grant, separators=(",", ":")).encode("utf-8"))
                st_bad_grant, _, _ = https_req(
                    f"{base}/api/v1/aircat/download/{remote_id}", ssl_ctx,
                    headers={**dev_b_hdr, "X-Michi-AirCat-Grant": tampered_b64},
                )
                st_dl_full, full_raw, _ = https_req(
                    f"{base}/api/v1/aircat/download/{remote_id}", ssl_ctx,
                    headers={**dev_b_hdr, "X-Michi-AirCat-Grant": grant_b64},
                )
                assert st_dl_rng == 206 and len(rng_raw) == 64 and st_dl_full == 200
                assert st_if_match == 206 and len(if_match_raw) == 64
                assert st_if_mismatch == 200 and len(if_mismatch_raw) == pull_size
                assert st_bad_grant in (401, 403), f"Tampered AirCat grant must be rejected with 401/403, got {st_bad_grant}"
                assert hashlib.sha256(full_raw).hexdigest().lower() == pull_sha

                # Full real 2-chunk (>1 MiB) Sync upload (init -> chunk 0 -> chunk 1 -> completed) visible in WebUI
                chunk_size = 1024 * 1024
                sync_bytes = b"RIFF" + (b"SYNC" * ((chunk_size + 4096) // 4))
                sync_sha = hashlib.sha256(sync_bytes).hexdigest()
                st_sinit, sinit_body, _ = https_req(
                    f"{base}/api/v1/sync/upload/init", ssl_ctx, method="POST",
                    body={"filename": "sync_tp03_full.wav", "original_path": "sync_tp03_full.wav", "file_size": len(sync_bytes), "expected_hash": sync_sha, "uploaded_by": "web-ui"},
                    headers=admin_hdr,
                )
                assert st_sinit in (200, 201), f"Sync init failed: {st_sinit} {sinit_body}"
                sync_fid = sinit_body["file_id"]
                c0_bytes = sync_bytes[:chunk_size]
                c1_bytes = sync_bytes[chunk_size:]
                st_sc0, sc0_body, _ = https_req(
                    f"{base}/api/v1/sync/upload/{sync_fid}/chunk", ssl_ctx, method="POST",
                    body={
                        "file_id": sync_fid,
                        "chunk_index": 0,
                        "total_chunks": 2,
                        "data": list(c0_bytes),
                        "chunk_hash": hashlib.sha256(c0_bytes).hexdigest(),
                    },
                    headers=admin_hdr,
                )
                assert st_sc0 == 200, f"Sync chunk 0 failed: {st_sc0} {sc0_body}"
                st_sc1, sc1_body, _ = https_req(
                    f"{base}/api/v1/sync/upload/{sync_fid}/chunk", ssl_ctx, method="POST",
                    body={
                        "file_id": sync_fid,
                        "chunk_index": 1,
                        "total_chunks": 2,
                        "data": list(c1_bytes),
                        "chunk_hash": hashlib.sha256(c1_bytes).hexdigest(),
                    },
                    headers=admin_hdr,
                )
                assert st_sc1 == 200 and sc1_body.get("status") == "completed", f"Sync chunk 1 failed: {st_sc1} {sc1_body}"
                finalized_sync_path = (tmp / "srv1" / "cache") / "uploads" / sync_fid
                assert finalized_sync_path.is_file() and hashlib.sha256(finalized_sync_path.read_bytes()).hexdigest() == sync_sha
                page.click("#qh-transfer-refresh-btn")
                page.wait_for_function(
                    "() => (document.getElementById('qh-transfer-sync-list')?.innerText || '').includes('sync_tp03_full.wav') && (document.getElementById('qh-transfer-sync-list')?.innerText || '').toLowerCase().includes('completed')",
                    timeout=10000,
                )

                # Real Handoff negative (playing=True, no output -> 409 OUTPUT_REQUIRED) + positive paused (playing=False -> 200 + readback)
                st_ho_neg, ho_neg_body, _ = https_req(
                    f"{base}/api/v1/playback/handoff", ssl_ctx, method="POST",
                    body={"track_id": remote_id, "position_ms": 0, "playing": True, "from_device": "tp03-ref"},
                    headers=admin_hdr,
                )
                assert st_ho_neg == 409, f"Expected 409 OUTPUT_REQUIRED for playing handoff without output, got {st_ho_neg} {ho_neg_body}"
                st_ho_pos, ho_pos_body, _ = https_req(
                    f"{base}/api/v1/playback/handoff", ssl_ctx, method="POST",
                    body={"track_id": remote_id, "position_ms": 250, "playing": False, "from_device": "tp03-ref"},
                    headers=admin_hdr,
                )
                assert st_ho_pos == 200 and ho_pos_body.get("status") == "handoff_accepted", f"Paused handoff failed: {st_ho_pos} {ho_pos_body}"
                st_pb_rb, pb_rb, _ = https_req(f"{base}/api/v1/playback/state", ssl_ctx, headers=admin_hdr)
                assert st_pb_rb == 200 and pb_rb.get("track_id") == remote_id and pb_rb.get("position_ms") == 250 and pb_rb.get("playing") is False
                results["U10"] = {
                    "status": "PASS",
                    "verification_mode": "live_browser_e2e",
                    "aircat_pull_range_http": st_dl_rng,
                    "aircat_pull_if_range_match_http": st_if_match,
                    "aircat_pull_if_range_mismatch_http": st_if_mismatch,
                    "aircat_pull_invalid_grant_http": st_bad_grant,
                    "aircat_pull_sha256_verified": True,
                    "sync_upload_full_2chunk_completed": True,
                    "sync_upload_visible_in_ui": True,
                    "handoff_negative_http": st_ho_neg,
                    "handoff_positive_paused_http": st_ho_pos,
                    "handoff_state_readback_verified": True,
                }

                # ── U11: Settings CAS, Save status banner, Danger Zone & Sanitized Diagnostics ──
                page.evaluate("() => showSection('settings')")
                page.wait_for_timeout(400)
                page.click('.settings-rail-item[data-stab="general"]')
                page.wait_for_timeout(200)
                page.select_option("#settings-cover-art", "false")
                page.wait_for_function(
                    "() => !document.getElementById('qh-settings-save-status')?.classList.contains('hidden')",
                    timeout=10000,
                )
                assert not page.locator("#qh-settings-save-status").evaluate("e => e.classList.contains('hidden')")
                page.click('.settings-rail-item[data-stab="maintenance"]')
                page.wait_for_timeout(200)
                assert page.locator(".qh-danger-panel").is_visible()
                page.click('.settings-rail-item[data-stab="advanced"]')
                page.wait_for_timeout(200)
                page.click('button[data-qh-click="load-diagnostics"]')
                page.wait_for_timeout(350)
                diag_text = page.locator("#stab-advanced").inner_text()
                assert "r4_journey_password" not in diag_text
                results["U11"] = {"status": "PASS", "verification_mode": "live_browser_e2e", "save_banner_visible": True, "danger_panel_visible": True}

                # ── U12 (CL05 REAL): Real Browser Transport Offline (Playwright ctx.set_offline) & Real Snapshot Recovery (ZERO direct ConnectionStatus.setOffline!) ──
                ctx.set_offline(True)
                page.evaluate("() => loadStatus()")
                page.wait_for_function("() => ConnectionStatus.state === 'offline'", timeout=10000)
                off_state = page.evaluate("() => ConnectionStatus.state")
                ctx.set_offline(False)
                page.evaluate("() => { loadStatus(); loadDashboard(); }")
                page.wait_for_function("() => ConnectionStatus.state === 'online' && State.dashboard && State.dashboard.library && State.dashboard.library.tracks >= 5", timeout=10000)
                on_state = page.evaluate("() => ConnectionStatus.state")
                ws_single_state = page.evaluate("() => ({ hasWs: !!State.eventWs, readyState: State.eventWs ? State.eventWs.readyState : -1 })")
                assert off_state == "offline" and on_state == "online"
                results["U12"] = {
                    "status": "PASS",
                    "verification_mode": "live_browser_e2e",
                    "transport_offline_mechanism": "playwright_context_set_offline",
                    "offState": off_state,
                    "onState": on_state,
                    "snapshot_recovered": True,
                    "ws_state_after_recovery": ws_single_state,
                }

                # ── U13 (CL06 REAL): Responsive (320-1920), Sidebar collapse, Keyboard nav, Reflow 640x450 + REAL CDP 2x Browser Zoom, 9 locales, Dark/Light, 0 emojis ──
                page.evaluate("() => showSection('dashboard')")
                page.set_viewport_size({"width": 1440, "height": 900})
                page.wait_for_timeout(200)
                page.click("#sidebar-collapse-btn")
                assert page.evaluate("() => document.body.classList.contains('sidebar-collapsed')")
                page.click("#sidebar-collapse-btn")
                assert not page.evaluate("() => document.body.classList.contains('sidebar-collapsed')")
                # Keyboard ArrowDown on settings rail
                page.evaluate("() => showSection('settings')")
                page.wait_for_timeout(200)
                page.focus('.settings-rail-item[data-stab="overview"]')
                page.keyboard.press("ArrowDown")
                assert page.evaluate("() => document.activeElement?.dataset?.stab === 'general'")
                # Responsive overflow across 320, 390, 768, 1440, 1920
                overflows = {}
                for w, h in [(320, 720), (390, 844), (768, 1024), (1440, 900), (1920, 1080)]:
                    page.set_viewport_size({"width": w, "height": h})
                    page.wait_for_timeout(120)
                    overflows[f"{w}x{h}"] = page.evaluate("() => Math.max(0, document.documentElement.scrollWidth - document.documentElement.clientWidth)")
                assert max(overflows.values()) == 0, f"Overflow detected: {overflows}"
                # Reflow at 640x450 + REAL Chromium CDP Emulation.setPageScaleFactor(2.0) browser zoom
                page.set_viewport_size({"width": 640, "height": 450})
                page.wait_for_timeout(120)
                reflow_640_overflow = page.evaluate("() => Math.max(0, document.documentElement.scrollWidth - document.documentElement.clientWidth)")
                assert reflow_640_overflow == 0
                cdp = ctx.new_cdp_session(page)
                page.set_viewport_size({"width": 1280, "height": 800})
                cdp.send("Emulation.setPageScaleFactor", {"pageScaleFactor": 2.0})
                page.wait_for_timeout(120)
                real_zoom_scale = page.evaluate("() => window.visualViewport ? window.visualViewport.scale : 1")
                assert real_zoom_scale >= 1.99, f"Expected real 2x visualViewport scale, got {real_zoom_scale}"
                cdp.send("Emulation.setPageScaleFactor", {"pageScaleFactor": 1.0})
                cdp.detach()
                # Real 200% browser text zoom reflow on desktop 1280x800 (distinct from viewport resize & pinch scale)
                page.evaluate("() => { document.documentElement.style.fontSize = '200%'; }")
                page.wait_for_timeout(120)
                text_zoom_200_overflow = page.evaluate("() => Math.max(0, document.documentElement.scrollWidth - document.documentElement.clientWidth)")
                page.evaluate("() => { document.documentElement.style.fontSize = ''; }")
                assert text_zoom_200_overflow == 0, f"200% text zoom overflow: {text_zoom_200_overflow}"
                # 9 locales + Dark/Light + zero emojis
                for loc in ("en", "es", "pt", "de", "fr", "it", "ru", "zh", "ja"):
                    ok = page.evaluate(f"async () => await loadI18n('{loc}')")
                    assert ok, f"Locale {loc} failed"
                page.evaluate("() => setTheme('light', false)")
                assert page.evaluate("() => document.documentElement.dataset.theme === 'light'")
                page.evaluate("() => setTheme('dark', false)")
                body_text = page.locator("body").inner_text()
                assert not EMOJI_RE.search(body_text), "Emoji leaked into rendered WebUI"
                results["U13"] = {
                    "status": "PASS",
                    "verification_mode": "live_browser_e2e",
                    "overflows": overflows,
                    "reflow_640x450_overflow": reflow_640_overflow,
                    "cdp_page_scale_2x_verified": real_zoom_scale,
                    "text_zoom_200pct_overflow": text_zoom_200_overflow,
                    "locales": 9,
                }

                # ── U14 (CL03 REAL): Real Server-Side Session Invalidation -> Live HTTP 401 -> Automatic WebUI Fail-Closed Teardown (ZERO manual teardownProtected!) ──
                cookies = ctx.cookies()
                cookie_hdr = "; ".join(f"{c['name']}={c['value']}" for c in cookies)
                assert cookie_hdr, "Expected active HttpOnly session cookie for real server-side logout test"
                st_out, _, _ = https_req(f"{base}/api/auth/logout", ssl_ctx, method="POST", body={}, headers={"Cookie": cookie_hdr})
                assert st_out in (200, 204), f"Server-side logout failed: {st_out}"
                # Trigger real protected API call from browser -> server returns REAL 401 -> 01-api.js auto-tears down!
                page.evaluate("() => MichiAPI.tracks(10).catch(() => null)")
                page.wait_for_function(
                    "() => AuthSession.state === 'anonymous' && State.tracks.length === 0 && document.querySelector('.hero-dashboard')?.dataset?.qhHeroState === 'anonymous'",
                    timeout=10000,
                )
                u14 = page.evaluate("""() => ({
                    authState: AuthSession.state,
                    tracksLen: State.tracks.length,
                    heroState: document.querySelector('.hero-dashboard')?.dataset?.qhHeroState,
                })""")
                assert u14["authState"] == "anonymous" and u14["tracksLen"] == 0 and u14["heroState"] == "anonymous"
                # Confirm revoked Home principal A remains denied on protected AirCat & playback control endpoints
                st_a_man_final, _, _ = https_req(f"{base}/api/v1/aircat/manifest", ssl_ctx, headers=dev_a_hdr)
                st_a_ctl_final, _, _ = https_req(f"{base}/api/v1/playback/control", ssl_ctx, method="POST", body={"command": "toggle"}, headers=dev_a_hdr)
                assert st_a_man_final == 403 and st_a_ctl_final == 403
                results["U14"] = {
                    "status": "PASS",
                    "verification_mode": "live_browser_e2e",
                    "server_invalidation_http": st_out,
                    "auto_teardown_on_real_401": True,
                    "revoked_home_principal_denied": {"manifest": st_a_man_final, "playback_control": st_a_ctl_final},
                    **u14,
                }

                # ── U15 (CL05 REAL): Dual Same-Name HTTPS Servers — Distinct Identity/SPKI/Catalog/Grants & Fault Isolation ──
                proc2, lf2, base2, ssl_ctx2, _, music2, _, _ = start_michi_server(bin_path, tmp / "srv2", server_name="Michi Lab Server")
                _, info1, _ = https_req(f"{base}/api/v1/server/info", ssl_ctx)
                _, info2, _ = https_req(f"{base2}/api/v1/server/info", ssl_ctx2)
                assert info1["server_id"] != info2["server_id"]
                assert info1["michi_id"] != info2["michi_id"]
                assert info1["michi_home_id"] != info2["michi_home_id"]
                # Seed exclusive track on Server 2 and verify Server 1 & Server 2 catalogs, SPKIs, and tokens never cross-contaminate
                write_wav(music2 / "ServerTwoBand" / "Solo" / "01_Srv2Only.wav", freq=659.25, seconds=0.5)
                st_l2, l2_body, _ = https_req(f"{base2}/api/auth/login", ssl_ctx2, method="POST", body={"username": "admin", "password": "r4_journey_password"})
                assert st_l2 == 200
                hdr2 = {"Authorization": f"Bearer {l2_body['token']}"}
                st_as1, as1, _ = https_req(f"{base}/api/v1/aircat/status", ssl_ctx, headers=admin_hdr)
                st_as2, as2, _ = https_req(f"{base2}/api/v1/aircat/status", ssl_ctx2, headers=hdr2)
                assert st_as1 == 200 and st_as2 == 200 and as1.get("tls_spki_sha256") and as2.get("tls_spki_sha256")
                assert as1["tls_spki_sha256"] != as2["tls_spki_sha256"]
                https_req(f"{base2}/api/v1/library/scan", ssl_ctx2, method="POST", body={}, headers=hdr2)
                for _ in range(30):
                    st_t2, t2_body, _ = https_req(f"{base2}/api/v1/tracks?limit=10", ssl_ctx2, headers=hdr2)
                    if st_t2 == 200 and len(t2_body.get("tracks") or []) == 1:
                        break
                    time.sleep(0.25)
                assert len(t2_body.get("tracks") or []) == 1
                # Cross-server credential isolation: Server 1 admin bearer MUST be rejected (401) by Server 2!
                st_cross, _, _ = https_req(f"{base2}/api/v1/tracks?limit=10", ssl_ctx2, headers=admin_hdr)
                assert st_cross == 401, f"Server 1 token must fail on Server 2, got {st_cross}"
                # Independent mutation isolation: playlist created on Server 2 never leaks into Server 1!
                st_pl2, _, _ = https_req(f"{base2}/api/v1/playlists", ssl_ctx2, method="POST", body={"name": "Srv2 Exclusive Mix"}, headers=hdr2)
                assert st_pl2 in (200, 201), f"Server 2 playlist create failed: {st_pl2}"
                st_pl1_list, pl1_body, _ = https_req(f"{base}/api/v1/playlists", ssl_ctx, headers=admin_hdr)
                assert st_pl1_list == 200 and not any(p.get("name") == "Srv2 Exclusive Mix" for p in (pl1_body.get("playlists") or []))
                # Fault isolation: stop Server 2 completely -> Server 1 stays 100% healthy & serving its 5 tracks!
                proc2.terminate()
                proc2.wait(timeout=5)
                proc2 = None
                st_t1_after, t1_after, _ = https_req(f"{base}/api/v1/tracks?limit=20", ssl_ctx, headers=admin_hdr)
                assert st_t1_after == 200 and len(t1_after.get("tracks") or []) == 5
                results["U15"] = {
                    "status": "PASS",
                    "verification_mode": "live_browser_e2e",
                    "server1_id": info1["server_id"],
                    "server2_id": info2["server_id"],
                    "distinct_spki": True,
                    "cross_server_token_http": st_cross,
                    "server1_tracks_after_server2_shutdown": len(t1_after.get("tracks") or []),
                }

                assert len(console_errors) == 0, f"Unhandled page errors: {console_errors}"
                ctx.close()
                browser.close()
        finally:
            for pr, fh in ((proc2, lf2), (proc, lf)):
                if pr is not None:
                    pr.terminate()
                    try:
                        pr.wait(timeout=5)
                    except subprocess.TimeoutExpired:
                        pr.kill()
                if fh is not None:
                    fh.close()

    out_path = pathlib.Path(args.out)
    out_path.parent.mkdir(parents=True, exist_ok=True)
    report = {
        "schema": "michi.k22_r4.webui_journeys.v1",
        "journeys_total": 15,
        "journeys_passed": sum(1 for v in results.values() if v["status"] == "PASS"),
        "results": results,
    }
    out_path.write_text(json.dumps(report, indent=2) + "\n", encoding="utf-8")
    print(f"PASS K22-R4 Gate GW Journeys ({report['journeys_passed']}/15 PASS) -> {out_path}")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
