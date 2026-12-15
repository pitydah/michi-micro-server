//! Unified Musical Command Authority (LC-DEF-01 / TC05).
//!
//! Single authoritative execution path for musical playback mutations across:
//! - Legacy `POST /api/playback/state` (`library.rs`)
//! - Home Assistant MQTT commands (`michi-homeassistant` via `AppStateHaCommander`)
//! - Multiroom playback start (`routes/v1/rooms.rs::play_room_handler`)
//! - Announcement duck/pause (`routes/v1/announce.rs`)
//! - V1 playback/queue control projection convergence
//!
//! Guarantees:
//! - Enforces disabled module gates (`playback`, and `homeassistant` for MQTT origin) fail-closed.
//! - Acquires R4 `PublicationFence` and revalidates live DB ACL/revocation for authenticated principals
//!   BEFORE mutating audio engine state.
//! - Serializes queue/track/lifecycle transitions behind `ActiveQueueCoordinator` (`ensure_coherent`).
//! - Propagates ALL engine, track-resolution, and output-resolution errors (NEVER ignores via `let _ =`
//!   and NEVER emits false confirmed state on failure).
//! - Updates `playback_state` and emits monotonic `playback_projection` (`epoch`/`boot_id`/`lamport`)
//!   over `sync_tx` ONLY from a confirmed post-command engine snapshot.

use axum::{http::StatusCode, Json};
use chrono::Utc;
use michi_playback::{
    EngineSnapshot, PlaybackError, PlaybackLifecycle, PlaybackOutputDescription, TrackResolver,
};
use std::future::Future;
use std::pin::Pin;
use uuid::Uuid;

use crate::access::{AccessScope, AuthenticatedPrincipal};
use crate::output::PlaybackOutputSelection;
use crate::AppState;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CommandOrigin {
    V1Api,
    LegacyApi,
    RoomsApi,
    HomeAssistantMqtt,
    AnnounceApi,
}

#[derive(Debug, Clone)]
pub enum PlaybackCommand {
    PlayTrack {
        track_id: Uuid,
        position_ms: u64,
        output_override: Option<PlaybackOutputSelection>,
    },
    Resume,
    Pause,
    Toggle,
    Stop,
    Next,
    Previous,
    SetVolume(u8),
    ApplyLegacyState {
        track_id: Option<Uuid>,
        position_ms: u64,
        playing: bool,
        volume: Option<u8>,
    },
}

#[derive(Debug, Clone)]
pub struct ConfirmedPlaybackResult {
    pub snapshot: EngineSnapshot,
    pub sync_state: michi_sync::PlaybackState,
    pub output_description: Option<PlaybackOutputDescription>,
}

#[derive(Debug, Clone)]
pub struct PlaybackAuthorityError {
    pub status: StatusCode,
    pub code: String,
    pub message: String,
}

impl PlaybackAuthorityError {
    pub fn new(status: StatusCode, code: impl Into<String>, message: impl Into<String>) -> Self {
        Self {
            status,
            code: code.into(),
            message: message.into(),
        }
    }

    pub fn into_v1_response(self) -> (StatusCode, Json<serde_json::Value>) {
        (
            self.status,
            Json(serde_json::json!({
                "error": {
                    "code": self.code,
                    "message": self.message,
                    "details": {}
                }
            })),
        )
    }

    pub fn into_legacy_response(self) -> (StatusCode, Json<crate::library::ErrorResponse>) {
        (
            self.status,
            Json(crate::library::ErrorResponse {
                status: self.code,
                message: self.message,
            }),
        )
    }
}

fn playback_error_status(err: &PlaybackError) -> StatusCode {
    match err {
        PlaybackError::NoOutputSelected | PlaybackError::QueueEmpty => StatusCode::CONFLICT,
        PlaybackError::TrackNotFound(_)
        | PlaybackError::TrackFileMissing(_)
        | PlaybackError::OutputNotFound(_) => StatusCode::NOT_FOUND,
        PlaybackError::InvalidSeek(_)
        | PlaybackError::InvalidVolume(_)
        | PlaybackError::QueueIndexInvalid(_) => StatusCode::BAD_REQUEST,
        PlaybackError::TrackOutsideLibrary(_) => StatusCode::FORBIDDEN,
        _ => StatusCode::INTERNAL_SERVER_ERROR,
    }
}

fn map_playback_err(err: PlaybackError) -> PlaybackAuthorityError {
    PlaybackAuthorityError::new(
        playback_error_status(&err),
        err.error_code(),
        err.to_string(),
    )
}

