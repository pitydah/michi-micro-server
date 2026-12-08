//! AirCat v1 dedicated HTTP producer routes for michi-micro-server.
//!
//! Provides:
//! - GET  /api/v1/aircat/manifest
//! - POST /api/v1/aircat/authorize
//! - GET  /api/v1/aircat/download/:remote_id
//! - GET  /api/v1/aircat/enrollment-qr
//!
//! All routes require authenticated Home membership. Original files are served
//! strictly without transcoding, with strong quoted ETags and receipt header
//! X-Michi-AirCat-Authorized-Grant-SHA256.

use axum::{
    async_trait,
    body::Body,
    extract::{FromRequestParts, Path, State},
    http::{header, request::Parts, HeaderMap, StatusCode},
    response::Response,
    Json,
};
use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};
use ed25519_dalek::VerifyingKey;
use michi_identity::types::decode_base64url_strict;
use serde::{Deserialize, Serialize};
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncSeekExt};
use uuid::Uuid;

use crate::{
    aircat_grants::{self, ApprovedAsset, AuthorizedContext, Refusal},
    aircat_original_file,
    aircat_producer_security::{subtle_eq_str, ProducerSnapshot},
    home_tls_policy::{HomeTlsTransportPolicy, TlsTransportVerdict},
    AndroidTrustVerificationStatus, AppState, TlsCertificateProfile,
};

pub const AIRCAT_PROTOCOL_HEADER: &str = "X-Michi-AirCat-Protocol";
pub const AIRCAT_PROTOCOL_VALUE: &str = "michi.aircat.original.v1";
const MAX_MANIFEST_TRACKS: usize = 10_000;
const MAX_MANIFEST_JSON_BYTES: usize = 8 * 1024 * 1024;
const AUTHORIZE_MAX_BODY_BYTES: usize = 64 * 1024;
const MAX_ERROR_MESSAGE_BYTES: usize = 512;
const AIRCAT_CHUNK_BYTES: usize = 64 * 1024;
const DB_REVOCATION_RECHECK_INTERVAL: Duration = Duration::from_secs(2);
const MAX_PENDING_HOME_ENROLLMENTS: i64 = 128;
const ENROLLMENT_CLAIM_TTL_MS: i64 = 600_000;
/// Maximum number of active (unexpired) Home enrollment QR nonces tracked in RAM for
/// `POST /api/v1/aircat/enrollment-qr/svg` provenance validation (S731-07).
pub const MAX_ISSUED_ENROLLMENT_QR_NONCES: usize = 128;
static AIRCAT_HASH_SEMAPHORE: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(4);

#[derive(Debug, Clone, Copy)]
pub struct AirCatTransportInfo {
    pub verdict: TlsTransportVerdict,
}

#[async_trait]
impl FromRequestParts<AppState> for AirCatTransportInfo {
    type Rejection = (StatusCode, Json<serde_json::Value>);

    async fn from_request_parts(
        parts: &mut Parts,
        state: &AppState,
    ) -> Result<Self, Self::Rejection> {
        let verdict =
            HomeTlsTransportPolicy::evaluate(state, &parts.headers, &parts.extensions).await;
        Ok(Self { verdict })
    }
}

pub(crate) async fn enforce_admin_https_transport(
    state: &AppState,
    transport: &AirCatTransportInfo,
) -> Result<(), (StatusCode, Json<serde_json::Value>)> {
    enforce_aircat_tls_transport(state, transport).await
}

async fn enforce_aircat_tls_transport(
    state: &AppState,
    transport: &AirCatTransportInfo,
) -> Result<(), (StatusCode, Json<serde_json::Value>)> {
    match transport.verdict {
        TlsTransportVerdict::VerifiedDirectTls | TlsTransportVerdict::VerifiedTrustedProxyHttps => {
            Ok(())
        }
        TlsTransportVerdict::TlsNotConfigured => {
            state.aircat_security.record_tls_rejection();
            Err(aircat_error(
                StatusCode::SERVICE_UNAVAILABLE,
                "TLS_NOT_CONFIGURED",
                "Home authentication and AirCat endpoints require an active HTTPS/TLS listener with verified certificate and SPKI pin",
            ))
        }
        TlsTransportVerdict::CleartextRejected => {
            state.aircat_security.record_tls_rejection();
            Err(aircat_error(
                StatusCode::FORBIDDEN,
                "TLS_REQUIRED",
                "This endpoint requires verified HTTPS transport; cleartext HTTP is forbidden",
            ))
        }
    }
}

pub fn aircat_json_headers() -> HeaderMap {
    let mut headers = HeaderMap::new();
    headers.insert(
        header::HeaderName::from_static("x-michi-aircat-protocol"),
        header::HeaderValue::from_static(AIRCAT_PROTOCOL_VALUE),
    );
    headers.insert(
        header::CACHE_CONTROL,
        header::HeaderValue::from_static("no-store"),
    );
    headers
}

