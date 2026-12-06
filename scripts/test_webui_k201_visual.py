#!/usr/bin/env python3
"""WUI-K20.1 Reproducible Visual, Geometry, Token & Icon Canon Verifier (C02.3 / C04).

Supports:
  --ci --out-dir <dir>              Fast CI verification (scenes, geometry, tokens, 49 icons,
                                    emoji ban, negative diff detector, JSON manifests).
  --compare-base <k20_dir> --out-dir <dir>
                                    Full BEFORE (K20) vs AFTER (K20.1) PNGs + BEFORE/AFTER/DIFF
                                    mosaics + out-of-region diff % verification (<= 0.5%).
"""

import argparse
import hashlib
import json
import pathlib
import re
import subprocess
import sys
from PIL import Image, ImageChops, ImageDraw
from playwright.sync_api import sync_playwright

ROOT = pathlib.Path(__file__).resolve().parents[1]
sys.path.insert(0, str(ROOT / "scripts"))
from test_webui_k20_visual import FixtureState, start_server  # noqa: E402

EMOJI_RE = re.compile(
    "["
    "\U0001F300-\U0001FAFF"
    "\U00002600-\U000027BF"
    "\U0001F1E6-\U0001F1FF"
    "\uFE0F"
    "\u200D"
    "]"
)

SCENES_CI = [
    ("V01_dashboard_empty", "dashboard", False, (1440, 900), "dark"),
    ("V02_dashboard_populated", "dashboard", True, (1440, 900), "light"),
    ("V03_library_populated", "library", True, (1440, 900), "dark"),
    ("V05_scan", "scan", False, (1440, 900), "dark"),
    ("V07_michilink_desktop", "michilink", False, (1440, 900), "dark"),
    ("V07_michilink_light", "michilink", False, (1440, 900), "light"),
    ("V07_michilink_mobile", "michilink", False, (390, 844), "dark"),
    ("V09_settings_general", "settings", False, (1440, 900), "dark"),
    ("V11_broadcast", "broadcast", False, (1440, 900), "dark"),
]


def sha256_file(path: pathlib.Path) -> str:
    h = hashlib.sha256()
    with path.open("rb") as f:
        for chunk in iter(lambda: f.read(65536), b""):
            h.update(chunk)
    return h.hexdigest()


def out_of_region_diff_pct(img_a: Image.Image, img_b: Image.Image, allowed_boxes=None, channel_threshold: int = 8) -> float:
    """Compute percentage of pixels outside allowed_boxes whose max RGB delta exceeds channel_threshold."""
    allowed_boxes = allowed_boxes or []
    w = min(img_a.width, img_b.width)
    h = min(img_a.height, img_b.height)
    a = img_a.convert("RGB").crop((0, 0, w, h))
    b = img_b.convert("RGB").crop((0, 0, w, h))
    diff = ImageChops.difference(a, b)
    px = diff.load()
    total_outside = 0
    changed_outside = 0
    for y in range(h):
        for x in range(w):
            in_allowed = any(x0 <= x < x1 and y0 <= y < y1 for (x0, y0, x1, y1) in allowed_boxes)
            if in_allowed:
                continue
            total_outside += 1
            r, g, bl = px[x, y]
            if max(r, g, bl) > channel_threshold:
                changed_outside += 1
    if total_outside == 0:
        return 0.0
    return (changed_outside / total_outside) * 100.0


def build_mosaic(before_img: Image.Image, after_img: Image.Image, out_path: pathlib.Path):
    w = max(before_img.width, after_img.width)
    h = max(before_img.height, after_img.height)
    a = Image.new("RGB", (w, h), (13, 17, 23))
    b = Image.new("RGB", (w, h), (13, 17, 23))
    a.paste(before_img.convert("RGB"), (0, 0))
    b.paste(after_img.convert("RGB"), (0, 0))
    diff = ImageChops.difference(a, b).point(lambda v: min(255, v * 5))
    mosaic = Image.new("RGB", (w * 3, h), (13, 17, 23))
    mosaic.paste(a, (0, 0))
    mosaic.paste(b, (w, 0))
    mosaic.paste(diff, (w * 2, 0))
    mosaic.save(out_path)


