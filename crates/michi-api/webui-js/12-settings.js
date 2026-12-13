
function switchSettingsTab(tab) {
  if(AuthSession.state!=='authenticated') return;
  var target = SETTINGS_TAB_ALIASES[tab] || tab || 'overview';
  if(!QH_FIND_TABS.includes(target))return;
  const back=$('#qh-settings-back');if(back)back.hidden=target==='overview';

  // 1. Update rail navigation items (both legacy .tab[data-stab] and .settings-rail-item)
  $$('.tab[data-stab], .settings-rail-item[data-stab]').forEach(function (b) {
    var isTarget = b.getAttribute('data-stab') === target;
    b.classList.toggle('active', isTarget);
    b.setAttribute('aria-selected', isTarget ? 'true' : 'false');
    b.setAttribute('tabindex', isTarget ? '0' : '-1');
  });

  // 2. Sync mobile select dropdown if present
  var mobSel = $('#settings-rail-mobile');
  if (mobSel && mobSel.value !== target) {
    mobSel.value = target;
  }

  // 3. Toggle content panels
  $$('[id^="stab-"]').forEach(function (t) {
    t.classList.add('hidden');
    t.setAttribute('aria-hidden', 'true');
  });
  var pane = $('#stab-' + target);
  if (pane) {
    pane.classList.remove('hidden');
    pane.setAttribute('aria-hidden', 'false');
    const main = $('#main-content');
    if (main && main.scrollTop > 0) main.scrollTop = 0;
  }

  // 4. Trigger target-specific loaders
  if (target === 'advanced') {
    loadDiagnostics();
    loadJobs();
    stopDevicePolling();
  } else if (target === 'integrations') {
    loadIntegrations();
    stopDevicePolling();
  } else if (target === 'devices') {
    loadRoomGroups();
    qhLoadRoomPicker();
    discoverDevices();
    startDevicePolling();
  } else {
    stopDevicePolling();
    if (target === 'maintenance') {
      checkUpdateStatus();
    }
  }
}

async function getCanonicalServerVersion() {
  if (State.serverInfo && State.serverInfo.version) {
    return State.serverInfo.version;
  }
  const generation=AuthSession.generation,read=qhServerInfoRead;
  try {
    var info = await MichiAPI.serverInfo();
    if(generation!==AuthSession.generation)return '—';
    if(read!==qhServerInfoRead)return State.serverInfo?.version||'—';
    return typeof State.serverInfo?.version==='string'&&State.serverInfo.version?State.serverInfo.version:typeof info?.version==='string'&&info.version?info.version:'—';
  } catch (e) {
    return '—';
  }
}
window.getCanonicalServerVersion = getCanonicalServerVersion;

