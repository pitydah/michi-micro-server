
// ── State ───────────────────────────────────────────────────────
const State = {
  status: null,
  serverInfo: null,
  stats: null,
  dashboard: null,
  tracks: [],
  allTracks: [],
  currentTrack: null,
  queue: [],
  audio: null,
  eventWs: null,
};
window.State = State;

// ── Helpers ─────────────────────────────────────────────────────
function $(sel, ctx) { return (ctx || document).querySelector(sel); }
function $$(sel, ctx) { return (ctx || document).querySelectorAll(sel); }

function esc(s) {
  if (s === null || s === undefined) return '';
  const d = document.createElement('div');
  d.textContent = String(s);
  return d.innerHTML;
}

function fmtDur(ms) {
  if (!ms && ms !== 0) return '--:--';
  const t = Math.floor(ms / 1000);
  const m = Math.floor(t / 60);
  const sec = t % 60;
  return m + ':' + String(sec).padStart(2, '0');
}

function fmtBytes(bytes) {
  if (bytes === null || bytes === undefined) return '--';
  if (bytes === 0) return '0 B';
  const k = 1024;
  const sizes = ['B', 'KB', 'MB', 'GB', 'TB'];
  const i = Math.floor(Math.log(bytes) / Math.log(k));
  return parseFloat((bytes / Math.pow(k, i)).toFixed(1)) + ' ' + sizes[i];
}

function fmtDate(iso) {
  if (!iso) return '';
  const d = new Date(iso);if(!Number.isFinite(d.getTime()))return '—';
  return d.toLocaleDateString(QH_LOCALES.has(_currentLang)?_currentLang:'en') + ' ' + d.toLocaleTimeString(QH_LOCALES.has(_currentLang)?_currentLang:'en');
}

function renderLoading(container, lines) {
  if (!container) return;
  container.innerHTML = Array.from({ length: lines || 3 }, () =>
    '<div class="skeleton qh-skeleton-line">&nbsp;</div>'
  ).join('');
}

function renderEmpty(container, icon, title, msg, localeKey, messageKey) {
  if (!container) return;
  container.innerHTML =
    '<div class="empty-state mascot">' +
    '<div class="icon">' + (icon || fluentIcon('empty')) + '</div>' +
    '<p><strong>' + esc(title || t('common.empty')) + '</strong></p>' +
    '<p class="qh-empty-description">' + esc(msg || '') + '</p>' +
    '</div>';
  const heading=container.querySelector('strong'),description=container.querySelector('.empty-state p:last-child');
  if(heading&&(localeKey||!title))heading.dataset.i18n=localeKey||'common.empty';
  if(description&&messageKey)description.dataset.i18n=messageKey;
}

function renderError(container, message, retryFn) {
  if(!container)return;
  renderEmpty(container,fluentIcon('warning'),message||t('common.error'),'',message?null:'common.error');
  if(typeof retryFn==='function'){const button=document.createElement('button');button.type='button';button.className='btn btn-sm btn-ghost';button.dataset.i18n='common.retry';button.textContent=t('common.retry');button.addEventListener('click',retryFn);container.append(button);}
}

function qhRenderLocalizedBadge(el,value,yes,no,unknown){
  if(!el)return;const span=document.createElement('span');span.className='badge '+(value===true?'stable':'disabled');qhLocaleText(span,value===true?yes:value===false?no:unknown);el.replaceChildren(span);
}
function renderTruthfulBadge(val, trueLabel, falseLabel, unknownLabel) {
  if (val === true) {
    return '<span class="badge stable">' + esc(trueLabel || t('qh.ui.enabled')) + '</span>';
  }
  if (val === false) {
    return '<span class="badge disabled">' + esc(falseLabel || t('qh.ui.disabled')) + '</span>';
  }
  return '<span class="badge disabled">' + esc(unknownLabel || t('qh.legacy.unavailable')) + '</span>';
}
window.renderTruthfulBadge = renderTruthfulBadge;

function renderTruthfulNumber(val, suffix, fallback) {
  if (Number.isFinite(val)) {
    return val + (suffix ? ' ' + suffix : '');
  }
  return fallback || t('qh.legacy.unavailable');
}
window.renderTruthfulNumber = renderTruthfulNumber;

