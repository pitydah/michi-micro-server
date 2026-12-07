"""K21 Development Bunker Gate Verification Suite (K21-01 through K21-20).

Strict R09 compliance: ZERO `pytest.skip` calls anywhere in this module.
- Fixture / browser / contract / static / R08 / R09 gates run in both `ci-web-ui-k19-48-gates`
  and `ci-web-ui-browser-e2e`.
- Real-HTTPS-backend gate `test_k21_17_real_https_backend_pin_eco_directplay_and_sanitized_logs`
  requires a compiled `michi-server` binary (fails loudly if missing; run in `ci-web-ui-browser-e2e`
  and local full verification, explicitly deselected via `-k` only in binary-less jobs).
"""

import base64
import datetime
import hashlib
import json
import os
import pathlib
import re
import socket
import ssl
import subprocess
import sys
import tempfile
import time
import urllib.error
import urllib.request
import uuid

import pytest
from cryptography import x509
from cryptography.hazmat.primitives import hashes, serialization
from cryptography.hazmat.primitives.asymmetric import ed25519, rsa
from cryptography.x509.oid import NameOID
from playwright.sync_api import sync_playwright

ROOT = pathlib.Path(__file__).resolve().parents[2]
sys.path.insert(0, str(ROOT / "scripts"))

from test_webui_k20_visual import FixtureState, start_server  # noqa: E402
from test_webui_k21_visual import (  # noqa: E402
    HERO_CAT_SHA256,
    MIN_PROTECTED_RATIO,
    NINE_LOCALES,
    run_r08_negative_controls,
)

EMOJI_RE = re.compile(
    "["
    "\U0001F300-\U0001FAFF"
    "\U00002600-\U000027BF"
    "\U0001F1E6-\U0001F1FF"
    "\uFE0F"
    "\u200D"
    "]"
)


@pytest.fixture(scope="module")
def browser():
    with sync_playwright() as p:
        b = p.chromium.launch()
        yield b
        b.close()


@pytest.fixture(scope="module")
def fixture_url():
    st = FixtureState()
    srv, port = start_server(st)
    yield f"http://127.0.0.1:{port}/"
    srv.shutdown()


def test_k21_01_02_provenance_branch_ledger_and_branding_reconciliation():
    base_manifest = json.loads((ROOT / "docs/webui-k21/K21_BASE_MANIFEST.json").read_text(encoding="utf-8"))
    assert base_manifest["main_premerge_head"] == "05f1835d93ebeb7bda481c3ea10604eb9c350f5f"
    assert base_manifest["main_k202_merged_head"] == "cb5919fd4d92d3fc76cd1708ef105d02c050fbd3"
    assert base_manifest["main_k202_merged_tree"] == "858f4b27403829eea5a5f385193590c62f8a6399"
    assert base_manifest["main_k202_ci_run_id"] == 47707108669
    assert base_manifest["publish_zima_workflow_state"] == "disabled_manually"
    for label, entry in base_manifest["ancestors_verified"].items():
        assert entry["is_ancestor"] is True, f"Ancestor {label} not verified"

    ledger = json.loads((ROOT / "docs/webui-k21/K21_BRANCH_CONSOLIDATION_LEDGER.json").read_text(encoding="utf-8"))
    assert ledger["total_remote_branches_audited"] == 27
    assert ledger["branches_deleted"] == 0
    assert ledger["force_pushes"] == 0
    refs = {b["ref"]: b for b in ledger["branches"]}
    assert refs["origin/fix/ms-ph10-pairing-root-cause"]["classification"] == "PATCH_EQUIVALENT_ALREADY_INTEGRATED"
    assert refs["origin/style/r1731-webui-branding-protection"]["classification"] == "SEMANTICALLY_RECONCILED_ON_MAIN"
    assert refs["origin/fix/transcoding-capability-truth"]["classification"] == "PR11_RECONCILED_ON_MAIN"


