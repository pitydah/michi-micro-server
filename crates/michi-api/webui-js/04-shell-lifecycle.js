
// ── Theme / Shell ───────────────────────────────────────────────
function qhMatchMedia(query) {
  const mql = typeof window !== 'undefined' && typeof window.matchMedia === 'function'
    ? window.matchMedia(query)
    : null;
  if (!mql) return { matches: false, addEventListener() {}, removeEventListener() {} };
  if (typeof mql.addEventListener === 'function') return mql;
  return {
    get matches() { return !!mql.matches; },
    addEventListener(type, fn) { if (type === 'change' && typeof mql.addListener === 'function') mql.addListener(fn); },
    removeEventListener(type, fn) { if (type === 'change' && typeof mql.removeListener === 'function') mql.removeListener(fn); },
  };
}

function resolvedTheme(theme) {
  if (theme === 'system') {
    return qhMatchMedia('(prefers-color-scheme: light)').matches ? 'light' : 'dark';
  }
  return theme === 'light' ? 'light' : 'dark';
}

function setTheme(theme, persist) {
  var selected = ['dark', 'light', 'system'].includes(theme) ? theme : 'dark';
  if (persist && AuthSession.state === 'authenticated') return saveSetting('theme',selected);
  document.documentElement.dataset.theme = resolvedTheme(selected);
  document.documentElement.dataset.themePreference = selected;
  document.querySelector('meta[name="theme-color"]')?.setAttribute(
    'content',
    resolvedTheme(selected) === 'light' ? '#F2F5F7' : '#0D1117'
  );
  $$('.theme-options [data-theme-option]').forEach(function (button) {
    button.classList.toggle('active', button.dataset.themeOption === selected);
    button.setAttribute('aria-pressed',String(button.dataset.themeOption===selected));
  });
  localStorage.setItem('michi_theme', selected);
  if (persist) {
    localStorage.setItem('michi_theme_manual', 'true');
    qhRenderSettings();
  }
}

function toggleTheme() {
  var current = document.documentElement.dataset.theme;
  setTheme(current === 'light' ? 'dark' : 'light', true);
}