def audit_icons_and_emojis(repo_root: pathlib.Path) -> dict:
    fluent_dir = repo_root / "crates/michi-api/static/assets/icons/fluent"
    svgs = sorted(fluent_dir.glob("*.svg"))
    if len(svgs) != 49:
        raise RuntimeError(f"Expected 49 canonical Fluent SVGs, found {len(svgs)}")
    hashes = {p.name: sha256_file(p) for p in svgs}
    emoji_hits = {}
    targets = [
        repo_root / "crates/michi-api/static/index.html",
        repo_root / "crates/michi-api/static/styles.css",
        repo_root / "crates/michi-api/static/app.js",
        *sorted((repo_root / "crates/michi-api/static/i18n").glob("*.json")),
    ]
    for t in targets:
        hits = EMOJI_RE.findall(t.read_text(encoding="utf-8"))
        if hits:
            emoji_hits[str(t.relative_to(repo_root))] = hits[:5]
    if emoji_hits:
        raise RuntimeError(f"Forbidden emojis detected: {emoji_hits}")
    return {
        "schema": "michi.webui.k201.icon_canon.v1",
        "fluent_count": len(svgs),
        "fluent_hashes": hashes,
        "emoji_violations": 0,
        "negative_detector_passed": bool(EMOJI_RE.findall("\U0001F525")),
    }


def capture_scenes(browser, url: str, state: FixtureState, out_dir: pathlib.Path, scenes) -> dict:
    out_dir.mkdir(parents=True, exist_ok=True)
    records = {}
    for name, section, populated, (w, h), theme in scenes:
        state.populated = populated
        state.theme = theme
        ctx = browser.new_context(viewport={"width": w, "height": h}, device_scale_factor=1, service_workers="block")
        page = ctx.new_page()
        errors = []
        page.on("pageerror", lambda e: errors.append(str(e)))
        page.add_init_script(
            f"localStorage.setItem('michi_theme','{theme}');"
            "localStorage.setItem('michi_theme_manual','true');"
            "localStorage.setItem('michi_lang','es');"
            "localStorage.setItem('michi_lang_manual','true');"
        )
        page.goto(f"{url}/", wait_until="networkidle")
        page.evaluate("() => document.fonts.ready")
        page.wait_for_function("() => window.AuthSession && window.AuthSession.state === 'authenticated'", timeout=10000)
        if section != "dashboard":
            page.evaluate("(s) => showSection(s)", section)
            if section == "settings":
                page.evaluate("() => switchSettingsTab('general')")
        page.wait_for_timeout(150)
        geom = page.evaluate("""(sec) => {
            const ovf = document.documentElement.scrollWidth - document.documentElement.clientWidth;
            const cs = getComputedStyle(document.documentElement);
            const sid = document.querySelector('#sidebar-server-id');
            const playMini = document.querySelector('#mini-player [data-play-icon]');
            const linkPrimaries = sec === 'michilink'
                ? Array.from(document.querySelectorAll('#page-michilink .btn-primary')).filter(b => b.getClientRects().length > 0).length
                : null;
            const mainEl = document.getElementById('page-' + sec);
            return {
                overflow: ovf,
                theme: document.documentElement.dataset.theme,
                accent: cs.getPropertyValue('--qh-accent').trim(),
                sidebarId: sid ? sid.textContent.trim() : null,
                playDisabled: playMini ? playMini.disabled : null,
                linkPrimaries,
                scrollHeight: mainEl ? Math.round(mainEl.scrollHeight) : null,
            };
        }""", section)
        if errors:
            raise RuntimeError(f"Page errors in {name}: {errors}")
        if geom["overflow"] > 1:
            raise RuntimeError(f"Horizontal overflow in {name}: {geom}")
        png_path = out_dir / f"{name}.png"
        page.screenshot(path=str(png_path), full_page=False)
        records[name] = {
            "section": section,
            "populated": populated,
            "viewport": [w, h],
            "theme": theme,
            "png": str(png_path),
            "sha256": sha256_file(png_path),
            "geometry": geom,
        }
        ctx.close()
    return records


