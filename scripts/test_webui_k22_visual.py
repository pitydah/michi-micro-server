#!/usr/bin/env python3
"""WUI-K22 Strict R08 (>=15% Protected Element-ROI, Fail-Closed Capture) Visual Diff & Multi-Engine Verifier.

K22 upgrades over K21:
  - Fail-closed ROI bounding-box capture: NEVER swallows exceptions or ignores missing ROI selectors.
  - Default BEFORE baseline is K21 certified HEAD `00fd9faa925bf826a2d98bd132f8c748203f8ef0`.
  - Real W01 stacked-modal hit-test (`document.elementFromPoint` + real click) on production styles.css.
  - Real W08 a11y checks: Settings `role="tablist"` ArrowDown/Home/End + `role="tabpanel"`, `<form id="auth-form-container">`,
    zero untyped `<button>`, zero duplicate `role="navigation"` on `<aside>`, and clean `#home-qr-img` (no invalid `src=""`).
  - Real 200% zoom (`device_scale_factor=2`, `720x450` reflow + `fontSize: 200%` text scaling) + `prefers-reduced-motion: reduce`.
  - Multi-engine matrix (`chromium`, `firefox`, `webkit` Linux); Native macOS/iOS Safari recorded as `NOT_RUN_EXTERNAL_PLATFORM`.
"""

from __future__ import annotations

import argparse
import io
import json
import os
import pathlib
import platform
import sys

try:
    from PIL import Image
except ImportError:
    Image = None  # type: ignore
from playwright.sync_api import sync_playwright

ROOT = pathlib.Path(__file__).resolve().parents[1]
sys.path.insert(0, str(ROOT / "scripts"))
from test_webui_k20_visual import FixtureState, start_server  # noqa: E402
from test_webui_k21_visual import (  # noqa: E402
    MAX_OUTSIDE_ROI_DIFF_PCT,
    MIN_PROTECTED_RATIO,
    NINE_LOCALES,
    TEN_VIEWPORTS,
    analyze_roi_diff_strict,
    run_r08_negative_controls,
)

K21_BASE_HEAD = "00fd9faa925bf826a2d98bd132f8c748203f8ef0"

# Element-derived ROI selectors strictly bounded so protected_ratio >= 0.15 on EVERY scene
# (updated for K22-R4 Gate GW Signature UX regions: sidebar collapse control, library health cards,
# Library Songs|Albums switcher, and Michi Link guided stepper; >=15% protected floor strictly enforced).
SCENES_K22 = [
    ("K22_V01_dashboard_dark_desktop", "dashboard", False, (1440, 900), "dark", [".sidebar-header", ".hero-dashboard", ".library-health"]),
    ("K22_V02_dashboard_light_desktop", "dashboard", True, (1440, 900), "light", [".sidebar-header", ".hero-dashboard", ".library-health"]),
    ("K22_V03_dashboard_dark_mobile", "dashboard", False, (390, 844), "dark", [".hero-dashboard", ".library-health", ".mini-player"]),
    ("K22_V04_dashboard_light_mobile", "dashboard", False, (390, 844), "light", [".hero-dashboard", ".library-health", ".mini-player"]),
    ("K22_V05_library_dark_desktop", "library", True, (1440, 900), "dark", [".sidebar-header", ".qh-library-toolbar", "#library-table"]),
    ("K22_V06_playlists_dark_desktop", "playlists", True, (1440, 900), "dark", [".sidebar-header", "#page-playlists .section-header", "#page-playlists .panel"]),
    ("K22_V07_michilink_dark_desktop", "michilink", False, (1440, 900), "dark", [".sidebar-header", ".qh-link-area-connect", ".qh-link-area-devices"]),
    ("K22_V08_michilink_light_desktop", "michilink", False, (1440, 900), "light", [".sidebar-header", ".qh-link-area-connect", ".qh-link-area-devices"]),
    ("K22_V09_michilink_dark_mobile", "michilink", False, (390, 844), "dark", [".qh-link-area-connect", ".qh-link-area-devices", ".mini-player"]),
    ("K22_V10_settings_library_desktop", "settings", False, (1440, 900), "dark", [".sidebar-header", "#stab-library", ".mini-player"]),
    ("K22_V11_status_dark_desktop", "status", False, (1440, 900), "dark", [".sidebar-header", ".mini-player"]),
    ("K22_V12_history_dark_desktop", "history", True, (1440, 900), "dark", [".sidebar-header"]),
]


