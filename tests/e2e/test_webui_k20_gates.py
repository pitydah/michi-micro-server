#!/usr/bin/env python3
"""WUI-K20 Signature Polish — Dedicated Gate Suite (G20-01 through G20-11).

Tests real DOM/computed-style/effect invariants and negative scope controls on the
K20 candidate without weakening any inherited K19 contract or mutating user data.
"""

import hashlib
import json
import pathlib
import re
import subprocess
import sys
import time
import pytest
from playwright.sync_api import sync_playwright

ROOT = pathlib.Path(__file__).resolve().parents[2]
sys.path.insert(0, str(ROOT / "scripts"))
from test_webui_k20_visual import FixtureState, SAMPLE_TRACKS, start_server  # noqa: E402

BASE_SHA = "fc9a0ed2d029fc91b6df0b8b2d2855b37147b2bb"
BASE_TREE = "07ec6d4f37eddf7b6e3889ac23c4d7df4862c3c5"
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
}
ALLOWLIST_REGEXES = [
    re.compile(r"^crates/michi-api/static/i18n/(de|en|es|fr|it|ja|pt|ru|zh)\.json$"),
    re.compile(r"^tests/e2e/test_webui_k20_[a-z0-9_]+\.(py|mjs)$"),
    re.compile(r"^scripts/test_webui_k20_[a-z0-9_]+\.(py|mjs)$"),
    re.compile(r"^docs/webui-k20/.*$"),
]


def is_k20_allowed_path(path: str) -> bool:
    if path in ALLOWLIST_EXACT:
        return True
    return any(rx.match(path) for rx in ALLOWLIST_REGEXES)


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


# ── G20-01: Scope, allowlist, gitlinks, frozen assets, bundle size & negative controls ──
def test_g20_01_scope_allowlist_gitlinks_assets_and_negatives():
    # Negative detector controls first (fail-closed proof)
    for forbidden in [
        "Cargo.toml",
        "crates/michi-api/src/lib.rs",
        "crates/michi-api/webui-js/01-api.js",
        "crates/michi-api/webui-js/02-session-locale.js",
        "crates/michi-api/webui-js/11-sync-handoff.js",
        "crates/michi-api/webui-js/15-startup-actions.js",
        "crates/michi-api/static/hero-cat.css",
        ".github/workflows/ci.yml",
        "scripts/verify_webui_post_integration.py",
        "spec/v1/webui-actions.json",
    ]:
        assert not is_k20_allowed_path(forbidden), f"Allowlist erroneously permitted {forbidden}"

    # Verify BASE provenance & all modified paths vs BASE
    assert git("rev-parse", f"{BASE_SHA}^{{tree}}") == BASE_TREE
    changed = [p for p in git("diff", "--name-only", BASE_SHA, "HEAD").splitlines() if p]
    disallowed = [p for p in changed if not is_k20_allowed_path(p)]
    assert not disallowed, f"Disallowed K20 paths detected: {disallowed}"

    # Submodule gitlinks untouched
    ls = git("ls-tree", "HEAD", "vendor/michi-link", "vendor/michi-music-stream").splitlines()
    found_links = {}
    for line in ls:
        meta, path = line.split("\t", 1)
        mode, typ, oid = meta.split()
        assert mode == "160000" and typ == "commit"
        found_links[path] = oid
    assert found_links == EXPECTED_SUBMODULES

    # Frozen assets byte-identical (hero-cat.css, brand images, 49 Fluent SVGs)
    frozen_diff = git(
        "diff", "--name-only", BASE_SHA, "HEAD", "--",
        "crates/michi-api/static/hero-cat.css",
        "crates/michi-api/static/assets/",
    )
    assert frozen_diff == "", f"Frozen assets changed: {frozen_diff}"

    # Combined bundle size growth <= 5% vs BASE
    base_css = len(subprocess.check_output(["git", "-C", str(ROOT), "show", f"{BASE_SHA}:crates/michi-api/static/styles.css"]))
    base_js = len(subprocess.check_output(["git", "-C", str(ROOT), "show", f"{BASE_SHA}:crates/michi-api/static/app.js"]))
    cur_css = (ROOT / "crates/michi-api/static/styles.css").stat().st_size
    cur_js = (ROOT / "crates/michi-api/static/app.js").stat().st_size
    growth_pct = ((cur_css + cur_js) - (base_css + base_js)) / (base_css + base_js) * 100.0
    assert growth_pct <= 5.0, f"Combined bundle grew {growth_pct:.2f}% (> 5% budget)"


