"""Quiet Hi-Fi shell geometry and keyboard smoke tests; no backend/network.

Run: python scripts/test_webui_qh_shell.py (Playwright and Chromium installed).
Use MICHI_CHROMIUM to specify the executable. This does not certify real API,
hero image loading, authentication, audio, or the deployed appliance.
"""
import json
import os
import re
from pathlib import Path
from playwright.sync_api import sync_playwright

STATIC = Path(__file__).resolve().parents[1] / 'crates/michi-api/static'
HTML = re.sub(r'<link[^>]+>', '', (STATIC/'index.html').read_text()).replace(
    '<script src="/static/app.js?v=__MICHI_ASSET_HASH__"></script>', '')
CSS = (STATIC/'styles.css').read_text()
if (STATIC/'hero-cat.css').exists():
    CSS += '\n' + (STATIC/'hero-cat.css').read_text()
JS = (STATIC/'app.js').read_text()
CATALOG = json.loads((STATIC/'i18n/en.json').read_text())
SECTIONS = ('dashboard','library','playlists','broadcast','scan','michilink','status','settings','history','chains')
TABS = ('overview','general','library','streaming','devices','integrations','maintenance','advanced')
SIZES = ((320,720),(390,844),(768,1024),(1024,768),(1280,800),(1440,900))


