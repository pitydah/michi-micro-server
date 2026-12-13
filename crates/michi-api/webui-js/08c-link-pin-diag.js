
// ── SERVER_CODE Numeric PIN Sessions (HTTPS Admin Only — R1.7.3 S2) ──
var _pairingSessionsReqSeq = 0;
var _pinExpiryTimer = null;
var _pinExpiryBySession = new Map();
var _pinExpiryAuthGen = -1;

function qhClearPinExpiryTracking() {
  if (_pinExpiryTimer) { clearTimeout(_pinExpiryTimer); _pinExpiryTimer = null; }
  _pinExpiryBySession.clear();
  _pinExpiryAuthGen = -1;
}

function qhPurgeCardPinDom(card) {
  if (!card || typeof card.querySelector !== 'function') return;
  var right = card.querySelector('.qh-pin-actions');
  if (!right) return;
  var stalePin = right.querySelector('.pin-code-display');
  if (stalePin) stalePin.remove();
  var staleCd = right.querySelector('.qh-pin-countdown');
  if (staleCd) staleCd.remove();
  var staleCancel = right.querySelector('[data-pin-cancel-session]');
  if (staleCancel) staleCancel.remove();
  var clearedSpan = right.querySelector('.qh-pin-cleared');
  if (!clearedSpan) {
    clearedSpan = document.createElement('span');
    clearedSpan.className = 'qh-pin-cleared';
    right.appendChild(clearedSpan);
  }
  qhLocaleText(clearedSpan, 'qh.compat.pin_unavailable');
}

function qhFormatPinCountdown(remSec) {
  var s = Math.max(0, Math.ceil(remSec));
  var m = Math.floor(s / 60);
  var r = s % 60;
  return String(m) + ':' + (r < 10 ? '0' : '') + String(r);
}

function qhUpdatePinCountdowns(nowMs) {
  var listEl = $('#pin-sessions-list');
  if (!listEl || typeof listEl.querySelectorAll !== 'function') return;
  Array.from(listEl.querySelectorAll('.pin-session-card[data-pin-session-id]')).forEach(function (c) {
    var sid = c.getAttribute('data-pin-session-id');
    var expMs = sid ? _pinExpiryBySession.get(sid) : undefined;
    var cd = c.querySelector('.qh-pin-countdown');
    if (!cd || !Number.isFinite(expMs)) return;
    var remSec = Math.max(0, (expMs - nowMs) / 1000);
    cd.textContent = qhFormatPinCountdown(remSec);
    cd.className = 'badge ' + (remSec <= 30 ? 'warning' : 'beta') + ' qh-pin-countdown';
  });
}

function qhSchedulePinExpirySweep(authEpoch, authGen) {
  if (_pinExpiryTimer) { clearTimeout(_pinExpiryTimer); _pinExpiryTimer = null; }
  if (!_pinExpiryBySession.size || typeof qhLinkLater !== 'function') return;
  var now = Date.now();
  qhUpdatePinCountdowns(now);
  var soonestMs = Infinity;
  _pinExpiryBySession.forEach(function (expMs) {
    if (expMs < soonestMs) soonestMs = expMs;
  });
  if (!Number.isFinite(soonestMs)) return;
  _pinExpiryAuthGen = authGen;
  var delayMs = Math.max(250, Math.min(soonestMs - now + 150, 1000));
  _pinExpiryTimer = qhLinkLater(function () {
    _pinExpiryTimer = null;
    if (authEpoch !== _authEpoch || (typeof AuthSession !== 'undefined' && AuthSession && authGen !== AuthSession.generation) || !qhHomeAdmin()) {
      qhClearPinExpiryTracking();
      return;
    }
    var curNow = Date.now();
    var expiredAny = false;
    var curList = $('#pin-sessions-list');
    Array.from(_pinExpiryBySession.entries()).forEach(function (entry) {
      var sid = entry[0], expMs = entry[1];
      if (expMs <= curNow + 50) {
        _pinExpiryBySession.delete(sid);
        expiredAny = true;
        if (curList && typeof curList.querySelectorAll === 'function') {
          Array.from(curList.querySelectorAll('.pin-session-card[data-pin-session-id]')).forEach(function (c) {
            if (c.getAttribute('data-pin-session-id') === sid) qhPurgeCardPinDom(c);
          });
        }
      }
    });
    qhUpdatePinCountdowns(curNow);
    qhSchedulePinExpirySweep(authEpoch, authGen);
    if (expiredAny && qhHomeAdmin() && canPerformProtectedAction() && _pinExpiryBySession.size === 0) {
      loadPairingSessions();
    }
  }, delayMs);
}