def test_k21_03_pr11_transcoding_capability_truth_projection():
    caps_rs = (ROOT / "crates/michi-api/src/server_caps.rs").read_text(encoding="utf-8")
    assert "pub fn effective_transcode_available(" in caps_rs
    assert "resource_profile.max_transcodes() > 0" in caps_rs
    assert "format_policy != AudioFormatPolicy::DirectPlay" in caps_rs
    server_rs = (ROOT / "crates/michi-api/src/routes/v1/server.rs").read_text(encoding="utf-8")
    assert "transcoding: caps.transcoding_ready" in server_rs


def test_k21_04_r12_legacy_localized_9_locales_collapsed_and_warnings(browser, fixture_url):
    ctx = browser.new_context(viewport={"width": 1440, "height": 900}, service_workers="block")
    page = ctx.new_page()
    page.goto(fixture_url, wait_until="networkidle")
    page.evaluate("() => showSection('michilink')")

    seen_summaries = set()
    for lang in NINE_LOCALES:
        page.evaluate(
            """async (l) => {
                await loadI18n(l);
                applyI18n();
            }""",
            lang,
        )
        page.wait_for_timeout(60)
        snap = page.evaluate(
            """() => {
                const det = document.querySelector('#qh-legacy-compat-details');
                return {
                    open: !!det?.open,
                    summary: (det?.querySelector('summary')?.textContent || '').trim(),
                    heading: (document.querySelector('#qr-pairing-panel .panel-header > span:first-child')?.textContent || '').trim(),
                    badge: (document.querySelector('#qr-pairing-panel .qh-legacy-scope-badge')?.textContent || '').trim(),
                    help: (document.querySelector('#qr-pairing-panel .qh-link-help')?.textContent || '').trim(),
                };
            }"""
        )
        assert snap["open"] is False, f"Legacy disclosure must stay closed by default in {lang}"
        assert snap["summary"], f"Missing legacy disclosure summary in {lang}"
        assert snap["heading"], f"Missing legacy heading in {lang}"
        assert snap["help"], f"Missing legacy Home/AirCat warning help in {lang}"
        seen_summaries.add(snap["summary"])
        if lang != "en":
            assert snap["badge"] != "LEGACY · NO HOME / NO AIRCAT", f"R12: raw English badge leaked in {lang}"
            assert snap["summary"] != "Legacy pairing (compatibility only)", f"R12: untranslated summary in {lang}"
        else:
            assert "LEGACY · NO HOME / NO AIRCAT" in snap["badge"]

    assert len(seen_summaries) == 9, "All 9 locales must have distinct localized Legacy disclosure summaries"
    # Opening disclosure exposes accessible legacy generate button
    page.locator("#qh-legacy-compat-details > summary").click()
    assert page.locator("#qh-legacy-compat-details").evaluate("el => el.open") is True
    assert page.locator("#qh-qr-generate").is_visible()
    ctx.close()


