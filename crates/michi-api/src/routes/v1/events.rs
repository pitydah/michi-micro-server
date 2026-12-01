use axum::{
    extract::ws::{Message, WebSocket},
    extract::{State, WebSocketUpgrade},
    http::{header, HeaderMap, StatusCode},
    response::IntoResponse,
    Json,
};
use futures_util::{SinkExt, StreamExt};
use serde_json::json;
use std::time::Duration;
use tokio::sync::broadcast::error::RecvError;
use tokio::sync::OwnedSemaphorePermit;
use tracing::info;

use crate::AppState;

/// Maximum concurrent unauthenticated WebSocket sockets waiting for their initial
/// `{"token":"..."}` frame before fail-closed rejection (`429 WS_UNAUTH_LIMIT`).
pub const MAX_UNAUTH_WS_HANDSHAKES: usize = 32;

static UNAUTH_WS_HANDSHAKE_SEMAPHORE: once_cell_or_lazy::UnauthWsPool =
    once_cell_or_lazy::UnauthWsPool::new();

mod once_cell_or_lazy {
    use std::sync::{Arc, OnceLock};
    use tokio::sync::{OwnedSemaphorePermit, Semaphore};

    pub struct UnauthWsPool(OnceLock<Arc<Semaphore>>);

    impl UnauthWsPool {
        pub const fn new() -> Self {
            Self(OnceLock::new())
        }

        pub fn try_acquire(&self, max: usize) -> Option<OwnedSemaphorePermit> {
            let sem = self.0.get_or_init(|| Arc::new(Semaphore::new(max)));
            Arc::clone(sem).try_acquire_owned().ok()
        }
    }
}

fn ws_first_frame_auth_timeout() -> Duration {
    let ms = std::env::var("MICHI_WS_AUTH_TIMEOUT_MS")
        .ok()
        .and_then(|v| v.trim().parse::<u64>().ok())
        .map(|v| v.clamp(200, 30_000))
        .unwrap_or(10_000);
    Duration::from_millis(ms)
}

fn has_session_cookie(headers: &HeaderMap) -> bool {
    crate::auth::extract_cookie_token(headers).is_some()
}

fn normalize_host_port(host: &str, default_port: u16) -> Option<(String, u16)> {
    let trimmed = host.trim();
    if trimmed.is_empty()
        || trimmed.contains('/')
        || trimmed.contains('@')
        || trimmed.contains('?')
        || trimmed.contains('#')
        || trimmed.contains('\\')
        || trimmed
            .bytes()
            .any(|b| b.is_ascii_whitespace() || b.is_ascii_control())
    {
        return None;
    }
    let parsed = reqwest::Url::parse(&format!("http://{trimmed}")).ok()?;
    if !parsed.username().is_empty()
        || parsed.password().is_some()
        || parsed.path() != "/"
        || parsed.query().is_some()
        || parsed.fragment().is_some()
    {
        return None;
    }
    let h = parsed.host_str()?.to_ascii_lowercase();
    let p = parsed.port().unwrap_or(default_port);
    Some((h, p))
}