def main():
    count = 0
    with sync_playwright() as p:
        executable = os.environ.get('MICHI_CHROMIUM', '/usr/bin/chromium')
        browser = p.chromium.launch(executable_path=executable if Path(executable).exists() else None, args=['--no-sandbox'])
        for width,height in SIZES:
            for theme in ('dark','light'):
                page = browser.new_page(viewport={'width':width,'height':height}, reduced_motion='reduce')
                errors = []
                page.on('pageerror', lambda e:errors.append(str(e)))
                page.route('**/*', lambda route:route.abort())
                page.set_content(HTML)
                page.add_style_tag(content=CSS)
                page.evaluate("Object.defineProperty(window,'localStorage',{value:{getItem:()=>null,setItem:()=>{},removeItem:()=>{}}})")
                page.add_script_tag(content=JS)
                page.evaluate('''({theme,catalog})=>{
                    document.documentElement.dataset.theme=theme; _i18n=catalog;
                    AuthSession.state='authenticated'; AuthSession.user={username:'fixture'};
                    ['loadPlaylists','loadSettings','loadRoomGroups','loadEcosystemDevices','loadHistory','loadChains','loadSources',
                     'loadDiagnostics','loadJobs','loadIntegrations','discoverDevices','startDevicePolling','checkUpdateStatus'].forEach(n=>window[n]=()=>{});
                    applyI18n(); AuthSession.render();
                }''', {'theme':theme,'catalog':CATALOG})

                def geometry(label):
                    nonlocal count
                    data=page.evaluate('''()=>{const m=document.querySelector('main'),h=document.querySelector('.topbar'),bar=document.querySelector('#mini-player'),p=document.querySelector('#qh-now-playing'),r=x=>x.getBoundingClientRect();
                        const settings=document.body.dataset.qhSection==='settings';
                        return {header:r(h).bottom,mainTop:r(m).top,mainBottom:r(m).bottom,barTop:r(bar).top,mainWidth:m.clientWidth,scrollWidth:m.scrollWidth,docWidth:document.documentElement.scrollWidth,playerVisible:getComputedStyle(p).display!=='none',miniVisible:getComputedStyle(bar).display!=='none',settingsNav:!settings||[...document.querySelectorAll('.settings-rail-nav,.settings-rail-mobile-wrap')].some(x=>x.getClientRects().length>0)};}''')
                    assert data['mainTop']>=data['header']-1 and data['mainBottom']<=data['barTop']+1, (width,theme,label,data)
                    assert data['scrollWidth']<=data['mainWidth']+1 and data['docWidth']<=width+1,(width,theme,label,data)
                    assert data['miniVisible'] and not data['playerVisible'] and data['settingsNav'],(width,theme,label,data)
                    if label=='dashboard':
                        assert page.evaluate('''()=>{const hero=document.querySelector('.hero-dashboard').getBoundingClientRect(),copy=document.querySelector('.listening-copy').getBoundingClientRect();return copy.top>=hero.top-1&&copy.bottom<=hero.bottom+1&&copy.left>=hero.left-1&&copy.right<=hero.right+1}'''), (width,theme,'hero copy clipped')
                    count+=1

                for section in SECTIONS:
                    page.evaluate('showSection',section)
                    geometry(section)
                page.evaluate("showSection('settings')")
                for tab in TABS:
                    page.evaluate('switchSettingsTab',tab)
                    geometry('settings/'+tab)
                    assert page.locator('#stab-'+tab).is_visible(), (width,theme,tab)
                    assert page.locator('#settings-rail-mobile').input_value()==tab
                # Settings discovery uses the existing tab and control. No mutation on navigation.
                page.evaluate("switchSettingsTab('overview')")
                assert page.locator('#qh-settings-index button').count()==7
                query=page.locator('#qh-settings-query');query.fill('FLAC')
                assert page.locator('#qh-settings-results button').count()>=1
                query.press('Enter')
                assert page.locator('#stab-streaming').is_visible()
                assert page.locator('#settings-stream-profile').evaluate("el=>el.getAttribute('aria-describedby').includes('qh-help-stream_profile')")
                assert query.input_value()==''
                page.locator('#qh-settings-back').click()
                assert page.locator('#stab-overview').is_visible() and page.evaluate('document.activeElement.id')=='qh-settings-query'
                query.fill('private-token-fixture');assert not page.locator('#qh-settings-results').is_visible();query.press('Escape')
                assert query.input_value()==''
                # Exercise a sensitive setting via its actual select and dialog.
                page.evaluate("""()=>{qhSettings={active:{dev_mode:false},configured:{dev_mode:false},pending_restart_fields:[]};qhRenderSettings();switchSettingsTab('advanced');window.fixtureWrites=0;window.saveSetting=()=>{fixtureWrites++;};}""")
                field=page.locator('#settings-dev-mode-select');field.select_option('true')
                assert page.locator('#modal-overlay').is_visible() and field.input_value()=='false'
                page.locator('#modal-overlay [data-i18n="common.cancel"]').click()
                assert page.evaluate('fixtureWrites')==0 and field.input_value()=='false'
                field.select_option('true');page.locator('#modal-confirm-btn').click()
                assert page.evaluate('fixtureWrites')==1
                # Scan uses one shared result across its four result surfaces.
                page.evaluate("""async()=>{MichiAPI.scan=async()=>({status:'ok',scanned:0,saved:0});window.loadDashboard=()=>{};window.loadTracks=()=>{};await handleScan();}""")
                assert page.locator('.qh-scan-result').count()==4
                assert all('0' in x for x in page.locator('.qh-scan-result').all_text_contents())
                page.evaluate("switchSettingsTab('overview')")
                # 17 parameter helpers are mounted exactly once.
                assert page.locator('.qh-setting-help').count()==17
                # Canonical logo reference remains visible in both desktop rail widths.
                if width>=768:
                    assert page.locator('.sidebar-logo-img').is_visible()
                    assert page.locator('.sidebar-logo-img').get_attribute('src')=='/static/assets/michi-micro-server.svg'
                    page.evaluate("document.body.classList.add('sidebar-collapsed')")
                    assert page.locator('.sidebar-logo-img').is_visible()
                    page.evaluate("document.body.classList.remove('sidebar-collapsed')")
                page.evaluate("qhTogglePlayer(true)")
                assert page.locator('#qh-now-playing').is_visible() and not page.locator('#mini-player').is_visible()
                assert page.evaluate('document.activeElement.id')=='qh-player-collapse'
                page.locator('#qh-player-collapse').click()
                assert page.locator('#mini-player').is_visible() and page.evaluate('document.activeElement.id')=='qh-player-expand'
                # A selected track on a musical screen auto-expands only on a wide display.
                page.evaluate("""()=>{document.activeElement.blur();showSection('library');State.currentTrack={title:'Fixture track',artist:'Fixture artist'};updateMiniPlayer(State.currentTrack);}""")
                assert page.evaluate('document.body.dataset.qhPlayer')==('expanded' if width>=1280 else 'compact')
                page.evaluate("showSection('settings')")
                assert page.locator('#mini-player').is_visible()
                assert page.locator('#minibar-title').inner_text()=='Fixture track'
                if width<768:
                    page.locator('#mobile-menu-btn').click()
                    assert page.locator('#sidebar').is_visible()
                    page.locator('#sidebar button').last.focus();page.keyboard.press('Tab')
                    assert page.evaluate("document.activeElement.dataset.section")=='dashboard', page.evaluate("({active:document.activeElement.outerHTML,open:document.body.className,modal:document.querySelector('.modal-overlay:not(.hidden)')?.id,items:[...document.querySelectorAll('#sidebar button')].map(x=>[x.dataset.section,x.getClientRects().length,x.disabled])})")
                    page.keyboard.press('Shift+Tab')
                    assert page.evaluate("document.activeElement.dataset.section")=='chains'
                    page.keyboard.press('Escape')
                    assert not page.locator('#sidebar').is_visible()
                    assert page.evaluate('document.activeElement.id')=='mobile-menu-btn'
                    page.locator('#qh-player-expand').click(); page.keyboard.press('Escape')
                    assert page.locator('#mini-player').is_visible()
                page.evaluate("AuthSession.state='anonymous';State.currentTrack=null;qhResetShellPlayer()")
                assert page.locator('#minibar-title').inner_text()==CATALOG['qh.player.empty']
                assert page.locator('#mini-player [data-play-icon]').is_disabled()
                assert not errors,(width,theme,errors)
                page.close()
        browser.close()
    print(f'PASS {count} shell/section geometry scenes; 12 viewport/theme interaction fixtures')


if __name__=='__main__':
    main()