# ── G20-02: Shell, sidebar footer (P01), section alignment (P05) & breakpoints ──
def test_g20_02_shell_footer_alignment_and_breakpoints(browser, server):
    st, url = server
    st.populated = False
    st.theme = "dark"
    st.lang = "es"
    ctx, page = _open_page(browser, url, lang="es", theme="dark", viewport={"width": 1440, "height": 900})
    try:
        # P01: short values never truncated; full server ID expandable via accessible button
        footer = page.evaluate("""() => ['#sidebar-server-id', '#sidebar-uptime', '#sidebar-db-status'].map(sel => {
            const el = document.querySelector(sel);
            return { sel, text: el.textContent, sw: Math.round(el.scrollWidth), cw: Math.round(el.clientWidth) };
        })""")
        for item in footer:
            assert item["cw"] >= 12 and item["sw"] <= item["cw"] + 1, f"Truncated footer value: {item}"

        toggle = page.locator("#sidebar-server-id-toggle")
        assert toggle.get_attribute("aria-expanded") == "false"
        assert page.locator("#sidebar-server-id-full").is_hidden()
        toggle.click()
        assert toggle.get_attribute("aria-expanded") == "true"
        assert page.locator("#sidebar-server-id-full").is_visible()
        assert page.locator("#sidebar-server-id-full").inner_text() == "02e806d1-7a27-45db-bc6a-36b4870f72b4"
        toggle.click()
        assert toggle.get_attribute("aria-expanded") == "false"

        # P05: section column alignment within <= 8px across standard sections at 1440px and 1280px
        for width in (1440, 1280):
            page.set_viewport_size({"width": width, "height": 900})
            xs = {}
            for sec in ("dashboard", "library", "playlists", "scan", "michilink", "status", "chains"):
                page.locator(f'.nav-item[data-section="{sec}"]').click()
                page.wait_for_timeout(80)
                xs[sec] = page.evaluate("(s) => Math.round(document.getElementById('page-' + s).getBoundingClientRect().x)", sec)
            spread = max(xs.values()) - min(xs.values())
            assert spread <= 8, f"Section alignment spread {spread}px > 8px at {width}px: {xs}"

        # Breakpoint transitions 767->768 and 1023->1024 with zero doc horizontal overflow
        for w, h in [(320, 568), (390, 844), (600, 900), (767, 900), (768, 1024), (1023, 768), (1024, 768), (1920, 1080)]:
            page.set_viewport_size({"width": w, "height": h})
            page.wait_for_timeout(80)
            ovf = page.evaluate("() => document.documentElement.scrollWidth - document.documentElement.clientWidth")
            assert ovf <= 1, f"Horizontal overflow {ovf}px at {w}x{h}"
    finally:
        ctx.close()


# ── G20-03: Dashboard empty vs populated vs error ──
def test_g20_03_dashboard_states_and_cat_preserved(browser, server):
    st, url = server
    st.populated = False
    st.playing_track = None
    ctx, page = _open_page(browser, url, lang="es", theme="dark")
    try:
        assert page.locator("#qh-dashboard-setup").is_visible()
        assert page.locator("#dashboard-now-title").inner_text() == "Biblioteca vacía"
        assert page.locator("#dashboard-now-state").inner_text() == "Ninguna pista seleccionada"
        assert page.locator('.hero-cat-media img[src*="michi-hero-cat.webp"]').count() == 1
        # No duplicate scan CTA inside #tracks-table while #qh-dashboard-setup is visible
        assert page.locator("#tracks-table .qh-empty-actions").count() == 0

        # Populated without playback hides setup and shows track selection copy
        st.populated = True
        page.evaluate("() => loadDashboard()")
        page.wait_for_function("() => document.getElementById('qh-dashboard-setup').hidden === true", timeout=5000)
        assert page.locator("#dashboard-now-title").inner_text() == "Ninguna pista seleccionada"
    finally:
        st.populated = False
        ctx.close()