#[derive(Debug, Serialize, Deserialize)]
pub struct AirCatCatalogTrack {
    pub track_id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub logical_track_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub remote_track_id: Option<String>,
    pub title: String,
    pub artist: String,
    pub album: String,
    pub format: String,
    pub size: i64,
    pub checksum: String,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct AirCatCatalogManifest {
    pub schema: String,
    pub version: i32,
    pub device_id: String,
    pub total_tracks: i32,
    pub total_size: i64,
    pub tracks: Vec<AirCatCatalogTrack>,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AirCatTrustedEnrollmentQr {
    #[serde(rename = "type")]
    pub qr_type: String,
    pub home_id: String,
    pub authority_michi_id: String,
    pub authority_public_key_base64_url: String,
    pub source_michi_id: String,
    pub pinned_base_url: String,
    pub tls_spki_sha256: String,
    pub nonce_base64_url: String,
    pub issued_at_millis: i64,
    pub expires_at_millis: i64,
}

pub fn aircat_error(
    status: StatusCode,
    code: &str,
    message: &str,
) -> (StatusCode, Json<serde_json::Value>) {
    let mut end = message.len().min(MAX_ERROR_MESSAGE_BYTES);
    while end > 0 && !message.is_char_boundary(end) {
        end -= 1;
    }
    let bounded_message = &message[..end];
    (
        status,
        Json(serde_json::json!({
            "error": {
                "code": code,
                "message": bounded_message,
                "details": {}
            }
        })),
    )
}

fn refusal_to_status(refusal: Refusal) -> (StatusCode, &'static str, &'static str) {
    match refusal {
        Refusal::UntrustedHomeMember => (
            StatusCode::FORBIDDEN,
            "UNTRUSTED_MEMBER",
            "caller is not an active Home member",
        ),
        Refusal::WrongAudience => (
            StatusCode::FORBIDDEN,
            "WRONG_AUDIENCE",
            "destination or audience mismatch",
        ),
        Refusal::Revoked => (
            StatusCode::FORBIDDEN,
            "MEMBER_REVOKED",
            "member identity is revoked",
        ),
        Refusal::Expired => (
            StatusCode::FORBIDDEN,
            "GRANT_EXPIRED",
            "grant or intent time window expired",
        ),
        Refusal::NotOriginalBytes => (
            StatusCode::NOT_FOUND,
            "ASSET_NOT_FOUND",
            "asset not found or bytes do not match original library files",
        ),
        Refusal::BadSignature => (
            StatusCode::FORBIDDEN,
            "BAD_SIGNATURE",
            "invalid Home signature",
        ),
        Refusal::InvalidFields => (
            StatusCode::UNPROCESSABLE_ENTITY,
            "INVALID_FIELDS",
            "invalid fields or canonical schema violation",
        ),
    }
}

/// Explicit authorization state for Home membership revocation verification (`P1-D`).
/// Any database failure yields `Indeterminate`, which MUST fail closed (`503 REVOCATION_STORE_UNAVAILABLE`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HomeMemberAuthorizationState {
    Active,
    Revoked,
    Indeterminate,
}

/// Checks whether a given device/member is active or revoked in this Home, failing
/// closed (`Indeterminate`) if the in-memory security lock is poisoned or the durable
/// SQLite revocation store cannot be read.
pub async fn check_home_member_authorization(
    state: &AppState,
    home_id: &str,
    device_michi_id: &str,
) -> HomeMemberAuthorizationState {
    if state.aircat_security.is_lock_poisoned() {
        tracing::error!(
            home_id = %home_id,
            device_michi_id = %device_michi_id,
            "AirCat security mutex is poisoned; refusing authorization fail-closed (Indeterminate)"
        );
        return HomeMemberAuthorizationState::Indeterminate;
    }

    if state
        .aircat_security
        .is_member_revoked_in_memory(device_michi_id)
    {
        return HomeMemberAuthorizationState::Revoked;
    }

    // 1. In-memory session manager revocations
    let mem_revs = state.receiver_manager.get_revocations().await;
    if mem_revs
        .iter()
        .any(|r| r.revoked_device_michi_id == device_michi_id)
    {
        state.aircat_security.revoke_member(device_michi_id);
        return HomeMemberAuthorizationState::Revoked;
    }

    // 2. Persisted SQLite home_revocations (fail-closed on I/O or SQL error)
    match michi_db::list_home_revocations_db(&state.db, home_id).await {
        Ok(db_revs) => {
            if db_revs
                .iter()
                .any(|r| r.revoked_device_michi_id == device_michi_id)
            {
                state.aircat_security.revoke_member(device_michi_id);
                HomeMemberAuthorizationState::Revoked
            } else {
                HomeMemberAuthorizationState::Active
            }
        }
        Err(e) => {
            tracing::error!(
                home_id = %home_id,
                device_michi_id = %device_michi_id,
                error = %e,
                "Failed to query durable home_revocations table; denying access fail-closed"
            );
            HomeMemberAuthorizationState::Indeterminate
        }
    }
}

pub fn ensure_member_authorized(
    auth_state: HomeMemberAuthorizationState,
) -> Result<(), (StatusCode, Json<serde_json::Value>)> {
    match auth_state {
        HomeMemberAuthorizationState::Active => Ok(()),
        HomeMemberAuthorizationState::Revoked => Err(aircat_error(
            StatusCode::FORBIDDEN,
            "MEMBER_REVOKED",
            "member identity is revoked in this Home",
        )),
        HomeMemberAuthorizationState::Indeterminate => Err(aircat_error(
            StatusCode::SERVICE_UNAVAILABLE,
            "REVOCATION_STORE_UNAVAILABLE",
            "unable to verify Home revocation state; refusing access fail-closed",
        )),
    }
}

/// Validates and deduplicates Home membership roles against the declared `device_type`
/// to prevent privilege escalation (e.g. a mobile client requesting `music_server` or `library_host`).
fn validate_roles_for_device_type(
    device_type: &str,
    roles: &[michi_identity::Role],
) -> Result<Vec<michi_identity::Role>, String> {
    use michi_identity::Role;
    if roles.is_empty() {
        return Err("at least one role is required".to_string());
    }
    let mut normalized = Vec::with_capacity(roles.len());
    for role in roles {
        let allowed = match device_type {
            "mobile" => matches!(
                role,
                Role::MobilePlayer | Role::RemoteController | Role::SyncClient
            ),
            "desktop" | "player" => matches!(
                role,
                Role::DesktopPlayer
                    | Role::LibraryMaster
                    | Role::SyncHost
                    | Role::RemoteController
                    | Role::SyncClient
            ),
            "stream" => matches!(role, Role::AudioReceiver),
            "server" => matches!(
                role,
                Role::MusicServer | Role::LibraryHost | Role::PlaybackHost | Role::SyncHost
            ),
            _ => false,
        };
        if !allowed {
            return Err(format!(
                "role '{role:?}' is not permitted for device_type '{device_type}'"
            ));
        }
        if !normalized.contains(role) {
            normalized.push(*role);
        }
    }
    Ok(normalized)
}

fn parse_enrollment_status(raw: &str) -> michi_identity::HomeEnrollmentStatus {
    match raw {
        "approved" => michi_identity::HomeEnrollmentStatus::Approved,
        "rejected" => michi_identity::HomeEnrollmentStatus::Rejected,
        "expired" => michi_identity::HomeEnrollmentStatus::Expired,
        _ => michi_identity::HomeEnrollmentStatus::Pending,
    }
}

async fn resolve_caller_with_token(
    state: &AppState,
    headers: &HeaderMap,
    token: &str,
    claimed_destination: Option<&str>,
    require_admin_user: bool,
) -> Result<String, (StatusCode, Json<serde_json::Value>)> {
    let now_ms = chrono::Utc::now().timestamp_millis();
    if let Some(verified_home_member) = state.aircat_security.lookup_home_session(token, now_ms) {
        if require_admin_user {
            return Err(aircat_error(
                StatusCode::FORBIDDEN,
                "ADMIN_REQUIRED",
                "administrator session required",
            ));
        }
        if let Some(claimed) = claimed_destination {
            if claimed != verified_home_member {
                return Err(aircat_error(
                    StatusCode::FORBIDDEN,
                    "WRONG_AUDIENCE",
                    "destinationMichiId does not match cryptographically verified Home member session",
                ));
            }
        }
        if let Some(hdr_dev) = headers
            .get("X-Michi-Device-Id")
            .and_then(|h| h.to_str().ok())
        {
            if !hdr_dev.is_empty() && hdr_dev != verified_home_member {
                return Err(aircat_error(
                    StatusCode::FORBIDDEN,
                    "IDENTITY_MISMATCH",
                    "X-Michi-Device-Id header does not match verified Home member session",
                ));
            }
        }
        let home_id = state.home_root_authority.home_id();
        ensure_member_authorized(
            check_home_member_authorization(state, &home_id, &verified_home_member).await,
        )?;
        return Ok(verified_home_member);
    }

    let user_id_opt = state.auth_sessions.extract_user_id(token).await;
    let device_uuid_opt = if user_id_opt.is_none() {
        state
            .token_store
            .validate(token, michi_link::TokenType::Device)
            .await
            .ok()
    } else {
        None
    };

    let authenticated_member = if let Some(user_id) = user_id_opt {
        let is_admin = michi_db::get_user_by_id(&state.db, &user_id)
            .await
            .map_err(|e| {
                tracing::warn!("aircat auth user lookup failed: {e}");
                aircat_error(
                    StatusCode::INTERNAL_SERVER_ERROR,
                    "DB_ERROR",
                    "database error resolving authenticated session",
                )
            })?
            .map(|(_, _, _, admin)| admin)
            .unwrap_or(false);

        if require_admin_user && !is_admin {
            return Err(aircat_error(
                StatusCode::FORBIDDEN,
                "ADMIN_REQUIRED",
                "administrator privileges required",
            ));
        }

        // Active user/admin session (WebUI / paired admin operator)
        if let Some(claimed) = claimed_destination {
            if !is_admin {
                return Err(aircat_error(
                    StatusCode::FORBIDDEN,
                    "ADMIN_REQUIRED",
                    "non-admin user session cannot authorize transfers for another destinationMichiId",
                ));
            }
            let valid_id = claimed.len() == 43
                && decode_base64url_strict(claimed)
                    .map(|b| b.len() == 32)
                    .unwrap_or(false);
            if !valid_id {
                return Err(aircat_error(
                    StatusCode::UNPROCESSABLE_ENTITY,
                    "INVALID_FIELDS",
                    "destinationMichiId must be a canonical 43-character base64url Michi ID",
                ));
            }
            claimed.to_string()
        } else if is_admin {
            if let Some(hdr_dev) = headers
                .get("X-Michi-Device-Id")
                .and_then(|h| h.to_str().ok())
            {
                hdr_dev.to_string()
            } else {
                state.identity.michi_id().to_base64url()
            }
        } else {
            format!("user:{user_id}")
        }
    } else if device_uuid_opt.is_some() {
        // S731-04 / S731-T15 / S731-T16: Legacy `SERVER_CODE` / legacy QR `TokenType::Device`
        // credentials MUST NEVER grant access to AirCat or Home endpoints without completing
        // cryptographic Michi Home enrollment.
        if require_admin_user {
            return Err(aircat_error(
                StatusCode::UNAUTHORIZED,
                "ADMIN_REQUIRED",
                "administrator session required",
            ));
        }
        return Err(aircat_error(
            StatusCode::FORBIDDEN,
            "HOME_SESSION_REQUIRED",
            "legacy SERVER_CODE or legacy QR device tokens cannot access AirCat or Home endpoints; complete Michi Home enrollment",
        ));
    } else {
        return Err(aircat_error(
            StatusCode::UNAUTHORIZED,
            "INVALID_TOKEN",
            "invalid or expired session token",
        ));
    };

    // Header identity coherence check: if X-Michi-Device-Id header is provided, it MUST match
    if let Some(hdr_dev) = headers
        .get("X-Michi-Device-Id")
        .and_then(|h| h.to_str().ok())
    {
        if !hdr_dev.is_empty() && hdr_dev != authenticated_member {
            return Err(aircat_error(
                StatusCode::FORBIDDEN,
                "IDENTITY_MISMATCH",
                "X-Michi-Device-Id header does not match authenticated member",
            ));
        }
    }

    // Check Home revocation status fail-closed
    let home_id = state.home_root_authority.home_id();
    ensure_member_authorized(
        check_home_member_authorization(state, &home_id, &authenticated_member).await,
    )?;

    Ok(authenticated_member)
}

/// Resolves and cryptographically verifies an `AIRCAT_STRICT` caller via
/// `Authorization: Bearer <michi_home_...>` ONLY.
///
/// Legacy `SERVER_CODE` device tokens and WebUI username/password sessions are
/// explicitly rejected with `403 HOME_SESSION_REQUIRED`. `X-Michi-Device-Id`
/// NEVER substitutes or grants identity; if supplied it MUST match the
/// cryptographically verified Home member `michi_id`.
pub async fn resolve_authenticated_caller(
    state: &AppState,
    headers: &HeaderMap,
    claimed_destination: Option<&str>,
) -> Result<String, (StatusCode, Json<serde_json::Value>)> {
    let auth_header = headers
        .get(header::AUTHORIZATION)
        .and_then(|h| h.to_str().ok());

    let token = match auth_header {
        Some(h) if h.starts_with("Bearer ") => h[7..].trim(),
        _ => {
            return Err(aircat_error(
                StatusCode::UNAUTHORIZED,
                "UNAUTHORIZED",
                "missing or malformed authorization header",
            ));
        }
    };

    let now_ms = chrono::Utc::now().timestamp_millis();
    if let Some(verified_home_member) = state.aircat_security.lookup_home_session(token, now_ms) {
        if let Some(claimed) = claimed_destination {
            if claimed != verified_home_member {
                return Err(aircat_error(
                    StatusCode::FORBIDDEN,
                    "WRONG_AUDIENCE",
                    "destinationMichiId does not match cryptographically verified Home member session",
                ));
            }
        }
        if let Some(hdr_dev) = headers
            .get("X-Michi-Device-Id")
            .and_then(|h| h.to_str().ok())
        {
            if !hdr_dev.is_empty() && hdr_dev != verified_home_member {
                return Err(aircat_error(
                    StatusCode::FORBIDDEN,
                    "IDENTITY_MISMATCH",
                    "X-Michi-Device-Id header does not match verified Home member michi_id",
                ));
            }
        }
        let home_id = state.home_root_authority.home_id();
        ensure_member_authorized(
            check_home_member_authorization(state, &home_id, &verified_home_member).await,
        )?;
        return Ok(verified_home_member);
    }

    // Distinguish valid legacy SERVER_CODE / WebUI credentials from unknown tokens
    // so callers receive an unambiguous policy refusal (`403 HOME_SESSION_REQUIRED`).
    let is_legacy_or_webui = state.auth_sessions.extract_user_id(token).await.is_some()
        || state
            .token_store
            .validate(token, michi_link::TokenType::Device)
            .await
            .is_ok();
    if is_legacy_or_webui {
        return Err(aircat_error(
            StatusCode::FORBIDDEN,
            "HOME_SESSION_REQUIRED",
            "AirCat strict endpoints require a verified HOME_MEMBERSHIP session; legacy SERVER_CODE or WebUI tokens are rejected",
        ));
    }

    Err(aircat_error(
        StatusCode::UNAUTHORIZED,
        "INVALID_TOKEN",
        "invalid or expired Home session token",
    ))
}

/// Resolves WebUI (`michi_web_session` cookie) or Bearer callers for WebUI/admin AirCat panels.
pub(crate) async fn resolve_webui_or_bearer_caller(
    state: &AppState,
    headers: &HeaderMap,
    require_admin_user: bool,
) -> Result<String, (StatusCode, Json<serde_json::Value>)> {
    let token = crate::auth::extract_token_from_headers(headers).ok_or_else(|| {
        aircat_error(
            StatusCode::UNAUTHORIZED,
            "UNAUTHORIZED",
            "missing authorization header or session cookie",
        )
    })?;
    resolve_caller_with_token(state, headers, &token, None, require_admin_user).await
}

/// GET /api/v1/aircat/manifest
///
/// Returns the original track catalog for AirCat transfer.
pub async fn aircat_manifest_handler(
    State(state): State<AppState>,
    transport: AirCatTransportInfo,
    headers: HeaderMap,
) -> Result<(HeaderMap, Json<AirCatCatalogManifest>), (StatusCode, Json<serde_json::Value>)> {
    enforce_aircat_tls_transport(&state, &transport).await?;
    let _authenticated_member = resolve_authenticated_caller(&state, &headers, None).await?;

    let producer_michi_id = state.identity.michi_id().to_base64url();

    let tracks = michi_db::list_tracks(&state.db).await.map_err(|e| {
        tracing::warn!("aircat manifest track listing failed: {e}");
        aircat_error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "DB_ERROR",
            "database error loading original track catalog",
        )
    })?;

    let mut catalog_tracks = Vec::new();
    let mut total_size: i64 = 0;
    let mut estimated_json_bytes: usize = 512;

    for track in tracks.into_iter().take(MAX_MANIFEST_TRACKS) {
        let _permit = AIRCAT_HASH_SEMAPHORE.acquire().await.map_err(|_| {
            aircat_error(
                StatusCode::SERVICE_UNAVAILABLE,
                "CONCURRENCY_LIMIT",
                "aircat hashing semaphore unavailable",
            )
        })?;
        if let Ok((_item, revision)) = aircat_original_file::inspect_original_asset_cached(
            &state.config.music_paths,
            &track,
            &state.aircat_security,
        )
        .await
        {
            let track_id_str = track.id.to_string();
            let entry = AirCatCatalogTrack {
                track_id: track_id_str.clone(),
                logical_track_id: Some(track_id_str.clone()),
                remote_track_id: Some(track_id_str),
                title: track.title.unwrap_or_default(),
                artist: track.artist.unwrap_or_default(),
                album: track.album.unwrap_or_default(),
                format: track.format.as_str().to_string(),
                size: revision.exact_size,
                checksum: revision.exact_sha256,
            };
            let entry_len = serde_json::to_vec(&entry)
                .map(|v| v.len().saturating_add(1))
                .unwrap_or(usize::MAX);
            if estimated_json_bytes.saturating_add(entry_len) > MAX_MANIFEST_JSON_BYTES {
                break;
            }
            estimated_json_bytes = estimated_json_bytes.saturating_add(entry_len);
            total_size = total_size.saturating_add(revision.exact_size);
            catalog_tracks.push(entry);
        }
    }

    let total_tracks = catalog_tracks.len() as i32;

    Ok((
        aircat_json_headers(),
        Json(AirCatCatalogManifest {
            schema: "michi.aircat.manifest.v1".to_string(),
            version: 1,
            device_id: producer_michi_id,
            total_tracks,
            total_size,
            tracks: catalog_tracks,
        }),
    ))
}

