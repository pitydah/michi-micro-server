
// ── Canonical Playback & Up Next Queue ───────────────────────────
var ServerPlayback = {
  state: 'paused',
  track_id: null,
  current_track: null,
  position_ms: 0,
  duration_ms: 0,
  volume: 80,
  shuffle: false,
  repeat: 'off',
  playing: false,
  outputTarget: 'browser', // 'browser' | 'server'
  remoteTargetName: null,  // Room or Chain name if selected
};

function toggleOutputTarget() {
  if (!canPerformProtectedAction()) {
    return;
  }
  showOutputSelectorModal();
}

function updateOutputRoutingBadge() {
  const badge=$('#np-target-badge');if(!badge)return;
  const local=ServerPlayback.outputTarget==='browser';
  const observed=qhOutputObservation;
  badge.className='badge '+(local?'format':'beta');
  badge.textContent=local?t('qh.output.browser'):observed.state==='selected'?t('qh.output.server')+': '+qhOutputLabel(observed.output):t(observed.state==='none'?'qh.output.unselected':'qh.output.unknown');
  badge.setAttribute('title',t(local?'qh.output.browser':'qh.output.selection_only')+(!local&&observed.state==='selected'?' '+observed.output.id:''));
  badge.setAttribute('aria-label',t('qh.output.title')+': '+badge.textContent);
}

let qhOutputRead=0,qhOutputBusy=false,qhOutputPreviousFocus=null,qhHandoffOutput=null;
function qhOutputMatches(value,kind,id){return !!value&&value.kind===kind&&value.id===id;}
// Server output selection is global; it is not a playback or acoustic-health signal.
let qhOutputObservation={state:'unknown',output:null},qhOutputObserveRead=0,qhOutputObserveFlight=null,qhOutputNamed=null;
function qhOutputValue(raw){
  if(!raw||!Object.hasOwn(raw,'output'))throw Error('Missing output');
  const value=raw.output;if(value===null)return null;
  if(!value||!['receiver','room_group','chain'].includes(value.kind)||typeof value.id!=='string'||!value.id.trim()||value.id.trim()!==value.id||value.id.length>512||value.id==='.'||value.id==='..'||/[\u0000-\u001f\u007f]/.test(value.id)||(value.kind!=='receiver'&&!qhValidTrackId(value.id)))throw Error('Invalid output');
  return {kind:value.kind,id:value.id};
}
function qhOutputLabel(value){
  if(qhOutputNamed&&qhOutputMatches(value,qhOutputNamed.kind,qhOutputNamed.id))return qhOutputNamed.name || qhOutputFallback(value);
  return qhOutputFallback(value);
}
function qhOutputFallback(value){
  return t(value.kind==='receiver'?'qh.output.receiver':value.kind==='room_group'?'qh.output.room':'qh.output.chain')+' · '+(value.id.length<=24?value.id:value.id.slice(0,12)+'…'+value.id.slice(-6));
}
function qhPublishOutput(value,known=true){
  qhOutputObservation={state:!known?'unknown':value===null?'none':'selected',output:known?value:null};
  if(!known||!value||!qhOutputMatches(value,qhOutputNamed?.kind,qhOutputNamed?.id))qhOutputNamed=null;
  ServerPlayback.remoteTargetName=ServerPlayback.outputTarget==='server'&&known&&value?qhOutputLabel(value):null;
  if(qhHandoffOutput&&(!known||!qhOutputMatches(value,qhHandoffOutput.kind,qhHandoffOutput.id))){qhHandoffOutput=null;const el=$('#qh-handoff-output');if(el){el.textContent=t('qh.output.required');if(typeof qhLocaleText==='function')qhLocaleText(el,'qh.output.required');}}
  updateOutputRoutingBadge();
}
function qhResetOutputObservation(){++qhOutputObserveRead;qhOutputObserveFlight=null;qhOutputNamed=null;qhHandoffOutput=null;qhPublishOutput(null,false);}
async function qhRefreshOutputObservation(){
  if(AuthSession.state!=='authenticated'||qhOutputBusy)return;
  const epoch=qhLibraryEpoch;if(qhOutputObserveFlight?.epoch===epoch)return qhOutputObserveFlight.promise;
  const read=++qhOutputObserveRead,flight={epoch};qhOutputObserveFlight=flight;
  const current=()=>qhLinkCurrent(epoch)&&read===qhOutputObserveRead&&!qhOutputBusy;
  flight.promise=(async()=>{try{const raw=await MichiAPI.getPlaybackOutput();if(current())qhPublishOutput(qhOutputValue(raw));}catch(_){if(current())qhPublishOutput(null,false);}finally{if(qhOutputObserveFlight===flight)qhOutputObserveFlight=null;}})();
  return flight.promise;
}
async function showOutputSelectorModal(forHandoff=false){
  if(!canPerformProtectedAction()||qhOutputBusy||qhHandoffBusy)return;
  closeOutputSelectorModal();const epoch=qhLibraryEpoch,read=++qhOutputRead,current=()=>qhLinkCurrent(epoch)&&read===qhOutputRead;
  qhOutputPreviousFocus=document.activeElement;
  const modal=document.createElement('div');modal.className='modal-overlay';modal.id='output-selector-modal';modal.setAttribute('role','dialog');modal.setAttribute('aria-modal','true');modal.setAttribute('aria-labelledby','qh-output-title');
  const card=document.createElement('div');card.className='modal qh-output-card';const title=document.createElement('h3');title.id='qh-output-title';qhLocaleText(title,'qh.output.title');const list=document.createElement('div');list.className='qh-output-list';qhLocaleText(list,'common.loading');list.setAttribute('aria-live','polite');
  const close=document.createElement('button');close.type='button';close.className='btn btn-ghost';qhLocaleText(close,'common.cancel');close.addEventListener('click',closeOutputSelectorModal);card.append(title,list,close);modal.append(card);document.body.append(modal);close.focus();
  try{
    const [rec,group,chain,out]=await Promise.all([MichiAPI.getReceivers(),MichiAPI.getRoomGroups(),MichiAPI.getChains(),MichiAPI.getPlaybackOutput()]);if(!current())return;
    if(!Array.isArray(rec?.receivers)||!Array.isArray(group?.groups)||!Array.isArray(chain?.chains)||!out||!Object.hasOwn(out,'output'))throw Error('Unconfirmed outputs');
    list.replaceChildren();
    const append=(label,meta,fn,selected)=>{const btn=document.createElement('button');btn.type='button';btn.className='qh-output-option';const copy=document.createElement('span'),name=document.createElement('strong'),sub=document.createElement('span');qhLocaleValue(name,label);qhLocaleValue(sub,meta);copy.append(name,sub);btn.append(copy);if(selected){btn.classList.add('selected');btn.setAttribute('aria-current','true');}btn.addEventListener('click',()=>{if(current()&&btn.isConnected&&!qhOutputBusy)fn();});list.append(btn);};
    if(!forHandoff)append(()=>t('qh.output.browser'),'',selectLocalBrowserOutput,ServerPlayback.outputTarget==='browser');
    const items=[...rec.receivers.filter(r=>qhRoomEligible(r)&&rec.receivers.filter(x=>x?.receiver_id===r.receiver_id).length===1).map(r=>({kind:'receiver',id:r.receiver_id,name:r.name,meta:()=>t(r.presence==='verified_online'?'qh.room.present':'qh.room.unverified')})),...group.groups.filter(g=>qhValidTrackId(g?.id)&&Array.isArray(g.receiver_ids)&&g.receiver_ids.length>0).map(g=>({kind:'room_group',id:g.id,name:g.name,meta:()=>t('qh.output.room')})),...chain.chains.filter(c=>qhValidTrackId(c?.id)).map(c=>({kind:'chain',id:c.id,name:c.name,meta:()=>t('qh.output.chain')}))];
    const keys=items.map(x=>x.kind+':'+x.id);for(const x of items){if(keys.filter(k=>k===x.kind+':'+x.id).length!==1)continue;append(x.name||x.id,x.meta,()=>selectServerOutputTarget(x.kind,x.id,x.name||x.id,forHandoff),(forHandoff||ServerPlayback.outputTarget==='server')&&qhOutputMatches(out.output,x.kind,x.id));}
    if(!list.children.length)qhLocaleText(list,'qh.output.none');
  }catch(_){if(current())qhLocaleText(list,'common.error');}
}
function closeOutputSelectorModal(){++qhOutputRead;const el=$('#output-selector-modal');if(el)el.remove();if(qhOutputPreviousFocus?.isConnected)qhOutputPreviousFocus.focus();qhOutputPreviousFocus=null;}
document.addEventListener('keydown',e=>{const modal=$('#output-selector-modal');if(!modal)return;if(e.key==='Escape'){e.preventDefault();if(!qhOutputBusy)closeOutputSelectorModal();return;}if(e.key!=='Tab')return;const buttons=Array.from(modal.querySelectorAll('button:not([disabled])'));if(!buttons.length)return;const first=buttons[0],last=buttons.at(-1),active=document.activeElement;if(!buttons.includes(active)||(e.shiftKey&&active===first)||(!e.shiftKey&&active===last)){e.preventDefault();(e.shiftKey?last:first).focus();}});
function selectLocalBrowserOutput(){if(!canPerformProtectedAction()||qhOutputBusy||qhHandoffBusy)return;if(ServerPlayback.outputTarget!=='browser'){if(typeof qhStopBrowserAudio==='function')qhStopBrowserAudio(false);State.currentTrack=null;if(typeof qhResetShellPlayer==='function')qhResetShellPlayer();}ServerPlayback.outputTarget='browser';if(typeof qhResetQueue==='function')qhResetQueue();ServerPlayback.remoteTargetName=null;updateOutputRoutingBadge();closeOutputSelectorModal();updatePlaybackControlsUI();updatePlayButtons();BrowserPlayback.renderQueue();showToast(t('qh.output.browser'),false,'qh.output.browser');}
async function selectServerOutputTarget(kind,id,name,forHandoff=false){
  if(!canPerformProtectedAction()||qhOutputBusy||qhHandoffBusy)return;try{qhOutputValue({output:{kind,id}});}catch(_){showToast(t('qh.room.unconfirmed'),true,'qh.room.unconfirmed');return;}
  const epoch=qhLibraryEpoch,read=qhOutputRead,current=()=>qhLinkCurrent(epoch)&&read===qhOutputRead;qhOutputBusy=true;++qhOutputObserveRead;qhOutputObserveFlight=null;
  const buttons=Array.from($('#output-selector-modal')?.querySelectorAll('button')||[]);buttons.forEach(b=>b.disabled=true);
  try{
    const receipt=await MichiAPI.setPlaybackOutput({kind,id});if(!current())return;
    if(receipt?.status!=='output_selected'||!qhOutputMatches(receipt.output,kind,id))throw Error('Unconfirmed output');
    const confirmed=await MichiAPI.getPlaybackOutput();if(!current())return;const value=qhOutputValue(confirmed);if(!qhOutputMatches(value,kind,id))throw Error('Output changed');
    qhOutputNamed={kind,id,name:typeof name==='string'&&name.trim()?name:null};
    if(forHandoff){qhHandoffOutput={kind,id};const el=$('#qh-handoff-output');if(el){if(typeof qhLocaleValue==='function')qhLocaleValue(el,typeof name==='string'&&name.trim()?name:()=>qhOutputFallback(value));else el.textContent=name||qhOutputFallback(value);}}
    else{if(typeof qhStopBrowserAudio==='function')qhStopBrowserAudio(false);qhHandoffOutput=null;const handoffOutput=$('#qh-handoff-output');if(handoffOutput)qhLocaleValue(handoffOutput,'');ServerPlayback.outputTarget='server';if(typeof qhResetQueue==='function')qhResetQueue();updatePlaybackControlsUI();}
    qhPublishOutput(value);
    closeOutputSelectorModal();if(!forHandoff){await loadCanonicalPlaybackState();if(qhLinkCurrent(epoch))await loadCanonicalQueue();}if(qhLinkCurrent(epoch))showToast(t('toast.saved'),false,'toast.saved');
  }catch(_){if(current()){qhPublishOutput(null,false);showToast(t('qh.room.unconfirmed'),true,'qh.room.unconfirmed');}}
  finally{if(qhLinkCurrent(epoch)){qhOutputBusy=false;buttons.forEach(b=>b.disabled=false);if(ServerPlayback.outputTarget==='server'||qhHandoffOutput)void qhRefreshOutputObservation();}}
}

