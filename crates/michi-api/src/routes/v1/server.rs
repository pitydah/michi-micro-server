use axum::{extract::State, http::StatusCode, Json};
use serde::Serialize;
use uuid::Uuid;

use crate::AppState;

#[derive(Debug, Serialize)]
pub struct V1ServerDiscoverySummary {
    pub whisker_enabled: bool,
    pub mdns_enabled: bool,
    pub multicast_group: String,
    pub multicast_port: u16,
    pub mdns_service_type: String,
}

#[derive(Debug, Serialize)]
pub struct V1ServerInfo {
    pub service: String,
    pub name: String,
    pub server_id: Uuid,
    pub server_boot_id: Uuid,
    pub device_type: String,
    pub ready: bool,
    pub tls_ready: bool,
    pub tls_port: Option<u16>,
    pub discovery: V1ServerDiscoverySummary,
    pub version: String,
    pub deployment_platform: String,
    pub commit: Option<String>,
    pub api_version: String,
    pub identity_scheme: String,
    pub michi_id: String,
    pub public_key: String,
    pub michi_home_id: String,
    pub roles: Vec<String>,
    pub features: V1Features,
    pub auth: V1AuthInfo,
}

#[derive(Debug, Serialize)]
pub struct V1AuthInfo {
    pub required: bool,
    pub strategy: String,
    pub token_refresh: bool,
}

#[derive(Debug, Serialize)]
pub struct V1Features {
    pub library: bool,
    pub search: bool,
    pub streaming: bool,
    pub download: bool,
    pub artwork: bool,
    pub playlists: bool,
    pub sync: bool,
    pub sync_manifest: bool,
    pub import: bool,
    pub playback: bool,
    pub queue: bool,
    pub receivers: bool,
    pub rooms: bool,
    pub multiroom: bool,
    pub events: bool,
    pub transcoding: bool,
    pub token_refresh: bool,
    pub aircat_original_v1: bool,
    pub home_tls_spki_pinned: bool,
    pub aircat_manifest_v1: bool,
    pub aircat_authorize_v1: bool,
    pub aircat_original_download_v1: bool,
    pub endpoint_identity_proof_v1: bool,
    pub pair_start_v1: bool,
}

pub async fn server_info_handler(State(state): State<AppState>) -> Json<V1ServerInfo> {
    let caps = crate::server_caps::ServerCapabilities::from_state(&state).await;
    let db_ok = sqlx::query_scalar::<_, i64>("SELECT 1")
        .fetch_one(&state.db)
        .await
        .is_ok();
    let http_ready = state
        .http_listener_ready
        .load(std::sync::atomic::Ordering::SeqCst);
    let tls_ready = state.is_aircat_tls_ready().await;
    let tls_port = if tls_ready {
        state.aircat_tls.read().await.as_ref().map(|t| t.tls_port)
    } else {
        None
    };
    let pub_snap = state.michi_connect.publisher_snapshot();

    Json(V1ServerInfo {
        service: "michi-micro-server".into(),
        name: "Michi Micro Server".into(),
        server_id: state.server_id(),
        server_boot_id: state.queue_coordinator.server_boot_id(),
        device_type: "server".into(),
        ready: db_ok && http_ready,
        tls_ready,
        tls_port,
        discovery: V1ServerDiscoverySummary {
            whisker_enabled: pub_snap.whisker.enabled,
            mdns_enabled: pub_snap.mdns.enabled,
            multicast_group: pub_snap.whisker.multicast_group,
            multicast_port: pub_snap.whisker.multicast_port,
            mdns_service_type: pub_snap.mdns.service_type,
        },
        version: state.config.version().to_string(),
        deployment_platform: state.config.deployment_platform.clone(),
        commit: crate::assets::build_commit(),
        api_version: "v1".into(),
        identity_scheme: michi_identity::IDENTITY_SCHEME_V1.into(),
        michi_id: state.identity.michi_id().to_base64url(),
        public_key: state.identity.public_key_base64url(),
        michi_home_id: state.home_root_authority.home_id(),
        roles: michi_link::CANONICAL_MICRO_ROLES
            .iter()
            .map(|r| r.as_str().to_string())
            .collect(),
        features: V1Features {
            library: caps.canonical.library,
            search: caps.canonical.search,
            streaming: caps.canonical.streaming,
            download: caps.canonical.download,
            artwork: caps.canonical.artwork,
            playlists: caps.canonical.playlists,
            sync: caps.canonical.sync,
            sync_manifest: caps.canonical.sync_manifest,
            import: caps.feature_enabled("import"),
            playback: caps.canonical.playback,
            queue: caps.canonical.queue,
            receivers: caps.canonical.receivers,
            rooms: caps.feature_enabled("rooms"),
            multiroom: caps.canonical.multiroom,
            events: caps.canonical.events,
            transcoding: caps.transcoding_ready,
            token_refresh: caps.feature_enabled("token_refresh"),
            aircat_original_v1: caps.canonical.aircat_original_v1,
            home_tls_spki_pinned: caps.canonical.home_tls_spki_pinned,
            aircat_manifest_v1: caps.canonical.aircat_manifest_v1,
            aircat_authorize_v1: caps.canonical.aircat_authorize_v1,
            aircat_original_download_v1: caps.canonical.aircat_original_download_v1,
            endpoint_identity_proof_v1: true,
            pair_start_v1: true,
        },
        auth: V1AuthInfo {
            required: true,
            strategy: "SERVER_CODE".into(),
            token_refresh: true,
        },
    })
}

