#!/usr/bin/env python3
"""K19 DEV12: shell focus continuity and mobile drawer isolation; full HTML, mocked reads."""
import os
from pathlib import Path
from playwright.sync_api import sync_playwright
from test_webui_qh_shell import HTML,CSS,JS,CATALOG
from test_webui_qh_lifecycle import SETUP

def main():
    source=Path(os.environ['MICHI_QH_SHELL_A11Y_BASELINE']).read_text() if 'MICHI_QH_SHELL_A11Y_BASELINE' in os.environ else JS
    failures=[];total=0
    with sync_playwright() as p:
        browser=p.chromium.launch(executable_path=os.environ.get('MICHI_CHROMIUM','/usr/bin/chromium'),args=['--no-sandbox'])
        def fixture(width,theme):
            page=browser.new_page(viewport={'width':width,'height':844},reduced_motion='reduce')
            page.set_default_timeout(3000)
            errors=[];page.on('pageerror',lambda e:errors.append(str(e)));page.route('**/*',lambda r:r.abort())
            page.set_content(HTML);page.add_style_tag(content=CSS);page.evaluate(SETUP);page.add_script_tag(content=source)
            page.evaluate('''({catalog,theme})=>{_i18n=catalog;document.documentElement.dataset.theme=theme;AuthSession.state='authenticated';AuthSession.user={id:'fixture',username:'fixture'};for(const n of ['loadSettings','loadRoomGroups','loadPlaylists','loadHistory','loadChains','loadSources','loadEcosystemDevices','discoverDevices','checkUpdateStatus'])window[n]=()=>{};applyI18n();qhModalInit();}''',{'catalog':CATALOG,'theme':theme})
            return page,errors
        def run(width,theme,name,case):
            nonlocal total
            total+=1;page,errors=fixture(width,theme)
            try:
                case(page);assert not errors,errors;print('PASS',width,theme,name,flush=True)
            except Exception as e:
                failures.append((width,theme,name));print('FAIL',width,theme,name,(str(e).splitlines() or [type(e).__name__])[0],flush=True)
            finally:page.close()
        def gate_stable(page):
            page.evaluate("showSection('library');AuthSession.state='anonymous';reevaluateCurrentSectionAccess();window.oldGate=document.querySelector('#page-library .auth-required-gate button');oldGate.focus();")
            page.evaluate('for(let i=0;i<5;i++)reevaluateCurrentSectionAccess()')
            assert page.evaluate("oldGate.isConnected&&document.activeElement===oldGate&&document.querySelectorAll('#page-library .auth-required-gate').length===1")
            page.keyboard.press('Enter');assert page.locator('#auth-overlay').is_visible();page.keyboard.press('Escape')
            assert page.evaluate('document.activeElement===oldGate')
        def gate_transition(page):
            page.evaluate("showSection('library');AuthSession.state='anonymous';reevaluateCurrentSectionAccess();document.querySelector('#page-library .auth-required-gate button').focus();AuthSession.state='disabled';reevaluateCurrentSectionAccess()")
            assert page.evaluate("document.activeElement===document.querySelector('#page-library .qh-auth-gate-title')")
            page.evaluate("AuthSession.state='authenticated';reevaluateCurrentSectionAccess()")
            assert page.evaluate("document.activeElement.id==='main-content'&&!document.querySelector('#page-library .auth-required-gate')")
        def gate_revoke(page):
            page.evaluate("showSection('library');const page=$('#page-library');const b=document.createElement('button');b.id='fixture-invoker';page.append(b);b.focus();AuthSession.state='anonymous';reevaluateCurrentSectionAccess()")
            assert page.evaluate("document.activeElement===document.querySelector('#page-library .auth-required-gate button')")
        def drawer_scope(page):
            page.locator('#mobile-menu-btn').click();assert page.evaluate("document.activeElement.dataset.section==='dashboard'")
            assert page.evaluate("document.querySelector('#main-content').inert&&document.querySelector('.topbar').inert&&document.querySelector('#mini-player').inert&&!document.querySelector('#sidebar').inert&&!document.querySelector('#nav-backdrop').inert")
            page.keyboard.press('Control+k');assert page.evaluate("document.activeElement.closest('#sidebar')!==null")
            page.evaluate("document.querySelector('#search-input').focus()")
            assert page.evaluate("document.activeElement.closest('#sidebar')!==null")
            page.locator('#sidebar button').last.focus();page.keyboard.press('Tab');assert page.evaluate("document.activeElement.dataset.section==='dashboard'")
            page.keyboard.press('Escape');assert page.evaluate("document.activeElement.id==='mobile-menu-btn'&&!document.querySelector('#main-content').inert&&!document.querySelector('.topbar').inert")
        def drawer_backdrop(page):
            page.locator('#mobile-menu-btn').click();page.locator('#nav-backdrop').click(position={'x':380,'y':420});assert not page.locator('#sidebar').is_visible();assert page.evaluate("document.activeElement.id==='mobile-menu-btn'&&!document.querySelector('#mini-player').inert")
        def drawer_nested(page):
            page.locator('#mobile-menu-btn').click();page.evaluate("showModal('Fixture','Confirm','OK',()=>{});qhModalSync()")
            assert page.evaluate("document.querySelector('#sidebar').inert&&document.querySelector('#nav-backdrop').inert&&!document.querySelector('#modal-overlay').inert")
            page.keyboard.press('Escape');assert page.evaluate("document.activeElement.closest('#sidebar')!==null&&document.querySelector('#main-content').inert&&!document.querySelector('#sidebar').inert&&!document.querySelector('#nav-backdrop').inert")
            page.keyboard.press('Escape');assert page.evaluate("!document.querySelector('#main-content').inert&&document.activeElement.id==='mobile-menu-btn'")
        def drawer_resize(page):
            page.locator('#mobile-menu-btn').click();page.set_viewport_size({'width':1024,'height':844})
            page.wait_for_function("!document.body.classList.contains('nav-open')")
            assert page.evaluate("!document.querySelector('#main-content').inert&&!document.querySelector('#sidebar').inert&&!document.querySelector('.topbar').inert&&document.activeElement!==document.body")
        for theme in ['dark','light']:
            for width in [390,1440]:
                for name,case in [('stable gate',gate_stable),('gate transition',gate_transition),('focus on access revoke',gate_revoke)]:run(width,theme,name,case)
            for name,case in [('drawer isolation',drawer_scope),('drawer backdrop',drawer_backdrop),('nested modal',drawer_nested),('drawer resize',drawer_resize)]:run(390,theme,name,case)
        browser.close()
    print(f'{total-len(failures)}/{total} shell accessibility scenes PASS; authenticated HTML/CSS/JS, mocked reads, Chromium only')
    if failures:raise SystemExit(1)
if __name__=='__main__':main()