const QH_AUDIO_EVENTS=Object.freeze(['timeupdate','loadedmetadata','durationchange','progress','volumechange','ended','error']);
function getAudio() {
  if (!State.audio) {
    State.audio = document.getElementById('audio-player');
    if (!State.audio) {
      State.audio = document.createElement('audio');
      State.audio.id = 'audio-player';
      document.body.appendChild(State.audio);
    }
    const audio=State.audio,generation=AuthSession.generation;
    const current=()=>AuthSession.state==='authenticated'&&generation===AuthSession.generation&&State.audio===audio&&ServerPlayback.outputTarget==='browser';
    audio.ontimeupdate=()=>{if(current())updatePlaybackProgress();};
    for(const event of ['loadedmetadata','durationchange','progress','volumechange'])audio['on'+event]=()=>{if(current()&&typeof qhTransportRefresh==='function')qhTransportRefresh();};
    audio.onended=()=>{if(current())onTrackEnd();};
    audio.onerror=()=>{if(current()&&audio.getAttribute('src'))showToast(t('common.error'),true,'common.error');};
  }
  return State.audio;
}

// A play promise belongs to its audio element, session, source and latest intent.
const qhBrowserPlayAttempts=new WeakMap();
async function qhRequestBrowserPlay(audio,report){
  const generation=AuthSession.generation,source=audio.src,token={};
  qhBrowserPlayAttempts.set(audio,token);
  const current=()=>qhBrowserPlayAttempts.get(audio)===token&&State.audio===audio&&AuthSession.state==='authenticated'&&AuthSession.generation===generation&&ServerPlayback.outputTarget==='browser'&&audio.src===source;
  try{await audio.play();}
  catch(error){if(current()&&error?.name!=='AbortError')report(error);}
  finally{if(qhBrowserPlayAttempts.get(audio)===token)qhBrowserPlayAttempts.delete(audio);}
}

