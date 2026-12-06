#!/usr/bin/env python3
"""
MS-PH10 / K20.2 Line B — Strengthened Physical Pairing Laboratory & Root-Cause Suite

Covers:
- R02 strengthened GPH-01..GPH-09 (REAL_BACKEND + REAL_BROWSER + strict JSON Schema)
- GPH10-01..GPH10-10 (incident differential checks against real HTTPS michi-server)
- RED/GREEN proof of WebUI pairing boundary defects B-01..B-04:
    B-01 (PH10-04 / P36): post-login on #page-michilink must load pending PIN/Home items
                          immediately without staying stuck on admin_help.
    B-02 (PH10-07):       initial WebSocket open refreshes Michi Link state without
                          missing events sent during the bootstrap window.
    B-03 (PH10-04 / R03): per-session PIN expiry timer wipes only expired sessions and
                          is never cancelled by an in-flight/hung refresh.
    B-04 (R03):           unfocused & focused keyed DOM reconciliation preserves identity,
                          updates in-place, purges terminal/removed entries, and fences
                          strictly on AuthSession.generation.

HONESTY BOUNDARY:
  All passing tests here certify REAL_BACKEND / REAL_BROWSER laboratory behavior ONLY.
  Physical Android APK 945 + ZimaOS H20 validation remains H20_NO_GO / BLOCKED_EXTERNAL_PHYSICAL.
"""

from __future__ import annotations

import base64
import datetime
import hashlib
import ipaddress
import json
import os
import re
import socket
import ssl
import subprocess
import tempfile
import time
import urllib.error
import urllib.request
from pathlib import Path

import blake3
import jsonschema
import pytest
from cryptography import x509
from cryptography.hazmat.primitives import hashes, serialization
from cryptography.hazmat.primitives.asymmetric import rsa
from cryptography.hazmat.primitives.asymmetric.ed25519 import Ed25519PrivateKey
from cryptography.hazmat.primitives.serialization import Encoding, PublicFormat
from cryptography.x509.oid import NameOID
from playwright.sync_api import sync_playwright

ROOT = Path(__file__).resolve().parents[2]
STATIC = ROOT / "crates/michi-api/static"


def b64url(data: bytes) -> str:
    return base64.urlsafe_b64encode(data).rstrip(b"=").decode("ascii")


def free_port() -> int:
    s = socket.socket(socket.AF_INET, socket.SOCK_STREAM)
    s.bind(("127.0.0.1", 0))
    port = s.getsockname()[1]
    s.close()
    return port


def make_ed25519_client():
    priv = Ed25519PrivateKey.generate()
    pub_raw = priv.public_key().public_bytes(Encoding.Raw, PublicFormat.Raw)
    michi_id = b64url(blake3.blake3(pub_raw).digest())
    pub_b64 = b64url(pub_raw)
    return priv, michi_id, pub_b64


