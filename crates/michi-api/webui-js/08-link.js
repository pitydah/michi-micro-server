
// ── Michi Link & Ecosystem ──────────────────────────────────────
let qhLinkTestRead=0,qhLinkDevicesRead=0;
const qhLinkRevocations=new Set();
function qhBumpLinkTestRead(){return ++qhLinkTestRead;}
function qhBumpLinkDevicesRead(){return ++qhLinkDevicesRead;}
function qhResetLinkTestCounters(){++qhLinkTestRead;++qhLinkDevicesRead;qhLinkRevocations.clear();}
function qhLinkCurrent(epoch){return epoch===qhLibraryEpoch&&AuthSession.state==='authenticated';}
function qhLinkMessage(el,key){qhLocaleText(el,key);}
function qhLinkRows(el,rows){
  if(!el)return;el.replaceChildren();
  for(const [label,value] of rows){const row=document.createElement('div');row.className='panel-row qh-link-row';const a=document.createElement('span'),b=document.createElement('span');a.className='panel-label';qhLocaleValue(a,label);qhLocaleValue(b,value);row.append(a,b);el.append(row);}
}

// ── Michi Home Administrative Enrollment QR & Pending Approvals (R1.7.3 S3 / S5 / S6) ──
function qhHomeAdmin(){return AuthSession.state==='authenticated'&&AuthSession.user?.is_admin===true&&window.location.protocol==='https:';}
const qhHomeMutations=new Map();
function qhHomeMutationStart(kind,id){if(!qhHomeAdmin()||typeof id!=='string'||!id.trim()||id.trim()!==id||id.length>512||id==='.'||id==='..'||/[\u0000-\u001f\u007f]/.test(id))return null;const key=kind+':'+id,epoch=AuthSession.generation,prior=qhHomeMutations.get(key);if(prior?.epoch===epoch)return null;const op={epoch};qhHomeMutations.set(key,op);return {current:()=>qhHomeAdmin()&&AuthSession.generation===epoch&&qhHomeMutations.get(key)===op,release:()=>{if(qhHomeMutations.get(key)===op)qhHomeMutations.delete(key);}};}
function qhLinkLater(fn,ms){return setTimeout(fn,ms);}
var _homeQrGeneration=0,_homeQrBusy=null;
var _homeQrPayload = null;
var _homeQrBlobUrl = null;
var _homeQrTimer = null;
var _homeQrCopyTimer = null;
var _homeQrLastCopyMsg = '';
var _homeQrControlsBound = false;

var _qhLinkPendingCounts = { home: 0, pin: 0 };
var _qhLinkActiveCount = 0;

function qhUpdateLinkStepper(opts) {
  if (opts && Number.isInteger(opts.activeCount) && opts.activeCount >= 0) {
    _qhLinkActiveCount = opts.activeCount;
  }
  var stepper = $('#qh-link-stepper');
  if (!stepper || typeof stepper.querySelectorAll !== 'function') return;
  var hasQr = !!(opts && opts.hasQr) || !!_homeQrPayload;
  var hasPending = (_qhLinkPendingCounts.home + _qhLinkPendingCounts.pin) > 0;
  var hasActive = _qhLinkActiveCount > 0;
  var activeStep = 2;
  if (hasPending) activeStep = 4;
  else if (hasActive) activeStep = 5;
  else if (hasQr) activeStep = 3;
  var steps = stepper.querySelectorAll('.qh-step');
  steps.forEach(function (el, i) {
    el.classList.toggle('active', i < activeStep);
    el.classList.toggle('current', i === activeStep - 1);
  });
}

function qhSelectLinkMethod(method, focusTab) {
  var next = method === 'pin' ? 'pin' : 'home';
  var area = $('[data-qh-link-area="connect"]');
  if (area && typeof area.setAttribute === 'function') area.setAttribute('data-qh-link-method', next);
  var homeTab = $('#qh-link-method-home'), pinTab = $('#qh-link-method-pin');
  if (homeTab) { if (homeTab.classList) homeTab.classList.toggle('active', next === 'home'); if (typeof homeTab.setAttribute === 'function') homeTab.setAttribute('aria-selected', String(next === 'home')); homeTab.tabIndex = next === 'home' ? 0 : -1; }
  if (pinTab) { if (pinTab.classList) pinTab.classList.toggle('active', next === 'pin'); if (typeof pinTab.setAttribute === 'function') pinTab.setAttribute('aria-selected', String(next === 'pin')); pinTab.tabIndex = next === 'pin' ? 0 : -1; }
  if (focusTab) { var active = next === 'pin' ? pinTab : homeTab; if (active && typeof active.focus === 'function') active.focus(); }
  qhUpdateLinkStepper();
}

