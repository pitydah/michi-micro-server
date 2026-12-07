use axum::{
    extract::{Extension, Path, Query, State},
    http::StatusCode,
    Json,
};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

use crate::access::{AccessScope, AuthenticatedPrincipal, PresetProfile, PrincipalAuthKind};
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

fn serialize_grant(rec: michi_db::DeviceAccessGrantRecord) -> serde_json::Value {
    let scopes: Vec<String> = serde_json::from_str(&rec.scopes_json).unwrap_or_default();
    let resources: serde_json::Value =
        serde_json::from_str(&rec.resources_json).unwrap_or_else(|_| serde_json::json!({}));
    serde_json::json!({
        "principal_id": rec.principal_id,
        "server_identity": rec.server_identity,
        "auth_kind": rec.auth_kind,
        "grant_revision": rec.grant_revision,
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

/// GET /api/v1/access/me
///
/// Returns the caller's verified principal identity, effective scopes, grant revision,
/// service enablement states, and machine-readable deny reasons.
pub async fn access_me_handler(
    State(state): State<AppState>,
    Extension(principal): Extension<AuthenticatedPrincipal>,
) -> Json<serde_json::Value> {
    let disabled = state.disabled_modules.read().await;
    let playback_enabled = !disabled.contains("playback");
    let sync_enabled = !disabled.contains("sync");
    let stream_enabled = !disabled.contains("stream");
    let scan_enabled = !disabled.contains("scan");
    drop(disabled);

    let aircat_enabled = !state.home_root_authority.home_id().is_empty();

    let mut denied_reasons = serde_json::Map::new();
    let check_cap = |scope: AccessScope,
                     service_ok: bool,
                     service_code: &str,
                     reasons: &mut serde_json::Map<String, serde_json::Value>|
     -> bool {
        if !principal.has_scope(scope) {
            reasons.insert(
                scope.as_str().to_string(),
                serde_json::Value::String("SCOPE_NOT_GRANTED".to_string()),
            );
            return false;
        }
        if !service_ok {
            reasons.insert(
                scope.as_str().to_string(),
                serde_json::Value::String(service_code.to_string()),
            );
            return false;
        }
        true
    };

    let can_catalog_read = check_cap(AccessScope::CatalogRead, true, "", &mut denied_reasons);
    let can_stream = check_cap(
        AccessScope::CatalogRead,
        stream_enabled,
        "MODULE_DISABLED",
        &mut denied_reasons,
    );
    let can_playlist_read = check_cap(AccessScope::PlaylistRead, true, "", &mut denied_reasons);
    let can_playlist_write = check_cap(AccessScope::PlaylistWrite, true, "", &mut denied_reasons);
    let can_playback_read = check_cap(
        AccessScope::PlaybackRead,
        playback_enabled,
        "MODULE_DISABLED",
        &mut denied_reasons,
    );
    let can_playback_control = check_cap(
        AccessScope::PlaybackControl,
        playback_enabled,
        "MODULE_DISABLED",
        &mut denied_reasons,
    );
    let can_queue_write = check_cap(
        AccessScope::QueueWrite,
        playback_enabled,
        "MODULE_DISABLED",
        &mut denied_reasons,
    );
    let can_output_read = check_cap(AccessScope::OutputRead, true, "", &mut denied_reasons);
    let can_output_control = check_cap(
        AccessScope::OutputControl,
        playback_enabled,
        "MODULE_DISABLED",
        &mut denied_reasons,
    );
    let can_rooms_manage = check_cap(AccessScope::RoomsManage, true, "", &mut denied_reasons);
    let can_aircat_pull = check_cap(
        AccessScope::AircatPull,
        stream_enabled,
        "MODULE_DISABLED",
        &mut denied_reasons,
    );
    let can_aircat_push = check_cap(AccessScope::AircatPush, true, "", &mut denied_reasons);
    let can_sync_read = check_cap(
        AccessScope::SyncRead,
        sync_enabled,
        "MODULE_DISABLED",
        &mut denied_reasons,
    );
    let can_sync_write = check_cap(
        AccessScope::SyncWrite,
        sync_enabled,
        "MODULE_DISABLED",
        &mut denied_reasons,
    );
    let can_library_maintenance = check_cap(
        AccessScope::LibraryMaintenance,
        scan_enabled,
        "MODULE_DISABLED",
        &mut denied_reasons,
    );
    let can_settings_safe = check_cap(
        AccessScope::SettingsWriteSafe,
        true,
        "",
        &mut denied_reasons,
    );

    Json(serde_json::json!({
        "schema": "michi.hub.access.me.v1",
        "principal_id": principal.principal_id,
        "auth_kind": principal.auth_kind.as_str(),
        "is_admin": principal.is_admin(),
        "server_identity": principal.server_identity,
        "home_id": principal.home_id,
        "grant_revision": principal.grant_revision,
        "explicit_grant": principal.explicit_grant,
        "preset_profile": principal.preset_profile,
        "expires_at": principal.expires_at,
        "scopes": principal.scope_names(),
        "services": {
            "playback": playback_enabled,
            "sync": sync_enabled,
            "remote_sync": state.config.remote_sync,
            "stream": stream_enabled,
            "scan": scan_enabled,
            "aircat": aircat_enabled,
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
    }))
}

#[derive(Debug, Deserialize)]
pub struct CreateAccessRequestBody {
    #[serde(default)]
    pub scopes: Vec<String>,
    pub preset_profile: Option<String>,
    pub reason: Option<String>,
}

/// POST /api/v1/access/requests
///
/// Allows an authenticated principal to request additional Hub scopes from the administrator.
/// Ownership is derived strictly from `AuthenticatedPrincipal`.
pub async fn create_access_request_handler(
    State(state): State<AppState>,
    Extension(principal): Extension<AuthenticatedPrincipal>,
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

    let scopes_vec: Vec<&'static str> = requested.iter().map(AccessScope::as_str).collect();
    let scopes_json = serde_json::to_string(&scopes_vec).unwrap_or_else(|_| "[]".to_string());

    let record = michi_db::create_device_access_request(
        &state.db,
        &principal.principal_id,
        principal.auth_kind.as_str(),
        &scopes_json,
        normalized_profile.as_deref(),
        body.reason.as_deref(),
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
        StatusCode::CREATED,
        Json(serde_json::json!({
            "request": serialize_request(record),
        })),
    ))
}

// ── Admin Grant Management API (MSH02) ───────────────────────────────────────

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
    body: UpsertGrantBody,
) -> Result<Json<serde_json::Value>, (StatusCode, Json<serde_json::Value>)> {
    let principal_id = validate_principal_id(&principal_id)?;
    let auth_kind = infer_auth_kind(&principal_id, body.auth_kind.as_deref())?;
    let (scopes, normalized_profile) =
        resolve_delegated_scopes(body.preset_profile.as_deref(), &body.scopes)?;

    if let Some(ref exp) = body.expires_at {
        chrono::DateTime::parse_from_rfc3339(exp).map_err(|_| {
            v1_error(
                StatusCode::BAD_REQUEST,
                "INVALID_EXPIRES_AT",
                "expires_at must be a valid RFC-3339 timestamp",
            )
        })?;
    }

    let scopes_vec: Vec<&'static str> = scopes.iter().map(AccessScope::as_str).collect();
    let scopes_json = serde_json::to_string(&scopes_vec).unwrap_or_else(|_| "[]".to_string());
    let resources_json = body
        .resources
        .as_ref()
        .map(|v| serde_json::to_string(v).unwrap_or_else(|_| "{}".to_string()))
        .unwrap_or_else(|| "{}".to_string());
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

    let record = michi_db::upsert_device_access_grant(&state.db, &input)
        .await
        .map_err(|e| {
            v1_error(
                StatusCode::SERVICE_UNAVAILABLE,
                "ACL_STORE_UNAVAILABLE",
                &format!("failed to persist grant: {e}"),
            )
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
    Json(body): Json<UpsertGrantBody>,
) -> Result<Json<serde_json::Value>, (StatusCode, Json<serde_json::Value>)> {
    let pid = body.principal_id.clone().ok_or_else(|| {
        v1_error(
            StatusCode::BAD_REQUEST,
            "INVALID_PRINCIPAL_ID",
            "principal_id is required",
        )
    })?;
    apply_grant_upsert(&state, &admin, pid, body).await
}

pub async fn admin_put_grant_handler(
    State(state): State<AppState>,
    Extension(admin): Extension<AuthenticatedPrincipal>,
    Path(principal_id): Path<String>,
    Json(body): Json<UpsertGrantBody>,
) -> Result<Json<serde_json::Value>, (StatusCode, Json<serde_json::Value>)> {
    apply_grant_upsert(&state, &admin, principal_id, body).await
}

#[derive(Debug, Deserialize, Default)]
pub struct RevokeGrantQuery {
    pub reason: Option<String>,
}

pub async fn admin_revoke_grant_handler(
    State(state): State<AppState>,
    Extension(admin): Extension<AuthenticatedPrincipal>,
    Path(principal_id): Path<String>,
    Query(query): Query<RevokeGrantQuery>,
) -> Result<Json<serde_json::Value>, (StatusCode, Json<serde_json::Value>)> {
    let principal_id = validate_principal_id(&principal_id)?;
    let auth_kind = infer_auth_kind(&principal_id, None)?;
    let server_identity = state.identity.michi_id().to_string();

    let record = michi_db::revoke_device_access_grant(
        &state.db,
        &principal_id,
        &server_identity,
        auth_kind.as_str(),
        &admin.principal_id,
        query.reason.as_deref(),
    )
    .await
    .map_err(|e| {
        v1_error(
            StatusCode::SERVICE_UNAVAILABLE,
            "ACL_STORE_UNAVAILABLE",
            &format!("failed to revoke grant: {e}"),
        )
    })?;

    // Targeted SSE / transfer revocation notice ONLY for this principal.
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
    Ok(Json(serde_json::json!({
        "requests": rows.into_iter().map(serialize_request).collect::<Vec<_>>(),
    })))
}

#[derive(Debug, Deserialize, Default)]
pub struct ResolveRequestBody {
    pub scopes: Option<Vec<String>>,
    pub preset_profile: Option<String>,
    pub expires_at: Option<String>,
    pub note: Option<String>,
}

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

    let body = body.map(|b| b.0).unwrap_or_default();
    let scopes_to_grant: Vec<String> = match body.scopes {
        Some(s) => s,
        None => serde_json::from_str(&req.requested_scopes_json).unwrap_or_default(),
    };
    let profile_to_grant = body.preset_profile.or(req.requested_profile.clone());

    let upsert_resp = apply_grant_upsert(
        &state,
        &admin,
        req.principal_id.clone(),
        UpsertGrantBody {
            principal_id: Some(req.principal_id.clone()),
            auth_kind: Some(req.auth_kind.clone()),
            scopes: scopes_to_grant,
            preset_profile: profile_to_grant,
            resources: None,
            expires_at: body.expires_at,
            note: body.note.clone(),
        },
    )
    .await?;

    let resolved = michi_db::mark_device_access_request_resolved(
        &state.db,
        &request_id,
        "approved",
        &admin.principal_id,
        body.note.as_deref(),
    )
    .await
    .map_err(|e| {
        v1_error(
            StatusCode::SERVICE_UNAVAILABLE,
            "ACL_STORE_UNAVAILABLE",
            &format!("failed to finalize request approval: {e}"),
        )
    })?;

    Ok(Json(serde_json::json!({
        "status": "approved",
        "request": resolved.map(serialize_request),
        "grant": upsert_resp.0.get("grant").cloned().unwrap_or(serde_json::Value::Null),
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