function renderTruthfulText(val, fallback) {
  if (val !== null && val !== undefined && String(val).trim() !== '') {
    return esc(String(val));
  }
  return esc(fallback || '--');
}
window.renderTruthfulText = renderTruthfulText;

function setTruthfulBooleanSelect(el, val) {
  if (!el) return;
  var unavailOpt = el.querySelector('option[value=""]');
  if (!unavailOpt) {
    unavailOpt = document.createElement('option');
    unavailOpt.value = '';
    unavailOpt.dataset.i18n='qh.legacy.unavailable';unavailOpt.textContent=t('qh.legacy.unavailable');
    el.insertBefore(unavailOpt, el.firstChild);
  }
  if (typeof val === 'boolean') {
    el.value = val ? 'true' : 'false';
    el.dataset.truthState = 'known';
    el.disabled = false;
    el.style.opacity = '1.0';
    el.style.cursor = 'default';
    el.title = '';
  } else {
    el.value = '';
    unavailOpt.dataset.i18n='qh.legacy.unavailable';unavailOpt.textContent=t('qh.legacy.unavailable');
    el.dataset.truthState = 'unknown';
    el.disabled = true;
    el.style.opacity = '0.65';
    el.style.cursor = 'not-allowed';
    qhLocaleBind(el,'title',()=>t('qh.legacy.unavailable'));
  }
}
window.setTruthfulBooleanSelect = setTruthfulBooleanSelect;

function setTruthfulSelect(el, val) {
  if (!el) return;
  var unavailOpt = el.querySelector('option[value=""]');
  if (!unavailOpt) {
    unavailOpt = document.createElement('option');
    unavailOpt.value = '';
    unavailOpt.dataset.i18n='qh.legacy.unavailable';unavailOpt.textContent=t('qh.legacy.unavailable');
    el.insertBefore(unavailOpt, el.firstChild);
  }
  if (val !== null && val !== undefined && val !== '') {
    el.value = String(val);
    el.dataset.truthState = 'known';
    el.disabled = false;
    el.style.opacity = '1.0';
    el.style.cursor = 'default';
    el.title = '';
  } else {
    el.value = '';
    unavailOpt.dataset.i18n='qh.legacy.unavailable';unavailOpt.textContent=t('qh.legacy.unavailable');
    el.dataset.truthState = 'unknown';
    el.disabled = true;
    el.style.opacity = '0.65';
    el.style.cursor = 'not-allowed';
    qhLocaleBind(el,'title',()=>t('qh.legacy.unavailable'));
  }
}
window.setTruthfulSelect = setTruthfulSelect;

const qhTruthfulPlaceholders=new WeakMap();
function qhUnavailablePlaceholder(el){
  if(!qhTruthfulPlaceholders.has(el))qhTruthfulPlaceholders.set(el,el.getAttribute('placeholder'));
  qhLocaleTextAttribute(el,'placeholder','qh.legacy.unavailable');
}
function qhLocaleTextAttribute(el,attr,key){qhLocaleBind(el,attr,()=>t(key));}
function qhRestoreTruthfulPlaceholder(el){
  if(!qhTruthfulPlaceholders.has(el))return;
  const previous=qhTruthfulPlaceholders.get(el);qhTruthfulPlaceholders.delete(el);
  qhLocaleBindings.get(el)?.delete('placeholder');
  if(el.dataset.i18n)el.placeholder=t(el.dataset.i18n);
  else if(previous===null)el.removeAttribute('placeholder');else el.setAttribute('placeholder',previous);
}
function setTruthfulNumberInput(el, val) {
  if (!el) return;
  if (Number.isFinite(val)) {
    el.value = val;
    qhRestoreTruthfulPlaceholder(el);
    el.dataset.truthState = 'known';
    el.disabled = false;
    el.style.opacity = '1.0';
    el.style.cursor = 'default';
    el.title = '';
  } else {
    el.value = '';
    qhUnavailablePlaceholder(el);
    el.dataset.truthState = 'unknown';
    el.disabled = true;
    el.style.opacity = '0.65';
    el.style.cursor = 'not-allowed';
    qhLocaleBind(el,'title',()=>t('qh.legacy.unavailable'));
  }
}
window.setTruthfulNumberInput = setTruthfulNumberInput;