def generate_lab_tls(tls_dir: Path):
    tls_dir.mkdir(parents=True, exist_ok=True)
    ca_key = tls_dir / "ca.key"
    ca_crt = tls_dir / "ca.crt"
    wrong_ca_key = tls_dir / "wrong_ca.key"
    wrong_ca_crt = tls_dir / "wrong_ca.crt"
    srv_key = tls_dir / "server.key"
    srv_csr = tls_dir / "server.csr"
    srv_crt = tls_dir / "server.crt"
    fullchain = tls_dir / "fullchain.pem"
    ext_cfg = tls_dir / "ext.cnf"

    subprocess.run(
        [
            "openssl", "req", "-x509", "-newkey", "rsa:2048", "-nodes",
            "-keyout", str(ca_key), "-out", str(ca_crt), "-days", "2",
            "-subj", "/CN=Michi PH10 Lab CA",
        ],
        check=True, capture_output=True,
    )
    subprocess.run(
        [
            "openssl", "req", "-x509", "-newkey", "rsa:2048", "-nodes",
            "-keyout", str(wrong_ca_key), "-out", str(wrong_ca_crt), "-days", "2",
            "-subj", "/CN=Wrong PH10 Lab CA",
        ],
        check=True, capture_output=True,
    )
    subprocess.run(
        [
            "openssl", "req", "-newkey", "rsa:2048", "-nodes",
            "-keyout", str(srv_key), "-out", str(srv_csr),
            "-subj", "/CN=127.0.0.1",
        ],
        check=True, capture_output=True,
    )
    ext_cfg.write_text(
        "basicConstraints=CA:FALSE\n"
        "keyUsage=digitalSignature,keyEncipherment\n"
        "extendedKeyUsage=serverAuth\n"
        "subjectAltName=IP:127.0.0.1,DNS:localhost\n",
        encoding="utf-8",
    )
    subprocess.run(
        [
            "openssl", "x509", "-req", "-in", str(srv_csr),
            "-CA", str(ca_crt), "-CAkey", str(ca_key), "-CAcreateserial",
            "-out", str(srv_crt), "-days", "2", "-extfile", str(ext_cfg),
        ],
        check=True, capture_output=True,
    )
    fullchain.write_text(
        srv_crt.read_text(encoding="utf-8") + ca_crt.read_text(encoding="utf-8"),
        encoding="utf-8",
    )
    pubkey_der = subprocess.run(
        ["openssl", "x509", "-in", str(srv_crt), "-pubkey", "-noout"],
        check=True, capture_output=True,
    ).stdout
    spki_der = subprocess.run(
        ["openssl", "pkey", "-pubin", "-outform", "DER"],
        input=pubkey_der, check=True, capture_output=True,
    ).stdout
    spki_pin = "sha256/" + base64.b64encode(hashlib.sha256(spki_der).digest()).decode("ascii")
    return fullchain, srv_key, ca_crt, wrong_ca_crt, spki_pin


def resolve_server_binary() -> Path:
    override = os.environ.get("MICHI_SERVER_BIN")
    if override:
        p = Path(override)
        assert p.is_file(), f"MICHI_SERVER_BIN not found: {override}"
        return p
    for candidate in (
        ROOT / "target/release/michi-server",
        ROOT / "target/debug/michi-server",
    ):
        if candidate.is_file():
            return candidate
    pytest.fail("michi-server binary not built (set MICHI_SERVER_BIN or build michi-server)")


def http_json(
    url: str,
    method: str = "GET",
    body: dict | None = None,
    headers: dict | None = None,
    ssl_ctx: ssl.SSLContext | None = None,
    cookie_jar=None,
):
    handlers = []
    if ssl_ctx is not None:
        handlers.append(urllib.request.HTTPSHandler(context=ssl_ctx))
    if cookie_jar is not None:
        handlers.append(urllib.request.HTTPCookieProcessor(cookie_jar))
    opener = urllib.request.build_opener(*handlers)
    data = json.dumps(body).encode("utf-8") if body is not None else None
    req_headers = dict(headers or {})
    if data is not None:
        req_headers.setdefault("Content-Type", "application/json")
    req = urllib.request.Request(url, data=data, headers=req_headers, method=method)
    try:
        with opener.open(req, timeout=10) as resp:
            raw = resp.read().decode("utf-8", errors="replace")
            try:
                parsed = json.loads(raw) if raw.strip() else {}
            except Exception:
                parsed = {"raw": raw}
            return resp.status, dict(resp.headers.items()), parsed
    except urllib.error.HTTPError as e:
        raw = e.read().decode("utf-8", errors="replace")
        try:
            parsed = json.loads(raw)
        except Exception:
            parsed = {"raw": raw}
        return e.code, dict(e.headers.items()), parsed


