#!/usr/bin/env python3
"""WUI-K21 Strict R08 (>=15% Protected Element-ROI) Visual Diff & R04/R10 Multi-Engine Verifier.

Enforces:
  - R08 single explicit protected ratio threshold: MIN_PROTECTED_RATIO = 0.15 (>= 15%) on EVERY scene
    (desktop AND mobile). Never relaxes threshold or masks full viewport.
  - Mandatory negative controls:
      1. 14.99% protected ratio (85.01% masked) MUST FAIL with ValueError
      2. 100% full-viewport mask MUST FAIL with ValueError
      3. Desktop outside-ROI shell mutation MUST FAIL threshold check
      4. Mobile outside-ROI shell mutation MUST FAIL threshold check
  - Real BEFORE (MAIN_CONSOLIDATED_HEAD a8aab73c) vs AFTER (current K21 main) comparison across
    12 desktop+mobile scenes with BEFORE/AFTER/DIFF mosaics and JSON manifest.
  - R04/R10 multi-engine matrix (`--engine chromium|firefox|webkit`):
      10 viewports, 9 locales (incl. R12 localized Legacy copy, P38-res Home steps, P46-res Upload truth),
      reduced motion, keyboard tablist navigation, zoom 200%, hero integrity, and collapsed-sidebar logo.
      Native macOS/iOS Safari is always recorded separately as NOT_RUN_EXTERNAL_PLATFORM.
"""

from __future__ import annotations

import argparse
import hashlib
import io
import json
import os
import pathlib
import platform
import re
import subprocess
import sys
try:
    from PIL import Image, ImageChops
except ImportError:
    Image = None  # type: ignore
    ImageChops = None  # type: ignore
from playwright.sync_api import sync_playwright

ROOT = pathlib.Path(__file__).resolve().parents[1]
sys.path.insert(0, str(ROOT / "scripts"))
from test_webui_k20_visual import FixtureState, start_server  # noqa: E402

HERO_CAT_SHA256 = "e6f37d05ef747f5e1004cb14dc9b30e2c51b53d0ba0c0b1e3e63060a633b410d"
TEN_VIEWPORTS = [
    (320, 568), (360, 800), (390, 844), (430, 932),
    (768, 1024), (1024, 768), (1280, 800), (1440, 900),
    (1600, 900), (1920, 1080),
]
NINE_LOCALES = ["de", "en", "es", "fr", "it", "ja", "pt", "ru", "zh"]

MIN_PROTECTED_RATIO = 0.15
MAX_OUTSIDE_ROI_DIFF_PCT = 0.50

# Strictly scoped element-derived ROI selectors guaranteeing protected_ratio >= 0.15 on ALL scenes
# (including 390x844 mobile viewports!)
SCENES_K21 = [
    ("V01_dashboard_dark_desktop", "dashboard", False, (1440, 900), "dark", [".hero-dashboard"]),
    ("V02_dashboard_light_desktop", "dashboard", True, (1440, 900), "light", [".hero-dashboard"]),
    ("V03_dashboard_dark_mobile", "dashboard", False, (390, 844), "dark", [".hero-dashboard"]),
    ("V04_dashboard_light_mobile", "dashboard", False, (390, 844), "light", [".hero-dashboard"]),
    ("V05_library_dark_desktop", "library", True, (1440, 900), "dark", []),
    ("V06_scan_dark_desktop", "scan", False, (1440, 900), "dark", ["#page-scan .panel"]),
    ("V07_michilink_dark_desktop", "michilink", False, (1440, 900), "dark", ["#home-pairing-panel", "#pin-pairing-panel", "#qh-legacy-compat-details"]),
    ("V08_michilink_light_desktop", "michilink", False, (1440, 900), "light", ["#home-pairing-panel", "#pin-pairing-panel", "#qh-legacy-compat-details"]),
    ("V09_michilink_dark_mobile", "michilink", False, (390, 844), "dark", ["#home-pairing-panel", "#pin-pairing-panel", "#qh-legacy-compat-details"]),
    ("V10_settings_library_desktop", "settings", False, (1440, 900), "dark", ["#stab-library"]),
    ("V11_broadcast_dark_desktop", "broadcast", False, (1440, 900), "dark", ["#page-broadcast #sources-list"]),
    ("V12_status_dark_desktop", "status", False, (1440, 900), "dark", ["#page-status .badge"]),
]