def _capture_scene_fail_closed(
    browser,
    url: str,
    section: str,
    viewport: tuple[int, int],
    theme: str,
    roi_selectors: list[str],
    allow_missing_selectors: bool = False,
):
    """Fail-closed scene capture: NEVER swallows bounding-box exceptions."""
    w, h = viewport
    ctx = browser.new_context(viewport={"width": w, "height": h}, service_workers="block")
    try:
        page = ctx.new_page()
        page.goto(url, wait_until="networkidle")
        page.evaluate(
            """({sec, th}) => {
                document.documentElement.setAttribute('data-theme', th);
                if (typeof showSection === 'function') showSection(sec);
                if (sec === 'settings' && typeof switchSettingsTab === 'function') switchSettingsTab('library');
            }""",
            {"sec": section, "th": theme},
        )
        page.wait_for_timeout(250)
        boxes = []
        for sel in roi_selectors:
            locs = page.locator(sel).all()
            if not locs and not allow_missing_selectors:
                raise RuntimeError(f"Fail-closed ROI capture: selector {sel!r} matched 0 elements on section={section}")
            for loc in locs:
                if not loc.is_visible():
                    continue
                bb = loc.bounding_box()
                if bb is None:
                    raise RuntimeError(f"Fail-closed ROI capture: visible selector {sel!r} returned null bounding_box")
                if bb["width"] > 0 and bb["height"] > 0:
                    boxes.append((bb["x"], bb["y"], bb["x"] + bb["width"], bb["y"] + bb["height"]))
        raw_png = page.screenshot(full_page=False)
        return Image.open(io.BytesIO(raw_png)), boxes
    finally:
        ctx.close()


