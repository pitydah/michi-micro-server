#!/usr/bin/env python3
"""Cross text-scale, viewport, locale and theme; check inner main, not just document width."""
import os
from playwright.sync_api import sync_playwright
from test_webui_qh_shell import HTML,CSS,JS,SECTIONS,TABS,SIZES
from test_webui_qh_compat_browser import SETUP,CATS

def main():
    # Cross the full 6 x 3 x 2 grid for de/es; include all other locales at the most constrained width/text scale.
    combos=[(lang,w,h,scale,theme) for lang in ('de','es') for w,h in SIZES for scale in (100,150,200) for theme in ('dark','light')]
    combos += [(lang,320,720,200,theme) for lang in CATS if lang not in ('de','es') for theme in ('dark','light')]
    count=0;failures=[]
    with sync_playwright() as p:
        b=p.chromium.launch(executable_path=os.environ.get('MICHI_CHROMIUM','/usr/bin/chromium'),args=['--no-sandbox'])
        page=b.new_page(reduced_motion='reduce');errors=[];page.on('pageerror',lambda e:errors.append(str(e)));page.route('**/*',lambda r:r.abort());page.set_content(HTML);page.add_style_tag(content=CSS);page.evaluate("Object.defineProperty(window,'localStorage',{value:{getItem:()=>null,setItem:()=>{},removeItem:()=>{}}})");page.add_script_tag(content=JS);page.evaluate(SETUP,CATS['de'])
        page.evaluate("()=>{['loadSettings','loadRoomGroups','loadEcosystemDevices','loadChains','loadDiagnostics','loadJobs','loadIntegrations','discoverDevices','startDevicePolling','checkUpdateStatus','loadPlaylists','loadHistory','loadSources','loadTracks','refreshHomeRoster','scheduleLivePairingRefresh','qhLoadRoomPicker'].forEach(n=>window[n]=()=>{});AuthSession.render();qhTogglePlayer(false);qhBindStaticActions();qhBindPlaylistEditor()}")
        for lang,w,h,scale,theme in combos:
            page.set_viewport_size({'width':w,'height':h})
            result=page.evaluate('''({lang,catalog,scale,theme,sections,tabs})=>{
              document.documentElement.dataset.theme=theme;document.documentElement.lang=lang;document.documentElement.style.fontSize=scale+'%';_currentLang=lang;_i18n=catalog;applyI18n();
              const rows=[];function capture(label){const m=document.querySelector('main'),r=m.getBoundingClientRect(),visible=e=>e.getClientRects().length&&getComputedStyle(e).visibility==='visible';const bad=[...m.querySelectorAll('button,input:not([type=hidden]),select,textarea,summary')].filter(visible).filter(e=>{const a=e.getBoundingClientRect();return a.left<r.left-1||a.right>r.right+1}).map(e=>e.id||e.textContent.slice(0,60));rows.push({label,w:m.clientWidth,scroll:m.scrollWidth,doc:document.documentElement.scrollWidth,bad,root:parseFloat(getComputedStyle(document.documentElement).fontSize)});}
              for(const section of sections){showSection(section);capture(section)}showSection('settings');for(const tab of tabs){switchSettingsTab(tab);capture('settings/'+tab)}return rows;
            }''',{'lang':lang,'catalog':CATS[lang],'scale':scale,'theme':theme,'sections':SECTIONS,'tabs':TABS})
            for row in result:
                if row['scroll']>row['w']+1 or row['doc']>w+1 or row['bad'] or abs(row['root']-16*scale/100)>.1:failures.append((lang,w,scale,theme,row))
                count+=1
        b.close()
    for x in failures[:40]:print('FAIL',x,flush=True)
    print(f'{count-len(failures)}/{count} reflow scenes PASS; {len(combos)} configurations, {len(failures)} failures',flush=True)
    assert not failures and not errors,(len(failures),errors[:5])
if __name__=='__main__':main()
