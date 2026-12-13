
// ── MSH Granular Access Grants, Requests, Diff Preview & Transfers (R3-D04 / R4-D06 / R4-D07) ──
// Single-owner module using ONLY the 5 canonical presets from crates/michi-api/src/access.rs
// (`library_only`, `music_control`, `playlist_collab`, `transfers`, `limited_manage`)
// plus real CAS expected_revision, diff preview, subset approval, and AirCat Push transfer inspection.
const QH_MSH_CANONICAL_PRESETS = [
  'library_only',
  'music_control',
  'playlist_collab',
  'transfers',
  'limited_manage',
];

const QH_MSH_PRESET_SCOPES = Object.freeze({
  library_only: ['library.read', 'playback.read'],
  music_control: ['library.read', 'playback.read', 'playback.control', 'queue.write'],
  playlist_collab: ['library.read', 'playback.read', 'playback.control', 'queue.write', 'playlists.write'],
  transfers: ['library.read', 'aircat.pull', 'aircat.push', 'sync.read', 'sync.write'],
  limited_manage: ['library.read', 'library.scan', 'playback.read', 'playback.control', 'queue.write', 'playlists.write', 'settings.safe.write'],
});

const QH_MSH_POLICY_KEYS = [
  'remote_control_enabled',
  'remote_catalog_enabled',
  'aircat_pull_enabled',
  'aircat_push_enabled',
  'sync_delegation_enabled',
  'safe_settings_delegation_enabled',
];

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
    if (str.startsWith('library.') || str.startsWith('catalog.')) groups.library.push(str);
    else if (str.startsWith('playback.') || str.startsWith('queue.')) groups.playback.push(str);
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

