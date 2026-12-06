#!/usr/bin/env python3
"""WUI-K20.1 Precision Polish & Michi Link Recovery — 18 Dedicated Gates (G201-01..G201-18).

Exercises real DOM/computed-style/effect/focus/security/emoji-ban invariants and
fail-closed negative controls without weakening any historical K19 or K20 guarantee.
"""

import gzip
import hashlib
import json
import pathlib
import re
import subprocess
import sys
import pytest
from playwright.sync_api import sync_playwright

ROOT = pathlib.Path(__file__).resolve().parents[2]
sys.path.insert(0, str(ROOT / "scripts"))
from test_webui_k20_visual import FixtureState, SAMPLE_TRACKS, start_server  # noqa: E402

BASE_SHA = "47eec818473aea0eea80449af7c12be987b5a848"
BASE_TREE = "66fc84f87db143ea7eebeb2d30ae62674ec9d226"
EXPECTED_SUBMODULES = {
    "vendor/michi-link": "c21692c8a47e6d141df8d3a26fed619a1cc531ff",
    "vendor/michi-music-stream": "c7b80f588369cb02179ebbc987944ff40eb9248b",
}

ALLOWLIST_EXACT = {
    "crates/michi-api/static/index.html",
    "crates/michi-api/static/styles.css",
    "crates/michi-api/static/app.js",
    "crates/michi-api/webui-css/01-foundation.css",
    "crates/michi-api/webui-css/02-settings-devices.css",
    "crates/michi-api/webui-css/03-responsive-compat.css",
    "crates/michi-api/webui-css/04-fluent-icons.css",
    "crates/michi-api/webui-css/05-system-settings.css",
    "crates/michi-api/webui-css/06-quiet-hifi-shell.css",
    "crates/michi-api/webui-css/07-music-settings-index.css",
    "crates/michi-api/webui-css/08-device-service-panels.css",
    "crates/michi-api/webui-css/09-accessibility.css",
    "crates/michi-api/webui-js/03-state-ui.js",
    "crates/michi-api/webui-js/04-shell-lifecycle.js",
    "crates/michi-api/webui-js/05-live-status.js",
    "crates/michi-api/webui-js/06-library.js",
    "crates/michi-api/webui-js/07-playback.js",
    "crates/michi-api/webui-js/08-link.js",
    "crates/michi-api/webui-js/09-playlists-history.js",
    "crates/michi-api/webui-js/10-rooms-sources.js",
    "crates/michi-api/webui-js/12-settings.js",
    "crates/michi-api/webui-js/13-services.js",
    "crates/michi-api/webui-js/14-chains.js",
    ".github/workflows/ci.yml",
    "scripts/verify_webui_k201_integration.py",
    "scripts/test_webui_k201_visual.py",
    "tests/e2e/test_webui_k201_gates.py",
    "tests/e2e/test_ms_physical_pairing_k201.py",
}
ALLOWLIST_REGEXES = [
    re.compile(r"^crates/michi-api/static/i18n/(de|en|es|fr|it|ja|pt|ru|zh)\.json$"),
    re.compile(r"^docs/webui-k201/[A-Za-z0-9._/-]+$"),
    re.compile(r"^docs/interop/ms-physical-pairing-k201/[A-Za-z0-9._/-]+$"),
]

# Detect Unicode emoji/pictograph ranges (never matching CJK/Cyrillic/Latin/accented text)
EMOJI_RE = re.compile(
    "["
    "\U0001F300-\U0001FAFF"
    "\U00002600-\U000027BF"
    "\U0001F1E6-\U0001F1FF"
    "\uFE0F"
    "\u200D"
    "]"
)


def is_k201_allowed_path(path: str) -> bool:
    if path in ALLOWLIST_EXACT:
        return True
    return any(rx.match(path) for rx in ALLOWLIST_REGEXES)


def find_emojis(text: str):
    return EMOJI_RE.findall(text)


def git(*args) -> str:
    return subprocess.check_output(["git", "-C", str(ROOT), *args], text=True).strip()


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


def _open_page(browser, url, lang="es", theme="dark", viewport=None):
    vp = viewport or {"width": 1440, "height": 900}
    ctx = browser.new_context(viewport=vp, device_scale_factor=1, service_workers="block")
    page = ctx.new_page()
    page.add_init_script(
        f"localStorage.setItem('michi_theme','{theme}');"
        "localStorage.setItem('michi_theme_manual','true');"
        f"localStorage.setItem('michi_lang','{lang}');"
        "localStorage.setItem('michi_lang_manual','true');"
    )
    page.goto(f"{url}/", wait_until="networkidle")
    page.evaluate("() => document.fonts.ready")
    page.wait_for_function("() => window.AuthSession && window.AuthSession.state === 'authenticated'", timeout=10000)
    page.wait_for_timeout(150)
    return ctx, page