// Canonical server-settings readback. Runtime parameters and browser preferences have distinct semantics.
const QH_SETTING_CONTROLS = {
  resource_profile:'#settings-resource-profile', stream_profile:'#settings-stream-profile',
  format_policy:'#settings-format-policy', job_max_concurrent:'#settings-job-max-concurrent',
  max_remote_bitrate:'#settings-max-remote-bitrate', remote_sync:'#settings-remote-sync',
  auto_backup_enabled:'#settings-auto-backup', backup_max_keep:'#settings-backup-max-keep',
  reconnect_delay_max:'#settings-reconnect-delay-max', dev_mode:'#settings-dev-mode-select',
  scrobble_enabled:'#settings-scrobble-toggle', sync_name:'#settings-sync-name-input',
  cover_art_enabled:'#settings-cover-art', sidebar_collapsed:'#settings-sidebar-collapsed',
  language:'#lang-select', theme:'.theme-options', sync_peers:'#settings-peers-list'
};
const QH_PREFERENCES = new Set(['language','theme','cover_art_enabled','sidebar_collapsed']);
const QH_BOOLEAN = new Set(['remote_sync','dev_mode','scrobble_enabled','auto_backup_enabled','cover_art_enabled','sidebar_collapsed']);
const QH_RANGES = {job_max_concurrent:[1,32],backup_max_keep:[1,100],reconnect_delay_max:[5,3600],max_remote_bitrate:[32000,20000000]};
const QH_ENUMS = {resource_profile:['eco','balanced','performance'],stream_profile:['original','lossless','opus96','opus160','mp3192','mp3320'],format_policy:['lossless','standard','direct'],language:['en','es','pt','de','fr','it','ru','zh','ja'],theme:['dark','light','system']};
let qhSettings = null, qhSettingsRead = 0, qhSettingsEpoch = 0, qhSettingsBusy = false;
let qhSettingsDraft = null, qhScrobbleObserved = null;
function qhValidSetting(key, value) {
  if (QH_BOOLEAN.has(key)) return typeof value === 'boolean';
  if (QH_RANGES[key]) return Number.isSafeInteger(value) && value >= QH_RANGES[key][0] && value <= QH_RANGES[key][1];
  if (QH_ENUMS[key]) return QH_ENUMS[key].includes(value);
  if (key === 'sync_peers') return Array.isArray(value) && value.every(v => typeof v === 'string');
  return key === 'sync_name' && typeof value === 'string';
}
function qhSettingState(snapshot, key) {
  const preference = QH_PREFERENCES.has(key);
  const active = preference ? snapshot?.[key] : snapshot?.active?.[key];
  const saved = snapshot?.configured_available === false ? undefined : snapshot?.configured?.[key];
  const locked = snapshot?.effective_sources?.[key] === 'environment' ||
    (Array.isArray(snapshot?.env_overrides) && snapshot.env_overrides.includes(key));
  const pending = Array.isArray(snapshot?.pending_restart_fields) && snapshot.pending_restart_fields.includes(key);
  const revision=key==='sync_peers'&&typeof snapshot?.sync_peers_revision==='string'&&/^[a-f0-9]{64}$/.test(snapshot.sync_peers_revision)?snapshot.sync_peers_revision:null;
  const known = snapshot?.configured_available !== false && qhValidSetting(key, active) && qhValidSetting(key, saved) && (!preference || active === saved) && (key!=='sync_peers'||revision!==null);
  const different = known && JSON.stringify(active) !== JSON.stringify(saved);
  // An unexplained difference is not proof of a restart requirement or of application.
  return {active,saved,locked,pending,known,different,preference,revision};
}
function qhScrobbleEvidence(snapshot, observed) {
  const saved=qhSettingState(snapshot,'scrobble_enabled');
  if(!saved.known || typeof observed!=='boolean')return 'unknown';
  return observed===saved.saved ? (observed?'on':'off') : 'different';
}
function qhBrowserPreference(key) {
  if(key==='language')return _currentLang;
  if(key==='theme')return document.documentElement.dataset.themePreference;
  const value=document.documentElement.getAttribute(key==='cover_art_enabled'?'data-cover-art':'data-sidebar-collapsed');
  return value==='true'?true:value==='false'?false:null;
}
async function qhApplySavedPreference(key,value,current) {
  if(!QH_PREFERENCES.has(key))return true;
  if(!current())return false;
  if(key==='language'){
    if(_currentLang!==value || !Object.keys(_i18n).length){if(!await loadI18n(value,current)||!current())return false;}
    localStorage.setItem('michi_lang_manual','true');
  }else if(key==='theme'){setTheme(value,false);localStorage.setItem('michi_theme_manual','true');}
  else if(key==='cover_art_enabled')applyCoverArtPreference(value);
  else if(key==='sidebar_collapsed')applySidebarPreference(value);
  return current()&&qhBrowserPreference(key)===value;
}
function qhValueText(key, value, el) {
  if (!qhValidSetting(key,value)) return '—';
  if (key === 'sync_peers') return String(value.length);
  if (key === 'theme') return value === 'dark' ? t('qh.ui.dark') : value === 'light' ? t('qh.ui.light') : t('qh.ui.system');
  if (el?.options) {
    const option = Array.from(el.options).find(o => o.value === String(value));
    if (option) return option.textContent;
  }
  if (key === 'max_remote_bitrate') return String(value / 1000) + ' kbps';
  if (typeof value === 'boolean') return t(value ? 'qh.settings.on' : 'qh.settings.off');
  return String(value);
}
function qhRenderSettings() {
  Object.entries(QH_SETTING_CONTROLS).forEach(([key,selector]) => {
    const el = $(selector); if (!el) return;
    const state = qhSettingState(qhSettings,key);
    const draft = qhSettingsDraft?.key === key ? qhSettingsDraft : null;
    const editable = AuthSession.state==='authenticated' && state.known && !state.locked && !qhSettingsBusy && !qhServicesBusy && (!qhSettingsDraft || !!draft);
    const value = draft ? draft.value : state.saved;
    el.dataset.truthState = state.known ? 'known' : 'unknown';
    if (key === 'theme') {
      el.querySelectorAll('button').forEach(btn => {btn.disabled = !editable; btn.setAttribute('aria-pressed',String(btn.dataset.themeOption === document.documentElement.dataset.themePreference));});
    } else if (key === 'sync_peers') {
      renderSyncPeers(state.known ? state.saved : null);
      const migration=qhPeerMigration(state.saved),peerEditable=editable&&!draft;
      const input = $('#settings-new-peer'); if (input) input.disabled = !peerEditable||migration.needed;
      const add = $('#qh-add-peer'); if (add) add.disabled = !peerEditable||migration.needed;
      el.querySelectorAll('button').forEach(btn => {btn.disabled = !peerEditable||(migration.needed&&btn.dataset.qhPeerAction!=='migrate');});
    } else {
      if (el.tagName === 'SELECT' && state.known && key === 'max_remote_bitrate' && !Array.from(el.options).some(o => o.value === String(value))) {
        const option = document.createElement('option'); option.value = String(value); option.textContent = qhValueText(key,value); option.dataset.qhCustom = 'true'; el.append(option);
      }
      if (state.known && (!draft || qhValidSetting(key,value))) el.value = String(value);
      else if (!draft) el.value = '';
      if (key === 'language' && state.known && !draft && localStorage.getItem('michi_lang_manual')) el.value = _currentLang;
      el.disabled = !editable;
    }
    const row = el.closest('.panel-row'); if (!row) return;
    let status = row.querySelector('.qh-setting-state');
    if (!status) {
      status = document.createElement('div'); status.className = 'qh-setting-state';
      status.id = 'qh-state-' + key; status.setAttribute('role','status'); row.append(status);
      const desc=(el.getAttribute('aria-describedby')||'').split(/\s+/).filter(Boolean); if(!desc.includes(status.id))desc.push(status.id); el.setAttribute('aria-describedby',desc.join(' '));
    }
    const activeValue = state.preference ? qhBrowserPreference(key) : state.active;
    const activeText = qhValueText(key,activeValue,el), savedText = qhValueText(key,state.saved,el);
    let message = !state.known ? 'qh.settings.unknown' : state.locked ? 'qh.settings.locked' :
      state.preference ? 'qh.settings.preference' : state.pending ? 'qh.settings.pending' :
      state.different ? 'qh.settings.unverified' : 'qh.settings.applied';
    const observedMessage=t(message,{active:activeText,saved:savedText});
    if (draft) message = qhSettingsBusy ? 'qh.settings.saving' : draft.error ? 'qh.settings.error' : 'qh.settings.unverified';
    const focusAction=status.contains(document.activeElement)?document.activeElement.dataset.qhSettingAction:null;
    const confirmedEqual = state.known && !state.locked && !state.pending && !state.different && !draft && JSON.stringify(activeValue) === JSON.stringify(state.saved);
    if (confirmedEqual) {
      const compactText = (state.preference && key === 'theme' && activeValue === 'system' && typeof resolvedTheme === 'function')
        ? activeText + ' (' + qhValueText('theme', resolvedTheme('system'), el) + ')'
        : activeText;
      status.textContent = compactText;
      status.title = observedMessage;
      status.dataset.synced = 'true';
    } else {
      status.textContent = t(message,{active:activeText,saved:savedText})+(draft&&draft.error?' '+observedMessage:'');
      status.removeAttribute('title');
      delete status.dataset.synced;
    }
    if(key==='scrobble_enabled'&&state.known)status.append(document.createTextNode(' '+t('qh.settings.scrobble_'+qhScrobbleEvidence(qhSettings,qhScrobbleObserved))));
    status.dataset.state = draft?.error ? 'error' : state.pending || state.locked ? 'notice' : 'neutral';
    if (draft && !qhSettingsBusy) {
      const retry = document.createElement('button'); retry.type='button'; retry.className='btn btn-sm btn-ghost'; retry.textContent=t('qh.settings.retry');retry.dataset.qhSettingAction='retry';
      retry.disabled = !qhValidSetting(key,draft.value) || state.locked; retry.addEventListener('click',async()=>{
        if (qhSettingsBusy) return;
        const epoch=qhSettingsEpoch;
        if (await loadSettings() && epoch===qhSettingsEpoch && qhSettingsDraft===draft) {
          const latest=qhSettingState(qhSettings,key);
          if (JSON.stringify(latest.saved) !== JSON.stringify(draft.baseSaved) && JSON.stringify(latest.saved) !== JSON.stringify(draft.value)) {
            // Another client changed the same setting. Never replay an old list or scalar blindly.
            draft.error=true; qhRenderSettings(); return;
          }
          await saveSetting(key,draft.value);
        }
      });
      const cancel = document.createElement('button'); cancel.type='button'; cancel.className='btn btn-sm btn-ghost'; cancel.textContent=t('qh.settings.discard');cancel.dataset.qhSettingAction='discard';
      cancel.addEventListener('click',()=>{qhSettingsDraft=null;qhRenderSettings();}); status.append(retry,cancel);if(focusAction==='retry'&&!retry.disabled)retry.focus();else if(focusAction==='discard')cancel.focus();
    }
  });
  renderRestartBanner(qhSettings?.restart_required === true);
}
function qhClearSettingsOverview(){
  for(const id of ['#settings-port','#settings-version','#settings-commit','#settings-platform','#settings-ffmpeg','#settings-ffmpeg-avail','#settings-watcher-status','#settings-music-paths','#settings-sync-name','#settings-cors','#settings-auth','#settings-dev-mode','#settings-scrobble','#settings-scan-concurrency','#settings-max-transcodes','#settings-db-pool']){
    const el=$(id);if(el){qhLocaleValue(el,null);if(el.classList.contains('badge'))el.className='badge disabled';}
  }
}
function resetQhSettings() {
  ++qhSettingsEpoch; ++qhSettingsRead; qhCancelLocaleRead(); qhSettings = null; qhSettingsDraft = null; qhSettingsBusy = false; qhScrobbleObserved=null;
  qhClearSettingsOverview();qhRenderSettings();
}

