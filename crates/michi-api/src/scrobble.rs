use axum::{
    extract::{Query, State},
    http::{HeaderMap, StatusCode},
    Json,
};
use chrono::Utc;
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;
use uuid::Uuid;

use crate::routes::v1::settings::{
    persist_config_snapshot, read_config_snapshot, CONFIG_WRITE_LOCK,
};
use crate::AppState;

#[derive(Debug, Deserialize, ToSchema)]
pub struct RecordPlayRequest {
    pub track_id: Uuid,
    pub duration_ms: Option<u64>,
    pub client_event_id: Option<Uuid>,
}

#[derive(Debug, Serialize, Deserialize, ToSchema)]
pub struct RecordPlayResponse {
    pub status: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub id: Option<Uuid>,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct PlayHistoryEntry {
    pub id: Uuid,
    pub track_id: Uuid,
    pub played_at: String,
    pub duration_ms: Option<u64>,
    pub scrobbled: bool,
    pub title: Option<String>,
    pub artist: Option<String>,
    pub album: Option<String>,
    pub album_artist: Option<String>,
    pub track_duration_ms: Option<u64>,
    pub artwork_id: Option<Uuid>,
}

#[utoipa::path(
    post,
    path = "/api/playback/record",
    tag = "Scrobbling",
    request_body = RecordPlayRequest,
    responses(
        (status = 200, description = "Play recorded", body = RecordPlayResponse),
        (status = 500, description = "Internal server error", body = crate::library::ErrorResponse)
    )
)]
pub async fn record_play_handler(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(input): Json<RecordPlayRequest>,
) -> Result<Json<RecordPlayResponse>, (StatusCode, Json<crate::library::ErrorResponse>)> {
    // 1. Authoritative track lookup
    let track = match michi_db::get_track(&state.db, &input.track_id).await {
        Ok(Some(t)) => t,
        Ok(None) => {
            return Err((
                StatusCode::NOT_FOUND,
                Json(crate::library::ErrorResponse {
                    status: "error".to_string(),
                    message: "track not found".to_string(),
                }),
            ));
        }
        Err(e) => {
            return Err((
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(crate::library::ErrorResponse {
                    status: "error".to_string(),
                    message: format!("database error: {e}"),
                }),
            ));
        }
    };

    // 2. Authoritative qualifying listen threshold check
    // Threshold is min(duration / 2, 4 min); fallback 30s if duration unknown
    let track_duration_ms = track.duration_ms;
    let threshold = match track_duration_ms {
        Some(d) if d > 0 => (d / 2).min(240_000),
        _ => 30_000,
    };

    let listened_ms = input.duration_ms.unwrap_or(0);
    if listened_ms < threshold {
        let resp = RecordPlayResponse {
            status: "threshold_not_reached".to_string(),
            id: None,
        };
        if let Some(event_id) = input.client_event_id {
            let dedupe_key = format!("play:{event_id}");
            if let Ok(val) = serde_json::to_value(&resp) {
                state.security_state.idempotency_store.set(
                    &dedupe_key,
                    &val,
                    "POST",
                    "/api/v1/playback/record",
                );
            }
        }
        return Ok(Json(resp));
    }

    let now = Utc::now();
    let user_id = state.get_user_id(&headers).await;

    // 3. Persistent atomic deduplication via DB
    let (play, was_new) = michi_db::record_play(
        &state.db,
        &input.track_id,
        input.duration_ms,
        &now,
        user_id.as_ref(),
        input.client_event_id.as_ref(),
    )
    .await
    .map_err(|e| {
        (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(crate::library::ErrorResponse {
                status: "error".to_string(),
                message: format!("database error: {e}"),
            }),
        )
    })?;

    if !was_new {
        let resp = RecordPlayResponse {
            status: "duplicate_skipped".to_string(),
            id: Some(play.id),
        };
        if let Some(event_id) = input.client_event_id {
            let dedupe_key = format!("play:{event_id}");
            if let Ok(val) = serde_json::to_value(&resp) {
                state.security_state.idempotency_store.set(
                    &dedupe_key,
                    &val,
                    "POST",
                    "/api/v1/playback/record",
                );
            }
        }
        return Ok(Json(resp));
    }

    // Local history remains recorded even if provider configuration is unavailable.
    let live = live_scrobble_config(&state);
    let scrobble_enabled = live.as_ref().is_some_and(|c| c.enabled);
    let lb_token = live.as_ref().and_then(|c| c.listenbrainz.clone());
    let lfm_token = live.as_ref().and_then(|c| c.lastfm.clone());

    if scrobble_enabled {
        if let Some(token) = lb_token {
            let db = state.db.clone();
            let play_id = play.id;
            let track_id = input.track_id;
            let played_at = now.timestamp() as u64;

            tokio::spawn(async move {
                submit_listenbrainz(&db, &token, &play_id, &track_id, played_at).await;
            });
        }

        // Also submit to Last.fm if configured
        if let Some(token) = lfm_token {
            let db = state.db.clone();
            let track_id = input.track_id;
            let played_at = now.timestamp();

            tokio::spawn(async move {
                submit_lastfm(&db, &token, &track_id, played_at).await;
            });
        }
    }

    let resp = RecordPlayResponse {
        status: "ok".to_string(),
        id: Some(play.id),
    };
    if let Some(event_id) = input.client_event_id {
        let dedupe_key = format!("play:{event_id}");
        if let Ok(val) = serde_json::to_value(&resp) {
            state.security_state.idempotency_store.set(
                &dedupe_key,
                &val,
                "POST",
                "/api/v1/playback/record",
            );
        }
    }

    Ok(Json(resp))
}