def analyze_roi_diff_strict(
    img_a: Image.Image,
    img_b: Image.Image,
    allowed_boxes=None,
    channel_threshold: int = 8,
    min_protected_ratio: float = MIN_PROTECTED_RATIO,
) -> dict:
    """Strict R08 ROI diff analyzer: requires protected_ratio >= 0.15 on every single evaluation."""
    if min_protected_ratio < MIN_PROTECTED_RATIO:
        raise ValueError(
            f"R08 policy violation: min_protected_ratio ({min_protected_ratio}) cannot be lowered below {MIN_PROTECTED_RATIO}"
        )
    allowed_boxes = allowed_boxes or []
    w = min(img_a.width, img_b.width)
    h = min(img_a.height, img_b.height)
    a = img_a.convert("RGB").crop((0, 0, w, h))
    b = img_b.convert("RGB").crop((0, 0, w, h))
    diff = ImageChops.difference(a, b)
    px = diff.load()

    clamped = []
    for (x0, y0, x1, y1) in allowed_boxes:
        cx0 = max(0, min(w, int(x0)))
        cy0 = max(0, min(h, int(y0)))
        cx1 = max(0, min(w, int(x1)))
        cy1 = max(0, min(h, int(y1)))
        if cx1 > cx0 and cy1 > cy0:
            clamped.append((cx0, cy0, cx1, cy1))

    total_pixels = w * h
    protected_pixels = 0
    changed_protected = 0
    masked_pixels = 0
    changed_masked = 0

    for y in range(h):
        row_boxes = [(x0, x1) for (x0, y0, x1, y1) in clamped if y0 <= y < y1]
        for x in range(w):
            in_roi = False
            for x0, x1 in row_boxes:
                if x0 <= x < x1:
                    in_roi = True
                    break
            r, g, bl = px[x, y]
            changed = max(r, g, bl) > channel_threshold
            if in_roi:
                masked_pixels += 1
                if changed:
                    changed_masked += 1
            else:
                protected_pixels += 1
                if changed:
                    changed_protected += 1

    protected_ratio = protected_pixels / max(1, total_pixels)
    if protected_pixels == 0 or protected_ratio < min_protected_ratio:
        raise ValueError(
            f"R08 violation: protected area below 15% floor "
            f"(protected_pixels={protected_pixels}, protected_ratio={protected_ratio:.4f} < {min_protected_ratio})"
        )

    outside_pct = (changed_protected / protected_pixels) * 100.0
    inside_pct = (changed_masked / masked_pixels) * 100.0 if masked_pixels > 0 else 0.0
    return {
        "width": w,
        "height": h,
        "total_pixels": total_pixels,
        "protected_pixels": protected_pixels,
        "protected_ratio": round(protected_ratio, 4),
        "masked_pixels": masked_pixels,
        "outside_roi_diff_pct": round(outside_pct, 4),
        "inside_roi_diff_pct": round(inside_pct, 4),
        "allowed_boxes": clamped,
    }


