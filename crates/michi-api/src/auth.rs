use std::sync::Arc;

use argon2::{
    password_hash::{rand_core::OsRng, PasswordHash, PasswordHasher, PasswordVerifier, SaltString},
    Argon2,
};
use axum::{
    extract::{Request, State},
    http::StatusCode,
    middleware::Next,
    response::{IntoResponse, Json, Response},
    routing::{get, post},
    Router,
};
use serde::{Deserialize, Serialize};
use serde_json::json;
use tokio::sync::RwLock;
use utoipa::ToSchema;
use uuid::Uuid;

use crate::AppState;
use base64::Engine;

const SESSION_DURATION: std::time::Duration = std::time::Duration::from_secs(24 * 60 * 60);

/// Extract a Bearer token from the Authorization header or michi_web_session cookie
#[allow(dead_code)]
pub fn extract_bearer_token(request: &Request) -> Option<String> {
    extract_token(request)
}

/// Helper to determine if the request arrived over verified HTTPS (direct TLS
/// or strictly consistent trusted reverse proxy headers).
fn is_secure_request(
    direct_tls: bool,
    connect_info: Option<axum::extract::ConnectInfo<std::net::SocketAddr>>,
    headers: &axum::http::HeaderMap,
    config: &michi_config::Config,
) -> bool {
    if direct_tls {
        return true;
    }
    let peer_ip = connect_info.map(|axum::extract::ConnectInfo(addr)| addr.ip());
    crate::home_tls_policy::HomeTlsTransportPolicy::is_trusted_proxy_https_with_config(
        config, peer_ip, headers,
    )
}

/// Helper to build Set-Cookie header for michi_web_session
fn make_session_cookie(token: &str, max_age_secs: u64, secure: bool) -> String {
    if max_age_secs == 0 {
        format!(
            "michi_web_session=; HttpOnly; SameSite=Strict; Path=/; Max-Age=0; Expires=Thu, 01 Jan 1970 00:00:00 GMT{}",
            if secure { "; Secure" } else { "" }
        )
    } else {
        format!(
            "michi_web_session={token}; HttpOnly; SameSite=Strict; Path=/; Max-Age={max_age_secs}{}",
            if secure { "; Secure" } else { "" }
        )
    }
}

pub(crate) fn has_authorization_header(headers: &axum::http::HeaderMap) -> bool {
    headers.contains_key(axum::http::header::AUTHORIZATION)
}

pub(crate) fn extract_bearer_token_from_headers(headers: &axum::http::HeaderMap) -> Option<String> {
    let mut values = headers.get_all(axum::http::header::AUTHORIZATION).iter();
    let first = values.next()?;
    // Reject multiple Authorization headers fail-closed.
    if values.next().is_some() {
        return None;
    }
    let auth_header = first.to_str().ok()?;
    let token = auth_header.strip_prefix("Bearer ")?.trim();
    if token.is_empty() {
        None
    } else {
        Some(token.to_string())
    }
}

pub(crate) fn extract_cookie_token(headers: &axum::http::HeaderMap) -> Option<String> {
    for cookie_hdr in headers.get_all(axum::http::header::COOKIE) {
        let Ok(cookie_header) = cookie_hdr.to_str() else {
            continue;
        };
        for cookie in cookie_header.split(';') {
            let cookie = cookie.trim();
            if let Some(val) = cookie.strip_prefix("michi_web_session=") {
                let t = val.trim();
                if !t.is_empty() {
                    return Some(t.to_string());
                }
            }
        }
    }
    None
}

/// Extracts authentication token from HTTP headers without insecure Bearer-to-Cookie fallback:
/// if an `Authorization` header is present at all, ONLY that header is inspected (never falling
/// back to `Cookie: michi_web_session`).
pub(crate) fn extract_token_from_headers(headers: &axum::http::HeaderMap) -> Option<String> {
    if has_authorization_header(headers) {
        return extract_bearer_token_from_headers(headers);
    }
    extract_cookie_token(headers)
}

fn extract_token(request: &Request) -> Option<String> {
    extract_token_from_headers(request.headers())
}

/// Resolve the device_id from a request using either link tokens or auth sessions
#[allow(dead_code)]
pub async fn resolve_device_id(state: &AppState, request: &Request) -> Option<Uuid> {
    let token = extract_bearer_token(request)?;
    // Try link token (v1 pairing)
    if let Ok(device_id) = state
        .token_store
        .validate(&token, michi_link::TokenType::Device)
        .await
    {
        return Some(device_id);
    }
    // Try auth session login
    if state.auth_enabled {
        state.auth_sessions.extract_user_id(&token).await
    } else {
        None
    }
}

#[derive(Debug, Clone)]
pub struct SessionData {
    pub expiry: std::time::Instant,
    pub user_id: Uuid,
}

#[derive(Debug, Clone)]
pub struct AuthState {
    pub db: Option<sqlx::SqlitePool>,
    pub sessions: Arc<RwLock<std::collections::HashMap<String, SessionData>>>,
}

pub fn hash_token(token: &str) -> String {
    use sha2::{Digest, Sha256};
    let mut hasher = Sha256::new();
    hasher.update(token.as_bytes());
    format!("{:x}", hasher.finalize())
}

impl Default for AuthState {
    fn default() -> Self {
        Self::new()
    }
}

impl AuthState {
    pub fn new() -> Self {
        Self {
            db: None,
            sessions: Arc::new(RwLock::new(std::collections::HashMap::new())),
        }
    }

    pub fn new_with_db(db: sqlx::SqlitePool) -> Self {
        Self {
            db: Some(db),
            sessions: Arc::new(RwLock::new(std::collections::HashMap::new())),
        }
    }