#[derive(Debug, Deserialize, Default)]
pub struct HistoryQuery {
    pub limit: Option<i64>,
    pub offset: Option<i64>,
}

#[utoipa::path(
    get,
    path = "/api/history",
    tag = "Scrobbling",
    params(
        ("limit" = Option<i64>, Query, description = "Maximum number of entries"),
        ("offset" = Option<i64>, Query, description = "Number of entries to skip"),
    ),
    responses(
        (status = 200, description = "Play history", body = Vec<PlayHistoryEntry>),
        (status = 500, description = "Internal server error", body = crate::library::ErrorResponse)
    )
)]
pub async fn history_handler(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(query): Query<HistoryQuery>,
) -> Result<Json<Vec<PlayHistoryEntry>>, (StatusCode, Json<crate::library::ErrorResponse>)> {
    let limit = query.limit.unwrap_or(50).clamp(1, 200);
    let offset = query.offset.unwrap_or(0).max(0);
    let user_id = state.get_user_id(&headers).await;

    let entries = michi_db::get_play_history(&state.db, limit, offset, user_id.as_ref())
        .await
        .map_err(|e| {
            (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(crate::library::ErrorResponse {
                    status: "error".to_string(),
                    message: format!("database error: {e}"),
                }),
            )
        })?;

    let result: Vec<PlayHistoryEntry> = entries
        .into_iter()
        .map(|(ph, t)| PlayHistoryEntry {
            id: ph.id,
            track_id: ph.track_id,
            played_at: ph.played_at.to_rfc3339(),
            duration_ms: ph.duration_ms,
            scrobbled: ph.scrobbled,
            title: t.title,
            artist: t.artist,
            album: t.album,
            album_artist: t.album_artist,
            track_duration_ms: t.duration_ms,
            artwork_id: t.artwork_id,
        })
        .collect();

    Ok(Json(result))
}

fn listenbrainz_base_url() -> String {
    std::env::var("MICHI_LISTENBRAINZ_BASE_URL")
        .unwrap_or_else(|_| "https://api.listenbrainz.org".to_string())
        .trim_end_matches('/')
        .to_string()
}

fn lastfm_api_base_url() -> String {
    std::env::var("MICHI_LASTFM_API_BASE_URL")
        .unwrap_or_else(|_| "https://ws.audioscrobbler.com/2.0/".to_string())
}

