
// ── Dashboard ───────────────────────────────────────────────────
let qhLibraryEpoch=0, qhLibraryRead=0, qhDashboardRead=0, qhDashboardState="idle",qhDashboardPending=false;
function qhFmtInt(v) {
  if (!Number.isFinite(v)) return '—';
  if (Math.abs(v) < 10000) return String(Math.trunc(v));
  try {
    const lang = typeof _currentLang === 'string' && _currentLang ? _currentLang : undefined;
    return new Intl.NumberFormat(lang).format(v);
  } catch (_) {
    return String(v);
  }
}
function qhRenderDashboardSkeleton(cd) {
  if (!cd) return;
  if (cd.dataset.qhSkeleton === 'true' && cd.children.length === 5) return;
  cd.dataset.qhSkeleton = 'true';
  cd.innerHTML = Array.from({ length: 5 }, () =>
    '<div class="card qh-card-skeleton" aria-hidden="true"><span class="qh-skel-bar qh-skel-bar--val"></span><span class="qh-skel-bar qh-skel-bar--lbl"></span></div>'
  ).join('');
}
function qhSyncPlayingRowHighlight() {
  const activeId = State.currentTrack?.id ? String(State.currentTrack.id) : null;
  for (const tid of ['#tracks-table', '#library-table']) {
    const root = $(tid);
    if (!root) continue;
    root.querySelectorAll('tr[data-track-id]').forEach(tr => {
      const playing = !!activeId && tr.dataset.trackId === activeId;
      tr.classList.toggle('qh-track-playing', playing);
      if (playing) tr.setAttribute('aria-current', 'true');
      else tr.removeAttribute('aria-current');
    });
  }
}
async function loadDashboard() {
  if (AuthSession.state !== 'authenticated') return;
  const epoch=qhLibraryEpoch,read=++qhDashboardRead;
  qhDashboardPending=true;
  // Keep the last confirmed view while a read is in flight; errors still fail closed.
  if(qhDashboardState!=="ready"||!State.dashboard){qhDashboardState="loading";State.dashboard=null;}
  renderDashboard();
  try {
    const dashboard=await MichiAPI.dashboard();
    if(epoch!==qhLibraryEpoch||read!==qhDashboardRead||AuthSession.state!=='authenticated')return;
    if(!dashboard||typeof dashboard.library!=='object'||dashboard.library===null)throw Error('Unconfirmed dashboard');
    State.dashboard=dashboard;qhDashboardState='ready';qhDashboardPending=false;renderDashboard();updateTracksCount();
  } catch (_) {if(epoch===qhLibraryEpoch&&read===qhDashboardRead&&AuthSession.state==='authenticated'){State.dashboard=null;qhDashboardState='error';qhDashboardPending=false;renderDashboard();updateTracksCount();}}
}

// Pure contextual Hero state machine (R3-D01): deterministic state selection across
// offline, checking, anonymous, loading, error, scanning, playing, paused, stopped, empty_library, ready_idle.
function qhSelectHeroState(ctx) {
  const conn = ctx?.connState || 'online';
  const auth = ctx?.authState || 'anonymous';
  const dashState = ctx?.dashState || 'idle';
  const d = ctx?.dashboard || null;
  if (conn === 'offline' && !d) return { state: 'offline', stateKey: 'qh.legacy.offline', titleKey: 'qh.legacy.offline', detailKey: 'qh.ui.choose_song', ctaKey: 'common.retry', ctaMode: 'retry' };
  if (auth !== 'authenticated') {
    if (conn === 'checking') return { state: 'checking', stateKey: 'qh.legacy.checking', titleKey: 'common.loading', detailKey: 'auth.signin_required_desc', ctaKey: 'qh.ui.sign_in', ctaMode: 'signin' };
    return { state: 'anonymous', stateKey: 'qh.ui.auth_title', titleKey: 'auth.signin_required_title', detailKey: 'auth.signin_required_desc', ctaKey: 'qh.ui.sign_in', ctaMode: 'signin' };
  }
  if (!d) {
    if (dashState === 'error') return { state: 'error', stateKey: 'common.error', titleKey: 'error.could_not_load_dashboard', detailKey: 'qh.ui.choose_song', ctaKey: 'common.retry', ctaMode: 'retry' };
    if (dashState === 'loading') return { state: 'loading', stateKey: 'common.loading', titleKey: 'common.loading', detailKey: 'qh.ui.choose_song', ctaKey: 'qh.legacy.browse_library', ctaMode: '' };
    return { state: 'unverified', stateKey: 'qh.service.unknown', titleKey: 'qh.service.unknown', detailKey: 'qh.ui.choose_song', ctaKey: 'qh.legacy.browse_library', ctaMode: '' };
  }
  const lib = d.library || {};
  const play = d.playback || {};
  if (play.has_current) {
    const pState = play.state === 'playing' ? 'playing' : (play.state === 'paused' ? 'paused' : 'stopped');
    const stateKey = qhEnumKey(play.state, { playing: 'qh.chain.reported_playing', paused: 'qh.job.paused', stopped: 'qh.chain.reported_idle', idle: 'qh.chain.reported_idle' });
    return { state: pState, stateKey, titleText: play.title || t('qh.ui.unknown_title'), detailText: play.artist || play.album || '', ctaKey: 'qh.legacy.browse_library', ctaMode: '' };
  }
  if (ctx?.browserTrack) {
    const bt = ctx.browserTrack;
    const playing = ctx.browserPlaying === true;
    return {
      state: playing ? 'playing' : 'paused',
      stateKey: playing ? 'now_playing' : 'qh.job.paused',
      titleText: bt.title || t('qh.ui.unknown_title'),
      detailText: [bt.artist, bt.album].filter(Boolean).join(' · ') || t('qh.output.browser'),
      ctaKey: 'qh.legacy.browse_library',
      ctaMode: ''
    };
  }
  if (dashState === 'ready' && lib.tracks === 0) {
    return { state: 'empty_library', stateKey: 'qh.player.empty', titleKey: 'empty.library', detailKey: 'hero.scan_sub', ctaKey: 'qh.legacy.browse_library', ctaMode: '' };
  }
  return { state: 'ready_idle', stateKey: 'qh.player.empty', titleKey: 'qh.player.empty', detailKey: 'qh.ui.choose_song', ctaKey: 'qh.legacy.browse_library', ctaMode: '' };
}

