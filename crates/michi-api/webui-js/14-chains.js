
// ── Chains ───────────────────────────────────────────────────────
var _currentChainId = null;
let qhChainRead=0,qhChainListRead=0,qhChainCreateBusy=false,qhChainSnapshot=null,qhChainTrackRead=0;
const qhChainWrites=new Map();
function qhChainContext(id,epoch,read){return qhLinkCurrent(epoch)&&currentSection==='chains'&&_currentChainId===id&&qhChainRead===read;}
function qhChainValid(raw,id){
  return raw?.chain?.id===id&&Array.isArray(raw.links)&&raw.links.every(l=>qhValidTrackId(l?.id)&&l.chain_id===id&&typeof l.receiver_id==='string'&&l.receiver_id.trim())&&new Set(raw.links.map(l=>l.id)).size===raw.links.length;
}
function qhChainPercent(value){return typeof value==='number'||(typeof value==='string'&&/^\d+$/.test(value))?Number.isInteger(Number(value))&&Number(value)>=0&&Number(value)<=100?Number(value):null:null;}
function qhChainCommonVolume(links){if(!links.length)return null;const first=qhChainPercent(links[0].volume);return first!==null&&links.every(l=>qhChainPercent(l.volume)===first)?first:null;}
function qhChainNotice(key,vars){
  const el=$('#qh-chain-result');if(el)qhLocaleText(el,key,vars);
}
function qhChainLockUI(locked){
  const detail=$('#chain-detail');if(!detail)return;
  detail.querySelectorAll('button,input,select').forEach(el=>{if(el.getAttribute('data-qh-click')==='close-chain-detail')return;if(locked){if(!el.disabled){el.disabled=true;el.dataset.qhChainLock='1';}}else if(el.dataset.qhChainLock==='1'){delete el.dataset.qhChainLock;el.disabled=false;}});
}
function qhResetChains(){
  ++qhChainRead;++qhChainListRead;++qhChainTrackRead;cancelChainVolume();qhChainSnapshot=null;_currentChainId=null;qhChainWrites.clear();qhChainCreateBusy=false;
  $('#chain-detail')?.classList.add('hidden');$('#chain-create-form')?.classList.add('hidden');
  for(const id of ['#chains-list','#chain-detail-name','#chain-links','#qh-chain-result','#qh-chain-track-results','#qh-chain-track-selected','#chain-master-vol-label']){const el=$(id);if(el)el.textContent='';}
  for(const id of ['#new-chain-name','#chain-track-id','#qh-chain-track-query']){const el=$(id);if(el)el.value='';}
  $('#chain-add-receiver')?.replaceChildren();qhChainLockUI(false);
  const create=$('#qh-chain-create');if(create)create.disabled=false;
}
function qhEnterChains(){_currentChainId=null;return loadChains();}
async function loadChains(){
  if(AuthSession.state!=='authenticated')return;
  const box=$('#chains-list');if(!box)return;const epoch=qhLibraryEpoch,read=++qhChainListRead,current=()=>qhLinkCurrent(epoch)&&read===qhChainListRead&&currentSection==='chains';
  const feature=hasServerFeature('receivers');if(feature!==true){renderEmpty(box,fluentIcon('devices'),t(feature===false?'qh.chain.unavailable':'qh.link.device.unknown'),'',feature===false?'qh.chain.unavailable':'qh.link.device.unknown');return;}
  qhReadNotice(box,'loading');
  try{const raw=await MichiAPI.chains();if(!current())return;
    if(!Array.isArray(raw?.chains)||raw.chains.some(c=>!qhValidTrackId(c?.id))||new Set(raw.chains.map(c=>c.id)).size!==raw.chains.length)throw Error('Unconfirmed routes');
    box.replaceChildren();if(!raw.chains.length){renderEmpty(box,fluentIcon('flow'),t('empty.no_chains'),'','empty.no_chains');return;}
    for(const c of raw.chains){const button=document.createElement('button');button.type='button';button.className='chain-item qh-playlist-open';const info=document.createElement('span'),name=document.createElement('strong'),state=document.createElement('span');name.textContent=c.name||'—';qhLocaleText(state,c.playing===true?'qh.chain.reported_playing':c.playing===false?'qh.chain.reported_idle':'qh.link.device.unknown');info.append(name,state);button.append(info);button.addEventListener('click',()=>{if(current()&&button.isConnected)openChain(c.id);});box.append(button);}
  }catch(_){if(current())qhReadNotice(box,'error',loadChains);}
}
function showCreateChain(){if(!canPerformProtectedAction()||!hasServerFeature('receivers'))return;$('#chain-create-form')?.classList.remove('hidden');$('#new-chain-name')?.focus();}
function hideCreateChain(){if(!qhChainCreateBusy)$('#chain-create-form')?.classList.add('hidden');}
async function createChain(){
  if(!canPerformProtectedAction()||!hasServerFeature('receivers')||qhChainCreateBusy)return;
  const input=$('#new-chain-name'),name=input?.value.trim();if(!name){showToast(t('error.please_enter_name'),true,'error.please_enter_name');return;}
  const epoch=qhLibraryEpoch,current=()=>qhLinkCurrent(epoch),button=$('#qh-chain-create');qhChainCreateBusy=true;if(button)button.disabled=true;qhChainNotice('common.loading');
  try{const raw=await MichiAPI.createChain(name);if(!current())return;if(!qhValidTrackId(raw?.chain?.id)||raw.chain.name!==name)throw Error('Unconfirmed creation');const observed=await MichiAPI.chain(raw.chain.id);if(!current())return;if(!qhChainValid(observed,raw.chain.id)||observed.chain.name!==name)throw Error('Unconfirmed route');if(input.value.trim()===name)input.value='';qhChainNotice('toast.created');$('#chain-create-form')?.classList.add('hidden');if(currentSection==='chains')await loadChains();}
  catch(_){if(current())qhChainNotice('qh.room.unconfirmed');}finally{if(current()){qhChainCreateBusy=false;if(button)button.disabled=false;}}
}
async function openChain(id,notice=null){
  if(!canPerformProtectedAction()||!hasServerFeature('receivers')||!qhValidTrackId(id)||currentSection!=='chains'||qhChainWrites.has(id))return;
  cancelChainVolume();++qhChainTrackRead;const read=++qhChainRead,epoch=qhLibraryEpoch,current=()=>qhChainContext(id,epoch,read);_currentChainId=id;qhChainSnapshot=null;
  const detail=$('#chain-detail');detail?.classList.remove('hidden');qhChainLockUI(true);qhChainNotice('common.loading');
  for(const sel of ['#chain-detail-name','#chain-links','#qh-chain-track-results','#qh-chain-track-selected','#chain-master-vol-label']){const el=$(sel);if(el)el.textContent='—';}
  for(const sel of ['#chain-track-id','#qh-chain-track-query']){const el=$(sel);if(el)el.value='';}$('#chain-add-receiver')?.replaceChildren();
  try{const raw=await MichiAPI.chain(id);if(!current())return;if(!qhChainValid(raw,id))throw Error('Unconfirmed route');
    const links=raw.links,chain=raw.chain;qhChainSnapshot=raw;$('#chain-detail-name').textContent=chain.name||'—';$('#chain-track-id').value=qhValidTrackId(chain.track_id)?chain.track_id:'';
    const vol=qhChainCommonVolume(links),range=$('#chain-master-vol');range.value=vol===null?'50':String(vol);$('#chain-master-vol-label').textContent=vol===null?'—':String(vol)+'%';if(vol===null)qhLocaleBind(range,'aria-valuetext',()=>t('qh.chain.mixed_volume'));else{qhLocaleBindings.get(range)?.delete('aria-valuetext');range.setAttribute('aria-valuetext',String(vol)+'%');}
    renderChainLinks(links);qhChainLockUI(true);const selector=$('#chain-add-receiver');selector.replaceChildren();const option=document.createElement('option');option.value='';option.dataset.i18n='qh.room.receivers';option.textContent=t('qh.room.receivers');selector.append(option);
    try{const recvs=await qhRoomChoices();if(!current())return;for(const r of recvs){if(links.some(l=>l.receiver_id===r.receiver_id))continue;const opt=document.createElement('option');opt.value=r.receiver_id;qhLocaleBind(opt,'textContent',()=> (r.name||r.receiver_id)+' · '+t(r.presence==='verified_online'?'qh.room.present':'qh.room.unverified'));selector.append(opt);}qhChainNotice(notice||'qh.chain.details');}
    catch(_){if(current()){const warning=document.createElement('option');warning.value='';qhLocaleText(warning,'qh.room.selection_changed');selector.replaceChildren(warning);qhChainNotice(notice||'qh.room.selection_changed');}}
    if(current()){qhChainLockUI(false);range.disabled=!links.length;const selected=$('#qh-chain-track-selected');if(qhValidTrackId(chain.track_id)&&selected){try{const song=await MichiAPI.track(chain.track_id);if(current()&&$('#chain-track-id').value===chain.track_id&&song?.id===chain.track_id)selected.textContent=[song.title,song.artist].filter(Boolean).join(' · ')||'—';}catch(_){}}}
  }catch(_){if(current()){qhChainSnapshot=null;qhChainNotice('common.error');}}
}
function qhLeaveChains(){cancelChainVolume();++qhChainRead;++qhChainListRead;++qhChainTrackRead;qhChainSnapshot=null;_currentChainId=null;$('#chain-detail')?.classList.add('hidden');qhChainLockUI(false);}
function closeChainDetail(){qhLeaveChains();loadChains();}
function renderChainLinks(links){
  const container=$('#chain-links');if(!container)return;container.replaceChildren();if(!links.length){renderEmpty(container,fluentIcon('devices'),t('empty.no_links'),'','empty.no_links');return;}
  const id=_currentChainId,epoch=qhLibraryEpoch,read=qhChainRead;
  for(const l of links){const row=document.createElement('div');row.className='chain-link-card';const info=document.createElement('div'),name=document.createElement('strong'),meta=document.createElement('span');info.className='link-info';name.textContent=l.receiver_name||l.receiver_id;meta.className='detail';meta.textContent=Number.isFinite(l.delay_ms)?String(l.delay_ms)+' ms':'—';info.append(name,meta);row.append(info);
    const group=document.createElement('div');group.className='link-volume';const range=document.createElement('input'),label=document.createElement('span'),vol=qhChainPercent(l.volume);range.type='range';range.min='0';range.max='100';range.value=vol===null?'50':String(vol);label.textContent=vol===null?'—':String(vol)+'%';qhLocaleBind(range,'aria-label',()=>t('qh.chain.volume')+' · '+name.textContent);range.setAttribute('aria-valuetext',label.textContent);range.addEventListener('change',()=>{if(qhChainContext(id,epoch,read)&&row.isConnected)saveLinkVolume(l.id,id,range.value);});group.append(range,label);row.append(group);
    const remove=document.createElement('button');remove.type='button';remove.dataset.qhAction='chains.remove_link';remove.className='btn btn-ghost';remove.innerHTML=fluentIcon('dismiss');qhLocaleLabel(remove,'common.delete',' '+name.textContent);remove.addEventListener('click',()=>{if(qhChainContext(id,epoch,read)&&row.isConnected)removeLink(l.id,id,name.textContent);});row.append(remove);container.append(row);}
}
async function qhLoadChainTracks(){
  if(!canPerformProtectedAction()||!qhChainSnapshot)return;const id=_currentChainId,epoch=qhLibraryEpoch,read=qhChainRead,g=++qhChainTrackRead,current=()=>qhChainContext(id,epoch,read)&&g===qhChainTrackRead;
  const input=$('#qh-chain-track-query'),query=input?.value.trim()||'',box=$('#qh-chain-track-results');if(!box)return;qhReadNotice(box,'loading');
  try{const raw=await(query?MichiAPI.search(query):MichiAPI.tracks({limit:100}));if(!current())return;if(input?.value.trim()!==query){box.replaceChildren();return;}if(!qhTracksValid(raw))throw Error('Unconfirmed tracks');box.replaceChildren();const counts=new Map();for(const track of raw.tracks)counts.set(track.id,(counts.get(track.id)||0)+1);for(const track of raw.tracks.slice(0,100)){if(counts.get(track.id)!==1)continue;const b=document.createElement('button');b.type='button';b.className='btn btn-ghost';b.textContent=[track.title,track.artist,track.album].filter(Boolean).join(' · ')||'—';b.addEventListener('click',()=>{if(current()&&b.isConnected&&!qhChainWrites.has(id)){$('#chain-track-id').value=track.id;$('#qh-chain-track-selected').textContent=b.textContent;qhChainNotice('qh.chain.track_selected');}});box.append(b);}if(!box.children.length)renderEmpty(box,fluentIcon('streaming'),t('qh.music.no_results'),'','qh.music.no_results');}
  catch(_){if(current())qhReadNotice(box,'error',qhLoadChainTracks);}
}
async function qhChainWrite(id,operation){
  if(!canPerformProtectedAction()||!hasServerFeature('receivers')||!qhValidTrackId(id)||_currentChainId!==id||currentSection!=='chains'||qhChainSnapshot?.chain?.id!==id)return;
  if(qhChainWrites.size){qhChainNotice('common.loading');return;}
  const epoch=qhLibraryEpoch,read=qhChainRead,token={},current=()=>qhChainContext(id,epoch,read)&&qhChainWrites.get(id)===token;qhChainWrites.set(id,token);cancelChainVolume();qhChainLockUI(true);qhChainNotice('common.loading');
  let notice='qh.room.unconfirmed';try{const before=await MichiAPI.chain(id);if(!current())return;if(!qhChainValid(before,id))throw Error('Route changed');notice=await operation(before,current);if(!current())return;}
  catch(_){}finally{if(qhChainWrites.get(id)===token)qhChainWrites.delete(id);if(qhChainContext(id,epoch,read)){qhChainLockUI(false);await openChain(id,notice);if(qhLinkCurrent(epoch)&&currentSection==='chains')loadChains();}}
}
async function addLink(){if(!canPerformProtectedAction())return;const id=_currentChainId,receiver=$('#chain-add-receiver')?.value;if(!receiver)return;
  return qhChainWrite(id,async(before,current)=>{const options=await qhRoomChoices();if(!current()||$('#chain-add-receiver')?.value!==receiver||before.links.some(l=>l.receiver_id===receiver)||!options.some(r=>r.receiver_id===receiver))return 'qh.room.selection_changed';const receipt=await MichiAPI.addChainLink(id,{receiver_id:receiver});if(!current()||!qhValidTrackId(receipt?.link?.id)||receipt.link.chain_id!==id||receipt.link.receiver_id!==receiver)return 'qh.room.unconfirmed';const after=await MichiAPI.chain(id);return qhChainValid(after,id)&&after.links.some(l=>l.id===receipt.link.id&&l.receiver_id===receiver)?'toast.created':'qh.room.unconfirmed';});
}
async function removeLink(linkId,chainId,name){if(!canPerformProtectedAction()||!qhValidTrackId(linkId)||_currentChainId!==chainId)return;const epoch=qhLibraryEpoch,read=qhChainRead;showModal(()=>t('common.delete'),()=>t('qh.chain.remove_help')+' '+(name||''),()=>t('common.delete'),()=>{if(qhChainContext(chainId,epoch,read))return qhChainWrite(chainId,async(before,current)=>{if(!before.links.some(l=>l.id===linkId))return 'qh.room.selection_changed';const receipt=await MichiAPI.removeChainLink(chainId,linkId);if(!current()||receipt?.status!=='deleted')return 'qh.room.unconfirmed';const after=await MichiAPI.chain(chainId);return qhChainValid(after,chainId)&&!after.links.some(l=>l.id===linkId)?'toast.deleted':'qh.room.unconfirmed';});});}
async function saveLinkVolume(linkId,chainId,val){const volume=qhChainPercent(val);if(volume===null||!qhValidTrackId(linkId))return;return qhChainWrite(chainId,async(before,current)=>{if(!before.links.some(l=>l.id===linkId))return 'qh.room.selection_changed';const receipt=await MichiAPI.updateChainLink(chainId,linkId,{volume});if(!current()||receipt?.status!=='updated')return 'qh.room.unconfirmed';const after=await MichiAPI.chain(chainId);return qhChainValid(after,chainId)&&after.links.some(l=>l.id===linkId&&l.volume===volume)?'qh.chain.volume_saved':'qh.room.unconfirmed';});}
async function setChainTrack(){if(!canPerformProtectedAction())return;const id=_currentChainId,trackId=$('#chain-track-id')?.value.trim();if(!qhValidTrackId(trackId)){qhChainNotice('qh.chain.track_required');return;}return qhChainWrite(id,async(before,current)=>{const track=await MichiAPI.track(trackId);if(!current()||track?.id!==trackId||$('#chain-track-id')?.value.trim()!==trackId)return 'qh.room.selection_changed';const receipt=await MichiAPI.request('/api/v1/chains/'+id,{method:'PUT',body:{track_id:trackId}});if(!current()||receipt?.status!=='updated')return 'qh.room.unconfirmed';const after=await MichiAPI.chain(id);return qhChainValid(after,id)&&after.chain.track_id===trackId?'toast.updated':'qh.room.unconfirmed';});}
function qhChainPlayResult(r,id){if(r?.chain_id!==id||r.status!=='accepted'||r.lifecycle!=='preparing'||!Number.isSafeInteger(r.active_links)||!Number.isSafeInteger(r.configured_links)||r.active_links<0||r.configured_links<1||r.active_links>r.configured_links)return 'qh.room.unconfirmed';return r.active_links===0?'qh.chain.no_active':r.active_links<r.configured_links?'qh.chain.preparing_partial':'qh.chain.preparing';}
async function playChain(){if(!canPerformProtectedAction())return;const id=_currentChainId;return qhChainWrite(id,async(before,current)=>{if(!before.links.length)return 'empty.no_links';if(!qhValidTrackId(before.chain.track_id))return 'qh.chain.track_required';const response=await MichiAPI.playChain(id);return current()?qhChainPlayResult(response,id):'qh.room.unconfirmed';});}
async function stopChain(){const id=_currentChainId,epoch=qhLibraryEpoch,read=qhChainRead;if(!canPerformProtectedAction()||!qhValidTrackId(id))return;showModal(()=>t('qh.chain.stop'),()=>t('qh.chain.stop_help'),()=>t('qh.chain.stop'),()=>{if(qhChainContext(id,epoch,read))return qhChainWrite(id,async(before,current)=>{const output=await MichiAPI.getPlaybackOutput();if(!current()||!qhOutputMatches(output?.output,'chain',id))return 'qh.chain.stop_other';const reply=await MichiAPI.stopChain(id);if(!current()||reply?.chain_id!==id||!Number.isSafeInteger(reply.stopped_count)||reply.stopped_count<0||!Number.isSafeInteger(reply.failed_count)||reply.failed_count<0)return 'qh.room.unconfirmed';return reply.status==='partial'||reply.failed_count>0?'qh.room.partial':reply.status==='stopped'&&reply.failed_count===0&&reply.stopped_count===before.links.length?'qh.room.stop_reported':'qh.room.unconfirmed';});});}
var _chainVolTimeout = null;
var _chainVolumeGeneration = 0;
function cancelChainVolume(){++_chainVolumeGeneration;if(_chainVolTimeout!==null)clearTimeout(_chainVolTimeout);_chainVolTimeout=null;}
function qhChainVolumeResult(reply,volume,before,after,id){
  if(reply?.requested_volume!==volume||!Array.isArray(reply.links)||!qhChainValid(after,id)||!before.links.length)return 'qh.room.unconfirmed';
  const ids=before.links.map(l=>l.receiver_id);if(new Set(ids).size!==ids.length||reply.links.length!==ids.length||ids.some(rid=>reply.links.filter(l=>l.receiver_id===rid).length!==1))return 'qh.room.unconfirmed';
  if(reply.status==='partial'||reply.status==='failed')return 'qh.chain.volume_partial';
  if(reply.status!=='success'||!reply.links.every(l=>l.status==='updated'&&l.effective_volume===volume)||after.links.length!==before.links.length||!before.links.every(l=>after.links.some(a=>a.id===l.id&&a.receiver_id===l.receiver_id&&a.volume===volume)))return 'qh.room.unconfirmed';return 'qh.chain.volume_reported';
}
function setChainVolume(val){
  const chainId=_currentChainId,volume=qhChainPercent(val),epoch=qhLibraryEpoch,read=qhChainRead;if(volume===null||!qhChainSnapshot||!qhChainContext(chainId,epoch,read)||!canPerformProtectedAction()||qhChainWrites.has(chainId))return;
  const label=$('#chain-master-vol-label');if(label)qhLocaleBind(label,'textContent',()=>String(volume)+'% · '+t('common.loading'));cancelChainVolume();const generation=_chainVolumeGeneration;
  _chainVolTimeout=setTimeout(async()=>{_chainVolTimeout=null;if(generation!==_chainVolumeGeneration||!qhChainContext(chainId,epoch,read))return;await qhChainWrite(chainId,async(before,current)=>{if(!before.links.length)return 'empty.no_links';const reply=await MichiAPI.setChainVolume(chainId,volume);if(!current())return 'qh.room.unconfirmed';const after=await MichiAPI.chain(chainId);return qhChainVolumeResult(reply,volume,before,after,chainId);});},200);
}

// Session reset boundary; called synchronously after generation invalidation where applicable.
function qhResetChainSession(){
  cancelChainVolume();
  _currentChainId = null;
}
