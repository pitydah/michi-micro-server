#!/usr/bin/env python3
"""K18 DEV02: actual static markup/actions, pagination and session fencing, simulated API."""
import json, os, re
from pathlib import Path
from playwright.sync_api import sync_playwright
from test_webui_qh_shell import HTML, CSS, JS, CATALOG, STATIC

def main():
    assert not re.search(r'\sstyle\s*=',HTML), 'static inline style returned'
    cases=0
    with sync_playwright() as p:
        browser=p.chromium.launch(executable_path=os.environ.get('MICHI_CHROMIUM','/usr/bin/chromium'),args=['--no-sandbox'])
        for width,theme in [(390,'dark'),(1440,'light')]:
            page=browser.new_page(viewport={'width':width,'height':850},reduced_motion='reduce');page.set_default_timeout(8000)
            errors=[];page.on('pageerror',lambda e:errors.append(str(e)));page.route('**/*',lambda r:r.abort());page.set_content(HTML);page.add_style_tag(content=CSS)
            page.evaluate("Object.defineProperty(window,'localStorage',{value:{getItem:()=>null,setItem:()=>{},removeItem:()=>{}}})");page.add_script_tag(content=JS)
            page.evaluate('''({theme,catalog})=>{
              document.documentElement.dataset.theme=theme;_i18n=catalog;AuthSession.state='authenticated';AuthSession.user={username:'fixture'};
              ['loadSettings','loadRoomGroups','loadEcosystemDevices','loadChains','loadDiagnostics','loadJobs','loadIntegrations','discoverDevices','startDevicePolling','checkUpdateStatus'].forEach(n=>window[n]=()=>{});
              window.catalog=Array.from({length:205},(_,i)=>({id:'11111111-1111-4111-8111-'+String(i).padStart(12,'0'),title:'Song '+i,artist:'Artist',album:'Album',duration_ms:180000}));
              window.requests=[];window.mode='normal';window.pending=null;window.actions=[];
              MichiAPI.tracks=async opts=>{requests.push({...opts});if(mode==='error')throw Error('offline');if(mode==='duplicate')return {tracks:[window.catalog[100],window.catalog[100]]};if(mode==='empty')return {tracks:[]};if(mode==='defer')return await new Promise(r=>pending=r);return {tracks:window.catalog.slice(opts.offset,opts.offset+opts.limit)};};
              MichiAPI.search=async()=>({tracks:window.catalog.slice()});window.qhPlayTrack=(track,queue)=>actions.push([track.id,queue.length]);
              qhBindStaticActions();qhBindStaticActions();applyI18n();AuthSession.render();showSection('library');qhTogglePlayer(false);
            }''',{'theme':theme,'catalog':CATALOG})
            # Static event registry has one bound listener per element and event, no unknown keys.
            assert page.evaluate('''()=>['click','change','input','keydown'].every(ev=>Array.from(document.querySelectorAll('[data-qh-'+ev+']')).every(el=>Object.hasOwn(QH_STATIC_ACTIONS,el.getAttribute('data-qh-'+ev))&&qhStaticBound.get(el)?.has(ev)))''')
            cases+=1
            page.evaluate('loadTracks()');prev=page.locator('#qh-library-prev');next_=page.locator('#qh-library-next');status=page.locator('#qh-library-page-status');rows=page.locator('#library-table tbody tr')
            assert rows.count()==100 and prev.is_disabled() and next_.is_enabled();assert page.evaluate('requests.at(-1)')=={'limit':101,'offset':0};assert status.inner_text()=='Songs 1–100' and page.locator('#qh-library-page-status-top').inner_text()=='Songs 1–100';cases+=1
            page.locator('#qh-library-next-top').click();page.wait_for_function('qhCatalogOffset===100&&!qhCatalogPending');assert rows.count()==100 and rows.first.get_attribute('data-track-id').endswith('000000000100');assert status.inner_text()=='Songs 101–200';assert page.evaluate('State.allTracks[0].id') .endswith('000000000000');cases+=1
            next_.click();page.wait_for_function('qhCatalogOffset===200&&!qhCatalogPending');assert rows.count()==5 and next_.is_disabled() and prev.is_enabled();assert status.inner_text()=='Songs 201–205' and page.locator('#qh-library-next-top').is_disabled();cases+=1
            prev.click();page.wait_for_function('qhCatalogOffset===100&&!qhCatalogPending');assert rows.count()==100;cases+=1
            for mode in ['error','duplicate','empty']:
                page.evaluate('(m)=>window.mode=m',mode);next_.click();page.wait_for_function('qhCatalogPageError&&!qhCatalogPending');assert rows.count()==100 and page.evaluate('qhCatalogOffset')==100 and next_.is_enabled();cases+=1
            # Two clicks during in-flight read cannot dispatch multiple requests.
            page.evaluate("mode='defer';window.turn=qhPageLibrary(1);qhPageLibrary(1)");assert page.evaluate('requests.at(-1).offset')==200;length=page.evaluate('requests.length');assert next_.is_disabled();page.evaluate('qhPageLibrary(1)');assert page.evaluate('requests.length')==length
            # Switch view while late catalog result is outstanding: no overwrite.
            page.evaluate("window.mode='normal';handleSearch('music')");page.wait_for_function("qhLibraryView.kind==='search'&&qhLibraryView.state==='ready'");page.evaluate('pending({tracks:catalog.slice(200)});turn');assert page.evaluate('qhLibraryView.kind')=='search' and rows.count()==100;cases+=1
            next_.click();assert rows.first.get_attribute('data-track-id').endswith('000000000100');rows.first.locator('[data-qh-track-action="play"]').click();assert page.evaluate('actions.at(-1)[1]')==205;cases+=1
            page.locator('#qh-library-back').click();assert page.evaluate('qhLibraryView.kind')=='catalog' and page.evaluate('qhCatalogOffset')==100;cases+=1
            # Locale refresh retains page, and no range text survives session teardown.
            page.evaluate('''()=>{_i18n={..._i18n,'qh.music.page_range':'Tracks {start}–{end}'};applyI18n()}''');assert status.inner_text()=='Tracks 101–200';cases+=1
            page.evaluate("mode='defer';window.turn=qhPageLibrary(1);AuthSession.state='anonymous';teardownProtected();pending({tracks:catalog.slice(200)});turn");assert not page.locator('#qh-library-pagination').is_visible() and not page.locator('#qh-library-pagination-top').is_visible() and status.inner_text()=='' and page.evaluate('State.tracks.length')==0;cases+=1
            assert not errors,errors
            print(f'PASS refinement {width} {theme}',flush=True);page.close()
        browser.close()
    print(f'PASS {cases} K18 refinement cases; simulated catalog and playback, no real server')
if __name__=='__main__':main()