function renderDashboard() {
  const d = State.dashboard;
  const cd = $('#dashboard-cards');
  if (!cd) return;
  document.body.dataset.qhAuth = AuthSession.state;
  if (AuthSession.state === 'authenticated') { try { localStorage.setItem('michi_ui_cards_hint', '1'); } catch (_) {} }
  else if (AuthSession.state === 'anonymous' || AuthSession.state === 'disabled') { try { localStorage.removeItem('michi_ui_cards_hint'); } catch (_) {} }
  cd.setAttribute("aria-busy",String(AuthSession.state==='authenticated'&&qhDashboardPending));
  const guide=$('#qh-dashboard-setup');if(guide)guide.hidden=!(AuthSession.state==='authenticated'&&qhDashboardState==='ready'&&d?.library?.tracks===0);
  qhRenderScan();

  const heroRoot = document.querySelector('.hero-dashboard');
  const isBrowserOut = typeof ServerPlayback === 'undefined' || ServerPlayback.outputTarget === 'browser';
  const heroModel = qhSelectHeroState({
    connState: typeof ConnectionStatus !== 'undefined' ? ConnectionStatus.state : 'online',
    authState: AuthSession.state,
    dashState: qhDashboardState,
    dashboard: d,
    browserTrack: isBrowserOut && State.currentTrack ? State.currentTrack : null,
    browserPlaying: isBrowserOut && State.audio?.paused === false,
  });
  if (heroRoot) heroRoot.dataset.qhHeroState = heroModel.state;

  const heroCta = $('#hero-primary-cta');
  if (!d) {
    const allowed=AuthSession.state==='authenticated';
    const stateEl=$('#dashboard-now-state'), titleEl=$('#dashboard-now-title'), detail=$('#dashboard-now-detail'), meta=$('#dashboard-meta');
    if (!allowed) {
      if (stateEl) stateEl.textContent = t(heroModel.stateKey);
      if (titleEl) titleEl.textContent = t(heroModel.titleKey);
      if (detail) detail.textContent = t(heroModel.detailKey);
      if (meta) meta.textContent = '';
      if (heroCta) { heroCta.textContent = t(heroModel.ctaKey); heroCta.dataset.qhHeroMode = heroModel.ctaMode || 'signin'; }
      delete cd.dataset.qhSkeleton;
      cd.replaceChildren();
    } else {
      if (stateEl) stateEl.textContent = t(heroModel.stateKey);
      if (titleEl) titleEl.textContent = t(heroModel.titleKey);
      if (detail) detail.textContent = t(heroModel.detailKey);
      if (meta) meta.textContent = '';
      if (heroCta) { heroCta.textContent = t('qh.legacy.browse_library'); delete heroCta.dataset.qhHeroMode; }
      if (qhDashboardState === 'error') {
        delete cd.dataset.qhSkeleton;
        renderEmpty(cd,fluentIcon('warning'),t('error.could_not_load_dashboard'),'');
        const retry=document.createElement('button');retry.type='button';retry.className='btn btn-ghost';retry.dataset.i18n='common.retry';retry.textContent=t('common.retry');retry.addEventListener('click',loadDashboard);cd.append(retry);
      } else {
        qhRenderDashboardSkeleton(cd);
      }
    }
    return;
  }
  delete cd.dataset.qhSkeleton;
  if (heroCta) { heroCta.textContent = t(heroModel.ctaKey); delete heroCta.dataset.qhHeroMode; }

  const lib = d.library || {};
  const health = d.health || {};

  const nowTitle = $('#dashboard-now-title');
  const nowDetail = $('#dashboard-now-detail');
  const nowState = $('#dashboard-now-state');
  if (nowTitle) nowTitle.textContent = heroModel.titleText !== undefined ? heroModel.titleText : t(heroModel.titleKey);
  if (nowDetail) nowDetail.textContent = heroModel.detailText !== undefined ? heroModel.detailText : t(heroModel.detailKey);
  if (nowState) nowState.textContent = t(heroModel.stateKey);

  function fmtHours(ms) {
    if (!ms && ms !== 0) return '—';
    const h = Math.floor(ms / 3600000);
    return qhFmtInt(h) + 'h';
  }

  function val(v) { return Number.isFinite(v) && v>=0 ? esc(qhFmtInt(v)) : '—'; }

  const markup =
    '<div class="card"><div class="card-icon">' + fluentIcon('streaming') + '</div><div class="card-value">' + val(lib.tracks) + '</div><div class="card-label">' + esc(t('qh.ui.tracks')) + '</div></div>' +
    '<div class="card"><div class="card-icon">' + fluentIcon('album') + '</div><div class="card-value">' + val(lib.albums) + '</div><div class="card-label">' + esc(t('qh.ui.albums')) + '</div></div>' +
    '<div class="card"><div class="card-icon">' + fluentIcon('person') + '</div><div class="card-value">' + val(lib.artists) + '</div><div class="card-label">' + esc(t('qh.ui.artists')) + '</div></div>' +
    '<div class="card"><div class="card-icon">' + fluentIcon('clock') + '</div><div class="card-value">' + fmtHours(lib.total_duration_ms) + '</div><div class="card-label">' + esc(t('qh.music.duration')) + '</div></div>' +
    '<div class="card"><div class="card-icon">' + fluentIcon('folder') + '</div><div class="card-value">' + val(health.missing_files) + '</div><div class="card-label">' + esc(t('qh.ui.missing_files')) + ' ' + (Number.isSafeInteger(health.missing_files)&&health.missing_files>=0 ? (health.missing_files === 0 ? '<span class="badge stable">' + esc(t('qh.ui.healthy')) + '</span>' : '<span class="badge error">' + esc(t('qh.ui.attention')) + '</span>') : '') + '</div></div>';

  if(cd.innerHTML!==markup)cd.innerHTML=markup;
  var meta = $('#dashboard-meta');
  if (meta) {
    var statusText = {
      online: 'qh.legacy.online',
      degraded: 'qh.maint.health_degraded',
      checking: 'qh.legacy.checking',
      offline: 'qh.legacy.offline',
    }[ConnectionStatus.state] || 'qh.legacy.offline';
    meta.textContent = t(statusText) + ' · v' + (State.serverInfo?.version || '--') +
      (Number.isSafeInteger(lib.tracks) ? ' · ' + t('qh.ui.tracks') + ': ' + qhFmtInt(lib.tracks) : '') +
      (qhDashboardPending ? ' · ' + t('common.loading') : '');
  }
}

