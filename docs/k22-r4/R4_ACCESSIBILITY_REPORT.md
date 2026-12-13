# Michi Micro Server — K22-R4 Accessibility Report

## Accessibility Improvements & Verification

1. **ARIA Tablist / Tabpanel Integrity**: Fixed malformed escaped quotes (`id=\"settings-tab-*\"`) in `crates/michi-api/static/index.html` and corrected `.settings-rail-nav[role="tablist"]` keyboard navigation selector in `15-startup-actions.js`. Verified ArrowDown / ArrowUp / Home / End traversal in `U13`.
2. **Keyboard Queue Reordering & Focus**: Queue rows support both explicit 44x44px Move Up / Move Down buttons and `Alt+ArrowUp` / `Alt+ArrowDown` keyboard shortcuts, preserving focus by stable queue entry key across refreshes.
3. **Touch Targets & Reflow**: Every interactive control across desktop, tablet, mobile (390px), narrow mobile (320px), and 200% zoom (640x450) maintains >= 44px hit height and `0px` horizontal overflow (`U13`, `reflow`, `extreme_reflow`, `shell_accessibility`).
4. **Contrast (WCAG AA)**: Verified via `scripts/test_webui_k22_r3_adversarial.py`:
   - Dark theme: text on surface `15.18:1`, muted on surface `8.36:1`, accent on surface `10.34:1`, danger on tinted `6.31:1`.
   - Light theme: text on surface `16.29:1`, muted on surface `6.12:1`, accent on surface `6.73:1`, danger on tinted `6.73:1`.
5. **Forced Colors, Reduced Motion & Zero Emojis**: Verified via `icons_browser`, `modal_browser`, `shell_accessibility`, and `locale_inventory` across all 9 locales.
