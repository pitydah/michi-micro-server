
// ── Playlists ────────────────────────────────────────────────────
let qhPlaylistsRead=0;
async function loadPlaylists(){
  if(AuthSession.state!=='authenticated')return;
  const epoch=qhLibraryEpoch,read=++qhPlaylistsRead,current=()=>epoch===qhLibraryEpoch&&read===qhPlaylistsRead&&AuthSession.state==='authenticated';
  for(const id of ['#playlists-list','#smart-playlists-list'])renderEmpty($(id),fluentIcon('clock'),t('common.loading'),'','common.loading');
  const count=$('#playlist-count');if(count)count.textContent='—';
  try{const raw=await MichiAPI.playlists();if(!current())return;if(!Array.isArray(raw?.playlists)||raw.playlists.some(p=>!qhValidTrackId(p?.id)))throw Error('Unconfirmed playlists');
    renderPlaylists(raw.playlists);if(count)count.textContent=String(raw.playlists.length);renderSmartList(raw.playlists.filter(p=>typeof p.description==='string'&&p.description.startsWith('Smart playlist')));
  }catch(_){if(current())for(const id of ['#playlists-list','#smart-playlists-list']){const el=$(id);if(!el)continue;renderEmpty(el,fluentIcon('warning'),t('common.error'),'','common.error');const retry=document.createElement('button');retry.type='button';retry.className='btn btn-ghost';retry.dataset.i18n='common.retry';retry.textContent=t('common.retry');retry.addEventListener('click',loadPlaylists);el.append(retry);}}
}
function qhRenderPlaylistCards(playlists,container){
  if(!container)return;if(!playlists?.length){renderEmpty(container,fluentIcon('list'),t('empty.no_playlists'),'','empty.no_playlists');return;}
  container.replaceChildren();const epoch=qhLibraryEpoch;
  for(const p of playlists){if(!qhValidTrackId(p.id))continue;
    const card=document.createElement('div');card.className='playlist-item qh-playlist-card';
    const isSmart=typeof p.description==='string'&&p.description.startsWith('Smart playlist');
    const open=document.createElement('button');open.type='button';open.className='qh-playlist-open';open.innerHTML=fluentIcon(isSmart?'star':'list')+'<span><strong>'+esc(p.name||'—')+(isSmart?' <span class="badge beta qh-playlist-smart-badge">'+esc(t('qh.ui.playlist_smart'))+'</span>':'')+'</strong><span>'+esc(p.description||'')+'</span></span>';
    const current=()=>epoch===qhLibraryEpoch&&AuthSession.state==='authenticated'&&card.isConnected;
    open.addEventListener('click',()=>{if(current())openPlaylistTracks(p.id,p.name);});card.append(open);
    const meta=document.createElement('span');meta.className='qh-playlist-count';meta.textContent=Number.isSafeInteger(p.track_count)&&p.track_count>=0?String(p.track_count):'—';card.append(meta);
    const exportBtn=document.createElement('button');exportBtn.type='button';exportBtn.dataset.qhAction='playlists.export';exportBtn.className='btn btn-ghost';exportBtn.textContent='M3U';exportBtn.addEventListener('click',()=>{if(current())exportPlaylistM3U(p.id);});card.append(exportBtn);
    const edit=document.createElement('button');edit.type='button';edit.className='btn btn-ghost';edit.dataset.qhPlaylistEdit=p.id;qhLocaleLabel(edit,'qh.playlist.edit',' '+(p.name||''));qhLocaleText(edit,'qh.playlist.edit');edit.addEventListener('click',()=>{if(current())qhOpenPlaylistEditor(p,edit);});card.append(edit);
    const del=document.createElement('button');del.type='button';del.dataset.qhAction='playlists.delete';del.className='btn btn-ghost';del.innerHTML=fluentIcon('delete');qhLocaleLabel(del,'common.delete',' '+(p.name||''));del.addEventListener('click',()=>{if(current())confirmDeletePlaylist(p.id,p.name);});card.append(del);container.append(card);
  }
}
function renderPlaylists(playlists){qhRenderPlaylistCards(playlists,$('#playlists-list'));}
async function openPlaylistTracks(id,name){if(!qhValidTrackId(id))return;return qhOpenLibraryView('playlist',{id,name},()=>MichiAPI.playlistTracks(id));}