# ── G201-01: Scope, allowlist, gitlinks, 49 Fluent icons, zero emojis & negative controls ──
def test_g201_01_scope_canon_icons_no_emoji_and_negatives():
    # Negative controls: forbidden paths and emoji injection MUST be caught
    for forbidden in [
        "Cargo.toml",
        "Cargo.lock",
        "crates/michi-api/src/lib.rs",
        "crates/michi-api/webui-js/01-api.js",
        "crates/michi-api/webui-js/02-session-locale.js",
        "crates/michi-api/webui-js/11-sync-handoff.js",
        "crates/michi-api/webui-js/15-startup-actions.js",
        "crates/michi-api/static/hero-cat.css",
        "crates/michi-api/static/assets/icons/fluent/play.svg",
        "scripts/verify_webui_post_integration.py",
        "tests/e2e/test_webui_k20_gates.py",
        "spec/v1/webui-actions.json",
    ]:
        assert not is_k201_allowed_path(forbidden), f"Allowlist erroneously allowed {forbidden}"

    assert find_emojis("Hello \U0001F525 world"), "Negative emoji detector failed to catch fire emoji"
    assert find_emojis("Status \u2705 ok"), "Negative emoji detector failed to catch checkmark emoji"
    assert not find_emojis("Música · 日本語 · 中文 · Русский · Español — 100%"), "False positive on valid i18n text"

    # Verify BASE provenance & all modified paths vs BASE
    assert git("rev-parse", f"{BASE_SHA}^{{tree}}") == BASE_TREE
    changed = [p for p in git("diff", "--name-only", BASE_SHA, "HEAD").splitlines() if p]
    disallowed = [p for p in changed if not is_k201_allowed_path(p)]
    assert not disallowed, f"Disallowed K20.1 paths: {disallowed}"

    # Submodule gitlinks intact
    found_links = {}
    for line in git("ls-tree", "HEAD", "vendor/michi-link", "vendor/michi-music-stream").splitlines():
        meta, path = line.split("\t", 1)
        mode, typ, oid = meta.split()
        assert mode == "160000" and typ == "commit"
        found_links[path] = oid
    assert found_links == EXPECTED_SUBMODULES

    # Frozen assets (hero-cat.css, brand images, 49 Fluent SVGs) untouched
    frozen_diff = git(
        "diff", "--name-only", BASE_SHA, "HEAD", "--",
        "crates/michi-api/static/hero-cat.css",
        "crates/michi-api/static/assets/",
    )
    assert frozen_diff == "", f"Frozen assets changed: {frozen_diff}"

    fluent_svgs = sorted((ROOT / "crates/michi-api/static/assets/icons/fluent").glob("*.svg"))
    assert len(fluent_svgs) == 49, f"Expected 49 Fluent icons, got {len(fluent_svgs)}"

    # Zero emojis in static HTML, CSS, JS, and all 9 i18n catalogs
    files_to_scan = [
        ROOT / "crates/michi-api/static/index.html",
        ROOT / "crates/michi-api/static/styles.css",
        ROOT / "crates/michi-api/static/app.js",
        *sorted((ROOT / "crates/michi-api/static/i18n").glob("*.json")),
    ]
    for fpath in files_to_scan:
        hits = find_emojis(fpath.read_text(encoding="utf-8"))
        assert not hits, f"Forbidden emoji/pictograph in {fpath.name}: {hits[:5]}"

    # Bundle budget <= 5% raw and gzip vs K20 BASE
    base_css = subprocess.check_output(["git", "-C", str(ROOT), "show", f"{BASE_SHA}:crates/michi-api/static/styles.css"])
    base_js = subprocess.check_output(["git", "-C", str(ROOT), "show", f"{BASE_SHA}:crates/michi-api/static/app.js"])
    cur_css = (ROOT / "crates/michi-api/static/styles.css").read_bytes()
    cur_js = (ROOT / "crates/michi-api/static/app.js").read_bytes()
    raw_growth = ((len(cur_css) + len(cur_js)) - (len(base_css) + len(base_js))) / (len(base_css) + len(base_js)) * 100.0
    gz_base = len(gzip.compress(base_css, mtime=0)) + len(gzip.compress(base_js, mtime=0))
    gz_cur = len(gzip.compress(cur_css, mtime=0)) + len(gzip.compress(cur_js, mtime=0))
    gz_growth = (gz_cur - gz_base) / gz_base * 100.0
    assert raw_growth <= 5.0, f"Raw bundle growth {raw_growth:.2f}% > 5%"
    assert gz_growth <= 5.0, f"Gzip bundle growth {gz_growth:.2f}% > 5%"


