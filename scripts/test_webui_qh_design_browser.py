"""K18 populated visual and transport regressions; real DOM, mocked media/API."""
from pathlib import Path
import json, os
from playwright.sync_api import sync_playwright
from test_webui_qh_shell import HTML,CSS,JS,STATIC,CATALOG

SETUP='''({theme,catalog})=>{
  document.documentElement.dataset.theme=theme;_i18n=catalog;AuthSession.state='authenticated';AuthSession.user={username:'fixture'};
  ['loadSettings','loadRoomGroups','loadEcosystemDevices','loadChains','loadDiagnostics','loadJobs','loadIntegrations','discoverDevices','startDevicePolling','checkUpdateStatus','loadTracks','loadDashboard','loadCanonicalQueue','loadCanonicalPlaybackState'].forEach(n=>window[n]=()=>{});
  window.tracks=Array.from({length:10},(_,i)=>({id:`11111111-1111-4111-8111-${String(i).padStart(12,'0')}`,title:i===0?'A long song title for the populated responsive layout':'Track '+i,artist:'Example artist',album:'Example album',format:'FLAC',duration_ms:180000}));
  window.calls=[];window.qhPlayTrack=(track,queue)=>calls.push(['play',track.id]);window.qhAddToQueue=track=>calls.push(['queue',track.id]);window.qhToggleStar=track=>calls.push(['star',track.id]);
  qhCatalogState='ready';qhLibraryView={kind:'catalog',state:'ready'};State.allTracks=tracks;State.tracks=tracks;applyI18n();AuthSession.render();showSection('library');qhTogglePlayer(false);
}'''
MEDIA='''()=>{
  const a={currentTime:30,duration:180,volume:.6,src:'fixture-audio',getAttribute:n=>n==='src'?'fixture-audio':null,seekable:{length:1,start:()=>0,end:()=>180},paused:true};
  State.audio=a;State.currentTrack=tracks[1];BrowserPlayback.queue=tracks.slice();BrowserPlayback.currentTrack=tracks[1];BrowserPlayback.currentIndex=1;ServerPlayback.outputTarget='browser';
  window.jumpToQueueItem=async(pos,expected,index)=>{calls.push(['jump',pos,typeof expected==='string'?expected:expected.id,index??null]);return true;};
  qhTogglePlayer(true);qhTransportInit();
}'''

