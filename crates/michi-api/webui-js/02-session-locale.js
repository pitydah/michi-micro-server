
// ── Connection Status State Machine ──────────────────────────────
const ConnectionStatus = {
  state: 'checking', // checking | online | degraded | offline | unknown

  update(statusData) {
    const status=statusData?.status,database=statusData?.database;
    if(status==='ok'&&database==='connected')this.state='online';
    else if(['degraded','error','unhealthy'].includes(status)||(status==='ok'&&['disconnected','error'].includes(database)))this.state='degraded';
    else this.state='unknown';
    this.render();
  },

  setOffline() {
    this.state = 'offline';
    this.render();
  },

  render() {
    const dot = $('#server-status-dot');
    const lbl = $('#server-status-label');
    const pill = $('#status-pill');
    const pillText = $('#status-pill-text');

    const labels = {
      checking: 'qh.legacy.checking',
      unknown: 'qh.maint.health_unknown',
      online: 'qh.legacy.online',
      degraded: 'qh.maint.health_degraded',
      offline: 'qh.legacy.offline',
    };

    const cssClass = {
      checking: 'checking',
      unknown: 'checking',
      online: 'online',
      degraded: 'degraded',
      offline: 'offline',
    }[this.state] || 'offline';

    const text = t(labels[this.state] || 'qh.legacy.offline');

    if (dot) dot.className = 'server-status-dot ' + cssClass;
    if (lbl) lbl.textContent = text;
    if (pill) pill.className = 'status-pill ' + cssClass;
    if (pillText) pillText.textContent = text;
  }
};

// ── Auth Session State Machine ──────────────────────────────────
const AuthSession = {
  state: 'checking', // 'checking' | 'anonymous' | 'authenticated' | 'disabled'
  user: null,
  registrationAllowed: false,
  generation: 0,
  checkRead: 0,

  async check() {
    const generation=this.generation, read=++this.checkRead;
    const current=()=>generation===this.generation&&read===this.checkRead;
    try {
      const resp = await MichiAPI.authCheck();
      if(!current())return this.state;
      const next=resp.enabled===false?'disabled':resp.authenticated===true?'authenticated':'anonymous';
      const user=next==='authenticated'?{id:resp.id,username:resp.username||'User',is_admin:!!resp.is_admin}:null;
      this.transition(next,user,!!resp.registration_allowed);
    } catch (e) {
      if(!current())return this.state;
      this.transition('anonymous',null,false);
    }
    this.render();
    return this.state;
  },

  transition(next,user,registrationAllowed) {
    const changed=this.state!==next||this.user?.id!==user?.id||this.user?.username!==user?.username||this.user?.is_admin!==user?.is_admin;
    if(changed){
      const wasProtected=this.state==='authenticated';
      this.state='anonymous';this.user=null;
      if(wasProtected)teardownProtected();
      else{++this.generation;++this.checkRead;MichiAPI.abortInflight();qhCancelLocaleRead();}
    }
    this.state=next;this.user=user;this.registrationAllowed=registrationAllowed;
  },

  invalidateRequests() {
    ++this.generation; ++this.checkRead;MichiAPI.abortInflight();
  },

  setUnauthenticated() {
    this.invalidateRequests();qhCancelLocaleRead();
    this.state = 'anonymous';
    this.user = null;
    this.render();
  },

  render() {
    const btn = $('#auth-user-btn');
    const label = $('#auth-btn-label');
    const formContainer = $('#auth-form-container');
    const sessionContainer = $('#auth-session-container');
    const currentUserEl = $('#auth-current-username');
    const regTab = $('#auth-tab-register');

    if (regTab) {
      regTab.style.display = this.registrationAllowed ? 'inline-block' : 'none';
    }

    if (this.state === 'authenticated') {
      if (label) label.textContent = this.user?.username || t('qh.ui.account');
      if (formContainer) formContainer.style.display = 'none';
      if (sessionContainer) sessionContainer.style.display = 'block';
      if (currentUserEl) currentUserEl.textContent = this.user?.username || t('qh.ui.account');
    } else if (this.state === 'disabled') {
      if (label) label.textContent = t('auth.disabled_title');
      if (formContainer) formContainer.style.display = 'none';
      if (sessionContainer) sessionContainer.style.display = 'block';
      if (currentUserEl) currentUserEl.textContent = t('auth.disabled_explanation');
    } else if (this.state === 'checking') {
      if (label) label.textContent = t('common.loading');
      if (formContainer) formContainer.style.display = 'block';
      if (sessionContainer) sessionContainer.style.display = 'none';
      if (currentUserEl) currentUserEl.textContent = '';
    } else {
      if (label) label.textContent = t('qh.ui.sign_in');
      if (formContainer) formContainer.style.display = 'block';
      if (sessionContainer) sessionContainer.style.display = 'none';
      if (currentUserEl) currentUserEl.textContent = '';
    }
    const prefix=$('#auth-signed-in-prefix'),logout=$('#auth-logout-btn');
    if(prefix)prefix.hidden=this.state!=='authenticated';
    if(logout){logout.hidden=this.state!=='authenticated';logout.style.display=logout.hidden?'none':'';}
    if(!this.registrationAllowed&&_authMode==='register')switchAuthTab('login');
    qhAuthControls();qhUploadControls();
    if (btn && label) btn.setAttribute('aria-label', label.textContent);
    qhRenderShell(); qhRenderScan(); qhFindRender();
    for(const id of ['#btn-home-qr-generate','#btn-home-qr-regenerate','#btn-home-pending-refresh','#btn-michilink-roster-refresh','#btn-pin-sessions-refresh']){const el=$(id);if(el)el.disabled=!qhHomeAdmin()||((id==='#btn-home-qr-generate'||id==='#btn-home-qr-regenerate')&&!!_homeQrBusy);}
    const qrButton=$('#qh-qr-generate');if(qrButton)qrButton.disabled=this.state!=='authenticated'||['GENERATING','WAITING_FOR_SCAN'].includes(_qrState);
  }
};