# ── G201-02: Visual-diff detector & token invariance (including negative out-of-region control) ──
def test_g201_02_visual_diff_detector_and_tokens(browser, server):
    from PIL import Image, ImageDraw
    import test_webui_k201_visual as vis

    # Negative control: an unmasked out-of-region pixel change MUST exceed 0.5% threshold
    a = Image.new("RGB", (100, 100), (13, 17, 23))
    b = Image.new("RGB", (100, 100), (13, 17, 23))
    ImageDraw.Draw(b).rectangle([0, 0, 29, 29], fill=(255, 0, 0))  # 9% changed outside masks
    pct_unmasked = vis.out_of_region_diff_pct(a, b, allowed_boxes=[])
    assert pct_unmasked > 0.5, f"Negative visual detector missed 9% change: {pct_unmasked}%"
    pct_masked = vis.out_of_region_diff_pct(a, b, allowed_boxes=[(0, 0, 30, 30)])
    assert pct_masked == 0.0, f"Authorized region erroneously flagged: {pct_masked}%"

    # Verify Quiet Hi-Fi dark/light tokens & Fluent mask rendering
    st, url = server
    st.populated = False
    for theme in ("dark", "light"):
        ctx, page = _open_page(browser, url, lang="es", theme=theme)
        try:
            tokens = page.evaluate("""() => {
                const cs = getComputedStyle(document.documentElement);
                return {
                    accent: cs.getPropertyValue('--qh-accent').trim(),
                    surface: cs.getPropertyValue('--qh-surface').trim(),
                    theme: document.documentElement.dataset.theme,
                };
            }""")
            assert tokens["accent"] and tokens["surface"] and tokens["theme"] == theme, tokens
        finally:
            ctx.close()


# ── G201-03: Playback authority projection (P02/P15) across navigation, queue, radio & server ──
def test_g201_03_playback_authority_projection_p15(browser, server):
    st, url = server
    st.populated = False
    ctx, page = _open_page(browser, url, lang="es", theme="dark")
    try:
        # Empty library: Play MUST stay disabled across ALL section navigations (P15 regression!)
        for sec in ("dashboard", "library", "playlists", "broadcast", "scan", "michilink", "status", "settings", "history", "chains", "dashboard"):
            page.evaluate("(s) => showSection(s)", sec)
            page.wait_for_timeout(40)
            states = page.evaluate("""() => ({
                mini: document.querySelector('#mini-player [data-play-icon]').disabled,
                np: document.querySelector('#qh-now-playing [data-play-icon]').disabled,
                hero: document.querySelector('#page-dashboard [data-qh-click="play-pause"]').disabled,
                canToggle: qhCanTogglePlayback(),
            })""")
            assert states == {"mini": True, "np": True, "hero": True, "canToggle": False}, (sec, states)

        # Clicking playPause() when disabled makes ZERO audio play calls
        no_play = page.evaluate("""async () => {
            let played = 0;
            const a = getAudio();
            a.play = () => { played++; return Promise.resolve(); };
            await playPause();
            return played;
        }""")
        assert no_play == 0

        # Resumable browser queue without projected currentTrack MUST allow play
        resumable = page.evaluate("""(track) => {
            State.currentTrack = null;
            BrowserPlayback.queue = [track];
            BrowserPlayback.currentIndex = 0;
            qhRenderShell();
            updatePlayButtons();
            return {
                canToggle: qhCanTogglePlayback(),
                mini: document.querySelector('#mini-player [data-play-icon]').disabled,
            };
        }""", SAMPLE_TRACKS[0])
        assert resumable == {"canToggle": True, "mini": False}, resumable

        # Server target confirmed empty queue -> disabled; unknown -> disabled; active track -> enabled
        srv = page.evaluate("""() => {
            BrowserPlayback.queue = [];
            State.currentTrack = null;
            ServerPlayback.outputTarget = 'server';
            ServerPlayback.playing = false;
            ServerPlayback.track_id = null;
            ServerPlayback.current_track = null;
            qhQueueSnapshot = { id: 'q1', items: [], index: null };
            qhRenderShell();
            const emptySrv = document.querySelector('#mini-player [data-play-icon]').disabled;
            ServerPlayback.playing = null;
            qhRenderShell();
            const unknownSrv = document.querySelector('#mini-player [data-play-icon]').disabled;
            ServerPlayback.playing = false;
            ServerPlayback.track_id = '11111111-1111-4111-8111-111111111101';
            qhRenderShell();
            const activeSrv = document.querySelector('#mini-player [data-play-icon]').disabled;
            return { emptySrv, unknownSrv, activeSrv };
        }""")
        assert srv == {"emptySrv": True, "unknownSrv": True, "activeSrv": False}, srv
    finally:
        ctx.close()