    pub async fn create_session(&self, user_id: Uuid) -> Result<String, String> {
        let mut random_bytes = [0u8; 32];
        rand::RngCore::fill_bytes(&mut rand::rngs::OsRng, &mut random_bytes);
        let token = base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(random_bytes);
        let token_hash = hash_token(&token);
        let now = chrono::Utc::now();
        let expires_at_dt = now
            + chrono::Duration::from_std(SESSION_DURATION)
                .unwrap_or_else(|_| chrono::Duration::days(1));
        let created_at = now.to_rfc3339();
        let expires_at = expires_at_dt.to_rfc3339();

        if let Some(ref db) = self.db {
            michi_db::create_auth_session(db, &token_hash, &user_id, &created_at, &expires_at)
                .await
                .map_err(|e| format!("failed to persist session to database: {e}"))?;
        }

        let mut sessions = self.sessions.write().await;
        sessions.insert(
            token.clone(),
            SessionData {
                expiry: std::time::Instant::now() + SESSION_DURATION,
                user_id,
            },
        );
        Ok(token)
    }

    pub async fn validate(&self, token: &str) -> bool {
        self.extract_user_id(token).await.is_some()
    }

    pub async fn extract_user_id(&self, token: &str) -> Option<Uuid> {
        // 1. Check in-memory session cache first
        let cached_user_id = {
            let sessions = self.sessions.read().await;
            if let Some(data) = sessions.get(token) {
                if data.expiry > std::time::Instant::now() {
                    Some(data.user_id)
                } else {
                    None
                }
            } else {
                None
            }
        };

        if let Some(user_id) = cached_user_id {
            // Verify user still exists in database if DB is configured
            if let Some(ref db) = self.db {
                if let Ok(Some(_)) = michi_db::get_user_by_id(db, &user_id).await {
                    return Some(user_id);
                } else {
                    // Orphaned session whose user no longer exists - invalidate immediately
                    let token_clone = token.to_string();
                    let auth_clone = self.clone();
                    tokio::spawn(async move {
                        let _ = auth_clone.invalidate(&token_clone).await;
                    });
                    return None;
                }
            } else {
                return Some(user_id);
            }
        }

        // 2. Check SQLite persistent store if configured
        if let Some(ref db) = self.db {
            let token_hash = hash_token(token);
            if let Ok(Some((user_id, expires_at_str))) =
                michi_db::get_auth_session(db, &token_hash).await
            {
                if let Ok(exp) = chrono::DateTime::parse_from_rfc3339(&expires_at_str) {
                    let now = chrono::Utc::now();
                    if exp > now {
                        // Check if user still exists in database
                        if let Ok(Some(_)) = michi_db::get_user_by_id(db, &user_id).await {
                            let remaining = exp
                                .signed_duration_since(now)
                                .to_std()
                                .unwrap_or(std::time::Duration::from_secs(60));
                            let now_str = now.to_rfc3339();
                            let db_clone = db.clone();
                            let th = token_hash.clone();
                            tokio::spawn(async move {
                                let _ =
                                    michi_db::touch_auth_session(&db_clone, &th, &now_str).await;
                            });

                            let mut sessions = self.sessions.write().await;
                            sessions.insert(
                                token.to_string(),
                                SessionData {
                                    expiry: std::time::Instant::now() + remaining,
                                    user_id,
                                },
                            );
                            return Some(user_id);
                        } else {
                            // User deleted, remove orphaned session record
                            let db_clone = db.clone();
                            let th = token_hash.clone();
                            tokio::spawn(async move {
                                let _ = michi_db::delete_auth_session(&db_clone, &th).await;
                            });
                            return None;
                        }
                    }
                }
            }
        }

        None
    }

    pub async fn invalidate(&self, token: &str) -> Result<(), String> {
        if let Some(ref db) = self.db {
            let token_hash = hash_token(token);
            michi_db::delete_auth_session(db, &token_hash)
                .await
                .map_err(|e| {
                    tracing::error!("failed to delete auth session from database: {e}");
                    format!("database deletion error: {e}")
                })?;
        }
        {
            let mut sessions = self.sessions.write().await;
            sessions.remove(token);
        }
        Ok(())
    }

    pub async fn invalidate_user_sessions(&self, user_id: &Uuid) -> Result<(), String> {
        if let Some(ref db) = self.db {
            michi_db::delete_auth_sessions_for_user(db, user_id)
                .await
                .map_err(|e| {
                    tracing::error!("failed to delete user auth sessions from database: {e}");
                    format!("database deletion error: {e}")
                })?;
        }
        {
            let mut sessions = self.sessions.write().await;
            sessions.retain(|_, data| data.user_id != *user_id);
        }
        Ok(())
    }

    pub async fn clear_all_sessions(&self) -> Result<(), String> {
        if let Some(ref db) = self.db {
            sqlx::query("DELETE FROM auth_sessions")
                .execute(db)
                .await
                .map_err(|e| {
                    tracing::error!("failed to clear all auth sessions from database: {e}");
                    format!("database deletion error: {e}")
                })?;
        }
        {
            let mut sessions = self.sessions.write().await;
            sessions.clear();
        }
        Ok(())
    }

    pub async fn cleanup(&self) {
        {
            let mut sessions = self.sessions.write().await;
            sessions.retain(|_, data| data.expiry > std::time::Instant::now());
        }
        if let Some(ref db) = self.db {
            let now = chrono::Utc::now().to_rfc3339();
            let _ = michi_db::cleanup_expired_auth_sessions(db, &now).await;
        }
    }
}

fn auth_error(status: StatusCode, message: &str) -> Response {
    (
        status,
        Json(json!({
            "status": "error",
            "message": message
        })),
    )
        .into_response()
}

fn scope_error(
    status: StatusCode,
    code: &str,
    message: &str,
    details: serde_json::Value,
) -> Response {
    (
        status,
        Json(json!({
            "status": "error",
            "message": message,
            "error": {
                "code": code,
                "message": message,
                "details": details,
            }
        })),
    )
        .into_response()
}

