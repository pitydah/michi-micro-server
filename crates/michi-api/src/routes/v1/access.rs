use axum::{
    extract::{Extension, Path, Query, State},
    http::{header, HeaderMap, StatusCode},
    Json,
};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

use crate::access::{
    parse_resources_json, validate_scope_dependencies, AccessScope, AuthenticatedPrincipal,
    PresetProfile, PrincipalAuthKind,
};
use crate::AppState;

fn v1_error(
    status: StatusCode,
    code: &str,
    message: &str,
) -> (StatusCode, Json<serde_json::Value>) {
    (
        status,
        Json(serde_json::json!({
            "error": { "code": code, "message": message, "details": {} }
        })),
    )
}

fn v1_error_details(
    status: StatusCode,
    code: &str,
    message: &str,
    details: serde_json::Value,
) -> (StatusCode, Json<serde_json::Value>) {
    (
        status,
        Json(serde_json::json!({
            "error": { "code": code, "message": message, "details": details }
        })),
    )
}

fn parse_expected_revision(
    headers: &HeaderMap,
    body_rev: Option<i64>,
) -> Result<Option<i64>, (StatusCode, Json<serde_json::Value>)> {
    let hdr_rev = if let Some(raw) = headers
        .get(header::IF_MATCH)
        .and_then(|v| v.to_str().ok())
        .map(str::trim)
        .filter(|s| !s.is_empty() && *s != "*")
    {
        let stripped = raw.trim_matches('"');
        let parsed = stripped
            .rsplit("-r")
            .next()
            .and_then(|s| s.parse::<i64>().ok())
            .or_else(|| stripped.parse::<i64>().ok());
        match parsed {
            Some(v) if v >= 0 => Some(v),
            _ => {
                return Err(v1_error(
                    StatusCode::PRECONDITION_FAILED,
                    "INVALID_IF_MATCH",
                    "If-Match header is not a valid grant revision token",
                ));
            }
        }
    } else {
        None
    };

    if let (Some(h), Some(b)) = (hdr_rev, body_rev) {
        if h != b {
            return Err(v1_error(
                StatusCode::BAD_REQUEST,
                "CONFLICTING_REVISION_PRECONDITION",
                "If-Match header conflicts with expected_revision",
            ));
        }
    }
    Ok(hdr_rev.or(body_rev))
}

fn serialize_grant(rec: michi_db::DeviceAccessGrantRecord) -> serde_json::Value {
    let scopes: Vec<String> = serde_json::from_str(&rec.scopes_json).unwrap_or_default();
    let resources: serde_json::Value =
        serde_json::from_str(&rec.resources_json).unwrap_or_else(|_| serde_json::json!({}));
    serde_json::json!({
        "principal_id": rec.principal_id,
        "server_identity": rec.server_identity,
        "auth_kind": rec.auth_kind,
        "grant_revision": rec.grant_revision,
        "etag": format!("\"grant-r{}\"", rec.grant_revision),
        "scopes": scopes,
        "resources": resources,
        "preset_profile": rec.preset_profile,
        "issued_by": rec.issued_by,
        "created_at": rec.created_at,
        "updated_at": rec.updated_at,
        "expires_at": rec.expires_at,
        "revoked_at": rec.revoked_at,
        "revocation_reason": rec.revocation_reason,
        "active": rec.revoked_at.is_none() && !crate::access::is_grant_expired(rec.expires_at.as_deref()),
    })
}

fn serialize_request(rec: michi_db::DeviceAccessRequestRecord) -> serde_json::Value {
    let requested_scopes: Vec<String> =
        serde_json::from_str(&rec.requested_scopes_json).unwrap_or_default();
    serde_json::json!({
        "request_id": rec.request_id,
        "principal_id": rec.principal_id,
        "auth_kind": rec.auth_kind,
        "requested_scopes": requested_scopes,
        "requested_profile": rec.requested_profile,
        "reason": rec.reason,
        "status": rec.status,
        "created_at": rec.created_at,
        "resolved_at": rec.resolved_at,
        "resolved_by": rec.resolved_by,
        "resolution_note": rec.resolution_note,
    })
}