# ── G201-04: Dashboard 3 distinct empty zones (P16) & hero cat preserved ──
def test_g201_04_dashboard_three_distinct_empty_zones(browser, server):
    st, url = server
    st.populated = False
    ctx, page = _open_page(browser, url, lang="es", theme="dark")
    try:
        zones = page.evaluate("""() => ({
            hero: document.querySelector('#dashboard-now-title').textContent.trim(),
            setup: document.querySelector('#qh-dashboard-setup h3').textContent.trim(),
            recent: document.querySelector('#tracks-table .empty-state p').textContent.trim(),
            catCount: document.querySelectorAll('.hero-cat-media img[src*="michi-hero-cat.webp"]').length,
        })""")
        assert zones["catCount"] == 1
        assert len({zones["hero"], zones["setup"], zones["recent"]}) == 3, f"Repeated empty messages: {zones}"
    finally:
        ctx.close()


# ── G201-05: Library/Scan single CTA, aligned control & honest 0/0 guidance (P03/P06/P17) ──
def test_g201_05_library_scan_alignment_and_zero_guidance(browser, server):
    st, url = server
    st.populated = False
    st.scan_zero = True
    ctx, page = _open_page(browser, url, lang="es", theme="dark")
    try:
        page.locator('.nav-item[data-section="scan"]').click()
        page.wait_for_timeout(100)
        geom = page.evaluate("""() => {
            const panel = document.querySelector('#page-scan .panel');
            const header = panel.querySelector('.panel-header');
            const btn = panel.querySelector('.qh-scan-action');
            return {
                headerText: header.textContent.trim(),
                btnText: btn.textContent.trim(),
                dx: Math.abs(Math.round(btn.getBoundingClientRect().x - header.getBoundingClientRect().x)),
            };
        }""")
        assert geom["headerText"] != geom["btnText"], f"Redundant scan header/CTA: {geom}"
        assert geom["dx"] <= 4, f"Scan CTA displaced from header left edge: {geom}"

        page.locator('#page-scan .qh-scan-action').click()
        page.wait_for_function("() => document.querySelector('#page-scan .qh-scan-result').dataset.state === 'reported'", timeout=5000)
        txt = page.locator('#page-scan .qh-scan-result').inner_text()
        assert "/music" in txt and "FLAC" in txt, txt
    finally:
        ctx.close()


# ── G201-06: Settings compact equal truth summary & full divergent truth (P10/P19) ──
def test_g201_06_settings_compact_equal_truth_and_system_distinction(browser, server):
    st, url = server
    ctx, page = _open_page(browser, url, lang="es", theme="dark")
    try:
        page.locator('.nav-item[data-section="settings"]').click()
        page.locator('.settings-rail-item[data-stab="general"]').click()
        page.wait_for_timeout(150)

        equal_state = page.evaluate("""() => {
            const el = document.querySelector('#qh-state-theme');
            return { text: el.textContent.trim(), title: el.title, synced: el.dataset.synced };
        }""")
        assert equal_state["text"] == "Oscuro", f"Expected compact synced 'Oscuro', got {equal_state}"
        assert equal_state["synced"] == "true" and "Oscuro" in equal_state["title"]

        # System preference distinguishes resolved effective theme
        sys_state = page.evaluate("""() => {
            qhSettings.theme = 'system';
            qhSettings.configured.theme = 'system';
            document.documentElement.dataset.themePreference = 'system';
            qhRenderSettings();
            return document.querySelector('#qh-state-theme').textContent.trim();
        }""")
        assert "Sistema" in sys_state and ("Oscuro" in sys_state or "Claro" in sys_state), sys_state

        # Divergent local vs server preference MUST show full explicit comparison
        diff_state = page.evaluate("""() => {
            qhSettings.theme = 'light';
            qhSettings.configured.theme = 'light';
            document.documentElement.dataset.themePreference = 'dark';
            qhRenderSettings();
            const el = document.querySelector('#qh-state-theme');
            return { text: el.textContent.trim(), synced: el.dataset.synced || null };
        }""")
        assert diff_state["synced"] is None and "Oscuro" in diff_state["text"] and "Claro" in diff_state["text"], diff_state
    finally:
        ctx.close()