function exportPlaylistM3U(id) {
  if (!canPerformProtectedAction()) return;
  window.open('/api/v1/playlists/' + id + '/export/m3u', '_blank');
}

function confirmDeletePlaylist(id, name) {
  if (!canPerformProtectedAction()) return;
  if(!qhValidTrackId(id))return;const epoch=qhLibraryEpoch;
  showModal(()=>t('common.delete'),()=>t('qh.legacy.delete_playlist',{name}),()=>t('common.delete'), async function () {
    if(epoch!==qhLibraryEpoch||AuthSession.state!=='authenticated')return;
    try {
      const raw=await MichiAPI.deletePlaylist(id);
      if(epoch!==qhLibraryEpoch||AuthSession.state!=='authenticated')return;
      if(raw?.status!=='deleted')throw Error('Unconfirmed deletion');
      showToast(t('toast.deleted'),false,'toast.deleted');
      qhRemoveLibraryPlaylist(id);
      loadPlaylists();
    } catch (_) {
      if(epoch===qhLibraryEpoch&&AuthSession.state==='authenticated')showToast(t('common.error'),true,'common.error');
    }
  });
}

function renderSmartList(playlists){qhRenderPlaylistCards(playlists,$('#smart-playlists-list'));}

const QH_PLAYLIST_TABS=['browse','smart','backup'];
function switchPlaylistTab(tab) {
  if(!QH_PLAYLIST_TABS.includes(tab))return;
  if(tab!=='browse')qhResetPlaylistEditor();
  $$('#qh-playlist-tabs [role="tab"]').forEach(b=>{
    const selected=b.dataset.tab===tab;b.classList.toggle('active',selected);
    b.setAttribute('aria-selected',String(selected));b.tabIndex=selected?0:-1;
  });
  for(const key of QH_PLAYLIST_TABS){const pane=$('#playlist-tab-'+key);if(pane)pane.classList.toggle('hidden',key!==tab);}
  if(tab==='browse')loadPlaylists();
}
function qhPlaylistTabKey(e){
  const button=e.target.closest('#qh-playlist-tabs [role="tab"]');if(!button)return;
  const index=QH_PLAYLIST_TABS.indexOf(button.dataset.tab);if(index<0)return;
  let next;if(e.key==='ArrowRight')next=(index+1)%3;else if(e.key==='ArrowLeft')next=(index+2)%3;else if(e.key==='Home')next=0;else if(e.key==='End')next=2;else return;
  e.preventDefault();switchPlaylistTab(QH_PLAYLIST_TABS[next]);$('#qh-playlist-tab-'+QH_PLAYLIST_TABS[next])?.focus();
}
document.addEventListener('keydown',qhPlaylistTabKey);

function qhRenderSmartRule(){
  const rule=$('#smart-rule'),row=$('#smart-param-row'),label=$('#smart-param-label'),input=$('#smart-param');
  if(!rule||!row||!label||!input)return;
  const key=rule.value==='by_genre'?'qh.ui.genre':rule.value==='by_year'?'qh.ui.year':null;
  row.style.display=key?'flex':'none';
  if(key){label.dataset.i18n=key;label.textContent=t(key);qhLocaleBind(input,'placeholder',()=>t(key)+' · '+(key==='qh.ui.genre'?'Jazz':'2024'));}
  else {qhLocaleBindings.get(input)?.delete('placeholder');input.placeholder='';}
}
document.addEventListener('DOMContentLoaded',()=>{$('#smart-rule')?.addEventListener('change',qhRenderSmartRule);qhRenderSmartRule();});

