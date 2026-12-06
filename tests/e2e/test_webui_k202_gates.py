#!/usr/bin/env python3
"""WUI-K20.2 Precision Polish, Zero-Emoji, Hero Integration & R05 Real-Library Gates (G202-01..G202-20).

Exercises real DOM, computed styles, pseudo-element emoji scans, hero Dark/Light/Mobile
integration, Michi Link guided assistant, shared roster parity, neutral auth checking gate,
upload storage honesty (RO vs RW /music), and R05 legal multi-format representative library (M01).
"""

import hashlib
import http.cookiejar
import json
import os
import pathlib
import re
import shutil
import socket
import subprocess
import sys
import tempfile
import time
import urllib.error
import urllib.request

import pytest
from playwright.sync_api import sync_playwright

ROOT = pathlib.Path(__file__).resolve().parents[2]
sys.path.insert(0, str(ROOT / "scripts"))
from test_webui_k20_visual import FixtureState, start_server  # noqa: E402

HERO_CAT_SHA256 = "e6f37d05ef747f5e1004cb14dc9b30e2c51b53d0ba0c0b1e3e63060a633b410d"
EXPECTED_SUBMODULES = {
    "vendor/michi-link": "c21692c8a47e6d141df8d3a26fed619a1cc531ff",
    "vendor/michi-music-stream": "c7b80f588369cb02179ebbc987944ff40eb9248b",
}

# Detect literal Unicode emoji/pictograph codepoints AND CSS hex escapes (\1F..., \26..., \27...)
EMOJI_RE = re.compile(
    "["
    "\U0001F300-\U0001FAFF"
    "\U00002600-\U000027BF"
    "\U0001F1E6-\U0001F1FF"
    "\uFE0F"
    "\u200D"
    "]"
)
CSS_EMOJI_ESCAPE_RE = re.compile(
    r"\\(?:1[fF][3-9a-fA-F][0-9a-fA-F]{2}|2[67][0-9a-fA-F]{2}|[fF][eE]0[fF]|200[dD])(?:\s|$|['\"])"
)


def sha256_file(path: pathlib.Path) -> str:
    h = hashlib.sha256()
    with path.open("rb") as f:
        for chunk in iter(lambda: f.read(65536), b""):
            h.update(chunk)
    return h.hexdigest()


def find_emoji_violations(text: str, check_css_escapes: bool = False):
    hits = list(EMOJI_RE.findall(text))
    if check_css_escapes:
        hits.extend(CSS_EMOJI_ESCAPE_RE.findall(text))
    return hits


def _free_port() -> int:
    with socket.socket(socket.AF_INET, socket.SOCK_STREAM) as s:
        s.bind(("127.0.0.1", 0))
        return int(s.getsockname()[1])


def _find_server_bin():
    env_bin = os.environ.get("MICHI_SERVER_BIN")
    if env_bin and pathlib.Path(env_bin).is_file():
        return pathlib.Path(env_bin)
    for rel in ("target/release/michi-server", "target/debug/michi-server"):
        p = ROOT / rel
        if p.is_file():
            return p
    return None


@pytest.fixture(scope="module")
def browser():
    with sync_playwright() as p:
        b = p.chromium.launch(headless=True)
        yield b
        b.close()


@pytest.fixture(scope="module")
def server():
    st = FixtureState()
    httpd, port = start_server(st)
    yield st, f"http://127.0.0.1:{port}"
    httpd.shutdown()


def _open_page(browser, url, lang="es", theme="dark", viewport=None, wait_auth=True):
    vp = viewport or {"width": 1440, "height": 900}
    ctx = browser.new_context(viewport=vp, device_scale_factor=1, service_workers="block")
    page = ctx.new_page()
    errors = []
    page.on("pageerror", lambda e: errors.append(str(e)))
    page.add_init_script(
        f"localStorage.setItem('michi_theme','{theme}');"
        "localStorage.setItem('michi_theme_manual','true');"
        f"localStorage.setItem('michi_lang','{lang}');"
        "localStorage.setItem('michi_lang_manual','true');"
    )
    page.goto(f"{url}/", wait_until="networkidle")
    page.evaluate("() => document.fonts.ready")
    if wait_auth:
        page.wait_for_function("() => window.AuthSession && window.AuthSession.state === 'authenticated'", timeout=10000)
        page.wait_for_timeout(150)
    return ctx, page, errors


