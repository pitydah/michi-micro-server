use axum::extract::{Extension, State, WebSocketUpgrade};
use axum::http::{HeaderMap, StatusCode};
use axum::response::IntoResponse;
use axum::Json;

use crate::access::AuthenticatedPrincipal;
use crate::AppState;

pub async fn ws_handler(
    headers: HeaderMap,
    transport: crate::routes::v1::aircat::AirCatTransportInfo,
    principal: Option<Extension<AuthenticatedPrincipal>>,
    ws: WebSocketUpgrade,
    State(state): State<AppState>,
) -> axum::response::Response {
    let is_https = matches!(
        transport.verdict,
        crate::home_tls_policy::TlsTransportVerdict::VerifiedDirectTls
            | crate::home_tls_policy::TlsTransportVerdict::VerifiedTrustedProxyHttps
    );

    let (bound_token, has_verified_bearer) = if crate::auth::has_authorization_header(&headers) {
        match crate::auth::extract_bearer_token_from_headers(&headers) {
            Some(tok)
                if crate::routes::v1::events::is_event_token_still_valid(&state, &tok).await =>
            {
                (Some(tok), true)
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
        (crate::auth::extract_cookie_token(&headers), false)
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

    let initial_principal = principal.map(|Extension(p)| p);
    // LC-08: Delegate /api/ws to the single principal-filtered, revocation-enforcing,
    // lag-aware WebSocket event authority (zero unfiltered broadcast loop).
    ws.on_upgrade(move |socket| {
        crate::routes::v1::events::run_authenticated_event_socket(
            socket,
            state,
            bound_token,
            initial_principal,
            false,
        )
    })
    .into_response()
}
