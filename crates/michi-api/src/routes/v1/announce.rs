use crate::AppState;
use axum::{extract::State, http::StatusCode, Json};
use serde::Deserialize;

fn v1_error(s: StatusCode, c: &str, m: &str) -> (StatusCode, Json<serde_json::Value>) {
    (s, Json(serde_json::json!({"error":{"code":c,"message":m}})))
}

#[derive(Deserialize)]
pub struct AnnounceBody {
    pub url: String,
    pub mode: Option<String>,
    pub volume: Option<f64>,
}

pub async fn announce_handler(
    State(state): State<AppState>,
    principal: Option<axum::extract::Extension<crate::access::AuthenticatedPrincipal>>,
    Json(body): Json<AnnounceBody>,
) -> Result<Json<serde_json::Value>, (StatusCode, Json<serde_json::Value>)> {
    if body.url.trim().is_empty() {
        return Err(v1_error(
            StatusCode::BAD_REQUEST,
            "VALIDATION",
            "url is required",
        ));
    }
    if !body.url.starts_with("http://") && !body.url.starts_with("https://") {
        return Err(v1_error(
            StatusCode::BAD_REQUEST,
            "VALIDATION",
            "url must be http/https",
        ));
    }

    let mode = body.mode.unwrap_or_else(|| "pause".into());
    let saved = {
        let ps = state.playback_state.read().await;
        serde_json::json!({
            "track_id": ps.track_id,
            "position_ms": ps.position_ms,
            "playing": ps.playing,
            "volume": ps.volume,
        })
    };

    // LC-DEF-01 / TC05: Route pause/duck through unified playback command authority fail-closed.
    if mode == "pause" {
        crate::playback_authority::execute_playback_command(
            &state,
            crate::playback_authority::CommandOrigin::AnnounceApi,
            principal.as_ref().map(|ext| &ext.0),
            crate::playback_authority::PlaybackCommand::Pause,
        )
        .await
        .map_err(|e| e.into_v1_response())?;
    }
    if let Some(v) = body.volume {
        let vol_u8 = (v * 100.0).round().clamp(0.0, 100.0) as u8;
        crate::playback_authority::execute_playback_command(
            &state,
            crate::playback_authority::CommandOrigin::AnnounceApi,
            principal.as_ref().map(|ext| &ext.0),
            crate::playback_authority::PlaybackCommand::SetVolume(vol_u8),
        )
        .await
        .map_err(|e| e.into_v1_response())?;
    }

    Ok(Json(serde_json::json!({
        "status": "announcement_scheduled",
        "mode": mode,
        "url": body.url,
        "saved_state": saved,
    })))
}
