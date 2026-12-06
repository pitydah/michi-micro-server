

// ── Settings ─────────────────────────────────────────────────────
const SETTINGS_TAB_ALIASES = {
  overview: 'overview',
  general: 'general',
  library: 'library',
  streaming: 'streaming',
  devices: 'devices',
  integrations: 'integrations',
  maintenance: 'maintenance',
  advanced: 'advanced',
  // Legacy aliases
  diagnostics: 'advanced',
  jobs: 'advanced',
  network: 'advanced',
  sync: 'library',
  audio: 'integrations',
  webhook: 'integrations',
  receivers: 'devices',
  handoff: 'streaming',
  backup: 'maintenance',
  updates: 'maintenance'
};

// WUI-K11: a single static, non-secret index over existing settings destinations.
const QH_FIND_TABS = ["overview", "general", "library", "streaming", "devices", "integrations", "maintenance", "advanced"];
const QH_FIND_ITEMS = [
  {
    "tab": "general",
    "selector": "#lang-select",
    "title": "qh.field.language",
    "help": "qh.help.language",
    "key": "language",
    "aliases": "UI language Idioma translation traduccion castellano español idioma"
  },
  {
    "tab": "general",
    "selector": ".theme-options",
    "title": "qh.field.theme",
    "help": "qh.help.theme",
    "key": "theme",
    "aliases": "Appearance Apariencia dark light night day tema oscuro claro noche"
  },
  {
    "tab": "general",
    "selector": "#settings-cover-art",
    "title": "qh.field.cover_art_enabled",
    "help": "qh.help.cover_art_enabled",
    "key": "cover_art_enabled",
    "aliases": "Album artwork Carátulas cover portada album image imagen"
  },
  {
    "tab": "general",
    "selector": "#settings-sidebar-collapsed",
    "title": "qh.field.sidebar_collapsed",
    "help": "qh.help.sidebar_collapsed",
    "key": "sidebar_collapsed",
    "aliases": "Sidebar at startup Barra lateral al abrir compact collapse navigation menu compacto menú"
  },
  {
    "tab": "streaming",
    "selector": "#settings-stream-profile",
    "title": "qh.field.stream_profile",
    "help": "qh.help.stream_profile",
    "key": "stream_profile",
    "aliases": "Playback quality Calidad de reproducción flac mp3 opus lossless hi res sin perdida sonido audio calidad"
  },
  {
    "tab": "streaming",
    "selector": "#settings-format-policy",
    "title": "qh.field.format_policy",
    "help": "qh.help.format_policy",
    "key": "format_policy",
    "aliases": "Format compatibility Compatibilidad de formatos codec format conversion transcode convertir codec"
  },
  {
    "tab": "streaming",
    "selector": "#settings-max-remote-bitrate",
    "title": "qh.field.max_remote_bitrate",
    "help": "qh.help.max_remote_bitrate",
    "key": "max_remote_bitrate",
    "aliases": "Remote audio bitrate limit Límite de audio remoto bandwidth data rate bitrate ancho de banda datos fuera de casa"
  },
  {
    "tab": "integrations",
    "selector": "#settings-scrobble-toggle",
    "title": "qh.field.scrobble_enabled",
    "help": "qh.help.scrobble_enabled",
    "key": "scrobble_enabled",
    "aliases": "Record listening activity Registrar lo que escuchas privacy listening history historial privacidad scrobbling"
  },
  {
    "tab": "maintenance",
    "selector": "#settings-auto-backup",
    "title": "qh.field.auto_backup_enabled",
    "help": "qh.help.auto_backup_enabled",
    "key": "auto_backup_enabled",
    "aliases": "Automatic backups Copias automáticas schedule automatic automatico respaldo"
  },
  {
    "tab": "maintenance",
    "selector": "#settings-backup-max-keep",
    "title": "qh.field.backup_max_keep",
    "help": "qh.help.backup_max_keep",
    "key": "backup_max_keep",
    "aliases": "Backups to keep Copias conservadas retention retencion conservar respaldo"
  },
  {
    "tab": "advanced",
    "selector": "#settings-resource-profile",
    "title": "qh.field.resource_profile",
    "help": "qh.help.resource_profile",
    "key": "resource_profile",
    "aliases": "Server performance Rendimiento del servidor cpu ram memory rendimiento memoria"
  },
  {
    "tab": "advanced",
    "selector": "#settings-job-max-concurrent",
    "title": "qh.field.job_max_concurrent",
    "help": "qh.help.job_max_concurrent",
    "key": "job_max_concurrent",
    "aliases": "Concurrent jobs Tareas simultáneas workers concurrency concurrencia procesos"
  },
  {
    "tab": "advanced",
    "selector": "#settings-remote-sync",
    "title": "qh.field.remote_sync",
    "help": "qh.help.remote_sync",
    "key": "remote_sync",
    "aliases": "Sync with other servers Sincronización con otros servidores sync sincronizar sincronizacion"
  },
  {
    "tab": "advanced",
    "selector": "#settings-dev-mode-select",
    "title": "qh.field.dev_mode",
    "help": "qh.help.dev_mode",
    "key": "dev_mode",
    "aliases": "Development web access Acceso web de desarrollo cors development developers seguridad desarrollo"
  },
  {
    "tab": "advanced",
    "selector": "#settings-sync-name-input",
    "title": "qh.field.sync_name",
    "help": "qh.help.sync_name",
    "key": "sync_name",
    "aliases": "Synchronization name Nombre de sincronización node nodo nombre"
  },
  {
    "tab": "advanced",
    "selector": "#settings-peers-list",
    "title": "qh.field.sync_peers",
    "help": "qh.help.sync_peers",
    "key": "sync_peers",
    "aliases": "Other music servers Otros servidores de música peer host address direccion ip servidores"
  },
  {
    "tab": "advanced",
    "selector": "#settings-reconnect-delay-max",
    "title": "qh.field.reconnect_delay_max",
    "help": "qh.help.reconnect_delay_max",
    "key": "reconnect_delay_max",
    "aliases": "Maximum reconnect delay Espera máxima de reconexión retry reconnect reintento tiempo segundos"
  },
  {
    "tab": "library",
    "selector": "#settings-music-paths",
    "title": "qh.operation.paths",
    "aliases": "Music folders Carpetas de música"
  },
  {
    "tab": "library",
    "selector": "#qh-settings-scan",
    "title": "qh.operation.scan",
    "aliases": "Update library Actualizar biblioteca"
  },
  {
    "tab": "library",
    "selector": "#settings-file-input",
    "title": "qh.operation.import",
    "aliases": "Import music Importar música"
  },
  {
    "tab": "library",
    "selector": "#sync-playlist-name",
    "title": "qh.operation.playlist",
    "aliases": "Create playlist Crear lista de reproducción"
  },
  {
    "tab": "streaming",
    "selector": "#handoff-track-id",
    "title": "qh.operation.handoff",
    "aliases": "Continue playback on server Continuar reproducción en el servidor"
  },
  {
    "tab": "devices",
    "selector": "#home-trust-panel",
    "title": "qh.operation.trust",
    "aliases": "Device authorization Autorización de dispositivos"
  },
  {
    "tab": "devices",
    "selector": "#btn-refresh-devices",
    "title": "qh.operation.devices",
    "aliases": "Find devices Buscar dispositivos"
  },
  {
    "tab": "devices",
    "selector": "#rg-name",
    "title": "qh.operation.rooms",
    "aliases": "Room groups Grupos de habitaciones"
  },
  {
    "tab": "integrations",
    "selector": "#settings-lb-status",
    "title": "qh.operation.listenbrainz",
    "aliases": "ListenBrainz ListenBrainz"
  },
  {
    "tab": "integrations",
    "selector": "#settings-lfm-status",
    "title": "qh.operation.lastfm",
    "aliases": "Last.fm Last.fm"
  },
  {
    "tab": "integrations",
    "selector": "#webhook-status",
    "title": "qh.operation.webhook",
    "aliases": "Webhook Webhook"
  },
  {
    "tab": "integrations",
    "selector": "#ha-discovery-status",
    "title": "qh.operation.ha",
    "aliases": "Home Assistant Home Assistant"
  },
  {
    "tab": "maintenance",
    "selector": "#update-channel-select",
    "title": "qh.operation.updates",
    "aliases": "Check updates Buscar actualizaciones"
  },
  {
    "tab": "maintenance",
    "selector": "#qh-settings-backup",
    "title": "qh.operation.backup",
    "aliases": "Download backup Descargar copia de seguridad"
  },
  {
    "tab": "maintenance",
    "selector": "#qh-settings-restore",
    "title": "qh.operation.restore",
    "aliases": "Restore data Restaurar datos"
  },
  {
    "tab": "maintenance",
    "selector": "#verify-integrity-btn",
    "title": "qh.operation.integrity",
    "aliases": "Check database Comprobar base de datos"
  },
  {
    "tab": "advanced",
    "selector": "#diag-status",
    "title": "qh.operation.diagnostics",
    "aliases": "Diagnostics Diagnóstico"
  },
  {
    "tab": "advanced",
    "selector": "#jobs-list",
    "title": "qh.operation.jobs",
    "aliases": "Job queue Cola de tareas"
  },
  {
    "tab": "overview",
    "selector": "#settings-version",
    "title": "qh.operation.version",
    "aliases": "Server version Versión del servidor"
  }
];
function qhFindNormalize(text) {
  return String(text || '').normalize('NFKD').replace(/\p{M}/gu,'').toLocaleLowerCase().trim();
}
function qhFindMatches(query, translate=t) {
  const words=qhFindNormalize(query).split(/\s+/).filter(Boolean);
  if (!words.length) return [];
  return QH_FIND_ITEMS.filter(item=>{
    const hay=qhFindNormalize([translate(item.title),item.help?translate(item.help):'',translate('qh.category.'+item.tab),item.aliases].join(' '));
    return words.every(word=>hay.includes(word));
  });
}
function qhFindNavigate(tab, selector) {
  if (AuthSession.state!=='authenticated' || currentSection!=='settings' || !QH_FIND_TABS.includes(tab)) return;
  const query=$('#qh-settings-query'); if(query) query.value='';
  qhFindRender(); switchSettingsTab(tab);
  const pane=$('#stab-'+tab); const target=selector?pane?.querySelector(selector):pane;
  if (!target) return;
  for(let parent=target.closest('details');parent;parent=parent.parentElement?.closest('details'))parent.open=true;
  if (!target.getClientRects().length) return;
  // Focus a read-only row for disabled/locked controls, never activate an operation.
  const focus=target.matches('input,select,textarea,button')&&!target.disabled?target:target.closest('.panel-row')||target;
  if (!focus.matches('input,select,textarea,button,a[href]')) focus.tabIndex=-1;
  focus.focus({preventScroll:true});
  const scrollTarget=target.closest('.panel-row')||focus;
  scrollTarget.scrollIntoView?.({block:'center',inline:'nearest'});
}
function qhFindRender() {
  const input=$('#qh-settings-query'), results=$('#qh-settings-results'), count=$('#qh-settings-result-count'), index=$('#qh-settings-index');
  if (!input || !results || !count || !index) return;
  results.replaceChildren(); count.textContent=''; index.replaceChildren();
  results.hidden=true;
  if (AuthSession.state!=='authenticated') {input.value=''; return;}
  function button(tab,title,subtitle,selector,icon) {
    const b=document.createElement('button'); b.type='button'; b.className='qh-find-item';
    const mark=document.createElement('span'); mark.className='ui-icon fluent-'+icon; mark.setAttribute('aria-hidden','true');
    const copy=document.createElement('span'); copy.className='qh-find-copy';
    const name=document.createElement('strong'); name.textContent=title; copy.append(name);
    if(subtitle){const detail=document.createElement('small');detail.textContent=subtitle;copy.append(detail);}
    b.append(mark,copy);b.addEventListener('click',()=>qhFindNavigate(tab,selector));return b;
  }
  QH_FIND_TABS.filter(tab=>tab!=='overview').forEach(tab=>index.append(button(tab,t('qh.category.'+tab),'',null,tab)));
  if (!input.value.trim()) return;
  const found=qhFindMatches(input.value).filter(item=>$('#stab-'+item.tab)?.querySelector(item.selector));
  count.textContent=found.length?t('qh.find.count',{count:found.length}):t('qh.find.empty');
  results.hidden=!found.length;
  found.forEach(item=>results.append(button(item.tab,t(item.title),t('qh.category.'+item.tab),item.selector,item.tab)));
}
function qhFindDecorate() {
  QH_FIND_TABS.forEach(tab=>{
    const b=$('.settings-rail-item[data-stab="'+tab+'"]'), pane=$('#stab-'+tab), option=$('#settings-rail-mobile option[value="'+tab+'"]');
    if(b){b.id='qh-tab-'+tab;b.setAttribute('aria-controls','stab-'+tab);b.tabIndex=b.classList.contains('active')?0:-1;const text=b.querySelector('[data-i18n]');if(text){text.dataset.i18n='qh.category.'+tab;text.textContent=t(text.dataset.i18n);}}
    if(option)option.textContent=t('qh.category.'+tab);
    if(pane){pane.setAttribute('role','tabpanel');pane.setAttribute('aria-labelledby','qh-tab-'+tab);if(!pane.querySelector('.qh-settings-heading')){const heading=document.createElement('h3');heading.className='qh-settings-heading';heading.dataset.i18n='qh.category.'+tab;pane.prepend(heading);}pane.querySelector('.qh-settings-heading').textContent=t('qh.category.'+tab);}
  });
  QH_FIND_ITEMS.filter(item=>item.help).forEach(item=>{
    const control=$(item.selector), row=control?.closest('.panel-row'), label=row?.querySelector('.panel-label'); if(!row||!label)return;
    row.classList.add('qh-setting-row'); label.id='qh-label-'+item.key;label.textContent=t(item.title);
    control.setAttribute('aria-labelledby',label.id);
    let help=row.querySelector('.qh-setting-help');if(!help){help=document.createElement('span');help.id='qh-help-'+item.key;help.className='qh-setting-help';label.after(help);}
    help.textContent=t(item.help);
    const desc=[help.id,...(control.getAttribute('aria-describedby')||'').split(/\s+/).filter(x=>x&&x!==help.id)];control.setAttribute('aria-describedby',desc.join(' '));
  });
  qhFindRender();
}
function qhFindReset(){const input=$('#qh-settings-query');if(input)input.value='';qhFindRender();}
function qhFindInit(){
  const input=$('#qh-settings-query');if(!input||input.dataset.bound)return;input.dataset.bound='true';
  input.addEventListener('input',qhFindRender);input.addEventListener('keydown',e=>{if(e.key==='Escape'){input.value='';qhFindRender();e.preventDefault();}else if(e.key==='Enter'){const first=$('#qh-settings-results button');if(first){e.preventDefault();first.click();}}});
  $('#qh-settings-back')?.addEventListener('click',()=>{qhFindNavigate('overview');$('#qh-settings-query')?.focus();});
  $('.settings-rail-nav')?.addEventListener('keydown',e=>{
    const button=e.target.closest('[data-stab]');if(!button)return;const idx=QH_FIND_TABS.indexOf(button.dataset.stab);let next;
    if(e.key==='ArrowDown'||e.key==='ArrowRight')next=(idx+1)%QH_FIND_TABS.length;else if(e.key==='ArrowUp'||e.key==='ArrowLeft')next=(idx+QH_FIND_TABS.length-1)%QH_FIND_TABS.length;else if(e.key==='Home')next=0;else if(e.key==='End')next=QH_FIND_TABS.length-1;else return;
    e.preventDefault();switchSettingsTab(QH_FIND_TABS[next]);$('#qh-tab-'+QH_FIND_TABS[next])?.focus();
  });
  qhFindDecorate();
}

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

