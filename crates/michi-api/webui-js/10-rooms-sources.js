
// ── Room Groups ──────────────────────────────────────────────────
let qhRoomRead=0,qhRoomPickerRead=0,qhRoomBusy=false;
const qhRoomMutations=new Set();
function qhRoomEligible(d){return typeof d?.receiver_id==='string'&&!!d.receiver_id.trim()&&!d.receiver_id.includes(',')&&d.paired===true&&d.revoked===false&&d.authenticated===true;}
async function qhRoomChoices(){const raw=await MichiAPI.receivers();if(!Array.isArray(raw?.receivers))throw Error('Unconfirmed receivers');const counts=new Map();for(const d of raw.receivers)if(typeof d?.receiver_id==='string')counts.set(d.receiver_id,(counts.get(d.receiver_id)||0)+1);return raw.receivers.filter(d=>qhRoomEligible(d)&&counts.get(d.receiver_id)===1);}
async function qhLoadRoomPicker(){
  if(!canPerformProtectedAction()||qhRoomBusy)return;const box=$('#qh-room-picker'),input=$('#rg-receivers');if(!box||!input)return;
  const epoch=qhLibraryEpoch,read=++qhRoomPickerRead,current=()=>qhLinkCurrent(epoch)&&read===qhRoomPickerRead;qhLinkMessage(box,'common.loading');
  try{const list=await qhRoomChoices();if(!current())return;box.replaceChildren();const selected=new Set(input.value.split(',').map(x=>x.trim()).filter(Boolean));
    if(!list.length){qhLinkMessage(box,'qh.room.none');return;}
    for(const d of list){const label=document.createElement('label');label.className='qh-room-option';const check=document.createElement('input');check.type='checkbox';check.checked=selected.has(d.receiver_id);const copy=document.createElement('span');qhLocaleBind(copy,'textContent',()=> (d.name||d.receiver_id)+' · '+t(d.presence==='verified_online'?'qh.room.present':'qh.room.unverified'));label.append(check,copy);check.addEventListener('change',()=>{if(!current()||!label.isConnected)return;const ids=new Set(input.value.split(',').map(x=>x.trim()).filter(Boolean));if(check.checked)ids.add(d.receiver_id);else ids.delete(d.receiver_id);input.value=[...ids].join(', ');});box.append(label);}
    const missing=[...selected].filter(id=>!list.some(d=>d.receiver_id===id));if(missing.length){const warning=document.createElement('p');qhLocaleText(warning,'qh.room.selection_changed');box.append(warning);}
  }catch(_){if(current())qhLinkMessage(box,'common.error');}
}
async function loadRoomGroups(){
  if(AuthSession.state!=='authenticated')return;const epoch=qhLibraryEpoch,read=++qhRoomRead,current=()=>qhLinkCurrent(epoch)&&read===qhRoomRead;const box=$('#room-groups-list');if(!box)return;qhLinkMessage(box,'common.loading');
  try{const raw=await MichiAPI.roomGroups();if(!current())return;if(!Array.isArray(raw?.groups)||raw.groups.some(g=>!qhValidTrackId(g?.id)||!Array.isArray(g.receiver_ids)))throw Error('Unconfirmed groups');box.replaceChildren();
    if(!raw.groups.length){renderEmpty(box,fluentIcon('devices'),t('empty.no_groups'),'','empty.no_groups');return;}
    for(const g of raw.groups){const row=document.createElement('div');row.className='chain-item qh-link-device';const info=document.createElement('div');info.className='info';const name=document.createElement('strong');name.textContent=g.name||'—';const state=document.createElement('p');state.className='meta';qhLocaleBind(state,'textContent',()=>t(g.active===true?'qh.room.some_active':g.active===false?'qh.room.inactive':'qh.link.device.unknown')+' · '+g.receiver_ids.length);info.append(name,state);row.append(info);
      for(const [icon,label,fn] of [[g.active===true?'stop':'play',g.active===true?'qh.room.stop':'qh.room.start',()=>g.active===true?deactivateRoomGroup(g.id):activateRoomGroup(g.id)],[ 'delete','common.delete',()=>deleteRoomGroup(g.id,g.name)]]){const btn=document.createElement('button');btn.type='button';btn.className='btn btn-ghost';btn.innerHTML=fluentIcon(icon);qhLocaleLabel(btn,label);btn.disabled=g.active!==true&&g.active!==false&&icon!=='delete';if(icon==='delete')btn.dataset.qhAction='rooms.delete';else if(g.active===true)btn.dataset.qhAction='rooms.deactivate';else if(g.active===false)btn.dataset.qhAction='rooms.activate';btn.addEventListener('click',()=>{if(current()&&row.isConnected)fn();});row.append(btn);}box.append(row);}
  }catch(_){if(current()){box.replaceChildren(qhLocaleNode('p','','common.error'));const btn=document.createElement('button');btn.type='button';btn.className='btn btn-ghost';btn.dataset.i18n='common.retry';btn.textContent=t('common.retry');btn.addEventListener('click',loadRoomGroups);box.append(btn);}}
}
async function createRoomGroup(){
  if(!canPerformProtectedAction()||qhRoomBusy)return;const name=$('#rg-name')?.value.trim(),mode=$('#rg-mode')?.value,input=$('#rg-receivers');const ids=(input?.value||'').split(',').map(x=>x.trim()).filter(Boolean);const result=$('#qh-room-result'),button=$('#qh-room-create');
  if(!name||!['relax','party','custom'].includes(mode)||!ids.length||new Set(ids).size!==ids.length){qhLinkMessage(result,'qh.room.invalid');return;}
  const epoch=qhLibraryEpoch;qhRoomBusy=true;if(button)button.disabled=true;qhLinkMessage(result,'common.loading');
  try{const list=await qhRoomChoices();if(!qhLinkCurrent(epoch))return;if(ids.some(id=>!list.some(d=>d.receiver_id===id))||$('#rg-name')?.value.trim()!==name||$('#rg-mode')?.value!==mode||(input?.value||'').split(',').map(x=>x.trim()).filter(Boolean).join(',')!==ids.join(',')){qhLinkMessage(result,'qh.room.selection_changed');return;}
    const resp=await MichiAPI.createRoomGroup({name,mode,receiver_ids:ids});if(!qhLinkCurrent(epoch))return;const group=resp?.group;
    if(!qhValidTrackId(group?.id)||group.name!==name||!Array.isArray(group.receiver_ids)||group.receiver_ids.length!==ids.length||!ids.every(id=>group.receiver_ids.includes(id)))throw Error('Unconfirmed group');
    qhLinkMessage(result,'qh.room.created');if($('#rg-name')?.value.trim()===name)$('#rg-name').value='';if(input?.value.split(',').map(x=>x.trim()).filter(Boolean).join(',')===ids.join(','))input.value='';await loadRoomGroups();
  }catch(_){if(qhLinkCurrent(epoch))qhLinkMessage(result,'qh.room.unconfirmed');}
  finally{if(qhLinkCurrent(epoch)){qhRoomBusy=false;if(button)button.disabled=false;qhLoadRoomPicker();}}
}
async function qhRoomAction(id,action){
  if(!canPerformProtectedAction()||!qhValidTrackId(id)||qhRoomMutations.has(id))return;const epoch=qhLibraryEpoch;qhRoomMutations.add(id);
  const result=$('#qh-room-result');qhLinkMessage(result,'common.loading');
  try{const reply=await MichiAPI[action](id);if(!qhLinkCurrent(epoch))return;
    if(action==='deleteRoomGroup')qhLinkMessage(result,reply?.status==='deleted'?'toast.deleted':'qh.room.unconfirmed');
    else if(action==='activateRoomGroup')qhLinkMessage(result,reply?.status==='active'||reply?.status==='already_active'?'qh.room.some_active':reply?.status==='partial'?'qh.room.partial':'qh.room.unconfirmed');
    else qhLinkMessage(result,reply?.status==='deactivated'?'qh.room.stop_reported':reply?.status==='partial'?'qh.room.partial':'qh.room.unconfirmed');
    await loadRoomGroups();
  }catch(_){if(qhLinkCurrent(epoch))qhLinkMessage(result,'qh.room.unconfirmed');}
  finally{if(qhLinkCurrent(epoch))qhRoomMutations.delete(id);}
}
async function activateRoomGroup(id){if(!canPerformProtectedAction())return;return qhRoomAction(id,'activateRoomGroup');}
async function deactivateRoomGroup(id){if(!canPerformProtectedAction())return;return qhRoomAction(id,'deactivateRoomGroup');}
async function deleteRoomGroup(id,name){if(!canPerformProtectedAction()||!qhValidTrackId(id))return;const epoch=qhLibraryEpoch;showModal(()=>t('common.delete'),()=>t('qh.room.delete.help')+' '+(name||''),()=>t('common.delete'),()=>{if(qhLinkCurrent(epoch))qhRoomAction(id,'deleteRoomGroup');});}

