#!/usr/bin/env python3
"""Production-faithful browser test for QH modal coordination, z-index layering, and hit-testing.

W01 + C02 (GA-01A): Loads the COMPLETE production `crates/michi-api/static/styles.css`
(never a fake CSS fixture) and verifies both computed z-index layering and real pointer
hit-testing (`document.elementFromPoint` + real click dispatch) when modals stack.
"""
import argparse
import os
import pathlib
import sys
from playwright.sync_api import sync_playwright

BASE = pathlib.Path(__file__).resolve().parents[1] / "crates/michi-api/static"


def launch_browser(p, engine: str):
    if engine == "chromium":
        exe = os.environ.get("CHROMIUM")
        if exe and pathlib.Path(exe).exists():
            return p.chromium.launch(executable_path=exe, args=["--no-sandbox"])
        if pathlib.Path("/usr/bin/chromium").exists():
            return p.chromium.launch(
                executable_path="/usr/bin/chromium", args=["--no-sandbox"]
            )
        return p.chromium.launch(args=["--no-sandbox"])
    if engine == "firefox":
        return p.firefox.launch()
    if engine == "webkit":
        return p.webkit.launch()
    raise ValueError(f"Unsupported engine: {engine}")


def run_suite(engine: str) -> int:
    source = (BASE / "app.js").read_text(encoding="utf-8")
    manager = source[
        source.index("// QH modal coordinator:") : source.index(
            "document.addEventListener('DOMContentLoaded',qhModalInit);"
        )
        + len("document.addEventListener('DOMContentLoaded',qhModalInit);")
    ]
    static_actions = source[source.index("// K18: static UI actions,") :]
    html = (BASE / "index.html").read_text(encoding="utf-8")
    start = html.index('<div class="modal-overlay hidden" id="modal-overlay"')
    end = html.index('<script src="/static/app.js', start)
    dialogs = html[start:end]
    # W01/GA-01A: Use the COMPLETE production styles.css — NEVER substitute fake z-index CSS.
    prod_css = (BASE / "styles.css").read_text(encoding="utf-8")

    setup = r"""const $=s=>document.querySelector(s);let qhOutputBusy=false, played=0, searched=0, confirmClicks=0;
function close(id){document.getElementById(id)?.classList.add('hidden');}
function closeModal(){close('modal-overlay');}
function closeAuthModal(){close('auth-overlay');}
function closeTrackDetailModal(){close('track-detail-modal');}
function closeReceiverDiagnosticsModal(){close('receiver-diagnostics-modal');}
function closeOutputSelectorModal(){document.getElementById('output-selector-modal')?.remove();}
function open(id){document.getElementById(id).classList.remove('hidden');}
document.addEventListener('keydown',e=>{if(e.key===' ')played++;if(e.ctrlKey&&e.key==='k')searched++;});
"""

    with sync_playwright() as p:
        browser = launch_browser(p, engine)
        count = 0
        for w, h in [(320, 720), (390, 844), (768, 1024), (1440, 900)]:
            for theme in ["light", "dark"]:
                page = browser.new_page(viewport={"width": w, "height": h})
                errors = []
                page.on("pageerror", lambda e: errors.append(str(e)))
                page.set_content(
                    f'<html data-theme="{theme}"><head><style>{prod_css}</style></head>'
                    f'<body><main id="outside"><button id="trigger" type="button">Open</button>'
                    f'<input id="bg"></main><div id="permanent" inert>Already inert</div>'
                    f"{dialogs}</body></html>"
                )
                page.add_script_tag(content=setup + manager + "\nqhModalInit();\n" + static_actions)

                # 1. Auth dialog focus, inert background, keyboard isolation & trap
                page.locator("#trigger").focus()
                page.evaluate("open('auth-overlay')")
                page.wait_for_function("document.activeElement.id==='auth-username'")
                assert page.locator("#outside").evaluate("(e)=>e.inert")
                assert (
                    page.locator("#auth-username").evaluate("(e)=>e.labels[0].textContent")
                    == "Username"
                )
                page.locator("#auth-password").focus()
                page.keyboard.type("pass word")
                assert page.locator("#auth-password").input_value() == "pass word"
                assert page.evaluate("played") == 0
                page.keyboard.press("Control+k")
                assert page.evaluate("searched") == 0
                page.locator("#auth-submit-btn").focus()
                page.keyboard.press("Tab")
                assert page.evaluate("document.activeElement.id==='auth-tab-login'")
                page.keyboard.press("Shift+Tab")
                assert page.evaluate("document.activeElement.id==='auth-submit-btn'")
                page.keyboard.press("Escape")
                page.wait_for_function("document.activeElement.id==='trigger'")
                assert not page.locator("#outside").evaluate("(e)=>e.inert")
                assert page.locator("#permanent").evaluate("(e)=>e.inert")

                # 2. W01 P0 STACKED MODAL PRODUCTION Z-INDEX + REAL HIT-TESTING!
                # Open later-in-DOM #receiver-diagnostics-modal first, then earlier-in-DOM #modal-overlay on top.
                page.evaluate(
                    "open('receiver-diagnostics-modal');"
                    "document.querySelector('#rd-modal-body').innerHTML="
                    "'<button id=\"nested\" type=\"button\">Confirm removal</button>"
                    "<details><summary id=\"sum\">Details</summary><p>Content</p></details>'"
                )
                page.locator("#sum").focus()
                page.keyboard.press("Space")
                assert (
                    page.evaluate("document.querySelector('#sum').parentElement.open")
                    and page.evaluate("played") == 0
                )
                page.locator("#nested").focus()
                page.evaluate(
                    "document.querySelector('#modal-title').textContent='Confirm';"
                    "document.querySelector('#modal-message').textContent='Stacked confirm dialog';"
                    "const okBtn=document.querySelector('#modal-confirm-btn');"
                    "okBtn.onclick=()=>{confirmClicks++;closeModal();};"
                    "open('modal-overlay');"
                )
                page.wait_for_function(
                    "document.querySelector('#modal-overlay').dataset.qhModalTop==='true'"
                )
                assert page.locator("#receiver-diagnostics-modal").evaluate("(e)=>e.inert")

                # Verify real production z-index ordering (top > base, never 9999 > 1400 inversion!)
                z_top = int(
                    page.evaluate(
                        "parseInt(getComputedStyle(document.querySelector('#modal-overlay')).zIndex, 10)"
                    )
                )
                z_parent = int(
                    page.evaluate(
                        "parseInt(getComputedStyle(document.querySelector('#receiver-diagnostics-modal')).zIndex, 10)"
                    )
                )
                assert z_top > z_parent, f"Stacked modal z-index inversion: top={z_top} <= parent={z_parent}"
                assert z_top == 1400 and z_parent == 1200, f"Unexpected z-index values: top={z_top}, parent={z_parent}"

                # Verify REAL elementFromPoint hit-testing & real pointer click on the stacked modal button!
                hit_ok = page.evaluate(
                    """() => {
                        const btn = document.querySelector('#modal-confirm-btn');
                        const r = btn.getBoundingClientRect();
                        const el = document.elementFromPoint(r.left + r.width / 2, r.top + r.height / 2);
                        return Boolean(el && (el === btn || btn.contains(el)));
                    }"""
                )
                assert hit_ok, f"Stacked #modal-confirm-btn button was occluded in {engine} {w}x{h} {theme}!"
                page.locator("#modal-confirm-btn").click()
                assert page.evaluate("confirmClicks") == 1, "Real pointer click on stacked modal button failed"
                page.wait_for_function(
                    "document.querySelector('#modal-overlay').classList.contains('hidden')"
                )
                assert not page.locator("#receiver-diagnostics-modal").evaluate("(e)=>e.inert")
                page.keyboard.press("Escape")
                page.wait_for_function("document.activeElement.id==='trigger'")

                # 3. Native dialog retains native Escape; global shortcut is blocked.
                page.evaluate(
                    "const d=document.createElement('dialog');d.id='native';"
                    "d.innerHTML='<button id=\"native-close\" type=\"button\">Cancel</button>';"
                    "document.body.append(d);d.showModal();"
                )
                page.wait_for_function("document.querySelector('#native').dataset.qhModalTop==='true'")
                page.keyboard.press("Control+k")
                assert page.evaluate("searched") == 0
                page.keyboard.press("Escape")
                page.wait_for_function("!document.querySelector('#native').open")
                page.wait_for_function("!document.querySelector('#outside').inert")

                # 4. Long detail content scrolls cleanly with zero horizontal overflow.
                page.evaluate(
                    "open('track-detail-modal');"
                    "document.querySelector('#td-modal-body').textContent='Long title '.repeat(300)"
                )
                page.wait_for_function(
                    "document.querySelector('#track-detail-modal').dataset.qhModalTop==='true'"
                )
                panel = page.locator("#track-detail-modal .modal")
                assert panel.evaluate("(e)=>e.scrollHeight>e.clientHeight")
                assert page.evaluate("document.documentElement.scrollWidth<=innerWidth")
                page.keyboard.press("Escape")

                # 5. W02 surface hierarchy check (--surface-2 !== --surface-3)
                s2 = page.evaluate("getComputedStyle(document.documentElement).getPropertyValue('--surface-2').trim()")
                s3 = page.evaluate("getComputedStyle(document.documentElement).getPropertyValue('--surface-3').trim()")
                assert s2 and s3 and s2 != s3, f"Surface hierarchy collapsed: --surface-2={s2}, --surface-3={s3}"

                assert not errors, errors
                print(f"PASS {engine} {w}x{h} {theme}", flush=True)
                count += 1
                page.close()
        browser.close()
    print(f"{count}/8 modal scenes PASS ({engine})")
    return count


def main() -> int:
    parser = argparse.ArgumentParser()
    parser.add_argument(
        "--engine",
        choices=["chromium", "firefox", "webkit"],
        default=os.environ.get("MICHI_MODAL_ENGINE", "chromium"),
    )
    args = parser.parse_args()
    run_suite(args.engine)
    return 0


if __name__ == "__main__":
    sys.exit(main())
