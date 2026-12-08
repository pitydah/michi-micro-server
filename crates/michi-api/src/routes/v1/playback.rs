use axum::{
    extract::{Path, State},
    http::StatusCode,
    Json,
};
use michi_core::Track;
use michi_playback::{PlaybackLifecycle, RepeatMode, TrackResolver};
use serde::{Deserialize, Serialize};
use tracing::info;
use uuid::Uuid;

use crate::output::{resolve_output, PlaybackOutputSelection};
use crate::playback_queue::{
    extract_and_validate_idempotency_key, get_active_queue_readonly, get_or_create_active_queue,
    validate_and_load_tracks, IdempotencyBeginOutcome,
};
use crate::AppState;

pub use crate::scrobble::{
    calculate_lastfm_signature, record_play_handler, validate_listenbrainz_token,
};
pub use get_playback_session_handler as playback_session_get_handler;
pub use restore_playback_state_handler as playback_session_restore_handler;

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

fn playback_error_status(e: &michi_playback::PlaybackError) -> StatusCode {
    match e {
        michi_playback::PlaybackError::NoOutputSelected => StatusCode::CONFLICT,
        michi_playback::PlaybackError::TrackNotFound(_)
        | michi_playback::PlaybackError::OutputNotFound(_) => StatusCode::NOT_FOUND,
        michi_playback::PlaybackError::InvalidSeek(_)
        | michi_playback::PlaybackError::InvalidVolume(_)
        | michi_playback::PlaybackError::QueueIndexInvalid(_) => StatusCode::BAD_REQUEST,
        _ => StatusCode::INTERNAL_SERVER_ERROR,
    }
}

pub async fn playback_state_handler(
    State(state): State<AppState>,
) -> Result<Json<serde_json::Value>, (StatusCode, Json<serde_json::Value>)> {
    if state.disabled_modules.read().await.contains("playback") {
        return Err(v1_error(
            StatusCode::SERVICE_UNAVAILABLE,
            "MODULE_DISABLED",
            "playback module is disabled",
        ));
    }
    // R17-08: Shared read barrier ensures playback state snapshot (track/lifecycle/current_item_id/
    // queue_id/queue_version) is coherent with concurrent queue mutations.
    let _queue_read_guard = state.queue_coordinator.read_lock().await;
    let snap = state.playback_engine.snapshot().await.map_err(|e| {
        v1_error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "ENGINE_ERROR",
            &e.to_string(),
        )
    })?;

    // Functional truth (R15-11): state and playing are STRICTLY derived from engine lifecycle.
    // Never collapse stopped/preparing/ended/failed into paused.
    let is_playing = matches!(
        snap.lifecycle,
        PlaybackLifecycle::AudioFlowing | PlaybackLifecycle::Playing
    );
    let state_str = match snap.lifecycle {
        PlaybackLifecycle::AudioFlowing | PlaybackLifecycle::Playing => "playing",
        PlaybackLifecycle::Preparing | PlaybackLifecycle::Buffering => "preparing",
        PlaybackLifecycle::Paused => "paused",
        PlaybackLifecycle::Idle | PlaybackLifecycle::Stopping | PlaybackLifecycle::Stopped => {
            "stopped"
        }
        PlaybackLifecycle::Ended => "ended",
        PlaybackLifecycle::Failed => "error",
    };

    let track_id = snap.track_id;
    let position_ms = if snap.lifecycle == PlaybackLifecycle::Stopped
        || snap.lifecycle == PlaybackLifecycle::Ended
    {
        0
    } else {
        snap.position_ms
    };

    let current_track_model = if let Some(tid) = track_id {
        match michi_db::get_track(&state.db, &tid).await {
            Ok(opt) => opt,
            Err(e) => {
                return Err(v1_error(
                    StatusCode::INTERNAL_SERVER_ERROR,
                    "DATABASE_ERROR",
                    &e.to_string(),
                ));
            }
        }
    } else {
        None
    };

    let current_track = current_track_model.as_ref().map(|t| {
        serde_json::json!({
            "id": t.id,
            "title": t.title,
            "artist": t.artist,
            "album": t.album,
            "album_artist": t.album_artist,
            "duration_ms": t.duration_ms,
            "format": t.format,
            "sample_rate": t.sample_rate,
            "bit_depth": t.bit_depth,
            "channels": t.channels,
            "artwork_id": t.artwork_id,
            "cover_id": t.artwork_id,
            "genre": t.genre,
            "year": t.year,
            "track_number": t.track_number,
            "disc_number": t.disc_number,
            "stream_url": format!("/api/v1/stream/{}", t.id),
            // MSH05 / V22: Additive Signal Truth nested inside `current_track` (schema-legal under
            // frozen `playback-state.schema.json` which enforces top-level `additionalProperties: false`).
            "signal_truth": {
                "source_format": t.format.as_str(),
                "source_sample_rate": t.sample_rate,
                "source_bit_depth": t.bit_depth,
                "source_channels": t.channels,
                "output_selected": snap.output.is_some(),
                "output_active": is_playing && snap.output.is_some(),
                "sinks_count": snap.sinks.len(),
                "transcoding_active": false,
            },
        })
    });

    // MSH05 / V20: Strictly read-only active queue lookup (never INSERT into queues on GET).
    let active_queue_id = get_active_queue_readonly(&state.db).await.ok().flatten();
    let (current_index, current_item_id) =
        if let (Some(qid), Some(cur_tid)) = (active_queue_id, track_id) {
            let items_rows = sqlx::query_as::<_, (String, String)>(
                "SELECT id, track_id FROM queue_items WHERE queue_id = ? ORDER BY position ASC",
            )
            .bind(qid.to_string())
            .fetch_all(&state.db)
            .await
            .unwrap_or_default();
            let cur_tid_str = cur_tid.to_string();
            let resolved_idx = snap
                .queue_index
                .filter(|&idx| {
                    items_rows
                        .get(idx)
                        .map(|(_, tid)| tid == &cur_tid_str)
                        .unwrap_or(false)
                })
                .or_else(|| items_rows.iter().position(|(_, tid)| tid == &cur_tid_str));
            let item_id = resolved_idx
                .and_then(|idx| items_rows.get(idx))
                .map(|(id, _)| id.clone());
            (resolved_idx.map(|i| i as u32), item_id)
        } else {
            (None, None)
        };

    Ok(Json(serde_json::json!({
        "state": state_str,
        "lifecycle": snap.lifecycle,
        "generation_id": snap.generation_id,
        "server_boot_id": state.queue_coordinator.server_boot_id(),
        "queue_id": active_queue_id.map(|id| id.to_string()).unwrap_or_default(),
        "queue_version": state.queue_coordinator.version(),
        "current_index": current_index,
        "current_item_id": current_item_id,
        "playing": is_playing,
        "track_id": track_id,
        "current_track": current_track,
        "position_ms": position_ms,
        "duration_ms": snap.duration_ms.or_else(|| current_track.as_ref().and_then(|t| t.get("duration_ms")).and_then(|v| v.as_u64())),
        "volume": snap.volume,
        "muted": snap.muted,
        "previous_volume": snap.previous_volume,
        "shuffle": snap.shuffle,
        "repeat": snap.repeat.as_str(),
        "output": snap.output,
        "sinks": snap.sinks,
        "track_bytes_decoded": snap.track_bytes_decoded,
        "track_pcm_timeline_bytes": snap.track_pcm_timeline_bytes,
        "network_bytes_sent_total": snap.network_bytes_sent_total,
        "bytes_decoded": snap.bytes_decoded,
        "bytes_delivered": snap.bytes_delivered,
        "output_health": snap.output_health,
        "last_error": snap.last_error,
        "restored": false,
        "updated_at": snap.updated_at,
    })))
}

pub async fn get_playback_output_handler(
    State(state): State<AppState>,
) -> Result<Json<serde_json::Value>, (StatusCode, Json<serde_json::Value>)> {
    let selection = state.playback_output_selection.read().await.clone();
    Ok(Json(serde_json::json!({
        "output": selection,
    })))
}

