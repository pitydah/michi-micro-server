
// ── Pure JS SHA-256 (Constant Memory & Insecure HTTP / LAN Safe) ─
function computeBytesSha256(bytes) {
  var K = [
    0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4, 0xab1c5ed5,
    0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe, 0x9bdc06a7, 0xc19bf174,
    0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f, 0x4a7484aa, 0x5cb0a9dc, 0x76f988da,
    0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7, 0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967,
    0x27b70a85, 0x2e1b2138, 0x4d2c6dfc, 0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85,
    0xa2bfe8a1, 0xa81a664b, 0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070,
    0x19a4c116, 0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
    0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7, 0xc67178f2
  ];
  var H = [0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab, 0x5be0cd19];
  var W = new Int32Array(64);
  var buffer = new Uint8Array(64);
  var bufLen = 0;
  var totalBytes = bytes.length;

  function rotr(x, n) { return (x >>> n) | (x << (32 - n)); }

  function processBlock(block, offset) {
    for (var i = 0; i < 16; i++) {
      var idx = offset + i * 4;
      W[i] = (block[idx] << 24) | (block[idx + 1] << 16) | (block[idx + 2] << 8) | block[idx + 3];
    }
    for (var i = 16; i < 64; i++) {
      var s0 = rotr(W[i - 15], 7) ^ rotr(W[i - 15], 18) ^ (W[i - 15] >>> 3);
      var s1 = rotr(W[i - 2], 17) ^ rotr(W[i - 2], 19) ^ (W[i - 2] >>> 10);
      W[i] = (W[i - 16] + s0 + W[i - 7] + s1) | 0;
    }
    var a = H[0], b = H[1], c = H[2], d = H[3], e = H[4], f = H[5], g = H[6], h = H[7];
    for (var i = 0; i < 64; i++) {
      var S1 = rotr(e, 6) ^ rotr(e, 11) ^ rotr(e, 25);
      var ch = (e & f) ^ ((~e) & g);
      var temp1 = (h + S1 + ch + K[i] + W[i]) | 0;
      var S0 = rotr(a, 2) ^ rotr(a, 13) ^ rotr(a, 22);
      var maj = (a & b) ^ (a & c) ^ (b & c);
      var temp2 = (S0 + maj) | 0;
      h = g; g = f; f = e; e = (d + temp1) | 0; d = c; c = b; b = a; a = (temp1 + temp2) | 0;
    }
    H[0] = (H[0] + a) | 0; H[1] = (H[1] + b) | 0; H[2] = (H[2] + c) | 0; H[3] = (H[3] + d) | 0;
    H[4] = (H[4] + e) | 0; H[5] = (H[5] + f) | 0; H[6] = (H[6] + g) | 0; H[7] = (H[7] + h) | 0;
  }

  var offset = 0;
  while (offset < bytes.length) {
    if (bufLen > 0) {
      var needed = 64 - bufLen;
      var toCopy = Math.min(needed, bytes.length - offset);
      buffer.set(bytes.subarray(offset, offset + toCopy), bufLen);
      bufLen += toCopy;
      offset += toCopy;
      if (bufLen === 64) {
        processBlock(buffer, 0);
        bufLen = 0;
      }
    } else if (bytes.length - offset >= 64) {
      processBlock(bytes, offset);
      offset += 64;
    } else {
      var rem = bytes.length - offset;
      buffer.set(bytes.subarray(offset, offset + rem), 0);
      bufLen = rem;
      offset += rem;
    }
  }

  buffer[bufLen++] = 0x80;
  if (bufLen > 56) {
    buffer.fill(0, bufLen, 64);
    processBlock(buffer, 0);
    bufLen = 0;
  }
  buffer.fill(0, bufLen, 56);
  var totalBits = totalBytes * 8;
  var highBits = Math.floor(totalBytes / 0x20000000);
  buffer[56] = (highBits >>> 24) & 0xff;
  buffer[57] = (highBits >>> 16) & 0xff;
  buffer[58] = (highBits >>> 8) & 0xff;
  buffer[59] = highBits & 0xff;
  buffer[60] = (totalBits >>> 24) & 0xff;
  buffer[61] = (totalBits >>> 16) & 0xff;
  buffer[62] = (totalBits >>> 8) & 0xff;
  buffer[63] = totalBits & 0xff;
  processBlock(buffer, 0);

  return H.map(function(w) { return (w >>> 0).toString(16).padStart(8, '0'); }).join('');
}