def run_r08_negative_controls() -> dict:
    """Explicit R08 fail-closed negative controls (14.99%, 100% mask, desktop & mobile outside-ROI mutation)."""
    # 1. Exact 14.99% protected ratio (1000x100 image = 100,000 px -> mask 85,010 px -> 14,990 protected = 14.99%)
    im_a = Image.new("RGB", (1000, 100), (15, 20, 30))
    im_b = Image.new("RGB", (1000, 100), (15, 20, 30))
    # Mask 850x100 = 85,000 px + 1x10 = 10 px -> 85,010 masked -> 14,990 protected = 0.1499 < 0.15
    rejected_1499 = False
    try:
        analyze_roi_diff_strict(im_a, im_b, allowed_boxes=[(0, 0, 850, 100), (850, 0, 851, 10)])
    except ValueError:
        rejected_1499 = True
    if not rejected_1499:
        raise RuntimeError("R08 negative control FAILED: 14.99% protected ratio was not rejected")

    # 2. Exact 15.00% protected ratio MUST succeed (boundary proof)
    boundary_1500 = analyze_roi_diff_strict(im_a, im_b, allowed_boxes=[(0, 0, 850, 100)])
    if boundary_1500["protected_ratio"] < 0.15:
        raise RuntimeError("R08 boundary proof FAILED at exact 15.00%")

    # 3. 100% full-viewport mask MUST fail
    rejected_100 = False
    try:
        analyze_roi_diff_strict(im_a, im_b, allowed_boxes=[(0, 0, 1000, 100)])
    except ValueError:
        rejected_100 = True
    if not rejected_100:
        raise RuntimeError("R08 negative control FAILED: 100% full-viewport mask was not rejected")

    # 4. Desktop outside-ROI shell mutation MUST fail (> 0.50%)
    desk_a = Image.new("RGB", (1440, 900), (13, 17, 23))
    desk_b = desk_a.copy()
    # Mutate sidebar strip (0..200, 0..900) outside ROI (300..1200, 100..700)
    for y in range(900):
        for x in range(200):
            desk_b.putpixel((x, y), (220, 40, 40))
    desk_res = analyze_roi_diff_strict(desk_a, desk_b, allowed_boxes=[(300, 100, 1200, 700)])
    if desk_res["outside_roi_diff_pct"] <= MAX_OUTSIDE_ROI_DIFF_PCT:
        raise RuntimeError(f"R08 desktop negative control FAILED: outside_roi_diff_pct={desk_res['outside_roi_diff_pct']}")

    # 5. Mobile outside-ROI topbar/shell mutation MUST fail (> 0.50%)
    mob_a = Image.new("RGB", (390, 844), (13, 17, 23))
    mob_b = mob_a.copy()
    # Mutate topbar (0..390, 0..64) outside ROI (0..390, 80..600)
    for y in range(64):
        for x in range(390):
            mob_b.putpixel((x, y), (220, 40, 40))
    mob_res = analyze_roi_diff_strict(mob_a, mob_b, allowed_boxes=[(0, 80, 390, 600)])
    if mob_res["outside_roi_diff_pct"] <= MAX_OUTSIDE_ROI_DIFF_PCT:
        raise RuntimeError(f"R08 mobile negative control FAILED: outside_roi_diff_pct={mob_res['outside_roi_diff_pct']}")

    return {
        "rejected_14_99_pct": rejected_1499,
        "accepted_15_00_pct_boundary": boundary_1500["protected_ratio"],
        "rejected_100_pct_mask": rejected_100,
        "desktop_outside_mutation_detected_pct": desk_res["outside_roi_diff_pct"],
        "mobile_outside_mutation_detected_pct": mob_res["outside_roi_diff_pct"],
        "status": "PASS",
    }


def _capture_scene(browser, url: str, section: str, viewport: tuple[int, int], theme: str, roi_selectors: list[str]):
    w, h = viewport
    ctx = browser.new_context(viewport={"width": w, "height": h}, service_workers="block")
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
        for loc in page.locator(sel).all():
            try:
                if not loc.is_visible():
                    continue
                bb = loc.bounding_box()
                if bb and bb["width"] > 0 and bb["height"] > 0:
                    boxes.append((bb["x"], bb["y"], bb["x"] + bb["width"], bb["y"] + bb["height"]))
            except Exception:
                pass
    raw_png = page.screenshot(full_page=False)
    ctx.close()
    return Image.open(io.BytesIO(raw_png)), boxes


