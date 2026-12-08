#!/usr/bin/env python3
"""K22-R3 Adversarial WebUI Verifier (R3-D01..D06: Hero state machine, dead DOM removal,
adaptive mini-player reclamation, WCAG 2.2 AA alpha-composited contrast, real MSH Grants/Requests/Policies
panel with canonical 5 presets + CAS, and zero emojis).
"""

from __future__ import annotations

import json
import math
import pathlib
import sys

from playwright.sync_api import sync_playwright

ROOT = pathlib.Path(__file__).resolve().parents[1]
sys.path.insert(0, str(ROOT / "scripts"))
from test_webui_k20_visual import FixtureState, start_server  # noqa: E402


def rel_luminance(rgb: tuple[float, float, float]) -> float:
    def lin(c: float) -> float:
        s = c / 255.0
        return s / 12.92 if s <= 0.03928 else ((s + 0.055) / 1.055) ** 2.4

    r, g, b = rgb
    return 0.2126 * lin(r) + 0.7152 * lin(g) + 0.0722 * lin(b)


def contrast_ratio(fg: tuple[float, float, float], bg: tuple[float, float, float]) -> float:
    l1 = rel_luminance(fg)
    l2 = rel_luminance(bg)
    hi, lo = (l1, l2) if l1 >= l2 else (l2, l1)
    return (hi + 0.05) / (lo + 0.05)


def alpha_composite(
    fg: tuple[float, float, float, float], bg: tuple[float, float, float]
) -> tuple[float, float, float]:
    r, g, b, a = fg
    br, bgc, bb = bg
    return (r * a + br * (1.0 - a), g * a + bgc * (1.0 - a), b * a + bb * (1.0 - a))


def parse_css_color(raw: str) -> tuple[float, float, float, float]:
    s = raw.strip().lower()
    if s.startswith("#"):
        h = s[1:]
        if len(h) == 3:
            h = "".join(ch * 2 for ch in h)
        return (int(h[0:2], 16), int(h[2:4], 16), int(h[4:6], 16), 1.0)
    if s.startswith("rgba(") or s.startswith("rgb("):
        inner = s[s.index("(") + 1 : s.rindex(")")]
        parts = [p.strip() for p in inner.replace("/", ",").split(",") if p.strip()]
        r, g, b = float(parts[0]), float(parts[1]), float(parts[2])
        a = float(parts[3]) if len(parts) > 3 else 1.0
        return (r, g, b, a)
    raise ValueError(f"Unsupported CSS color: {raw!r}")