/// Validate ListenBrainz token against GET /1/validate-token
pub async fn validate_listenbrainz_token(token: &str) -> Result<bool, String> {
    let base = listenbrainz_base_url();
    let url = format!("{base}/1/validate-token");
    let client = reqwest::Client::new();
    let resp = client
        .get(&url)
        .header("Authorization", format!("Token {token}"))
        .send()
        .await
        .map_err(|e| format!("ListenBrainz request failed: {e}"))?;

    if !resp.status().is_success() {
        return Ok(false);
    }

    let json: serde_json::Value = resp
        .json()
        .await
        .map_err(|e| format!("Failed to parse ListenBrainz response: {e}"))?;

    // ListenBrainz returns { "code": 200, "message": "Token valid.", "valid": true, "user_name": "..." }
    if let Some(valid) = json.get("valid").and_then(|v| v.as_bool()) {
        Ok(valid)
    } else {
        Ok(json.get("code").and_then(|c| c.as_i64()) == Some(200))
    }
}

/// Calculate Last.fm MD5 api_sig: md5(sorted(params) + secret)
pub fn calculate_lastfm_signature(params: &[(&str, &str)], secret: &str) -> String {
    let mut sorted_params = params.to_vec();
    sorted_params.sort_by(|a, b| a.0.cmp(b.0));

    let mut sig_base = String::new();
    for (key, val) in sorted_params {
        if key != "format" && key != "api_sig" {
            sig_base.push_str(key);
            sig_base.push_str(val);
        }
    }
    sig_base.push_str(secret);

    let digest = md5::compute(sig_base.as_bytes());
    format!("{digest:x}")
}

async fn submit_listenbrainz(
    db: &sqlx::SqlitePool,
    token: &str,
    play_id: &Uuid,
    track_id: &Uuid,
    listened_at: u64,
) {
    let track = match michi_db::get_track(db, track_id).await {
        Ok(Some(t)) => t,
        _ => return,
    };

    let artist_name = track.artist.unwrap_or_else(|| "Unknown Artist".to_string());
    let track_name = track.title.unwrap_or_else(|| "Unknown Track".to_string());
    let release_name = track.album;

    let payload = serde_json::json!({
        "listen_type": "single",
        "payload": [{
            "track_metadata": {
                "artist_name": artist_name,
                "track_name": track_name,
                "release_name": release_name,
            },
            "listened_at": listened_at,
        }]
    });

    let base = listenbrainz_base_url();
    let url = format!("{base}/1/submit-listens");
    let client = reqwest::Client::new();
    match client
        .post(&url)
        .header("Authorization", format!("Token {token}"))
        .json(&payload)
        .send()
        .await
    {
        Ok(resp) => {
            if resp.status().is_success() {
                tracing::info!("scrobble submitted for track {}", track_id);
                let _ = michi_db::mark_scrobbled(db, play_id).await;
            } else {
                tracing::warn!(
                    "scrobble submission failed: {} {}",
                    resp.status(),
                    resp.text().await.unwrap_or_default()
                );
            }
        }
        Err(e) => {
            tracing::warn!("scrobble request error: {}", e);
        }
    }
}

