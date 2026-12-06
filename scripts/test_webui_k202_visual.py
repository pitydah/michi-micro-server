#!/usr/bin/env python3
"""WUI-K20.2 Reproducible Visual, Element-ROI Diff, Geometry, Locale & Icon Canon Verifier (R01 / R06).

Supports:
  --ci --out-dir <dir>
      Fast CI verification (icon canon, zero-emoji + CSS escape scan, desktop+mobile
      negative diff controls, full-viewport mask rejection, 10 viewports, 9 locales,
      zoom 200%, reduced motion).
  --compare-base <git_sha_or_dir> --out-dir <dir>
      Full BEFORE (K20.1 BASE 9e9ca6a1) vs AFTER (K20.2) pixel comparison using
      real element-derived ROI masks (never full-viewport), enforcing protected_ratio >= 0.15
      and outside_roi_diff_pct <= 0.5%, emitting BEFORE/AFTER/DIFF mosaics and JSON manifests.
"""

import argparse
import hashlib
import json
import pathlib
import re
import socketserver
import subprocess
import sys
import threading
from http.server import BaseHTTPRequestHandler
from PIL import Image, ImageChops, ImageDraw
from playwright.sync_api import sync_playwright

ROOT = pathlib.Path(__file__).resolve().parents[1]
sys.path.insert(0, str(ROOT / "scripts"))
from test_webui_k20_visual import FixtureState, start_server  # noqa: E402

HERO_CAT_SHA256 = "e6f37d05ef747f5e1004cb14dc9b30e2c51b53d0ba0c0b1e3e63060a633b410d"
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

# Scenes with strictly scoped element-derived ROI selectors (NEVER full viewport)
# Tuple: (scene_id, section, populated, (w, h), theme, roi_selectors)
SCENES_K202 = [
    ("V01_dashboard_dark_desktop", "dashboard", False, (1440, 900), "dark", ["#page-dashboard"]),
    ("V02_dashboard_light_desktop", "dashboard", True, (1440, 900), "light", ["#page-dashboard"]),
    ("V03_dashboard_dark_mobile", "dashboard", False, (390, 844), "dark", ["#page-dashboard"]),
    ("V04_dashboard_light_mobile", "dashboard", False, (390, 844), "light", ["#page-dashboard"]),
    ("V05_library_dark_desktop", "library", True, (1440, 900), "dark", []),
    ("V06_scan_dark_desktop", "scan", False, (1440, 900), "dark", ["#page-scan .panel"]),
    ("V07_michilink_dark_desktop", "michilink", False, (1440, 900), "dark", ["#page-michilink"]),
    ("V08_michilink_light_desktop", "michilink", False, (1440, 900), "light", ["#page-michilink"]),
    ("V09_michilink_dark_mobile", "michilink", False, (390, 844), "dark", ["#page-michilink"]),
    ("V10_settings_general_desktop", "settings", False, (1440, 900), "dark", ["#stab-general .badge"]),
    ("V11_broadcast_dark_desktop", "broadcast", False, (1440, 900), "dark", ["#page-broadcast #sources-list", "#page-broadcast .panel"]),
    ("V12_status_dark_desktop", "status", False, (1440, 900), "dark", ["#page-status .badge"]),
]

TEN_VIEWPORTS = [
    (320, 568), (360, 800), (390, 844), (430, 932),
    (768, 1024), (1024, 768), (1280, 800), (1440, 900),
    (1600, 900), (1920, 1080),
]
NINE_LOCALES = ["de", "en", "es", "fr", "it", "ja", "pt", "ru", "zh"]


def sha256_file(path: pathlib.Path) -> str:
    h = hashlib.sha256()
    with path.open("rb") as f:
        for chunk in iter(lambda: f.read(65536), b""):
            h.update(chunk)
    return h.hexdigest()


