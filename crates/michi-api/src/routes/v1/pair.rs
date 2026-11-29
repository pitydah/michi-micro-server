use axum::{
    extract::{Path, State},
    http::{header, HeaderMap, HeaderValue, StatusCode},
    response::IntoResponse,
    Json,
};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use uuid::Uuid;

use crate::AppState;
use michi_identity::{
    IdentityError, PairConfirmRequest, PairConfirmResponse, PairStartRequest, PairStartResponse,
};
use michi_link::{
    generate_device_token, hash_token,
    models::{TokenRefreshRequest, TokenRefreshResponse},
    DeviceEntry, TokenType,
};

/// Maximum number of pairing display entries retained in RAM (active + recent tombstones).
pub const MAX_PAIRING_DISPLAY_ENTRIES: usize = 64;
/// Retention window (seconds) for resolved (confirmed/cancelled/expired/exhausted) display entries.
pub const RESOLVED_PAIRING_TOMBSTONE_SECS: i64 = 120;
/// Maximum number of admin-cancelled session tombstones retained until expiry.
pub const MAX_CANCELLED_PAIRING_SESSIONS: usize = 256;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PairingSessionDisplayStatus {
    Pending,
    Confirmed,
    Cancelled,
    Expired,
    Exhausted,
}

#[derive(Debug, Clone)]
pub struct PendingPairingSessionRecord {
    pub session_id: Uuid,
    pub device_name: String,
    pub device_type: String,
    pub roles: Vec<String>,
    pub client_michi_id: String,
    pub source_ip: String,
    pub pin: String,
    pub created_at: chrono::DateTime<chrono::Utc>,
    pub expires_at: chrono::DateTime<chrono::Utc>,
    pub attempts_remaining: u8,
    pub status: PairingSessionDisplayStatus,
    pub resolved_at: Option<chrono::DateTime<chrono::Utc>>,
}

#[derive(Debug, Default)]
pub struct PairingSessionDisplayStore {
    records: HashMap<Uuid, PendingPairingSessionRecord>,
    /// Cancelled session IDs mapped to their original expiry timestamp so
    /// `link_pair_confirm` rejects them fail-closed until expiry.
    cancelled_until: HashMap<Uuid, chrono::DateTime<chrono::Utc>>,
}

impl PairingSessionDisplayStore {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn cleanup_expired(&mut self, now: chrono::DateTime<chrono::Utc>) -> Vec<Uuid> {
        let mut newly_expired = Vec::new();
        for rec in self.records.values_mut() {
            if rec.status == PairingSessionDisplayStatus::Pending && rec.expires_at <= now {
                rec.status = PairingSessionDisplayStatus::Expired;
                rec.pin.clear();
                rec.resolved_at = Some(now);
                newly_expired.push(rec.session_id);
            }
        }
        let tombstone_cutoff = now - chrono::Duration::seconds(RESOLVED_PAIRING_TOMBSTONE_SECS);
        self.records.retain(|_, rec| {
            if rec.status == PairingSessionDisplayStatus::Pending {
                rec.expires_at > now
            } else {
                rec.resolved_at
                    .map(|t| t > tombstone_cutoff)
                    .unwrap_or(false)
            }
        });
        self.cancelled_until.retain(|_, exp| *exp > now);
        newly_expired
    }

    pub fn insert_pending(&mut self, record: PendingPairingSessionRecord) {
        let now = chrono::Utc::now();
        self.cleanup_expired(now);
        // Enforce strict memory bound: evict oldest resolved entries first, then oldest pending if full.
        while self.records.len() >= MAX_PAIRING_DISPLAY_ENTRIES {
            let evict_id = self
                .records
                .values()
                .filter(|r| r.status != PairingSessionDisplayStatus::Pending)
                .min_by_key(|r| r.created_at)
                .or_else(|| self.records.values().min_by_key(|r| r.created_at))
                .map(|r| r.session_id);
            match evict_id {
                Some(id) => {
                    self.records.remove(&id);
                }
                None => break,
            }
        }
        self.records.insert(record.session_id, record);
    }

    pub fn is_cancelled(&mut self, session_id: &Uuid) -> bool {
        let now = chrono::Utc::now();
        self.cancelled_until.retain(|_, exp| *exp > now);
        self.cancelled_until.contains_key(session_id)
    }

    pub fn record_failed_attempt(&mut self, session_id: &Uuid, exhausted: bool) -> Option<String> {
        let now = chrono::Utc::now();
        if let Some(rec) = self.records.get_mut(session_id) {
            rec.attempts_remaining = rec.attempts_remaining.saturating_sub(1);
            if exhausted || rec.attempts_remaining == 0 {
                let old_pin = std::mem::take(&mut rec.pin);
                rec.status = PairingSessionDisplayStatus::Exhausted;
                rec.resolved_at = Some(now);
                return Some(old_pin);
            }
        }
        None
    }

    pub fn mark_expired(&mut self, session_id: &Uuid) -> Option<String> {
        let now = chrono::Utc::now();
        if let Some(rec) = self.records.get_mut(session_id) {
            let old_pin = std::mem::take(&mut rec.pin);
            rec.status = PairingSessionDisplayStatus::Expired;
            rec.resolved_at = Some(now);
            return Some(old_pin);
        }
        None
    }

    pub fn mark_confirmed(&mut self, session_id: &Uuid) -> Option<String> {
        let now = chrono::Utc::now();
        if let Some(rec) = self.records.get_mut(session_id) {
            let old_pin = std::mem::take(&mut rec.pin);
            rec.status = PairingSessionDisplayStatus::Confirmed;
            rec.resolved_at = Some(now);
            return Some(old_pin);
        }
        None
    }

    pub fn cancel_session(
        &mut self,
        session_id: &Uuid,
    ) -> Result<(Option<String>, PairingSessionDisplayStatus), PairingSessionDisplayStatus> {
        let now = chrono::Utc::now();
        self.cleanup_expired(now);
        let Some(rec) = self.records.get_mut(session_id) else {
            return Err(PairingSessionDisplayStatus::Expired);
        };
        if rec.status != PairingSessionDisplayStatus::Pending {
            return Err(rec.status);
        }
        let old_pin = std::mem::take(&mut rec.pin);
        let exp = rec.expires_at;
        rec.status = PairingSessionDisplayStatus::Cancelled;
        rec.resolved_at = Some(now);
        if self.cancelled_until.len() >= MAX_CANCELLED_PAIRING_SESSIONS {
            if let Some(oldest) = self
                .cancelled_until
                .iter()
                .min_by_key(|(_, e)| *e)
                .map(|(k, _)| *k)
            {
                self.cancelled_until.remove(&oldest);
            }
        }
        self.cancelled_until.insert(*session_id, exp);
        Ok((Some(old_pin), PairingSessionDisplayStatus::Cancelled))
    }