// ── i18n ────────────────────────────────────────────────────────
var _i18n = {};
var _currentLang = localStorage.getItem('michi_lang') || navigator.language.split('-')[0] || 'en';

function t(key, vars) {
  const val=Object.hasOwn(_i18n,key)?_i18n[key]:null;
  if(typeof val!=='string')return key;
  return vars?val.replace(/\{(\w+)\}/g,(token,k)=>Object.hasOwn(vars,k)?String(vars[k]):token):val;
}

const QH_LOCALES = new Set(['en','es','pt','de','fr','it','ru','zh','ja']);
// Locale reads are independent of authenticated JSON requests, but still have
// a single owner and bounded lifetime. Cancellation settles the caller even
// when a transport adapter ignores AbortSignal.
const qhLocaleReads=(()=>{
  let active=null;
  function cancel(){if(active)active.cancel();}
  function begin(){
    cancel();const controller=new AbortController();let settle,released=false;
    const cancelled=new Promise(resolve=>{settle=resolve;});
    const token={signal:controller.signal,current:()=>active===token&&!controller.signal.aborted,
      race:async job=>{const result=await Promise.race([job,cancelled]);if(!token.current())throw Error('Obsolete locale read');return result;},
      release:()=>{if(released)return;released=true;clearTimeout(timer);if(active===token)active=null;},
      cancel:()=>{token.release();controller.abort();settle();}};
    const timer=setTimeout(()=>{if(active===token)token.cancel();},12000);
    active=token;return Object.freeze(token);
  }
  return Object.freeze({begin,cancel,pending:()=>active!==null});
})();
function qhCancelLocaleRead(){qhLocaleReads.cancel();}
// Generated from the canonical English catalog schema; inventory gate verifies all locales.
const QH_LOCALE_SCHEMA_SHA256='303d731f32beaadfeaf5cade052a99756ca7f2f550bd294ba6c1249b810b3ce2';
function qhValidLocaleCatalog(data){
  if(!data||typeof data!=='object'||Array.isArray(data)||Object.values(data).some(v=>typeof v!=='string'||!v.trim()))return false;
  const schema=Object.keys(data).sort().map(k=>[k,(data[k].match(/\{\w+\}/g)||[]).sort()]);
  return computeBytesSha256(new TextEncoder().encode(JSON.stringify(schema)))===QH_LOCALE_SCHEMA_SHA256;
}
// Commit locale and translations together; a late request must not change the page.
async function loadI18n(lang, allowed = () => true) {
  const selected = QH_LOCALES.has(lang || _currentLang) ? (lang || _currentLang) : 'en';
  const lease=qhLocaleReads.begin();
  const current = () => lease.current() && allowed();
  const load = async locale => {
    const resp = await fetch('/static/i18n/' + locale,{signal:lease.signal});
    if(!current())throw Error('Obsolete locale read');
    if (!resp.ok) throw Error('Locale unavailable');
    const data = await resp.json();
    if(!current())throw Error('Obsolete locale read');
    if (!qhValidLocaleCatalog(data)) throw Error('Invalid locale');
    return data;
  };
  let locale = selected, data;
  try {
    try { data = await lease.race(load(locale)); }
    catch (_) {
      if (!current() || Object.keys(_i18n).length || locale === 'en') return false;
      try { locale = 'en'; data = await lease.race(load(locale)); } catch (_) { return false; }
    }
    if (!current()) return false;
    _i18n = data; _currentLang = locale;
    localStorage.setItem('michi_lang', locale); document.documentElement.lang = locale;
    applyI18n();
    return locale === selected;
  } finally {lease.release();}
}

