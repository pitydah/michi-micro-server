#!/usr/bin/env python3
"""K19: deterministic DOM work budgets, dashboard continuity and throttled frontend timing."""
import argparse, json, math, os, statistics
from pathlib import Path
from playwright.sync_api import sync_playwright
from test_webui_qh_shell import HTML,CSS,JS,CATALOG
from test_webui_qh_lifecycle import SETUP

TRACKS=r'''()=>Array.from({length:100},(_,i)=>({id:'11111111-1111-4111-8111-'+String(i).padStart(12,'0'),title:i===0?'<img src=x onerror=alert(1)> & "song"':'Track '+i,artist:'Artist '+i,album:'Album & <tag>',format:'FLAC',duration_ms:180000,starred:i%2===0,artwork_id:i%2===0?'art /?#'+i:null}))'''
DASH=r'''async()=>{
  const data={library:{tracks:1000,albums:32,artists:16,total_duration_ms:180000000},health:{missing_files:0},playback:{has_current:true,title:'A',artist:'B',state:'playing'}};
  MichiAPI.dashboard=async()=>data;await loadDashboard();const cd=$('#dashboard-cards'),card=cd.firstElementChild;
  const pending=defer();MichiAPI.dashboard=()=>pending.promise;const refresh=loadDashboard();
  check(cd.firstElementChild===card&&card.textContent.includes('1000'),'dashboard discarded confirmed cards during refresh');
  check(cd.getAttribute('aria-busy')==='true','missing busy state');pending.resolve(structuredClone(data));await refresh;
  check(cd.firstElementChild===card&&cd.getAttribute('aria-busy')==='false','identical refresh rebuilt dashboard or left busy');
  MichiAPI.dashboard=async()=>({...data,library:{...data.library,tracks:1001}});await loadDashboard();
  check(cd.querySelector('.card-value').textContent==='1001','changed statistics not shown');
  MichiAPI.dashboard=async()=>{throw Error('offline')};await loadDashboard();
  check(!cd.querySelector('.card-value')&&cd.querySelector('button')&&State.dashboard===null&&cd.getAttribute('aria-busy')==='false','failed dashboard represented as current');
  MichiAPI.dashboard=async()=>data;await loadDashboard();const old=defer();MichiAPI.dashboard=()=>old.promise;const task=loadDashboard();
  AuthSession.state='anonymous';teardownProtected();old.resolve(data);await task;
  check(!cd.querySelector('.card-value')&&cd.getAttribute('aria-busy')==='false'&&State.dashboard===null,'old response restored dashboard after logout');
}'''
ROWS=r'''async ({tracks})=>{
  showSection('library');const host=$('#library-table');const played=[],queued=[],details=[],stars=[];
  window.qhPlayTrack=(tr,q)=>played.push([tr.id,q.map(x=>x.id)]);window.qhAddToQueue=tr=>queued.push(tr.id);window.qhOpenTrackDetail=tr=>details.push(tr.id);window.qhToggleStar=tr=>stars.push(tr.id);
  const view={kind:'catalog',state:'ready'};
  renderTracks(tracks,'library-table',view,tracks);const first=host.querySelector('tbody tr');
  check(first.querySelector('strong').textContent===tracks[0].title&&!first.querySelector('.qh-song-copy img'),'unsafe metadata');
  check(first.querySelector('img').getAttribute('src')==='/api/v1/artwork/'+encodeURIComponent(tracks[0].artwork_id),'artwork encoding changed');
  check(first.querySelector('[data-qh-track-action="favorite"]').getAttribute('aria-pressed')==='true','star state');
  const click=(row,action)=>row.querySelector('[data-qh-track-action="'+action+'"]').click();
  click(first,'details');click(first,'play');click(first,'queue');click(first,'favorite');check(details[0]===tracks[0].id&&played[0][0]===tracks[0].id&&played[0][1].join()===tracks.map(x=>x.id).join()&&queued[0]===tracks[0].id&&stars[0]===tracks[0].id,'row identity/actions changed');
  click(first,'more');const active=first.querySelector('[data-qh-track-action="details"]');active.focus();
  renderTracks(tracks,'library-table',view,tracks);const now=host.querySelector('tbody tr');check(now!==first&&document.activeElement===now.querySelector('[data-qh-track-action="details"]')&&now.querySelector('.qh-song-actions').dataset.expanded==='true','focus/expansion lost');
  click(first,'play');check(played.length===1,'detached row could dispatch');
  const desc=Object.getOwnPropertyDescriptor(Element.prototype,'innerHTML');let parses=0,listeners=0;
  const originalAdd=EventTarget.prototype.addEventListener;
  EventTarget.prototype.addEventListener=function(...args){listeners++;return originalAdd.apply(this,args);};
  Object.defineProperty(Element.prototype,'innerHTML',{...desc,set(v){parses++;return desc.set.call(this,v)}});
  try{renderTracks(tracks,'library-table',view,tracks);void host.offsetHeight;}finally{Object.defineProperty(Element.prototype,'innerHTML',desc);EventTarget.prototype.addEventListener=originalAdd;}
  check(host.querySelectorAll('tbody tr').length===100&&host.offsetHeight>0,'invisible or truncated render');
  // Events from nested icons retain track identity and the captured queue order.
  const rows=host.querySelectorAll('tbody tr');const second=rows[1],secondPlay=second.querySelector('[data-qh-track-action="play"]');
  secondPlay.firstElementChild.click();check(played.at(-1)[0]===tracks[1].id,'delegated icon lost row identity');
  second.dataset.trackId=tracks[2].id;secondPlay.click();check(played.at(-1)[0]===tracks[1].id,'mutable dataset redirected playback');
  const count=played.length;second.remove();secondPlay.click();check(played.length===count,'removed row dispatched');
  const more=rows[0].querySelector('[data-qh-track-action="more"]'),actions=more.closest('.qh-song-actions');
  if(more.getClientRects().length){if(actions.dataset.expanded!=='true')more.click();const detail=rows[0].querySelector('[data-qh-track-action="queue"]');detail.focus();detail.dispatchEvent(new KeyboardEvent('keydown',{key:'Escape',bubbles:true,cancelable:true}));check(actions.dataset.expanded==='false'&&document.activeElement===more,'Escape failed to collapse and restore focus');}
  const firstPlay=rows[0].querySelector('[data-qh-track-action="play"]');++AuthSession.generation;firstPlay.click();
  return {parses,listeners,obsoleteRejected:played.length===count};
}'''
BENCH=r'''({tracks})=>{showSection('library');const h=$('#library-table'),view={kind:'catalog',state:'ready'},ts=[];for(let i=0;i<29;i++){const now=performance.now();renderTracks(tracks,'library-table',view,tracks);void h.offsetHeight;if(i>=5)ts.push(performance.now()-now);}check(h.offsetHeight>0&&h.querySelectorAll('tbody tr').length===100,'benchmark not visible');return ts;}'''

