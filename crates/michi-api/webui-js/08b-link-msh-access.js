
// ── MSH Granular Access Grants, Requests, Diff Preview & Transfers (R3-D04 / R4-D06 / R4-D07 / CL03 / CL04) ──
// Single-owner module using ONLY the 5 canonical presets and exact scope registry
// from crates/michi-api/src/access.rs (`library_only`, `music_control`, `playlist_collab`,
// `transfers`, `limited_manage`) plus real CAS expected_revision, draft-preserving 409
// conflict recovery, subset approval, and real Operational Transfer & Activity Center.
const QH_MSH_CANONICAL_PRESETS = [
  'library_only',
  'music_control',
  'playlist_collab',
  'transfers',
  'limited_manage',
];

// Exact mirror of crates/michi-api/src/access.rs::PresetProfile::expand_scopes()
const QH_MSH_PRESET_SCOPES = Object.freeze({
  library_only: ['hub.read', 'catalog.read', 'playlist.read', 'playback.read'],
  music_control: ['hub.read', 'catalog.read', 'playlist.read', 'playback.read', 'playback.control', 'queue.write', 'output.read', 'output.control'],
  playlist_collab: ['hub.read', 'catalog.read', 'playlist.read', 'playlist.write', 'playback.read'],
  transfers: ['hub.read', 'catalog.read', 'playlist.read', 'aircat.pull', 'aircat.push', 'sync.read', 'sync.write'],
  limited_manage: ['hub.read', 'catalog.read', 'playlist.read', 'playback.read', 'output.read', 'output.control', 'rooms.manage', 'library.maintenance', 'settings.read', 'settings.write.safe'],
});

const QH_MSH_POLICY_KEYS = [
  'remote_control_enabled',
  'remote_catalog_enabled',
  'aircat_pull_enabled',
  'aircat_push_enabled',
  'sync_delegation_enabled',
  'safe_settings_delegation_enabled',
];

// Preserves operator draft preset selections across 409 GRANT_REVISION_CONFLICT reloads, scoped by AuthSession.generation
const _qhGrantDrafts = new Map();
let _qhCachedTransferRoots = [];
let _qhSelectedTransferId = null;

function qhGrantDraftKey(pid) {
  return String(typeof AuthSession !== 'undefined' && AuthSession ? AuthSession.generation : 0) + ':' + String(pid || '');
}

function qhPruneStaleGrantDrafts() {
  var prefix = String(typeof AuthSession !== 'undefined' && AuthSession ? AuthSession.generation : 0) + ':';
  Array.from(_qhGrantDrafts.keys()).forEach(function (k) {
    if (!k.startsWith(prefix)) _qhGrantDrafts.delete(k);
  });
}

function qhScopePolicyKey(scope) {
  var s = String(scope || '');
  if (s === 'catalog.read' || s === 'playlist.read' || s === 'playlist.write') return 'remote_catalog_enabled';
  if (s === 'playback.control' || s === 'queue.write' || s === 'output.control' || s === 'rooms.manage') return 'remote_control_enabled';
  if (s === 'aircat.pull') return 'aircat_pull_enabled';
  if (s === 'aircat.push') return 'aircat_push_enabled';
  if (s === 'sync.read' || s === 'sync.write') return 'sync_delegation_enabled';
  if (s === 'settings.write.safe') return 'safe_settings_delegation_enabled';
  return null;
}

function qhTransferProgressEl(s) {
  var wrap = document.createElement('div');
  wrap.className = 'qh-transfer-progress';
  wrap.setAttribute('role', 'progressbar');
  var pct = 0;
  var mod = '';
  if (s.is_published) {
    pct = 100;
    mod = 'qh-transfer-progress__fill--ok';
  } else if (s.upper === 'FAILED' || s.upper === 'CANCELLED') {
    pct = s.declared_size_bytes > 0 && s.received_bytes !== null
      ? Math.max(4, Math.min(100, Math.round((s.received_bytes / s.declared_size_bytes) * 100)))
      : 100;
    mod = 'qh-transfer-progress__fill--err';
  } else if (s.can_retry || s.upper === 'IMPORT_PENDING' || s.upper === 'VERIFIED') {
    pct = 92;
    mod = 'qh-transfer-progress__fill--warn';
  } else if (s.declared_size_bytes > 0 && s.received_bytes !== null) {
    pct = Math.max(4, Math.min(92, Math.round((s.received_bytes / s.declared_size_bytes) * 100)));
  } else if (s.upper === 'ADMITTED' || s.upper === 'PROPOSED') {
    pct = 10;
  }
  wrap.setAttribute('aria-valuemin', '0');
  wrap.setAttribute('aria-valuemax', '100');
  wrap.setAttribute('aria-valuenow', String(pct));
  var fill = document.createElement('div');
  fill.className = 'qh-transfer-progress__fill' + (mod ? ' ' + mod : '');
  fill.style.width = pct + '%';
  wrap.appendChild(fill);
  return wrap;
}

