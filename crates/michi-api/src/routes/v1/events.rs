use axum::{
    extract::ws::{Message, WebSocket},
    extract::{State, WebSocketUpgrade},
    http::HeaderMap,
    response::IntoResponse,
};
use futures_util::{SinkExt, StreamExt};
use serde_json::json;
use tokio::sync::broadcast::error::RecvError;
use tracing::info;

use crate::AppState;

/// Verifies whether a bearer token (Home session, WebUI admin session, or Link device token)
/// remains active and unrevoked. Fails closed on Home revocation or indeterminate revocation store.
async fn is_event_token_still_valid(state: &AppState, token: &str) -> bool {
    if token.starts_with("michi_home_") {
        let now_ms = chrono::Utc::now().timestamp_millis();
        let Some(member_id) = state.aircat_security.lookup_home_session(token, now_ms) else {
            return false;
        };
        let home_id = state.home_root_authority.home_id();
        return matches!(
            crate::routes::v1::aircat::check_home_member_authorization(state, &home_id, &member_id)
                .await,
            crate::routes::v1::aircat::HomeMemberAuthorizationState::Active
        );
    }

    let link_valid = state
        .token_store
        .validate(token, michi_link::TokenType::Device)
        .await
        .is_ok();
    let sess_valid = if state.auth_enabled {
        state.auth_sessions.validate(token).await
    } else {
        true
    };
    link_valid || sess_valid
}

// ── WebSocket endpoint ─────────────────────────────────────────
pub async fn events_handler(
    headers: HeaderMap,
    ws: WebSocketUpgrade,
    State(state): State<AppState>,
) -> impl IntoResponse {
    // Support handshake-level WebUI cookie (`michi_web_session`) or `Authorization: Bearer`
    // pre-authentication so browser `wss://` clients with HttpOnly cookies stream events
    // immediately without deadlocking on a first-frame JSON token message, while preserving
    // full backward compatibility with first-message `{"token":"..."}` Link clients.
    let preauth_token = match crate::auth::extract_token_from_headers(&headers) {
        Some(tok) if is_event_token_still_valid(&state, &tok).await => Some(tok),
        _ => None,
    };
    ws.on_upgrade(move |socket| handle_events_socket(socket, state, preauth_token))
}

async fn handle_events_socket(socket: WebSocket, state: AppState, preauth_token: Option<String>) {
    info!("events websocket connected");
    let (mut sender, mut receiver) = socket.split();
    let mut rx = state.tx.subscribe();

    let mut bound_token: Option<String> = preauth_token;
    let auth_ok = if bound_token.is_some() {
        true
    } else if let Some(Ok(msg)) = receiver.next().await {
        match msg {
            Message::Text(text) => {
                let parsed: Result<serde_json::Value, _> = serde_json::from_str(&text);
                match parsed {
                    Ok(val) => {
                        if let Some(token) = val.get("token").and_then(|t| t.as_str()) {
                            let valid = is_event_token_still_valid(&state, token).await;
                            if valid {
                                bound_token = Some(token.to_string());
                            }
                            valid || !state.auth_enabled
                        } else {
                            !state.auth_enabled
                        }
                    }
                    Err(_) => !state.auth_enabled,
                }
            }
            _ => !state.auth_enabled,
        }
    } else {
        !state.auth_enabled
    };

    if !auth_ok {
        info!("events websocket auth failed");
        let _ = sender
            .send(Message::Text(
                json!({
                    "type": "error",
                    "code": "AUTH_REQUIRED",
                    "message": "send {\"token\":\"...\"} as first message"
                })
                .to_string(),
            ))
            .await;
        return;
    }

    info!("events websocket authenticated");

    let init_event = michi_link::LinkEvent::ServerStatus {
        service: "michi-micro-server".into(),
        version: state.config.version().to_string(),
        server_id: state.server_id(),
    };
    if let Ok(init_str) = init_event.to_json_string() {
        let _ = sender.send(Message::Text(init_str)).await;
    }

    let state_for_send = state.clone();
    let send_task = tokio::spawn(async move {
        let mut keepalive = tokio::time::interval(std::time::Duration::from_secs(30));
        let mut auth_check = tokio::time::interval(std::time::Duration::from_secs(2));
        auth_check.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        loop {
            tokio::select! {
                msg = rx.recv() => {
                    match msg {
                        Ok(msg) => {
                            if let Some(ref tok) = bound_token {
                                if !is_event_token_still_valid(&state_for_send, tok).await {
                                    let _ = sender.send(Message::Close(None)).await;
                                    break;
                                }
                            }
                            if sender.send(Message::Text(msg)).await.is_err() { break; }
                        }
                        Err(RecvError::Lagged(skipped)) => {
                            let lag_notice = json!({
                                "type": "events_lagged",
                                "skipped": skipped,
                                "action": "resync_state"
                            }).to_string();
                            if sender.send(Message::Text(lag_notice)).await.is_err() { break; }
                        }
                        Err(RecvError::Closed) => break,
                    }
                }
                _ = auth_check.tick() => {
                    if let Some(ref tok) = bound_token {
                        if !is_event_token_still_valid(&state_for_send, tok).await {
                            info!("events websocket terminated: session revoked or expired");
                            let _ = sender.send(Message::Close(None)).await;
                            break;
                        }
                    }
                }
                _ = keepalive.tick() => {
                    if sender.send(Message::Ping(vec![])).await.is_err() { break; }
                }
            }
        }
    });

    let recv_task = tokio::spawn(async move { while let Some(Ok(_)) = receiver.next().await {} });

    tokio::select! {
        _ = send_task => {}
        _ = recv_task => {}
    }
    info!("events websocket disconnected");
}