function qhStopBrowserAudio(clearQueue=false) {
  qhInvalidateBroadcastPlayback();clearTimeout(_podcastProgressDebounce);_podcastProgressDebounce=null;
  State.currentPodcastEpisode=null;BrowserPlayback.currentTrack=null;BrowserPlayback.resetScrobbleState();
  if(clearQueue){BrowserPlayback.queue=[];BrowserPlayback.originalQueue=[];BrowserPlayback.currentIndex=-1;BrowserPlayback.shuffle=false;BrowserPlayback.repeat='off';}
  const audio=State.audio;
  if(audio){State.audio=null;for(const event of QH_AUDIO_EVENTS)audio['on'+event]=null;audio.pause();audio.removeAttribute('src');audio.load();if(audio.isConnected){const fresh=audio.cloneNode(false);fresh.volume=audio.volume;fresh.muted=audio.muted;audio.replaceWith(fresh);}}
}
function qhStartBrowserSource(){
  qhStopBrowserAudio(true);ServerPlayback.outputTarget='browser';qhResetQueue();
  State.currentTrack=null;qhResetShellPlayer();updatePlaybackControlsUI();BrowserPlayback.renderQueue();
}
// ── Browser Playback Authority State & Controller ──────────────
const BrowserPlayback = {
  queue: [],
  currentIndex: -1,
  originalQueue: [], // For un-shuffle restoration
  shuffle: false,
  repeat: 'off', // 'off' | 'all' | 'one'
  currentTrack: null,
  listenAccumulatorMs: 0,
  scrobbledForCurrentTrack: false,
  scrobbleInFlight: false,
  currentEventId: null,

  resetScrobbleState() {
    this.listenAccumulatorMs = 0;
    this.lastPositionMs = 0;
    this.scrobbledForCurrentTrack = false;
    this.scrobbleInFlight = false;
    this.currentEventId = generateUUID();
  },

  onTimeUpdate(currentMs) {
    if (AuthSession.state!=='authenticated'||ServerPlayback.outputTarget!=='browser'||!this.currentTrack) return;
    if (this.lastPositionMs > 0 && currentMs > this.lastPositionMs) {
      const delta = currentMs - this.lastPositionMs;
      if (delta < 5000) {
        this.listenAccumulatorMs += delta;
      }
    }
    this.lastPositionMs = currentMs;

    this.recordQualifyingPlay();
  },

  recordQualifyingPlay() {
    if(AuthSession.state!=='authenticated'||ServerPlayback.outputTarget!=='browser'||!this.currentTrack||this.scrobbledForCurrentTrack||this.scrobbleInFlight||!this.currentTrack.duration_ms)return;
    const threshold=Math.min(Math.floor(this.currentTrack.duration_ms/2),240000);
    if(this.listenAccumulatorMs<threshold)return;
    const trackId=this.currentTrack.id,eventId=this.currentEventId,generation=AuthSession.generation;
    const current=()=>AuthSession.state==='authenticated'&&generation===AuthSession.generation&&this.currentTrack?.id===trackId&&this.currentEventId===eventId;
    this.scrobbleInFlight=true;
    MichiAPI.recordPlay(trackId,Math.floor(this.listenAccumulatorMs),eventId).then(res=>{
      if(current()&&['ok','duplicate_skipped'].includes(res?.status)&&qhValidTrackId(res.id))this.scrobbledForCurrentTrack=true;
    }).catch(()=>{if(current())console.warn("Michi: play history submission unconfirmed");}).finally(()=>{if(current())this.scrobbleInFlight=false;});
  },

  addToQueue(track) {
    this.queue.push(track);
    this.originalQueue.push(track);
    this.renderQueue();
  },

  jumpToIndex(idx) {
    if (idx < 0 || idx >= this.queue.length) return;
    this.currentIndex = idx;
    this.playTrack(this.queue[idx]);
    this.renderQueue();
  },

  playTrack(track) {
    if(AuthSession.state!=='authenticated'||ServerPlayback.outputTarget!=='browser')return;
    qhStopBrowserAudio(false);
    this.currentTrack = track;
    this.resetScrobbleState();
    State.currentTrack = track;
    updateNowPlaying(track);
    updateMiniPlayer(track);

    const audio = getAudio();
    audio.src = MichiAPI.streamUrl(track.id);
    void qhRequestBrowserPlay(audio,()=>showToast(t('common.error'),true,'common.error'));
    updatePlaybackControlsUI();updatePlayButtons();
    this.renderQueue();
  },

  toggleShuffle() {
    this.shuffle = !this.shuffle;
    if (this.shuffle) {
      // Fisher-Yates shuffle preserving currently playing item at head if present
      const curItem = this.currentIndex >= 0 ? this.queue[this.currentIndex] : null;
      const remaining = this.queue.filter((_, i) => i !== this.currentIndex);
      for (let i = remaining.length - 1; i > 0; i--) {
        const j = Math.floor(Math.random() * (i + 1));
        const temp = remaining[i];
        remaining[i] = remaining[j];
        remaining[j] = temp;
      }
      this.queue = curItem ? [curItem, ...remaining] : remaining;
      this.currentIndex = curItem ? 0 : -1;
    } else {
      // Restore original queue order
      const curItem = this.currentIndex >= 0 ? this.queue[this.currentIndex] : null;
      this.queue = [...this.originalQueue];
      this.currentIndex = curItem ? this.queue.findIndex(t => t.id === curItem.id) : -1;
    }
    updatePlaybackControlsUI();
    this.renderQueue();
    showToast(t('qh.ui.shuffle')+': '+t(this.shuffle?'qh.settings.on':'qh.settings.off'),false,['qh.ui.shuffle',this.shuffle?'qh.settings.on':'qh.settings.off']);
  },

  toggleRepeat() {
    if (this.repeat === 'off') this.repeat = 'all';
    else if (this.repeat === 'all') this.repeat = 'one';
    else this.repeat = 'off';
    updatePlaybackControlsUI();
    showToast(t('qh.ui.repeat')+': '+t(({one:'qh.queue.repeat_one',all:'qh.queue.repeat_all',off:'qh.settings.off'})[this.repeat]||'qh.service.unknown'),false,['qh.ui.repeat',({one:'qh.queue.repeat_one',all:'qh.queue.repeat_all',off:'qh.settings.off'})[this.repeat]||'qh.service.unknown']);
  },

  onTrackEnded() {
    if(AuthSession.state!=='authenticated'||ServerPlayback.outputTarget!=='browser'||!this.currentTrack)return;
    this.recordQualifyingPlay();

    if (this.repeat === 'one') {
      const audio = getAudio();
      audio.currentTime = 0;
      void qhRequestBrowserPlay(audio,err=>console.warn('Audio replay failed:',err));
      return;
    }

    if (this.queue.length > 0 && this.currentIndex + 1 < this.queue.length) {
      this.jumpToIndex(this.currentIndex + 1);
    } else if (this.repeat === 'all' && this.queue.length > 0) {
      this.jumpToIndex(0);
    } else {
      showToast(t('toast.track_ended'),false,'toast.track_ended');
      updatePlayButtons();
    }
  },

  renderQueue() {
    const authorityLabel = $('#queue-authority-label');
    if (authorityLabel) authorityLabel.textContent = t('qh.ui.browser_queue')+' ('+this.queue.length+')';
    renderQueue(this.queue, this.currentIndex);
  }
};

window.BrowserPlayback = BrowserPlayback;

async function playTrack(idx) { return qhPlayTrack(State.tracks[idx],State.tracks); }
async function qhPlayTrack(t,tracks) {
  if(!canPerformProtectedAction()||!qhValidTrackId(t?.id)||!Array.isArray(tracks)||!tracks.some(item=>item.id===t.id))return;

  if (ServerPlayback.outputTarget === 'browser') {
    if (BrowserPlayback.queue.length === 0 || !BrowserPlayback.queue.some(item => item.id === t.id)) {
      BrowserPlayback.queue = [...tracks];
      BrowserPlayback.originalQueue = [...tracks];
    }
    BrowserPlayback.jumpToIndex(BrowserPlayback.queue.findIndex(item => item.id === t.id));
    return;
  }

  if (!canPerformProtectedAction()) {
    return;
  }

  // Canonical server playback
  const epoch=qhLibraryEpoch,authority=qhQueueAuthority;
  const current=()=>qhLinkCurrent(epoch)&&authority===qhQueueAuthority&&ServerPlayback.outputTarget==='server';
  try {
    await MichiAPI.playbackControl({
      command: 'play',
      track_id: t.id,
      position_ms: 0
    });
    if(!current())return;
    await loadCanonicalPlaybackState();
    if(current())await loadCanonicalQueue();
  } catch (err) {
    if(!current())return;
    showToast(t('common.error'),true,'common.error');
    if (err.message && err.message.includes('NO_OUTPUT_SELECTED')) {
      showOutputSelectorModal();
    }
  }
}