function classifyWatcherStatus(response) {
  const scan=Array.isArray(response?.modules)?response.modules.find(m=>m?.name==='scan'):null;
  return scan?.enabled===false?'disabled':scan?.enabled===true?'enabled_unverified':'unknown';
}
async function loadSettings(writeReadback = false) {
  if (AuthSession.state !== 'authenticated' || (qhSettingsBusy && writeReadback !== true)) return false;
  const read = ++qhSettingsRead, epoch = qhSettingsEpoch;
  const current = () => read === qhSettingsRead && epoch === qhSettingsEpoch && AuthSession.state === 'authenticated';
  try {
    var s = await MichiAPI.settings();
    if (!current()) return false;
    if (!s || typeof s !== 'object' || Array.isArray(s)) throw Error('invalid settings response');
    if (!$('#settings-port')) return false;
    $('#settings-port').textContent = Number.isInteger(s.port)&&s.port>0&&s.port<=65535?String(s.port):'—';
    var canonicalVersion = await getCanonicalServerVersion();
    if (!current()) return false;
    if ($('#settings-version')) $('#settings-version').textContent = canonicalVersion;
    if ($('#settings-commit')) $('#settings-commit').textContent = typeof s.commit==='string'&&s.commit?s.commit.slice(0,10):'—';
    if ($('#settings-platform')) $('#settings-platform').textContent = typeof s.deployment_platform==='string'&&s.deployment_platform?s.deployment_platform:'—';
    if ($('#update-current-version')) $('#update-current-version').textContent = canonicalVersion;
    qhRenderLocalizedBadge($('#settings-ffmpeg'),s.ffmpeg_available,'qh.legacy.available','qh.legacy.not_found','qh.legacy.unavailable');
    qhRenderLocalizedBadge($('#settings-ffmpeg-avail'),s.ffmpeg_available,'qh.legacy.available','qh.legacy.not_found','qh.legacy.unavailable');
    qhSettings = s; qhScrobbleObserved=null;
    // Prefer confirmed server values unless a browser-local language/theme override exists.
    for(const key of QH_PREFERENCES){
      const p=qhSettingState(s,key);if(!p.known || qhSettingsDraft?.key===key)continue;
      if(key==='cover_art_enabled')applyCoverArtPreference(p.saved);
      else if(key==='sidebar_collapsed')applySidebarPreference(p.saved);
      else if(key==='theme'&&!localStorage.getItem('michi_theme_manual'))setTheme(p.saved,false);
      else if(key==='language'&&!localStorage.getItem('michi_lang_manual')&&p.saved!==_currentLang){await loadI18n(p.saved,current);if(!current())return false;}
    }
    qhRenderSettings();
    try {const observed=await MichiAPI.getScrobbleStatus();if(!current())return false;qhScrobbleObserved=observed?.configuration_available!==false&&typeof observed?.scrobble_enabled==='boolean'?observed.scrobble_enabled:null;}
    catch(_){if(!current())return false;qhScrobbleObserved=null;}
    qhRenderSettings();

    // Dynamic Watcher Status with honest fail-closed fallback
    var watcherEl = $('#settings-watcher-status');
    if (watcherEl) {
      try {
        var modRes = await MichiAPI.modules();
        if (!current()) return false;
        const status=classifyWatcherStatus(modRes);
        watcherEl.className='badge disabled';
        qhLocaleText(watcherEl,{disabled:'qh.legacy.watcher_off',enabled_unverified:'qh.legacy.watcher_unknown',unknown:'qh.legacy.unavailable'}[status]);
      } catch (e) {
        if (!current()) return false;
        watcherEl.className = 'badge disabled';
        qhLocaleText(watcherEl,'qh.legacy.unavailable');
      }
    }


    const paths=$('#settings-music-paths');
    qhLocaleValue(paths,Array.isArray(s.music_paths)?(s.music_paths.length?s.music_paths.join('\n'):qhLocaleKey('qh.scan.no_paths')):null);
    qhLocaleValue($('#settings-sync-name'),typeof s.sync_name==='string'&&s.sync_name.trim()?s.sync_name:null);
    qhLocaleValue($('#settings-cors'),typeof s.cors_origin==='string'&&s.cors_origin?s.cors_origin:qhLocaleKey('qh.legacy.unavailable'));
    qhRenderLocalizedBadge($('#settings-auth'),s.auth_enabled,'qh.ui.enabled','qh.ui.disabled','qh.legacy.unavailable');
    qhRenderLocalizedBadge($('#settings-dev-mode'),s.dev_mode,'qh.settings.on','qh.settings.off','qh.legacy.unavailable');
    qhLocaleText($('#settings-scrobble'),'qh.settings.scrobble_'+qhScrobbleEvidence(qhSettings,qhScrobbleObserved));
    updateScrobbleStatusUI();

    for(const [id,value] of [['#settings-scan-concurrency',s.effective_scan_workers],['#settings-max-transcodes',s.effective_transcode_workers],['#settings-db-pool',s.effective_db_pool]]){
      qhLocaleValue($(id),Number.isFinite(value)?String(value):qhLocaleKey('qh.legacy.unavailable'));
    }

    return current();
  } catch (e) {
    if (!current()) return false;
    qhSettings = null; qhScrobbleObserved=null; qhClearSettingsOverview();qhRenderSettings();
    console.warn('settings: load failed');
    showToast(t('settings.unable_load'),true,'settings.unable_load');
    return false;
  }
}

