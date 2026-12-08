
// ── MSH Granular Access Grants, Requests & Global Policies (R3-D04 / R3-D06) ──
// Extracted from 08-link.js as a single-owner module using ONLY the 5 canonical
// presets from crates/michi-api/src/access.rs (`library_only`, `music_control`,
// `playlist_collab`, `transfers`, `limited_manage`) plus real CAS expected_revision.
const QH_MSH_CANONICAL_PRESETS = [
  'library_only',
  'music_control',
  'playlist_collab',
  'transfers',
  'limited_manage',
];

const QH_MSH_POLICY_KEYS = [
  'remote_control_enabled',
  'remote_catalog_enabled',
  'aircat_pull_enabled',
  'aircat_push_enabled',
  'sync_delegation_enabled',
  'safe_settings_delegation_enabled',
];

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

    // 2. Pending Access Requests (R3-B03)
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
        var reqScopes = Array.isArray(req.requested_scopes) ? req.requested_scopes.join(', ') : '';
        meta.textContent = reqScopes + (req.reason ? ' · ' + String(req.reason) : '');
        info.appendChild(title);
        info.appendChild(meta);

        var actions = document.createElement('div');
        actions.className = 'device-card__actions';
        var approveBtn = document.createElement('button');
        approveBtn.type = 'button';
        approveBtn.className = 'btn btn-sm btn-primary';
        approveBtn.dataset.qhMshFocus = 'req-approve:' + String(req.request_id || '');
        approveBtn.textContent = t('common.confirm');
        approveBtn.addEventListener('click', async function () {
          if (!canPerformProtectedAction()) return;
          try {
            await MichiAPI.approveAccessRequest(req.request_id, { scopes: req.requested_scopes || [] });
            loadMshAccessGrants();
          } catch (err) {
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

    // 3. Active & Revoked Device Access Grants with Canonical Presets + CAS expected_revision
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
        var meta = document.createElement('div');
        meta.className = 'device-card__meta panel-mono';
        var revNum = Number.isInteger(g.grant_revision) ? g.grant_revision : 0;
        var stateLabel = g.revoked_at ? 'revoked' : 'active';
        meta.textContent = String(g.principal_id || '') + ' · rev ' + String(revNum) + ' · ' + stateLabel;
        info.appendChild(title);
        info.appendChild(meta);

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