/// Validates the HTTP `Origin` header against `Host` and transport scheme on cookie-authenticated
/// WebSocket upgrade requests to prevent Cross-Site WebSocket Hijacking (CSWSH).
///
/// - Exempt ONLY when `has_verified_bearer` is `true` (actually validated Bearer credential —
///   NEVER merely because an unverified `Authorization: Bearer ...` header string is present).
/// - Rejects multiple `Origin` headers or multiple `Host` headers fail-closed.
/// - Enforces strict scheme coherence when `is_https` is known (`https` over TLS, `http` over HTTP).
/// - Handles IPv4, DNS, and bracketed IPv6 hosts strictly while rejecting malformed `Host` values.
pub fn validate_ws_cookie_origin_strict(
    headers: &HeaderMap,
    is_https: Option<bool>,
    has_verified_bearer: bool,
) -> Result<(), &'static str> {
    if has_verified_bearer || !has_session_cookie(headers) {
        return Ok(());
    }

    let mut origin_iter = headers.get_all(header::ORIGIN).iter();
    let Some(origin_val) = origin_iter.next() else {
        return Ok(());
    };
    if origin_iter.next().is_some() {
        return Err("multiple Origin headers are forbidden on WebSocket upgrade");
    }

    let origin_str = origin_val
        .to_str()
        .map_err(|_| "invalid non-UTF-8 Origin header")?
        .trim();
    if origin_str.is_empty() || origin_str.eq_ignore_ascii_case("null") {
        return Err("null or empty Origin is forbidden for cookie-authenticated WebSocket");
    }
    let origin_url =
        reqwest::Url::parse(origin_str).map_err(|_| "malformed Origin header on WebSocket")?;
    if !origin_url.username().is_empty()
        || origin_url.password().is_some()
        || (origin_url.path() != "/" && !origin_url.path().is_empty())
        || origin_url.query().is_some()
        || origin_url.fragment().is_some()
    {
        return Err("Origin header must contain only scheme, host, and optional port");
    }
    let default_port = match origin_url.scheme() {
        "https" => 443,
        "http" => 80,
        _ => return Err("unsupported Origin scheme on WebSocket"),
    };
    if let Some(expected_https) = is_https {
        let origin_is_https = origin_url.scheme() == "https";
        if origin_is_https != expected_https {
            return Err("Origin scheme does not match WebSocket transport scheme (CSWSH)");
        }
    }

    let origin_host = origin_url
        .host_str()
        .ok_or("Origin header missing host")?
        .to_ascii_lowercase();
    let origin_port = origin_url.port().unwrap_or(default_port);

    let mut host_iter = headers.get_all(header::HOST).iter();
    let host_val = host_iter
        .next()
        .ok_or("Host header required to validate cookie-authenticated WebSocket Origin")?;
    if host_iter.next().is_some() {
        return Err("multiple Host headers are forbidden on WebSocket upgrade");
    }
    let host_hdr = host_val
        .to_str()
        .map_err(|_| "invalid non-UTF-8 Host header on WebSocket upgrade")?;
    let (req_host, req_port) = normalize_host_port(host_hdr, default_port)
        .ok_or("malformed Host header on WebSocket upgrade")?;

    if origin_host != req_host || origin_port != req_port {
        return Err("cross-origin WebSocket upgrade with session cookie rejected (CSWSH)");
    }
    Ok(())
}

/// Backward-compatible wrapper for unit callers checking pure header coherence without
/// transport/token state (`has_verified_bearer = false`, `is_https = None`).
pub fn validate_ws_cookie_origin(headers: &HeaderMap) -> Result<(), &'static str> {
    validate_ws_cookie_origin_strict(headers, None, false)
}