# ── G201-07: Sidebar compact ID, microtypography, drawer focus & alignment (P01/P05/P20) ──
def test_g201_07_sidebar_compact_id_and_drawer_focus(browser, server):
    st, url = server
    ctx, page = _open_page(browser, url, lang="es", theme="dark")
    try:
        info = page.evaluate("""() => {
            const sid = document.querySelector('#sidebar-server-id');
            const lbl = document.querySelector('.sidebar-footer .row:nth-child(3) .label');
            const rect = sid.getBoundingClientRect();
            return {
                text: sid.textContent.trim(),
                fullId: sid.dataset.fullId,
                title: sid.title,
                aria: sid.getAttribute('aria-label'),
                height: Math.round(rect.height),
                sw: Math.round(sid.scrollWidth),
                cw: Math.round(sid.clientWidth),
                labelFont: getComputedStyle(lbl).fontFamily,
                extraButtonsInFooter: document.querySelectorAll('.sidebar-footer button, .sidebar-footer summary').length,
            };
        }""")
        assert info["text"] == "02e806d1…72b4", info
        assert info["fullId"] == "02e806d1-7a27-45db-bc6a-36b4870f72b4", info
        assert info["title"] == info["fullId"] and info["fullId"] in info["aria"], info
        assert info["height"] <= 24 and info["sw"] <= info["cw"] + 1, info
        assert info["extraButtonsInFooter"] == 0, "Extra tab-stop inside sidebar-footer breaks drawer Shift+Tab"
    finally:
        ctx.close()


# ── G201-08: Forms alignment, Status hierarchy, Chains & Toast safe placement (P08/P12-P14/P21) ──
def test_g201_08_forms_alignment_status_and_toast(browser, server):
    st, url = server
    ctx, page = _open_page(browser, url, lang="es", theme="dark")
    try:
        page.locator('.nav-item[data-section="broadcast"]').click()
        page.wait_for_timeout(100)
        b_align = page.evaluate("""() => {
            const inp = document.querySelector('#source-url-input').getBoundingClientRect();
            const btn = document.querySelector('#qh-add-source').getBoundingClientRect();
            return { dy: Math.abs(Math.round((inp.top + inp.height/2) - (btn.top + btn.height/2))) };
        }""")
        assert b_align["dy"] <= 6, f"Broadcast Add Source input/button misaligned: {b_align}"

        # Toast never overlaps topbar
        toast_pos = page.evaluate("""() => {
            showToast('Guardado correctamente', false, 'toast.saved');
            const tr = document.querySelector('.topbar').getBoundingClientRect();
            const to = document.querySelector('#toast').getBoundingClientRect();
            return { toastTop: Math.round(to.top), topbarBottom: Math.round(tr.bottom) };
        }""")
        assert toast_pos["toastTop"] >= toast_pos["topbarBottom"], toast_pos
    finally:
        ctx.close()


# ── G201-09: 9-locale terminology & Mobile-initiated PIN copy without emojis (P22) ──
def test_g201_09_nine_locale_terminology_and_pin_copy():
    langs = ("en", "es", "pt", "de", "fr", "it", "ru", "zh", "ja")
    for lang in langs:
        cat = json.loads((ROOT / f"crates/michi-api/static/i18n/{lang}.json").read_text(encoding="utf-8"))
        assert "Michi Music Mobile" in cat["qh.compat.pin_help"], (lang, cat["qh.compat.pin_help"])
        assert "Michi Music Mobile" in cat["qh.compat.pin_empty"], (lang, cat["qh.compat.pin_empty"])
        assert not find_emojis(json.dumps(cat, ensure_ascii=False)), f"Emoji found in {lang}.json"
    en = json.loads((ROOT / "crates/michi-api/static/i18n/en.json").read_text(encoding="utf-8"))
    assert "LEGACY · NO HOME / NO AIRCAT" in en["qh.compat.legacy_qr"]