// The WebUI editor never treats an accepted write as proof of persisted metadata.
let qhPlaylistEditor=null,qhPlaylistWrite=null;
function qhPlaylistMetadata(p){return qhValidTrackId(p?.id)&&typeof p.name==='string'&&(p.description==null||typeof p.description==='string');}
function qhPlaylistFieldsEqual(p,name,description){return qhPlaylistMetadata(p)&&p.name===name&&(p.description??'')===description;}
function qhResetPlaylistEditor(restore=false){
  const old=qhPlaylistEditor;qhPlaylistEditor=null;const form=$('#qh-playlist-editor');if(form){form.hidden=true;form.reset();}
  for(const id of ['#qh-playlist-name','#qh-playlist-description','#qh-playlist-create-submit','#qh-playlist-update-submit','#qh-playlist-cancel','#qh-picker-query','#sync-playlist-tracks']){const el=$(id);if(el)el.disabled=false;}
  const tracks=$('#sync-playlist-tracks');if(tracks)tracks.value='';
  const picker=$('#qh-playlist-picker');if(picker)picker.replaceChildren();
  const pickerQuery=$('#qh-picker-query');if(pickerQuery)pickerQuery.value='';
  const pickerCount=$('#qh-picker-count');if(pickerCount)pickerCount.textContent='0';
  const message=$('#qh-playlist-editor-result');if(message)qhLocaleValue(message,'');
  if(restore){const target=old?.trigger?.isConnected?old.trigger:$('#qh-playlist-new');target?.focus();}
}
function qhOpenPlaylistEditor(p,trigger,withSongs=false){
  if(!canPerformProtectedAction()||qhPlaylistWrite||!$('#qh-playlist-editor')||(p&&!qhPlaylistMetadata(p)))return;
  if(qhPlaylistEditor&&!withSongs){$('#qh-playlist-name')?.focus();return;}
  if($('#playlist-tab-browse')?.classList.contains('hidden')) switchPlaylistTab('browse');
  qhResetPlaylistEditor();
  qhPlaylistEditor={epoch:qhLibraryEpoch,original:p?{id:p.id,name:p.name,description:p.description??''}:null,trigger,withSongs:!!withSongs&&!p};
  const name=$('#qh-playlist-name'),desc=$('#qh-playlist-description');name.value=p?.name??'';desc.value=p?.description??'';
  // Preserve the server's Smart playlist provenance marker; metadata editing cannot erase it.
  desc.readOnly=!!p&&typeof p.description==='string'&&p.description.startsWith('Smart playlist');
  const songsBox=$('#qh-playlist-composer-songs');if(songsBox)songsBox.hidden=!!p;
  $('#qh-playlist-create-submit').hidden=!!p;$('#qh-playlist-update-submit').hidden=!p;
  const title=$('#qh-playlist-editor-title');
  title.dataset.i18n=p?'qh.playlist.edit':(withSongs?'qh.playlist.choose_songs':'qh.playlist.new_empty');
  qhLocaleText(title,title.dataset.i18n);$('#qh-playlist-editor').hidden=false;name.focus();
}
function qhOpenPlaylistComposerWithSongs(){
  if(!canPerformProtectedAction())return;
  switchPlaylistTab('browse');
  qhOpenPlaylistEditor(null,$('#qh-playlist-new-songs'),true);
}
async function qhCreatePlaylistRecord(name, description, trackIds) {
  const response = Array.isArray(trackIds) && trackIds.length > 0
    ? await MichiAPI.createPlaylist(name, description, trackIds)
    : await MichiAPI.createPlaylist(name, description);
  const playlist = response?.playlist || null;
  const id = response?.id || playlist?.id || null;
  return { response, playlist, id };
}

