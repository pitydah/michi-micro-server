
// ── Live Events (WebSocket / SSE) ────────────────────────────────
var _authEpoch = 0;
function createLiveRefreshCoordinator(handlers, options) {
  var opts = options || {};
  var delayMs = typeof opts.delayMs === 'number' ? opts.delayMs : 150;
  var maxWaitMs = typeof opts.maxWaitMs === 'number' ? opts.maxWaitMs : 1000;
  var nowFn = typeof opts.now === 'function' ? opts.now : function () { return Date.now(); };
  var canRun = typeof opts.canRun === 'function' ? opts.canRun : function () { return true; };
  var scheduleTimer = typeof opts.setTimeout === 'function' ? opts.setTimeout : setTimeout;
  var cancelTimer = typeof opts.clearTimeout === 'function' ? opts.clearTimeout : clearTimeout;
  var onError = typeof opts.onError === 'function'
    ? opts.onError
    : function (cat, err) {
        console.warn('live refresh failed [' + cat + ']:', err && err.message ? err.message : err);
      };

  var categories = Object.keys(handlers || {});
  var pending = {};
  var inFlight = {};
  var dirty = {};
  var timerId = null;
  var firstScheduledAt = null;
  var generation = 0;
  var timerGeneration = 0;

  function addCategory(cat) {
    if (cat === 'all') {
      categories.forEach(function (c) { pending[c] = true; });
    } else if (Object.prototype.hasOwnProperty.call(handlers, cat)) {
      pending[cat] = true;
    }
  }

  function runCategory(cat) {
    if (!canRun()) {
      dirty[cat] = false;
      return;
    }
    if (inFlight[cat]) {
      dirty[cat] = true;
      return;
    }
    inFlight[cat] = true;
    dirty[cat] = false;
    var runGeneration = generation;
    Promise.resolve()
      .then(function () { if(runGeneration===generation&&canRun())return handlers[cat](); })
      .catch(function (err) { if(runGeneration===generation)onError(cat, err); })
      .finally(function () {
        if(runGeneration!==generation)return;
        inFlight[cat] = false;
        if (dirty[cat]) {
          dirty[cat] = false;
          if (canRun()) {
            schedule(cat);
          }
        }
      });
  }

  function flush() {
    timerId = null;
    firstScheduledAt = null;
    if (!canRun()) {
      categories.forEach(function (c) { pending[c] = false; });
      return;
    }
    var toRun = [];
    categories.forEach(function (c) {
      if (pending[c]) {
        pending[c] = false;
        toRun.push(c);
      }
    });
    toRun.forEach(runCategory);
  }

  function schedule(kind) {
    addCategory(kind);
    var now = nowFn();
    if (firstScheduledAt === null) {
      firstScheduledAt = now;
    }
    var nextDelay = delayMs;
    if (maxWaitMs > 0) {
      var remainingMax = maxWaitMs - (now - firstScheduledAt);
      if (remainingMax <= 0) {
        if (timerId !== null) {
          cancelTimer(timerId);
          timerId = null;
        }
        ++timerGeneration;
        flush();
        return;
      }
      if (remainingMax < nextDelay) {
        nextDelay = remainingMax;
      }
    }
    if (timerId !== null) {
      cancelTimer(timerId);
    }
    var scheduledGeneration=++timerGeneration;
    timerId = scheduleTimer(function(){if(scheduledGeneration===timerGeneration)flush();}, nextDelay);
  }

  function reset() {
    ++generation;++timerGeneration;
    if (timerId !== null) {
      cancelTimer(timerId);
      timerId = null;
    }
    firstScheduledAt = null;
    categories.forEach(function (c) {
      pending[c] = false;
      dirty[c] = false;
      inFlight[c] = false;
    });
  }

  return {
    schedule: schedule,
    flushNow: function () {
      ++timerGeneration;
      if (timerId !== null) {
        cancelTimer(timerId);
        timerId = null;
      }
      flush();
    },
    reset: reset,
    isInFlight: function (cat) { return !!inFlight[cat]; }
  };
}
if (typeof window !== 'undefined') {
  window.__MichiCreateLiveRefreshCoordinator = createLiveRefreshCoordinator;
}

