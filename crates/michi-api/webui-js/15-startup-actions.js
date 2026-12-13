
// ── Keyboard shortcuts ─────────────────────────────────────────
document.addEventListener('keydown', function (e) {
  if(e.defaultPrevented||e.altKey||e.repeat||e.isComposing)return;
  if ((e.ctrlKey||e.metaKey) && e.key.toLowerCase() === 'k') {
    e.preventDefault();
    var si = $('#search-input');
    if (si) { si.focus(); si.select(); }
  }
  if (e.key === ' ' && !e.ctrlKey&&!e.metaKey&&!e.target.closest('input, textarea, select, button, a, summary, [role="button"], [contenteditable="true"]')) {
    if(AuthSession.state!=='authenticated')return;
    e.preventDefault();
    playPause();
  }
});

// ── Update Subsystem ───────────────────────────────────────────
function renderUpdateStatus(info) {
  if (!info) return;
  const state=qhUpdateState(info),badge=$('#update-status-badge'),current=$('#update-current-version'),sel=$('#update-channel-select');
  if(current)current.textContent=typeof info.current_version==='string'&&info.current_version.trim()?info.current_version:'—';
  if(sel&&['stable','preview'].includes(info.channel)&&!sel.dataset.userChanged)sel.value=info.channel;
  if(badge){badge.className='badge '+(state==='up_to_date'?'format':state==='unknown'||state==='check_failed'?'disabled':'warning');qhLocaleText(badge,state==='unknown'?'qh.service.unknown':'update.'+(state==='update_available'?'available':state));}
  const details=$('#update-details'),latest=$('#update-latest-version'),published=$('#update-published-date'),link=$('#update-release-link');
  const show=['up_to_date','update_available','stale_cache'].includes(state)&&typeof info.latest_version==='string'&&!!info.latest_version;
  if(details)details.style.display=show?'flex':'none';if(latest)latest.textContent=show?info.latest_version:'';
  if(published)qhLocaleBind(published,'textContent',()=>show&&typeof info.published_at==='string'&&Number.isFinite(Date.parse(info.published_at))?new Date(info.published_at).toLocaleDateString(document.documentElement?.lang||'en'):'');
  const url=show?qhReleaseURL(info.release_url):null;if(link){link.removeAttribute('href');if(url)link.href=url;link.style.display=url?'inline-flex':'none';}
  const row=$('#update-guidance-row'),guidance=$('#update-guidance');
  const platform=typeof info.deployment_platform==='string'?info.deployment_platform.toLowerCase():null;
  const guides={zimaos:'qh.update.guide_zimaos',casaos:'qh.update.guide_casaos',docker:'qh.update.guide_docker'};
  const instructionKey=platform!==null&&typeof info.instructions==='string'&&info.instructions.trim()&&state!=='unknown'?(Object.hasOwn(guides,platform)?guides[platform]:'qh.update.guide_generic'):null;
  if(row)row.style.display=instructionKey?'flex':'none';if(guidance){if(instructionKey)qhLocaleText(guidance,instructionKey);else qhLocaleValue(guidance,'');}
  const last=$('#qh-update-last');if(last)qhLocaleBind(last,'textContent',()=>typeof info.last_checked_at==='string'&&Number.isFinite(Date.parse(info.last_checked_at))?fmtDate(info.last_checked_at):'—');
}
let qhUpdateRead=0,qhUpdateOp=null;
function qhUpdateState(info){
  if(!['stable','preview'].includes(info?.channel))return 'unknown';
  if(info.status==='check_failed'||info.status==='stale_cache')return info.status;
  if(typeof info.latest_version!=='string'||!info.latest_version.trim())return 'unknown';
  if(info.status==='update_available'&&info.update_available===true)return 'update_available';
  if(info.status==='up_to_date'&&info.update_available===false)return 'up_to_date';return 'unknown';
}
function qhReleaseURL(raw){try{const u=new URL(raw);return u.protocol==='https:'&&u.hostname==='github.com'&&!u.username&&!u.password&&!u.port&&u.pathname.startsWith('/pitydah/michi-micro-server/releases/')?u.href:null;}catch(_){return null;}}
function qhResetUpdate(){++qhUpdateRead;qhUpdateOp=null;renderUpdateStatus({});const sel=$('#update-channel-select'),btn=$('#update-check-btn');if(sel){sel.disabled=true;delete sel.dataset.userChanged;}if(btn){btn.disabled=true;btn.textContent=t('settings.check_updates');}}
async function qhQueryUpdate(channel,explicit){
  if(AuthSession.state!=='authenticated'||qhUpdateOp)return;
  const sel=$('#update-channel-select'),btn=$('#update-check-btn');if(channel&&!['stable','preview'].includes(channel))return;
  if(channel&&sel)sel.dataset.userChanged='true';const chosen=channel||(sel?.dataset.userChanged?sel.value:undefined);if(chosen&&!['stable','preview'].includes(chosen))return;
  const epoch=qhLibraryEpoch,read=++qhUpdateRead,op={};qhUpdateOp=op;const current=()=>qhLinkCurrent(epoch)&&read===qhUpdateRead&&qhUpdateOp===op;
  if(btn)btn.disabled=true;if(sel)sel.disabled=true;renderUpdateStatus({});qhServiceMessage('#update-status-badge','update.checking');
  try{const info=explicit?await MichiAPI.updateCheck({channel:chosen||'stable'}):await MichiAPI.updateStatus(chosen);if(!current())return;if(!info||chosen&&info.channel!==chosen)throw Error('Mismatched channel');renderUpdateStatus(info);}
  catch(_){if(current())renderUpdateStatus({status:'check_failed',channel:chosen||'stable'});}
  finally{if(current()){qhUpdateOp=null;if(sel){sel.disabled=false;sel.querySelector('option[value=""]')?.remove();if(!['stable','preview'].includes(sel.value))sel.value='stable';}if(btn){btn.disabled=false;btn.textContent=t('settings.check_updates');}}}
}
function checkUpdateStatus(channel){qhMaintenanceLock();return qhQueryUpdate(channel,false);}
function checkForUpdates(){const sel=$('#update-channel-select');return qhQueryUpdate(sel?.value||'stable',true);}