// Presentation only: one transport controller, two mutually exclusive presentations.
let qhPlayerChoice = null;
const QH_MUSICAL_SECTIONS = new Set(['dashboard','library','playlists','broadcast','history']);
const QH_ADMIN_SECTIONS = new Set(['settings','status','devices','scan','sync','chains']);
function qhPlayerMode(section, wide, hasTrack, choice) {
  const expand = choice === null ? wide && hasTrack && QH_MUSICAL_SECTIONS.has(section) : choice;
  return expand ? (wide ? 'expanded' : 'detail') : 'compact';
}
function qhRenderShell() {
  const wide = qhMatchMedia('(min-width: 1280px)').matches;
  const mode = qhPlayerMode(currentSection, wide, !!State.currentTrack, qhPlayerChoice);
  const active = document.activeElement;
  const oldMode = document.body.dataset.qhPlayer;
  // Track updates must not hide the control that the user is operating.
  if (qhPlayerChoice === null && oldMode === 'compact' && mode === 'expanded' && active?.closest('#mini-player')) qhPlayerChoice = false;
  const next = qhPlayerMode(currentSection, wide, !!State.currentTrack, qhPlayerChoice);
  document.body.dataset.qhSection = currentSection;
  document.body.dataset.qhPlayer = next;
  document.body.dataset.qhHasTrack = State.currentTrack ? 'true' : 'false';
  document.body.dataset.qhMiniCompact = (!State.currentTrack && next === 'compact' && QH_ADMIN_SECTIONS.has(currentSection)) ? 'slim' : 'normal';
  const mpEl = $('#mini-player'); if (mpEl) mpEl.classList.toggle('is-active', !!State.currentTrack);
  const canPlay = typeof qhCanTogglePlayback === 'function'
    ? qhCanTogglePlayback()
    : (AuthSession.state === 'authenticated' && (typeof ServerPlayback === 'undefined' || ServerPlayback.outputTarget !== 'server' || ServerPlayback.playing !== null) && !!State.currentTrack);
  $$('#mini-player [data-play-icon], #qh-now-playing [data-play-icon], #page-dashboard [data-qh-click="play-pause"]').forEach(btn => { btn.disabled = !canPlay; });
  const expand = $('#qh-player-expand');
  if (expand) expand.setAttribute('aria-expanded', String(next !== 'compact'));
  if (oldMode !== next && next === 'compact' && active?.closest('#qh-now-playing')) expand?.focus();
  if(typeof qhTransportInit==='function')qhTransportInit();
}
function qhTogglePlayer(expand) {
  qhPlayerChoice = !!expand;
  qhRenderShell();
  $(expand ? '#qh-player-collapse' : '#qh-player-expand')?.focus();
}
function qhResetShellPlayer() {
  qhPlayerChoice = null;
  for (const id of ['#np-title','#minibar-title']) { const el=$(id); if(el) el.textContent=t('qh.player.empty'); }
  for (const id of ['#np-artist','#minibar-artist']) { const el=$(id); if(el) el.textContent='—'; }
  const npCov=$('#np-cover'); if(npCov) npCov.innerHTML='<div class="np-cover-placeholder"><span class="ui-icon fluent-streaming cover-icon" aria-hidden="true"></span></div>';
  const miniCov=$('#minibar-cover'); if(miniCov) miniCov.innerHTML=fluentIcon('streaming');
  const sigSum=$('#qh-sig-summary'); if(sigSum) sigSum.textContent='';
  if(typeof qhSyncPlayingRowHighlight==='function')qhSyncPlayingRowHighlight();
  for (const id of ['#np-format-badge','#np-source-badge']) { const el=$(id); if(el) el.style.display='none'; }
  for (const id of ['#np-progress-fill','#mini-progress-fill']) { const el=$(id); if(el) el.style.width='0%'; }
  const current=$('#np-current'),duration=$('#np-duration');if(current)current.textContent='0:00';if(duration)duration.textContent='--:--';
  qhRenderShell();
}
qhMatchMedia('(min-width: 1280px)').addEventListener('change', qhRenderShell);
qhMatchMedia('(min-width: 768px)').addEventListener('change', e => { if(e.matches) toggleNavigation(false); });
document.addEventListener('keydown', e => {
  if(e.defaultPrevented || document.querySelector('.modal-overlay:not(.hidden)')) return;
  if(document.body.classList.contains('nav-open')) {
    if(e.key === 'Escape') { e.preventDefault(); toggleNavigation(false); return; }
    if(e.key === 'Tab') {
      const items = Array.from($$('#sidebar button:not([disabled])')).filter(el => el.getClientRects().length);
      const first=items[0], last=items[items.length-1], active=document.activeElement;
      if(first && (!items.includes(active) || (e.shiftKey && active===first) || (!e.shiftKey && active===last))) {
        e.preventDefault(); (e.shiftKey ? last : first).focus();
      }
    }
    return;
  }
  if(e.key === 'Escape' && document.body.dataset.qhPlayer === 'detail') { e.preventDefault(); qhTogglePlayer(false); }
});

function toggleNavigation(force) {
  var open = !qhMatchMedia('(min-width: 768px)').matches && (typeof force === 'boolean' ? force : !document.body.classList.contains('nav-open'));
  const wasOpen = document.body.classList.contains('nav-open');
  document.body.classList.toggle('nav-open', open);
  var button = $('#mobile-menu-btn');
  if (button) button.setAttribute('aria-expanded', String(open));
  if(open!==wasOpen)qhModalSync();
  if(open && !wasOpen) $('#sidebar .nav-item.active')?.focus();
  if(!open && wasOpen && button?.getClientRects().length) button.focus();
}

function toggleSidebarCollapse(force) {
  const next = typeof force === 'boolean' ? force : !document.body.classList.contains('sidebar-collapsed');
  document.body.classList.toggle('sidebar-collapsed', next);
  document.documentElement.dataset.sidebarCollapsed = next ? 'true' : 'false';
  const btn = $('#sidebar-collapse-btn');
  if (btn) btn.setAttribute('aria-expanded', String(!next));
  try { localStorage.setItem('michi_sidebar_collapsed', next ? 'true' : 'false'); } catch (_) {}
  const sel = $('#settings-sidebar-collapsed');
  if (sel && !sel.disabled) sel.value = next ? 'true' : 'false';
}

// ── Navigation & Section Policy ─────────────────────────────────
const SECTION_POLICY = {
  dashboard: 'public',
  status: 'public',
  library: 'protected',
  playlists: 'protected',
  broadcast: 'protected',
  scan: 'protected',
  michilink: 'protected',
  settings: 'protected',
  history: 'protected',
  chains: 'protected',
};

var currentSection = 'dashboard';