def test_k21_05_06_home_d002_guided_steps_and_pin_d011_capability_policy(browser, fixture_url):
    ctx = browser.new_context(viewport={"width": 1440, "height": 900}, service_workers="block")
    page = ctx.new_page()
    page.goto(fixture_url, wait_until="networkidle")
    page.evaluate("() => showSection('michilink')")

    # D-002 guided steps present in all 9 locales (including explicit "Request membership" step)
    for lang in NINE_LOCALES:
        page.evaluate("async (l) => { await loadI18n(l); applyI18n(); }", lang)
        page.wait_for_timeout(40)
        scan_text = page.locator('[data-i18n="qh.compat.home_scan"]').inner_text()
        assert "1." in scan_text and "2." in scan_text and "3." in scan_text, f"Missing 3-step Home guidance in {lang}"
        assert not EMOJI_RE.findall(scan_text)

    # Switch to EN and verify Mobile D-011 tri-state capability evaluator parity
    page.evaluate("async () => { await loadI18n('en'); applyI18n(); }")
    matrix = page.evaluate(
        """() => {
            const base = { service: 'michi-micro-server', api_version: 'v1', auth: { strategy: 'SERVER_CODE' }, features: {} };
            return {
                absent: qhEvaluatePinCapability(base),
                enabled: qhEvaluatePinCapability({ ...base, features: { pair_start_v1: true } }),
                disabled: qhEvaluatePinCapability({ ...base, features: { pair_start_v1: false } }),
                invalid_str: qhEvaluatePinCapability({ ...base, features: { pair_start_v1: 'yes' } }),
                invalid_num: qhEvaluatePinCapability({ ...base, features: { pair_start_v1: 1 } }),
                invalid_obj: qhEvaluatePinCapability({ ...base, features: { pair_start_v1: {} } }),
                wrong_svc: qhEvaluatePinCapability({ ...base, service: 'michi-music-player', features: { pair_start_v1: true } }),
                wrong_strategy: qhEvaluatePinCapability({ ...base, auth: { strategy: 'LEGACY' }, features: { pair_start_v1: true } }),
                wrong_api: qhEvaluatePinCapability({ ...base, api_version: 'v2', features: { pair_start_v1: true } }),
            };
        }"""
    )
    assert matrix == {
        "absent": "unknown",
        "enabled": "supported",
        "disabled": "unsupported",
        "invalid_str": "contract_mismatch",
        "invalid_num": "contract_mismatch",
        "invalid_obj": "contract_mismatch",
        "wrong_svc": "unsupported",
        "wrong_strategy": "unsupported",
        "wrong_api": "contract_mismatch",
    }

    # Verify DOM note updates cleanly on renderServerInfo()
    dom_cap = page.evaluate(
        """() => {
            State.serverInfo = { service: 'michi-micro-server', api_version: 'v1', auth: { strategy: 'SERVER_CODE' }, features: { pair_start_v1: false } };
            renderServerInfo();
            const el = document.querySelector('#qh-pin-capability-note');
            return { attr: el.getAttribute('data-qh-pin-capability'), text: el.textContent.trim() };
        }"""
    )
    assert dom_cap["attr"] == "unsupported"
    assert "pair_start_v1=false" in dom_cap["text"]
    ctx.close()


def test_k21_07_08_09_10_11_12_hero_collapsed_sidebar_p46_upload_and_zero_emoji(browser, fixture_url):
    # Asset canon + 49 Fluent SVGs
    hero_sha = hashlib.sha256((ROOT / "crates/michi-api/static/assets/michi-hero-cat.webp").read_bytes()).hexdigest()
    assert hero_sha == HERO_CAT_SHA256
    assert len(list((ROOT / "crates/michi-api/static/assets/icons/fluent").glob("*.svg"))) == 49

    ctx = browser.new_context(viewport={"width": 1440, "height": 900}, service_workers="block")
    page = ctx.new_page()
    page.goto(fixture_url, wait_until="networkidle")

    # Collapsed sidebar square logo protection (40x40)
    page.evaluate(
        """() => {
            document.documentElement.setAttribute('data-sidebar-collapsed', 'true');
            document.body.classList.add('sidebar-collapsed');
        }"""
    )
    page.wait_for_timeout(60)
    logo = page.evaluate(
        """() => {
            const img = document.querySelector('.sidebar-logo-img');
            const r = img.getBoundingClientRect();
            return { w: Math.round(r.width), h: Math.round(r.height), visible: r.width > 0 && r.height > 0 };
        }"""
    )
    assert logo["visible"] and logo["w"] == 40 and logo["h"] == 40

    # P46-res Upload vs permanent Import vs Scan truth copy across all 9 locales
    page.evaluate("() => { showSection('settings'); switchSettingsTab('library'); }")
    for lang in NINE_LOCALES:
        page.evaluate("async (l) => { await loadI18n(l); applyI18n(); }", lang)
        page.wait_for_timeout(40)
        txt = page.locator("#qh-upload-truth-help").inner_text().strip()
        assert "/cache/uploads" in txt and "/music" in txt, f"P46-res upload scope truth missing in {lang}: {txt}"
        assert not EMOJI_RE.findall(txt)
    ctx.close()