function setTruthfulTextInput(el, val) {
  if (!el) return;
  if (val !== null && val !== undefined && String(val).trim() !== '') {
    el.value = String(val);
    qhRestoreTruthfulPlaceholder(el);
    el.dataset.truthState = 'known';
    el.disabled = false;
    el.style.opacity = '1.0';
    el.style.cursor = 'default';
    el.title = '';
  } else {
    el.value = '';
    qhUnavailablePlaceholder(el);
    el.dataset.truthState = 'unknown';
    el.disabled = true;
    el.style.opacity = '0.65';
    el.style.cursor = 'not-allowed';
    qhLocaleBind(el,'title',()=>t('qh.legacy.unavailable'));
  }
}
window.setTruthfulTextInput = setTruthfulTextInput;

let qhToastTimer=null,qhToastHideTimer=null;
function showToast(msg, isErr, key, vars) {
  const el=$('#toast');if(!el)return;
  clearTimeout(qhToastTimer);clearTimeout(qhToastHideTimer);
  el.className='toast '+(isErr?'toast-error':'toast-success');
  el.setAttribute('role',isErr?'alert':'status');el.setAttribute('aria-live',isErr?'assertive':'polite');el.setAttribute('aria-atomic','true');
  el.style.display='block';
  if(key){qhLocaleBind(el,'textContent',()=>Array.isArray(key)?key.map(k=>t(k)).join(': '):t(key,vars));}
  else{if(typeof qhLocaleBindings!=='undefined')qhLocaleBindings.get(el)?.delete('textContent');el.textContent=String(msg??'');}
  qhToastTimer=setTimeout(()=>{el.classList.add('toast-hiding');qhToastHideTimer=setTimeout(()=>{el.style.display='none';el.classList.remove('toast-hiding');if(typeof qhLocaleBindings!=='undefined')qhLocaleBindings.get(el)?.delete('textContent');el.textContent='';},200);},isErr?6000:3000);
}

// ── Modals ───────────────────────────────────────────────────────
var _modalCallback = null;
var _modalPreviousFocus = null;

function showModal(title, message, confirmText, callback) {
  var overlay = $('#modal-overlay');
  var titleEl = $('#modal-title');
  var msgEl = $('#modal-message');
  var btn = $('#modal-confirm-btn');
  if (!overlay) return;
  qhLocaleValue(titleEl,title);
  qhLocaleValue(msgEl,message);
  qhLocaleValue(btn,confirmText || (()=>t('common.confirm')));
  _modalCallback = callback;
  _modalPreviousFocus = document.activeElement;
  btn.onclick = function () {
    var fn = _modalCallback;
    closeModal();
    if (typeof fn === 'function') fn();
  };
  overlay.classList.remove('hidden');
  requestAnimationFrame(function () { if(!overlay.classList.contains('hidden')) (overlay.querySelector('[data-i18n="common.cancel"]')||btn).focus(); });
}

function closeModal() {
  var overlay = $('#modal-overlay');
  if (overlay) overlay.classList.add('hidden');
  _modalCallback = null;
  for(const id of ['#modal-title','#modal-message','#modal-confirm-btn']){const el=$(id);if(el)qhLocaleBindings.get(el)?.delete('textContent');}
  if (_modalPreviousFocus && typeof _modalPreviousFocus.focus === 'function') {
    _modalPreviousFocus.focus();
  }
  _modalPreviousFocus = null;
}