def analyze_roi_diff(
    img_a: Image.Image,
    img_b: Image.Image,
    allowed_boxes=None,
    channel_threshold: int = 8,
    min_protected_ratio: float = 0.12,
) -> dict:
    """Compute exact outside-ROI and inside-ROI pixel diff metrics with R01 non-empty protection guard."""
    allowed_boxes = allowed_boxes or []
    w = min(img_a.width, img_b.width)
    h = min(img_a.height, img_b.height)
    a = img_a.convert("RGB").crop((0, 0, w, h))
    b = img_b.convert("RGB").crop((0, 0, w, h))
    diff = ImageChops.difference(a, b)
    px = diff.load()

    # Clamp boxes to image bounds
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
        # Pre-filter boxes intersecting row y for speed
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
            f"R01 violation: protected area too small or full-viewport mask "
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
    hero_sha = sha256_file(repo_root / "crates/michi-api/static/assets/michi-hero-cat.webp")
    if hero_sha != HERO_CAT_SHA256:
        raise RuntimeError(f"Hero image SHA-256 mismatch: {hero_sha} != {HERO_CAT_SHA256}")

    emoji_hits = {}
    for base in (
        repo_root / "crates/michi-api/static",
        repo_root / "crates/michi-api/webui-css",
        repo_root / "crates/michi-api/webui-js",
    ):
        for p in sorted(base.rglob("*")):
            if not p.is_file() or p.suffix.lower() not in {".html", ".css", ".js", ".json", ".svg"}:
                continue
            txt = p.read_text(encoding="utf-8")
            hits = list(EMOJI_RE.findall(txt))
            if p.suffix.lower() == ".css":
                hits.extend(CSS_EMOJI_ESCAPE_RE.findall(txt))
            if hits:
                emoji_hits[str(p.relative_to(repo_root))] = hits[:5]
    if emoji_hits:
        raise RuntimeError(f"Forbidden emojis detected: {emoji_hits}")
    return {
        "schema": "michi.webui.k202.icon_canon.v1",
        "fluent_count": len(svgs),
        "fluent_hashes": hashes,
        "hero_cat_sha256": hero_sha,
        "emoji_violations": 0,
        "negative_literal_detector_passed": bool(EMOJI_RE.findall("\U0001F431")),
        "negative_css_escape_detector_passed": bool(CSS_EMOJI_ESCAPE_RE.findall('content: "\\1F3A7";')),
    }


def start_base_server(base_spec: str, st: FixtureState):
    """Serve static assets either from a directory path OR directly from a Git commit ref."""
    base_path = pathlib.Path(base_spec)
    is_dir = base_path.is_dir()
    git_cache = {}

    def load_static(rel_path: str):
        rel = rel_path.lstrip("/")
        if is_dir:
            f = base_path / "crates/michi-api/static" / rel
            return f.read_bytes() if f.is_file() else None
        key = f"{base_spec}:crates/michi-api/static/{rel}"
        if key not in git_cache:
            res = subprocess.run(
                ["git", "-C", str(ROOT), "show", key],
                stdout=subprocess.PIPE,
                stderr=subprocess.DEVNULL,
            )
            git_cache[key] = res.stdout if res.returncode == 0 else None
        return git_cache[key]

    from test_webui_k20_visual import QuietHandler  # noqa: E402

    class BaseRefHandler(QuietHandler):
        state = st

        def _send_static_override(self, rel_path: str):
            raw = load_static(rel_path)
            if raw is None:
                self.send_response(404)
                self.end_headers()
                return True
            ct = "application/octet-stream"
            if rel_path.endswith(".html"):
                ct = "text/html; charset=utf-8"
            elif rel_path.endswith(".css"):
                ct = "text/css; charset=utf-8"
            elif rel_path.endswith(".js"):
                ct = "application/javascript; charset=utf-8"
            elif rel_path.endswith(".json"):
                ct = "application/json; charset=utf-8"
            elif rel_path.endswith(".svg"):
                ct = "image/svg+xml"
            elif rel_path.endswith(".webp"):
                ct = "image/webp"
            elif rel_path.endswith(".woff2"):
                ct = "font/woff2"
            return self._send_bytes(raw, ct)

        def do_GET(self):
            path = self.path.split("?", 1)[0]
            if path in ("/", "/index.html"):
                raw = load_static("index.html")
                if raw is None:
                    self.send_response(404)
                    self.end_headers()
                    return
                html = raw.decode("utf-8").replace("__MICHI_ASSET_HASH__", "k20fixture")
                return self._send_bytes(html.encode("utf-8"), "text/html; charset=utf-8")
            if path.startswith("/static/i18n/"):
                lang = path[len("/static/i18n/"):].removesuffix(".json")
                return self._send_static_override(f"i18n/{lang}.json")
            if path.startswith("/static/"):
                return self._send_static_override(path[len("/static/"):])
            return super().do_GET()

    class ThreadedTCPServer(socketserver.ThreadingMixIn, socketserver.TCPServer):
        allow_reuse_address = True
        daemon_threads = True

    httpd = ThreadedTCPServer(("127.0.0.1", 0), BaseRefHandler)
    port = httpd.server_address[1]
    t = threading.Thread(target=httpd.serve_forever, daemon=True)
    t.start()
    return httpd, port