var _liveRefreshCoordinator = createLiveRefreshCoordinator({
  pairing: function () {
    var tasks = [];
    if (typeof loadPairingSessions === 'function') tasks.push(loadPairingSessions());
    if (typeof loadEcosystemDevices === 'function') tasks.push(loadEcosystemDevices());
    return Promise.allSettled(tasks);
  },
  home_enrollment: function () {
    var tasks = [];
    if (typeof refreshHomeEnrollmentRequests === 'function') tasks.push(refreshHomeEnrollmentRequests());
    if (typeof refreshHomeRoster === 'function') tasks.push(refreshHomeRoster());
    if (typeof loadHomeTrustInfo === 'function') tasks.push(loadHomeTrustInfo());
    return Promise.allSettled(tasks);
  }
}, {
  delayMs: 150,
  canRun: function () { return AuthSession.state==='authenticated'; }
});

function scheduleLivePairingRefresh(kind) {
  _liveRefreshCoordinator.schedule(kind);
}

let qhEventReconnect=null;
function setupLiveEvents() {
  if (AuthSession.state !== 'authenticated' || State.eventWs) return;
  clearTimeout(qhEventReconnect);qhEventReconnect=null;
  const generation=AuthSession.generation;
  const active=()=>AuthSession.state==='authenticated'&&AuthSession.generation===generation;
  try {
    const protocol = window.location.protocol === 'https:' ? 'wss:' : 'ws:';
    const wsUrl = protocol + '//' + window.location.host + '/api/v1/events';
    const socket=new WebSocket(wsUrl);State.eventWs=socket;
    const current=()=>active()&&State.eventWs===socket;
    socket.onopen=()=>{
      if(!current())return;
      if(State.eventWsEverDisconnected){
        loadStatus();
        loadCanonicalPlaybackState();
        loadCanonicalQueue();
      }
      const linkPage=$('#page-michilink');
      if(State.eventWsEverDisconnected||(linkPage&&!linkPage.classList.contains('hidden')))scheduleLivePairingRefresh('all');
    };
    socket.onmessage = function (ev) {
      if(!current())return;
      try {
        const data = JSON.parse(ev.data);
        if (data.type === 'playback_state_changed' || data.event === 'playback') {
          loadCanonicalPlaybackState();
        } else if (data.type === 'queue_changed' || data.event === 'queue') {
          loadCanonicalQueue();
        } else if (data.type === 'playlist_updated' || data.event === 'playlist') {
          loadPlaylists();
        } else if (data.type === 'scan_completed' || data.event === 'library') {
          qhRefreshCatalog();
        } else if (data.type === 'pairing_sessions_updated' || data.event === 'pairing' || data.type === 'device_paired') {
          scheduleLivePairingRefresh('pairing');
        } else if (data.type === 'home_enrollments_updated' || data.event === 'home_enrollment') {
          scheduleLivePairingRefresh('home_enrollment');
        } else if (data.type === 'events_lagged' || data.type === 'resync_required') {
          loadStatus();
          loadCanonicalPlaybackState();
          loadCanonicalQueue();
          qhRefreshCatalog();
          scheduleLivePairingRefresh('all');
        }
      } catch (e) {
        console.warn('live event parse failed:', e && e.message ? e.message : e);
      }
    };

    socket.onclose = function () {
      if(!current())return;
      State.eventWs=null;State.eventWsEverDisconnected=true;socket.onopen=null;socket.onmessage=null;socket.onclose=null;socket.onerror=null;
      const timer=setTimeout(()=>{
        if(qhEventReconnect!==timer)return;
        qhEventReconnect=null;if(active())setupLiveEvents();
      },10000);
      qhEventReconnect=timer;
    };
  } catch (e) {
    console.warn('live event websocket setup failed:', e && e.message ? e.message : e);
  }
}

