#!/usr/bin/env python3
"""Full-source, offline visual/accessibility gate; requires authentic patched static files.
Tests CSS viewport reflow at effective 200% desktop zoom and independent 200% text size.
No browser-chrome zoom, Axum, music playback, or WCAG certification is asserted.
"""
import base64,hashlib,json,os,re
from pathlib import Path
from playwright.sync_api import sync_playwright
from test_webui_qh_shell import HTML,CSS,JS,CATALOG,STATIC,SECTIONS,TABS

brand=STATIC/'assets/michi-micro-server.svg'
raw=brand.read_bytes()
assert hashlib.sha1(b'blob '+str(len(raw)).encode()+b'\0'+raw).hexdigest()=='74885e280c7312fb887757cba312485ea021c068','Canonical brand changed'
brand_uri='data:image/svg+xml;base64,'+base64.b64encode(raw).decode()
icons={p.stem:'data:image/svg+xml;base64,'+base64.b64encode(p.read_bytes()).decode() for p in (STATIC/'assets/icons/fluent').glob('*.svg')}
assert len(icons)==49
fixture_css=re.sub(r'/static/assets/icons/fluent/([a-z-]+)\.svg',lambda m:icons[m[1]],CSS)
assert all(p in (STATIC/'index.html').read_text() for p in ['/static/assets/michi-micro-server.svg','/static/assets/michi-micro-server-192.png','/static/assets/michi-micro-server-180.png'])
assert not re.search(r'[\U0001f300-\U0001faff\u2600-\u27bf]|<svg\b',JS+HTML)
# Named fields are checked on the full HTML DOM, not a handcrafted panel.
setup='''({theme,catalog,textSize,brand})=>{
 document.documentElement.dataset.theme=theme;document.documentElement.style.fontSize=textSize;_i18n=catalog;
 AuthSession.state='authenticated';AuthSession.user={username:'fixture'};
 ['loadPlaylists','loadSettings','loadRoomGroups','loadEcosystemDevices','loadHistory','loadChains','loadSources','loadDiagnostics','loadJobs','loadIntegrations','discoverDevices','startDevicePolling','checkUpdateStatus','qhLoadRoomPicker'].forEach(n=>window[n]=()=>{});
 applyI18n();AuthSession.render();qhModalInit();
 const image=document.querySelector('.sidebar-logo-img');image.src=brand;
}'''
geometry='''()=>{const m=document.querySelector('main'),h=document.querySelector('.topbar'),bar=document.querySelector('#mini-player'),r=x=>x.getBoundingClientRect();
 const visible=e=>e.getClientRects().length&&getComputedStyle(e).visibility==='visible';
 const bad=[...m.querySelectorAll('input:not([type=hidden]),select,textarea,button,summary')].filter(visible).filter(e=>{const a=r(e),b=r(m);return a.right>b.right+1||a.left<b.left-1}).map(e=>e.id||e.textContent.trim().slice(0,60)||e.tagName);
 const unnamed=[...document.querySelectorAll('input:not([type=hidden]),select,textarea')].filter(e=>!e.getAttribute('aria-label')&&!e.getAttribute('aria-labelledby')&&!e.labels?.length).map(e=>e.id);
 return {viewport:innerWidth,document:document.documentElement.scrollWidth,main:m.clientWidth,scroll:m.scrollWidth,top:r(m).top,header:r(h).bottom,bottom:r(m).bottom,bar:r(bar).top,bad,unnamed};}'''
contrast='''()=>{const ratio=(a,b)=>{const lum=c=>c.map(v=>{v/=255;return v<=.04045?v/12.92:((v+.055)/1.055)**2.4}).reduce((n,v,i)=>n+v*[.2126,.7152,.0722][i],0);let x=lum(a),y=lum(b);return(Math.max(x,y)+.05)/(Math.min(x,y)+.05)};
 const rgb=s=>{const m=s.match(/^rgba?\\(([^)]+)\\)$/);return m?m[1].split(',').map(Number):null};
 const out=[];for(const e of document.querySelectorAll('#qh-visual-states button,#qh-visual-states .badge')){const c=getComputedStyle(e),fg=rgb(c.color);let bg=null;for(let el=e;el;el=el.parentElement){const candidate=rgb(getComputedStyle(el).backgroundColor);if(candidate&&candidate.length===3){bg=candidate;break;}}if(fg&&bg&&!e.disabled)out.push({name:e.textContent.trim(),ratio:ratio(fg.slice(0,3),bg)});}return out;}'''

