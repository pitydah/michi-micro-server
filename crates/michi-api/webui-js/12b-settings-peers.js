
// ── Settings Sync Peer Management & Migration (R3-D06) ───────────────────────
// Extracted from 12-settings.js as a single-owner module for sync_peers normalization,
// migration review, and CAS-backed peer mutations.
var _currentPeers = [];
function renderSyncPeers(peers) {
  _currentPeers = Array.isArray(peers) ? peers.slice() : [];
  const list = $('#settings-peers-list'); if (!list) return;
  const previous=document.activeElement?.dataset?.qhPeerFocus;
  list.replaceChildren();
  if (!Array.isArray(peers)) { list.textContent=t('qh.settings.unknown',{active:'—',saved:'—'}); return; }
  if (!peers.length) { list.textContent=t('qh.settings.no_peers'); return; }
  const migration=qhPeerMigration(peers);
  peers.forEach((peer,index)=>{
    const row=document.createElement('div');row.className='qh-peer-row';
    const label=document.createElement('span'),safe=normalizePeerInput(peer,true);
    // Never echo invalid legacy values (they might contain userinfo or secrets).
    label.textContent=safe?peer:t('qh.peer.invalid_row',{n:index+1});
    row.append(label);
    if(!migration.needed){const button=document.createElement('button');button.type='button';button.className='btn btn-ghost btn-sm';button.textContent=t('qh.settings.remove');button.dataset.qhPeerFocus=safe;button.dataset.qhAction='sync.peer_remove';button.setAttribute('aria-label',t('qh.settings.remove')+' '+safe);button.addEventListener('click',()=>{if(button.isConnected)removeSyncPeer(peer);});row.append(button);}
    list.append(row);
  });
  if(migration.needed){
    const warning=document.createElement('p');warning.className='panel-result';warning.setAttribute('role','status');qhLocaleText(warning,'qh.peer.review',{changed:migration.changed,invalid:migration.invalid,duplicates:migration.duplicates});list.append(warning);
    const button=document.createElement('button');button.type='button';button.className='btn btn-ghost';button.dataset.qhPeerAction='migrate';button.dataset.qhPeerFocus='migrate';button.textContent=t('qh.peer.review_action');button.addEventListener('click',()=>{if(button.isConnected)qhRequestPeerMigration();});list.append(button);
  }
  if(previous!==undefined)Array.from(list.querySelectorAll('button')).find(b=>b.dataset.qhPeerFocus===previous)?.focus();
}
function normalizePeerInput(raw, legacy=false) {
  if(typeof raw!=='string'||!raw||/[\\\s?#@\u0000-\u001f\u007f-\u009f]/u.test(raw))return null;
  let value=raw;
  if(legacy){
    if(/^wss?:\/\//i.test(value))value=value.replace(/^ws/i,'http');
    else if(!value.includes('://'))value='http://'+value;
  }
  if(!/^https?:\/\//i.test(value))return null;
  const match=value.match(/^https?:\/\/([^/]+)(.*)$/i);
  if(!match||!['','/','/api/sync'].includes(match[2]))return null;
  try{
    const url=new URL(value);
    if(!url.hostname||url.username||url.password||url.search||url.hash||url.port==='0'||!['http:','https:'].includes(url.protocol))return null;
    return url.origin;
  }catch(_){return null;}
}
function qhPeerMigration(peers){
  const values=[],seen=new Set();let changed=0,invalid=0,duplicates=0;
  if(!Array.isArray(peers))return {values,changed,invalid,duplicates,needed:false};
  for(const peer of peers){const safe=normalizePeerInput(peer,true);if(!safe){invalid++;continue;}if(seen.has(safe)){duplicates++;continue;}seen.add(safe);values.push(safe);if(safe!==peer)changed++;}
  return {values,changed,invalid,duplicates,needed:changed+invalid+duplicates>0};
}
function qhRequestPeerMigration(){
  if(!canPerformProtectedAction()||qhSettingsBusy||qhServicesBusy||qhSettingsDraft)return;
  const state=qhSettingState(qhSettings,'sync_peers');if(!state.known||state.locked)return;
  const plan=qhPeerMigration(state.saved);if(!plan.needed)return;
  const epoch=qhSettingsEpoch,base=JSON.stringify(state.saved);
  const message=()=>t('qh.peer.review',{changed:plan.changed,invalid:plan.invalid,duplicates:plan.duplicates})+'\n\n'+t('qh.peer.replacement')+'\n'+(plan.values.join('\n')||t('qh.settings.no_peers'));
  showModal(()=>t('qh.peer.review_action'),message,()=>t('common.confirm'),()=>{
    const latest=qhSettingState(qhSettings,'sync_peers');
    if(epoch!==qhSettingsEpoch||AuthSession.state!=='authenticated'||qhSettingsBusy||qhServicesBusy||qhSettingsDraft||!latest.known||latest.locked||JSON.stringify(latest.saved)!==base)return;
    return saveSetting('sync_peers',plan.values);
  });
}
async function addSyncPeer() {
  if (!canPerformProtectedAction()) return;
  const input=$('#settings-new-peer'); const raw=input?.value.trim() || '';
  const val=normalizePeerInput(raw);
  if (!val) { showToast(t('qh.settings.invalid'),true,'qh.settings.invalid'); return; }
  if(qhPeerMigration(_currentPeers).needed){showToast(t('qh.peer.review_action'),true,'qh.peer.review_action');return;}
  if (_currentPeers.some(peer=>normalizePeerInput(peer,true)===val)) { showToast(t('qh.settings.duplicate'),true,'qh.settings.duplicate'); return; }
  const epoch=qhLibraryEpoch;
  const saved=await saveSetting('sync_peers',_currentPeers.concat([val]));
  if (qhLinkCurrent(epoch)&&saved && input && input.value.trim()===raw) input.value='';
}
async function removeSyncPeer(peer) {
  if (!canPerformProtectedAction() || !_currentPeers.includes(peer)||qhPeerMigration(_currentPeers).needed) return;
  await saveSetting('sync_peers',_currentPeers.filter(value=>value!==peer));
}