fn is_home_tls_required_protected_route(path: &str) -> bool {
    matches!(
        path,
        "/api/v1/aircat/manifest"
            | "/api/v1/aircat/authorize"
            | "/api/v1/aircat/enrollment-qr"
            | "/api/v1/aircat/enrollment-qr/svg"
            | "/api/v1/home/enrollment/pending"
            | "/api/v1/home/members/enroll"
    ) || path.starts_with("/api/v1/aircat/download/")
        || path.starts_with("/api/v1/aircat/push")
        || path.starts_with("/api/v1/pair/sessions")
        || (path.starts_with("/api/v1/home/enrollment/")
            && (path.ends_with("/approve") || path.ends_with("/reject")))
}

/// Resolves persisted ACL grant overrides for a non-admin principal.
/// Fails closed with `503 ACL_STORE_UNAVAILABLE` if SQLite cannot be read or persisted scopes are corrupt.
pub(crate) async fn hydrate_principal_acl(
    state: &AppState,
    principal_id: String,
    raw_subject_id: String,
    auth_kind: crate::access::PrincipalAuthKind,
    home_id: Option<String>,
) -> Result<crate::access::AuthenticatedPrincipal, Response> {
    let server_identity = state.identity.michi_id().to_string();
    if auth_kind == crate::access::PrincipalAuthKind::AdminUser {
        return Ok(crate::access::AuthenticatedPrincipal {
            principal_id,
            raw_subject_id,
            auth_kind,
            server_identity,
            home_id,
            grant_revision: 0,
            explicit_grant: false,
            revoked: false,
            expired: false,
            scopes: crate::access::default_scopes_for_kind(auth_kind),
            resources: crate::access::ResourceAllowlist::default(),
            preset_profile: None,
            expires_at: None,
        });
    }

    let persisted = michi_db::get_device_access_grant(&state.db, &principal_id)
        .await
        .map_err(|_| {
            scope_error(
                StatusCode::SERVICE_UNAVAILABLE,
                "ACL_STORE_UNAVAILABLE",
                "unable to verify device access grants; access temporarily denied",
                json!({}),
            )
        })?;

    match persisted {
        Some(rec) => {
            if rec.revoked_at.is_some() {
                return Ok(crate::access::AuthenticatedPrincipal {
                    principal_id,
                    raw_subject_id,
                    auth_kind,
                    server_identity,
                    home_id,
                    grant_revision: rec.grant_revision,
                    explicit_grant: true,
                    revoked: true,
                    expired: false,
                    scopes: std::collections::BTreeSet::new(),
                    resources: crate::access::ResourceAllowlist::default(),
                    preset_profile: rec.preset_profile,
                    expires_at: rec.expires_at,
                });
            }
            if crate::access::is_grant_expired(rec.expires_at.as_deref()) {
                return Ok(crate::access::AuthenticatedPrincipal {
                    principal_id,
                    raw_subject_id,
                    auth_kind,
                    server_identity,
                    home_id,
                    grant_revision: rec.grant_revision,
                    explicit_grant: true,
                    revoked: false,
                    expired: true,
                    scopes: std::collections::BTreeSet::new(),
                    resources: crate::access::ResourceAllowlist::default(),
                    preset_profile: rec.preset_profile,
                    expires_at: rec.expires_at,
                });
            }
            let scopes = crate::access::parse_scopes_json(&rec.scopes_json).map_err(|_| {
                scope_error(
                    StatusCode::SERVICE_UNAVAILABLE,
                    "ACL_STORE_CORRUPT",
                    "persisted device access grant is invalid; access denied fail-closed",
                    json!({}),
                )
            })?;
            let resources =
                crate::access::parse_resources_json(&rec.resources_json).map_err(|_| {
                    scope_error(
                        StatusCode::SERVICE_UNAVAILABLE,
                        "ACL_STORE_CORRUPT",
                        "persisted device resource restrictions are invalid; access denied fail-closed",
                        json!({}),
                    )
                })?;
            Ok(crate::access::AuthenticatedPrincipal {
                principal_id,
                raw_subject_id,
                auth_kind,
                server_identity,
                home_id,
                grant_revision: rec.grant_revision,
                explicit_grant: true,
                revoked: false,
                expired: false,
                scopes,
                resources,
                preset_profile: rec.preset_profile,
                expires_at: rec.expires_at,
            })
        }
        None => Ok(crate::access::AuthenticatedPrincipal {
            principal_id,
            raw_subject_id,
            auth_kind,
            server_identity,
            home_id,
            grant_revision: 0,
            explicit_grant: false,
            revoked: false,
            expired: false,
            scopes: crate::access::default_scopes_for_kind(auth_kind),
            resources: crate::access::ResourceAllowlist::default(),
            preset_profile: None,
            expires_at: None,
        }),
    }
}

/// Evaluates whether a required scope is permitted by global Hub policies (R3-B01).
fn check_global_policy_for_scope(
    policies: &michi_db::GlobalHubPolicies,
    scope: crate::access::AccessScope,
) -> Result<(), &'static str> {
    use crate::access::AccessScope;
    match scope {
        AccessScope::PlaybackControl | AccessScope::QueueWrite | AccessScope::OutputControl
            if !policies.remote_control_enabled =>
        {
            Err("remote_control_enabled is disabled by global Hub policy")
        }
        AccessScope::CatalogRead | AccessScope::PlaylistRead | AccessScope::PlaylistWrite
            if !policies.remote_catalog_enabled =>
        {
            Err("remote_catalog_enabled is disabled by global Hub policy")
        }
        AccessScope::AircatPull if !policies.aircat_pull_enabled => {
            Err("aircat_pull_enabled is disabled by global Hub policy")
        }
        AccessScope::AircatPush if !policies.aircat_push_enabled => {
            Err("aircat_push_enabled is disabled by global Hub policy")
        }
        AccessScope::SyncRead | AccessScope::SyncWrite if !policies.sync_delegation_enabled => {
            Err("sync_delegation_enabled is disabled by global Hub policy")
        }
        AccessScope::SettingsWriteSafe if !policies.safe_settings_delegation_enabled => {
            Err("safe_settings_delegation_enabled is disabled by global Hub policy")
        }
        _ => Ok(()),
    }
}