function qhUpdateLinkPendingSummary() {
  var summary = $('#qh-link-pending-summary');
  var homePanel = $('#home-pairing-panel'), pinPanel = $('#pin-pairing-panel');
  if (homePanel) {
    if (_qhLinkPendingCounts.home > 0) { if (typeof homePanel.setAttribute === 'function') homePanel.setAttribute('data-qh-has-active', 'true'); }
    else if (typeof homePanel.removeAttribute === 'function') homePanel.removeAttribute('data-qh-has-active');
  }
  if (pinPanel) {
    if (_qhLinkPendingCounts.pin > 0) { if (typeof pinPanel.setAttribute === 'function') pinPanel.setAttribute('data-qh-has-active', 'true'); }
    else if (typeof pinPanel.removeAttribute === 'function') pinPanel.removeAttribute('data-qh-has-active');
  }
  qhUpdateLinkStepper();
  if (!summary) return;
  var total = _qhLinkPendingCounts.home + _qhLinkPendingCounts.pin;
  if (total <= 0) {
    qhLocaleValue(summary, '');
    if (summary.classList) summary.classList.add('hidden');
    return;
  }
  if (summary.classList) summary.classList.remove('hidden');
  qhLocaleBind(summary, 'textContent', function () {
    var parts = [];
    if (_qhLinkPendingCounts.home > 0) parts.push(t('qh.compat.pending_title') + ': ' + _qhLinkPendingCounts.home);
    if (_qhLinkPendingCounts.pin > 0) parts.push(t('qh.compat.pin_title') + ': ' + _qhLinkPendingCounts.pin);
    return parts.join(' · ');
  });
}

function bindMichiHomeQrControls() {
  if (_homeQrControlsBound) return;
  _homeQrControlsBound = true;
  var homeTab = $('#qh-link-method-home');
  if (homeTab) homeTab.addEventListener('click', function () { qhSelectLinkMethod('home'); });
  var pinTab = $('#qh-link-method-pin');
  if (pinTab) pinTab.addEventListener('click', function () { qhSelectLinkMethod('pin'); });
  var tablist = $('#qh-link-method-tabs');
  if (tablist) {
    tablist.addEventListener('keydown', function (e) {
      if (!e) return;
      if (e.key === 'ArrowRight' || e.key === 'ArrowLeft') {
        e.preventDefault();
        var area = $('[data-qh-link-area="connect"]');
        var cur = area && area.getAttribute('data-qh-link-method') === 'pin' ? 'pin' : 'home';
        qhSelectLinkMethod(cur === 'home' ? 'pin' : 'home', true);
      } else if (e.key === 'Home') {
        e.preventDefault();
        qhSelectLinkMethod('home', true);
      } else if (e.key === 'End') {
        e.preventDefault();
        qhSelectLinkMethod('pin', true);
      }
    });
  }
  var regenBtn = $('#btn-home-qr-regenerate');
  if (regenBtn) {
    regenBtn.addEventListener('click', function () {
      generateHomeEnrollmentQr();
    });
  }
  var closeBtn = $('#btn-home-qr-close');
  if (closeBtn) {
    closeBtn.addEventListener('click', function () {
      closeHomeEnrollmentQr();
    });
  }
  var copyBtn = $('#btn-home-qr-copy');
  if (copyBtn) {
    copyBtn.addEventListener('click', function () {
      copyHomeEnrollmentQrJson();
    });
  }
  var grantsRefreshBtn = $('#btn-msh-grants-refresh');
  if (grantsRefreshBtn) {
    grantsRefreshBtn.addEventListener('click', function () {
      loadMshAccessGrants();
    });
  }
  var grantsPanel = $('#msh-access-grants-panel');
  if (grantsPanel) {
    grantsPanel.addEventListener('toggle', function () {
      if (grantsPanel.open && AuthSession.state === 'authenticated') {
        loadMshAccessGrants();
      }
    });
  }
}