// QH modal coordinator: one active custom overlay, nested confirmation before its parent.
let qhModalStack=[], qhModalReturn=new WeakMap(), qhModalOwnedInert=new Set(), qhModalLastFocus=null, qhModalSyncing=false;
function qhModalVisible(el){return !!el?.isConnected&&!el.hidden&&!el.classList.contains('hidden')&&(el.tagName==='DIALOG'?el.open:el.getClientRects().length>0);}
function qhModalTabStops(root){
  return Array.from(root.querySelectorAll('button, a[href], input:not([type="hidden"]), select, textarea, summary, [tabindex], [contenteditable="true"]')).filter(el=>!el.matches(':disabled')&&el.tabIndex>=0&&!el.closest('[hidden], [inert]')&&el.getClientRects().length&&getComputedStyle(el).visibility==='visible');
}
function qhModalFocus(root, preferred){
  if(preferred?.isConnected&&root.contains(preferred)&&qhModalTabStops(root).includes(preferred)){preferred.focus();return;}
  const first=qhModalTabStops(root)[0];if(first)first.focus();else{const target=root.querySelector('[role="dialog"]')||root;target.setAttribute('tabindex','-1');target.focus();}
}
function qhModalSync(){
  if(qhModalSyncing||!document.body)return qhModalStack.at(-1)||null;
  qhModalSyncing=true;
  try{
    const before=qhModalStack.at(-1), visible=Array.from(document.querySelectorAll('.modal-overlay, dialog[open]')).filter(qhModalVisible);
    // The mobile navigation overlay shares the modal isolation owner; nested
    // dialogs take precedence and closing them resumes navigation, not the page.
    const drawer=$('#sidebar'), backdrop=$('#nav-backdrop');
    const drawerOpen=document.body.classList.contains('nav-open')&&drawer?.getClientRects().length&&getComputedStyle(drawer).visibility==='visible';
    if(drawerOpen)visible.unshift(drawer);
    const previous=before?qhModalReturn.get(before):null;
    // Static overlays are long-lived keys; their return targets must not keep
    // removed rows (and associated listener closures) alive after closing.
    for(const el of qhModalStack)if(!visible.includes(el))qhModalReturn.delete(el);
    qhModalStack=qhModalStack.filter(el=>visible.includes(el));
    if(!qhModalLastFocus?.isConnected)qhModalLastFocus=document.activeElement;
    for(const el of qhModalStack)if(!qhModalReturn.get(el)?.isConnected)qhModalReturn.delete(el);
    for(const el of visible)if(!qhModalStack.includes(el)){qhModalReturn.set(el,qhModalLastFocus);qhModalStack.push(el);}
    const native=visible.filter(el=>el.tagName==='DIALOG').at(-1);const top=native||qhModalStack.filter(el=>el!==drawer).at(-1)||(drawerOpen?drawer:null);
    const allowed=el=>el===top||el.contains(top)||(top===drawer&&el===backdrop);
    for(const el of qhModalOwnedInert)if(!top||allowed(el)||!el.isConnected){el.inert=false;qhModalOwnedInert.delete(el);}
    for(const el of visible){if(el===top)el.dataset.qhModalTop='true';else delete el.dataset.qhModalTop;}
    if(before&&before!==top)delete before.dataset.qhModalTop;
    if(top)for(const el of document.body.children){if(allowed(el)||el.inert||['SCRIPT','STYLE','LINK'].includes(el.tagName))continue;el.inert=true;qhModalOwnedInert.add(el);}
    if(top&&top.tagName!=='DIALOG'&&!top.contains(document.activeElement))qhModalFocus(top,before&&!qhModalVisible(before)?previous:top.id==='auth-overlay'?top.querySelector('#auth-username'):null);
    if(!top&&before){
      // A refreshed list may have removed or disabled the invoking control.
      // Never retain its detached node or steal focus from a valid new target.
      const eligible=el=>!!el?.isConnected&&el!==document.body&&el!==document.documentElement&&!el.matches(':disabled')&&!el.closest('[hidden], [inert], .hidden')&&el.getClientRects().length>0&&getComputedStyle(el).visibility==='visible';
      if(eligible(previous))previous.focus();
      if(!eligible(document.activeElement)){const main=$('#main-content');if(eligible(main))main.focus({preventScroll:true});}
    }
    qhModalLastFocus=document.activeElement;
    return top;
  }finally{qhModalSyncing=false;}
}
function qhModalKey(e){
  const top=qhModalSync();if(!top)return;
  // Native dialog retains browser Tab and Escape behavior; suppress document shortcuts.
  if(top.tagName==='DIALOG'){e.stopImmediatePropagation();return;}
  if(e.key==='Escape'){
    e.preventDefault();e.stopImmediatePropagation();
    const close={ 'sidebar':()=>toggleNavigation(false), 'modal-overlay':()=>closeModal(), 'auth-overlay':()=>closeAuthModal(), 'track-detail-modal':()=>closeTrackDetailModal(), 'receiver-diagnostics-modal':()=>closeReceiverDiagnosticsModal(), 'output-selector-modal':()=>{if(!qhOutputBusy)closeOutputSelectorModal();} }[top.id];
    if(close)close();qhModalSync();return;
  }
  if(e.key==='Tab'){
    e.preventDefault();e.stopImmediatePropagation();const items=qhModalTabStops(top),idx=items.indexOf(document.activeElement);
    if(!items.length){qhModalFocus(top);return;}items[idx<0?(e.shiftKey?items.length-1:0):(idx+(e.shiftKey?-1:1)+items.length)%items.length].focus();return;
  }
  if((e.ctrlKey||e.metaKey)&&e.key.toLowerCase()==='k'){e.preventDefault();e.stopImmediatePropagation();}
  else if(e.key===' '){e.stopImmediatePropagation();} // Keep native input/activation default, never dispatch global playback.
}
let qhModalInitialized=false;
function qhModalInit(){
  if(qhModalInitialized)return;
  qhModalInitialized=true;
  qhModalLastFocus=document.activeElement;
  document.addEventListener('keydown',qhModalKey,true);
  document.addEventListener('focusin',e=>{if(qhModalSyncing)return;const top=qhModalSync();if(!top||top.contains(e.target))qhModalLastFocus=e.target;},true);
  new MutationObserver(records=>{if(!qhModalLastFocus?.isConnected||qhModalStack.some(el=>qhModalReturn.has(el)&&!qhModalReturn.get(el)?.isConnected)||records.some(r=>r.target===document.body||r.target.matches?.('.modal-overlay, dialog')))qhModalSync();}).observe(document.body,{subtree:true,childList:true,attributes:true,attributeFilter:['class','hidden','open']});
  qhModalSync();
}
document.addEventListener('DOMContentLoaded',qhModalInit);