def test_k21_13_14_15_19_20_r08_strict_r04_three_engines_and_r09_no_skip():
    # R08 negative controls (14.99%, 15.00% boundary, 100% mask, desktop & mobile outside mutations)
    assert MIN_PROTECTED_RATIO == 0.15
    neg = run_r08_negative_controls()
    assert neg["status"] == "PASS"
    assert neg["rejected_14_99_pct"] is True
    assert neg["rejected_100_pct_mask"] is True

    # R04/R10 3-engine matrix artifact verified (Chromium + Firefox + WebKit Linux, Native Safari separate)
    matrix = json.loads((ROOT / "docs/webui-k21/K21_BROWSER_ENGINE_MATRIX.json").read_text(encoding="utf-8"))
    for eng in ("chromium", "firefox", "webkit"):
        assert matrix["engines"][eng]["status"] == "PASS"
        assert matrix["engines"][eng]["viewports_passed"] == 10
        assert matrix["engines"][eng]["locales_passed"] == 9
    assert matrix["native_safari_macos_ios"]["status"] == "NOT_RUN_EXTERNAL_PLATFORM"

    # R09 & K21-20 certifier self-test identical under python3 and python3 -O
    for cmd in (
        [sys.executable, str(ROOT / "scripts/verify_webui_k21_main.py"), "--self-test"],
        [sys.executable, "-O", str(ROOT / "scripts/verify_webui_k21_main.py"), "--self-test"],
    ):
        res = subprocess.run(cmd, capture_output=True, text=True)
        assert res.returncode == 0, f"Certifier self-test failed: {res.stderr}"
        payload = json.loads(res.stdout)
        assert payload["status"] == "PASS"


def test_k21_16_18_sb01_decision_ms_ph10_honest_status_and_zero_secret_logs():
    sb01 = (ROOT / "docs/interop/k21/K21_SB01_DECISION.md").read_text(encoding="utf-8")
    assert "BLOCKED_CONTRACT" in sb01
    assert "NOT emitted unilaterally" in sb01

    matrix = json.loads((ROOT / "docs/interop/k21/K21_CROSS_REPO_CONTRACT_MATRIX.json").read_text(encoding="utf-8"))
    assert matrix["h20_physical_gate"]["status"] == "NO_GO"
    assert matrix["h20_physical_gate"]["ms_ph10_status"] == "ROOT_CAUSE_PENDING"
    assert matrix["h20_physical_gate"]["ready_for_production"] is False

    for fname in (
        "K21_MS_PH10_ROOT_CAUSE_REPORT.md",
        "K21_SECURITY_REPORT.md",
        "K21_MOBILE_LINK_HANDOFF.md",
        "K21_H20_OPERATOR_CAPTURE_RUNBOOK.md",
    ):
        p = ROOT / "docs/interop/k21" / fname
        assert p.is_file() and p.stat().st_size > 200
        assert not EMOJI_RE.findall(p.read_text(encoding="utf-8")), f"Emoji found in {fname}"

    pair_rs = (ROOT / "crates/michi-api/src/routes/v1/pair.rs").read_text(encoding="utf-8")
    aircat_rs = (ROOT / "crates/michi-api/src/routes/v1/aircat.rs").read_text(encoding="utf-8")
    assert 'target: "michi_pairing_boundary"' in pair_rs
    assert 'target: "michi_pairing_boundary"' in aircat_rs
    assert "pub fn pseudonymize_boundary_id(" in pair_rs


def _find_free_port() -> int:
    with socket.socket(socket.AF_INET, socket.SOCK_STREAM) as s:
        s.bind(("127.0.0.1", 0))
        return s.getsockname()[1]


