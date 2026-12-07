"""Semantic branding protection assertions reconciled from
origin/style/r1731-webui-branding-protection (4bcdd6ab1afb2f8d64ad9ef8189713415d0afbaa).

Preserves the active, non-superseded branding invariants on canonical main:
- .sidebar-logo-img maintains square aspect-ratio (1 / 1) and object-fit: contain
- Collapsed desktop sidebar ([data-sidebar-collapsed="true"]) keeps .brand-mark visible at 40x40
  while hiding .sidebar-brand text so the canonical Michi mark never clips or disappears
- Hero cat artwork (michi-hero-cat.webp) remains byte-for-byte identical to the canonical SHA-256
  and preserves the superior K20.2 full-bleed cover composition (NOT the obsolete rectangular 2:1 contain).
"""

import hashlib
import pathlib

HERO_CAT_SHA256 = "e6f37d05ef747f5e1004cb14dc9b30e2c51b53d0ba0c0b1e3e63060a633b410d"


def test_r1731_semantic_sidebar_branding_protection_preserved():
    repo_root = pathlib.Path(__file__).resolve().parents[2]
    styles_css = (repo_root / "crates" / "michi-api" / "static" / "styles.css").read_text(encoding="utf-8")
    foundation_css = (repo_root / "crates" / "michi-api" / "webui-css" / "01-foundation.css").read_text(encoding="utf-8")
    hero_css = (repo_root / "crates" / "michi-api" / "static" / "hero-cat.css").read_text(encoding="utf-8")

    # Square sidebar logo invariant transferred from 4bcdd6ab
    assert "aspect-ratio: 1 / 1" in foundation_css, "Missing square aspect-ratio on .sidebar-logo-img in 01-foundation.css"
    assert "aspect-ratio: 1 / 1" in styles_css, "Missing compiled square aspect-ratio on .sidebar-logo-img in styles.css"
    assert "object-fit: contain" in foundation_css or "object-fit:contain" in styles_css

    # Collapsed sidebar desktop 40x40 brand-mark protection
    assert '[data-sidebar-collapsed="true"] .sidebar .brand-mark' in styles_css
    assert "width:40px; height:40px" in styles_css or "width: 40px; height: 40px" in styles_css
    assert '[data-sidebar-collapsed="true"] .sidebar-brand' in styles_css

    # K20.2 full-bleed hero-cat canon preserved (must NOT revert to obsolete 2:1 contain box)
    assert "aspect-ratio: 2 / 1" not in styles_css
    assert ".hero-cat-media img" in styles_css and ("object-fit: cover" in styles_css or "object-fit:cover" in styles_css)
    assert "content: none" in hero_css

    # Original hero photography untouched byte-for-byte
    hero_bytes = (repo_root / "crates" / "michi-api" / "static" / "assets" / "michi-hero-cat.webp").read_bytes()
    assert hashlib.sha256(hero_bytes).hexdigest() == HERO_CAT_SHA256