/// GET /api/v1/access/me (R3-B03)
///
/// Returns the caller's verified principal identity, effective scopes, grant revision,
/// resource restrictions, global Hub policies, real service enablement states, and
/// non-colliding machine-readable deny reasons.
pub async fn access_me_handler(
    State(state): State<AppState>,
    Extension(principal): Extension<AuthenticatedPrincipal>,
) -> Result<Json<serde_json::Value>, (StatusCode, Json<serde_json::Value>)> {
    let policies = michi_db::get_global_hub_policies(&state.db)
        .await
        .map_err(|_| {
            v1_error(
                StatusCode::SERVICE_UNAVAILABLE,
                "ACL_STORE_UNAVAILABLE",
                "unable to verify global Hub policies",
            )
        })?;

    let disabled = state.disabled_modules.read().await;
    let playback_enabled = !disabled.contains("playback");
    let sync_enabled = !disabled.contains("sync");
    let stream_enabled = !disabled.contains("stream");
    let scan_enabled = !disabled.contains("scan");
    drop(disabled);

    let aircat_home_ready =
        !state.home_root_authority.home_id().is_empty() && state.is_aircat_tls_ready().await;
    let caller_is_home_or_admin =
        principal.is_admin() || principal.auth_kind == PrincipalAuthKind::HomeMember;

    let mut denied_reasons = serde_json::Map::new();
    let check_cap = |cap_key: &str,
                     scope: AccessScope,
                     policy_ok: bool,
                     service_ok: bool,
                     service_code: &str,
                     reasons: &mut serde_json::Map<String, serde_json::Value>|
     -> bool {
        if !principal.has_scope(scope) {
            reasons.insert(
                cap_key.to_string(),
                serde_json::Value::String("SCOPE_NOT_GRANTED".to_string()),
            );
            return false;
        }
        if !principal.is_admin() && !policy_ok {
            reasons.insert(
                cap_key.to_string(),
                serde_json::Value::String("GLOBAL_POLICY_DISABLED".to_string()),
            );
            return false;
        }
        if !service_ok {
            reasons.insert(
                cap_key.to_string(),
                serde_json::Value::String(service_code.to_string()),
            );
            return false;
        }
        true
    };

    let can_catalog_read = check_cap(
        "catalog_read",
        AccessScope::CatalogRead,
        policies.remote_catalog_enabled,
        true,
        "",
        &mut denied_reasons,
    );
    // R3-ADV-02: stream bytes strictly separated from catalog.read!
    let can_stream = check_cap(
        "stream",
        AccessScope::StreamRead,
        true,
        stream_enabled,
        "MODULE_DISABLED",
        &mut denied_reasons,
    );
    let can_playlist_read = check_cap(
        "playlist_read",
        AccessScope::PlaylistRead,
        policies.remote_catalog_enabled,
        true,
        "",
        &mut denied_reasons,
    );
    let can_playlist_write = check_cap(
        "playlist_write",
        AccessScope::PlaylistWrite,
        policies.remote_catalog_enabled,
        true,
        "",
        &mut denied_reasons,
    );
    let can_playback_read = check_cap(
        "playback_read",
        AccessScope::PlaybackRead,
        true,
        playback_enabled,
        "MODULE_DISABLED",
        &mut denied_reasons,
    );
    let can_playback_control = check_cap(
        "playback_control",
        AccessScope::PlaybackControl,
        policies.remote_control_enabled,
        playback_enabled,
        "MODULE_DISABLED",
        &mut denied_reasons,
    );
    let can_queue_write = check_cap(
        "queue_write",
        AccessScope::QueueWrite,
        policies.remote_control_enabled,
        playback_enabled,
        "MODULE_DISABLED",
        &mut denied_reasons,
    );
    let can_output_read = check_cap(
        "output_read",
        AccessScope::OutputRead,
        true,
        true,
        "",
        &mut denied_reasons,
    );
    let can_output_control = check_cap(
        "output_control",
        AccessScope::OutputControl,
        policies.remote_control_enabled,
        playback_enabled,
        "MODULE_DISABLED",
        &mut denied_reasons,
    );
    let can_rooms_manage = check_cap(
        "rooms_manage",
        AccessScope::RoomsManage,
        true,
        true,
        "",
        &mut denied_reasons,
    );
    let can_aircat_pull = check_cap(
        "aircat_pull",
        AccessScope::AircatPull,
        policies.aircat_pull_enabled,
        aircat_home_ready && stream_enabled && caller_is_home_or_admin,
        if !caller_is_home_or_admin {
            "HOME_SESSION_REQUIRED"
        } else if !aircat_home_ready {
            "AIRCAT_TLS_UNAVAILABLE"
        } else {
            "MODULE_DISABLED"
        },
        &mut denied_reasons,
    );
    let can_aircat_push = check_cap(
        "aircat_push",
        AccessScope::AircatPush,
        policies.aircat_push_enabled,
        aircat_home_ready && caller_is_home_or_admin,
        if !caller_is_home_or_admin {
            "HOME_SESSION_REQUIRED"
        } else {
            "AIRCAT_TLS_UNAVAILABLE"
        },
        &mut denied_reasons,
    );
    let can_sync_read = check_cap(
        "sync_read",
        AccessScope::SyncRead,
        policies.sync_delegation_enabled,
        sync_enabled,
        "MODULE_DISABLED",
        &mut denied_reasons,
    );
    let can_sync_write = check_cap(
        "sync_write",
        AccessScope::SyncWrite,
        policies.sync_delegation_enabled,
        sync_enabled,
        "MODULE_DISABLED",
        &mut denied_reasons,
    );
    let can_library_maintenance = check_cap(
        "library_maintenance",
        AccessScope::LibraryMaintenance,
        true,
        scan_enabled,
        "MODULE_DISABLED",
        &mut denied_reasons,
    );
    let can_settings_safe = check_cap(
        "settings_write_safe",
        AccessScope::SettingsWriteSafe,
        policies.safe_settings_delegation_enabled,
        true,
        "",
        &mut denied_reasons,
    );

    Ok(Json(serde_json::json!({
        "schema": "michi.hub.access.me.v1",
        "principal_id": principal.principal_id,
        "auth_kind": principal.auth_kind.as_str(),
        "is_admin": principal.is_admin(),
        "server_identity": principal.server_identity,
        "home_id": principal.home_id,
        "grant_revision": principal.grant_revision,
        "grant_status": principal.grant_status(),
        "explicit_grant": principal.explicit_grant,
        "preset_profile": principal.preset_profile,
        "expires_at": principal.expires_at,
        "scopes": principal.scope_names(),
        "resources": principal.resources,
        "global_policies": {
            "remote_control_enabled": policies.remote_control_enabled,
            "remote_catalog_enabled": policies.remote_catalog_enabled,
            "aircat_pull_enabled": policies.aircat_pull_enabled,
            "aircat_push_enabled": policies.aircat_push_enabled,
            "sync_delegation_enabled": policies.sync_delegation_enabled,
            "safe_settings_delegation_enabled": policies.safe_settings_delegation_enabled,
        },
        "services": {
            "playback": playback_enabled,
            "sync": sync_enabled,
            "remote_sync": state.config.remote_sync,
            "stream": stream_enabled,
            "scan": scan_enabled,
            "aircat": aircat_home_ready,
        },
        "effective_capabilities": {
            "catalog_read": can_catalog_read,
            "stream": can_stream,
            "playlist_read": can_playlist_read,
            "playlist_write": can_playlist_write,
            "playback_read": can_playback_read,
            "playback_control": can_playback_control,
            "queue_write": can_queue_write,
            "output_read": can_output_read,
            "output_control": can_output_control,
            "rooms_manage": can_rooms_manage,
            "aircat_pull": can_aircat_pull,
            "aircat_push": can_aircat_push,
            "sync_read": can_sync_read,
            "sync_write": can_sync_write,
            "library_maintenance": can_library_maintenance,
            "settings_write_safe": can_settings_safe,
        },
        "denied_reasons": denied_reasons,
    })))
}

