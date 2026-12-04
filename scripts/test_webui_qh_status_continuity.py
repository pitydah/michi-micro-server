#!/usr/bin/env python3
"""Real Chromium DOM; isolated status fixture, authentic JS and assembled CSS; no backend."""
import argparse,json,os,statistics,math
from pathlib import Path
from playwright.sync_api import sync_playwright
ROOT=Path(__file__).resolve().parents[1]
APP=ROOT/'crates/michi-api/static/app.js'
CSS=ROOT/'crates/michi-api/static/styles.css'
SETUP=r'''const $=s=>document.querySelector(s); const State={status:null,serverInfo:{version:'1.0'}};const AuthSession={generation:0};let locale='en';const t=k=>locale+':'+k;const fmtDur=v=>String(v);const fmtDate=d=>d.toISOString();const fluentIcon=()=>'<span aria-hidden="true"></span>';const calls=[];const toasts=[];const MichiAPI={status:async()=>null};const ConnectionStatus={update(){},setOffline(){}};const showToast=(...args)=>toasts.push(args);Object.defineProperty(navigator,'clipboard',{value:{writeText:async s=>calls.push(JSON.parse(s))}});const check=(b,s)=>{if(!b)throw Error(s)};const sample={status:'ok',database:'connected',uptime_seconds:100,name:'<img src=x onerror=alert(1)>',server_id:'private',music_paths:['/secret']};const defer=()=>{let resolve,reject;const promise=new Promise((r,j)=>{resolve=r;reject=j});return {resolve,reject,promise}};'''
CASES={
'stable DOM and changed fields':r'''async()=>{State.status=sample;renderStatusPage();const host=$('#status-content'),card=host.querySelector('.status-item'),details=host.querySelector('details'),summary=details.querySelector('summary'),copy=host.querySelector('[data-qh-status-focus="copy"]');details.open=true;summary.focus();const obs=new MutationObserver(()=>{});obs.observe(host,{subtree:true,childList:true,characterData:true,attributes:true});renderStatusPage();const unchanged=obs.takeRecords().length;check(unchanged===0,'unchanged observation mutates DOM');check(card===host.querySelector('.status-item')&&summary===document.activeElement&&details.open,'identity or focus lost');State.status={...sample,uptime_seconds:101};renderStatusPage();const changes=obs.takeRecords();check(changes.length===1,'uptime update touched other nodes');check(card===host.querySelector('.status-item')&&copy.isConnected,'nodes replaced');check(!host.querySelector('img')&&host.textContent.includes(sample.name),'unsafe metadata');check(host.textContent.includes('101000'),'new uptime missing');obs.disconnect();}''',
'latest copy, locale and error recovery':r'''async()=>{State.status=sample;renderStatusPage();const host=$('#status-content'),copy=host.querySelector('[data-qh-status-focus="copy"]');copy.focus();locale='es';State.status={...sample,uptime_seconds:200};renderStatusPage();check(copy===document.activeElement&&copy.textContent==='es:qh.maint.copy_summary','locale replaced or missed control');copy.click();await Promise.resolve();check(calls.length===1&&calls[0].uptime_seconds===200&&!('server_id' in calls[0])&&!('music_paths' in calls[0]),'copy stale or private');State.status=null;renderStatusPage();check(!host.querySelector('.status-item')&&host.querySelector('[role="status"]')&&document.activeElement.dataset.qhStatusFocus==='refresh','error retained stale data or lost focus');copy.click();await Promise.resolve();check(calls.length===1,'detached copy acted');State.status=sample;renderStatusPage();check(host.querySelectorAll('.status-item').length===5&&document.activeElement.dataset.qhStatusFocus==='refresh','recovery failed');}''',
'latest read wins and session fence':r'''async()=>{const old=defer(),fresh=defer();MichiAPI.status=()=>old.promise;const a=loadStatus();MichiAPI.status=()=>fresh.promise;const b=loadStatus();fresh.resolve({...sample,uptime_seconds:300});await b;old.resolve({...sample,uptime_seconds:10});await a;check(State.status.uptime_seconds===300,'old read published');const pending=defer();MichiAPI.status=()=>pending.promise;const c=loadStatus();AuthSession.generation++;pending.reject(Error('old failure'));await c;check(State.status.uptime_seconds===300,'old failure invalidated new observation');}''',
'stale refresh and async copy completion':r'''async()=>{State.status=sample;renderStatusPage();const host=$('#status-content'),old=host.querySelector('[data-qh-status-focus="refresh"]'),copy=host.querySelector('[data-qh-status-focus="copy"]');let reads=0;MichiAPI.status=async()=>{reads++;return sample};const pending=defer();navigator.clipboard.writeText=()=>pending.promise;copy.click();AuthSession.generation++;pending.resolve();await Promise.resolve();await Promise.resolve();check(toasts.length===0,'obsolete clipboard success toast');State.status=null;renderStatusPage();old.click();await Promise.resolve();check(reads===0,'detached refresh dispatched');host.querySelector('[data-qh-status-focus="refresh"]').click();await Promise.resolve();await Promise.resolve();check(reads===1&&State.status===sample,'current refresh failed');}''',
}
def src(p):
    s=p.read_text();i=s.index('let qhStatusRead=');return s[i:s.index('// ── Server Info & Michi Link',i)]
