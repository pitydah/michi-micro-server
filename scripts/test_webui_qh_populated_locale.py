"""Change all nine languages with populated views; no additional API activity on relabel."""
import json,os
from playwright.sync_api import sync_playwright
from test_webui_qh_shell import HTML,CSS,JS,STATIC
LANGS=('en','es','pt','de','fr','it','ru','zh','ja')
SETUP='''async()=>{_i18n=window.catalog;_currentLang='en';AuthSession.state='authenticated';AuthSession.user={username:'fixture'};window.calls=[];
 const id='11111111-1111-4111-8111-111111111111',name='User $& {name} <img> — Retry';window.fixtureName=name;
 const playlist={id,name,description:'Original description',track_count:1};const entry={title:name,artist:'Artist',played_at:'2026-11-29T12:00:00Z'};
 State.serverInfo={features:{library:true,search:false,streaming:'true',receivers:true}};
 MichiAPI.playlists=async()=>{calls.push('playlists');return {playlists:[playlist]}};MichiAPI.history=async()=>{calls.push('history');return {history:[entry],total:51}};MichiAPI.historyStats=async()=>{calls.push('stats');return {total:51}};
 MichiAPI.sources=async()=>{calls.push('sources');return {sources:[{id,name,stream_type:'podcast',enabled:true}]}};MichiAPI.sourceEpisodes=async()=>{calls.push('episodes');return {episodes:[{id,title:name}]}};
 MichiAPI.chains=async()=>{calls.push('chains');return {chains:[{id,name,playing:false}]}};
 MichiAPI.request=async()=>{calls.push('unexpected');throw Error('unexpected')};
 await loadPlaylists();await loadHistory();await loadSources();await showEpisodes(id,name);currentSection='chains';await loadChains();
 State.currentTrack={id,duration_ms:0};qhSyntheticTracks.set(State.currentTrack,'radio');applyI18n();window.baseline=calls.length;
 currentSection='playlists';document.querySelectorAll('.section-page').forEach(el=>el.classList.toggle('hidden',el.id!=='page-playlists'));switchPlaylistTab('all');
 const control=document.querySelector('#playlists-list .qh-playlist-card button:last-child');control.focus();window.savedFocus=control;
}'''
def main():
  cats={l:json.loads((STATIC/'i18n'/f'{l}.json').read_text()) for l in LANGS}
  with sync_playwright() as p:
    browser=p.chromium.launch(executable_path=os.environ.get('MICHI_CHROMIUM','/usr/bin/chromium'),args=['--no-sandbox']);page=browser.new_page(viewport={'width':390,'height':844});errors=[];page.on('pageerror',lambda e:errors.append(str(e)));page.route('**/*',lambda r:r.abort());page.set_content(HTML);page.add_style_tag(content=CSS)
    page.evaluate("Object.defineProperty(window,'localStorage',{value:{getItem:()=>null,setItem:()=>{},removeItem:()=>{}}})");page.evaluate('cat=>window.catalog=cat',cats['en']);page.add_script_tag(content=JS);page.evaluate(SETUP)
    for lang,cat in cats.items():
      page.evaluate('([lang,cat])=>{_currentLang=lang;document.documentElement.lang=lang;_i18n=cat;applyI18n()}',[lang,cat])
      name=page.evaluate('fixtureName')
      assert page.locator('#playlists-list strong').inner_text()==name
      assert page.locator('#playlists-list .qh-playlist-card button:last-child').get_attribute('aria-label')==cat['common.delete']+' '+name
      assert page.evaluate('document.activeElement===savedFocus')
      assert page.locator('#history-table th').first.text_content()==cat['qh.music.song']
      assert page.locator('#history-stats .stat-label').first.text_content()==cat['qh.history.total']
      assert page.locator('#history-pagination button').last.text_content()==cat['qh.history.next']
      assert page.locator('#sources-list strong').text_content()==name
      assert page.locator('#sources-list button').first.text_content()==cat['qh.source.episodes']
      assert page.locator('#episodes-list button').first.text_content()==cat['qh.source.browser']
      assert page.locator('#chains-list button span span').first.text_content()==cat['qh.chain.reported_idle']
      assert page.locator('#np-title').text_content()==cat['qh.source.radio_title']
      assert page.locator('#features-grid').text_content().find(cat['qh.link.device.unknown'])>=0
      assert page.evaluate('calls.length===baseline') and page.locator('#playlists-list strong img').count()==0
    assert not errors,errors
    browser.close();print(f'PASS {len(LANGS)} populated locale switches, stable focus, no extra API calls, source metadata literal')
if __name__=='__main__':main()