def main():
    count=0; state_count=0; brand_count=0; keyboard_count=0; ratios=[]
    # 720x450 and 640x400 are CSS viewport reflows for 1440x900 and 1280x800 at 200%;
    # 320px stresses narrow reflow; independent text size check at 1440px.
    scenes=[(320,720,'100%'),(390,844,'100%'),(640,400,'100%'),(720,450,'100%'),(768,1024,'100%'),(1440,900,'100%'),(1440,900,'200%')]
    with sync_playwright() as p:
        exe=os.environ.get('MICHI_CHROMIUM','/usr/bin/chromium'); browser=p.chromium.launch(executable_path=exe if Path(exe).exists() else None,args=['--no-sandbox'])
        for width,height,text_size in scenes:
          for theme in ('dark','light'):
            page=browser.new_page(viewport={'width':width,'height':height},reduced_motion='reduce');page.set_default_timeout(5000)
            errors=[];page.on('pageerror',lambda e:errors.append(str(e)));page.route('**/*',lambda r:r.abort())
            page.set_content(HTML);page.add_style_tag(content=fixture_css)
            page.evaluate("Object.defineProperty(window,'localStorage',{value:{getItem:()=>null,setItem:()=>{},removeItem:()=>{}}})")
            page.add_script_tag(content=JS);page.evaluate(setup,{'theme':theme,'catalog':CATALOG,'textSize':text_size,'brand':brand_uri})
            # Brand is the exact source SVG, decoded in Chromium; no replacement drawing.
            page.evaluate("async()=>await document.querySelector('.sidebar-logo-img').decode()")
            if width<768:page.evaluate('toggleNavigation(true)')
            logo=page.locator('.sidebar-logo-img');assert logo.is_visible(),(width,theme,text_size)
            assert logo.evaluate("e=>e.naturalWidth===1108&&e.naturalHeight===1118&&getComputedStyle(e).objectFit==='contain'&&getComputedStyle(e).filter==='none'"),(width,theme,text_size)
            if width<768:page.evaluate('toggleNavigation(false)')
            else:
                page.evaluate("document.body.classList.add('sidebar-collapsed')");assert logo.is_visible();page.evaluate("document.body.classList.remove('sidebar-collapsed')")
            brand_count+=1
            def check(label):
                nonlocal count
                data=page.evaluate(geometry)
                assert data['document']<=width+1 and data['scroll']<=data['main']+1 and data['top']>=data['header']-1 and data['bottom']<=data['bar']+1 and not data['bad'] and not data['unnamed'],(width,theme,text_size,label,data)
                count+=1
            for section in SECTIONS:
                page.evaluate('showSection',section);check(section)
            page.evaluate("showSection('settings')")
            for tab in TABS:
                page.evaluate('switchSettingsTab',tab);check('settings/'+tab)
            page.evaluate("showSection('playlists');switchPlaylistTab('browse')")
            tab=page.get_by_role('tab',name='Browse',exact=True);tab.focus();page.keyboard.press('ArrowRight')
            assert page.locator('#qh-playlist-tab-smart').get_attribute('aria-selected')=='true' and page.locator('#smart-name').is_visible()
            assert page.get_by_role('textbox',name='Name',exact=True).count()==1
            check('playlists/smart');page.keyboard.press('End');assert page.locator('#playlist-tab-backup').is_visible();check('playlists/backup')
            page.keyboard.press('Home');assert page.locator('#qh-playlist-tab-browse').get_attribute('aria-selected')=='true'
            page.evaluate("showSection('settings');switchSettingsTab('streaming');qhTogglePlayer(true)")
            button=page.locator('#np-target-badge');assert button.evaluate('e=>e.tagName==="BUTTON"&&e.getBoundingClientRect().height>=44&&e.getAttribute("aria-haspopup")==="dialog"')
            # Do not call real receiver API: record actual native keyboard activation.
            page.evaluate('window.fixtureOutput=0;window.fixtureEvents=[];window.toggleOutputTarget=()=>{fixtureOutput++;fixtureEvents.push(new Error().stack)};document.querySelector("#np-target-badge").addEventListener("click",e=>fixtureEvents.push([e.detail,e.isTrusted]))');button.focus();page.keyboard.press('Enter');assert page.evaluate('fixtureOutput')==1, page.evaluate('fixtureEvents')
            page.evaluate('qhTogglePlayer(false)');keyboard_count+=1
            # Actual styles on representative states, not token math alone.
            page.evaluate('''()=>{showSection('dashboard');const x=document.createElement('div');x.id='qh-visual-states';x.className='panel';x.innerHTML='<button class="btn btn-primary">Primary</button> <button class="btn btn-ghost">Secondary</button> <button class="btn btn-danger">Danger</button> <button class="btn" disabled>Disabled</button> <span class="badge stable">Success</span> <span class="badge error">Error</span> <span class="badge beta">Unknown</span>';document.querySelector('#page-dashboard').append(x);}''')
            rs=page.evaluate(contrast);assert len(rs)==6,(width,theme,text_size,rs);assert all(x['ratio']>=4.5 for x in rs),(width,theme,text_size,rs);ratios.extend(rs);state_count+=len(rs)
            assert not errors,(width,theme,text_size,errors)
            page.close()
        locale_count=0
        def unique(pairs):
            result={}
            for k,v in pairs:
                assert k not in result,k
                result[k]=v
            return result
        catalogs={p.stem:json.loads(p.read_text(),object_pairs_hook=unique) for p in (STATIC/'i18n').glob('*.json')}
        assert set(catalogs)=={'en','es','pt','fr','de','it','ru','ja','zh'}
        for language,cat in catalogs.items():
            assert set(cat)==set(CATALOG),language
            for k,v in cat.items():
                assert isinstance(v,str) and sorted(re.findall(r'\{\w+\}',v))==sorted(re.findall(r'\{\w+\}',CATALOG[k])),(language,k)
        for width,height,theme in [(390,844,'dark'),(768,1024,'light')]:
            page=browser.new_page(viewport={'width':width,'height':height},forced_colors='active',reduced_motion='reduce');page.set_default_timeout(5000)
            errors=[];page.on('pageerror',lambda e:errors.append(str(e)));page.route('**/*',lambda r:r.abort())
            page.set_content(HTML);page.add_style_tag(content=fixture_css)
            page.evaluate("Object.defineProperty(window,'localStorage',{value:{getItem:()=>null,setItem:()=>{},removeItem:()=>{}}})")
            page.add_script_tag(content=JS);page.evaluate(setup,{'theme':theme,'catalog':CATALOG,'textSize':'100%','brand':brand_uri})
            for language,cat in catalogs.items():
                page.evaluate("({language,cat})=>{_i18n=cat;document.documentElement.lang=language;applyI18n();showSection('playlists');switchPlaylistTab('browse')}",{'language':language,'cat':cat})
                assert page.get_by_role('tab',name=cat['qh.ui.playlist_browse'],exact=True).count()==1,language
                page.evaluate("switchPlaylistTab('smart')")
                assert page.get_by_role('textbox',name=cat['qh.chain.name'],exact=True).count()==1,language
                data=page.evaluate(geometry);assert not data['bad'] and not data['unnamed'] and data['document']<=width+1 and data['scroll']<=data['main']+1,(language,width,data)
                assert page.locator('.sidebar-logo-img').evaluate("e=>getComputedStyle(e).forcedColorAdjust==='none'")
                assert page.locator('.ui-icon').first.evaluate("e=>getComputedStyle(e).forcedColorAdjust==='none'")
                locale_count+=1
            assert not errors,errors
            page.close()
        browser.close()
    print(f'PASS {locale_count} localized forced-colors scenes; {len(catalogs)} complete catalogs, {len(CATALOG)} keys each, no duplicate keys, placeholder parity')
    print(f'PASS {count} full-source reflow scenes; {brand_count} canonical brand scenes; {keyboard_count} playlist/output keyboard fixtures; {state_count} computed state contrast checks, min {min(x["ratio"] for x in ratios):.2f}:1')

if __name__=='__main__':main()
