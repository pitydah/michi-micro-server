
// ── Webhooks ─────────────────────────────────────────────────────
function qhWebhookURL(value){try{const url=new URL(value);return ['http:','https:'].includes(url.protocol)&&!!url.hostname&&!url.username&&!url.password&&!url.hash&&!/[\s\\]/.test(value)?value:null;}catch(_){return null;}}
let qhWebhookState=null,qhWebhookRead=0,qhWebhookBusy=null,qhHaRead=0;
function qhWebhookReceipt(raw){return raw?.status==='success'&&Number.isInteger(raw.status_code)&&raw.status_code>=200&&raw.status_code<300;}
function qhRenderWebhook(){
  const known=AuthSession.state==='authenticated'&&qhWebhookState!==null,busy=!!qhWebhookBusy,configured=known&&qhWebhookState.configured;
  const input=$('#webhook-url');if(input){input.disabled=!known||busy;input.type='password';input.autocomplete='off';input.setAttribute('aria-label',t('qh.service.destination'));}
  for(const [handler,enabled] of [['setWebhook',known],['testWebhook',configured],['deleteWebhook',configured]]){const button=qhServiceButton(handler);if(button){button.disabled=!enabled||busy;if(handler==='deleteWebhook')button.hidden=!configured;button.className='btn btn-sm '+(handler==='setWebhook'&&!configured||handler==='testWebhook'&&configured?'btn-primary':'btn-ghost');}}
  qhServiceMessage('#qh-webhook-state',!known?'qh.service.unknown':configured?'qh.service.configured':'qh.service.unconfigured');
}
async function qhReadWebhook(internal=false){
  if(AuthSession.state!=='authenticated'||(qhWebhookBusy&&!internal))return false;
  const epoch=qhLibraryEpoch,read=++qhWebhookRead,current=()=>qhLinkCurrent(epoch)&&read===qhWebhookRead;
  qhWebhookState=null;qhRenderWebhook();
  try{const raw=await MichiAPI.request('/api/v1/webhook');if(!current())return false;if(!raw||!Object.hasOwn(raw,'webhook_url')||!(raw.webhook_url===null||typeof raw.webhook_url==='string'))throw Error('Unknown webhook');qhWebhookState={configured:!!raw.webhook_url?.trim()};qhRenderWebhook();return raw;}
  catch(_){if(current())qhRenderWebhook();return false;}
}
async function qhWebhookAction(action){
  if(!canPerformProtectedAction()||qhWebhookBusy||!qhWebhookState||(action!=='save'&&!qhWebhookState.configured))return;
  const input=$('#webhook-url'),value=input?.value.trim()||'',epoch=qhLibraryEpoch;
  if(action==='save'&&!qhWebhookURL(value)){qhServiceMessage('#webhook-status','qh.settings.invalid');return;}
  if(action!=='save'&&!window.confirm(t(action==='test'?'qh.service.confirm_webhook':'qh.service.confirm_remove')))return;
  const op={};qhWebhookBusy=op;const current=()=>qhLinkCurrent(epoch)&&qhWebhookBusy===op;qhRenderWebhook();qhServiceMessage('#webhook-status','common.loading');
  try{const fresh=await qhReadWebhook(true);if(!current())return;if(!fresh||(action!=='save'&&!qhWebhookState?.configured))throw Error('Unavailable');
    const res=action==='save'?await MichiAPI.setWebhook(value):action==='test'?await MichiAPI.testWebhook():await MichiAPI.deleteWebhook();if(!current())return;
    if(action==='test'){if(!qhWebhookReceipt(res))throw Error('Unconfirmed test');qhServiceMessage('#webhook-status','qh.service.http',{code:res.status_code});}
    else{if(res?.status!==(action==='save'?'webhook_set':'webhook_deleted'))throw Error('Unconfirmed write');if(input)input.value='';const readback=await qhReadWebhook(true);if(!current())return;if(!readback||(action==='save'?readback.webhook_url!==value:!!readback.webhook_url?.trim()))throw Error('Unconfirmed readback');qhServiceMessage('#webhook-status',action==='save'?'qh.service.saved':'qh.service.removed');}
  }catch(_){if(current()){if(action!=='test')qhWebhookState=null;qhServiceMessage('#webhook-status','qh.service.unconfirmed');}}finally{if(current()){qhWebhookBusy=null;qhRenderWebhook();}}
}
function setWebhook(){if(!canPerformProtectedAction())return;return qhWebhookAction('save');}
function testWebhook(){if(!canPerformProtectedAction())return;return qhWebhookAction('test');}
function deleteWebhook(){if(!canPerformProtectedAction())return;return qhWebhookAction('remove');}
function qhResetServices(){
  qhResetProviderState();++qhWebhookRead;++qhHaRead;qhWebhookBusy=null;qhWebhookState=null;
  qhResetProviderPresentation();const input=$('#webhook-url');if(input)input.value='';
  const status=$('#webhook-status');if(status)status.textContent='';
  qhServiceMessage('#ha-discovery-status','qh.service.unknown');qhRenderServices();qhRenderWebhook();
}