    pub fn list_snapshot(
        &mut self,
        now: chrono::DateTime<chrono::Utc>,
    ) -> Vec<PendingPairingSessionRecord> {
        self.cleanup_expired(now);
        let mut items: Vec<PendingPairingSessionRecord> = self.records.values().cloned().collect();
        items.sort_by(|a, b| {
            let a_pending = a.status == PairingSessionDisplayStatus::Pending;
            let b_pending = b.status == PairingSessionDisplayStatus::Pending;
            b_pending
                .cmp(&a_pending)
                .then_with(|| b.created_at.cmp(&a.created_at))
        });
        items
    }

    pub fn active_pending_count(&self) -> usize {
        self.records
            .values()
            .filter(|r| r.status == PairingSessionDisplayStatus::Pending)
            .count()
    }

    pub fn contains_pending_pin(&self, pin: &str) -> bool {
        self.records
            .values()
            .any(|r| r.status == PairingSessionDisplayStatus::Pending && r.pin == pin)
    }

    pub fn record_count(&self) -> usize {
        self.records.len()
    }
}

fn no_store_admin_headers() -> HeaderMap {
    let mut headers = HeaderMap::new();
    headers.insert(
        header::CACHE_CONTROL,
        HeaderValue::from_static("no-store, no-cache, must-revalidate"),
    );
    headers.insert(header::PRAGMA, HeaderValue::from_static("no-cache"));
    headers.insert(
        header::HeaderName::from_static("cross-origin-resource-policy"),
        HeaderValue::from_static("same-origin"),
    );
    headers
}

/// Synchronize expired sessions across `PairingRegistry`, `pairing_session_store`,
/// and legacy test observer maps so obsolete PINs are never retained in RAM.
pub async fn cleanup_expired_pairing_state(state: &AppState) {
    let _ = state.pairing_registry.cleanup_expired();
    let now = chrono::Utc::now();
    let (expired_ids, current_display_still_pending) = {
        let mut store = state.pairing_session_store.write().await;
        let expired = store.cleanup_expired(now);
        let current_pin = state.pairing_display.read().await.clone();
        let still_valid = current_pin
            .as_deref()
            .map(|p| store.contains_pending_pin(p))
            .unwrap_or(false);
        (expired, still_valid)
    };
    if !expired_ids.is_empty() {
        let mut legacy = state.pairing_sessions_display.write().await;
        for id in expired_ids {
            legacy.remove(&id.to_string());
        }
    }
    if !current_display_still_pending {
        *state.pairing_display.write().await = None;
    }
}

fn v1_error_code(
    status: StatusCode,
    code: michi_link::MichiLinkErrorCode,
    message: &str,
) -> (StatusCode, Json<serde_json::Value>) {
    (
        status,
        Json(serde_json::json!({
            "error": { "code": code.as_str(), "message": message, "details": {} }
        })),
    )
}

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

fn v1_internal_error(msg: &str) -> (StatusCode, Json<serde_json::Value>) {
    v1_error_code(
        StatusCode::INTERNAL_SERVER_ERROR,
        michi_link::MichiLinkErrorCode::InternalError,
        msg,
    )
}

/// Map canonical `IdentityError` to the v1 error envelope.
fn pairing_error(e: &IdentityError) -> (StatusCode, Json<serde_json::Value>) {
    match e {
        IdentityError::RateLimited => v1_error_code(
            StatusCode::TOO_MANY_REQUESTS,
            michi_link::MichiLinkErrorCode::RateLimited,
            "Too many pairing requests. Please wait.",
        ),
        IdentityError::PairingNotFound => v1_error_code(
            StatusCode::NOT_FOUND,
            michi_link::MichiLinkErrorCode::PairingNotFound,
            "pairing session not found or expired",
        ),
        IdentityError::PairingExpired => v1_error_code(
            StatusCode::GONE,
            michi_link::MichiLinkErrorCode::PairingExpired,
            "pairing session expired",
        ),
        IdentityError::PairingAlreadyConsumed => v1_error_code(
            StatusCode::CONFLICT,
            michi_link::MichiLinkErrorCode::PairingAlreadyConsumed,
            "pairing already confirmed",
        ),
        IdentityError::PairingPinMismatch => v1_error_code(
            StatusCode::UNAUTHORIZED,
            michi_link::MichiLinkErrorCode::PairingPinMismatch,
            "invalid pairing PIN",
        ),
        IdentityError::PairingAttemptsExceeded => v1_error_code(
            StatusCode::TOO_MANY_REQUESTS,
            michi_link::MichiLinkErrorCode::PairingAttemptsExceeded,
            "maximum pairing PIN attempts exceeded",
        ),
        IdentityError::PairingKeyMismatch => v1_error_code(
            StatusCode::FORBIDDEN,
            michi_link::MichiLinkErrorCode::PairingKeyMismatch,
            "cryptographic identity key mismatch",
        ),
        _ => v1_error_code(
            StatusCode::BAD_REQUEST,
            michi_link::MichiLinkErrorCode::InvalidRequest,
            &e.to_string(),
        ),
    }
}