async function createPlaylist(name, description, trackIds) {
  if(!canPerformProtectedAction()||qhPlaylistWrite)return;
  name=typeof name==='string'?name.trim():'';description=typeof description==='string'?description:'';
  const ids=Array.isArray(trackIds)?trackIds.map(v=>typeof v==='string'?v.trim():'').filter(Boolean):[];
  if(!name)return;
  if(ids.some(id=>!qhValidTrackId(id))){showToast(t('qh.legacy.valid_uuid'),true,'qh.legacy.valid_uuid');return;}
  const epoch=qhLibraryEpoch,token={};qhPlaylistWrite=token;const current=()=>qhLinkCurrent(epoch)&&qhPlaylistWrite===token;
  try{
    const created=await qhCreatePlaylistRecord(name,description,ids);if(!current())return;
    const p=created.playlist;if(!qhPlaylistFieldsEqual(p,name,description))throw Error('Unconfirmed playlist creation');
    const read=await MichiAPI.playlist(p.id);if(!current())return;
    if(read?.playlist?.id!==p.id||!qhPlaylistFieldsEqual(read.playlist,name,description))throw Error('Unconfirmed playlist readback');
    showToast(ids.length?t('qh.legacy.playlist_created',{name,n:ids.length}):t('toast.created'),false,ids.length?'qh.legacy.playlist_created':'toast.created',ids.length?{name,n:ids.length}:undefined);
    await loadPlaylists();return current()?read.playlist:undefined;
  }catch(_){if(current()){showToast(t('qh.music.playlist_uncertain'),true,'qh.music.playlist_uncertain');await loadPlaylists();}}
  finally{if(qhPlaylistWrite===token)qhPlaylistWrite=null;}
}
window.createPlaylist = createPlaylist;

async function updatePlaylist(id, body, expected) {
  if(!canPerformProtectedAction()||qhPlaylistWrite||!qhValidTrackId(id))return;
  if(!body||typeof body!=='object'||(body.name!==undefined&&typeof body.name!=='string')||(body.description!==undefined&&typeof body.description!=='string'))return;
  if(body.name!==undefined&&!body.name.trim())return;
  const epoch=qhLibraryEpoch,token={};qhPlaylistWrite=token;const current=()=>qhLinkCurrent(epoch)&&qhPlaylistWrite===token;
  try{
    const before=await MichiAPI.playlist(id);if(!current())return;
    const original=before?.playlist;if(original?.id!==id||!qhPlaylistMetadata(original))throw Error('Unconfirmed playlist');
    if(expected&&(!qhPlaylistFieldsEqual(original,expected.name,expected.description)||expected.id!==id))throw Error('Playlist changed');
    const name=body.name===undefined?original.name:body.name.trim(),description=body.description===undefined?(original.description??''):body.description;
    if(original.description?.startsWith('Smart playlist')&&description!==original.description)throw Error('Smart provenance');
    const response=await MichiAPI.updatePlaylist(id,body.name===undefined?undefined:name,body.description===undefined?undefined:description);if(!current())return;
    if(response?.status!=='ok'||response.playlist?.id!==id||!qhPlaylistFieldsEqual(response.playlist,name,description))throw Error('Unconfirmed update');
    const read=await MichiAPI.playlist(id);if(!current())return;
    if(read?.playlist?.id!==id||!qhPlaylistFieldsEqual(read.playlist,name,description))throw Error('Unconfirmed readback');
    qhRenameLibraryPlaylist(id,name);
    showToast(t('toast.updated'),false,'toast.updated');await loadPlaylists();return current()?read.playlist:undefined;
  }catch(_){if(current()){showToast(t('common.error'),true,'common.error');await loadPlaylists();}}
  finally{if(qhPlaylistWrite===token)qhPlaylistWrite=null;}
}
window.updatePlaylist = updatePlaylist;