#[derive(Debug, Deserialize)]
pub struct CreateAccessRequestBody {
    #[serde(default)]
    pub scopes: Vec<String>,
    pub preset_profile: Option<String>,
    pub reason: Option<String>,
    #[serde(default)]
    pub ttl_secs: Option<i64>,
    #[serde(default)]
    pub idempotency_key: Option<String>,
}

/// GET /api/v1/access/requests — caller inspects ONLY their own access requests.
pub async fn list_my_access_requests_handler(
    State(state): State<AppState>,
    Extension(principal): Extension<AuthenticatedPrincipal>,
) -> Result<Json<serde_json::Value>, (StatusCode, Json<serde_json::Value>)> {
    let rows = michi_db::list_device_access_requests(&state.db, None)
        .await
        .map_err(|e| {
            v1_error(
                StatusCode::SERVICE_UNAVAILABLE,
                "ACL_STORE_UNAVAILABLE",
                &format!("failed to read access requests: {e}"),
            )
        })?;
    let own: Vec<serde_json::Value> = rows
        .into_iter()
        .filter(|r| r.principal_id == principal.principal_id)
        .map(serialize_request)
        .collect();
    Ok(Json(serde_json::json!({
        "principal_id": principal.principal_id,
        "requests": own,
    })))
}

/// POST /api/v1/access/requests
///
/// Idempotent self-service access request bound strictly to `AuthenticatedPrincipal`.
pub async fn create_access_request_handler(
    State(state): State<AppState>,
    Extension(principal): Extension<AuthenticatedPrincipal>,
    headers: HeaderMap,
    Json(body): Json<CreateAccessRequestBody>,
) -> Result<(StatusCode, Json<serde_json::Value>), (StatusCode, Json<serde_json::Value>)> {
    let mut requested = BTreeSet::new();
    let mut normalized_profile = None;

    if let Some(ref p_raw) = body.preset_profile {
        let profile = PresetProfile::parse(p_raw).ok_or_else(|| {
            v1_error(
                StatusCode::BAD_REQUEST,
                "INVALID_PRESET_PROFILE",
                "unknown preset_profile",
            )
        })?;
        normalized_profile = Some(profile.as_str().to_string());
        requested.extend(profile.expand_scopes());
    }

    for raw_scope in &body.scopes {
        let scope = AccessScope::parse(raw_scope).ok_or_else(|| {
            v1_error(
                StatusCode::BAD_REQUEST,
                "INVALID_SCOPE",
                &format!("unknown scope: {raw_scope}"),
            )
        })?;
        if scope.is_admin_only() {
            return Err(v1_error(
                StatusCode::FORBIDDEN,
                "ADMIN_SCOPE_NOT_DELEGATABLE",
                &format!("scope '{raw_scope}' cannot be delegated via access requests"),
            ));
        }
        requested.insert(scope);
    }

    if requested.is_empty() {
        return Err(v1_error(
            StatusCode::BAD_REQUEST,
            "VALIDATION_ERROR",
            "at least one delegatable scope or preset_profile is required",
        ));
    }

    if let Err(msg) = validate_scope_dependencies(&requested) {
        return Err(v1_error(
            StatusCode::BAD_REQUEST,
            "SCOPE_DEPENDENCY_MISSING",
            &msg,
        ));
    }

    let idem_key = headers
        .get("Idempotency-Key")
        .and_then(|v| v.to_str().ok())
        .map(str::trim)
        .filter(|s| !s.is_empty() && s.len() <= 128)
        .map(ToString::to_string)
        .or_else(|| {
            body.idempotency_key
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty() && s.len() <= 128)
                .map(ToString::to_string)
        });

    let scopes_vec: Vec<&'static str> = requested.iter().map(AccessScope::as_str).collect();
    let scopes_json = serde_json::to_string(&scopes_vec).unwrap_or_else(|_| "[]".to_string());
    let ttl_secs = body.ttl_secs.unwrap_or(86_400);

    let (record, idempotent_replay) = michi_db::create_device_access_request_v2(
        &state.db,
        &principal.principal_id,
        principal.auth_kind.as_str(),
        &scopes_json,
        normalized_profile.as_deref(),
        body.reason.as_deref(),
        ttl_secs,
        idem_key.as_deref(),
    )
    .await
    .map_err(|e| {
        v1_error(
            StatusCode::SERVICE_UNAVAILABLE,
            "ACL_STORE_UNAVAILABLE",
            &format!("failed to persist access request: {e}"),
        )
    })?;

    Ok((
        if idempotent_replay {
            StatusCode::OK
        } else {
            StatusCode::CREATED
        },
        Json(serde_json::json!({
            "request": serialize_request(record),
            "idempotent": idempotent_replay,
        })),
    ))
}

