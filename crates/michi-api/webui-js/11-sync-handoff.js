// ── Sync & Handoff Handlers ─────────────────────────────────────
let qhUploadOp=null;
const qhUploadResume=new Map();
// The status route returns the same typed progress for every chunk and poll.
function qhUploadProgress(reply,fileId,total){const p=reply?.progress;if(!p||p.file_id!==fileId||p.total_chunks!==total||!Number.isSafeInteger(p.uploaded_chunks)||p.uploaded_chunks<0||p.uploaded_chunks>total||!['uploading','finalizing','completed','failed','cancelled'].includes(p.status)||reply.status!==p.status||typeof p.completed!=='boolean'||p.completed!==(p.status==='completed')||(['finalizing','completed'].includes(p.status)&&p.uploaded_chunks!==total))throw Error('Invalid upload progress');return p;}
function qhUploadControls(){const busy=!!qhUploadOp;for(const id of ['#settings-file-input','#qh-upload-submit']){const el=$(id);if(el)el.disabled=busy||AuthSession.state!=='authenticated';}}
function qhResetUpload(){qhUploadOp=null;qhUploadResume.clear();const input=$('#settings-file-input'),wrap=$('#upload-progress-wrap'),fill=$('#upload-progress-fill'),text=$('#upload-progress-text');if(input)input.value='';if(wrap)wrap.classList.add('hidden');if(fill)fill.style.width='0%';if(text){qhLocaleBindings.get(text)?.delete('textContent');text.textContent='';}qhUploadControls();}
async function uploadFile(){
  if(!canPerformProtectedAction()||qhUploadOp)return false;
  const input=$('#settings-file-input'),file=input?.files?.[0],wrap=$('#upload-progress-wrap'),fill=$('#upload-progress-fill'),text=$('#upload-progress-text');
  if(!file||file.size<=0){showToast(t('error.please_select_file'),true,'error.please_select_file');return false;}
  const operation={},epoch=qhLibraryEpoch;qhUploadOp=operation;qhUploadControls();
  const current=()=>qhLinkCurrent(epoch)&&qhUploadOp===operation;
  const requireCurrent=()=>{if(!current())throw Error('Obsolete upload');};
  const progress=(key,vars)=>{requireCurrent();qhLocaleText(text,key,vars);};
  wrap?.classList.remove('hidden');if(fill)fill.style.width='0%';
  let hash=null;
  try{
    progress('qh.legacy.checksum',{name:file.name});
    hash=await computeFileSha256Streaming(file,(cur,tot)=>{requireCurrent();qhLocaleBind(text,'textContent',()=>t('qh.legacy.checksum',{name:file.name})+' ('+Math.round(cur/tot*100)+'%)');});requireCurrent();
    const chunkSize=1024*1024,totalChunks=Math.ceil(file.size/chunkSize);
    let fileId=qhUploadResume.get(hash),startChunk=0,done=false;
    if(fileId){
      const status=await MichiAPI.syncUploadStatus(fileId);requireCurrent();const state=status?.status||status?.progress?.status;
      if(state==='not_found'){qhUploadResume.delete(hash);fileId=null;}
      else{const observed=qhUploadProgress(status,fileId,totalChunks);if(observed.status==='completed')done=true;else if(observed.status==='finalizing')startChunk=totalChunks;else if(observed.status==='uploading')startChunk=observed.uploaded_chunks;else{qhUploadResume.delete(hash);fileId=null;}}
    }
    if(!fileId){
      progress('common.loading');const reply=await MichiAPI.syncUploadInit({filename:file.name,original_path:file.name,file_size:file.size,expected_hash:hash,uploaded_by:'web-ui'});requireCurrent();
      if(reply?.status==='exists'&&qhValidTrackId(reply.file_id))done=true;
      else{if(reply?.status!=='initialized'||!qhValidTrackId(reply.file_id))throw Error('Invalid upload ID');fileId=reply.file_id;qhUploadResume.set(hash,fileId);}
    }
    if(!done){
      for(let n=startChunk;n<totalChunks;n++){
        requireCurrent();const bytes=new Uint8Array(await file.slice(n*chunkSize,Math.min(file.size,(n+1)*chunkSize)).arrayBuffer());requireCurrent();
        const receipt=await MichiAPI.syncUploadChunk(fileId,{file_id:fileId,chunk_index:n,total_chunks:totalChunks,data:Array.from(bytes),chunk_hash:computeBytesSha256(bytes)});requireCurrent();
        const observed=qhUploadProgress(receipt,fileId,totalChunks);if(observed.uploaded_chunks!==n+1||!['uploading','finalizing','completed'].includes(observed.status))throw Error('Unconfirmed chunk');
        const pct=Math.round((n+1)/totalChunks*100);if(fill)fill.style.width=pct+'%';progress('qh.legacy.upload_chunk',{n:n+1,total:totalChunks,pct});
      }
      progress('qh.legacy.finalizing');
      for(let n=0;n<30;n++){
        requireCurrent();const status=await MichiAPI.syncUploadStatus(fileId);requireCurrent();const state=qhUploadProgress(status,fileId,totalChunks).status;
        if(state==='completed'){done=true;break;}
        if(state==='failed'||state==='cancelled'){qhUploadResume.delete(hash);throw Error('Upload failed');}
        if(state!=='uploading'&&state!=='finalizing')throw Error('Unconfirmed upload status');
        if(n<29)await new Promise(resolve=>setTimeout(resolve,500));
      }
      if(!done)throw Error('Unconfirmed upload completion');
    }
    requireCurrent();if(fill)fill.style.width='100%';progress(fileId?'qh.legacy.upload_verified':'qh.legacy.file_present',{name:file.name});showToast(t(fileId?'qh.legacy.upload_verified':'qh.legacy.file_present',{name:file.name}),false,fileId?'qh.legacy.upload_verified':'qh.legacy.file_present',{name:file.name});input.value='';qhUploadResume.delete(hash);if(typeof window.loadTransferCenter==='function')window.loadTransferCenter();return true;
  }catch(_){if(current()){progress('qh.legacy.upload_error');showToast(t('qh.legacy.upload_error'),true,'qh.legacy.upload_error');}return false;}
  finally{if(qhUploadOp===operation){qhUploadOp=null;qhUploadControls();}}
}