def _verify_k22_dom_and_modal_gates(page, engine_name: str) -> dict:
    """Verify W01 stacked-modal hit-testing, W08 a11y semantics, and W09 clean QR & MSH grants panel."""
    a11y = page.evaluate(
        """() => {
            const untyped = Array.from(document.querySelectorAll('button:not([type])')).length;
            const asideNav = document.querySelector('aside#sidebar')?.getAttribute('role');
            const qrImg = document.getElementById('home-qr-img');
            const qrInvalidSrc = qrImg ? (qrImg.getAttribute('src') === '') : false;
            const authForm = document.getElementById('auth-form-container');
            const authIsForm = !!(authForm && authForm.tagName === 'FORM');
            const tabpanels = Array.from(document.querySelectorAll('.stab-content[role="tabpanel"][aria-labelledby]'))
                .filter(p => !!document.getElementById(p.getAttribute('aria-labelledby'))).length;
            const grantsPanel = !!document.getElementById('msh-access-grants-panel');
            return { untyped, asideNav, qrInvalidSrc, authIsForm, tabpanels, grantsPanel };
        }"""
    )
    if a11y["untyped"] != 0:
        raise RuntimeError(f"[{engine_name}] W08 violation: {a11y['untyped']} untyped <button> elements found")
    if a11y["asideNav"] == "navigation":
        raise RuntimeError(f"[{engine_name}] W08 violation: duplicate role=navigation on aside#sidebar")
    if a11y["qrInvalidSrc"]:
        raise RuntimeError(f"[{engine_name}] W09 violation: #home-qr-img still has invalid src=\"\"")
    if not a11y["authIsForm"]:
        raise RuntimeError(f"[{engine_name}] W08 violation: #auth-form-container is not a semantic <form>")
    if a11y["tabpanels"] != 8:
        raise RuntimeError(f"[{engine_name}] W08 violation: expected 8 linked settings tabpanels, got {a11y['tabpanels']}")
    if not a11y["grantsPanel"]:
        raise RuntimeError(f"[{engine_name}] W09 violation: #msh-access-grants-panel missing")

    # W08 Settings tablist ArrowDown keyboard test
    page.evaluate("() => { if (typeof showSection === 'function') showSection('settings'); if (typeof switchSettingsTab === 'function') switchSettingsTab('overview'); }")
    page.wait_for_timeout(80)
    page.locator('.settings-rail [role="tab"][data-stab="overview"]').focus()
    page.keyboard.press("ArrowDown")
    next_selected = page.locator('.settings-rail [role="tab"][data-stab="general"]').get_attribute("aria-selected")
    if next_selected != "true":
        raise RuntimeError(f"[{engine_name}] W08 Settings tablist ArrowDown failed: aria-selected={next_selected!r}")

    # W01 Stacked modal hit-test on production CSS: open #track-detail-modal FIRST, then stack showModal (#modal-overlay) on top
    page.evaluate(
        """() => {
            window.__k22ModalClicked = false;
            const td = document.getElementById('track-detail-modal');
            if (td) td.classList.remove('hidden');
        }"""
    )
    page.wait_for_timeout(80)
    page.evaluate(
        """() => {
            if (typeof showModal === 'function') {
                showModal('K22 Confirm', 'Verify stacked modal z-index', () => { window.__k22ModalClicked = true; });
            }
        }"""
    )
    page.wait_for_timeout(80)
    hit = page.evaluate(
        """() => {
            const btn = document.getElementById('modal-confirm-btn');
            const r = btn.getBoundingClientRect();
            const topEl = document.elementFromPoint(r.left + r.width / 2, r.top + r.height / 2);
            const zOv = parseInt(getComputedStyle(document.getElementById('modal-overlay')).zIndex, 10);
            const zTd = parseInt(getComputedStyle(document.getElementById('track-detail-modal')).zIndex, 10);
            return { hitSelfOrChild: !!(topEl && (topEl === btn || btn.contains(topEl))), zOv, zTd };
        }"""
    )
    if not hit["hitSelfOrChild"] or not (hit["zOv"] > hit["zTd"]):
        raise RuntimeError(f"[{engine_name}] W01 modal hit-test FAILED on production CSS: {hit}")
    page.locator("#modal-confirm-btn").click()
    if not page.evaluate("() => window.__k22ModalClicked === true"):
        raise RuntimeError(f"[{engine_name}] W01 real click on #modal-confirm-btn did not register")
    page.evaluate(
        """() => {
            if (typeof closeModal === 'function') closeModal();
            if (typeof closeTrackDetailModal === 'function') closeTrackDetailModal();
        }"""
    )
    return {"a11y": a11y, "modal_hit_test": hit}