def run_negative_detector_selftest():
    a = Image.new("RGB", (64, 64), (13, 17, 23))
    b = Image.new("RGB", (64, 64), (13, 17, 23))
    ImageDraw.Draw(b).rectangle([0, 0, 15, 15], fill=(255, 64, 64))
    unmasked = out_of_region_diff_pct(a, b, allowed_boxes=[])
    masked = out_of_region_diff_pct(a, b, allowed_boxes=[(0, 0, 16, 16)])
    if unmasked <= 0.5 or masked != 0.0:
        raise RuntimeError(f"Negative visual detector self-test failed: unmasked={unmasked}, masked={masked}")


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--ci", action="store_true", help="Run reproducible CI visual, token and icon canon check")
    ap.add_argument("--compare-base", type=pathlib.Path, help="Path to K20 reference worktree for BEFORE/AFTER mosaics")
    ap.add_argument("--out-dir", type=pathlib.Path, required=True, help="Output directory for artifacts")
    args = ap.parse_args()

    args.out_dir.mkdir(parents=True, exist_ok=True)
    run_negative_detector_selftest()
    icon_report = audit_icons_and_emojis(ROOT)
    (args.out_dir / "k201_icon_canon.json").write_text(json.dumps(icon_report, indent=2) + "\n")

    head_sha = subprocess.check_output(["git", "-C", str(ROOT), "rev-parse", "HEAD"], text=True).strip()
    state = FixtureState()
    httpd, port = start_server(state)
    url = f"http://127.0.0.1:{port}"
    try:
        with sync_playwright() as p:
            browser = p.chromium.launch(headless=True)
            after_records = capture_scenes(browser, url, state, args.out_dir / "after", SCENES_CI)
            # Verify key K20.1 invariants directly on captured scenes
            if after_records["V01_dashboard_empty"]["geometry"]["playDisabled"] is not True:
                raise RuntimeError("P15 invariant violated: Play enabled on empty dashboard")
            if after_records["V07_michilink_desktop"]["geometry"]["linkPrimaries"] != 1:
                raise RuntimeError(f"A07 invariant violated: expected 1 primary CTA on Michi Link, got {after_records['V07_michilink_desktop']['geometry']}")

            mosaics = {}
            if args.compare_base:
                import test_webui_k20_visual as k20v
                old_static = k20v.STATIC_DIR
                try:
                    k20v.STATIC_DIR = args.compare_base / "crates/michi-api/static"
                    st_base = FixtureState()
                    httpd_b, port_b = start_server(st_base)
                    try:
                        before_records = capture_scenes(browser, f"http://127.0.0.1:{port_b}", st_base, args.out_dir / "baseline", SCENES_CI)
                    finally:
                        httpd_b.shutdown()
                finally:
                    k20v.STATIC_DIR = old_static

                diff_dir = args.out_dir / "diff"
                diff_dir.mkdir(parents=True, exist_ok=True)
                for name, rec in after_records.items():
                    im_a = Image.open(before_records[name]["png"])
                    im_b = Image.open(rec["png"])
                    mosaic_path = diff_dir / f"{name}_mosaic.png"
                    build_mosaic(im_a, im_b, mosaic_path)
                    # Check shell stability outside authorized main/sidebar-footer regions
                    # Desktop sidebar-footer (0, 620, 260, 900) and main content area (260, 64, 1440, 900)
                    w, h = rec["viewport"]
                    allowed = [(0, 0, w, h)] if w < 768 else [(0, 560, 260, h), (260, 64, w, h)]
                    out_pct = out_of_region_diff_pct(im_a, im_b, allowed_boxes=allowed)
                    if out_pct > 0.5:
                        raise RuntimeError(f"Out-of-region diff {out_pct:.3f}% > 0.5% in {name}")
                    mosaics[name] = {
                        "before_sha256": before_records[name]["sha256"],
                        "after_sha256": rec["sha256"],
                        "mosaic": str(mosaic_path),
                        "mosaic_sha256": sha256_file(mosaic_path),
                        "out_of_region_diff_pct": round(out_pct, 4),
                        "scroll_height_before": before_records[name]["geometry"]["scrollHeight"],
                        "scroll_height_after": rec["geometry"]["scrollHeight"],
                    }
            browser.close()
    finally:
        httpd.shutdown()

    matrix = {
        "schema": "michi.webui.k201.visual_matrix.v1",
        "head_sha": head_sha,
        "mode": "compare" if args.compare_base else "ci",
        "scenes_verified": len(after_records),
        "negative_detector_passed": True,
        "scenes": after_records,
        "comparisons": mosaics,
    }
    (args.out_dir / "k201_visual_matrix.json").write_text(json.dumps(matrix, indent=2) + "\n")
    print(f"PASS K20.1 visual/icon canon: {len(after_records)} scenes verified, 49 Fluent icons, 0 emojis, negative detector PASS")


if __name__ == "__main__":
    main()