async function playPause() {
  if(!canPerformProtectedAction())return;
  if (ServerPlayback.outputTarget === 'browser') {
    if (!qhCanTogglePlayback()) return;
    const audio = getAudio();
    if (audio.paused) {
      if (!audio.src && State.currentTrack) {
        const track=State.currentTrack;
        const queue=BrowserPlayback.queue.some(item=>item.id===track.id)?BrowserPlayback.queue:[track];
        if(qhValidTrackId(track.id)){qhPlayTrack(track,queue);return;}
      }
      if (!audio.src && !State.currentTrack && Array.isArray(BrowserPlayback.queue) && BrowserPlayback.queue.length) {
        const idx = BrowserPlayback.currentIndex >= 0 && qhValidTrackId(BrowserPlayback.queue[BrowserPlayback.currentIndex]?.id)
          ? BrowserPlayback.currentIndex
          : BrowserPlayback.queue.findIndex(item => qhValidTrackId(item?.id));
        if (idx >= 0) { BrowserPlayback.jumpToIndex(idx); return; }
      }
      void qhRequestBrowserPlay(audio,err=>console.warn('Browser audio resume failed:',err));
    } else {
      qhBrowserPlayAttempts.delete(audio);audio.pause();
    }
    updatePlayButtons();
    return;
  }

  if (!canPerformProtectedAction()) {
    return;
  }

  // Canonical server toggle
  if(ServerPlayback.playing===null){showToast(t('qh.service.unknown'),true,'qh.service.unknown');return;}
  const epoch=qhLibraryEpoch,authority=qhQueueAuthority;
  const current=()=>qhLinkCurrent(epoch)&&authority===qhQueueAuthority&&ServerPlayback.outputTarget==='server';
  try {
    await MichiAPI.playbackControl({ command: 'toggle' });
    if(current())await loadCanonicalPlaybackState();
  } catch (err) {
    if(!current())return;
    showToast(t('common.error'),true,'common.error');
    if (err.message && err.message.includes('NO_OUTPUT_SELECTED')) {
      showOutputSelectorModal();
    }
  }
}

let qhRemoteModeWrite=null;
async function toggleShuffle() {
  if(!canPerformProtectedAction())return;
  if (ServerPlayback.outputTarget === 'browser') {
    BrowserPlayback.toggleShuffle();
    return;
  }
  if (!canPerformProtectedAction()) {
    return;
  }
  if(qhRemoteModeWrite)return;
  const operation={};qhRemoteModeWrite=operation;
  const epoch=qhLibraryEpoch,authority=qhQueueAuthority;
  const current=()=>qhRemoteModeWrite===operation&&qhLinkCurrent(epoch)&&authority===qhQueueAuthority&&ServerPlayback.outputTarget==='server';
  try {
    if(typeof ServerPlayback.shuffle!=='boolean')throw Error('Unconfirmed shuffle');
    var nextVal = !ServerPlayback.shuffle;
    var resp = await MichiAPI.playbackControl({ command: 'shuffle', value: nextVal });
    if(!current())return;
    if(typeof resp?.shuffle!=='boolean')throw Error('Unconfirmed shuffle');
    ++qhPlaybackStateRead;
    ServerPlayback.shuffle = resp.shuffle;
    updatePlaybackControlsUI();
    showToast(t('qh.ui.shuffle')+': '+t(ServerPlayback.shuffle?'qh.settings.on':'qh.settings.off'),false,['qh.ui.shuffle',ServerPlayback.shuffle?'qh.settings.on':'qh.settings.off']);
  } catch (e) {
    if(current())showToast(t('common.error'),true,'common.error');
  } finally {if(qhRemoteModeWrite===operation)qhRemoteModeWrite=null;}
}

async function toggleRepeat() {
  if(!canPerformProtectedAction())return;
  if (ServerPlayback.outputTarget === 'browser') {
    BrowserPlayback.toggleRepeat();
    return;
  }
  if (!canPerformProtectedAction()) {
    return;
  }
  if(qhRemoteModeWrite)return;
  const operation={};qhRemoteModeWrite=operation;
  const epoch=qhLibraryEpoch,authority=qhQueueAuthority;
  const current=()=>qhRemoteModeWrite===operation&&qhLinkCurrent(epoch)&&authority===qhQueueAuthority&&ServerPlayback.outputTarget==='server';
  try {
    if(!['off','all','one'].includes(ServerPlayback.repeat))throw Error('Unconfirmed repeat');
    var nextMode = 'off';
    if (ServerPlayback.repeat === 'off') nextMode = 'all';
    else if (ServerPlayback.repeat === 'all') nextMode = 'one';
    else nextMode = 'off';

    var resp = await MichiAPI.playbackControl({ command: 'repeat', value: nextMode });
    if(!current())return;
    if(!['off','all','one'].includes(resp?.repeat))throw Error('Unconfirmed repeat');
    ++qhPlaybackStateRead;
    ServerPlayback.repeat = resp.repeat;
    updatePlaybackControlsUI();
    showToast(t('qh.ui.repeat')+': '+t(({one:'qh.queue.repeat_one',all:'qh.queue.repeat_all',off:'qh.settings.off'})[ServerPlayback.repeat]||'qh.service.unknown'),false,['qh.ui.repeat',({one:'qh.queue.repeat_one',all:'qh.queue.repeat_all',off:'qh.settings.off'})[ServerPlayback.repeat]||'qh.service.unknown']);
  } catch (e) {
    if(current())showToast(t('common.error'),true,'common.error');
  } finally {if(qhRemoteModeWrite===operation)qhRemoteModeWrite=null;}
}

function updatePlaybackControlsUI() {
  var shuffleBtn = $('#btn-shuffle');
  var repeatBtn = $('#btn-repeat');
  var isBrowser = ServerPlayback.outputTarget === 'browser';

  var sourceOnly=isBrowser&&!!State.currentTrack&&qhSyntheticTracks.has(State.currentTrack);
  var isShuffle = isBrowser ? BrowserPlayback.shuffle : ServerPlayback.shuffle;
  var repeatVal = isBrowser ? BrowserPlayback.repeat : ServerPlayback.repeat;

  if (shuffleBtn) {
    shuffleBtn.disabled=sourceOnly||AuthSession.state!=='authenticated'||(!isBrowser&&typeof isShuffle!=='boolean');
    shuffleBtn.style.color = isShuffle ? 'var(--primary)' : 'var(--text-3)';
    shuffleBtn.setAttribute('aria-pressed',String(isShuffle===true));
  }
  if (repeatBtn) {
    repeatBtn.disabled=sourceOnly||AuthSession.state!=='authenticated'||(!isBrowser&&!['off','one','all'].includes(repeatVal));
    repeatBtn.style.color = (repeatVal && repeatVal !== 'off') ? 'var(--primary)' : 'var(--text-3)';
    repeatBtn.setAttribute('aria-pressed',String(repeatVal==='one'||repeatVal==='all'));
    const label=t('qh.ui.repeat')+': '+t(repeatVal==='one'?'qh.queue.repeat_one':repeatVal==='all'?'qh.queue.repeat_all':repeatVal==='off'?'qh.ui.disabled':'qh.service.unknown');
    repeatBtn.setAttribute('aria-label',label);repeatBtn.title=label;
  }
  updateOutputRoutingBadge();
  if(typeof qhTransportRefresh==='function')qhTransportRefresh();
}