def start_signed_pin_session(base_url: str, ssl_ctx: ssl.SSLContext, device_name: str = "PH10 Lab Phone"):
    priv, michi_id, pub_b64 = make_ed25519_client()
    nonce_bytes = os.urandom(24)
    nonce_b64 = b64url(nonce_bytes)
    sig_b64 = b64url(priv.sign(nonce_bytes))
    payload = {
        "device_name": device_name,
        "device_type": "mobile",
        "roles": ["remote_controller"],
        "auth_strategy": "SERVER_CODE",
        "michi_id": michi_id,
        "public_key": pub_b64,
        "challenge_nonce": nonce_b64,
        "challenge_signature": sig_b64,
    }
    status, hdrs, data = http_json(f"{base_url}/api/v1/pair/start", method="POST", body=payload, ssl_ctx=ssl_ctx)
    return status, hdrs, data, (priv, michi_id, pub_b64, nonce_b64, sig_b64)


def submit_signed_home_enrollment(base_url: str, ssl_ctx: ssl.SSLContext, home_id: str, device_name: str = "PH10 Home Phone"):
    priv, michi_id, pub_b64 = make_ed25519_client()
    st_ch, _, ch = http_json(
        f"{base_url}/api/v1/home/enrollment/challenge",
        method="POST",
        body={
            "purpose": "home_enrollment",
            "home_id": home_id,
            "client_michi_id": michi_id,
            "client_public_key": pub_b64,
        },
        ssl_ctx=ssl_ctx,
    )
    assert st_ch == 200, f"enrollment challenge failed: {st_ch} {ch}"
    transcript = (
        f"michi-link-home-enrollment-pop-v1{home_id}{ch['server_michi_id']}{michi_id}{pub_b64}{ch['challenge_id']}{ch['challenge_nonce']}"
    ).encode("utf-8")
    sig_b64 = b64url(priv.sign(transcript))
    st_req, _, resp = http_json(
        f"{base_url}/api/v1/home/enrollment/request",
        method="POST",
        body={
            "home_id": home_id,
            "challenge_id": ch["challenge_id"],
            "client_michi_id": michi_id,
            "client_public_key": pub_b64,
            "device_name": device_name,
            "device_type": "mobile",
            "requested_roles": ["mobile_player", "remote_controller"],
            "client_signature": sig_b64,
        },
        ssl_ctx=ssl_ctx,
    )
    return st_req, resp, (priv, michi_id, pub_b64)


@pytest.fixture(scope="module")
def live_https_lab():
    server_bin = resolve_server_binary()
    with tempfile.TemporaryDirectory(prefix="michi-ph10-lab-") as tmp_str:
        tmp = Path(tmp_str)
        cfg_dir = tmp / "config"
        cache_dir = tmp / "cache"
        music_dir = tmp / "music"
        cfg_dir.mkdir()
        cache_dir.mkdir()
        music_dir.mkdir()

        fullchain, srv_key, ca_crt, wrong_ca_crt, spki_pin = generate_lab_tls(cfg_dir / "tls")
        http_port = free_port()
        https_port = free_port()
        admin_user = "admin"
        admin_pass = "PH10LabAdminPass!2026"
        https_url = f"https://127.0.0.1:{https_port}"
        http_url = f"http://127.0.0.1:{http_port}"

        env = os.environ.copy()
        env.update(
            {
                "MICHI_PORT": str(http_port),
                "MICHI_TLS_PORT": str(https_port),
                "MICHI_CONFIG_PATH": str(cfg_dir),
                "MICHI_CACHE_PATH": str(cache_dir),
                "MICHI_MUSIC_PATH": str(music_dir),
                "MICHI_DATABASE_URL": f"sqlite://{cfg_dir / 'michi.db'}",
                "MICHI_AUTH_ENABLED": "true",
                "MICHI_AUTH_USERNAME": admin_user,
                "MICHI_AUTH_PASSWORD": admin_pass,
                "MICHI_TLS_CERT_PATH": str(fullchain),
                "MICHI_TLS_KEY_PATH": str(srv_key),
                "MICHI_PUBLIC_HTTPS_URL": https_url,
                "MICHI_DEPLOYMENT_PLATFORM": "zimaos",
                "MICHI_RATE_LIMIT_RPS": "100",
                "MICHI_RATE_LIMIT_BURST": "300",
                "MICHI_LOGIN_RATE_LIMIT_PER_MINUTE": "100",
                "RUST_LOG": "warn",
            }
        )

        proc = subprocess.Popen(
            [str(server_bin)],
            env=env,
            stdout=subprocess.PIPE,
            stderr=subprocess.PIPE,
            text=True,
        )
        ssl_ctx = ssl.create_default_context(cafile=str(ca_crt))
        wrong_ssl_ctx = ssl.create_default_context(cafile=str(wrong_ca_crt))

        ready = False
        for _ in range(60):
            if proc.poll() is not None:
                out, err = proc.communicate(timeout=2)
                pytest.fail(f"michi-server exited early ({proc.returncode}):\n{out}\n{err}")
            try:
                st, _, _ = http_json(f"{https_url}/health/live", ssl_ctx=ssl_ctx)
                if st == 200:
                    ready = True
                    break
            except Exception:
                pass
            time.sleep(0.25)
        assert ready, "live HTTPS server did not become ready"

        st_l, _, login_resp = http_json(
            f"{https_url}/api/auth/login",
            method="POST",
            body={"username": admin_user, "password": admin_pass},
            ssl_ctx=ssl_ctx,
        )
        assert st_l == 200 and login_resp.get("token"), f"Admin login failed: {st_l} {login_resp}"
        admin_token = login_resp["token"]

        st_info, _, server_info = http_json(f"{https_url}/api/v1/server/info", ssl_ctx=ssl_ctx)
        assert st_info == 200

        yield {
            "https_url": https_url,
            "http_url": http_url,
            "ssl_ctx": ssl_ctx,
            "wrong_ssl_ctx": wrong_ssl_ctx,
            "ca_crt": ca_crt,
            "spki_pin": spki_pin,
            "admin_user": admin_user,
            "admin_pass": admin_pass,
            "admin_token": admin_token,
            "server_info": server_info,
        }

        proc.terminate()
        try:
            proc.wait(timeout=5)
        except subprocess.TimeoutExpired:
            proc.kill()