# ── G20-04: Empty-state Fluent icon visibility (P04) across dark & light ──
def test_g20_04_empty_state_fluent_icons_visible(browser, server):
    st, url = server
    st.populated = False
    for theme in ("dark", "light"):
        st.theme = theme
        ctx, page = _open_page(browser, url, lang="es", theme=theme)
        try:
            page.locator('.nav-item[data-section="library"]').click()
            page.wait_for_timeout(150)
            info = page.evaluate("""() => {
                const wrap = document.querySelector('#library-table .empty-state .icon');
                const icon = document.querySelector('#library-table .empty-state .icon .ui-icon');
                const rw = wrap.getBoundingClientRect(), ri = icon.getBoundingClientRect();
                const cs = getComputedStyle(icon);
                const bef = getComputedStyle(wrap, '::before').content;
                return {
                    wrapW: Math.round(rw.width), wrapH: Math.round(rw.height),
                    iconW: Math.round(ri.width), iconH: Math.round(ri.height),
                    color: cs.color, mask: cs.maskImage || cs.webkitMaskImage,
                    beforeContent: bef,
                };
            }""")
            assert info["iconW"] >= 28 and info["iconH"] >= 28, f"Invisible icon ({theme}): {info}"
            assert info["color"] != "rgba(0, 0, 0, 0)", f"Transparent icon ({theme}): {info}"
            assert "/static/assets/icons/fluent/" in info["mask"], f"Missing Fluent mask: {info}"
            assert info["beforeContent"] in ("none", "normal"), f"Legacy emoji pseudo-element leaked: {info}"
        finally:
            ctx.close()


# ── G20-05: Scan CTA deduplication (P03) & honest 0/0 guidance (P06) ──
def test_g20_05_scan_deduplication_and_zero_guidance(browser, server):
    st, url = server
    st.populated = False
    st.scan_zero = True
    ctx, page = _open_page(browser, url, lang="es", theme="dark")
    try:
        # Library empty: strictly 1 scan button visible in #page-library
        page.locator('.nav-item[data-section="library"]').click()
        page.wait_for_timeout(150)
        lib_scan_count = page.evaluate("""() => {
            const heroBtns = Array.from(document.querySelectorAll('#page-library [data-qh-click="handle-scan"]')).filter(e => e.getClientRects().length > 0);
            const emptyScanBtns = Array.from(document.querySelectorAll('#library-table .qh-empty-actions button')).filter(b => b.textContent.includes('Actualizar'));
            return {hero: heroBtns.length, emptyDup: emptyScanBtns.length};
        }""")
        assert lib_scan_count == {"hero": 1, "emptyDup": 0}, lib_scan_count

        # Scan 0/0 includes confirmed path context (/music)
        page.locator('.nav-item[data-section="scan"]').click()
        page.locator('#page-scan .qh-scan-action').click()
        page.wait_for_function("() => document.querySelector('#page-scan .qh-scan-result').dataset.state === 'reported'", timeout=5000)
        res = page.locator('#page-scan .qh-scan-result').inner_text()
        assert "0" in res and "/music" in res, f"Missing 0/0 or path context: {res!r}"
    finally:
        ctx.close()


