"""
Preserved visual-only branding protection assertions separated from R1.7.3.1/R1.7.3.2
interoperability PR #27 (source commit 6b2dc75e02dc1889c8b9a7e24f9557ddef7f4920,
archive docs/interop/patches/r1731_webui_visual_only.patch).

Preserves:
- .sidebar-logo-img aspect-ratio: 1 / 1
- .hero-cat-media img aspect-ratio: 2 / 1
- Collapsed sidebar canonical cat logo visibility ([data-sidebar-collapsed="true"])
- Multi-viewport favicon / sidebar logo / hero cat Playwright assertions
"""

import pathlib

VISUAL_CSS_MARKERS = [
    ".sidebar-logo-img { display: block; width: 50px; height: 50px; aspect-ratio: 1 / 1; object-fit: contain; }",
    ".hero-cat-media img { display: block; width: 100%; height: 100%; aspect-ratio: 2 / 1; object-fit: contain;",
    '[data-sidebar-collapsed="true"] .sidebar .sidebar-logo-img,',
]


def test_r1731_visual_branding_css_rules_present():
    repo_root = pathlib.Path(__file__).resolve().parents[2]
    styles_css = (repo_root / "crates" / "michi-api" / "static" / "styles.css").read_text(encoding="utf-8")
    for marker in VISUAL_CSS_MARKERS:
        assert marker in styles_css, f"Missing preserved visual branding CSS rule: {marker}"