document.addEventListener('keydown',e=>{
  const modal=$('#modal-overlay');if(e.key!=='Tab'||!modal||modal.classList.contains('hidden'))return;
  const items=Array.from(modal.querySelectorAll('button:not([disabled])')).filter(x=>x.getClientRects().length);
  if(!items.length)return;const first=items[0],last=items[items.length-1],active=document.activeElement;
  if(!items.includes(active)||(e.shiftKey&&active===first)||(!e.shiftKey&&active===last)){e.preventDefault();(e.shiftKey?last:first).focus();}
});
function canPerformProtectedAction() {
  if (AuthSession.state === 'authenticated') {
    return true;
  }
  if (AuthSession.state === 'disabled') {
    showToast(t('auth.disabled_notice'),true,'auth.disabled_notice');
    return false;
  }
  showToast(t('auth.signin_required'),true,'auth.signin_required');
  openAuthModal();
  return false;
}
window.canPerformProtectedAction = canPerformProtectedAction;

function withAuthenticatedAction(fn, actionName) {
  return async function(...args) {
    if (!canPerformProtectedAction()) {
      return;
    }
    return await fn.apply(this, args);
  };
}
window.withAuthenticatedAction = withAuthenticatedAction;

function openAuthModal() {
  var overlay = $('#auth-overlay');
  if (overlay) overlay.classList.remove('hidden');
  AuthSession.render();
  if(overlay) {const input=overlay.querySelector('#auth-username');if(input?.getClientRects().length)input.focus();else overlay.querySelector('#auth-session-container button')?.focus();}
}

function closeAuthModal(force=false) {
  if(qhAuthBusy&&!force)return;
  var overlay = $('#auth-overlay');
  if (overlay) overlay.classList.add('hidden');
  var errEl = $('#auth-error-msg');
  if (errEl) errEl.style.display = 'none';
  const password=$('#auth-password');if(password)password.value='';
}