function applyCoverArtPreference(enabled) {
  if (document.documentElement) document.documentElement.setAttribute('data-cover-art', enabled ? 'true' : 'false');
  if (document.body) {
    if (!enabled) {
      document.body.classList.add('hide-cover-art');
    } else {
      document.body.classList.remove('hide-cover-art');
    }
  }
}

function applySidebarPreference(collapsed) {
  if (document.documentElement) document.documentElement.setAttribute('data-sidebar-collapsed', collapsed ? 'true' : 'false');
  var sidebar = $('#sidebar') || $('.sidebar');
  if (sidebar) {
    if (collapsed) {
      sidebar.classList.add('collapsed');
    } else {
      sidebar.classList.remove('collapsed');
    }
  }
  if (document.body) document.body.classList.toggle('sidebar-collapsed', !!collapsed);
}

window.applyCoverArtPreference = applyCoverArtPreference;
window.applySidebarPreference = applySidebarPreference;

// WUI-K14-DEV10: provider configuration and upstream verification are distinct.
let qhServicesRead=0,qhServicesBusy=null,qhServicesState=null;
function qhResetProviderState(){++qhServicesRead;qhServicesBusy=null;qhServicesState=null;}
function qhResetProviderPresentation(){
  for(const id of ['#settings-lb-token','#settings-lfm-token']){const el=$(id);if(el)el.value='';}
  for(const id of ['#settings-lb-result','#settings-lfm-result']){const el=$(id);if(el)el.textContent='';}
}
const QH_PROVIDERS={lb:{provider:'listenbrainz',save:'setListenBrainz',test:'testListenBrainz',remove:'disconnectListenBrainz',saveHandler:'saveListenBrainzToken',testHandler:'testListenBrainz',removeHandler:'disconnectListenBrainz'},lfm:{provider:'lastfm',save:'setLastFm',test:'testLastFm',remove:'disconnectLastFm',saveHandler:'saveLastFmToken',testHandler:'testLastFm',removeHandler:'disconnectLastFm'}};
function qhServiceMessage(selector,key,params){const el=$(selector);if(el){qhLocaleText(el,key,params);el.setAttribute('role','status');}}
function qhServiceButton(handler){return $('#stab-integrations button[data-qh-click="'+handler.replace(/[A-Z]/g,c=>'-'+c.toLowerCase())+'"]');}
function qhProviderState(raw,id){
  const p=QH_PROVIDERS[id].provider,c=raw?.[p+'_configured'],r=raw?.[p+'_ready'],m=raw?.[p+'_managed_by'];
  if(raw?.configuration_available===false||typeof raw?.scrobble_enabled!=='boolean'||typeof c!=='boolean'||typeof r!=='boolean'||(r&&(!c||!raw.scrobble_enabled))||(![undefined,null,'environment','config'].includes(m))||(m==='config'&&!c)||(c&&!['config','environment'].includes(m)))return {known:false};
  return {known:true,configured:c,ready:r,managed:m==='environment'};
}
function qhRenderServices(){
  const allowed=AuthSession.state==='authenticated';
  for(const [id,p] of Object.entries(QH_PROVIDERS)){
    const state=qhProviderState(qhServicesState,id),busy=!!qhServicesBusy||qhSettingsBusy,known=allowed&&state.known;
    const badge=$('#settings-'+id+'-status'),input=$('#settings-'+id+'-token');
    if(badge){badge.textContent=t(!known?'qh.service.unknown':state.managed?'qh.service.managed':!state.configured?'qh.service.unconfigured':state.ready?'qh.service.ready':'qh.service.configured');badge.className='badge '+(!known?'disabled':state.ready?'format':'warning');}
    if(input){input.disabled=!known||state.managed||busy;input.autocomplete='off';input.removeAttribute('aria-label');}
    const save=qhServiceButton(p.saveHandler),test=qhServiceButton(p.testHandler),remove=qhServiceButton(p.removeHandler);
    if(save){save.disabled=!known||state.managed||busy;save.className='btn btn-sm '+(state.configured?'btn-ghost':'btn-primary');save.textContent=t(state.configured?'qh.service.replace':'qh.service.save');}
    if(test){test.disabled=!known||!state.configured||busy;test.className='btn btn-sm '+(state.configured?'btn-primary':'btn-ghost');}
    if(remove){remove.disabled=!known||state.managed||!state.configured||busy;remove.hidden=!known||state.managed||!state.configured;}
  }
}
async function updateScrobbleStatusUI(internal=false){
  if(AuthSession.state!=='authenticated'||(qhServicesBusy&&!internal))return false;
  const epoch=qhLibraryEpoch,read=++qhServicesRead,current=()=>qhLinkCurrent(epoch)&&read===qhServicesRead;
  qhServicesState=null;qhRenderServices();
  try{const raw=await MichiAPI.getScrobbleStatus();if(!current())return false;qhServicesState=raw;qhRenderServices();return true;}
  catch(_){if(current())qhRenderServices();return false;}
}
async function qhProviderAction(id,action){
  if(!canPerformProtectedAction()||qhServicesBusy||qhSettingsBusy)return;
  const p=QH_PROVIDERS[id],input=$('#settings-'+id+'-token'),selector='#settings-'+id+'-result',token=input?.value.trim()||'';
  const before=qhProviderState(qhServicesState,id),epoch=qhLibraryEpoch;
  if(!before.known||(action!=='test'&&before.managed)||(action!=='save'&&!before.configured))return;
  if(action==='save'&&!token){qhServiceMessage(selector,'qh.settings.invalid');return;}
  if(action==='remove'&&!window.confirm(t('qh.service.confirm_remove')))return;
  if(action==='save'&&!window.confirm(t('qh.service.confirm_save')))return;
  const op={};qhServicesBusy=op;const current=()=>qhLinkCurrent(epoch)&&qhServicesBusy===op;
  qhRenderServices();qhRenderSettings();qhServiceMessage(selector,'common.loading');
  try{
    if(!await updateScrobbleStatusUI(true)||!current())throw Error('Read unavailable');
    const fresh=qhProviderState(qhServicesState,id);
    if(!fresh.known||(action!=='test'&&fresh.managed)||(action!=='save'&&!fresh.configured))throw Error('State changed');
    const res=action==='save'?await MichiAPI[p.save](token):await MichiAPI[p[action]]();if(!current())return;
    if(res?.provider!==p.provider||res.status!==({save:'configured',test:'ok',remove:'disconnected'}[action])||((action==='test'||(action==='save'&&id==='lb'))&&res.valid!==true))throw Error('Unconfirmed receipt');
    if(action==='save'||action==='remove'){if(input)input.value='';if(!await updateScrobbleStatusUI(true)||!current())throw Error('Readback unavailable');const observed=qhProviderState(qhServicesState,id);if(!observed.known||observed.managed||observed.configured!==(action==='save'))throw Error('Readback differs');}
    qhServiceMessage(selector,action==='test'?'qh.service.verified':action==='save'?'qh.service.saved':'qh.service.removed');
    if(action!=='test')void loadSettings();
  }catch(_){if(current()){if(action!=='test')qhServicesState=null;qhServiceMessage(selector,'qh.service.unconfirmed');}}
  finally{if(current()){qhServicesBusy=null;qhRenderServices();qhRenderSettings();}}
}
function saveListenBrainzToken(){if(!canPerformProtectedAction())return;return qhProviderAction('lb','save');}
function saveLastFmToken(){if(!canPerformProtectedAction())return;return qhProviderAction('lfm','save');}
function disconnectListenBrainz(){if(!canPerformProtectedAction())return;return qhProviderAction('lb','remove');}
function testListenBrainz(){if(!canPerformProtectedAction())return;return qhProviderAction('lb','test');}
function disconnectLastFm(){if(!canPerformProtectedAction())return;return qhProviderAction('lfm','remove');}
function testLastFm(){if(!canPerformProtectedAction())return;return qhProviderAction('lfm','test');}
window.updateScrobbleStatusUI = updateScrobbleStatusUI;
window.saveListenBrainzToken = saveListenBrainzToken;
window.disconnectListenBrainz = disconnectListenBrainz;
window.testListenBrainz = testListenBrainz;
window.saveLastFmToken = saveLastFmToken;
window.disconnectLastFm = disconnectLastFm;
window.testLastFm = testLastFm;