function qhInferCredentialKindKey(g) {
  var kind = String(g && (g.credential_kind || g.auth_kind) || '').toLowerCase();
  var pid = String(g && g.principal_id || '').toLowerCase();
  if (kind.includes('home') || pid.startsWith('home:')) return 'qh.access.cred_home';
  if (kind.includes('pin') || pid.startsWith('pin:') || pid.startsWith('device:')) return 'qh.access.cred_pin';
  return 'qh.access.cred_legacy';
}

function qhGroupScopesByDomain(scopes) {
  var groups = { library: [], playback: [], playlists: [], transfers: [], admin: [] };
  (Array.isArray(scopes) ? scopes : []).forEach(function (s) {
    var str = String(s || '');
    if (str.startsWith('catalog.') || str.startsWith('stream.') || str.startsWith('library.')) groups.library.push(str);
    else if (str.startsWith('playback.') || str.startsWith('queue.') || str.startsWith('output.') || str.startsWith('rooms.')) groups.playback.push(str);
    else if (str.startsWith('playlist')) groups.playlists.push(str);
    else if (str.startsWith('aircat.') || str.startsWith('sync.') || str.startsWith('transfer')) groups.transfers.push(str);
    else if (str) groups.admin.push(str);
  });
  return groups;
}

function qhFormatScopeDiff(oldPreset, newPreset, currentScopes) {
  var before = new Set(Array.isArray(currentScopes) && currentScopes.length ? currentScopes : (QH_MSH_PRESET_SCOPES[oldPreset] || []));
  var after = new Set(QH_MSH_PRESET_SCOPES[newPreset] || []);
  var added = [], removed = [];
  after.forEach(function (s) { if (!before.has(s)) added.push('+' + s); });
  before.forEach(function (s) { if (!after.has(s)) removed.push('-' + s); });
  return { added: added, removed: removed };
}

function qhFormatResourceSummary(resources) {
  if (!resources || typeof resources !== 'object') return '';
  var parts = [];
  Object.keys(resources).forEach(function (k) {
    var v = resources[k];
    if (Array.isArray(v) && v.length) parts.push(k + '=' + v.join(','));
    else if (typeof v === 'string' && v.trim()) parts.push(k + '=' + v.trim());
  });
  return parts.join(' · ');
}

function qhRenderGrantDiff(diffBox, oldPreset, selectedPreset, currentScopes) {
  if (!selectedPreset || selectedPreset === oldPreset) {
    diffBox.classList.add('hidden');
    diffBox.textContent = '';
    return;
  }
  var d = qhFormatScopeDiff(oldPreset, selectedPreset, currentScopes);
  var parts = [t('qh.access.preview_changes') + ': ' + (oldPreset || 'custom') + ' -> ' + selectedPreset];
  if (d.added.length) parts.push(d.added.join(' '));
  if (d.removed.length) parts.push(d.removed.join(' '));
  diffBox.textContent = parts.join(' · ');
  diffBox.classList.remove('hidden');
}

