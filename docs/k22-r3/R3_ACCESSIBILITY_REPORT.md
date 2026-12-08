# K22-R3 WebUI Accessibility Report (R3-D02..D04, R3-T128)

## 1. Effective Alpha-Composited WCAG 2.2 AA Contrast

Measured programmatically in `scripts/test_webui_k22_r3_adversarial.py` (`target/release-evidence/k22-r3/webui_adversarial_report.json`) by compositing real computed RGBA foreground and background tokens across dark and light themes (minimum WCAG AA threshold for normal text: `4.5:1`):

| Token Pair | Dark Theme Ratio | Light Theme Ratio | WCAG AA (>= 4.5:1) |
|---|---:|---:|---|
| `text_on_surface` | `15.18:1` | `16.29:1` | `PASS` |
| `muted_on_surface` | `8.36:1` | `6.12:1` | `PASS` |
| `muted_on_raised` | `7.25:1` | `5.19:1` | `PASS` |
| `accent_on_surface` | `10.34:1` | `6.73:1` | `PASS` |
| `on_accent_on_accent` | `10.25:1` | `6.73:1` | `PASS` |
| `success_on_tinted` | `7.15:1` | `6.64:1` | `PASS` |
| `warning_on_tinted` | `7.17:1` | `6.99:1` | `PASS` |
| `danger_on_tinted` | `6.31:1` | `6.73:1` | `PASS` |

Minimum measured contrast across all audited pairs: **`6.31:1` (dark)** and **`5.19:1` (light)**.

## 2. Semantic Structure, Keyboard Focus, Modals, and Reflow

Verified across Chromium and Firefox (`target/release-evidence/k22-r3/webui_checks.log` and `K22_BROWSER_ENGINE_MATRIX.json`):

- **Untyped `<button>` elements**: `0`.
- **Auth gate form semantics**: `<form>` element verified (`authIsForm: true`).
- **Tabpanel bindings**: `8` valid `role="tabpanel"` regions; zero invalid QR `img[src]`.
- **Modal hit-test & stacking order**: modal overlay `z-index: 1400` above drawer `z-index: 1200`, pointer hit-testing confirms top modal receives direct click (`hitSelfOrChild: true`).
- **Shell Accessibility (`test_webui_qh_shell_accessibility.py`)**: **20/20 scenes PASS** across `390px` and `1440px`, dark and light themes (stable gate, gate transition, focus restoration on access revoke, drawer focus isolation, backdrop close, nested modal focus trap, drawer resize).
- **Modal Browser Suite (`test_webui_qh_modal_browser.py`)**: **8/8 scenes PASS** across `320x720`, `390x844`, `768x1024`, `1440x900` dark and light.
- **Reflow and Zoom Distinction (`R3-T128`)**:
  - `320px` CSS viewport reflow (WCAG 1.4.10): `0 px` horizontal overflow verified in Chromium and Firefox.
  - Real browser 200% zoom (`real_zoom_200_and_reduced_motion_ok: true`) and `prefers-reduced-motion: reduce`: verified separately from 320px reflow in both Chromium and Firefox.
- **Locale Inventory**: `861` i18n keys x `9` locales (`en`, `es`, `fr`, `de`, `pt`, `it`, `ja`, `ko`, `zh`), `312` static HTML keys, zero nested translated leaves, `0` emoji violations.