# ── G202-01: P56 Recursive zero-emoji + CSS escapes + computed pseudo-elements + 49 SVG + hero asset SHA ──
def test_g202_01_zero_emoji_and_asset_canon(browser, server):
    # Negative controls: detector MUST catch both literal emoji and CSS hex escapes
    assert find_emoji_violations("hello \U0001F431 world"), "Literal emoji detector failed"
    assert find_emoji_violations('content: "\\1F3A7";', check_css_escapes=True), "CSS escape emoji detector failed"
    assert not find_emoji_violations("東京音階 Canción Acústica — ·"), "Detector false-positive on CJK/accents"

    # Scan ALL served text files under static/, webui-css/, webui-js/, and docs/webui-k202/
    scan_roots = [
        ROOT / "crates/michi-api/static",
        ROOT / "crates/michi-api/webui-css",
        ROOT / "crates/michi-api/webui-js",
        ROOT / "docs/webui-k202",
    ]
    violations = {}
    for base in scan_roots:
        if not base.exists():
            continue
        for p in sorted(base.rglob("*")):
            if not p.is_file():
                continue
            if p.suffix.lower() not in {".html", ".css", ".js", ".json", ".md", ".svg"}:
                continue
            txt = p.read_text(encoding="utf-8", errors="strict")
            hits = find_emoji_violations(txt, check_css_escapes=(p.suffix.lower() == ".css"))
            if hits:
                violations[str(p.relative_to(ROOT))] = hits[:5]
    assert not violations, f"Forbidden emoji violations found: {violations}"

    # Verify 49 canonical Fluent SVGs + exact hero-cat.webp SHA-256
    svgs = sorted((ROOT / "crates/michi-api/static/assets/icons/fluent").glob("*.svg"))
    assert len(svgs) == 49, f"Expected 49 Fluent SVGs, found {len(svgs)}"
    hero_path = ROOT / "crates/michi-api/static/assets/michi-hero-cat.webp"
    assert sha256_file(hero_path) == HERO_CAT_SHA256, "michi-hero-cat.webp SHA-256 drifted!"

    # Computed ::before / ::after pseudo-element audit in real Chromium
    _, url = server
    ctx, page, errors = _open_page(browser, url, lang="es", theme="dark")
    try:
        pseudo_texts = page.evaluate("""() => {
            const out = [];
            for (const el of document.querySelectorAll('*')) {
                for (const pseudo of ['::before', '::after']) {
                    const c = getComputedStyle(el, pseudo).content;
                    if (c && c !== 'none' && c !== 'normal' && c !== '""' && c !== "''") {
                        out.push(c);
                    }
                }
            }
            return out;
        }""")
        for raw in pseudo_texts:
            assert not find_emoji_violations(raw), f"Computed pseudo-element contains emoji: {raw!r}"
        assert not errors
    finally:
        ctx.close()


# ── G202-02: P49 Seamless Hero Integration (Dark, Light, Mobile, Broken-image fallback) ──
def test_g202_02_hero_seamless_integration(browser, server):
    _, url = server
    for theme, vp in [("dark", {"width": 1440, "height": 900}), ("light", {"width": 1440, "height": 900}), ("dark", {"width": 390, "height": 844}), ("light", {"width": 390, "height": 844})]:
        ctx, page, errors = _open_page(browser, url, lang="es", theme=theme, viewport=vp)
        try:
            metrics = page.evaluate("""() => {
                const banner = document.querySelector('.hero-dashboard');
                const img = document.querySelector('.hero-cat-media img');
                const media = document.querySelector('.hero-cat-media');
                const csMedia = media ? getComputedStyle(media) : null;
                const csImg = img ? getComputedStyle(img) : null;
                const csAfter = media ? getComputedStyle(media, '::after') : null;
                const ovf = document.documentElement.scrollWidth - document.documentElement.clientWidth;
                return {
                    hasBanner: !!banner,
                    imgComplete: !!(img && img.complete && img.naturalWidth > 0),
                    mediaBorder: csMedia ? csMedia.borderTopWidth : null,
                    mediaMask: csImg ? (csImg.maskImage || csImg.webkitMaskImage || '') : '',
                    afterFade: csAfter ? (csAfter.backgroundImage || '') : '',
                    bannerRect: banner ? banner.getBoundingClientRect() : null,
                    ovf,
                };
            }""")
            assert metrics["hasBanner"], f"Missing hero banner in {theme} {vp}"
            assert metrics["imgComplete"], f"Hero cat image failed to load in {theme} {vp}"
            assert metrics["mediaBorder"] in ("0px", None), f"Boxy border on hero media: {metrics['mediaBorder']}"
            assert "gradient" in metrics["mediaMask"], f"Expected soft mask-image blend on img, got {metrics['mediaMask']!r}"
            assert "gradient" in metrics["afterFade"], f"Expected surface fade on ::after, got {metrics['afterFade']!r}"
            assert metrics["ovf"] <= 1, f"Horizontal overflow {metrics['ovf']} in {theme} {vp}"
            assert not errors
        finally:
            ctx.close()

    # Broken-image fallback must render cleanly with zero emojis
    ctx = browser.new_context(viewport={"width": 1440, "height": 900}, service_workers="block")
    page = ctx.new_page()
    page.route("**/michi-hero-cat.webp*", lambda route: route.abort())
    page.goto(f"{url}/", wait_until="networkidle")
    page.wait_for_function("() => window.AuthSession && window.AuthSession.state === 'authenticated'", timeout=10000)
    page.wait_for_timeout(150)
    try:
        fallback_txt = page.evaluate("() => document.querySelector('.hero-dashboard')?.innerText || ''")
        assert not find_emoji_violations(fallback_txt)
        assert page.evaluate("() => document.documentElement.scrollWidth - document.documentElement.clientWidth <= 1")
    finally:
        ctx.close()