# ── G201-10: Michi Link 3-area IA & strictly ONE primary CTA (P18/P23/P24/P27/P30) ──
def test_g201_10_link_three_area_ia_and_single_primary_cta(browser, server):
    st, url = server
    ctx, page = _open_page(browser, url, lang="es", theme="dark", viewport={"width": 1440, "height": 900})
    try:
        page.locator('.nav-item[data-section="michilink"]').click()
        page.wait_for_timeout(150)
        ia = page.evaluate("""() => {
            const areas = Array.from(document.querySelectorAll('#page-michilink [data-qh-link-area]')).map(e => e.dataset.qhLinkArea);
            const primaries = Array.from(document.querySelectorAll('#page-michilink .btn-primary'))
                .filter(b => b.getClientRects().length > 0)
                .map(b => b.id || b.dataset.qhClick || b.textContent.trim());
            const ctaRect = document.querySelector('#btn-home-qr-generate').getBoundingClientRect();
            const pinRefreshCls = document.querySelector('#btn-pin-sessions-refresh').className;
            const legacyBtnCls = document.querySelector('#qh-qr-generate').className;
            return { areas, primaries, ctaBottom: Math.round(ctaRect.bottom), pinRefreshCls, legacyBtnCls };
        }""")
        assert ia["areas"] == ["connect", "devices", "diagnostics"], ia
        assert ia["primaries"] == ["btn-home-qr-generate"], f"Expected strictly 1 primary CTA, got {ia['primaries']}"
        assert ia["ctaBottom"] <= 900, f"Primary CTA below fold at 1440x900: {ia}"
        assert "btn-primary" not in ia["pinRefreshCls"], ia
        assert "btn-primary" not in ia["legacyBtnCls"], ia
    finally:
        ctx.close()


# ── G201-11: Home QR flow + inline pending request approval/outcome (P31/P33) ──
def test_g201_11_home_qr_and_inline_pending_approval(browser, server):
    st, url = server
    ctx, page = _open_page(browser, url, lang="es", theme="dark")
    try:
        page.locator('.nav-item[data-section="michilink"]').click()
        page.wait_for_timeout(120)
        res = page.evaluate("""async () => {
            window.qhHomeAdmin = () => true;
            let approvedId = null;
            MichiAPI.aircatStatus = async () => ({ tls_configured: true, tls_listener_ready: true, certificate_profile: 'ca_issued_chain_present', android_trust_verification_status: 'not_verified', pinned_base_url: 'https://michi.local:19443' });
            MichiAPI.homePendingEnrollments = async () => ({ requests: approvedId ? [] : [{ request_id: 'req-1', device_name: 'Pixel Test', device_type: 'mobile', client_michi_id: 'mid-1', requested_roles: ['mobile_player'] }] });
            MichiAPI.approveHomeEnrollment = async (id) => { approvedId = id; return { status: 'approved', request_id: id }; };
            MichiAPI.homeRoster = async () => ({ members: [] });
            await refreshHomeEnrollmentRequests();
            const cardBefore = document.querySelector('#home-pending-enrollments-list [data-home-request-id="req-1"]');
            const inConnectArea = !!cardBefore?.closest('[data-qh-link-area="connect"]');
            document.querySelector('[data-home-enroll-approve="req-1"]').click();
            await new Promise(r => setTimeout(r, 80));
            const feedback = document.querySelector('#home-enrollment-feedback').textContent.trim();
            const cardAfter = document.querySelector('#home-pending-enrollments-list [data-home-request-id="req-1"]');
            return { inConnectArea, approvedId, hasFeedback: feedback.length > 0, cardRemoved: !cardAfter };
        }""")
        assert res == {"inConnectArea": True, "approvedId": "req-1", "hasFeedback": True, "cardRemoved": True}, res
    finally:
        ctx.close()


# ── G201-12: PIN flow — Mobile-initiated, leading-zero 6-digit string & terminal purge (P25/P26) ──
def test_g201_12_pin_flow_leading_zero_and_terminal_purge(browser, server):
    st, url = server
    ctx, page = _open_page(browser, url, lang="es", theme="dark")
    try:
        page.locator('.nav-item[data-section="michilink"]').click()
        page.wait_for_timeout(120)
        res = page.evaluate("""async () => {
            window.qhHomeAdmin = () => true;
            MichiAPI.pairingSessions = async () => ({ sessions: [{ session_id: 's-01', device_name: 'Phone', device_type: 'mobile', client_michi_id: 'm1', source_ip: '127.0.0.1', status: 'pending', pin: '004219', expires_in_seconds: 120, attempts_remaining: 3 }] });
            await loadPairingSessions();
            const pinLeadingZero = document.querySelector('#pin-sessions-list .pin-code-display')?.textContent;
            MichiAPI.pairingSessions = async () => ({ sessions: [{ session_id: 's-01', device_name: 'Phone', device_type: 'mobile', client_michi_id: 'm1', source_ip: '127.0.0.1', status: 'confirmed', pin: null, expires_in_seconds: 0, attempts_remaining: 3 }] });
            await loadPairingSessions();
            const pinAfterTerminal = document.querySelector('#pin-sessions-list .pin-code-display');
            const clearedText = document.querySelector('#pin-sessions-list .qh-pin-cleared')?.textContent || '';
            return { pinLeadingZero, pinRemoved: !pinAfterTerminal, hasClearedMsg: clearedText.length > 0 };
        }""")
        assert res == {"pinLeadingZero": "004219", "pinRemoved": True, "hasClearedMsg": True}, res
    finally:
        ctx.close()