function qhCompatDetail(err){return err?.qhLocaleError==='qh.compat.home_qr_invalid'||err?.qhLocaleError==='qh.room.unconfirmed'?t(err.qhLocaleError):String(err?.message||err); }
function setHomePairingDiagnostic(kind, text, httpsLinkUrl) {
  var el = $('#home-pairing-diagnostic');
  if (!el) return;
  el.textContent = '';
  if (!text) {
    el.className = 'pairing-banner hidden';
    return;
  }
  el.className = 'pairing-banner pairing-banner--' + (kind || 'warn');
  var span = document.createElement('span');
  qhLocaleValue(span,text);
  el.appendChild(span);
  if (httpsLinkUrl && /^https:\/\//i.test(httpsLinkUrl)) {
    el.appendChild(document.createTextNode(' '));
    var link = document.createElement('a');
    link.href = httpsLinkUrl;
    qhLocaleText(link,'qh.compat.open_https',{url:httpsLinkUrl});
    link.className='qh-pairing-help-link';
    el.appendChild(link);
  }
}

function setHomeEnrollmentFeedback(kind, text) {
  var el = $('#home-enrollment-feedback');
  if (!el) return;
  if (!text) {
    qhLocaleValue(el,'');
    el.className = 'pairing-banner hidden';
    return;
  }
  el.className = 'pairing-banner pairing-banner--' + (kind || 'ok');
  qhLocaleValue(el,text);
}

function revokeHomeQrBlobUrl() {
  if (_homeQrBlobUrl) {
    try {
      URL.revokeObjectURL(_homeQrBlobUrl);
    } catch (err) {
      console.warn('revokeObjectURL failed:', err);
    }
    _homeQrBlobUrl = null;
  }
}

function closeHomeEnrollmentQr() {
  ++_homeQrGeneration;_homeQrBusy=null;clearTimeout(_homeQrCopyTimer);_homeQrCopyTimer=null;
  _homeQrPayload = null;setHomePairingDiagnostic(null,'');
  for(const id of ['#home-qr-home-id','#home-qr-source-id','#home-qr-pinned-url','#home-qr-spki','#home-qr-copy-status']){const el=$(id);if(el)qhLocaleValue(el,'');}
  const gen=$('#btn-home-qr-generate'),regen=$('#btn-home-qr-regenerate');if(gen)gen.disabled=!qhHomeAdmin();if(regen)regen.disabled=!qhHomeAdmin();
  if (_homeQrTimer) {
    clearInterval(_homeQrTimer);
    _homeQrTimer = null;
  }
  revokeHomeQrBlobUrl();
  var container = $('#home-qr-container');
  var img = $('#home-qr-img');
  var regenBtn = $('#btn-home-qr-regenerate');
  var closeBtn = $('#btn-home-qr-close');
  var copyBtn = $('#btn-home-qr-copy');
  var genBtn = $('#btn-home-qr-generate');
  var countdown = $('#home-qr-countdown');
  if (img) { img.removeAttribute('src');qhLocaleTextAttribute(img,'alt','qh.compat.home_qr_alt'); }
  if (container) container.classList.add('hidden');
  if (regenBtn) regenBtn.classList.add('hidden');
  if (closeBtn) closeBtn.classList.add('hidden');
  if (copyBtn) copyBtn.classList.add('hidden');
  if (genBtn) genBtn.classList.remove('hidden');
  if (countdown) qhLocaleValue(countdown,'--');
}
window.closeHomeEnrollmentQr = closeHomeEnrollmentQr;

function updateHomeQrCountdown() {
  var countdown = $('#home-qr-countdown');
  if (!countdown || !_homeQrPayload) return;
  var remainingSec = Math.max(0, Math.floor((Number(_homeQrPayload.expiresAtMillis || 0) - Date.now()) / 1000));
  if (remainingSec <= 0) {
    if (_homeQrTimer) {
      clearInterval(_homeQrTimer);
      _homeQrTimer = null;
    }
    closeHomeEnrollmentQr();
    var img = $('#home-qr-img');
    if (img) { img.removeAttribute('src');qhLocaleTextAttribute(img,'alt','qh.compat.home_qr_alt'); }
    qhLocaleText(countdown,'qh.link.qr.expired');
    setHomePairingDiagnostic('warn',qhLocaleKey('qh.link.qr.expired'));
    return;
  }
  qhLocaleText(countdown,'qh.link.qr.remaining',{seconds:remainingSec});
}