async function addToQueue(idx){return qhAddToQueue(State.tracks[idx]);}
async function qhAddToQueue(t) {
  if(!canPerformProtectedAction()||!qhValidTrackId(t?.id))return;

  if (ServerPlayback.outputTarget === 'browser') {
    BrowserPlayback.addToQueue(t);
    showToast(qhTrackFallback('qh.queue.added'),false,'qh.queue.added');
    return;
  }

  if (!canPerformProtectedAction()) {
    return;
  }

  if(qhQueueBusy)return;
  const operation={};qhQueueBusy=operation;
  const epoch=qhLibraryEpoch,authority=qhQueueAuthority,current=()=>epoch===qhLibraryEpoch&&authority===qhQueueAuthority&&qhQueueBusy===operation&&AuthSession.state==='authenticated'&&ServerPlayback.outputTarget==='server';
  try {
    const observed=qhQueueDecode(await MichiAPI.queue());if(!current())return;
    const pre=observed.version!==undefined?{queue_id:observed.id,expected_queue_version:observed.version,server_boot_id:observed.boot}:undefined;
    const receipt=pre?await MichiAPI.addQueueItems([t.id],undefined,pre):await MichiAPI.addQueueItems([t.id]);if(!current())return;
    if(receipt?.status!=='ok'||receipt.added!==1||receipt.queue_id!==observed.id)throw Error('Unconfirmed queue addition');
    const confirmed=await loadCanonicalQueue();if(!current())return;
    const revisioned=!!pre||qhQueueSnapshot?.version!==undefined||['server_boot_id','queue_version','added_item_ids'].some(k=>Object.hasOwn(receipt,k));
    const itemId=Array.isArray(receipt.added_item_ids)&&receipt.added_item_ids.length===1?receipt.added_item_ids[0]:null;
    const exact=!revisioned||(!!pre&&receipt.server_boot_id===pre.server_boot_id&&qhQueueSnapshot?.boot===receipt.server_boot_id&&Number.isSafeInteger(receipt.queue_version)&&receipt.queue_version>pre.expected_queue_version&&qhQueueSnapshot.version>=receipt.queue_version&&qhValidTrackId(itemId));
    const added=confirmed&&exact&&qhQueueSnapshot?.id===observed.id&&qhQueueSnapshot.items.some(item=>item.track_id===t.id&&!observed.items.some(old=>old.id===item.id)&&(!revisioned||item.id===itemId));
    showToast(qhTrackFallback(added?'qh.queue.added':'qh.queue.unavailable'),!added,added?'qh.queue.added':'qh.queue.unavailable');
  } catch (e) {
    if(current()){await loadCanonicalQueue();if(current())showToast(qhTrackFallback('common.error'),true,'common.error');}
  }finally{if(qhQueueBusy===operation)qhQueueBusy=null;}
}

// Queue observation is scoped to a session, output authority and exact read generation.
let qhQueueRead=0,qhQueueSnapshot=null,qhQueueBusy=null,qhQueueRender=0,qhQueueAuthority=0;
function qhQueueDecode(raw){
  if(!qhValidTrackId(raw?.queue_id)||!Array.isArray(raw.items)||raw.items_count!==raw.items.length||raw.items.some(x=>!qhValidTrackId(x?.id)||!qhValidTrackId(x?.track_id)||!Number.isSafeInteger(x.position)||x.position<0)||new Set(raw.items.map(x=>x.id)).size!==raw.items.length||raw.items.some((x,i)=>i>0&&x.position<=raw.items[i-1].position))throw Error('Invalid queue');
  const index=raw.current_index;
  if(index!==null&&(!Number.isSafeInteger(index)||index<0||index>=raw.items.length||raw.items[index].track_id!==raw.current_track_id))throw Error('Invalid current index');
  const revisionFields=['queue_version','server_boot_id','queue_degraded','current_item_id'];
  const versioned=revisionFields.some(k=>Object.hasOwn(raw,k));
  if(versioned&&(!Number.isSafeInteger(raw.queue_version)||raw.queue_version<0||!qhValidTrackId(raw.server_boot_id)||raw.queue_degraded!==false||raw.current_item_id!==(index===null?null:raw.items[index].id)))throw Error('Invalid or degraded versioned queue');
  return {id:raw.queue_id,items:raw.items.map(x=>({id:x.id,track_id:x.track_id,position:x.position})),index,...(versioned?{version:raw.queue_version,boot:raw.server_boot_id}:{})};
}
function qhQueueSame(a,b){return !!a&&!!b&&a.id===b.id&&a.version===b.version&&a.boot===b.boot&&a.items.length===b.items.length&&a.items.every((x,i)=>x.id===b.items[i].id&&x.track_id===b.items[i].track_id&&x.position===b.items[i].position);}
function qhQueueMessage(key,retry=false){
  ++qhQueueRender;const c=$('#queue-content');if(!c)return;if(typeof qhTransportRefresh==='function')qhTransportRefresh();c.replaceChildren();const p=document.createElement('p');p.className='queue-empty';p.setAttribute('role','status');p.textContent=key?t(key):'';if(key)p.dataset.i18n=key;c.append(p);
  if(retry){const b=document.createElement('button');b.type='button';b.className='btn btn-ghost';b.dataset.i18n='common.retry';b.textContent=t('common.retry');b.addEventListener('click',loadCanonicalQueue);c.append(b);}
}
function qhResetQueue(){if(typeof qhRemoteModeWrite!=='undefined')qhRemoteModeWrite=null;++qhQueueAuthority;++qhQueueRead;qhQueueBusy=null;qhQueueSnapshot=null;State.queue=[];const label=$('#queue-authority-label');if(label)label.textContent='—';qhQueueMessage(AuthSession.state==='authenticated'?'common.loading':null);}
async function loadCanonicalQueue(){
  const read=++qhQueueRead,epoch=qhLibraryEpoch;
  if(AuthSession.state!=='authenticated'){qhResetQueue();return false;}
  if(ServerPlayback.outputTarget==='browser'){qhQueueSnapshot=null;BrowserPlayback.renderQueue();return true;}
  const current=()=>epoch===qhLibraryEpoch&&read===qhQueueRead&&AuthSession.state==='authenticated'&&ServerPlayback.outputTarget==='server';
  try{const snapshot=qhQueueDecode(await MichiAPI.queue());if(!current())return false;qhQueueSnapshot=snapshot;State.queue=snapshot.items;const label=$('#queue-authority-label');if(label)label.textContent=t('qh.queue.server')+' ('+snapshot.items.length+')';renderQueue(snapshot.items,snapshot.index);return true;}
  catch(_){if(current()){qhQueueSnapshot=null;State.queue=[];const label=$('#queue-authority-label');if(label)qhLocaleBind(label,'textContent',()=>t('qh.queue.server')+' (—)');qhQueueMessage('qh.queue.unavailable',true);}return false;}
}
function qhQueueTrackName(item,mode){const id=mode==='browser'?item.id:item.track_id;const track=mode==='browser'?item:(State.tracks?.find(x=>x.id===id)||State.allTracks?.find(x=>x.id===id));return typeof track?.title==='string'&&track.title.trim()?track.title:id||'—';}
function renderQueue(items,currentIndex){
  const c=$('#queue-content');if(!c)return;if(typeof qhTransportRefresh==='function')qhTransportRefresh();const render=++qhQueueRender,epoch=qhLibraryEpoch,mode=ServerPlayback.outputTarget,snapshot=qhQueueSnapshot;
  const focused=c.contains(document.activeElement)?document.activeElement?.dataset?.qhQueueKey:null;
  c.replaceChildren();if(!Array.isArray(items)||!items.length){qhQueueMessage('queue_empty');return;}
  items.forEach((item,idx)=>{const id=mode==='browser'?item.id:item.track_id, key=(mode==='browser'?idx+':'+id:item.id);const row=document.createElement('div');row.className='queue-item qh-queue-row'+(idx===currentIndex?' active':'');const name=document.createElement('span');name.className='qh-queue-name';name.textContent=qhQueueTrackName(item,mode);row.append(name);
    if(idx===currentIndex){row.setAttribute('aria-current','true');const state=document.createElement('small');state.textContent=t('qh.queue.current');state.className='qh-queue-current';row.append(state);}
    const b=document.createElement('button');b.type='button';b.className='btn btn-ghost qh-queue-jump';b.textContent=t('qh.queue.jump');b.setAttribute('aria-label',t('qh.queue.jump')+': '+name.textContent);b.dataset.qhQueueKey=key;
    b.addEventListener('click',()=>{if(!b.isConnected||render!==qhQueueRender||epoch!==qhLibraryEpoch||mode!==ServerPlayback.outputTarget||!qhValidTrackId(id))return;void jumpToQueueItem(idx,mode==='browser'?id:snapshot);});row.append(b);c.append(row);if(focused===key)b.focus();});
}
function qhRelabelQueue(){if(AuthSession.state!=='authenticated')return;if(ServerPlayback.outputTarget==='browser')BrowserPlayback.renderQueue();else if(qhQueueSnapshot){const label=$('#queue-authority-label');if(label)label.textContent=t('qh.queue.server')+' ('+qhQueueSnapshot.items.length+')';renderQueue(qhQueueSnapshot.items,qhQueueSnapshot.index);}}
async function jumpToQueueItem(pos,expected,expectedIndex){
  if(!canPerformProtectedAction()||qhQueueBusy||!Number.isSafeInteger(pos)||pos<0)return false;
  const mode=ServerPlayback.outputTarget,epoch=qhLibraryEpoch,authority=qhQueueAuthority,current=()=>epoch===qhLibraryEpoch&&authority===qhQueueAuthority&&AuthSession.state==='authenticated'&&ServerPlayback.outputTarget===mode;
  if(mode==='browser'){const item=BrowserPlayback.queue[pos];if(!qhValidTrackId(item?.id)||(expected!==undefined&&item.id!==expected))return false;BrowserPlayback.jumpToIndex(pos);return true;}
  const observed=expected||qhQueueSnapshot;if(!observed?.items[pos])return false;
  const operation={};qhQueueBusy=operation;
  try{const fresh=qhQueueDecode(await MichiAPI.queue());if(!current())return false;if(!qhQueueSame(observed,fresh)||(expectedIndex!==undefined&&fresh.index!==expectedIndex)){await loadCanonicalQueue();if(current())showToast(t('qh.queue.changed'),true,'qh.queue.changed');return false;}
    const versioned=fresh.version!==undefined;
    const receipt=versioned?await MichiAPI.jumpQueue(pos,fresh.id,{queue_item_id:fresh.items[pos].id,expected_queue_version:fresh.version,server_boot_id:fresh.boot}):await MichiAPI.jumpQueue(pos);
    if(!current())return false;
    if(versioned&&(receipt?.status!=='ok'||receipt.queue_id!==fresh.id||receipt.queue_item_id!==fresh.items[pos].id||receipt.track_id!==fresh.items[pos].track_id||receipt.server_boot_id!==fresh.boot||!Number.isSafeInteger(receipt.queue_version)||receipt.queue_version<=fresh.version))throw Error('Unconfirmed queue jump');const confirmed=await loadCanonicalQueue();if(!current()||!confirmed)return false;if(versioned&&(qhQueueSnapshot?.id!==fresh.id||qhQueueSnapshot.boot!==fresh.boot||qhQueueSnapshot.version<receipt.queue_version||qhQueueSnapshot.items[qhQueueSnapshot.index]?.id!==fresh.items[pos].id)){showToast(t('qh.queue.changed'),true,'qh.queue.changed');return false;}await loadCanonicalPlaybackState();return current();
  }catch(_){if(current())showToast(t('common.error'),true,'common.error');return false;}finally{if(qhQueueBusy===operation)qhQueueBusy=null;}
}