// ── Admin Grant Management API (MSH02 + R3-B03) ──────────────────────────────

pub async fn admin_list_grants_handler(
    State(state): State<AppState>,
) -> Result<Json<serde_json::Value>, (StatusCode, Json<serde_json::Value>)> {
    let grants = michi_db::list_device_access_grants(&state.db)
        .await
        .map_err(|e| {
            v1_error(
                StatusCode::SERVICE_UNAVAILABLE,
                "ACL_STORE_UNAVAILABLE",
                &format!("failed to list grants: {e}"),
            )
        })?;

    let presets: Vec<serde_json::Value> = PresetProfile::ALL
        .iter()
        .map(|p| {
            let scopes: Vec<&'static str> =
                p.expand_scopes().into_iter().map(|s| s.as_str()).collect();
            serde_json::json!({
                "id": p.as_str(),
                "scopes": scopes,
            })
        })
        .collect();

    let delegatable_scopes: Vec<&'static str> = AccessScope::DELEGATABLE
        .iter()
        .map(AccessScope::as_str)
        .collect();

    Ok(Json(serde_json::json!({
        "grants": grants.into_iter().map(serialize_grant).collect::<Vec<_>>(),
        "presets": presets,
        "delegatable_scopes": delegatable_scopes,
    })))
}

pub async fn admin_get_grant_handler(
    State(state): State<AppState>,
    Path(principal_id): Path<String>,
) -> Result<Json<serde_json::Value>, (StatusCode, Json<serde_json::Value>)> {
    let record = michi_db::get_device_access_grant(&state.db, &principal_id)
        .await
        .map_err(|e| {
            v1_error(
                StatusCode::SERVICE_UNAVAILABLE,
                "ACL_STORE_UNAVAILABLE",
                &format!("failed to read grant: {e}"),
            )
        })?
        .ok_or_else(|| v1_error(StatusCode::NOT_FOUND, "GRANT_NOT_FOUND", "grant not found"))?;

    Ok(Json(serde_json::json!({
        "grant": serialize_grant(record),
    })))
}

#[derive(Debug, Deserialize, Serialize)]
pub struct UpsertGrantBody {
    pub principal_id: Option<String>,
    pub auth_kind: Option<String>,
    #[serde(default)]
    pub scopes: Vec<String>,
    pub preset_profile: Option<String>,
    pub resources: Option<serde_json::Value>,
    pub expires_at: Option<String>,
    pub note: Option<String>,
    #[serde(default)]
    pub expected_revision: Option<i64>,
}

fn validate_principal_id(raw: &str) -> Result<String, (StatusCode, Json<serde_json::Value>)> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.len() > 160 {
        return Err(v1_error(
            StatusCode::BAD_REQUEST,
            "INVALID_PRINCIPAL_ID",
            "principal_id must be non-empty and <= 160 chars",
        ));
    }
    let valid_prefix = trimmed.starts_with("home:")
        || trimmed.starts_with("device:")
        || trimmed.starts_with("user:");
    if !valid_prefix
        || trimmed
            .bytes()
            .any(|b| b.is_ascii_control() || b.is_ascii_whitespace())
    {
        return Err(v1_error(
            StatusCode::BAD_REQUEST,
            "INVALID_PRINCIPAL_ID",
            "principal_id must start with home:, device:, or user: with no whitespace",
        ));
    }
    Ok(trimmed.to_string())
}

fn infer_auth_kind(
    principal_id: &str,
    supplied: Option<&str>,
) -> Result<PrincipalAuthKind, (StatusCode, Json<serde_json::Value>)> {
    let inferred = if principal_id.starts_with("home:") {
        PrincipalAuthKind::HomeMember
    } else if principal_id.starts_with("device:") {
        PrincipalAuthKind::PinDevice
    } else {
        PrincipalAuthKind::NonAdminUser
    };
    if let Some(raw) = supplied {
        let parsed = PrincipalAuthKind::parse(raw).ok_or_else(|| {
            v1_error(
                StatusCode::BAD_REQUEST,
                "INVALID_AUTH_KIND",
                "auth_kind must be home_member, pin_device, or non_admin_user",
            )
        })?;
        if parsed == PrincipalAuthKind::AdminUser {
            return Err(v1_error(
                StatusCode::FORBIDDEN,
                "ADMIN_GRANT_FORBIDDEN",
                "device grants cannot create or elevate admin_user authority",
            ));
        }
        if parsed != inferred {
            return Err(v1_error(
                StatusCode::BAD_REQUEST,
                "AUTH_KIND_MISMATCH",
                "auth_kind does not match principal_id prefix",
            ));
        }
    }
    Ok(inferred)
}