async function loadPairingSessions() {
  var reqSeq = ++_pairingSessionsReqSeq;
  var authEpoch = _authEpoch;
  var authGen = typeof AuthSession !== 'undefined' && AuthSession ? AuthSession.generation : 0;
  var listEl = $('#pin-sessions-list');
  if (!qhHomeAdmin() || !canPerformProtectedAction()) {
    qhClearPinExpiryTracking();
    if (listEl) qhLocaleText(listEl,'qh.compat.admin_help');
    return;
  }
  if (listEl && !listEl.querySelector('.pin-session-card')) {
    qhLocaleText(listEl,'common.loading');
  }

  try {
    var data = await MichiAPI.pairingSessions();
    if (reqSeq !== _pairingSessionsReqSeq || authEpoch !== _authEpoch || (typeof AuthSession !== 'undefined' && AuthSession && authGen !== AuthSession.generation) || !qhHomeAdmin()) return;
    var sessions = qhDeviceRows(data,'sessions');
    var seenPinValidation = new Set();
    for (var pi = 0; pi < sessions.length; pi++) {
      var vsid = typeof sessions[pi].session_id === 'string' ? sessions[pi].session_id.trim() : '';
      if (!vsid || seenPinValidation.has(vsid)) throw Error('Invalid or duplicate PIN session_id');
      seenPinValidation.add(vsid);
    }
    if (!listEl) {
      if (typeof _qhLinkPendingCounts !== 'undefined' && typeof qhUpdateLinkPendingSummary === 'function') {
        _qhLinkPendingCounts.pin = sessions.filter(function (s) { return s && s.status === 'pending'; }).length;
        qhUpdateLinkPendingSummary();
      }
      return;
    }

    var hasDom = typeof listEl.querySelectorAll === 'function' && typeof listEl.insertBefore === 'function' && typeof document !== 'undefined';
    var hadFocus = hasDom && typeof document.activeElement !== 'undefined' && typeof listEl.contains === 'function' && listEl.contains(document.activeElement);
    var canReconcile = hasDom;
    var activeFocus = hadFocus ? document.activeElement : null;
    if (hadFocus && sessions.length === 0 && typeof qhSelectLinkMethod === 'function') {
      qhSelectLinkMethod('pin');
    }
    if (typeof _qhLinkPendingCounts !== 'undefined' && typeof qhUpdateLinkPendingSummary === 'function') {
      _qhLinkPendingCounts.pin = sessions.filter(function (s) { return s && s.status === 'pending'; }).length;
      qhUpdateLinkPendingSummary();
    }

    if (sessions.length === 0) {
      qhClearPinExpiryTracking();
      qhLocaleValue(listEl,'');
      var empty = document.createElement('p');
      empty.className='qh-compat-empty';
      qhLocaleText(empty,'qh.compat.pin_empty');
      listEl.appendChild(empty);
      if (hadFocus) {
        var refBtn = $('#btn-pin-sessions-refresh');
        if (refBtn && refBtn.isConnected && !refBtn.disabled) refBtn.focus();
      }
      return;
    }

    var existingById = new Map();
    if (canReconcile) {
      Array.from(listEl.querySelectorAll('.pin-session-card[data-pin-session-id]')).forEach(function (el) {
        var sid = el.getAttribute('data-pin-session-id');
        if (sid && !existingById.has(sid)) existingById.set(sid, el);
      });
      Array.from(listEl.children).forEach(function (child) {
        if (!child.classList || !child.classList.contains('pin-session-card') || !child.getAttribute('data-pin-session-id')) {
          child.remove();
        }
      });
    } else {
      qhLocaleValue(listEl,'');
    }

    var seenIds = new Set();
    var cursor = canReconcile ? listEl.firstChild : null;
    var nextExpiryMap = new Map();
    var renderNow = Date.now();

    sessions.forEach(function (sess) {
      var sid = String(sess.session_id || '');
      var status = String(sess.status || 'unknown');
      var statusKey = qhEnumKey(status,{pending:'qh.job.pending',confirmed:'qh.compat.pin_confirmed',cancelled:'qh.job.cancelled',expired:'qh.compat.pin_expired',exhausted:'qh.diag.failed',failed:'qh.diag.failed'});
      var rem = typeof sess.expires_in_seconds === 'number' ? sess.expires_in_seconds : 0;
      var parsedExp = typeof sess.expires_at === 'string' ? Date.parse(sess.expires_at) : NaN;
      var expMs = renderNow + rem * 1000;
      if (Number.isFinite(parsedExp) && parsedExp > renderNow && parsedExp < expMs) expMs = parsedExp;
      var hasValidPin = status === 'pending' && /^[0-9]{6}$/.test(String(sess.pin)) && Number.isFinite(rem) && rem > 0;
      if (hasValidPin && sid) nextExpiryMap.set(sid, expMs);

      var card = (canReconcile && sid && !seenIds.has(sid)) ? existingById.get(sid) : null;
      if (sid) seenIds.add(sid);

      if (card) {
        var nameEl = card.querySelector('[data-qh-pin-name]');
        if (nameEl) { if (sess.device_name) qhLocaleValue(nameEl, String(sess.device_name)); else qhLocaleText(nameEl, 'qh.compat.device_generic'); }
        var stBadge = card.querySelector('[data-qh-pin-status]');
        if (stBadge) {
          stBadge.className = 'badge ' + (status === 'pending' ? 'beta' : (status === 'confirmed' ? 'stable' : 'disabled'));
          qhLocaleBind(stBadge, 'textContent', () => t(statusKey) + (statusKey === 'qh.service.unknown' && status !== 'unknown' ? ' (' + status + ')' : ''));
        }
        var meta1 = card.querySelector('.qh-pin-id');
        if (meta1) qhLocaleBind(meta1, 'textContent', () => t('qh.compat.pin_session') + ': ' + (sess.session_id || '--') + ' · Michi ID: ' + (sess.client_michi_id || '--'));
        var meta2 = card.querySelector('.qh-pin-meta');
        if (meta2) qhLocaleBind(meta2, 'textContent', () => t('qh.compat.pin_device_type', { type: sess.device_type || t('qh.service.unknown') }) + ' · IP: ' + (sess.source_ip || '--') + ' · ' + (status === 'pending' ? (t('qh.link.qr.remaining', { seconds: Math.max(0, rem) }) + ' · ' + t('qh.compat.pin_attempts', { attempts: sess.attempts_remaining ?? 0 })) : (t('qh.ui.status') + ': ' + t(statusKey) + (statusKey === 'qh.service.unknown' && status !== 'unknown' ? ' (' + status + ')' : ''))));
        var right = card.querySelector('.qh-pin-actions');
        if (right) {
          if (hasValidPin) {
            var existingPin = right.querySelector('.pin-code-display');
            var existingCancel = right.querySelector('[data-pin-cancel-session]');
            var existingCleared = right.querySelector('.qh-pin-cleared');
            if (existingCleared) existingCleared.remove();
            if (!existingPin) {
              existingPin = document.createElement('div');
              existingPin.className = 'pin-code-display';
              qhLocaleTextAttribute(existingPin, 'aria-label', 'qh.compat.pin_label');
              right.insertBefore(existingPin, existingCancel || null);
            }
            if (existingPin.textContent !== String(sess.pin)) existingPin.textContent = String(sess.pin);
            var existingCd = right.querySelector('.qh-pin-countdown');
            if (!existingCd) {
              existingCd = document.createElement('span');
              existingCd.className = 'badge beta qh-pin-countdown';
              existingCd.setAttribute('role', 'timer');
              existingCd.setAttribute('aria-live', 'off');
              right.insertBefore(existingCd, existingCancel || null);
            }
            existingCd.textContent = qhFormatPinCountdown(Math.max(0, (expMs - renderNow) / 1000));
            if (!existingCancel) {
              existingCancel = document.createElement('button');
              existingCancel.type = 'button';
              existingCancel.className = 'btn btn-sm btn-ghost';
              qhLocaleText(existingCancel, 'common.cancel');
              existingCancel.setAttribute('data-pin-cancel-session', sid);
              existingCancel.addEventListener('click', function () { cancelPairingSession(sid); });
              right.appendChild(existingCancel);
            }
          } else {
            var stalePin = right.querySelector('.pin-code-display');
            if (stalePin) stalePin.remove();
            var staleCd = right.querySelector('.qh-pin-countdown');
            if (staleCd) staleCd.remove();
            var staleCancel = right.querySelector('[data-pin-cancel-session]');
            if (staleCancel) staleCancel.remove();
            var clearedSpan = right.querySelector('.qh-pin-cleared');
            if (!clearedSpan) {
              clearedSpan = document.createElement('span');
              clearedSpan.className = 'qh-pin-cleared';
              right.appendChild(clearedSpan);
            }
            qhLocaleText(clearedSpan, 'qh.compat.pin_unavailable');
          }
        }
        if (card !== cursor) listEl.insertBefore(card, cursor);
        cursor = card.nextSibling;
        return;
      }

      card = document.createElement('div');
      card.className = 'pin-session-card';
      if (sid) card.setAttribute('data-pin-session-id', sid);

      var info = document.createElement('div');
      info.className='qh-pin-info';

      var title = document.createElement('div');
      title.className='qh-pin-title';
      var nameNode = document.createElement('span');
      nameNode.setAttribute('data-qh-pin-name', 'true');
      if(sess.device_name)nameNode.textContent=String(sess.device_name);else qhLocaleText(nameNode,'qh.compat.device_generic');title.appendChild(nameNode);title.appendChild(document.createTextNode(' '));

      var stBadgeNode = document.createElement('span');
      stBadgeNode.setAttribute('data-qh-pin-status', 'true');
      stBadgeNode.className = 'badge ' + (status === 'pending' ? 'beta' : (status === 'confirmed' ? 'stable' : 'disabled'));
      qhLocaleBind(stBadgeNode,'textContent',()=>t(statusKey)+(statusKey==='qh.service.unknown'&&status!=='unknown'?' ('+status+')':''));
      title.appendChild(stBadgeNode);

      var meta1Node = document.createElement('div');
      meta1Node.className='panel-mono qh-pin-id';
      qhLocaleBind(meta1Node,'textContent',()=>t('qh.compat.pin_session')+': '+(sess.session_id||'--')+' · Michi ID: '+(sess.client_michi_id||'--'));

      var meta2Node = document.createElement('div');
      meta2Node.className='qh-pin-meta';
      qhLocaleBind(meta2Node,'textContent',()=>t('qh.compat.pin_device_type',{type:sess.device_type||t('qh.service.unknown')})+' · IP: '+(sess.source_ip||'--')+' · '+(status==='pending'?(t('qh.link.qr.remaining',{seconds:Math.max(0,rem)})+' · '+t('qh.compat.pin_attempts',{attempts:sess.attempts_remaining??0})):(t('qh.ui.status')+': '+t(statusKey)+(statusKey==='qh.service.unknown'&&status!=='unknown'?' ('+status+')':''))));

      info.appendChild(title);
      info.appendChild(meta1Node);
      info.appendChild(meta2Node);
      card.appendChild(info);

      var rightNode = document.createElement('div');
      rightNode.className='qh-pin-actions';

      if (hasValidPin) {
        var pinBox = document.createElement('div');
        pinBox.className = 'pin-code-display';
        qhLocaleTextAttribute(pinBox,'aria-label','qh.compat.pin_label');
        pinBox.textContent = String(sess.pin);
        rightNode.appendChild(pinBox);

        var cdBadge = document.createElement('span');
        cdBadge.className = 'badge beta qh-pin-countdown';
        cdBadge.setAttribute('role', 'timer');
        cdBadge.setAttribute('aria-live', 'off');
        cdBadge.textContent = qhFormatPinCountdown(Math.max(0, (expMs - renderNow) / 1000));
        rightNode.appendChild(cdBadge);

        var cancelBtn = document.createElement('button');
        cancelBtn.type = 'button';
        cancelBtn.className = 'btn btn-sm btn-ghost';
        qhLocaleText(cancelBtn,'common.cancel');
        cancelBtn.setAttribute('data-pin-cancel-session', sid);
        cancelBtn.addEventListener('click', function () {
          cancelPairingSession(sid);
        });
        rightNode.appendChild(cancelBtn);
      } else {
        var cleared = document.createElement('span');
        cleared.className='qh-pin-cleared';
        qhLocaleText(cleared,'qh.compat.pin_unavailable');
        rightNode.appendChild(cleared);
      }

      card.appendChild(rightNode);
      if (canReconcile) {
        listEl.insertBefore(card, cursor);
        cursor = card.nextSibling;
      } else {
        listEl.appendChild(card);
      }
    });

    if (canReconcile) {
      existingById.forEach(function (el, id) {
        if (!seenIds.has(id) && el.parentNode === listEl) el.remove();
      });
      if (hadFocus && document.activeElement !== activeFocus) {
        if (activeFocus && activeFocus.isConnected && !activeFocus.disabled) activeFocus.focus();
        else {
          var fallbackPinBtn = $('#btn-pin-sessions-refresh');
          if (fallbackPinBtn && fallbackPinBtn.isConnected && !fallbackPinBtn.disabled) fallbackPinBtn.focus();
        }
      }
    }

    _pinExpiryBySession = nextExpiryMap;
    qhSchedulePinExpirySweep(authEpoch, authGen);
  } catch (err) {
    if (reqSeq !== _pairingSessionsReqSeq || authEpoch !== _authEpoch || (typeof AuthSession !== 'undefined' && AuthSession && authGen !== AuthSession.generation) || !qhHomeAdmin()) return;
    qhClearPinExpiryTracking();
    if (!listEl) return;
    qhLocaleValue(listEl,'');
    var banner = document.createElement('div');
    banner.className = 'pairing-banner pairing-banner--warn';
    if (err.code === 'TLS_REQUIRED' || (err.status === 403 && window.location.protocol !== 'https:')) {
      qhLocaleText(banner,'qh.compat.admin_help');
    } else if (err.code === 'TLS_NOT_CONFIGURED' || err.status === 503) {
      qhLocaleText(banner,'qh.compat.home_tls_setup');
    } else {
      banner.className = 'pairing-banner pairing-banner--error';
      qhLocaleText(banner,'qh.compat.pin_load_failed',{detail:String(err.message||err)});
    }
    listEl.appendChild(banner);
  }
}
window.loadPairingSessions = loadPairingSessions;