async fn submit_lastfm(db: &sqlx::SqlitePool, token: &str, track_id: &Uuid, listened_at: i64) {
    let track = match michi_db::get_track(db, track_id).await {
        Ok(Some(t)) => t,
        _ => return,
    };

    let artist = track.artist.unwrap_or_else(|| "Unknown Artist".to_string());
    let title = track.title.unwrap_or_else(|| "Unknown Track".to_string());
    let album = track.album.unwrap_or_default();

    let api_key = match std::env::var("MICHI_LASTFM_API_KEY") {
        Ok(k) if !k.trim().is_empty() => k,
        _ => {
            tracing::warn!("Last.fm scrobble skipped: MICHI_LASTFM_API_KEY is not configured");
            return;
        }
    };
    let shared_secret = match std::env::var("MICHI_LASTFM_SHARED_SECRET") {
        Ok(s) if !s.trim().is_empty() => s,
        _ => {
            tracing::warn!(
                "Last.fm scrobble skipped: MICHI_LASTFM_SHARED_SECRET is not configured"
            );
            return;
        }
    };

    let listened_at_str = listened_at.to_string();
    let mut params_vec: Vec<(&str, &str)> = vec![
        ("method", "track.scrobble"),
        ("api_key", &api_key),
        ("sk", token),
        ("artist", &artist),
        ("track", &title),
        ("album", &album),
        ("timestamp", &listened_at_str),
    ];

    let api_sig = calculate_lastfm_signature(&params_vec, &shared_secret);
    params_vec.push(("api_sig", &api_sig));
    params_vec.push(("format", "json"));

    let client = reqwest::Client::new();
    let url = lastfm_api_base_url();
    match client.post(&url).form(&params_vec).send().await {
        Ok(resp) => {
            if resp.status().is_success() {
                let body_str = resp.text().await.unwrap_or_default();
                if body_str.contains("\"error\"") {
                    tracing::warn!(
                        "last.fm scrobble response contained error payload: {}",
                        body_str
                    );
                } else {
                    tracing::info!("last.fm scrobble submitted for track {}", track_id);
                }
            } else {
                tracing::warn!(
                    "last.fm scrobble failed: {} {}",
                    resp.status(),
                    resp.text().await.unwrap_or_default()
                );
            }
        }
        Err(e) => {
            tracing::warn!("last.fm request error: {}", e);
        }
    }
}

// A valid persisted None is authoritative; only an absent file permits startup fallback.
// An unreadable config suppresses external submission; local history remains independent.
struct LiveScrobbleConfig {
    enabled: bool,
    listenbrainz: Option<String>,
    lastfm: Option<String>,
    lb_managed: bool,
    lfm_managed: bool,
}
fn nonempty_token(token: Option<String>) -> Option<String> {
    token.filter(|t| !t.trim().is_empty())
}
fn resolve_provider_token(
    configured: Option<String>,
    environment: Option<String>,
) -> (Option<String>, bool) {
    let environment = nonempty_token(environment);
    let managed = environment.is_some();
    (environment.or_else(|| nonempty_token(configured)), managed)
}
fn live_scrobble_config(state: &AppState) -> Option<LiveScrobbleConfig> {
    let cfg = read_config_snapshot(&state.config).ok()?;
    let (listenbrainz, lb_managed) = resolve_provider_token(
        cfg.listenbrainz_token,
        std::env::var("MICHI_LISTENBRAINZ_TOKEN").ok(),
    );
    let (lastfm, lfm_managed) =
        resolve_provider_token(cfg.lastfm_token, std::env::var("MICHI_LASTFM_TOKEN").ok());
    let enabled = std::env::var("MICHI_SCROBBLE_ENABLED")
        .map(|v| v == "1" || v.to_lowercase() == "true")
        .unwrap_or(cfg.scrobble_enabled);
    Some(LiveScrobbleConfig {
        enabled,
        listenbrainz,
        lastfm,
        lb_managed,
        lfm_managed,
    })
}
fn reject_managed_provider(var: &str) -> Result<(), (StatusCode, Json<serde_json::Value>)> {
    if nonempty_token(std::env::var(var).ok()).is_some() {
        return Err((
            StatusCode::CONFLICT,
            Json(
                serde_json::json!({"error":{"code":"ENV_OVERRIDE","message":"Provider credential is managed by the environment"}}),
            ),
        ));
    }
    Ok(())
}

#[cfg(test)]
mod qh_provider_config_tests {
    use super::*;
    #[test]
    fn explicit_removal_does_not_restore_startup_and_environment_wins() {
        assert_eq!(resolve_provider_token(None, None), (None, false));
        assert_eq!(
            resolve_provider_token(Some("file".into()), Some("env".into())),
            (Some("env".into()), true)
        );
        assert_eq!(
            resolve_provider_token(Some("file".into()), Some(" ".into())),
            (Some("file".into()), false)
        );
    }
}

// ── Integration Management Endpoints ──────────────────────────────