// ── Broadcast & Sources ──────────────────────────────────────────
let qhSourceRead=0,qhEpisodeRead=0,qhSourceAddBusy=false;const qhSourceDeletes=new Set();
async function loadSources(){
  if(AuthSession.state!=='authenticated')return;const epoch=qhLibraryEpoch,read=++qhSourceRead,current=()=>epoch===qhLibraryEpoch&&read===qhSourceRead&&AuthSession.state==='authenticated';
  const container=$('#sources-list'),count=$('#sources-count');if(count)count.textContent='—';qhReadNotice(container,'loading');
  try{const raw=await MichiAPI.sources();if(!current())return;if(!Array.isArray(raw?.sources)||raw.sources.some(x=>!qhValidTrackId(x?.id)))throw Error('Unconfirmed sources');
    const sources=raw.sources;if(count)count.textContent=String(sources.length);if(!container)return;
    if(!sources.length){renderEmpty(container,fluentIcon('cast'),t('empty.no_sources'),'','empty.no_sources');const add=document.createElement('button');add.type='button';add.className='btn btn-ghost';add.dataset.i18n='common.add';add.textContent=t('common.add');add.addEventListener('click',()=>$('#source-url-input')?.focus());container.append(add);return;}
    container.replaceChildren();for(const source of sources){
      const card=document.createElement('div');card.className='chain-item qh-source-card';const kind={radio:'cast',podcast:'mic',directfile:'streaming'}[source.stream_type]||'question';
      const title=document.createElement('div');title.className='qh-source-title';title.innerHTML=fluentIcon(kind)+'<span class="qh-song-copy"><strong>'+esc(source.name||source.url||'—')+'</strong><span></span></span>';const typeLine=title.querySelector('.qh-song-copy > span');qhLocaleBind(typeLine,'textContent',()=>[source.stream_type==='radio'?t('qh.source.radio_artist'):source.stream_type==='podcast'?t('qh.source.podcast_artist'):source.stream_type==='directfile'?t('qh.music.song'):'—',source.codec,source.genre].filter(Boolean).join(' · '));card.append(title);
      const action=document.createElement('button');action.type='button';action.className='btn btn-ghost';qhLocaleText(action,source.stream_type==='podcast'?'qh.source.episodes':'qh.source.browser');action.disabled=source.enabled!==true;if(source.stream_type!=='podcast')action.dataset.qhAction='broadcast.play_source';action.addEventListener('click',()=>{if(current()&&card.isConnected){if(source.stream_type==='podcast')showEpisodes(source.id,source.name||source.url);else playSource(source.id);}});card.append(action);
      const del=document.createElement('button');del.type='button';del.dataset.qhAction='broadcast.source_delete';del.className='btn btn-ghost';del.innerHTML=fluentIcon('delete');qhLocaleLabel(del,'common.delete',' '+(source.name||''));del.addEventListener('click',()=>{if(current()&&card.isConnected)deleteSource(source.id,source.name||source.url);});card.append(del);container.append(card);
    }
  }catch(_){if(current())qhReadNotice(container,'error',loadSources);}
}
async function addSource(){
  if(!canPerformProtectedAction()||qhSourceAddBusy)return;const input=$('#source-url-input'),url=input?.value.trim();if(!url){showToast(t('error.please_enter_url'),true,'error.please_enter_url');return;}
  const epoch=qhLibraryEpoch,current=()=>epoch===qhLibraryEpoch&&AuthSession.state==='authenticated',el=$('#source-add-result'),button=$('#qh-add-source');qhSourceAddBusy=true;if(button)button.disabled=true;if(el){el.dataset.state='loading';qhLocaleText(el,'common.loading');}
  try{const raw=await MichiAPI.addSource(url);if(!current())return;if(!qhValidTrackId(raw?.source?.id))throw Error('Unconfirmed source');
    if(input.value.trim()===url)input.value='';const partial=raw.feed_status==='fetch_failed'||(Number.isFinite(raw.episodes_failed)&&raw.episodes_failed>0);
    if(el){el.dataset.state=partial?'warning':'ready';qhLocaleText(el,partial?'qh.source.partial':'toast.created');}
    await loadSources();
  }catch(_){if(current()&&el){el.dataset.state='error';qhLocaleText(el,'common.error');}}
  finally{if(current()){qhSourceAddBusy=false;if(button)button.disabled=false;}}
}
async function deleteSource(id,name){
  if(!canPerformProtectedAction()||!qhValidTrackId(id)||qhSourceDeletes.has(id))return;const epoch=qhLibraryEpoch;
  showModal(()=>t('common.delete'),()=>t('qh.source.delete_help',{name:name||id}),()=>t('common.delete'),async()=>{
    if(epoch!==qhLibraryEpoch||AuthSession.state!=='authenticated'||qhSourceDeletes.has(id))return;qhSourceDeletes.add(id);
    try{const raw=await MichiAPI.deleteSource(id);if(epoch!==qhLibraryEpoch||AuthSession.state!=='authenticated')return;if(raw?.status!=='deleted')throw Error('Unconfirmed deletion');qhCloseEpisodes();loadSources();showToast(t('toast.deleted'),false,'toast.deleted');}
    catch(_){if(epoch===qhLibraryEpoch&&AuthSession.state==='authenticated')showToast(t('common.error'),true,'common.error');}finally{if(epoch===qhLibraryEpoch)qhSourceDeletes.delete(id);}
  });
}
function qhCloseEpisodes(){++qhEpisodeRead;$('#episode-view')?.classList.add('hidden');const list=$('#episodes-list'),name=$('#episode-source-name');if(list)list.replaceChildren();if(name)name.textContent='';}