async function loadMshAccessGrants() {
  var container = $('#msh-access-grants-list');
  if (!container) return;
  if (AuthSession.state !== 'authenticated') {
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

    function showConflictBanner() {
      conflictBanner.textContent = '';
      var msg = document.createElement('span');
      msg.textContent = t('qh.access.conflict');
      var reload = document.createElement('button');
      reload.type = 'button';
      reload.className = 'btn btn-sm btn-primary';
      reload.textContent = t('qh.access.reload_latest');
      reload.addEventListener('click', function () { loadMshAccessGrants(); });
      conflictBanner.appendChild(msg);
      conflictBanner.appendChild(reload);
      conflictBanner.classList.remove('hidden');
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

    // 2. Pending Access Requests with Subset Scope Approval (R3-B03 / R4-D06)
    if (requests.length) {
      var reqBox = document.createElement('div');
      reqBox.className = 'qh-msh-requests-group';
      reqBox.dataset.qhMshSection = 'requests';
      requests.forEach(function (req) {
        var card = document.createElement('div');
        card.className = 'device-card qh-request-row';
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
        approveBtn.className = 'btn btn-sm btn-primary';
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
            if (err && err.status === 409) showConflictBanner();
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

    // 3. Active & Revoked Device Access Grants with Grouped Scopes, Diff Preview & CAS (R4-D06)
    if (!grants.length) {
      var empty = document.createElement('p');
      empty.className = 'qh-muted-help';
      empty.dataset.i18n = 'qh.device.roster_empty';
      empty.textContent = t('qh.device.roster_empty');
      container.appendChild(empty);
    } else {
      grants.forEach(function (g) {
        var card = document.createElement('div');
        card.className = 'device-card qh-grant-row';

        var info = document.createElement('div');
        info.className = 'device-card__info';
        var title = document.createElement('div');
        title.className = 'device-card__name';
        title.textContent = (g.device_name || g.principal_id || 'device') + ' [' + (g.preset_profile || 'custom') + ']';
        var credBadge = document.createElement('span');
        credBadge.className = 'badge ' + (g.revoked_at ? 'error' : 'format') + ' qh-cred-badge';
        credBadge.textContent = t(qhInferCredentialKindKey(g));
        title.appendChild(document.createTextNode(' '));
        title.appendChild(credBadge);

        var meta = document.createElement('div');
        meta.className = 'device-card__meta panel-mono';
        var revNum = Number.isInteger(g.grant_revision) ? g.grant_revision : 0;
        var stateLabel = g.revoked_at ? 'revoked' : 'active';
        meta.textContent = String(g.principal_id || '') + ' · rev ' + String(revNum) + ' · ' + stateLabel;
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
          var chip = document.createElement('span');
          chip.className = 'qh-scope-domain-chip';
          chip.textContent = t(domainLabels[dom] || 'qh.access.domain_admin') + ': ' + grouped[dom].join(', ');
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
        select.setAttribute('aria-label', String(g.principal_id || 'preset'));
        select.dataset.qhMshFocus = 'grant-select:' + String(g.principal_id || '');
        QH_MSH_CANONICAL_PRESETS.forEach(function (preset) {
          var opt = document.createElement('option');
          opt.value = preset;
          opt.textContent = preset;
          if (g.preset_profile === preset) opt.selected = true;
          select.appendChild(opt);
        });

        select.addEventListener('change', function () {
          if (select.value === g.preset_profile) {
            diffBox.classList.add('hidden');
            diffBox.textContent = '';
            return;
          }
          var d = qhFormatScopeDiff(g.preset_profile, select.value, g.scopes);
          var parts = [t('qh.access.preview_changes') + ': ' + (g.preset_profile || 'custom') + ' -> ' + select.value];
          if (d.added.length) parts.push(d.added.join(' '));
          if (d.removed.length) parts.push(d.removed.join(' '));
          diffBox.textContent = parts.join(' · ');
          diffBox.classList.remove('hidden');
        });

        var saveBtn = document.createElement('button');
        saveBtn.type = 'button';
        saveBtn.className = 'btn btn-sm btn-ghost';
        saveBtn.dataset.qhMshFocus = 'grant-save:' + String(g.principal_id || '');
        saveBtn.textContent = t('common.save');
        saveBtn.addEventListener('click', async function () {
          if (!canPerformProtectedAction()) return;
          try {
            await MichiAPI.updateAccessGrant(g.principal_id, {
              preset_profile: select.value,
              expected_revision: revNum,
            });
            loadMshAccessGrants();
          } catch (err) {
            if (err && (err.status === 409 || err.code === 'GRANT_REVISION_CONFLICT')) {
              showConflictBanner();
            }
            showToast(qhCompatDetail(err), true);
          }
        });

        var revokeBtn = document.createElement('button');
        revokeBtn.type = 'button';
        revokeBtn.className = 'btn btn-sm btn-danger';
        revokeBtn.dataset.qhMshFocus = 'grant-revoke:' + String(g.principal_id || '');
        revokeBtn.textContent = t('qh.link.revoke');
        revokeBtn.disabled = !!g.revoked_at;
        revokeBtn.addEventListener('click', async function () {
          if (!canPerformProtectedAction()) return;
          try {
            await MichiAPI.revokeAccessGrant(g.principal_id, revNum);
            loadMshAccessGrants();
          } catch (err) {
            if (err && (err.status === 409 || err.code === 'GRANT_REVISION_CONFLICT')) {
              showConflictBanner();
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

// ── Operational Transfer & Activity Center (R4-D07) ──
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
  if (input && input.value.trim() !== sid) input.value = sid;
  out.textContent = t('common.loading');
  try {
    var data = await MichiAPI.aircatPushStatus(sid);
    out.textContent = '';
    var card = document.createElement('div');
    card.className = 'device-card qh-transfer-card';
    var state = String(data.status || data.state || 'unknown');
    var upper = state.toUpperCase();
    var isPendingImport = upper === 'IMPORT_PENDING' || upper === 'STAGED' || data.import_pending === true;
    var isPublished = upper === 'PUBLISHED' || upper === 'INDEXED' || upper === 'COMMITTED';

    var info = document.createElement('div');
    info.className = 'device-card__info';
    var head = document.createElement('div');
    head.className = 'device-card__name';
    head.textContent = (data.filename || data.relative_path || sid) + ' ';
    var badge = document.createElement('span');
    badge.className = 'badge ' + (isPublished ? 'stable' : isPendingImport ? 'warning' : 'disabled');
    badge.textContent = state;
    head.appendChild(badge);
    info.appendChild(head);

    var meta = document.createElement('div');
    meta.className = 'device-card__meta panel-mono';
    var metaParts = ['session=' + sid];
    if (data.root_alias) metaParts.push('root=' + data.root_alias);
    if (Number.isFinite(data.total_bytes)) metaParts.push('bytes=' + data.total_bytes);
    if (data.track_id) metaParts.push('track=' + data.track_id);
    meta.textContent = metaParts.join(' · ');
    info.appendChild(meta);

    if (isPendingImport) {
      var warn = document.createElement('p');
      warn.className = 'pairing-banner pairing-banner--warn qh-mt-2';
      warn.textContent = t('qh.transfers.import_pending');
      info.appendChild(warn);

      var actions = document.createElement('div');
      actions.className = 'qh-wrap-actions qh-mt-2';
      var rootInput = document.createElement('input');
      rootInput.type = 'text';
      rootInput.id = 'qh-transfer-retry-root';
      rootInput.className = 'panel-input qh-control-sm';
      rootInput.value = 'import_0';
      rootInput.setAttribute('aria-label', t('qh.transfers.retry_root'));

      var retryBtn = document.createElement('button');
      retryBtn.type = 'button';
      retryBtn.id = 'qh-transfer-retry-btn';
      retryBtn.className = 'btn btn-sm btn-primary';
      retryBtn.textContent = t('qh.transfers.retry_import');
      retryBtn.addEventListener('click', async function () {
        if (!canPerformProtectedAction()) return;
        retryBtn.disabled = true;
        try {
          await MichiAPI.aircatPushRetry(sid, { target_root_alias: rootInput.value.trim() || 'import_0' });
          await inspectAirCatPushSession(sid);
          showToast(t('qh.transfers.published'), false, 'qh.transfers.published');
        } catch (err) {
          showToast(qhCompatDetail(err), true);
        } finally {
          retryBtn.disabled = false;
        }
      });

      var cancelBtn = document.createElement('button');
      cancelBtn.type = 'button';
      cancelBtn.className = 'btn btn-sm btn-danger';
      cancelBtn.textContent = t('qh.transfers.cancel_session');
      cancelBtn.addEventListener('click', async function () {
        if (!canPerformProtectedAction()) return;
        try {
          await MichiAPI.aircatPushCancel(sid);
          await inspectAirCatPushSession(sid);
        } catch (err) {
          showToast(qhCompatDetail(err), true);
        }
      });
      actions.appendChild(rootInput);
      actions.appendChild(retryBtn);
      actions.appendChild(cancelBtn);
      info.appendChild(actions);
    } else if (isPublished) {
      var ok = document.createElement('p');
      ok.className = 'qh-muted-help qh-mt-2';
      ok.textContent = t('qh.transfers.published');
      info.appendChild(ok);
    }

    card.appendChild(info);
    out.appendChild(card);
  } catch (err) {
    out.textContent = qhCompatDetail(err);
  }
}