pub async fn link_pair_start(
    connect_info: Option<axum::extract::ConnectInfo<std::net::SocketAddr>>,
    headers: axum::http::HeaderMap,
    State(state): State<AppState>,
    Json(body): Json<PairStartRequest>,
) -> Result<Json<PairStartResponse>, (StatusCode, Json<serde_json::Value>)> {
    // Rate limit por IP: 10 intentos/minuto en pair/start (gate local, más
    // tolerante que confirm para permitir reintentos legítimos).
    let client_ip = crate::extract_client_ip(connect_info, &headers, &state.config);

    {
        let now = std::time::Instant::now();
        let mut entry = state
            .security_state
            .pairing_attempts
            .entry(client_ip.clone())
            .or_insert((0u32, now));
        let (count, last_reset) = entry.value();
        let elapsed = now.duration_since(*last_reset);

        if elapsed.as_secs() > 60 {
            *entry = (1, now);
        } else if *count >= 10 {
            tracing::warn!("Pairing start rate limit exceeded for IP: {}", client_ip);
            return Err(v1_error_code(
                StatusCode::TOO_MANY_REQUESTS,
                michi_link::MichiLinkErrorCode::RateLimited,
                "Too many pairing attempts. Please wait 60 seconds.",
            ));
        } else {
            *entry = (count + 1, *last_reset);
        }
    }

    if let Some(device_id) = headers
        .get("X-Michi-Device-Id")
        .and_then(|v| v.to_str().ok())
    {
        tracing::info!("pair/start from device: {}", device_id);
    }

    cleanup_expired_pairing_state(&state).await;

    // Contrato canónico v1-lite: valida el challenge Ed25519 sobre el nonce,
    // la coherencia michi_id/public_key, el rate limit por source_key y crea
    // una sesión RAM-only (PairingRegistry del crate vendored).
    let (response, pin) = state
        .pairing_registry
        .start_server(&state.identity, &body, &client_ip)
        .map_err(|e| pairing_error(&e))?;

    let now = chrono::Utc::now();
    let expires_at = chrono::DateTime::parse_from_rfc3339(&response.expires_at)
        .map(|dt| dt.with_timezone(&chrono::Utc))
        .unwrap_or_else(|_| now + chrono::Duration::minutes(5));

    let bounded_name: String = body.device_name.trim().chars().take(128).collect();
    let bounded_type: String = body.device_type.trim().chars().take(64).collect();
    let roles: Vec<String> = body
        .roles
        .iter()
        .map(|r| {
            serde_json::to_value(r)
                .ok()
                .and_then(|v| v.as_str().map(ToString::to_string))
                .unwrap_or_else(|| format!("{r:?}"))
        })
        .collect();

    // El PIN se registra en memoria acotada únicamente para el canal administrativo HTTPS
    // y el observer interno. NUNCA viaja en la respuesta de /pair/start ni en logs ordinarios.
    state
        .pairing_session_store
        .write()
        .await
        .insert_pending(PendingPairingSessionRecord {
            session_id: response.session_id,
            device_name: if bounded_name.is_empty() {
                "Unnamed Device".to_string()
            } else {
                bounded_name
            },
            device_type: if bounded_type.is_empty() {
                "unknown".to_string()
            } else {
                bounded_type
            },
            roles,
            client_michi_id: body.michi_id.clone(),
            source_ip: client_ip,
            pin: pin.clone(),
            created_at: now,
            expires_at,
            attempts_remaining: response.attempts_remaining,
            status: PairingSessionDisplayStatus::Pending,
            resolved_at: None,
        });

    *state.pairing_display.write().await = Some(pin.clone());
    {
        let mut legacy = state.pairing_sessions_display.write().await;
        if legacy.len() >= MAX_PAIRING_DISPLAY_ENTRIES {
            // Keep legacy observer map bounded and aligned with active pending sessions.
            let active_ids: std::collections::HashSet<String> = state
                .pairing_session_store
                .read()
                .await
                .records
                .iter()
                .filter(|(_, r)| r.status == PairingSessionDisplayStatus::Pending)
                .map(|(id, _)| id.to_string())
                .collect();
            legacy.retain(|k, _| active_ids.contains(k));
        }
        legacy.insert(response.session_id.to_string(), pin);
    }
    tracing::debug!(
        device = %body.device_name,
        session = %response.session_id,
        "pairing session opened (PIN held for authorized HTTPS admin display only)"
    );
    Ok(Json(response))
}

pub async fn link_pair_confirm(
    connect_info: Option<axum::extract::ConnectInfo<std::net::SocketAddr>>,
    headers: axum::http::HeaderMap,
    State(state): State<AppState>,
    Json(body): Json<PairConfirmRequest>,
) -> Result<Json<PairConfirmResponse>, (StatusCode, Json<serde_json::Value>)> {
    // Rate limit por IP: 5 intentos/minuto (gate local, se mantiene).
    let client_ip = crate::extract_client_ip(connect_info, &headers, &state.config);

    {
        let now = std::time::Instant::now();
        let mut entry = state
            .security_state
            .pairing_attempts
            .entry(client_ip.clone())
            .or_insert((0u32, now));
        let (count, last_reset) = entry.value();
        let elapsed = now.duration_since(*last_reset);

        if elapsed.as_secs() > 60 {
            *entry = (1, now);
        } else if *count >= 5 {
            tracing::warn!("Pairing rate limit exceeded for IP: {}", client_ip);
            return Err(v1_error_code(
                StatusCode::TOO_MANY_REQUESTS,
                michi_link::MichiLinkErrorCode::RateLimited,
                "Too many pairing attempts. Please wait 60 seconds.",
            ));
        } else {
            *entry = (count + 1, *last_reset);
        }
    }
    if let Some(device_id) = headers
        .get("X-Michi-Device-Id")
        .and_then(|v| v.to_str().ok())
    {
        tracing::info!("pair/confirm from device: {}", device_id);
    }

    cleanup_expired_pairing_state(&state).await;

    // Enforce explicit admin cancellation fail-closed BEFORE checking PIN or consuming session.
    if state
        .pairing_session_store
        .write()
        .await
        .is_cancelled(&body.session_id)
    {
        return Err(v1_error_code(
            StatusCode::NOT_FOUND,
            michi_link::MichiLinkErrorCode::PairingNotFound,
            "pairing session was cancelled by administrator",
        ));
    }

    // Validación canónica: sesión existente, no expirada, PIN con comparación
    // en tiempo constante, misma identidad cliente que en start.
    let session = match state.pairing_registry.confirm(&body, &client_ip) {
        Ok(session) => session,
        Err(e) => {
            match &e {
                IdentityError::PairingPinMismatch => {
                    state
                        .pairing_session_store
                        .write()
                        .await
                        .record_failed_attempt(&body.session_id, false);
                }
                IdentityError::PairingAttemptsExceeded => {
                    let wiped_pin = state
                        .pairing_session_store
                        .write()
                        .await
                        .record_failed_attempt(&body.session_id, true);
                    state
                        .pairing_sessions_display
                        .write()
                        .await
                        .remove(&body.session_id.to_string());
                    if let Some(old_pin) = wiped_pin {
                        let mut disp = state.pairing_display.write().await;
                        if disp.as_deref() == Some(old_pin.as_str()) {
                            *disp = None;
                        }
                    }
                }
                IdentityError::PairingExpired => {
                    let wiped_pin = state
                        .pairing_session_store
                        .write()
                        .await
                        .mark_expired(&body.session_id);
                    state
                        .pairing_sessions_display
                        .write()
                        .await
                        .remove(&body.session_id.to_string());
                    if let Some(old_pin) = wiped_pin {
                        let mut disp = state.pairing_display.write().await;
                        if disp.as_deref() == Some(old_pin.as_str()) {
                            *disp = None;
                        }
                    }
                }
                _ => {}
            }
            return Err(pairing_error(&e));
        }
    };

    let device_token = generate_device_token();
    let refresh_token = generate_device_token();
    let device_id = Uuid::new_v4();
    let token_hash = hash_token(&device_token);

    // El contrato canónico no transporta device_name en confirm; se identifica
    // al cliente por su michi_id (derivado de su public_key).
    let client_identity = session
        .client_michi_id
        .clone()
        .unwrap_or_else(|| body.michi_id.clone());
    let device_entry = DeviceEntry::new(
        device_id,
        client_identity.clone(),
        "paired".into(),
        None,
        token_hash,
    );

    let core_device = michi_core::LinkDevice {
        device_id,
        alias: client_identity,
        device_type: "paired".into(),
        device_model: None,
        token_hash: hash_token(&device_token),
        permissions_json: serde_json::to_string(&device_entry.permissions).unwrap_or_default(),
        created_at: chrono::Utc::now(),
        last_seen: Some(chrono::Utc::now().to_rfc3339()),
        revoked: false,
    };

    michi_db::create_link_device(&state.db, &core_device)
        .await
        .map_err(|e| v1_internal_error(&e.to_string()))?;

    state
        .token_store
        .store(&device_token, TokenType::Device, device_id)
        .await;
    state
        .token_store
        .store(&refresh_token, TokenType::Refresh, device_id)
        .await;

    // Wipe PIN & clear display observers on successful single-use confirmation
    let confirmed_pin = state
        .pairing_session_store
        .write()
        .await
        .mark_confirmed(&body.session_id);
    state
        .pairing_sessions_display
        .write()
        .await
        .remove(&body.session_id.to_string());
    if let Some(old_pin) = confirmed_pin {
        let mut disp = state.pairing_display.write().await;
        if disp.as_deref() == Some(old_pin.as_str()) {
            *disp = None;
        }
    }

    Ok(Json(PairConfirmResponse {
        token: device_token,
        refresh_token: Some(refresh_token),
        expires_in: 604800,
        device_id: device_id.to_string(),
        server_id: state.server_id().to_string(),
    }))
}