/// POST /api/v1/aircat/authorize
///
/// Validates selection and intent against real original assets, records a producer
/// snapshot, reserves the challenge nonce, and issues a signed Ed25519 grant.
pub async fn aircat_authorize_handler(
    State(state): State<AppState>,
    transport: AirCatTransportInfo,
    headers: HeaderMap,
    body_bytes: axum::body::Bytes,
) -> Result<(HeaderMap, Json<aircat_grants::Grant>), (StatusCode, Json<serde_json::Value>)> {
    enforce_aircat_tls_transport(&state, &transport).await?;
    if body_bytes.len() > AUTHORIZE_MAX_BODY_BYTES {
        return Err(aircat_error(
            StatusCode::UNPROCESSABLE_ENTITY,
            "PAYLOAD_TOO_LARGE",
            "authorize request payload exceeds 64 KiB limit",
        ));
    }
    let body: aircat_grants::Request = serde_json::from_slice(&body_bytes).map_err(|_| {
        aircat_error(
            StatusCode::UNPROCESSABLE_ENTITY,
            "INVALID_FIELDS",
            "invalid JSON AirCat authorization payload",
        )
    })?;
    let authenticated_member =
        resolve_authenticated_caller(&state, &headers, Some(&body.intent.destination_michi_id))
            .await?;

    // AUTH-02: destinationMichiId in body MUST match authenticated member
    if body.intent.destination_michi_id != authenticated_member {
        return Err(aircat_error(
            StatusCode::FORBIDDEN,
            "WRONG_AUDIENCE",
            "destinationMichiId does not match authenticated member",
        ));
    }

    let now_ms = chrono::Utc::now().timestamp_millis();
    if body.intent.expires_at <= now_ms {
        return Err(aircat_error(
            StatusCode::UNPROCESSABLE_ENTITY,
            "GRANT_EXPIRED",
            "intent.expiresAt must be in the future",
        ));
    }
    let home_id = state.home_root_authority.home_id();
    let producer_id = state.identity.michi_id().to_base64url();

    // Verify intent source matches this server
    if body.intent.source_michi_id != producer_id {
        return Err(aircat_error(
            StatusCode::FORBIDDEN,
            "WRONG_SOURCE",
            "sourceMichiId does not match producer identity",
        ));
    }

    // Verify manifest hash matching canonical computation
    let computed_manifest_sha = aircat_grants::manifest_sha256(&body.manifest).map_err(|r| {
        let (status, code, msg) = refusal_to_status(r);
        aircat_error(status, code, msg)
    })?;

    if body.manifest_sha256 != computed_manifest_sha {
        return Err(aircat_error(
            StatusCode::CONFLICT,
            "MANIFEST_ALTERED",
            "manifestSha256 does not match canonical manifest calculation",
        ));
    }

    // Verify each selected item exists in server library and matches exact bytes
    let mut approved_assets = Vec::with_capacity(body.manifest.items.len());
    let mut original_revisions = Vec::with_capacity(body.manifest.items.len());

    for item in &body.manifest.items {
        let track_uuid = Uuid::parse_str(&item.remote_track_id).map_err(|_| {
            aircat_error(
                StatusCode::UNPROCESSABLE_ENTITY,
                "INVALID_TRACK_ID",
                "remoteTrackId is not a valid UUID",
            )
        })?;

        let track = michi_db::get_track(&state.db, &track_uuid)
            .await
            .map_err(|e| {
                tracing::warn!("aircat authorize track lookup failed: {e}");
                aircat_error(
                    StatusCode::INTERNAL_SERVER_ERROR,
                    "DB_ERROR",
                    "database error validating authorized track",
                )
            })?
            .ok_or_else(|| {
                aircat_error(
                    StatusCode::NOT_FOUND,
                    "TRACK_NOT_FOUND",
                    "requested track not found in library",
                )
            })?;

        let _permit = AIRCAT_HASH_SEMAPHORE.acquire().await.map_err(|_| {
            aircat_error(
                StatusCode::SERVICE_UNAVAILABLE,
                "CONCURRENCY_LIMIT",
                "aircat hashing semaphore unavailable",
            )
        })?;
        let (_file_item, revision) =
            aircat_original_file::inspect_original_asset(&state.config.music_paths, &track)
                .await
                .map_err(|r| {
                    let (status, code, msg) = refusal_to_status(r);
                    aircat_error(status, code, msg)
                })?;

        if revision.exact_size != item.size
            || !revision.exact_sha256.eq_ignore_ascii_case(&item.sha256)
        {
            return Err(aircat_error(
                StatusCode::CONFLICT,
                "ORIGINAL_BYTES_MISMATCH",
                "requested item size or sha256 does not match server original file",
            ));
        }

        approved_assets.push(ApprovedAsset {
            remote_track_id: item.remote_track_id.clone(),
            exact_size: revision.exact_size,
            exact_sha256: revision.exact_sha256.clone(),
        });

        original_revisions.push(revision);
    }

    // Construct and record ProducerSnapshot (clamp lifetime to 600s max matching issue_grant)
    let clamped_expires_at = now_ms.saturating_add(600_000).min(body.intent.expires_at);
    let snapshot = ProducerSnapshot {
        manifest: body.manifest.clone(),
        manifest_sha256: body.manifest_sha256.clone(),
        authenticated_destination_michi_id: authenticated_member.clone(),
        expires_at_ms: clamped_expires_at,
        originals: original_revisions,
    };

    if !state
        .aircat_security
        .has_snapshot(&body.manifest.transfer_id, &body.manifest_sha256)
    {
        state
            .aircat_security
            .record_producer_snapshot(snapshot, now_ms)
            .map_err(|r| {
                let (status, code, msg) = refusal_to_status(r);
                aircat_error(status, code, msg)
            })?;
    }

    // Reserve nonce and authorization challenge atomically
    let _reserved_snapshot = state
        .aircat_security
        .reserve_authorization(&body, &authenticated_member, now_ms)
        .map_err(|r| {
            if r == Refusal::InvalidFields {
                aircat_error(
                    StatusCode::CONFLICT,
                    "NONCE_REPLAY",
                    "authorization challenge nonce already consumed or invalid",
                )
            } else {
                let (status, code, msg) = refusal_to_status(r);
                aircat_error(status, code, msg)
            }
        })?;

    // Build AuthorizedContext
    let ctx = AuthorizedContext {
        home_id,
        source_michi_id: producer_id,
        destination_michi_id: authenticated_member,
        source_library_id: body.intent.source_library_id.clone(),
        allowed_destination_library_id: body.intent.destination_library_id.clone(),
        is_active_home_member: true,
        may_read_original_files: true,
        approved_assets,
    };

    // Issue grant using HomeRootAuthority
    let grant = aircat_grants::issue_grant(&body, &ctx, &state.home_root_authority, now_ms)
        .map_err(|r| {
            let (status, code, msg) = refusal_to_status(r);
            aircat_error(status, code, msg)
        })?;

    Ok((aircat_json_headers(), Json(grant)))
}

fn accept_encoding_forbids_identity(headers: &HeaderMap) -> bool {
    let Some(raw) = headers
        .get(header::ACCEPT_ENCODING)
        .and_then(|v| v.to_str().ok())
    else {
        return false;
    };
    let lower = raw.to_ascii_lowercase();
    let has_transform = ["gzip", "br", "deflate", "zstd"]
        .iter()
        .any(|enc| lower.contains(enc));
    has_transform && !lower.contains("identity") && !lower.contains('*')
}

struct DownloadStreamGuard {
    state: AppState,
    home_id: String,
    authenticated_member: String,
    transfer_id: String,
    manifest_sha256: String,
    remote_id: String,
    expires_at_millis: i64,
    remaining_bytes: u64,
    expected_file_size: i64,
    expected_modified_unix_ns: Option<i128>,
}

fn checked_download_stream(
    file: tokio::fs::File,
    guard: DownloadStreamGuard,
) -> impl futures_util::Stream<Item = Result<axum::body::Bytes, std::io::Error>> + Send + 'static {
    let last_db_check = tokio::time::Instant::now();
    futures_util::stream::unfold(
        (Some((file, guard)), last_db_check),
        move |(state_tuple, mut last_db_check)| async move {
            let (mut file, mut guard) = state_tuple?;
            if guard.remaining_bytes == 0 {
                return None;
            }
            let now_ms = chrono::Utc::now().timestamp_millis();
            let mut blocked = guard
                .state
                .aircat_security
                .is_member_revoked_in_memory(&guard.authenticated_member);
            if !blocked && last_db_check.elapsed() >= DB_REVOCATION_RECHECK_INTERVAL {
                blocked = check_home_member_authorization(
                    &guard.state,
                    &guard.home_id,
                    &guard.authenticated_member,
                )
                .await
                    != HomeMemberAuthorizationState::Active;
                last_db_check = tokio::time::Instant::now();
            }

            if now_ms >= guard.expires_at_millis
                || blocked
                || guard
                    .state
                    .aircat_security
                    .selected_original(
                        &guard.transfer_id,
                        &guard.manifest_sha256,
                        &guard.authenticated_member,
                        &guard.remote_id,
                        now_ms,
                    )
                    .is_err()
            {
                guard.state.aircat_security.record_midstream_revocation();
                return Some((
                    Err(std::io::Error::new(
                        std::io::ErrorKind::PermissionDenied,
                        "aircat grant expired or member revoked mid-stream",
                    )),
                    (None, last_db_check),
                ));
            }

            match file.metadata().await {
                Ok(meta)
                    if meta.is_file()
                        && meta.len() as i64 == guard.expected_file_size
                        && (guard.expected_modified_unix_ns.is_none()
                            || aircat_original_file::metadata_modified_unix_ns(&meta)
                                == guard.expected_modified_unix_ns) => {}
                _ => {
                    return Some((
                        Err(std::io::Error::new(
                            std::io::ErrorKind::InvalidData,
                            "original file modified mid-stream",
                        )),
                        (None, last_db_check),
                    ));
                }
            }

            let to_read = AIRCAT_CHUNK_BYTES.min(guard.remaining_bytes as usize);
            let mut buf = vec![0u8; to_read];
            match file.read(&mut buf).await {
                Ok(0) => Some((
                    Err(std::io::Error::new(
                        std::io::ErrorKind::UnexpectedEof,
                        "original file truncated mid-stream",
                    )),
                    (None, last_db_check),
                )),
                Ok(n) => {
                    guard.remaining_bytes -= n as u64;
                    guard.state.aircat_security.record_bytes_served(n as u64);
                    buf.truncate(n);
                    Some((
                        Ok(axum::body::Bytes::from(buf)),
                        (Some((file, guard)), last_db_check),
                    ))
                }
                Err(e) => Some((Err(e), (None, last_db_check))),
            }
        },
    )
}