function renderRestartBanner(required) {
  let banner = $('#settings-restart-banner');
  if (!required) { if (banner) banner.remove(); return; }
  const target = $('#page-settings .hero') || $('#page-settings');
  if (!target) return;
  if (!banner) { banner = document.createElement('div'); banner.id='settings-restart-banner'; banner.className='qh-settings-banner'; banner.setAttribute('role','status'); target.append(banner); }
  banner.textContent = t('qh.settings.restart');
}

function qhRequestSettingChange(key,value) {
  const current=qhSettingState(qhSettings,key);
  if(!canPerformProtectedAction()||qhSettingsBusy||qhServicesBusy||qhSettingsDraft||!current.known||current.locked||!qhValidSetting(key,value)){qhRenderSettings();return;}
  if(value===current.saved)return;
  const epoch=qhSettingsEpoch, saved=JSON.stringify(current.saved);
  qhRenderSettings(); // Restore actual saved value until user explicitly confirms.
  showModal(()=>t('qh.field.'+key),()=>t('qh.help.'+key)+' '+t('qh.confirm.change'),()=>t('common.confirm'),()=>{
    const now=qhSettingState(qhSettings,key);
    if(epoch!==qhSettingsEpoch||AuthSession.state!=='authenticated'||qhSettingsBusy||qhServicesBusy||qhSettingsDraft||!now.known||now.locked||JSON.stringify(now.saved)!==saved){qhRenderSettings();return;}
    saveSetting(key,value);
  });
}