#[derive(Debug, Serialize, ToSchema)]
pub struct ScrobbleStatusResponse {
    pub configuration_available: bool,
    pub scrobble_enabled: bool,
    pub listenbrainz_configured: bool,
    pub listenbrainz_ready: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub listenbrainz_managed_by: Option<String>,
    pub lastfm_configured: bool,
    pub lastfm_ready: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub lastfm_managed_by: Option<String>,
    pub lastfm_auth_type: String,
}

pub async fn get_scrobble_status_handler(
    State(state): State<AppState>,
) -> Json<ScrobbleStatusResponse> {
    let live = live_scrobble_config(&state);
    let scrobble_enabled = live.as_ref().is_some_and(|c| c.enabled);
    let listenbrainz_configured = live.as_ref().is_some_and(|c| c.listenbrainz.is_some());
    let listenbrainz_ready = scrobble_enabled && listenbrainz_configured;
    let listenbrainz_managed_by = live.as_ref().and_then(|c| {
        if c.lb_managed {
            Some("environment".to_string())
        } else if c.listenbrainz.is_some() {
            Some("config".to_string())
        } else {
            None
        }
    });
    let lastfm_configured = live.as_ref().is_some_and(|c| c.lastfm.is_some());
    let has_lfm_key = std::env::var("MICHI_LASTFM_API_KEY")
        .map(|k| !k.trim().is_empty())
        .unwrap_or(false);
    let has_lfm_secret = std::env::var("MICHI_LASTFM_SHARED_SECRET")
        .map(|s| !s.trim().is_empty())
        .unwrap_or(false);
    let lastfm_ready = scrobble_enabled && lastfm_configured && has_lfm_key && has_lfm_secret;
    let lastfm_managed_by = live.as_ref().and_then(|c| {
        if c.lfm_managed {
            Some("environment".to_string())
        } else if c.lastfm.is_some() {
            Some("config".to_string())
        } else {
            None
        }
    });

    Json(ScrobbleStatusResponse {
        configuration_available: live.is_some(),
        scrobble_enabled,
        listenbrainz_configured,
        listenbrainz_ready,
        listenbrainz_managed_by,
        lastfm_configured,
        lastfm_ready,
        lastfm_managed_by,
        lastfm_auth_type: "manual_session_key_beta".to_string(),
    })
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct ListenBrainzConfigRequest {
    pub token: String,
}

pub async fn set_listenbrainz_handler(
    State(state): State<AppState>,
    Json(input): Json<ListenBrainzConfigRequest>,
) -> Result<Json<serde_json::Value>, (StatusCode, Json<serde_json::Value>)> {
    reject_managed_provider("MICHI_LISTENBRAINZ_TOKEN")?;
    let trimmed = input.token.trim();
    if trimmed.is_empty() {
        return Err((
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({
                "error": { "code": "VALIDATION_ERROR", "message": "Token cannot be empty" }
            })),
        ));
    }

    // Validate token against ListenBrainz API
    let is_valid = validate_listenbrainz_token(trimmed).await.map_err(|e| {
        (
            StatusCode::BAD_GATEWAY,
            Json(serde_json::json!({
                "error": { "code": "UPSTREAM_ERROR", "message": e }
            })),
        )
    })?;

    if !is_valid {
        return Err((
            StatusCode::UNAUTHORIZED,
            Json(serde_json::json!({
                "error": { "code": "INVALID_TOKEN", "message": "ListenBrainz token validation rejected by upstream service" }
            })),
        ));
    }

    // Persist token in config.json and enable scrobbling
    let lock = state.get_module_transition_lock(CONFIG_WRITE_LOCK).await;
    let _guard = lock.lock().await;
    reject_managed_provider("MICHI_LISTENBRAINZ_TOKEN")?;
    let mut cfg = read_config_snapshot(&state.config)?;
    cfg.listenbrainz_token = Some(trimmed.to_string());
    cfg.scrobble_enabled = true;
    persist_config_snapshot(&cfg)?;

    Ok(Json(serde_json::json!({
        "status": "configured",
        "provider": "listenbrainz",
        "valid": true,
    })))
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct LastFmConfigRequest {
    pub token: String,
}

pub async fn set_lastfm_handler(
    State(state): State<AppState>,
    Json(input): Json<LastFmConfigRequest>,
) -> Result<Json<serde_json::Value>, (StatusCode, Json<serde_json::Value>)> {
    reject_managed_provider("MICHI_LASTFM_TOKEN")?;
    let trimmed = input.token.trim();
    if trimmed.is_empty() {
        return Err((
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({
                "error": { "code": "VALIDATION_ERROR", "message": "Session token cannot be empty" }
            })),
        ));
    }

    // Persist token in config.json and enable scrobbling
    let lock = state.get_module_transition_lock(CONFIG_WRITE_LOCK).await;
    let _guard = lock.lock().await;
    reject_managed_provider("MICHI_LASTFM_TOKEN")?;
    let mut cfg = read_config_snapshot(&state.config)?;
    cfg.lastfm_token = Some(trimmed.to_string());
    cfg.scrobble_enabled = true;
    persist_config_snapshot(&cfg)?;

    Ok(Json(serde_json::json!({
        "status": "configured",
        "provider": "lastfm",
    })))
}

