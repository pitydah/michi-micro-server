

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
    "selector": "#qh-settings-open-transfers",
    "title": "qh.operation.import",
    "aliases": "Import music Importar música"
  },
  {
    "tab": "library",
    "selector": "#qh-settings-open-playlists",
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