// ── Backup, Diagnostics, Jobs, Integrations ───────────────────────
let qhMaintenanceOp=null,qhMaintenanceRead=0,qhJobRead=0,qhJobOp=null,qhRestoreDialogCancel=null;
function qhCount(value){return Number.isSafeInteger(value)&&value>=0;}
function qhBackupStats(raw){const s=raw?.snapshot?.stats;if(raw?.status!=='snapshot_created'||!s||!['tracks','albums','artists'].every(k=>qhCount(s[k]))||typeof raw.snapshot.exported_at!=='string'||!Number.isFinite(Date.parse(raw.snapshot.exported_at)))return null;return {...s,at:raw.snapshot.exported_at};}
function qhBackupObject(value){return !!value&&typeof value==='object'&&!Array.isArray(value);}
function qhBackupPayload(raw){
  if(!qhBackupObject(raw))return null;
  const keys=['tracks','playlists','starred_tracks','play_history'];
  if(!keys.every(k=>Array.isArray(raw[k])&&raw[k].every(qhBackupObject)))return null;
  if(!raw.playlists.every(p=>typeof p.name==='string'&&Array.isArray(p.tracks)&&p.tracks.every(qhBackupObject)))return null;
  if(!raw.play_history.every(h=>['track_id','played_at','timestamp'].every(k=>typeof h[k]==='string')))return null;
  if(!raw.tracks.length&&!raw.starred_tracks.length)return null; // Fail closed for a destructive empty import.
  return Object.fromEntries(keys.map(k=>[k,raw[k]])); // never import a caller-supplied force flag or unrelated config
}
function qhRestoreReceipt(raw){return raw?.status==='restored'&&['tracks','playlists','starred','history'].every(k=>qhCount(raw[k]));}
function qhMaintenanceLock(){const locked=AuthSession.state!=='authenticated'||!!qhMaintenanceOp;for(const el of $$('#stab-maintenance button[data-qh-click="create-snapshot"], #stab-maintenance button[data-qh-click="restore-backup"], #backup-restore-file'))el.disabled=locked;}
function qhResetMaintenance(){if(qhRestoreDialogCancel)qhRestoreDialogCancel();++qhMaintenanceRead;++qhJobRead;qhMaintenanceOp=null;qhJobOp=null;for(const id of ['#snapshot-result','#backup-restore-result','#qh-backup-feedback','#jobs-list','#diag-caps-list']){const el=$(id);if(el)el.textContent='';}for(const id of ['#diag-status','#diag-ffmpeg','#diag-transcodes','#diag-db-pool','#jobs-max-concurrent']){const el=$(id);if(el)el.textContent='—';}const input=$('#backup-restore-file');if(input)input.value='';qhMaintenanceLock();}
async function createSnapshot(){
  if(!canPerformProtectedAction()||qhMaintenanceOp)return;
  const epoch=qhLibraryEpoch,op={};qhMaintenanceOp=op;const current=()=>qhLinkCurrent(epoch)&&qhMaintenanceOp===op;
  qhMaintenanceLock();qhServiceMessage('#snapshot-result','common.loading');
  try{const res=await MichiAPI.backupSnapshot();if(!current())return;const s=qhBackupStats(res);if(!s)throw Error('Unconfirmed snapshot');const el=$('#snapshot-result');if(el){qhLocaleBind(el,'textContent',()=>t('qh.maint.snapshot_result',{tracks:s.tracks,albums:s.albums,artists:s.artists,at:fmtDate(s.at)}));el.setAttribute('role','status');}}
  catch(_){if(current())qhServiceMessage('#snapshot-result','qh.service.unconfirmed');}finally{if(current()){qhMaintenanceOp=null;qhMaintenanceLock();}}
}
function downloadBackup(){
  if(!canPerformProtectedAction())return;
  const a=document.createElement('a');a.href='/api/v1/backup/download';a.download='michi-backup.json';a.rel='noopener';document.body.append(a);a.click();a.remove();
  qhServiceMessage('#qh-backup-feedback','qh.maint.download_requested');
}
function qhConfirmRestore(counts){
  const dialog=document.createElement('dialog');
  if(typeof dialog.showModal!=='function')return Promise.resolve(window.confirm((typeof counts==='function'?counts():counts)+'\n\n'+t('qh.maint.restore_warning')));
  return new Promise(resolve=>{
    dialog.className='qh-restore-dialog';dialog.setAttribute('aria-labelledby','qh-restore-title');
    const title=document.createElement('h2');title.id='qh-restore-title';qhLocaleText(title,'qh.maint.restore_action');
    const preview=document.createElement('p');qhLocaleValue(preview,counts);const warning=document.createElement('p');qhLocaleText(warning,'qh.maint.restore_warning');
    const actions=document.createElement('div');actions.className='qh-restore-actions';
    const button=(key,kind,fn)=>{const b=document.createElement('button');b.type='button';b.className='btn '+kind;qhLocaleText(b,key);b.addEventListener('click',fn);actions.append(b);return b;};
    let settled=false;const finish=confirmed=>{if(settled)return;settled=true;qhRestoreDialogCancel=null;if(dialog.open)dialog.close();dialog.remove();resolve(confirmed);};
    qhRestoreDialogCancel=()=>finish(false);dialog.addEventListener('cancel',e=>{e.preventDefault();finish(false);});dialog.addEventListener('close',()=>finish(false));
    const cancel=button('common.cancel','btn-ghost',()=>finish(false));button('qh.maint.backup_action','btn-ghost',downloadBackup);button('qh.maint.restore_action','btn-danger',()=>finish(true));
    dialog.append(title,preview,warning,actions);document.body.append(dialog);try{dialog.showModal();cancel.focus();}catch(_){finish(false);}
  });
}
async function restoreBackup(){
  if(!canPerformProtectedAction()||qhMaintenanceOp)return;
  const input=$('#backup-restore-file'),file=input?.files?.[0],selector='#backup-restore-result';
  if(!file){qhServiceMessage(selector,'qh.settings.invalid');return;}
  const epoch=qhLibraryEpoch,op={};qhMaintenanceOp=op;const current=()=>qhLinkCurrent(epoch)&&qhMaintenanceOp===op;
  qhMaintenanceLock();qhServiceMessage(selector,'common.loading');let sent=false;
  try{
    const raw=JSON.parse(await file.text());if(!current())return;const payload=qhBackupPayload(raw);if(!payload)throw Error('Invalid backup');
    const counts=()=>t('qh.maint.restore_counts',{tracks:payload.tracks.length,playlists:payload.playlists.length,starred:payload.starred_tracks.length,history:payload.play_history.length});
    const approved=await qhConfirmRestore(counts);if(!current())return;if(!approved){qhServiceMessage(selector,'qh.maint.cancelled');return;}
    if(!current()||input.files?.[0]!==file)return;sent=true;
    const res=await MichiAPI.restoreBackup({...payload,force:true});if(!current())return;
    if(!qhRestoreReceipt(res))throw Error('Unconfirmed restore');input.value='';
    // force=true clears backend auth sessions. Do not retain protected result counts.
    AuthSession.setUnauthenticated();teardownProtected();
    showToast(t('qh.maint.restore_reauth'),false,'qh.maint.restore_reauth');
  }catch(_){if(current()){qhServiceMessage(selector,sent?'qh.service.unconfirmed':'qh.maint.invalid_backup');if(sent)showToast(t('qh.maint.restore_reauth'),true,'qh.maint.restore_reauth');}}
  finally{if(current()){qhMaintenanceOp=null;qhMaintenanceLock();}}
}