type ApiError = (StatusCode, Json<serde_json::Value>);
type ResolvedDelegatedScopes = (BTreeSet<AccessScope>, Option<String>);

fn resolve_delegated_scopes(
    preset_profile: Option<&str>,
    explicit_scopes: &[String],
) -> Result<ResolvedDelegatedScopes, ApiError> {
    let mut set = BTreeSet::new();
    let mut normalized_profile = None;
    if let Some(raw_p) = preset_profile {
        let profile = PresetProfile::parse(raw_p).ok_or_else(|| {
            v1_error(
                StatusCode::BAD_REQUEST,
                "INVALID_PRESET_PROFILE",
                "unknown preset_profile",
            )
        })?;
        normalized_profile = Some(profile.as_str().to_string());
        set.extend(profile.expand_scopes());
    }
    for raw in explicit_scopes {
        let scope = AccessScope::parse(raw).ok_or_else(|| {
            v1_error(
                StatusCode::BAD_REQUEST,
                "INVALID_SCOPE",
                &format!("unknown scope: {raw}"),
            )
        })?;
        if scope.is_admin_only() {
            return Err(v1_error(
                StatusCode::FORBIDDEN,
                "ADMIN_SCOPE_NOT_DELEGATABLE",
                &format!("scope '{raw}' cannot be granted to a device/non-admin principal"),
            ));
        }
        set.insert(scope);
    }
    Ok((set, normalized_profile))
}

async fn apply_grant_upsert(
    state: &AppState,
    admin: &AuthenticatedPrincipal,
    principal_id: String,
    headers: &HeaderMap,
    body: UpsertGrantBody,
) -> Result<Json<serde_json::Value>, (StatusCode, Json<serde_json::Value>)> {
    let principal_id = validate_principal_id(&principal_id)?;
    let auth_kind = infer_auth_kind(&principal_id, body.auth_kind.as_deref())?;
    let expected_revision = parse_expected_revision(headers, body.expected_revision)?;
    let (scopes, normalized_profile) =
        resolve_delegated_scopes(body.preset_profile.as_deref(), &body.scopes)?;

    if let Err(msg) = validate_scope_dependencies(&scopes) {
        return Err(v1_error(
            StatusCode::BAD_REQUEST,
            "SCOPE_DEPENDENCY_MISSING",
            &msg,
        ));
    }

    if let Some(ref exp) = body.expires_at {
        chrono::DateTime::parse_from_rfc3339(exp).map_err(|_| {
            v1_error(
                StatusCode::BAD_REQUEST,
                "INVALID_EXPIRES_AT",
                "expires_at must be a valid RFC-3339 timestamp",
            )
        })?;
    }

    let resources_json = body
        .resources
        .as_ref()
        .map(|v| serde_json::to_string(v).unwrap_or_else(|_| "{}".to_string()))
        .unwrap_or_else(|| "{}".to_string());
    // Fail-closed validation BEFORE persistence (R3-B02)
    if let Err(msg) = parse_resources_json(&resources_json) {
        return Err(v1_error(StatusCode::BAD_REQUEST, "INVALID_RESOURCES", &msg));
    }

    let scopes_vec: Vec<&'static str> = scopes.iter().map(AccessScope::as_str).collect();
    let scopes_json = serde_json::to_string(&scopes_vec).unwrap_or_else(|_| "[]".to_string());
    let audit_details_json = serde_json::json!({
        "preset_profile": normalized_profile,
        "note": body.note,
    })
    .to_string();

    let server_identity = state.identity.michi_id().to_string();
    let input = michi_db::UpsertDeviceAccessGrantInput {
        principal_id: principal_id.clone(),
        server_identity,
        auth_kind: auth_kind.as_str().to_string(),
        scopes_json,
        resources_json,
        preset_profile: normalized_profile,
        issued_by: admin.principal_id.clone(),
        expires_at: body.expires_at,
        audit_details_json,
    };

    // R4-A04: Linearize grant/allowlist mutation against concurrent AirCat Push publication.
    let _fence = state
        .publication_fence
        .lock_principal_mutation(&principal_id)
        .await;

    let record = michi_db::upsert_device_access_grant_cas(&state.db, &input, expected_revision)
        .await
        .map_err(|e| match e {
            michi_db::GrantCasError::RevisionConflict { expected, actual } => v1_error_details(
                StatusCode::CONFLICT,
                "GRANT_REVISION_CONFLICT",
                "grant revision mismatch; refresh and retry",
                serde_json::json!({ "expected_revision": expected, "actual_revision": actual }),
            ),
            other => v1_error(
                StatusCode::SERVICE_UNAVAILABLE,
                "ACL_STORE_UNAVAILABLE",
                &format!("failed to persist grant: {other:?}"),
            ),
        })?;

    // Targeted event for SSE / WebSocket consumers without leaking secrets.
    let _ = state.tx.send(
        serde_json::json!({
            "type": "access_grant_updated",
            "target_principal_id": record.principal_id,
            "grant_revision": record.grant_revision,
        })
        .to_string(),
    );

    Ok(Json(serde_json::json!({
        "grant": serialize_grant(record),
    })))
}