function reevaluateCurrentSectionAccess() {
  var section = currentSection || 'dashboard';
  var page = $('#page-' + section);
  if (!page) return;

  var policy = SECTION_POLICY[section] || 'protected';
  var existingAuthGate = page.querySelector('.auth-required-gate');
  const active=document.activeElement, hadFocus=typeof page.contains==='function'&&page.contains(active);
  var isAuthRequired = policy === 'protected' && AuthSession.state !== 'authenticated';

  if (isAuthRequired) {
    var isChecking = AuthSession.state === 'checking';
    var isDisabled = AuthSession.state === 'disabled';
    var gateHtml = isChecking
      ? '<div class="empty-state mascot qh-auth-gate-copy" aria-busy="true">' +
        '<div class="icon qh-auth-gate-icon">' + fluentIcon('clock') + '</div>' +
        '<p><strong class="qh-auth-gate-title" data-i18n="common.loading">' + (t('common.loading')) + '</strong></p>' +
        '</div>'
      : isDisabled
      ? '<div class="empty-state mascot qh-auth-gate-copy">' +
        '<div class="icon qh-auth-gate-icon">' + fluentIcon('lock') + '</div>' +
        '<p><strong class="qh-auth-gate-title" data-i18n="auth.disabled_title">' + (t('auth.disabled_title')) + '</strong></p>' +
        '<p class="qh-auth-gate-description" data-i18n="auth.disabled_explanation">' + (t('auth.disabled_explanation')) + '</p>' +
        '</div>'
      : '<div class="empty-state mascot qh-auth-gate-copy">' +
        '<div class="icon qh-auth-gate-icon">' + fluentIcon('lock') + '</div>' +
        '<p><strong class="qh-auth-gate-title" data-i18n="auth.signin_required_title">' + (t('auth.signin_required_title')) + '</strong></p>' +
        '<p class="qh-auth-gate-description" data-i18n="auth.signin_required_desc">' + (t('auth.signin_required_desc')) + '</p>' +
        '<button class="btn btn-primary" data-i18n="auth.signin_action">' + (t('auth.signin_action')) + '</button>' +
        '</div>';

    if (!existingAuthGate) {
      existingAuthGate = document.createElement('div');
      existingAuthGate.className = 'auth-required-gate';
      page.prepend(existingAuthGate);
    }
    const gateState=isChecking?'checking':isDisabled?'disabled':'signin';
    if(existingAuthGate.dataset.qhAccess!==gateState){
      existingAuthGate.innerHTML=gateHtml;
      existingAuthGate.dataset.qhAccess=gateState;
      const heading=existingAuthGate.querySelector('.qh-auth-gate-title');if(heading)heading.tabIndex=-1;
      existingAuthGate.querySelector('button')?.addEventListener('click',()=>openAuthModal());
    }
    existingAuthGate.style.display = '';
    Array.from(page.children).forEach(function(child) {
      if (child !== existingAuthGate) {
        child.dataset.authHidden = 'true';
        child.style.display = 'none';
      }
    });
    // Safely move focus away from hidden protected controls to the auth gate button
    if(hadFocus&&!existingAuthGate.contains(active)){
      (existingAuthGate.querySelector('button')||existingAuthGate.querySelector('.qh-auth-gate-title'))?.focus({preventScroll:true});
    }
  } else {
    const restoreFocus=existingAuthGate?.contains(active);
    if (existingAuthGate) existingAuthGate.remove();
    Array.from(page.children).forEach(function(child) {
      if (child.dataset.authHidden === 'true') {
        delete child.dataset.authHidden;
        child.style.display = '';
      }
    });
    if(restoreFocus)$('#main-content')?.focus({preventScroll:true});
  }
}