/// Re-validates live DB ACL grants, revocation, expiry, and global policy right at a mutation
/// boundary (R3-B02 mutation fence).
pub(crate) async fn revalidate_principal_at_mutation_boundary(
    state: &AppState,
    principal: &crate::access::AuthenticatedPrincipal,
    required_scope: crate::access::AccessScope,
) -> Result<crate::access::AuthenticatedPrincipal, (StatusCode, Json<serde_json::Value>)> {
    if principal.is_admin() {
        return Ok(principal.clone());
    }
    let fresh = hydrate_principal_acl(
        state,
        principal.principal_id.clone(),
        principal.raw_subject_id.clone(),
        principal.auth_kind,
        principal.home_id.clone(),
    )
    .await
    .map_err(|_| {
        (
            StatusCode::SERVICE_UNAVAILABLE,
            Json(json!({
                "error": {
                    "code": "ACL_STORE_UNAVAILABLE",
                    "message": "unable to re-verify device access grants at mutation boundary",
                    "details": {}
                }
            })),
        )
    })?;
    if fresh.revoked || fresh.expired {
        return Err((
            StatusCode::FORBIDDEN,
            Json(json!({
                "error": {
                    "code": if fresh.expired { "GRANT_EXPIRED" } else { "GRANT_REVOKED" },
                    "message": "device access grant is revoked or expired",
                    "details": { "grant_revision": fresh.grant_revision }
                }
            })),
        ));
    }
    if !fresh.has_scope(required_scope) {
        return Err((
            StatusCode::FORBIDDEN,
            Json(json!({
                "error": {
                    "code": "SCOPE_DENIED",
                    "message": format!("missing required scope '{}'", required_scope.as_str()),
                    "details": {
                        "required_scope": required_scope.as_str(),
                        "grant_revision": fresh.grant_revision,
                    }
                }
            })),
        ));
    }
    if let Ok(policies) = michi_db::get_global_hub_policies(&state.db).await {
        if let Err(reason) = check_global_policy_for_scope(&policies, required_scope) {
            return Err((
                StatusCode::FORBIDDEN,
                Json(json!({
                    "error": {
                        "code": "GLOBAL_POLICY_DISABLED",
                        "message": reason,
                        "details": { "required_scope": required_scope.as_str() }
                    }
                })),
            ));
        }
    }
    Ok(fresh)
}

/// Resolves a verified `AuthenticatedPrincipal` from a bearer/cookie token (reused by HTTP middleware & SSE/WS).
pub(crate) async fn resolve_principal_from_token(
    state: &AppState,
    token: &str,
    headers: Option<&axum::http::HeaderMap>,
    extensions: Option<&axum::http::Extensions>,
) -> Result<crate::access::AuthenticatedPrincipal, Response> {
    if token.starts_with("michi_home_") {
        if let (Some(hdrs), Some(exts)) = (headers, extensions) {
            if let Err(err) =
                crate::home_tls_policy::HomeTlsTransportPolicy::enforce(state, hdrs, exts).await
            {
                return Err(err.into_response());
            }
        }

        let now_ms = chrono::Utc::now().timestamp_millis();
        let Some(member_id) = state.aircat_security.lookup_home_session(token, now_ms) else {
            return Err(crate::routes::v1::aircat::aircat_error(
                StatusCode::UNAUTHORIZED,
                "INVALID_TOKEN",
                "invalid or expired Home session",
            )
            .into_response());
        };

        if let Some(hdrs) = headers {
            if let Some(hdr_dev) = hdrs.get("X-Michi-Device-Id").and_then(|h| h.to_str().ok()) {
                if !hdr_dev.is_empty() && hdr_dev != member_id {
                    return Err(crate::routes::v1::aircat::aircat_error(
                        StatusCode::FORBIDDEN,
                        "IDENTITY_MISMATCH",
                        "X-Michi-Device-Id header does not match verified Home member michi_id",
                    )
                    .into_response());
                }
            }
        }

        let home_id = state.home_root_authority.home_id();
        match crate::routes::v1::aircat::check_home_member_authorization(
            state, &home_id, &member_id,
        )
        .await
        {
            crate::routes::v1::aircat::HomeMemberAuthorizationState::Active => {}
            crate::routes::v1::aircat::HomeMemberAuthorizationState::Revoked => {
                return Err(crate::routes::v1::aircat::aircat_error(
                    StatusCode::FORBIDDEN,
                    "MEMBER_REVOKED",
                    "authenticated member is revoked in this Home",
                )
                .into_response());
            }
            crate::routes::v1::aircat::HomeMemberAuthorizationState::Indeterminate => {
                return Err(crate::routes::v1::aircat::aircat_error(
                    StatusCode::SERVICE_UNAVAILABLE,
                    "REVOCATION_STORE_UNAVAILABLE",
                    "unable to verify Home revocation state; access temporarily denied",
                )
                .into_response());
            }
        }

        return hydrate_principal_acl(
            state,
            format!("home:{member_id}"),
            member_id,
            crate::access::PrincipalAuthKind::HomeMember,
            Some(home_id),
        )
        .await;
    }

    // 1. Try WebUI/Auth user session
    if let Some(user_id) = state.auth_sessions.extract_user_id(token).await {
        let user_row = michi_db::get_user_by_id(&state.db, &user_id)
            .await
            .map_err(|_| {
                scope_error(
                    StatusCode::SERVICE_UNAVAILABLE,
                    "ACL_STORE_UNAVAILABLE",
                    "unable to verify user privileges; access temporarily denied",
                    json!({}),
                )
            })?;
        let Some((_, _, _, is_admin)) = user_row else {
            return Err(auth_error(
                StatusCode::UNAUTHORIZED,
                "invalid or expired token",
            ));
        };
        let kind = if is_admin {
            crate::access::PrincipalAuthKind::AdminUser
        } else {
            crate::access::PrincipalAuthKind::NonAdminUser
        };
        return hydrate_principal_acl(
            state,
            format!("user:{user_id}"),
            user_id.to_string(),
            kind,
            None,
        )
        .await;
    }

    // 2. Try paired Link device token (SERVER_CODE / PIN)
    if let Ok(device_id) = state
        .token_store
        .validate(token, michi_link::TokenType::Device)
        .await
    {
        return hydrate_principal_acl(
            state,
            format!("device:{device_id}"),
            device_id.to_string(),
            crate::access::PrincipalAuthKind::PinDevice,
            None,
        )
        .await;
    }

    Err(auth_error(
        StatusCode::UNAUTHORIZED,
        "invalid or expired token",
    ))
}

