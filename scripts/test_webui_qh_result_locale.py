"""Persistent operation results and open confirmation localization, using actual UI and mocked API."""
import json, os
from playwright.sync_api import sync_playwright
from test_webui_qh_shell import HTML, CSS, JS, STATIC
LANGS=('en','es','pt','de','fr','it','ru','zh','ja')
SETUP='''async()=>{
 _i18n=window.catalog;_currentLang='en';AuthSession.state='authenticated';AuthSession.user={username:'fixture'};
 window.calls=[];window.a='11111111-1111-4111-8111-111111111111';window.b='22222222-2222-4222-8222-222222222222';window.pid='33333333-3333-4333-8333-333333333333';window.nameLiteral='List $& {n} <img>';
 MichiAPI.createPlaylist=async(name)=>{calls.push(['create',name]);return {id:pid}};
 MichiAPI.addPlaylistTrack=async(id,track)=>{calls.push(['add',id,track]);if(track===b)throw Error('private failure');return {status:'ok',playlist_track:{track_id:track}}};
 window.loadPlaylists=()=>{};window.loadSources=async()=>{};
 MichiAPI.handoff=async(body)=>{calls.push(['handoff',body]);return {status:'handoff_accepted',track_id:body.track_id,playing:body.playing,position_ms:body.position_ms}};
 MichiAPI.playbackState=async()=>{calls.push(['readback']);return {track_id:a,playing:false,position_ms:5000}};
 MichiAPI.addSource=async()=>{calls.push(['source']);return {source:{id:pid},feed_status:'fetch_failed'}};
 MichiAPI.smartPlaylist=async()=>{calls.push(['smart']);return {playlist:{id:pid},tracks_added:1}};
 MichiAPI.playlistTracks=async()=>{calls.push(['tracks']);return {playlist:{id:pid},tracks:[{id:a}]}};
 $('#qh-playlist-name').value=nameLiteral;$('#sync-playlist-tracks').value=a+'\\n'+b;await syncPlaylist();
 $('#handoff-track-id').value=a;$('#handoff-position').value='0';$('#handoff-playing').checked=false;await transferHandoff();
 $('#source-url-input').value='https://example.test/feed';await addSource();
 $('#smart-name').value='Smart fixture';$('#smart-rule').value='most_played';$('#smart-limit').value='10';await createSmartPlaylist();
 currentSection='playlists';document.querySelectorAll('.section-page').forEach(el=>el.classList.toggle('hidden',el.id!=='page-playlists'));
 confirmDeletePlaylist(pid,nameLiteral);window.baseline=calls.length;
}'''
def main():
 cats={l:json.loads((STATIC/'i18n'/f'{l}.json').read_text()) for l in LANGS}
 with sync_playwright() as p:
  browser=p.chromium.launch(executable_path=os.environ.get('MICHI_CHROMIUM','/usr/bin/chromium'),args=['--no-sandbox']);page=browser.new_page(viewport={'width':1440,'height':900});errors=[];page.on('pageerror',lambda e:errors.append(str(e)));page.route('**/*',lambda r:r.abort());page.set_content(HTML);page.add_style_tag(content=CSS)
  page.evaluate("Object.defineProperty(window,'localStorage',{value:{getItem:()=>null,setItem:()=>{},removeItem:()=>{}}})");page.evaluate('cat=>window.catalog=cat',cats['en']);page.add_script_tag(content=JS);page.evaluate(SETUP)
  page.locator('#modal-confirm-btn').focus();
  for lang,cat in cats.items():
   page.evaluate('([lang,cat])=>{_currentLang=lang;_i18n=cat;document.documentElement.lang=lang;applyI18n()}',[lang,cat])
   assert page.locator('#qh-playlist-editor-result [data-qh-result-message]').text_content()==cat['qh.legacy.playlist_partial']
   assert page.locator('#qh-playlist-editor-result [data-qh-result-counts]').text_content()==cat['qh.legacy.playlist_counts'].replace('{added}','1').replace('{failed}','1')
   assert page.locator('#qh-playlist-editor-result li').text_content()=='22222222-2222-4222-8222-222222222222: '+cat['qh.service.unknown']
   assert page.locator('#handoff-result [data-qh-result-message]').text_content()==cat['qh.legacy.handoff_position'].replace('{observed}','5000').replace('{requested}','0')
   assert page.locator('#source-add-result').text_content()==cat['qh.source.partial']
   assert page.locator('#qh-smart-result').text_content()==cat['qh.music.playlist_count'].replace('{n}','1')
   assert page.locator('#modal-message').text_content()==cat['qh.legacy.delete_playlist'].replace('{name}','List $& {n} <img>')
   assert page.locator('#modal-confirm-btn').text_content()==cat['common.delete']
   assert page.locator('#modal-message img').count()==0
   assert page.evaluate('calls.length===baseline')
   assert page.evaluate("document.activeElement.id==='modal-confirm-btn'")
  page.locator('#modal-overlay [data-i18n="common.cancel"]').click();assert page.evaluate('calls.length===baseline')
  # Success includes a literal name with interpolation metacharacters, not a second template.
  page.evaluate("async()=>{MichiAPI.addPlaylistTrack=async()=>({status:'ok',playlist_track:{}});$('#qh-playlist-name').value=nameLiteral;$('#sync-playlist-tracks').value=a;await syncPlaylist()}")
  for lang,cat in cats.items():
   page.evaluate('([lang,cat])=>{_currentLang=lang;_i18n=cat;applyI18n()}',[lang,cat]);assert page.locator('#qh-playlist-editor-result [data-qh-result-message]').text_content()==cat['qh.legacy.playlist_created'].replace('{n}','1').replace('{name}','List $& {n} <img>');assert page.locator('#qh-playlist-editor-result img').count()==0
  # An already-open output selector is relabeled in place, without selecting a destination.
  page.evaluate('''async()=>{MichiAPI.getReceivers=async()=>{calls.push(['outputs']);return {receivers:[{receiver_id:'speaker-1',name:nameLiteral,paired:true,authenticated:true,revoked:false,presence:'verified_online'}]}};MichiAPI.getRoomGroups=async()=>({groups:[]});MichiAPI.getChains=async()=>({chains:[]});MichiAPI.getPlaybackOutput=async()=>({output:null});await showOutputSelectorModal(false);window.baseline=calls.length;}''')
  page.locator('#output-selector-modal button').last.focus()
  for lang,cat in cats.items():
   page.evaluate('([lang,cat])=>{_currentLang=lang;_i18n=cat;applyI18n()}',[lang,cat]);assert page.locator('#qh-output-title').text_content()==cat['qh.output.title'];assert page.locator('#output-selector-modal button').last.text_content()==cat['common.cancel'];assert page.locator('#output-selector-modal .qh-output-option strong').first.text_content()==cat['qh.output.browser'];assert page.locator('#output-selector-modal .qh-output-option strong').last.text_content()=='List $& {n} <img>';assert page.locator('#output-selector-modal .qh-output-option span span').last.text_content()==cat['qh.room.present'];assert page.evaluate('calls.length===baseline');assert page.evaluate("document.activeElement===$('#output-selector-modal .qh-output-card > button')")
  page.locator('#output-selector-modal button').last.click();assert page.evaluate('calls.length===baseline')
  # No stale song survives a lost dashboard observation.
  page.evaluate("()=>{State.dashboard={library:{tracks:1},playback:{has_current:true,title:nameLiteral,state:'playing'}};renderDashboard();State.dashboard=null;renderDashboard()}")
  assert page.locator('#dashboard-now-title').text_content()==cats['ja']['qh.service.unknown']
  page.evaluate("()=>{AuthSession.state='anonymous';teardownProtected();_i18n=window.catalog;_currentLang='en';applyI18n()}")
  for sel in ('#qh-playlist-editor-result','#handoff-result','#source-add-result','#qh-smart-result'):assert page.locator(sel).text_content()==''
  assert not errors,errors;browser.close();print('PASS 9 persistent-result/modal locale switches + 9 literal-name success switches + 9 output-selector switches; no writes on relocalization; cancellation and logout isolation')
if __name__=='__main__':main()