async function qhSubmitPlaylistEditor(event){
  event.preventDefault();const editor=qhPlaylistEditor;
  if(!editor||editor.epoch!==qhLibraryEpoch||qhPlaylistWrite||editor.submitted||!canPerformProtectedAction())return;
  const name=$('#qh-playlist-name').value.trim(),description=$('#qh-playlist-description').value;
  if(!name){showToast(t('error.please_enter_name'),true,'error.please_enter_name');return;}
  const trackIds=!editor.original?($('#sync-playlist-tracks')?.value||'').split(/\r?\n/).map(v=>v.trim()).filter(Boolean):[];
  if(trackIds.some(id=>!qhValidTrackId(id))){showToast(t('qh.legacy.valid_uuid'),true,'qh.legacy.valid_uuid');return;}
  editor.submitted=true;const form=$('#qh-playlist-editor');for(const el of form.querySelectorAll('input,textarea,button'))el.disabled=true;
  qhLocaleText($('#qh-playlist-editor-result'),'common.loading');
  const result=editor.original?await updatePlaylist(editor.original.id,{name,description},editor.original):await createPlaylist(name,description,trackIds);
  if(qhPlaylistEditor!==editor||!qhLinkCurrent(editor.epoch))return;
  if(result){qhResetPlaylistEditor(true);return;}
  // A network error may have committed. Do not retry an ambiguous mutation from the same form.
  qhLocaleText($('#qh-playlist-editor-result'),editor.original?'qh.playlist.update_uncertain':'qh.music.playlist_uncertain');$('#qh-playlist-cancel').disabled=false;
}
const qhPlaylistBound=new WeakSet();
function qhBindPlaylistEditor(){
  const form=$('#qh-playlist-editor');if(!form||qhPlaylistBound.has(form))return;qhPlaylistBound.add(form);
  $('#qh-playlist-new')?.addEventListener('click',event=>qhOpenPlaylistEditor(null,event.currentTarget));
  form.addEventListener('submit',qhSubmitPlaylistEditor);
  $('#qh-playlist-cancel')?.addEventListener('click',()=>{if(!qhPlaylistWrite)qhResetPlaylistEditor(true);});
  form.addEventListener('keydown',event=>{if(event.key==='Escape'&&!qhPlaylistWrite){event.preventDefault();event.stopPropagation();qhResetPlaylistEditor(true);}});
}
if(document.readyState==='loading')document.addEventListener('DOMContentLoaded',qhBindPlaylistEditor,{once:true});else qhBindPlaylistEditor();

let qhSmartBusy=false;
async function createSmartPlaylist() {
  if (!canPerformProtectedAction()||qhSmartBusy) return;
  var name = $('#smart-name')?.value.trim();
  var rule = $('#smart-rule')?.value;
  var limitText = $('#smart-limit')?.value.trim() || '';
  var limit = /^\d+$/.test(limitText) ? Number(limitText) : NaN;
  if (!Number.isSafeInteger(limit) || limit < 1 || limit > 200) {
    showToast(t('qh.legacy.valid_limit'),true,'qh.legacy.valid_limit');
    return;
  }
  if (!name) { showToast(t('error.please_enter_name'),true,'error.please_enter_name'); return; }

  var params = {};
  if (rule === 'by_genre' || rule === 'by_year') {
    var pval = $('#smart-param')?.value.trim();
    if (!pval) { showToast(t('error.please_enter_value'),true,'error.please_enter_value'); return; }
    if (rule === 'by_year') {
      const year = /^\d+$/.test(pval) ? Number(pval) : NaN;
      if (!Number.isSafeInteger(year) || year < 1 || year > 9999) {
        showToast(t('qh.legacy.valid_year'),true,'qh.legacy.valid_year');
        return;
      }
      params.year = year;
    } else params.genre = pval;
  }
  params.limit = limit;
  const epoch=qhLibraryEpoch,current=()=>epoch===qhLibraryEpoch&&AuthSession.state==='authenticated',button=$('#qh-smart-create'),result=$('#qh-smart-result');
  qhSmartBusy=true;if(button)button.disabled=true;if(result)qhLocaleText(result,'common.loading');
  try {
    const raw=await MichiAPI.smartPlaylist(name,rule,params);if(!current())return;
    const id=raw?.playlist?.id;if(!qhValidTrackId(id))throw Error('Unconfirmed creation');
    if($('#smart-name')?.value.trim()===name)$('#smart-name').value='';
    // The backend counts attempted additions, not necessarily successful writes. Read the actual playlist.
    let messageKey='qh.music.playlist_partial',messageVars;
    try{const observed=await MichiAPI.playlistTracks(id);if(!current())return;if(observed?.playlist?.id===id&&qhTracksValid(observed)&&observed.tracks.length===raw.tracks_added){messageKey='qh.music.playlist_count';messageVars={n:observed.tracks.length};}}catch(_){}
    if(!current())return;if(result)qhLocaleText(result,messageKey,messageVars);loadPlaylists();
  }catch(_){if(current()&&result)qhLocaleText(result,'qh.music.playlist_uncertain');}
  finally{if(current()){qhSmartBusy=false;if(button)button.disabled=false;}}
}