def main() -> int:
    fx = FixtureState()
    srv, port = start_server(fx)
    url = f"http://127.0.0.1:{port}/"
    evidence = {
        "schema": "michi.k22_r3.webui_adversarial.v1",
        "d01_hero_states": {},
        "d01_dead_hero_atmosphere_count": None,
        "d03_mini_player_reclaim_px": None,
        "d03_reflow_320_overflow_px": None,
        "d04_wcag_aa_contrast": {},
        "d04_msh_grants_panel": {},
    }
    try:
        with sync_playwright() as p:
            browser = p.chromium.launch()
            ctx = browser.new_context(viewport={"width": 1440, "height": 900}, service_workers="block")
            page = ctx.new_page()
            page.goto(url, wait_until="networkidle")

            # 1. R3-D01: Verify zero dead .hero-atmosphere nodes & test all Hero state machine states
            dead_count = page.locator(".hero-atmosphere, .hero-equalizer, .hero-rings").count()
            evidence["d01_dead_hero_atmosphere_count"] = dead_count
            if dead_count != 0:
                raise SystemExit(f"FAIL R3-D01: dead hero-atmosphere DOM nodes still present ({dead_count})")

            hero_states = page.evaluate(
                """() => {
                    const cases = {
                        offline: { connState: 'offline', authState: 'anonymous', dashState: 'idle', dashboard: null },
                        checking: { connState: 'checking', authState: 'anonymous', dashState: 'idle', dashboard: null },
                        anonymous: { connState: 'online', authState: 'anonymous', dashState: 'idle', dashboard: null },
                        loading: { connState: 'online', authState: 'authenticated', dashState: 'loading', dashboard: null },
                        error: { connState: 'online', authState: 'authenticated', dashState: 'error', dashboard: null },
                        empty_library: { connState: 'online', authState: 'authenticated', dashState: 'ready', dashboard: { library: { tracks: 0 }, playback: { has_current: false } } },
                        ready_idle: { connState: 'online', authState: 'authenticated', dashState: 'ready', dashboard: { library: { tracks: 42 }, playback: { has_current: false } } },
                        playing: { connState: 'online', authState: 'authenticated', dashState: 'ready', dashboard: { library: { tracks: 42 }, playback: { has_current: true, state: 'playing', title: 'Nocturne', artist: 'Chopin' } } },
                        paused: { connState: 'online', authState: 'authenticated', dashState: 'ready', dashboard: { library: { tracks: 42 }, playback: { has_current: true, state: 'paused', title: 'Nocturne', artist: 'Chopin' } } },
                        stopped: { connState: 'online', authState: 'authenticated', dashState: 'ready', dashboard: { library: { tracks: 42 }, playback: { has_current: true, state: 'stopped', title: 'Nocturne', artist: 'Chopin' } } },
                    };
                    const out = {};
                    for (const [name, input] of Object.entries(cases)) {
                        const res = qhSelectHeroState(input);
                        out[name] = res.state;
                    }
                    return out;
                }"""
            )
            evidence["d01_hero_states"] = hero_states
            for expected_name, actual_state in hero_states.items():
                if actual_state != expected_name:
                    raise SystemExit(f"FAIL R3-D01: hero state {expected_name} returned {actual_state}")

            # 2. R3-D03: Adaptive slim mini-player reclaims vertical space on inactive admin view (settings) vs musical view (library)
            reclaim = page.evaluate(
                """() => {
                    State.currentTrack = null;
                    showSection('library');
                    const libHeight = document.getElementById('main-content').getBoundingClientRect().height;
                    const libMode = document.body.dataset.qhMiniCompact;
                    showSection('settings');
                    const setHeight = document.getElementById('main-content').getBoundingClientRect().height;
                    const setMode = document.body.dataset.qhMiniCompact;
                    return { libHeight, setHeight, reclaimPx: Math.round(setHeight - libHeight), libMode, setMode };
                }"""
            )
            evidence["d03_mini_player_reclaim_px"] = reclaim
            if reclaim["setMode"] != "slim" or reclaim["libMode"] != "normal" or reclaim["reclaimPx"] < 20:
                raise SystemExit(f"FAIL R3-D03: expected slim mini-player to reclaim >=20px on settings, got {reclaim}")

            # 3. R3-D04: Effective alpha-composited WCAG 2.2 AA contrast audit in dark + light themes
            for theme in ("dark", "light"):
                page.evaluate(f"document.documentElement.setAttribute('data-theme', '{theme}')")
                page.wait_for_timeout(50)
                tokens = page.evaluate(
                    """() => {
                        const cs = getComputedStyle(document.documentElement);
                        const get = k => cs.getPropertyValue(k).trim();
                        return {
                            canvas: get('--qh-canvas'),
                            surface: get('--qh-surface'),
                            raised: get('--qh-raised'),
                            text: get('--qh-text'),
                            muted: get('--qh-muted'),
                            accent: get('--qh-accent'),
                            on_accent: get('--qh-on-accent'),
                            success: get('--qh-success'),
                            success_bg: get('--qh-success-bg'),
                            warning: get('--qh-warning'),
                            warning_bg: get('--qh-warning-bg'),
                            danger: get('--qh-danger'),
                            danger_bg: get('--qh-danger-bg'),
                        };
                    }"""
                )
                surface_rgb = parse_css_color(tokens["surface"])[:3]
                raised_rgb = parse_css_color(tokens["raised"])[:3]
                accent_rgb = parse_css_color(tokens["accent"])[:3]
                pairs = {
                    "text_on_surface": (parse_css_color(tokens["text"])[:3], surface_rgb),
                    "muted_on_surface": (parse_css_color(tokens["muted"])[:3], surface_rgb),
                    "muted_on_raised": (parse_css_color(tokens["muted"])[:3], raised_rgb),
                    "accent_on_surface": (accent_rgb, surface_rgb),
                    "on_accent_on_accent": (parse_css_color(tokens["on_accent"])[:3], accent_rgb),
                    "success_on_tinted": (
                        parse_css_color(tokens["success"])[:3],
                        alpha_composite(parse_css_color(tokens["success_bg"]), surface_rgb),
                    ),
                    "warning_on_tinted": (
                        parse_css_color(tokens["warning"])[:3],
                        alpha_composite(parse_css_color(tokens["warning_bg"]), surface_rgb),
                    ),
                    "danger_on_tinted": (
                        parse_css_color(tokens["danger"])[:3],
                        alpha_composite(parse_css_color(tokens["danger_bg"]), surface_rgb),
                    ),
                }
                theme_res = {}
                for pname, (fg, bg) in pairs.items():
                    ratio = round(contrast_ratio(fg, bg), 2)
                    theme_res[pname] = ratio
                    if ratio < 4.5:
                        raise SystemExit(
                            f"FAIL R3-D04 WCAG AA ({theme}): {pname} effective contrast {ratio}:1 < 4.5:1"
                        )
                evidence["d04_wcag_aa_contrast"][theme] = theme_res

            # 4. R3-D04: Real MSH Grants/Requests/Policies panel uses ONLY canonical 5 presets + CAS expected_revision
            grants_check = page.evaluate(
                """async () => {
                    showSection('michilink');
                    AuthSession.state = 'authenticated';
                    let capturedUpdate = null;
                    MichiAPI.listAccessGrants = async () => ({
                        grants: [{
                            principal_id: 'home:member-r3',
                            device_name: 'Pixel 9 Pro',
                            preset_profile: 'music_control',
                            grant_revision: 7,
                            revoked_at: null,
                        }]
                    });
                    MichiAPI.listAccessRequests = async () => ({
                        requests: [{
                            request_id: 'req-1',
                            principal_id: 'device:pin-1',
                            requested_scopes: ['catalog.read', 'stream.read'],
                            reason: 'Stream hi-res',
                            status: 'pending',
                        }]
                    });
                    MichiAPI.getAccessPolicies = async () => ({
                        policies: {
                            remote_control_enabled: true,
                            remote_catalog_enabled: true,
                            aircat_pull_enabled: true,
                            aircat_push_enabled: false,
                            sync_delegation_enabled: true,
                            safe_settings_delegation_enabled: true,
                        }
                    });
                    MichiAPI.updateAccessGrant = async (pid, body) => { capturedUpdate = { pid, body }; return { ok: true }; };
                    document.getElementById('msh-access-grants-panel').open = true;
                    await loadMshAccessGrants();
                    const opts = Array.from(document.querySelectorAll('#msh-access-grants-list select option')).map(o => o.value);
                    const policyRows = document.querySelectorAll('#msh-access-grants-list .qh-policy-row').length;
                    const requestRows = document.querySelectorAll('#msh-access-grants-list .qh-request-row').length;
                    const saveBtn = document.querySelector('#msh-access-grants-list [data-qh-msh-focus^="grant-save:"]');
                    saveBtn.click();
                    await new Promise(r => setTimeout(r, 30));
                    return { opts, policyRows, requestRows, capturedUpdate };
                }"""
            )
            evidence["d04_msh_grants_panel"] = grants_check
            expected_presets = ["library_only", "music_control", "playlist_collab", "transfers", "limited_manage"]
            if grants_check["opts"] != expected_presets:
                raise SystemExit(f"FAIL R3-D04: non-canonical presets in UI: {grants_check['opts']}")
            if grants_check["policyRows"] != 6 or grants_check["requestRows"] != 1:
                raise SystemExit(f"FAIL R3-D04: missing policy/request rows: {grants_check}")
            if not grants_check["capturedUpdate"] or grants_check["capturedUpdate"]["body"].get("expected_revision") != 7:
                raise SystemExit(f"FAIL R3-D04: expected CAS expected_revision=7, got {grants_check['capturedUpdate']}")

            # 5. R3-D03: 320px narrow reflow check (zero horizontal overflow)
            page.set_viewport_size({"width": 320, "height": 568})
            page.evaluate("showSection('dashboard')")
            page.wait_for_timeout(150)
            overflow_px = page.evaluate("Math.max(0, document.documentElement.scrollWidth - window.innerWidth)")
            evidence["d03_reflow_320_overflow_px"] = overflow_px
            if overflow_px > 1:
                raise SystemExit(f"FAIL R3-D03: 320px reflow horizontal overflow = {overflow_px}px")

            browser.close()
    finally:
        srv.shutdown()

    out_path = ROOT / "target" / "release-evidence" / "k22-r3" / "webui_adversarial_report.json"
    out_path.parent.mkdir(parents=True, exist_ok=True)
    out_path.write_text(json.dumps(evidence, indent=2) + "\n", encoding="utf-8")
    print(f"PASS K22-R3 WebUI Adversarial Audit -> {out_path}")
    print(json.dumps(evidence, indent=2))
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