def _generate_self_signed_tls(tls_dir: pathlib.Path):
    key = rsa.generate_private_key(public_exponent=65537, key_size=2048)
    subject = x509.Name([x509.NameAttribute(NameOID.COMMON_NAME, "127.0.0.1")])
    now = datetime.datetime.now(datetime.timezone.utc)
    cert = (
        x509.CertificateBuilder()
        .subject_name(subject)
        .issuer_name(subject)
        .public_key(key.public_key())
        .serial_number(x509.random_serial_number())
        .not_valid_before(now - datetime.timedelta(minutes=5))
        .not_valid_after(now + datetime.timedelta(days=7))
        .add_extension(x509.SubjectAlternativeName([x509.IPAddress(__import__("ipaddress").ip_address("127.0.0.1"))]), critical=False)
        .sign(key, hashes.SHA256())
    )
    tls_dir.mkdir(parents=True, exist_ok=True)
    cert_path = tls_dir / "fullchain.pem"
    key_path = tls_dir / "server.key"
    cert_path.write_bytes(cert.public_bytes(serialization.Encoding.PEM))
    key_path.write_bytes(
        key.private_bytes(
            serialization.Encoding.PEM,
            serialization.PrivateFormat.PKCS8,
            serialization.NoEncryption(),
        )
    )
    os.chmod(key_path, 0o600)
    return cert_path, key_path


def _find_server_bin() -> pathlib.Path:
    env_bin = os.environ.get("MICHI_SERVER_BIN")
    candidates = ([pathlib.Path(env_bin)] if env_bin else []) + [
        ROOT / "target/debug/michi-server",
        ROOT / "target/release/michi-server",
    ]
    for c in candidates:
        if c.is_file() and os.access(c, os.X_OK):
            return c
    raise AssertionError(
        "R09 fail-closed: compiled michi-server binary not found (set MICHI_SERVER_BIN or run cargo build --bin michi-server)"
    )


def _https_req(url: str, ssl_ctx: ssl.SSLContext, method: str = "GET", body=None, headers=None):
    hdrs = dict(headers or {})
    data = None
    if body is not None:
        data = json.dumps(body).encode("utf-8")
        hdrs["Content-Type"] = "application/json"
    req = urllib.request.Request(url, data=data, headers=hdrs, method=method)
    try:
        with urllib.request.urlopen(req, context=ssl_ctx, timeout=10) as resp:
            return resp.status, json.loads(resp.read().decode("utf-8"))
    except urllib.error.HTTPError as e:
        raw = e.read().decode("utf-8", errors="replace")
        try:
            parsed = json.loads(raw)
        except Exception:
            parsed = {"raw": raw}
        return e.code, parsed


def _make_ed25519_identity():
    import blake3

    priv = ed25519.Ed25519PrivateKey.generate()
    pub_raw = priv.public_key().public_bytes(serialization.Encoding.Raw, serialization.PublicFormat.Raw)
    pub_b64 = base64.urlsafe_b64encode(pub_raw).rstrip(b"=").decode("ascii")
    mid = base64.urlsafe_b64encode(blake3.blake3(pub_raw).digest()).rstrip(b"=").decode("ascii")
    return priv, pub_b64, mid


def _make_pair_start_payload(priv, pub_b64: str, mid: str, device_name: str, roles: list[str]) -> dict:
    nonce_bytes = os.urandom(24)
    nonce_b64 = base64.urlsafe_b64encode(nonce_bytes).rstrip(b"=").decode("ascii")
    sig_b64 = base64.urlsafe_b64encode(priv.sign(nonce_bytes)).rstrip(b"=").decode("ascii")
    return {
        "device_name": device_name,
        "device_type": "mobile",
        "roles": roles,
        "auth_strategy": "SERVER_CODE",
        "michi_id": mid,
        "public_key": pub_b64,
        "challenge_nonce": nonce_b64,
        "challenge_signature": sig_b64,
    }