// ── Tracks & Library ────────────────────────────────────────────
let qhViewRead=0;
let qhCatalogState='idle',qhLibraryView={kind:'catalog',state:'idle'};
const QH_LIBRARY_PAGE=100;
let qhCatalogOffset=0,qhCatalogPage=null,qhCatalogHasNext=false,qhCatalogPending=false,qhCatalogPageError=false,qhViewOffset=0;
let qhCatalogCursors=[null],qhCatalogNextCursor=null,qhCatalogStaleCursor=false;
let qhLibraryMode='songs',qhAlbumsList=[],qhAlbumsState='idle',qhAlbumsRead=0;
// Playlist mutations may request a projection update, but never replace view state directly.
function qhRenameLibraryPlaylist(id,name){
  if(qhLibraryView.kind!=='playlist'||qhLibraryView.id!==id)return false;
  qhLibraryView={...qhLibraryView,name};qhRenderLibrary(false);return true;
}
function qhRemoveLibraryPlaylist(id){
  if(qhLibraryView.kind!=='playlist'||qhLibraryView.id!==id)return false;
  qhReturnCatalog();return true;
}
function qhLibraryRows(){return qhLibraryView.kind==='catalog'?State.tracks:State.tracks.slice(qhViewOffset,qhViewOffset+QH_LIBRARY_PAGE);}
let qhCatalogRefreshOwner=null,qhCatalogRefreshStale=false,qhCatalogRevision=0;
function qhCancelCatalogRefresh(){const owner=qhCatalogRefreshOwner;qhCatalogRefreshOwner=null;if(owner)owner.resolve(false);qhCatalogRefreshStale=false;++qhCatalogRevision;}
function qhResetCatalogPagination(){qhCancelCatalogRefresh();qhCatalogOffset=0;qhCatalogPage=null;qhCatalogHasNext=false;qhCatalogPending=false;qhCatalogPageError=false;qhViewOffset=0;qhCatalogCursors=[null];qhCatalogNextCursor=null;qhCatalogStaleCursor=false;const banner=$('#qh-library-stale-banner');if(banner)banner.hidden=true;}
function qhReloadStaleCatalog(){qhCatalogStaleCursor=false;const banner=$('#qh-library-stale-banner');if(banner)banner.hidden=true;return loadTracks(0,false);}
function qhRenderStaleBanner(){const banner=$('#qh-library-stale-banner');if(banner)banner.hidden=!qhCatalogStaleCursor;}
function qhSwitchLibraryMode(mode){
  const next=mode==='albums'?'albums':'songs';
  qhLibraryMode=next;
  const songsTab=$('#qh-lib-tab-songs'),albumsTab=$('#qh-lib-tab-albums');
  if(songsTab){songsTab.classList.toggle('active',next==='songs');songsTab.setAttribute('aria-selected',String(next==='songs'));songsTab.tabIndex=next==='songs'?0:-1;}
  if(albumsTab){albumsTab.classList.toggle('active',next==='albums');albumsTab.setAttribute('aria-selected',String(next==='albums'));albumsTab.tabIndex=next==='albums'?0:-1;}
  const grid=$('#qh-albums-grid'),table=$('#library-table');
  if(next==='albums'){
    qhActiveAlbumMeta=null;qhRenderAlbumDetailHeader();
    if(grid)grid.hidden=false;if(table)table.hidden=true;
    for(const suffix of ['','-top']){const bar=$('#qh-library-pagination'+suffix);if(bar)bar.hidden=true;}
    const ctx=$('#qh-library-context');if(ctx)ctx.textContent=t('qh.music.tab_albums');
    const back=$('#qh-library-back');if(back)back.hidden=true;
    if(qhAlbumsState==='ready'&&qhAlbumsList.length){qhRenderAlbumsGrid();}else{void qhLoadAlbums();}
  }else{
    qhActiveAlbumMeta=null;qhRenderAlbumDetailHeader();
    if(grid)grid.hidden=true;if(table)table.hidden=false;
    qhRenderLibrary(false);
  }
}
async function qhLoadAlbums(){
  if(!canPerformProtectedAction())return;
  const grid=$('#qh-albums-grid');if(!grid)return;
  const epoch=qhLibraryEpoch,read=++qhAlbumsRead;
  const current=()=>epoch===qhLibraryEpoch&&read===qhAlbumsRead&&AuthSession.state==='authenticated';
  qhAlbumsState='loading';
  renderEmpty(grid,fluentIcon('clock'),t('common.loading'),'','common.loading');
  try{
    const resp=await MichiAPI.albums({limit:100,cancelKey:'library-albums'});
    if(!current())return;
    const albums=Array.isArray(resp?.albums)?resp.albums:[];
    qhAlbumsList=albums;qhAlbumsState='ready';
    qhRenderAlbumsGrid();
  }catch(_){
    if(!current())return;
    qhAlbumsState='error';
    renderEmpty(grid,fluentIcon('warning'),t('common.error'),'','common.error');
  }
}
function qhRenderAlbumsGrid(){
  const grid=$('#qh-albums-grid');if(!grid)return;
  grid.replaceChildren();
  if(!qhAlbumsList.length){renderEmpty(grid,fluentIcon('album'),t('empty.library'),'');return;}
  for(const alb of qhAlbumsList){
    const card=document.createElement('button');card.type='button';card.className='qh-album-card';
    card.dataset.albumId=String(alb.id||'');
    const art=document.createElement('div');art.className='qh-album-art';
    if(typeof alb.artwork_id==='string'&&alb.artwork_id){
      const img=document.createElement('img');img.className='michi-artwork';img.alt='';img.loading='lazy';img.decoding='async';
      img.setAttribute('src','/api/v1/artwork/'+encodeURIComponent(alb.artwork_id));
      art.append(img);
    }else{
      art.innerHTML=fluentIcon('album');
    }
    const info=document.createElement('div');info.className='qh-album-copy';
    const title=document.createElement('strong');title.textContent=alb.title||alb.name||'—';
    const yearTxt=Number.isSafeInteger(alb.year)&&alb.year>0?String(alb.year):'';
    const sub=document.createElement('span');sub.textContent=[alb.artist,yearTxt,Number.isFinite(alb.track_count)?t('qh.music.tracks_count',{n:qhFmtInt(alb.track_count)}):''].filter(Boolean).join(' · ')||'—';
    info.append(title,sub);card.append(art,info);
    card.addEventListener('click',()=>{if(AuthSession.state==='authenticated'&&card.isConnected)void qhOpenAlbumDetail(alb);});
    grid.append(card);
  }
}
let qhActiveAlbumMeta=null;
function qhRenderAlbumDetailHeader(){
  const hdr=$('#qh-album-detail-header');if(!hdr)return;
  if(AuthSession.state!=='authenticated'||qhLibraryMode!=='songs'||qhLibraryView.kind!=='album'||!qhActiveAlbumMeta){
    hdr.hidden=true;hdr.replaceChildren();return;
  }
  const alb=qhActiveAlbumMeta;
  hdr.hidden=false;hdr.replaceChildren();
  const art=document.createElement('div');art.className='qh-album-detail-art';
  if(typeof alb.artwork_id==='string'&&alb.artwork_id){
    const img=document.createElement('img');img.className='michi-artwork';img.alt='';img.loading='lazy';img.decoding='async';
    img.setAttribute('src','/api/v1/artwork/'+encodeURIComponent(alb.artwork_id));
    art.append(img);
  }else{
    art.innerHTML=fluentIcon('album');
  }
  const copy=document.createElement('div');copy.className='qh-album-detail-copy';
  const title=document.createElement('h3');title.className='qh-album-detail-title';title.textContent=alb.title||alb.name||'—';
  const yearTxt=Number.isSafeInteger(alb.year)&&alb.year>0?String(alb.year):'';
  const countVal=qhLibraryView.state==='ready'?State.tracks.length:(Number.isFinite(alb.track_count)?alb.track_count:null);
  const sub=document.createElement('p');sub.className='qh-album-detail-meta';
  sub.textContent=[alb.artist,yearTxt,countVal!==null?t('qh.music.tracks_count',{n:qhFmtInt(countVal)}):''].filter(Boolean).join(' · ')||'—';
  const actions=document.createElement('div');actions.className='qh-album-detail-actions';
  const playBtn=document.createElement('button');playBtn.type='button';playBtn.className='btn btn-primary btn-sm';playBtn.id='qh-album-play-btn';
  playBtn.innerHTML=fluentIcon('play')+'<span>'+esc(t('common.play'))+'</span>';
  playBtn.disabled=qhLibraryView.state!=='ready'||!State.tracks.length;
  playBtn.addEventListener('click',()=>{if(AuthSession.state==='authenticated'&&State.tracks.length&&typeof playTrack==='function')void playTrack(0);});
  const backBtn=document.createElement('button');backBtn.type='button';backBtn.className='btn btn-ghost btn-sm';backBtn.id='qh-album-back-btn';
  backBtn.innerHTML=fluentIcon('back')+'<span>'+esc(t('qh.music.tab_albums'))+'</span>';
  const retId=String(alb.id||'');
  backBtn.addEventListener('click',()=>{
    qhActiveAlbumMeta=null;hdr.hidden=true;hdr.replaceChildren();
    qhSwitchLibraryMode('albums');
    document.querySelector('#qh-albums-grid .qh-album-card[data-album-id="'+CSS.escape(retId)+'"]')?.focus();
  });
  actions.append(playBtn,backBtn);
  copy.append(title,sub,actions);
  hdr.append(art,copy);
}
async function qhOpenAlbumDetail(alb){
  if(!canPerformProtectedAction()||!alb?.id)return;
  qhActiveAlbumMeta={id:alb.id,title:alb.title||alb.name||'',artist:alb.artist||'',year:alb.year,artwork_id:alb.artwork_id||null,track_count:alb.track_count};
  qhLibraryMode='songs';
  const grid=$('#qh-albums-grid'),table=$('#library-table');
  if(grid)grid.hidden=true;if(table)table.hidden=false;
  const songsTab=$('#qh-lib-tab-songs'),albumsTab=$('#qh-lib-tab-albums');
  if(songsTab){songsTab.classList.remove('active');songsTab.setAttribute('aria-selected','false');}
  if(albumsTab){albumsTab.classList.add('active');albumsTab.setAttribute('aria-selected','true');}
  return qhOpenLibraryView('album',{id:alb.id,name:alb.title||alb.name||''},async()=>{
    const detail=await MichiAPI.album(alb.id);
    return {tracks:Array.isArray(detail?.tracks)?detail.tracks:[]};
  });
}
function qhCatalogRows(){return qhCatalogPage??State.allTracks;}
function qhRenderLibraryPagination(){
  const catalog=qhLibraryView.kind==='catalog',offset=catalog?qhCatalogOffset:qhViewOffset,hasNext=catalog?qhCatalogHasNext:offset+QH_LIBRARY_PAGE<State.tracks.length;
  const ready=AuthSession.state==='authenticated'&&qhLibraryView.state==='ready',busy=catalog&&qhCatalogPending,error=catalog&&(qhCatalogPageError||qhCatalogRefreshStale);
  for(const suffix of ['', '-top']){
    const bar=$('#qh-library-pagination'+suffix),prev=$('#qh-library-prev'+suffix),next=$('#qh-library-next'+suffix),status=$('#qh-library-page-status'+suffix);if(!bar||!prev||!next||!status)continue;
    bar.hidden=!ready||(!offset&&!hasNext&&!busy&&!error);prev.disabled=!ready||offset===0||busy;next.disabled=!ready||!hasNext||busy;
    status.textContent=!ready?'':busy?t('common.loading'):error?t('common.error'):t('qh.music.page_range',{start:offset+1,end:offset+qhLibraryRows().length});
  }
}
async function qhPageLibrary(step){
  if(![1,-1].includes(step)||AuthSession.state!=='authenticated'||!canPerformProtectedAction()||qhLibraryView.state!=='ready'||(qhLibraryView.kind==='catalog'&&qhCatalogPending))return;
  const before=document.activeElement,epoch=qhLibraryEpoch,viewRead=qhViewRead,kind=qhLibraryView.kind;
  const catalog=kind==='catalog',previous=catalog?qhCatalogOffset:qhViewOffset;
  if(catalog){
    if((step===-1&&previous===0)||(step===1&&!qhCatalogHasNext))return;
    await loadTracks(previous+step*QH_LIBRARY_PAGE,true);
  }else{
    const offset=previous+step*QH_LIBRARY_PAGE;if(offset<0||offset>=State.tracks.length)return;
    qhViewOffset=offset;qhRenderLibrary(false);
  }
  // Keep the user in the controls after an asynchronous read, but never steal focus from another view.
  const newOffset=catalog?qhCatalogOffset:qhViewOffset;
  if(epoch!==qhLibraryEpoch||viewRead!==qhViewRead||kind!==qhLibraryView.kind||currentSection!=='library'||!before?.closest('.qh-page-nav')||!(document.activeElement===document.body||document.activeElement?.closest('.qh-page-nav')))return;
  const suffix=newOffset!==previous?'-top':before.id.endsWith('-top')?'-top':'';
  const target=$(step>0?'#qh-library-next'+suffix:'#qh-library-prev'+suffix),fallback=$(step>0?'#qh-library-prev'+suffix:'#qh-library-next'+suffix);
  if(target&&!target.disabled)target.focus();else if(fallback&&!fallback.disabled)fallback.focus();else $('#library-table .qh-song-details')?.focus();
}
function qhBindPagination(){for(const suffix of ['', '-top'])for(const [direction,step] of [['prev',-1],['next',1]]){const el=$('#qh-library-'+direction+suffix);if(el&&!el.dataset.qhBound){el.dataset.qhBound='true';el.addEventListener('click',()=>qhPageLibrary(step));}}}

