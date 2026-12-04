# Quiet Hi-Fi — CSS ownership and compatibility ledger (K18)

The canonical stylesheet is assembled from nine ordered modules with `python scripts/build_webui_qh_css.py`; never edit `static/styles.css` independently. Module 06 owns the active theme aliases and structural shell. Module 07 owns musical and settings surfaces; 08 owns device/service panels; 09 owns accessibility and presentation utilities. Earlier modules contain foundations and retained compatible behavior, not a competing active theme.

## Rules deliberately retained

| Rule family | Rationale / guard |
|---|---|
| Base reset, `.hidden`, scrollbars, skip link, native controls | Foundational behavior; later shell does not replace these semantics. |
| Shared `--radius-md`, `--success`, `--warning` aliases | Device-card and badge consumers remain. Preserve existing warning hue rather than changing a status palette during equivalence-only cleanup. |
| Base class dimensions, border width/style, display, positioning | Preserve declarations that are not unconditionally replaced in all relevant DOM states. A later border-color declaration is not a substitute for border width/style. |
| Old hero-specific classes and nested layout selectors | Preserve legacy hero/asset compatibility and properties not covered by the active dashboard-specific rules; canonical art and `hero-cat.css` are separate resources. Do not remove pseudo-element or ancestor-specific rules merely because a single visible scene hides them. |
| Media/container queries, collapsed navigation, compact/detail/expanded player | Distinct viewport/workspace/state guards; overlapping breakpoints are not duplicate unconditional declarations. |
| `:hover`, `:active`, `:focus-visible`, disabled, selected, status classes | Distinct interaction states, keyboard navigation and status semantics. |
| Reduced motion/transparency and forced colors | Explicit accessibility preferences; retain focus, icon and status affordances. |
| `-webkit-` mask/backdrop/filter compatibility and standard declarations | Separate CSS properties; keep pairs where still meaningful for supported rendering engines. |
| Custom property fallbacks, safe-area `env()`, legacy variable aliases | Compatibility for browser/platform/embedding differences. Keep where consumed or where broader equivalence is not demonstrated. |

## Closure criteria and future edits

- No empty qualified rules or repeated declaration groups with identical selector text, conditional context, property and priority in `styles.css` after K18 final cleanup (inventory excludes keyframe declarations). This is not a claim that no selectors recur: intentional distinct properties and state/breakpoint overrides remain.
- Unconditional glass effects and superseded palette aliases removed from modules 01/03; shell is solid in module 06. Removed the stale `[style*=...]` selector after the static/dynamic inline presentation migration. No changes to HTML, JS, API or backend in this cleanup.
- `python scripts/test_webui_qh_cascade_browser.py --reference-css /path/to/previous/styles.css` checks before/after geometry and sampled computed properties in real Chromium, including compact/expanded playback, drawers, modals, pointer states, populated Home/PIN and forced colors. The reference is the exact prior delivered stylesheet, not a screenshot or synthetic approximation. Default invocation verifies current structural surfaces and button interaction invariants; reference comparison is optional and logged separately.
- Run `python scripts/run_webui_qh_checks.py --chromium /usr/bin/chromium --jobs 3 --timeout 360 --logs /path/to/logs` after regenerating the bundle. Do not weaken existing gates. For an actual release, run the unchanged full-object Git gate, Rust build/tests and live-server browser E2E, then validate installed assets/cache behavior and visual fidelity across browser engines/platforms. Local Chromium results do not certify ZimaOS, audio hardware, TLS or cross-platform font metrics.
- Preserve upstream contracts and separate WebUI work from Mobile/Link/AirCat interoperability. Any future broad refactor must re-prove equivalence; do not interpret this ledger as authorization to remove remaining compatibility rules wholesale.