async function loadMshAccessGrants() {
  var container = $('#msh-access-grants-list');
  if (!container) return;
  if (AuthSession.state !== 'authenticated') {
    _qhGrantDrafts.clear();
    container.textContent = '';
    var p = document.createElement('p');
    p.className = 'qh-muted-help';
    p.dataset.i18n = 'qh.compat.admin_help';
    p.textContent = t('qh.compat.admin_help');
    container.appendChild(p);
    return;
  }
  var authGen = AuthSession.generation;
  var prevFocusKey = document.activeElement?.dataset?.qhMshFocus || null;
  var prevScrollTop = container.scrollTop;
  try {
    var results = await Promise.allSettled([
      MichiAPI.listAccessGrants(),
      MichiAPI.listAccessRequests(),
      MichiAPI.getAccessPolicies(),
    ]);
    if (authGen !== AuthSession.generation) return;
    if (results[0].status !== 'fulfilled') throw results[0].reason;

    var grantsResp = results[0].value;
    var reqResp = results[1].status === 'fulfilled' ? results[1].value : null;
    var polResp = results[2].status === 'fulfilled' ? results[2].value : null;

    var grants = Array.isArray(grantsResp && grantsResp.grants) ? grantsResp.grants : [];
    qhPruneStaleGrantDrafts();
    var requests = Array.isArray(reqResp && reqResp.requests)
      ? reqResp.requests.filter(function (r) { return r && r.status === 'pending'; })
      : [];
    var policies = polResp && polResp.policies && typeof polResp.policies === 'object' ? polResp.policies : null;

    container.textContent = '';

    var conflictBanner = document.createElement('div');
    conflictBanner.id = 'qh-msh-conflict-banner';
    conflictBanner.className = 'pairing-banner pairing-banner--warn hidden';
    conflictBanner.setAttribute('role', 'alert');
    container.appendChild(conflictBanner);

    function showConflictBanner(focusKeyAfterReload) {
      conflictBanner.textContent = '';
      var msg = document.createElement('span');
      msg.textContent = t('qh.access.conflict');
      var reload = document.createElement('button');
      reload.type = 'button';
      reload.id = 'qh-msh-conflict-reload-btn';
      reload.className = 'btn btn-sm btn-ghost';
      reload.textContent = t('qh.access.reload_latest');
      reload.addEventListener('click', async function () {
        await loadMshAccessGrants();
        if (focusKeyAfterReload) {
          var targetEl = container.querySelector('[data-qh-msh-focus="' + CSS.escape(focusKeyAfterReload) + '"]');
          if (targetEl && !targetEl.disabled) targetEl.focus();
        }
      });
      conflictBanner.appendChild(msg);
      conflictBanner.appendChild(reload);
      conflictBanner.classList.remove('hidden');
      reload.focus();
    }

    // 1. Global Hub Policies (R3-B01)
    if (policies) {
      var polBox = document.createElement('div');
      polBox.className = 'qh-msh-policies-group';
      polBox.dataset.qhMshSection = 'policies';
      QH_MSH_POLICY_KEYS.forEach(function (polKey) {
        if (typeof policies[polKey] !== 'boolean') return;
        var row = document.createElement('div');
        row.className = 'device-card qh-policy-row';
        var info = document.createElement('div');
        info.className = 'device-card__info';
        var label = document.createElement('div');
        label.className = 'device-card__name panel-mono';
        label.textContent = polKey;
        info.appendChild(label);
        var btn = document.createElement('button');
        btn.type = 'button';
        btn.className = 'btn btn-sm ' + (policies[polKey] ? 'btn-primary' : 'btn-ghost');
        btn.setAttribute('aria-pressed', String(policies[polKey]));
        btn.dataset.qhMshFocus = 'policy:' + polKey;
        btn.textContent = policies[polKey] ? t('qh.ui.enabled') : t('qh.ui.disabled');
        btn.addEventListener('click', async function () {
          if (!canPerformProtectedAction()) return;
          try {
            var body = {};
            body[polKey] = !policies[polKey];
            await MichiAPI.updateAccessPolicies(body);
            loadMshAccessGrants();
          } catch (err) {
            showToast(qhCompatDetail(err), true);
          }
        });
        row.appendChild(info);
        row.appendChild(btn);
        polBox.appendChild(row);
      });
      container.appendChild(polBox);
    }

    // 2. Pending Access Requests with Subset Scope Approval (R3-B03 / R4-D06 / CL03)
    if (requests.length) {
      var reqBox = document.createElement('div');
      reqBox.className = 'qh-msh-requests-group';
      reqBox.dataset.qhMshSection = 'requests';
      requests.forEach(function (req) {
        var card = document.createElement('div');
        card.className = 'device-card qh-request-row';
        card.dataset.requestId = String(req.request_id || '');
        var info = document.createElement('div');
        info.className = 'device-card__info';
        var title = document.createElement('div');
        title.className = 'device-card__name panel-mono';
        title.textContent = String(req.principal_id || 'principal');
        var meta = document.createElement('div');
        meta.className = 'device-card__meta';
        var reqScopes = Array.isArray(req.requested_scopes) ? req.requested_scopes : [];
        meta.textContent = reqScopes.join(', ') + (req.reason ? ' · ' + String(req.reason) : '');
        info.appendChild(title);
        info.appendChild(meta);

        // Subset scope checkboxes
        var checkboxes = [];
        if (reqScopes.length) {
          var scopeList = document.createElement('div');
          scopeList.className = 'qh-scope-checklist';
          reqScopes.forEach(function (sc) {
            var lbl = document.createElement('label');
            lbl.className = 'qh-scope-check';
            var cb = document.createElement('input');
            cb.type = 'checkbox';
            cb.checked = true;
            cb.value = String(sc);
            cb.className = 'qh-checkbox';
            var span = document.createElement('span');
            span.className = 'panel-mono';
            span.textContent = String(sc);
            lbl.appendChild(cb);
            lbl.appendChild(span);
            scopeList.appendChild(lbl);
            checkboxes.push(cb);
          });
          info.appendChild(scopeList);
        }

        var actions = document.createElement('div');
        actions.className = 'device-card__actions';
        var approveBtn = document.createElement('button');
        approveBtn.type = 'button';
        approveBtn.className = 'btn btn-sm btn-ghost';
        approveBtn.dataset.qhMshFocus = 'req-approve:' + String(req.request_id || '');
        approveBtn.textContent = t('qh.access.approve_selected');
        approveBtn.addEventListener('click', async function () {
          if (!canPerformProtectedAction()) return;
          var selected = checkboxes.length
            ? checkboxes.filter(function (c) { return c.checked; }).map(function (c) { return c.value; })
            : reqScopes;
          try {
            await MichiAPI.approveAccessRequest(req.request_id, { scopes: selected });
            loadMshAccessGrants();
          } catch (err) {
            if (err && err.status === 409) showConflictBanner(approveBtn.dataset.qhMshFocus);
            showToast(qhCompatDetail(err), true);
          }
        });
        var rejectBtn = document.createElement('button');
        rejectBtn.type = 'button';
        rejectBtn.className = 'btn btn-sm btn-danger';
        rejectBtn.dataset.qhMshFocus = 'req-reject:' + String(req.request_id || '');
        rejectBtn.textContent = t('common.cancel');
        rejectBtn.addEventListener('click', async function () {
          if (!canPerformProtectedAction()) return;
          try {
            await MichiAPI.rejectAccessRequest(req.request_id);
            loadMshAccessGrants();
          } catch (err) {
            showToast(qhCompatDetail(err), true);
          }
        });
        actions.appendChild(approveBtn);
        actions.appendChild(rejectBtn);
        card.appendChild(info);
        card.appendChild(actions);
        reqBox.appendChild(card);
      });
      container.appendChild(reqBox);
    }

    // 3. Active & Revoked Device Access Grants with Grouped Scopes, Resource Restrictions, Draft-Preserving CAS & Diff Preview (R4-D06 / CL03)
    if (!grants.length) {
      var empty = document.createElement('p');
      empty.className = 'qh-muted-help';
      empty.dataset.i18n = 'qh.device.roster_empty';
      empty.textContent = t('qh.device.roster_empty');
      container.appendChild(empty);
    } else {
      grants.forEach(function (g) {
        var pid = String(g.principal_id || '');
        var card = document.createElement('div');
        card.className = 'device-card qh-grant-row';
        card.dataset.principalId = pid;

        var info = document.createElement('div');
        info.className = 'device-card__info';
        var title = document.createElement('div');
        title.className = 'device-card__name';
        title.textContent = (g.device_name || pid || 'device') + ' [' + (g.preset_profile || 'custom') + ']';
        var credBadge = document.createElement('span');
        credBadge.className = 'badge ' + (g.revoked_at ? 'error' : 'format') + ' qh-cred-badge';
        credBadge.textContent = t(qhInferCredentialKindKey(g));
        title.appendChild(document.createTextNode(' '));
        title.appendChild(credBadge);

        var meta = document.createElement('div');
        meta.className = 'device-card__meta panel-mono';
        var revNum = Number.isInteger(g.grant_revision) ? g.grant_revision : 0;
        var stateLabel = g.revoked_at ? 'revoked' : 'active';
        var resSummary = qhFormatResourceSummary(g.resources);
        meta.textContent = pid + ' · rev ' + String(revNum) + ' · ' + stateLabel + (resSummary ? ' · ' + resSummary : '');
        info.appendChild(title);
        info.appendChild(meta);

        // Effective scopes grouped by domain
        var effScopes = Array.isArray(g.scopes) && g.scopes.length ? g.scopes : (QH_MSH_PRESET_SCOPES[g.preset_profile] || []);
        var grouped = qhGroupScopesByDomain(effScopes);
        var scopeWrap = document.createElement('div');
        scopeWrap.className = 'qh-scope-domains';
        var domainLabels = {
          library: 'qh.access.domain_library',
          playback: 'qh.access.domain_playback',
          playlists: 'qh.access.domain_playlists',
          transfers: 'qh.access.domain_transfers',
          admin: 'qh.access.domain_admin',
        };
        Object.keys(grouped).forEach(function (dom) {
          if (!grouped[dom].length) return;
          var blockedBy = [];
          if (policies) {
            grouped[dom].forEach(function (sc) {
              var pk = qhScopePolicyKey(sc);
              if (pk && policies[pk] === false && !blockedBy.includes(pk)) blockedBy.push(pk);
            });
          }
          var chip = document.createElement('span');
          chip.className = 'qh-scope-domain-chip' + (blockedBy.length ? ' qh-scope-domain-chip--blocked' : '');
          chip.textContent = t(domainLabels[dom] || 'qh.access.domain_admin') + ': ' + grouped[dom].join(', ') + (blockedBy.length ? ' [' + t('qh.ui.disabled') + ']' : '');
          if (blockedBy.length) chip.title = blockedBy.join(', ') + ' = false';
          scopeWrap.appendChild(chip);
        });
        if (scopeWrap.children.length) info.appendChild(scopeWrap);

        var diffBox = document.createElement('div');
        diffBox.className = 'qh-grant-diff hidden';
        diffBox.setAttribute('aria-live', 'polite');
        info.appendChild(diffBox);

        var actions = document.createElement('div');
        actions.className = 'device-card__actions';
        var select = document.createElement('select');
        select.className = 'panel-select panel-select--sm';
        select.setAttribute('aria-label', pid || 'preset');
        select.dataset.qhMshFocus = 'grant-select:' + pid;
        var draftKey = qhGrantDraftKey(pid);
        var savedDraft = _qhGrantDrafts.get(draftKey);
        var initialPreset = savedDraft && QH_MSH_CANONICAL_PRESETS.includes(savedDraft) ? savedDraft : (g.preset_profile || QH_MSH_CANONICAL_PRESETS[0]);
        QH_MSH_CANONICAL_PRESETS.forEach(function (preset) {
          var opt = document.createElement('option');
          opt.value = preset;
          opt.textContent = preset;
          if (initialPreset === preset) opt.selected = true;
          select.appendChild(opt);
        });

        // If a draft survived a 409 conflict reload, display its live diff immediately
        if (savedDraft) {
          qhRenderGrantDiff(diffBox, g.preset_profile, select.value, g.scopes);
        }

        select.addEventListener('change', function () {
          if (select.value === g.preset_profile) {
            _qhGrantDrafts.delete(draftKey);
          } else {
            _qhGrantDrafts.set(draftKey, select.value);
          }
          qhRenderGrantDiff(diffBox, g.preset_profile, select.value, g.scopes);
        });

        var saveBtn = document.createElement('button');
        saveBtn.type = 'button';
        saveBtn.className = 'btn btn-sm btn-ghost';
        saveBtn.dataset.qhMshFocus = 'grant-save:' + pid;
        saveBtn.textContent = t('common.save');
        saveBtn.addEventListener('click', async function () {
          if (!canPerformProtectedAction()) return;
          var chosenPreset = select.value;
          try {
            await MichiAPI.updateAccessGrant(pid, {
              preset_profile: chosenPreset,
              expected_revision: revNum,
            });
            _qhGrantDrafts.delete(draftKey);
            loadMshAccessGrants();
          } catch (err) {
            if (err && (err.status === 409 || err.code === 'GRANT_REVISION_CONFLICT')) {
              _qhGrantDrafts.set(draftKey, chosenPreset);
              showConflictBanner('grant-save:' + pid);
            }
            showToast(qhCompatDetail(err), true);
          }
        });

        var revokeBtn = document.createElement('button');
        revokeBtn.type = 'button';
        revokeBtn.className = 'btn btn-sm btn-danger';
        revokeBtn.dataset.qhMshFocus = 'grant-revoke:' + pid;
        revokeBtn.textContent = t('qh.link.revoke');
        revokeBtn.disabled = !!g.revoked_at;
        revokeBtn.addEventListener('click', async function () {
          if (!canPerformProtectedAction()) return;
          try {
            await MichiAPI.revokeAccessGrant(pid, revNum);
            _qhGrantDrafts.delete(draftKey);
            loadMshAccessGrants();
          } catch (err) {
            if (err && (err.status === 409 || err.code === 'GRANT_REVISION_CONFLICT')) {
              showConflictBanner('grant-revoke:' + pid);
            }
            showToast(qhCompatDetail(err), true);
          }
        });

        actions.appendChild(select);
        actions.appendChild(saveBtn);
        actions.appendChild(revokeBtn);
        card.appendChild(info);
        card.appendChild(actions);
        container.appendChild(card);
      });
    }

    container.scrollTop = prevScrollTop;
    if (prevFocusKey) {
      var target = container.querySelector('[data-qh-msh-focus="' + CSS.escape(prevFocusKey) + '"]');
      if (target && !target.disabled) target.focus();
    }
  } catch (err) {
    if (authGen !== AuthSession.generation) return;
    container.textContent = '';
    var errEl = document.createElement('p');
    errEl.className = 'qh-muted-help';
    errEl.textContent = qhCompatDetail(err);
    container.appendChild(errEl);
  }
}