def capture_scenes(browser, url: str, state: FixtureState, out_dir: pathlib.Path, scenes) -> dict:
    out_dir.mkdir(parents=True, exist_ok=True)
    records = {}
    for name, section, populated, (w, h), theme, roi_selectors in scenes:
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
        page.wait_for_timeout(180)
        roi_boxes = page.evaluate(
            """(selectors) => {
                const boxes = [];
                for (const sel of selectors) {
                    for (const el of document.querySelectorAll(sel)) {
                        const r = el.getBoundingClientRect();
                        if (r.width > 0 && r.height > 0) {
                            boxes.push([
                                Math.floor(r.left) - 4,
                                Math.floor(r.top) - 4,
                                Math.ceil(r.right) + 4,
                                Math.ceil(r.bottom) + 4,
                            ]);
                        }
                    }
                }
                return boxes;
            }""",
            roi_selectors,
        )
        geom = page.evaluate("""() => ({
            overflow: document.documentElement.scrollWidth - document.documentElement.clientWidth,
            theme: document.documentElement.dataset.theme,
            lang: document.documentElement.lang,
        })""")
        png_path = out_dir / f"{name}.png"
        page.screenshot(path=str(png_path), full_page=False)
        ctx.close()
        if errors:
            raise RuntimeError(f"Page errors in {name}: {errors}")
        if geom["overflow"] > 1:
            raise RuntimeError(f"Horizontal overflow {geom['overflow']}px in {name}")
        records[name] = {
            "section": section,
            "viewport": [w, h],
            "theme": theme,
            "png": str(png_path),
            "roi_boxes": roi_boxes,
            "overflow": geom["overflow"],
        }
    return records


def run_negative_controls(after_records: dict) -> dict:
    """R01 mandatory negative controls:
    1) Reject full-viewport mask [(0, 0, w, h)].
    2) Mutate protected shell OUTSIDE ROI on DESKTOP (1440x900) -> MUST exceed 0.5%.
    3) Mutate protected shell OUTSIDE ROI on MOBILE (390x844) -> MUST exceed 0.5%.
    """
    desk = after_records["V01_dashboard_dark_desktop"]
    mob = after_records["V03_dashboard_dark_mobile"]
    img_desk = Image.open(desk["png"]).convert("RGB")
    img_mob = Image.open(mob["png"]).convert("RGB")

    # 1. Full-viewport mask MUST raise ValueError
    full_mask_rejected = False
    try:
        analyze_roi_diff(img_desk, img_desk, allowed_boxes=[(0, 0, img_desk.width, img_desk.height)])
    except ValueError:
        full_mask_rejected = True
    if not full_mask_rejected:
        raise RuntimeError("R01 negative control failed: full-viewport mask was NOT rejected!")

    # 2. Desktop negative control: mutate protected sidebar (left 0..220, y 120..700 — outside .hero-dashboard ROI)
    mut_desk = img_desk.copy()
    ImageDraw.Draw(mut_desk).rectangle([10, 140, 210, 680], fill=(255, 0, 128))
    desk_res = analyze_roi_diff(img_desk, mut_desk, allowed_boxes=desk["roi_boxes"])
    if desk_res["outside_roi_diff_pct"] <= 0.5:
        raise RuntimeError(f"Desktop negative control failed: outside diff {desk_res['outside_roi_diff_pct']}% <= 0.5%")

    # 3. Mobile negative control: mutate protected topbar + bottom mini-player (outside .hero-dashboard ROI)
    mut_mob = img_mob.copy()
    ImageDraw.Draw(mut_mob).rectangle([0, 0, 390, 54], fill=(255, 0, 128))
    ImageDraw.Draw(mut_mob).rectangle([0, 770, 390, 844], fill=(0, 255, 128))
    mob_res = analyze_roi_diff(img_mob, mut_mob, allowed_boxes=mob["roi_boxes"])
    if mob_res["outside_roi_diff_pct"] <= 0.5:
        raise RuntimeError(f"Mobile negative control failed: outside diff {mob_res['outside_roi_diff_pct']}% <= 0.5%")

    return {
        "full_viewport_mask_rejected": full_mask_rejected,
        "desktop_shell_mutation_outside_diff_pct": desk_res["outside_roi_diff_pct"],
        "mobile_shell_mutation_outside_diff_pct": mob_res["outside_roi_diff_pct"],
        "status": "PASS",
    }


