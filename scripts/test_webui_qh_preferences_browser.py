"""Offline settings regression with actual preference/readback controllers and selected HTML controls.
Only the API, host storage and unrelated provider/diagnostic rendering are simulated.
"""
import os,re,json
from pathlib import Path
from playwright.sync_api import sync_playwright
S=Path(__file__).resolve().parents[1]/'crates/michi-api/static'
J=(S/'app.js').read_text();H=(S/'index.html').read_text();C=(S/'styles.css').read_text()
def segment(a,b):
    i=J.index(a);j=J.index(b,i+len(a));return J[i:j]
controls=[]
for id in ('lang-select','settings-cover-art','settings-sidebar-collapsed','settings-scrobble-toggle'):
    controls.append('<div class="panel-row">'+re.search(r'<select\b[^>]*id="'+id+r'"[^>]*>.*?</select>',H,re.S).group(0)+'</div>')
controls.append('<div class="panel-row">'+re.search(r'<div class="theme-options"[^>]*>.*?</div>',H,re.S).group(0)+'</div>')
html='<main id="page-settings"><div id="settings-port"></div><span id="settings-scrobble"></span><span id="settings-watcher-status"></span>'+''.join(controls)+'</main>'
js=segment('function computeBytesSha256(','async function computeFileSha256Streaming(')+segment('function qhRenderLocalizedBadge(','function renderTruthfulNumber(')+segment('const QH_LOCALES','function applyI18n()')+segment('async function setLanguage(','// Verified local Fluent')+segment('function setTheme(theme, persist)','function toggleTheme()')+segment('const QH_SETTING_CONTROLS','function applyCoverArtPreference(')+segment('function applyCoverArtPreference(','window.applyCoverArtPreference = applyCoverArtPreference;')+segment('function renderRestartBanner(required)','var _currentPeers')
setup='''const $=s=>document.querySelector(s), $$=s=>Array.from(document.querySelectorAll(s));const t=(k,p)=>k+(p?' '+JSON.stringify(p):'');let _i18n={'common.error':'old'},_currentLang='en';const AuthSession={state:'authenticated'};let qhServicesBusy=null;const canPerformProtectedAction=()=>AuthSession.state==='authenticated',showToast=()=>{},resolvedTheme=x=>x,applyI18n=()=>{},getCanonicalServerVersion=async()=> 'fixture',qhRenderServices=()=>{},renderTruthfulText=x=>x??'—',renderTruthfulNumber=x=>String(x??'—'),updateScrobbleStatusUI=()=>{};const storage=new Map();Object.defineProperty(window,'localStorage',{value:{getItem:k=>storage.get(k)??null,setItem:(k,v)=>storage.set(k,v)}});let disk={language:'en',theme:'dark',sidebar_collapsed:false,cover_art_enabled:true,scrobble_enabled:false},boot={scrobble_enabled:false},writes=0,fail=false,localeFail=false,policyOverride=null;const snapshot=()=>({...disk,scrobble_enabled:boot.scrobble_enabled,active:{...boot},configured:{...disk},restart_required:disk.scrobble_enabled!==boot.scrobble_enabled,pending_restart_fields:disk.scrobble_enabled!==boot.scrobble_enabled?['scrobble_enabled']:[],effective_sources:{},env_overrides:[],port:19090});const MichiAPI={settings:async()=>snapshot(),getScrobbleStatus:async()=>({scrobble_enabled:policyOverride??disk.scrobble_enabled}),modules:async()=>({modules:[]}),updateSettings:async body=>{writes++;if(fail)throw Error('fail');Object.assign(disk,body);return {status:'settings_updated'}}};window.fetch=async url=>({ok:!localeFail,json:async()=>({...catalog,'common.error':url})});'''
with sync_playwright() as p:
    exe=os.environ.get('MICHI_CHROMIUM','/usr/bin/chromium');browser=p.chromium.launch(executable_path=exe if Path(exe).exists() else None,args=['--no-sandbox']);count=0
    for width,height in [(320,720),(390,844),(768,1024),(1440,900)]:
      for theme in ['dark','light']:
        page=browser.new_page(viewport={'width':width,'height':height});errors=[];page.on('pageerror',lambda e:errors.append(str(e)));page.route('**/*',lambda r:r.abort());page.set_content(html);page.add_style_tag(content=C+'\nbody{overflow:auto;padding:12px} .panel-row{display:flex;flex-wrap:wrap;gap:8px}');page.add_script_tag(content='const catalog='+json.dumps(json.loads((S/'i18n/en.json').read_text()))+';'+setup+js)
        page.evaluate('''async theme=>{disk.theme=theme;await loadSettings()}''',theme)
        assert page.locator('#lang-select').is_enabled() and page.locator('#settings-scrobble-toggle').is_enabled()
        assert page.evaluate('document.documentElement.dataset.themePreference')==theme
        assert 'scrobble_off' in page.locator('#settings-scrobble').inner_text()
        assert page.evaluate("async()=>{fail=true;return await setTheme('system',true)}")==False
        assert page.evaluate('document.documentElement.dataset.themePreference')==theme
        assert 'qh.settings.error' in page.locator('#qh-state-theme').inner_text()
        page.locator('#qh-state-theme button').last.click();page.evaluate('fail=false')
        assert page.evaluate("async()=>await setLanguage('es')") and page.evaluate('_currentLang')=='es'
        assert page.locator('#lang-select').input_value()=='es'
        assert page.evaluate("async()=>await saveSetting('cover_art_enabled',false)") and page.evaluate('document.documentElement.getAttribute("data-cover-art")')=='false'
        assert page.evaluate("async()=>await saveSetting('scrobble_enabled',true)")
        assert 'scrobble_on' in page.locator('#qh-state-scrobble_enabled').inner_text()
        assert 'qh.settings.pending' in page.locator('#qh-state-scrobble_enabled').inner_text()
        assert 'scrobble_on' in page.locator('#settings-scrobble').inner_text()
        page.evaluate('async()=>{policyOverride=false;await loadSettings()}')
        assert 'scrobble_different' in page.locator('#qh-state-scrobble_enabled').inner_text()
        assert page.evaluate('document.documentElement.scrollWidth<=innerWidth+1') and not errors,(width,theme,errors)
        count+=1;page.close()
    browser.close();print(f'{count}/8 preference browser scenes PASS')