function qhFocusTransferUpload(){
  const panel=$('#qh-transfer-upload-panel')||$('#qh-transfer-center-panel');
  if(panel&&typeof panel.scrollIntoView==='function')panel.scrollIntoView({block:'nearest'});
  const input=$('#settings-file-input');if(input&&!input.disabled)input.focus();
}

let qhLocalPlaylistGeneration=0, qhLocalPlaylistBusy=false;
let qhPickerRead=0;const qhSelectedTracks=new Map();
function qhPickerRender(tracks){
  const box=$('#qh-playlist-picker');if(!box)return;box.replaceChildren();
  const status=$('#qh-picker-count');if(status)status.textContent=String(qhSelectedTracks.size);
  if(!tracks.length){renderEmpty(box,fluentIcon('streaming'),t('qh.music.no_results'),'','qh.music.no_results');return;}
  for(const track of tracks.slice(0,100)){
    if(!qhValidTrackId(track.id))continue;const row=document.createElement('label');row.className='qh-picker-row';
    const check=document.createElement('input');check.type='checkbox';check.checked=qhSelectedTracks.has(track.id);
    const copy=document.createElement('span');copy.textContent=[track.title,track.artist,track.album].filter(Boolean).join(' · ')||track.id;
    check.addEventListener('change',()=>{if(AuthSession.state!=='authenticated'||qhLocalPlaylistBusy||!check.isConnected){check.checked=qhSelectedTracks.has(track.id);return;}const target=$('#sync-playlist-tracks');if(!target)return;
      // Preserve ordered selection & duplicate track IDs entered in the advanced field.
      const ids=target.value.split(/\r?\n/).map(v=>v.trim()).filter(Boolean);
      if(check.checked){ids.push(track.id);qhSelectedTracks.set(track.id,track);}
      else{const idx=ids.indexOf(track.id);if(idx>=0)ids.splice(idx,1);if(!ids.includes(track.id))qhSelectedTracks.delete(track.id);}
      target.value=ids.join('\n');if(status)status.textContent=String(ids.length);
    });row.append(check,copy);box.append(row);
  }
}
async function qhLoadPlaylistPicker(){
  if(!canPerformProtectedAction()||qhLocalPlaylistBusy)return;
  const query=$('#qh-picker-query')?.value.trim()||'',epoch=qhLibraryEpoch,read=++qhPickerRead,box=$('#qh-playlist-picker');
  if(!box)return;renderEmpty(box,fluentIcon('clock'),t('common.loading'),'','common.loading');
  const current=()=>epoch===qhLibraryEpoch&&read===qhPickerRead&&AuthSession.state==='authenticated';
  try{const raw=await(query?MichiAPI.search(query):MichiAPI.tracks({limit:100}));if(!current())return;if(!qhTracksValid(raw))throw Error('Unconfirmed tracks');
    qhSelectedTracks.clear();const ids=new Set(($('#sync-playlist-tracks')?.value||'').split(/\r?\n/).map(v=>v.trim()).filter(Boolean));for(const id of ids)qhSelectedTracks.set(id,null);
    qhPickerRender(raw.tracks);
  }catch(_){if(current())renderEmpty(box,fluentIcon('warning'),t('common.error'),'','common.error');}
}
function qhResetPicker(){++qhPickerRead;qhSelectedTracks.clear();for(const id of ['#qh-playlist-picker','#qh-picker-count']){const el=$(id);if(el)el.textContent='';}const input=$('#qh-picker-query');if(input)input.value='';const count=$('#qh-picker-count');if(count)count.textContent=String(new Set(($('#sync-playlist-tracks')?.value||'').split(/\r?\n/).map(v=>v.trim()).filter(Boolean)).size);}