/// V1 authorization policy (MSH01):
/// - Home enrollment admin and AirCat routes fail closed on cleartext HTTP via
///   `HomeTlsTransportPolicy` before processing credentials;
/// - `michi_home_*` bearer sessions NEVER travel over cleartext HTTP on ANY route,
///   are validated exclusively against the dedicated Home session store (never legacy
///   TokenStore), and fail closed on revocation or DB error (`Indeterminate` -> 503);
/// - Resolves a typed `AuthenticatedPrincipal` derived exclusively from verified credentials
///   plus persisted `device_access_grants` (failing closed with 503 on DB failure);
/// - Enforces default-deny granular `(method, path)` authorization and attaches
///   `AuthenticatedPrincipal` to `request.extensions_mut()`.
pub async fn v1_auth_middleware(
    State(state): State<AppState>,
    mut request: Request,
    next: Next,
) -> Response {
    let path = request.uri().path().to_string();
    let method = request.method().clone();

    if is_home_tls_required_protected_route(&path) {
        if let Err(err) = crate::home_tls_policy::HomeTlsTransportPolicy::enforce(
            &state,
            request.headers(),
            request.extensions(),
        )
        .await
        {
            return err.into_response();
        }
    }

    let token = match extract_token(&request) {
        Some(token) => token,
        None => return auth_error(StatusCode::UNAUTHORIZED, "missing authorization header"),
    };

    let policy = crate::access::route_policy_for(&method, &path);

    // Preserve exact admin-session check semantics when a non-user token hits an AdminOnly route
    // while authenticating and attaching the typed principal cleanly.
    let principal = match resolve_principal_from_token(
        &state,
        &token,
        Some(request.headers()),
        Some(request.extensions()),
    )
    .await
    {
        Ok(p) => p,
        Err(resp) => return resp,
    };

    if principal.revoked || principal.expired {
        return scope_error(
            StatusCode::FORBIDDEN,
            if principal.expired {
                "GRANT_EXPIRED"
            } else {
                "GRANT_REVOKED"
            },
            "device access grant is revoked or expired",
            json!({ "grant_revision": principal.grant_revision }),
        );
    }

    let policies = if !principal.is_admin()
        && matches!(
            policy,
            crate::access::RoutePolicy::RequireScope(_)
                | crate::access::RoutePolicy::RequireAllScopes(_)
        ) {
        match michi_db::get_global_hub_policies(&state.db).await {
            Ok(p) => Some(p),
            Err(_) => {
                return scope_error(
                    StatusCode::SERVICE_UNAVAILABLE,
                    "ACL_STORE_UNAVAILABLE",
                    "unable to verify global Hub policies; access temporarily denied",
                    json!({}),
                );
            }
        }
    } else {
        None
    };

    let has_auth_header = request
        .headers()
        .get(axum::http::header::AUTHORIZATION)
        .is_some();

    // R4-A01: `/api/v1/aircat/status` is strictly restricted to verified Home sessions or
    // administrators (preserving S731-T15/T16 rejection of SERVER_CODE / LEGACY_QR / non-admin),
    // while keeping read-only `hub.read` separate from `aircat.pull` transfer authority.
    if path == "/api/v1/aircat/status"
        && principal.auth_kind != crate::access::PrincipalAuthKind::HomeMember
        && !principal.is_admin()
    {
        if !has_auth_header {
            return auth_error(
                StatusCode::UNAUTHORIZED,
                "AirCat status requires Bearer Home session or administrator authentication",
            );
        }
        return crate::routes::v1::aircat::aircat_error(
            StatusCode::FORBIDDEN,
            "HOME_SESSION_REQUIRED",
            "AirCat status requires an authenticated Michi Home session or administrator session",
        )
        .into_response();
    }

    let check_single_scope = |scope: crate::access::AccessScope,
                              policies: Option<&michi_db::GlobalHubPolicies>|
     -> Result<(), Response> {
        let is_strict_home_aircat = matches!(scope, crate::access::AccessScope::AircatPull)
            && path.starts_with("/api/v1/aircat/")
            && path != "/api/v1/aircat/status";
        let is_aircat_push_or_download = (matches!(scope, crate::access::AccessScope::AircatPush)
            && path.starts_with("/api/v1/aircat/push"))
            || (matches!(scope, crate::access::AccessScope::AircatPull)
                && (path.starts_with("/api/v1/download/")
                    || (path.starts_with("/api/v1/tracks/") && path.ends_with("/download"))));

        if (is_strict_home_aircat
            && principal.auth_kind != crate::access::PrincipalAuthKind::HomeMember)
            || (is_aircat_push_or_download
                && principal.auth_kind != crate::access::PrincipalAuthKind::HomeMember
                && !principal.is_admin())
        {
            if !has_auth_header {
                return Err(auth_error(
                    StatusCode::UNAUTHORIZED,
                    "AirCat transfer endpoints require Bearer Home session authentication",
                ));
            }
            return Err(crate::routes::v1::aircat::aircat_error(
                StatusCode::FORBIDDEN,
                "HOME_SESSION_REQUIRED",
                "AirCat transfer endpoints require an authenticated Michi Home session",
            )
            .into_response());
        }
        if !principal.has_scope(scope) {
            return Err(scope_error(
                StatusCode::FORBIDDEN,
                "SCOPE_DENIED",
                &format!("missing required scope '{}'", scope.as_str()),
                json!({
                    "required_scope": scope.as_str(),
                    "grant_revision": principal.grant_revision,
                }),
            ));
        }
        if !principal.is_admin() {
            if let Some(pol) = policies {
                if let Err(reason) = check_global_policy_for_scope(pol, scope) {
                    return Err(scope_error(
                        StatusCode::FORBIDDEN,
                        "GLOBAL_POLICY_DISABLED",
                        reason,
                        json!({
                            "required_scope": scope.as_str(),
                            "grant_revision": principal.grant_revision,
                        }),
                    ));
                }
            }
        }
        Ok(())
    };

    match policy {
        crate::access::RoutePolicy::AdminOnly => {
            if !principal.is_admin() {
                return scope_error(
                    StatusCode::FORBIDDEN,
                    "ADMIN_REQUIRED",
                    "administrator privileges required",
                    json!({ "principal_id": principal.principal_id }),
                );
            }
        }
        crate::access::RoutePolicy::AnyAuthenticated => {}
        crate::access::RoutePolicy::RequireScope(scope) => {
            if let Err(resp) = check_single_scope(scope, policies.as_ref()) {
                return resp;
            }
        }
        crate::access::RoutePolicy::RequireAllScopes(scopes) => {
            for &scope in scopes {
                if let Err(resp) = check_single_scope(scope, policies.as_ref()) {
                    return resp;
                }
            }
        }
        crate::access::RoutePolicy::Deny => {
            return scope_error(
                StatusCode::FORBIDDEN,
                "SCOPE_DENIED",
                "route or method is denied by default policy",
                json!({}),
            );
        }
    }

    request.extensions_mut().insert(principal);
    next.run(request).await
}