async function cancelPairingSession(sessionId) {
  const op=qhHomeMutationStart('pin',sessionId);if(!op)return;const current=op.current;++_pairingSessionsReqSeq;
  try {
    const receipt=await MichiAPI.cancelPairingSession(sessionId);if(!current())return;if(receipt?.status!=='cancelled'||receipt.session_id!==sessionId)throw Object.assign(Error('Unconfirmed operation'),{qhLocaleError:'qh.room.unconfirmed'});
    showToast(null,false,'qh.compat.pin_cancelled');
    await loadPairingSessions();
  } catch (err) {
    if(!current())return;
    if(err?.qhLocaleError==='qh.room.unconfirmed')showToast(null,true,'qh.room.unconfirmed');else showToast(null,true,'qh.compat.pin_cancel_failed',{detail:String(err.message||err)});
    if(current())await loadPairingSessions();
  }finally{op.release();}
}
window.cancelPairingSession = cancelPairingSession;

let qhCompatDiscoveryRead=0;
// A missing observation is not evidence of a disabled or idle publisher.
function qhCompatDiscoveryState(active,enabled,activeKey){
  if(active===true&&enabled!==false)return qhLocaleKey(activeKey);
  if(active===false&&enabled===true)return qhLocaleKey('qh.compat.discovery.enabled_idle');
  if(active===false&&enabled===false)return qhLocaleKey('qh.compat.discovery.disabled');
  return qhLocaleKey('qh.service.unknown');
}
function qhRenderCompatDiscovery(out,d){
  if(!out)return;
  if(!d||typeof d!=='object'||Array.isArray(d)||d.error)throw Error('Invalid discovery observation');
  const w=d.whisker||{},m=d.mdns||{};
  const key=name=>qhLocaleKey('qh.compat.discovery.'+name);
  const unknown=qhLocaleKey('qh.service.unknown');
  const string=v=>typeof v==='string'&&v.trim()?v:unknown;
  const port=v=>Number.isInteger(v)&&v>=1&&v<=65535?String(v):unknown;
  const count=v=>Number.isSafeInteger(v)&&v>=0?String(v):unknown;
  const addrs=Array.isArray(d.advertised_addresses)&&d.advertised_addresses.every(v=>typeof v==='string'&&v.trim())
    ? (d.advertised_addresses.length?d.advertised_addresses.join(', '):key('no_addresses')):unknown;
  const group=typeof w.multicast_group==='string'&&w.multicast_group.trim()?w.multicast_group:null;
  const multicast=group&&typeof port(w.multicast_port)==='string'?group+':'+w.multicast_port:unknown;
  const rows=[
    [key('readiness'),d.ready===true?key('ready'):d.ready===false?key('starting'):unknown],
    [key('http_port'),port(d.http_port)],
    ['TLS',d.tls_ready===true?qhLocaleKey('qh.compat.tls_ready'):d.tls_ready===false?qhLocaleKey('qh.link.tls.missing'):unknown],
    [key('tls_port'),port(d.tls_port)],
    ['Whisker UDP',qhCompatDiscoveryState(w.announcing,w.enabled,'qh.compat.discovery.announcing')],
    [key('multicast'),multicast],[key('announces_sent'),count(w.announces_sent)],
    ['mDNS',qhCompatDiscoveryState(m.publishing,m.enabled,'qh.compat.discovery.publishing')],
    [key('service_type'),string(m.service_type)],[key('hostname'),string(m.hostname)],
    [key('lan_ips'),addrs]
  ];
  if(typeof w.last_error==='string'&&w.last_error.trim())rows.push([key('whisker_error'),w.last_error]);
  if(typeof m.last_error==='string'&&m.last_error.trim())rows.push([key('mdns_error'),m.last_error]);
  if(Array.isArray(d.warnings))for(const msg of d.warnings)if(typeof msg==='string'&&msg.trim())rows.push([key('warning'),msg]);
  // Text nodes only: backend values, addresses and error details are never interpreted as HTML.
  qhLocaleValue(out,'');qhLinkRows(out,rows);
}
async function loadDiscoveryDiagnostics() {
  const epoch=AuthSession.generation,read=++qhCompatDiscoveryRead,current=()=>epoch===AuthSession.generation&&read===qhCompatDiscoveryRead;
  const out=$('#discovery-status-panel');qhLocaleText(out,'common.loading');
  if(out&&typeof out.closest==='function')out.closest('details')?.setAttribute('open','');
  try {
    const d=await MichiAPI.request('/api/v1/discovery/status',{cache:'no-store'});if(!current())return;
    qhRenderCompatDiscovery(out,d);
  }catch(_){if(current())qhLocaleText(out,'qh.compat.discovery.read_failed');}
}