var _authMode = 'login';
let qhAuthBusy=null;
function qhAuthControls(){
  for(const id of ['#auth-username','#auth-password','#auth-tab-login','#auth-tab-register','#auth-submit-btn','#auth-cancel-btn','#auth-close-btn','#auth-logout-btn']){const el=$(id);if(el)el.disabled=!!qhAuthBusy;}
}
function switchAuthTab(mode) {
  if(qhAuthBusy&&mode!==_authMode)return;
  if(mode==='register'&&AuthSession.registrationAllowed===false)mode='login';
  _authMode = mode;
  var logTab = $('#auth-tab-login');
  var regTab = $('#auth-tab-register');
  var submitBtn = $('#auth-submit-btn');
  if (logTab) {logTab.classList.toggle('active', mode === 'login');logTab.setAttribute('aria-pressed',String(mode==='login'));}
  if (regTab) {regTab.classList.toggle('active', mode === 'register');regTab.setAttribute('aria-pressed',String(mode==='register'));}
  if (submitBtn) submitBtn.textContent = t(mode === 'login' ? 'qh.ui.sign_in' : 'qh.ui.register');
}

async function submitAuth() {
  if(qhAuthBusy||(AuthSession.state!=='anonymous'&&AuthSession.state!=='checking'))return;
  var username = $('#auth-username')?.value.trim();
  var password = $('#auth-password')?.value;
  var errEl = $('#auth-error-msg');
  if (errEl) errEl.style.display = 'none';

  if (!username || !password) {
    if (errEl) { qhLocaleText(errEl,'qh.ui.credentials_required'); errEl.style.display = 'block'; }
    return;
  }

  const operation={};qhAuthBusy=operation;qhAuthControls();
  let generation=AuthSession.generation;const mode=_authMode;
  try {
    if(AuthSession.state==='checking'){
      await AuthSession.check();
      if(AuthSession.state==='authenticated'){
        closeAuthModal(true);
        const confirmed=AuthSession.generation;
        await bootstrapPublic();
        if(confirmed===AuthSession.generation&&AuthSession.state==='authenticated')await bootstrapProtected();
        return;
      }
      if(AuthSession.state!=='anonymous')return;
      generation=AuthSession.generation;
    }
    if(mode==='register'&&AuthSession.registrationAllowed===false)throw Error('Registration unavailable');
    await (mode==='login'?MichiAPI.login(username,password):MichiAPI.register(username,password));
    if(generation!==AuthSession.generation)return;
    await AuthSession.check();
    if(AuthSession.state!=="authenticated")throw Error("Unconfirmed authentication");
    closeAuthModal(true);
    const confirmed=AuthSession.generation;
    await bootstrapPublic();
    if(confirmed===AuthSession.generation&&AuthSession.state==='authenticated')await bootstrapProtected();
  } catch (err) {
    if (errEl&&generation===AuthSession.generation&&AuthSession.state==='anonymous') {
      qhLocaleText(errEl,'qh.ui.sign_in_error');
      errEl.style.display = 'block';
    }
  } finally {if(qhAuthBusy===operation){qhAuthBusy=null;qhAuthControls();}const field=$('#auth-password');if(field&&generation===AuthSession.generation)field.value='';}
}

async function handleLogout() {
  if(qhAuthBusy||AuthSession.state!=='authenticated')return;
  const operation={};qhAuthBusy=operation;qhAuthControls();
  const generation=AuthSession.generation;
  try {
    await MichiAPI.logout();
    if(generation!==AuthSession.generation)return;
    closeAuthModal(true);
    AuthSession.setUnauthenticated();
    teardownProtected();
    showToast(t('qh.ui.sign_out'),false,'qh.ui.sign_out');
    await bootstrapPublic();
  } catch (e) {
    if(generation===AuthSession.generation)showToast(t('common.error'),true,'common.error');
  } finally {if(qhAuthBusy===operation){qhAuthBusy=null;qhAuthControls();}}
}