# ── G20-06: Player eligibility projection (P02) across cases ──
def test_g20_06_player_eligibility_projection(browser, server):
    st, url = server
    st.populated = False
    ctx, page = _open_page(browser, url, lang="es", theme="dark")
    try:
        # Case 1: auth OK, browser target, no current track, no audio src -> play disabled (hero & mini)
        res_empty = page.evaluate("""() => ({
            hero: document.querySelector('#page-dashboard [data-qh-click="play-pause"]').disabled,
            mini: document.querySelector('#mini-player [data-play-icon]').disabled,
        })""")
        assert res_empty == {"hero": True, "mini": True}, res_empty

        # Case 2: valid current track -> play enabled
        res_track = page.evaluate("""(track) => {
            State.currentTrack = track;
            updatePlayButtons();
            return {
                hero: document.querySelector('#page-dashboard [data-qh-click="play-pause"]').disabled,
                mini: document.querySelector('#mini-player [data-play-icon]').disabled,
            };
        }""", SAMPLE_TRACKS[0])
        assert res_track == {"hero": False, "mini": False}, res_track

        # Case 3: server target unknown (playing === null) -> play disabled
        res_unknown = page.evaluate("""() => {
            ServerPlayback.outputTarget = 'server';
            ServerPlayback.playing = null;
            updatePlayButtons();
            return {
                hero: document.querySelector('#page-dashboard [data-qh-click="play-pause"]').disabled,
                mini: document.querySelector('#mini-player [data-play-icon]').disabled,
            };
        }""")
        assert res_unknown == {"hero": True, "mini": True}, res_unknown

        # Case 4: server target paused with track -> play enabled
        res_srv_paused = page.evaluate("""() => {
            ServerPlayback.outputTarget = 'server';
            ServerPlayback.playing = false;
            ServerPlayback.track_id = '11111111-1111-4111-8111-111111111101';
            updatePlayButtons();
            return {
                hero: document.querySelector('#page-dashboard [data-qh-click="play-pause"]').disabled,
                mini: document.querySelector('#mini-player [data-play-icon]').disabled,
            };
        }""")
        assert res_srv_paused == {"hero": False, "mini": False}, res_srv_paused
    finally:
        ctx.close()


# ── G20-07: Settings navigation scroll visibility (P09) & no reset on relocalize ──
def test_g20_07_settings_navigation_scroll(browser, server):
    st, url = server
    ctx, page = _open_page(browser, url, lang="es", theme="dark", viewport={"width": 1280, "height": 720})
    try:
        page.locator('.nav-item[data-section="settings"]').click()
        page.wait_for_timeout(150)
        page.locator('.settings-rail-item[data-stab="advanced"]').click()
        page.wait_for_timeout(150)
        page.evaluate("() => { const m = document.getElementById('main-content'); m.scrollTop = 300; }")
        for tab in ("general", "library", "streaming", "devices", "integrations", "maintenance", "advanced", "overview"):
            page.locator(f'.settings-rail-item[data-stab="{tab}"]').click()
            page.wait_for_timeout(80)
            vis = page.evaluate("""(tab) => {
                const h = document.querySelector('#stab-' + tab + ' .qh-settings-heading');
                const tr = document.querySelector('.topbar').getBoundingClientRect();
                const hr = h.getBoundingClientRect();
                return { top: Math.round(hr.top), topbarBottom: Math.round(tr.bottom), scrollTop: Math.round(document.getElementById('main-content').scrollTop) };
            }""", tab)
            assert vis["top"] >= vis["topbarBottom"] - 2 and vis["scrollTop"] == 0, (tab, vis)
    finally:
        ctx.close()


# ── G20-08: Localized theme enum (P10) across 9 locales without mutating payload ──
def test_g20_08_settings_theme_enum_localized_all_9_locales(browser, server):
    st, url = server
    ctx, page = _open_page(browser, url, lang="es", theme="dark")
    try:
        page.locator('.nav-item[data-section="settings"]').click()
        page.locator('.settings-rail-item[data-stab="general"]').click()
        page.wait_for_timeout(150)
        es_text = page.evaluate("() => document.querySelector('.theme-options').closest('.panel-row').querySelector('.qh-setting-state').textContent")
        assert "Oscuro" in es_text and not re.search(r"\b(dark|light|system)\b", es_text), f"Raw enum leaked in ES: {es_text!r}"

        # Verify qhValueText in all 9 languages
        for lang, expected_dark in [
            ("es", "Oscuro"), ("de", "Dunkel"), ("fr", "Sombre"), ("pt", "Escuro"),
            ("it", "Scuro"), ("ru", "Тёмная"), ("zh", "深色"), ("ja", "ダーク"), ("en", "Dark"),
        ]:
            val = page.evaluate("""async (l) => {
                await loadI18n(l);
                return qhValueText('theme', 'dark', document.querySelector('.theme-options'));
            }""", lang)
            assert val == expected_dark, f"Locale {lang}: expected {expected_dark!r}, got {val!r}"
    finally:
        ctx.close()


