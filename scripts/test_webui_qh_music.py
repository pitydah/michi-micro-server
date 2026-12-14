"""Offline interaction regressions on the actual patched WebUI (mock API, no audio)."""
from test_webui_qh_shell import HTML, CSS, JS, CATALOG
from playwright.sync_api import sync_playwright
from pathlib import Path
import os
A='11111111-1111-4111-8111-111111111111'
B='22222222-2222-4222-8222-222222222222'
P='33333333-3333-4333-8333-333333333333'

def main():
    count=0
    with sync_playwright() as p:
        exe=os.environ.get('MICHI_CHROMIUM','/usr/bin/chromium')
        browser=p.chromium.launch(executable_path=exe if Path(exe).exists() else None,args=['--no-sandbox'])
        for width in (320,390,768,1440):
            for theme in ('dark','light'):
                page=browser.new_page(viewport={'width':width,'height':900},reduced_motion='reduce')
                errors=[];page.on('pageerror',lambda e:errors.append(str(e)))
                page.route('**/*',lambda route:route.abort());page.set_content(HTML);page.add_style_tag(content=CSS)
                page.evaluate("Object.defineProperty(window,'localStorage',{value:{getItem:()=>null,setItem:()=>{},removeItem:()=>{}}})")
                page.add_script_tag(content=JS)
                page.evaluate('''({theme,catalog,A,B,P})=>{
                    document.documentElement.dataset.theme=theme;_i18n=catalog;AuthSession.state='authenticated';AuthSession.user={username:'fixture'};
                    ['loadSettings','loadRoomGroups','loadEcosystemDevices','loadChains','loadDiagnostics','loadJobs','loadIntegrations','discoverDevices','startDevicePolling','checkUpdateStatus'].forEach(n=>window[n]=()=>{});
                    window.a={id:A,title:'First track with a very long title '+ 'x'.repeat(50),artist:'Artist A',album:'Album A',duration_ms:123000,format:'FLAC',starred:false,rating:0};window.b={id:B,title:'Second track',artist:'Artist B',duration_ms:91000,starred:false,rating:0};window.pid=P;
                    window.calls=[];window.requests={};MichiAPI.tracks=async()=>({tracks:[{...a},{...b}]});MichiAPI.search=q=>new Promise(resolve=>requests[q]=resolve);MichiAPI.playlistTracks=async id=>({playlist:{id},tracks:[{...b}]});MichiAPI.playlists=async()=>({playlists:[{id:P,name:"O'Connor <demo>",track_count:1}]});MichiAPI.dashboard=async()=>({library:{tracks:0,albums:0,artists:0}});
                    window.qhPlayTrack=(track,queue)=>calls.push(['play',track.id,queue.map(x=>x.id)]);window.qhAddToQueue=track=>calls.push(['queue',track.id]);MichiAPI.starTrack=async(id,next)=>calls.push(['star',id,next]);MichiAPI.rateTrack=async(id,rate)=>calls.push(['rate',id,rate]);MichiAPI.track=async id=>({...a,id,starred:true,rating:3});applyI18n();AuthSession.render();
                }''',{'theme':theme,'catalog':CATALOG,'A':A,'B':B,'P':P})
                page.evaluate('loadDashboard()');assert page.locator('#qh-dashboard-setup').is_visible()
                page.evaluate('loadTracks()');page.evaluate("showSection('library')")
                assert page.locator('#library-table tbody tr').count()==2
                assert page.locator('#library-table').evaluate('e=>e.scrollWidth<=e.clientWidth+1'),(width,theme,'music overflow')
                # Snapshot rows remain bound to the original identity, even after the mutable view changes.
                page.evaluate('State.tracks=[b,a]')
                page.locator(f'#library-table [data-track-id="{A}"] button[aria-label="Play"]').click()
                assert page.evaluate('calls.at(-1)')==['play',A,[A,B]]
                row=page.locator(f'#library-table [data-track-id="{A}"]')
                more=row.locator('[data-qh-track-action="more"]')
                queue=row.locator('button[aria-label="Add to queue"]')
                if width<=600:
                    assert more.is_visible() and more.get_attribute('aria-expanded')=='false'
                    assert not queue.is_visible()
                    more.focus();page.keyboard.press('Enter')
                    assert more.get_attribute('aria-expanded')=='true' and queue.is_visible()
                    queue.focus();page.keyboard.press('Escape')
                    assert more.get_attribute('aria-expanded')=='false' and more.evaluate('e=>e===document.activeElement')
                    more.click()
                else:
                    assert not more.is_visible() and queue.is_visible()
                queue.click()
                assert page.evaluate('calls.at(-1)')==['queue',A]
                page.locator(f'#library-table [data-track-id="{A}"] .qh-song-details').click()
                assert page.locator('#track-detail-modal').is_visible() and page.evaluate('qhDetailTrackId')==A
                page.locator('#td-modal-body .star-btn').nth(2).click();page.wait_for_function("calls.some(x=>x[0]==='rate') && document.querySelectorAll('#td-modal-body .star-btn[aria-pressed=true]').length===3")
                page.keyboard.press('Escape');assert not page.locator('#track-detail-modal').is_visible()
                # New search wins; refresh never overwrites it, and dashboard stays catalog-bound.
                page.evaluate("window.first=handleSearch('first');window.second=handleSearch('second');requests.second({tracks:[b]})")
                page.wait_for_function("State.tracks[0]?.id===b.id")
                page.evaluate('requests.first({tracks:[a]});first');assert page.evaluate('State.tracks[0].id')==B
                page.evaluate('loadTracks()');assert page.evaluate('State.tracks[0].id')==B
                assert page.locator('#tracks-table tbody tr').count()==2
                page.locator('#qh-library-back').click();assert page.locator('#library-table tbody tr').count()==2
                # Playlist card names are text, not executable JS; opening one doesn't alter dashboard rows.
                page.evaluate("showSection('playlists')");page.locator('#playlists-list .qh-playlist-open').click();page.wait_for_function("qhLibraryView.kind==='playlist'&&qhLibraryView.state==='ready'")
                assert page.evaluate('State.tracks[0].id')==B and page.locator('#tracks-table tbody tr').count()==2
                # Empty search differs from empty catalog; errors differ from both.
                page.evaluate("window.none=handleSearch('none');requests.none({tracks:[]});none")
                assert 'No matching songs' in page.locator('#library-table').inner_text()
                page.evaluate("window.bad=handleSearch('bad');requests.bad({bad:true});bad")
                assert page.locator('#library-table button').inner_text()=='Retry'
                # Visual picker lives in the single Playlists composer and uses the canonical ID textarea.
                assert page.locator('#sync-playlist-name').count()==0,'TC07: duplicate Settings playlist input must be removed'
                assert page.locator('#stab-library #settings-file-input').count()==0,'TC07: upload input must live exclusively in Transfer Center'
                assert page.locator('#qh-transfer-center-panel #settings-file-input').count()==1
                assert page.locator('#page-playlists #qh-playlist-editor #qh-playlist-picker').count()==1
                page.evaluate("showSection('playlists');qhOpenPlaylistComposerWithSongs();qhLoadPlaylistPicker()")
                page.locator('#qh-playlist-picker input').first.check();assert page.locator('#sync-playlist-tracks').input_value()==A
                page.locator('#qh-playlist-picker input').last.check();assert page.locator('#sync-playlist-tracks').input_value()==A+'\n'+B
                page.locator('#qh-playlist-picker input').first.uncheck();assert page.locator('#sync-playlist-tracks').input_value()==B
                page.locator('#qh-playlist-cancel').click()
                # Smart creation: the backend's attempted count can differ from persisted contents.
                page.evaluate("""()=>{MichiAPI.smartPlaylist=async()=>({playlist:{id:pid},tracks_added:2});MichiAPI.playlistTracks=async id=>({playlist:{id},tracks:[b]});showSection('playlists');switchPlaylistTab('smart');}""")
                page.locator('#smart-name').fill('Intelligent list');page.locator('#qh-smart-create').click()
                page.wait_for_function("document.querySelector('#qh-smart-result').textContent.includes('could not be verified')")
                assert page.locator('#smart-name').input_value()==''
                # History: missing statistics are unknown, not zero; pagination is bound to the requested page.
                page.evaluate("""()=>{MichiAPI.history=async({offset})=>({history:offset?[]:[{title:'Played A',artist:'Artist A',played_at:'2026-11-29T12:00:00Z'}],total:51});MichiAPI.historyStats=async()=>({total:51});showSection('history');}""")
                page.wait_for_function("document.querySelector('#history-table tbody tr')!==null")
                assert page.locator('#history-stats .stat-value').all_text_contents()==['51','—','—','—','—']
                page.locator('#history-pagination button').last.click();page.wait_for_function("document.querySelector('#history-table').textContent.includes('No play history')")
                assert page.locator('#history-pagination button').first.inner_text()=='Previous'
                page.evaluate("MichiAPI.history=async()=>({broken:true});loadHistory()")
                assert page.locator('#history-table button').inner_text()=='Retry'
                # Broadcast: preserve literal names, explicit partial results, cancellation and stale episode requests.
                page.evaluate("""()=>{MichiAPI.sources=async()=>({sources:[{id:pid,name:"Podcast 'A' <demo>",stream_type:'podcast',enabled:true}]});MichiAPI.sourceEpisodes=id=>new Promise(resolve=>window.episodeReply=resolve);MichiAPI.addSource=async()=>({source:{id:pid},feed_status:'fetch_failed',episodes_imported:0});MichiAPI.deleteSource=async id=>{calls.push(['delete-source',id]);return {status:'deleted'}};showSection('broadcast');}""")
                page.locator('#sources-list .qh-source-card button').first.click();assert page.locator('#episode-view').is_visible()
                page.locator('#episode-view button').first.click();page.evaluate('episodeReply({episodes:[{id:a.id,title:"Old episode"}]})')
                assert not page.locator('#episode-view').is_visible() and page.locator('#episodes-list').inner_text()==''
                page.locator('#source-url-input').fill('https://example.test/feed');page.locator('#qh-add-source').click();page.wait_for_function("document.querySelector('#source-add-result').dataset.state==='warning'")
                page.locator('#sources-list .qh-source-card button').last.click();assert page.locator('#modal-overlay').is_visible()
                page.locator('#modal-overlay [data-i18n="common.cancel"]').click();assert not page.evaluate("calls.some(x=>x[0]==='delete-source')")
                page.locator('#sources-list .qh-source-card button').last.click();page.locator('#modal-confirm-btn').click();page.wait_for_function("calls.some(x=>x[0]==='delete-source')")
                assert page.evaluate("calls.find(x=>x[0]==='delete-source')")==['delete-source',P]
                # Pending protected responses cannot restore the old view after logout.
                page.evaluate("window.late=handleSearch('late');AuthSession.state='anonymous';teardownProtected();requests.late({tracks:[a]});late")
                assert page.evaluate('State.tracks.length')==0
                assert page.locator('#sync-playlist-tracks').input_value()==''
                assert not errors,(width,theme,errors)
                page.close();count+=1
        browser.close()
    print(f'PASS {count} populated musical interaction fixtures (mock API; no audio)')

if __name__=='__main__':main()