def main():
    a=argparse.ArgumentParser();a.add_argument('--baseline',type=Path);a.add_argument('--benchmark',action='store_true');args=a.parse_args();src=args.baseline.read_text() if args.baseline else JS
    results=[];fail=[]
    with sync_playwright() as p:
        b=p.chromium.launch(executable_path=os.environ.get('MICHI_CHROMIUM','/usr/bin/chromium'),args=['--no-sandbox'])
        for width,theme in [(390,'dark'),(1440,'light')]:
            page=b.new_page(viewport={'width':width,'height':850},reduced_motion='reduce');errors=[];page.on('pageerror',lambda e:errors.append(str(e)));page.route('**/*',lambda r:r.abort());page.set_content(HTML);page.add_style_tag(content=CSS);page.evaluate(SETUP);page.add_script_tag(content=src);page.evaluate('(cat)=>{_i18n=cat;AuthSession.state="authenticated";AuthSession.user={id:"fixture",username:"fixture"}}',CATALOG);page.evaluate('(theme)=>document.documentElement.dataset.theme=theme',theme);tracks=page.evaluate(TRACKS)
            if args.benchmark:
                cdp=page.context.new_cdp_session(page);cdp.send('Emulation.setCPUThrottlingRate',{'rate':4});ts=sorted(page.evaluate(BENCH,{'tracks':tracks}));assert not errors,errors;result={'width':width,'cpu_throttle':4,'samples':len(ts),'p50_ms':round(statistics.median(ts),2),'p95_ms':round(ts[math.ceil(.95*len(ts))-1],2)};print(json.dumps(result),flush=True)
            else:
                for name,fn in [('rows',lambda:page.evaluate(ROWS,{'tracks':tracks})),('dashboard',lambda:page.evaluate(DASH))]:
                    try:
                        result=fn();assert not errors,errors
                        if name=='rows':
                            print(f'{width} per 100-row render: {result}',flush=True)
                            assert result['parses']<=2,'excessive markup parsing'
                            assert result['listeners']<=2 and result['obsoleteRejected'],'listener budget or obsolete session guard failed'
                        print('PASS',width,name,flush=True);results.append(name)
                    except Exception as e:print('FAIL',width,name,str(e).splitlines()[0],flush=True);fail.append((width,name))
            page.close()
        b.close()
    if not args.benchmark:
        print(f'{len(results)}/4 render budget and continuity cases',flush=True)
        if fail:raise SystemExit(1)
if __name__=='__main__':main()