/// Executes a musical playback command through the single authoritative pipeline.
pub async fn execute_playback_command(
    state: &AppState,
    origin: CommandOrigin,
    principal: Option<&AuthenticatedPrincipal>,
    cmd: PlaybackCommand,
) -> Result<ConfirmedPlaybackResult, PlaybackAuthorityError> {
    // 1. Fail-closed module enforcement
    {
        let disabled = state.disabled_modules.read().await;
        if disabled.contains("playback") {
            return Err(PlaybackAuthorityError::new(
                StatusCode::SERVICE_UNAVAILABLE,
                "MODULE_DISABLED",
                "playback module is disabled",
            ));
        }
        if origin == CommandOrigin::HomeAssistantMqtt && disabled.contains("homeassistant") {
            return Err(PlaybackAuthorityError::new(
                StatusCode::SERVICE_UNAVAILABLE,
                "MODULE_DISABLED",
                "homeassistant module is disabled",
            ));
        }
    }

    // 2. Principal revocation fence + live DB ACL revalidation
    let _fence_guard = if let Some(p) = principal {
        let guard = state.publication_fence.lock_publish(&p.principal_id).await;
        if let Err((status, body)) = crate::auth::revalidate_principal_at_mutation_boundary(
            state,
            p,
            AccessScope::PlaybackControl,
        )
        .await
        {
            let code = body["error"]["code"]
                .as_str()
                .unwrap_or("FORBIDDEN")
                .to_string();
            let msg = body["error"]["message"]
                .as_str()
                .unwrap_or("principal lacks playback.control permission")
                .to_string();
            return Err(PlaybackAuthorityError::new(status, code, msg));
        }
        Some(guard)
    } else {
        None
    };

    // 3. Serialize behind ActiveQueueCoordinator & enforce coherence
    let _queue_guard = state.queue_coordinator.lock().await;
    if let Err((status, body)) = state.queue_coordinator.ensure_coherent() {
        let code = body["error"]["code"]
            .as_str()
            .unwrap_or("QUEUE_DEGRADED")
            .to_string();
        let msg = body["error"]["message"]
            .as_str()
            .unwrap_or("active playback queue is degraded")
            .to_string();
        return Err(PlaybackAuthorityError::new(status, code, msg));
    }

    let mut output_description: Option<PlaybackOutputDescription> = None;

    // 4. Execute command fail-closed against PlaybackEngineHandle
    match cmd {
        PlaybackCommand::PlayTrack {
            track_id,
            position_ms,
            output_override,
        } => {
            let resolver = michi_playback::SqliteTrackResolver::new(
                state.db.clone(),
                state.config.music_paths.clone(),
            );
            let track = resolver
                .get_track(track_id)
                .await
                .map_err(map_playback_err)?;

            let selection = match output_override {
                Some(sel) => sel,
                None => state
                    .playback_output_selection
                    .read()
                    .await
                    .clone()
                    .ok_or_else(|| {
                        PlaybackAuthorityError::new(
                            StatusCode::CONFLICT,
                            "NO_OUTPUT_SELECTED",
                            "no playback output selected",
                        )
                    })?,
            };
            let plan = crate::output::resolve_output(&selection, state)
                .await
                .map_err(|e| {
                    PlaybackAuthorityError::new(
                        StatusCode::BAD_GATEWAY,
                        e.error_code(),
                        e.to_string(),
                    )
                })?;

            let desc = plan.description.clone();
            state
                .playback_engine
                .play(track, plan.sinks, desc.clone(), position_ms)
                .await
                .map_err(map_playback_err)?;
            *state.playback_output_selection.write().await = Some(selection);
            output_description = Some(desc);
        }
        PlaybackCommand::Resume => {
            state
                .playback_engine
                .resume()
                .await
                .map_err(map_playback_err)?;
        }
        PlaybackCommand::Pause => {
            state
                .playback_engine
                .pause()
                .await
                .map_err(map_playback_err)?;
        }
        PlaybackCommand::Toggle => {
            let snap = state
                .playback_engine
                .snapshot()
                .await
                .map_err(map_playback_err)?;
            let is_flowing = matches!(
                snap.lifecycle,
                PlaybackLifecycle::AudioFlowing | PlaybackLifecycle::Playing
            );
            if is_flowing {
                state
                    .playback_engine
                    .pause()
                    .await
                    .map_err(map_playback_err)?;
            } else {
                state
                    .playback_engine
                    .resume()
                    .await
                    .map_err(map_playback_err)?;
            }
        }
        PlaybackCommand::Stop => {
            state
                .playback_engine
                .stop()
                .await
                .map_err(map_playback_err)?;
        }
        PlaybackCommand::Next => {
            state
                .playback_engine
                .next()
                .await
                .map_err(map_playback_err)?;
        }
        PlaybackCommand::Previous => {
            state
                .playback_engine
                .previous()
                .await
                .map_err(map_playback_err)?;
        }
        PlaybackCommand::SetVolume(vol) => {
            state
                .playback_engine
                .set_volume(vol.min(100))
                .await
                .map_err(map_playback_err)?;
        }
        PlaybackCommand::ApplyLegacyState {
            track_id,
            position_ms,
            playing,
            volume,
        } => {
            // SD03 (§4.1.1): Resolve ALL fallible preconditions (track lookup AND output selection/resolution)
            // BEFORE applying any side effect such as `set_volume` so a failed composite request never
            // leaves a hidden partial volume mutation behind.
            let resolved_track = if let Some(tid) = track_id {
                let resolver = michi_playback::SqliteTrackResolver::new(
                    state.db.clone(),
                    state.config.music_paths.clone(),
                );
                Some(resolver.get_track(tid).await.map_err(map_playback_err)?)
            } else {
                None
            };

            let resolved_output_plan = if playing && resolved_track.is_some() {
                let selection = state
                    .playback_output_selection
                    .read()
                    .await
                    .clone()
                    .ok_or_else(|| {
                        PlaybackAuthorityError::new(
                            StatusCode::CONFLICT,
                            "NO_OUTPUT_SELECTED",
                            "no playback output selected",
                        )
                    })?;
                let plan = crate::output::resolve_output(&selection, state)
                    .await
                    .map_err(|e| {
                        PlaybackAuthorityError::new(
                            StatusCode::BAD_GATEWAY,
                            e.error_code(),
                            e.to_string(),
                        )
                    })?;
                Some(plan)
            } else {
                None
            };

            if let Some(vol) = volume {
                state
                    .playback_engine
                    .set_volume(vol.min(100))
                    .await
                    .map_err(map_playback_err)?;
            }

            if playing {
                if let (Some(track), Some(plan)) = (resolved_track, resolved_output_plan) {
                    let desc = plan.description.clone();
                    state
                        .playback_engine
                        .play(track, plan.sinks, desc.clone(), position_ms)
                        .await
                        .map_err(map_playback_err)?;
                    output_description = Some(desc);
                } else {
                    state
                        .playback_engine
                        .resume()
                        .await
                        .map_err(map_playback_err)?;
                }
            } else {
                if let Some(track) = resolved_track {
                    state
                        .playback_engine
                        .load_track(track, position_ms)
                        .await
                        .map_err(map_playback_err)?;
                }
                state
                    .playback_engine
                    .pause()
                    .await
                    .map_err(map_playback_err)?;
            }
        }
    }

    // 5. Read confirmed post-command snapshot and publish single coherent projection
    let snap = state
        .playback_engine
        .snapshot()
        .await
        .map_err(map_playback_err)?;

    let out_state = michi_sync::PlaybackState {
        track_id: snap.track_id,
        position_ms: snap.position_ms,
        playing: snap.is_playing(),
        volume: (snap.volume as f64) / 100.0,
        updated_at: Utc::now(),
        playlist_id: None,
        queue_position: snap.queue_index.map(|i| i as u32),
        device_id: Some(state.server_id().to_string()),
        shuffle: snap.shuffle,
        repeat: snap.repeat.as_str().into(),
        event_id: Some(Uuid::new_v4()),
        sequence: None,
        epoch: Some(state.playback_projection.server_epoch()),
        boot_id: Some(state.playback_projection.boot_id()),
        lamport: Some(state.playback_projection.next_lamport()),
    };

    *state.playback_state.write().await = out_state.clone();
    let _ = state.sync_tx.send(out_state.clone().into());

    Ok(ConfirmedPlaybackResult {
        snapshot: snap,
        sync_state: out_state,
        output_description,
    })
}