function qhSetSettingsSaveStatus(state, messageKey) {
  const el = $('#qh-settings-save-status');
  if (!el) return;
  if (!state) {
    el.className = 'pairing-banner hidden';
    el.textContent = '';
    return;
  }
  el.textContent = '';
  el.className = 'pairing-banner ' + (state === 'conflict' || state === 'error' ? 'pairing-banner--warn' : state === 'saved' ? 'pairing-banner--ok' : '');
  const span = document.createElement('span');
  span.textContent = t(messageKey || (state === 'saving' ? 'qh.settings.saving' : state === 'saved' ? 'qh.settings.saved' : state === 'conflict' ? 'qh.settings.conflict' : 'qh.settings.error'));
  el.appendChild(span);
  if (state === 'conflict') {
    const btn = document.createElement('button');
    btn.type = 'button';
    btn.className = 'btn btn-sm btn-primary';
    btn.textContent = t('qh.access.reload_latest');
    btn.addEventListener('click', () => { qhSettingsDraft = null; qhSetSettingsSaveStatus(null); void loadSettings(true); });
    el.appendChild(btn);
  }
}

async function saveSetting(key, value) {
  if (!canPerformProtectedAction() || qhSettingsBusy || qhServicesBusy || !Object.hasOwn(QH_SETTING_CONTROLS,key)) {qhRenderSettings();return false;}
  const state = qhSettingState(qhSettings,key);
  if (!state.known || state.locked || (qhSettingsDraft && qhSettingsDraft.key !== key)) {qhRenderSettings();return false;}
  if (!qhValidSetting(key,value)) { qhRenderSettings(); showToast(t('qh.settings.invalid'),true,'qh.settings.invalid'); return false; }
  if (qhSettingsDraft && JSON.stringify(state.saved)!==JSON.stringify(qhSettingsDraft.baseSaved) && JSON.stringify(state.saved)!==JSON.stringify(value)) {
    qhRenderSettings(); if (typeof qhSetSettingsSaveStatus === 'function') qhSetSettingsSaveStatus('conflict'); showToast(t('qh.settings.error'),true,'qh.settings.error'); return false;
  }
  const epoch = qhSettingsEpoch;
  const current = () => epoch === qhSettingsEpoch && AuthSession.state === 'authenticated';
  qhSettingsBusy = true; qhSettingsDraft = {key,value,baseSaved:state.saved,error:false}; ++qhSettingsRead; if (typeof qhSetSettingsSaveStatus === 'function') qhSetSettingsSaveStatus('saving'); qhRenderSettings(); qhRenderServices();
  let accepted = false;
  try {
    if (JSON.stringify(state.saved) === JSON.stringify(value)) {
      const refreshed=await loadSettings(true);if(!current())return false;
      const latest=qhSettingState(qhSettings,key);
      if(!refreshed||!latest.known||latest.locked||JSON.stringify(latest.saved)!==JSON.stringify(value))throw Error('Unconfirmed current value');
      if(!await qhApplySavedPreference(key,value,current)||!current())throw Error('Preference not applied');
      qhSettingsDraft=null; if (typeof qhSetSettingsSaveStatus === 'function') qhSetSettingsSaveStatus('saved'); return true;
    }
    if (key === 'sync_peers') {
      const refreshed = await loadSettings(true);
      if (!current()) return false;
      const latest = qhSettingState(qhSettings,key);
      if (!refreshed || !latest.known || latest.locked || latest.revision!==state.revision || JSON.stringify(latest.saved)!==JSON.stringify(state.saved)) throw Error('peer list changed');
    }
    const body={[key]:value};
    if(key==='sync_peers')body.expected_sync_peers_revision=state.revision;
    else body.expected_setting_value={field:key,value:state.saved};
    const res = await MichiAPI.updateSettings(body);
    if (!current()) return false;
    if (res?.status !== 'settings_updated') throw Error('unconfirmed write');
    accepted = true;
    const read = await loadSettings(true);
    if (!current()) return false;
    const confirmed=qhSettingState(qhSettings,key);
    if (!read || !confirmed.known || confirmed.locked || JSON.stringify(confirmed.saved) !== JSON.stringify(value)) throw Error('unconfirmed readback');
    if(!await qhApplySavedPreference(key,value,current))throw Error('Preference not applied');
    if(!current())return false;
    qhSettingsDraft = null;
    if (typeof qhSetSettingsSaveStatus === 'function') qhSetSettingsSaveStatus('saved');
    showToast(t('toast.updated'),false,'toast.updated');
    return true;
  } catch (err) {
    if (!current()) return false;
    // A write may have reached the server even if transport or readback failed. Do not retry automatically.
    qhSettingsDraft.error = true;
    if (accepted) qhSettingsDraft.unverified = true;
    if (typeof qhSetSettingsSaveStatus === 'function') qhSetSettingsSaveStatus(err?.status === 409 ? 'conflict' : 'error');
    showToast(t('qh.settings.error'),true,'qh.settings.error');
    return false;
  } finally {
    if (current()) { qhSettingsBusy = false; qhRenderSettings(); qhRenderServices(); }
  }
}