// ── Status & Connection State Machine ────────────────────────────
let qhStatusRead=0,qhStatusAt=null;
function qhStatusSummary(s){
  return {status:['ok','degraded','error','unhealthy'].includes(s?.status)?s.status:'—',database:['connected','disconnected','error'].includes(s?.database)?s.database:'—',uptime_seconds:Number.isSafeInteger(s?.uptime_seconds)&&s.uptime_seconds>=0?s.uptime_seconds:null};
}
async function loadStatus(){
  const read=++qhStatusRead,generation=AuthSession.generation,current=()=>read===qhStatusRead&&generation===AuthSession.generation;
  try{const value=await MichiAPI.status();if(!current())return;if(!value||typeof value!=='object'||Array.isArray(value))throw Error('Unconfirmed status');State.status=value;qhStatusAt=new Date();ConnectionStatus.update(value);renderStatus();renderStatusPage();}
  catch(_){if(current()){State.status=null;qhStatusAt=null;ConnectionStatus.setOffline();renderOfflineStatus();renderStatusPage();}}
}
function qhCompactServerId(id){
  if(typeof id!=='string')return '—';
  const trimmed=id.trim();
  if(!trimmed)return '—';
  return trimmed.length<=14?trimmed:trimmed.slice(0,8)+'…'+trimmed.slice(-4);
}
function renderStatus(){
  const s=State.status;if(!s){renderOfflineStatus();return;}
  const v=qhStatusSummary(s),sid=$('#sidebar-server-id'),uptime=$('#sidebar-uptime'),db=$('#sidebar-db-status'),paths=$('#scan-paths');
  if(sid){
    const fullId=typeof s.server_id==='string'&&s.server_id.trim()?s.server_id.trim():'';
    sid.textContent=fullId?qhCompactServerId(fullId):'—';
    if(fullId){sid.dataset.fullId=fullId;sid.title=fullId;sid.setAttribute('aria-label','ID: '+fullId);}
    else{delete sid.dataset.fullId;sid.removeAttribute('title');sid.removeAttribute('aria-label');}
  }
  if(uptime)uptime.textContent=v.uptime_seconds===null?'—':Math.floor(v.uptime_seconds/3600)+'h '+Math.floor(v.uptime_seconds%3600/60)+'m';
  if(db)db.textContent=v.database==='connected'?'OK':v.database==='—'?'—':'ERR';
  if(paths)paths.textContent=Array.isArray(s.music_paths)&&s.music_paths.every(x=>typeof x==='string')?(s.music_paths.length?s.music_paths.join(' · '):t('qh.scan.no_paths')):'—';
}
function renderOfflineStatus(){
  for(const id of ['#sidebar-server-id','#sidebar-uptime','#sidebar-db-status','#scan-paths']){const el=$(id);if(el)el.textContent='—';}
  const sid=$('#sidebar-server-id');if(sid){delete sid.dataset.fullId;sid.removeAttribute('title');sid.removeAttribute('aria-label');}
}
function qhStatusCopy(s){const v=qhStatusSummary(s);return JSON.stringify({status:v.status,database:v.database,uptime_seconds:v.uptime_seconds});}
function qhRelabelPublicStatus(){
  ConnectionStatus.render();renderStatus();renderStatusPage();renderServerInfo();updatePlaybackControlsUI();updatePlayButtons();
  if(State.currentTrack){updateNowPlaying(State.currentTrack);updateMiniPlayer(State.currentTrack);if(ServerPlayback.outputTarget==='server')updatePlaybackProgress();}
}
// Keep confirmed Status nodes stable across polling and locale changes. The weak
// registry owns no detached container; actions resolve the current observation.
const qhStatusViews=new WeakMap();
function qhStatusSetText(node,value){if(node.textContent!==value)node.textContent=value;}
function qhStatusBuild(container,ready,expanded){
  const view={ready,cards:[],nodes:[]};
  const toolbar=document.createElement('div');toolbar.className='qh-status-toolbar';
  const observed=document.createElement('span');toolbar.append(observed);
  const refresh=document.createElement('button');refresh.type='button';refresh.dataset.qhStatusFocus='refresh';refresh.className='btn btn-ghost';
  const current=()=>container.isConnected&&qhStatusViews.get(container)===view;
  refresh.addEventListener('click',()=>{if(current()&&refresh.isConnected)loadStatus();});toolbar.append(refresh);
  view.observed=observed;view.refresh=refresh;view.nodes.push(toolbar);
  if(!ready){const error=document.createElement('p');error.setAttribute('role','status');view.error=error;view.nodes.push(error);}
  else{
    for(const icon of ['info','library','clock','server','desktop']){
      const el=document.createElement('div');el.className='status-item';const symbol=document.createElement('div');symbol.className='icon';symbol.innerHTML=fluentIcon(icon);
      const info=document.createElement('div');info.className='info';const title=document.createElement('div');title.className='label';const data=document.createElement('div');data.className='value';info.append(title,data);el.append(symbol,info);view.cards.push({title,data});view.nodes.push(el);
    }
    const details=document.createElement('details');details.className='qh-status-details';details.open=expanded;const title=document.createElement('summary');title.dataset.qhStatusFocus='details';const identity=document.createElement('p'),paths=document.createElement('p');details.append(title,identity,paths);view.nodes.push(details);Object.assign(view,{details,title,identity,paths});
    const copy=document.createElement('button');copy.type='button';copy.dataset.qhStatusFocus='copy';copy.className='btn btn-ghost';
    copy.addEventListener('click',async()=>{if(!current()||!copy.isConnected||!State.status)return;const generation=AuthSession.generation;const data=qhStatusCopy(State.status);try{await navigator.clipboard.writeText(data);if(current()&&generation===AuthSession.generation)showToast(t('qh.maint.copied'),false,'qh.maint.copied');}catch(_){if(current()&&generation===AuthSession.generation)showToast(t('common.error'),true,'common.error');}});toolbar.append(copy);view.copy=copy;
  }
  container.replaceChildren(...view.nodes);qhStatusViews.set(container,view);return view;
}
function renderStatusPage(){
  const container=$('#status-content');if(!container)return;const s=State.status,v=qhStatusSummary(s),ready=!!s;
  let view=qhStatusViews.get(container);const valid=view&&view.ready===ready&&container.children.length===view.nodes.length&&view.nodes.every((node,i)=>container.children[i]===node);
  if(!valid){const active=document.activeElement,focusKey=container.contains(active)?active?.dataset?.qhStatusFocus:null,expanded=!!container.querySelector('.qh-status-details')?.open;view=qhStatusBuild(container,ready,expanded);if(focusKey&&['refresh','details','copy'].includes(focusKey))(ready?container.querySelector('[data-qh-status-focus="'+focusKey+'"]')||view.refresh:view.refresh).focus();}
  qhStatusSetText(view.observed,qhStatusAt?t('qh.maint.last_checked')+': '+fmtDate(qhStatusAt):t('qh.service.unknown'));qhStatusSetText(view.refresh,t('common.retry'));
  if(!ready){qhStatusSetText(view.error,t('error.could_not_load_status'));return;}
  const values=[['qh.ui.status',t(({ok:'common.ok',degraded:'qh.maint.health_degraded',error:'common.error',unhealthy:'qh.maint.health_unhealthy'})[v.status]||'qh.service.unknown')],['qh.ui.database',t(({connected:'qh.legacy.connected',disconnected:'qh.legacy.disconnected',error:'common.error'})[v.database]||'qh.service.unknown')],['qh.ui.uptime',v.uptime_seconds===null?'—':fmtDur(v.uptime_seconds*1000)],['qh.ui.service',typeof s.name==='string'?s.name:'—'],['qh.ui.version',typeof State.serverInfo?.version==='string'?State.serverInfo.version:'—']];
  values.forEach(([label,value],i)=>{qhStatusSetText(view.cards[i].title,t(label));qhStatusSetText(view.cards[i].data,value);});
  qhStatusSetText(view.title,t('qh.maint.details'));qhStatusSetText(view.identity,t('qh.ui.server_id')+': '+(typeof s.server_id==='string'?s.server_id:'—'));qhStatusSetText(view.paths,t('qh.ui.music_paths')+': '+(Array.isArray(s.music_paths)&&s.music_paths.every(x=>typeof x==='string')?s.music_paths.join(' · ')||t('qh.scan.no_paths'):'—'));qhStatusSetText(view.copy,t('qh.maint.copy_summary'));
}