async function copyHomeEnrollmentQrJson() {
  var statusEl = $('#home-qr-copy-status');
  if (!qhHomeAdmin()||!_homeQrPayload||_homeQrPayload.expiresAtMillis<=Date.now()) {
    if (statusEl) qhLocaleText(statusEl,'qh.compat.home_copy_unavailable');
    return;
  }
  const generation=_homeQrGeneration,epoch=AuthSession.generation,payload=_homeQrPayload;const current=()=>qhHomeAdmin()&&generation===_homeQrGeneration&&epoch===AuthSession.generation&&payload===_homeQrPayload&&payload.expiresAtMillis>Date.now();
  var text = JSON.stringify(payload);
  var copied = false;
  try {
    if (navigator.clipboard && typeof navigator.clipboard.writeText === 'function') {
      await navigator.clipboard.writeText(text);
      copied = true;
    }
  } catch (clipErr) {
    console.warn('Async clipboard failed, trying fallback:', clipErr);
  }
  if(!current())return;
  if (!copied) {
    var prevFocus = document.activeElement;
    var ta = document.createElement('textarea');
    ta.value = text;
    ta.setAttribute('readonly', '');
    ta.style.cssText = 'position:fixed;inset-block-start:0;opacity:0';
    document.body.appendChild(ta);
    ta.select();
    try {
      copied = document.execCommand('copy');
    } catch (execErr) {
      console.warn('Fallback copy failed:', execErr);
      copied = false;
    } finally {
      ta.remove();
      if (prevFocus && typeof prevFocus.focus === 'function') {
        prevFocus.focus({ preventScroll: true });
      }
    }
  }
  if (current()&&statusEl) {
    clearTimeout(_homeQrCopyTimer);
    const key=copied?'toast.copied':'qh.compat.home_copy_failed';
    const suffix=key===_homeQrLastCopyMsg?'\u00A0':'';
    _homeQrLastCopyMsg=key;
    qhLocaleValue(statusEl,'');
    requestAnimationFrame(function () {
      if(current())qhLocaleBind(statusEl,'textContent',()=>t(key)+suffix);
    });
    _homeQrCopyTimer = qhLinkLater(function () {
      if(current())qhLocaleValue(statusEl,'');
    }, 2500);
  }
}

