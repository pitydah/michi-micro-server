"""K17 functional DOM/locale regression; full app/HTML/catalogs; no layout or live backend claim."""
import json, os, re
from pathlib import Path
from playwright.sync_api import sync_playwright
STATIC=Path(__file__).resolve().parents[1]/'crates/michi-api/static'
HTML=re.sub(r'<link[^>]+>','',(STATIC/'index.html').read_text()).replace('<script src="/static/app.js?v=__MICHI_ASSET_HASH__"></script>','')
JS=(STATIC/'app.js').read_text()
CATS={l:json.loads((STATIC/'i18n'/f'{l}.json').read_text()) for l in ('en','es','pt','de','fr','it','ru','zh','ja')}
SETUP='''cat=>{
 _i18n=cat;_currentLang='en';AuthSession.state='authenticated';AuthSession.user={username:'fixture',is_admin:true};
 window.calls=[];window.payload={type:'michi.aircat.home.enrollment.v1',expiresAtMillis:Date.now()+120000,pinnedBaseUrl:'https://fixture.invalid:19443',homeId:'home-fixture',sourceMichiId:'server-fixture',nonce:'nonce-fixture'};
 MichiAPI.aircatStatus=async()=>{calls.push('status');return {tls_configured:true,tls_listener_ready:true,certificate_profile:'ca_issued_chain_present',chain_cryptographically_verified:true,android_trust_verification_status:'verified_with_explicit_trust_roots',pinned_base_url:payload.pinnedBaseUrl}};
 MichiAPI.aircatEnrollmentQr=async()=>{calls.push('qr');return payload};MichiAPI.aircatEnrollmentQrSvg=async()=>{calls.push('svg');return '<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 2 2"><rect width="2" height="2"/></svg>'};
 MichiAPI.homePendingEnrollments=async()=>{calls.push('pending');return {requests:[{request_id:'req-fixture',device_name:'Raw <name> {n}',client_michi_id:'device-fixture',device_type:'mobile',requested_roles:['control'],expires_at:'2030-01-01'}]}};
 MichiAPI.pairingSessions=async()=>{calls.push('pin');return {sessions:[{session_id:'pin-fixture',device_name:'Raw <name> {n}',client_michi_id:'michi-fixture',device_type:'mobile',status:'pending',pin:'012345',expires_in_seconds:60,attempts_remaining:3}]}};
 MichiAPI.request=async()=>{calls.push('discovery');return {ready:true,http_port:19090,tls_ready:true,tls_port:19443,advertised_addresses:['192.0.2.1'],whisker:{announcing:true,enabled:true,announces_sent:0},mdns:{publishing:false,enabled:true},warnings:['<img src=x>']}};
}'''
def main():
 with sync_playwright() as p:
  browser=p.chromium.launch(executable_path=os.environ.get('MICHI_CHROMIUM','/usr/bin/chromium'),args=['--no-sandbox']);page=browser.new_page();errors=[];page.on('pageerror',lambda e:errors.append(str(e)))
  # Sandbox denies navigation even with intercepted HTTPS. Simulate only secure-origin admission; keep admin/session guards.
  page.route('**/*',lambda r:r.abort());page.set_content(HTML)
  page.evaluate("Object.defineProperty(window,'localStorage',{value:{getItem:()=>null,setItem:()=>{},removeItem:()=>{}}})")
  page.add_script_tag(content=JS);page.evaluate(SETUP,CATS['en']);page.evaluate("window.qhHomeAdmin=()=>AuthSession.state==='authenticated'&&AuthSession.user?.is_admin===true")
  page.evaluate('''async()=>{await generateHomeEnrollmentQr();await refreshHomeEnrollmentRequests();await loadPairingSessions();await loadDiscoveryDiagnostics();await loadAirCatStatus();window.originalQr=_homeQrPayload;window.originalBlob=$('#home-qr-img').src;window.originalCalls=calls.length;window.originalApprove=$('[data-home-enroll-approve]');}''')
  assert page.evaluate('originalQr!==null && originalApprove!==null'),page.evaluate('document.body.innerText.slice(-4000)')
  for lang,cat in CATS.items():
   page.evaluate('([l,c])=>{_currentLang=l;_i18n=c;document.documentElement.lang=l;applyI18n()}',[lang,cat]);
   assert page.locator('[data-home-enroll-approve]').text_content()==cat['qh.compat.home_approve'],lang
   assert '012345' in page.locator('#pin-sessions-list').text_content(),lang
   assert cat['qh.compat.discovery.readiness'] in page.locator('#discovery-status-panel').text_content(),lang
   assert cat['qh.compat.aircat.trust_explicit'] in page.locator('#aircat-status-panel').text_content(),lang
   assert page.locator('#discovery-status-panel img').count()==0,lang
   assert page.evaluate("originalQr===_homeQrPayload&&originalBlob===$('#home-qr-img').src&&originalApprove===$('[data-home-enroll-approve]')&&calls.length===originalCalls"),lang
  # Exercise the three action gaps in the upstream manifest through actual DOM handlers and request wrappers.
  page.evaluate("""()=>{window.mutations=[];window.refreshHomeRoster=async()=>{};MichiAPI.request=async(path,options)=>{mutations.push({path,method:options?.method,body:options?.body});if(path.endsWith('/approve'))return {status:'approved',request_id:'req-fixture'};if(path.endsWith('/reject'))return {status:'rejected',request_id:'req-fixture'};if(path.endsWith('/cancel'))return {status:'cancelled',session_id:'pin-fixture'};throw Error('Unexpected endpoint');}}""")
  for sel,route in [('[data-home-enroll-approve]','/api/v1/home/enrollment/req-fixture/approve'),('[data-home-enroll-reject]','/api/v1/home/enrollment/req-fixture/reject'),('[data-pin-cancel-session]','/api/v1/pair/sessions/pin-fixture/cancel')]:
   before=page.evaluate('mutations.length');page.locator(sel).evaluate('(el)=>el.click()');page.wait_for_function('()=>qhHomeMutations.size===0');assert page.evaluate('mutations.length')==before+1;assert page.evaluate('mutations.at(-1)')=={'path':route,'method':'POST','body':{}},sel
  page.evaluate("""async()=>{AuthSession.user.is_admin=false;await approveHomeEnrollmentRequest('req-fixture','test');await rejectHomeEnrollmentRequest('req-fixture','test');await cancelPairingSession('pin-fixture');}""");assert page.evaluate('mutations.length')==3
  page.evaluate("()=>{AuthSession.state='anonymous';teardownProtected();}")
  page.evaluate("""async()=>{await approveHomeEnrollmentRequest('req-fixture','test');await rejectHomeEnrollmentRequest('req-fixture','test');await cancelPairingSession('pin-fixture');}""");assert page.evaluate('mutations.length')==3
  for lang,cat in CATS.items():
   page.evaluate('([l,c])=>{_currentLang=l;_i18n=c;applyI18n()}',[lang,cat]);assert page.evaluate('_homeQrPayload===null && !$("#home-qr-img").hasAttribute("src")'),lang
   assert '012345' not in page.locator('#pin-sessions-list').text_content(),lang
   assert page.locator('[data-home-enroll-approve]').count()==0,lang
   assert page.locator('#aircat-status-panel').text_content()=='',lang
  assert not errors,errors;browser.close();print('PASS 9 active locale switches + 9 post-logout switches + 3 DOM actions + 6 unauthorized refusals; actual HTML/controller, mock API, no geometry certification')
if __name__=='__main__':main()