function qhDiagnosticHealth(diag){return typeof diag?.healthy!=='boolean'||typeof diag?.degraded!=='boolean'?'unknown':diag.degraded?'degraded':diag.healthy?'healthy':'unhealthy';}
async function loadDiagnostics(){
  if(!canPerformProtectedAction())return;
  const epoch=qhLibraryEpoch,read=++qhMaintenanceRead,current=()=>qhLinkCurrent(epoch)&&read===qhMaintenanceRead;
  for(const id of ['#diag-status','#diag-ffmpeg','#diag-transcodes','#diag-db-pool','#diag-caps-list'])qhServiceMessage(id,'common.loading');
  const results=await Promise.allSettled([MichiAPI.diagnostics(),MichiAPI.settings()]);if(!current())return;
  const [diag,s]=results.map(r=>r.status==='fulfilled'?r.value:null),health=qhDiagnosticHealth(diag),badge=$('#diag-status');
  if(badge){qhLocaleText(badge,'qh.maint.health_'+health);badge.className='badge '+(health==='healthy'?'format':health==='unknown'?'disabled':'warning');}
  const tri=v=>v===true?t('qh.maint.yes'):v===false?t('qh.maint.no'):t('qh.service.unknown');
  const value=(id,v)=>{const el=$(id);if(el)qhLocaleValue(el,v);};
  value('#diag-ffmpeg',()=>tri(s?.ffmpeg_available));value('#diag-transcodes',()=>qhCount(s?.effective_transcode_workers)?String(s.effective_transcode_workers):t('qh.service.unknown'));value('#diag-db-pool',()=>qhCount(s?.effective_db_pool)?String(s.effective_db_pool):t('qh.service.unknown'));
  const caps=$('#diag-caps-list'),pc=diag?.player_compatibility;
  if(caps){caps.replaceChildren();for(const [label,val] of [['qh.legacy.contract',()=>typeof pc?.contract_status==='string'?pc.contract_status:t('qh.service.unknown')],['qh.legacy.queue_transfer',()=>tri(pc?.supports_queue_transfer)],['qh.legacy.import_preflight',()=>tri(pc?.supports_import_preflight)],['qh.legacy.receiver_e2e',()=>tri(pc?.receiver_e2e_ready)],['qh.ui.tracks',()=>qhCount(diag?.db?.total_tracks)?String(diag.db.total_tracks):t('qh.service.unknown')]]){const row=document.createElement('div');qhLocaleBind(row,'textContent',()=>t(label)+': '+val());caps.append(row);}}
}
function qhJobList(raw){if(!Array.isArray(raw?.jobs)||!raw.jobs.every(j=>typeof j?.id==='string'&&j.id.trim()&&typeof j.status==='string')||new Set(raw.jobs.map(j=>j.id)).size!==raw.jobs.length)return null;return raw.jobs;}
function qhJobCancellable(job){return job?.status==='running'||job?.status==='pending';}
async function loadJobs(){
  if(!canPerformProtectedAction())return;
  const epoch=qhLibraryEpoch,read=++qhJobRead,current=()=>qhLinkCurrent(epoch)&&read===qhJobRead,list=$('#jobs-list');
  qhServiceMessage('#jobs-list','common.loading');qhServiceMessage('#jobs-max-concurrent','common.loading');
  const results=await Promise.allSettled([MichiAPI.jobs(),MichiAPI.settings()]);if(!current())return;
  const jobs=results[0].status==='fulfilled'?qhJobList(results[0].value):null,s=results[1].status==='fulfilled'?results[1].value:null,max=$('#jobs-max-concurrent');
  if(max)max.textContent=qhCount(s?.job_max_concurrent)?String(s.job_max_concurrent):'—';
  if(!list)return;list.replaceChildren();if(!jobs){qhServiceMessage('#jobs-list','qh.service.unknown');return;}if(!jobs.length){qhServiceMessage('#jobs-list','qh.maint.jobs_empty');return;}
  for(const job of jobs){const row=document.createElement('div');row.className='qh-job-row';const label=document.createElement('strong');const kind=job.kind||job.type;const kinds={scan:'nav.scan',sync:'settings.sync',backup:'settings.backup',cleanup:'qh.job.cleanup'};if(Object.hasOwn(kinds,kind))qhLocaleText(label,kinds[kind]);else label.textContent=typeof kind==='string'?kind:'—';const status=document.createElement('span');qhLocaleText(status,qhEnumKey(job.status,{pending:'qh.job.pending',running:'qh.job.running',completed:'qh.job.completed',failed:'qh.diag.failed',cancelled:'qh.job.cancelled'}));const detail=document.createElement('details'),summary=document.createElement('summary'),id=document.createElement('code');qhLocaleText(summary,'qh.maint.details');id.textContent=job.id;detail.append(summary,id);row.append(label,status,detail);if(qhJobCancellable(job)){const button=document.createElement('button');button.type='button';button.className='btn btn-ghost btn-sm';qhLocaleText(button,'common.cancel');button.dataset.qhAction='jobs.cancel';button.disabled=!!qhJobOp;button.addEventListener('click',()=>{if(current()&&button.isConnected)cancelJobAction(job.id);});row.append(button);}list.append(row);}
}
async function cancelJobAction(id){
  if(!canPerformProtectedAction()||qhJobOp||typeof id!=='string'||!id.trim()||!window.confirm(t('qh.maint.job_confirm')))return;
  const epoch=qhLibraryEpoch,op={};qhJobOp=op;const current=()=>qhLinkCurrent(epoch)&&qhJobOp===op;for(const b of $$('#jobs-list button'))b.disabled=true;
  try{const raw=await MichiAPI.jobs();if(!current())return;const job=qhJobList(raw)?.find(j=>j.id===id);if(!qhJobCancellable(job))throw Error('Not cancellable');const receipt=await MichiAPI.cancelJob(id);if(!current())return;if(receipt?.status!=='cancelled'||receipt.job_id!==id)throw Error('Unconfirmed cancellation');showToast(t('qh.maint.job_reported'),false,'qh.maint.job_reported');}
  catch(_){if(current())showToast(t('qh.service.unconfirmed'),true,'qh.service.unconfirmed');}finally{if(current()){qhJobOp=null;await loadJobs();}}
}