function showSection(section) {
  cancelChainVolume();
  const previousSection = currentSection;
  clearTimeout(qhSectionTimer);qhSectionTimer=null;
  currentSection = section || 'dashboard';
  if(previousSection==='chains'&&currentSection!=='chains')qhLeaveChains();
  if(previousSection==='playlists'&&currentSection!=='playlists')qhResetPlaylistEditor();
  if(previousSection!==currentSection)qhLeaveLibraryView();
  if(previousSection !== currentSection || document.body.dataset.qhPlayer === 'detail') { qhPlayerChoice = null; $('#main-content')?.scrollTo(0,0); }
  qhRenderShell();
  $$('.nav-item').forEach(n => {
    n.classList.remove('active');
    n.removeAttribute('aria-current');
  });
  const nav = $('.nav-item[data-section="' + section + '"]');
  if (nav) {
    nav.classList.add('active');
    nav.setAttribute('aria-current', 'page');
    var title = $('#current-section-title');
    var label = nav.querySelector('[data-i18n]');
    if (title && label) title.textContent = label.textContent;
  }
  $$('.section-page').forEach(p => {
    p.classList.add('hidden');
    p.classList.remove('fade-in');
  });
  const page = $('#page-' + section);
  if (page) {
    page.classList.remove('hidden');
    void page.offsetHeight;
    page.classList.add('fade-in');
  }
  toggleNavigation(false);

  // Check and apply access policy for section
  reevaluateCurrentSectionAccess();

  if (section !== 'settings') {
    stopDevicePolling();
  }

  var policy = SECTION_POLICY[section] || 'protected';
  if (policy === 'protected' && AuthSession.state !== 'authenticated') {
    return;
  }

  // Lazy loaders for sections
  qhLoadProtectedSection(section);
}

function qhLoadProtectedSection(section, fromBootstrap) {
  if (AuthSession.state !== 'authenticated') return;
  if (section === 'playlists') loadPlaylists();
  if (section === 'settings') { qhFindInit(); qhFindDecorate(); if (!fromBootstrap) loadSettings(); qhScheduleSectionRead('settings',loadRoomGroups,100); }
  if (section === 'michilink') qhScheduleSectionRead('michilink',()=>{loadEcosystemDevices();scheduleLivePairingRefresh('all');},200);
  if (section === 'history') { qhResetHistoryOffset(); loadHistory(); }
  if (section === 'chains') { qhEnterChains(); }
  if (section === 'broadcast') loadSources();
}

// Delayed reads belong to the section and the session that scheduled them.
let qhSectionTimer=null;
function qhScheduleSectionRead(section,read,delay){clearTimeout(qhSectionTimer);const generation=AuthSession.generation;const timer=setTimeout(()=>{if(qhSectionTimer!==timer)return;qhSectionTimer=null;if(generation===AuthSession.generation&&AuthSession.state==='authenticated'&&currentSection===section)read();},delay);qhSectionTimer=timer;}
// ── Bootstrap Authority ──────────────────────────────────────────
async function bootstrapPublic() {
  await Promise.allSettled([loadStatus(), loadServerInfo()]);
}

// Session-owned periodic reads. No overlapping tick per job and no stale
// callback may start work after its owner has been stopped or replaced.
function qhCreateSessionPolls({schedule=setInterval,cancel=clearInterval,onError=()=>console.warn('Periodic read failed')}={}) {
  const jobs=new Map();
  function stop(name) {
    const job=jobs.get(name);if(!job)return;
    jobs.delete(name);cancel(job.timer);
  }
  function start(name,delay,current,read) {
    if(jobs.has(name))return;
    const job={busy:false,timer:null};
    const active=()=>jobs.get(name)===job;
    job.timer=schedule(async()=>{
      if(!active()||!current()||job.busy)return;
      job.busy=true;
      try{await read();}catch(_){if(active()&&current())onError(name);}
      finally{job.busy=false;}
    },delay);
    jobs.set(name,job);
  }
  function stopAll(){for(const name of [...jobs.keys()])stop(name);}
  return Object.freeze({start,stop,stopAll,pending:()=>jobs.size});
}
const qhSessionPolls=qhCreateSessionPolls();
// Coalesce overlapping bootstrap calls in the same session; an old completion
// cannot clear a new flight. After settlement explicit bootstrap can reread.
const qhProtectedBootstrap=(()=>{
  let flight=null;
  function run(generation,read){
    if(flight?.generation===generation)return flight.promise;
    const token={generation,promise:null};
    token.promise=Promise.resolve().then(read).finally(()=>{if(flight===token)flight=null;});
    flight=token;return token.promise;
  }
  return Object.freeze({run,reset:()=>{flight=null;},pending:()=>flight!==null});
})();
async function bootstrapProtected() {
  if (AuthSession.state !== 'authenticated') {
    teardownProtected();
    return;
  }
  const generation=AuthSession.generation;
  const current=()=>generation===AuthSession.generation&&AuthSession.state==='authenticated';
  return qhProtectedBootstrap.run(generation,async()=>{
    if(!current())return;
    await Promise.allSettled([
      loadDashboard(),loadTracks(),loadCanonicalPlaybackState(),loadCanonicalQueue(),loadSettings()
    ]);
    if(!current())return;
    const visible=()=>current()&&!document.hidden;
    qhSessionPolls.start('dashboard',30000,visible,()=>Promise.allSettled([loadStatus(),loadDashboard()]));
    qhSessionPolls.start('playback',3000,visible,()=>{
      if(ServerPlayback.outputTarget==='server')return loadCanonicalPlaybackState();
      if(qhHandoffOutput)return qhRefreshOutputObservation();
    });
    setupLiveEvents();
    reevaluateCurrentSectionAccess();
    qhLoadProtectedSection(currentSection, true);
  });
}