async function updateEpisode(id, position_ms, played) {
  if (!canPerformProtectedAction()) return;
  const epoch=qhLibraryEpoch;
  try {
    const result=await MichiAPI.updateEpisode(id, position_ms, played);
    if(qhLinkCurrent(epoch))return result;
  } catch (e) {
    if(qhLinkCurrent(epoch))showToast(t('common.error'),true,'common.error');
  }
}
window.updateEpisode = updateEpisode;
let qhBroadcastPlayRead=0;
function qhInvalidateBroadcastPlayback(){++qhBroadcastPlayRead;}
function playSource(id){
  if(!canPerformProtectedAction()||!qhValidTrackId(id))return;qhStartBrowserSource();const epoch=qhLibraryEpoch,read=++qhBroadcastPlayRead,audio=getAudio();audio.src='/api/v1/stream/proxy/'+id;const src=audio.src;
  return audio.play().then(()=>{if(epoch!==qhLibraryEpoch||read!==qhBroadcastPlayRead||AuthSession.state!=='authenticated'||audio.src!==src)return;
    qhSetBroadcastTrack('radio',id);updateNowPlaying(State.currentTrack);updateMiniPlayer(State.currentTrack);updatePlaybackControlsUI();updatePlayButtons();
  }).catch(err=>{if(epoch===qhLibraryEpoch&&read===qhBroadcastPlayRead&&AuthSession.state==='authenticated')showToast(t('common.error'),true,'common.error');});
}
async function showEpisodes(sourceId,sourceName){
  if(!canPerformProtectedAction()||!qhValidTrackId(sourceId))return;const epoch=qhLibraryEpoch,read=++qhEpisodeRead,current=()=>epoch===qhLibraryEpoch&&read===qhEpisodeRead&&AuthSession.state==='authenticated';
  const view=$('#episode-view'),name=$('#episode-source-name'),container=$('#episodes-list');view?.classList.remove('hidden');if(name)qhLocaleValue(name,sourceName||qhLocaleKey('qh.source.episodes'));qhReadNotice(container,'loading');
  try{const raw=await MichiAPI.sourceEpisodes(sourceId);if(!current())return;if(!Array.isArray(raw?.episodes)||raw.episodes.some(x=>!qhValidTrackId(x?.id)))throw Error('Unconfirmed episodes');if(!container)return;
    if(!raw.episodes.length){renderEmpty(container,fluentIcon('mic'),t('empty.no_episodes'),'','empty.no_episodes');return;}
    container.replaceChildren();for(const ep of raw.episodes){const card=document.createElement('div');card.className='chain-item qh-source-card';const title=document.createElement('div');title.className='qh-source-title';title.innerHTML=fluentIcon('mic')+'<span class="qh-song-copy"><strong>'+esc(ep.title||'—')+'</strong><span>'+esc(Number.isFinite(ep.duration_secs)?fmtDur(ep.duration_secs*1000):'—')+'</span></span>';card.append(title);
      const button=document.createElement('button');button.type='button';button.className='btn btn-ghost';qhLocaleText(button,'qh.source.browser');button.dataset.qhAction='broadcast.play_episode';button.addEventListener('click',()=>{if(current()&&button.isConnected)playEpisode(ep.id,Number.isFinite(ep.position_ms)&&ep.position_ms>=0?ep.position_ms:0).catch(()=>{console.warn("Michi: podcast playback rejected");});});card.append(button);container.append(card);}
  }catch(_){if(current())qhReadNotice(container,'error',()=>showEpisodes(sourceId,sourceName));}
}