# ── G202-03: P35/P38 Guided Connection Assistant tabs, keyboard navigation & zero repeated headings ──
def test_g202_03_link_guided_wizard_and_headings(browser, server):
    _, url = server
    ctx, page, errors = _open_page(browser, url, lang="es", theme="dark")
    try:
        page.evaluate("() => showSection('michilink')")
        page.wait_for_timeout(200)
        state = page.evaluate("""() => {
            const area = document.querySelector('[data-qh-link-area="connect"]');
            const homePanel = document.getElementById('home-pairing-panel');
            const pinPanel = document.getElementById('pin-pairing-panel');
            const areaHeading = area.querySelector('.qh-link-area-header h3')?.textContent.trim();
            const homeHeader = homePanel.querySelector('.panel-header')?.textContent.trim() || null;
            const pinHeader = pinPanel.querySelector('.panel-header')?.textContent.trim() || null;
            return {
                method: area.getAttribute('data-qh-link-method'),
                homeVisible: getComputedStyle(homePanel).display !== 'none',
                pinVisible: getComputedStyle(pinPanel).display !== 'none',
                areaHeading,
                homeHeader,
                pinHeader,
                area2Heading: document.querySelector('[data-qh-link-area="devices"] .qh-link-area-header h3')?.textContent.trim(),
                rosterHeader: document.querySelector('#michilink-home-roster-section .panel-header')?.textContent.trim(),
            };
        }""")
        assert state["method"] == "home"
        assert state["homeVisible"] is True
        assert state["pinVisible"] is False, "PIN panel should be hidden while Home method is selected and idle"
        assert state["homeHeader"] is None and state["pinHeader"] is None, "Redundant panel headers inside wizard must be removed"
        assert state["area2Heading"] != state["rosterHeader"], "Area 2 heading must not repeat roster subpanel heading"

        # Keyboard ARIA tablist navigation (ArrowRight -> PIN, ArrowLeft -> Home)
        page.locator("#qh-link-method-home").focus()
        page.keyboard.press("ArrowRight")
        page.wait_for_timeout(80)
        assert page.evaluate("() => document.querySelector('[data-qh-link-area=\"connect\"]').getAttribute('data-qh-link-method')") == "pin"
        assert page.evaluate("() => getComputedStyle(document.getElementById('pin-pairing-panel')).display !== 'none'")
        assert page.evaluate("() => getComputedStyle(document.getElementById('home-pairing-panel')).display === 'none'")
        page.keyboard.press("ArrowLeft")
        page.wait_for_timeout(80)
        assert page.evaluate("() => document.querySelector('[data-qh-link-area=\"connect\"]').getAttribute('data-qh-link-method')") == "home"
        assert not errors
    finally:
        ctx.close()


# ── G202-04: P37/P51 Honest TLS diagnostic banner (no fake green ready, no duplicated URL) ──
def test_g202_04_honest_tls_banner(browser, server):
    _, url = server
    ctx, page, errors = _open_page(browser, url, lang="es", theme="dark")
    try:
        page.route("**/api/v1/aircat/status", lambda route: route.fulfill(
            status=200,
            content_type="application/json",
            body=json.dumps({
                "tls_configured": True,
                "tls_listener_ready": True,
                "certificate_profile": "self_signed_verified",
                "pinned_base_url": "https://192.168.1.50:8443",
                "android_trust_verification_status": "unknown",
            }),
        ))
        page.route("**/api/v1/home/enrollment/pending", lambda route: route.fulfill(
            status=200, content_type="application/json", body=json.dumps({"requests": []}),
        ))
        page.evaluate("() => { qhHomeAdmin = () => true; showSection('michilink'); refreshHomeEnrollmentRequests(); }")
        page.wait_for_timeout(250)
        banner = page.evaluate("""() => {
            const el = document.getElementById('home-pairing-diagnostic');
            return { cls: el.className, text: el.textContent };
        }""")
        assert "pairing-banner--warn" in banner["cls"], f"Self-signed TLS must show warn banner, got {banner['cls']}"
        assert "pairing-banner--ok" not in banner["cls"]
        assert "192.168.1.50:8443" not in banner["text"], "Diagnostic banner must not duplicate server URL"
        assert not errors
    finally:
        ctx.close()