async function saveSetting(key, value) {
  if (!canPerformProtectedAction() || qhSettingsBusy || qhServicesBusy || !Object.hasOwn(QH_SETTING_CONTROLS,key)) {qhRenderSettings();return false;}
  const state = qhSettingState(qhSettings,key);
  if (!state.known || state.locked || (qhSettingsDraft && qhSettingsDraft.key !== key)) {qhRenderSettings();return false;}
  if (!qhValidSetting(key,value)) { qhRenderSettings(); showToast(t('qh.settings.invalid'),true,'qh.settings.invalid'); return false; }
  if (qhSettingsDraft && JSON.stringify(state.saved)!==JSON.stringify(qhSettingsDraft.baseSaved) && JSON.stringify(state.saved)!==JSON.stringify(value)) {
    qhRenderSettings(); showToast(t('qh.settings.error'),true,'qh.settings.error'); return false;
  }
  const epoch = qhSettingsEpoch;
  const current = () => epoch === qhSettingsEpoch && AuthSession.state === 'authenticated';
  qhSettingsBusy = true; qhSettingsDraft = {key,value,baseSaved:state.saved,error:false}; ++qhSettingsRead; qhRenderSettings(); qhRenderServices();
  let accepted = false;
  try {
    if (JSON.stringify(state.saved) === JSON.stringify(value)) {
      const refreshed=await loadSettings(true);if(!current())return false;
      const latest=qhSettingState(qhSettings,key);
      if(!refreshed||!latest.known||latest.locked||JSON.stringify(latest.saved)!==JSON.stringify(value))throw Error('Unconfirmed current value');
      if(!await qhApplySavedPreference(key,value,current)||!current())throw Error('Preference not applied');
      qhSettingsDraft=null;return true;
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
    showToast(t('toast.updated'),false,'toast.updated');
    return true;
  } catch (_) {
    if (!current()) return false;
    // A write may have reached the server even if transport or readback failed. Do not retry automatically.
    qhSettingsDraft.error = true;
    if (accepted) qhSettingsDraft.unverified = true;
    showToast(t('qh.settings.error'),true,'qh.settings.error');
    return false;
  } finally {
    if (current()) { qhSettingsBusy = false; qhRenderSettings(); qhRenderServices(); }
  }
}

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