async function generateHomeEnrollmentQr() {
  bindMichiHomeQrControls();
  if (!qhHomeAdmin() || !canPerformProtectedAction()) {
    setHomePairingDiagnostic('warn', qhLocaleKey('qh.compat.admin_help'));
    return;
  }
  if(_homeQrBusy)return;
  closeHomeEnrollmentQr();const generation=_homeQrGeneration,epoch=AuthSession.generation,operation={};_homeQrBusy=operation;
  const current=()=>qhHomeAdmin()&&epoch===AuthSession.generation&&generation===_homeQrGeneration&&_homeQrBusy===operation;
  var genBtn = $('#btn-home-qr-generate');
  var regenBtn = $('#btn-home-qr-regenerate');
  if (genBtn) genBtn.disabled = true;
  if (regenBtn) regenBtn.disabled = true;
  setHomeEnrollmentFeedback(null, '');

  try {
    var st = await MichiAPI.aircatStatus();if(!current())return;
    if (st?.tls_configured!==true||st.tls_listener_ready!==true) {
      closeHomeEnrollmentQr();
      setHomePairingDiagnostic('error', qhLocaleKey('qh.compat.home_tls_setup'));
      showToast(null,true,'qh.compat.home_tls_setup');
      return;
    }

    var payload = await MichiAPI.aircatEnrollmentQr();if(!current())return;
    if (!payload || payload.type !== 'michi.aircat.home.enrollment.v1'||!Number.isSafeInteger(payload.expiresAtMillis)||payload.expiresAtMillis<=Date.now()) {
      throw Object.assign(new Error('Invalid Home QR payload'),{qhLocaleError:'qh.compat.home_qr_invalid'});
    }

    var svgText = await MichiAPI.aircatEnrollmentQrSvg(payload);if(!current())return;if(payload.expiresAtMillis<=Date.now())throw Object.assign(new Error('Expired Home QR payload'),{qhLocaleError:'qh.compat.home_qr_invalid'});
    revokeHomeQrBlobUrl();
    var svgBlob = new Blob([svgText], { type: 'image/svg+xml;charset=utf-8' });
    _homeQrBlobUrl = URL.createObjectURL(svgBlob);
    _homeQrPayload = payload;

    var img = $('#home-qr-img');
    var container = $('#home-qr-container');
    var closeBtn = $('#btn-home-qr-close');
    var copyBtn = $('#btn-home-qr-copy');

    if (img) {
      img.src = _homeQrBlobUrl;
      qhLocaleTextAttribute(img,'alt','qh.compat.home_qr_alt');
    }
    var typeEl = $('#home-qr-type');
    var homeIdEl = $('#home-qr-home-id');
    var sourceIdEl = $('#home-qr-source-id');
    var pinnedUrlEl = $('#home-qr-pinned-url');
    var spkiEl = $('#home-qr-spki');
    if (typeEl) typeEl.textContent = payload.type || 'michi.aircat.home.enrollment.v1';
    if (homeIdEl) homeIdEl.textContent = payload.homeId || '--';
    if (sourceIdEl) sourceIdEl.textContent = payload.sourceMichiId || '--';
    if (pinnedUrlEl) pinnedUrlEl.textContent = payload.pinnedBaseUrl || '--';
    if (spkiEl) spkiEl.textContent = payload.tlsSpkiSha256 || '--';

    if (container) container.classList.remove('hidden');
    if (genBtn) genBtn.classList.add('hidden');
    if (regenBtn) regenBtn.classList.remove('hidden');
    if (closeBtn) closeBtn.classList.remove('hidden');
    if (copyBtn) copyBtn.classList.remove('hidden');

    if (_homeQrTimer) clearInterval(_homeQrTimer);
    updateHomeQrCountdown();
    // The first tick can expire/close a payload whose remaining time is <1s.
    // Do not reacquire a timer or overwrite its expiry notice in that case.
    if(!current()||_homeQrPayload!==payload)return;
    _homeQrTimer = setInterval(()=>{if(_homeQrGeneration===generation&&_homeQrPayload===payload&&qhHomeAdmin())updateHomeQrCountdown();}, 1000);

    const qrUrl=String(payload.pinnedBaseUrl||'');
    var profile = st.certificate_profile || 'unknown';
    if (profile === 'self_signed_verified' || profile === 'self_issued_unverified' || profile === 'incomplete_chain') {
      setHomePairingDiagnostic('warn', qhLocaleKey('qh.compat.home_android_warn'));
    } else if (st.android_trust_verification_status !== 'verified_with_explicit_trust_roots') {
      setHomePairingDiagnostic('warn', ()=>t('qh.compat.home_qr_active',{url:qrUrl})+' '+t(st.android_trust_verification_status==='verification_failed'?'qh.compat.aircat.trust_failed':'qh.trust.unknown'));
    } else {
      setHomePairingDiagnostic('ok', ()=>t('qh.compat.home_qr_active',{url:qrUrl})+' '+t('qh.compat.aircat.trust_explicit'));
    }
    showToast(null,false,'qh.compat.home_qr_generated');
  } catch (err) {
    if(!current())return;closeHomeEnrollmentQr();
    var pinnedHint = (State.serverInfo && State.serverInfo.tls_ready && State.serverInfo.tls_port)
      ? ('https://' + window.location.hostname + ':' + State.serverInfo.tls_port + '/')
      : null;
    if (err.code === 'TLS_REQUIRED' || (err.status === 403 && window.location.protocol !== 'https:')) {
      setHomePairingDiagnostic('error', qhLocaleKey('qh.compat.admin_help'), pinnedHint);
    } else if (err.code === 'TLS_NOT_CONFIGURED' || err.status === 503) {
      setHomePairingDiagnostic('error', qhLocaleKey('qh.compat.home_tls_setup'));
    } else if (err.status === 401 || err.status === 403) {
      setHomePairingDiagnostic('error', qhLocaleKey('qh.compat.admin_help'));
    } else {
      setHomePairingDiagnostic('error', ()=>t('qh.compat.home_qr_failed',{detail:qhCompatDetail(err)}));
    }
    if(err?.qhLocaleError==='qh.compat.home_qr_invalid')showToast(null,true,'qh.compat.home_qr_invalid');else showToast(null,true,'qh.compat.home_qr_failed',{detail:String(err.message||err)});
  } finally {
    if(current()){_homeQrBusy=null;if (genBtn) genBtn.disabled = false;if (regenBtn) regenBtn.disabled = false;}
  }
}
window.generateHomeEnrollmentQr = generateHomeEnrollmentQr;