// Localized dynamic content with explicit provenance; no lookup by display text.
const qhLocaleBindings=new WeakMap();
function qhLocaleBind(el,property,render){
  if(!el)return;
  let props=qhLocaleBindings.get(el);if(!props){props=new Map();qhLocaleBindings.set(el,props);}
  const last=String(render());props.set(property,{render,last});if(el.dataset)el.dataset.qhLocale='true';qhLocaleWrite(el,property,last);
}
function qhLocaleOwns(el,property){
  const binding=qhLocaleBindings.get(el)?.get(property);
  return !!binding&&(property==='textContent'?el.textContent:el.getAttribute(property))===binding.last;
}
function qhLocaleWrite(el,property,value){if(property==='textContent')el.textContent=value;else el.setAttribute(property,value);}
function qhLocaleText(el,key,vars){qhLocaleBind(el,'textContent',()=>t(key,vars));}
function qhLocaleLabel(el,key,suffix=''){for(const attr of ['aria-label','title'])qhLocaleBind(el,attr,()=>t(key)+suffix);}
function qhLocaleRefresh(){
  for(const el of $$('[data-qh-locale]')){const props=qhLocaleBindings.get(el);if(!props)continue;
    for(const [property,binding] of props){const current=property==='textContent'?el.textContent:el.getAttribute(property);
      // A reset, replacement, or newly rendered literal supersedes a previous localized value.
      if(current!==binding.last||(property==='textContent'&&el.children?.length)){props.delete(property);continue;}
      const next=String(binding.render());if(next!==current)qhLocaleWrite(el,property,next);binding.last=next;
    }
    if(!props.size)delete el.dataset.qhLocale;
  }
}
function qhLocaleValue(el,value){if(typeof value==='function')qhLocaleBind(el,'textContent',value);else if(el){qhLocaleBindings.get(el)?.delete('textContent');el.textContent=value==null?'—':String(value);}return el;}
function qhLocaleNode(tag,cls,key,vars){const el=document.createElement(tag);if(cls)el.className=cls;qhLocaleText(el,key,vars);return el;}
function qhLocaleKey(key,vars){return ()=>t(key,vars);}
function qhResultMarkup(el,icon,color,key,vars,details){
  if(!el)return;
  // Only internal keys and fixed semantic icon/color values reach markup. User data remains escaped text.
  el.innerHTML='<div class="qh-result-tone qh-result-tone--'+(['green','amber','error'].includes(color)?color:'neutral')+'">'+fluentIcon(icon)+' <span data-qh-result-message>'+esc(t(key,vars))+'</span>'+(details?'<p data-qh-result-counts>'+esc(t('qh.legacy.playlist_counts',details.counts))+'</p><ul>'+details.ids.map(id=>'<li>'+esc(id)+': <span data-i18n="qh.service.unknown">'+esc(t('qh.service.unknown'))+'</span></li>').join('')+'</ul>':'')+'</div>';
  qhLocaleText(el.querySelector?.('[data-qh-result-message]'),key,vars);
  if(details)qhLocaleText(el.querySelector?.('[data-qh-result-counts]'),'qh.legacy.playlist_counts',details.counts);
}
function qhEnumKey(value,map){return Object.hasOwn(map,value)?map[value]:'qh.service.unknown';}