/// GET /api/v1/pair/sessions (R1.7.3 — Admin HTTPS-only PIN management)
///
/// Displays pending `SERVER_CODE` pairing sessions and their 6-digit PINs strictly
/// over an authenticated administrator HTTPS channel (never cleartext HTTP, never public,
/// never cached). Resolved/expired sessions have their PIN wiped (`null`).
pub async fn list_pairing_sessions_handler(
    State(state): State<AppState>,
    transport: crate::routes::v1::aircat::AirCatTransportInfo,
    headers: HeaderMap,
) -> Result<(HeaderMap, Json<serde_json::Value>), (StatusCode, Json<serde_json::Value>)> {
    crate::routes::v1::aircat::enforce_admin_https_transport(&state, &transport).await?;
    let _admin =
        crate::routes::v1::aircat::resolve_webui_or_bearer_caller(&state, &headers, true).await?;

    cleanup_expired_pairing_state(&state).await;
    let now = chrono::Utc::now();
    let (records, active_count) = {
        let mut store = state.pairing_session_store.write().await;
        let snapshot = store.list_snapshot(now);
        let active = store.active_pending_count();
        (snapshot, active)
    };

    let sessions: Vec<serde_json::Value> = records
        .into_iter()
        .map(|rec| {
            let expires_in_seconds = if rec.status == PairingSessionDisplayStatus::Pending {
                (rec.expires_at - now).num_seconds().max(0)
            } else {
                0
            };
            let pin_value = if rec.status == PairingSessionDisplayStatus::Pending
                && expires_in_seconds > 0
                && !rec.pin.is_empty()
            {
                serde_json::Value::String(rec.pin)
            } else {
                serde_json::Value::Null
            };
            serde_json::json!({
                "session_id": rec.session_id,
                "device_name": rec.device_name,
                "device_type": rec.device_type,
                "roles": rec.roles,
                "client_michi_id": rec.client_michi_id,
                "source_ip": rec.source_ip,
                "pin": pin_value,
                "status": rec.status,
                "attempts_remaining": rec.attempts_remaining,
                "created_at": rec.created_at.to_rfc3339(),
                "expires_at": rec.expires_at.to_rfc3339(),
                "expires_in_seconds": expires_in_seconds,
                "resolved_at": rec.resolved_at.map(|t| t.to_rfc3339()),
            })
        })
        .collect();

    Ok((
        no_store_admin_headers(),
        Json(serde_json::json!({
            "strategy": "SERVER_CODE",
            "tls_required_for_pin_display": true,
            "active_count": active_count,
            "max_tracked_sessions": MAX_PAIRING_DISPLAY_ENTRIES,
            "sessions": sessions,
        })),
    ))
}

/// POST /api/v1/pair/sessions/:session_id/cancel (R1.7.3 — Admin HTTPS-only)
///
/// Explicitly cancels a pending `SERVER_CODE` pairing session, wipes its PIN from RAM,
/// and causes any subsequent `POST /api/v1/pair/confirm` for that session to fail closed.
pub async fn cancel_pairing_session_handler(
    State(state): State<AppState>,
    transport: crate::routes::v1::aircat::AirCatTransportInfo,
    headers: HeaderMap,
    Path(session_id): Path<Uuid>,
) -> Result<(HeaderMap, Json<serde_json::Value>), (StatusCode, Json<serde_json::Value>)> {
    crate::routes::v1::aircat::enforce_admin_https_transport(&state, &transport).await?;
    let _admin =
        crate::routes::v1::aircat::resolve_webui_or_bearer_caller(&state, &headers, true).await?;

    cleanup_expired_pairing_state(&state).await;
    let cancel_result = state
        .pairing_session_store
        .write()
        .await
        .cancel_session(&session_id);

    match cancel_result {
        Ok((wiped_pin, _)) => {
            state
                .pairing_sessions_display
                .write()
                .await
                .remove(&session_id.to_string());
            if let Some(old_pin) = wiped_pin {
                let mut disp = state.pairing_display.write().await;
                if disp.as_deref() == Some(old_pin.as_str()) {
                    *disp = None;
                }
            }
            Ok((
                no_store_admin_headers(),
                Json(serde_json::json!({
                    "session_id": session_id,
                    "status": "cancelled",
                })),
            ))
        }
        Err(PairingSessionDisplayStatus::Confirmed) => Err(v1_error_code(
            StatusCode::CONFLICT,
            michi_link::MichiLinkErrorCode::PairingAlreadyConsumed,
            "pairing session was already confirmed",
        )),
        Err(_) => Err(v1_error_code(
            StatusCode::NOT_FOUND,
            michi_link::MichiLinkErrorCode::PairingNotFound,
            "pending pairing session not found or already resolved",
        )),
    }
}

pub async fn link_token_refresh(
    State(state): State<AppState>,
    Json(body): Json<TokenRefreshRequest>,
) -> Result<Json<TokenRefreshResponse>, (StatusCode, Json<serde_json::Value>)> {
    let device_id = match state
        .token_store
        .validate(&body.refresh_token, TokenType::Refresh)
        .await
    {
        Ok(id) => id,
        Err(_) => {
            return Err(v1_error(
                StatusCode::UNAUTHORIZED,
                "INVALID_TOKEN",
                "invalid or expired refresh token",
            ));
        }
    };

    let req_device_id = body.device_id.or_else(|| {
        body.client_device_id
            .as_ref()
            .and_then(|s| Uuid::parse_str(s).ok())
    });

    if let Some(req_id) = req_device_id {
        if req_id != device_id {
            return Err(v1_error(
                StatusCode::FORBIDDEN,
                "DEVICE_MISMATCH",
                "device id does not match token",
            ));
        }
    }

    let new_device_token = generate_device_token();
    let new_refresh_token = generate_device_token();

    // Revocar token anterior antes de emitir nuevo (rotación)
    state.token_store.revoke(&body.refresh_token).await;

    state
        .token_store
        .store(&new_device_token, TokenType::Device, device_id)
        .await;
    state
        .token_store
        .store(&new_refresh_token, TokenType::Refresh, device_id)
        .await;

    Ok(Json(TokenRefreshResponse {
        device_token: new_device_token,
        refresh_token: new_refresh_token,
    }))
}