var _homeEnrollmentsReqSeq = 0;
function qhResetHomeEnrollmentsSeq() { ++_homeEnrollmentsReqSeq; }
async function refreshHomeEnrollmentRequests() {
  bindMichiHomeQrControls();
  var reqSeq = ++_homeEnrollmentsReqSeq;
  var authEpoch = _authEpoch;
  var authGen = typeof AuthSession !== 'undefined' && AuthSession ? AuthSession.generation : 0;
  var listEl = $('#home-pending-enrollments-list');
  if (!qhHomeAdmin() || !canPerformProtectedAction()) {
    if (listEl) qhLocaleText(listEl,'qh.compat.admin_help');
    return;
  }
  if (listEl && !listEl.querySelector('.chain-item')) {
    qhLocaleText(listEl,'common.loading');
  }

  try {
    var st = await MichiAPI.aircatStatus();
    if (reqSeq !== _homeEnrollmentsReqSeq || authEpoch !== _authEpoch || (typeof AuthSession !== 'undefined' && AuthSession && authGen !== AuthSession.generation) || !qhHomeAdmin()) return;
    if (st?.tls_configured!==true||st.tls_listener_ready!==true) {
      setHomePairingDiagnostic('warn', qhLocaleKey('qh.compat.home_tls_setup'));
      if (listEl) qhLocaleText(listEl,'qh.compat.home_tls_setup');
      return;
    }

    var pendRes = await MichiAPI.homePendingEnrollments();
    if (reqSeq !== _homeEnrollmentsReqSeq || authEpoch !== _authEpoch || (typeof AuthSession !== 'undefined' && AuthSession && authGen !== AuthSession.generation) || !qhHomeAdmin()) return;
    var requests = qhDeviceRows(pendRes,'requests');
    var seenValidation = new Set();
    for (var vi = 0; vi < requests.length; vi++) {
      var vrid = typeof requests[vi].request_id === 'string' ? requests[vi].request_id.trim() : '';
      if (!vrid || seenValidation.has(vrid)) throw Error('Invalid or duplicate Home enrollment request_id');
      seenValidation.add(vrid);
    }
    if (typeof _qhLinkPendingCounts !== 'undefined' && typeof qhUpdateLinkPendingSummary === 'function') {
      _qhLinkPendingCounts.home = requests.length;
      qhUpdateLinkPendingSummary();
    }
    if (!_homeQrPayload) {
      var profile = st.certificate_profile || 'unknown';
      if (profile === 'self_signed_verified' || profile === 'self_issued_unverified' || profile === 'incomplete_chain') {
        setHomePairingDiagnostic('warn', qhLocaleKey('qh.compat.home_android_warn'));
      } else if (st.android_trust_verification_status === 'verified_with_explicit_trust_roots') {
        setHomePairingDiagnostic('ok', () => t('qh.compat.tls_ready') + ' · ' + t('qh.compat.aircat.trust_explicit'));
      } else if (st.android_trust_verification_status === 'verification_failed') {
        setHomePairingDiagnostic('error', () => t('qh.compat.tls_ready') + ' · ' + t('qh.compat.aircat.trust_failed'));
      } else {
        setHomePairingDiagnostic('warn', () => t('qh.compat.tls_ready') + ' · ' + t('qh.trust.unknown'));
      }
    }

    if (!listEl) return;
    var hasDom = typeof listEl.querySelectorAll === 'function' && typeof listEl.insertBefore === 'function' && typeof document !== 'undefined';
    var hadFocus = hasDom && typeof document.activeElement !== 'undefined' && typeof listEl.contains === 'function' && listEl.contains(document.activeElement);
    var canReconcile = hasDom;
    var activeFocus = hadFocus ? document.activeElement : null;

    if (requests.length === 0) {
      qhLocaleValue(listEl,'');
      var emptyP = document.createElement('p');
      emptyP.className='qh-compat-empty';
      qhLocaleText(emptyP,'qh.compat.home_pending_empty');
      listEl.appendChild(emptyP);
      if (hadFocus) {
        var refBtn = $('#btn-home-pending-refresh');
        if (refBtn && refBtn.isConnected && !refBtn.disabled) refBtn.focus();
      }
      return;
    }

    var existingById = new Map();
    if (canReconcile) {
      Array.from(listEl.querySelectorAll('.qh-enrollment-card[data-home-request-id]')).forEach(function (el) {
        var rid = el.getAttribute('data-home-request-id');
        if (rid && !existingById.has(rid)) existingById.set(rid, el);
      });
      Array.from(listEl.children).forEach(function (child) {
        if (!child.classList || !child.classList.contains('qh-enrollment-card') || !child.getAttribute('data-home-request-id')) {
          child.remove();
        }
      });
    } else {
      qhLocaleValue(listEl,'');
    }

    var seenIds = new Set();
    var cursor = canReconcile ? listEl.firstChild : null;

    requests.forEach(function (req) {
      var reqId = String(req.request_id || '');
      var deviceLabel = req.device_name || req.client_michi_id || '';
      var roles = Array.isArray(req.requested_roles) && req.requested_roles.length ? req.requested_roles.join(', ') : null;
      var expires = req.expires_at ? String(req.expires_at) : null;
      var card = (canReconcile && reqId && !seenIds.has(reqId)) ? existingById.get(reqId) : null;
      if (reqId) seenIds.add(reqId);

      if (card) {
        var nameEl = card.querySelector('[data-qh-enroll-name]');
        if (nameEl) { if (req.device_name) { qhLocaleValue(nameEl, String(req.device_name)); } else { qhLocaleText(nameEl, 'qh.compat.device_generic'); } }
        var typeBadge = card.querySelector('[data-qh-enroll-type]');
        if (typeBadge) { if (req.device_type) { qhLocaleValue(typeBadge, String(req.device_type)); } else { qhLocaleText(typeBadge, 'qh.service.unknown'); } }
        var meta = card.querySelector('.meta');
        if (meta) {
          qhLocaleBind(meta, 'textContent', () => 'Michi ID: ' + (req.client_michi_id || '--') + ' · ' + t('qh.compat.roles_requested', { roles: roles || t('qh.compat.roles_none') }) + (expires ? ' · ' + t('qh.compat.expires_at', { time: expires }) : ''));
        }
        card._qhEnrollLabel = deviceLabel;
        if (card !== cursor) listEl.insertBefore(card, cursor);
        cursor = card.nextSibling;
        return;
      }

      card = document.createElement('div');
      card.className = 'chain-item qh-enrollment-card';
      if (reqId) card.setAttribute('data-home-request-id', reqId);
      card._qhEnrollLabel = deviceLabel;

      var info = document.createElement('div');
      info.className = 'info';

      var titleRow = document.createElement('div');
      titleRow.className = 'name';
      var nameSpan = document.createElement('span');
      nameSpan.setAttribute('data-qh-enroll-name', 'true');
      if (req.device_name) nameSpan.textContent = String(req.device_name); else qhLocaleText(nameSpan, 'qh.compat.device_generic');
      titleRow.appendChild(nameSpan); titleRow.appendChild(document.createTextNode(' '));
      var typeBadgeEl = document.createElement('span');
      typeBadgeEl.className = 'badge beta';
      typeBadgeEl.setAttribute('data-qh-enroll-type', 'true');
      if (req.device_type) typeBadgeEl.textContent = String(req.device_type); else qhLocaleText(typeBadgeEl, 'qh.service.unknown');
      var pendingBadge = document.createElement('span');
      pendingBadge.className = 'badge qh-enrollment-pending';
      qhLocaleText(pendingBadge, 'qh.job.pending');
      titleRow.appendChild(typeBadgeEl);
      titleRow.appendChild(pendingBadge);

      var metaEl = document.createElement('div');
      metaEl.className = 'meta';
      qhLocaleBind(metaEl, 'textContent', () => 'Michi ID: ' + (req.client_michi_id || '--') + ' · ' + t('qh.compat.roles_requested', { roles: roles || t('qh.compat.roles_none') }) + (expires ? ' · ' + t('qh.compat.expires_at', { time: expires }) : ''));

      info.appendChild(titleRow);
      info.appendChild(metaEl);

      var actions = document.createElement('div');
      actions.className = 'qh-enrollment-actions';

      var approveBtn = document.createElement('button');
      approveBtn.type = 'button';
      approveBtn.className = 'btn btn-sm btn-primary';
      qhLocaleText(approveBtn, 'qh.compat.home_approve');
      approveBtn.setAttribute('data-home-enroll-approve', reqId);
      approveBtn.addEventListener('click', function () {
        approveHomeEnrollmentRequest(reqId, card._qhEnrollLabel || '');
      });

      var rejectBtn = document.createElement('button');
      rejectBtn.type = 'button';
      rejectBtn.className = 'btn btn-sm btn-ghost';
      qhLocaleText(rejectBtn, 'qh.compat.home_reject');
      rejectBtn.setAttribute('data-home-enroll-reject', reqId);
      rejectBtn.addEventListener('click', function () {
        rejectHomeEnrollmentRequest(reqId, card._qhEnrollLabel || '');
      });

      actions.appendChild(approveBtn);
      actions.appendChild(rejectBtn);
      card.appendChild(info);
      card.appendChild(actions);
      if (canReconcile) {
        listEl.insertBefore(card, cursor);
        cursor = card.nextSibling;
      } else {
        listEl.appendChild(card);
      }
    });

    if (canReconcile) {
      existingById.forEach(function (el, rid) {
        if (!seenIds.has(rid) && el.parentNode === listEl) el.remove();
      });
      if (hadFocus && document.activeElement !== activeFocus) {
        if (activeFocus && activeFocus.isConnected && !activeFocus.disabled) activeFocus.focus();
        else {
          var fallbackBtn = $('#btn-home-pending-refresh');
          if (fallbackBtn && fallbackBtn.isConnected && !fallbackBtn.disabled) fallbackBtn.focus();
        }
      }
    }
  } catch (err) {
    if (reqSeq !== _homeEnrollmentsReqSeq || authEpoch !== _authEpoch || (typeof AuthSession !== 'undefined' && AuthSession && authGen !== AuthSession.generation) || !qhHomeAdmin()) return;
    var pinnedHint = (State.serverInfo && State.serverInfo.tls_ready && State.serverInfo.tls_port)
      ? ('https://' + window.location.hostname + ':' + State.serverInfo.tls_port + '/')
      : null;
    if (err.code === 'TLS_REQUIRED' || (err.status === 403 && window.location.protocol !== 'https:')) {
      setHomePairingDiagnostic('warn', qhLocaleKey('qh.compat.admin_help'), pinnedHint);
      if (listEl) qhLocaleText(listEl,'qh.compat.admin_help');
    } else {
      if (listEl) qhLocaleText(listEl,'qh.compat.home_read_failed',{detail:String(err.message||err)});
    }
  }
}
window.refreshHomeEnrollmentRequests = refreshHomeEnrollmentRequests;