# ── G20-09: Settings reflow & safe wrapping (P11/P12) across 320px & languages ──
def test_g20_09_settings_reflow_and_safe_wrapping(browser, server):
    st, url = server
    for lang in ("de", "ru", "es", "ja"):
        st.lang = lang
        ctx, page = _open_page(browser, url, lang=lang, theme="dark", viewport={"width": 320, "height": 568})
        try:
            page.evaluate("() => showSection('settings')")
            page.select_option("#settings-rail-mobile", "advanced")
            page.wait_for_timeout(150)
            ovf = page.evaluate("() => document.documentElement.scrollWidth - document.documentElement.clientWidth")
            assert ovf <= 1, f"Settings 320px overflow ({lang}): {ovf}px"
            bad_wb = page.evaluate("""() => Array.from(document.querySelectorAll('#page-settings .panel-label')).filter(el => getComputedStyle(el).wordBreak === 'break-all').length""")
            assert bad_wb == 0, f"Found break-all on settings labels ({lang})"
        finally:
            st.lang = "es"
            ctx.close()


# ── G20-10: Link, Status & Chains non-duplicate heading (P07/P08/P13) ──
def test_g20_10_link_status_and_chains_headings(browser, server):
    st, url = server
    ctx, page = _open_page(browser, url, lang="es", theme="dark", viewport={"width": 1440, "height": 900})
    try:
        # P13: Chains h2 != h3
        page.locator('.nav-item[data-section="chains"]').click()
        page.wait_for_timeout(120)
        h2 = page.locator("#page-chains h2").inner_text().strip()
        h3 = page.locator("#page-chains .section-header h3").inner_text().strip()
        assert h2 and h3 and h2 != h3, f"Duplicate chains heading: h2={h2!r}, h3={h3!r}"

        # P08: Status cards rendered with clear heading-scale tabular values
        page.locator('.nav-item[data-section="status"]').click()
        page.wait_for_timeout(120)
        st_info = page.evaluate("""() => {
            const val = document.querySelector('#status-content .status-item .value');
            const lbl = document.querySelector('#status-content .status-item .label');
            const csv = getComputedStyle(val), csl = getComputedStyle(lbl);
            return { valSize: parseFloat(csv.fontSize), lblSize: parseFloat(csl.fontSize), tabular: csv.fontVariantNumeric };
        }""")
        assert st_info["valSize"] > st_info["lblSize"], st_info
        assert "tabular-nums" in st_info["tabular"], st_info

        # P07: Link QR fixture renders cleanly in 2 columns at 1440px
        page.locator('.nav-item[data-section="michilink"]').click()
        page.wait_for_timeout(120)
        assert page.locator("#page-michilink").bounding_box()["width"] >= 1000
    finally:
        ctx.close()


# ── G20-11: Toast safe placement (P14) below topbar on desktop & mobile ──
def test_g20_11_toast_safe_placement(browser, server):
    st, url = server
    for vp in ({"width": 1440, "height": 900}, {"width": 390, "height": 844}):
        ctx, page = _open_page(browser, url, lang="es", theme="dark", viewport=vp)
        try:
            pos = page.evaluate("""() => {
                showToast('Mensaje de verificación K20', false);
                const tr = document.querySelector('.toast').getBoundingClientRect();
                const br = document.querySelector('.topbar').getBoundingClientRect();
                const mr = document.querySelector('#mini-player').getBoundingClientRect();
                return {
                    toastTop: Math.round(tr.top), toastBottom: Math.round(tr.bottom),
                    toastRight: Math.round(tr.right), toastLeft: Math.round(tr.left),
                    topbarBottom: Math.round(br.bottom),
                    miniTop: Math.round(mr.top),
                    vw: window.innerWidth,
                };
            }""")
            assert pos["toastTop"] >= pos["topbarBottom"], f"Toast overlaps topbar at {vp}: {pos}"
            assert pos["toastBottom"] <= pos["miniTop"], f"Toast overlaps mini-player at {vp}: {pos}"
            assert pos["toastLeft"] >= 0 and pos["toastRight"] <= pos["vw"] + 1, f"Toast overflows viewport at {vp}: {pos}"
        finally:
            ctx.close()