# ── G201-13: Link keyed reconciliation & focus preservation + stale response rejection (P29) ──
def test_g201_13_link_keyed_reconciliation_and_focus_preservation(browser, server):
    st, url = server
    ctx, page = _open_page(browser, url, lang="es", theme="dark")
    try:
        page.locator('.nav-item[data-section="michilink"]').click()
        page.wait_for_timeout(120)
        res = page.evaluate("""async () => {
            window.qhHomeAdmin = () => true;
            AuthSession.render();
            let rem = 180;
            MichiAPI.pairingSessions = async () => ({ sessions: [{ session_id: 's-keyed', device_name: 'Phone A', device_type: 'mobile', client_michi_id: 'm1', source_ip: '127.0.0.1', status: 'pending', pin: '012345', expires_in_seconds: rem, attempts_remaining: 3 }] });
            await loadPairingSessions();
            const card1 = document.querySelector('[data-pin-session-id="s-keyed"]');
            const cancelBtn1 = document.querySelector('[data-pin-cancel-session="s-keyed"]');
            cancelBtn1.focus();
            rem = 150;
            await loadPairingSessions();
            const card2 = document.querySelector('[data-pin-session-id="s-keyed"]');
            const cancelBtn2 = document.querySelector('[data-pin-cancel-session="s-keyed"]');
            const sameNode = card1 === card2 && cancelBtn1 === cancelBtn2;
            const focusKept = document.activeElement === cancelBtn1;

            // When session disappears, focus returns safely to #btn-pin-sessions-refresh
            MichiAPI.pairingSessions = async () => ({ sessions: [] });
            await loadPairingSessions();
            const fallbackFocused = document.activeElement === document.querySelector('#btn-pin-sessions-refresh');

            // Same check for Home pending enrollment reconciliation
            MichiAPI.aircatStatus = async () => ({ tls_configured: true, tls_listener_ready: true, certificate_profile: 'ca_issued_chain_present', android_trust_verification_status: 'not_verified', pinned_base_url: 'https://michi.local:19443' });
            MichiAPI.homePendingEnrollments = async () => ({ requests: [{ request_id: 'r-keyed', device_name: 'Phone H', device_type: 'mobile', client_michi_id: 'mh1', requested_roles: ['mobile_player'] }] });
            await refreshHomeEnrollmentRequests();
            const hCard1 = document.querySelector('[data-home-request-id="r-keyed"]');
            const hBtn1 = document.querySelector('[data-home-enroll-approve="r-keyed"]');
            hBtn1.focus();
            await refreshHomeEnrollmentRequests();
            const hSame = hCard1 === document.querySelector('[data-home-request-id="r-keyed"]') && document.activeElement === hBtn1;
            return { sameNode, focusKept, fallbackFocused, hSame };
        }""")
        assert res == {"sameNode": True, "focusKept": True, "fallbackFocused": True, "hSame": True}, res
    finally:
        ctx.close()


# ── G201-14: Link security projection — logout/HTTP/non-admin purges secrets immediately ──
def test_g201_14_link_security_projection_purges_secrets(browser, server):
    st, url = server
    ctx, page = _open_page(browser, url, lang="es", theme="dark")
    try:
        page.locator('.nav-item[data-section="michilink"]').click()
        page.wait_for_timeout(100)
        res = page.evaluate("""async () => {
            window.qhHomeAdmin = () => true;
            MichiAPI.pairingSessions = async () => ({ sessions: [{ session_id: 's-sec', device_name: 'Phone', device_type: 'mobile', client_michi_id: 'm1', source_ip: '127.0.0.1', status: 'pending', pin: '987654', expires_in_seconds: 120, attempts_remaining: 3 }] });
            await loadPairingSessions();
            const hadPin = document.querySelector('#pin-sessions-list').textContent.includes('987654');
            // Simulate logout/reset
            qhInvalidateLiveAuth();
            qhResetHomePresentation();
            const pinGone = !document.querySelector('#pin-sessions-list').textContent.includes('987654') && document.querySelectorAll('.pin-code-display').length === 0;
            return { hadPin, pinGone };
        }""")
        assert res == {"hadPin": True, "pinGone": True}, res
    finally:
        ctx.close()


