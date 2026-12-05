#!/usr/bin/env python3
"""Live/scan catalog invalidation, bounded reads, session ownership and stable DOM."""
import os
from pathlib import Path
from playwright.sync_api import sync_playwright
from test_webui_qh_shell import HTML,CSS,JS,CATALOG
from test_webui_qh_lifecycle import SETUP
FIXTURE=r'''async cat=>{
 _i18n=cat;AuthSession.state='authenticated';AuthSession.user={id:'fixture',username:'fixture'};
 showSection('library');
 window.total=100000;window.requests=[];window.dashboardReads=0;window.pending=[];window.mode='normal';window.version=0;
 window.track=i=>({id:'11111111-1111-4111-8111-'+String(i).padStart(12,'0'),title:'Track '+i+(version&&i===205?' edited':''),artist:'Artist',album:'Album',format:'FLAC',duration_ms:180000,starred:false,rating:0});
 window.response=(offset,limit=101)=>({tracks:Array.from({length:Math.min(limit,Math.max(0,total-offset))},(_,j)=>track(offset+j))});
 MichiAPI.tracks=async({offset,limit})=>{check(limit===101&&offset>=0,'unbounded read');requests.push(offset);if(mode==='hold'){const d=defer();pending.push({offset,...d});return d.promise}if(mode==='error'&&offset>0)throw Error('offline');if(mode==='duplicate'&&offset>0)return {tracks:[track(offset),track(offset)]};if(mode==='overlap'&&offset>0)return {tracks:[track(0)]};return response(offset,limit)};
 MichiAPI.dashboard=async()=>{dashboardReads++;return {library:{tracks:total,albums:1,artists:1}}};MichiAPI.scan=async()=>({status:'ok',scanned:total,saved:0});MichiAPI.search=async()=>({tracks:[track(600)]});
 MichiAPI.playlistTracks=async id=>({playlist:{id},tracks:[track(700)]});
 window.host=$('#library-table');window.dash=$('#tracks-table');window.row=()=>host.querySelector('tbody tr');window.pageIs=offset=>check(qhCatalogOffset===offset&&row()?.dataset.trackId===track(offset).id,'page identity changed');
 window.releaseAll=()=>{const entries=pending.splice(0);for(const d of entries)d.resolve(response(d.offset))};
 window.refresh=()=>typeof qhRefreshCatalog==='function'?qhRefreshCatalog():loadTracks();
 window.event=()=>State.eventWs.onmessage({data:JSON.stringify({type:'scan_completed'})});
 await loadTracks();await loadTracks(200,true);pageIs(200);setupLiveEvents();requests.length=0;
}'''
CASES={
 'websocket event retains active page and unchanged DOM':r'''async()=>{const a=row(),b=dash.firstElementChild;event();await drain();pageIs(200);check(row()===a&&dash.firstElementChild===b,'unchanged rows replaced');check(requests.join(',')==='0,200','expected two bounded reads');}''',
 'scan receipt refreshes changed active row and keeps focus':r'''async()=>{const d=dash.firstElementChild;const btn=host.querySelector('tr[data-track-id="'+track(205).id+'"] .qh-song-details');btn.focus();version=1;await handleScan();pageIs(200);check(host.textContent.includes('Track 205 edited'),'changed metadata missing');check(dash.firstElementChild===d,'unchanged dashboard rebuilt');check(document.activeElement.closest('tr')?.dataset.trackId===track(205).id,'focus lost');check(requests.join(',')==='0,200','scan reads');}''',
 'burst coalesces into one trailing refresh':r'''async()=>{mode='hold';const before=dashboardReads;const p=refresh();for(let i=0;i<100;i++)event();check(requests.join(',')==='0,200'&&dashboardReads===before+1,'burst created overlapping requests');mode='normal';releaseAll();await p;pageIs(200);check(requests.join(',')==='0,200,0,200'&&dashboardReads===before+2,'burst not coalesced');}''',
 'refresh queued behind pending navigation':r'''async()=>{mode='hold';const turn=loadTracks(300,true);const p=refresh();check(requests.join(',')==='300','refresh interrupted navigation');mode='normal';releaseAll();await turn;await p;pageIs(300);check(requests.join(',')==='300,0,300','refresh did not follow latest page');}''',
 'navigation wins over in-flight refresh':r'''async()=>{mode='hold';const p=refresh();check(pending.length===2,'two reads missing');mode='normal';await loadTracks(300,true);pageIs(300);releaseAll();await p;pageIs(300);check(requests.join(',')==='0,200,300,0,300','obsolete read not reconciled');}''',
 'refresh preserves search and playlist selection':r'''async()=>{await handleSearch('fixture');const a=row();version=1;await refresh();check(qhLibraryView.kind==='search'&&row()===a&&row().dataset.trackId===track(600).id,'search overwritten');await openPlaylistTracks(track(900).id,'Fixture');const b=row();await refresh();check(qhLibraryView.kind==='playlist'&&row()===b&&row().dataset.trackId===track(700).id,'playlist overwritten');qhReturnCatalog();pageIs(200);check(host.textContent.includes('Track 205 edited'),'updated cached page missing');}''',
 'shrink of active page falls back to verified first page':r'''async()=>{total=75;await refresh();pageIs(0);check(State.tracks.length===75&&!qhCatalogHasNext&&State.allTracks.length===75,'shrink incorrect');check(requests.join(',')==='0,200','shrink triggered unbounded walk');total=0;await refresh();check(!State.tracks.length&&!State.allTracks.length&&!qhCatalogHasNext,'empty catalog not confirmed');}''',
 'failed or inconsistent pair retains confirmed rows and exposes error':r'''async()=>{const a=row(),b=dash.firstElementChild;for(const failure of ['error','duplicate','overlap']){mode=failure;check(await refresh()===false,'false success');pageIs(200);check(row()===a&&dash.firstElementChild===b&&qhCatalogRefreshStale,'discarded valid data or error hidden');check($('#library-meta').textContent.includes(t('common.error'))&&$('#tracks-count').textContent.includes(t('common.error')),'stale status not shown')}mode='normal';check(await refresh()===true&&!qhCatalogRefreshStale,'recovery failed');}''',
 'logout invalidates refresh without waiting for obsolete transport':r'''async()=>{mode='hold';const p=refresh();const old=pending.splice(0);AuthSession.state='anonymous';teardownProtected();check(await p===false&&qhCatalogRefreshOwner===null,'old refresh retained');AuthSession.state='authenticated';mode='normal';await loadTracks();await loadTracks(400,true);mode='hold';const fresh=refresh();for(const d of old)d.resolve(response(d.offset));await drain();check(qhCatalogRefreshOwner&&pending.length===2,'old completion consumed new owner');mode='normal';releaseAll();await fresh;pageIs(400);check(qhCatalogRefreshOwner===null,'new owner leaked');}''',
 'confirmed mutation invalidates older refresh snapshot':r'''async()=>{mode='hold';const p=refresh();const old=pending.splice(0);const next={...track(205),starred:true,rating:4};qhMergeTrack(next);check(State.tracks.find(x=>x.id===next.id).starred,'merge missing');for(const d of old)d.resolve(response(d.offset));await drain();check(State.tracks.find(x=>x.id===next.id).starred&&pending.length===2,'old refresh overwrote confirmed mutation');for(const d of pending.splice(0)){const r=response(d.offset);r.tracks=r.tracks.map(x=>x.id===next.id?next:x);d.resolve(r)}await p;check(State.tracks.find(x=>x.id===next.id).rating===4,'confirmed update lost');}''',
}
def main():
 baseline=os.environ.get('MICHI_QH_REFRESH_BASELINE');source=Path(baseline).read_text() if baseline else JS
 # Baseline only executes the two existing event entry points, not missing new helpers.
 cases=list(CASES.items())[:2] if baseline else list(CASES.items());failed=[];count=0
 with sync_playwright() as p:
  browser=p.chromium.launch(executable_path=os.environ.get('MICHI_CHROMIUM','/usr/bin/chromium'),args=['--no-sandbox'])
  for width,theme in [(390,'dark'),(1440,'light')]:
   for name,case in cases:
    page=browser.new_page(viewport={'width':width,'height':850},reduced_motion='reduce');errors=[];page.on('pageerror',lambda e:errors.append(str(e)));page.route('**/*',lambda r:r.abort());page.set_content(HTML);page.add_style_tag(content=CSS);page.evaluate(SETUP);page.add_script_tag(content=source);page.evaluate('(theme)=>document.documentElement.dataset.theme=theme',theme);page.evaluate(FIXTURE,CATALOG)
    try:
     page.evaluate(case);assert not errors,errors;count+=1;print('PASS',width,name,flush=True)
    except Exception as e:
     failed.append((width,name));print('FAIL',width,name,str(e).splitlines()[0],flush=True)
    finally:page.close()
  browser.close()
 print(f'{count}/{len(cases)*2} catalog refresh cases; virtual 100k rows; API/socket mock, real Chromium DOM',flush=True)
 if failed:raise SystemExit(1)
if __name__=='__main__':main()