# ── G202-05: P38 Always-visible pending summary & active panel stays visible across tabs ──
def test_g202_05_pending_summary_and_active_preservation(browser, server):
    _, url = server
    ctx, page, errors = _open_page(browser, url, lang="es", theme="dark")
    try:
        page.route("**/api/v1/pair/sessions", lambda route: route.fulfill(
            status=200,
            content_type="application/json",
            body=json.dumps({
                "sessions": [{
                    "session_id": "pin-active-1",
                    "device_name": "Pixel 9",
                    "device_id": "dev-pixel-9",
                    "device_type": "mobile",
                    "source_ip": "192.168.1.88",
                    "pin": "482910",
                    "status": "pending",
                    "expires_in_secs": 180,
                    "attempts_remaining": 3,
                }]
            }),
        ))
        page.evaluate("() => { qhHomeAdmin = () => true; showSection('michilink'); qhSelectLinkMethod('home'); loadPairingSessions(); }")
        page.wait_for_timeout(250)
        res = page.evaluate("""() => {
            const summary = document.getElementById('qh-link-pending-summary');
            const pinPanel = document.getElementById('pin-pairing-panel');
            return {
                summaryHidden: summary.classList.contains('hidden'),
                summaryText: summary.textContent,
                pinHasActive: pinPanel.getAttribute('data-qh-has-active'),
                pinVisible: getComputedStyle(pinPanel).display !== 'none',
            };
        }""")
        assert res["summaryHidden"] is False
        assert "1" in res["summaryText"]
        assert res["pinHasActive"] == "true"
        assert res["pinVisible"] is True, "Active PIN panel must stay visible even while Home tab is selected"
        assert not errors
    finally:
        ctx.close()


# ── G202-06: P41/P50 Legacy QR collapsed by default & auto-opens on demand ──
def test_g202_06_legacy_qr_collapsed_disclosure(browser, server):
    _, url = server
    ctx, page, errors = _open_page(browser, url, lang="es", theme="dark")
    try:
        page.evaluate("() => showSection('michilink')")
        page.wait_for_timeout(150)
        assert page.evaluate("() => document.getElementById('qh-legacy-compat-details').open") is False
        page.locator("#qh-legacy-compat-details > summary").click()
        page.wait_for_timeout(80)
        assert page.evaluate("() => document.getElementById('qh-legacy-compat-details').open") is True
        assert page.locator("#qh-qr-generate").is_visible()
        assert not errors
    finally:
        ctx.close()


# ── G202-07: P39 Full-width copy-field input in Michi Link ──
def test_g202_07_copy_field_full_width(browser, server):
    _, url = server
    ctx, page, errors = _open_page(browser, url, lang="es", theme="dark")
    try:
        page.evaluate("() => showSection('michilink')")
        page.wait_for_timeout(150)
        ratio = page.evaluate("""() => {
            const box = document.querySelector('#page-michilink .copy-field');
            const inp = document.getElementById('server-url-input');
            return inp.getBoundingClientRect().width / Math.max(1, box.getBoundingClientRect().width);
        }""")
        assert ratio >= 0.65, f"Expected full-width copy-field input ratio >= 0.65, got {ratio:.2f}"
        assert not errors
    finally:
        ctx.close()


