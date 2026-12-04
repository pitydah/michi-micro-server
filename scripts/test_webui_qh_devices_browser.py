#!/usr/bin/env python3
"""Isolated browser regression: production roster/selector functions and scoped CSS, mock API.
Run on a fully patched checkout: python scripts/test_webui_qh_devices_browser.py
Does not certify discovery, diagnostics, hardware, or the full application shell.
"""
from pathlib import Path
import json, re, os
from playwright.sync_api import sync_playwright
ROOT=Path(__file__).resolve().parents[1]/'crates/michi-api/static'
source=(ROOT/'app.js').read_text();css=(ROOT/'styles.css').read_text()
def seg(a,b):
    i=source.index(a);j=source.index(b,i);return source[i:j]
code=seg('const qhLocaleBindings','function applyI18n()')+seg('function updateOutputRoutingBadge()','function getAudio()')+seg('let qhDevicesGeneration','async function qhDiscoverDevices(')+seg('function qhRetryDelivery','window.refreshHomeRoster = refreshHomeRoster;')+seg('let qhHandoffBusy=','function qhReadBrowserHandoff()')
# Explicitly scoped production CSS; this fixture is not the full shell.
styles='\n'.join(l for l in css.splitlines() if l.startswith('#home-roster-list') or l.startswith('.qh-output-'))
assert '#home-roster-list .qh-roster-card' in styles and '.qh-output-option' in styles
base='''*{box-sizing:border-box}body{margin:0;padding:12px;font:15px system-ui;background:var(--bg-card);color:var(--text-1)}:root{--bg-card:#111820;--bg-input:#192330;--text:#eaf1f6;--text-1:#eaf1f6;--text-2:#b5c7d5;--border:#495d70;--primary:#91c6e5}html[data-theme=light]{--bg-card:#f2f5f7;--bg-input:#fff;--text:#15202b;--text-1:#15202b;--text-2:#41576b;--border:#8398aa;--primary:#285f85}.device-card{border:1px solid var(--border);border-radius:12px;padding:12px}.btn{font:inherit;color:inherit;background:var(--bg-input);border:1px solid var(--border);border-radius:8px;padding:8px}.modal-overlay{position:fixed;inset:0;background:#0006;display:grid;place-items:center}.hidden{display:none}.panel-mono{font-family:monospace}.badge{display:inline-block;max-width:100%;overflow-wrap:anywhere}'''
html='''<!doctype html><html><meta charset=utf-8><div id="np-target-badge"></div><div id="qh-handoff-output"></div><section id="stab-devices"><div id="home-roster-list"></div></section><div id="discover-result"></div><div id="devices-last-updated"></div><div id="discovery-status-badge"></div><div id="discovery-status-text"></div></html>'''
fixture='''const $=s=>document.querySelector(s), t=k=>k;let qhLibraryEpoch=1,currentSection='settings';const AuthSession={state:'authenticated'},ServerPlayback={outputTarget:'browser',remoteTargetName:null},State={};const qhLinkCurrent=e=>e===qhLibraryEpoch&&AuthSession.state==='authenticated',canPerformProtectedAction=()=>AuthSession.state==='authenticated',qhValidTrackId=id=>typeof id==='string'&&/^[0-9a-f]{8}-(?:[0-9a-f]{4}-){3}[0-9a-f]{12}$/i.test(id),qhRoomEligible=d=>d.paired===true&&d.authenticated===true&&d.revoked===false;const closeReceiverDiagnosticsModal=()=>{},updatePlaybackControlsUI=()=>{},loadCanonicalPlaybackState=async()=>{},loadCanonicalQueue=async()=>{},BrowserPlayback={renderQueue(){}},showToast=()=>{},showModal=(a,b,c,fn)=>{window.confirmCallback=fn;};let selected={kind:'receiver',id:'r1'},roster=[{device_type:'server',device_michi_id:'self',name:'Micro Server',authenticated:true,revoked:false},{device_type:'hifi',device_michi_id:'x'.repeat(128),name:'Speaker <img src=x onerror=alert(1)>',authenticated:true,revoked:false}],tasks=[{receiver_id:'r1',revocation_id:'q'.repeat(128),status:'failed'},{receiver_id:'r2',revocation_id:'q'.repeat(128),status:'failed'},{receiver_id:'r3',revocation_id:'other',status:'acknowledged'}];const receivers=[{receiver_id:'r1',name:'Living room',paired:true,authenticated:true,revoked:false,presence:'verified_online'},{receiver_id:'r2',name:'Bedroom',paired:true,authenticated:true,revoked:false,presence:'verified_online'}];const MichiAPI={homeRoster:async()=>({devices:roster}),homeRevocations:async()=>({revocations:[]}),homeOutbox:async()=>({outbox:tasks}),getReceivers:async()=>({receivers}),getRoomGroups:async()=>({groups:[]}),getChains:async()=>({chains:[]}),getPlaybackOutput:async()=>({output:selected}),setPlaybackOutput:async target=>{selected=target;return {status:'output_selected',output:target}}};'''
count=0
with sync_playwright() as p:
    executable=os.environ.get('CHROMIUM_EXECUTABLE')
    browser=p.chromium.launch(executable_path=executable or None,args=['--no-sandbox'])
    for width in (320,390,768,1440):
        for theme in ('light','dark'):
            page=browser.new_page(viewport={'width':width,'height':900});errors=[];page.on('pageerror',lambda e:errors.append(str(e)))
            page.set_content(html);page.add_style_tag(content=base+'\n'+styles);page.evaluate('(t)=>document.documentElement.dataset.theme=t',theme);page.add_script_tag(content=fixture+code)
            page.evaluate('refreshHomeRoster()')
            assert page.locator('#home-roster-list article').count()==5
            assert page.locator('#home-roster-list img').count()==0
            assert page.locator('[data-qh-roster-key="revoke:self"]').count()==0
            assert page.locator('[data-qh-roster-key^="retry:"]').count()==2
            summary=page.locator('[data-qh-roster-key^="detail:x"]');summary.click();assert summary.evaluate('e=>e.parentElement.open')
            summary.focus();page.evaluate('refreshHomeRoster()');assert summary.evaluate('e=>e.parentElement.open && e===document.activeElement')
            assert page.locator('#home-roster-list').evaluate('e=>e.scrollWidth<=e.clientWidth+1')
            assert page.evaluate('document.documentElement.scrollWidth<=innerWidth')
            # Handoff owns output authority while pending: actual production state and guards.
            page.evaluate('''async()=>{qhHandoffBusy={};await showOutputSelectorModal();await selectServerOutputTarget('receiver','r2','Bedroom');}''')
            assert page.locator('#output-selector-modal').count()==0
            assert page.evaluate('selected.id==="r1"&&ServerPlayback.outputTarget==="browser"&&!qhOutputBusy')
            page.evaluate('qhHandoffBusy=false')
            page.evaluate('showOutputSelectorModal()');assert page.locator('.qh-output-option').count()==3
            assert page.locator('.qh-output-option[aria-current=true]').count()==1
            assert 'qh.output.browser' in page.locator('.qh-output-option[aria-current=true]').inner_text()
            assert page.locator('.qh-output-card').evaluate('e=>e.scrollWidth<=e.clientWidth+1')
            page.locator('.qh-output-option').filter(has_text='Living room').click();page.wait_for_function('ServerPlayback.outputTarget==="server"&&!qhOutputBusy')
            assert 'Living room' in page.locator('#np-target-badge').inner_text()
            page.evaluate('selected={kind:"receiver",id:"r2"};qhRefreshOutputObservation()');assert 'r2' in page.locator('#np-target-badge').inner_text()
            assert 'Living room' not in page.locator('#np-target-badge').inner_text()
            page.evaluate('selected=null;qhRefreshOutputObservation()');assert page.locator('#np-target-badge').inner_text()=='qh.output.unselected'
            page.evaluate('MichiAPI.homeOutbox=async()=>{throw Error("offline")};refreshHomeRoster()');assert 'qh.device.outbox_unknown' in page.locator('#home-roster-list').inner_text()
            page.evaluate('AuthSession.state="anonymous";qhLibraryEpoch++;qhResetDevices();qhResetOutputObservation()');assert page.locator('#home-roster-list').inner_text()==''
            assert not errors,(width,theme,errors)
            page.close();count+=1
    browser.close()
print(f'PASS {count} isolated roster/output Chromium fixtures (mock API; scoped CSS)')