/// GET /api/v1/aircat/download/:remote_id
///
/// Streams raw original uncompressed/original file bytes with ETag and receipt header.
pub async fn aircat_download_handler(
    State(state): State<AppState>,
    transport: AirCatTransportInfo,
    Path(remote_id): Path<String>,
    headers: HeaderMap,
) -> Result<Response, (StatusCode, Json<serde_json::Value>)> {
    enforce_aircat_tls_transport(&state, &transport).await?;
    if accept_encoding_forbids_identity(&headers) {
        return Err(aircat_error(
            StatusCode::NOT_ACCEPTABLE,
            "TRANSFORM_ENCODING_REJECTED",
            "AirCat original downloads require identity encoding without compression",
        ));
    }

    let now_ms = chrono::Utc::now().timestamp_millis();

    let grant_header_raw = match headers
        .get("X-Michi-AirCat-Grant")
        .and_then(|v| v.to_str().ok())
    {
        Some(raw) => raw,
        None => {
            let _ = resolve_authenticated_caller(&state, &headers, None).await?;
            return Err(aircat_error(
                StatusCode::UNAUTHORIZED,
                "MISSING_GRANT",
                "missing X-Michi-AirCat-Grant header",
            ));
        }
    };

    // Compute mandatory protocol receipt header: lowercase_hex(sha256(ASCII(header_value)))
    let receipt = match aircat_grants::receipt_for_grant_header(grant_header_raw) {
        Ok(r) => r,
        Err(_) => {
            let _ = resolve_authenticated_caller(&state, &headers, None).await?;
            return Err(aircat_error(
                StatusCode::UNPROCESSABLE_ENTITY,
                "INVALID_GRANT_HEADER",
                "grant header is not valid base64url or exceeds size limits",
            ));
        }
    };

    // Decode grant JSON
    let grant_json_bytes = match URL_SAFE_NO_PAD.decode(grant_header_raw) {
        Ok(b) => b,
        Err(_) => {
            let _ = resolve_authenticated_caller(&state, &headers, None).await?;
            return Err(aircat_error(
                StatusCode::UNPROCESSABLE_ENTITY,
                "INVALID_GRANT_BASE64",
                "failed to decode base64url grant payload",
            ));
        }
    };

    let grant: aircat_grants::Grant = match serde_json::from_slice(&grant_json_bytes) {
        Ok(g) => g,
        Err(_) => {
            let _ = resolve_authenticated_caller(&state, &headers, None).await?;
            return Err(aircat_error(
                StatusCode::UNPROCESSABLE_ENTITY,
                "INVALID_GRANT_JSON",
                "failed to parse grant json",
            ));
        }
    };

    // Authenticate caller session
    let authenticated_member =
        resolve_authenticated_caller(&state, &headers, Some(&grant.destination_michi_id)).await?;

    // Verify audience matches authenticated caller
    if grant.destination_michi_id != authenticated_member {
        return Err(aircat_error(
            StatusCode::FORBIDDEN,
            "WRONG_AUDIENCE",
            "grant destinationMichiId does not match authenticated member",
        ));
    }

    // Verify Home signature and grant parameters
    let root_pk_bytes = decode_base64url_strict(&state.home_root_authority.public_key_base64url())
        .map_err(|_| {
            aircat_error(
                StatusCode::INTERNAL_SERVER_ERROR,
                "CRYPTO_ERROR",
                "failed to decode root authority public key",
            )
        })?;
    let root_key = VerifyingKey::from_bytes(&root_pk_bytes.try_into().map_err(|_| {
        aircat_error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "CRYPTO_ERROR",
            "invalid root authority public key length",
        )
    })?)
    .map_err(|_| {
        aircat_error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "CRYPTO_ERROR",
            "invalid root authority public key format",
        )
    })?;

    ensure_member_authorized(
        check_home_member_authorization(&state, &grant.home_id, &grant.destination_michi_id).await,
    )?;

    aircat_grants::verify_grant(&grant, &root_key, &authenticated_member, now_ms, false).map_err(
        |r| {
            let (status, code, msg) = refusal_to_status(r);
            aircat_error(status, code, msg)
        },
    )?;

    // Verify remote_id is in retained authorized snapshot
    let revision = state
        .aircat_security
        .selected_original(
            &grant.transfer_id,
            &grant.manifest_sha256,
            &authenticated_member,
            &remote_id,
            now_ms,
        )
        .map_err(|r| {
            let (status, code, msg) = refusal_to_status(r);
            aircat_error(status, code, msg)
        })?;

    // Lookup track in DB
    let track_uuid = Uuid::parse_str(&remote_id).map_err(|_| {
        aircat_error(
            StatusCode::UNPROCESSABLE_ENTITY,
            "INVALID_TRACK_ID",
            "remote_id is not a valid UUID",
        )
    })?;

    let track = michi_db::get_track(&state.db, &track_uuid)
        .await
        .map_err(|e| {
            tracing::warn!("aircat download track lookup failed: {e}");
            aircat_error(
                StatusCode::INTERNAL_SERVER_ERROR,
                "DB_ERROR",
                "database error looking up track",
            )
        })?
        .ok_or_else(|| {
            aircat_error(
                StatusCode::NOT_FOUND,
                "TRACK_NOT_FOUND",
                "track not found in server library",
            )
        })?;

    // Open original file descriptor without following symlinks
    let (_path, mut file) =
        aircat_original_file::open_original_file_no_symlinks(&state.config.music_paths, &track)
            .await
            .map_err(|r| {
                let (status, code, msg) = refusal_to_status(r);
                aircat_error(status, code, msg)
            })?;

    // Verify file revision (size + inode + mtime) in descriptor has not changed
    let metadata = file.metadata().await.map_err(|e| {
        tracing::warn!("aircat download fstat failed: {e}");
        aircat_error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "IO_ERROR",
            "I/O error inspecting original file metadata",
        )
    })?;

    let file_len = metadata.len() as i64;
    if file_len <= 0 {
        return Err(aircat_error(
            StatusCode::NOT_FOUND,
            "ASSET_NOT_FOUND",
            "original asset is empty",
        ));
    }
    if !aircat_original_file::revision_matches_metadata(&revision, &metadata) {
        return Err(aircat_error(
            StatusCode::CONFLICT,
            "FILE_REVISION_CHANGED",
            "original file size, inode, or mtime changed during transfer",
        ));
    }

    let filename = format!("{}.{}", track.id, track.format.as_str());

    // 304 Not Modified when If-None-Match matches strong ETag and no Range is requested
    if !headers.contains_key(header::RANGE) {
        if let Some(inm) = headers
            .get(header::IF_NONE_MATCH)
            .and_then(|v| v.to_str().ok())
        {
            if inm
                .split(',')
                .any(|tag| tag.trim() == revision.strong_etag || tag.trim() == "*")
            {
                let resp = Response::builder()
                    .status(StatusCode::NOT_MODIFIED)
                    .header(AIRCAT_PROTOCOL_HEADER, AIRCAT_PROTOCOL_VALUE)
                    .header(header::CACHE_CONTROL, "no-store, no-transform")
                    .header(header::ETAG, &revision.strong_etag)
                    .header("X-Michi-AirCat-Authorized-Grant-SHA256", &receipt)
                    .body(Body::empty())
                    .map_err(|e| {
                        tracing::warn!("aircat 304 response build error: {e}");
                        aircat_error(
                            StatusCode::INTERNAL_SERVER_ERROR,
                            "RESPONSE_BUILD_ERROR",
                            "failed to construct AirCat response",
                        )
                    })?;
                return Ok(resp);
            }
        }
    }

    state.aircat_security.record_download_started();

    // Check If-Range header
    let if_range_matched =
        if let Some(if_range) = headers.get(header::IF_RANGE).and_then(|h| h.to_str().ok()) {
            if_range.trim() == revision.strong_etag
        } else {
            true
        };

    // Range handling
    if if_range_matched {
        if let Some(range_header) = headers.get(header::RANGE).and_then(|h| h.to_str().ok()) {
            match michi_streaming::parse_range(range_header, file_len as u64) {
                Ok(range) => {
                    file.seek(std::io::SeekFrom::Start(range.start))
                        .await
                        .map_err(|e| {
                            tracing::warn!("aircat seek failed: {e}");
                            aircat_error(
                                StatusCode::INTERNAL_SERVER_ERROR,
                                "IO_ERROR",
                                "I/O error seeking original file range",
                            )
                        })?;

                    let stream = checked_download_stream(
                        file,
                        DownloadStreamGuard {
                            state: state.clone(),
                            home_id: grant.home_id.clone(),
                            authenticated_member: authenticated_member.clone(),
                            transfer_id: grant.transfer_id.clone(),
                            manifest_sha256: grant.manifest_sha256.clone(),
                            remote_id: remote_id.clone(),
                            expires_at_millis: grant.expires_at_millis,
                            remaining_bytes: range.content_length(),
                            expected_file_size: revision.exact_size,
                            expected_modified_unix_ns: revision.modified_unix_ns,
                        },
                    );

                    let response = Response::builder()
                        .status(StatusCode::PARTIAL_CONTENT)
                        .header(AIRCAT_PROTOCOL_HEADER, AIRCAT_PROTOCOL_VALUE)
                        .header(header::CONTENT_TYPE, "application/octet-stream")
                        .header(header::CACHE_CONTROL, "no-store, no-transform")
                        .header(header::CONTENT_RANGE, range.content_range_header())
                        .header(header::CONTENT_LENGTH, range.content_length().to_string())
                        .header(header::ACCEPT_RANGES, "bytes")
                        .header(header::ETAG, &revision.strong_etag)
                        .header("X-Michi-AirCat-Authorized-Grant-SHA256", receipt)
                        .header(
                            header::CONTENT_DISPOSITION,
                            format!("attachment; filename=\"{filename}\""),
                        )
                        .body(Body::from_stream(stream))
                        .map_err(|e| {
                            tracing::warn!("aircat 206 response build error: {e}");
                            aircat_error(
                                StatusCode::INTERNAL_SERVER_ERROR,
                                "RESPONSE_BUILD_ERROR",
                                "failed to construct AirCat partial response",
                            )
                        })?;

                    return Ok(response);
                }
                Err(_) => {
                    let resp = Response::builder()
                        .status(StatusCode::RANGE_NOT_SATISFIABLE)
                        .header(AIRCAT_PROTOCOL_HEADER, AIRCAT_PROTOCOL_VALUE)
                        .header(header::CACHE_CONTROL, "no-store, no-transform")
                        .header(header::CONTENT_RANGE, format!("bytes */{file_len}"))
                        .header(header::ETAG, &revision.strong_etag)
                        .header("X-Michi-AirCat-Authorized-Grant-SHA256", receipt)
                        .body(Body::empty())
                        .map_err(|e| {
                            tracing::warn!("aircat 416 response build error: {e}");
                            aircat_error(
                                StatusCode::INTERNAL_SERVER_ERROR,
                                "RESPONSE_BUILD_ERROR",
                                "failed to construct AirCat 416 response",
                            )
                        })?;
                    return Ok(resp);
                }
            }
        }
    }

    // Full 200 OK download
    let stream = checked_download_stream(
        file,
        DownloadStreamGuard {
            state: state.clone(),
            home_id: grant.home_id.clone(),
            authenticated_member,
            transfer_id: grant.transfer_id,
            manifest_sha256: grant.manifest_sha256,
            remote_id,
            expires_at_millis: grant.expires_at_millis,
            remaining_bytes: file_len as u64,
            expected_file_size: revision.exact_size,
            expected_modified_unix_ns: revision.modified_unix_ns,
        },
    );
    let response = Response::builder()
        .status(StatusCode::OK)
        .header(AIRCAT_PROTOCOL_HEADER, AIRCAT_PROTOCOL_VALUE)
        .header(header::CONTENT_TYPE, "application/octet-stream")
        .header(header::CACHE_CONTROL, "no-store, no-transform")
        .header(header::CONTENT_LENGTH, file_len.to_string())
        .header(header::ACCEPT_RANGES, "bytes")
        .header(header::ETAG, &revision.strong_etag)
        .header("X-Michi-AirCat-Authorized-Grant-SHA256", receipt)
        .header(
            header::CONTENT_DISPOSITION,
            format!("attachment; filename=\"{filename}\""),
        )
        .body(Body::from_stream(stream))
        .map_err(|e| {
            tracing::warn!("aircat 200 response build error: {e}");
            aircat_error(
                StatusCode::INTERNAL_SERVER_ERROR,
                "RESPONSE_BUILD_ERROR",
                "failed to construct AirCat download response",
            )
        })?;

    Ok(response)
}

/// GET /api/v1/aircat/enrollment-qr
///
/// Generates an administrative AirCat enrollment QR payload (michi.aircat.home.enrollment.v1).
/// Fails closed with 503 if real HTTPS/TLS + SPKI pinning is not configured or 403 over cleartext HTTP.
pub async fn aircat_enrollment_qr_handler(
    State(state): State<AppState>,
    transport: AirCatTransportInfo,
    headers: HeaderMap,
) -> Result<(HeaderMap, Json<AirCatTrustedEnrollmentQr>), (StatusCode, Json<serde_json::Value>)> {
    enforce_aircat_tls_transport(&state, &transport).await?;
    let _authenticated_admin = resolve_webui_or_bearer_caller(&state, &headers, true).await?;

    if !state.is_aircat_tls_ready().await {
        return Err(aircat_error(
            StatusCode::SERVICE_UNAVAILABLE,
            "TLS_NOT_CONFIGURED",
            "HTTPS/TLS listener with SPKI pinning is not active for AirCat enrollment",
        ));
    }

    let tls_info = state.aircat_tls.read().await.clone().ok_or_else(|| {
        aircat_error(
            StatusCode::SERVICE_UNAVAILABLE,
            "TLS_NOT_CONFIGURED",
            "HTTPS/TLS certificate and SPKI pin are not configured for AirCat enrollment",
        )
    })?;

    let now_ms = chrono::Utc::now().timestamp_millis();
    let home_id = state.home_root_authority.home_id();
    let root_pk = state.home_root_authority.public_key_base64url();
    let source_michi_id = state.identity.michi_id().to_base64url();

    let mut random_nonce = [0u8; 24];
    use rand::RngCore;
    rand::rngs::OsRng.fill_bytes(&mut random_nonce);
    let nonce_base64_url = URL_SAFE_NO_PAD.encode(random_nonce);
    let expires_at_millis = now_ms + 600_000;

    // Record server-issued nonce provenance in bounded RAM store so `/enrollment-qr/svg`
    // only renders payloads genuinely issued by THIS server within their validity window (S731-07).
    {
        let mut issued = state
            .issued_enrollment_qr_nonces
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        issued.retain(|_, exp| *exp > now_ms);
        if issued.len() >= MAX_ISSUED_ENROLLMENT_QR_NONCES {
            return Err(aircat_error(
                StatusCode::TOO_MANY_REQUESTS,
                "RATE_LIMITED",
                "Too many active Home enrollment QR payloads; wait for previous QR codes to expire",
            ));
        }
        issued.insert(nonce_base64_url.clone(), expires_at_millis);
    }

    Ok((
        aircat_json_headers(),
        Json(AirCatTrustedEnrollmentQr {
            qr_type: "michi.aircat.home.enrollment.v1".to_string(),
            home_id: home_id.clone(),
            authority_michi_id: home_id,
            authority_public_key_base64_url: root_pk,
            source_michi_id,
            pinned_base_url: tls_info.pinned_base_url,
            tls_spki_sha256: tls_info.tls_spki_sha256,
            nonce_base64_url,
            issued_at_millis: now_ms,
            expires_at_millis,
        }),
    ))
}