pub async fn link_devices_revoke(
    State(state): State<AppState>,
    Json(body): Json<serde_json::Value>,
) -> Result<Json<serde_json::Value>, (StatusCode, Json<serde_json::Value>)> {
    let device_id = body
        .get("device_id")
        .and_then(|v| v.as_str())
        .and_then(|s| Uuid::parse_str(s).ok())
        .ok_or_else(|| {
            v1_error(
                StatusCode::BAD_REQUEST,
                "INVALID_REQUEST",
                "device_id is required",
            )
        })?;

    let existing_dev = michi_db::get_link_device(&state.db, &device_id)
        .await
        .ok()
        .flatten();

    let revoked = michi_db::revoke_link_device(&state.db, &device_id)
        .await
        .map_err(|e| v1_internal_error(&e.to_string()))?;

    if !revoked {
        return Err(v1_error(
            StatusCode::NOT_FOUND,
            "NOT_FOUND",
            "device not found",
        ));
    }

    state.token_store.revoke_all_by_device(device_id).await;
    state.aircat_security.revoke_member(&device_id.to_string());
    if let Some(dev) = existing_dev {
        if !dev.alias.is_empty() {
            state.aircat_security.revoke_member(&dev.alias);
        }
    }

    Ok(Json(serde_json::json!({ "status": "revoked" })))
}

pub async fn list_devices_handler(
    State(state): State<AppState>,
) -> Result<Json<serde_json::Value>, (StatusCode, Json<serde_json::Value>)> {
    let devices = michi_db::list_link_devices(&state.db).await.map_err(|e| {
        v1_error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "DB_ERROR",
            &e.to_string(),
        )
    })?;

    let now = chrono::Utc::now();
    let items: Vec<serde_json::Value> = devices
        .into_iter()
        .map(|d| {
            let online = !d.revoked
                && d.last_seen
                    .as_ref()
                    .and_then(|s| chrono::DateTime::parse_from_rfc3339(s).ok())
                    .map(|t| (now - t.with_timezone(&chrono::Utc)).num_seconds() < 180)
                    .unwrap_or(false);
            serde_json::json!({
                "device_id": d.device_id,
                "alias": d.alias,
                "device_type": d.device_type,
                "device_model": d.device_model,
                "last_seen": d.last_seen,
                "online": online,
                "revoked": d.revoked,
            })
        })
        .collect();

    Ok(Json(serde_json::json!({ "devices": items })))
}

// ── QR Pairing (Legacy SERVER_CODE v1 — strictly distinct from Home Enrollment QR) ──

#[derive(Serialize, Debug, Deserialize, Default)]
pub struct QrGenerateBody {
    pub server_url: Option<String>,
}

pub struct QrGenerateResponse {
    pub qr_code: Uuid,
    pub expires_at: String,
    pub svg_url: String,
    pub server_url: String,
}

#[derive(Debug, Clone, Default)]
pub struct QrUrlPolicy {
    /// Operator-configured canonical public URL (`MICHI_PUBLIC_URL` / `MICHI_PUBLIC_HTTPS_URL`).
    pub configured_public_url: Option<String>,
    /// Explicitly authorized hosts (lowercased hostnames or IP literals from operator config,
    /// `MICHI_ALLOWED_QR_HOSTS`, `MICHI_ADVERTISE_HOST`, `MICHI_TAILSCALE_HOST`, or TLS SAN).
    /// NOTE (R16-07): CORS origin is NEVER treated as proof of server origin ownership.
    pub allowed_hosts: Vec<String>,
    /// Actual IP addresses owned by this server's network interfaces (plus loopback).
    pub local_interface_ips: Vec<std::net::IpAddr>,
    /// Actual `.local` mDNS hostnames advertised by this server instance.
    pub local_mdns_hosts: Vec<String>,
    /// Server HTTP listener port for local fallback.
    pub server_port: u16,
    /// Optional active HTTPS/TLS listener port (R16-07 full origin validation).
    pub tls_port: Option<u16>,
    /// Exact `(scheme, normalized_host, effective_port)` origins explicitly authorized (e.g. TLS pinnedBaseUrl).
    pub allowed_exact_origins: Vec<(String, String, u16)>,
    /// Whether trusted reverse-proxy standard ports (https:443 / http:80) are permitted.
    pub trust_proxy: bool,
}

impl QrUrlPolicy {
    pub async fn from_env_and_state(state: &AppState) -> Self {
        let configured_public_url = std::env::var("MICHI_PUBLIC_URL")
            .ok()
            .filter(|v| !v.trim().is_empty())
            .or_else(|| {
                std::env::var("MICHI_PUBLIC_HTTPS_URL")
                    .ok()
                    .filter(|v| !v.trim().is_empty())
            });

        let mut allowed_hosts = Vec::new();
        let mut push_allowed = |raw: &str| {
            let normalized = normalize_host_for_allowlist(raw);
            if !normalized.is_empty() && !allowed_hosts.contains(&normalized) {
                allowed_hosts.push(normalized);
            }
        };

        if let Ok(raw_hosts) = std::env::var("MICHI_ALLOWED_QR_HOSTS") {
            for h in raw_hosts.split(',') {
                push_allowed(h);
            }
        }
        if let Ok(adv_host) = std::env::var("MICHI_ADVERTISE_HOST") {
            push_allowed(&adv_host);
        }
        if let Ok(ts_host) = std::env::var("MICHI_TAILSCALE_HOST") {
            push_allowed(&ts_host);
        }
        if let Some(ref pub_url) = configured_public_url {
            if let Ok(parsed) = reqwest::Url::parse(pub_url.trim()) {
                if let Some(h) = parsed.host_str() {
                    push_allowed(h);
                }
            }
        }
        // R16-07: Do NOT use CORS (`state.config.cors_origin`) as proof of server origin ownership.
        let mut allowed_tls_origins = Vec::new();
        if let Some(ref tls) = *state.aircat_tls.read().await {
            if let Ok(parsed) = reqwest::Url::parse(tls.pinned_base_url.trim()) {
                if let Some(h) = parsed.host_str() {
                    push_allowed(h);
                    if let Some(port) = parsed.port_or_known_default() {
                        allowed_tls_origins.push((
                            parsed.scheme().to_ascii_lowercase(),
                            normalize_host_for_allowlist(h),
                            port,
                        ));
                    }
                }
            }
        }
        let tls_port = state.aircat_tls.read().await.as_ref().map(|t| t.tls_port);

        let local_interface_ips = michi_connect::MichiConnect::local_server_ips();
        let local_mdns_hosts = michi_connect::MichiConnect::local_mdns_hostnames_for_host(None);

        Self {
            configured_public_url,
            allowed_hosts,
            local_interface_ips,
            local_mdns_hosts,
            server_port: state.config.port(),
            tls_port,
            allowed_exact_origins: allowed_tls_origins,
            trust_proxy: state.config.trust_proxy,
        }
    }
}