async function computeFileSha256Streaming(file, onProgress) {
  var chunkSize = 1024 * 1024;
  var totalChunks = Math.ceil(file.size / chunkSize) || 1;
  var K = [
    0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4, 0xab1c5ed5,
    0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe, 0x9bdc06a7, 0xc19bf174,
    0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f, 0x4a7484aa, 0x5cb0a9dc, 0x76f988da,
    0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7, 0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967,
    0x27b70a85, 0x2e1b2138, 0x4d2c6dfc, 0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85,
    0xa2bfe8a1, 0xa81a664b, 0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070,
    0x19a4c116, 0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
    0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7, 0xc67178f2
  ];
  var H = [0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab, 0x5be0cd19];
  var W = new Int32Array(64);
  var buffer = new Uint8Array(64);
  var bufLen = 0;
  var totalBytes = 0;

  function rotr(x, n) { return (x >>> n) | (x << (32 - n)); }

  function processBlock(block, offset) {
    for (var i = 0; i < 16; i++) {
      var idx = offset + i * 4;
      W[i] = (block[idx] << 24) | (block[idx + 1] << 16) | (block[idx + 2] << 8) | block[idx + 3];
    }
    for (var i = 16; i < 64; i++) {
      var s0 = rotr(W[i - 15], 7) ^ rotr(W[i - 15], 18) ^ (W[i - 15] >>> 3);
      var s1 = rotr(W[i - 2], 17) ^ rotr(W[i - 2], 19) ^ (W[i - 2] >>> 10);
      W[i] = (W[i - 16] + s0 + W[i - 7] + s1) | 0;
    }
    var a = H[0], b = H[1], c = H[2], d = H[3], e = H[4], f = H[5], g = H[6], h = H[7];
    for (var i = 0; i < 64; i++) {
      var S1 = rotr(e, 6) ^ rotr(e, 11) ^ rotr(e, 25);
      var ch = (e & f) ^ ((~e) & g);
      var temp1 = (h + S1 + ch + K[i] + W[i]) | 0;
      var S0 = rotr(a, 2) ^ rotr(a, 13) ^ rotr(a, 22);
      var maj = (a & b) ^ (a & c) ^ (b & c);
      var temp2 = (S0 + maj) | 0;
      h = g; g = f; f = e; e = (d + temp1) | 0; d = c; c = b; b = a; a = (temp1 + temp2) | 0;
    }
    H[0] = (H[0] + a) | 0; H[1] = (H[1] + b) | 0; H[2] = (H[2] + c) | 0; H[3] = (H[3] + d) | 0;
    H[4] = (H[4] + e) | 0; H[5] = (H[5] + f) | 0; H[6] = (H[6] + g) | 0; H[7] = (H[7] + h) | 0;
  }

  for (var ci = 0; ci < totalChunks; ci++) {
    var s = ci * chunkSize;
    var e = Math.min(file.size, s + chunkSize);
    var slice = await file.slice(s, e).arrayBuffer();
    var bytes = new Uint8Array(slice);
    totalBytes += bytes.length;

    var offset = 0;
    while (offset < bytes.length) {
      if (bufLen > 0) {
        var needed = 64 - bufLen;
        var toCopy = Math.min(needed, bytes.length - offset);
        buffer.set(bytes.subarray(offset, offset + toCopy), bufLen);
        bufLen += toCopy;
        offset += toCopy;
        if (bufLen === 64) {
          processBlock(buffer, 0);
          bufLen = 0;
        }
      } else if (bytes.length - offset >= 64) {
        processBlock(bytes, offset);
        offset += 64;
      } else {
        var rem = bytes.length - offset;
        buffer.set(bytes.subarray(offset, offset + rem), 0);
        bufLen = rem;
        offset += rem;
      }
    }
    if (onProgress) onProgress(ci + 1, totalChunks);
  }

  buffer[bufLen++] = 0x80;
  if (bufLen > 56) {
    buffer.fill(0, bufLen, 64);
    processBlock(buffer, 0);
    bufLen = 0;
  }
  buffer.fill(0, bufLen, 56);
  var totalBits = totalBytes * 8;
  var highBits = Math.floor(totalBytes / 0x20000000);
  buffer[56] = (highBits >>> 24) & 0xff;
  buffer[57] = (highBits >>> 16) & 0xff;
  buffer[58] = (highBits >>> 8) & 0xff;
  buffer[59] = highBits & 0xff;
  buffer[60] = (totalBits >>> 24) & 0xff;
  buffer[61] = (totalBits >>> 16) & 0xff;
  buffer[62] = (totalBits >>> 8) & 0xff;
  buffer[63] = totalBits & 0xff;
  processBlock(buffer, 0);

  return H.map(function(w) { return (w >>> 0).toString(16).padStart(8, '0'); }).join('');
}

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
    requireCurrent();if(fill)fill.style.width='100%';progress(fileId?'qh.legacy.upload_verified':'qh.legacy.file_present',{name:file.name});showToast(t(fileId?'qh.legacy.upload_verified':'qh.legacy.file_present',{name:file.name}),false,fileId?'qh.legacy.upload_verified':'qh.legacy.file_present',{name:file.name});input.value='';qhUploadResume.delete(hash);return true;
  }catch(_){if(current()){progress('qh.legacy.upload_error');showToast(t('qh.legacy.upload_error'),true,'qh.legacy.upload_error');}return false;}
  finally{if(qhUploadOp===operation){qhUploadOp=null;qhUploadControls();}}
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
      // The advanced field is the canonical list of requested IDs; preserve manually entered IDs.
      const ids=new Set(target.value.split(/\r?\n/).map(v=>v.trim()).filter(Boolean));if(check.checked){ids.add(track.id);qhSelectedTracks.set(track.id,track);}else{ids.delete(track.id);qhSelectedTracks.delete(track.id);}target.value=[...ids].join('\n');if(status)status.textContent=String(ids.size);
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
  const button=$('#qh-local-playlist-create'); if(button) button.disabled=false;
  const result=$('#sync-playlist-result'); if(result) result.textContent='';
  const name=$('#sync-playlist-name'); if(name) name.value='';
  const tracks=$('#sync-playlist-tracks'); if(tracks) tracks.value=''; qhResetPicker();
}
async function syncPlaylist() {
  if (!canPerformProtectedAction() || qhLocalPlaylistBusy) return;
  var nameInput = $('#sync-playlist-name');
  var tracksInput = $('#sync-playlist-tracks');
  var resEl = $('#sync-playlist-result');

  var name = nameInput ? nameInput.value.trim() : '';
  var tracksText = tracksInput ? tracksInput.value.trim() : '';

  if (!name) {
    showToast(t('error.please_enter_name'),true,'error.please_enter_name');
    return;
  }

  var trackIds = tracksText
    ? tracksText.split('\n').map(function(s) { return s.trim(); }).filter(function(s) { return s.length > 0; })
    : [];

  const isUuid=id=>typeof id==='string' && /^[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}$/i.test(id);
  if(trackIds.some(id=>!isUuid(id))){showToast(t('qh.legacy.valid_uuid'),true,'qh.legacy.valid_uuid');return;}
  const generation=++qhLocalPlaylistGeneration; qhLocalPlaylistBusy=true;
  const button=$('#qh-local-playlist-create'); if(button) button.disabled=true;
  const current=()=>generation===qhLocalPlaylistGeneration && AuthSession.state==='authenticated';
  if (resEl) qhLocaleText(resEl,'common.loading');

  try {
    var resp = await MichiAPI.createPlaylist(name, 'Created from track IDs');
    if (!current()) return;
    var plId = resp?.id || resp?.playlist?.id;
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

function startDevicePolling() {
  if(AuthSession.state!=='authenticated')return;
  const generation=AuthSession.generation;
  const current=()=>AuthSession.state==='authenticated'&&AuthSession.generation===generation;
  qhSessionPolls.start('devices',5000,current,()=>{
    const pane=$('#stab-devices');
    if(!pane||pane.classList.contains('hidden')||currentSection!=='settings'){stopDevicePolling();return;}
    if(!document.hidden)return discoverDevices(true);
  });
}
function stopDevicePolling() {
  qhSessionPolls.stop('devices');
  qhResetDevices();resetHomeTrust();
}
window.startDevicePolling = startDevicePolling;
window.stopDevicePolling = stopDevicePolling;


function formatRelativeTime(isoString) {
  if (!isoString) return '';
  const seconds=Math.floor((Date.now()-Date.parse(isoString))/1000);
  if(!Number.isFinite(seconds)||seconds<0)return '';
  const [amount,unit]=seconds<60?[0,'second']:seconds<3600?[Math.floor(seconds/60),'minute']:seconds<86400?[Math.floor(seconds/3600),'hour']:[Math.floor(seconds/86400),'day'];
  const locale=QH_LOCALES.has(_currentLang)?_currentLang:'en';
  return t('qh.diag.last_seen')+': '+new Intl.RelativeTimeFormat(locale,{numeric:'auto'}).format(-amount,unit);
}
window.formatRelativeTime = formatRelativeTime;


// WUI-K14: all receiver reads and actions belong to the current authenticated devices view.
let qhDevicesGeneration=0, qhDiscoveryFlight=null, qhRosterRead=0, qhDiagRead=0, qhDeviceWrite=null;
function qhDeviceIconClass(deviceType){
  const k=typeof deviceType==='string'?deviceType.trim().toLowerCase():'';
  if(k==='server')return 'ui-icon fluent-server';
  if(['mobile','phone','android','ios','tablet','handheld'].includes(k))return 'ui-icon fluent-phone';
  if(['desktop','pc','mac','macos','linux','windows','workstation'].includes(k))return 'ui-icon fluent-desktop';
  return 'ui-icon fluent-devices';
}
function qhDeviceContext(){return {epoch:qhLibraryEpoch,view:qhDevicesGeneration,section:currentSection};}
function qhDevicesCurrent(c){return qhLinkCurrent(c.epoch)&&c.view===qhDevicesGeneration&&(c.section==='michilink'?currentSection==='michilink'&&qhHomeAdmin():currentSection==='settings'&&!!$('#stab-devices')&&!$('#stab-devices').classList.contains('hidden'));}
function qhDeviceId(id){return typeof id==='string'&&id.length>0&&id.length<=512&&id.trim()===id&&id!=='.'&&id!=='..'&&!/[\u0000-\u001f\u007f]/.test(id);}
function qhDeviceRows(raw,key){if(!Array.isArray(raw?.[key])||raw[key].some(x=>!x||typeof x!=='object'||Array.isArray(x)))throw Error('Invalid '+key);return raw[key];}
function qhUniqueDevice(rows,key,id){if(!qhDeviceId(id))return null;const matches=rows.filter(x=>x?.[key]===id);return matches.length===1?matches[0]:null;}
function qhDeviceEligible(d){return qhRoomEligible(d)&&d.presence==='verified_online'&&d.qualification==='qualified';}
function qhDeviceAuthEligible(d){return d?.authenticated===false&&d.revoked===false&&d.presence==='verified_online'&&typeof d.qualification==='string'&&!!d.qualification&&d.qualification!=='identity_mismatch';}
function qhResetDevices(){++qhDevicesGeneration;++qhRosterRead;++qhDiagRead;closeReceiverDiagnosticsModal();for(const id of ['#discover-result','#home-roster-list','#devices-last-updated']){const el=$(id);if(el){el.textContent='';delete el.dataset.cardsFingerprint;el.removeAttribute('aria-busy');}}const badge=$('#discovery-status-badge'),label=$('#discovery-status-text');if(badge)badge.className='discovery-status-badge discovery-status-badge--unavailable';if(label)qhLocaleText(label,'qh.trust.unknown');}
async function qhDeviceMutation(context,work){
  if(!qhDevicesCurrent(context)||qhDeviceWrite)return;
  const token={};qhDeviceWrite=token;const current=()=>qhDevicesCurrent(context)&&qhDeviceWrite===token;
  try{const message=await work(current);if(current())showToast(t(message||'qh.room.unconfirmed'),!message||message==='qh.room.unconfirmed',message||'qh.room.unconfirmed');}
  catch(_){if(current())showToast(t('qh.room.unconfirmed'),true,'qh.room.unconfirmed');}
  finally{try{if(current()){if(qhDiscoveryFlight)await qhDiscoveryFlight.promise;if(current()){if(context.section==='michilink')await refreshHomeRoster();else await discoverDevices(true);}}}finally{if(qhDeviceWrite===token)qhDeviceWrite=null;}}
}
async function discoverDevices(silent) {
  const context=qhDeviceContext();if(!qhDevicesCurrent(context)||!canPerformProtectedAction())return;
  if(qhDiscoveryFlight){const old=qhDiscoveryFlight;if(old.context.epoch===context.epoch&&old.context.view===context.view)return old.promise;await old.promise;if(qhDevicesCurrent(context))return discoverDevices(silent);return;}
  const flight={context};qhDiscoveryFlight=flight;
  flight.promise=qhDiscoverDevices(silent,context).finally(()=>{if(qhDiscoveryFlight===flight)qhDiscoveryFlight=null;});return flight.promise;
}
function qhDiscoveryState(d){
  if(!d||typeof d.active!=='boolean'||typeof d.degraded!=='boolean'||typeof d.whisker_listening!=='boolean'||!Number.isSafeInteger(d.interfaces_joined)||d.interfaces_joined<0)return 'unknown';
  if(d.degraded||!d.active||!d.whisker_listening||d.interfaces_joined===0)return 'degraded';
  return 'active';
}
function qhRegistryKnown(d){return typeof d?.paired==='boolean'&&typeof d.authenticated==='boolean'&&typeof d.revoked==='boolean';}
function qhReceiverPresence(d){if(d?.qualification==='identity_mismatch')return 'conflict';return ['verified_online','provisional_mdns','degraded','offline'].includes(d?.presence)?d.presence:'unknown';}
function qhReceiverTrust(d){return d?.revoked===true?'revoked':!qhRegistryKnown(d)?'unknown':d.authenticated===true?'authenticated':'unauthenticated';}
function qhDeviceText(value){return typeof value==='string'&&value.trim()?value:'—';}
function qhDeviceEndpoint(value){try{const url=new URL(value);return ['http:','https:'].includes(url.protocol)&&url.host?url.protocol+'//'+url.host:'—';}catch(_){return '—';}}
function qhDeviceBool(value){return typeof value==='boolean'?t(value?'qh.maint.yes':'qh.maint.no'):t('qh.link.device.unknown');}
function qhDeviceNode(tag,cls,text){const el=document.createElement(tag);if(cls)el.className=cls;if(text!==undefined)qhLocaleValue(el,text);return el;}
function qhDeviceButton(label,action,key,context,cls='btn btn-ghost'){
  const b=qhDeviceNode('button',cls,qhLocaleKey(label));b.type='button';b.dataset.qhDeviceFocus=key;if(key==='refresh')b.dataset.qhAction='receivers.discover';
  b.addEventListener('click',()=>{if(b.isConnected&&qhDevicesCurrent(context)&&!b.disabled)action();});return b;
}
function qhDiscoveryBadge(state){const badge=$('#discovery-status-badge'),label=$('#discovery-status-text');if(badge)badge.className='discovery-status-badge discovery-status-badge--'+(state==='unknown'?'unavailable':state);if(label)qhLocaleText(label,'qh.discovery.'+state);}
function qhDiscoveryCards(box,rows,context,state){
  const fingerprint=JSON.stringify([rows.map(d=>[d.receiver_id,d.name,d.device_type,d.qualification,d.presence,d.paired,d.authenticated,d.revoked,d.michi_id,qhDeviceEndpoint(d.base_url||d.host),d.last_seen]),state,document.documentElement.lang]);if(box.dataset.cardsFingerprint===fingerprint)return;
  const focused=box.contains(document.activeElement)?document.activeElement?.dataset?.qhDeviceFocus:null;
  const expanded=new Set(Array.from(box.querySelectorAll('details[open]')).map(e=>e.dataset.receiverId));
  const fragment=document.createDocumentFragment();
  if(!rows.length){fragment.append(qhDeviceNode('p','panel-result',qhLocaleKey(state==='active'?'qh.discovery.empty':'qh.discovery.incomplete')));}
  const wrap=qhDeviceNode('div','qh-device-list');wrap.id='devices-container';
  for(const d of rows){
    const id=d.receiver_id,presence=qhReceiverPresence(d),trust=qhReceiverTrust(d),registered=qhRegistryKnown(d);
    const card=qhDeviceNode('article','device-card qh-discovery-card');card.dataset.stableId=id;
    const info=qhDeviceNode('div','qh-device-info'),header=qhDeviceNode('div','device-card__header');const icon=qhDeviceNode('span',qhDeviceIconClass(d.device_type));icon.setAttribute('aria-hidden','true');header.append(icon,qhDeviceNode('strong','device-card__title',qhDeviceText(d.name)));
    const severity=presence==='conflict'?'danger':presence==='verified_online'?'verified':presence==='provisional_mdns'?'provisional':presence==='degraded'?'warning':'offline';
    const presenceKey=presence==='verified_online'?'qh.room.present':presence==='unknown'?'qh.link.device.unknown':'qh.discovery.'+presence;
    const trustKey=trust==='revoked'?'qh.link.device.revoked':trust==='authenticated'?'qh.device.authenticated':trust==='unauthenticated'?'qh.discovery.unauthenticated':'qh.link.device.unknown';
    info.append(header,qhDeviceNode('span','device-badge device-badge--'+severity,qhLocaleKey(presenceKey)),qhDeviceNode('p','device-card__meta',qhLocaleKey(trustKey)));
    const details=qhDeviceNode('details','qh-link-details');details.dataset.receiverId=id;details.open=expanded.has(id);const summary=qhDeviceNode('summary','',qhLocaleKey('qh.link.details'));summary.dataset.qhDeviceFocus=JSON.stringify([id,'details']);details.append(summary,qhDeviceNode('p','panel-mono',id),qhDeviceNode('p','panel-mono',qhDeviceText(d.device_type)),qhDeviceNode('p','panel-mono',qhDeviceText(d.qualification)),qhDeviceNode('p','panel-mono',qhDeviceEndpoint(d.base_url||d.host)),qhDeviceNode('p','panel-mono',()=>qhDiagDate(d.last_seen)));info.append(details);
    const actions=qhDeviceNode('div','device-card__actions');const button=(key,label,fn,cls)=>actions.append(qhDeviceButton(label,fn,JSON.stringify([id,key]),context,cls));
    // Scent-only observations have no authoritative registry trust flags. Do not offer registry mutations.
    if(registered){
      if(qhDeviceEligible(d))button('output','qh.discovery.use_output',()=>selectOutputTarget('receiver',id),'btn btn-primary action-use-output');
      if(qhDeviceAuthEligible(d))button('auth','qh.device.authenticate',()=>authenticateReceiver(id),'btn btn-primary action-auth-device');
      button('diag','qh.discovery.diagnostics',()=>openReceiverDiagnostics(id),'btn btn-ghost action-diagnostics');
      if(trust==='authenticated'&&presence!=='conflict'&&qhDeviceId(d.michi_id))button('revoke','qh.link.revoke',()=>revokeDevicePrompt(d.michi_id),'btn btn-ghost action-revoke-device');
      button('forget','qh.device.forget',()=>unpairReceiver(id),'btn btn-ghost action-forget');
    }else{info.append(qhDeviceNode('p','device-card__meta',qhLocaleKey('qh.discovery.observation_only')));}
    card.append(info,actions);wrap.append(card);
  }
  fragment.append(wrap,qhDeviceButton('common.retry',()=>discoverDevices(false),'refresh',context));box.replaceChildren(fragment);box.dataset.cardsFingerprint=fingerprint;
  if(focused){const target=Array.from(box.querySelectorAll('[data-qh-device-focus]')).find(e=>e.dataset.qhDeviceFocus===focused&&!e.disabled);(target||box.querySelector('[data-qh-device-focus="refresh"]'))?.focus();}
}
async function qhDiscoverDevices(silent,context){
  const current=()=>qhDevicesCurrent(context),box=$('#discover-result'),updated=$('#devices-last-updated');
  if(!current())return;if(box){box.setAttribute('aria-busy','true');if(!box.dataset.cardsFingerprint&&!box.querySelector('.device-card'))qhLocaleText(box,'common.loading');}
  // These reads are independent of discovery; a failure must not erase the other evidence.
  const other=Promise.allSettled([loadHomeTrustInfo(),refreshHomeRoster()]);
  try{
    const raw=await MichiAPI.discoverDevices();if(!current())return;
    const rows=qhDeviceRows(raw,'receivers');const ids=new Set();for(const d of rows){if(!qhDeviceId(d.receiver_id)||ids.has(d.receiver_id))throw Error('Ambiguous receiver identity');ids.add(d.receiver_id);}
    const state=qhDiscoveryState(raw.discovery);qhDiscoveryBadge(state);if(updated){const at=new Date();qhLocaleBind(updated,'textContent',()=>t('qh.maint.last_checked')+': '+at.toLocaleTimeString(document.documentElement?.lang||'en'));}
    if(box)qhDiscoveryCards(box,rows,context,state);
  }catch(_){if(current()){qhDiscoveryBadge('unknown');if(updated)updated.textContent='';if(box){delete box.dataset.cardsFingerprint;box.replaceChildren(qhDeviceNode('p','panel-result',qhLocaleKey('common.error')),qhDeviceButton('common.retry',()=>discoverDevices(false),'refresh',context));}if(!silent)showToast(t('common.error'),true,'common.error');}}
  finally{if(current()&&box)box.setAttribute('aria-busy','false');await other;}
}
window.discoverDevices = discoverDevices;

async function qhReadReceiver(id){const r=await MichiAPI.request('/api/v1/receivers/'+encodeURIComponent(id));if(r?.receiver_id!==id)throw Error('Receiver identity mismatch');return r;}
async function unpairReceiver(receiverId) {
  const context=qhDeviceContext();if(!qhDevicesCurrent(context)||!qhDeviceId(receiverId)||qhDeviceWrite)return;
  showModal(()=>t('qh.device.forget'),()=>t('qh.device.forget_help')+' '+receiverId,()=>t('qh.device.forget'),()=>qhDeviceMutation(context,async current=>{
    await qhReadReceiver(receiverId);if(!current())return;
    const receipt=await MichiAPI.request('/api/v1/receivers/'+encodeURIComponent(receiverId),{method:'DELETE'});if(!current()||receipt?.status!=='unpaired'||receipt.receiver_id!==receiverId)return 'qh.room.unconfirmed';
    const rows=qhDeviceRows(await MichiAPI.receivers(),'receivers');return rows.some(r=>r.receiver_id===receiverId)?'qh.room.unconfirmed':'qh.device.forgotten';
  }));
}
window.unpairReceiver = unpairReceiver;
window.forgetReceiver = unpairReceiver;

async function selectOutputTarget(type,id) {
  const context=qhDeviceContext();if(!qhDevicesCurrent(context)||type!=='receiver'||!qhDeviceId(id)||qhDeviceWrite||qhOutputBusy)return;
  const token={};qhDeviceWrite=token;
  try{const r=await qhReadReceiver(id);if(!qhDevicesCurrent(context)||qhDeviceWrite!==token)return;if(!qhDeviceEligible(r)){showToast(t('qh.room.selection_changed'),true,'qh.room.selection_changed');return;}await selectServerOutputTarget('receiver',id,r.name||id);}
  catch(_){if(qhDevicesCurrent(context))showToast(t('qh.room.unconfirmed'),true,'qh.room.unconfirmed');}
  finally{if(qhDeviceWrite===token)qhDeviceWrite=null;}
}
window.selectOutputTarget = selectOutputTarget;

async function authenticateReceiver(id) {
  const context=qhDeviceContext();if(!qhDevicesCurrent(context)||!canPerformProtectedAction()||!qhDeviceId(id))return;
  return qhDeviceMutation(context,async current=>{const before=await qhReadReceiver(id);if(!current()||!qhDeviceAuthEligible(before))return 'qh.room.unconfirmed';
    const receipt=await MichiAPI.authReceiver(id);if(!current()||receipt?.status!=='authenticated'||receipt.receiver?.id!==id||receipt.receiver.authenticated!==true||receipt.receiver.revoked!==false)return 'qh.room.unconfirmed';
    const after=await qhReadReceiver(id);return after.authenticated===true&&after.revoked===false&&qhDeviceId(after.michi_id)&&after.michi_id===receipt.receiver.michi_id&&(!before.michi_id||before.michi_id===after.michi_id)?'qh.device.authenticated':'qh.room.unconfirmed';});
}
window.authenticateReceiver = authenticateReceiver;

async function revokeDevicePrompt(michiId) {
  const context=qhDeviceContext();if(!qhDevicesCurrent(context)||!canPerformProtectedAction()||!qhDeviceId(michiId)||qhDeviceWrite)return;
  showModal(()=>t('qh.link.revoke'),()=>t('qh.device.revoke_help')+' '+michiId,()=>t('qh.link.revoke'),()=>qhDeviceMutation(context,async current=>{
    const roster=qhDeviceRows(await MichiAPI.homeRoster(),'devices');if(!current())return;const member=qhUniqueDevice(roster,'device_michi_id',michiId);if(!member||member.device_type==='server'||(member.authenticated!==true&&member.membership_status!=='enrolled')||member.revoked!==false)return 'qh.room.unconfirmed';
    const receipt=await MichiAPI.homeRevoke(michiId,'Revoked by user via Web UI');if(!current()||receipt?.status!=='revoked'||receipt.revocation?.revoked_device_michi_id!==michiId)return 'qh.room.unconfirmed';
    const revocations=qhDeviceRows(await MichiAPI.homeRevocations(),'revocations');return revocations.some(r=>r.revoked_device_michi_id===michiId)?'qh.device.revoked_local':'qh.room.unconfirmed';
  }));
}
window.revokeDevicePrompt = revokeDevicePrompt;

let qhDiagFocus=null;
function qhDiagTasks(rows,receiver){
  return rows.filter(task=>task.receiver_id===receiver.receiver_id&&(!qhDeviceId(task.receiver_michi_id)||!qhDeviceId(receiver.michi_id)||task.receiver_michi_id===receiver.michi_id));
}
function qhDiagDate(value){if(typeof value!=='string'||!Number.isFinite(Date.parse(value)))return '—';return fmtDate(value);}
function qhDiagNumber(value,unit=''){return Number.isSafeInteger(value)&&value>=0?String(value)+unit:'—';}
const QH_DIAG_LABELS={receiver_id:'qh.diag.receiver_id',michi_id:'qh.diag.michi_id',device_type:'qh.diag.device_type',presence:'qh.diag.presence',last_seen:'qh.diag.last_seen',endpoint:'qh.diag.endpoint',michi_home_id:'qh.legacy.home_id',authority_supported:'qh.diag.authority',paired:'qh.diag.paired',authenticated:'qh.device.authenticated',revoked:'qh.link.device.revoked',qualification:'qh.diag.qualification',max_sample_rate:'qh.ui.sample_rate',max_bit_depth:'qh.ui.bit_depth',supported_codecs:'qh.diag.codecs',session_active:'qh.diag.session',revocation_id:'qh.diag.revocation_id',attempt_count:'qh.diag.attempts',last_attempt_at:'qh.diag.last_attempt',acknowledged_at:'qh.diag.ack_at'};
function qhDiagLabel(label){return qhEnumKey(label,QH_DIAG_LABELS);}
function qhDiagSection(title,pairs){const panel=qhDeviceNode('section','panel qh-diag-panel');panel.append(qhDeviceNode('h4','',title));for(const [label,value] of pairs){const row=qhDeviceNode('div','panel-row');row.append(qhDeviceNode('span','panel-label',qhLocaleKey(qhDiagLabel(label))),qhDeviceNode('span','panel-mono',value));panel.append(row);}return panel;}
async function openReceiverDiagnostics(receiverId){
  const context=qhDeviceContext();if(!qhDevicesCurrent(context)||!qhDeviceId(receiverId))return;
  const read=++qhDiagRead,current=()=>qhDevicesCurrent(context)&&read===qhDiagRead;
  const overlay=$('#receiver-diagnostics-modal'),body=$('#rd-modal-body');if(!overlay||!body)return;
  if(overlay.classList.contains('hidden'))qhDiagFocus=document.activeElement;overlay.classList.remove('hidden');overlay.setAttribute('role','dialog');overlay.setAttribute('aria-modal','true');qhLocaleBind(overlay,'aria-label',()=>t('qh.discovery.diagnostics'));qhLocaleText(body,'common.loading');body.setAttribute('aria-busy','true');overlay.querySelector('button')?.focus();
  try{
    const [receiver,outbox]=await Promise.allSettled([qhReadReceiver(receiverId),MichiAPI.homeOutbox()]);if(!current())return;
    if(receiver.status!=='fulfilled')throw Error('Receiver unavailable');const rec=receiver.value;
    let tasks=null;try{if(outbox.status==='fulfilled')tasks=qhDiagTasks(qhDeviceRows(outbox.value,'outbox'),rec);}catch(_){}
    const trust=qhReceiverTrust(rec),presence=qhReceiverPresence(rec),fragment=document.createDocumentFragment();
    fragment.append(qhDiagSection(qhDeviceText(rec.name),[['receiver_id',receiverId],['michi_id',qhDeviceText(rec.michi_id)],['device_type',qhDeviceText(rec.device_type)],['presence',qhLocaleKey(presence==='verified_online'?'qh.room.present':presence==='unknown'?'qh.link.device.unknown':'qh.discovery.'+presence)],['last_seen',()=>qhDiagDate(rec.last_seen)],['endpoint',qhDeviceEndpoint(rec.base_url||rec.host)]]));
    fragment.append(qhDiagSection(qhLocaleKey('qh.link.details'),[['michi_home_id',qhDeviceText(rec.michi_home_id)],['authority_supported',()=>qhDeviceBool(rec.authority_supported)],['paired',()=>qhDeviceBool(rec.paired)],['authenticated',()=>qhDeviceBool(rec.authenticated)],['revoked',()=>qhDeviceBool(rec.revoked)]]));
    fragment.append(qhDiagSection(qhLocaleKey('qh.link.details'),[['qualification',qhDeviceText(rec.qualification)],['max_sample_rate',qhDiagNumber(rec.max_sample_rate,' Hz')],['max_bit_depth',qhDiagNumber(rec.max_bit_depth,' bit')],['supported_codecs',Array.isArray(rec.supported_codecs)&&rec.supported_codecs.every(x=>typeof x==='string')?rec.supported_codecs.join(', ')||'—':'—'],['session_active',()=>qhDeviceBool(rec.session_active)]]));
    const delivery=qhDeviceNode('section','panel qh-diag-panel');delivery.append(qhDeviceNode('h4','',qhLocaleKey('qh.device.delivery')));const retry=new Set();
    if(tasks===null||tasks.length===0)delivery.append(qhDeviceNode('p','panel-result',qhLocaleKey(tasks===null?'qh.device.outbox_unknown':'qh.device.delivery_empty')));
    else for(const task of tasks){const state=['acknowledged','failed','pending'].includes(task.status)?task.status:'unknown';delivery.append(qhDiagSection(qhLocaleKey('qh.device.delivery_'+state),[['revocation_id',qhDeviceText(task.revocation_id)],['attempt_count',qhDiagNumber(task.attempt_count)],['last_attempt_at',()=>qhDiagDate(task.last_attempt_at)],['acknowledged_at',()=>qhDiagDate(task.acknowledged_at)]]));if(state==='failed'&&qhDeviceId(task.revocation_id)&&!retry.has(task.revocation_id)){retry.add(task.revocation_id);delivery.append(qhDeviceButton('qh.device.retry_group',()=>{if(current()){closeReceiverDiagnosticsModal();qhRetryDelivery(task.revocation_id);}},JSON.stringify(['retry',task.revocation_id]),context));}}
    fragment.append(delivery);if(qhDeviceAuthEligible(rec))fragment.append(qhDeviceButton('qh.device.authenticate',()=>{if(current()){closeReceiverDiagnosticsModal();authenticateReceiver(receiverId);}},'auth',context,'btn btn-primary'));
    body.replaceChildren(fragment);
  }catch(_){if(current())body.replaceChildren(qhDeviceNode('p','panel-result',qhLocaleKey('common.error')),qhDeviceButton('common.retry',()=>openReceiverDiagnostics(receiverId),'retry',context));}
  finally{if(current())body.setAttribute('aria-busy','false');}
}
window.openReceiverDiagnostics = openReceiverDiagnostics;

function closeReceiverDiagnosticsModal() {
  ++qhDiagRead;const body=$('#rd-modal-body');if(body){body.textContent='';body.removeAttribute('aria-busy');}
  var overlay = $('#receiver-diagnostics-modal');
  if (overlay) overlay.classList.add('hidden');
  if(qhDiagFocus?.isConnected)qhDiagFocus.focus();qhDiagFocus=null;
}
window.closeReceiverDiagnosticsModal = closeReceiverDiagnosticsModal;
document.addEventListener('keydown',e=>{const modal=$('#receiver-diagnostics-modal');if(!modal||modal.classList.contains('hidden'))return;if(e.key==='Escape'){e.preventDefault();e.stopImmediatePropagation();closeReceiverDiagnosticsModal();return;}if(e.key!=='Tab')return;const items=Array.from(modal.querySelectorAll('button:not([disabled]), summary, a[href], input:not([disabled])')).filter(x=>x.getClientRects().length);if(!items.length)return;const first=items[0],last=items.at(-1);if(!items.includes(document.activeElement)||(e.shiftKey&&document.activeElement===first)||(!e.shiftKey&&document.activeElement===last)){e.preventDefault();e.stopImmediatePropagation();(e.shiftKey?last:first).focus();}},true);

let qhTrustGeneration = 0;
function classifyHomeTrust(info) {
  if (info?.trust_state === 'recovery_required') return 'recovery';
  if (info?.trust_state === 'degraded') return 'degraded';
  if (info?.trust_state === 'ready' && typeof info.home_id === 'string' && info.home_id.trim() &&
      typeof info.root_authority_public_key === 'string' && info.root_authority_public_key.trim()) return 'ready';
  return 'unknown';
}
function resetHomeTrust() {
  ++qhTrustGeneration;
  const badge = $('#home-trust-badge');
  if (badge) { badge.className='badge disabled'; qhLocaleText(badge,'qh.trust.unknown'); }
  ['#home-id-val','#home-root-pk-val','#home-server-role-val'].forEach(id=>{ const el=$(id); if(el) el.textContent='—'; });
}
async function loadHomeTrustInfo() {
  if (AuthSession.state !== 'authenticated') return;
  resetHomeTrust(); const generation = qhTrustGeneration;
  const badge = $('#home-trust-badge');
  if (badge) qhLocaleText(badge,'qh.trust.checking');
  const current=()=>generation===qhTrustGeneration && AuthSession.state==='authenticated';
  try {
    const info=await MichiAPI.homeInfo(); if (!current()) return;
    const state=classifyHomeTrust(info);
    const hid=$('#home-id-val'), pk=$('#home-root-pk-val'), role=$('#home-server-role-val');
    if (hid) hid.textContent=typeof info?.home_id==='string'?info.home_id:'—';
    if (pk) pk.textContent=typeof info?.root_authority_public_key==='string'?info.root_authority_public_key:'—';
    if (role) role.textContent=Array.isArray(info?.server_membership?.roles)?info.server_membership.roles.filter(r=>typeof r==='string').join(', ')||'—':'—';
    if (badge) { badge.className='badge '+({ready:'stable',degraded:'warning',recovery:'error',unknown:'disabled'}[state]); qhLocaleText(badge,'qh.trust.'+state); }
  } catch (_) { if(current()) resetHomeTrust(); }
}
window.loadHomeTrustInfo = loadHomeTrustInfo;

function qhRetryDelivery(id){
  const context=qhDeviceContext();if(!qhDevicesCurrent(context)||(id!==null&&!qhDeviceId(id))||qhDeviceWrite)return;
  showModal(()=>t('qh.device.retry'),()=>t(id===null?'qh.device.retry_all_help':'qh.device.retry_group_help')+(id===null?'':' '+id),()=>t('qh.device.retry'),()=>qhDeviceMutation(context,async current=>{const tasks=qhDeviceRows(await MichiAPI.homeOutbox(),'outbox');if(!current()||!tasks.some(o=>(id===null||o.revocation_id===id)&&o.status==='failed'))return 'qh.room.unconfirmed';
    const receipt=await MichiAPI.homeRetryOutbox(id);return receipt?.status==='scheduled'&&Number.isSafeInteger(receipt.retried_count)&&receipt.retried_count>0?'qh.device.retry_scheduled':'qh.room.unconfirmed';}));
}
function qhRosterNode(tag,cls,text){const el=document.createElement(tag);if(cls)el.className=cls;if(text!==undefined)qhLocaleValue(el,text);return el;}
function qhRosterAction(text,fn,key){const b=qhRosterNode('button','btn btn-ghost',text);b.type='button';if(key){b.dataset.qhRosterKey=key;if(key.startsWith('revoke:')){b.className+=' action-revoke-device';b.dataset.michiId=key.slice(7);}else if(key.startsWith('retry:')){b.className+=' action-retry-outbox';if(key!=='retry:all')b.dataset.revocationId=key.slice(6);}}b.addEventListener('click',()=>{if(b.isConnected)fn();});return b;}
async function refreshHomeRoster() {
  const context=qhDeviceContext(),read=++qhRosterRead,current=()=>qhDevicesCurrent(context)&&read===qhRosterRead;
  const listEl=$(context.section==='michilink'?'#michilink-home-roster-list':'#home-roster-list');if(!listEl||!current())return;
  listEl.setAttribute('aria-busy','true');
  try{
    const devices=qhDeviceRows(await MichiAPI.homeRoster(),'devices');if(!current())return;
    const revocations=qhDeviceRows(await MichiAPI.homeRevocations(),'revocations');if(!current())return;
    const revokedIds=new Set(revocations.map(r=>r.revoked_device_michi_id).filter(qhDeviceId));
    let outbox=null;try{outbox=qhDeviceRows(await MichiAPI.homeOutbox(),'outbox');}catch(_){}if(!current())return;
    const openDetails=new Set(Array.from(listEl.querySelectorAll('[data-qh-roster-detail]')).filter(el=>el.open).map(el=>el.dataset.qhRosterDetail));
    const fragment=document.createDocumentFragment();
    const serverMid=(typeof State!=='undefined'&&State?.serverInfo?.michi_id)?State.serverInfo.michi_id:null;
    const isLocalServer=d=>Boolean(d&&((serverMid&&d.device_michi_id===serverMid)||d.device_type==='server'));
    const externalDevices=devices.filter(d=>!isLocalServer(d));
    if(listEl.dataset){listEl.dataset.qhTotalCount=String(devices.length);listEl.dataset.qhExternalCount=String(externalDevices.length);}
    if(outbox===null)fragment.append(qhRosterNode('p','panel-result',qhLocaleKey('qh.device.outbox_unknown')));
    if(!devices.length)fragment.append(qhRosterNode('p','panel-result',qhLocaleKey('qh.device.roster_empty')));
    const orderedDevices=[...externalDevices,...devices.filter(isLocalServer)];
    for(const d of orderedDevices){
      const mid=d.device_michi_id,unique=qhUniqueDevice(devices,'device_michi_id',mid)===d;
      const localSrv=isLocalServer(d);
      const revoked=d.revoked===true||revokedIds.has(mid),trusted=d.authenticated===true&&d.revoked===false&&!revoked,authorized=d.membership_status==='enrolled'&&d.revoked===false&&!revoked;
      const card=qhRosterNode('article','device-card qh-roster-card');
      if(localSrv)card.setAttribute('data-qh-local-server','true');
      const info=qhRosterNode('div','qh-roster-info');
      const header=qhRosterNode('div','qh-roster-header');
      const icon=qhRosterNode('span',qhDeviceIconClass(localSrv?'server':d.device_type));
      icon.setAttribute('aria-hidden','true');
      const name=qhRosterNode('strong','device-card__title',d.name||d.receiver_id||'—');
      header.append(icon,name);
      const badges=qhRosterNode('div','qh-roster-badges');
      badges.append(qhRosterNode('span','device-badge '+(revoked?'device-badge--danger':trusted?'device-badge--verified':'device-badge--warning'),qhLocaleKey(revoked?'qh.link.device.revoked':trusted?'qh.device.authenticated':authorized?'qh.compat.authorized':'qh.link.device.unknown')));
      if(['online','offline','revoked'].includes(d.presence_state))badges.append(qhRosterNode('span','device-badge device-badge--muted',qhLocaleKey(d.presence_state==='online'?'qh.legacy.online':d.presence_state==='offline'?'qh.legacy.offline':'qh.link.device.revoked')));
      const detail=qhRosterNode('details','qh-link-details'),summary=qhRosterNode('summary','',qhLocaleKey('qh.link.details'));if(unique){detail.dataset.qhRosterDetail=mid;detail.open=openDetails.has(mid);summary.dataset.qhRosterKey='detail:'+mid;}detail.append(summary,qhRosterNode('div','panel-mono',qhDeviceId(mid)?mid:'—'));
      info.append(header,badges,detail);
      card.append(info);
      if(unique&&(trusted||authorized)&&!localSrv)card.append(qhRosterAction(qhLocaleKey('qh.link.revoke'),()=>revokeDevicePrompt(mid),'revoke:'+mid));
      fragment.append(card);
    }
    if(devices.length&&!externalDevices.length){
      fragment.append(qhRosterNode('p','panel-result qh-external-empty',qhLocaleKey('empty.no_devices')));
    }
    // Delivery is independent of roster membership; a task is not proof of remote revocation.
    if(outbox!==null){
      if(!outbox.length){
        const deliveryDetails=qhRosterNode('details','qh-link-details qh-revocation-summary');
        deliveryDetails.dataset.qhRosterDetail='outbox:empty';
        deliveryDetails.open=openDetails.has('outbox:empty');
        deliveryDetails.append(qhRosterNode('summary','',qhLocaleKey('qh.device.delivery')),qhRosterNode('p','panel-result',qhLocaleKey('qh.device.delivery_empty')));
        fragment.append(deliveryDetails);
      }else{
        fragment.append(qhRosterNode('h4','',qhLocaleKey('qh.device.delivery')));
        const retryIds=new Set();if(outbox.some(o=>o.status==='failed'))fragment.append(qhRosterAction(qhLocaleKey('qh.device.retry_all'),()=>qhRetryDelivery(null),'retry:all'));
        for(const task of outbox){
          const card=qhRosterNode('article','device-card qh-roster-card'),copy=qhRosterNode('div','qh-roster-info');
          copy.append(qhRosterNode('strong','',task.receiver_michi_id||task.receiver_id||'—'),qhRosterNode('span','panel-mono',qhDeviceId(task.revocation_id)?task.revocation_id:'—'));
          const status=['acknowledged','failed','pending'].includes(task.status)?task.status:'unknown';
          copy.append(qhRosterNode('span','device-badge '+(status==='failed'?'device-badge--danger':status==='acknowledged'?'device-badge--verified':'device-badge--warning'),qhLocaleKey('qh.device.delivery_'+status)));
          card.append(copy);
          if(status==='failed'&&qhDeviceId(task.revocation_id)&&!retryIds.has(task.revocation_id)){retryIds.add(task.revocation_id);card.append(qhRosterAction(qhLocaleKey('qh.device.retry_group'),()=>qhRetryDelivery(task.revocation_id),'retry:'+task.revocation_id));}
          fragment.append(card);
        }
      }
    }
    // Preserve focus when the same action is still present; no destructive action auto-focus.
    const focused=document.activeElement,key=listEl.contains(focused)?focused?.dataset?.qhRosterKey:null;
    listEl.replaceChildren(fragment);
    if(key){const same=Array.from(listEl.querySelectorAll('[data-qh-roster-key]')).find(b=>b.dataset.qhRosterKey===key);if(same)same.focus();}
  }catch(_){if(current()){listEl.replaceChildren(qhLocaleNode('p','panel-result','common.error'));listEl.append(qhRosterAction(qhLocaleKey('common.retry'),refreshHomeRoster));}}
  finally{if(current())listEl.setAttribute('aria-busy','false');}
}
window.refreshHomeRoster = refreshHomeRoster;

// Session reset boundary; called synchronously after generation invalidation where applicable.
function qhResetDiscoverySession(){
  qhResetUpload();stopDevicePolling();qhDiscoveryFlight=null;qhDeviceWrite=null;
}

// Session reset boundary; called synchronously after generation invalidation where applicable.
function qhResetHandoffSession(){
  qhResetOutputSession();const handoffOutput=$('#qh-handoff-output');if(handoffOutput)qhLocaleValue(handoffOutput,'');
  qhHandoffBusy=false;qhHandoffSnapshot=null;const handoffPlaying=$('#handoff-playing');if(handoffPlaying)handoffPlaying.checked=false;for(const id of ['#qh-handoff-selection','#handoff-result','#handoff-current-state']){const el=$(id);if(el)qhLocaleValue(el,'');}
  for(const id of ['#handoff-track-id','#handoff-position']){const el=$(id);if(el)el.value=id.endsWith('position')?'0':'';}for(const id of ['#qh-handoff-send','#qh-handoff-manual']){const el=$(id);if(el)el.disabled=false;}
}