async function testMichiLink(){
  if(!canPerformProtectedAction())return;
  const btn=$('#page-michilink button[data-qh-click="test-michi-link"]');if(btn?.disabled)return;
  const epoch=qhLibraryEpoch,read=qhBumpLinkTestRead(),current=()=>qhLinkCurrent(epoch)&&read===qhLinkTestRead;
  const results=$('#michilink-self-test-results'),summary=$('#qh-link-test-summary');if(btn)btn.disabled=true;
  qhLinkMessage(summary,'common.loading');if(results)results.replaceChildren();
  try{
    const [info,caps,test]=await Promise.allSettled([MichiAPI.serverInfo(),MichiAPI.capabilities(),MichiAPI.linkSelfTest()]);if(!current())return;
    const self=test.status==='fulfilled'?test.value:null;
    const checks=Array.isArray(self?.checks)?self.checks:[];
    const passed=info.status==='fulfilled'&&!!info.value&&!info.value.error&&caps.status==='fulfilled'&&!!caps.value&&!caps.value.error&&self?.status==='passed'&&checks.length>0&&checks.every(c=>c?.status==='passed');
    qhLinkMessage(summary,passed?'qh.link.test.passed':'qh.link.test.incomplete');
    const labels={server_identity:'qh.legacy.server_identity',pairing_registry:'qh.diag.pair_registry',receiver_manager:'qh.diag.receiver_manager',playback_engine:'qh.diag.playback_engine',token_store:'qh.diag.token_store',database:'qh.ui.database'};
    const states={passed:'qh.diag.passed',warning:'qh.diag.warning',failed:'qh.diag.failed'};
    qhLinkRows(results,checks.map(c=>[Object.hasOwn(labels,c?.name)?qhLocaleKey(labels[c.name]):String(c?.name||'—'),()=>t(qhEnumKey(c?.status,states))+(typeof c?.info==='string'&&c.info?' · '+c.info:'')]));
    if(results)results.closest('details')?.toggleAttribute('open',!passed);
  }catch(_){if(current())qhLinkMessage(summary,'common.error');}
  finally{if(current()&&btn)btn.disabled=false;}
}
// A chain verified by this server is not a verification of Android's live trust store.
function qhAircatSummaryKey(st){
  if(st.tls_configured===false)return st.tls_listener_ready===true?'qh.service.unknown':'qh.link.tls.missing';
  if(st.tls_configured!==true)return 'qh.service.unknown';
  if(st.tls_listener_ready===true)return 'qh.compat.tls_ready';
  if(st.tls_listener_ready===false)return 'qh.compat.aircat.listener_not_ready';
  return 'qh.link.tls.configured';
}
function qhAircatEvidenceKey(value,keys){return typeof value==='string'&&Object.hasOwn(keys,value)?keys[value]:'qh.service.unknown';}
let qhAircatRead=0;
async function loadAirCatStatus(){
  if(!canPerformProtectedAction())return;
  const epoch=qhLibraryEpoch,generation=AuthSession.generation,read=++qhAircatRead,current=()=>qhLinkCurrent(epoch)&&generation===AuthSession.generation&&read===qhAircatRead&&canPerformProtectedAction();
  const out=$('#aircat-status-panel'),summary=$('#qh-aircat-summary');qhLinkMessage(summary,'common.loading');qhLocaleValue(out,'');
  try{
    const st=await MichiAPI.aircatStatus();if(!current())return;
    if(!st||typeof st!=='object'||Array.isArray(st)||st.error||typeof st.tls_configured!=='boolean')throw Error('Unconfirmed TLS configuration');
    qhLinkMessage(summary,qhAircatSummaryKey(st));
    const unknown=qhLocaleKey('qh.service.unknown'),configured=st.tls_configured===true;
    const profiles={self_signed_verified:'qh.compat.aircat.cert_self_signed',self_issued_unverified:'qh.compat.aircat.cert_self_issued',ca_issued_chain_present:'qh.compat.aircat.cert_ca_chain',incomplete_chain:'qh.compat.aircat.cert_incomplete'};
    const trusts={not_verified:'qh.trust.unknown',verified_with_explicit_trust_roots:'qh.compat.aircat.trust_explicit',verification_failed:'qh.compat.aircat.trust_failed'};
    const text=v=>typeof v==='string'&&v.trim()?v:unknown;
    const profile=configured?qhLocaleKey(qhAircatEvidenceKey(st.certificate_profile,profiles)):unknown;
    const trust=configured?qhLocaleKey(qhAircatEvidenceKey(st.android_trust_verification_status,trusts)):unknown;
    let endpoint=unknown;if(configured&&typeof st.pinned_base_url==='string'){try{const url=new URL(st.pinned_base_url);if(url.protocol==='https:'&&url.host&&!url.username&&!url.password)endpoint=qhDeviceEndpoint(st.pinned_base_url);}catch(_){}}
    const chain=configured&&st.chain_cryptographically_verified===true?qhLocaleKey('qh.diag.passed'):unknown;
    const stats=st.stats||{},count=k=>Number.isSafeInteger(stats[k])&&stats[k]>=0?String(stats[k]):unknown;
    qhLinkRows(out,[[qhLocaleKey('qh.diag.protocol'),text(st.protocol)],[qhLocaleKey('qh.compat.certificate'),profile],[qhLocaleKey('qh.compat.aircat.chain'),chain],[qhLocaleKey('qh.compat.android_trust'),trust],[qhLocaleKey('qh.diag.pinned_url'),endpoint],['SPKI',configured?text(st.tls_spki_sha256):unknown],[qhLocaleKey('qh.diag.snapshots'),count('active_snapshots')],[qhLocaleKey('qh.diag.digests'),count('cached_digests')],[qhLocaleKey('qh.diag.cache_hits'),count('digest_cache_hits')],[qhLocaleKey('qh.diag.downloads'),count('downloads_started')],[qhLocaleKey('qh.diag.bytes'),count('bytes_served')],[qhLocaleKey('qh.diag.revocation_aborts'),count('midstream_revocations')]]);
  }catch(_){if(current()){qhLocaleValue(out,'');qhLinkMessage(summary,'common.error');}}
}
window.loadAirCatStatus=loadAirCatStatus;
// A view owns its confirmed rows. A new read temporarily disables actions;
// a failed or invalid read clears the projection rather than claiming current state.
const qhLinkDeviceViews=new WeakMap();
function qhLinkDeviceFocus(container){
  const refresh=$('#page-michilink button[data-qh-click="load-ecosystem-devices"]');
  if(refresh?.isConnected)refresh.focus();else{container.tabIndex=-1;container.focus();}
}
function qhLinkDeviceActionCurrent(container,view,entry){
  return qhLinkDeviceViews.get(container)===view&&view.ready&&view.read===qhLinkDevicesRead&&qhLinkCurrent(view.epoch)&&view.generation===AuthSession.generation&&container.isConnected&&entry.row.parentNode===container&&view.rows.get(entry.id)===entry&&entry.revoked===false&&entry.button?.isConnected&&!qhLinkRevocations.has(entry.id);
}
function qhLinkDeviceBusy(container,view,busy){
  view.ready=!busy;container.setAttribute('aria-busy',String(busy));
  if(busy){if(!view.loading){view.loading=qhLocaleNode('p','meta','common.loading');container.prepend(view.loading);}}
  else if(view.loading){view.loading.remove();view.loading=null;}
  for(const entry of view.rows.values())if(entry.button){if(busy)entry.button.setAttribute('aria-disabled','true');else entry.button.removeAttribute('aria-disabled');}
}
function qhLinkDeviceRow(id){
  const row=document.createElement('div');row.className='chain-item qh-link-device';
  const info=document.createElement('div');info.className='info';
  const title=document.createElement('strong'),state=document.createElement('div');state.className='meta';info.append(title,state);row.append(info);
  return {id,row,title,state,button:null,name:'',revoked:null,key:null,revision:0};
}
function qhLinkDeviceUpdate(container,view,entry,d){
  const name=typeof d.alias==='string'?d.alias:'',revoked=d.revoked===true?true:d.revoked===false?false:null;
  if(entry.name!==name||entry.revoked!==revoked)++entry.revision;
  entry.name=name;entry.revoked=revoked;
  const label=entry.name||'—';if(entry.title.textContent!==label)entry.title.textContent=label;
  const key=d.revoked===true?'qh.link.device.revoked':d.revoked!==false?'qh.link.device.unknown':d.online===true?'qh.link.device.recent':'qh.link.device.not_recent';
  if(entry.key!==key||entry.state.textContent!==t(key)){entry.key=key;qhLocaleText(entry.state,key);}
  if(d.revoked===false){
    if(!entry.button){const btn=document.createElement('button');btn.type='button';btn.className='btn btn-ghost';btn.dataset.qhAction='michilink.device_revoke';btn.dataset.i18n='qh.link.revoke';btn.textContent=t('qh.link.revoke');entry.button=btn;btn.addEventListener('click',()=>{if(entry.button===btn&&qhLinkDeviceActionCurrent(container,view,entry))revokeDevice(entry.id,entry.name);});entry.row.append(btn);}
    else if(entry.button.textContent!==t('qh.link.revoke'))entry.button.textContent=t('qh.link.revoke');
  }else if(entry.button){entry.button.remove();entry.button=null;}
}
async function loadEcosystemDevices(){
  if(AuthSession.state!=='authenticated')return;
  const epoch=qhLibraryEpoch,generation=AuthSession.generation,read=qhBumpLinkDevicesRead();
  const container=$('#ecosystem-devices');if(!container)return;
  let view=qhLinkDeviceViews.get(container);
  if(!view||view.epoch!==epoch||view.generation!==generation||[...view.rows.values()].some(e=>e.row.parentNode!==container)){
    view={epoch,generation,read,ready:false,rows:new Map(),loading:null};qhLinkDeviceViews.set(container,view);qhLocaleValue(container,'');
  }
  view.read=read;const current=()=>qhLinkCurrent(epoch)&&generation===AuthSession.generation&&read===qhLinkDevicesRead&&qhLinkDeviceViews.get(container)===view&&container.isConnected;
  if(!view.rows.size){container.replaceChildren();view.loading=null;}
  qhLinkDeviceBusy(container,view,true);
  try{
    const raw=await MichiAPI.linkDevices();if(!current())return;
    if(!Array.isArray(raw?.devices)||raw.devices.some(d=>!qhValidTrackId(d?.device_id))||new Set(raw.devices.map(d=>d.device_id.toLowerCase())).size!==raw.devices.length)throw Error('Unconfirmed devices');
    const focus=document.activeElement,hadFocus=container.contains(focus);
    if(!raw.devices.length){view.rows.clear();qhLinkDeviceBusy(container,view,false);renderEmpty(container,fluentIcon('devices'),t('empty.no_devices'),'','empty.no_devices');if(hadFocus)qhLinkDeviceFocus(container);return;}
    const ids=new Set(raw.devices.map(d=>d.device_id));
    for(const [id,entry] of view.rows)if(!ids.has(id)){entry.row.remove();view.rows.delete(id);}
    qhLinkDeviceBusy(container,view,false);
    let cursor=container.firstChild;
    for(const d of raw.devices){let entry=view.rows.get(d.device_id);if(!entry){entry=qhLinkDeviceRow(d.device_id);view.rows.set(d.device_id,entry);}qhLinkDeviceUpdate(container,view,entry,d);if(entry.row!==cursor)container.insertBefore(entry.row,cursor);cursor=entry.row.nextSibling;}
    if(hadFocus&&document.activeElement!==focus){if(focus.isConnected)focus.focus();else qhLinkDeviceFocus(container);}
  }catch(_){if(current()){
    const hadFocus=container.contains(document.activeElement);view.ready=false;view.rows.clear();view.loading=null;container.setAttribute('aria-busy','false');container.replaceChildren(qhLocaleNode('p','','common.error'));const btn=document.createElement('button');btn.type='button';btn.className='btn btn-ghost';btn.dataset.i18n='common.retry';btn.textContent=t('common.retry');btn.addEventListener('click',()=>{if(current()&&btn.parentNode===container)loadEcosystemDevices();});container.append(btn);if(hadFocus)btn.focus();
  }}
}
async function revokeDevice(deviceId,name){
  if(!canPerformProtectedAction()||!qhValidTrackId(deviceId)||qhLinkRevocations.has(deviceId))return;
  const container=$('#ecosystem-devices'),view=container&&qhLinkDeviceViews.get(container),entry=view?.rows.get(deviceId);
  if(!entry||!qhLinkDeviceActionCurrent(container,view,entry))return;
  const epoch=qhLibraryEpoch,generation=AuthSession.generation,revision=entry.revision,session=()=>qhLinkCurrent(epoch)&&AuthSession.generation===generation;
  showModal(()=>t('qh.link.revoke'),()=>t('qh.link.revoke.help')+' '+(name||''),()=>t('qh.link.revoke'),async()=>{
    if(!session())return;
    if(entry.revision!==revision||!qhLinkDeviceActionCurrent(container,view,entry)){showToast(t('qh.room.unconfirmed'),true,'qh.room.unconfirmed');return;}
    qhLinkRevocations.add(deviceId);
    try{const reply=await MichiAPI.revokeLinkDevice(deviceId);if(!session())return;if(reply?.status!=='revoked')throw Error('Unconfirmed revocation');showToast(t('toast.saved'),false,'toast.saved');await loadEcosystemDevices();}
    catch(_){if(session())showToast(t('common.error'),true,'common.error');}finally{if(session())qhLinkRevocations.delete(deviceId);}
  });
}

