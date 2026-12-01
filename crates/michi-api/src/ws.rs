use axum::extract::ws::{Message, WebSocket};
use axum::extract::{State, WebSocketUpgrade};
use axum::http::{HeaderMap, StatusCode};
use axum::response::IntoResponse;
use axum::Json;
use futures_util::stream::StreamExt;
use futures_util::SinkExt;
use tracing::info;

use crate::AppState;

pub async fn ws_handler(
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

    let has_verified_bearer = if crate::auth::has_authorization_header(&headers) {
        match crate::auth::extract_bearer_token_from_headers(&headers) {
            Some(tok)
                if crate::routes::v1::events::is_event_token_still_valid(&state, &tok).await =>
            {
                true
            }
            _ => {
                return (
                    StatusCode::UNAUTHORIZED,
                    Json(serde_json::json!({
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
        false
    };

    if let Err(reason) = crate::routes::v1::events::validate_ws_cookie_origin_strict(
        &headers,
        Some(is_https),
        has_verified_bearer,
    ) {
        tracing::warn!(reason = %reason, "rejected /api/ws upgrade on CSWSH Origin check");
        return (
            StatusCode::FORBIDDEN,
            Json(serde_json::json!({
                "error": {
                    "code": "CSWSH_ORIGIN_MISMATCH",
                    "message": reason,
                    "details": {}
                }
            })),
        )
            .into_response();
    }
    ws.on_upgrade(move |socket| handle_socket(socket, state))
        .into_response()
}

async fn handle_socket(socket: WebSocket, state: AppState) {
    info!("websocket connected");
    let (mut sender, mut receiver) = socket.split();
    let mut rx = state.tx.subscribe();

    let mut send_task = tokio::spawn(async move {
        while let Ok(msg) = rx.recv().await {
            if sender.send(Message::Text(msg)).await.is_err() {
                break;
            }
        }
    });

    // Keep the connection alive by reading (and ignoring) incoming messages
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

    info!("websocket disconnected");
}