pub async fn admin_upsert_grant_handler(
    State(state): State<AppState>,
    Extension(admin): Extension<AuthenticatedPrincipal>,
    headers: HeaderMap,
    Json(body): Json<UpsertGrantBody>,
) -> Result<Json<serde_json::Value>, (StatusCode, Json<serde_json::Value>)> {
    let pid = body.principal_id.clone().ok_or_else(|| {
        v1_error(
            StatusCode::BAD_REQUEST,
            "INVALID_PRINCIPAL_ID",
            "principal_id is required",
        )
    })?;
    apply_grant_upsert(&state, &admin, pid, &headers, body).await
}

pub async fn admin_put_grant_handler(
    State(state): State<AppState>,
    Extension(admin): Extension<AuthenticatedPrincipal>,
    Path(principal_id): Path<String>,
    headers: HeaderMap,
    Json(body): Json<UpsertGrantBody>,
) -> Result<Json<serde_json::Value>, (StatusCode, Json<serde_json::Value>)> {
    apply_grant_upsert(&state, &admin, principal_id, &headers, body).await
}

#[derive(Debug, Deserialize, Default)]
pub struct RevokeGrantQuery {
    pub reason: Option<String>,
    pub expected_revision: Option<i64>,
}

pub async fn admin_revoke_grant_handler(
    State(state): State<AppState>,
    Extension(admin): Extension<AuthenticatedPrincipal>,
    Path(principal_id): Path<String>,
    headers: HeaderMap,
    Query(query): Query<RevokeGrantQuery>,
) -> Result<Json<serde_json::Value>, (StatusCode, Json<serde_json::Value>)> {
    let principal_id = validate_principal_id(&principal_id)?;
    let auth_kind = infer_auth_kind(&principal_id, None)?;
    let expected_revision = parse_expected_revision(&headers, query.expected_revision)?;
    let server_identity = state.identity.michi_id().to_string();

    // R4-A04: Linearize grant revocation against concurrent AirCat Push publication.
    let _fence = state
        .publication_fence
        .lock_principal_mutation(&principal_id)
        .await;

    let record = michi_db::revoke_device_access_grant_cas(
        &state.db,
        &principal_id,
        &server_identity,
        auth_kind.as_str(),
        &admin.principal_id,
        query.reason.as_deref(),
        expected_revision,
    )
    .await
    .map_err(|e| match e {
        michi_db::GrantCasError::RevisionConflict { expected, actual } => v1_error_details(
            StatusCode::CONFLICT,
            "GRANT_REVISION_CONFLICT",
            "grant revision mismatch during revocation; refresh and retry",
            serde_json::json!({ "expected_revision": expected, "actual_revision": actual }),
        ),
        other => v1_error(
            StatusCode::SERVICE_UNAVAILABLE,
            "ACL_STORE_UNAVAILABLE",
            &format!("failed to revoke grant: {other:?}"),
        ),
    })?;

    let _ = state.tx.send(
        serde_json::json!({
            "type": "access_grant_revoked",
            "target_principal_id": record.principal_id,
            "grant_revision": record.grant_revision,
        })
        .to_string(),
    );

    Ok(Json(serde_json::json!({
        "status": "revoked",
        "grant": serialize_grant(record),
    })))
}

#[derive(Debug, Deserialize, Default)]
pub struct ListRequestsQuery {
    pub status: Option<String>,
    pub limit: Option<usize>,
    pub offset: Option<usize>,
}

pub async fn admin_list_requests_handler(
    State(state): State<AppState>,
    Query(query): Query<ListRequestsQuery>,
) -> Result<Json<serde_json::Value>, (StatusCode, Json<serde_json::Value>)> {
    let rows = michi_db::list_device_access_requests(&state.db, query.status.as_deref())
        .await
        .map_err(|e| {
            v1_error(
                StatusCode::SERVICE_UNAVAILABLE,
                "ACL_STORE_UNAVAILABLE",
                &format!("failed to list access requests: {e}"),
            )
        })?;
    let total = rows.len();
    let offset = query.offset.unwrap_or(0);
    let limit = query.limit.unwrap_or(50).clamp(1, 200);
    let page: Vec<serde_json::Value> = rows
        .into_iter()
        .skip(offset)
        .take(limit)
        .map(serialize_request)
        .collect();
    Ok(Json(serde_json::json!({
        "requests": page,
        "total": total,
        "limit": limit,
        "offset": offset,
    })))
}

#[derive(Debug, Deserialize, Default)]
pub struct ResolveRequestBody {
    pub scopes: Option<Vec<String>>,
    pub preset_profile: Option<String>,
    pub resources: Option<serde_json::Value>,
    pub expires_at: Option<String>,
    pub note: Option<String>,
}