// ── QR Pairing ───────────────────────────────────────────────────
var _qrCode = null;
var _qrExpiresAt = null;
var _qrTimer = null;
var _qrState = 'IDLE';
let qhQrGeneration=0,qhQrPolling=false;
function qhQrCurrent(g){return g===qhQrGeneration&&AuthSession.state==='authenticated';}
function qhQrState(state){
  _qrState=state;
  const msg=$('#qr-countdown'),button=$('#qh-qr-generate'),container=$('#qr-code-container'),image=$('#qr-svg'),connected=$('#qr-connected');
  if(msg){msg.textContent=t('qh.link.qr.'+state.toLowerCase());msg.dataset.state=state;}
  if(button){button.disabled=state==='GENERATING'||state==='WAITING_FOR_SCAN'||AuthSession.state!=='authenticated';}
  if(container)container.classList.remove('hidden');
  if(connected)connected.classList.toggle('hidden',state!=='CLAIMED');
  if(state!=='WAITING_FOR_SCAN'){
    if(image)image.replaceChildren();if(_qrTimer!==null)clearInterval(_qrTimer);_qrTimer=null;
    _qrCode=null;_qrExpiresAt=null;
  }
}
async function generateQR(){
  if(!canPerformProtectedAction()||['GENERATING','WAITING_FOR_SCAN'].includes(_qrState))return;
  const legacyDetails=$('#qh-legacy-compat-details');if(legacyDetails)legacyDetails.open=true;
  const g=++qhQrGeneration;qhQrPolling=false;qhQrState('GENERATING');
  try{
    const resp=await MichiAPI.qrPair(window.location.origin);if(!qhQrCurrent(g))return;
    const expires=Date.parse(resp?.expires_at);
    if(!qhValidTrackId(resp?.qr_code)||!Number.isFinite(expires)||resp.svg_url!=='/api/v1/pair/qr/'+resp.qr_code+'/svg')throw Error('Invalid QR response');
    if(expires<=Date.now()){qhQrState('EXPIRED');return;}
    _qrCode=resp.qr_code;_qrExpiresAt=new Date(expires);qhQrState('WAITING_FOR_SCAN');renderQR(resp);pollQRStatus();
  }catch(_){if(qhQrCurrent(g))qhQrState('ERROR');}
}
function renderQR(resp){
  const el=$('#qr-svg');if(!el)return;
  const g=qhQrGeneration,img=document.createElement('img');qhLocaleBind(img,'alt',()=>t('qh.link.qr.image'));img.src=resp.svg_url;img.referrerPolicy='no-referrer';
  img.addEventListener('error',()=>{if(qhQrCurrent(g)&&_qrState==='WAITING_FOR_SCAN')qhQrState('ERROR');});
  el.replaceChildren(img);updateQRCountdown();
}
function updateQRCountdown(){
  if(_qrState!=='WAITING_FOR_SCAN'||!_qrExpiresAt)return;
  const diff=Math.ceil((_qrExpiresAt-Date.now())/1000);if(diff<=0){qhQrState('EXPIRED');return;}
  const el=$('#qr-countdown');if(el){el.textContent=t('qh.link.qr.remaining',{seconds:diff});el.dataset.state='WAITING_FOR_SCAN';}
}
function pollQRStatus(){
  if(_qrTimer!==null)clearInterval(_qrTimer);
  const g=qhQrGeneration;
  _qrTimer=setInterval(async()=>{
    if(!qhQrCurrent(g)||_qrState!=='WAITING_FOR_SCAN')return;
    updateQRCountdown();if(_qrState!=='WAITING_FOR_SCAN'||qhQrPolling)return;
    const code=_qrCode;qhQrPolling=true;
    try{
      const st=await MichiAPI.qrStatus(code);
      if(!qhQrCurrent(g)||_qrState!=='WAITING_FOR_SCAN'||code!==_qrCode)return;
      if(st?.qr_code!==code)throw Error('QR mismatch');
      if(st.status==='expired'&&st.claimed===false){qhQrState('EXPIRED');return;}
      if(st.status==='claimed'&&st.claimed===true){qhQrState('CLAIMED');loadEcosystemDevices();return;}
      if(st.status!=='waiting_for_scan'||st.claimed!==false)throw Error('Unknown QR state');
    }catch(_){if(qhQrCurrent(g)&&_qrState==='WAITING_FOR_SCAN')qhQrState('ERROR');}
    finally{if(qhQrCurrent(g))qhQrPolling=false;}
  },1500);
}
function resetQR(){++qhQrGeneration;qhQrPolling=false;qhQrState('IDLE');}