// ── Server Info & Michi Link ────────────────────────────────────
let qhServerInfoRead=0;
async function loadServerInfo() {
  const read=++qhServerInfoRead,generation=AuthSession.generation;const current=()=>read===qhServerInfoRead&&generation===AuthSession.generation;
  try {
    const info=await MichiAPI.serverInfo();if(!current())return;if(!info||typeof info!=='object'||Array.isArray(info))throw Error('Unconfirmed server info');State.serverInfo=info;
    renderServerInfo();
    renderStatusPage();
    if (State.dashboard) {
      renderDashboard();
    }
  } catch (_) {if(current()){State.serverInfo=null;renderServerInfo();renderStatusPage();renderDashboard();}}
}

const FEATURE_LABELS = {
  library:     { label: 'nav.library',     stable: true },
  search:      { label: 'qh.feature.search',      stable: true },
  streaming:   { label: 'settings.streaming',   stable: true },
  download:    { label: 'qh.feature.download',    stable: true },
  artwork:     { label: 'settings.cover_art',     stable: true },
  playlists:   { label: 'nav.playlists',   stable: true },
  sync_manifest: { label: 'settings.sync',      stable: true },
  import:      { label: 'qh.operation.import',      stable: true },
  playback:    { label: 'qh.feature.playback',    stable: true },
  queue:       { label: 'qh.ui.up_next',       stable: true },
  receivers:   { label: 'settings.receivers',   beta: true },
  rooms:       { label: 'qh.operation.rooms',       future: true },
  events:      { label: 'qh.feature.events',      beta: true },
  transcoding: { label: 'qh.feature.transcoding', future: true },
  token_refresh: { label: 'qh.feature.token_refresh', stable: true },
  aircat_original_v1: { label: 'AirCat Original v1', beta: true },
  home_tls_spki_pinned: { label: 'Home TLS SPKI Pin', beta: true },
};