// ── Operational Transfer & Activity Center (R4-D07 / CL04) ──
function qhNormalizePushSession(raw) {
  if (!raw || typeof raw !== 'object') return null;
  var s = (raw.session && typeof raw.session === 'object') ? raw.session : raw;
  var state = String(s.state || s.status || 'unknown');
  var upper = state.toUpperCase();
  var received = Number.isFinite(s.received_bytes) ? s.received_bytes : (Number.isFinite(s.total_bytes) ? s.total_bytes : null);
  var declared = Number.isFinite(s.declared_size_bytes) ? s.declared_size_bytes : (Number.isFinite(s.total_bytes) ? s.total_bytes : null);
  return {
    session_id: String(s.session_id || ''),
    owner_principal_id: String(s.owner_principal_id || ''),
    state: state,
    upper: upper,
    index_state: String(s.index_state || 'NONE'),
    destination_root_id: String(s.destination_root_id || s.root_alias || ''),
    filename: String(s.filename || s.relative_path || s.session_id || ''),
    received_bytes: received,
    declared_size_bytes: declared,
    published_track_id: s.published_track_id || s.track_id || null,
    receipt_id: s.receipt_id || null,
    error_code: s.error_code || null,
    error_message: s.error_message || null,
    can_retry: s.can_retry === true || upper === 'IMPORT_PENDING' || upper === 'STAGED' || raw.import_pending === true,
    can_cancel: ['PROPOSED', 'ADMITTED', 'RECEIVING', 'VERIFIED', 'IMPORT_PENDING'].includes(upper),
    is_published: upper === 'PUBLISHED' || upper === 'INDEXED' || upper === 'COMMITTED',
    is_error: ['FAILED', 'QUARANTINED', 'RECONCILIATION_REQUIRED', 'REJECTED'].includes(upper),
  };
}