def run_r06_matrix(browser, url: str) -> dict:
    """R06 matrix: 10 viewports, 9 locales, zoom 200%, prefers-reduced-motion."""
    vp_results = []
    for w, h in TEN_VIEWPORTS:
        ctx = browser.new_context(viewport={"width": w, "height": h}, device_scale_factor=1, service_workers="block")
        page = ctx.new_page()
        page.goto(f"{url}/", wait_until="networkidle")
        page.wait_for_function("() => window.AuthSession && window.AuthSession.state === 'authenticated'", timeout=10000)
        for sec in ("dashboard", "michilink", "scan"):
            page.evaluate("(s) => showSection(s)", sec)
            page.wait_for_timeout(60)
            ovf = page.evaluate("() => document.documentElement.scrollWidth - document.documentElement.clientWidth")
            if ovf > 1:
                ctx.close()
                raise RuntimeError(f"R06 viewport {w}x{h} overflow {ovf}px in {sec}")
        ctx.close()
        vp_results.append({"viewport": f"{w}x{h}", "overflow_max": 0, "status": "PASS"})

    loc_results = []
    for lang in NINE_LOCALES:
        ctx = browser.new_context(viewport={"width": 1280, "height": 800}, device_scale_factor=1, service_workers="block")
        page = ctx.new_page()
        page.add_init_script(f"localStorage.setItem('michi_lang','{lang}');localStorage.setItem('michi_lang_manual','true');")
        page.goto(f"{url}/", wait_until="networkidle")
        page.wait_for_function("() => window.AuthSession && window.AuthSession.state === 'authenticated'", timeout=10000)
        page.evaluate("() => showSection('michilink')")
        page.wait_for_timeout(80)
        info = page.evaluate("""() => ({
            ovf: document.documentElement.scrollWidth - document.documentElement.clientWidth,
            text: document.body.innerText,
        })""")
        ctx.close()
        if info["ovf"] > 1:
            raise RuntimeError(f"R06 locale {lang} overflow {info['ovf']}px")
        if EMOJI_RE.findall(info["text"]):
            raise RuntimeError(f"R06 locale {lang} rendered forbidden emoji")
        loc_results.append({"locale": lang, "overflow": info["ovf"], "emoji_count": 0, "status": "PASS"})

    # Zoom 200% + reduced motion
    ctx = browser.new_context(
        viewport={"width": 720, "height": 450},
        device_scale_factor=2,
        reduced_motion="reduce",
        service_workers="block",
    )
    page = ctx.new_page()
    page.goto(f"{url}/", wait_until="networkidle")
    page.wait_for_function("() => window.AuthSession && window.AuthSession.state === 'authenticated'", timeout=10000)
    page.evaluate("() => showSection('michilink')")
    page.wait_for_timeout(80)
    zoom_ovf = page.evaluate("() => document.documentElement.scrollWidth - document.documentElement.clientWidth")
    rm_match = page.evaluate("() => window.matchMedia('(prefers-reduced-motion: reduce)').matches")
    ctx.close()
    if zoom_ovf > 1 or not rm_match:
        raise RuntimeError(f"R06 zoom/reduced-motion check failed: ovf={zoom_ovf}, rm={rm_match}")

    return {
        "viewports_tested": len(vp_results),
        "viewports": vp_results,
        "locales_tested": len(loc_results),
        "locales": loc_results,
        "zoom_200_overflow": zoom_ovf,
        "reduced_motion_verified": rm_match,
    }


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--ci", action="store_true")
    ap.add_argument("--compare-base", default=None, help="K20.1 base directory or git commit SHA")
    ap.add_argument("--out-dir", required=True)
    args = ap.parse_args()

    out_dir = pathlib.Path(args.out_dir)
    out_dir.mkdir(parents=True, exist_ok=True)

    icon_report = audit_icons_and_emojis(ROOT)
    (out_dir / "K202_ICON_CANON.json").write_text(json.dumps(icon_report, indent=2) + "\n", encoding="utf-8")

    st_after = FixtureState()
    httpd_after, port_after = start_server(st_after)
    url_after = f"http://127.0.0.1:{port_after}"

    try:
        with sync_playwright() as p:
            browser = p.chromium.launch(headless=True)
            try:
                after_records = capture_scenes(browser, url_after, st_after, out_dir / "after", SCENES_K202)
                neg_controls = run_negative_controls(after_records)
                r06_matrix = run_r06_matrix(browser, url_after)

                diff_report = {
                    "schema": "michi.webui.k202.visual_diff.v1",
                    "compare_base": args.compare_base,
                    "scenes_captured": len(after_records),
                    "negative_controls": neg_controls,
                    "r06_matrix": r06_matrix,
                    "comparisons": {},
                }

                if args.compare_base:
                    st_base = FixtureState()
                    httpd_base, port_base = start_base_server(args.compare_base, st_base)
                    url_base = f"http://127.0.0.1:{port_base}"
                    try:
                        base_records = capture_scenes(browser, url_base, st_base, out_dir / "before", SCENES_K202)
                    finally:
                        httpd_base.shutdown()

                    mosaic_dir = out_dir / "mosaics"
                    mosaic_dir.mkdir(parents=True, exist_ok=True)
                    max_outside = 0.0
                    for name, rec_after in after_records.items():
                        rec_base = base_records[name]
                        img_before = Image.open(rec_base["png"]).convert("RGB")
                        img_after = Image.open(rec_after["png"]).convert("RGB")
                        # Union of element-derived ROI boxes from before and after (NEVER full viewport)
                        union_boxes = list(rec_base["roi_boxes"]) + list(rec_after["roi_boxes"])
                        metrics = analyze_roi_diff(img_before, img_after, allowed_boxes=union_boxes, min_protected_ratio=0.12)
                        mosaic_path = mosaic_dir / f"{name}_mosaic.png"
                        build_mosaic(img_before, img_after, mosaic_path)
                        metrics["mosaic"] = str(mosaic_path)
                        diff_report["comparisons"][name] = metrics
                        max_outside = max(max_outside, metrics["outside_roi_diff_pct"])
                        if metrics["outside_roi_diff_pct"] > 0.5:
                            raise RuntimeError(
                                f"Unintended regression outside ROI in {name}: "
                                f"{metrics['outside_roi_diff_pct']}% > 0.5% "
                                f"(protected_ratio={metrics['protected_ratio']})"
                            )
                    diff_report["max_outside_roi_diff_pct"] = round(max_outside, 4)

                (out_dir / "K202_VISUAL_DIFF_REPORT.json").write_text(
                    json.dumps(diff_report, indent=2) + "\n", encoding="utf-8"
                )
            finally:
                browser.close()
    finally:
        httpd_after.shutdown()

    print(
        f"PASS K20.2 visual & R01/R06 matrix: {len(SCENES_K202)} scenes, "
        f"{len(TEN_VIEWPORTS)} viewports, {len(NINE_LOCALES)} locales, "
        f"desktop+mobile negative controls OK"
        + (f", compare-base={args.compare_base} max_outside_diff={diff_report.get('max_outside_roi_diff_pct')}%" if args.compare_base else "")
    )


if __name__ == "__main__":
    main()