def main():
    parser=argparse.ArgumentParser();parser.add_argument('--baseline',type=Path);parser.add_argument('--benchmark',action='store_true');a=parser.parse_args();fails=0
    with sync_playwright() as p:
        b=p.chromium.launch(executable_path=os.environ.get('MICHI_CHROMIUM','/usr/bin/chromium'),args=['--no-sandbox'])
        for width,theme in [(390,'dark'),(1440,'light')]:
            if a.benchmark:
                # ABBA within the same browser; each block has 5 warmup and 24 timed visible updates.
                for label,path in [('A',a.baseline),('B',APP),('B',APP),('A',a.baseline)]:
                    if path is None:parser.error('--benchmark requires --baseline')
                    page=b.new_page(viewport={'width':width,'height':850});page.set_content(f'<html data-theme="{theme}"><body><section id="status-content"></section></body></html>');page.add_style_tag(content=CSS.read_text());page.add_script_tag(content=SETUP+src(path));cdp=page.context.new_cdp_session(page);cdp.send('Emulation.setCPUThrottlingRate',{'rate':4});ts=page.evaluate('''()=>{State.status=sample;renderStatusPage();const host=$('#status-content'),times=[];for(let i=0;i<29;i++){State.status={...sample,uptime_seconds:i};const t0=performance.now();renderStatusPage();void host.offsetHeight;if(i>=5)times.push(performance.now()-t0);}check(host.offsetHeight>0,'fixture hidden');return times}''');print(json.dumps({'width':width,'version':label,'samples':ts,'p50':statistics.median(ts),'p95':sorted(ts)[math.ceil(.95*len(ts))-1]}),flush=True);page.close()
                continue
            for name,case in CASES.items():
                page=b.new_page(viewport={'width':width,'height':850});errors=[];page.on('pageerror',lambda e:errors.append(str(e)));page.set_content(f'<html data-theme="{theme}"><body><section id="status-content"></section></body></html>');page.add_style_tag(content=CSS.read_text());page.add_script_tag(content=SETUP+src(a.baseline or APP))
                try:page.evaluate(case);assert not errors,errors;print('PASS',width,name,flush=True)
                except Exception as e:fails+=1;print('FAIL',width,name,str(e).splitlines()[0],flush=True)
                finally:page.close()
        b.close()
    if not a.benchmark:print(f'{8-fails}/8 isolated status cases',flush=True)
    if fails:raise SystemExit(1)
if __name__=='__main__':main()
