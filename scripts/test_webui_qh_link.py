"""K13 offline browser regressions for QR, Link devices, room selection and handoff.
No real QR enrollment, hardware, TLS, audio, or authentication is certified.
"""
from test_webui_qh_shell import HTML, CSS, JS, CATALOG
from playwright.sync_api import sync_playwright
from pathlib import Path
import os
A='11111111-1111-4111-8111-111111111111'
B='22222222-2222-4222-8222-222222222222'
G='33333333-3333-4333-8333-333333333333'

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
                # Browser sandbox blocks even routed HTTP origins. Supply a synthetic image
                # for the validated URL; this tests UI lifecycle, not actual QR delivery.
                page.evaluate("""()=>{const original=Object.getOwnPropertyDescriptor(HTMLImageElement.prototype,'src');Object.defineProperty(HTMLImageElement.prototype,'src',{...original,set(value){if(value.startsWith('/api/v1/pair/qr/')){window.qrImagePath=value;return original.set.call(this,'data:image/svg+xml,%3Csvg xmlns=%22http://www.w3.org/2000/svg%22 viewBox=%220 0 10 10%22%3E%3Crect width=%2210%22 height=%2210%22/%3E%3C/svg%3E');}return original.set.call(this,value);}});}""")
                page.evaluate('''({theme,catalog,A,B,G})=>{
                    document.documentElement.dataset.theme=theme;_i18n=catalog;AuthSession.state='authenticated';AuthSession.user={username:'fixture'};
                    ['loadSettings','loadChains','loadDiagnostics','loadJobs','loadIntegrations','discoverDevices','startDevicePolling','checkUpdateStatus'].forEach(n=>window[n]=()=>{});
                    window.calls=[];window.A=A;window.B=B;window.G=G;window.qrReply=id=>({qr_code:id,expires_at:new Date(Date.now()+60000).toISOString(),svg_url:'/api/v1/pair/qr/'+id+'/svg'});
                    window.receivers=[{receiver_id:'speaker-a',name:'Living room',paired:true,authenticated:true,revoked:false,presence:'verified_online'},{receiver_id:'speaker-b',name:'Bedroom',paired:true,authenticated:true,revoked:false,presence:'offline'},{receiver_id:'unknown',name:'Unpaired',paired:false,authenticated:false,revoked:false},{receiver_id:'revoked',name:'Revoked',paired:true,authenticated:true,revoked:true}];
                    MichiAPI.streamUrl=id=>'https://michi.test/api/v1/stream/'+id;MichiAPI.receivers=async()=>({receivers});MichiAPI.roomGroups=async()=>({groups:[{id:G,name:'Room group',receiver_ids:['speaker-a'],active:true}]});MichiAPI.createRoomGroup=async body=>{calls.push(['create',body]);return {group:{id:G,...body}}};MichiAPI.deleteRoomGroup=async id=>{calls.push(['delete',id]);return {status:'deleted'}};
                    MichiAPI.linkDevices=async()=>({devices:[{device_id:A,alias:"Alice's <device>",online:true,revoked:false},{device_id:B,alias:'Revoked',online:true,revoked:true}]});MichiAPI.revokeLinkDevice=async id=>{calls.push(['revoke',id]);return {status:'revoked'}};
                    MichiAPI.serverInfo=async()=>({version:'fixture'});MichiAPI.capabilities=async()=>({});MichiAPI.linkSelfTest=async()=>({status:'warning',checks:[{name:'test_local',status:'warning'}]});MichiAPI.aircatStatus=async()=>({tls_configured:true,stats:{active_snapshots:0}});MichiAPI.aircatEnrollmentQr=async()=>({homeId:'fixture'});
                    applyI18n();AuthSession.render();showSection('michilink');
                    window.realInterval=window.setInterval;window.setInterval=(fn,ms)=>{if(ms===1500){window.qrTick=fn;return 123456;}return realInterval(fn,ms);};
                }''',{'theme':theme,'catalog':CATALOG,'A':A,'B':B,'G':G})
                # Generation in flight cannot be duplicated; logout invalidates its response.
                page.evaluate('MichiAPI.qrPair=()=>{calls.push("qr");return new Promise(resolve=>window.qrGen=resolve)};window.pending=generateQR();generateQR()')
                assert page.evaluate('calls.filter(x=>x==="qr").length')==1
                page.evaluate('AuthSession.state="anonymous";teardownProtected();qrGen(qrReply(A));pending')
                assert page.evaluate('_qrState')=='IDLE' and page.locator('#qr-svg img').count()==0
                page.evaluate('AuthSession.state="authenticated";AuthSession.render();showSection("michilink");MichiAPI.qrPair=async()=>qrReply(A);generateQR()')
                page.wait_for_function('document.querySelector("#qr-svg img")?.complete && _qrState==="WAITING_FOR_SCAN"')
                assert page.locator('#qh-qr-generate').is_disabled()
                # No overlapping polls; ignore mismatched/late responses, server expiry removes image.
                page.evaluate('MichiAPI.qrStatus=()=>{calls.push("poll");return new Promise(resolve=>window.pollReply=resolve)};window.poll=qrTick();qrTick()')
                assert page.evaluate('calls.filter(x=>x==="poll").length')==1
                page.evaluate('pollReply({qr_code:A,status:"expired",claimed:false});poll')
                assert page.evaluate('_qrState')=='EXPIRED' and page.locator('#qr-svg img').count()==0
                assert page.locator('#qh-qr-generate').is_enabled()
                page.evaluate('MichiAPI.qrPair=async()=>qrReply(B);generateQR()');page.wait_for_function('document.querySelector("#qr-svg img")?.complete')
                page.evaluate('MichiAPI.qrStatus=async()=>({qr_code:B,status:"claimed",claimed:true});qrTick()')
                assert page.evaluate('_qrState')=='CLAIMED' and 'connectivity is not verified' in page.locator('#qr-countdown').inner_text()
                page.evaluate('loadEcosystemDevices()');assert page.locator('#ecosystem-devices button').count()==1
                assert 'Recent activity reported' in page.locator('#ecosystem-devices').inner_text()
                page.locator('#ecosystem-devices button').click();page.locator('#modal-overlay [data-i18n="common.cancel"]').click();assert not page.evaluate('calls.some(x=>x[0]==="revoke")')
                page.locator('#ecosystem-devices button').click();page.locator('#modal-confirm-btn').click();page.wait_for_function('calls.some(x=>x[0]==="revoke")')
                page.evaluate('testMichiLink()');assert 'incomplete or degraded' in page.locator('#qh-link-test-summary').inner_text()
                page.evaluate('loadAirCatStatus()');assert 'live connectivity not verified' in page.locator('#qh-aircat-summary').inner_text()
                assert page.locator('#page-michilink').evaluate('e=>e.scrollWidth<=e.clientWidth+1')
                # Rooms use canonical receiver IDs and reject changed eligibility before POST.
                page.evaluate('showSection("settings");switchSettingsTab("devices");qhLoadRoomPicker()')
                assert page.locator('#qh-room-picker input').count()==2
                page.evaluate('receivers.push({...receivers[0],revoked:true});qhLoadRoomPicker()');assert page.locator('#qh-room-picker input').count()==1
                page.evaluate('receivers.pop();qhLoadRoomPicker()');assert page.locator('#qh-room-picker input').count()==2
                page.locator('#qh-room-picker input').first.check();page.locator('#rg-name').fill('Living room');assert page.locator('#rg-receivers').input_value()=='speaker-a'
                page.evaluate('receivers[0].revoked=true;createRoomGroup()');assert not page.evaluate('calls.some(x=>x[0]==="create")')
                assert 'Selection changed' in page.locator('#qh-room-result').inner_text()
                page.evaluate('receivers[0].revoked=false;createRoomGroup()');assert page.evaluate('calls.find(x=>x[0]==="create")[1].receiver_ids')==['speaker-a']
                assert 'At least one receiver' in page.locator('#room-groups-list').inner_text()
                page.locator('#room-groups-list button[aria-label="Delete"]').click();page.locator('#modal-overlay [data-i18n="common.cancel"]').click();assert not page.evaluate('calls.some(x=>x[0]==="delete")')
                # Browser track selection is not based on a mutable list or unverified source.
                page.evaluate('''()=>{switchSettingsTab('streaming');window.fakeAudio={src:MichiAPI.streamUrl(A),currentSrc:MichiAPI.streamUrl(A),currentTime:12.5,readyState:1,ended:false,paused:true};window.getAudio=()=>fakeAudio;ServerPlayback.outputTarget='browser';BrowserPlayback.currentTrack={id:A,title:'Fixture song'};State.currentTrack=BrowserPlayback.currentTrack;MichiAPI.handoff=async body=>{calls.push(['handoff',body]);return {status:'handoff_accepted',track_id:body.track_id,playing:body.playing,position_ms:body.position_ms}};MichiAPI.playbackState=async()=>({track_id:A,playing:false,position_ms:12500});qhFillHandoff();}''')
                assert page.locator('#handoff-track-id').input_value()==A
                page.locator('#qh-handoff-send').click();page.evaluate('State.currentTrack={id:B}');page.locator('#modal-confirm-btn').click();assert not page.evaluate('calls.some(x=>x[0]==="handoff")')
                page.evaluate('State.currentTrack=BrowserPlayback.currentTrack;qhFillHandoff()');page.locator('#qh-handoff-send').click();page.locator('#modal-confirm-btn').click();page.wait_for_function('calls.some(x=>x[0]==="handoff")')
                assert page.evaluate('calls.find(x=>x[0]==="handoff")[1]')=={'track_id':A,'position_ms':12500,'playing':False}
                # Output selector reuses the real PUT/GET contract without switching local authority for handoff.
                page.evaluate("""()=>{window.output=null;MichiAPI.getPlaybackOutput=async()=>({output});MichiAPI.getChains=async()=>({chains:[]});MichiAPI.setPlaybackOutput=async target=>{calls.push(['output',target]);output=target;return {status:'output_selected',output:target}};fakeAudio.paused=false;qhFillHandoff();showOutputSelectorModal(true);}""")
                assert page.locator('#output-selector-modal .qh-output-option').count()==3
                page.locator('#output-selector-modal .qh-output-option').filter(has_text='Living room').click();page.wait_for_function("qhHandoffOutput?.id==='speaker-a'&&!qhOutputBusy")
                assert page.evaluate('ServerPlayback.outputTarget')=='browser'
                assert page.locator('#qh-handoff-output').inner_text()=='Living room'
                page.evaluate('qhConfirmHandoff()');page.evaluate('output={kind:"receiver",id:"speaker-b"}');page.locator('#modal-confirm-btn').click();page.wait_for_function("document.querySelector('#qh-handoff-selection').textContent.includes('re-confirm')")
                assert page.evaluate('calls.filter(x=>x[0]==="handoff").length')==1
                page.evaluate('showOutputSelectorModal(true)');page.locator('#output-selector-modal .qh-output-option').filter(has_text='Living room').click();page.wait_for_function('!qhOutputBusy');page.evaluate('qhConfirmHandoff()');page.locator('#modal-confirm-btn').click();page.wait_for_function('calls.filter(x=>x[0]==="handoff").length===2')
                assert page.evaluate('calls.filter(x=>x[0]==="handoff")[1][1].playing') is True
                assert not errors,(width,theme,errors)
                page.close();count+=1
        browser.close()
    print(f'PASS {count} K13 Link/room/handoff fixtures (mock API; no hardware)')
if __name__=='__main__':main()