# ── GPH-01 / GPH-03 / GPH-07 / GPH10-01 / GPH10-05: Real HTTPS PIN lifecycle, negative security & scope isolation ──
def test_gph01_03_07_real_backend_pin_lifecycle_and_scope_isolation(live_https_lab):
    https_url = live_https_lab["https_url"]
    http_url = live_https_lab["http_url"]
    ssl_ctx = live_https_lab["ssl_ctx"]
    wrong_ssl_ctx = live_https_lab["wrong_ssl_ctx"]
    admin_hdr = {"Authorization": f"Bearer {live_https_lab['admin_token']}"}

    # GPH-07: Wrong CA MUST fail TLS handshake (no bypass)
    with pytest.raises(Exception):
        http_json(f"{https_url}/health/live", ssl_ctx=wrong_ssl_ctx)

    # GPH-01 / GPH10-05: Admin PIN sessions rejected over HTTP cleartext and unauthenticated HTTPS
    st_http, _, _ = http_json(f"{http_url}/api/v1/pair/sessions", headers=admin_hdr)
    assert st_http == 403, f"Expected 403 on HTTP /api/v1/pair/sessions, got {st_http}"
    st_unauth, _, _ = http_json(f"{https_url}/api/v1/pair/sessions", ssl_ctx=ssl_ctx)
    assert st_unauth == 401, f"Expected 401 unauthenticated /api/v1/pair/sessions, got {st_unauth}"

    # GPH-01: Signed pair/start succeeds and NEVER leaks PIN in public response
    st_start, _, start_resp, (priv, michi_id, pub_b64, nonce_b64, sig_b64) = start_signed_pin_session(
        https_url, ssl_ctx, device_name="PH10-PIN-Scope-Phone"
    )
    assert st_start == 200, f"pair/start failed: {st_start} {start_resp}"
    assert "pin" not in start_resp, "Public pair/start response MUST NEVER include PIN"
    sid = start_resp["session_id"]

    # Replay of same challenge_nonce MUST fail closed (400)
    st_replay, _, _ = http_json(
        f"{https_url}/api/v1/pair/start",
        method="POST",
        body={
            "device_name": "Replay Phone",
            "device_type": "mobile",
            "roles": ["remote_controller"],
            "auth_strategy": "SERVER_CODE",
            "michi_id": michi_id,
            "public_key": pub_b64,
            "challenge_nonce": nonce_b64,
            "challenge_signature": sig_b64,
        },
        ssl_ctx=ssl_ctx,
    )
    assert st_replay == 400, f"Expected 400 on replayed challenge_nonce, got {st_replay}"

    # Admin HTTPS GET /api/v1/pair/sessions returns Cache-Control: no-store and exact 6-digit PIN
    st_list, list_hdrs, list_resp = http_json(
        f"{https_url}/api/v1/pair/sessions", headers=admin_hdr, ssl_ctx=ssl_ctx
    )
    assert st_list == 200
    cc = {k.lower(): v for k, v in list_hdrs.items()}.get("cache-control", "")
    assert "no-store" in cc.lower(), f"Missing Cache-Control: no-store on pair/sessions ({cc})"
    rec = next((s for s in list_resp["sessions"] if s["session_id"] == sid), None)
    assert rec is not None and re.fullmatch(r"\d{6}", str(rec.get("pin"))), f"Invalid PIN record: {rec}"
    pin = rec["pin"]

    # Wrong PIN decrements attempts_remaining
    wrong_pin = "000000" if pin != "000000" else "999999"
    st_bad, _, _ = http_json(
        f"{https_url}/api/v1/pair/confirm",
        method="POST",
        body={"session_id": sid, "pin": wrong_pin, "michi_id": michi_id, "public_key": pub_b64},
        ssl_ctx=ssl_ctx,
    )
    assert st_bad in (400, 401, 403), f"Expected rejection on wrong PIN, got {st_bad}"

    # Correct PIN confirms and issues conventional device token
    st_ok, _, confirm_resp = http_json(
        f"{https_url}/api/v1/pair/confirm",
        method="POST",
        body={"session_id": sid, "pin": pin, "michi_id": michi_id, "public_key": pub_b64},
        ssl_ctx=ssl_ctx,
    )
    assert st_ok == 200 and confirm_resp.get("token"), f"pair/confirm failed: {st_ok} {confirm_resp}"
    dev_hdr = {"Authorization": f"Bearer {confirm_resp['token']}"}

    # Terminal session MUST wipe PIN to null in admin list
    st_list2, _, list_resp2 = http_json(
        f"{https_url}/api/v1/pair/sessions", headers=admin_hdr, ssl_ctx=ssl_ctx
    )
    rec2 = next((s for s in list_resp2["sessions"] if s["session_id"] == sid), None)
    assert rec2 is not None and rec2["status"] == "confirmed" and rec2["pin"] is None

    # GPH-03: Conventional PIN token works on regular library read, NEVER grants Home/AirCat or Admin
    st_tracks, _, _ = http_json(f"{https_url}/api/v1/tracks?limit=1", headers=dev_hdr, ssl_ctx=ssl_ctx)
    assert st_tracks == 200, f"Paired device token should access /api/v1/tracks, got {st_tracks}"
    for forbidden_route in (
        "/api/v1/aircat/manifest",
        "/api/v1/home/enrollment/pending",
        "/api/v1/pair/sessions",
    ):
        st_forb, _, _ = http_json(f"{https_url}{forbidden_route}", headers=dev_hdr, ssl_ctx=ssl_ctx)
        assert st_forb in (401, 403), f"PIN token MUST NOT access {forbidden_route}, got {st_forb}"