/// Home Assistant MQTT adapter backed by the unified `execute_playback_command` authority.
pub struct AppStateHaCommander {
    state: AppState,
}

impl AppStateHaCommander {
    pub fn new(state: AppState) -> Self {
        Self { state }
    }
}

impl michi_homeassistant::HaPlaybackCommander for AppStateHaCommander {
    fn execute<'a>(
        &'a self,
        cmd: michi_homeassistant::HaPlaybackCommand,
    ) -> Pin<Box<dyn Future<Output = Result<(), String>> + Send + 'a>> {
        Box::pin(async move {
            let mapped = match cmd {
                michi_homeassistant::HaPlaybackCommand::PlayPause => PlaybackCommand::Toggle,
                michi_homeassistant::HaPlaybackCommand::Play => PlaybackCommand::Resume,
                michi_homeassistant::HaPlaybackCommand::Pause => PlaybackCommand::Pause,
                michi_homeassistant::HaPlaybackCommand::Stop => PlaybackCommand::Stop,
                michi_homeassistant::HaPlaybackCommand::Next => PlaybackCommand::Next,
                michi_homeassistant::HaPlaybackCommand::Previous => PlaybackCommand::Previous,
                michi_homeassistant::HaPlaybackCommand::SetVolume(v) => {
                    PlaybackCommand::SetVolume(v)
                }
            };
            execute_playback_command(&self.state, CommandOrigin::HomeAssistantMqtt, None, mapped)
                .await
                .map(|_| ())
                .map_err(|e| format!("{}: {}", e.code, e.message))
        })
    }
}