/// Public operational discovery diagnostics (`GET /api/v1/discovery/status`, R16-06).
/// Conforms strictly to `vendor/michi-link/schemas/discovery-diagnostics.schema.json`.
/// Exposes zero secrets, tokens, or private keys so operators and clients can diagnose
/// LAN visibility (Whisker multicast, mDNS publishing, interfaces, TLS readiness, and
/// Docker container bridge isolation warnings).
pub async fn build_discovery_diagnostics_json(state: &AppState) -> serde_json::Value {
    let db_ok = sqlx::query_scalar::<_, i64>("SELECT 1")
        .fetch_one(&state.db)
        .await
        .is_ok();
    let http_ready = state
        .http_listener_ready
        .load(std::sync::atomic::Ordering::SeqCst);
    let tls_ready = state.is_aircat_tls_ready().await;
    let tls_port = if tls_ready {
        state.aircat_tls.read().await.as_ref().map(|t| t.tls_port)
    } else {
        None
    };

    let mut snap = state.michi_connect.publisher_snapshot();
    // If publisher hasn't run a cycle yet (e.g. unit test router), still evaluate live host interfaces
    if snap.interfaces.is_empty() {
        let eval = michi_connect::evaluate_system_interfaces();
        snap.interfaces = eval.evaluated;
        snap.advertised_addresses = eval
            .selected
            .into_iter()
            .map(|(_, ip)| ip.to_string())
            .collect();
        snap.bridge_isolation_detected = eval.bridge_isolation_detected;
        snap.warnings = eval.warnings;
    }

    let mut warnings = snap.warnings;
    if !tls_ready {
        warnings.push(
            "HTTPS/TLS is not active yet. Public LAN discovery works, but Home enrollment and AirCat transfers require configuring /config/tls.crt + /config/tls.key (or a trusted HTTPS reverse proxy)."
                .to_string(),
        );
    }

    serde_json::json!({
        "ready": db_ok && http_ready,
        "http_port": state.config.port(),
        "tls_port": tls_port,
        "tls_ready": tls_ready,
        "deployment_platform": state.config.deployment_platform,
        "bridge_isolation_detected": snap.bridge_isolation_detected,
        "whisker": snap.whisker,
        "mdns": snap.mdns,
        "interfaces": snap.interfaces,
        "advertised_addresses": snap.advertised_addresses,
        "warnings": warnings,
    })
}

pub async fn discovery_status_handler(State(state): State<AppState>) -> Json<serde_json::Value> {
    Json(build_discovery_diagnostics_json(&state).await)
}

pub const IDENTITY_PROOF_MAX_ORIGINS: usize = 4096;
pub const IDENTITY_PROOF_WINDOW_SECS: u64 = 60;
pub const IDENTITY_PROOF_MAX_PER_WINDOW: u32 = 10;

/// POST /api/v1/identity/prove (R17-03 / R171-04)
///
/// Public, unauthenticated, strictly rate-limited (10 req/min/IP, hard-capped at
/// `IDENTITY_PROOF_MAX_ORIGINS` concurrent origins to prevent multi-origin OOM)
/// endpoint identity proof-of-possession. Allows clients discovering this server
/// via unsigned mDNS or manual IP to verify live Ed25519 private-key possession
/// without enrollment or TLS. Grants ZERO Home trust, membership, or permissions.
pub async fn identity_prove_handler(
    connect_info: Option<axum::extract::ConnectInfo<std::net::SocketAddr>>,
    headers: axum::http::HeaderMap,
    State(state): State<AppState>,
    Json(body): Json<michi_identity::EndpointIdentityProofRequest>,
) -> Result<
    Json<michi_identity::EndpointIdentityProofResponse>,
    (StatusCode, Json<serde_json::Value>),