let qhDetailTrackId=null, qhDetailGeneration=0, qhDetailPreviousFocus=null;
const qhTrackMutations=new Map();
function qhValidTrackId(id){return typeof id==='string'&&/^[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}$/i.test(id);}
function openTrackDetailModal(idx) { return qhOpenTrackDetail(State.tracks[idx]); }
function qhTrackFallback(key,vars){return t(key,vars);}
function qhOpenTrackDetail(t) {
  if (AuthSession.state!=='authenticated'||!qhValidTrackId(t?.id)) return;
  var overlay = $('#track-detail-modal');
  var body = $('#td-modal-body');
  if (!overlay || !body) return;

  if(overlay.classList.contains("hidden"))qhDetailPreviousFocus=document.activeElement;
  qhDetailTrackId=t.id; ++qhDetailGeneration;
  body.innerHTML =
    '<div class="qh-detail-heading">' +
    (typeof t.artwork_id==='string'&&t.artwork_id ? '<img class="michi-artwork qh-detail-art" src="/api/v1/artwork/' + encodeURIComponent(t.artwork_id) + '" alt="">' : '<div class="qh-detail-art qh-detail-art-placeholder">' + fluentIcon('streaming') + '</div>') +
    '<div><h3 class="qh-detail-title">' + esc(t.title || qhTrackFallback('qh.ui.unknown_title')) + '</h3>' +
    '<p class="qh-detail-artist">' + esc(t.artist || qhTrackFallback('qh.ui.unknown_artist')) + '</p>' +
    '<p class="qh-detail-album">' + esc(t.album || qhTrackFallback('qh.ui.unknown_album')) + '</p>' +
    '</div></div>' +
    '<div class="panel qh-detail-panel">' +
    '<div class="panel-row"><span class="panel-label">ID</span><span class="panel-mono">' + esc(t.id) + '</span></div>' +
    '<div class="panel-row"><span class="panel-label" data-i18n="qh.ui.format">' + esc(qhTrackFallback('qh.ui.format')) + '</span><span>' + esc(t.format || '—') + '</span></div>' +
    '<div class="panel-row"><span class="panel-label" data-i18n="qh.music.duration">' + esc(qhTrackFallback('qh.music.duration')) + '</span><span>' + fmtDur(t.duration_ms) + '</span></div>' +
    '<div class="panel-row"><span class="panel-label" data-i18n="qh.ui.sample_rate">' + esc(qhTrackFallback('qh.ui.sample_rate')) + '</span><span>' + (Number.isFinite(t.sample_rate) ? t.sample_rate + ' Hz' : '—') + '</span></div>' +
    '<div class="panel-row"><span class="panel-label" data-i18n="qh.ui.bit_depth">' + esc(qhTrackFallback('qh.ui.bit_depth')) + '</span><span>' + (Number.isFinite(t.bit_depth) ? t.bit_depth + '-bit' : '—') + '</span></div>' +
    '<div class="panel-row"><span class="panel-label" data-i18n="qh.ui.channels">' + esc(qhTrackFallback('qh.ui.channels')) + '</span><span>' + (Number.isFinite(t.channels) ? t.channels + ' ch' : '—') + '</span></div>' +
    '<div class="panel-row"><span class="panel-label" data-i18n="qh.ui.rating">' + esc(qhTrackFallback('qh.ui.rating')) + '</span><span>' +
      [1, 2, 3, 4, 5].map(function(star) {
        var active = t.rating && t.rating >= star;
        return '<button type="button" class="icon-btn star-btn" aria-label="' + esc(qhTrackFallback('qh.ui.rate',{n:star})) + '" aria-pressed="' + (active ? 'true' : 'false') + '" title="' + esc(qhTrackFallback('qh.ui.rate',{n:star})) + '">' + fluentIcon(active ? 'star-filled' : 'star') + '</button>';
      }).join('') +
      '</span></div>' +
    '<div class="panel-row"><span class="panel-label" data-i18n="qh.music.favorite">' + esc(qhTrackFallback('qh.music.favorite')) + '</span><span>' + (t.starred ? fluentIcon('star') + ' <span data-i18n="common.yes">' + esc(qhTrackFallback('common.yes'))+'</span>' : '<span data-i18n="common.no">'+esc(qhTrackFallback('common.no'))+'</span>') + '</span></div>' +
    '<div class="panel-row"><span class="panel-label" data-i18n="qh.ui.file_size">' + esc(qhTrackFallback('qh.ui.file_size')) + '</span><span>' + fmtBytes(t.file_size) + '</span></div>' +
    '<div class="panel-row"><span class="panel-label" data-i18n="qh.ui.content_hash">' + esc(qhTrackFallback('qh.ui.content_hash')) + '</span><span class="panel-mono">' + esc(t.content_hash || '—') + '</span></div>' +
    '</div>';

  const fields=body.querySelectorAll('h3, p');
  for(const [i,key,value] of [[0,'qh.ui.unknown_title',t.title],[1,'qh.ui.unknown_artist',t.artist],[2,'qh.ui.unknown_album',t.album]])if(!value&&fields[i])qhLocaleText(fields[i],key);
  const detailTrackId=t.id,detailGeneration=qhDetailGeneration;
  body.querySelectorAll('.star-btn').forEach((button,i)=>{button.addEventListener('click',()=>{if(button.isConnected&&qhDetailTrackId===detailTrackId&&qhDetailGeneration===detailGeneration)rateTrack(detailTrackId,i+1);});for(const attr of ['aria-label','title'])qhLocaleBind(button,attr,()=>qhTrackFallback('qh.ui.rate',{n:i+1}));});
  overlay.classList.remove('hidden');
  overlay.querySelector('.modal-actions button')?.focus();
}