pub async fn disconnect_listenbrainz_handler(
    State(state): State<AppState>,
) -> Result<Json<serde_json::Value>, (StatusCode, Json<serde_json::Value>)> {
    if std::env::var("MICHI_LISTENBRAINZ_TOKEN")
        .map(|t| !t.trim().is_empty())
        .unwrap_or(false)
    {
        return Err((
            StatusCode::CONFLICT,
            Json(serde_json::json!({
                "error": { "code": "ENV_OVERRIDE", "message": "ListenBrainz token is managed by environment variable MICHI_LISTENBRAINZ_TOKEN" }
            })),
        ));
    }

    let lock = state.get_module_transition_lock(CONFIG_WRITE_LOCK).await;
    let _guard = lock.lock().await;
    let mut cfg = read_config_snapshot(&state.config)?;
    cfg.listenbrainz_token = None;
    persist_config_snapshot(&cfg)?;

    Ok(Json(serde_json::json!({
        "status": "disconnected",
        "provider": "listenbrainz",
    })))
}

pub async fn test_listenbrainz_handler(
    State(state): State<AppState>,
) -> Result<Json<serde_json::Value>, (StatusCode, Json<serde_json::Value>)> {
    let live = live_scrobble_config(&state);
    let token = live.as_ref().and_then(|c| c.listenbrainz.as_ref());

    let token = match token {
        Some(t) if !t.trim().is_empty() => t.trim(),
        _ => {
            return Err((
                StatusCode::BAD_REQUEST,
                Json(serde_json::json!({
                    "error": { "code": "NOT_CONFIGURED", "message": "ListenBrainz token is not configured" }
                })),
            ));
        }
    };

    let is_valid = validate_listenbrainz_token(token).await.map_err(|e| {
        (
            StatusCode::BAD_GATEWAY,
            Json(serde_json::json!({
                "error": { "code": "UPSTREAM_ERROR", "message": e }
            })),
        )
    })?;

    if !is_valid {
        return Err((
            StatusCode::UNAUTHORIZED,
            Json(serde_json::json!({
                "error": { "code": "INVALID_TOKEN", "message": "ListenBrainz token validation rejected by upstream service" }
            })),
        ));
    }

    Ok(Json(serde_json::json!({
        "status": "ok",
        "provider": "listenbrainz",
        "valid": true,
    })))
}

pub async fn disconnect_lastfm_handler(
    State(state): State<AppState>,
) -> Result<Json<serde_json::Value>, (StatusCode, Json<serde_json::Value>)> {
    if std::env::var("MICHI_LASTFM_TOKEN")
        .map(|t| !t.trim().is_empty())
        .unwrap_or(false)
    {
        return Err((
            StatusCode::CONFLICT,
            Json(serde_json::json!({
                "error": { "code": "ENV_OVERRIDE", "message": "Last.fm session key is managed by environment variable MICHI_LASTFM_TOKEN" }
            })),
        ));
    }

    let lock = state.get_module_transition_lock(CONFIG_WRITE_LOCK).await;
    let _guard = lock.lock().await;
    let mut cfg = read_config_snapshot(&state.config)?;
    cfg.lastfm_token = None;
    persist_config_snapshot(&cfg)?;

    Ok(Json(serde_json::json!({
        "status": "disconnected",
        "provider": "lastfm",
    })))
}