/// Renders a standards-compliant, high-contrast black-on-white QR code SVG locally
/// using the workspace `qrcode` crate (zero third-party services or CDNs, 4-module
/// quiet zone, crisp `<rect>` modules for maximum camera scannability on Android).
pub fn render_qr_svg_high_contrast(
    payload: &str,
    title: &str,
    ec_level: qrcode::EcLevel,
) -> Result<String, &'static str> {
    let code = qrcode::QrCode::with_error_correction_level(payload.as_bytes(), ec_level)
        .map_err(|_| "QR code generation failed")?;
    let modules = code.to_colors();
    let size = code.width();
    let quiet = 4usize;
    let total_units = size + quiet * 2;
    let pixel_size = 440u32;

    let escaped_title = title
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;");

    let mut svg = String::with_capacity(size * size * 16 + 512);
    svg.push_str(&format!(
        r##"<?xml version="1.0" encoding="UTF-8"?><svg xmlns="http://www.w3.org/2000/svg" role="img" width="{pixel_size}" height="{pixel_size}" viewBox="0 0 {total_units} {total_units}" shape-rendering="crispEdges"><title>{escaped_title}</title><rect width="{total_units}" height="{total_units}" fill="#ffffff"/>"##,
    ));
    svg.push_str(r##"<path fill="#000000" d=""##);
    for y in 0..size {
        for x in 0..size {
            if modules[y * size + x] == qrcode::types::Color::Dark {
                let gx = x + quiet;
                let gy = y + quiet;
                use std::fmt::Write;
                let _ = write!(svg, "M{gx},{gy}h1v1h-1z");
            }
        }
    }
    svg.push_str(r#""/></svg>"#);
    Ok(svg)
}

/// POST /api/v1/aircat/enrollment-qr/svg (R1.7.3)
///
/// Renders a locally generated, high-contrast SVG QR code for a canonical
/// `AirCatTrustedEnrollmentQr` (`michi.aircat.home.enrollment.v1`) payload obtained from
/// `GET /api/v1/aircat/enrollment-qr`.
///
/// Fails closed unless:
/// - Transport is verified HTTPS (503 if TLS not configured, 403 over cleartext HTTP)
/// - Caller is an authenticated administrator
/// - Every identity, authority, URL, SPKI pin, nonce, and validity field matches THIS
///   server's live Home/TLS configuration (cannot be abused as an arbitrary QR oracle).
pub async fn aircat_enrollment_qr_svg_handler(
    State(state): State<AppState>,
    transport: AirCatTransportInfo,
    headers: HeaderMap,
    Json(qr): Json<AirCatTrustedEnrollmentQr>,
) -> Result<axum::response::Response, (StatusCode, Json<serde_json::Value>)> {
    enforce_aircat_tls_transport(&state, &transport).await?;
    let _authenticated_admin = resolve_webui_or_bearer_caller(&state, &headers, true).await?;

    if !state.is_aircat_tls_ready().await {
        return Err(aircat_error(
            StatusCode::SERVICE_UNAVAILABLE,
            "TLS_NOT_CONFIGURED",
            "HTTPS/TLS listener with SPKI pinning is not active for AirCat enrollment",
        ));
    }

    let tls_info = state.aircat_tls.read().await.clone().ok_or_else(|| {
        aircat_error(
            StatusCode::SERVICE_UNAVAILABLE,
            "TLS_NOT_CONFIGURED",
            "HTTPS/TLS certificate and SPKI pin are not configured for AirCat enrollment",
        )
    })?;

    let expected_home_id = state.home_root_authority.home_id();
    let expected_root_pk = state.home_root_authority.public_key_base64url();
    let expected_source_id = state.identity.michi_id().to_base64url();
    let now_ms = chrono::Utc::now().timestamp_millis();

    let nonce_ok = decode_base64url_strict(&qr.nonce_base64_url)
        .map(|b| (16..=64).contains(&b.len()) && URL_SAFE_NO_PAD.encode(&b) == qr.nonce_base64_url)
        .unwrap_or(false);
    let nonce_provenance_ok = {
        let mut issued = state
            .issued_enrollment_qr_nonces
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        issued.retain(|_, exp| *exp > now_ms);
        issued
            .get(&qr.nonce_base64_url)
            .map(|recorded_exp| *recorded_exp == qr.expires_at_millis && now_ms < *recorded_exp)
            .unwrap_or(false)
    };
    let window_ok = qr.issued_at_millis > 0
        && qr.expires_at_millis > qr.issued_at_millis
        && (qr.expires_at_millis - qr.issued_at_millis) <= 600_000
        && qr.issued_at_millis <= now_ms + 60_000
        && now_ms < qr.expires_at_millis;

    if qr.qr_type != "michi.aircat.home.enrollment.v1"
        || qr.home_id != expected_home_id
        || qr.authority_michi_id != expected_home_id
        || qr.authority_public_key_base64_url != expected_root_pk
        || qr.source_michi_id != expected_source_id
        || qr.pinned_base_url != tls_info.pinned_base_url
        || qr.tls_spki_sha256 != tls_info.tls_spki_sha256
        || !nonce_ok
        || !nonce_provenance_ok
        || !window_ok
    {
        return Err(aircat_error(
            StatusCode::UNPROCESSABLE_ENTITY,
            "INVALID_ENROLLMENT_QR_PAYLOAD",
            "Enrollment QR payload does not match this server's active Home authority, TLS pin, server-issued nonce, or validity window",
        ));
    }

    let canonical_json = serde_json::to_string(&qr).map_err(|_| {
        aircat_error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "QR_SERIALIZATION_ERROR",
            "failed to serialize enrollment QR payload",
        )
    })?;

    let svg = render_qr_svg_high_contrast(
        &canonical_json,
        "Michi Home Administrative Enrollment QR",
        qrcode::EcLevel::L,
    )
    .map_err(|msg| aircat_error(StatusCode::INTERNAL_SERVER_ERROR, "QR_RENDER_ERROR", msg))?;

    let mut resp_headers = aircat_json_headers();
    resp_headers.insert(
        header::CONTENT_TYPE,
        header::HeaderValue::from_static("image/svg+xml; charset=utf-8"),
    );
    resp_headers.insert(header::PRAGMA, header::HeaderValue::from_static("no-cache"));
    resp_headers.insert(
        header::X_CONTENT_TYPE_OPTIONS,
        header::HeaderValue::from_static("nosniff"),
    );
    resp_headers.insert(
        header::HeaderName::from_static("cross-origin-resource-policy"),
        header::HeaderValue::from_static("same-origin"),
    );

    use axum::response::IntoResponse;
    Ok((resp_headers, svg).into_response())
}

/// POST /api/v1/auth/challenge
///
/// Issues a one-time cryptographic challenge for HOME_MEMBERSHIP mutual device authentication.
pub async fn home_auth_challenge_handler(
    State(state): State<AppState>,
    Json(body): Json<michi_identity::types::DeviceAuthChallengeRequest>,
) -> Result<
    Json<michi_identity::types::DeviceAuthChallengeResponse>,
    (StatusCode, Json<serde_json::Value>),
> {
    if body.client_michi_id.len() != 43
        || decode_base64url_strict(&body.client_michi_id)
            .map(|b| b.len() != 32)
            .unwrap_or(true)
    {
        return Err(aircat_error(
            StatusCode::UNPROCESSABLE_ENTITY,
            "INVALID_FIELDS",
            "client_michi_id must be a canonical 43-character base64url Michi ID",
        ));
    }

    let home_id = state.home_root_authority.home_id();
    if body.home_id != home_id {
        return Err(aircat_error(
            StatusCode::FORBIDDEN,
            "HOME_ID_MISMATCH",
            "home_id does not match this server's Home authority",
        ));
    }
    let derived_client_id = michi_identity::IdentityManager::derive_michi_id(
        &body.client_public_key,
    )
    .map_err(|_| {
        aircat_error(
            StatusCode::UNPROCESSABLE_ENTITY,
            "INVALID_FIELDS",
            "invalid client_public_key",
        )
    })?;
    if derived_client_id.to_base64url() != body.client_michi_id {
        return Err(aircat_error(
            StatusCode::FORBIDDEN,
            "IDENTITY_MISMATCH",
            "client_michi_id does not match client_public_key",
        ));
    }

    ensure_member_authorized(
        check_home_member_authorization(&state, &home_id, &body.client_michi_id).await,
    )?;

    let mut nonce_bytes = [0u8; 32];
    use rand::RngCore;
    rand::rngs::OsRng.fill_bytes(&mut nonce_bytes);
    let challenge_nonce = URL_SAFE_NO_PAD.encode(nonce_bytes);
    let now_ms = chrono::Utc::now().timestamp_millis();

    let challenge_id = state
        .aircat_security
        .issue_home_challenge(
            &body.client_michi_id,
            challenge_nonce.clone(),
            now_ms,
            60_000,
        )
        .map_err(|r| {
            let (status, code, msg) = refusal_to_status(r);
            aircat_error(status, code, msg)
        })?;

    Ok(Json(michi_identity::types::DeviceAuthChallengeResponse {
        challenge_id,
        challenge_nonce,
        server_michi_id: state.identity.michi_id().to_base64url(),
        server_public_key: state.identity.public_key_base64url(),
        expires_in: 60,
    }))
}

/// Validates durable SQLite `home_members` state for `client_michi_id`:
/// - Fails closed (`503 MEMBERSHIP_STORE_UNAVAILABLE`) on SQLite error.
/// - Fails closed (`503 MEMBERSHIP_STORE_CORRUPT`) if persisted serial is negative.
/// - Rejects persisted revocation (`403 MEMBER_REVOKED`) and caches revocation in RAM.
/// - Rejects rolled-back membership serials (`403 MEMBERSHIP_STALE`) using safe `u64::try_from`
///   conversion (zero `u64 as i64` wraparound).
/// - Permits validly Home-Root-signed memberships when no `home_members` row exists (`None`),
///   matching the canonical Michi Home cryptographic trust model.
async fn validate_persisted_member_anti_rollback(
    state: &AppState,
    home_id: &str,
    client_michi_id: &str,
    membership_serial: u64,
) -> Result<(), (StatusCode, Json<serde_json::Value>)> {
    let persisted_member = michi_db::get_home_member_by_id(&state.db, home_id, client_michi_id)
        .await
        .map_err(|e| {
            tracing::error!("home_auth_session failed to query home_members: {e}");
            aircat_error(
                StatusCode::SERVICE_UNAVAILABLE,
                "MEMBERSHIP_STORE_UNAVAILABLE",
                "unable to verify durable Home membership state; refusing session fail-closed",
            )
        })?;
    if let Some(member_rec) = persisted_member {
        if member_rec.revoked {
            state.aircat_security.revoke_member(client_michi_id);
            return Err(aircat_error(
                StatusCode::FORBIDDEN,
                "MEMBER_REVOKED",
                "member identity is revoked in durable Home membership store",
            ));
        }
        let persisted_serial = u64::try_from(member_rec.serial).map_err(|_| {
            tracing::error!(
                home_id = %home_id,
                device_michi_id = %client_michi_id,
                raw_serial = member_rec.serial,
                "corrupt negative serial in home_members; refusing session fail-closed"
            );
            aircat_error(
                StatusCode::SERVICE_UNAVAILABLE,
                "MEMBERSHIP_STORE_CORRUPT",
                "persisted Home membership serial is invalid; refusing session fail-closed",
            )
        })?;
        if membership_serial < persisted_serial {
            return Err(aircat_error(
                StatusCode::FORBIDDEN,
                "MEMBERSHIP_STALE",
                "membership certificate serial is superseded by a newer enrollment",
            ));
        }
    }
    Ok(())
}

/// POST /api/v1/auth/session
///
/// Verifies Home membership certificate + Ed25519 challenge signature and establishes a
/// bound HOME_MEMBERSHIP bearer session exclusively in the dedicated Home session store.
/// Closes TOCTOU windows against concurrent revocation or re-enrollment by capturing
/// the per-member authorization generation before SQLite reads, revalidating SQLite state
/// immediately prior to publication, and committing via atomic CAS generation/serial check.
pub async fn home_auth_session_handler(
    State(state): State<AppState>,
    Json(body): Json<michi_identity::types::DeviceAuthSessionRequest>,
) -> Result<
    Json<michi_identity::types::DeviceAuthSessionResponse>,
    (StatusCode, Json<serde_json::Value>),