/// Verifies whether a bearer token (Home session, WebUI admin session, or Link device token)
/// remains active and unrevoked. Fails closed on Home revocation or indeterminate revocation store.
pub(crate) async fn is_event_token_still_valid(state: &AppState, token: &str) -> bool {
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
    transport: crate::routes::v1::aircat::AirCatTransportInfo,
    ws: WebSocketUpgrade,
    State(state): State<AppState>,
) -> axum::response::Response {
    let is_https = matches!(
        transport.verdict,
        crate::home_tls_policy::TlsTransportVerdict::VerifiedDirectTls
            | crate::home_tls_policy::TlsTransportVerdict::VerifiedTrustedProxyHttps
    );

    // Strictly separate Bearer authentication from Cookie authentication (zero fallback from
    // an invalid Authorization header to a browser cookie, and CSWSH exemption ONLY when a
    // Bearer token is actually verified!).
    let (preauth_token, has_verified_bearer) = if crate::auth::has_authorization_header(&headers) {
        match crate::auth::extract_bearer_token_from_headers(&headers) {
            Some(tok) if is_event_token_still_valid(&state, &tok).await => (Some(tok), true),
            _ => {
                // Invalid or malformed Authorization header: NEVER fall back to session cookie.
                return (
                    StatusCode::UNAUTHORIZED,
                    Json(json!({
                        "error": {
                            "code": "INVALID_TOKEN",
                            "message": "invalid or malformed Authorization bearer token on WebSocket upgrade",
                            "details": {}
                        }
                    })),
                )
                    .into_response();
            }
        }
    } else {
        if let Err(reason) = validate_ws_cookie_origin_strict(&headers, Some(is_https), false) {
            tracing::warn!(reason = %reason, "rejected WebSocket upgrade on CSWSH Origin check");
            return (
                StatusCode::FORBIDDEN,
                Json(json!({
                    "error": {
                        "code": "CSWSH_ORIGIN_MISMATCH",
                        "message": reason,
                        "details": {}
                    }
                })),
            )
                .into_response();
        }
        let cookie_tok = match crate::auth::extract_cookie_token(&headers) {
            Some(tok) if is_event_token_still_valid(&state, &tok).await => Some(tok),
            _ => None,
        };
        (cookie_tok, false)
    };
    let _ = has_verified_bearer;

    let unauth_permit = if preauth_token.is_none() && state.auth_enabled {
        match UNAUTH_WS_HANDSHAKE_SEMAPHORE.try_acquire(MAX_UNAUTH_WS_HANDSHAKES) {
            Some(permit) => Some(permit),
            None => {
                tracing::warn!("unauthenticated WebSocket handshake cap reached");
                return (
                    StatusCode::TOO_MANY_REQUESTS,
                    [(header::RETRY_AFTER, "5")],
                    Json(json!({
                        "error": {
                            "code": "WS_UNAUTH_LIMIT",
                            "message": "too many concurrent unauthenticated WebSocket handshakes",
                            "details": {}
                        }
                    })),
                )
                    .into_response();
            }
        }
    } else {
        None
    };

    ws.on_upgrade(move |socket| handle_events_socket(socket, state, preauth_token, unauth_permit))
        .into_response()
}

async fn handle_events_socket(
    socket: WebSocket,
    state: AppState,
    preauth_token: Option<String>,
    mut unauth_permit: Option<OwnedSemaphorePermit>,
) {
    info!("events websocket connected");
    let (mut sender, mut receiver) = socket.split();
    let mut rx = state.tx.subscribe();

    let mut bound_token: Option<String> = preauth_token;
    let mut auth_timed_out = false;
    let auth_ok = if bound_token.is_some() {
        true
    } else {
        // Bound BOTH first-frame arrival AND credential validation inside one timeout.
        match tokio::time::timeout(ws_first_frame_auth_timeout(), async {
            match receiver.next().await {
                Some(Ok(Message::Text(text))) => {
                    let parsed: Result<serde_json::Value, _> = serde_json::from_str(&text);
                    match parsed {
                        Ok(val) => {
                            if let Some(token) = val.get("token").and_then(|t| t.as_str()) {
                                let valid = is_event_token_still_valid(&state, token).await;
                                if valid {
                                    (true, Some(token.to_string()))
                                } else {
                                    (!state.auth_enabled, None)
                                }
                            } else {
                                (!state.auth_enabled, None)
                            }
                        }
                        Err(_) => (!state.auth_enabled, None),
                    }
                }
                _ => (!state.auth_enabled, None),
            }
        })
        .await
        {
            Ok((ok, tok)) => {
                bound_token = tok;
                ok
            }
            Err(_) => {
                auth_timed_out = true;
                false
            }
        }
    };

    // Release unauthenticated handshake slot immediately once auth decision is finalized.
    drop(unauth_permit.take());

    if !auth_ok {
        let (code, message) = if auth_timed_out {
            info!("events websocket auth timed out");
            ("AUTH_TIMEOUT", "WebSocket authentication frame timed out")
        } else {
            info!("events websocket auth failed");
            ("AUTH_REQUIRED", "send {\"token\":\"...\"} as first message")
        };
        let _ = sender
            .send(Message::Text(
                json!({
                    "type": "error",
                    "code": code,
                    "message": message
                })
                .to_string(),
            ))
            .await;
        let _ = sender.send(Message::Close(None)).await;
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
    let mut send_task = tokio::spawn(async move {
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

    let mut recv_task =
        tokio::spawn(async move { while let Some(Ok(_)) = receiver.next().await {} });

    tokio::select! {
        _ = &mut send_task => {
            recv_task.abort();
        }
        _ = &mut recv_task => {
            send_task.abort();
        }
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