function hasServerFeature(featureName) {
  var info = State.serverInfo;
  if (!info || !info.features) return null;
  var feats = info.features;
  if (typeof feats === 'object' && !Array.isArray(feats)) {
    if (feats[featureName] === undefined) return null;
    return feats[featureName] === true;
  }
  if (Array.isArray(feats)) {
    return feats.some(function (f) {
      return f === featureName || (f && f.name === featureName && f.enabled !== false);
    });
  }
  return null;
}

function featureBadge(enabled, meta) {
  if (typeof enabled !== 'boolean') {
    return { cls: 'disabled', text: t('qh.link.device.unknown') };
  }
  if (meta?.future && !enabled) return { cls: 'experimental', text: t('qh.feature.planned') };
  if (meta?.beta && enabled) return { cls: 'beta', text: t('qh.feature.beta') };
  if (enabled) return { cls: 'stable', text: t('qh.settings.on') };
  return { cls: 'disabled', text: t('qh.settings.off') };
}
window.featureBadge = featureBadge;

function qhEvaluatePinCapability(info) {
  if (!info || typeof info !== 'object') return 'unknown';
  var svc = typeof info.service === 'string' ? info.service.toLowerCase() : '';
  var strategy = typeof info.auth?.strategy === 'string' ? info.auth.strategy.toUpperCase() : '';
  var isServerCodeStrategy = strategy === 'SERVER_CODE' || strategy === 'CODE' || strategy === 'PIN';
  if (svc !== 'michi-micro-server' || !isServerCodeStrategy) return 'unsupported';
  if (info.features !== undefined && info.features !== null && (typeof info.features !== 'object' || Array.isArray(info.features))) {
    return 'contract_mismatch';
  }
  var hasKey = info.features && typeof info.features === 'object' && Object.prototype.hasOwnProperty.call(info.features, 'pair_start_v1');
  var decl = 'absent';
  if (hasKey) {
    var raw = info.features.pair_start_v1;
    // MS-PH10.4 / R3-B05 strict boolean truth parity with Mobile ServerInfoDto.kt:
    // ONLY JSON booleans (true/false) are valid; strings ("true"/"false"), numbers, null, objects, arrays are invalid -> contract_mismatch.
    if (raw === true) decl = 'enabled';
    else if (raw === false) decl = 'disabled';
    else decl = 'invalid';
  }
  if (decl === 'disabled') return 'unsupported';
  if (decl === 'invalid') return 'contract_mismatch';
  var apiVer = typeof info.api_version === 'string' ? info.api_version.toLowerCase() : '';
  if (apiVer !== 'v1') return 'contract_mismatch';
  return decl === 'enabled' ? 'supported' : 'unknown';
}