function updateServerUrlDisplay() {
  const inp = $('#server-url-input');
  if (!inp) return;
  inp.value = window.location.origin;
}

async function copyServerUrl() {
  const inp=$('#server-url-input');if(!inp)return false;
  if(!inp.value)updateServerUrlDisplay();
  const generation=AuthSession.generation,value=inp.value;
  const current=()=>generation===AuthSession.generation&&inp.isConnected&&inp.value===value;
  let copied=false;
  try{if(!navigator.clipboard?.writeText)throw Error('Clipboard unavailable');await navigator.clipboard.writeText(value);copied=true;}
  catch(_){
    if(!current())return false;
    try{const focus=document.activeElement;inp.select();copied=document.execCommand('copy')===true;if(focus?.isConnected)focus.focus();}catch(_){copied=false;}
  }
  if(!current())return false;
  const key=copied?'toast.copied':'common.error';showToast(t(key),!copied,key);return copied;
}

// Session reset boundary; called synchronously after generation invalidation where applicable.
function qhInvalidateLinkReads(){
  _pairingSessionsReqSeq += 1;
  qhResetHomeEnrollmentsSeq();
}

// Session reset boundary; called synchronously after generation invalidation where applicable.
function qhResetLinkReads(){
  ++qhAircatRead;
  qhResetLinkTestCounters();
}