def test_k21_17_real_https_backend_pin_eco_directplay_and_sanitized_logs():
    bin_path = _find_server_bin()
    with tempfile.TemporaryDirectory(prefix="michi_k21_https_") as td:
        tmp = pathlib.Path(td)
        cfg = tmp / "config"
        music = tmp / "music"
        cache = tmp / "cache"
        for d in (cfg, music, cache):
            d.mkdir(parents=True)
        cert_path, _key_path = _generate_self_signed_tls(cfg / "tls")

        http_port = _find_free_port()
        https_port = _find_free_port()
        log_file = tmp / "server.log"

        env = os.environ.copy()
        env.update({
            "MICHI_PORT": str(http_port),
            "MICHI_TLS_PORT": str(https_port),
            "MICHI_TLS_CERT_PATH": str(cert_path),
            "MICHI_TLS_KEY_PATH": str(cfg / "tls/server.key"),
            "MICHI_ADVERTISE_HOST": "127.0.0.1",
            "MICHI_PUBLIC_HTTPS_URL": f"https://127.0.0.1:{https_port}",
            "MICHI_CONFIG_PATH": str(cfg),
            "MICHI_MUSIC_PATH": str(music),
            "MICHI_CACHE_PATH": str(cache),
            "MICHI_DATABASE_URL": f"sqlite://{cfg / 'michi.db'}",
            "MICHI_AUTH_ENABLED": "true",
            "MICHI_AUTH_USERNAME": "admin",
            "MICHI_AUTH_PASSWORD": "k21_secure_password",
            "MICHI_RESOURCE_PROFILE": "eco",
            "MICHI_FORMAT_POLICY": "direct",
            "MICHI_RATE_LIMIT_RPS": "100",
            "RUST_LOG": "info,michi_pairing_boundary=info",
        })

        ssl_ctx = ssl.create_default_context(cafile=str(cert_path))
        base = f"https://127.0.0.1:{https_port}"

        with log_file.open("wb") as lf:
            proc = subprocess.Popen([str(bin_path)], env=env, stdout=lf, stderr=subprocess.STDOUT)
            try:
                ready = False
                for _ in range(80):
                    try:
                        st, info = _https_req(f"{base}/api/v1/server/info", ssl_ctx)
                        if st == 200 and info.get("ready") is True and info.get("tls_ready") is True:
                            ready = True
                            break
                    except Exception:
                        pass
                    time.sleep(0.25)
                assert ready, f"HTTPS server did not become ready. Log:\n{log_file.read_text(errors='replace')}"

                # 1. K21-03 (PR #11) + SB-01 wire truth on REAL Eco + DirectPlay server
                st, info = _https_req(f"{base}/api/v1/server/info", ssl_ctx)
                assert st == 200
                assert info["features"]["transcoding"] is False, "Eco + DirectPlay MUST report transcoding=false"
                assert "pair_start_v1" not in info["features"], "SB-01 BLOCKED_CONTRACT: must not emit pair_start_v1 unilaterally"

                st, caps = _https_req(f"{base}/api/v1/capabilities", ssl_ctx)
                assert st == 200
                tr_feat = next(f for f in caps["features"] if f["name"] == "transcoding")
                assert tr_feat["enabled"] is False

                # 2. Admin login over HTTPS
                st, login = _https_req(
                    f"{base}/api/auth/login",
                    ssl_ctx,
                    method="POST",
                    body={"username": "admin", "password": "k21_secure_password"},
                )
                assert st == 200 and login.get("token")
                admin_hdr = {"Authorization": f"Bearer {login['token']}"}

                # 3. Two distinct Ed25519 identities (D-010 multi-identity isolation + D-001 admin cancel)
                priv_a, pub_a, mid_a = _make_ed25519_identity()
                priv_b, pub_b, mid_b = _make_ed25519_identity()

                st, start_a = _https_req(
                    f"{base}/api/v1/pair/start",
                    ssl_ctx,
                    method="POST",
                    body=_make_pair_start_payload(priv_a, pub_a, mid_a, "K21 Phone A", ["mobile_player", "remote_controller"]),
                )
                assert st == 200, f"pair/start A failed: {st} {start_a}"
                assert "pin" not in start_a, "PIN must NEVER appear in pair/start response"
                sid_a = start_a["session_id"]

                st, start_b = _https_req(
                    f"{base}/api/v1/pair/start",
                    ssl_ctx,
                    method="POST",
                    body=_make_pair_start_payload(priv_b, pub_b, mid_b, "K21 Phone B", ["mobile_player"]),
                )
                assert st == 200, f"pair/start B failed: {st} {start_b}"
                sid_b = start_b["session_id"]

                # Fetch PINs over authenticated admin HTTPS
                st, sessions_resp = _https_req(f"{base}/api/v1/pair/sessions", ssl_ctx, headers=admin_hdr)
                assert st == 200
                by_sid = {s["session_id"]: s for s in sessions_resp["sessions"]}
                pin_a = by_sid[sid_a]["pin"]
                assert re.fullmatch(r"[0-9]{6}", pin_a)

                # Admin cancels session B -> confirm B MUST return 404 PAIRING_NOT_FOUND (D-001)
                st, cancel_b = _https_req(
                    f"{base}/api/v1/pair/sessions/{sid_b}/cancel",
                    ssl_ctx,
                    method="POST",
                    body={},
                    headers=admin_hdr,
                )
                assert st == 200 and cancel_b["status"] == "cancelled"

                st, conf_b = _https_req(
                    f"{base}/api/v1/pair/confirm",
                    ssl_ctx,
                    method="POST",
                    body={"session_id": sid_b, "pin": "000000", "michi_id": mid_b, "public_key": pub_b},
                )
                assert st == 404

                # Cross-identity confirm (B trying to confirm A's session with A's PIN) -> 403
                st, cross = _https_req(
                    f"{base}/api/v1/pair/confirm",
                    ssl_ctx,
                    method="POST",
                    body={"session_id": sid_a, "pin": pin_a, "michi_id": mid_b, "public_key": pub_b},
                )
                assert st == 403

                # Valid confirm A -> 200 + device token
                st, conf_a = _https_req(
                    f"{base}/api/v1/pair/confirm",
                    ssl_ctx,
                    method="POST",
                    body={"session_id": sid_a, "pin": pin_a, "michi_id": mid_a, "public_key": pub_a},
                )
                assert st == 200 and conf_a.get("token")
                dev_tok = conf_a["token"]
                dev_id = conf_a["device_id"]
                assert not dev_tok.startswith("michi_home_")

                # PIN token works on standard protected read but MUST be rejected on AirCat Home route
                st, _ = _https_req(f"{base}/api/v1/tracks", ssl_ctx, headers={"Authorization": f"Bearer {dev_tok}"})
                assert st == 200
                st, _ = _https_req(f"{base}/api/v1/aircat/manifest", ssl_ctx, headers={"Authorization": f"Bearer {dev_tok}"})
                assert st in (401, 403), f"PIN token must NOT access AirCat: got {st}"

                # Admin revokes device A -> subsequent protected read fails 401
                st, _ = _https_req(
                    f"{base}/api/v1/devices/revoke",
                    ssl_ctx,
                    method="POST",
                    body={"device_id": dev_id},
                    headers=admin_hdr,
                )
                assert st == 200
                st, _ = _https_req(f"{base}/api/v1/tracks", ssl_ctx, headers={"Authorization": f"Bearer {dev_tok}"})
                assert st == 401

                # 4. K21-18: Verify sanitized boundary logs emitted AND contain ZERO secrets
                time.sleep(0.2)
                log_txt = log_file.read_text(encoding="utf-8", errors="replace")
                assert "michi_pairing_boundary" in log_txt
                assert "pin_start" in log_txt and "pin_confirm" in log_txt and "pin_cancel" in log_txt
                assert "id#" in log_txt
                assert pin_a not in log_txt, "SECURITY VIOLATION: 6-digit PIN leaked into server logs!"
                assert dev_tok not in log_txt, "SECURITY VIOLATION: device token leaked into server logs!"
                assert login["token"] not in log_txt, "SECURITY VIOLATION: admin bearer token leaked into server logs!"
            finally:
                proc.terminate()
                try:
                    proc.wait(timeout=5)
                except subprocess.TimeoutExpired:
                    proc.kill()
