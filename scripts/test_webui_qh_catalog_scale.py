#!/usr/bin/env python3
"""Bounded virtual catalog and frontend timing, no real server/storage benchmark.
Baseline override is for comparative evidence only; full runner clears it.
"""
import json, os, math, statistics
from pathlib import Path
from playwright.sync_api import sync_playwright
from test_webui_qh_shell import HTML,CSS,JS,CATALOG
from test_webui_qh_lifecycle import SETUP

SCENE=r'''async ({size,cat})=>{
  _i18n=cat;AuthSession.state='authenticated';AuthSession.user={id:'fixture',username:'fixture'};
  showSection('library');
  const id=i=>'11111111-1111-4111-8111-'+String(i).padStart(12,'0');
  const track=i=>({id:id(i),title:'Track '+i,artist:'Artist '+i%31,album:'Album '+i%100,format:'FLAC',duration_ms:180000,starred:false,rating:0});
  const requests=[],played=[],timings=[];let mode='normal',release;
  MichiAPI.tracks=async ({limit,offset})=>{requests.push({limit,offset});check(limit===101&&offset>=0,'unbounded catalog request');if(mode==='error')throw Error('offline');if(mode==='duplicate')return {tracks:[track(offset),track(offset)]};if(mode==='late')return new Promise(r=>release=r);return {tracks:Array.from({length:Math.min(limit,Math.max(0,size-offset))},(_,j)=>track(offset+j))}};
  MichiAPI.search=async()=>({tracks:Array.from({length:205},(_,j)=>track(size-205+j))});
  window.qhPlayTrack=(tr,q)=>played.push({id:tr.id,ids:q.map(x=>x.id)});
  const host=$('#library-table'),dash=$('#tracks-table');const row=()=>host.querySelector('tbody tr');
  const checkPage=offset=>{const expected=Math.min(100,size-offset);check(qhCatalogOffset===offset&&host.querySelectorAll('tbody tr').length===expected&&row()?.dataset.trackId===id(offset),'page identity/size');check(State.allTracks.length===100&&State.allTracks[0].id===id(0)&&State.tracks.length<=100,'catalog retention exceeded');check(dash.querySelectorAll('tbody tr').length===100,'dashboard not first page');};
  await loadTracks();checkPage(0);check(host.getClientRects().length>0&&host.offsetHeight>0,'benchmark library not visible');
  const firstDashboard=dash.firstElementChild;let rebuilds=0;
  const original=renderTracks;window.renderTracks=function(tr,table,...args){if(table==='tracks-table')rebuilds++;return original(tr,table,...args)};
  const offsets=[100,200,300,400,Math.floor(size/200)*100,Math.floor(size/100-1)*100,Math.floor(size/100-2)*100,500];
  for(const offset of offsets.slice(0,5)){await loadTracks(offset,true);void host.offsetHeight;checkPage(offset);}
  rebuilds=0;
  for(const offset of [...offsets,...offsets,...offsets,...offsets]){const now=performance.now();await loadTracks(offset,true);void host.offsetHeight;timings.push(performance.now()-now);checkPage(offset);}
  const pageRebuilds=rebuilds;
  const last=Math.floor(size/100-1)*100;await loadTracks(last,true);checkPage(last);check(!qhCatalogHasNext,'last page next should be disabled');
  const before=requests.length;await qhPageLibrary(1);check(requests.length===before,'read beyond last page');await qhPageLibrary(-1);checkPage(last-100);
  row().querySelector('[data-qh-track-action="play"]').click();check(played.at(-1)?.id===id(last-100)&&played.at(-1).ids.length===100&&played.at(-1).ids[0]===id(last-100),'wrong track or queue');
  const prior=row().dataset.trackId;for(const m of ['error','duplicate']){mode=m;await qhPageLibrary(1);check(qhCatalogPageError&&!qhCatalogPending&&row().dataset.trackId===prior,'failed turn discarded valid page');}
  mode='late';const late=qhPageLibrary(1);check(qhCatalogPending,'pending not owned');await handleSearch('fixture');release({tracks:[track(last)]});await late;check(qhLibraryView.kind==='search'&&row().dataset.trackId===id(size-205),'late catalog response replaced search');
  await qhPageLibrary(1);check(row().dataset.trackId===id(size-105)&&host.querySelectorAll('tbody tr').length===100,'search pagination identity');row().querySelector('[data-qh-track-action="play"]').click();check(played.at(-1)?.ids.length===205&&played.at(-1).id===id(size-105),'search queue scope');
  qhReturnCatalog();checkPage(last-100);
  const sameDashboard=dash.firstElementChild===firstDashboard;
  mode='normal';await loadTracks();checkPage(0);check(host.getClientRects().length>0&&host.offsetHeight>0,'benchmark library not visible');check(dash.firstElementChild!==firstDashboard,'full refresh did not replace dashboard');
  AuthSession.state='anonymous';teardownProtected();check(State.tracks.length===0&&State.allTracks.length===0&&!host.querySelector('tbody tr')&&!dash.querySelector('tbody tr'),'catalog retained after logout');
  return {size,requests:requests.length,pageRebuilds,allViewRebuilds:rebuilds,sameDashboard,timings};
}'''

def main():
    baseline=os.environ.get('MICHI_QH_SCALE_BASELINE');source=Path(baseline).read_text() if baseline else JS
    results=[]
    with sync_playwright() as p:
        b=p.chromium.launch(executable_path=os.environ.get('MICHI_CHROMIUM','/usr/bin/chromium'),args=['--no-sandbox'])
        for width,theme in [(390,'dark'),(1440,'light')]:
            for size in (1000,10000,100000):
                page=b.new_page(viewport={'width':width,'height':850},reduced_motion='reduce');errors=[];page.on('pageerror',lambda e:errors.append(str(e)));page.route('**/*',lambda r:r.abort());page.set_content(HTML);page.add_style_tag(content=CSS);page.evaluate(SETUP);page.add_script_tag(content=source);page.evaluate('(theme)=>document.documentElement.dataset.theme=theme',theme)
                result=page.evaluate(SCENE,{'size':size,'cat':CATALOG});assert not errors,errors
                ts=sorted(result.pop('timings'));result.update(width=width,theme=theme,samples=len(ts),p50_ms=round(statistics.median(ts),2),p95_ms=round(ts[math.ceil(.95*len(ts))-1],2));results.append(result);print(json.dumps(result),flush=True);page.close()
        b.close()
    # Hard, deterministic budgets (page size/identity/request bounds asserted inside scene).
    # Timing is diagnostic, not a machine-independent performance gate.
    if not baseline:
        assert all(r['pageRebuilds']==0 and r['sameDashboard'] for r in results),results
    print('PASS six bounded catalog scenarios; 192 timed turns (30 warm-up turns excluded); max 101 tracks per catalog request; no full virtual catalog allocation; mock search limited to 205 results; timings include frontend layout, not network/server.',flush=True)
if __name__=='__main__':main()