function qhTracksValid(raw){return Array.isArray(raw?.tracks)&&raw.tracks.every(item=>qhValidTrackId(item?.id));}
function qhMergeTrack(track){
  if(!qhValidTrackId(track?.id))return;
  for(const list of [State.allTracks,State.tracks,qhCatalogRows()])for(const item of list)if(item.id===track.id){item.starred=track.starred;item.rating=track.rating;}
  ++qhCatalogRevision;qhRenderLibrary();
}
function qhRenderLibrary(refreshDashboard=true){
  updateTracksCount();
  // Dashboard owns the first catalog page; view-only navigation must not replace its DOM.
  if(refreshDashboard)renderTracks(State.allTracks,'tracks-table', {kind:'catalog',state:qhCatalogState});
  if(qhLibraryMode==='albums'){qhRenderAlbumDetailHeader();qhRenderStaleBanner();return;}
  qhRenderAlbumDetailHeader();
  renderTracks(qhLibraryRows(),'library-table',qhLibraryView,State.tracks);qhBindPagination();qhRenderLibraryPagination();qhRenderStaleBanner();
  const context=$('#qh-library-context');if(context)context.textContent=qhLibraryView.kind==='search'?t('qh.music.showing',{n:qhLibraryRows().length,total:State.tracks.length}):(qhLibraryView.kind==='playlist'||qhLibraryView.kind==='album')?qhLibraryView.name||'':t('qh.music.catalog');
  if(context&&qhLibraryView.state!=='ready')context.textContent=qhLibraryView.state==='loading'?t('common.loading'):qhLibraryView.state==='error'?t('common.error'):'';
  const back=$('#qh-library-back');if(back)back.hidden=qhLibraryView.kind==='catalog';
  const chip=$('#qh-library-search-chip');
  if(chip){
    if(qhLibraryView.kind==='search'&&qhLibraryView.query){
      chip.hidden=false;chip.textContent='';
      const qSpan=document.createElement('span');qSpan.textContent='"'+String(qhLibraryView.query)+'"';
      const clr=document.createElement('button');clr.type='button';clr.className='qh-search-chip-clear';clr.innerHTML=fluentIcon('dismiss');
      qhLocaleLabel(clr,'common.close');
      clr.addEventListener('click',()=>{if(AuthSession.state==='authenticated'&&clr.isConnected)qhReturnCatalog(true);});
      chip.append(qSpan,clr);
    }else{
      chip.hidden=true;chip.textContent='';
    }
  }
}
async function qhReadCatalogPage(offset,cursorToken){
  const params=cursorToken?{limit:QH_LIBRARY_PAGE,cursor:cursorToken}:{limit:QH_LIBRARY_PAGE+1,offset};
  const raw=await MichiAPI.tracks(params);
  if(!qhTracksValid(raw)||raw.tracks.length>QH_LIBRARY_PAGE+1||new Set(raw.tracks.map(x=>x.id)).size!==raw.tracks.length)throw Error('Unconfirmed catalog');
  const nextCursor=typeof raw.next_cursor_token==='string'&&raw.next_cursor_token?raw.next_cursor_token:null;
  const hasNext=nextCursor!==null||raw.tracks.length>QH_LIBRARY_PAGE||raw.has_more===true;
  return {rows:raw.tracks.slice(0,QH_LIBRARY_PAGE),hasNext,nextCursor};
}
function qhSameCatalogRows(a,b){return JSON.stringify(a)===JSON.stringify(b);}
// Initial load/page turns retain their own authority. Live/scan invalidations
// use one session-owned drain, with at most one pending trailing refresh.
function qhRefreshCatalog(){
  if(AuthSession.state!=='authenticated')return Promise.resolve(false);
  if(!qhCatalogRefreshOwner){
    let resolve;const promise=new Promise(r=>resolve=r);
    qhCatalogRefreshOwner={epoch:qhLibraryEpoch,dirty:true,running:false,promise,resolve,result:false};
  }
  const owner=qhCatalogRefreshOwner;owner.dirty=true;qhDrainCatalogRefresh();return owner.promise;
}
async function qhDrainCatalogRefresh(){
  const owner=qhCatalogRefreshOwner;
  const active=()=>owner&&qhCatalogRefreshOwner===owner&&owner.epoch===qhLibraryEpoch&&AuthSession.state==='authenticated';
  if(!active()||owner.running||qhCatalogPending)return;
  owner.running=true;
  try{
    while(active()&&owner.dirty&&!qhCatalogPending){
      owner.dirty=false;
      if(qhCatalogState!=='ready'){await Promise.allSettled([loadDashboard(),loadTracks()]);if(active())owner.result=qhCatalogState==='ready';continue;}
      const read=qhLibraryRead,revision=qhCatalogRevision,offset=qhCatalogOffset;
      // Do not supersede an intentional page turn or overwrite a confirmed mutation.
      const current=()=>active()&&read===qhLibraryRead&&revision===qhCatalogRevision&&offset===qhCatalogOffset&&!qhCatalogPending;
      const results=(await Promise.allSettled([qhReadCatalogPage(0),...(offset?[qhReadCatalogPage(offset)]:[]),loadDashboard()])).slice(0,offset?2:1);
      if(!active())return;
      if(!current()){owner.dirty=true;continue;}
      try{
        if(results.some(r=>r.status!=='fulfilled'))throw Error('Catalog refresh failed');
        const first=results[0].value,visible=offset?results[1].value:first;
        // Offset API has no snapshot token. Reject an obvious inconsistent pair.
        if(offset&&visible.rows.length&&(!first.hasNext||visible.rows.some(t=>first.rows.some(f=>f.id===t.id))))throw Error('Inconsistent catalog pages');
        // Empty former page: return to the verified first page, not an invented last offset.
        const fallback=offset>0&&!visible.rows.length,selected=fallback?first:visible;
        const dashboardChanged=!qhSameCatalogRows(State.allTracks,first.rows);
        const pageChanged=fallback||!qhSameCatalogRows(qhCatalogRows(),selected.rows);
        if(dashboardChanged)State.allTracks=first.rows;
        if(pageChanged)qhCatalogPage=selected.rows;
        if(fallback)qhCatalogOffset=0;
        qhCatalogHasNext=selected.hasNext;qhCatalogRefreshStale=false;qhCatalogPageError=false;owner.result=true;
        if(qhLibraryView.kind==='catalog'){
          if(pageChanged)State.tracks=qhCatalogRows();
          if(pageChanged){qhRenderLibrary(dashboardChanged);continue;}
        }
        if(dashboardChanged)renderTracks(State.allTracks,'tracks-table',{kind:'catalog',state:qhCatalogState});
        updateTracksCount();qhRenderLibraryPagination();
      }catch(_){if(current()){qhCatalogRefreshStale=true;owner.result=false;updateTracksCount();qhRenderLibraryPagination();}}
    }
  }finally{
    owner.running=false;
    if(active()&&!owner.dirty){qhCatalogRefreshOwner=null;owner.resolve(owner.result);}
  }
}
async function loadTracks(offset=0,turnPage=false) {
  if(AuthSession.state!=='authenticated'||!Number.isSafeInteger(offset)||offset<0)return;
  const epoch=qhLibraryEpoch,read=++qhLibraryRead,viewRead=qhViewRead;
  const current=()=>epoch===qhLibraryEpoch&&read===qhLibraryRead&&AuthSession.state==='authenticated';
  qhCatalogPending=true;qhCatalogPageError=false;let dashboardChanged=!turnPage,committed=false;
  if(!turnPage){qhCatalogRefreshStale=false;qhCatalogStaleCursor=false;qhCatalogCursors=[null];qhCatalogNextCursor=null;qhCatalogState='loading';if(qhLibraryView.kind==='catalog'){qhLibraryView={kind:'catalog',state:'loading'};State.tracks=[];} State.allTracks=[];qhCatalogPage=null;qhCatalogOffset=0;qhCatalogHasNext=false;qhRenderLibrary();}else qhRenderLibraryPagination();
  try{
    const pageIdx=Math.floor(offset/QH_LIBRARY_PAGE);
    const cursorToken=turnPage?(qhCatalogCursors[pageIdx]||(offset>qhCatalogOffset?qhCatalogNextCursor:null)):null;
    const result=await qhReadCatalogPage(offset,cursorToken);if(!current())return;
    if(turnPage&&(qhLibraryView.kind!=='catalog'||qhViewRead!==viewRead))return;
    if(turnPage&&offset>0&&!result.rows.length)throw Error('Catalog changed');
    const page=result.rows;
    if(offset===0){State.allTracks=page;dashboardChanged=true;qhCatalogCursors=[null];}
    else if(cursorToken){qhCatalogCursors[pageIdx]=cursorToken;}
    qhCatalogNextCursor=result.nextCursor||null;
    if(qhCatalogNextCursor)qhCatalogCursors[pageIdx+1]=qhCatalogNextCursor;
    qhCatalogStaleCursor=false;
    committed=true;
    qhCatalogPage=page;qhCatalogOffset=offset;qhCatalogHasNext=result.hasNext;qhCatalogState='ready';
    if(qhLibraryView.kind==='catalog'){State.tracks=page;qhLibraryView={kind:'catalog',state:'ready'};}
  }catch(err){if(current()){if(err?.status===409||err?.code==='STALE_CURSOR'){qhCatalogStaleCursor=true;}if(turnPage){if(qhLibraryView.kind==='catalog'&&qhViewRead===viewRead)qhCatalogPageError=true;}else{qhCatalogState='error';if(qhLibraryView.kind==='catalog')qhLibraryView={kind:'catalog',state:'error'};}}}
  finally{if(current()){qhCatalogPending=false;if(turnPage&&!committed){qhRenderLibraryPagination();qhRenderStaleBanner();}else qhRenderLibrary(dashboardChanged);qhDrainCatalogRefresh();}}
}
function qhReturnCatalog(clearInput=true){
  ++qhViewRead;const input=$('#search-input');if(input&&clearInput)input.value='';
  qhLibraryMode='songs';
  const grid=$('#qh-albums-grid'),table=$('#library-table');if(grid)grid.hidden=true;if(table)table.hidden=false;
  const songsTab=$('#qh-lib-tab-songs'),albumsTab=$('#qh-lib-tab-albums');
  if(songsTab){songsTab.classList.add('active');songsTab.setAttribute('aria-selected','true');songsTab.tabIndex=0;}
  if(albumsTab){albumsTab.classList.remove('active');albumsTab.setAttribute('aria-selected','false');albumsTab.tabIndex=-1;}
  qhLibraryView={kind:'catalog',state:qhCatalogState};State.tracks=qhCatalogRows();qhViewOffset=0;qhRenderLibrary(false);
  if(qhCatalogState==='error'||qhCatalogState==='idle')return loadTracks();
}
function updateTracksCount(){
  const el1=$('#tracks-count'),el2=$('#library-meta');const lib=State.dashboard?.library;
  if(el1)el1.textContent=qhCatalogState==='ready'?t('qh.music.showing',{n:qhFmtInt(Math.min(State.allTracks.length,100)),total:Number.isFinite(lib?.tracks)?qhFmtInt(lib.tracks):'—'})+(qhCatalogRefreshStale?' · '+t('common.error'):''):'—';
  if(el2)el2.textContent=qhLibraryView.kind==='catalog'&&qhCatalogState==='ready'?t('qh.music.page_range',{start:State.tracks.length?qhFmtInt(qhCatalogOffset+1):0,end:qhFmtInt(qhCatalogOffset+State.tracks.length)})+(qhCatalogRefreshStale?' · '+t('common.error'):''):'';
}
function renderTracks(tracks,tableId,view={kind:'catalog',state:'idle'},queueTracks=tracks){
  const container=$('#'+(tableId||'tracks-table'));if(!container)return;
  if(AuthSession.state!=='authenticated'){renderEmpty(container,fluentIcon('lock'),t('auth.signin_required_title'),t('auth.signin_required_desc'),'auth.signin_required_title','auth.signin_required_desc');return;}
  if(view.state==='loading'||view.state==='idle'){renderEmpty(container,fluentIcon('clock'),t('common.loading'),'','common.loading');return;}
  if(view.state==='error'){renderEmpty(container,fluentIcon('warning'),t('common.error'),'','common.error');const b=document.createElement('button');b.type='button';b.className='btn btn-primary';b.textContent=t('common.retry');b.addEventListener('click',()=>view.kind==='search'?handleSearch(view.query):view.kind==='playlist'?openPlaylistTracks(view.id,view.name):loadTracks());container.append(b);return;}
  if(!tracks?.length){
    const isLib=container.id==='library-table',dashSetupVisible=container.id==='tracks-table'&&$('#qh-dashboard-setup')&&!$('#qh-dashboard-setup').hidden;
    if(view.kind==='catalog'&&dashSetupVisible){
      renderEmpty(container,fluentIcon('history'),t('empty.no_history'),t('qh.ui.choose_song'),'empty.no_history','qh.ui.choose_song');
      return;
    }
    renderEmpty(container,fluentIcon(view.kind==='catalog'?'library':'search'),view.kind==='catalog'?t('empty.library'):t('qh.music.no_results'),'');if(view.kind==='catalog'){
    const items=dashSetupVisible?[]:isLib?[['qh.operation.import',()=>{showSection('settings');qhFindNavigate('library','#settings-file-input');}]]:[['qh.operation.scan',()=>{showSection('scan');handleScan();}],['qh.operation.import',()=>{showSection('settings');qhFindNavigate('library','#settings-file-input');}]];
    if(items.length){const actions=document.createElement('div');actions.className='qh-empty-actions';for(const [key,fn] of items){const b=document.createElement('button');b.type='button';b.className='btn btn-ghost';b.textContent=t(key);b.addEventListener('click',()=>{if(AuthSession.state==='authenticated'&&b.isConnected)fn();});actions.append(b);}container.append(actions);}
  }return;}
  const focused=document.activeElement,focusedRow=focused?.closest?.('tr[data-track-id]');
  const focusId=focusedRow&&container.contains(focusedRow)?focusedRow.dataset.trackId:null;
  const focusAction=focusId?focused.dataset.qhTrackAction:null;
  const expandedIds=new Set(Array.from(container.querySelectorAll('tr[data-track-id] .qh-song-actions[data-expanded="true"]')).map(el=>el.closest('tr').dataset.trackId));
  // Capture this render's identities and ordering. Never reinterpret an index against State.tracks.
  const epoch=qhLibraryEpoch,generation=AuthSession.generation,snapshot=tracks.slice(0,100).map(track=>({...track})),queue=queueTracks.slice();
  const table=document.createElement('table');table.className='qh-music-table';
  const head=document.createElement('thead');head.innerHTML='<tr><th scope="col">'+esc(t('qh.music.song'))+'</th><th scope="col">'+esc(t('qh.music.duration'))+'</th><th scope="col">'+esc(t('qh.music.actions'))+'</th></tr>';table.append(head);
  const body=document.createElement('tbody');
  // Parse only static, allowlisted markup once per render. Track metadata is
  // assigned as text/encoded URL on clones, never interpolated into HTML.
  const template=document.createElement('template');
  template.innerHTML='<tr><td class="qh-song"><button type="button" class="qh-song-details" data-qh-track-action="details"><span class="qh-song-art">'+fluentIcon('streaming')+'</span><span class="qh-song-copy"><strong></strong><span></span><span class="qh-song-compact-duration"></span></span></button></td><td class="qh-song-duration"></td><td class="qh-song-actions"><div class="qh-track-actions">'+
    '<button type="button" class="btn btn-ghost qh-track-action" data-qh-track-action="play">'+fluentIcon('play')+'</button>'+
    '<button type="button" class="btn btn-ghost qh-track-action qh-track-more" data-qh-track-action="more">'+fluentIcon('menu')+'</button>'+
    '<button type="button" class="btn btn-ghost qh-track-action qh-track-secondary" data-qh-track-action="favorite">'+fluentIcon('star')+'</button>'+
    '<button type="button" class="btn btn-ghost qh-track-action qh-track-secondary" data-qh-track-action="queue">'+fluentIcon('add')+'</button></div></td></tr>';
  const rowTracks=new WeakMap();
  const setExpanded=(actions,more,open)=>{actions.dataset.expanded=String(open);more.setAttribute('aria-expanded',String(open));};
  const currentRow=row=>epoch===qhLibraryEpoch&&generation===AuthSession.generation&&AuthSession.state==='authenticated'&&table.isConnected&&table.parentElement===container&&body.parentElement===table&&row?.parentElement===body&&rowTracks.has(row);
  for(const track of snapshot){
    const tr=template.content.firstElementChild.cloneNode(true);tr.dataset.trackId=track.id;
    const [song,duration,actions]=tr.children,details=song.firstElementChild,copy=details.lastElementChild;
    if(typeof track.artwork_id==='string'&&track.artwork_id){const img=document.createElement('img');img.className='michi-artwork qh-song-art';img.alt='';img.loading='lazy';img.decoding='async';img.setAttribute('src','/api/v1/artwork/'+encodeURIComponent(track.artwork_id));details.firstElementChild.replaceWith(img);}
    copy.children[0].textContent=track.title||'—';copy.children[1].textContent=[track.artist,track.album,track.format].filter(Boolean).join(' · ')||'—';
    duration.textContent=Number.isFinite(track.duration_ms)?fmtDur(track.duration_ms):'—';copy.children[2].textContent=duration.textContent;
    rowTracks.set(tr,track);
    const [play,more,favorite,add]=actions.firstElementChild.children;
    setExpanded(actions,more,expandedIds.has(track.id));
    if(track.starred)favorite.firstElementChild.className='ui-icon fluent-star-filled';
    favorite.setAttribute('aria-pressed',String(!!track.starred));
    qhLocaleLabel(play,'common.play');qhLocaleLabel(more,'qh.music.actions');
    qhLocaleLabel(favorite,'qh.music.favorite');qhLocaleLabel(add,'qh.music.queue');
    body.append(tr);
  }
  // One delegated pair per table; identity is tied to the actual row, not a
  // mutable index or dataset. Removed rows and obsolete tables cannot dispatch.
  body.addEventListener('click',event=>{
    const button=event.target?.closest?.('button[data-qh-track-action]'),row=button?.closest('tr');
    if(!currentRow(row)||button.disabled)return;const track=rowTracks.get(row);
    switch(button.dataset.qhTrackAction){
      case 'details':qhOpenTrackDetail(track);break;
      case 'play':qhPlayTrack(track,queue);break;
      case 'favorite':qhToggleStar(track);break;
      case 'queue':qhAddToQueue(track);break;
      case 'more':{const actions=button.closest('.qh-song-actions');if(actions)setExpanded(actions,button,actions.dataset.expanded!=='true');break;}
    }
  });
  body.addEventListener('keydown',event=>{
    if(event.key!=='Escape')return;const actions=event.target?.closest?.('.qh-song-actions'),row=actions?.closest('tr');
    if(!currentRow(row)||actions.dataset.expanded!=='true')return;const more=actions.querySelector('[data-qh-track-action="more"]');
    if(more?.getClientRects().length){event.preventDefault();event.stopPropagation();setExpanded(actions,more,false);more.focus();}
  });
  table.append(body);container.replaceChildren(table);
  qhSyncPlayingRowHighlight();
  if(focusId&&focusAction){const rows=Array.from(body.querySelectorAll('tr')).filter(row=>row.dataset.trackId===focusId);if(rows.length===1){const next=Array.from(rows[0].querySelectorAll('button')).find(button=>button.dataset.qhTrackAction===focusAction);if(next?.getClientRects().length)next.focus();else rows[0].querySelector('.qh-song-details')?.focus();}}
}
async function toggleStar(idx){return qhToggleStar(State.tracks[idx]);}
async function qhToggleStar(track){
  if(!canPerformProtectedAction()||!qhValidTrackId(track?.id)||qhTrackMutations.has(track.id))return;
  const id=track.id,next=!track.starred,epoch=qhLibraryEpoch,token={};qhTrackMutations.set(id,token);
  const current=()=>epoch===qhLibraryEpoch&&AuthSession.state==='authenticated'&&qhTrackMutations.get(id)===token;
  try{await MichiAPI.starTrack(id,next);if(!current())return;const confirmed=await MichiAPI.track(id);if(!current())return;if(confirmed?.id!==id||confirmed.starred!==next)throw Error('Unconfirmed favorite');qhMergeTrack(confirmed);showToast(t('toast.saved'),false,'toast.saved');}
  catch(_){if(current())showToast(t('common.error'),true,'common.error');}finally{if(qhTrackMutations.get(id)===token)qhTrackMutations.delete(id);}
}
// ── Search ──────────────────────────────────────────────────────
function isAdvancedQuery(q){return /(artist|album|genre|format|year|rating):/.test(q);}
async function qhOpenLibraryView(kind,meta,request,retryRequest){
  if(!canPerformProtectedAction())return;
  if(currentSection!=='library')showSection('library');
  if(kind!=='album')qhActiveAlbumMeta=null;
  const epoch=qhLibraryEpoch,read=++qhViewRead;
  const current=()=>epoch===qhLibraryEpoch&&read===qhViewRead&&AuthSession.state==='authenticated';
  qhLibraryView={kind,...meta,state:'loading'};qhViewOffset=0;State.tracks=[];qhRenderLibrary(false);
  try{
    let raw;
    try{raw=await request();}
    catch(err){
      // SD03/SD05: On 409 STALE_CURSOR (e.g. search_v1 -> search_v2 upgrade), preserve query & focus
      // and perform strictly ONE bounded page-1 retry; never mask 400/403 security errors.
      if(retryRequest&&current()&&(err?.status===409||err?.code==='STALE_CURSOR')){
        raw=await retryRequest();
      }else{throw err;}
    }
    if(!current())return;
    if(!qhTracksValid(raw)||(kind==='playlist'&&raw.playlist?.id!==meta.id))throw Error('Unconfirmed results');
    State.tracks=raw.tracks;qhLibraryView={kind,...meta,state:'ready'};qhRenderLibrary(false);
  }
  catch(_){if(current()){qhLibraryView={kind,...meta,state:'error'};qhRenderLibrary(false);}}
}
async function handleSearch(explicit){
  if(!canPerformProtectedAction())return;
  const q=typeof explicit==='string'?explicit:$('#search-input')?.value.trim();
  if(!q)return qhReturnCatalog();
  const input=$('#search-input');if(input)input.value=q;
  const exec=()=>isAdvancedQuery(q)?MichiAPI.searchAdvanced(q):MichiAPI.search(q);
  return qhOpenLibraryView('search',{query:q},exec,exec);
}