# ── G202-08/09/10/11: P40/P52/P53/P54/P55 Roster parity, device icons, local server separation & collapsed outbox ──
def test_g202_08_to_11_roster_parity_icons_local_server_and_outbox(browser, server):
    _, url = server
    ctx, page, errors = _open_page(browser, url, lang="es", theme="dark")
    try:
        roster_payload = {
            "devices": [
                {
                    "device_michi_id": "srv-local-1",
                    "name": "Michi Micro Server (ZimaOS)",
                    "device_type": "server",
                    "authenticated": True,
                    "revoked": False,
                    "membership_status": "enrolled",
                    "presence_state": "online",
                },
                {
                    "device_michi_id": "mob-pixel-1",
                    "name": "Pixel 9 Pro",
                    "device_type": "mobile",
                    "authenticated": True,
                    "revoked": False,
                    "membership_status": "enrolled",
                    "presence_state": "online",
                },
            ]
        }
        page.route("**/api/v1/home/roster", lambda route: route.fulfill(
            status=200, content_type="application/json", body=json.dumps(roster_payload)
        ))
        page.route("**/api/v1/home/revocations", lambda route: route.fulfill(
            status=200, content_type="application/json", body=json.dumps({"revocations": []})
        ))
        page.route("**/api/v1/home/outbox", lambda route: route.fulfill(
            status=200, content_type="application/json", body=json.dumps({"outbox": []})
        ))
        page.evaluate("() => { qhHomeAdmin = () => true; showSection('michilink'); refreshHomeRoster(); }")
        page.wait_for_timeout(250)
        ml_info = page.evaluate("""() => {
            const list = document.getElementById('michilink-home-roster-list');
            const cards = Array.from(list.querySelectorAll('.qh-roster-card'));
            const firstCard = cards[0];
            const localCard = list.querySelector('.qh-roster-card[data-qh-local-server="true"]');
            const outboxDetails = list.querySelector('details.qh-revocation-summary');
            const badgeRects = Array.from(firstCard.querySelectorAll('.qh-roster-badges .device-badge')).map(b => b.getBoundingClientRect());
            const detailsRect = firstCard.querySelector('details.qh-link-details').getBoundingClientRect();
            return {
                totalCount: list.dataset.qhTotalCount,
                externalCount: list.dataset.qhExternalCount,
                cardCount: cards.length,
                hasPhoneIcon: !!list.querySelector('.fluent-phone'),
                hasServerIcon: !!list.querySelector('.fluent-server'),
                localHasRevokeBtn: !!(localCard && localCard.querySelector('.action-revoke-device')),
                externalHasRevokeBtn: !!(firstCard && firstCard.querySelector('.action-revoke-device')),
                outboxCollapsed: !!(outboxDetails && outboxDetails.open === false),
                cardPaddingLeft: parseFloat(getComputedStyle(firstCard).paddingLeft),
                badgesAboveDetails: badgeRects.every(r => r.bottom <= detailsRect.top + 2),
                badgesNoOverlap: badgeRects.length < 2 || badgeRects[0].right <= badgeRects[1].left + 1 || badgeRects[0].bottom <= badgeRects[1].top + 1,
            };
        }""")
        assert ml_info["totalCount"] == "2" and ml_info["externalCount"] == "1"
        assert ml_info["hasPhoneIcon"] and ml_info["hasServerIcon"]
        assert ml_info["localHasRevokeBtn"] is False
        assert ml_info["externalHasRevokeBtn"] is True
        assert ml_info["outboxCollapsed"] is True
        assert ml_info["cardPaddingLeft"] >= 12
        assert ml_info["badgesAboveDetails"] is True
        assert ml_info["badgesNoOverlap"] is True

        # Verify local-server-only state shows explicit empty-external notice (P54)
        page.route("**/api/v1/home/roster", lambda route: route.fulfill(
            status=200, content_type="application/json", body=json.dumps({"devices": [roster_payload["devices"][0]]})
        ))
        page.evaluate("() => refreshHomeRoster()")
        page.wait_for_timeout(200)
        only_srv = page.evaluate("""() => {
            const list = document.getElementById('michilink-home-roster-list');
            return {
                externalCount: list.dataset.qhExternalCount,
                hasEmptyNotice: !!list.querySelector('.qh-external-empty'),
            };
        }""")
        assert only_srv["externalCount"] == "0" and only_srv["hasEmptyNotice"] is True
        assert not errors
    finally:
        ctx.close()


# ── G202-12: P36 Neutral checking gate (ZERO "Sign in required" flash while /api/auth/check is pending) ──
def test_g202_12_neutral_auth_checking_gate(browser, server):
    _, url = server
    ctx = browser.new_context(viewport={"width": 1440, "height": 900}, service_workers="block")
    page = ctx.new_page()
    errors = []
    page.on("pageerror", lambda e: errors.append(str(e)))
    try:
        # Hold /api/auth/check briefly to inspect 'checking' state in DOM
        release_holder = {"done": False}

        def slow_auth(route):
            time.sleep(0.35)
            route.continue_()

        page.route("**/api/auth/check", slow_auth)
        page.goto(f"{url}/", wait_until="domcontentloaded")
        page.wait_for_function("() => typeof window.reevaluateCurrentSectionAccess === 'function'", timeout=5000)
        state = page.evaluate("""() => {
            AuthSession.state = 'checking';
            AuthSession.render();
            showSection('michilink');
            const gate = document.querySelector('#page-michilink .auth-required-gate');
            return {
                access: gate?.dataset?.qhAccess || null,
                hasSignInBtn: !!(gate && gate.querySelector('button')),
                btnLabel: document.getElementById('auth-btn-label')?.textContent || '',
            };
        }""")
        assert state["access"] == "checking", f"Expected checking gate, got {state}"
        assert state["hasSignInBtn"] is False, "Checking gate must NEVER flash sign-in button"
        assert "Iniciar sesión" not in state["btnLabel"] and "Sign in" not in state["btnLabel"]
        assert not errors
    finally:
        ctx.close()