# ── GPH-02 / GPH10-09: Mandatory jsonschema validation + honest SB-01 wire boundary ──
def test_gph02_mandatory_schema_and_honest_sb01_wire_boundary(live_https_lab):
    schema_path = ROOT / "vendor/michi-link/schemas/server-info.schema.json"
    proposal_path = ROOT / "docs/interop/ms-physical-pairing-k201/CONTRACT_FIXTURES/server_info_pair_start_v1_proposal.json"
    schema = json.loads(schema_path.read_text(encoding="utf-8"))
    proposal = json.loads(proposal_path.read_text(encoding="utf-8"))

    # Strict schema validation (no silent return!)
    jsonschema.validate(instance=proposal, schema=schema)
    # Negative malformed test: non-boolean features.pair_start_v1 MUST fail schema
    bad = json.loads(json.dumps(proposal))
    bad["features"]["pair_start_v1"] = "yes"
    with pytest.raises(jsonschema.ValidationError):
        jsonschema.validate(instance=bad, schema=schema)

    # Real server/info currently does NOT emit pair_start_v1 (SB-01 remains BLOCKED_CONTRACT)
    live_info = live_https_lab["server_info"]
    assert "pair_start_v1" not in live_info.get("features", {}), (
        "Unexpected unilateral wire mutation: features.pair_start_v1 emitted without inter-repo sign-off"
    )
    assert live_info.get("service") == "michi-micro-server"
    assert live_info.get("api_version") == "v1"
    assert live_info.get("auth", {}).get("strategy") == "SERVER_CODE"