> {
    let client_ip = crate::extract_client_ip(connect_info, &headers, &state.config);
    let now = std::time::Instant::now();
    {
        let mut guard = state
            .identity_proof_attempts
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        if guard.len() >= IDENTITY_PROOF_MAX_ORIGINS {
            guard.retain(|_, (_, ts)| {
                now.duration_since(*ts).as_secs() <= IDENTITY_PROOF_WINDOW_SECS
            });
            if guard.len() >= IDENTITY_PROOF_MAX_ORIGINS && !guard.contains_key(&client_ip) {
                return Err((
                    StatusCode::TOO_MANY_REQUESTS,
                    Json(serde_json::json!({
                        "error": {
                            "code": "RATE_LIMITED",
                            "message": "Too many identity proof requests across origins. Retry after 60 seconds.",
                            "details": {}
                        }
                    })),
                ));
            }
        }
        let entry = guard.entry(client_ip).or_insert((0u32, now));
        if now.duration_since(entry.1).as_secs() > IDENTITY_PROOF_WINDOW_SECS {
            *entry = (1, now);
        } else if entry.0 >= IDENTITY_PROOF_MAX_PER_WINDOW {
            return Err((
                StatusCode::TOO_MANY_REQUESTS,
                Json(serde_json::json!({
                    "error": {
                        "code": "RATE_LIMITED",
                        "message": "Too many identity proof requests. Retry after 60 seconds.",
                        "details": {}
                    }
                })),
            ));
        } else {
            entry.0 += 1;
        }
    }

    if !michi_identity::is_valid_endpoint_proof_nonce(&body.client_nonce) {
        return Err((
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({
                "error": {
                    "code": "INVALID_REQUEST",
                    "message": "client_nonce must be 22..=64 URL-safe ASCII characters [A-Za-z0-9_-]",
                    "details": {}
                }
            })),
        ));
    }

    let michi_id = state.identity.michi_id().to_base64url();
    let server_boot_id = state.queue_coordinator.server_boot_id().to_string();
    let issued_at_ms = chrono::Utc::now().timestamp_millis();
    let payload = michi_identity::endpoint_identity_proof_payload(
        &michi_id,
        &server_boot_id,
        &body.client_nonce,
        issued_at_ms,
    );
    let (signature, public_key) = state.identity.sign_base64url(&payload);

    Ok(Json(michi_identity::EndpointIdentityProofResponse {
        identity_scheme: michi_identity::IDENTITY_SCHEME_V1.to_string(),
        proof_domain: std::str::from_utf8(michi_identity::ENDPOINT_PROOF_DOMAIN_V1)
            .unwrap_or("michi-link-endpoint-proof-v1")
            .to_string(),
        michi_id,
        public_key,
        server_boot_id,
        client_nonce: body.client_nonce,
        issued_at_ms,
        signature,
    }))
}

pub async fn health_live_handler() -> &'static str {
    "OK"
}

pub async fn health_ready_handler(
    State(state): State<AppState>,
) -> Result<Json<serde_json::Value>, (StatusCode, Json<serde_json::Value>)> {
    let db_ok = sqlx::query_scalar::<_, i64>("SELECT COUNT(*) FROM tracks")
        .fetch_one(&state.db)
        .await
        .is_ok();

    if db_ok {
        Ok(Json(serde_json::json!({ "status": "ok" })))
    } else {
        Err((
            StatusCode::SERVICE_UNAVAILABLE,
            Json(serde_json::json!({ "status": "error", "message": "database unavailable" })),
        ))
    }
}

pub async fn status_handler(State(state): State<AppState>) -> Json<serde_json::Value> {
    let uptime = state.started_at.elapsed().as_secs();
    let db_ok = sqlx::query_scalar::<_, i64>("SELECT COUNT(*) FROM tracks")
        .fetch_one(&state.db)
        .await
        .is_ok();
    let music_paths: Vec<String> = state
        .config
        .music_paths
        .iter()
        .map(|p| p.display().to_string())
        .collect();

    Json(serde_json::json!({
        "status": "ok",
        "service": "michi-micro-server",
        "name": "Michi Micro Server",
        "version": state.config.version(),
        "port": state.config.port(),
        "server_id": state.server_id(),
        "uptime_seconds": uptime,
        "database": if db_ok { "connected" } else { "disconnected" },
        "music_paths": music_paths,
        "resource_profile": state.config.resource_profile.to_string(),
        "stream_profile": state.config.stream_profile.to_string(),
    }))
}