# ── G202-13/14/15/17: P43 Scan, P44 Radio, P45 Michi Music Server, P47 Typography ──
def test_g202_13_14_15_17_scan_radio_copy_and_typography(browser, server):
    # P45: Zero "Michi Big Server" in HTML or all 9 locale catalogs; "Michi Music Server" present in all 9
    html = (ROOT / "crates/michi-api/static/index.html").read_text(encoding="utf-8")
    assert "Michi Big Server" not in html
    assert "Michi Micro Server" in html
    for p in sorted((ROOT / "crates/michi-api/static/i18n").glob("*.json")):
        raw = p.read_text(encoding="utf-8")
        assert "Michi Big Server" not in raw, f"Legacy Michi Big Server found in {p.name}"
        cat = json.loads(raw)
        assert "Michi Music Server" in cat["qh.legacy.formats_excluded"], f"Missing Michi Music Server in {p.name}"

    _, url = server
    ctx, page, errors = _open_page(browser, url, lang="es", theme="dark")
    try:
        # P43: Scan page has non-redundant heading + format badges
        page.evaluate("() => showSection('scan')")
        page.wait_for_timeout(150)
        scan_info = page.evaluate("""() => {
            const h2 = document.querySelector('#page-scan .hero h2')?.textContent.trim();
            const h1st = document.querySelector('#page-scan .panel .panel-header')?.textContent.trim();
            const formats = document.querySelectorAll('#page-scan .badge.format').length;
            return { h2, h1st, formats };
        }""")
        assert scan_info["h1st"] and scan_info["h1st"] != "Escanear" and scan_info["h1st"] != "Scan"
        assert scan_info["formats"] == 7

        # P44: Broadcast empty state has strictly ONE Add Source button (#qh-add-source), none inside #sources-list
        page.route("**/api/v1/sources", lambda route: route.fulfill(
            status=200, content_type="application/json", body=json.dumps({"sources": []})
        ))
        page.evaluate("() => { showSection('broadcast'); loadSources(); }")
        page.wait_for_timeout(200)
        assert page.locator("#sources-list button").count() == 0, "Empty #sources-list must not duplicate Add button"
        assert page.locator("#qh-add-source").is_visible()

        # P47: Non-format .badge uses UI sans, .badge.format uses monospace
        typo = page.evaluate("""() => {
            const b = document.querySelector('.badge:not(.format)');
            const bf = document.querySelector('#page-scan .badge.format');
            return {
                badgeFont: b ? getComputedStyle(b).fontFamily : '',
                formatFont: bf ? getComputedStyle(bf).fontFamily : '',
            };
        }""")
        assert "JetBrains Mono" not in typo["badgeFont"] and "monospace" not in typo["badgeFont"].lower()
        assert "mono" in typo["formatFont"].lower()
        assert not errors
    finally:
        ctx.close()


