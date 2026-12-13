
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
    const activeExternalCount=externalDevices.filter(d=>d&&d.revoked===false&&!revokedIds.has(d.device_michi_id)&&(d.authenticated===true||d.membership_status==='enrolled')).length;
    if(typeof qhUpdateLinkStepper==='function')qhUpdateLinkStepper({activeCount:activeExternalCount});
    if(listEl.dataset){listEl.dataset.qhTotalCount=String(devices.length);listEl.dataset.qhExternalCount=String(externalDevices.length);}
    if(outbox===null)fragment.append(qhRosterNode('p','panel-result',qhLocaleKey('qh.device.outbox_unknown')));
    if(!devices.length)fragment.append(qhRosterNode('p','panel-result',qhLocaleKey('qh.device.roster_empty')));
    const orderedDevices=[...externalDevices,...devices.filter(isLocalServer)];
    const nameCounts=new Map();
    for(const d of orderedDevices){
      const key=String(d.name||d.receiver_id||'').trim().toLowerCase();
      if(key)nameCounts.set(key,(nameCounts.get(key)||0)+1);
    }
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
      const displayName=d.name||d.receiver_id||'—';
      const name=qhRosterNode('strong','device-card__title',displayName);
      header.append(icon,name);
      const dupKey=String(d.name||d.receiver_id||'').trim().toLowerCase();
      if(dupKey&&(nameCounts.get(dupKey)||0)>1&&qhDeviceId(mid)){
        const tag=document.createElement('span');
        tag.className='qh-device-id-chip';
        tag.textContent='id#'+String(mid).slice(0,8);
        header.append(tag);
      }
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