function resetLocalPlaylistCreation() {
  ++qhLocalPlaylistGeneration; qhLocalPlaylistBusy=false;
  const button=$('#qh-local-playlist-create')||$('#qh-playlist-create-submit'); if(button) button.disabled=false;
  const result=$('#sync-playlist-result')||$('#qh-playlist-editor-result'); if(result) result.textContent='';
  const name=$('#sync-playlist-name')||$('#qh-playlist-name'); if(name) name.value='';
  const tracks=$('#sync-playlist-tracks'); if(tracks) tracks.value=''; qhResetPicker();
}
async function syncPlaylist() {
  if (!canPerformProtectedAction() || qhLocalPlaylistBusy) return;
  var nameInput = $('#sync-playlist-name') || $('#qh-playlist-name');
  var tracksInput = $('#sync-playlist-tracks');
  var resEl = $('#sync-playlist-result') || $('#qh-playlist-editor-result');

  var name = nameInput ? nameInput.value.trim() : '';
  var tracksText = tracksInput ? tracksInput.value.trim() : '';

  if (!name) {
    showToast(t('error.please_enter_name'),true,'error.please_enter_name');
    return;
  }

  var trackIds = tracksText
    ? tracksText.split('\n').map(function(s) { return s.trim(); }).filter(function(s) { return s.length > 0; })
    : [];

  const isUuid=typeof qhValidTrackId==='function'?qhValidTrackId:(id=>typeof id==='string' && /^[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}$/i.test(id));
  if(trackIds.some(id=>!isUuid(id))){showToast(t('qh.legacy.valid_uuid'),true,'qh.legacy.valid_uuid');return;}
  const generation=++qhLocalPlaylistGeneration; qhLocalPlaylistBusy=true;
  const button=$('#qh-local-playlist-create'); if(button) button.disabled=true;
  const current=()=>generation===qhLocalPlaylistGeneration && AuthSession.state==='authenticated';
  if (resEl) qhLocaleText(resEl,'common.loading');

  try {
    var created = typeof qhCreatePlaylistRecord==='function'
      ? await qhCreatePlaylistRecord(name, 'Created from track IDs')
      : (function(r){ return { response: r, playlist: r?.playlist || null, id: r?.id || r?.playlist?.id || null }; })(await MichiAPI.createPlaylist(name, 'Created from track IDs'));
    if (!current()) return;
    var plId = created.id;
    if (!isUuid(plId)) throw new Error('Playlist creation could not be confirmed; check the playlist collection before retrying.');
    var added = 0;
    var failures = [];

    for (var i = 0; i < trackIds.length; i++) {
      try {
        if (!current()) return;
        const reply=await MichiAPI.addPlaylistTrack(plId, trackIds[i]);
        if (!current()) return;
        if(reply?.status!=='ok'||!reply.playlist_track)throw Error('Unconfirmed track');
        added++;
      } catch (err) {
        if (!current()) return;
        failures.push({ track_id: trackIds[i] });
      }
    }

    if (failures.length === 0) {
      qhResultMarkup(resEl,'check','green','qh.legacy.playlist_created',{name,n:added});
      showToast(t('qh.legacy.playlist_created',{name,n:added}),false,'qh.legacy.playlist_created',{name,n:added});
    } else {
      const key=added>0?'qh.legacy.playlist_partial':'qh.legacy.playlist_none';
      qhResultMarkup(resEl,added>0?'warning':'error',added>0?'amber':'error',key,undefined,{counts:{added,failed:failures.length},ids:failures.map(f=>f.track_id)});
      showToast(t(key),true,key);
    }

    // Creation is confirmed even if tracks were rejected. Clear the original name to avoid creating a duplicate on retry.
    if (nameInput && nameInput.value.trim()===name) nameInput.value = '';
    if (tracksInput && failures.length === 0 && tracksInput.value.trim()===tracksText){tracksInput.value='';qhResetPicker();}
    loadPlaylists();
  } catch (e) {
    if (!current()) return;
    if (resEl) qhLocaleText(resEl,'qh.music.playlist_uncertain');
    showToast(t('qh.music.playlist_uncertain'),true,'qh.music.playlist_uncertain');
  } finally {
    if (current()) { qhLocalPlaylistBusy=false; if(button) button.disabled=false; }
  }
}