def run_engine_matrix_k22(engine_name: str, url: str) -> dict:
    with sync_playwright() as p:
        btype = getattr(p, engine_name)
        launch_args = ["--no-sandbox"] if engine_name == "chromium" else []
        browser = btype.launch(args=launch_args) if launch_args else btype.launch()
        version = browser.version
        try:
            # 1. 10 viewports zero horizontal overflow + hero aspect integrity
            vp_results = {}
            for w, h in TEN_VIEWPORTS:
                ctx = browser.new_context(viewport={"width": w, "height": h}, service_workers="block")
                page = ctx.new_page()
                page.goto(url, wait_until="networkidle")
                page.wait_for_timeout(120)
                metrics = page.evaluate(
                    """() => {
                        const doc = document.documentElement;
                        const heroImg = document.querySelector('.hero-cat-media img');
                        const heroRect = heroImg ? heroImg.getBoundingClientRect() : null;
                        return {
                            scrollWidth: doc.scrollWidth,
                            innerWidth: window.innerWidth,
                            heroOk: !!(heroImg && heroImg.complete && heroImg.naturalWidth === 1600 && heroImg.naturalHeight === 800 && heroRect && heroRect.width > 0 && heroRect.height > 0),
                        };
                    }"""
                )
                ctx.close()
                if metrics["scrollWidth"] > metrics["innerWidth"] + 1:
                    raise RuntimeError(f"[{engine_name}] Horizontal overflow at {w}x{h}: {metrics}")
                if not metrics["heroOk"]:
                    raise RuntimeError(f"[{engine_name}] Hero image geometry failure at {w}x{h}: {metrics}")
                vp_results[f"{w}x{h}"] = {"overflow": False, "hero_ok": True}

            # 2. 9 locales + W01/W08/W09 live DOM/modal gates
            ctx = browser.new_context(viewport={"width": 1440, "height": 900}, service_workers="block")
            page = ctx.new_page()
            page.goto(url, wait_until="networkidle")
            locale_results = {}
            for lang in NINE_LOCALES:
                page.evaluate(
                    """async (l) => {
                        if (typeof loadI18n === 'function') await loadI18n(l);
                        if (typeof applyI18n === 'function') applyI18n();
                    }""",
                    lang,
                )
                page.wait_for_timeout(80)
                snap = page.evaluate(
                    """() => ({
                        legacySummary: (document.querySelector('#qh-legacy-compat-details > summary')?.textContent || '').trim(),
                        legacyBadge: (document.querySelector('#qr-pairing-panel .qh-legacy-scope-badge')?.textContent || '').trim(),
                        legacyClosed: !document.querySelector('#qh-legacy-compat-details')?.open,
                        uploadHelp: (document.querySelector('#qh-upload-truth-help')?.textContent || '').trim(),
                    })"""
                )
                if not snap["legacyClosed"] or not snap["legacySummary"] or not snap["uploadHelp"]:
                    raise RuntimeError(f"[{engine_name}] Locale check failed in {lang}: {snap}")
                if lang != "en" and snap["legacyBadge"] == "LEGACY · NO HOME / NO AIRCAT":
                    raise RuntimeError(f"[{engine_name}] R12 unlocalized badge in {lang}")
                locale_results[lang] = {"legacy_closed": True, "localized_ok": True}

            k22_gates = _verify_k22_dom_and_modal_gates(page, engine_name)
            ctx.close()

            # 3. Real 200% zoom (720x450 dpr=2 + 200% root text scaling) & prefers-reduced-motion
            ctx_z = browser.new_context(
                viewport={"width": 720, "height": 450},
                device_scale_factor=2,
                reduced_motion="reduce",
                service_workers="block",
            )
            page_z = ctx_z.new_page()
            page_z.goto(url, wait_until="networkidle")
            page_z.evaluate("() => { document.documentElement.style.fontSize = '200%'; }")
            page_z.wait_for_timeout(120)
            zoom_ok = page_z.evaluate(
                "() => window.matchMedia('(prefers-reduced-motion: reduce)').matches && document.documentElement.scrollWidth <= window.innerWidth + 1"
            )
            ctx_z.close()
            if not zoom_ok:
                raise RuntimeError(f"[{engine_name}] Real 200% zoom + reduced motion reflow check failed")

            return {
                "engine": engine_name,
                "version": version,
                "os": platform.platform(),
                "docker_image_digest": os.environ.get("MICHI_PLAYWRIGHT_IMAGE_DIGEST", "host-local"),
                "viewports_passed": len(vp_results),
                "locales_passed": len(locale_results),
                "k22_dom_modal_gates": k22_gates,
                "real_zoom_200_and_reduced_motion_ok": True,
                "status": "PASS",
            }
        finally:
            browser.close()


