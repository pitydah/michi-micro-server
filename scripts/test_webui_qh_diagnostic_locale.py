"""Real WebUI DOM, simulated diagnostic/settings/jobs API; no backend certification."""
import json,os
from playwright.sync_api import sync_playwright
from test_webui_qh_shell import HTML,CSS,JS,STATIC
LANGS=('en','es','pt','de','fr','it','ru','zh','ja')
SETUP='''async()=>{_i18n=window.catalog;_currentLang='en';AuthSession.state='authenticated';AuthSession.user={username:'fixture'};window.calls=[];
 const settings={ffmpeg_available:true,effective_transcode_workers:0,effective_db_pool:4,job_max_concurrent:2};
 MichiAPI.settings=async()=>{calls.push('settings');return settings};MichiAPI.diagnostics=async()=>{calls.push('diagnostics');return {healthy:true,degraded:false,player_compatibility:{contract_status:'v1',supports_queue_transfer:true,supports_import_preflight:false},db:{total_tracks:0}}};
 MichiAPI.jobs=async()=>{calls.push('jobs');return {jobs:[{id:'job <img> $& {name}',kind:'scan',status:'running'},{id:'second',kind:'cleanup',status:'unknown-state'}]}};
 await loadDiagnostics();await loadJobs();
 const track={id:'11111111-1111-4111-8111-111111111111',title:'Track <img> $& {name}',duration_ms:0};State.tracks=[track];State.allTracks=[track];qhCatalogState='ready';qhLibraryView={kind:'catalog',state:'ready'};
 currentSection='library';document.querySelectorAll('.section-page').forEach(el=>el.classList.toggle('hidden',el.id!=='page-library'));qhRenderLibrary();window.baseline=calls.length;document.querySelector('#library-table .qh-track-action').focus();
}'''
def main():
 cats={l:json.loads((STATIC/'i18n'/f'{l}.json').read_text()) for l in LANGS}
 with sync_playwright() as p:
  browser=p.chromium.launch(executable_path=os.environ.get('MICHI_CHROMIUM','/usr/bin/chromium'),args=['--no-sandbox']);page=browser.new_page(viewport={'width':1440,'height':900});errors=[];page.on('pageerror',lambda e:errors.append(str(e)));page.route('**/*',lambda r:r.abort());page.set_content(HTML);page.add_style_tag(content=CSS)
  page.evaluate("Object.defineProperty(window,'localStorage',{value:{getItem:()=>null,setItem:()=>{},removeItem:()=>{}}})");page.evaluate('cat=>window.catalog=cat',cats['en']);page.add_script_tag(content=JS);page.evaluate(SETUP)
  for lang,cat in cats.items():
   page.evaluate('([lang,cat])=>{_currentLang=lang;_i18n=cat;applyI18n()}',[lang,cat]);assert page.locator('#diag-status').text_content()==cat['qh.maint.health_healthy'];assert page.locator('#diag-ffmpeg').text_content()==cat['qh.maint.yes'];assert page.locator('#jobs-list .qh-job-row span').first.text_content()==cat['qh.job.running'];assert page.locator('#jobs-list .qh-job-row span').last.text_content()==cat['qh.service.unknown'];assert page.locator('#jobs-list code').first.text_content()=='job <img> $& {name}';assert page.evaluate("document.activeElement===document.querySelector('#library-table .qh-track-action')");assert page.evaluate('calls.length===baseline')
  page.evaluate("()=>{qhResetMaintenance();_i18n=window.catalog;_currentLang='en';qhLocaleRefresh()}");assert page.locator('#jobs-list').text_content()=='';assert page.locator('#diag-status').text_content()=='—';assert not errors,errors;browser.close();print('PASS 9 diagnostic locale switches, library focus, reset isolation, zero new API calls')
if __name__=='__main__':main()