pub async fn auth_middleware(
    State(state): State<AppState>,
    mut request: Request,
    next: Next,
) -> Response {
    if !state.auth_enabled {
        return next.run(request).await;
    }

    let token = match extract_token(&request) {
        Some(t) => t,
        None => {
            return (
                StatusCode::UNAUTHORIZED,
                Json(json!({
                    "status": "error",
                    "message": "missing authorization header"
                })),
            )
                .into_response();
        }
    };

    let Some(user_id) = state.auth_sessions.extract_user_id(&token).await else {
        return (
            StatusCode::UNAUTHORIZED,
            Json(json!({
                "status": "error",
                "message": "invalid or expired token"
            })),
        )
            .into_response();
    };

    let user_row = match michi_db::get_user_by_id(&state.db, &user_id).await {
        Ok(Some(row)) => row,
        Ok(None) => {
            return (
                StatusCode::UNAUTHORIZED,
                Json(json!({
                    "status": "error",
                    "message": "invalid or expired token"
                })),
            )
                .into_response();
        }
        Err(_) => {
            return scope_error(
                StatusCode::SERVICE_UNAVAILABLE,
                "ACL_STORE_UNAVAILABLE",
                "unable to verify user privileges; access temporarily denied",
                json!({}),
            );
        }
    };

    let is_admin = user_row.3;
    let kind = if is_admin {
        crate::access::PrincipalAuthKind::AdminUser
    } else {
        crate::access::PrincipalAuthKind::NonAdminUser
    };
    let principal = match hydrate_principal_acl(
        &state,
        format!("user:{user_id}"),
        user_id.to_string(),
        kind,
        None,
    )
    .await
    {
        Ok(p) => p,
        Err(resp) => return resp,
    };

    if principal.revoked || principal.expired {
        return scope_error(
            StatusCode::FORBIDDEN,
            if principal.expired {
                "GRANT_EXPIRED"
            } else {
                "GRANT_REVOKED"
            },
            "user access grant is revoked or expired",
            json!({}),
        );
    }

    // R3-NEW-02 / V14: Legacy /api/* routes MUST enforce the same admin & scope boundaries as v1.
    if !principal.is_admin() {
        let path = request.uri().path();
        let method = request.method().clone();
        let is_destructive_admin = (path == "/api/library/tracks"
            && method == axum::http::Method::DELETE)
            || (path == "/api/library/scan" && method == axum::http::Method::POST)
            || (path.starts_with("/api/tracks/")
                && matches!(method, axum::http::Method::DELETE | axum::http::Method::PUT))
            || (path == "/api/playlists/import" && method == axum::http::Method::POST)
            || (path.ends_with("/share")
                && matches!(
                    method,
                    axum::http::Method::POST | axum::http::Method::DELETE
                ));
        if is_destructive_admin {
            return scope_error(
                StatusCode::FORBIDDEN,
                "ADMIN_REQUIRED",
                "administrator privileges required on legacy mutation endpoint",
                json!({}),
            );
        }
        if (path.starts_with("/api/stream/") || path.starts_with("/api/hls/"))
            && !principal.has_scope(crate::access::AccessScope::StreamRead)
        {
            return scope_error(
                StatusCode::FORBIDDEN,
                "SCOPE_DENIED",
                "missing required scope 'stream.read'",
                json!({ "required_scope": "stream.read" }),
            );
        }
        if path == "/api/playback/state"
            && method == axum::http::Method::POST
            && !principal.has_scope(crate::access::AccessScope::PlaybackControl)
        {
            return scope_error(
                StatusCode::FORBIDDEN,
                "SCOPE_DENIED",
                "missing required scope 'playback.control'",
                json!({ "required_scope": "playback.control" }),
            );
        }
        if path.starts_with("/api/playlists")
            && matches!(
                method,
                axum::http::Method::POST | axum::http::Method::PUT | axum::http::Method::DELETE
            )
            && !principal.has_scope(crate::access::AccessScope::PlaylistWrite)
        {
            return scope_error(
                StatusCode::FORBIDDEN,
                "SCOPE_DENIED",
                "missing required scope 'playlist.write'",
                json!({ "required_scope": "playlist.write" }),
            );
        }
    }

    request.extensions_mut().insert(principal);
    next.run(request).await
}

#[derive(Debug, Deserialize, ToSchema)]
pub(crate) struct LoginRequest {
    username: String,
    password: String,
}