function qhHomeAssistantState(ha){
  if(!ha||typeof ha.enabled!=='boolean')return 'unknown';
  if(!ha.enabled)return 'disabled';
  if(typeof ha.configured!=='boolean')return 'unknown';
  if(!ha.configured)return 'unconfigured';
  if(typeof ha.connected!=='boolean')return 'unknown';
  if(!ha.connected)return 'disconnected';
  if(typeof ha.discovery_published!=='boolean')return 'unknown';
  return ha.discovery_published?'published':'pending';
}
async function loadIntegrations(){
  if(AuthSession.state!=='authenticated')return;
  const epoch=qhLibraryEpoch,read=++qhHaRead,current=()=>qhLinkCurrent(epoch)&&read===qhHaRead;
  qhServiceMessage('#ha-discovery-status','common.loading');
  // Independent reads: an unavailable MQTT diagnostic must not hide scrobbling or webhook controls.
  const diag=MichiAPI.diagnostics(),settings=MichiAPI.settings();
  const services=Promise.allSettled([updateScrobbleStatusUI(),qhReadWebhook()]);
  const results=await Promise.allSettled([diag,settings]);
  if(current()){
    const ha=results[0].status==='fulfilled'?results[0].value?.homeassistant:null,state=qhHomeAssistantState(ha),badge=$('#ha-discovery-status');
    if(badge){badge.className='badge '+(state==='published'?'format':state==='unknown'?'disabled':'warning');qhLocaleText(badge,'qh.service.ha_'+state);}
    const s=results[1].status==='fulfilled'?results[1].value:null,peers=$('#integ-sync-peers'),delay=$('#integ-reconnect-max');
    if(peers)peers.textContent=Array.isArray(s?.sync_peers)?String(s.sync_peers.length):'—';
    if(delay)delay.textContent=qhCount(s?.reconnect_delay_max)?String(s.reconnect_delay_max)+' s':'—';
    await services;
  }
}