var _episodeProgressTimeout = null;
function playEpisode(episodeId,resumePositionMs){
  if(!canPerformProtectedAction()||!qhValidTrackId(episodeId))return Promise.resolve();
  qhStartBrowserSource();const epoch=qhLibraryEpoch,read=++qhBroadcastPlayRead,audio=getAudio();audio.src='/api/v1/stream/proxy/episode/'+episodeId;const src=audio.src;
  return audio.play().then(function(){
    if(epoch!==qhLibraryEpoch||read!==qhBroadcastPlayRead||AuthSession.state!=='authenticated'||audio.src!==src)return;
    qhSetBroadcastTrack('podcast',episodeId);
    if (resumePositionMs && resumePositionMs > 0) {
      audio.currentTime = resumePositionMs / 1000;
    }
    updateNowPlaying(State.currentTrack);
    updateMiniPlayer(State.currentTrack);
    updatePlaybackControlsUI();updatePlayButtons();
  }).catch(function(err){
    if(epoch===qhLibraryEpoch&&read===qhBroadcastPlayRead&&AuthSession.state==='authenticated')showToast(t('common.error'),true,'common.error');
    throw err;
  });
}

// Session reset boundary; called synchronously after generation invalidation where applicable.
function qhResetRoomReads(){
  ++qhRoomRead;++qhRoomPickerRead;qhRoomBusy=false;qhRoomMutations.clear();
}

// Session reset boundary; called synchronously after generation invalidation where applicable.
function qhResetRoomPresentation(){
  for(const id of ['#qh-room-picker','#qh-room-result','#room-groups-list']){const el=$(id);if(el)qhLocaleValue(el,'');}
  for(const id of ['#rg-name','#rg-receivers']){const el=$(id);if(el)el.value='';}const roomButton=$('#qh-room-create');if(roomButton)roomButton.disabled=false;
}

function qhResetSourceReads(){++qhSourceRead;qhInvalidateBroadcastPlayback();qhSourceAddBusy=false;}
function qhResetSourceEpisodes(){qhSourceDeletes.clear();qhCloseEpisodes();}
function qhResetSourcePresentation(){for(const id of ['#sources-list','#sources-count','#source-add-result']){const el=$(id);if(el)qhLocaleValue(el,'');}const sourceInput=$('#source-url-input');if(sourceInput)sourceInput.value='';const sourceAdd=$('#qh-add-source');if(sourceAdd)sourceAdd.disabled=false;}