fn normalize_host_for_allowlist(raw: &str) -> String {
    raw.trim()
        .trim_start_matches('[')
        .trim_end_matches(']')
        .trim_end_matches('.')
        .to_ascii_lowercase()
}

fn has_forbidden_url_chars(s: &str) -> bool {
    s.bytes()
        .any(|b| b < 0x20 || b == 0x7f || b == b' ' || b == b'\t')
}

fn is_valid_dns_hostname(host: &str) -> bool {
    if host.is_empty() || host.len() > 253 {
        return false;
    }
    let trimmed = host.trim_end_matches('.');
    if trimmed.is_empty() {
        return false;
    }
    for label in trimmed.split('.') {
        if label.is_empty() || label.len() > 63 {
            return false;
        }
        if label.starts_with('-') || label.ends_with('-') {
            return false;
        }
        if !label
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-')
        {
            return false;
        }
    }
    true
}

/// Checks whether a parsed URL host string is authorized as a Michi QR destination
/// bound strictly to THIS server (R1.4 §3.4):
/// - Loopback (`localhost`, `127.0.0.1`, `::1`), OR
/// - An IP address actually owned by one of this server's local network interfaces
///   (`policy.local_interface_ips`), OR
/// - An mDNS `.local` hostname actually advertised by this server instance
///   (`policy.local_mdns_hosts`), OR
/// - Explicitly authorized in `policy.allowed_hosts` (`MICHI_PUBLIC_URL`,
///   `MICHI_PUBLIC_HTTPS_URL`, `MICHI_ALLOWED_QR_HOSTS`, `MICHI_ADVERTISE_HOST`,
///   `MICHI_TAILSCALE_HOST`, `MICHI_CORS_ORIGIN`, or active TLS pinned host).
///
/// Arbitrary third-party hosts — including OTHER RFC 1918 LAN IPs, other `*.local`
/// hosts, other `*.ts.net` peers, and public internet hosts — are REJECTED fail-closed.
pub fn is_authorized_qr_host(raw_host: &str, policy: &QrUrlPolicy) -> bool {
    let trimmed = raw_host
        .trim()
        .trim_start_matches('[')
        .trim_end_matches(']');
    if let Ok(ip) = trimmed.parse::<std::net::IpAddr>() {
        if ip.is_unspecified() || ip.is_multicast() {
            return false;
        }
        if let std::net::IpAddr::V4(v4) = ip {
            if v4.is_broadcast() {
                return false;
            }
        }
        if ip.is_loopback() || policy.local_interface_ips.contains(&ip) {
            return true;
        }
        let norm = ip.to_string().to_ascii_lowercase();
        return policy.allowed_hosts.iter().any(|h| h == &norm);
    }

    if !is_valid_dns_hostname(trimmed) {
        return false;
    }
    let norm = normalize_host_for_allowlist(trimmed);
    if norm == "localhost" {
        return true;
    }
    if policy.allowed_hosts.iter().any(|h| h == &norm) {
        return true;
    }
    if policy.local_mdns_hosts.iter().any(|h| h == &norm) {
        return true;
    }
    false
}

/// Strictly validates a full QR server URL (scheme, no userinfo, no control chars,
/// origin-only without path/query/fragment, and authorized destination host).
pub fn validate_and_canonicalize_qr_url(
    raw: &str,
    policy: &QrUrlPolicy,
) -> Result<String, &'static str> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || has_forbidden_url_chars(trimmed) {
        return Err("server_url contains forbidden characters or is empty");
    }
    let parsed = reqwest::Url::parse(trimmed).map_err(|_| "invalid server_url syntax")?;
    let scheme = parsed.scheme();
    if scheme != "http" && scheme != "https" {
        return Err("server_url scheme must be http or https");
    }
    if !parsed.username().is_empty() || parsed.password().is_some() {
        return Err("server_url must not contain userinfo");
    }
    if parsed.query().is_some() || parsed.fragment().is_some() {
        return Err("server_url must be an origin without query or fragment");
    }
    if parsed.path() != "/" && !parsed.path().is_empty() {
        return Err("server_url must be an origin without a path");
    }
    let host_str = parsed.host_str().ok_or("server_url missing host")?;
    if !is_authorized_qr_host(host_str, policy) {
        return Err("server_url host is not authorized for QR pairing");
    }

    // R16-07: Validate full `(scheme, host, port)` origin — reject arbitrary scheme/port combinations
    // (for example `http://127.0.0.1:1337` or `https://192.168.1.50:9090`).
    let norm_host = normalize_host_for_allowlist(host_str);
    let effective_port = parsed
        .port_or_known_default()
        .ok_or("server_url missing valid port")?;

    let matches_configured_public = policy
        .configured_public_url
        .as_deref()
        .and_then(|u| reqwest::Url::parse(u.trim()).ok())
        .map(|u| {
            u.scheme() == scheme
                && u.host_str().map(normalize_host_for_allowlist).as_deref()
                    == Some(norm_host.as_str())
                && u.port_or_known_default() == Some(effective_port)
        })
        .unwrap_or(false);

    let matches_exact_origin = policy
        .allowed_exact_origins
        .iter()
        .any(|(s, h, p)| s == scheme && h == &norm_host && *p == effective_port);

    let is_explicitly_allowlisted_host = policy.allowed_hosts.iter().any(|h| h == &norm_host);
    let allowed_scheme_port = matches_configured_public
        || matches_exact_origin
        || (scheme == "http" && effective_port == policy.server_port)
        || (scheme == "https" && policy.tls_port == Some(effective_port))
        || (scheme == "https"
            && effective_port == 443
            && (is_explicitly_allowlisted_host || policy.trust_proxy))
        || (scheme == "http" && effective_port == 80 && policy.trust_proxy);

    if !allowed_scheme_port {
        return Err("server_url scheme/port combination is not authorized for this server");
    }

    match parsed.port() {
        Some(port) => Ok(format!("{scheme}://{host_str}:{port}")),
        None => Ok(format!("{scheme}://{host_str}")),
    }
}

fn extract_single_host_header<'a>(
    headers: &'a axum::http::HeaderMap,
    name: &'static str,
) -> Result<Option<&'a str>, &'static str> {
    let mut values = headers.get_all(name).iter();
    let Some(first) = values.next() else {
        return Ok(None);
    };
    if values.next().is_some() {
        return Err("multiple host forwarding headers are not permitted");
    }
    let raw = first
        .to_str()
        .map_err(|_| "host header contains non-UTF-8 bytes")?;
    let trimmed = raw.trim();
    if trimmed.is_empty()
        || has_forbidden_url_chars(trimmed)
        || trimmed.contains(',')
        || trimmed.contains('/')
        || trimmed.contains('@')
        || trimmed.contains('?')
        || trimmed.contains('#')
        || trimmed.contains('\\')
    {
        return Err("invalid host header value");
    }
    Ok(Some(trimmed))
}