/// Atomically approves a pending access request, strictly enforcing subset-only approval (R3-B03).
pub async fn admin_approve_request_handler(
    State(state): State<AppState>,
    Extension(admin): Extension<AuthenticatedPrincipal>,
    Path(request_id): Path<String>,
    body: Option<Json<ResolveRequestBody>>,
) -> Result<Json<serde_json::Value>, (StatusCode, Json<serde_json::Value>)> {
    let req = michi_db::get_device_access_request(&state.db, &request_id)
        .await
        .map_err(|e| {
            v1_error(
                StatusCode::SERVICE_UNAVAILABLE,
                "ACL_STORE_UNAVAILABLE",
                &format!("failed to read access request: {e}"),
            )
        })?
        .ok_or_else(|| {
            v1_error(
                StatusCode::NOT_FOUND,
                "REQUEST_NOT_FOUND",
                "access request not found",
            )
        })?;

    if req.status != "pending" {
        return Err(v1_error(
            StatusCode::CONFLICT,
            "REQUEST_ALREADY_RESOLVED",
            "access request is no longer pending",
        ));
    }

    let _fence = state
        .publication_fence
        .lock_principal_mutation(&req.principal_id)
        .await;

    let requested_set =
        crate::access::parse_scopes_json(&req.requested_scopes_json).map_err(|e| {
            v1_error(
                StatusCode::SERVICE_UNAVAILABLE,
                "ACL_STORE_CORRUPT",
                &format!("corrupt requested scopes on request: {e}"),
            )
        })?;

    let body = body.map(|b| b.0).unwrap_or_default();
    let (approved_scopes, normalized_profile) =
        if body.scopes.is_some() || body.preset_profile.is_some() {
            resolve_delegated_scopes(
                body.preset_profile.as_deref(),
                body.scopes.as_deref().unwrap_or(&[]),
            )?
        } else {
            (requested_set.clone(), req.requested_profile.clone())
        };

    if approved_scopes.is_empty() {
        return Err(v1_error(
            StatusCode::BAD_REQUEST,
            "VALIDATION_ERROR",
            "at least one scope must be approved (use reject endpoint to deny all)",
        ));
    }

    // R3-B03: Admin approving a request may ONLY approve a subset of requested scopes!
    if !approved_scopes.is_subset(&requested_set) {
        return Err(v1_error(
            StatusCode::BAD_REQUEST,
            "APPROVAL_EXCEEDS_REQUESTED_SCOPES",
            "approved scopes must be a subset of requested scopes; use explicit grant upsert for additional scopes",
        ));
    }

    if let Err(msg) = validate_scope_dependencies(&approved_scopes) {
        return Err(v1_error(
            StatusCode::BAD_REQUEST,
            "SCOPE_DEPENDENCY_MISSING",
            &msg,
        ));
    }

    if let Some(ref exp) = body.expires_at {
        chrono::DateTime::parse_from_rfc3339(exp).map_err(|_| {
            v1_error(
                StatusCode::BAD_REQUEST,
                "INVALID_EXPIRES_AT",
                "expires_at must be a valid RFC-3339 timestamp",
            )
        })?;
    }

    let resources_json = body
        .resources
        .as_ref()
        .map(|v| serde_json::to_string(v).unwrap_or_else(|_| "{}".to_string()))
        .unwrap_or_else(|| "{}".to_string());
    if let Err(msg) = parse_resources_json(&resources_json) {
        return Err(v1_error(StatusCode::BAD_REQUEST, "INVALID_RESOURCES", &msg));
    }

    let is_partial = approved_scopes.len() < requested_set.len();
    let resolution_status = if is_partial {
        "approved_partial"
    } else {
        "approved"
    };

    let scopes_vec: Vec<&'static str> = approved_scopes.iter().map(AccessScope::as_str).collect();
    let scopes_json = serde_json::to_string(&scopes_vec).unwrap_or_else(|_| "[]".to_string());
    let grant_input = michi_db::UpsertDeviceAccessGrantInput {
        principal_id: req.principal_id.clone(),
        server_identity: state.identity.michi_id().to_string(),
        auth_kind: req.auth_kind.clone(),
        scopes_json,
        resources_json,
        preset_profile: normalized_profile,
        issued_by: admin.principal_id.clone(),
        expires_at: body.expires_at,
        audit_details_json: serde_json::json!({
            "request_id": request_id,
            "partial": is_partial,
            "note": body.note,
        })
        .to_string(),
    };

    let (resolved_req, updated_grant) = michi_db::approve_device_access_request_atomic(
        &state.db,
        &request_id,
        &grant_input,
        resolution_status,
        body.note.as_deref(),
    )
    .await
    .map_err(|e| match e {
        michi_db::GrantCasError::RequestNotFound => v1_error(
            StatusCode::NOT_FOUND,
            "REQUEST_NOT_FOUND",
            "access request not found",
        ),
        michi_db::GrantCasError::RequestNotPending => v1_error(
            StatusCode::CONFLICT,
            "REQUEST_ALREADY_RESOLVED",
            "access request is no longer pending",
        ),
        michi_db::GrantCasError::RequestExpired => v1_error(
            StatusCode::GONE,
            "REQUEST_EXPIRED",
            "access request has expired",
        ),
        other => v1_error(
            StatusCode::SERVICE_UNAVAILABLE,
            "ACL_STORE_UNAVAILABLE",
            &format!("failed to finalize request approval: {other:?}"),
        ),
    })?;

    let _ = state.tx.send(
        serde_json::json!({
            "type": "access_grant_updated",
            "target_principal_id": updated_grant.principal_id,
            "grant_revision": updated_grant.grant_revision,
        })
        .to_string(),
    );

    Ok(Json(serde_json::json!({
        "status": resolution_status,
        "partial": is_partial,
        "request": serialize_request(resolved_req),
        "grant": serialize_grant(updated_grant),
    })))
}

