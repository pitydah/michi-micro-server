#!/usr/bin/env python3
"""K19 resource ownership with authentic frontend, fake time/API/socket; no live backend."""
import os
from pathlib import Path
from playwright.sync_api import sync_playwright
from test_webui_qh_shell import HTML,CSS,JS,CATALOG

# Instrument native resources before loading the authored controller. Timers are
# manually dispatched, including already-queued cancelled callbacks.
SETUP='''()=>{
  window.timers=new Map();let seq=0;
  window.setTimeout=(fn,ms)=>{const id=++seq;timers.set(id,{fn,ms,interval:false});return id};
  window.setInterval=(fn,ms)=>{const id=++seq;timers.set(id,{fn,ms,interval:true});return id};
  window.clearTimeout=window.clearInterval=id=>timers.delete(id);
  window.sockets=[];window.WebSocket=class{constructor(){this.closed=false;sockets.push(this)}close(){this.closed=true}};
  window.listenerAdds=0;window.observers=0;
  const add=EventTarget.prototype.addEventListener;EventTarget.prototype.addEventListener=function(...args){if(this===document||this===window)listenerAdds++;return add.apply(this,args)};
  const Observer=MutationObserver;window.MutationObserver=class extends Observer{constructor(...args){super(...args);observers++}};
  Object.defineProperty(window,'localStorage',{value:{getItem:()=>null,setItem:()=>{},removeItem:()=>{}}});
  window.drain=async()=>{for(let i=0;i<16;i++)await Promise.resolve()};
  window.defer=()=>{let resolve,reject;const promise=new Promise((a,b)=>{resolve=a;reject=b});return {resolve,reject,promise}};
  window.check=(ok,msg)=>{if(!ok)throw Error(msg)};
}'''
CASES={
 'malformed body does not allocate timer':'''async()=>{const b={};b.self=b;const count=timers.size;let failed=false;try{await MichiAPI.request('/fixture',{method:'POST',body:b})}catch(_){failed=true}check(failed&&timers.size===count,'serialization leaked a timer');}''',
 'logout immediately releases requests even if transport never settles':'''async()=>{const d=defer();let signal;window.fetch=(u,o)=>{signal=o.signal;return d.promise};const n=timers.size;const pending=MichiAPI.request('/fixture').catch(e=>e);check(timers.size===n+1,'missing request timer');++AuthSession.generation;MichiAPI.abortInflight();check(signal.aborted&&timers.size===n,'abort left timer alive');d.resolve(new Response('{}',{headers:{'content-type':'application/json'}}));check((await pending).message==='Obsolete session response','stale response accepted');}''',
 'deadline releases lease and rejects late success':'''async()=>{const d=defer();let signal;window.fetch=(u,o)=>{signal=o.signal;return d.promise};const n=timers.size;const pending=MichiAPI.request('/fixture',{timeout:91}).catch(e=>e);const timer=[...timers.values()].find(x=>x.ms===91);timer.fn();check(signal.aborted&&timers.size===n,'deadline leaked timer');d.resolve(new Response('{}',{headers:{'content-type':'application/json'}}));check((await pending).name==='TimeoutError','late successful fetch accepted');}''',
 'request success and failed response clean up':'''async()=>{const n=timers.size;window.fetch=async()=>new Response('{"ok":true}',{headers:{'content-type':'application/json'}});check((await MichiAPI.request('/fixture')).ok&&timers.size===n,'success leaked timer');window.fetch=async()=>new Response('{}',{status:500,headers:{'content-type':'application/json'}});const err=await MichiAPI.request('/fixture').catch(e=>e);check(err.status===500&&timers.size===n,'failure leaked timer');}''',
 'live refresh reset does not block new session':'''async()=>{let calls=0;const old=defer(),fresh=defer();const c=createLiveRefreshCoordinator({pairing:()=>++calls===1?old.promise:fresh.promise});c.schedule('pairing');c.flushNow();await drain();check(calls===1,'initial handler not started');c.reset();c.schedule('pairing');c.flushNow();await drain();check(calls===2&&c.isInFlight('pairing'),'old flight blocked new session');old.resolve();await drain();check(c.isInFlight('pairing'),'old completion erased new flight');fresh.resolve();await drain();check(!c.isInFlight('pairing'),'fresh flight not released');}''',
 'queued refresh cannot cross reset':'''async()=>{let calls=0;const c=createLiveRefreshCoordinator({pairing:()=>{calls++}});c.schedule('pairing');c.flushNow();c.reset();await drain();check(calls===0,'queued handler crossed reset');c.schedule('pairing');const old=[...timers.values()].find(x=>x.ms===150);c.reset();c.schedule('pairing');old.fn();await drain();check(calls===0,'cancelled timer consumed fresh pending work');c.flushNow();await drain();check(calls===1,'fresh work missing');}''',
 'obsolete reconnect cannot orphan a new reconnect timer':'''async()=>{setupLiveEvents();const old=State.eventWs;old.onclose();const late=timers.get(qhEventReconnect).fn;AuthSession.state='anonymous';teardownProtected();AuthSession.state='authenticated';setupLiveEvents();State.eventWs.onclose();const fresh=qhEventReconnect;late();check(qhEventReconnect===fresh&&timers.has(fresh),'stale reconnect erased new timer ownership');AuthSession.state='anonymous';teardownProtected();check(!timers.has(fresh)&&qhEventReconnect===null,'reconnect timer survived logout');}''',
 'obsolete section callback cannot consume fresh section timer':'''async()=>{currentSection='settings';let oldCalls=0,newCalls=0;qhScheduleSectionRead('settings',()=>oldCalls++,101);const old=timers.get(qhSectionTimer).fn;qhScheduleSectionRead('settings',()=>newCalls++,102);const fresh=qhSectionTimer;old();check(oldCalls===0&&qhSectionTimer===fresh&&timers.has(fresh),'cancelled section callback consumed current owner');AuthSession.state='anonymous';teardownProtected();check(!timers.has(fresh)&&qhSectionTimer===null,'fresh section timer survived logout');AuthSession.state='authenticated';currentSection='settings';qhScheduleSectionRead('settings',()=>newCalls++,103);const next=qhSectionTimer;timers.get(next).fn();check(newCalls===1&&qhSectionTimer===null,'fresh callback did not dispatch exactly once');}''',
 'modal init is idempotent':'''()=>{qhModalInit();const a=listenerAdds,b=observers;for(let i=0;i<20;i++)qhModalInit();check(a===listenerAdds&&b===observers,'duplicate modal listeners or observers');}''',
 'session polling does not overlap and stale callbacks are inert':'''async()=>{const d=defer();let calls=0;const n=timers.size;const scope=qhCreateSessionPolls();scope.start('x',97,()=>true,()=>{calls++;return d.promise});scope.start('x',97,()=>true,()=>{calls+=100});const tick=[...timers.values()].find(x=>x.ms===97).fn;const first=tick();await tick();check(calls===1&&scope.pending()===1&&timers.size===n+1,'duplicate periodic request');scope.stopAll();scope.start('x',97,()=>true,()=>{calls++});await tick();check(calls===1,'stopped callback dispatched');d.resolve();await first;const fresh=[...timers.values()].find(x=>x.ms===97).fn;await fresh();check(calls===2,'new job erased');scope.stopAll();check(scope.pending()===0&&timers.size===n,'interval leaked');}''',
 'repeated sessions own bounded resources':'''async()=>{let reads=0;for(const n of ['loadDashboard','loadTracks','loadCanonicalPlaybackState','loadCanonicalQueue','loadSettings','loadStatus','discoverDevices'])window[n]=async()=>{reads++};const a=listenerAdds,b=observers;for(let i=0;i<30;i++){AuthSession.state='authenticated';AuthSession.user={id:'u'+i,username:'fixture'};const before=reads;await Promise.all([bootstrapProtected(),bootstrapProtected(),bootstrapProtected()]);check(reads===before+5,'duplicate bootstrap');check(qhSessionPolls.pending()===2&&sockets.length===i+1,'duplicate session polling/socket');showSection('settings');switchSettingsTab('devices');startDevicePolling();startDevicePolling();check(qhSessionPolls.pending()===3,'device polling missing or duplicated');const stale=[...timers.values()].filter(x=>x.interval).map(x=>x.fn),old=State.eventWs;AuthSession.state='anonymous';teardownProtected();const stopped=reads;for(const fn of stale)await fn();check(reads===stopped&&qhSessionPolls.pending()===0&&qhRequestScope.pending()===0&&State.eventWs===null&&old.closed&&!old.onopen&&!old.onmessage&&!old.onclose&&!old.onerror,'teardown did not revoke resources');check(![...timers.values()].some(x=>x.interval),'interval survived teardown');}check(listenerAdds===a&&observers===b,'per-session global listener/observer growth');}''',
 'old bootstrap completion cannot install resources or clear fresh flight':'''async()=>{let first=defer(),fresh=defer(),reads=0;window.loadDashboard=()=>{reads++;return reads===1?first.promise:fresh.promise};for(const n of ['loadTracks','loadCanonicalPlaybackState','loadCanonicalQueue','loadSettings'])window[n]=async()=>{};const old=bootstrapProtected();await drain();AuthSession.state='anonymous';teardownProtected();check(!qhProtectedBootstrap.pending(),'obsolete bootstrap retained');AuthSession.state='authenticated';const next=bootstrapProtected();await drain();first.resolve();await old;check(qhProtectedBootstrap.pending()&&qhSessionPolls.pending()===0&&State.eventWs===null,'obsolete bootstrap acquired resources');fresh.resolve();await next;check(!qhProtectedBootstrap.pending()&&qhSessionPolls.pending()===2&&State.eventWs,'new bootstrap missing resources');AuthSession.state='anonymous';teardownProtected();}''',
}