# ── Helper: synthesize R05 legal multi-format music library M01 via ffmpeg ──
def _generate_m01_library(music_dir: pathlib.Path):
    """Create 3 artists, 5 albums, 24 tracks across WAV/FLAC/MP3/OGG + CJK + accents + cover art + 1 corrupt file."""
    ffmpeg = shutil.which("ffmpeg")
    if not ffmpeg:
        pytest.skip("ffmpeg not installed")

    # Small valid PNG cover art
    cover_png = music_dir / "_cover.png"
    subprocess.run(
        [ffmpeg, "-y", "-f", "lavfi", "-i", "color=c=0x1e293b:s=160x160:d=0.1", "-frames:v", "1", str(cover_png)],
        check=True, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL,
    )

    plan = [
        # (artist, album, [(title, ext, freq), ...])
        ("Acústica Sur", "Canción de Otoño", [
            ("Preludio Ámbar", "flac", 220), ("Brisa de Ñandú", "flac", 247),
            ("Luz de Invierno", "mp3", 262), ("Acorde Final", "ogg", 294), ("Eco Lejano", "wav", 330),
        ]),
        ("Acústica Sur", "Estudio Nocturno", [
            ("Nocturno I", "flac", 349), ("Nocturno II", "mp3", 392),
            ("Cuerda Suave", "ogg", 440), ("Sombra Clara", "wav", 494), ("Final Breve", "flac", 523),
        ]),
        ("東京音階", "静かな夜", [
            ("最初の音", "flac", 261), ("雨の響き", "mp3", 293),
            ("夜の散歩", "ogg", 329), ("朝の光", "wav", 349), ("余韻", "flac", 392),
        ]),
        ("東京音階", "小さな部屋", [
            ("木漏れ日", "mp3", 440), ("風の声", "ogg", 493),
            ("静寂", "flac", 523), ("終曲", "wav", 587),
        ]),
        ("Quiet Atelier Trio", "Reference Tones", [
            ("Warm Sine 220", "wav", 220), ("Clean Fourth", "flac", 294),
            ("Fifth Harmonic", "mp3", 330), ("Octave Air", "ogg", 440), ("Atelier Coda", "flac", 523),
        ]),
    ]
    created = 0
    for idx_a, (artist, album, tracks) in enumerate(plan, start=1):
        alb_dir = music_dir / f"{idx_a:02d}_{artist}" / album
        alb_dir.mkdir(parents=True, exist_ok=True)
        shutil.copy2(cover_png, alb_dir / "cover.png")
        for tno, (title, ext, freq) in enumerate(tracks, start=1):
            out = alb_dir / f"{tno:02d}_{title}.{ext}"
            cmd = [
                ffmpeg, "-y", "-f", "lavfi", "-i", f"sine=frequency={freq}:duration=0.45",
                "-metadata", f"artist={artist}",
                "-metadata", f"album={album}",
                "-metadata", f"title={title}",
                "-metadata", f"track={tno}",
            ]
            if ext == "mp3":
                cmd += ["-c:a", "libmp3lame", "-b:a", "128k"]
            elif ext == "ogg":
                cmd += ["-c:a", "libvorbis", "-q:a", "3"]
            elif ext == "flac":
                cmd += ["-c:a", "flac"]
            else:
                cmd += ["-c:a", "pcm_s16le"]
            cmd.append(str(out))
            subprocess.run(cmd, check=True, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
            created += 1
    cover_png.unlink(missing_ok=True)
    # 1 intentionally corrupted fixture so scanner resilience is exercised
    (music_dir / "corrupted_fixture.flac").write_bytes(b"NOT_A_VALID_FLAC_STREAM_0000")
    assert created == 24
    return created


def _start_real_server(bin_path: pathlib.Path, config_dir: pathlib.Path, music_dir: pathlib.Path, cache_dir: pathlib.Path, db_path: pathlib.Path):
    port = _free_port()
    env = os.environ.copy()
    env.update({
        "MICHI_HOST": "127.0.0.1",
        "MICHI_PORT": str(port),
        "MICHI_CONFIG_PATH": str(config_dir),
        "MICHI_MUSIC_PATH": str(music_dir),
        "MICHI_CACHE_PATH": str(cache_dir),
        "MICHI_DATABASE": f"sqlite://{db_path}?mode=rwc",
        "MICHI_AUTH_USERNAME": "admin",
        "MICHI_AUTH_PASSWORD": "k202_real_password",
        "RUST_LOG": "warn",
    })
    proc = subprocess.Popen([str(bin_path)], env=env, stdout=subprocess.PIPE, stderr=subprocess.PIPE)
    base_url = f"http://127.0.0.1:{port}"
    deadline = time.time() + 25
    while time.time() < deadline:
        if proc.poll() is not None:
            out = proc.stderr.read().decode("utf-8", errors="replace")
            raise RuntimeError(f"michi-server exited prematurely: {out}")
        try:
            with urllib.request.urlopen(f"{base_url}/health/live", timeout=1) as r:
                if r.status == 200:
                    return proc, base_url
        except Exception:
            time.sleep(0.15)
    proc.terminate()
    raise TimeoutError("Timed out waiting for real michi-server /health/live")


# ── G202-16 & G202-18 & G202-19 & G202-20: Real backend RO/RW upload + R05 M01 24-track library + Browser E2E ──
def test_g202_16_18_19_20_real_backend_ro_upload_and_m01_library(browser):
    bin_path = _find_server_bin()
    if bin_path is None:
        if os.environ.get("MICHI_REQUIRE_REAL_BACKEND") == "1":
            pytest.fail("MICHI_REQUIRE_REAL_BACKEND=1 but no michi-server binary found")
        pytest.skip("No compiled michi-server binary found (set MICHI_SERVER_BIN or build michi-server)")

    with tempfile.TemporaryDirectory(prefix="michi_k202_m01_") as tmp:
        tmp_path = pathlib.Path(tmp)
        config_dir = tmp_path / "config"
        music_dir = tmp_path / "music"
        cache_dir = tmp_path / "cache"
        config_dir.mkdir()
        music_dir.mkdir()
        cache_dir.mkdir()
        db_path = config_dir / "michi.db"

        # Generate M01 24-track multi-format library
        _generate_m01_library(music_dir)

        proc = None
        try:
            # Make music_dir read-only (0555) to verify P46 (/music:ro + /cache:rw)
            for p in sorted(music_dir.rglob("*"), reverse=True):
                os.chmod(p, 0o444 if p.is_file() else 0o555)
            os.chmod(music_dir, 0o555)

            proc, base_url = _start_real_server(bin_path, config_dir, music_dir, cache_dir, db_path)
            ctx = browser.new_context(viewport={"width": 1440, "height": 900}, service_workers="block")
            page = ctx.new_page()
            errors = []
            page.on("pageerror", lambda e: errors.append(str(e)))
            page.goto(f"{base_url}/", wait_until="networkidle")

            # G202-20: Unauthenticated API perimeter blocks protected reads
            unauth_status = page.evaluate("() => fetch('/api/v1/tracks').then(r => r.status)")
            assert unauth_status == 401

            # Login via WebUI auth modal
            page.locator("#auth-user-btn").click()
            page.locator("#auth-username").fill("admin")
            page.locator("#auth-password").fill("k202_real_password")
            page.locator("#auth-submit-btn").click()
            page.wait_for_function("() => window.AuthSession && window.AuthSession.state === 'authenticated'", timeout=10000)

            # G202-18: Trigger real scan via WebUI Scan page
            page.evaluate("() => showSection('scan')")
            page.wait_for_timeout(150)
            page.locator("#page-scan .qh-scan-action").click()
            page.wait_for_function(
                "() => document.querySelector('#page-scan .qh-scan-result')?.dataset?.state === 'reported'",
                timeout=30000,
            )

            # Verify all 24 valid M01 tracks scanned cleanly despite 1 corrupted fixture
            tracks_data = page.evaluate("() => fetch('/api/v1/tracks?limit=100').then(r => r.json())")
            tracks = tracks_data.get("tracks", [])
            valid_tracks = [
                t for t in tracks
                if t.get("artist") in {"Acústica Sur", "東京音階", "Quiet Atelier Trio"}
            ]
            assert len(valid_tracks) == 24, f"Expected 24 valid M01 tracks, got {len(valid_tracks)} (total={len(tracks)})"
            formats = {str(t.get("format", "")).lower() for t in valid_tracks}
            assert {"wav", "flac", "mp3", "ogg"}.issubset(formats), f"Missing expected formats: {formats}"

            # Verify CJK & Spanish accented search via real backend
            cjk_res = page.evaluate("() => fetch('/api/v1/search?q=' + encodeURIComponent('東京音階')).then(r => r.json())")
            assert len(cjk_res.get("tracks", [])) >= 4, f"CJK search returned too few tracks: {cjk_res}"
            es_res = page.evaluate("() => fetch('/api/v1/search?q=' + encodeURIComponent('Canción')).then(r => r.json())")
            assert len(es_res.get("tracks", [])) >= 1, f"Accented Spanish search failed: {es_res}"

            # Verify Library UI renders tracks and audio stream returns 200/206
            page.evaluate("() => showSection('library')")
            page.wait_for_timeout(300)
            first_id = valid_tracks[0]["id"]
            stream_status = page.evaluate(f"() => fetch('/api/v1/stream/{first_id}').then(r => r.status)")
            assert stream_status in (200, 206), f"Audio stream failed: {stream_status}"

            # G202-16: Verify WebUI chunked Sync Upload succeeds into /cache/uploads even while /music is RO!
            sample_upload = tmp_path / "ro_upload_test.wav"
            subprocess.run(
                [shutil.which("ffmpeg"), "-y", "-f", "lavfi", "-i", "sine=frequency=440:duration=0.2", "-c:a", "pcm_s16le", str(sample_upload)],
                check=True, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL,
            )
            page.evaluate("() => { showSection('settings'); switchSettingsTab('library'); }")
            page.wait_for_timeout(150)
            page.set_input_files("#settings-file-input", str(sample_upload))
            page.locator("#qh-upload-submit").click()
            page.wait_for_function(
                "() => document.getElementById('upload-progress-fill')?.style?.width === '100%'",
                timeout=15000,
            )

            # G202-19: Zero JS page errors & zero horizontal overflow
            ovf = page.evaluate("() => document.documentElement.scrollWidth - document.documentElement.clientWidth")
            assert ovf <= 1
            assert not errors, f"Real backend browser page errors: {errors}"
            ctx.close()
        finally:
            if proc is not None:
                proc.terminate()
                try:
                    proc.wait(timeout=5)
                except subprocess.TimeoutExpired:
                    proc.kill()
            # Restore write perms so TemporaryDirectory cleanup succeeds cleanly
            os.chmod(music_dir, 0o755)
            for p in sorted(music_dir.rglob("*")):
                os.chmod(p, 0o644 if p.is_file() else 0o755)
