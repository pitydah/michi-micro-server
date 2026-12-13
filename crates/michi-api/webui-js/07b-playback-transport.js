
// ── Signal Truth, Playback Status & Transport Controls (R4-D04 / R4-D10) ──
function qhSetPlaybackActionStatus(state){
  const el=$('#qh-playback-action-status');if(!el)return;
  if(!state){el.style.display='none';el.textContent='';el.className='badge disabled qh-initial-hidden';return;}
  const map={requested:{cls:'warning',key:'qh.playback.requested'},applied:{cls:'stable',key:'qh.playback.applied'},rejected:{cls:'error',key:'qh.playback.rejected'}};
  const spec=map[state];if(!spec){el.style.display='none';return;}
  el.style.display='inline-block';el.className='badge '+spec.cls;el.textContent=t(spec.key);
}
function qhRenderSignalTruth(track){
  const src=$('#qh-sig-source'),fmt=$('#qh-sig-format'),proc=$('#qh-sig-processing'),out=$('#qh-sig-output'),ver=$('#qh-sig-verification'),sum=$('#qh-sig-summary');
  if(!src||!fmt||!proc||!out||!ver)return;
  const isBrowser=ServerPlayback.outputTarget==='browser';
  if(!track){
    src.textContent='—';fmt.textContent='—';proc.textContent='—';
    out.textContent=isBrowser?t('qh.output.browser'):(qhOutputObservation.state==='selected'?qhOutputLabel(qhOutputObservation.output):t('qh.output.unknown'));
    ver.textContent=t('qh.signal.unverified');
    if(sum)sum.textContent='';
    return;
  }
  const bits=[track.format?String(track.format).toUpperCase():null,Number.isFinite(track.sample_rate)&&track.sample_rate>0?(track.sample_rate/1000).toFixed(1)+' kHz':null,Number.isFinite(track.bit_depth)&&track.bit_depth>0?track.bit_depth+'-bit':null,Number.isFinite(track.bitrate)&&track.bitrate>0?Math.round(track.bitrate/1000)+' kbps':null].filter(Boolean);
  src.textContent=qhSyntheticTracks.has(track)?t('qh.source.'+qhSyntheticTracks.get(track)+'_artist'):t('nav.library');
  fmt.textContent=bits.length?bits.join(' · '):t('qh.service.unknown');
  proc.textContent=isBrowser?t('qh.signal.browser_decode'):t('qh.signal.direct_reported');
  out.textContent=isBrowser?t('qh.output.browser'):(qhOutputObservation.state==='selected'?qhOutputLabel(qhOutputObservation.output):t('qh.output.unknown'));
  ver.textContent=t('qh.signal.unverified');
  if(sum){
    const shortFmt=track.format?String(track.format).toUpperCase():t('qh.service.unknown');
    sum.textContent=shortFmt+' · '+t('qh.signal.unverified');
  }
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
      try{if(el.id.endsWith('seek')){const range=qhTransportSeekable(context.audio);if(range&&value>=range.min&&value<=range.max){BrowserPlayback.setSeekPosition(Math.floor(value*1000));context.audio.currentTime=value;}}else if(value>=0&&value<=100)context.audio.volume=value/100;}catch(_){showToast(t('common.error'),true,'common.error');}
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