// A positive result requires agreement of every field in the existing API contract.
function classifyIntegrityResult(resp) {
  if (!resp || typeof resp.quick_check !== 'string' || !resp.quick_check.trim() ||
      !Number.isSafeInteger(resp.foreign_key_violations) || resp.foreign_key_violations < 0 ||
      typeof resp.integrity_verified !== 'boolean') return { state: 'unknown' };
  const clean = resp.quick_check === 'ok' && resp.foreign_key_violations === 0;
  if (resp.status === 'ok' && resp.integrity_verified === true && clean) {
    return { state: 'ok', count: 0 };
  }
  if (resp.status === 'corrupt' && resp.integrity_verified === false && !clean) {
    return { state: 'corrupt', count: resp.foreign_key_violations };
  }
  return { state: 'unknown' };
}

var _integrityResult = null;
var _integrityGeneration = 0;
function renderIntegrityResult() {
  const el = $('#integrity-result');
  const button = $('#verify-integrity-btn');
  if (button) button.disabled = _integrityResult?.state === 'checking';
  if (!el) return;
  el.textContent = '';
  el.className = 'panel-result';
  el.setAttribute('aria-busy', _integrityResult?.state === 'checking' ? 'true' : 'false');
  if (!_integrityResult) return;
  const state = _integrityResult.state;
  el.classList.add('qh-integrity-' + state);
  const symbol = {ok: 'check', corrupt: 'error', unknown: 'question', error: 'error', checking: 'clock'}[state];
  const icon = document.createElement('span');
  icon.className = 'ui-icon fluent-' + symbol;
  icon.setAttribute('aria-hidden', 'true');
  const copy = document.createElement('span');
  const messageKey = {ok: 'qh.integrity.ok', corrupt: 'qh.integrity.corrupt', unknown: 'qh.integrity.unknown', error: 'qh.integrity.error', checking: 'qh.integrity.checking'}[state];
  copy.textContent = t(messageKey);
  if (Number.isSafeInteger(_integrityResult.count)) {
    copy.textContent += ' ' + t('qh.integrity.violations', {count: _integrityResult.count});
  }
  el.append(icon, copy);
}

function resetIntegrityResult() {
  ++_integrityGeneration;
  _integrityResult = null;
  renderIntegrityResult();
}

async function verifyIntegrity() {
  if (!canPerformProtectedAction() || _integrityResult?.state === 'checking') return;
  const generation = ++_integrityGeneration;
  _integrityResult = {state: 'checking'};
  renderIntegrityResult();
  try {
    const resp = await MichiAPI.backupVerify();
    if (generation !== _integrityGeneration || AuthSession.state !== 'authenticated') return;
    _integrityResult = classifyIntegrityResult(resp);
  } catch (_) {
    if (generation !== _integrityGeneration || AuthSession.state !== 'authenticated') return;
    _integrityResult = {state: 'error'};
  }
  renderIntegrityResult();
}