> {
    let now_ms = chrono::Utc::now().timestamp_millis();
    let home_id = state.home_root_authority.home_id();
    let root_pk = state.home_root_authority.public_key_base64url();

    if body.client_michi_id != body.membership.device_michi_id {
        return Err(aircat_error(
            StatusCode::FORBIDDEN,
            "IDENTITY_MISMATCH",
            "client_michi_id does not match membership.device_michi_id",
        ));
    }

    // Capture authorization generation BEFORE any SQLite reads or crypto work.
    let observed_generation = state
        .aircat_security
        .member_auth_generation(&body.client_michi_id);

    ensure_member_authorized(
        check_home_member_authorization(&state, &home_id, &body.client_michi_id).await,
    )?;

    let challenge_nonce = state
        .aircat_security
        .consume_home_challenge(&body.challenge_id, &body.client_michi_id, now_ms)
        .map_err(|r| {
            let (status, code, msg) = refusal_to_status(r);
            aircat_error(status, code, msg)
        })?;

    let mut revocations = state.receiver_manager.get_revocations().await;
    let db_revs = michi_db::list_home_revocations_db(&state.db, &home_id)
        .await
        .map_err(|e| {
            tracing::error!("home_auth_session failed to read home_revocations: {e}");
            aircat_error(
                StatusCode::SERVICE_UNAVAILABLE,
                "REVOCATION_STORE_UNAVAILABLE",
                "unable to verify Home revocation state; refusing session creation fail-closed",
            )
        })?;
    for r in db_revs {
        if !revocations
            .iter()
            .any(|existing| existing.revoked_device_michi_id == r.revoked_device_michi_id)
        {
            revocations.push(michi_identity::HomeDeviceRevocationDto {
                version: r.version as u32,
                home_id: r.home_id,
                revoked_device_michi_id: r.revoked_device_michi_id,
                revoked_at: r.revoked_at,
                reason: r.reason,
                signature: r.signature,
            });
        }
    }

    michi_identity::home::verify_membership(&body.membership, &root_pk, &home_id, &revocations)
        .map_err(|e| match e {
            michi_identity::home::HomeAuthError::DeviceRevoked => {
                aircat_error(StatusCode::FORBIDDEN, "MEMBER_REVOKED", "member is revoked")
            }
            other => {
                tracing::warn!("aircat membership verification failed: {other}");
                aircat_error(
                    StatusCode::FORBIDDEN,
                    "UNTRUSTED_MEMBER",
                    "membership certificate verification failed",
                )
            }
        })?;

    validate_persisted_member_anti_rollback(
        &state,
        &home_id,
        &body.client_michi_id,
        body.membership.serial,
    )
    .await?;

    let server_michi_id = state.identity.michi_id().to_base64url();
    let challenge_id_str = body.challenge_id.to_string();
    let sig_ok = michi_identity::home::verify_device_auth_challenge(
        &body.membership.device_public_key,
        &body.client_signature,
        &home_id,
        &server_michi_id,
        &body.client_michi_id,
        &challenge_id_str,
        &challenge_nonce,
    )
    .unwrap_or(false);

    if !sig_ok {
        return Err(aircat_error(
            StatusCode::FORBIDDEN,
            "BAD_SIGNATURE",
            "invalid device challenge signature",
        ));
    }

    // Pre-publish revalidation (R1.7.3.2 Fase C): re-verify durable revocation and membership
    // serial immediately prior to atomic session publication so a revocation or re-enrollment
    // committed during Ed25519 verification can never be bypassed.
    ensure_member_authorized(
        check_home_member_authorization(&state, &home_id, &body.client_michi_id).await,
    )?;
    validate_persisted_member_anti_rollback(
        &state,
        &home_id,
        &body.client_michi_id,
        body.membership.serial,
    )
    .await?;

    let mut token_bytes = [0u8; 32];
    use rand::RngCore;
    rand::rngs::OsRng.fill_bytes(&mut token_bytes);
    let session_token = format!("michi_home_{}", URL_SAFE_NO_PAD.encode(token_bytes));

    let ttl_secs: u64 = 3600;
    let publish_now_ms = chrono::Utc::now().timestamp_millis();
    // R1.1-M5 + R1.7.3.2 Fase C: Atomic generation + serial + revocation checked publication
    // exclusively in the dedicated Home session store (zero locks held across async I/O).
    state
        .aircat_security
        .try_record_home_session_checked(
            session_token.clone(),
            body.client_michi_id.clone(),
            body.membership.serial,
            observed_generation,
            publish_now_ms,
            (ttl_secs as i64) * 1000,
        )
        .map_err(|err| match err {
            crate::aircat_producer_security::HomeSessionPublishError::Revoked => aircat_error(
                StatusCode::FORBIDDEN,
                "MEMBER_REVOKED",
                "member was revoked during authentication",
            ),
            crate::aircat_producer_security::HomeSessionPublishError::StaleSerial => aircat_error(
                StatusCode::FORBIDDEN,
                "MEMBERSHIP_STALE",
                "membership certificate serial was superseded during authentication",
            ),
            crate::aircat_producer_security::HomeSessionPublishError::StaleGeneration => {
                if state.aircat_security.is_lock_poisoned() {
                    aircat_error(
                        StatusCode::SERVICE_UNAVAILABLE,
                        "SESSION_STORE_UNAVAILABLE",
                        "Home session store unavailable; refusing session fail-closed",
                    )
                } else if state
                    .aircat_security
                    .is_member_revoked_in_memory(&body.client_michi_id)
                {
                    aircat_error(
                        StatusCode::FORBIDDEN,
                        "MEMBER_REVOKED",
                        "member was revoked during authentication",
                    )
                } else if body.membership.serial
                    < state
                        .aircat_security
                        .member_min_serial(&body.client_michi_id)
                {
                    aircat_error(
                        StatusCode::FORBIDDEN,
                        "MEMBERSHIP_STALE",
                        "membership certificate serial was superseded during authentication",
                    )
                } else {
                    // Transient generation bump (e.g. session reset/expiration) while the client's
                    // membership certificate serial is STILL valid and unrevoked: return retryable
                    // 503 SESSION_STORE_UNAVAILABLE so Mobile backs off instead of deleting valid trust.
                    aircat_error(
                        StatusCode::SERVICE_UNAVAILABLE,
                        "SESSION_STORE_UNAVAILABLE",
                        "member authorization state changed transiently during authentication; retry with existing membership",
                    )
                }
            }
            crate::aircat_producer_security::HomeSessionPublishError::LockPoisoned => aircat_error(
                StatusCode::SERVICE_UNAVAILABLE,
                "SESSION_STORE_UNAVAILABLE",
                "Home session store unavailable; refusing session fail-closed",
            ),
        })?;
    let _ = michi_db::touch_home_member_last_seen(
        &state.db,
        &home_id,
        &body.client_michi_id,
        &chrono::Utc::now().to_rfc3339(),
    )
    .await;

    // Mutual authentication confirmation MUST sign over session_token (matching
    // michi_identity::home::verify_server_auth_session), never challenge_nonce.
    let confirm_payload = michi_identity::home::server_auth_confirm_payload(
        &home_id,
        &server_michi_id,
        &body.client_michi_id,
        &challenge_id_str,
        &session_token,
    );
    let (server_signature, _) = state.identity.sign_base64url(&confirm_payload);

    Ok(Json(michi_identity::types::DeviceAuthSessionResponse {
        session_token,
        token_type: "Bearer".to_string(),
        expires_in: ttl_secs,
        server_michi_id,
        server_membership: state.server_membership.clone(),
        server_signature,
    }))
}

/// POST /api/v1/home/enrollment/challenge
///
/// Issues a single-use Ed25519 proof-of-possession challenge for a client device
/// requesting authorized Home membership bootstrap. Never grants membership.
pub async fn home_enrollment_challenge_handler(
    State(state): State<AppState>,
    Json(body): Json<michi_identity::HomeEnrollmentChallengeRequest>,
) -> Result<
    Json<michi_identity::HomeEnrollmentChallengeResponse>,
    (StatusCode, Json<serde_json::Value>),
> {
    if body.purpose != "home_enrollment" {
        return Err(aircat_error(
            StatusCode::UNPROCESSABLE_ENTITY,
            "INVALID_FIELDS",
            "purpose must be 'home_enrollment'",
        ));
    }
    let home_id = state.home_root_authority.home_id();
    if body.home_id != home_id {
        return Err(aircat_error(
            StatusCode::FORBIDDEN,
            "HOME_ID_MISMATCH",
            "home_id does not match this server's Home authority",
        ));
    }
    let derived = michi_identity::IdentityManager::derive_michi_id(&body.client_public_key)
        .map_err(|_| {
            aircat_error(
                StatusCode::UNPROCESSABLE_ENTITY,
                "INVALID_FIELDS",
                "invalid client_public_key",
            )
        })?;
    if derived.to_base64url() != body.client_michi_id {
        return Err(aircat_error(
            StatusCode::FORBIDDEN,
            "IDENTITY_MISMATCH",
            "client_michi_id does not derive from client_public_key",
        ));
    }
    ensure_member_authorized(
        check_home_member_authorization(&state, &home_id, &body.client_michi_id).await,
    )?;

    let mut nonce_bytes = [0u8; 32];
    use rand::RngCore;
    rand::rngs::OsRng.fill_bytes(&mut nonce_bytes);
    let challenge_nonce = URL_SAFE_NO_PAD.encode(nonce_bytes);
    let now_ms = chrono::Utc::now().timestamp_millis();
    let ttl_secs: u64 = 120;

    let challenge_id = state
        .aircat_security
        .issue_enrollment_challenge(
            &home_id,
            &body.client_michi_id,
            &body.client_public_key,
            challenge_nonce.clone(),
            now_ms,
            (ttl_secs as i64) * 1000,
        )
        .map_err(|r| {
            let (status, code, msg) = refusal_to_status(r);
            aircat_error(status, code, msg)
        })?;

    Ok(Json(michi_identity::HomeEnrollmentChallengeResponse {
        challenge_id,
        challenge_nonce,
        home_id,
        server_michi_id: state.identity.michi_id().to_base64url(),
        server_public_key: state.identity.public_key_base64url(),
        expires_in: ttl_secs,
    }))
}

/// POST /api/v1/home/enrollment/request
///
/// Verifies client Ed25519 proof-of-possession over the enrollment challenge and
/// enqueues a durable SQLite PENDING request for explicit administrator approval.
/// Never self-enrolls.
pub async fn home_enrollment_request_handler(
    State(state): State<AppState>,
    Json(body): Json<michi_identity::HomeEnrollmentRequest>,
) -> Result<
    (
        StatusCode,
        Json<michi_identity::HomeEnrollmentRequestResponse>,
    ),
    (StatusCode, Json<serde_json::Value>),
> {
    let home_id = state.home_root_authority.home_id();
    if body.home_id != home_id {
        return Err(aircat_error(
            StatusCode::FORBIDDEN,
            "HOME_ID_MISMATCH",
            "home_id does not match this server's Home authority",
        ));
    }
    if body.device_name.trim().is_empty()
        || body.device_name.len() > 128
        || body.requested_roles.is_empty()
    {
        return Err(aircat_error(
            StatusCode::UNPROCESSABLE_ENTITY,
            "INVALID_FIELDS",
            "device_name (1..=128 chars) and at least one requested role are required",
        ));
    }
    if !matches!(
        body.device_type.as_str(),
        "mobile" | "desktop" | "player" | "server" | "stream"
    ) {
        return Err(aircat_error(
            StatusCode::UNPROCESSABLE_ENTITY,
            "INVALID_FIELDS",
            "device_type must be one of mobile, desktop, player, server, stream",
        ));
    }
    let validated_roles = validate_roles_for_device_type(&body.device_type, &body.requested_roles)
        .map_err(|msg| aircat_error(StatusCode::UNPROCESSABLE_ENTITY, "INVALID_ROLES", &msg))?;

    ensure_member_authorized(
        check_home_member_authorization(&state, &home_id, &body.client_michi_id).await,
    )?;

    let now_ms = chrono::Utc::now().timestamp_millis();
    let challenge_nonce = state
        .aircat_security
        .consume_enrollment_challenge(
            &body.challenge_id,
            &home_id,
            &body.client_michi_id,
            &body.client_public_key,
            now_ms,
        )
        .map_err(|r| {
            let (status, code, msg) = refusal_to_status(r);
            aircat_error(status, code, msg)
        })?;

    let server_michi_id = state.identity.michi_id().to_base64url();
    let challenge_id_str = body.challenge_id.to_string();
    let pop_ok = michi_identity::verify_home_enrollment_pop(
        &body.client_public_key,
        &body.client_signature,
        &home_id,
        &server_michi_id,
        &body.client_michi_id,
        &challenge_id_str,
        &challenge_nonce,
    )
    .map_err(|e| match e {
        michi_identity::HomeAuthError::IdentityMismatch => {
            crate::routes::v1::pair::emit_pairing_boundary_rejection(
                "home_request",
                "/api/v1/home/enrollment/request",
                StatusCode::FORBIDDEN.as_u16(),
                "IDENTITY_MISMATCH",
                Some(&body.client_michi_id),
            );
            aircat_error(
                StatusCode::FORBIDDEN,
                "IDENTITY_MISMATCH",
                "client_michi_id does not derive from client_public_key",
            )
        }
        _ => {
            crate::routes::v1::pair::emit_pairing_boundary_rejection(
                "home_request",
                "/api/v1/home/enrollment/request",
                StatusCode::FORBIDDEN.as_u16(),
                "BAD_SIGNATURE",
                Some(&body.client_michi_id),
            );
            aircat_error(
                StatusCode::FORBIDDEN,
                "BAD_SIGNATURE",
                "invalid enrollment proof-of-possession signature",
            )
        }
    })?;

    if !pop_ok {
        crate::routes::v1::pair::emit_pairing_boundary_rejection(
            "home_request",
            "/api/v1/home/enrollment/request",
            StatusCode::FORBIDDEN.as_u16(),
            "BAD_SIGNATURE",
            Some(&body.client_michi_id),
        );
        return Err(aircat_error(
            StatusCode::FORBIDDEN,
            "BAD_SIGNATURE",
            "invalid enrollment proof-of-possession signature",
        ));
    }

    let mut claim_bytes = [0u8; 32];
    use rand::RngCore;
    rand::rngs::OsRng.fill_bytes(&mut claim_bytes);
    let claim_token = format!("michi_claim_{}", URL_SAFE_NO_PAD.encode(claim_bytes));
    let claim_token_hash = crate::auth::hash_token(&claim_token);

    let request_id = Uuid::new_v4();
    let now = chrono::Utc::now();
    let expires_dt = now + chrono::Duration::seconds(600);
    let requested_roles_json =
        serde_json::to_string(&validated_roles).unwrap_or_else(|_| "[]".to_string());
    let persisted = michi_db::PersistedHomeEnrollment {
        request_id: request_id.to_string(),
        home_id: home_id.clone(),
        client_michi_id: body.client_michi_id.clone(),
        client_public_key: body.client_public_key,
        device_name: body.device_name.trim().to_string(),
        device_type: body.device_type,
        requested_roles_json,
        claim_token_hash,
        status: "pending".to_string(),
        membership_json: None,
        created_at: now.to_rfc3339(),
        expires_at: expires_dt.to_rfc3339(),
        expires_at_ms: expires_dt.timestamp_millis(),
        resolved_at: None,
    };

    michi_db::create_home_enrollment_request_db(
        &state.db,
        &persisted,
        now_ms,
        MAX_PENDING_HOME_ENROLLMENTS,
    )
    .await
    .map_err(|e| match e {
        michi_db::HomeEnrollmentDbError::MemberRevoked => {
            crate::routes::v1::pair::emit_pairing_boundary_rejection(
                "home_request",
                "/api/v1/home/enrollment/request",
                StatusCode::FORBIDDEN.as_u16(),
                "MEMBER_REVOKED",
                Some(&body.client_michi_id),
            );
            aircat_error(
                StatusCode::FORBIDDEN,
                "MEMBER_REVOKED",
                "device identity is revoked in this Home",
            )
        }
        michi_db::HomeEnrollmentDbError::QueueFull => {
            crate::routes::v1::pair::emit_pairing_boundary_rejection(
                "home_request",
                "/api/v1/home/enrollment/request",
                StatusCode::TOO_MANY_REQUESTS.as_u16(),
                "ENROLLMENT_QUEUE_FULL",
                Some(&body.client_michi_id),
            );
            aircat_error(
                StatusCode::TOO_MANY_REQUESTS,
                "ENROLLMENT_QUEUE_FULL",
                "pending Home enrollment queue is full",
            )
        }
        other => {
            tracing::error!("durable home enrollment insert failed: {other:?}");
            crate::routes::v1::pair::emit_pairing_boundary_rejection(
                "home_request",
                "/api/v1/home/enrollment/request",
                StatusCode::SERVICE_UNAVAILABLE.as_u16(),
                "ENROLLMENT_STORE_UNAVAILABLE",
                Some(&body.client_michi_id),
            );
            aircat_error(
                StatusCode::SERVICE_UNAVAILABLE,
                "ENROLLMENT_STORE_UNAVAILABLE",
                "unable to persist Home enrollment request",
            )
        }
    })?;

    // Notify connected WebUI admins via safe metadata-only event (zero secrets/claim tokens).
    let _ = state.tx.send(
        serde_json::json!({
            "type": "home_enrollments_updated",
            "event": "home_enrollment",
            "action": "requested",
            "request_id": request_id,
        })
        .to_string(),
    );
    tracing::info!(
        target: "michi_pairing_boundary",
        phase = "home_request",
        route = "/api/v1/home/enrollment/request",
        status = 202u16,
        request_ref = %crate::routes::v1::pair::pseudonymize_boundary_id(&request_id.to_string()),
        client_ref = %crate::routes::v1::pair::pseudonymize_boundary_id(&body.client_michi_id),
        "pairing boundary transition"
    );

    Ok((
        StatusCode::ACCEPTED,
        Json(michi_identity::HomeEnrollmentRequestResponse {
            request_id,
            status: michi_identity::HomeEnrollmentStatus::Pending,
            home_id,
            client_michi_id: body.client_michi_id,
            expires_at: expires_dt.to_rfc3339(),
            claim_token,
        }),
    ))
}