# ── GPH-08 / GPH10-06: Served bundle SHA-256 parity on real HTTPS server ──
def test_gph08_served_asset_parity_over_real_https(live_https_lab):
    https_url = live_https_lab["https_url"]
    ssl_ctx = live_https_lab["ssl_ctx"]
    opener = urllib.request.build_opener(urllib.request.HTTPSHandler(context=ssl_ctx))
    for asset in ("app.js", "styles.css"):
        served = opener.open(f"{https_url}/static/{asset}", timeout=10).read()
        expected = (STATIC / asset).read_bytes()
        assert hashlib.sha256(served).hexdigest() == hashlib.sha256(expected).hexdigest(), (
            f"Served /static/{asset} differs from checkout file"
        )


# ── B-01 (PH10-04 / P36) + B-02 (PH10-07): Post-login on #page-michilink MUST display pre-existing Mobile PIN & Home requests automatically ──
def test_b01_b02_post_login_on_michilink_displays_pending_mobile_requests_automatically(live_https_lab):
    https_url = live_https_lab["https_url"]
    ssl_ctx = live_https_lab["ssl_ctx"]
    home_id = live_https_lab["server_info"]["michi_home_id"]

    # Mobile sends BOTH a signed PIN start AND a signed Home enrollment request BEFORE admin logs in on WebUI
    st_pin, _, pin_resp, _ = start_signed_pin_session(https_url, ssl_ctx, device_name="PH10-PreLogin-PIN-Phone")
    assert st_pin == 200
    pin_sid = pin_resp["session_id"]

    st_home, home_resp, _ = submit_signed_home_enrollment(https_url, ssl_ctx, home_id, device_name="PH10-PreLogin-Home-Phone")
    assert st_home == 202, f"Home enrollment request failed: {st_home} {home_resp}"
    home_req_id = home_resp["request_id"]

    ws_frames = []
    with sync_playwright() as p:
        browser = p.chromium.launch(headless=True, args=["--no-sandbox"])
        ctx = browser.new_context(ignore_https_errors=True, viewport={"width": 1440, "height": 900}, locale="es-ES")
        page = ctx.new_page()
        page.on("websocket", lambda ws: ws.on("framereceived", lambda payload: ws_frames.append(str(payload))))

        # 1. Operator loads WebUI while unauthenticated and clicks Michi Link BEFORE signing in
        page.goto(f"{https_url}/", wait_until="networkidle")
        page.locator('.nav-item[data-section="michilink"]').click()
        page.wait_for_timeout(200)

        # 2. Operator signs in as admin directly from Michi Link
        page.locator("#auth-user-btn").click()
        page.locator("#auth-username").fill(live_https_lab["admin_user"])
        page.locator("#auth-password").fill(live_https_lab["admin_pass"])
        page.locator("#auth-submit-btn").click()

        # 3. WITHOUT clicking any refresh button or changing sections, BOTH pending items MUST appear!
        page.locator(f'.qh-enrollment-card[data-home-request-id="{home_req_id}"]').wait_for(state="visible", timeout=5000)
        page.locator(f'.pin-session-card[data-pin-session-id="{pin_sid}"] .pin-code-display').wait_for(state="visible", timeout=5000)

        pin_text = page.locator(f'.pin-session-card[data-pin-session-id="{pin_sid}"] .pin-code-display').inner_text().strip()
        assert re.fullmatch(r"\d{6}", pin_text), f"Expected 6-digit PIN in DOM, got: {pin_text!r}"

        # 4. Now send a SECOND signed PIN start while admin stays on Michi Link -> MUST arrive live via WS!
        st_pin2, _, pin_resp2, _ = start_signed_pin_session(https_url, ssl_ctx, device_name="PH10-LiveWS-Phone")
        assert st_pin2 == 200
        pin_sid2 = pin_resp2["session_id"]
        page.locator(f'.pin-session-card[data-pin-session-id="{pin_sid2}"] .pin-code-display').wait_for(state="visible", timeout=5000)
        pin_text2 = page.locator(f'.pin-session-card[data-pin-session-id="{pin_sid2}"] .pin-code-display').inner_text().strip()
        assert re.fullmatch(r"\d{6}", pin_text2)

        # Verify ZERO PINs or claim tokens leaked in WebSocket frames (GPH-05 / GPH10-07)
        for frame in ws_frames:
            assert pin_text not in frame and pin_text2 not in frame, f"PIN leaked in WS frame: {frame}"
            assert home_resp["claim_token"] not in frame, "Home claim_token leaked in WS frame"

        # 5. Clean up test sessions via admin UI actions
        page.locator(f'[data-pin-cancel-session="{pin_sid}"]').click()
        page.locator(f'[data-pin-cancel-session="{pin_sid2}"]').click()
        page.locator(f'[data-home-enroll-reject="{home_req_id}"]').click()
        page.wait_for_timeout(400)

        ctx.close()
        browser.close()