pub async fn test_lastfm_handler(
    State(state): State<AppState>,
) -> Result<Json<serde_json::Value>, (StatusCode, Json<serde_json::Value>)> {
    let live = live_scrobble_config(&state);
    let token = live.as_ref().and_then(|c| c.lastfm.as_ref());

    let token = match token {
        Some(t) if !t.trim().is_empty() => t.trim(),
        _ => {
            return Err((
                StatusCode::BAD_REQUEST,
                Json(serde_json::json!({
                    "error": { "code": "NOT_CONFIGURED", "message": "Last.fm session key is not configured" }
                })),
            ));
        }
    };

    let api_key = match std::env::var("MICHI_LASTFM_API_KEY") {
        Ok(k) if !k.trim().is_empty() => k,
        _ => {
            return Err((
                StatusCode::BAD_REQUEST,
                Json(serde_json::json!({
                    "error": { "code": "NOT_CONFIGURED", "message": "MICHI_LASTFM_API_KEY is not configured" }
                })),
            ));
        }
    };

    let shared_secret = match std::env::var("MICHI_LASTFM_SHARED_SECRET") {
        Ok(s) if !s.trim().is_empty() => s,
        _ => {
            return Err((
                StatusCode::BAD_REQUEST,
                Json(serde_json::json!({
                    "error": { "code": "NOT_CONFIGURED", "message": "MICHI_LASTFM_SHARED_SECRET is not configured" }
                })),
            ));
        }
    };

    let mut params_vec: Vec<(&str, &str)> = vec![
        ("method", "user.getInfo"),
        ("api_key", &api_key),
        ("sk", token),
    ];
    let api_sig = calculate_lastfm_signature(&params_vec, &shared_secret);
    params_vec.push(("api_sig", &api_sig));
    params_vec.push(("format", "json"));

    let client = reqwest::Client::new();
    let url = lastfm_api_base_url();
    let resp = client
        .get(&url)
        .query(&params_vec)
        .send()
        .await
        .map_err(|e| {
            (
                StatusCode::BAD_GATEWAY,
                Json(serde_json::json!({
                    "error": { "code": "UPSTREAM_ERROR", "message": format!("Last.fm test request failed: {e}") }
                })),
            )
        })?;

    if !resp.status().is_success() {
        let err_text = resp.text().await.unwrap_or_default();
        return Err((
            StatusCode::BAD_GATEWAY,
            Json(serde_json::json!({
                "error": { "code": "UPSTREAM_ERROR", "message": err_text }
            })),
        ));
    }

    let body_str = resp.text().await.unwrap_or_default();
    if body_str.contains("\"error\"") {
        return Err((
            StatusCode::UNAUTHORIZED,
            Json(serde_json::json!({
                "error": { "code": "INVALID_TOKEN", "message": body_str }
            })),
        ));
    }

    Ok(Json(serde_json::json!({
        "status": "ok",
        "provider": "lastfm",
        "valid": true,
    })))
}

pub fn scrobble_router() -> axum::Router<AppState> {
    use axum::routing::{get, post};
    axum::Router::new()
        .route(
            "/api/v1/integrations/scrobbling",
            get(get_scrobble_status_handler),
        )
        .route(
            "/api/v1/integrations/listenbrainz",
            post(set_listenbrainz_handler).delete(disconnect_listenbrainz_handler),
        )
        .route(
            "/api/v1/integrations/listenbrainz/test",
            post(test_listenbrainz_handler),
        )
        .route(
            "/api/v1/integrations/lastfm",
            post(set_lastfm_handler).delete(disconnect_lastfm_handler),
        )
        .route(
            "/api/v1/integrations/lastfm/test",
            post(test_lastfm_handler),
        )
}