function teardownProtected(options = {}) {
  qhProtectedBootstrap.reset();qhSessionPolls.stopAll();
  qhInvalidateLiveAuth();
  qhInvalidateLinkReads();
  qhResetLiveRefresh();
  qhResetToast();
  AuthSession.invalidateRequests();
  clearTimeout(qhSectionTimer);qhSectionTimer=null;
  qhResetDiscoverySession();
  qhResetPlaybackSession();
  qhDisconnectLiveSocket();
  if (typeof resetQR === 'function') resetQR();
  qhResetChains();
  qhResetLinkReads();
  qhResetRoomReads();
  qhResetHandoffSession();
  qhResetRoomPresentation();
  qhResetLinkPresentation();
  resetIntegrityResult();
  resetQhSettings();
  qhFindReset();
  qhResetScan();
  qhResetLibrarySession();
  qhResetHistoryReads();qhResetSourceReads();qhResetSmartPresentation();qhResetSourceEpisodes();qhResetHistoryPresentation();qhResetSourcePresentation();
  qhResetLibraryPresentation();
  closeModal();
  const authFields = options?.preserveAuthDraft && !$('#auth-overlay')?.classList.contains('hidden')
    ? ['#modal-title','#modal-message']
    : ['#modal-title','#modal-message','#auth-error-msg','#auth-username','#auth-password'];
  for(const id of authFields){const el=$(id);if(el){if('value' in el)el.value='';else qhLocaleValue(el,'');}}
  qhResetHistoryOffset();
  qhResetServices(); qhResetMaintenance(); qhResetUpdate();
  resetLocalPlaylistCreation();
  qhResetChainSession();
  qhResetCatalogData();
  qhClearPlaybackProjection();
  qhResetShellPlayer();updatePlaybackControlsUI();updatePlayButtons();
  if(typeof qhResetQueue==='function')qhResetQueue();
  renderDashboard();
  renderTracks([], 'tracks-table');
  renderTracks([], 'library-table');
  qhRenderLibraryPagination();
  renderQueue([], 0);
  qhResetHomePresentation();
  try { localStorage.removeItem('michi_ui_cards_hint'); } catch (_) {}
  reevaluateCurrentSectionAccess();
}

let qhInitFlight = null;
function init() {
  if (qhInitFlight) return qhInitFlight;
  const flight = (async () => {
    try {
      setTheme(localStorage.getItem('michi_theme') || 'dark', false);
      if (localStorage.getItem('michi_sidebar_collapsed') === 'true') {
        document.body.classList.add('sidebar-collapsed');
        document.documentElement.dataset.sidebarCollapsed = 'true';
        const cbtn = $('#sidebar-collapse-btn');
        if (cbtn) cbtn.setAttribute('aria-expanded', 'false');
      }
      if (localStorage.getItem('michi_ui_cards_hint') === '1' && typeof qhRenderDashboardSkeleton === 'function') {
        qhRenderDashboardSkeleton($('#dashboard-cards'));
      }
      await loadI18n();
      updateServerUrlDisplay();
      showSection('dashboard');

      await bootstrapPublic();
      if (!qhAuthBusy) {
        const authState = await AuthSession.check();
        if (authState === 'authenticated') {
          await bootstrapProtected();
        } else if (!qhAuthBusy && AuthSession.state !== 'authenticated') {
          teardownProtected({ preserveAuthDraft: authState === 'anonymous' });
        }
      }

      if ('serviceWorker' in navigator) {
        navigator.serviceWorker.register('/sw.js').catch(function () {});
      }
    } catch (err) {
      if (qhInitFlight === flight) qhInitFlight = null;
      throw err;
    }
  })();
  qhInitFlight = flight;
  return flight;
}

document.addEventListener('DOMContentLoaded', init);