/// Resolves the canonical `server_url` for legacy SERVER_CODE QR generation using strict
/// 3-tier precedence and fail-closed header/origin validation:
/// 1. Explicit authorized `server_url` (rejected if invalid, unauthorized, or contradicting a configured public URL).
/// 2. Operator-configured public URL (`MICHI_PUBLIC_URL` / `MICHI_PUBLIC_HTTPS_URL`).
/// 3. Verified trusted-proxy host/proto (rejecting contradictory proxy headers or spoofed hosts)
///    or direct listener host/scheme (ignoring any forwarded headers from untrusted peers).
pub fn resolve_canonical_qr_server_url(
    config: &michi_config::Config,
    policy: &QrUrlPolicy,
    peer_ip: Option<std::net::IpAddr>,
    direct_tls: bool,
    headers: &axum::http::HeaderMap,
    explicit_url: Option<&str>,
) -> Result<String, &'static str> {
    let from_trusted_proxy = config.trust_proxy
        && peer_ip
            .map(|ip| config.is_trusted_proxy(&ip))
            .unwrap_or(false);

    let proxy_proto = if from_trusted_proxy {
        let evidence = crate::home_tls_policy::classify_proxy_proto_headers(headers);
        if evidence == crate::home_tls_policy::ProxyProtoEvidence::ContradictoryOrMalformed {
            return Err("contradictory or malformed reverse proxy forwarding headers");
        }
        evidence
    } else {
        crate::home_tls_policy::ProxyProtoEvidence::Absent
    };

    if let Some(raw_explicit) = explicit_url.map(str::trim).filter(|u| !u.is_empty()) {
        let canonical = validate_and_canonicalize_qr_url(raw_explicit, policy)?;
        if let Some(ref configured_pub) = policy.configured_public_url {
            let configured_canonical = validate_and_canonicalize_qr_url(configured_pub, policy)?;
            let exp_parsed = reqwest::Url::parse(&canonical).map_err(|_| "invalid explicit url")?;
            let exp_host = exp_parsed
                .host_str()
                .map(normalize_host_for_allowlist)
                .unwrap_or_default();
            if canonical != configured_canonical
                && !policy.allowed_hosts.iter().any(|h| h == &exp_host)
            {
                return Err(
                    "explicit server_url does not match configured public URL or allowed QR hosts",
                );
            }
        }
        return Ok(canonical);
    }

    if let Some(ref configured_pub) = policy.configured_public_url {
        return validate_and_canonicalize_qr_url(configured_pub, policy);
    }

    let scheme =
        if direct_tls || proxy_proto == crate::home_tls_policy::ProxyProtoEvidence::CoherentHttps {
            "https"
        } else {
            "http"
        };

    if from_trusted_proxy {
        let candidate_host = match extract_single_host_header(headers, "x-forwarded-host")? {
            Some(xfh) => Some(xfh),
            None => extract_single_host_header(headers, "host")?,
        };
        if let Some(host_val) = candidate_host {
            return validate_and_canonicalize_qr_url(&format!("{scheme}://{host_val}"), policy);
        }
    } else if let Some(host_val) = extract_single_host_header(headers, "host")? {
        return validate_and_canonicalize_qr_url(&format!("{scheme}://{host_val}"), policy);
    }

    Ok(format!("{scheme}://localhost:{}", policy.server_port))
}

pub async fn qr_generate_handler(
    connect_info: Option<axum::extract::ConnectInfo<std::net::SocketAddr>>,
    direct_tls: Option<axum::Extension<crate::AirCatTlsVerifiedConnection>>,
    headers: axum::http::HeaderMap,
    State(state): State<AppState>,
    body: Option<Json<QrGenerateBody>>,
) -> Result<Json<serde_json::Value>, (StatusCode, Json<serde_json::Value>)> {
    let qr_code = Uuid::new_v4();
    let explicit_url = body
        .and_then(|b| b.0.server_url)
        .filter(|u| !u.trim().is_empty());

    let peer_ip = connect_info.map(|axum::extract::ConnectInfo(addr)| addr.ip());
    let policy = QrUrlPolicy::from_env_and_state(&state).await;
    let server_url = resolve_canonical_qr_server_url(
        &state.config,
        &policy,
        peer_ip,
        direct_tls.is_some(),
        &headers,
        explicit_url.as_deref(),
    )
    .map_err(|reason| {
        v1_error_code(
            StatusCode::BAD_REQUEST,
            michi_link::MichiLinkErrorCode::InvalidRequest,
            reason,
        )
    })?;

    let expires_at = chrono::Utc::now() + chrono::Duration::minutes(5);
    sqlx::query(
        "INSERT INTO pairing_qr_codes (id, qr_code, server_url, expires_at, created_at)
         VALUES (?, ?, ?, ?, ?)",
    )
    .bind(Uuid::new_v4().to_string())
    .bind(qr_code.to_string())
    .bind(&server_url)
    .bind(expires_at.to_rfc3339())
    .bind(chrono::Utc::now().to_rfc3339())
    .execute(&state.db)
    .await
    .map_err(|e| {
        v1_error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "DB_ERROR",
            &e.to_string(),
        )
    })?;

    Ok(Json(serde_json::json!({
        "qr_code": qr_code,
        "qr_protocol": "legacy_server_code_v1",
        "grants_home_or_aircat": false,
        "mobile_home_scanner_compatible": false,
        "expires_at": expires_at.to_rfc3339(),
        "server_url": server_url,
        "svg_url": format!("/api/v1/pair/qr/{}/svg", qr_code),
    })))
}

pub async fn qr_status_handler(
    State(state): State<AppState>,
    Path(qr_code): Path<Uuid>,
) -> Result<Json<serde_json::Value>, (StatusCode, Json<serde_json::Value>)> {
    let qr_str = qr_code.to_string();
    let row = sqlx::query_as::<_, (String, String, i64, Option<String>)>(
        "SELECT server_url, expires_at, claimed, claimed_at FROM pairing_qr_codes WHERE qr_code = ?"
    )
    .bind(&qr_str)
    .fetch_optional(&state.db)
    .await
    .map_err(|e| v1_error(StatusCode::INTERNAL_SERVER_ERROR, "DB_ERROR", &e.to_string()))?;

    let (server_url, expires_at_str, claimed, claimed_at) =
        row.ok_or_else(|| v1_error(StatusCode::NOT_FOUND, "NOT_FOUND", "QR code not found"))?;

    if claimed != 0 {
        return Ok(Json(serde_json::json!({
            "status": "claimed",
            "claimed": true,
            "claimed_at": claimed_at,
            "qr_code": qr_str,
        })));
    }

    let expires_at = chrono::DateTime::parse_from_rfc3339(&expires_at_str).map_err(|_| {
        v1_error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "PARSE_ERROR",
            "invalid expiry",
        )
    })?;

    if expires_at < chrono::Utc::now() {
        return Ok(Json(serde_json::json!({
            "status": "expired",
            "claimed": false,
            "qr_code": qr_str,
        })));
    }

    Ok(Json(serde_json::json!({
        "status": "waiting_for_scan",
        "claimed": false,
        "expires_at": expires_at_str,
        "server_url": server_url,
        "qr_code": qr_str,
    })))
}