#[derive(Debug, Serialize, ToSchema)]
pub(crate) struct LoginResponse {
    token: String,
    id: Uuid,
    username: String,
    is_admin: bool,
}

#[derive(Debug, Serialize, ToSchema)]
pub(crate) struct AuthStatusResponse {
    enabled: bool,
    authenticated: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    id: Option<Uuid>,
    #[serde(skip_serializing_if = "Option::is_none")]
    username: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    is_admin: Option<bool>,
    registration_allowed: bool,
}

pub fn hash_password(password: &str) -> Result<String, argon2::password_hash::Error> {
    let salt = SaltString::generate(&mut OsRng);
    Ok(Argon2::default()
        .hash_password(password.as_bytes(), &salt)?
        .to_string())
}

pub fn verify_password(password: &str, hash: &str) -> Result<bool, argon2::password_hash::Error> {
    let parsed = PasswordHash::new(hash)?;
    Ok(Argon2::default()
        .verify_password(password.as_bytes(), &parsed)
        .is_ok())
}

#[utoipa::path(
    post,
    path = "/api/auth/login",
    tag = "Auth",
    request_body = LoginRequest,
    responses(
        (status = 200, description = "Login successful", body = LoginResponse),
        (status = 400, description = "Auth not configured"),
        (status = 401, description = "Invalid credentials"),
        (status = 429, description = "Too many requests")
    )
)]
pub(crate) async fn login_handler(
    connect_info: Option<axum::extract::ConnectInfo<std::net::SocketAddr>>,
    direct_tls: Option<axum::Extension<crate::AirCatTlsVerifiedConnection>>,
    headers: axum::http::HeaderMap,
    State(state): State<AppState>,
    Json(body): Json<LoginRequest>,
) -> Result<(axum::http::HeaderMap, Json<LoginResponse>), (StatusCode, Json<serde_json::Value>)> {
    if !state.auth_enabled {
        return Err((
            StatusCode::BAD_REQUEST,
            Json(json!({"status": "error", "message": "auth not configured"})),
        ));
    }

    let client_ip = crate::extract_client_ip(connect_info, &headers, &state.config);
    {
        let now = std::time::Instant::now();
        let mut entry = state
            .security_state
            .pairing_attempts
            .entry(format!("login_{client_ip}"))
            .or_insert((0u32, now));
        let (count, last_reset) = entry.value();
        let elapsed = now.duration_since(*last_reset);

        let max_attempts = state
            .security_state
            .config
            .login_rate_limit_per_minute
            .max(1);
        if elapsed.as_secs() > 60 {
            *entry = (1, now);
        } else if *count >= max_attempts {
            tracing::warn!(
                "Login rate limit exceeded for IP: {} (limit={}/min)",
                client_ip,
                max_attempts
            );
            return Err((
                StatusCode::TOO_MANY_REQUESTS,
                Json(json!({
                    "status": "error",
                    "message": "too many login attempts, please wait 60 seconds"
                })),
            ));
        } else {
            *entry = (count + 1, *last_reset);
        }
    }

    let user = michi_db::get_user_by_username(&state.db, &body.username)
        .await
        .map_err(|e| {
            (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(json!({"status": "error", "message": e.to_string()})),
            )
        })?
        .ok_or_else(|| {
            (
                StatusCode::UNAUTHORIZED,
                Json(json!({"status": "error", "message": "invalid credentials"})),
            )
        })?;

    let (id, username, password_hash, is_admin) = user;

    let valid = verify_password(&body.password, &password_hash).unwrap_or(false);
    if !valid {
        return Err((
            StatusCode::UNAUTHORIZED,
            Json(json!({"status": "error", "message": "invalid credentials"})),
        ));
    }

    let token = state.auth_sessions.create_session(id).await.map_err(|e| {
        tracing::error!("failed to create persistent session: {e}");
        (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({"status": "error", "message": "failed to initialize session"})),
        )
    })?;
    let secure = is_secure_request(direct_tls.is_some(), connect_info, &headers, &state.config);
    let cookie_val = make_session_cookie(&token, 86400, secure);

    let mut resp_headers = axum::http::HeaderMap::new();
    if let Ok(v) = axum::http::HeaderValue::from_str(&cookie_val) {
        resp_headers.insert(axum::http::header::SET_COOKIE, v);
    }
    resp_headers.insert(
        axum::http::header::CACHE_CONTROL,
        axum::http::HeaderValue::from_static("no-store"),
    );

    Ok((
        resp_headers,
        Json(LoginResponse {
            token,
            id,
            username,
            is_admin,
        }),
    ))
}