let qhPlaybackStateRead=0;
function qhPlaybackObservation(st){
  if(!st||!['playing','paused','stopped'].includes(st.state)||typeof st.playing!=='boolean'||st.playing!==(st.state==='playing'))return false;
  if(!Number.isSafeInteger(st.position_ms)||st.position_ms<0||!(st.duration_ms===null||Number.isSafeInteger(st.duration_ms)&&st.duration_ms>=0))return false;
  if(st.track_id===null)return st.current_track===null&&st.playing===false;
  return qhValidTrackId(st.track_id)&&st.current_track?.id===st.track_id;
}
function qhPlaybackUnknown(){
  Object.assign(ServerPlayback,{state:'unknown',playing:null,track_id:null,current_track:null,position_ms:0,duration_ms:0,volume:null,shuffle:null,repeat:null});
  if(ServerPlayback.outputTarget==='server'){
    State.currentTrack=null;if(typeof qhResetShellPlayer==='function')qhResetShellPlayer();
    for(const id of ['#np-title','#minibar-title']){const el=$(id);if(el)el.textContent=t('qh.service.unknown');}
  }
  updatePlaybackControlsUI();updatePlayButtons();
}
async function loadCanonicalPlaybackState() {
  if(AuthSession.state!=='authenticated')return;
  const epoch=qhLibraryEpoch,read=++qhPlaybackStateRead,mode=ServerPlayback.outputTarget;
  const authority=typeof qhQueueAuthority==='number'?qhQueueAuthority:null;
  const current=()=>qhLinkCurrent(epoch)&&read===qhPlaybackStateRead&&ServerPlayback.outputTarget===mode&&(authority===null||authority===qhQueueAuthority);
  if(mode==='server'||qhHandoffOutput)void qhRefreshOutputObservation();
  try{
    const st=await MichiAPI.playbackState();if(!current())return;
    if(!qhPlaybackObservation(st)){qhPlaybackUnknown();return;}
    Object.assign(ServerPlayback,{state:st.state,playing:st.playing,track_id:st.track_id,current_track:st.current_track,position_ms:st.position_ms,duration_ms:st.duration_ms,volume:Number.isFinite(st.volume)&&st.volume>=0&&st.volume<=100?st.volume:null,shuffle:typeof st.shuffle==='boolean'?st.shuffle:null,repeat:['off','one','all'].includes(st.repeat)?st.repeat:null});
    if(mode==='server'){
      if(st.current_track){State.currentTrack=st.current_track;updateNowPlaying(st.current_track);updateMiniPlayer(st.current_track);}
      else{State.currentTrack=null;ServerPlayback.position_ms=0;ServerPlayback.duration_ms=0;if(typeof qhResetShellPlayer==='function')qhResetShellPlayer();}
    }
    updatePlaybackControlsUI();updatePlayButtons();updatePlaybackProgress();
  }catch(_){if(current())qhPlaybackUnknown();}
}