pub async fn qr_svg_handler(
    State(state): State<AppState>,
    Path(qr_code): Path<Uuid>,
) -> Result<axum::response::Response, (StatusCode, Json<serde_json::Value>)> {
    let qr_str = qr_code.to_string();

    let row = sqlx::query_as::<_, (String, String, i64, Option<String>)>(
        "SELECT server_url, expires_at, claimed, claimed_at FROM pairing_qr_codes WHERE qr_code = ?"
    )
        .bind(&qr_str)
        .fetch_optional(&state.db)
        .await
        .map_err(|e| v1_error(StatusCode::INTERNAL_SERVER_ERROR, "DB_ERROR", &e.to_string()))?;

    let (server_url, expires_at_str, claimed, _claimed_at) =
        row.ok_or_else(|| v1_error(StatusCode::NOT_FOUND, "NOT_FOUND", "QR code not found"))?;

    if claimed != 0 {
        return Err(v1_error(
            StatusCode::GONE,
            "ALREADY_USED",
            "QR code has already been used",
        ));
    }

    let expires_at = chrono::DateTime::parse_from_rfc3339(&expires_at_str).map_err(|_| {
        v1_error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "PARSE_ERROR",
            "invalid expiry",
        )
    })?;
    if expires_at < chrono::Utc::now() {
        return Err(v1_error(StatusCode::GONE, "EXPIRED", "QR code has expired"));
    }

    // Build QR content
    let payload = serde_json::json!({
        "michi": "v1",
        "url": server_url,
        "code": qr_str,
    });
    let payload_str = serde_json::to_string(&payload).map_err(|_| {
        v1_error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "JSON_ERROR",
            "serialization failed",
        )
    })?;

    // Generate clean, high-contrast QR SVG (EcLevel::H) with quiet zone so real
    // camera scanners / decoders decode the exact legacy JSON payload reliably.
    let svg = crate::routes::v1::aircat::render_qr_svg_high_contrast(
        &payload_str,
        "Legacy Michi Server Code QR",
        qrcode::EcLevel::H,
    )
    .map_err(|_| {
        v1_error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "QR_ERROR",
            "QR generation failed",
        )
    })?;

    Ok((
        [
            (header::CONTENT_TYPE, "image/svg+xml; charset=utf-8"),
            (header::CACHE_CONTROL, "no-store, no-cache, must-revalidate"),
            (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
        ],
        svg,
    )
        .into_response())
}

#[derive(Deserialize)]
pub struct QrClaimBody {
    pub device_name: Option<String>,
    pub device_type: Option<String>,
}

pub async fn qr_claim_handler(
    State(state): State<AppState>,
    Path(qr_code): Path<Uuid>,
    Json(body): Json<QrClaimBody>,
) -> Result<Json<serde_json::Value>, (StatusCode, Json<serde_json::Value>)> {
    let qr_str = qr_code.to_string();

    let mut tx = state.db.begin().await.map_err(|e| {
        v1_error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "DB_ERROR",
            &e.to_string(),
        )
    })?;

    let row = sqlx::query_as::<_, (String, String, i64)>(
        "SELECT id, expires_at, claimed FROM pairing_qr_codes WHERE qr_code = ?",
    )
    .bind(&qr_str)
    .fetch_optional(&mut *tx)
    .await
    .map_err(|e| {
        v1_error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "DB_ERROR",
            &e.to_string(),
        )
    })?;

    let (db_id, expires_at_str, claimed) =
        row.ok_or_else(|| v1_error(StatusCode::NOT_FOUND, "NOT_FOUND", "QR code not found"))?;

    if claimed != 0 {
        return Err(v1_error(
            StatusCode::GONE,
            "ALREADY_USED",
            "QR code has already been used",
        ));
    }

    let expires_at = chrono::DateTime::parse_from_rfc3339(&expires_at_str).map_err(|_| {
        v1_error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "PARSE_ERROR",
            "invalid expiry",
        )
    })?;
    if expires_at < chrono::Utc::now() {
        return Err(v1_error(StatusCode::GONE, "EXPIRED", "QR code has expired"));
    }

    // Mark claimed atomically in transaction (guarantees no concurrent double claim)
    let update_res = sqlx::query(
        "UPDATE pairing_qr_codes SET claimed = 1, claimed_at = ? WHERE id = ? AND claimed = 0",
    )
    .bind(chrono::Utc::now().to_rfc3339())
    .bind(&db_id)
    .execute(&mut *tx)
    .await
    .map_err(|e| {
        v1_error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "DB_ERROR",
            &e.to_string(),
        )
    })?;

    if update_res.rows_affected() == 0 {
        return Err(v1_error(
            StatusCode::CONFLICT,
            "CONCURRENT_CLAIM",
            "QR code was claimed concurrently",
        ));
    }

    // Generate device token for the claimer
    let device_name = body
        .device_name
        .unwrap_or_else(|| "QR-Paired Device".into());
    let device_id = Uuid::new_v4();
    let token = generate_device_token();

    // Register device in canonical link_devices registry inside the same transaction
    let core_device = michi_core::LinkDevice {
        device_id,
        alias: device_name.clone(),
        device_type: body.device_type.unwrap_or_else(|| "mobile".into()),
        device_model: None,
        token_hash: hash_token(&token),
        permissions_json: r#"{"playback":true,"queue":true,"library_read":true,"settings":false}"#
            .into(),
        created_at: chrono::Utc::now(),
        last_seen: Some(chrono::Utc::now().to_rfc3339()),
        revoked: false,
    };

    let dev_id_str = core_device.device_id.to_string();
    let created_str = core_device.created_at.to_rfc3339();
    sqlx::query(
        "INSERT INTO link_devices (device_id, alias, device_type, device_model, token_hash, permissions, created_at, last_seen, revoked)
         VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?)",
    )
    .bind(&dev_id_str)
    .bind(&core_device.alias)
    .bind(&core_device.device_type)
    .bind(&core_device.device_model)
    .bind(&core_device.token_hash)
    .bind(&core_device.permissions_json)
    .bind(&created_str)
    .bind(&core_device.last_seen)
    .bind(core_device.revoked as i64)
    .execute(&mut *tx)
    .await
    .map_err(|e| {
        v1_error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "DEVICE_PERSISTENCE_ERROR",
            &e.to_string(),
        )
    })?;

    tx.commit().await.map_err(|e| {
        v1_error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "COMMIT_ERROR",
            &e.to_string(),
        )
    })?;

    state
        .token_store
        .store(&token, TokenType::Device, device_id)
        .await;

    // Broadcast device paired event
    let _ = state.tx.send(
        serde_json::json!({
            "type": "device_paired",
            "device_id": device_id,
            "alias": device_name,
        })
        .to_string(),
    );

    Ok(Json(serde_json::json!({
        "status": "claimed",
        "device_token": token,
        "device_id": device_id,
        "server_id": state.server_id(),
        "pairing_code": qr_str,
    })))
}