function renderServerInfo() {
  const info = State.serverInfo;
  const pinCapEl = $('#qh-pin-capability-note');
  if (pinCapEl) {
    const capState = qhEvaluatePinCapability(info);
    pinCapEl.setAttribute('data-qh-pin-capability', capState);
    const capKey = ({
      supported: 'qh.compat.pin_cap_supported',
      unsupported: 'qh.compat.pin_cap_unsupported',
      unknown: 'qh.compat.pin_cap_unknown',
      contract_mismatch: 'qh.compat.pin_cap_mismatch',
    })[capState] || 'qh.compat.pin_cap_unknown';
    qhLocaleText(pinCapEl, capKey);
  }
  if(!info){for(const id of ['#sidebar-ver','#server-info-id']){const el=$(id);if(el)el.textContent='—';}const grid=$('#features-grid');if(grid)grid.replaceChildren();return;}

  const ver = $('#sidebar-ver');
  if (ver) ver.textContent = info.version || '--';

  const sid = $('#server-info-id');
  if (sid) sid.textContent = info.server_id || '--';

  const grid = $('#features-grid');
  if (!grid) return;
  grid.innerHTML = '';

  Object.keys(FEATURE_LABELS).forEach(key => {
    const meta = FEATURE_LABELS[key];
    const val = Array.isArray(info.features)?hasServerFeature(key):info.features?.[key];
    const fb = featureBadge(val, meta);
    const dotCls = val === true ? 'on' : (val === false ? 'off' : 'unknown');
    const item = document.createElement('div');
    item.className = 'feature-item';
    item.innerHTML =
      '<span class="feature-dot ' + dotCls + '"></span>' +
      esc(Object.hasOwn(_i18n,meta.label)?t(meta.label):meta.label) +
      ' <span class="badge qh-feature-badge ' + fb.cls + '">' + esc(fb.text) + '</span>';
    grid.appendChild(item);
  });
}

// Session reset boundary; called synchronously after generation invalidation where applicable.
function qhResetLiveRefresh(){
  if (typeof _liveRefreshCoordinator !== 'undefined' && _liveRefreshCoordinator) {
    _liveRefreshCoordinator.reset();
  }
}

// Session reset boundary; called synchronously after generation invalidation where applicable.
function qhDisconnectLiveSocket(){
  clearTimeout(qhEventReconnect); qhEventReconnect=null;
  const oldSocket=State.eventWs;State.eventWs=null;
  if(oldSocket){oldSocket.onopen=null;oldSocket.onmessage=null;oldSocket.onclose=null;oldSocket.onerror=null;try{oldSocket.close();}catch(_){}}
}

function qhHandleNetworkOffline() {
  State.status = null;
  qhStatusAt = null;
  ConnectionStatus.setOffline();
  renderOfflineStatus();
  renderStatusPage();
}
function qhHandleNetworkOnline() {
  loadStatus();
  loadServerInfo();
  if (AuthSession.state === 'authenticated') {
    if (!State.eventWs) setupLiveEvents();
    loadCanonicalPlaybackState();
    loadCanonicalQueue();
    scheduleLivePairingRefresh('all');
  }
}

function qhInvalidateLiveAuth(){++_authEpoch;}