def main():
    scenes=0
    with sync_playwright() as p:
        exe=os.environ.get('MICHI_CHROMIUM','/usr/bin/chromium')
        browser=p.chromium.launch(executable_path=exe if Path(exe).exists() else None,args=['--no-sandbox'])
        for width,height in [(320,720),(390,844),(600,850),(768,1024),(1440,900)]:
            for theme in ('dark','light'):
                page=browser.new_page(viewport={'width':width,'height':height},reduced_motion='reduce');page.set_default_timeout(5000)
                errors=[];page.on('pageerror',lambda e:errors.append(str(e)));page.route('**/*',lambda r:r.abort());page.set_content(HTML);page.add_style_tag(content=CSS)
                page.evaluate("Object.defineProperty(window,'localStorage',{value:{getItem:()=>null,setItem:()=>{},removeItem:()=>{}}})");page.add_script_tag(content=JS);page.evaluate(SETUP,{'theme':theme,'catalog':CATALOG})
                row=page.locator('#library-table tbody tr').first;more=row.locator('[data-qh-track-action="more"]');play=row.locator('[data-qh-track-action="play"]');queue=row.locator('[data-qh-track-action="queue"]');fav=row.locator('[data-qh-track-action="favorite"]')
                assert play.is_visible() and play.bounding_box()['width']>=44 and play.bounding_box()['height']>=44
                if width<=600:
                    assert row.bounding_box()['height']<=100,(width,theme,row.bounding_box())
                    assert more.is_visible() and not fav.is_visible() and not queue.is_visible()
                    more.click();assert fav.is_visible() and queue.is_visible() and more.get_attribute('aria-expanded')=='true'
                    fav.click();assert page.evaluate('calls.at(-1)')==['star','11111111-1111-4111-8111-000000000000']
                    queue.focus();page.evaluate('qhRenderLibrary()');assert queue.evaluate('e=>e===document.activeElement') and more.get_attribute('aria-expanded')=='true'
                    page.keyboard.press('Escape');assert not queue.is_visible() and more.evaluate('e=>e===document.activeElement')
                    assert row.locator('.qh-song-compact-duration').is_visible()
                else:
                    assert not more.is_visible() and fav.is_visible() and queue.is_visible()
                    assert not row.locator('.qh-song-compact-duration').is_visible()
                assert page.locator('#library-table').evaluate('e=>e.scrollWidth<=e.clientWidth+1')
                # Local transport, actual native controls; no media resource is opened.
                page.evaluate(MEDIA)
                previous=page.locator('#qh-now-playing [data-qh-step="-1"]');next_=page.locator('#qh-now-playing [data-qh-step="1"]');seek=page.locator('#qh-player-seek');vol=page.locator('#qh-player-volume')
                assert previous.is_enabled() and next_.is_enabled();previous.click();assert page.evaluate('calls.at(-1).slice(0,2)')==['jump',0]
                next_.click();assert page.evaluate('calls.at(-1).slice(0,2)')==['jump',2]
                assert seek.is_visible() and seek.is_enabled() and vol.is_visible() and vol.input_value()=='60'
                seek.evaluate("e=>{e.value='90';e.dispatchEvent(new Event('input',{bubbles:true}));e.dispatchEvent(new Event('change',{bubbles:true}))}")
                assert page.evaluate('State.audio.currentTime')==90
                vol.evaluate("e=>{e.value='37';e.dispatchEvent(new Event('input',{bubbles:true}));e.dispatchEvent(new Event('change',{bubbles:true}))}")
                assert page.evaluate('State.audio.volume')==.37
                # No stale write after track replacement during an interaction.
                seek.evaluate("e=>{e.value='120';e.dispatchEvent(new Event('input',{bubbles:true}))}")
                page.evaluate('State.currentTrack=tracks[2];qhTransportRefresh()');seek.evaluate("e=>e.dispatchEvent(new Event('change',{bubbles:true}))")
                assert page.evaluate('State.audio.currentTime')==90
                # A pointer drag can deliver additional input after a source change.
                # The old gesture must never rebind to the newly selected track.
                seek.evaluate("e=>{e.dispatchEvent(new PointerEvent('pointerdown',{pointerId:1,bubbles:true}));e.value='110';e.dispatchEvent(new Event('input',{bubbles:true}))}")
                page.evaluate('State.currentTrack=tracks[3];qhTransportRefresh()')
                seek.evaluate("e=>{e.value='130';e.dispatchEvent(new Event('input',{bubbles:true}));e.dispatchEvent(new PointerEvent('pointerup',{pointerId:1,bubbles:true}));e.dispatchEvent(new Event('change',{bubbles:true}))}")
                assert page.evaluate('State.audio.currentTime')==90, 'stale drag rebound to new track'
                # A fresh pointer gesture is still allowed to commit.
                seek.evaluate("e=>{e.dispatchEvent(new PointerEvent('pointerdown',{pointerId:2,bubbles:true}));e.value='65';e.dispatchEvent(new Event('input',{bubbles:true}));e.dispatchEvent(new PointerEvent('pointerup',{pointerId:2,bubbles:true}));e.dispatchEvent(new Event('change',{bubbles:true}))}")
                assert page.evaluate('State.audio.currentTime')==65
                # Keyboard interaction has its own intent and can commit on native change.
                seek.focus();seek.press('ArrowRight');assert page.evaluate('State.audio.currentTime')>65
                # No-op pointer release must not freeze observed progress.
                seek.evaluate("e=>{e.dispatchEvent(new PointerEvent('pointerdown',{pointerId:3,bubbles:true}));e.dispatchEvent(new PointerEvent('pointerup',{pointerId:3,bubbles:true}))}")
                page.evaluate('State.audio.currentTime=70;qhTransportRefresh()');assert seek.input_value()=='70'
                # A source replacement during a volume gesture must also fail closed.
                vol.evaluate("e=>{e.dispatchEvent(new PointerEvent('pointerdown',{pointerId:4,bubbles:true}));e.value='50';e.dispatchEvent(new Event('input',{bubbles:true}))}")
                page.evaluate('State.currentTrack=tracks[4];qhTransportRefresh()')
                vol.evaluate("e=>{e.value='80';e.dispatchEvent(new Event('input',{bubbles:true}));e.dispatchEvent(new PointerEvent('change',{bubbles:true}))}")
                assert page.evaluate('State.audio.volume')==.37
                # Cancellation must not rebind a subsequent late event.
                vol.evaluate("e=>{e.dispatchEvent(new PointerEvent('pointerdown',{pointerId:5,bubbles:true}));e.value='55';e.dispatchEvent(new Event('input',{bubbles:true}));e.dispatchEvent(new PointerEvent('pointercancel',{pointerId:5,bubbles:true}));e.value='85';e.dispatchEvent(new Event('input',{bubbles:true}));e.dispatchEvent(new Event('change',{bubbles:true}))}")
                assert page.evaluate('State.audio.volume')==.37
                vol.focus();vol.press('ArrowRight');assert page.evaluate('State.audio.volume')>.37
                # Unknown/infinite media and remote authority expose no false local controls.
                page.evaluate('State.audio.duration=Infinity;qhTransportRefresh()');assert not seek.is_visible()
                page.evaluate("ServerPlayback.outputTarget='server';ServerPlayback.playing=true;ServerPlayback.track_id=tracks[1].id;qhQueueSnapshot={id:'queue-fixture',version:3,boot:'boot-fixture',index:1,items:tracks.map((t,i)=>({id:'item'+i,track_id:t.id,position:i}))};qhTransportRefresh()")
                assert not vol.is_visible() and not seek.is_visible() and next_.is_enabled();next_.click();assert page.evaluate('calls.at(-1)')==['jump',2,'queue-fixture',1]
                page.evaluate('qhQueueSnapshot.version=undefined;qhTransportRefresh()');assert next_.is_disabled()
                page.evaluate("AuthSession.state='anonymous';qhTransportRefresh()");assert previous.is_disabled() and next_.is_disabled() and not vol.is_visible()
                assert not errors,(width,theme,errors)
                scenes+=1;page.close()
        browser.close()
    print(f'PASS {scenes} K18 populated visual/transport fixtures; simulated media and queue dispatch, no real audio or server')
if __name__=='__main__':main()