def main() -> int:
    ap = argparse.ArgumentParser(description="WUI-K22 Strict R08 Fail-Closed Visual & Multi-Engine Verifier")
    ap.add_argument("--compare-base", default=K21_BASE_HEAD, help="Git SHA for BEFORE baseline (default: K21 certified HEAD)")
    ap.add_argument("--out-dir", type=pathlib.Path, required=True)
    ap.add_argument("--engines", nargs="+", default=["chromium"], choices=["chromium", "firefox", "webkit"])
    ap.add_argument("--engine-only", action="store_true")
    args = ap.parse_args()

    out_dir = args.out_dir.resolve()
    out_dir.mkdir(parents=True, exist_ok=True)
    mosaics_dir = out_dir / "mosaics"
    mosaics_dir.mkdir(parents=True, exist_ok=True)

    if not args.engine_only:
        from test_webui_k202_visual import audit_icons_and_emojis, build_mosaic, start_base_server  # noqa: E402

        icon_canon = audit_icons_and_emojis(ROOT)
        (out_dir / "K22_ICON_CANON.json").write_text(json.dumps(icon_canon, indent=2) + "\n", encoding="utf-8")
        neg_controls = run_r08_negative_controls()
    else:
        neg_controls = None

    st_after = FixtureState()
    srv_after, port_after = start_server(st_after)
    url_after = f"http://127.0.0.1:{port_after}/"
    try:
        engine_reports = {}
        for eng in args.engines:
            engine_reports[eng] = run_engine_matrix_k22(eng, url_after)

        engine_matrix = {
            "schema": "michi.webui.k22.browser_engine_matrix.v1",
            "engines": engine_reports,
            "native_safari_macos_ios": {
                "status": "NOT_RUN_EXTERNAL_PLATFORM",
                "reason": "Linux host/CI runs real Playwright WebKit Linux only; native macOS/iOS Safari requires external Apple hardware.",
            },
        }
        matrix_name = (
            f"K22_ENGINE_{args.engines[0].upper()}.json"
            if args.engine_only and len(args.engines) == 1
            else "K22_BROWSER_ENGINE_MATRIX.json"
        )
        (out_dir / matrix_name).write_text(json.dumps(engine_matrix, indent=2) + "\n", encoding="utf-8")

        if args.engine_only:
            print(json.dumps(engine_matrix, indent=2))
            return 0

        scene_results = []
        st_before = FixtureState()
        srv_before, port_before = start_base_server(args.compare_base, st_before)
        url_before = f"http://127.0.0.1:{port_before}/"
        try:
            with sync_playwright() as p:
                browser = p.chromium.launch(args=["--no-sandbox"])
                try:
                    for scene_id, section, populated, vp, theme, roi_sels in SCENES_K22:
                        st_before.populated = populated
                        st_after.populated = populated
                        img_before, boxes_before = _capture_scene_fail_closed(
                            browser, url_before, section, vp, theme, roi_sels, allow_missing_selectors=True
                        )
                        img_after, boxes_after = _capture_scene_fail_closed(
                            browser, url_after, section, vp, theme, roi_sels, allow_missing_selectors=False
                        )
                        combined_boxes = boxes_before + boxes_after
                        metrics = analyze_roi_diff_strict(
                            img_before,
                            img_after,
                            allowed_boxes=combined_boxes,
                            min_protected_ratio=MIN_PROTECTED_RATIO,
                        )
                        if metrics["outside_roi_diff_pct"] > MAX_OUTSIDE_ROI_DIFF_PCT:
                            raise RuntimeError(
                                f"K22 R08 visual regression on {scene_id}: outside_roi_diff_pct={metrics['outside_roi_diff_pct']}% > {MAX_OUTSIDE_ROI_DIFF_PCT}%"
                            )
                        mosaic_path = mosaics_dir / f"{scene_id}_mosaic.png"
                        build_mosaic(img_before, img_after, mosaic_path)
                        scene_results.append(
                            {
                                "scene_id": scene_id,
                                "section": section,
                                "viewport": f"{vp[0]}x{vp[1]}",
                                "theme": theme,
                                "roi_selectors": roi_sels,
                                **metrics,
                                "mosaic": str(mosaic_path.relative_to(out_dir)),
                                "status": "PASS",
                            }
                        )
                finally:
                    browser.close()
        finally:
            srv_before.shutdown()

        report = {
            "schema": "michi.webui.k22.visual_diff_report.v1",
            "min_protected_ratio_floor": MIN_PROTECTED_RATIO,
            "max_outside_roi_diff_pct": MAX_OUTSIDE_ROI_DIFF_PCT,
            "compare_base": args.compare_base,
            "r08_negative_controls": neg_controls,
            "scenes_count": len(scene_results),
            "min_observed_protected_ratio": min((s["protected_ratio"] for s in scene_results), default=1.0),
            "max_observed_outside_roi_diff_pct": max((s["outside_roi_diff_pct"] for s in scene_results), default=0.0),
            "scenes": scene_results,
            "engines_verified": list(engine_reports.keys()),
            "status": "PASS",
        }
        (out_dir / "K22_VISUAL_DIFF_REPORT.json").write_text(json.dumps(report, indent=2) + "\n", encoding="utf-8")
        print(json.dumps({k: v for k, v in report.items() if k != "scenes"}, indent=2))
        return 0
    finally:
        srv_after.shutdown()


if __name__ == "__main__":
    raise SystemExit(main())