// ── History ──────────────────────────────────────────────────────
let _historyOffset = 0, qhHistoryRead=0, qhHistoryClearBusy=false;
const _historyLimit = 50;

function qhReadNotice(el,kind,retry){
  if(!el)return;renderEmpty(el,fluentIcon(kind==='error'?'warning':'clock'),t(kind==='error'?'common.error':'common.loading'),'',kind==='error'?'common.error':'common.loading');
  if(kind==='error'&&retry){const button=document.createElement('button');button.type='button';button.className='btn btn-ghost';qhLocaleText(button,'common.retry');button.addEventListener('click',()=>{if(button.isConnected&&AuthSession.state==='authenticated')retry();});el.append(button);}
}
async function loadHistory(){
  if(AuthSession.state!=='authenticated')return;
  const epoch=qhLibraryEpoch,read=++qhHistoryRead,offset=_historyOffset,current=()=>epoch===qhLibraryEpoch&&read===qhHistoryRead&&AuthSession.state==='authenticated';
  const listEl=$('#history-table'),statsEl=$('#history-stats'),pagination=$('#history-pagination');if(pagination)pagination.replaceChildren();
  qhReadNotice(listEl,'loading');if(statsEl)qhLocaleText(statsEl,'common.loading');
  const [list,stats]=await Promise.allSettled([MichiAPI.history({limit:_historyLimit,offset}),MichiAPI.historyStats()]);if(!current())return;
  if(list.status==='fulfilled'&&Array.isArray(list.value?.history)&&Number.isSafeInteger(list.value.total)&&list.value.total>=0)renderHistory(list.value);
  else qhReadNotice(listEl,'error',loadHistory);
  if(stats.status==='fulfilled'&&stats.value&&typeof stats.value==='object')renderHistoryStats(stats.value);else if(statsEl)qhLocaleText(statsEl,'common.error');
}
function renderHistoryStats(stats){
  const el=$('#history-stats');if(!el)return;el.replaceChildren();
  for(const [key,label] of [['total','total'],['unique_tracks','unique'],['today','today'],['this_week','week'],['this_month','month']]){const card=document.createElement('div');card.className='history-stat';const v=Number.isSafeInteger(stats?.[key])&&stats[key]>=0?stats[key]:'—';card.innerHTML='<div class="stat-value">'+v+'</div><div class="stat-label" data-i18n="qh.history.'+label+'">'+esc(t('qh.history.'+label))+'</div>';el.append(card);}
}
function renderHistory(list){
  const container=$('#history-table'),pag=$('#history-pagination');if(!container)return;
  if(pag)pag.replaceChildren();
  const entries=list.history;if(!entries.length)renderEmpty(container,fluentIcon('history'),t('empty.no_history'),'','empty.no_history');
  else{const table=document.createElement('table');table.className='qh-history-table';table.innerHTML='<thead><tr><th scope="col" data-i18n="qh.music.song">'+esc(t('qh.music.song'))+'</th><th scope="col" data-i18n="qh.history.played">'+esc(t('qh.history.played'))+'</th></tr></thead>';
    const body=document.createElement('tbody');for(const e of entries){const row=document.createElement('tr'),song=document.createElement('td'),date=document.createElement('td');song.innerHTML='<div class="qh-song-copy"><strong>'+esc(e?.title||'—')+'</strong><span>'+esc([e?.artist,e?.album].filter(Boolean).join(' · ')||'—')+'</span></div>';qhLocaleBind(date,'textContent',()=>e?.played_at&&!Number.isNaN(new Date(e.played_at).getTime())?fmtDate(e.played_at):'—');row.append(song,date);body.append(row);}table.append(body);container.replaceChildren(table);
  }
  if(!pag)return;const button=(key,offset)=>{const b=document.createElement('button');b.type='button';b.className='btn btn-ghost';qhLocaleText(b,key);b.addEventListener('click',()=>{if(b.isConnected)historyPage(offset);});pag.append(b);};
  if(_historyOffset>0)button('qh.history.prev',Math.max(0,_historyOffset-_historyLimit));
  const text=document.createElement('span');qhLocaleText(text,'qh.history.page',{n:Math.floor(_historyOffset/_historyLimit)+1,total:Math.max(1,Math.ceil(list.total/_historyLimit))});pag.append(text);
  if(_historyOffset+_historyLimit<list.total)button('qh.history.next',_historyOffset+_historyLimit);
}
function historyPage(offset){if(!Number.isSafeInteger(offset)||offset<0||!canPerformProtectedAction())return;_historyOffset=offset;return loadHistory();}