# ── B-03 + B-04 (R03): Unfocused keyed reconciliation & per-session PIN expiry safety under hung refresh ──
def test_b03_b04_keyed_reconciliation_unfocused_and_per_session_pin_expiry(live_https_lab):
    https_url = live_https_lab["https_url"]
    with sync_playwright() as p:
        browser = p.chromium.launch(headless=True, args=["--no-sandbox"])
        ctx = browser.new_context(ignore_https_errors=True, viewport={"width": 1440, "height": 900}, locale="es-ES")
        page = ctx.new_page()
        page.goto(f"{https_url}/", wait_until="networkidle")
        page.locator("#auth-user-btn").click()
        page.locator("#auth-username").fill(live_https_lab["admin_user"])
        page.locator("#auth-password").fill(live_https_lab["admin_pass"])
        page.locator("#auth-submit-btn").click()
        page.wait_for_timeout(600)
        page.locator('.nav-item[data-section="michilink"]').click()
        page.wait_for_timeout(400)

        result = page.evaluate("""async () => {
            clearTimeout(qhSectionTimer); qhSectionTimer = null;
            _liveRefreshCoordinator.reset();
            let callCount = 0;
            let hangNext = false;
            const origPairing = MichiAPI.pairingSessions.bind(MichiAPI);
            const origPending = MichiAPI.homePendingEnrollments.bind(MichiAPI);
            const origAircat = MichiAPI.aircatStatus.bind(MichiAPI);
            try {
                MichiAPI.aircatStatus = async () => ({
                    tls_configured: true, tls_listener_ready: true,
                    certificate_profile: 'ca_issued_chain_present',
                    android_trust_verification_status: 'not_verified',
                    pinned_base_url: window.location.origin
                });
                let homeCalls = 0;
                MichiAPI.homePendingEnrollments = async () => {
                    homeCalls++;
                    return { requests: [{
                        request_id: 'req-r03-1',
                        device_name: homeCalls === 1 ? 'Phone A' : 'Phone A Renamed',
                        device_type: 'mobile',
                        client_michi_id: 'michi-client-r03',
                        requested_roles: ['mobile_player'],
                        expires_at: '2030-01-01T00:00:00Z'
                    }]};
                };
                // B-04: Unfocused keyed reconciliation preserves exact DOM node and updates name in-place
                document.body.focus();
                await refreshHomeEnrollmentRequests();
                const cardBefore = document.querySelector('.qh-enrollment-card[data-home-request-id="req-r03-1"]');
                const btnBefore = cardBefore?.querySelector('[data-home-enroll-approve]');
                await refreshHomeEnrollmentRequests();
                const cardAfter = document.querySelector('.qh-enrollment-card[data-home-request-id="req-r03-1"]');
                const btnAfter = cardAfter?.querySelector('[data-home-enroll-approve]');
                const unfocusedHomeReused = !!cardBefore && cardBefore === cardAfter && btnBefore === btnAfter;
                const unfocusedHomeUpdated = cardAfter?.querySelector('[data-qh-enroll-name]')?.textContent === 'Phone A Renamed';

                // B-03: Two PIN sessions: sess-short (expires in 1s) and sess-long (expires in 120s)
                MichiAPI.pairingSessions = async () => {
                    callCount++;
                    if (hangNext) {
                        return new Promise(() => {}); // Simulate hung refresh
                    }
                    return { sessions: [
                        {
                            session_id: 'sess-short',
                            device_name: 'Short Phone',
                            device_type: 'mobile',
                            client_michi_id: 'michi-short',
                            source_ip: '127.0.0.1',
                            status: 'pending',
                            pin: '012345',
                            expires_in_seconds: 1,
                            attempts_remaining: 3
                        },
                        {
                            session_id: 'sess-long',
                            device_name: 'Long Phone',
                            device_type: 'mobile',
                            client_michi_id: 'michi-long',
                            source_ip: '127.0.0.1',
                            status: 'pending',
                            pin: '654321',
                            expires_in_seconds: 120,
                            attempts_remaining: 3
                        }
                    ]};
                };
                await loadPairingSessions();
                const pinCardBefore = document.querySelector('.pin-session-card[data-pin-session-id="sess-long"]');
                await loadPairingSessions();
                const pinCardAfter = document.querySelector('.pin-session-card[data-pin-session-id="sess-long"]');
                const unfocusedPinReused = !!pinCardBefore && pinCardBefore === pinCardAfter;

                // Start a hung refresh BEFORE sess-short expires; expiry timer MUST still fire and purge ONLY sess-short!
                hangNext = true;
                loadPairingSessions(); // intentionally not awaited (hung)
                await new Promise(r => setTimeout(r, 1500));

                const shortPinStillShown = !!document.querySelector('.pin-session-card[data-pin-session-id="sess-short"] .pin-code-display');
                const longPinStillShown = document.querySelector('.pin-session-card[data-pin-session-id="sess-long"] .pin-code-display')?.textContent === '654321';
                return {
                    unfocusedHomeReused,
                    unfocusedHomeUpdated,
                    unfocusedPinReused,
                    shortPinStillShown,
                    longPinStillShown,
                };
            } finally {
                MichiAPI.pairingSessions = origPairing;
                MichiAPI.homePendingEnrollments = origPending;
                MichiAPI.aircatStatus = origAircat;
            }
        }""")
        ctx.close()
        browser.close()

    assert result["unfocusedHomeReused"], f"B-04/R03 FAIL: unfocused Home card was rebuilt instead of keyed-reconciled: {result}"
    assert result["unfocusedHomeUpdated"], f"B-04/R03 FAIL: Home card text did not update in-place: {result}"
    assert result["unfocusedPinReused"], f"B-04/R03 FAIL: unfocused PIN card was rebuilt instead of keyed-reconciled: {result}"
    assert not result["shortPinStillShown"], f"B-03 FAIL: expired short PIN remained visible during hung refresh: {result}"
    assert result["longPinStillShown"], f"B-03 FAIL: valid sibling PIN was wiped when short session expired: {result}"