function applyI18n() {
  document.querySelectorAll('[data-i18n]').forEach(function (el) {
    if(el.id==='modal-confirm-btn'&&!$('#modal-overlay')?.classList.contains('hidden'))return;
    var key = el.getAttribute('data-i18n');
    var text = t(key);
    if (el.tagName === 'INPUT' || el.tagName === 'TEXTAREA') {
      if(!qhLocaleOwns(el,'placeholder'))el.placeholder = text;
    } else {
      if(!qhLocaleOwns(el,'textContent'))el.textContent = text;
    }
  });
  document.querySelectorAll('[data-i18n-label]').forEach(el=>{if(!qhLocaleOwns(el,'aria-label'))el.setAttribute('aria-label',t(el.dataset.i18nLabel));});
  document.querySelectorAll('[data-i18n-title]').forEach(el=>{if(!qhLocaleOwns(el,'title'))el.setAttribute('title',t(el.dataset.i18nTitle));});
  var searchInput = $('#search-input');
  if (searchInput) searchInput.placeholder = t('search_placeholder');
  $$('.nav-item').forEach(btn => { const label=btn.querySelector('[data-i18n]'); if(label) {btn.setAttribute('aria-label',label.textContent);btn.title=label.textContent;} });
  const sectionLabel=$('.nav-item.active [data-i18n]'),sectionTitle=$('#current-section-title');if(sectionLabel&&sectionTitle)sectionTitle.textContent=sectionLabel.textContent;
  if (!State.currentTrack) for (const id of ['#np-title','#minibar-title']) { const el=$(id); if(el) el.textContent=t(ServerPlayback.outputTarget==='server'&&ServerPlayback.state==='unknown'?'qh.service.unknown':'qh.player.empty'); }
  AuthSession.render?.(); if(typeof switchAuthTab==="function")switchAuthTab(_authMode);
  if(typeof qhRelabelQueue==='function')qhRelabelQueue();
  renderIntegrityResult();
  qhRenderSettings();
  qhFindInit(); qhFindDecorate(); qhRenderScan();
  qhRenderLibrary(); renderDashboard();
  if(typeof qhRelabelPublicStatus==='function')qhRelabelPublicStatus();
  if(typeof qhRenderServices==='function')qhRenderServices();
  if(typeof qhRenderWebhook==='function')qhRenderWebhook();
  if(_qrState==='WAITING_FOR_SCAN')updateQRCountdown();else qhLinkMessage($('#qr-countdown'),'qh.link.qr.'+_qrState.toLowerCase());
  if(typeof qhRenderSmartRule==='function')qhRenderSmartRule();
  qhLocaleRefresh();
}

async function setLanguage(lang) {
  if (!QH_LOCALES.has(lang)) { qhRenderSettings(); return false; }
  if (AuthSession.state === 'authenticated') return saveSetting('language',lang);
  const generation=AuthSession.generation;
  const current=()=>generation===AuthSession.generation&&AuthSession.state!=='authenticated';
  const applied = await loadI18n(lang,current);
  if(!current())return false;
  if (applied) localStorage.setItem('michi_lang_manual','true');
  qhRenderSettings(); return applied;
}

// Verified local Fluent UI icon subset (MIT). Names are allowlisted to avoid path injection.
const MICHI_FLUENT_ICONS = new Set(["overview", "general", "library", "streaming", "devices", "integrations", "maintenance", "advanced", "empty", "warning", "lock", "star", "history", "phone", "desktop", "server", "play", "stop", "shuffle", "repeat", "list", "mic", "question", "moon", "community", "check", "open", "cast", "add", "album", "arrow-down", "back", "clock", "delete", "dismiss", "error", "flow", "folder", "info", "link", "menu", "pause", "person", "pulse", "refresh", "scan", "search", "star-filled", "sun"]);
function fluentIcon(name) {
  if (!MICHI_FLUENT_ICONS.has(name)) name = 'question';
  return '<span class="ui-icon fluent-' + name + '" aria-hidden="true"></span>';
}