async function exportHistory() {
  if (!canPerformProtectedAction()) return;
  const epoch=qhLibraryEpoch;
  try {
    const data=await MichiAPI.exportHistory();if(!qhLinkCurrent(epoch))return;
    const blob = new Blob([JSON.stringify(data, null, 2)], { type: 'application/json' });
    const a = document.createElement('a');
    a.download = 'michi-history-' + new Date().toISOString().slice(0, 10) + '.json';
    const url = URL.createObjectURL(blob);
    try {
      a.href = url;
      document.body.appendChild(a);
      a.click();
    } finally {
      a.remove();
      URL.revokeObjectURL(url);
    }
    showToast(t('toast.saved'),false,'toast.saved');
  } catch (e) { if(qhLinkCurrent(epoch))showToast(t('common.error'),true,'common.error'); }
}

async function clearHistory(){
  if(!canPerformProtectedAction()||qhHistoryClearBusy)return;const epoch=qhLibraryEpoch;
  showModal(()=>t('qh.history.clear'),()=>t('qh.history.clear_help'),()=>t('common.delete'),async()=>{
    if(epoch!==qhLibraryEpoch||AuthSession.state!=='authenticated'||qhHistoryClearBusy)return;qhHistoryClearBusy=true;
    try{const raw=await MichiAPI.clearHistory();if(epoch!==qhLibraryEpoch||AuthSession.state!=='authenticated')return;if(raw?.status!=='cleared')throw Error('Unconfirmed history clear');_historyOffset=0;await loadHistory();if(epoch===qhLibraryEpoch)showToast(t('toast.deleted'),false,'toast.deleted');}
    catch(_){if(epoch===qhLibraryEpoch&&AuthSession.state==='authenticated')showToast(t('common.error'),true,'common.error');}finally{if(epoch===qhLibraryEpoch)qhHistoryClearBusy=false;}
  });
}

// Session reset boundary; called synchronously after generation invalidation where applicable.
function qhResetHistoryReads(){++qhHistoryRead;qhHistoryClearBusy=false;}
function qhResetSmartPresentation(){qhSmartBusy=false;const smartButton=$("#qh-smart-create");if(smartButton)smartButton.disabled=false;for(const id of ["#smart-name","#smart-param"]){const el=$(id);if(el)el.value="";}const smartResult=$("#qh-smart-result");if(smartResult)qhLocaleValue(smartResult,'');}
function qhResetHistoryPresentation(){for(const id of ['#history-table','#history-stats','#history-pagination']){const el=$(id);if(el)qhLocaleValue(el,'');}}

// Session reset boundary; called synchronously after generation invalidation where applicable.
function qhResetHistoryOffset(){
  _historyOffset=0;
}

function qhResetPlaylistSession(){++qhPlaylistsRead;qhPlaylistWrite=null;qhResetPlaylistEditor();}