document.addEventListener('keydown', (e) => {
  if (e.key === 'Enter' && e.target.id === 'search-input') handleSearch();
});
document.addEventListener('input',e=>{if(e.target.id==='search-input'&&qhLibraryView.kind==='search'&&qhLibraryView.state==='loading'&&e.target.value.trim()!==qhLibraryView.query)qhReturnCatalog(false);});

// ── Scan ────────────────────────────────────────────────────────
let qhScanEpoch=0, qhScanBusy=false, qhScanResult=null;
function qhClassifyScan(r) {
  return r?.status==='ok' && Number.isSafeInteger(r.scanned) && r.scanned>=0 && Number.isSafeInteger(r.saved) && r.saved>=0
    ? {state:'reported',scanned:r.scanned,saved:r.saved} : {state:'unknown'};
}
function qhRenderScan() {
  const allowed=AuthSession.state==='authenticated';
  $$('.qh-scan-action').forEach(button=>{button.disabled=qhScanBusy||!allowed;});
  const scanPathsText=(typeof $==='function'?$('#scan-paths'):$$('#scan-paths')[0])?.textContent?.trim()||'';
  $$('.qh-scan-result').forEach(el=>{
    const result=allowed?qhScanResult:null;
    let text=result?t('qh.scan.'+result.state,{scanned:result.scanned,saved:result.saved}):'';
    if(result?.state==='reported'&&result.scanned===0&&result.saved===0&&scanPathsText&&scanPathsText!=='--'&&scanPathsText!=='—'){
      text+=' · '+t('qh.ui.music_paths')+': '+scanPathsText+' · '+t('settings.supported_formats')+': FLAC, WAV, MP3, AAC, OGG, OPUS, M4A';
    }
    el.textContent=text;
    el.dataset.state=result?.state||'idle';
  });
}
function qhResetScan(){++qhScanEpoch;qhScanBusy=false;qhScanResult=null;qhRenderScan();}
async function handleScan() {
  if (!canPerformProtectedAction()||qhScanBusy)return;
  const epoch=++qhScanEpoch;qhScanBusy=true;qhScanResult={state:'running'};qhRenderScan();
  const current=()=>epoch===qhScanEpoch&&AuthSession.state==='authenticated';
  try {
    const r=await MichiAPI.scan();if(!current())return;
    qhScanResult=qhClassifyScan(r);qhRenderScan();
    if(qhScanResult.state==='reported')await qhRefreshCatalog();
  }catch(_){if(current()){qhScanResult={state:'error'};qhRenderScan();}}
  finally{if(current()){qhScanBusy=false;qhRenderScan();}}
}