// ── SSE endpoint (for clients that prefer Server-Sent Events) ──
// R172-09: Re-validates active Bearer / Home session continuously (before every event
// and every 2 seconds) so revoked, rotated, or expired Mobile sessions NEVER remain open
// indefinitely, and handles broadcast lag cleanly without panicking.
pub async fn events_sse_handler(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> axum::response::Sse<
    impl futures_util::Stream<Item = Result<axum::response::sse::Event, std::convert::Infallible>>,
> {
    use axum::response::sse::Event;

    let bound_token = crate::auth::extract_token_from_headers(&headers);
    let rx = state.tx.subscribe();

    let (tx, out_rx) = tokio::sync::mpsc::channel::<Result<Event, std::convert::Infallible>>(64);
    let state_bg = state.clone();

    tokio::spawn(async move {
        let mut rx = rx;
        let mut auth_check = tokio::time::interval(std::time::Duration::from_secs(2));
        auth_check.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);

        loop {
            tokio::select! {
                _ = tx.closed() => {
                    break;
                }
                _ = auth_check.tick() => {
                    if let Some(ref tok) = bound_token {
                        if !is_event_token_still_valid(&state_bg, tok).await {
                            info!("events SSE stream terminated: session revoked, rotated, or expired");
                            break;
                        }
                    }
                }
                msg = rx.recv() => {
                    if let Some(ref tok) = bound_token {
                        if !is_event_token_still_valid(&state_bg, tok).await {
                            info!("events SSE stream terminated before event: session invalid");
                            break;
                        }
                    }
                    match msg {
                        Ok(data) => {
                            // Bounded backpressure: drop/close slow consumer cleanly rather than
                            // stalling broadcast producer or exhausting server memory.
                            if tx.try_send(Ok(Event::default().data(data))).is_err()
                                && tx.is_closed()
                            {
                                break;
                            }
                        }
                        Err(RecvError::Lagged(skipped)) => {
                            let lag = json!({
                                "type": "events_lagged",
                                "skipped": skipped,
                                "action": "resync_state"
                            })
                            .to_string();
                            let _ = tx.try_send(Ok(Event::default().event("lagged").data(lag)));
                        }
                        Err(RecvError::Closed) => break,
                    }
                }
            }
        }
    });

    let stream = tokio_stream::wrappers::ReceiverStream::new(out_rx);

    axum::response::Sse::new(stream).keep_alive(
        axum::response::sse::KeepAlive::new()
            .interval(std::time::Duration::from_secs(30))
            .text("keepalive"),
    )
}