def main():
    source=Path(os.environ['MICHI_QH_LIFECYCLE_BASELINE']).read_text() if 'MICHI_QH_LIFECYCLE_BASELINE' in os.environ else JS
    failed=[]
    with sync_playwright() as p:
        b=p.chromium.launch(executable_path=os.environ.get('MICHI_CHROMIUM','/usr/bin/chromium'),args=['--no-sandbox'])
        for name,case in CASES.items():
            page=b.new_page();errors=[];page.on('pageerror',lambda e:errors.append(str(e)));page.route('**/*',lambda r:r.abort());page.set_content(HTML);page.add_style_tag(content=CSS);page.evaluate(SETUP);page.add_script_tag(content=source)
            page.evaluate('cat=>{_i18n=cat;AuthSession.state="authenticated";AuthSession.user={id:"fixture",username:"fixture"};qhModalInit()}',CATALOG)
            try:
                page.evaluate(case);assert not errors,errors;print('PASS',name,flush=True)
            except Exception as e:
                failed.append(name);print('FAIL',name,str(e).splitlines()[0],flush=True)
            finally:page.close()
        b.close()
    print(f'{len(CASES)-len(failed)}/{len(CASES)} lifecycle cases; 30 login/logout cycles; fake timers/transport; no heap or real network claim')
    if failed:raise SystemExit(1)
if __name__=='__main__':main()