// Session reset boundary; called synchronously after generation invalidation where applicable.
function qhResetLibrarySession(){
  ++qhLibraryEpoch; ++qhLibraryRead; ++qhDashboardRead; ++qhViewRead; ++qhAlbumsRead; qhResetPlaylistSession();
  qhLibraryMode='songs'; qhAlbumsList=[]; qhAlbumsState='idle'; qhActiveAlbumMeta=null;
  const hdr=$('#qh-album-detail-header');if(hdr){hdr.hidden=true;hdr.replaceChildren();}
  const grid=$('#qh-albums-grid'),table=$('#library-table');if(grid){grid.hidden=true;grid.replaceChildren();}if(table)table.hidden=false;
  qhLibraryView={kind:"catalog",state:"idle"}; qhCatalogState="idle";qhResetCatalogPagination(); qhTrackMutations.clear(); closeTrackDetailModal();
}

// Session reset boundary; called synchronously after generation invalidation where applicable.
function qhResetLibraryPresentation(){
  for(const id of ["#playlists-list","#smart-playlists-list","#qh-library-context","#playlist-count"]){const el=$(id);if(el)qhLocaleValue(el,'');}
  const search=$("#search-input");if(search)search.value="";
}

// Session reset boundary; called synchronously after generation invalidation where applicable.
function qhResetCatalogData(){
  State.dashboard = null; qhDashboardState="idle";qhDashboardPending=false;
  State.tracks = [];
  State.allTracks = [];
}

function qhLeaveLibraryView(){++qhViewRead;if(qhLibraryView.state==='loading'&&qhLibraryView.kind!=='catalog'){qhLibraryView={kind:'catalog',state:qhCatalogState};State.tracks=qhCatalogRows();qhViewOffset=0;qhRenderLibrary(false);}}