// Session reset boundary; called synchronously after generation invalidation where applicable.
function qhResetLinkPresentation(){
  for(const id of ['#ecosystem-devices','#michilink-self-test-results','#qh-link-test-summary','#aircat-status-panel','#qh-aircat-summary','#qh-transfer-summary-strip','#qh-transfer-session-result','#qh-transfer-sessions-list','#qh-transfer-sync-list']){const el=$(id);if(el)qhLocaleValue(el,'');}
  const devices=$('#ecosystem-devices');if(devices){qhLinkDeviceViews.delete(devices);devices.removeAttribute('aria-busy');}
  const linkTest=$('#page-michilink button[data-qh-click="test-michi-link"]');if(linkTest)linkTest.disabled=false;
}

// Session reset boundary; called synchronously after generation invalidation where applicable.
function qhResetHomePresentation(){
  qhClearPinExpiryTracking();
  _qhLinkPendingCounts.home = 0; _qhLinkPendingCounts.pin = 0;
  if (typeof qhUpdateLinkStepper === 'function') qhUpdateLinkStepper({ activeCount: 0 });
  qhUpdateLinkPendingSummary();
  if (typeof closeHomeEnrollmentQr === 'function') {
    closeHomeEnrollmentQr();qhHomeMutations.clear();setHomePairingDiagnostic(null,'');setHomeEnrollmentFeedback(null,'');
  }
  for(const id of ['#michilink-home-roster-list','#discovery-status-panel']){const el=$(id);if(el)qhLocaleValue(el,'');}
  var pinListEl = $('#pin-sessions-list');
  if (pinListEl) {
    qhLocaleText(pinListEl,'qh.compat.admin_help');
  }
  var pendingListEl = $('#home-pending-enrollments-list');
  if (pendingListEl) {
    qhLocaleText(pendingListEl,'qh.compat.admin_help');
  }
}