async function qhFetchTransferRoots() {
  if (!AuthSession.user || AuthSession.user.is_admin !== true) return _qhCachedTransferRoots;
  try {
    var resp = await MichiAPI.adminAircatRoots();
    if (resp && Array.isArray(resp.roots)) {
      _qhCachedTransferRoots = resp.roots;
    }
  } catch (_) {}
  return _qhCachedTransferRoots;
}

async function loadTransferCenter() {
  var listEl = $('#qh-transfer-sessions-list');
  var syncEl = $('#qh-transfer-sync-list');
  if (!listEl) return;
  if (AuthSession.state !== 'authenticated') {
    listEl.textContent = '';
    if (syncEl) syncEl.textContent = '';
    _qhCachedTransferRoots = [];
    _qhSelectedTransferId = null;
    return;
  }
  var authGen = AuthSession.generation;
  var statusFilter = ($('#qh-transfer-filter-status')?.value || '').trim();
  var principalFilter = ($('#qh-transfer-filter-principal')?.value || '').trim();
  listEl.textContent = t('common.loading');
  try {
    var isAdmin = AuthSession.user && AuthSession.user.is_admin === true;
    var pushSessions = [];
    var syncUploads = [];
    if (isAdmin) {
      var [adminRes, actRes] = await Promise.allSettled([
        MichiAPI.adminAircatPushSessions({
          status: statusFilter || undefined,
          principal_id: principalFilter || undefined,
          limit: 50,
          offset: 0,
        }),
        MichiAPI.activityMy(),
      ]);
      if (authGen !== AuthSession.generation) return;
      if (adminRes.status === 'fulfilled' && adminRes.value) {
        if (Array.isArray(adminRes.value.sessions)) pushSessions = adminRes.value.sessions;
        if (Array.isArray(adminRes.value.roots)) _qhCachedTransferRoots = adminRes.value.roots;
      }
      if (actRes.status === 'fulfilled' && actRes.value && Array.isArray(actRes.value.sync_uploads)) {
        syncUploads = actRes.value.sync_uploads;
      }
    } else {
      var act = await MichiAPI.activityMy();
      if (authGen !== AuthSession.generation) return;
      if (act && Array.isArray(act.aircat_pushes)) {
        pushSessions = act.aircat_pushes.filter(function (s) {
          if (statusFilter && String(s.state || '').toUpperCase() !== statusFilter.toUpperCase()) return false;
          return true;
        });
      }
      if (act && Array.isArray(act.sync_uploads)) syncUploads = act.sync_uploads;
    }

    listEl.textContent = '';
    var stripEl = $('#qh-transfer-summary-strip');
    if (stripEl) {
      stripEl.textContent = '';
      var normAll = pushSessions.map(qhNormalizePushSession).filter(function (x) { return x && x.session_id; });
      var pubCount = normAll.filter(function (x) { return x.is_published; }).length;
      var pendCount = normAll.filter(function (x) { return x.can_retry || x.upper === 'IMPORT_PENDING'; }).length;
      var errCount = normAll.filter(function (x) { return x.is_error; }).length;
      var addStat = function (label, val, mod) {
        var pill = document.createElement('span');
        pill.className = 'qh-transfer-stat' + (mod ? ' ' + mod : '');
        pill.textContent = label + ': ' + String(val);
        stripEl.appendChild(pill);
      };
      if (normAll.length || syncUploads.length) {
        addStat(t('qh.transfers.state_published'), pubCount, pubCount ? 'qh-transfer-stat--ok' : '');
        addStat(t('qh.transfers.state_import_pending'), pendCount, pendCount ? 'qh-transfer-stat--warn' : '');
        if (errCount) addStat(t('qh.transfers.state_failed'), errCount, 'qh-transfer-stat--err');
        addStat(t('qh.transfers.sync_uploads'), syncUploads.length, '');
      }
    }
    if (!pushSessions.length) {
      var emptyP = document.createElement('p');
      emptyP.className = 'qh-muted-help';
      emptyP.textContent = t('qh.transfers.empty');
      listEl.appendChild(emptyP);
    } else {
      pushSessions.forEach(function (raw) {
        var s = qhNormalizePushSession(raw);
        if (!s || !s.session_id) return;
        var row = document.createElement('div');
        var isSelected = !!_qhSelectedTransferId && s.session_id === _qhSelectedTransferId;
        row.className = 'device-card qh-transfer-list-row' + (isSelected ? ' is-selected' : '');
        if (isSelected) row.setAttribute('aria-current', 'true');
        row.dataset.transferSessionId = s.session_id;
        row.dataset.transferState = s.upper;

        var info = document.createElement('div');
        info.className = 'device-card__info';
        var title = document.createElement('div');
        title.className = 'device-card__name';
        title.textContent = s.filename + ' ';
        var badge = document.createElement('span');
        badge.className = 'badge ' + (s.is_published ? 'stable' : s.can_retry ? 'warning' : s.is_error ? 'error' : 'disabled');
        badge.textContent = s.state;
        title.appendChild(badge);
        info.appendChild(title);

        var meta = document.createElement('div');
        meta.className = 'device-card__meta panel-mono';
        var mParts = [];
        if (s.owner_principal_id) mParts.push(s.owner_principal_id);
        if (s.destination_root_id) mParts.push('root=' + s.destination_root_id);
        if (s.received_bytes !== null && s.declared_size_bytes !== null) {
          mParts.push(String(s.received_bytes) + '/' + String(s.declared_size_bytes) + ' B');
        } else if (s.declared_size_bytes !== null) {
          mParts.push(String(s.declared_size_bytes) + ' B');
        }
        if (s.error_code) mParts.push('err=' + s.error_code);
        meta.textContent = mParts.join(' · ');
        info.appendChild(meta);
        info.appendChild(qhTransferProgressEl(s));

        var actions = document.createElement('div');
        actions.className = 'device-card__actions';
        var selectBtn = document.createElement('button');
        selectBtn.type = 'button';
        selectBtn.className = 'btn btn-sm btn-ghost';
        selectBtn.dataset.qhTransferSelect = s.session_id;
        selectBtn.textContent = t('qh.transfers.inspect');
        selectBtn.addEventListener('click', function () {
          inspectAirCatPushSession(s.session_id);
        });
        actions.appendChild(selectBtn);

        row.appendChild(info);
        row.appendChild(actions);
        listEl.appendChild(row);
      });
    }

    if (syncEl) {
      syncEl.textContent = '';
      if (syncUploads.length) {
        var syncHead = document.createElement('div');
        syncHead.className = 'device-card__meta qh-mt-2';
        syncHead.textContent = t('qh.transfers.sync_uploads') + ' (' + String(syncUploads.length) + ')';
        syncEl.appendChild(syncHead);
        syncUploads.forEach(function (u) {
          var sRow = document.createElement('div');
          sRow.className = 'device-card qh-sync-upload-row';
          var sInfo = document.createElement('div');
          sInfo.className = 'device-card__info';
          var sName = document.createElement('div');
          sName.className = 'device-card__name';
          sName.textContent = String(u.filename || u.file_id || 'sync') + ' ';
          var sBadge = document.createElement('span');
          sBadge.className = 'badge ' + (String(u.status || '').toLowerCase() === 'completed' ? 'stable' : 'beta');
          sBadge.textContent = String(u.status || 'unknown');
          sName.appendChild(sBadge);
          var sMeta = document.createElement('div');
          sMeta.className = 'device-card__meta panel-mono';
          sMeta.textContent = 'sync=' + String(u.file_id || '') + ' · ' + String(u.file_size || 0) + ' B · chunks=' + String(u.total_chunks || 0);
          sInfo.appendChild(sName);
          sInfo.appendChild(sMeta);
          sRow.appendChild(sInfo);
          syncEl.appendChild(sRow);
        });
      }
    }
  } catch (err) {
    if (authGen !== AuthSession.generation) return;
    listEl.textContent = qhCompatDetail(err);
  }
}
window.loadTransferCenter = loadTransferCenter;