pub async fn set_playback_output_handler(
    State(state): State<AppState>,
    Json(selection): Json<PlaybackOutputSelection>,
) -> Result<Json<serde_json::Value>, (StatusCode, Json<serde_json::Value>)> {
    if state.disabled_modules.read().await.contains("playback") {
        return Err(v1_error(
            StatusCode::SERVICE_UNAVAILABLE,
            "MODULE_DISABLED",
            "playback module is disabled",
        ));
    }
    match resolve_output(&selection, &state).await {
        Ok(plan) => {
            *state.playback_output_selection.write().await = Some(selection.clone());
            Ok(Json(serde_json::json!({
                "status": "output_selected",
                "output": selection,
                "description": plan.description,
            })))
        }
        Err(e) => Err(v1_error(
            StatusCode::BAD_REQUEST,
            e.error_code(),
            &e.to_string(),
        )),
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PlaybackRepeatMode {
    Off,
    One,
    All,
}

impl PlaybackRepeatMode {
    pub fn to_engine_repeat(&self) -> RepeatMode {
        match self {
            PlaybackRepeatMode::Off => RepeatMode::Off,
            PlaybackRepeatMode::One => RepeatMode::One,
            PlaybackRepeatMode::All => RepeatMode::All,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum PlaybackControlValue {
    Integer(u64),
    SignedInteger(i64),
    Float(f64),
    Boolean(bool),
    Repeat(PlaybackRepeatMode),
    Text(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlaybackControlError {
    pub code: michi_link::MichiLinkErrorCode,
    pub message: String,
}

impl PlaybackControlError {
    pub fn invalid_request(message: impl Into<String>) -> Self {
        Self {
            code: michi_link::MichiLinkErrorCode::InvalidRequest,
            message: message.into(),
        }
    }
}

/// Parses a strict integer JSON value in `[0, 100]` without lossy `as` casts.
fn parse_strict_volume_json_number(val: &serde_json::Value) -> Result<u8, PlaybackControlError> {
    let n = val.as_u64().ok_or_else(|| {
        PlaybackControlError::invalid_request("volume must be an integer between 0 and 100")
    })?;
    let v = u8::try_from(n).map_err(|_| {
        PlaybackControlError::invalid_request("volume must be an integer between 0 and 100")
    })?;
    if v > 100 {
        return Err(PlaybackControlError::invalid_request(
            "volume must be an integer between 0 and 100",
        ));
    }
    Ok(v)
}

/// Parses a legacy `value` field for `set_volume`: accepts strict non-negative integer
/// or strict ASCII decimal string (e.g. `"0"`, `"75"`, `"100"`) in `[0, 100]`.
fn parse_legacy_volume_value(val: &PlaybackControlValue) -> Result<u8, PlaybackControlError> {
    match val {
        PlaybackControlValue::Integer(n) => {
            let v = u8::try_from(*n).map_err(|_| {
                PlaybackControlError::invalid_request("volume must be an integer between 0 and 100")
            })?;
            if v > 100 {
                return Err(PlaybackControlError::invalid_request(
                    "volume must be an integer between 0 and 100",
                ));
            }
            Ok(v)
        }
        PlaybackControlValue::Text(raw) => {
            if raw.is_empty()
                || !raw.bytes().all(|b| b.is_ascii_digit())
                || (raw.len() > 1 && raw.starts_with('0'))
            {
                return Err(PlaybackControlError::invalid_request(
                    "volume must be an integer between 0 and 100",
                ));
            }
            let v = raw.parse::<u8>().map_err(|_| {
                PlaybackControlError::invalid_request("volume must be an integer between 0 and 100")
            })?;
            if v > 100 {
                return Err(PlaybackControlError::invalid_request(
                    "volume must be an integer between 0 and 100",
                ));
            }
            Ok(v)
        }
        PlaybackControlValue::SignedInteger(_)
        | PlaybackControlValue::Float(_)
        | PlaybackControlValue::Boolean(_)
        | PlaybackControlValue::Repeat(_) => Err(PlaybackControlError::invalid_request(
            "volume must be an integer between 0 and 100",
        )),
    }
}

/// Canonical normalizer for `set_volume`.
///
/// - Canonical field: `volume` (JSON integer `0..=100`).
/// - Legacy compatibility field: `value` (JSON integer `0..=100` or strict ASCII decimal string `"0"`..=`"100"`).
/// - Never invents a fallback default (e.g., 80) on missing or invalid input.
/// - If both `volume` and `value` are provided (non-null), both must be valid and equal.
pub fn parse_requested_volume(
    volume: Option<&serde_json::Value>,
    value: Option<&PlaybackControlValue>,
) -> Result<u8, PlaybackControlError> {
    let parsed_canonical = match volume {
        Some(v) if !v.is_null() => Some(parse_strict_volume_json_number(v)?),
        _ => None,
    };
    let parsed_legacy = match value {
        Some(v) => Some(parse_legacy_volume_value(v)?),
        None => None,
    };

    match (parsed_canonical, parsed_legacy) {
        (Some(a), Some(b)) => {
            if a != b {
                return Err(PlaybackControlError::invalid_request(
                    "conflicting volume and value fields in set_volume request",
                ));
            }
            Ok(a)
        }
        (Some(v), None) | (None, Some(v)) => Ok(v),
        (None, None) => Err(PlaybackControlError::invalid_request(
            "volume must be an integer between 0 and 100",
        )),
    }
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PlaybackControlBody {
    pub command: String,
    pub track_id: Option<Uuid>,
    pub position_ms: Option<u64>,
    pub volume: Option<serde_json::Value>,
    pub enabled: Option<bool>,
    pub mode: Option<String>,
    pub value: Option<PlaybackControlValue>,
    #[serde(default)]
    pub operation_id: Option<String>,
}

fn hash_playback_control_payload(body: &PlaybackControlBody) -> String {
    use sha2::{Digest, Sha256};
    let canonical = serde_json::json!({
        "command": body.command,
        "track_id": body.track_id,
        "position_ms": body.position_ms,
        "volume": body.volume,
        "enabled": body.enabled,
        "mode": body.mode,
        "value": body.value,
    });
    hex::encode(Sha256::digest(
        serde_json::to_vec(&canonical).unwrap_or_default(),
    ))
}

pub async fn playback_control_handler(
    State(state): State<AppState>,
    headers: axum::http::HeaderMap,
    principal: Option<axum::extract::Extension<crate::access::AuthenticatedPrincipal>>,
    Json(body): Json<PlaybackControlBody>,
) -> Result<Json<serde_json::Value>, (StatusCode, Json<serde_json::Value>)> {
    if state.disabled_modules.read().await.contains("playback") {
        return Err(v1_error(
            StatusCode::SERVICE_UNAVAILABLE,
            "MODULE_DISABLED",
            "playback module is disabled",
        ));
    }

    // R3-B02 mutation fence: re-validate live DB ACL & revocation before any command execution or replay
    let verified_principal = if let Some(axum::extract::Extension(ref p)) = principal {
        Some(
            crate::auth::revalidate_principal_at_mutation_boundary(
                &state,
                p,
                crate::access::AccessScope::PlaybackControl,
            )
            .await?,
        )
    } else {
        None
    };

    // R3-A01: Strict Idempotency-Key / operation_id validation (never silently degrades to non-idempotent)
    let op_id = extract_and_validate_idempotency_key(&headers, body.operation_id.as_deref())?;
    let server_identity = state.identity.michi_id().to_string();

    let mut idemp_guard = if let Some(ref key) = op_id {
        let Some(ref p) = verified_principal else {
            return Err(v1_error(
                StatusCode::UNAUTHORIZED,
                "AUTH_REQUIRED",
                "idempotent playback control requires an authenticated principal",
            ));
        };
        let payload_hash = hash_playback_control_payload(&body);
        match state
            .queue_coordinator
            .begin_idempotent_operation(
                &state.db,
                &p.principal_id,
                &server_identity,
                "playback.control",
                key,
                &payload_hash,
            )
            .await?
        {
            IdempotencyBeginOutcome::Replay(st, val) => {
                if st.is_success() {
                    return Ok(Json(val));
                }
                return Err((st, Json(val)));
            }
            IdempotencyBeginOutcome::Acquired(guard) => Some(guard),
        }
    } else {
        None
    };

    if let Some(ref mut g) = idemp_guard {
        g.mark_mutation_started();
    }

    let res = playback_control_execute(&state, body).await;

    match res {
        Ok(Json(mut val)) => {
            if let (Some(key), Some(guard)) = (op_id, idemp_guard) {
                if let Some(obj) = val.as_object_mut() {
                    obj.insert("operation_id".to_string(), serde_json::json!(key));
                    obj.insert("idempotent_replay".to_string(), serde_json::json!(false));
                }
                guard.commit("APPLIED", StatusCode::OK, &val).await;
            }
            Ok(Json(val))
        }
        Err((st, Json(err_val))) => {
            if let Some(guard) = idemp_guard {
                guard.commit("REJECTED", st, &err_val).await;
            }
            Err((st, Json(err_val)))
        }
    }
}

async fn playback_control_execute(
    state: &AppState,
    body: PlaybackControlBody,
) -> Result<Json<serde_json::Value>, (StatusCode, Json<serde_json::Value>)> {
    let cmd = body.command.as_str();
    const VALID_COMMANDS: &[&str] = &[
        "play",
        "pause",
        "resume",
        "toggle",
        "stop",
        "next",
        "previous",
        "seek",
        "set_volume",
        "mute",
        "unmute",
        "shuffle",
        "repeat",
    ];

    if !VALID_COMMANDS.contains(&cmd) {
        return Err(v1_error_code(
            StatusCode::BAD_REQUEST,
            michi_link::MichiLinkErrorCode::InvalidRequest,
            &format!("unknown playback command '{cmd}'"),
        ));
    }

    let has_non_null_volume = body.volume.as_ref().is_some_and(|v| !v.is_null());
    // Mobile PlaybackControlRequestDto serializes `value: ""` on no-arg commands; tolerate empty string
    // while strictly rejecting non-empty/typed values on commands that take no value parameter.
    let has_non_empty_value = match &body.value {
        None => false,
        Some(PlaybackControlValue::Text(s)) => !s.is_empty(),
        Some(_) => true,
    };

    let res = match cmd {
        "resume" => {
            if body.track_id.is_some()
                || body.position_ms.is_some()
                || has_non_null_volume
                || body.enabled.is_some()
                || body.mode.is_some()
                || has_non_empty_value
            {
                return Err(v1_error_code(
                    StatusCode::BAD_REQUEST,
                    michi_link::MichiLinkErrorCode::InvalidRequest,
                    "resume does not accept parameters",
                ));
            }
            state
                .playback_engine
                .resume()
                .await
                .map_err(|e| v1_error(playback_error_status(&e), e.error_code(), &e.to_string()))?;
            Ok(Json(serde_json::json!({
                "status": "accepted",
                "lifecycle": "preparing",
            })))
        }
        "play" => {
            if has_non_null_volume
                || body.enabled.is_some()
                || body.mode.is_some()
                || has_non_empty_value
            {
                return Err(v1_error_code(
                    StatusCode::BAD_REQUEST,
                    michi_link::MichiLinkErrorCode::InvalidRequest,
                    "play only accepts optional track_id and position_ms",
                ));
            }
            let _queue_guard = state.queue_coordinator.lock().await;
            state.queue_coordinator.ensure_coherent()?;
            let snap = state.playback_engine.snapshot().await.map_err(|e| {
                v1_error(
                    StatusCode::INTERNAL_SERVER_ERROR,
                    "ENGINE_ERROR",
                    &e.to_string(),
                )
            })?;

            if body.track_id.is_none() && snap.lifecycle == PlaybackLifecycle::Paused {
                state.playback_engine.resume().await.map_err(|e| {
                    let status = match e {
                        michi_playback::PlaybackError::NoOutputSelected => StatusCode::CONFLICT,
                        _ => StatusCode::INTERNAL_SERVER_ERROR,
                    };
                    v1_error(status, e.error_code(), &e.to_string())
                })?;
                return Ok(Json(serde_json::json!({
                    "status": "accepted",
                    "lifecycle": "preparing",
                })));
            }

            let active_queue_id = crate::playback_queue::get_or_create_active_queue(&state.db)
                .await
                .map_err(|e| {
                    v1_error(
                        StatusCode::INTERNAL_SERVER_ERROR,
                        "DATABASE_ERROR",
                        &e.to_string(),
                    )
                })?;
            let first_queue_track = {
                let row = sqlx::query_scalar::<_, String>(
                    "SELECT track_id FROM queue_items WHERE queue_id = ? ORDER BY position ASC LIMIT 1"
                )
                .bind(active_queue_id.to_string())
                .fetch_optional(&state.db)
                .await
                .map_err(|e| v1_error(StatusCode::INTERNAL_SERVER_ERROR, "DATABASE_ERROR", &e.to_string()))?;

                match row {
                    Some(raw) => Some(Uuid::parse_str(&raw).map_err(|e| {
                        v1_error(
                            StatusCode::INTERNAL_SERVER_ERROR,
                            "DATABASE_INVARIANT_VIOLATION",
                            &format!("invalid persisted queue track UUID '{raw}': {e}"),
                        )
                    })?),
                    None => None,
                }
            };

            let track_id = match body.track_id.or(first_queue_track) {
                Some(id) => id,
                None => {
                    return Err(v1_error_code(
                        StatusCode::BAD_REQUEST,
                        michi_link::MichiLinkErrorCode::InvalidRequest,
                        "no track_id specified and queue is empty",
                    ));
                }
            };

            let tracks =
                validate_and_load_tracks(&state.db, &[track_id], &state.config.music_paths).await?;
            let track = tracks.into_iter().next().expect("validated above");

            let selection = state
                .playback_output_selection
                .read()
                .await
                .clone()
                .ok_or_else(|| {
                    v1_error(
                        StatusCode::CONFLICT,
                        "NO_OUTPUT_SELECTED",
                        "no playback output target selected; select an output first",
                    )
                })?;

            let plan = resolve_output(&selection, state)
                .await
                .map_err(|e| v1_error(StatusCode::BAD_GATEWAY, e.error_code(), &e.to_string()))?;

            let pos_ms = body.position_ms.unwrap_or(0);
            state
                .playback_engine
                .play(track, plan.sinks, plan.description, pos_ms)
                .await
                .map_err(|e| {
                    v1_error(
                        StatusCode::INTERNAL_SERVER_ERROR,
                        e.error_code(),
                        &e.to_string(),
                    )
                })?;

            Ok(Json(serde_json::json!({
                "status": "accepted",
                "lifecycle": "preparing",
            })))
        }
        "pause" => {
            if body.track_id.is_some()
                || body.position_ms.is_some()
                || has_non_null_volume
                || body.enabled.is_some()
                || body.mode.is_some()
                || has_non_empty_value
            {
                return Err(v1_error_code(
                    StatusCode::BAD_REQUEST,
                    michi_link::MichiLinkErrorCode::InvalidRequest,
                    "pause does not accept parameters",
                ));
            }
            state.playback_engine.pause().await.map_err(|e| {
                v1_error(
                    StatusCode::INTERNAL_SERVER_ERROR,
                    e.error_code(),
                    &e.to_string(),
                )
            })?;

            Ok(Json(serde_json::json!({
                "status": "accepted",
                "lifecycle": "paused",
            })))
        }
        "toggle" => {
            if body.track_id.is_some()
                || body.position_ms.is_some()
                || has_non_null_volume
                || body.enabled.is_some()
                || body.mode.is_some()
                || has_non_empty_value
            {
                return Err(v1_error_code(
                    StatusCode::BAD_REQUEST,
                    michi_link::MichiLinkErrorCode::InvalidRequest,
                    "toggle does not accept parameters",
                ));
            }
            let snap = state.playback_engine.snapshot().await.map_err(|e| {
                v1_error(
                    StatusCode::INTERNAL_SERVER_ERROR,
                    "ENGINE_ERROR",
                    &e.to_string(),
                )
            })?;

            if snap.is_playing() {
                state.playback_engine.pause().await.map_err(|e| {
                    v1_error(playback_error_status(&e), e.error_code(), &e.to_string())
                })?;
                Ok(Json(serde_json::json!({
                    "status": "accepted",
                    "lifecycle": "paused",
                })))
            } else {
                state.playback_engine.resume().await.map_err(|e| {
                    v1_error(playback_error_status(&e), e.error_code(), &e.to_string())
                })?;
                Ok(Json(serde_json::json!({
                    "status": "accepted",
                    "lifecycle": "preparing",
                })))
            }
        }
        "stop" => {
            if body.track_id.is_some()
                || body.position_ms.is_some()
                || has_non_null_volume
                || body.enabled.is_some()
                || body.mode.is_some()
                || has_non_empty_value
            {
                return Err(v1_error_code(
                    StatusCode::BAD_REQUEST,
                    michi_link::MichiLinkErrorCode::InvalidRequest,
                    "stop does not accept parameters",
                ));
            }
            let _queue_guard = state.queue_coordinator.lock().await;
            state
                .playback_engine
                .stop()
                .await
                .map_err(|e| v1_error(playback_error_status(&e), e.error_code(), &e.to_string()))?;

            Ok(Json(serde_json::json!({
                "status": "accepted",
                "lifecycle": "stopped",
            })))
        }
        "seek" => {
            if body.track_id.is_some()
                || has_non_null_volume
                || body.enabled.is_some()
                || body.mode.is_some()
            {
                return Err(v1_error_code(
                    StatusCode::BAD_REQUEST,
                    michi_link::MichiLinkErrorCode::InvalidRequest,
                    "seek only accepts position_ms or legacy integer value",
                ));
            }
            let legacy_ms = match body.value {
                Some(PlaybackControlValue::Integer(ms)) => Some(ms),
                Some(_) => {
                    return Err(v1_error_code(
                        StatusCode::BAD_REQUEST,
                        michi_link::MichiLinkErrorCode::InvalidRequest,
                        "seek value must be a non-negative integer",
                    ));
                }
                None => None,
            };
            let pos_ms = match (body.position_ms, legacy_ms) {
                (Some(a), Some(b)) => {
                    if a != b {
                        return Err(v1_error(
                            StatusCode::BAD_REQUEST,
                            "CONFLICTING_SELECTORS",
                            "conflicting position_ms and value in seek request",
                        ));
                    }
                    a
                }
                (Some(ms), None) | (None, Some(ms)) => ms,
                (None, None) => {
                    return Err(v1_error_code(
                        StatusCode::BAD_REQUEST,
                        michi_link::MichiLinkErrorCode::InvalidRequest,
                        "position_ms or integer value is required for seek",
                    ));
                }
            };

            state.playback_engine.seek(pos_ms).await.map_err(|e| {
                v1_error(
                    StatusCode::INTERNAL_SERVER_ERROR,
                    e.error_code(),
                    &e.to_string(),
                )
            })?;

            Ok(Json(serde_json::json!({
                "status": "accepted",
                "position_ms": pos_ms,
            })))
        }
        "next" => {
            if body.track_id.is_some()
                || body.position_ms.is_some()
                || has_non_null_volume
                || body.enabled.is_some()
                || body.mode.is_some()
                || has_non_empty_value
            {
                return Err(v1_error_code(
                    StatusCode::BAD_REQUEST,
                    michi_link::MichiLinkErrorCode::InvalidRequest,
                    "next does not accept parameters",
                ));
            }
            let _queue_guard = state.queue_coordinator.lock().await;
            state.queue_coordinator.ensure_coherent()?;
            state.playback_engine.next().await.map_err(|e| {
                v1_error(
                    StatusCode::INTERNAL_SERVER_ERROR,
                    e.error_code(),
                    &e.to_string(),
                )
            })?;

            Ok(Json(serde_json::json!({
                "status": "accepted",
            })))
        }
        "previous" => {
            if body.track_id.is_some()
                || body.position_ms.is_some()
                || has_non_null_volume
                || body.enabled.is_some()
                || body.mode.is_some()
                || has_non_empty_value
            {
                return Err(v1_error_code(
                    StatusCode::BAD_REQUEST,
                    michi_link::MichiLinkErrorCode::InvalidRequest,
                    "previous does not accept parameters",
                ));
            }
            let _queue_guard = state.queue_coordinator.lock().await;
            state.queue_coordinator.ensure_coherent()?;
            state.playback_engine.previous().await.map_err(|e| {
                v1_error(
                    StatusCode::INTERNAL_SERVER_ERROR,
                    e.error_code(),
                    &e.to_string(),
                )
            })?;

            Ok(Json(serde_json::json!({
                "status": "accepted",
            })))
        }
        "set_volume" => {
            if body.track_id.is_some()
                || body.position_ms.is_some()
                || body.enabled.is_some()
                || body.mode.is_some()
            {
                return Err(v1_error_code(
                    StatusCode::BAD_REQUEST,
                    michi_link::MichiLinkErrorCode::InvalidRequest,
                    "set_volume only accepts volume or legacy value",
                ));
            }
            let vol = parse_requested_volume(body.volume.as_ref(), body.value.as_ref())
                .map_err(|e| v1_error_code(StatusCode::BAD_REQUEST, e.code, &e.message))?;

            state.playback_engine.set_volume(vol).await.map_err(|e| {
                v1_error(
                    StatusCode::INTERNAL_SERVER_ERROR,
                    e.error_code(),
                    &e.to_string(),
                )
            })?;

            Ok(Json(serde_json::json!({
                "status": "accepted",
                "volume": vol,
                "muted": vol == 0,
            })))
        }
        "mute" => {
            if body.track_id.is_some()
                || body.position_ms.is_some()
                || has_non_null_volume
                || body.enabled.is_some()
                || body.mode.is_some()
                || has_non_empty_value
            {
                return Err(v1_error_code(
                    StatusCode::BAD_REQUEST,
                    michi_link::MichiLinkErrorCode::InvalidRequest,
                    "mute does not accept parameters",
                ));
            }
            let vol = state.playback_engine.mute().await.map_err(|e| {
                v1_error(
                    StatusCode::INTERNAL_SERVER_ERROR,
                    e.error_code(),
                    &e.to_string(),
                )
            })?;
            let snap = state.playback_engine.snapshot().await.ok();

            Ok(Json(serde_json::json!({
                "status": "accepted",
                "volume": vol,
                "muted": true,
                "previous_volume": snap.and_then(|s| s.previous_volume),
            })))
        }
        "unmute" => {
            if body.track_id.is_some()
                || body.position_ms.is_some()
                || has_non_null_volume
                || body.enabled.is_some()
                || body.mode.is_some()
                || has_non_empty_value
            {
                return Err(v1_error_code(
                    StatusCode::BAD_REQUEST,
                    michi_link::MichiLinkErrorCode::InvalidRequest,
                    "unmute does not accept parameters",
                ));
            }
            let restored = state.playback_engine.unmute().await.map_err(|e| {
                v1_error(
                    StatusCode::INTERNAL_SERVER_ERROR,
                    e.error_code(),
                    &e.to_string(),
                )
            })?;

            Ok(Json(serde_json::json!({
                "status": "accepted",
                "volume": restored,
                "muted": false,
            })))
        }
        "shuffle" => {
            if body.track_id.is_some()
                || body.position_ms.is_some()
                || has_non_null_volume
                || body.mode.is_some()
            {
                return Err(v1_error_code(
                    StatusCode::BAD_REQUEST,
                    michi_link::MichiLinkErrorCode::InvalidRequest,
                    "shuffle only accepts enabled or legacy value",
                ));
            }
            let legacy_shuf = match body.value {
                Some(PlaybackControlValue::Boolean(b)) => Some(b),
                Some(PlaybackControlValue::Text(ref s)) => {
                    match s.trim().to_ascii_lowercase().as_str() {
                        "" | "true" | "1" | "on" => Some(true),
                        "false" | "0" | "off" => Some(false),
                        other => {
                            return Err(v1_error(
                                StatusCode::UNPROCESSABLE_ENTITY,
                                "INVALID_REQUEST",
                                &format!("invalid shuffle value '{other}'"),
                            ));
                        }
                    }
                }
                Some(_) => {
                    return Err(v1_error(
                        StatusCode::UNPROCESSABLE_ENTITY,
                        "INVALID_REQUEST",
                        "shuffle value must be boolean",
                    ));
                }
                None => None,
            };
            let shuf = match (body.enabled, legacy_shuf) {
                (Some(a), Some(b)) => {
                    if a != b {
                        return Err(v1_error(
                            StatusCode::BAD_REQUEST,
                            "CONFLICTING_SELECTORS",
                            "conflicting enabled and value fields in shuffle request",
                        ));
                    }
                    a
                }
                (Some(v), None) | (None, Some(v)) => v,
                (None, None) => true,
            };

            let _queue_guard = state.queue_coordinator.lock().await;
            state.queue_coordinator.ensure_coherent()?;
            state.playback_engine.set_shuffle(shuf).await.map_err(|e| {
                v1_error(
                    StatusCode::INTERNAL_SERVER_ERROR,
                    e.error_code(),
                    &e.to_string(),
                )
            })?;
            let queue_version = state.queue_coordinator.bump_version();

            Ok(Json(serde_json::json!({
                "status": "accepted",
                "shuffle_enabled": shuf,
                "enabled": shuf,
                "shuffle": shuf,
                "queue_version": queue_version,
                "server_boot_id": state.queue_coordinator.server_boot_id(),
            })))
        }
        "repeat" => {
            if body.track_id.is_some()
                || body.position_ms.is_some()
                || has_non_null_volume
                || body.enabled.is_some()
            {
                return Err(v1_error_code(
                    StatusCode::BAD_REQUEST,
                    michi_link::MichiLinkErrorCode::InvalidRequest,
                    "repeat only accepts mode or legacy value",
                ));
            }
            let parse_rep_str =
                |s: &str| -> Result<RepeatMode, (StatusCode, Json<serde_json::Value>)> {
                    match s.trim().to_ascii_lowercase().as_str() {
                        "" | "off" | "none" => Ok(RepeatMode::Off),
                        "one" | "track" => Ok(RepeatMode::One),
                        "all" | "queue" => Ok(RepeatMode::All),
                        other => Err(v1_error(
                            StatusCode::UNPROCESSABLE_ENTITY,
                            "INVALID_REQUEST",
                            &format!("invalid repeat mode '{other}'"),
                        )),
                    }
                };
            let canonical_mode = match body.mode.as_deref() {
                Some(s) => Some(parse_rep_str(s)?),
                None => None,
            };
            let legacy_mode = match body.value {
                Some(PlaybackControlValue::Repeat(m)) => Some(m.to_engine_repeat()),
                Some(PlaybackControlValue::Text(ref s)) => Some(parse_rep_str(s)?),
                None => None,
                _ => {
                    return Err(v1_error(
                        StatusCode::UNPROCESSABLE_ENTITY,
                        "INVALID_REQUEST",
                        "invalid repeat mode value",
                    ));
                }
            };
            let rep_mode = match (canonical_mode, legacy_mode) {
                (Some(a), Some(b)) => {
                    if a != b {
                        return Err(v1_error(
                            StatusCode::BAD_REQUEST,
                            "CONFLICTING_SELECTORS",
                            "conflicting mode and value fields in repeat request",
                        ));
                    }
                    a
                }
                (Some(m), None) | (None, Some(m)) => m,
                (None, None) => RepeatMode::Off,
            };

            let _queue_guard = state.queue_coordinator.lock().await;
            state.queue_coordinator.ensure_coherent()?;
            state
                .playback_engine
                .set_repeat(rep_mode)
                .await
                .map_err(|e| {
                    v1_error(
                        StatusCode::INTERNAL_SERVER_ERROR,
                        e.error_code(),
                        &e.to_string(),
                    )
                })?;

            Ok(Json(serde_json::json!({
                "status": "accepted",
                "repeat_mode": rep_mode.as_str(),
                "mode": rep_mode.as_str(),
                "repeat": rep_mode.as_str(),
            })))
        }
        _ => unreachable!(),
    };

    res
}

#[derive(Debug, Deserialize)]
pub struct PlaybackSeekDirectBody {
    pub position_ms: u64,
}

pub async fn playback_seek_handler(
    State(state): State<AppState>,
    Json(body): Json<PlaybackSeekDirectBody>,
) -> Result<Json<serde_json::Value>, (StatusCode, Json<serde_json::Value>)> {
    if state.disabled_modules.read().await.contains("playback") {
        return Err(v1_error(
            StatusCode::SERVICE_UNAVAILABLE,
            "MODULE_DISABLED",
            "playback module is disabled",
        ));
    }
    state
        .playback_engine
        .seek(body.position_ms)
        .await
        .map_err(|e| {
            v1_error(
                StatusCode::INTERNAL_SERVER_ERROR,
                e.error_code(),
                &e.to_string(),
            )
        })?;

    Ok(Json(serde_json::json!({
        "status": "accepted",
        "position_ms": body.position_ms,
    })))
}

#[derive(Debug, Deserialize)]
pub struct PlaybackSessionBody {
    #[serde(default, alias = "queue_state")]
    pub queue: Vec<Uuid>,
    pub current_track_id: Option<Uuid>,
    #[serde(default)]
    pub position_ms: u64,
    #[serde(default)]
    pub playing: bool,
    pub volume: Option<f64>,
    pub source: Option<String>,
    pub resume_policy: Option<String>,
    pub device_id: Option<String>,
    pub repeat_mode: Option<String>,
    pub shuffle: Option<bool>,
}

pub async fn playback_session_handler(
    State(state): State<AppState>,
    Json(body): Json<PlaybackSessionBody>,
) -> Result<Json<serde_json::Value>, (StatusCode, Json<serde_json::Value>)> {
    if state.disabled_modules.read().await.contains("playback") {
        return Err(v1_error(
            StatusCode::SERVICE_UNAVAILABLE,
            "MODULE_DISABLED",
            "playback module is disabled",
        ));
    }
    // 1. Validate volume strictly
    if let Some(vol) = body.volume {
        if !vol.is_finite() || !(0.0..=1.0).contains(&vol) {
            return Err(v1_error(
                StatusCode::BAD_REQUEST,
                "INVALID_VOLUME",
                "volume must be a finite number between 0.0 and 1.0",
            ));
        }
    }

    // 2. Validate repeat_mode strictly
    let parsed_repeat = if let Some(ref rep_str) = body.repeat_mode {
        match rep_str.to_lowercase().as_str() {
            "off" => RepeatMode::Off,
            "all" => RepeatMode::All,
            "one" | "track" => RepeatMode::One,
            _ => {
                return Err(v1_error(
                    StatusCode::BAD_REQUEST,
                    "INVALID_REPEAT_MODE",
                    "repeat_mode must be 'off', 'all', or 'one'",
                ));
            }
        }
    } else {
        RepeatMode::Off
    };

    // 3. Validate every track using SqliteTrackResolver (P0-05)
    let runtime_tracks =
        validate_and_load_tracks(&state.db, &body.queue, &state.config.music_paths).await?;

    // 4. Resolve current_track_id and validate it belongs to the queue
    let (current_track_id, current_index) = if let Some(target_id) = body.current_track_id {
        let idx = runtime_tracks
            .iter()
            .position(|t| t.id == target_id)
            .ok_or_else(|| {
                v1_error(
                    StatusCode::BAD_REQUEST,
                    "CURRENT_TRACK_NOT_IN_QUEUE",
                    "current_track_id must belong to the submitted queue",
                )
            })?;
        (Some(target_id), idx)
    } else if let Some(first) = runtime_tracks.first() {
        (Some(first.id), 0)
    } else {
        (None, 0)
    };

    // 5. If playing is requested, validate and resolve output target BEFORE modifying DB
    let output_plan = if body.playing {
        let selection = state
            .playback_output_selection
            .read()
            .await
            .clone()
            .ok_or_else(|| {
                v1_error(
                    StatusCode::CONFLICT,
                    "OUTPUT_REQUIRED",
                    "explicit output target selection required when playing is true",
                )
            })?;

        let plan = resolve_output(&selection, &state)
            .await
            .map_err(|e| v1_error(StatusCode::BAD_GATEWAY, e.error_code(), &e.to_string()))?;

        if runtime_tracks.get(current_index).is_none() {
            return Err(v1_error(
                StatusCode::BAD_REQUEST,
                "NO_TRACK_SELECTED",
                "no current track selected in queue",
            ));
        }

        Some(plan)
    } else {
        None
    };

    // 6. Only after ALL preconditions pass: acquire coordinator lock & begin DB transaction
    let _queue_guard = state.queue_coordinator.lock().await;
    state.queue_coordinator.ensure_coherent()?;

    let session_id = Uuid::new_v4();
    let now = chrono::Utc::now().to_rfc3339();
    let queue_json = serde_json::to_string(&body.queue).unwrap_or_default();

    let queue_id = get_or_create_active_queue(&state.db).await.map_err(|e| {
        v1_error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "DATABASE_ERROR",
            &e.to_string(),
        )
    })?;

    let previous_items = crate::playback_queue::snapshot_queue_items(&state.db, &queue_id).await?;

    let mut tx = state.db.begin_with("BEGIN IMMEDIATE").await.map_err(|e| {
        v1_error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "DATABASE_ERROR",
            &e.to_string(),
        )
    })?;

    sqlx::query("DELETE FROM queue_items WHERE queue_id = ?")
        .bind(queue_id.to_string())
        .execute(&mut *tx)
        .await
        .map_err(|e| {
            v1_error(
                StatusCode::INTERNAL_SERVER_ERROR,
                "DATABASE_ERROR",
                &e.to_string(),
            )
        })?;

    for (i, track_id) in body.queue.iter().enumerate() {
        let item_id = Uuid::new_v4();
        sqlx::query(
            "INSERT INTO queue_items (id, queue_id, track_id, position, added_at) VALUES (?, ?, ?, ?, ?)",
        )
        .bind(item_id.to_string())
        .bind(queue_id.to_string())
        .bind(track_id.to_string())
        .bind(i as i64)
        .bind(&now)
        .execute(&mut *tx)
        .await
        .map_err(|e| {
            v1_error(
                StatusCode::INTERNAL_SERVER_ERROR,
                "DATABASE_ERROR",
                &e.to_string(),
            )
        })?;
    }

    sqlx::query("UPDATE queues SET updated_at = ? WHERE id = ?")
        .bind(&now)
        .bind(queue_id.to_string())
        .execute(&mut *tx)
        .await
        .map_err(|e| {
            v1_error(
                StatusCode::INTERNAL_SERVER_ERROR,
                "DATABASE_ERROR",
                &e.to_string(),
            )
        })?;

    tx.commit().await.map_err(|e| {
        v1_error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "DATABASE_ERROR",
            &e.to_string(),
        )
    })?;

    let parsed_device_id = match body.device_id.as_deref() {
        Some(s) if !s.trim().is_empty() => match Uuid::parse_str(s) {
            Ok(u) => u,
            Err(_) => {
                return Err(v1_error(
                    StatusCode::BAD_REQUEST,
                    "INVALID_DEVICE_ID",
                    &format!("device_id must be a valid UUID, got '{s}'"),
                ));
            }
        },
        _ => Uuid::nil(),
    };

    // 7. Persist PlaybackSession metadata as preparing/not-yet-playing
    let db_session = michi_core::PlaybackSessionDb {
        id: session_id,
        device_id: parsed_device_id,
        queue_id: Some(queue_id),
        queue_state_json: queue_json,
        current_index: current_index as i32,
        current_track_id,
        position_ms: body.position_ms,
        playing: false, // Truth: not playing until engine verifies
        repeat_mode: parsed_repeat.as_str().to_string(),
        shuffle: body.shuffle.unwrap_or(false),
        volume: body.volume.unwrap_or(0.8),
        source: body.source.unwrap_or_else(|| "player".into()),
        resume_policy: body.resume_policy.unwrap_or_else(|| "manual".into()),
        restored: false,
    };

    michi_db::create_playback_session(&state.db, &db_session)
        .await
        .map_err(|e| {
            v1_error_code(
                StatusCode::INTERNAL_SERVER_ERROR,
                michi_link::MichiLinkErrorCode::InternalError,
                &e.to_string(),
            )
        })?;

    // 8. Synchronize PlaybackEngine (with verified compensating rollback on failure)
    if let Err(engine_err) = state
        .playback_engine
        .set_queue(runtime_tracks.clone(), current_index, current_track_id)
        .await
    {
        return Err(crate::playback_queue::restore_queue_items_or_degrade(
            &state,
            &queue_id,
            &previous_items,
            None,
            &engine_err.to_string(),
        )
        .await);
    }
    state.queue_coordinator.bump_version();

    state
        .playback_engine
        .set_repeat(parsed_repeat)
        .await
        .map_err(|e| {
            v1_error(
                StatusCode::INTERNAL_SERVER_ERROR,
                e.error_code(),
                &e.to_string(),
            )
        })?;

    if let Some(shuf) = body.shuffle {
        state.playback_engine.set_shuffle(shuf).await.map_err(|e| {
            v1_error(
                StatusCode::INTERNAL_SERVER_ERROR,
                e.error_code(),
                &e.to_string(),
            )
        })?;
    }

    let vol = (body.volume.unwrap_or(0.8) * 100.0) as u8;
    state.playback_engine.set_volume(vol).await.map_err(|e| {
        v1_error(
            StatusCode::INTERNAL_SERVER_ERROR,
            e.error_code(),
            &e.to_string(),
        )
    })?;

    if let Some(plan) = output_plan {
        let cur_track = runtime_tracks
            .get(current_index)
            .cloned()
            .expect("checked above");
        state
            .playback_engine
            .play(cur_track, plan.sinks, plan.description, body.position_ms)
            .await
            .map_err(|e| {
                v1_error(
                    StatusCode::INTERNAL_SERVER_ERROR,
                    e.error_code(),
                    &e.to_string(),
                )
            })?;
    } else if let Some(cur_track) = runtime_tracks.get(current_index) {
        state
            .playback_engine
            .load_track(cur_track.clone(), body.position_ms)
            .await
            .map_err(|e| {
                v1_error(
                    StatusCode::INTERNAL_SERVER_ERROR,
                    e.error_code(),
                    &e.to_string(),
                )
            })?;
    }

    let snap = state.playback_engine.snapshot().await.map_err(|e| {
        v1_error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "ENGINE_ERROR",
            &e.to_string(),
        )
    })?;

    Ok(Json(serde_json::json!({
        "session_id": session_id,
        "queue_id": queue_id,
        "status": "created",
        "playing": snap.is_playing(),
    })))
}

pub async fn get_playback_session_handler(
    State(state): State<AppState>,
    Path(id): Path<Uuid>,
) -> Result<Json<serde_json::Value>, (StatusCode, Json<serde_json::Value>)> {
    let session = michi_db::get_playback_session(&state.db, &id)
        .await
        .map_err(|e| {
            v1_error_code(
                StatusCode::INTERNAL_SERVER_ERROR,
                michi_link::MichiLinkErrorCode::InternalError,
                &e.to_string(),
            )
        })?
        .ok_or_else(|| {
            v1_error_code(
                StatusCode::NOT_FOUND,
                michi_link::MichiLinkErrorCode::NotFound,
                &format!("playback session {id} not found"),
            )
        })?;

    let queue_items: Vec<serde_json::Value> = if let Some(qid) = session.queue_id {
        michi_db::get_queue_items(&state.db, &qid)
            .await
            .map_err(|e| {
                v1_error(
                    StatusCode::INTERNAL_SERVER_ERROR,
                    "DATABASE_ERROR",
                    &e.to_string(),
                )
            })?
            .into_iter()
            .map(|(tid, pos)| serde_json::json!({ "track_id": tid, "position": pos }))
            .collect()
    } else {
        Vec::new()
    };

    Ok(Json(serde_json::json!({
        "session_id": session.id,
        "device_id": session.device_id,
        "queue_id": session.queue_id,
        "queue_state": session.queue_state_json,
        "queue_items": queue_items,
        "current_index": session.current_index,
        "current_track_id": session.current_track_id,
        "position_ms": session.position_ms,
        "playing": session.playing,
        "repeat_mode": session.repeat_mode,
        "shuffle": session.shuffle,
        "volume": session.volume,
        "source": session.source,
        "resume_policy": session.resume_policy,
        "restored": session.restored,
    })))
}

#[derive(Debug, PartialEq, Eq)]
pub enum RestoreError {
    CurrentTrackMissing { track_id: Uuid },
    InvalidCurrentIndex { index: i32, queue_len: usize },
    EmptyQueue,
}

impl std::fmt::Display for RestoreError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::CurrentTrackMissing { track_id } => {
                write!(
                    f,
                    "persisted current track {track_id} is missing from validated queue"
                )
            }
            Self::InvalidCurrentIndex { index, queue_len } => {
                write!(
                    f,
                    "persisted current index {index} is out of bounds for queue length {queue_len}"
                )
            }
            Self::EmptyQueue => write!(f, "no tracks available in restored queue"),
        }
    }
}

impl std::error::Error for RestoreError {}

pub fn resolve_restore_index(
    tracks: &[Track],
    current_track_id: Option<Uuid>,
    persisted_index: i32,
) -> Result<usize, RestoreError> {
    if tracks.is_empty() {
        return Err(RestoreError::EmptyQueue);
    }
    if let Some(cur_tid) = current_track_id {
        tracks
            .iter()
            .position(|t| t.id == cur_tid)
            .ok_or(RestoreError::CurrentTrackMissing { track_id: cur_tid })
    } else {
        if persisted_index < 0 || (persisted_index as usize) >= tracks.len() {
            return Err(RestoreError::InvalidCurrentIndex {
                index: persisted_index,
                queue_len: tracks.len(),
            });
        }
        Ok(persisted_index as usize)
    }
}

pub async fn restore_playback_state_handler(
    State(state): State<AppState>,
) -> Result<Json<serde_json::Value>, (StatusCode, Json<serde_json::Value>)> {
    if state.disabled_modules.read().await.contains("playback") {
        return Err(v1_error(
            StatusCode::SERVICE_UNAVAILABLE,
            "MODULE_DISABLED",
            "playback module is disabled",
        ));
    }
    let _queue_guard = state.queue_coordinator.lock().await;
    state.queue_coordinator.ensure_coherent()?;

    let latest = michi_db::get_latest_playback_session(&state.db)
        .await
        .map_err(|e| {
            v1_error_code(
                StatusCode::INTERNAL_SERVER_ERROR,
                michi_link::MichiLinkErrorCode::InternalError,
                &e.to_string(),
            )
        })?;

    match latest {
        Some(session) => {
            let mut tracks = Vec::new();
            if let Some(qid) = session.queue_id {
                if let Ok(items) = michi_db::get_queue_items(&state.db, &qid).await {
                    let track_ids: Vec<Uuid> = items.into_iter().map(|(id, _)| id).collect();
                    if let Ok(t) =
                        validate_and_load_tracks(&state.db, &track_ids, &state.config.music_paths)
                            .await
                    {
                        tracks = t;
                    }
                }
            }

            if tracks.is_empty() {
                if let Ok(active_qid) =
                    crate::playback_queue::get_or_create_active_queue(&state.db).await
                {
                    if let Ok(items) = michi_db::get_queue_items(&state.db, &active_qid).await {
                        let track_ids: Vec<Uuid> = items.into_iter().map(|(id, _)| id).collect();
                        if let Ok(t) = validate_and_load_tracks(
                            &state.db,
                            &track_ids,
                            &state.config.music_paths,
                        )
                        .await
                        {
                            tracks = t;
                        }
                    }
                }
            }

            if tracks.is_empty() {
                if let Some(tid) = session.current_track_id {
                    if let Ok(t) =
                        validate_and_load_tracks(&state.db, &[tid], &state.config.music_paths).await
                    {
                        tracks = t;
                    }
                }
            }

            let cur_idx =
                resolve_restore_index(&tracks, session.current_track_id, session.current_index)
                    .map_err(|e| {
                        v1_error(
                            StatusCode::UNPROCESSABLE_ENTITY,
                            "INVALID_RESTORE_STATE",
                            &e.to_string(),
                        )
                    })?;

            state
                .playback_engine
                .set_queue(tracks.clone(), cur_idx, session.current_track_id)
                .await
                .map_err(|e| {
                    v1_error(
                        StatusCode::INTERNAL_SERVER_ERROR,
                        "RUNTIME_SYNC_FAILED",
                        &e.to_string(),
                    )
                })?;
            state.queue_coordinator.bump_version();

            // Restore volume, shuffle, repeat strictly to engine
            let vol_u8 = (session.volume * 100.0).round().clamp(0.0, 100.0) as u8;
            state
                .playback_engine
                .set_volume(vol_u8)
                .await
                .map_err(|e| {
                    v1_error(
                        StatusCode::INTERNAL_SERVER_ERROR,
                        e.error_code(),
                        &e.to_string(),
                    )
                })?;
            state
                .playback_engine
                .set_shuffle(session.shuffle)
                .await
                .map_err(|e| {
                    v1_error(
                        StatusCode::INTERNAL_SERVER_ERROR,
                        e.error_code(),
                        &e.to_string(),
                    )
                })?;
            let rep_mode = match session.repeat_mode.as_str() {
                "one" => RepeatMode::One,
                "all" => RepeatMode::All,
                _ => RepeatMode::Off,
            };
            state
                .playback_engine
                .set_repeat(rep_mode)
                .await
                .map_err(|e| {
                    v1_error(
                        StatusCode::INTERNAL_SERVER_ERROR,
                        e.error_code(),
                        &e.to_string(),
                    )
                })?;

            let effective_pos_ms = if let Some(cur_track) = tracks.get(cur_idx) {
                let pos_ms = cur_track
                    .duration_ms
                    .map(|d| session.position_ms.min(d))
                    .unwrap_or(session.position_ms);
                state
                    .playback_engine
                    .load_track(cur_track.clone(), pos_ms)
                    .await
                    .map_err(|e| {
                        v1_error(
                            StatusCode::INTERNAL_SERVER_ERROR,
                            e.error_code(),
                            &e.to_string(),
                        )
                    })?;
                pos_ms
            } else {
                session.position_ms
            };

            let snap = state.playback_engine.snapshot().await.map_err(|e| {
                v1_error(
                    StatusCode::INTERNAL_SERVER_ERROR,
                    "ENGINE_ERROR",
                    &e.to_string(),
                )
            })?;

            let mut updated = session;
            updated.restored = true;
            michi_db::update_playback_session(&state.db, &updated)
                .await
                .map_err(|e| {
                    v1_error(
                        StatusCode::INTERNAL_SERVER_ERROR,
                        "DATABASE_ERROR",
                        &format!("failed to update restored flag: {e}"),
                    )
                })?;

            Ok(Json(serde_json::json!({
                "restored": true,
                "session_id": updated.id,
                "track_id": snap.track_id,
                "position_ms": effective_pos_ms,
                "playing": false,
                "volume": snap.volume,
                "shuffle": snap.shuffle,
                "repeat": snap.repeat.as_str(),
                "resume_policy": updated.resume_policy,
            })))
        }
        None => Ok(Json(serde_json::json!({
            "restored": false,
            "message": "no saved playback session found",
        }))),
    }
}

pub fn auto_restore_playback_state(
    db: sqlx::SqlitePool,
    _playback_state: std::sync::Arc<tokio::sync::RwLock<michi_sync::PlaybackState>>,
    playback_engine: michi_playback::PlaybackEngineHandle,
    music_paths: Vec<std::path::PathBuf>,
    shutdown: tokio_util::sync::CancellationToken,
) -> tokio::task::JoinHandle<()> {
    tokio::spawn(async move {
        if shutdown.is_cancelled() {
            return;
        }
        let session = tokio::select! {
            _ = shutdown.cancelled() => return,
            res = michi_db::get_latest_playback_session(&db) => match res {
                Ok(Some(session)) => session,
                Ok(None) => return,
                Err(_) => return,
            }
        };
        if let Some(qid) = session.queue_id {
            match michi_db::get_queue_items(&db, &qid).await {
                Ok(items) => {
                    let track_ids: Vec<Uuid> = items.into_iter().map(|(id, _)| id).collect();
                    match validate_and_load_tracks(&db, &track_ids, &music_paths).await {
                        Ok(tracks) => {
                            let cur_idx = match resolve_restore_index(
                                &tracks,
                                session.current_track_id,
                                session.current_index,
                            ) {
                                Ok(idx) => idx,
                                Err(e) => {
                                    tracing::warn!(
                                                "auto-restore: invalid restore state ({e}), skipping auto track selection"
                                            );
                                    return;
                                }
                            };
                            if let Err(e) = playback_engine
                                .set_queue(tracks.clone(), cur_idx, session.current_track_id)
                                .await
                            {
                                tracing::warn!(
                                    "playback restore failed to set queue: session_id={}, error={}",
                                    session.id,
                                    e
                                );
                                return;
                            }

                            // Restore volume, shuffle, repeat to engine
                            let vol_u8 = (session.volume * 100.0).round().clamp(0.0, 100.0) as u8;
                            let _ = playback_engine.set_volume(vol_u8).await;
                            let _ = playback_engine.set_shuffle(session.shuffle).await;
                            let rep_mode = match session.repeat_mode.as_str() {
                                "one" => RepeatMode::One,
                                "all" => RepeatMode::All,
                                _ => RepeatMode::Off,
                            };
                            let _ = playback_engine.set_repeat(rep_mode).await;

                            if let Some(cur_track) = tracks.get(cur_idx) {
                                let pos_ms = cur_track
                                    .duration_ms
                                    .map(|d| session.position_ms.min(d))
                                    .unwrap_or(session.position_ms);
                                if let Err(e) =
                                    playback_engine.load_track(cur_track.clone(), pos_ms).await
                                {
                                    tracing::warn!(
                                                "playback restore failed to load track: session_id={}, track_id={}, error={}",
                                                session.id,
                                                cur_track.id,
                                                e
                                            );
                                    return;
                                }
                            }

                            let mut updated = session.clone();
                            updated.restored = true;
                            let _ = michi_db::update_playback_session(&db, &updated).await;

                            info!(
                                "restored {} queue items from session {}",
                                tracks.len(),
                                session.id
                            );
                        }
                        Err(e) => {
                            tracing::warn!(
                                        "playback restore failed to validate tracks: session_id={}, error={:?}",
                                        session.id,
                                        e
                                    );
                        }
                    }
                }
                Err(e) => {
                    tracing::warn!(
                        "playback restore failed to get queue items: session_id={}, error={}",
                        session.id,
                        e
                    );
                }
            }
        }
    })
}

#[derive(Debug, Deserialize)]
pub struct HandoffBody {
    pub track_id: Uuid,
    pub position_ms: u64,
    pub playing: bool,
    pub volume: Option<f64>,
    pub playlist_id: Option<Uuid>,
    pub queue_position: Option<u32>,
    pub from_device: Option<String>,
}

pub async fn handoff_handler(
    State(state): State<AppState>,
    Json(body): Json<HandoffBody>,
) -> Result<Json<serde_json::Value>, (StatusCode, Json<serde_json::Value>)> {
    if state.disabled_modules.read().await.contains("playback") {
        return Err(v1_error(
            StatusCode::SERVICE_UNAVAILABLE,
            "MODULE_DISABLED",
            "playback module is disabled",
        ));
    }
    let resolver = michi_playback::SqliteTrackResolver::new(
        state.db.clone(),
        state.config.music_paths.clone(),
    );
    let track = resolver
        .get_track(body.track_id)
        .await
        .map_err(|e| v1_error(StatusCode::NOT_FOUND, e.error_code(), &e.to_string()))?;

    if let Some(vol_f64) = body.volume {
        let vol_u8 = (vol_f64 * 100.0).round().clamp(0.0, 100.0) as u8;
        state
            .playback_engine
            .set_volume(vol_u8)
            .await
            .map_err(|e| {
                v1_error(
                    StatusCode::INTERNAL_SERVER_ERROR,
                    e.error_code(),
                    &e.to_string(),
                )
            })?;
    }

    if body.playing {
        let selection_opt = state.playback_output_selection.read().await.clone();
        let selection = selection_opt.ok_or_else(|| {
            v1_error(
                StatusCode::CONFLICT,
                "OUTPUT_REQUIRED",
                "Cannot handoff playing state without a selected output target",
            )
        })?;

        let plan = resolve_output(&selection, &state)
            .await
            .map_err(|e| v1_error(StatusCode::BAD_GATEWAY, e.error_code(), &e.to_string()))?;

        state
            .playback_engine
            .play(track, plan.sinks, plan.description, body.position_ms)
            .await
            .map_err(|e| {
                v1_error(
                    StatusCode::INTERNAL_SERVER_ERROR,
                    e.error_code(),
                    &e.to_string(),
                )
            })?;
    } else {
        state
            .playback_engine
            .load_track(track, body.position_ms)
            .await
            .map_err(|e| {
                v1_error(
                    StatusCode::INTERNAL_SERVER_ERROR,
                    e.error_code(),
                    &e.to_string(),
                )
            })?;
    }

    let snap = state.playback_engine.snapshot().await.map_err(|e| {
        v1_error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "ENGINE_ERROR",
            &e.to_string(),
        )
    })?;

    let from = body.from_device.unwrap_or_else(|| "unknown".into());
    let handoff_msg = michi_sync::SyncMessage::handoff_request(from.clone(), "server".into());
    let _ = state.sync_tx.send(handoff_msg);

    info!(
        "handoff: track={} position={}ms playing={} from={}",
        body.track_id,
        snap.position_ms,
        snap.is_playing(),
        from
    );

    Ok(Json(serde_json::json!({
        "status": "handoff_accepted",
        "track_id": body.track_id,
        "position_ms": snap.position_ms,
        "playing": snap.is_playing(),
    })))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_playback_control_schema_valid_shapes() {
        let json_repeat_off = r#"{"command": "repeat", "value": "off"}"#;
        let parsed: PlaybackControlBody = serde_json::from_str(json_repeat_off).unwrap();
        assert_eq!(parsed.command, "repeat");
        assert_eq!(
            parsed.value,
            Some(PlaybackControlValue::Repeat(PlaybackRepeatMode::Off))
        );

        let json_repeat_all = r#"{"command": "repeat", "value": "all"}"#;
        let parsed: PlaybackControlBody = serde_json::from_str(json_repeat_all).unwrap();
        assert_eq!(
            parsed.value,
            Some(PlaybackControlValue::Repeat(PlaybackRepeatMode::All))
        );

        let json_seek = r#"{"command": "seek", "value": 12345}"#;
        let parsed_seek: PlaybackControlBody = serde_json::from_str(json_seek).unwrap();
        assert_eq!(parsed_seek.command, "seek");
        assert_eq!(
            parsed_seek.value,
            Some(PlaybackControlValue::Integer(12345))
        );

        let json_resume = r#"{"command": "resume"}"#;
        let parsed_resume: PlaybackControlBody = serde_json::from_str(json_resume).unwrap();
        assert_eq!(parsed_resume.command, "resume");
    }
}
