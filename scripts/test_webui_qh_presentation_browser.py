#!/usr/bin/env python3
"""K18 populated dynamic presentation, local font fallback and root text scaling."""
import os,re
from playwright.sync_api import sync_playwright
from test_webui_qh_shell import HTML,CSS,JS
from test_webui_qh_compat_browser import SETUP,CATS

def main():
 assert not re.search(r'\sstyle\s*=',HTML) and 'style="' not in JS
 assert not re.search(r'\.style\.(?:fontSize|fontFamily|fontWeight)\s*=',JS)
 assert len(re.findall(r'\.style\.cssText\s*=',JS))==1 # clipboard transient only
 cases=refresh_cases=0
 with sync_playwright() as p:
  b=p.chromium.launch(executable_path=os.environ.get('MICHI_CHROMIUM','/usr/bin/chromium'),args=['--no-sandbox'])
  for w,scale in ((320,100),(390,100),(1440,200)):
   for theme in ('dark','light'):
    page=b.new_page(viewport={'width':w,'height':900},reduced_motion='reduce');errors=[];page.on('pageerror',lambda e:errors.append(str(e)));page.route('**/*',lambda r:r.abort());page.set_content(HTML);page.add_style_tag(content=CSS);page.evaluate("Object.defineProperty(window,'localStorage',{value:{getItem:()=>null,setItem:()=>{},removeItem:()=>{}}})");page.add_script_tag(content=JS);page.evaluate(SETUP,CATS['de'])
    page.evaluate('''({theme,scale})=>{document.documentElement.dataset.theme=theme;document.documentElement.style.fontSize=scale+'%';document.documentElement.style.setProperty('--qh-font','__missing_michi_font__,system-ui,sans-serif');_currentLang='de';document.documentElement.lang='de';window.qhHomeAdmin=()=>AuthSession.state==='authenticated'&&AuthSession.user?.is_admin===true;['loadSettings','loadRoomGroups','loadEcosystemDevices','loadChains','loadDiagnostics','loadJobs','loadIntegrations','discoverDevices','startDevicePolling','checkUpdateStatus','loadPlaylists','loadHistory','loadSources','loadTracks','refreshHomeRoster'].forEach(n=>window[n]=()=>{});applyI18n();AuthSession.render();qhTogglePlayer(false);qhBindStaticActions();qhBindPlaylistEditor()}''',{'theme':theme,'scale':scale})
    # Layout is a snapshot test, not the live-refresh scheduler test. Cancel
    # the navigation-triggered timer in the same task as showSection, then
    # explicitly exercise the real refresh/render functions twice. Otherwise
    # Chromium may detach a resolved element between locator resolution and
    # bounding_box(), depending on runner load. No production timer changes.
    page.evaluate("async()=>{showSection('michilink');clearTimeout(qhSectionTimer);qhSectionTimer=null;_liveRefreshCoordinator.reset();await refreshHomeEnrollmentRequests();await loadPairingSessions()}")
    def check_pairing_layout():
     # All measurements refer to a single DOM generation. Missing/hidden
     # controls fail immediately; no retries or relaxed touch-target criteria.
     state=page.evaluate('''()=>{const selectors=['.qh-enrollment-card','.pin-session-card','.qh-pin-info','.qh-pin-actions','[data-home-enroll-approve]','[data-pin-cancel-session]','.qh-pin-meta'];return selectors.map(sel=>{const e=document.querySelector(sel);if(!e)return {sel,missing:true};const r=e.getBoundingClientRect(),c=getComputedStyle(e);return {sel,visible:e.isConnected&&r.width>0&&r.height>0&&c.visibility==='visible',height:r.height,scroll:e.scrollWidth,client:e.clientWidth,font:parseFloat(c.fontSize)}})}''')
     for row in state:assert row.get('visible'),(w,scale,theme,row)
     for row in state[:4]:assert row['scroll']<=row['client']+1,(w,scale,theme,row)
     for row in state[4:6]:assert row['height']>=44,(w,scale,theme,row)
     assert abs(state[6]['font']-12*scale/100)<.1,(w,scale,theme,state[6])
    check_pairing_layout()
    # K20.2 / R03: A second authentic render MUST reconcile keyed controls by
    # stable identity (preserving node/focus stability) while still applying fresh
    # API data, purging removed/terminal items, and meeting every layout assertion.
    reconciled=page.evaluate("async()=>{const a=$('[data-home-enroll-approve]'),p=$('[data-pin-cancel-session]');await refreshHomeEnrollmentRequests();await loadPairingSessions();return !!a&&!!p&&a.isConnected&&p.isConnected&&$('[data-home-enroll-approve]')===a&&$('[data-pin-cancel-session]')===p}")
    assert reconciled,(w,scale,theme,'refresh did not preserve keyed controls by identity')
    check_pairing_layout();refresh_cases+=1
    page.evaluate("showSection('playlists');qhOpenPlaylistEditor(null,$('#qh-playlist-new'))")
    form=page.locator('#qh-playlist-editor');assert form.is_visible();assert form.evaluate('e=>e.scrollWidth<=e.clientWidth+1'),(w,scale,theme,'form')
    assert page.locator('#qh-playlist-name').evaluate('e=>e.getBoundingClientRect().width<=e.closest("form").clientWidth')
    page.evaluate("qhResetPlaylistEditor();qhOpenTrackDetail({id:'11111111-1111-4111-8111-111111111111',title:'Very long title '+ 'x'.repeat(120),artist:'Artist',album:'Album',duration_ms:120000,content_hash:'a'.repeat(64)})")
    detail=page.locator('#td-modal-body');assert detail.is_visible();assert detail.evaluate('e=>e.scrollWidth<=e.clientWidth+1'),(w,scale,theme,'detail',detail.evaluate('e=>[e.scrollWidth,e.clientWidth]'))
    stars=page.locator('#td-modal-body .star-btn').evaluate_all('els=>els.map(e=>{const r=e.getBoundingClientRect();return [r.width,r.height,e.isConnected]})');assert len(stars)==5 and all(x>=44 and y>=44 and connected for x,y,connected in stars),(w,scale,theme,stars)
    assert page.locator('.qh-detail-title').evaluate('e=>parseFloat(getComputedStyle(e).fontSize)')==17*scale/100
    assert not errors,errors;cases+=1;page.close();print(f'PASS populated PIN/Home, playlist form, track details: {w}px {scale}% {theme}',flush=True)
  b.close()
 print(f'PASS {cases} populated presentation scenarios; {refresh_cases} explicit DOM replacement scenarios; missing Inter fallback, real Chromium, mocked API')
if __name__=='__main__':main()