async function approveHomeEnrollmentRequest(requestId, deviceLabel) {
  const op=qhHomeMutationStart('enrollment',requestId);if(!op)return;const current=op.current;++_homeEnrollmentsReqSeq;
  try {
    const receipt=await MichiAPI.approveHomeEnrollment(requestId);if(!current())return;if(receipt?.status!=='approved'||receipt.request_id!==requestId)throw Object.assign(Error('Unconfirmed operation'),{qhLocaleError:'qh.room.unconfirmed'});
    setHomeEnrollmentFeedback('ok', qhLocaleKey('qh.compat.home_approved',{device:deviceLabel||requestId}));
    showToast(null,false,'qh.compat.home_approved',{device:deviceLabel||requestId});
    await refreshHomeEnrollmentRequests();
    if (current()&&typeof refreshHomeRoster === 'function') {
      await refreshHomeRoster();
    }
  } catch (err) {
    if(!current())return;
    setHomeEnrollmentFeedback('error', ()=>t('qh.compat.home_action_failed',{detail:qhCompatDetail(err)}));
    if(err?.qhLocaleError==='qh.room.unconfirmed')showToast(null,true,'qh.room.unconfirmed');else showToast(null,true,'qh.compat.home_action_failed',{detail:String(err.message||err)});
    if(current())await refreshHomeEnrollmentRequests();
  }finally{op.release();}
}

async function rejectHomeEnrollmentRequest(requestId, deviceLabel) {
  const op=qhHomeMutationStart('enrollment',requestId);if(!op)return;const current=op.current;++_homeEnrollmentsReqSeq;
  try {
    const receipt=await MichiAPI.rejectHomeEnrollment(requestId);if(!current())return;if(receipt?.status!=='rejected'||receipt.request_id!==requestId)throw Object.assign(Error('Unconfirmed operation'),{qhLocaleError:'qh.room.unconfirmed'});
    setHomeEnrollmentFeedback('warn', qhLocaleKey('qh.compat.home_rejected',{device:deviceLabel||requestId}));
    showToast(null,false,'qh.compat.home_rejected',{device:deviceLabel||requestId});
    await refreshHomeEnrollmentRequests();
  } catch (err) {
    if(!current())return;
    setHomeEnrollmentFeedback('error', ()=>t('qh.compat.home_action_failed',{detail:qhCompatDetail(err)}));
    if(err?.qhLocaleError==='qh.room.unconfirmed')showToast(null,true,'qh.room.unconfirmed');else showToast(null,true,'qh.compat.home_action_failed',{detail:String(err.message||err)});
    if(current())await refreshHomeEnrollmentRequests();
  }finally{op.release();}
}