/// GET /api/v1/home/enrollment/pending (admin only, HTTPS required)
pub async fn home_enrollment_pending_handler(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> Result<Json<serde_json::Value>, (StatusCode, Json<serde_json::Value>)> {
    let _admin = resolve_webui_or_bearer_caller(&state, &headers, true).await?;
    let now_ms = chrono::Utc::now().timestamp_millis();
    let home_id = state.home_root_authority.home_id();
    let rows = michi_db::list_pending_home_enrollments_db(&state.db, &home_id, now_ms)
        .await
        .map_err(|e| {
            tracing::error!("list_pending_home_enrollments_db failed: {e}");
            aircat_error(
                StatusCode::SERVICE_UNAVAILABLE,
                "ENROLLMENT_STORE_UNAVAILABLE",
                "unable to list pending Home enrollment requests",
            )
        })?;
    let requests: Vec<michi_identity::HomeEnrollmentPendingEntry> = rows
        .into_iter()
        .filter_map(|r| {
            let request_id = Uuid::parse_str(&r.request_id).ok()?;
            let requested_roles: Vec<michi_identity::Role> =
                serde_json::from_str(&r.requested_roles_json).unwrap_or_default();
            Some(michi_identity::HomeEnrollmentPendingEntry {
                request_id,
                home_id: r.home_id,
                client_michi_id: r.client_michi_id,
                client_public_key: r.client_public_key,
                device_name: r.device_name,
                device_type: r.device_type,
                requested_roles,
                created_at: r.created_at,
                expires_at: r.expires_at,
            })
        })
        .collect();
    let total = requests.len();
    Ok(Json(serde_json::json!({
        "requests": requests,
        "total": total,
    })))
}

/// Synchronous RAII guard that guarantees immediate in-RAM Home session invalidation
/// AND durable SQLite-backed serial-floor reconciliation even if the enclosing Axum task
/// is cancelled right as SQLite commits an enrollment/re-enrollment transaction
/// (R1.7.3.2 Fase C / Stability Lock Fase D3).
struct MemberSessionInvalidationGuard {
    security: std::sync::Arc<crate::aircat_producer_security::AirCatProducerSecurityState>,
    db: sqlx::SqlitePool,
    home_id: String,
    armed_member: std::sync::Arc<std::sync::Mutex<Option<String>>>,
}

impl MemberSessionInvalidationGuard {
    fn new(
        security: std::sync::Arc<crate::aircat_producer_security::AirCatProducerSecurityState>,
        db: sqlx::SqlitePool,
        home_id: String,
        member_id: Option<String>,
    ) -> Self {
        Self {
            security,
            db,
            home_id,
            armed_member: std::sync::Arc::new(std::sync::Mutex::new(member_id)),
        }
    }

    fn arm_handle(&self) -> std::sync::Arc<std::sync::Mutex<Option<String>>> {
        self.armed_member.clone()
    }

    fn arm(&self, member_id: String) {
        if let Ok(mut guard) = self.armed_member.lock() {
            *guard = Some(member_id);
        }
    }

    fn disarm(&self) {
        if let Ok(mut guard) = self.armed_member.lock() {
            *guard = None;
        }
    }
}

impl Drop for MemberSessionInvalidationGuard {
    fn drop(&mut self) {
        let member_id = match self.armed_member.lock() {
            Ok(mut guard) => guard.take(),
            Err(_) => None,
        };
        if let Some(member_id) = member_id {
            // Synchronously purge live RAM sessions and bump auth generation (zero locks across .await).
            self.security.expire_home_sessions_for_member(&member_id);
            // Reconcile the monotonic RAM serial floor from durable SQLite without falsely
            // advancing the floor if SQLite rolled back the cancelled transaction.
            let security = self.security.clone();
            let db = self.db.clone();
            let home_id = self.home_id.clone();
            if let Ok(handle) = tokio::runtime::Handle::try_current() {
                handle.spawn(async move {
                    if let Ok(Some(rec)) =
                        michi_db::get_home_member_by_id(&db, &home_id, &member_id).await
                    {
                        if let Ok(serial) = u64::try_from(rec.serial) {
                            security.advance_member_serial_and_expire(&member_id, serial);
                        }
                    }
                });
            }
        }
    }
}

/// POST /api/v1/home/enrollment/:request_id/approve (admin only, HTTPS required)
pub async fn home_enrollment_approve_handler(
    State(state): State<AppState>,
    Path(request_id): Path<Uuid>,
    headers: HeaderMap,
    body: Option<Json<michi_identity::HomeEnrollmentApproveRequest>>,
) -> Result<
    Json<michi_identity::HomeEnrollmentApproveResponse>,
    (StatusCode, Json<serde_json::Value>),
> {
    let _admin = resolve_webui_or_bearer_caller(&state, &headers, true).await?;
    let now_ms = chrono::Utc::now().timestamp_millis();
    let home_id = state.home_root_authority.home_id();
    let issued_at = chrono::Utc::now().to_rfc3339();
    let override_roles = body.and_then(|Json(b)| b.roles);

    let invalidation_guard = MemberSessionInvalidationGuard::new(
        state.aircat_security.clone(),
        state.db.clone(),
        home_id.clone(),
        None,
    );
    if let Ok(Some(pending_rec)) =
        michi_db::get_home_enrollment_by_id_db(&state.db, &request_id.to_string()).await
    {
        invalidation_guard.arm(pending_rec.client_michi_id);
    }
    let guard_arm_handle = invalidation_guard.arm_handle();

    let (_updated, membership) = michi_db::approve_home_enrollment_atomic_db(
        &state.db,
        &home_id,
        &request_id.to_string(),
        now_ms,
        &issued_at,
        ENROLLMENT_CLAIM_TTL_MS,
        |row, serial| {
            // Ensure the cancellation guard is armed with the exact member identity
            // even if the pre-check query failed or raced before BEGIN IMMEDIATE.
            if let Ok(mut g) = guard_arm_handle.lock() {
                *g = Some(row.client_michi_id.clone());
            }
            let requested: Vec<michi_identity::Role> =
                serde_json::from_str(&row.requested_roles_json).unwrap_or_default();
            let raw_roles = override_roles
                .clone()
                .filter(|r| !r.is_empty())
                .unwrap_or(requested);
            let granted_roles = validate_roles_for_device_type(&row.device_type, &raw_roles)
                .map_err(michi_db::HomeEnrollmentDbError::InvalidRoles)?;
            let membership = state.home_root_authority.issue_membership(
                &home_id,
                &row.client_michi_id,
                &row.client_public_key,
                &row.device_type,
                granted_roles.clone(),
                &issued_at,
                serial,
            );
            let roles_json =
                serde_json::to_string(&granted_roles).unwrap_or_else(|_| "[]".to_string());
            let membership_json =
                serde_json::to_string(&membership).unwrap_or_else(|_| "{}".to_string());
            Ok((membership, roles_json, membership_json))
        },
    )
    .await
    .map_err(|e| {
        invalidation_guard.disarm();
        match e {
            michi_db::HomeEnrollmentDbError::NotFound => aircat_error(
                StatusCode::NOT_FOUND,
                "ENROLLMENT_NOT_FOUND",
                "pending enrollment request not found",
            ),
            michi_db::HomeEnrollmentDbError::AlreadyResolved => aircat_error(
                StatusCode::CONFLICT,
                "ALREADY_RESOLVED",
                "enrollment request was already approved or rejected",
            ),
            michi_db::HomeEnrollmentDbError::Expired => aircat_error(
                StatusCode::GONE,
                "ENROLLMENT_EXPIRED",
                "enrollment request has expired",
            ),
            michi_db::HomeEnrollmentDbError::MemberRevoked => aircat_error(
                StatusCode::FORBIDDEN,
                "MEMBER_REVOKED",
                "cannot approve enrollment for a revoked device identity",
            ),
            michi_db::HomeEnrollmentDbError::InvalidRoles(msg) => {
                aircat_error(StatusCode::UNPROCESSABLE_ENTITY, "INVALID_ROLES", &msg)
            }
            other => {
                tracing::error!("atomic home enrollment approval failed: {other:?}");
                aircat_error(
                    StatusCode::SERVICE_UNAVAILABLE,
                    "ENROLLMENT_STORE_UNAVAILABLE",
                    "database error approving Home enrollment",
                )
            }
        }
    })?;

    // Disarm fallback drop guard and perform full serial floor + generation advance + session purge.
    invalidation_guard.disarm();
    state
        .aircat_security
        .advance_member_serial_and_expire(&membership.device_michi_id, membership.serial);
    materialize_home_role_grant(
        &state,
        &membership.device_michi_id,
        &membership.roles,
        "admin:home_enrollment_approve",
    )
    .await;
    let _ = state.tx.send(
        serde_json::json!({
            "type": "home_enrollments_updated",
            "event": "home_enrollment",
            "action": "approved",
            "request_id": request_id,
        })
        .to_string(),
    );
    tracing::info!(
        target: "michi_pairing_boundary",
        phase = "home_approve",
        route = "/api/v1/home/enrollment/:id/approve",
        status = 200u16,
        request_ref = %crate::routes::v1::pair::pseudonymize_boundary_id(&request_id.to_string()),
        client_ref = %crate::routes::v1::pair::pseudonymize_boundary_id(&membership.device_michi_id),
        "pairing boundary transition"
    );

    Ok(Json(michi_identity::HomeEnrollmentApproveResponse {
        request_id,
        status: michi_identity::HomeEnrollmentStatus::Approved,
        membership,
    }))
}

/// POST /api/v1/home/enrollment/:request_id/reject (admin only, HTTPS required)
pub async fn home_enrollment_reject_handler(
    State(state): State<AppState>,
    Path(request_id): Path<Uuid>,
    headers: HeaderMap,
) -> Result<Json<serde_json::Value>, (StatusCode, Json<serde_json::Value>)> {
    let _admin = resolve_webui_or_bearer_caller(&state, &headers, true).await?;
    let now_ms = chrono::Utc::now().timestamp_millis();
    let home_id = state.home_root_authority.home_id();
    let resolved_at = chrono::Utc::now().to_rfc3339();
    michi_db::reject_home_enrollment_db(
        &state.db,
        &home_id,
        &request_id.to_string(),
        now_ms,
        &resolved_at,
    )
    .await
    .map_err(|e| match e {
        michi_db::HomeEnrollmentDbError::NotFound => aircat_error(
            StatusCode::NOT_FOUND,
            "ENROLLMENT_NOT_FOUND",
            "pending enrollment request not found or already resolved",
        ),
        other => {
            tracing::error!("reject_home_enrollment_db failed: {other:?}");
            aircat_error(
                StatusCode::SERVICE_UNAVAILABLE,
                "ENROLLMENT_STORE_UNAVAILABLE",
                "database error rejecting Home enrollment",
            )
        }
    })?;
    let _ = state.tx.send(
        serde_json::json!({
            "type": "home_enrollments_updated",
            "event": "home_enrollment",
            "action": "rejected",
            "request_id": request_id,
        })
        .to_string(),
    );
    tracing::info!(
        target: "michi_pairing_boundary",
        phase = "home_reject",
        route = "/api/v1/home/enrollment/:id/reject",
        status = 200u16,
        request_ref = %crate::routes::v1::pair::pseudonymize_boundary_id(&request_id.to_string()),
        "pairing boundary transition"
    );
    Ok(Json(serde_json::json!({
        "request_id": request_id,
        "status": "rejected",
    })))
}

/// GET /api/v1/home/enrollment/:request_id/status (HTTPS required)
///
/// Requires `X-Michi-Enrollment-Claim` returned when submitting the enrollment request.
/// Backed by durable SQLite storage so approvals survive server restarts.
pub async fn home_enrollment_status_handler(
    State(state): State<AppState>,
    Path(request_id): Path<Uuid>,
    headers: HeaderMap,
) -> Result<Json<michi_identity::HomeEnrollmentStatusResponse>, (StatusCode, Json<serde_json::Value>)>
{
    let claim_token = headers
        .get("X-Michi-Enrollment-Claim")
        .and_then(|v| v.to_str().ok())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| {
            aircat_error(
                StatusCode::UNAUTHORIZED,
                "UNAUTHORIZED",
                "missing X-Michi-Enrollment-Claim header",
            )
        })?;
    let claim_hash = crate::auth::hash_token(claim_token);
    let now_ms = chrono::Utc::now().timestamp_millis();

    let rec = michi_db::get_home_enrollment_by_id_db(&state.db, &request_id.to_string())
        .await
        .map_err(|e| {
            tracing::error!("get_home_enrollment_by_id_db failed: {e}");
            aircat_error(
                StatusCode::SERVICE_UNAVAILABLE,
                "ENROLLMENT_STORE_UNAVAILABLE",
                "unable to query Home enrollment status",
            )
        })?
        .ok_or_else(|| {
            aircat_error(
                StatusCode::NOT_FOUND,
                "ENROLLMENT_NOT_FOUND",
                "enrollment request not found or expired",
            )
        })?;

    if !subtle_eq_str(&rec.claim_token_hash, &claim_hash) {
        return Err(aircat_error(
            StatusCode::FORBIDDEN,
            "FORBIDDEN",
            "invalid enrollment claim token",
        ));
    }

    ensure_member_authorized(
        check_home_member_authorization(&state, &rec.home_id, &rec.client_michi_id).await,
    )?;

    let status =
        if rec.expires_at_ms <= now_ms && (rec.status == "pending" || rec.status == "approved") {
            return Err(aircat_error(
                StatusCode::NOT_FOUND,
                "ENROLLMENT_NOT_FOUND",
                "enrollment request expired",
            ));
        } else {
            parse_enrollment_status(&rec.status)
        };

    let (home_root_public_key, membership) =
        if status == michi_identity::HomeEnrollmentStatus::Approved {
            let parsed_membership = rec
                .membership_json
                .as_deref()
                .and_then(|j| serde_json::from_str::<michi_identity::DeviceMembershipDto>(j).ok());
            (
                Some(state.home_root_authority.public_key_base64url()),
                parsed_membership,
            )
        } else {
            (None, None)
        };

    Ok(Json(michi_identity::HomeEnrollmentStatusResponse {
        request_id,
        status,
        home_id: rec.home_id,
        home_root_public_key,
        membership,
    }))
}