let qhHandoffBusy=false,qhHandoffSnapshot=null;
function qhReadBrowserHandoff(){
  const track=BrowserPlayback.currentTrack,audio=getAudio();
  if(ServerPlayback.outputTarget!=='browser'||!qhValidTrackId(track?.id)||State.currentTrack?.id!==track.id||!audio||!Number.isFinite(audio.currentTime)||audio.currentTime<0||audio.readyState<1||audio.ended)return null;
  try{if(new URL(audio.currentSrc||audio.src,window.location.href).href!==new URL(MichiAPI.streamUrl(track.id),window.location.href).href)return null;}catch(_){return null;}
  return {id:track.id,title:track.title||'—',position:Math.round(audio.currentTime*1000),playing:!audio.paused,src:audio.currentSrc||audio.src};
}
function qhFillHandoff(){
  if(!canPerformProtectedAction()||qhHandoffBusy)return;
  const snapshot=qhReadBrowserHandoff(),result=$('#qh-handoff-selection');qhHandoffSnapshot=snapshot;
  if(!snapshot){qhLinkMessage(result,'qh.handoff.none');return;}
  $('#handoff-track-id').value=snapshot.id;$('#handoff-position').value=String(snapshot.position);$('#handoff-playing').checked=snapshot.playing;
  if(result)qhLocaleValue(result,snapshot.title+' · '+fmtDur(snapshot.position));
}
function qhConfirmHandoff(){
  if(!canPerformProtectedAction()||qhHandoffBusy||qhOutputBusy)return;
  const selected=qhHandoffSnapshot,now=qhReadBrowserHandoff(),result=$('#qh-handoff-selection');
  if(!selected||!now||selected.id!==now.id||selected.src!==now.src||selected.playing!==now.playing){qhLinkMessage(result,'qh.handoff.changed');return;}
  if(now.playing&&!qhHandoffOutput){qhLinkMessage(result,'qh.output.required');return;}
  const epoch=qhLibraryEpoch,output=qhHandoffOutput;showModal(()=>t('qh.handoff.title'),()=>t('qh.handoff.help')+' '+selected.title,()=>t('qh.handoff.send'),()=>{
    if(qhLinkCurrent(epoch))return transferHandoff({selected,output});
  });
}
function qhHandoffSourceMatches(expected,actual){return !!expected&&!!actual&&expected.id===actual.id&&expected.src===actual.src&&expected.playing===actual.playing;}
async function transferHandoff(browserIntent=null) {
  if(!canPerformProtectedAction()||qhHandoffBusy||qhOutputBusy)return;
  const trackInput=$('#handoff-track-id'),posInput=$('#handoff-position'),playingInput=$('#handoff-playing'),resEl=$('#handoff-result'),curStateEl=$('#handoff-current-state');
  let trackId=trackInput?.value.trim()||'',posText=posInput?.value.trim()||'',posMs=/^\d+$/.test(posText)?Number(posText):NaN,playing=playingInput?.checked===true;
  if(browserIntent){const source=qhReadBrowserHandoff();if(!qhHandoffSourceMatches(browserIntent.selected,source)){qhLinkMessage($('#qh-handoff-selection'),'qh.handoff.changed');return;}trackId=source.id;posMs=source.position;playing=source.playing;}
  if(!Number.isSafeInteger(posMs)||posMs<0){showToast(t('qh.legacy.position'),true,'qh.legacy.position');return;}
  if(!qhValidTrackId(trackId)){showToast(t('error.please_enter_track_id'),true,'error.please_enter_track_id');return;}
  const epoch=qhLibraryEpoch,operation={},current=()=>qhLinkCurrent(epoch)&&qhHandoffBusy===operation;qhHandoffBusy=operation;
  const buttons=[$('#qh-handoff-send'),$('#qh-handoff-manual')].filter(Boolean);buttons.forEach(b=>b.disabled=true);
  if(resEl)qhLocaleText(resEl,'common.loading');if(curStateEl)qhLocaleValue(curStateEl,'');
  try{
    let output=null;
    if(playing){
      const expected=browserIntent?browserIntent.output:qhHandoffOutput;
      const raw=await MichiAPI.getPlaybackOutput();if(!current())return;output=qhOutputValue(raw);
      if(!output||(browserIntent&&(!expected||!qhOutputMatches(output,expected.kind,expected.id)))||(expected&&!qhOutputMatches(output,expected.kind,expected.id))){if(browserIntent)qhLinkMessage($('#qh-handoff-selection'),'qh.output.required');throw Error('Output unconfirmed');}
    }
    if(browserIntent){const latest=qhReadBrowserHandoff();if(!qhHandoffSourceMatches(browserIntent.selected,latest)){qhLinkMessage($('#qh-handoff-selection'),'qh.handoff.changed');if(resEl)qhLocaleText(resEl,'qh.room.unconfirmed');return;}posMs=latest.position;if(!Number.isSafeInteger(posMs)||posMs<0)throw Error('Invalid position');trackInput.value=trackId;posInput.value=String(posMs);playingInput.checked=playing;}
    if(!current())return;const startTime=Date.now();
    const receipt=await MichiAPI.handoff({track_id:trackId,position_ms:posMs,playing});if(!current())return;
    if(receipt?.status!=='handoff_accepted'||receipt.track_id!==trackId||typeof receipt.playing!=='boolean'||!Number.isSafeInteger(receipt.position_ms)||receipt.position_ms<0)throw Error('Unconfirmed handoff');
    let readback=null,trackConverged=false,stateConverged=false,fullConverged=false,observedPos=null;
    for(let attempt=0;attempt<5;attempt++){
      if(!current())return;readback=await MichiAPI.playbackState();if(!current())return;
      const ids=[readback?.track_id,readback?.current_track?.id,readback?.track?.id].filter(v=>v!=null);
      const curPlaying=readback?.playing;
      const coherent=typeof curPlaying==='boolean'&&(readback.is_playing===undefined||readback.is_playing===curPlaying)&&(readback.state===undefined||(curPlaying?readback.state==='playing':readback.state==='paused'));
      trackConverged=ids.length>0&&ids.every(id=>id===trackId);stateConverged=trackConverged&&coherent&&curPlaying===playing;
      observedPos=Number.isSafeInteger(readback?.position_ms)&&readback.position_ms>=0?readback.position_ms:null;
      const expected=playing?posMs+(Date.now()-startTime):posMs;
      if(stateConverged&&observedPos!==null&&Math.abs(observedPos-expected)<=(playing?2500:1000)){
        if(output){const after=qhOutputValue(await MichiAPI.getPlaybackOutput());if(!current())return;if(!qhOutputMatches(after,output.kind,output.id))throw Error('Output changed');}
        fullConverged=true;break;
      }
      if(attempt<4)await new Promise(resolve=>setTimeout(resolve,200));
    }
    if(!current())return;if(curStateEl)qhLocaleValue(curStateEl,JSON.stringify(readback,null,2));
    if(resEl){
      if(fullConverged){qhResultMarkup(resEl,'check','green','qh.legacy.handoff_full');showToast(t('qh.legacy.handoff_full'),false,'qh.legacy.handoff_full');}
      else if(stateConverged){qhResultMarkup(resEl,'warning','amber','qh.legacy.handoff_position',{observed:observedPos===null?'—':observedPos,requested:posMs});showToast(t('qh.room.unconfirmed'),true,'qh.room.unconfirmed');}
      else if(trackConverged){qhResultMarkup(resEl,'warning','amber','qh.legacy.handoff_track');showToast(t('qh.room.unconfirmed'),true,'qh.room.unconfirmed');}
      else{qhResultMarkup(resEl,'warning','amber','qh.legacy.handoff_pending');showToast(t('qh.room.unconfirmed'),true,'qh.room.unconfirmed');}
    }
  }catch(_){if(current()){if(resEl)qhLocaleText(resEl,'qh.room.unconfirmed');showToast(t('common.error'),true,'common.error');}}
  finally{if(current()){qhHandoffBusy=false;buttons.forEach(b=>b.disabled=false);}}
}

// Session reset boundary; called synchronously after generation invalidation where applicable.
function qhResetHandoffSession(){
  qhResetOutputSession();const handoffOutput=$('#qh-handoff-output');if(handoffOutput)qhLocaleValue(handoffOutput,'');
  qhHandoffBusy=false;qhHandoffSnapshot=null;const handoffPlaying=$('#handoff-playing');if(handoffPlaying)handoffPlaying.checked=false;for(const id of ['#qh-handoff-selection','#handoff-result','#handoff-current-state']){const el=$(id);if(el)qhLocaleValue(el,'');}
  for(const id of ['#handoff-track-id','#handoff-position']){const el=$(id);if(el)el.value=id.endsWith('position')?'0':'';}for(const id of ['#qh-handoff-send','#qh-handoff-manual']){const el=$(id);if(el)el.disabled=false;}
}