pub async fn admin_reject_request_handler(
    State(state): State<AppState>,
    Extension(admin): Extension<AuthenticatedPrincipal>,
    Path(request_id): Path<String>,
    body: Option<Json<ResolveRequestBody>>,
) -> Result<Json<serde_json::Value>, (StatusCode, Json<serde_json::Value>)> {
    let note = body.and_then(|b| b.0.note);
    let resolved = michi_db::mark_device_access_request_resolved(
        &state.db,
        &request_id,
        "rejected",
        &admin.principal_id,
        note.as_deref(),
    )
    .await
    .map_err(|e| {
        v1_error(
            StatusCode::SERVICE_UNAVAILABLE,
            "ACL_STORE_UNAVAILABLE",
            &format!("failed to reject request: {e}"),
        )
    })?
    .ok_or_else(|| {
        v1_error(
            StatusCode::CONFLICT,
            "REQUEST_NOT_PENDING",
            "access request not found or already resolved",
        )
    })?;

    Ok(Json(serde_json::json!({
        "status": "rejected",
        "request": serialize_request(resolved),
    })))
}

#[derive(Debug, Deserialize, Default)]
pub struct AuditQuery {
    pub limit: Option<i64>,
}

pub async fn admin_list_audit_handler(
    State(state): State<AppState>,
    Query(query): Query<AuditQuery>,
) -> Result<Json<serde_json::Value>, (StatusCode, Json<serde_json::Value>)> {
    let entries = michi_db::list_device_access_audit(&state.db, query.limit.unwrap_or(100))
        .await
        .map_err(|e| {
            v1_error(
                StatusCode::SERVICE_UNAVAILABLE,
                "ACL_STORE_UNAVAILABLE",
                &format!("failed to read access audit: {e}"),
            )
        })?;
    Ok(Json(serde_json::json!({ "entries": entries })))
}

// ── Admin Global Hub Policies API (R3-B01) ───────────────────────────────────

pub async fn admin_get_policies_handler(
    State(state): State<AppState>,
) -> Result<Json<serde_json::Value>, (StatusCode, Json<serde_json::Value>)> {
    let policies = michi_db::get_global_hub_policies(&state.db)
        .await
        .map_err(|e| {
            v1_error(
                StatusCode::SERVICE_UNAVAILABLE,
                "ACL_STORE_UNAVAILABLE",
                &format!("failed to load global policies: {e}"),
            )
        })?;
    Ok(Json(serde_json::json!({ "policies": policies })))
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct UpdateGlobalPoliciesBody {
    pub remote_control_enabled: Option<bool>,
    pub remote_catalog_enabled: Option<bool>,
    pub aircat_pull_enabled: Option<bool>,
    pub aircat_push_enabled: Option<bool>,
    pub sync_delegation_enabled: Option<bool>,
    pub safe_settings_delegation_enabled: Option<bool>,
    pub fresh_pin_default_profile: Option<String>,
}

pub async fn admin_update_policies_handler(
    State(state): State<AppState>,
    Extension(admin): Extension<AuthenticatedPrincipal>,
    Json(body): Json<UpdateGlobalPoliciesBody>,
) -> Result<Json<serde_json::Value>, (StatusCode, Json<serde_json::Value>)> {
    // R4-A04: Linearize global policy updates against concurrent AirCat Push publication.
    let _fence = state.publication_fence.lock_global_policy_mutation().await;

    let mut current = michi_db::get_global_hub_policies(&state.db)
        .await
        .map_err(|e| {
            v1_error(
                StatusCode::SERVICE_UNAVAILABLE,
                "ACL_STORE_UNAVAILABLE",
                &format!("failed to load global policies: {e}"),
            )
        })?;

    if let Some(v) = body.remote_control_enabled {
        current.remote_control_enabled = v;
    }
    if let Some(v) = body.remote_catalog_enabled {
        current.remote_catalog_enabled = v;
    }
    if let Some(v) = body.aircat_pull_enabled {
        current.aircat_pull_enabled = v;
    }
    if let Some(v) = body.aircat_push_enabled {
        current.aircat_push_enabled = v;
    }
    if let Some(v) = body.sync_delegation_enabled {
        current.sync_delegation_enabled = v;
    }
    if let Some(v) = body.safe_settings_delegation_enabled {
        current.safe_settings_delegation_enabled = v;
    }
    if let Some(ref prof) = body.fresh_pin_default_profile {
        if prof != "library_only" && prof != "none" {
            return Err(v1_error(
                StatusCode::BAD_REQUEST,
                "INVALID_DEFAULT_PROFILE",
                "fresh_pin_default_profile must be 'library_only' or 'none'",
            ));
        }
        current.fresh_pin_default_profile = prof.clone();
    }

    let updated = michi_db::update_global_hub_policies(&state.db, &current, &admin.principal_id)
        .await
        .map_err(|e| {
            v1_error(
                StatusCode::SERVICE_UNAVAILABLE,
                "ACL_STORE_UNAVAILABLE",
                &format!("failed to persist global policies: {e}"),
            )
        })?;

    Ok(Json(serde_json::json!({
        "status": "updated",
        "policies": updated,
    })))
}