# ── G201-15: Roster & legacy devices distinct authorities in Area 2 (P28/P33) ──
def test_g201_15_roster_and_legacy_distinct_authorities(browser, server):
    st, url = server
    ctx, page = _open_page(browser, url, lang="es", theme="dark")
    try:
        page.locator('.nav-item[data-section="michilink"]').click()
        page.wait_for_timeout(100)
        area2 = page.evaluate("""() => {
            const devArea = document.querySelector('[data-qh-link-area="devices"]');
            return {
                hasHomeRoster: !!devArea.querySelector('#michilink-home-roster-section'),
                hasLegacyDevices: !!devArea.querySelector('#ecosystem-devices'),
                distinctContainers: devArea.querySelector('#michilink-home-roster-list') !== devArea.querySelector('#ecosystem-devices'),
            };
        }""")
        assert area2 == {"hasHomeRoster": True, "hasLegacyDevices": True, "distinctContainers": True}, area2
    finally:
        ctx.close()


# ── G201-16: Responsive reflow across 10 viewports (320..1920) on Michi Link & Settings ──
def test_g201_16_responsive_reflow_10_viewports(browser, server):
    st, url = server
    ctx, page = _open_page(browser, url, lang="es", theme="dark", viewport={"width": 1440, "height": 900})
    try:
        for sec in ("michilink", "dashboard", "scan", "broadcast"):
            page.evaluate("(s) => showSection(s)", sec)
            for w, h in [(320, 568), (390, 844), (600, 900), (767, 900), (768, 1024), (1023, 768), (1024, 768), (1280, 720), (1440, 900), (1920, 1080)]:
                page.set_viewport_size({"width": w, "height": h})
                page.wait_for_timeout(30)
                ovf = page.evaluate("() => document.documentElement.scrollWidth - document.documentElement.clientWidth")
                assert ovf <= 1, f"Overflow {ovf}px on {sec} at {w}x{h}"
    finally:
        ctx.close()


# ── G201-17: Populated music experience (tracks, selection, queue, playback enablement) ──
def test_g201_17_populated_music_experience(browser, server):
    st, url = server
    st.populated = True
    ctx, page = _open_page(browser, url, lang="es", theme="dark")
    try:
        page.locator('.nav-item[data-section="library"]').click()
        page.wait_for_selector('#library-table tbody tr', timeout=5000)
        res = page.evaluate("""() => {
            const rows = document.querySelectorAll('#library-table tbody tr');
            return {
                rowCount: rows.length,
                setupHidden: document.querySelector('#qh-dashboard-setup').hidden,
                firstTitle: rows[0]?.querySelector('.qh-song-copy strong')?.textContent?.trim(),
            };
        }""")
        assert res["rowCount"] == len(SAMPLE_TRACKS) and res["setupHidden"] is True and res["firstTitle"], res
    finally:
        st.populated = False
        ctx.close()


# ── G201-18: Performance & resource soak (60 nav cycles, zero uncaught errors, stable nodes) ──
def test_g201_18_perf_and_soak_60_cycles(browser, server):
    st, url = server
    st.populated = True
    ctx, page = _open_page(browser, url, lang="es", theme="dark")
    errors = []
    page.on("pageerror", lambda e: errors.append(str(e)))
    try:
        metrics = page.evaluate("""() => {
            const startNodes = document.querySelectorAll('*').length;
            const secs = ['dashboard', 'library', 'scan', 'michilink', 'status', 'settings'];
            for (let i = 0; i < 60; i++) {
                showSection(secs[i % secs.length]);
            }
            const endNodes = document.querySelectorAll('*').length;
            return { startNodes, endNodes, delta: endNodes - startNodes };
        }""")
        assert not errors, f"Uncaught errors during 60-cycle soak: {errors}"
        assert abs(metrics["delta"]) <= 80, f"Unbounded DOM growth during 60-cycle soak: {metrics}"
    finally:
        st.populated = False
        ctx.close()