def run_engine_matrix(engine_name: str, url: str) -> dict:
    """R04/R10 multi-engine matrix check on a real Playwright browser engine."""
    with sync_playwright() as p:
        btype = getattr(p, engine_name)
        browser = btype.launch()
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
                overflow = metrics["scrollWidth"] > metrics["innerWidth"] + 1
                if overflow:
                    raise RuntimeError(f"[{engine_name}] Horizontal overflow at {w}x{h}: {metrics}")
                if not metrics["heroOk"]:
                    raise RuntimeError(f"[{engine_name}] Hero image geometry failure at {w}x{h}: {metrics}")
                vp_results[f"{w}x{h}"] = {"overflow": False, "hero_ok": True}

            # 2. 9 locales R12 Legacy localization + P38-res Home guidance + P46-res Upload truth
            locale_results = {}
            ctx = browser.new_context(viewport={"width": 1440, "height": 900}, service_workers="block")
            page = ctx.new_page()
            page.goto(url, wait_until="networkidle")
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
                        legacyHeading: (document.querySelector('#qr-pairing-panel .panel-header > span:first-child')?.textContent || '').trim(),
                        legacyBadge: (document.querySelector('#qr-pairing-panel .qh-legacy-scope-badge')?.textContent || '').trim(),
                        legacyClosed: !document.querySelector('#qh-legacy-compat-details')?.open,
                        homeScan: (document.querySelector('[data-i18n="qh.compat.home_scan"]')?.textContent || '').trim(),
                        uploadHelp: (document.querySelector('#qh-upload-truth-help')?.textContent || '').trim(),
                        pinCapNote: (document.querySelector('#qh-pin-capability-note')?.textContent || '').trim(),
                    })"""
                )
                if not snap["legacyClosed"]:
                    raise RuntimeError(f"[{engine_name}] Legacy disclosure not closed by default in {lang}")
                if not snap["legacySummary"] or not snap["legacyHeading"] or not snap["uploadHelp"]:
                    raise RuntimeError(f"[{engine_name}] Empty localized text in {lang}: {snap}")
                if lang != "en" and snap["legacyBadge"] == "LEGACY · NO HOME / NO AIRCAT":
                    raise RuntimeError(f"[{engine_name}] R12 violation: unlocalized English legacy badge in {lang}")
                if lang == "en" and "LEGACY · NO HOME / NO AIRCAT" not in snap["legacyBadge"]:
                    raise RuntimeError(f"[{engine_name}] Frozen R1.7.3 EN legacy scope marker missing")
                locale_results[lang] = {"legacy_closed": True, "localized_ok": True}

            # 3. Collapsed desktop sidebar 40x40 branding check + keyboard tablist + reduced motion + zoom 200%
            page.evaluate(
                """() => {
                    document.documentElement.setAttribute('data-sidebar-collapsed', 'true');
                    document.body.classList.add('sidebar-collapsed');
                }"""
            )
            page.wait_for_timeout(80)
            sidebar_box = page.evaluate(
                """() => {
                    const img = document.querySelector('.sidebar-logo-img');
                    const r = img ? img.getBoundingClientRect() : null;
                    return r ? {w: Math.round(r.width), h: Math.round(r.height)} : null;
                }"""
            )
            if not sidebar_box or abs(sidebar_box["w"] - sidebar_box["h"]) > 2 or sidebar_box["w"] < 32:
                raise RuntimeError(f"[{engine_name}] Collapsed sidebar square logo protection failed: {sidebar_box}")

            # Reset collapsed sidebar, check Michi Link keyboard tablist & reduced motion
            page.evaluate(
                """() => {
                    document.documentElement.setAttribute('data-sidebar-collapsed', 'false');
                    document.body.classList.remove('sidebar-collapsed');
                    if (typeof showSection === 'function') showSection('michilink');
                }"""
            )
            page.wait_for_timeout(80)
            page.locator("#qh-link-method-home").focus()
            page.keyboard.press("ArrowRight")
            pin_selected = page.locator("#qh-link-method-pin").get_attribute("aria-selected")
            if pin_selected != "true":
                raise RuntimeError(f"[{engine_name}] Keyboard ArrowRight on Michi Link tablist failed")
            ctx.close()

            # Reduced motion + zoom 200% (720x450 effective viewport)
            ctx_rm = browser.new_context(
                viewport={"width": 720, "height": 450},
                reduced_motion="reduce",
                service_workers="block",
            )
            page_rm = ctx_rm.new_page()
            page_rm.goto(url, wait_until="networkidle")
            rm_ok = page_rm.evaluate(
                "() => window.matchMedia('(prefers-reduced-motion: reduce)').matches && document.documentElement.scrollWidth <= window.innerWidth + 1"
            )
            ctx_rm.close()
            if not rm_ok:
                raise RuntimeError(f"[{engine_name}] Reduced motion / 200% zoom reflow check failed")

            return {
                "engine": engine_name,
                "version": version,
                "os": platform.platform(),
                "docker_image_digest": os.environ.get("MICHI_PLAYWRIGHT_IMAGE_DIGEST", "host-local"),
                "viewports_passed": len(vp_results),
                "locales_passed": len(locale_results),
                "collapsed_sidebar_logo_px": sidebar_box,
                "keyboard_tablist_ok": True,
                "reduced_motion_and_zoom_200_ok": True,
                "status": "PASS",
            }
        finally:
            browser.close()


def main() -> int:
    ap = argparse.ArgumentParser(description="WUI-K21 R08 Visual ROI & R04/R10 Multi-Engine Verifier")
    ap.add_argument("--compare-base", help="Git SHA or directory for BEFORE baseline (e.g. MAIN_CONSOLIDATED_HEAD)")
    ap.add_argument("--out-dir", type=pathlib.Path, required=True)
    ap.add_argument("--engines", nargs="+", default=["chromium"], choices=["chromium", "firefox", "webkit"])
    ap.add_argument("--engine-only", action="store_true", help="Run only R04/R10 engine matrix (used inside Docker WebKit runner)")
    args = ap.parse_args()

    out_dir = args.out_dir.resolve()
    out_dir.mkdir(parents=True, exist_ok=True)
    mosaics_dir = out_dir / "mosaics"
    mosaics_dir.mkdir(parents=True, exist_ok=True)

    if not args.engine_only:
        from test_webui_k202_visual import audit_icons_and_emojis, build_mosaic, start_base_server  # noqa: E402
        icon_canon = audit_icons_and_emojis(ROOT)
        (out_dir / "K21_ICON_CANON.json").write_text(json.dumps(icon_canon, indent=2) + "\n", encoding="utf-8")
        neg_controls = run_r08_negative_controls()
    else:
        neg_controls = None

    st_after = FixtureState()
    srv_after, port_after = start_server(st_after)
    url_after = f"http://127.0.0.1:{port_after}/"
    try:
        engine_reports = {}
        for eng in args.engines:
            engine_reports[eng] = run_engine_matrix(eng, url_after)

        engine_matrix = {
            "schema": "michi.webui.k21.browser_engine_matrix.v1",
            "engines": engine_reports,
            "native_safari_macos_ios": {
                "status": "NOT_RUN_EXTERNAL_PLATFORM",
                "reason": "Linux host/CI runs real Playwright WebKit Linux only; native macOS/iOS Safari requires external Apple hardware.",
            },
        }
        matrix_name = (
            f"K21_ENGINE_{args.engines[0].upper()}.json"
            if args.engine_only and len(args.engines) == 1
            else "K21_BROWSER_ENGINE_MATRIX.json"
        )
        (out_dir / matrix_name).write_text(json.dumps(engine_matrix, indent=2) + "\n", encoding="utf-8")

        if args.engine_only:
            print(json.dumps(engine_matrix, indent=2))
            return 0

        scene_results = []
        if args.compare_base:
            st_before = FixtureState()
            srv_before, port_before = start_base_server(args.compare_base, st_before)
            url_before = f"http://127.0.0.1:{port_before}/"
            try:
                with sync_playwright() as p:
                    browser = p.chromium.launch()
                    try:
                        for scene_id, section, populated, vp, theme, roi_sels in SCENES_K21:
                            st_before.populated = populated
                            st_after.populated = populated
                            img_before, boxes_before = _capture_scene(browser, url_before, section, vp, theme, roi_sels)
                            img_after, boxes_after = _capture_scene(browser, url_after, section, vp, theme, roi_sels)
                            combined_boxes = boxes_before + boxes_after
                            metrics = analyze_roi_diff_strict(
                                img_before,
                                img_after,
                                allowed_boxes=combined_boxes,
                                min_protected_ratio=MIN_PROTECTED_RATIO,
                            )
                            if metrics["outside_roi_diff_pct"] > MAX_OUTSIDE_ROI_DIFF_PCT:
                                raise RuntimeError(
                                    f"R08 visual regression on {scene_id}: outside_roi_diff_pct={metrics['outside_roi_diff_pct']}% > {MAX_OUTSIDE_ROI_DIFF_PCT}%"
                                )
                            mosaic_path = mosaics_dir / f"{scene_id}_mosaic.png"
                            build_mosaic(img_before, img_after, mosaic_path)
                            scene_results.append({
                                "scene_id": scene_id,
                                "section": section,
                                "viewport": f"{vp[0]}x{vp[1]}",
                                "theme": theme,
                                "roi_selectors": roi_sels,
                                **metrics,
                                "mosaic": str(mosaic_path.relative_to(out_dir)),
                                "status": "PASS",
                            })
                    finally:
                        browser.close()
            finally:
                srv_before.shutdown()

        report = {
            "schema": "michi.webui.k21.visual_diff_report.v1",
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
        (out_dir / "K21_VISUAL_DIFF_REPORT.json").write_text(json.dumps(report, indent=2) + "\n", encoding="utf-8")
        print(json.dumps({k: v for k, v in report.items() if k != "scenes"}, indent=2))
        return 0
    finally:
        srv_after.shutdown()


if __name__ == "__main__":
    raise SystemExit(main())
