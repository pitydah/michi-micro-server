#!/usr/bin/env python3
"""Canonical shell cascade regression; optionally compare a previous stylesheet.
Actual HTML and JS, mocked API, no live server or cross-engine certification.
"""
import argparse, os
from pathlib import Path
from playwright.sync_api import sync_playwright
from test_webui_qh_shell import HTML, CSS, JS, CATALOG, SECTIONS, STATIC
from test_webui_qh_compat_browser import SETUP
PROPS=['display','position','visibility','overflow','width','height','minWidth','minHeight','paddingTop','paddingBottom','paddingLeft','paddingRight','marginTop','marginBottom','marginLeft','marginRight','fontFamily','fontSize','fontWeight','lineHeight','color','backgroundColor','backgroundImage','borderTopColor','borderTopWidth','borderRightColor','borderRightWidth','borderRadius','gap','boxShadow','textOverflow','gridTemplateColumns','flexDirection','zIndex','backdropFilter','transform','outlineColor','outlineWidth','outlineStyle','outlineOffset','opacity','filter','content']
SNAP='''props=>Array.from(document.querySelectorAll('body,body *')).filter(e=>e.getClientRects().length&&!['STYLE','SCRIPT'].includes(e.tagName)).map(e=>{const c=getComputedStyle(e),b=e.getBoundingClientRect();return [e.tagName,e.id,...[b.x,b.y,b.width,b.height].map(x=>Math.round(x*100)/100),...props.map(p=>c[p]),...(['.nav-item.active','.hero-dashboard'].some(s=>e.matches(s))?['::before','::after'].flatMap(p=>props.map(k=>getComputedStyle(e,p)[k])):[])]})'''
INVARIANTS='''()=>{const visible=e=>e.getClientRects().length&&getComputedStyle(e).visibility!=='hidden';const surfaces=[...document.querySelectorAll('.sidebar,.topbar,.now-playing,.mini-player,.modal,.toast')].filter(visible);const bad=surfaces.filter(e=>{const s=getComputedStyle(e);return s.backdropFilter!=='none'||s.boxShadow!=='none'}).map(e=>[e.id,e.className,getComputedStyle(e).backdropFilter,getComputedStyle(e).boxShadow]);return {bad,count:surfaces.length}}'''

def main():
 ap=argparse.ArgumentParser();ap.add_argument('--reference-css',type=Path);a=ap.parse_args()
 ref=a.reference_css.read_text()+'\n'+(STATIC/'hero-cat.css').read_text() if a.reference_css else None
 if ref is not None:assert ref!=CSS,'Reference must differ from candidate'
 count=compared=surfaces=0
 with sync_playwright() as p:
  b=p.chromium.launch(executable_path=os.environ.get('MICHI_CHROMIUM','/usr/bin/chromium'),args=['--no-sandbox'])
  for w,h in ((320,720),(390,844),(768,1024),(1024,768),(1280,800),(1440,900)):
   for theme in ('dark','light'):
    page=b.new_page(viewport={'width':w,'height':h},reduced_motion='reduce');errors=[];page.on('pageerror',lambda e:errors.append(str(e)));page.route('**/*',lambda r:r.abort());page.set_content(HTML);page.add_style_tag(content=CSS);page.evaluate("Object.defineProperty(window,'localStorage',{value:{getItem:()=>null,setItem:()=>{},removeItem:()=>{}}})");page.add_script_tag(content=JS);page.evaluate(SETUP,CATALOG)
    page.evaluate('''theme=>{document.documentElement.dataset.theme=theme;window.qhHomeAdmin=()=>AuthSession.state==='authenticated'&&AuthSession.user?.is_admin===true;['loadSettings','loadRoomGroups','loadEcosystemDevices','loadChains','loadDiagnostics','loadJobs','loadIntegrations','discoverDevices','startDevicePolling','checkUpdateStatus','loadPlaylists','loadHistory','loadSources','loadTracks','refreshHomeRoster','scheduleLivePairingRefresh'].forEach(n=>window[n]=()=>{});applyI18n();AuthSession.render();qhTogglePlayer(false);qhBindStaticActions();qhBindPlaylistEditor()}''',theme)
    def check(label):
     page.evaluate("()=>new Promise(resolve=>requestAnimationFrame(()=>requestAnimationFrame(resolve)))")
     nonlocal count,compared,surfaces
     if ref:
      # Snapshot both cascades in a single JS task: no timer or network callback
      # can replace the DOM between the two synchronous style/layout reads.
      before,after=page.evaluate('({ref,css,props})=>{const snap='+SNAP+';const style=document.querySelector("head style");style.textContent=ref;const before=snap(props);style.textContent=css;return [before,snap(props)]}',{'ref':ref,'css':CSS,'props':PROPS})
      assert before==after,(w,theme,label,[(x,y) for x,y in zip(before,after) if x!=y][:2],len(before),len(after));compared+=sum(len(row)-6 for row in before)
     state=page.evaluate(INVARIANTS);assert not state['bad'],(w,theme,label,state);assert state['count']>0;surfaces+=state['count'];count+=1
    for sec in SECTIONS:
     page.evaluate('showSection',sec);check(sec)
    page.evaluate("showSection('dashboard');qhTogglePlayer(true)");check('expanded-player');page.evaluate('qhTogglePlayer(false)')
    if w<768:page.locator('#mobile-menu-btn').click();check('mobile-drawer');page.keyboard.press('Escape')
    else:page.evaluate("document.body.classList.add('sidebar-collapsed')");check('collapsed-sidebar');page.evaluate("document.body.classList.remove('sidebar-collapsed')")
    page.evaluate("showModal('Fixture title','Fixture message','Confirm',()=>{})");check('confirmation-dialog')
    btn=page.locator('#modal-confirm-btn');btn.hover();assert btn.evaluate("e=>e.matches(':hover')&&getComputedStyle(e).transform==='none'");check('primary-hover');page.mouse.down();assert btn.evaluate("e=>e.matches(':active')&&getComputedStyle(e).transform==='none'");check('primary-active');page.mouse.up();page.evaluate('closeModal()');page.mouse.move(1,1)
    page.evaluate("openAuthModal()");check('authentication-dialog');page.evaluate('closeAuthModal(true)')
    page.evaluate("showSection('michilink')");page.evaluate('async()=>{await refreshHomeEnrollmentRequests();await loadPairingSessions()}');check('populated-home-pin')
    page.evaluate("showSection('playlists');qhOpenPlaylistEditor(null,$('#qh-playlist-new'))");check('playlist-editor');page.evaluate('qhResetPlaylistEditor()')
    page.evaluate("qhOpenTrackDetail({id:'11111111-1111-4111-8111-111111111111',title:'A long title '+ 'x'.repeat(70),artist:'Artist',album:'Album',duration_ms:120000})");check('track-detail');page.evaluate('closeTrackDetailModal()')
    page.evaluate("showToast('Fixture result',true);clearTimeout(qhToastTimer);clearTimeout(qhToastHideTimer)");check('error-toast')
    # Forced-colors palette stays platform-controlled; test real focus and hover cascade under this preference.
    page.emulate_media(forced_colors='active');check('forced-colors');page.emulate_media(forced_colors='none')
    assert not errors,errors;page.close();print(f'PASS cascade {w}px {theme}',flush=True)
  b.close()
 print(f'PASS {count} scenes; {surfaces} visible structural surface checks; {compared} reference property comparisons (reference supplied={bool(ref)})')
if __name__=='__main__':main()