function onTrackEnd() {
  if(AuthSession.state!=='authenticated'||ServerPlayback.outputTarget!=='browser')return;
  clearTimeout(_podcastProgressDebounce);_podcastProgressDebounce=null;
  if (State.currentPodcastEpisode && State.currentPodcastEpisode.id) {
    var epId = State.currentPodcastEpisode.id;
    var audio = getAudio();
    var posMs = audio ? Math.floor(audio.currentTime * 1000) : 0;
    MichiAPI.updateEpisode(epId, posMs, true).catch(function(err) {
      console.warn('Failed to update podcast episode progress on track end:', err);
    });
    State.currentPodcastEpisode = null;
    showToast(t('toast.track_ended'),false,'toast.track_ended');
    return;
  }

  if (ServerPlayback.outputTarget === 'browser') {
    BrowserPlayback.onTrackEnded();
    return;
  }

  showToast(t('toast.track_ended'),false,'toast.track_ended');
}

var _podcastProgressDebounce = null;
function updatePlaybackProgress() {
  if(AuthSession.state!=='authenticated')return;
  if (ServerPlayback.outputTarget === 'server') {
    const pct = ServerPlayback.duration_ms>0?Math.max(0,Math.min(100,ServerPlayback.position_ms/ServerPlayback.duration_ms*100)):0;
    const fill1 = $('#np-progress-fill');
    const fill2 = $('#mini-progress-fill');
    if (fill1) fill1.style.width = pct + '%';
    if (fill2) fill2.style.width = pct + '%';

    const cur = $('#np-current');
    if (cur) cur.textContent = fmtDur(ServerPlayback.position_ms);
    const duration=$('#np-duration');if(duration)duration.textContent=ServerPlayback.track_id===null?'--:--':fmtDur(ServerPlayback.duration_ms);
    if(typeof qhTransportRefresh==='function')qhTransportRefresh();
    return;
  }

  const audio = getAudio();
  if (!audio || !Number.isFinite(audio.duration)||audio.duration<=0){if(typeof qhTransportRefresh==='function')qhTransportRefresh();return;}

  const currentMs = Math.floor(audio.currentTime * 1000);
  BrowserPlayback.onTimeUpdate(currentMs);

  const pct = Math.max(0,Math.min(100,(audio.currentTime / audio.duration) * 100));
  const fill1 = $('#np-progress-fill');
  const fill2 = $('#mini-progress-fill');
  if (fill1) fill1.style.width = pct + '%';
  if (fill2) fill2.style.width = pct + '%';

  const cur = $('#np-current');
  if (cur) cur.textContent = fmtDur(audio.currentTime * 1000);
  if(typeof qhTransportRefresh==='function')qhTransportRefresh();

  if (State.currentPodcastEpisode && State.currentPodcastEpisode.id) {
    if (!_podcastProgressDebounce) {
      const episode=State.currentPodcastEpisode,generation=AuthSession.generation;
      _podcastProgressDebounce = setTimeout(function() {
        _podcastProgressDebounce = null;
        if (AuthSession.state==='authenticated'&&generation===AuthSession.generation&&ServerPlayback.outputTarget==='browser'&&State.currentPodcastEpisode===episode&&State.audio===audio) {
          MichiAPI.updateEpisode(
            State.currentPodcastEpisode.id,
            Math.floor(audio.currentTime * 1000),
            false
          ).catch(function(err) {
            console.warn('Failed to persist periodic podcast episode progress:', err);
          });
        }
      }, 5000);
    }
  }
}

function qhCanTogglePlayback() {
  if (AuthSession.state !== 'authenticated') return false;
  if (ServerPlayback.outputTarget === 'server') {
    if (ServerPlayback.playing === null) return false;
    if (ServerPlayback.playing) return true;
    if (ServerPlayback.track_id || ServerPlayback.current_track) return true;
    if (qhQueueSnapshot && Array.isArray(qhQueueSnapshot.items)) return qhQueueSnapshot.items.length > 0;
    return true;
  }
  const a = State.audio;
  if (a && a.paused === false) return true;
  if (a && (a.getAttribute?.('src') || a.src)) return true;
  if (State.currentTrack && (qhValidTrackId(State.currentTrack.id) || qhSyntheticTracks.has(State.currentTrack))) return true;
  if (Array.isArray(BrowserPlayback.queue) && BrowserPlayback.queue.some(item => qhValidTrackId(item?.id))) return true;
  return false;
}

function updatePlayButtons() {
  const isPlaying = ServerPlayback.outputTarget === 'server'
    ? ServerPlayback.playing
    : State.audio?.paused===false;
  const canToggle = qhCanTogglePlayback();

  const playBtns = $$('[data-play-icon]');
  playBtns.forEach(btn => {
    btn.innerHTML = isPlaying===null?fluentIcon('question'):isPlaying?fluentIcon('pause'):fluentIcon('play');
    const key=isPlaying===null?'qh.service.unknown':isPlaying?'qh.player.pause':'common.play';
    const label=t(key);btn.setAttribute('aria-label',label);btn.dataset.i18nLabel=key;btn.title=label;
    btn.disabled=!canToggle;
  });
  $$('#page-dashboard [data-qh-click="play-pause"]').forEach(btn => {
    btn.disabled = !canToggle;
  });
}

const qhSyntheticTracks=new WeakMap();
function qhSetBroadcastTrack(kind,id){
  State.currentPodcastEpisode=kind==='podcast'?{id}:null;
  State.currentTrack=kind==='podcast'?{title:'Podcast Episode (This Browser)',artist:'Podcast',id,duration_ms:0}:{title:'Radio Stream (This Browser)',artist:'Broadcast',id,duration_ms:0};
  qhSyntheticTracks.set(State.currentTrack,kind);
}
function qhTrackTitle(track){const kind=qhSyntheticTracks.get(track);return kind?t('qh.source.'+kind+'_title'):track.title||t('qh.ui.unknown_title');}
function qhTrackArtist(track){const kind=qhSyntheticTracks.get(track);return kind?t('qh.source.'+kind+'_artist'):track.artist||t('qh.ui.unknown_artist');}
function updateNowPlaying(track) {
  if (!track) return;
  const cover = $('#np-cover');
  if (cover) {
    cover.innerHTML = track.artwork_id
      ? '<img class="michi-artwork" src="/api/v1/artwork/' + encodeURIComponent(track.artwork_id) + '" alt="">'
      : fluentIcon('streaming');
  }
  const title = $('#np-title');
  const artist = $('#np-artist');
  if (title) title.textContent = qhTrackTitle(track);
  if (artist) artist.textContent = qhTrackArtist(track) + (track.album ? ' — ' + track.album : '');
  const fmt = $('#np-format-badge');
  if (fmt) {
    if (track.format) {
      fmt.style.display = 'inline-block';
      fmt.className = 'badge format';
      fmt.setAttribute('data-format', (track.format || '').toLowerCase());
      fmt.textContent = track.format;
    } else {
      fmt.style.display = 'none';
    }
  }
  const src = $('#np-source-badge');
  if (src) {
    src.style.display = 'inline-block';
    src.className = 'badge stable';
    src.textContent = track.album ? t('qh.legacy.album') : t('qh.music.song');
  }
  const dur = $('#np-duration');
  if (dur) dur.textContent = fmtDur(track.duration_ms);
}

function updateMiniPlayer(track) {
  const mp = $('#mini-player');
  if (!mp) return;
  mp.classList.remove('hidden');
  const cover = $('#minibar-cover');
  if (cover) {
    cover.innerHTML = track.artwork_id
      ? '<img class="michi-artwork" src="/api/v1/artwork/' + encodeURIComponent(track.artwork_id) + '" alt="">'
      : fluentIcon('streaming');
  }
  const title = $('#minibar-title');
  const artist = $('#minibar-artist');
  if (title) title.textContent = qhTrackTitle(track);
  if (artist) artist.textContent = qhTrackArtist(track);
  qhRenderShell();
}