// Window exports for HTML event handlers and testing
window.MichiAPI = MichiAPI;
window.AuthSession = AuthSession;
window.ConnectionStatus = ConnectionStatus;
window.loadSettings = loadSettings;
window.switchSettingsTab = switchSettingsTab;
window.checkUpdateStatus = checkUpdateStatus;
window.checkForUpdates = checkForUpdates;
window.renderUpdateStatus = renderUpdateStatus;
window.showOutputSelectorModal = showOutputSelectorModal;
window.toggleOutputTarget = toggleOutputTarget;
window.closeOutputSelectorModal = closeOutputSelectorModal;
window.rateTrack = rateTrack;

// K18: static UI actions, no eval or executable markup for migrated controls.
const QH_STATIC_ACTIONS=Object.freeze({
  'toggle-navigation-false': function(event) { toggleNavigation(false); },
  'show-section-dashboard': function(event) { showSection('dashboard'); },
  'show-section-library': function(event) { if (event && event.currentTarget && event.currentTarget.dataset && event.currentTarget.dataset.qhHeroMode === 'signin') { openAuthModal(); return; } showSection('library'); },
  'show-section-playlists': function(event) { showSection('playlists'); },
  'show-section-broadcast': function(event) { showSection('broadcast'); },
  'show-section-scan': function(event) { showSection('scan'); },
  'show-section-michilink': function(event) { showSection('michilink'); },
  'show-section-status': function(event) { showSection('status'); },
  'show-section-settings': function(event) { showSection('settings'); },
  'show-section-history': function(event) { showSection('history'); },
  'show-section-chains': function(event) { showSection('chains'); },
  'toggle-navigation': function(event) { toggleNavigation(); },
  'toggle-sidebar-collapse': function(event) { toggleSidebarCollapse(); },
  'qh-library-mode-songs': function(event) { qhSwitchLibraryMode('songs'); },
  'qh-library-mode-albums': function(event) { qhSwitchLibraryMode('albums'); },
  'qh-reload-stale-catalog': function(event) { qhReloadStaleCatalog(); },
  'qh-clear-queue': function(event) { qhClearQueue(); },
  'inspect-aircat-push-session': function(event) { if (typeof inspectAirCatPushSession === 'function') inspectAirCatPushSession(); },
  'load-transfer-center': function(event) { if (typeof loadTransferCenter === 'function') loadTransferCenter(); },
  'toggle-theme': function(event) { toggleTheme(); },
  'handle-scan': function(event) { handleScan(); },
  'discover-devices-false': function(event) { discoverDevices(false); },
  'test-michi-link': function(event) { testMichiLink(); },
  'play-pause': function(event) { playPause(); },
  'show-section-settings-qh-find-navigate-library-settings-file-input': function(event) { showSection('settings');qhFindNavigate('library','#settings-file-input'); },
  'generate-home-enrollment-qr': function(event) { generateHomeEnrollmentQr(); },
  'refresh-home-enrollment-requests': function(event) { refreshHomeEnrollmentRequests(); },
  'load-pairing-sessions': function(event) { loadPairingSessions(); },
  'generate-qr': function(event) { generateQR(); },
  'copy-server-url': function(event) { copyServerUrl(); },
  'load-air-cat-status': function(event) { loadAirCatStatus(); },
  'load-discovery-diagnostics': function(event) { loadDiscoveryDiagnostics(); },
  'show-section-settings-qh-find-navigate-library-sync-playlist-name': function(event) { showSection('settings');qhFindNavigate('library','#sync-playlist-name'); },
  'create-smart-playlist': function(event) { createSmartPlaylist(); },
  'download-backup': function(event) { downloadBackup(); },
  'add-source': function(event) { addSource(); },
  'set-theme-dark-true': function(event) { setTheme('dark', true); },
  'set-theme-light-true': function(event) { setTheme('light', true); },
  'set-theme-system-true': function(event) { setTheme('system', true); },
  'upload-file': function(event) { uploadFile(); },
  'qh-load-playlist-picker': function(event) { qhLoadPlaylistPicker(); },
  'sync-playlist': function(event) { syncPlaylist(); },
  'qh-fill-handoff': function(event) { qhFillHandoff(); },
  'show-output-selector-modal-true': function(event) { showOutputSelectorModal(true); },
  'qh-confirm-handoff': function(event) { qhConfirmHandoff(); },
  'transfer-handoff': function(event) { transferHandoff(); },
  'qh-load-room-picker': function(event) { qhLoadRoomPicker(); },
  'create-room-group': function(event) { createRoomGroup(); },
  'load-integrations': function(event) { loadIntegrations(); },
  'save-listen-brainz-token': function(event) { saveListenBrainzToken(); },
  'test-listen-brainz': function(event) { testListenBrainz(); },
  'disconnect-listen-brainz': function(event) { disconnectListenBrainz(); },
  'save-last-fm-token': function(event) { saveLastFmToken(); },
  'test-last-fm': function(event) { testLastFm(); },
  'disconnect-last-fm': function(event) { disconnectLastFm(); },
  'set-webhook': function(event) { setWebhook(); },
  'test-webhook': function(event) { testWebhook(); },
  'delete-webhook': function(event) { deleteWebhook(); },
  'create-snapshot': function(event) { createSnapshot(); },
  'restore-backup': function(event) { restoreBackup(); },
  'verify-integrity': function(event) { verifyIntegrity(); },
  'add-sync-peer': function(event) { addSyncPeer(); },
  'load-diagnostics': function(event) { loadDiagnostics(); },
  'load-jobs': function(event) { loadJobs(); },
  'export-history': function(event) { exportHistory(); },
  'clear-history': function(event) { clearHistory(); },
  'create-chain': function(event) { createChain(); },
  'play-chain': function(event) { playChain(); },
  'stop-chain': function(event) { stopChain(); },
  'qh-load-chain-tracks': function(event) { qhLoadChainTracks(); },
  'set-chain-track': function(event) { setChainTrack(); },
  'add-link': function(event) { addLink(); },
  'toggle-output-target': function(event) { toggleOutputTarget(); },
  'toggle-shuffle': function(event) { toggleShuffle(); },
  'toggle-repeat': function(event) { toggleRepeat(); },
  'submit-auth': function(event) { if (event && typeof event.preventDefault === 'function') event.preventDefault(); submitAuth(); },
  'handle-logout': function(event) { handleLogout(); },
  'close-receiver-diagnostics-modal': function(event) { closeReceiverDiagnosticsModal(); },

  'open-auth-modal': function(event) { openAuthModal(); },
  'qh-return-catalog': function(event) { qhReturnCatalog(); },
  'refresh-home-roster': function(event) { refreshHomeRoster(); },
  'load-ecosystem-devices': function(event) { loadEcosystemDevices(); },
  'switch-playlist-tab-browse': function(event) { switchPlaylistTab('browse'); },
  'switch-playlist-tab-smart': function(event) { switchPlaylistTab('smart'); },
  'switch-playlist-tab-backup': function(event) { switchPlaylistTab('backup'); },
  'qh-close-episodes': function(event) { qhCloseEpisodes(); },
  'switch-settings-tab-this-value': function(event) { switchSettingsTab(this.value); },
  'switch-settings-tab-overview': function(event) { switchSettingsTab('overview'); },
  'switch-settings-tab-general': function(event) { switchSettingsTab('general'); },
  'switch-settings-tab-library': function(event) { switchSettingsTab('library'); },
  'switch-settings-tab-streaming': function(event) { switchSettingsTab('streaming'); },
  'switch-settings-tab-devices': function(event) { switchSettingsTab('devices'); },
  'switch-settings-tab-integrations': function(event) { switchSettingsTab('integrations'); },
  'switch-settings-tab-maintenance': function(event) { switchSettingsTab('maintenance'); },
  'switch-settings-tab-advanced': function(event) { switchSettingsTab('advanced'); },
  'set-language-this-value': function(event) { setLanguage(this.value); },
  'save-setting-cover-art-enabled-this-value-true': function(event) { saveSetting('cover_art_enabled', this.value === 'true'); },
  'save-setting-sidebar-collapsed-this-value-true': function(event) { saveSetting('sidebar_collapsed', this.value === 'true'); },
  'if-event-key-enter-event-prevent-default-qh-load-playlist-picker': function(event) { if(event.key==='Enter'){event.preventDefault();qhLoadPlaylistPicker()}; },
  'qh-reset-picker': function(event) { qhResetPicker(); },
  'save-setting-stream-profile-this-value': function(event) { saveSetting('stream_profile', this.value); },
  'save-setting-format-policy-this-value': function(event) { saveSetting('format_policy', this.value); },
  'save-setting-max-remote-bitrate-parse-int-this-value-10': function(event) { saveSetting('max_remote_bitrate', parseInt(this.value, 10)); },
  'qh-request-setting-change-scrobble-enabled-this-value-true': function(event) { qhRequestSettingChange('scrobble_enabled', this.value === 'true'); },
  'check-update-status-this-value': function(event) { checkUpdateStatus(this.value); },
  'check-for-updates': function(event) { checkForUpdates(); },
  'qh-request-setting-change-auto-backup-enabled-this-value-true': function(event) { qhRequestSettingChange('auto_backup_enabled', this.value === 'true'); },
  'save-setting-backup-max-keep-this-value-na-n-number-this-value': function(event) { saveSetting('backup_max_keep', this.value === '' ? NaN : Number(this.value)); },
  'save-setting-resource-profile-this-value': function(event) { saveSetting('resource_profile', this.value); },
  'save-setting-job-max-concurrent-this-value-na-n-number-this-value': function(event) { saveSetting('job_max_concurrent', this.value === '' ? NaN : Number(this.value)); },
  'qh-request-setting-change-remote-sync-this-value-true': function(event) { qhRequestSettingChange('remote_sync', this.value === 'true'); },
  'qh-request-setting-change-dev-mode-this-value-true': function(event) { qhRequestSettingChange('dev_mode', this.value === 'true'); },
  'save-setting-sync-name-this-value-trim': function(event) { saveSetting('sync_name', this.value.trim()); },
  'save-setting-reconnect-delay-max-this-value-na-n-number-this-value': function(event) { saveSetting('reconnect_delay_max', this.value === '' ? NaN : Number(this.value)); },
  'show-create-chain': function(event) { showCreateChain(); },
  'hide-create-chain': function(event) { hideCreateChain(); },
  'close-chain-detail': function(event) { closeChainDetail(); },
  'set-chain-volume-this-value': function(event) { setChainVolume(this.value); },
  'qh-chain-track-selected-text-content': function(event) { $('#qh-chain-track-selected').textContent='—'; },
  'qh-toggle-player-false': function(event) { qhTogglePlayer(false); },
  'qh-toggle-player-true': function(event) { qhTogglePlayer(true); },
  'close-modal': function(event) { closeModal(); },
  'event-stop-propagation': function(event) { event.stopPropagation(); },
  'close-auth-modal': function(event) { closeAuthModal(); },
  'switch-auth-tab-login': function(event) { switchAuthTab('login'); },
  'switch-auth-tab-register': function(event) { switchAuthTab('register'); },
  'close-track-detail-modal': function(event) { closeTrackDetailModal(); },
});
const qhStaticBound=new WeakMap();
function qhBindStaticActions(){
  if(typeof bindMichiHomeQrControls==='function')bindMichiHomeQrControls();
  const authForm=document.getElementById('auth-form-container');
  if(authForm&&authForm.tagName==='FORM'&&!qhStaticBound.has(authForm)){
    authForm.addEventListener('submit',function(event){event.preventDefault();if(typeof submitAuth==='function')submitAuth();});
    qhStaticBound.set(authForm,new Set(['submit']));
  }
  const settingsRail=document.querySelector('.settings-rail-nav[role="tablist"]');
  if(settingsRail&&!qhStaticBound.has(settingsRail)){
    settingsRail.addEventListener('keydown',function(event){
      const tabs=Array.from(settingsRail.querySelectorAll('[role="tab"]'));
      const idx=tabs.indexOf(document.activeElement);
      if(idx===-1||!tabs.length)return;
      let next=-1;
      if(event.key==='ArrowDown'||event.key==='ArrowRight')next=(idx+1)%tabs.length;
      else if(event.key==='ArrowUp'||event.key==='ArrowLeft')next=(idx-1+tabs.length)%tabs.length;
      else if(event.key==='Home')next=0;
      else if(event.key==='End')next=tabs.length-1;
      if(next>=0){
        event.preventDefault();
        tabs[next].focus();
        const stab=tabs[next].getAttribute('data-stab');
        if(stab&&typeof switchSettingsTab==='function')switchSettingsTab(stab);
      }
    });
    qhStaticBound.set(settingsRail,new Set(['keydown']));
  }
  for(const eventName of ['click','change','input','keydown']){
    for(const node of document.querySelectorAll('[data-qh-'+eventName+']')){
      const bound=qhStaticBound.get(node)||new Set();if(bound.has(eventName))continue;
      const key=node.getAttribute('data-qh-'+eventName);
      if(!Object.hasOwn(QH_STATIC_ACTIONS,key))continue;
      node.addEventListener(eventName,QH_STATIC_ACTIONS[key]);bound.add(eventName);qhStaticBound.set(node,bound);
    }
  }
}
if(document.readyState==='loading')document.addEventListener('DOMContentLoaded',qhBindStaticActions,{once:true});else qhBindStaticActions();
let _qhNetListenersBound=false;
if(typeof window!=='undefined'&&!_qhNetListenersBound){
  _qhNetListenersBound=true;
  window.addEventListener('offline',function(){if(typeof qhHandleNetworkOffline==='function')qhHandleNetworkOffline();});
  window.addEventListener('online',function(){if(typeof qhHandleNetworkOnline==='function')qhHandleNetworkOnline();});
}