/// POST /api/v1/home/members/enroll (admin only, HTTPS required, requires client Ed25519 PoP)
pub async fn home_members_direct_enroll_handler(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(body): Json<michi_identity::HomeEnrollmentRequest>,
) -> Result<Json<michi_identity::HomeEnrollmentStatusResponse>, (StatusCode, Json<serde_json::Value>)>
{
    let _admin = resolve_webui_or_bearer_caller(&state, &headers, true).await?;
    let home_id = state.home_root_authority.home_id();
    if body.home_id != home_id {
        return Err(aircat_error(
            StatusCode::FORBIDDEN,
            "HOME_ID_MISMATCH",
            "home_id does not match this server's Home authority",
        ));
    }
    if body.device_name.trim().is_empty()
        || body.device_name.len() > 128
        || body.requested_roles.is_empty()
    {
        return Err(aircat_error(
            StatusCode::UNPROCESSABLE_ENTITY,
            "INVALID_FIELDS",
            "device_name and at least one role are required",
        ));
    }
    if !matches!(
        body.device_type.as_str(),
        "mobile" | "desktop" | "player" | "server" | "stream"
    ) {
        return Err(aircat_error(
            StatusCode::UNPROCESSABLE_ENTITY,
            "INVALID_FIELDS",
            "device_type must be one of mobile, desktop, player, server, stream",
        ));
    }
    let validated_roles = validate_roles_for_device_type(&body.device_type, &body.requested_roles)
        .map_err(|msg| aircat_error(StatusCode::UNPROCESSABLE_ENTITY, "INVALID_ROLES", &msg))?;

    ensure_member_authorized(
        check_home_member_authorization(&state, &home_id, &body.client_michi_id).await,
    )?;

    let now_ms = chrono::Utc::now().timestamp_millis();
    let challenge_nonce = state
        .aircat_security
        .consume_enrollment_challenge(
            &body.challenge_id,
            &home_id,
            &body.client_michi_id,
            &body.client_public_key,
            now_ms,
        )
        .map_err(|r| {
            let (status, code, msg) = refusal_to_status(r);
            aircat_error(status, code, msg)
        })?;

    let server_michi_id = state.identity.michi_id().to_base64url();
    let challenge_id_str = body.challenge_id.to_string();
    let pop_ok = michi_identity::verify_home_enrollment_pop(
        &body.client_public_key,
        &body.client_signature,
        &home_id,
        &server_michi_id,
        &body.client_michi_id,
        &challenge_id_str,
        &challenge_nonce,
    )
    .unwrap_or(false);
    if !pop_ok {
        return Err(aircat_error(
            StatusCode::FORBIDDEN,
            "BAD_SIGNATURE",
            "invalid enrollment proof-of-possession signature",
        ));
    }

    let issued_at = chrono::Utc::now().to_rfc3339();
    let roles_json = serde_json::to_string(&validated_roles).unwrap_or_else(|_| "[]".to_string());
    let invalidation_guard = MemberSessionInvalidationGuard::new(
        state.aircat_security.clone(),
        state.db.clone(),
        home_id.clone(),
        Some(body.client_michi_id.clone()),
    );
    let membership = michi_db::direct_enroll_home_member_atomic_db(
        &state.db,
        &home_id,
        &body.client_michi_id,
        &body.client_public_key,
        body.device_name.trim(),
        &body.device_type,
        &roles_json,
        &issued_at,
        |serial| {
            let m = state.home_root_authority.issue_membership(
                &home_id,
                &body.client_michi_id,
                &body.client_public_key,
                &body.device_type,
                validated_roles.clone(),
                &issued_at,
                serial,
            );
            let m_json = serde_json::to_string(&m).unwrap_or_else(|_| "{}".to_string());
            Ok((m, m_json))
        },
    )
    .await
    .map_err(|e| {
        invalidation_guard.disarm();
        match e {
            michi_db::HomeEnrollmentDbError::MemberRevoked => aircat_error(
                StatusCode::FORBIDDEN,
                "MEMBER_REVOKED",
                "cannot enroll a revoked device identity",
            ),
            other => {
                tracing::error!("direct_enroll_home_member_atomic_db failed: {other:?}");
                aircat_error(
                    StatusCode::SERVICE_UNAVAILABLE,
                    "ENROLLMENT_STORE_UNAVAILABLE",
                    "database error persisting enrolled Home member",
                )
            }
        }
    })?;

    invalidation_guard.disarm();
    state
        .aircat_security
        .advance_member_serial_and_expire(&membership.device_michi_id, membership.serial);
    materialize_home_role_grant(
        &state,
        &membership.device_michi_id,
        &membership.roles,
        "admin:home_direct_enroll",
    )
    .await;
    let _ = state.tx.send(
        serde_json::json!({
            "type": "home_enrollments_updated",
            "event": "home_enrollment",
            "action": "direct_enrolled",
            "device_michi_id": membership.device_michi_id,
        })
        .to_string(),
    );

    Ok(Json(michi_identity::HomeEnrollmentStatusResponse {
        request_id: Uuid::new_v4(),
        status: michi_identity::HomeEnrollmentStatus::Approved,
        home_id,
        home_root_public_key: Some(state.home_root_authority.public_key_base64url()),
        membership: Some(membership),
    }))
}

/// Materializes an explicit durable grant for admin-approved Home enrollment roles (R3-B01).
/// Never escalates beyond the exact roles approved by the administrator.
async fn materialize_home_role_grant(
    state: &AppState,
    member_michi_id: &str,
    roles: &[michi_identity::Role],
    actor: &str,
) {
    use crate::access::AccessScope;
    let mut scopes = std::collections::BTreeSet::new();
    scopes.insert(AccessScope::HubRead);
    scopes.insert(AccessScope::CatalogRead);
    scopes.insert(AccessScope::PlaylistRead);
    scopes.insert(AccessScope::PlaybackRead);

    for role in roles {
        match role {
            michi_identity::Role::RemoteController => {
                scopes.insert(AccessScope::PlaybackControl);
                scopes.insert(AccessScope::QueueWrite);
            }
            michi_identity::Role::MobilePlayer => {
                scopes.insert(AccessScope::AircatPull);
            }
            michi_identity::Role::SyncClient => {
                scopes.insert(AccessScope::SyncRead);
                scopes.insert(AccessScope::SyncWrite);
            }
            _ => {}
        }
    }

    let principal_id = format!("home:{member_michi_id}");
    if let Ok(Some(_)) = michi_db::get_device_access_grant(&state.db, &principal_id).await {
        return;
    }
    let scopes_vec: Vec<&'static str> = scopes.iter().map(AccessScope::as_str).collect();
    let scopes_json = serde_json::to_string(&scopes_vec).unwrap_or_else(|_| "[]".to_string());
    let input = michi_db::UpsertDeviceAccessGrantInput {
        principal_id,
        server_identity: state.identity.michi_id().to_string(),
        auth_kind: crate::access::PrincipalAuthKind::HomeMember
            .as_str()
            .to_string(),
        scopes_json,
        resources_json: "{}".to_string(),
        preset_profile: None,
        issued_by: actor.to_string(),
        expires_at: None,
        audit_details_json: serde_json::json!({ "source": actor }).to_string(),
    };
    let _ = michi_db::upsert_device_access_grant(&state.db, &input).await;
}

/// GET /api/v1/aircat/status
///
/// Returns AirCat TLS/SPKI readiness, X.509 trust mode, pending enrollment count,
/// and runtime transfer/revocation observability metrics.
pub async fn aircat_status_handler(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> Result<(HeaderMap, Json<serde_json::Value>), (StatusCode, Json<serde_json::Value>)> {
    let _authenticated_member = resolve_webui_or_bearer_caller(&state, &headers, false).await?;
    let now_ms = chrono::Utc::now().timestamp_millis();
    let tls_info = state.aircat_tls.read().await.clone();
    let tls_listener_ready = state.is_aircat_tls_ready().await;
    let stats = state.aircat_security.stats_snapshot(now_ms);
    let home_id = state.home_root_authority.home_id();
    let pending_enrollments =
        michi_db::list_pending_home_enrollments_db(&state.db, &home_id, now_ms)
            .await
            .map(|v| v.len())
            .unwrap_or(0);
    let certificate_profile = tls_info
        .as_ref()
        .map(|t| t.certificate_profile)
        .unwrap_or(TlsCertificateProfile::Unknown);
    let chain_cryptographically_verified = tls_info
        .as_ref()
        .map(|t| t.chain_cryptographically_verified)
        .unwrap_or(false);
    let android_trust_verification_status = tls_info
        .as_ref()
        .map(|t| t.android_trust_verification_status)
        .unwrap_or(AndroidTrustVerificationStatus::NotVerified);
    // R1.2-P0-B: Never infer Android default X509TrustManager acceptance from
    // structural chain presence. Server-side inspection cannot verify Android's
    // live platform trust store, so this legacy boolean MUST remain false when
    // status is `not_verified` or `verification_failed` (zero false positives).
    let android_default_trust_compatible = false;
    Ok((
        aircat_json_headers(),
        Json(serde_json::json!({
            "protocol": AIRCAT_PROTOCOL_VALUE,
            "tls_configured": tls_info.is_some(),
            "tls_listener_ready": tls_listener_ready,
            "tls_port": tls_info.as_ref().map(|t| t.tls_port),
            "pinned_base_url": tls_info.as_ref().map(|t| t.pinned_base_url.clone()),
            "tls_spki_sha256": tls_info.as_ref().map(|t| t.tls_spki_sha256.clone()),
            "tls_trust_mode": tls_info.as_ref().map(|t| t.tls_trust_mode),
            "certificate_profile": certificate_profile,
            "chain_cryptographically_verified": chain_cryptographically_verified,
            "android_trust_verification_status": android_trust_verification_status,
            "android_default_trust_compatible": android_default_trust_compatible,
            "cert_chain_len": tls_info.as_ref().map(|t| t.cert_chain_len).unwrap_or(0),
            "cert_not_before": tls_info.as_ref().and_then(|t| t.cert_not_before.clone()),
            "cert_not_after": tls_info.as_ref().and_then(|t| t.cert_not_after.clone()),
            "pending_enrollments": pending_enrollments,
            "stats": stats,
        })),
    ))
}