// K18 transport: relative navigation is a UI projection of the confirmed queue.
// Browser seek/volume are local media controls, never a remote write or handoff.
const qhTransportIntents=new WeakMap();
const qhTransportEditing=new WeakSet();
function qhTransportTarget(delta){
  if(AuthSession.state!=='authenticated'||![-1,1].includes(delta)||qhQueueBusy||qhHandoffBusy||qhOutputBusy)return null;
  if(ServerPlayback.outputTarget==='browser'){
    const index=BrowserPlayback.currentIndex,items=BrowserPlayback.queue,track=BrowserPlayback.currentTrack;
    if(!Number.isSafeInteger(index)||index<0||!track||items[index]?.id!==track.id||State.currentTrack?.id!==track.id)return null;
    const pos=index+delta,item=items[pos];return qhValidTrackId(item?.id)?{pos,expected:item.id}:null;
  }
  const q=qhQueueSnapshot;
  if(!q||q.version===undefined||ServerPlayback.playing===null||!Number.isSafeInteger(q.index)||q.items[q.index]?.track_id!==ServerPlayback.track_id)return null;
  const pos=q.index+delta;return q.items[pos]?{pos,expected:q,index:q.index}:null;
}
function qhTransportAudio(){
  const a=State.audio,track=State.currentTrack;
  if(AuthSession.state!=='authenticated'||ServerPlayback.outputTarget!=='browser'||qhHandoffBusy||qhOutputBusy||!a||!track||!a.getAttribute?.('src'))return null;
  return {audio:a,track,generation:AuthSession.generation,epoch:qhLibraryEpoch,src:a.getAttribute('src')};
}
function qhTransportSame(a,b){return !!a&&!!b&&a.audio===b.audio&&a.track===b.track&&a.generation===b.generation&&a.epoch===b.epoch&&a.src===b.src;}
function qhTransportSeekable(a){
  try{if(!a||!Number.isFinite(a.duration)||a.duration<=0||a.seekable?.length!==1)return null;
    const min=a.seekable.start(0),max=Math.min(a.duration,a.seekable.end(0));return Number.isFinite(min)&&Number.isFinite(max)&&min>=0&&max>min?{min,max}:null;
  }catch(_){return null;}
}
function qhTransportRefresh(){
  // No API reads and no media creation; update only from observed state.
  $$('[data-qh-step]').forEach(b=>{b.disabled=!qhTransportTarget(Number(b.dataset.qhStep));});
  const context=qhTransportAudio(),a=context?.audio,seek=$('#qh-player-seek'),volume=$('#qh-player-volume'),panel=$('#qh-browser-volume'),display=$('#qh-player-progress'),range=qhTransportSeekable(a);
  if(!seek||!volume||!panel||!display)return;
  // Retain an invalid intent until the gesture ends. Deleting it here would let
  // a later input event from the same drag acquire a different track/source.
  for(const el of [seek,volume])if(qhTransportIntents.has(el)&&!qhTransportSame(qhTransportIntents.get(el),context)){qhTransportIntents.set(el,null);qhTransportEditing.delete(el);}
  seek.hidden=seek.disabled=!range;display.hidden=!!range;
  if(range){seek.min=String(range.min);seek.max=String(range.max);if(!qhTransportEditing.has(seek))seek.value=String(Math.max(range.min,Math.min(range.max,a.currentTime)));seek.setAttribute('aria-valuetext',fmtDur(Number(seek.value)*1000));}
  else{seek.value='0';seek.removeAttribute('aria-valuetext');}
  const valid=!!a&&Number.isFinite(a.volume)&&a.volume>=0&&a.volume<=1;panel.hidden=volume.disabled=!valid;
  if(valid&&!qhTransportEditing.has(volume))volume.value=String(Math.round(a.volume*100));
  const label=$('#qh-player-volume-value');if(label)label.textContent=valid?volume.value+'%':'—';
}
async function qhTransportStep(delta){
  const target=qhTransportTarget(delta);if(!target||!canPerformProtectedAction())return;
  try{const result=jumpToQueueItem(target.pos,target.expected,target.index);qhTransportRefresh();await result;}
  finally{qhTransportRefresh();}
}
function qhCommitTransportValue(el){
  if(!el||!['qh-player-seek','qh-player-volume'].includes(el.id)||el!==document.getElementById(el.id))return;
  const intent=qhTransportIntents.get(el),context=qhTransportAudio(),value=Number(el.value);qhTransportIntents.delete(el);qhTransportEditing.delete(el);if(!el.disabled&&context&&canPerformProtectedAction()&&qhTransportSame(intent,context)&&Number.isFinite(value)){
      try{if(el.id.endsWith('seek')){const range=qhTransportSeekable(context.audio);if(range&&value>=range.min&&value<=range.max){BrowserPlayback.lastPositionMs=Math.floor(value*1000);context.audio.currentTime=value;}}else if(value>=0&&value<=100)context.audio.volume=value/100;}catch(_){showToast(t('common.error'),true,'common.error');}
    }qhTransportRefresh();
}
function qhTransportInit(){
  for(const b of $$('[data-qh-step]')){if(b.dataset.qhTransportBound)continue;b.dataset.qhTransportBound='true';b.addEventListener('click',()=>qhTransportStep(Number(b.dataset.qhStep)));}
  for(const id of ['#qh-player-seek','#qh-player-volume']){const el=$(id);if(!el||el.dataset.qhTransportBound)continue;el.dataset.qhTransportBound='true';
    const begin=()=>{qhTransportEditing.delete(el);qhTransportIntents.set(el,el.disabled?null:qhTransportAudio());};
    el.addEventListener('pointerdown',begin);
    // A press/release without an input must not suspend normal progress updates.
    el.addEventListener('pointerup',()=>{if(!qhTransportEditing.has(el)&&qhTransportSame(qhTransportIntents.get(el),qhTransportAudio()))qhTransportIntents.delete(el);});
    el.addEventListener('keydown',event=>{if(['ArrowLeft','ArrowRight','ArrowUp','ArrowDown','Home','End','PageUp','PageDown'].includes(event.key))begin();});
    el.addEventListener('input',()=>{const context=qhTransportAudio();if(el.disabled||!context)return;if(!qhTransportIntents.has(el))qhTransportIntents.set(el,context);if(!qhTransportSame(qhTransportIntents.get(el),context)){qhTransportIntents.set(el,null);qhTransportEditing.delete(el);qhTransportRefresh();return;}qhTransportEditing.add(el);if(id.endsWith('seek'))el.setAttribute('aria-valuetext',fmtDur(Number(el.value)*1000));else $('#qh-player-volume-value').textContent=el.value+'%';});
    el.addEventListener('change',()=>qhCommitTransportValue(el));
    for(const event of ['blur','pointercancel'])el.addEventListener(event,()=>{if(qhTransportIntents.has(el))qhTransportIntents.set(el,null);qhTransportEditing.delete(el);qhTransportRefresh();});
  }
  qhTransportRefresh();
}

// Session reset boundary; called synchronously after generation invalidation where applicable.
function qhClearPlaybackProjection(){State.currentTrack=null;State.queue=[];}
function qhResetPlaybackSession(){
  qhStopBrowserAudio(true);
  Object.assign(ServerPlayback,{state:'unknown',playing:false,track_id:null,current_track:null,position_ms:0,duration_ms:0,shuffle:false,repeat:'off',outputTarget:'browser',remoteTargetName:null});
  ++qhPlaybackStateRead;
}

function qhResetOutputSession(){closeOutputSelectorModal();qhOutputBusy=false;qhResetOutputObservation();}