#[utoipa::path(
    post,
    path = "/api/auth/register",
    tag = "Auth",
    request_body = LoginRequest,
    responses(
        (status = 200, description = "Registration successful", body = LoginResponse),
        (status = 400, description = "Auth not configured"),
        (status = 403, description = "Registration not allowed"),
        (status = 409, description = "Username already exists")
    )
)]
pub(crate) async fn register_handler(
    connect_info: Option<axum::extract::ConnectInfo<std::net::SocketAddr>>,
    direct_tls: Option<axum::Extension<crate::AirCatTlsVerifiedConnection>>,
    headers: axum::http::HeaderMap,
    State(state): State<AppState>,
    Json(body): Json<LoginRequest>,
) -> Result<(axum::http::HeaderMap, Json<LoginResponse>), (StatusCode, Json<serde_json::Value>)> {
    if !state.auth_enabled {
        return Err((
            StatusCode::BAD_REQUEST,
            Json(json!({"status": "error", "message": "auth not configured"})),
        ));
    }

    let client_ip = crate::extract_client_ip(connect_info, &headers, &state.config);
    {
        let now = std::time::Instant::now();
        let mut entry = state
            .security_state
            .pairing_attempts
            .entry(format!("register_{client_ip}"))
            .or_insert((0u32, now));
        let (count, last_reset) = entry.value();
        let elapsed = now.duration_since(*last_reset);

        if elapsed.as_secs() > 60 {
            *entry = (1, now);
        } else if *count >= 5 {
            tracing::warn!("Register rate limit exceeded for IP: {}", client_ip);
            return Err((
                StatusCode::TOO_MANY_REQUESTS,
                Json(json!({
                    "status": "error",
                    "message": "too many registration attempts, please wait 60 seconds"
                })),
            ));
        } else {
            *entry = (count + 1, *last_reset);
        }
    }

    if !state.config.allow_registration {
        return Err((
            StatusCode::FORBIDDEN,
            Json(json!({"status": "error", "message": "registration not allowed"})),
        ));
    }

    if body.password.trim().len() < 8 {
        return Err((
            StatusCode::BAD_REQUEST,
            Json(
                json!({"status": "error", "message": "password must be at least 8 non-whitespace characters"}),
            ),
        ));
    }

    if michi_db::get_user_by_username(&state.db, &body.username)
        .await
        .map_err(|e| {
            (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(json!({"status": "error", "message": e.to_string()})),
            )
        })?
        .is_some()
    {
        return Err((
            StatusCode::CONFLICT,
            Json(json!({"status": "error", "message": "username already exists"})),
        ));
    }

    let password_hash = hash_password(&body.password).map_err(|e| {
        (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({"status": "error", "message": e.to_string()})),
        )
    })?;

    let user_id = Uuid::new_v4();
    michi_db::create_user(&state.db, &user_id, &body.username, &password_hash, false)
        .await
        .map_err(|e| {
            (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(json!({"status": "error", "message": e.to_string()})),
            )
        })?;

    let token = state
        .auth_sessions
        .create_session(user_id)
        .await
        .map_err(|e| {
            tracing::error!("failed to create persistent session on register: {e}");
            (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(json!({"status": "error", "message": "failed to initialize session"})),
            )
        })?;
    let secure = is_secure_request(direct_tls.is_some(), connect_info, &headers, &state.config);
    let cookie_val = make_session_cookie(&token, 86400, secure);

    let mut resp_headers = axum::http::HeaderMap::new();
    if let Ok(v) = axum::http::HeaderValue::from_str(&cookie_val) {
        resp_headers.insert(axum::http::header::SET_COOKIE, v);
    }
    resp_headers.insert(
        axum::http::header::CACHE_CONTROL,
        axum::http::HeaderValue::from_static("no-store"),
    );

    Ok((
        resp_headers,
        Json(LoginResponse {
            token,
            id: user_id,
            username: body.username,
            is_admin: false,
        }),
    ))
}

#[utoipa::path(
    post,
    path = "/api/auth/logout",
    tag = "Auth",
    responses(
        (status = 200, description = "Logged out successfully")
    )
)]
pub(crate) async fn logout_handler(
    connect_info: Option<axum::extract::ConnectInfo<std::net::SocketAddr>>,
    direct_tls: Option<axum::Extension<crate::AirCatTlsVerifiedConnection>>,
    State(state): State<AppState>,
    headers: axum::http::HeaderMap,
    request: Request,
) -> impl IntoResponse {
    let mut revocation_failed = false;
    if let Some(token) = extract_token(&request) {
        if let Err(e) = state.auth_sessions.invalidate(&token).await {
            tracing::error!("durable session revocation failed on logout: {e}");
            revocation_failed = true;
        }
    }
    let secure = is_secure_request(direct_tls.is_some(), connect_info, &headers, &state.config);
    let cookie_val = make_session_cookie("", 0, secure);
    let mut resp_headers = axum::http::HeaderMap::new();
    if let Ok(v) = axum::http::HeaderValue::from_str(&cookie_val) {
        resp_headers.insert(axum::http::header::SET_COOKIE, v);
    }
    resp_headers.insert(
        axum::http::header::CACHE_CONTROL,
        axum::http::HeaderValue::from_static("no-store"),
    );

    if revocation_failed {
        return (
            StatusCode::INTERNAL_SERVER_ERROR,
            resp_headers,
            Json(json!({
                "status": "error",
                "code": "SESSION_REVOCATION_FAILED",
                "message": "Unable to revoke the session securely."
            })),
        );
    }

    (StatusCode::OK, resp_headers, Json(json!({"status": "ok"})))
}

#[utoipa::path(
    get,
    path = "/api/auth/check",
    tag = "Auth",
    responses(
        (status = 200, description = "Auth status", body = AuthStatusResponse)
    )
)]
pub(crate) async fn check_handler(
    State(state): State<AppState>,
    request: Request,
) -> Json<AuthStatusResponse> {
    if !state.auth_enabled {
        return Json(AuthStatusResponse {
            enabled: false,
            authenticated: true,
            id: None,
            username: None,
            is_admin: None,
            registration_allowed: state.config.allow_registration,
        });
    }

    let (authenticated, id, username, is_admin) = match extract_token(&request) {
        Some(t) => {
            if let Some(uid) = state.auth_sessions.extract_user_id(&t).await {
                if let Ok(Some((id, uname, _, admin))) =
                    michi_db::get_user_by_id(&state.db, &uid).await
                {
                    (true, Some(id), Some(uname), Some(admin))
                } else {
                    let _ = state.auth_sessions.invalidate(&t).await;
                    (false, None, None, None)
                }
            } else {
                (false, None, None, None)
            }
        }
        None => (false, None, None, None),
    };

    Json(AuthStatusResponse {
        enabled: true,
        authenticated,
        id,
        username,
        is_admin,
        registration_allowed: state.config.allow_registration,
    })
}

pub fn auth_router() -> Router<AppState> {
    Router::new()
        .route("/api/auth/login", post(login_handler))
        .route("/api/auth/register", post(register_handler))
        .route("/api/auth/logout", post(logout_handler))
        .route("/api/auth/check", get(check_handler))
}

pub fn spawn_session_cleanup(state: AuthState) {
    tokio::spawn(async move {
        let mut interval = tokio::time::interval(std::time::Duration::from_secs(3600));
        loop {
            interval.tick().await;
            state.cleanup().await;
        }
    });
}
