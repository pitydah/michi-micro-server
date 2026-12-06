#!/usr/bin/env python3
"""
FG05 (FC-R06) Independent Login Rate-Limiting Certification.
Spawns an isolated michi-server instance with a strict low budget
(MICHI_LOGIN_RATE_LIMIT_PER_MINUTE=3) and temporary SQLite/config dirs to verify:
  1. Valid login within budget succeeds (200) and issues an authenticated session.
  2. Wrong-credential attempts within budget return 401 and no session.
  3. Exceeding the budget returns HTTP 429 (even for valid credentials) with zero Set-Cookie.
  4. Existing legitimate authenticated session remains valid during rate-limit lockout.
  5. Unauthenticated client stays unauthenticated after 429 rejections.
  6. After the 60s window expires, legitimate login recovers (200).
"""

import json
import os
import shutil
import socket
import subprocess
import tempfile
import time
import urllib.error
import urllib.request
from pathlib import Path


def _free_port():
    with socket.socket(socket.AF_INET, socket.SOCK_STREAM) as s:
        s.bind(("127.0.0.1", 0))
        return s.getsockname()[1]


def _resolve_server_bin():
    explicit = os.environ.get("MICHI_SERVER_BIN")
    if explicit and Path(explicit).is_file():
        return explicit
    root = Path(__file__).resolve().parents[2]
    for rel in ("target/release/michi-server", "target/debug/michi-server"):
        cand = root / rel
        if cand.is_file():
            return str(cand)
    raise FileNotFoundError("Compiled michi-server binary not found in target/release or target/debug")


def _post_json(opener, url, payload):
    req = urllib.request.Request(
        url,
        data=json.dumps(payload).encode("utf-8"),
        headers={"Content-Type": "application/json"},
        method="POST",
    )
    try:
        with opener.open(req, timeout=5) as resp:
            return resp.status, dict(resp.headers), json.loads(resp.read().decode("utf-8"))
    except urllib.error.HTTPError as exc:
        body = exc.read().decode("utf-8", "replace")
        try:
            parsed = json.loads(body)
        except Exception:
            parsed = {"raw": body}
        return exc.code, dict(exc.headers), parsed


def _get_json(opener, url):
    try:
        with opener.open(url, timeout=5) as resp:
            return resp.status, json.loads(resp.read().decode("utf-8"))
    except urllib.error.HTTPError as exc:
        return exc.code, json.loads(exc.read().decode("utf-8"))


def test_independent_login_rate_limit_enforcement_and_recovery():
    port = _free_port()
    base = f"http://127.0.0.1:{port}"
    tmp = tempfile.mkdtemp(prefix="michi-fg05-ratelimit-")
    cfg = os.path.join(tmp, "config")
    cache = os.path.join(tmp, "cache")
    music = os.path.join(tmp, "music")
    os.makedirs(cfg)
    os.makedirs(cache)
    os.makedirs(music)

    env = os.environ.copy()
    env.update(
        {
            "MICHI_PORT": str(port),
            "MICHI_BIND_ADDRESS": "127.0.0.1",
            "MICHI_CONFIG_PATH": cfg,
            "MICHI_CACHE_PATH": cache,
            "MICHI_MUSIC_PATH": music,
            "MICHI_DATABASE": f"sqlite://{cfg}/michi.db",
            "MICHI_AUTH_ENABLED": "true",
            "MICHI_AUTH_USERNAME": "admin",
            "MICHI_AUTH_PASSWORD": "RateLimitPass123!",
            "MICHI_LOGIN_RATE_LIMIT_PER_MINUTE": "3",
            "MICHI_LOG_LEVEL": "warn",
        }
    )

    proc = subprocess.Popen(
        [_resolve_server_bin()],
        env=env,
        stdout=subprocess.PIPE,
        stderr=subprocess.STDOUT,
        text=True,
    )
    try:
        ready = False
        for _ in range(40):
            try:
                with urllib.request.urlopen(f"{base}/health/ready", timeout=2) as r:
                    if r.status == 200:
                        ready = True
                        break
            except Exception:
                pass
            time.sleep(0.25)
        assert ready, "Isolated michi-server did not become ready"

        # 1. Attempt 1/3: Legitimate login succeeds and obtains session cookie
        legit_opener = urllib.request.build_opener(urllib.request.HTTPCookieProcessor())
        t_first_attempt = time.monotonic()
        st1, _, _ = _post_json(legit_opener, f"{base}/api/auth/login", {"username": "admin", "password": "RateLimitPass123!"})
        assert st1 == 200, f"Expected 200 for attempt 1/3, got {st1}"
        chk_st, chk_body = _get_json(legit_opener, f"{base}/api/auth/check")
        assert chk_st == 200 and chk_body.get("authenticated") is True

        # 2. Attempts 2/3 and 3/3: Invalid credentials rejected with 401
        anon_opener = urllib.request.build_opener(urllib.request.HTTPCookieProcessor())
        st2, _, _ = _post_json(anon_opener, f"{base}/api/auth/login", {"username": "admin", "password": "wrong-password-1"})
        st3, _, _ = _post_json(anon_opener, f"{base}/api/auth/login", {"username": "admin", "password": "wrong-password-2"})
        assert st2 == 401, f"Expected 401 for attempt 2/3, got {st2}"
        assert st3 == 401, f"Expected 401 for attempt 3/3, got {st3}"

        # 3. Attempt 4/3: Exceeds budget -> MUST return HTTP 429 even with valid credentials and NO Set-Cookie
        st4, hdr4, body4 = _post_json(anon_opener, f"{base}/api/auth/login", {"username": "admin", "password": "RateLimitPass123!"})
        assert st4 == 429, f"Expected 429 after exceeding budget (3/min), got {st4}: {body4}"
        assert "set-cookie" not in {k.lower() for k in hdr4}, "Rate-limited 429 response must never emit Set-Cookie"

        # 4. Unauthenticated caller remains unauthenticated after rejected attempts
        anon_chk_st, anon_chk_body = _get_json(anon_opener, f"{base}/api/auth/check")
        assert anon_chk_st == 200 and anon_chk_body.get("authenticated") is False

        # 5. Previously authenticated legitimate session remains valid during lockout
        legit_chk_st, legit_chk_body = _get_json(legit_opener, f"{base}/api/auth/check")
        assert legit_chk_st == 200 and legit_chk_body.get("authenticated") is True

        # 6. Wait for real 60s window expiration (elapsed > 60s) and verify clean recovery
        remaining = 61.5 - (time.monotonic() - t_first_attempt)
        if remaining > 0:
            time.sleep(remaining)
        st5, _, _ = _post_json(anon_opener, f"{base}/api/auth/login", {"username": "admin", "password": "RateLimitPass123!"})
        assert st5 == 200, f"Expected 200 recovery after 60s window, got {st5}"
        rec_chk_st, rec_chk_body = _get_json(anon_opener, f"{base}/api/auth/check")
        assert rec_chk_st == 200 and rec_chk_body.get("authenticated") is True
    finally:
        proc.terminate()
        try:
            proc.wait(timeout=5)
        except Exception:
            proc.kill()
        shutil.rmtree(tmp, ignore_errors=True)