async function rateTrack(id, rating) {
  if (!canPerformProtectedAction()||!qhValidTrackId(id)||!Number.isInteger(rating)||rating<1||rating>5||qhTrackMutations.has(id)) return;
  const epoch=qhLibraryEpoch,detail=qhDetailGeneration,token={};qhTrackMutations.set(id,token);
  const current=()=>epoch===qhLibraryEpoch&&AuthSession.state==='authenticated'&&qhTrackMutations.get(id)===token;
  try {
    await MichiAPI.rateTrack(id,rating);
    if(!current())return;
    const track=await MichiAPI.track(id);if(!current())return;
    if(track?.id!==id||track.rating!==rating)throw Error('Unconfirmed rating');
    qhMergeTrack(track);
    if(qhDetailTrackId===id&&detail===qhDetailGeneration)qhOpenTrackDetail(track);
    showToast(t('toast.saved'),false,'toast.saved');
  }catch(_){if(current())showToast(t('common.error'),true,'common.error');}
  finally{if(qhTrackMutations.get(id)===token)qhTrackMutations.delete(id);}
}

function closeTrackDetailModal() {
  qhDetailTrackId=null; ++qhDetailGeneration;
  var overlay = $('#track-detail-modal');
  if (overlay) overlay.classList.add('hidden');
  const body=$('#td-modal-body');if(body)body.textContent='';
  if(qhDetailPreviousFocus?.isConnected)qhDetailPreviousFocus.focus();qhDetailPreviousFocus=null;
}

document.addEventListener('keydown', e=>{const overlay=$('#track-detail-modal');if(e.key!=='Tab'||!overlay||overlay.classList.contains('hidden'))return;const items=Array.from(overlay.querySelectorAll('button:not([disabled])')).filter(b=>b.getClientRects().length);if(!items.length)return;const first=items[0],last=items.at(-1);if(!items.includes(document.activeElement)||(e.shiftKey&&document.activeElement===first)||(!e.shiftKey&&document.activeElement===last)){e.preventDefault();(e.shiftKey?last:first).focus();}});
document.addEventListener('keydown', function (e) {
  if (e.key === 'Escape' && document.querySelector('.modal-overlay:not(.hidden)')) {
    e.preventDefault();
    closeModal();
    closeAuthModal();
    closeTrackDetailModal();
    closeReceiverDiagnosticsModal();
  }
});

// Session reset boundary; called synchronously after generation invalidation where applicable.
function qhResetToast(){
  clearTimeout(qhToastTimer);clearTimeout(qhToastHideTimer);qhToastTimer=null;qhToastHideTimer=null;
  const toast=$('#toast');if(toast){qhLocaleValue(toast,'');toast.style.display='none';toast.classList.remove('toast-hiding');}
}