async function inspectAirCatPushSession(explicitId) {
  if (!canPerformProtectedAction()) return;
  var input = $('#qh-transfer-session-id');
  var out = $('#qh-transfer-session-result');
  if (!out) return;
  var sid = typeof explicitId === 'string' && explicitId.trim() ? explicitId.trim() : (input ? input.value.trim() : '');
  if (!sid) {
    out.textContent = t('qh.transfers.session_id');
    return;
  }
  _qhSelectedTransferId = sid;
  var transferListEl = $('#qh-transfer-sessions-list');
  if (transferListEl) {
    transferListEl.querySelectorAll('.qh-transfer-list-row').forEach(function (r) {
      var active = r.dataset.transferSessionId === sid;
      r.classList.toggle('is-selected', active);
      if (active) r.setAttribute('aria-current', 'true');
      else r.removeAttribute('aria-current');
    });
  }
  if (input && input.value.trim() !== sid) input.value = sid;
  out.textContent = t('common.loading');
  try {
    var [data, roots] = await Promise.all([
      MichiAPI.aircatPushStatus(sid),
      qhFetchTransferRoots(),
    ]);
    var s = qhNormalizePushSession(data);
    if (!s) throw Error('Invalid transfer session payload');
    out.textContent = '';

    var card = document.createElement('div');
    card.className = 'device-card qh-transfer-card';
    card.dataset.transferSessionId = sid;
    card.dataset.transferState = s.upper;

    var info = document.createElement('div');
    info.className = 'device-card__info';
    var head = document.createElement('div');
    head.className = 'device-card__name';
    head.textContent = s.filename + ' ';
    var badge = document.createElement('span');
    badge.className = 'badge ' + (s.is_published ? 'stable' : s.can_retry ? 'warning' : s.is_error ? 'error' : 'disabled');
    badge.textContent = s.state;
    head.appendChild(badge);
    info.appendChild(head);

    var meta = document.createElement('div');
    meta.className = 'device-card__meta panel-mono';
    var metaParts = ['session=' + sid];
    if (s.owner_principal_id) metaParts.push('owner=' + s.owner_principal_id);
    if (s.destination_root_id) metaParts.push('root=' + s.destination_root_id);
    if (s.index_state && s.index_state !== 'NONE') metaParts.push('index=' + s.index_state);
    if (s.received_bytes !== null && s.declared_size_bytes !== null) {
      metaParts.push('bytes=' + String(s.received_bytes) + '/' + String(s.declared_size_bytes));
    } else if (s.declared_size_bytes !== null) {
      metaParts.push('bytes=' + String(s.declared_size_bytes));
    }
    if (s.published_track_id) metaParts.push('track=' + s.published_track_id);
    if (s.receipt_id) metaParts.push('receipt=' + s.receipt_id);
    if (s.error_code) metaParts.push('reason=' + s.error_code);
    meta.textContent = metaParts.join(' · ');
    info.appendChild(meta);
    info.appendChild(qhTransferProgressEl(s));

    if (s.can_retry) {
      var warn = document.createElement('p');
      warn.className = 'pairing-banner pairing-banner--warn qh-mt-2';
      warn.textContent = t('qh.transfers.import_pending') + (s.error_message ? ' (' + s.error_message + ')' : '');
      info.appendChild(warn);

      var actions = document.createElement('div');
      actions.className = 'qh-wrap-actions qh-mt-2';

      // Server-authorized destination root selector (never hardcoded single assumption)
      var rootSelect = document.createElement('select');
      rootSelect.id = 'qh-transfer-retry-root';
      rootSelect.className = 'panel-select panel-select--sm';
      rootSelect.setAttribute('aria-label', t('qh.transfers.retry_root'));
      var writableCount = 0;
      (Array.isArray(roots) ? roots : []).forEach(function (r) {
        if (!r || !r.root_id) return;
        var opt = document.createElement('option');
        opt.value = String(r.root_id);
        var writable = r.writable === true;
        if (writable) writableCount += 1;
        opt.disabled = !writable;
        opt.textContent = String(r.root_id) + ' — ' + String(r.label || r.kind || 'root') + (writable ? '' : ' (' + String(r.reason || 'read-only') + ')');
        if (writable && writableCount === 1) opt.selected = true;
        rootSelect.appendChild(opt);
      });
      if (!rootSelect.options.length) {
        var fallbackOpt = document.createElement('option');
        fallbackOpt.value = '';
        fallbackOpt.disabled = true;
        fallbackOpt.selected = true;
        fallbackOpt.textContent = t('qh.transfers.no_writable_root');
        rootSelect.appendChild(fallbackOpt);
      }

      var retryBtn = document.createElement('button');
      retryBtn.type = 'button';
      retryBtn.id = 'qh-transfer-retry-btn';
      retryBtn.className = 'btn btn-sm btn-ghost';
      retryBtn.textContent = t('qh.transfers.retry_import');
      retryBtn.disabled = writableCount === 0;
      retryBtn.addEventListener('click', async function () {
        if (!canPerformProtectedAction()) return;
        var chosenRoot = rootSelect.value;
        if (!chosenRoot) return;
        retryBtn.disabled = true;
        try {
          await MichiAPI.aircatPushRetry(sid, { destination_root_id: chosenRoot });
          await inspectAirCatPushSession(sid);
          await loadTransferCenter();
          showToast(t('qh.transfers.published'), false, 'qh.transfers.published');
        } catch (err) {
          showToast(qhCompatDetail(err), true);
        } finally {
          retryBtn.disabled = false;
        }
      });

      actions.appendChild(rootSelect);
      actions.appendChild(retryBtn);

      if (s.can_cancel) {
        var cancelBtn = document.createElement('button');
        cancelBtn.type = 'button';
        cancelBtn.id = 'qh-transfer-cancel-btn';
        cancelBtn.className = 'btn btn-sm btn-danger';
        cancelBtn.textContent = t('qh.transfers.cancel_session');
        cancelBtn.addEventListener('click', async function () {
          if (!canPerformProtectedAction()) return;
          try {
            await MichiAPI.aircatPushCancel(sid);
            await inspectAirCatPushSession(sid);
            await loadTransferCenter();
          } catch (err) {
            showToast(qhCompatDetail(err), true);
          }
        });
        actions.appendChild(cancelBtn);
      }
      info.appendChild(actions);
    } else if (s.can_cancel) {
      var cancelOnlyWrap = document.createElement('div');
      cancelOnlyWrap.className = 'qh-wrap-actions qh-mt-2';
      var cancelOnlyBtn = document.createElement('button');
      cancelOnlyBtn.type = 'button';
      cancelOnlyBtn.id = 'qh-transfer-cancel-btn';
      cancelOnlyBtn.className = 'btn btn-sm btn-danger';
      cancelOnlyBtn.textContent = t('qh.transfers.cancel_session');
      cancelOnlyBtn.addEventListener('click', async function () {
        if (!canPerformProtectedAction()) return;
        try {
          await MichiAPI.aircatPushCancel(sid);
          await inspectAirCatPushSession(sid);
          await loadTransferCenter();
        } catch (err) {
          showToast(qhCompatDetail(err), true);
        }
      });
      cancelOnlyWrap.appendChild(cancelOnlyBtn);
      info.appendChild(cancelOnlyWrap);
    } else if (s.is_published) {
      var ok = document.createElement('p');
      ok.className = 'qh-muted-help qh-mt-2';
      ok.textContent = t('qh.transfers.published');
      info.appendChild(ok);
    } else if (s.is_error) {
      var errNote = document.createElement('p');
      errNote.className = 'pairing-banner pairing-banner--warn qh-mt-2';
      errNote.textContent = s.state + (s.error_code ? ' (' + s.error_code + ')' : '') + (s.error_message ? ': ' + s.error_message : '');
      info.appendChild(errNote);
    }

    card.appendChild(info);
    out.appendChild(card);
  } catch (err) {
    out.textContent = qhCompatDetail(err);
  }
}
