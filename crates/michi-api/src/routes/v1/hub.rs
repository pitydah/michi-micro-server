use axum::{
    extract::{Extension, State},
    http::{header, HeaderMap, StatusCode},
    Json,
};
use serde::Deserialize;
use sha2::{Digest, Sha256};

use crate::access::AuthenticatedPrincipal;
use crate::routes::v1::settings::{
    persist_config_snapshot, read_config_snapshot, CONFIG_WRITE_LOCK,
};
use crate::AppState;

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

/// GET /api/v1/hub/summary (MSH10 / V39)
///
/// Returns a strictly sanitized operational summary of Michi Hub without exposing
/// host filesystem paths, credentials, tokens, or network internals.
pub async fn hub_summary_handler(
    State(state): State<AppState>,
    Extension(principal): Extension<AuthenticatedPrincipal>,
) -> Result<Json<serde_json::Value>, (StatusCode, Json<serde_json::Value>)> {
    let (total_tracks, catalog_revision) = michi_db::count_tracks_and_revision(&state.db)
        .await
        .map_err(|e| {
            v1_error(
                StatusCode::INTERNAL_SERVER_ERROR,
                "DATABASE_ERROR",
                &e.to_string(),
            )
        })?;
    let total_playlists: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM playlists")
        .fetch_one(&state.db)
        .await
        .unwrap_or(0);

    let snap = state.playback_engine.snapshot().await.ok();
    let aircat_ready =
        !state.home_root_authority.home_id().is_empty() && state.is_aircat_tls_ready().await;
    let disabled = state.disabled_modules.read().await;
    let services = serde_json::json!({
        "playback": !disabled.contains("playback"),
        "sync": !disabled.contains("sync"),
        "stream": !disabled.contains("stream"),
        "scan": !disabled.contains("scan"),
        "backup": !disabled.contains("backup"),
        "aircat": aircat_ready,
    });
    drop(disabled);

    // Sanitized storage root aliases (NEVER expose physical host paths!)
    let storage_roots = crate::routes::v1::aircat_push::describe_destination_roots(&state);
    let import_writable_available = storage_roots
        .iter()
        .any(|r| r.get("writable").and_then(|v| v.as_bool()) == Some(true));

    Ok(Json(serde_json::json!({
        "schema": "michi.hub.summary.v1",
        "service": "michi-micro-server",
        "version": state.config.version(),
        "platform": state.config.deployment_platform,
        "server_identity": state.identity.michi_id(),
        "uptime_secs": state.started_at.elapsed().as_secs(),
        "caller_principal_id": principal.principal_id,
        "library": {
            "total_tracks": total_tracks,
            "total_playlists": total_playlists,
            "catalog_revision": catalog_revision,
        },
        "storage": {
            "root_count": storage_roots.len(),
            "import_writable_available": import_writable_available,
            "roots": storage_roots,
        },
        "playback": {
            "playing": snap.as_ref().map(|s| s.is_playing()).unwrap_or(false),
            "lifecycle": snap.as_ref().map(|s| s.lifecycle.as_str()).unwrap_or("idle"),
            "has_output": snap.as_ref().and_then(|s| s.output.as_ref()).is_some(),
        },
        "services": services,
    })))
}

/// GET /api/v1/activity/my (MSH09 / V40)
///
/// Returns ONLY the authenticated principal's own transfer and sync jobs (zero cross-principal
/// leakage and zero physical host paths).
pub async fn activity_my_handler(
    State(state): State<AppState>,
    Extension(principal): Extension<AuthenticatedPrincipal>,
) -> Result<Json<serde_json::Value>, (StatusCode, Json<serde_json::Value>)> {
    let push_sessions =
        michi_db::list_aircat_push_sessions_for_owner(&state.db, &principal.principal_id, 50)
            .await
            .map_err(|e| {
                v1_error(
                    StatusCode::INTERNAL_SERVER_ERROR,
                    "DATABASE_ERROR",
                    &e.to_string(),
                )
            })?;

    let mut aircat_pushes: Vec<serde_json::Value> = Vec::with_capacity(push_sessions.len());
    for s in push_sessions {
        let ext = michi_db::get_aircat_push_session_ext(&state.db, &s.session_id)
            .await
            .ok()
            .flatten();
        aircat_pushes.push(serde_json::json!({
            "session_id": s.session_id,
            "state": s.state,
            "index_state": ext.as_ref().map(|e| e.index_state.as_str()).unwrap_or("NONE"),
            "destination_root_id": ext.as_ref().map(|e| e.destination_root_id.as_str()).unwrap_or("default"),
            "receipt_id": ext.as_ref().and_then(|e| e.receipt_id.as_deref()),
            "can_retry": s.state == "IMPORT_PENDING",
            "filename": s.safe_filename,
            "declared_size_bytes": s.declared_size_bytes,
            "received_bytes": s.received_bytes,
            "published_track_id": s.published_track_id,
            "error_code": s.error_code,
            "created_at": s.created_at,
            "updated_at": s.updated_at,
        }));
    }

    let sync_rows = sqlx::query_as::<_, (String, String, String, i64, i64, String, String)>(
        "SELECT id, filename, status, file_size, total_chunks, created_at, updated_at
         FROM sync_uploads
         WHERE uploaded_by = ?
         ORDER BY created_at DESC LIMIT 50",
    )
    .bind(&principal.principal_id)
    .fetch_all(&state.db)
    .await
    .map_err(|e| {
        v1_error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "DATABASE_ERROR",
            &e.to_string(),
        )
    })?;

    let sync_uploads: Vec<serde_json::Value> = sync_rows
        .into_iter()
        .map(
            |(id, filename, status, file_size, total_chunks, created_at, updated_at)| {
                serde_json::json!({
                    "file_id": id,
                    "filename": filename,
                    "status": status,
                    "file_size": file_size,
                    "total_chunks": total_chunks,
                    "created_at": created_at,
                    "updated_at": updated_at,
                })
            },
        )
        .collect();

    Ok(Json(serde_json::json!({
        "principal_id": principal.principal_id,
        "aircat_pushes": aircat_pushes,
        "sync_uploads": sync_uploads,
    })))
}

// ── Whitelisted Delegated Safe Settings with CAS (MSH10 / V41) ───────────────

const SAFE_SETTINGS_FIELDS: &[&str] = &[
    "language",
    "theme",
    "sidebar_collapsed",
    "cover_art_enabled",
    "scrobble_enabled",
    "auto_backup_enabled",
    "backup_max_keep",
    "max_remote_bitrate",
];

fn safe_settings_snapshot(cfg: &michi_config::Config) -> serde_json::Value {
    serde_json::json!({
        "language": cfg.language,
        "theme": cfg.ui.theme,
        "sidebar_collapsed": cfg.ui.sidebar_collapsed,
        "cover_art_enabled": cfg.ui.cover_art_enabled,
        "scrobble_enabled": cfg.scrobble_enabled,
        "auto_backup_enabled": cfg.auto_backup_enabled,
        "backup_max_keep": cfg.backup_max_keep,
        "max_remote_bitrate": cfg.max_remote_bitrate,
    })
}

fn safe_settings_revision(snapshot: &serde_json::Value) -> String {
    let digest = hex::encode(Sha256::digest(
        serde_json::to_vec(snapshot).unwrap_or_default(),
    ));
    format!("safe-{}", &digest[..16])
}

/// GET /api/v1/settings/safe
pub async fn get_safe_settings_handler(
    State(state): State<AppState>,
) -> Result<(HeaderMap, Json<serde_json::Value>), (StatusCode, Json<serde_json::Value>)> {
    let lock = state.get_module_transition_lock(CONFIG_WRITE_LOCK).await;
    let _guard = lock.lock().await;
    let cfg = read_config_snapshot(&state.config)?;
    let values = safe_settings_snapshot(&cfg);
    let revision = safe_settings_revision(&values);

    let mut headers = HeaderMap::new();
    if let Ok(v) = header::HeaderValue::from_str(&format!("\"{revision}\"")) {
        headers.insert(header::ETAG, v);
    }

    Ok((
        headers,
        Json(serde_json::json!({
            "revision": revision,
            "allowed_fields": SAFE_SETTINGS_FIELDS,
            "settings": values,
        })),
    ))
}

#[derive(Debug, Deserialize)]
pub struct UpdateSafeSettingsBody {
    pub expected_revision: Option<String>,
    pub settings: serde_json::Map<String, serde_json::Value>,
}

/// PUT /api/v1/settings/safe
///
/// Updates ONLY whitelisted non-security operational settings with strict Compare-And-Swap
/// revision fencing (`expected_revision` or `If-Match`). Any attempt to modify auth, network,
/// paths, or unknown fields is rejected fail-closed with `403 FIELD_NOT_DELEGATABLE`.
pub async fn update_safe_settings_handler(
    State(state): State<AppState>,
    Extension(principal): Extension<AuthenticatedPrincipal>,
    headers: HeaderMap,
    Json(body): Json<UpdateSafeSettingsBody>,
) -> Result<(HeaderMap, Json<serde_json::Value>), (StatusCode, Json<serde_json::Value>)> {
    if body.settings.is_empty() {
        return Err(v1_error(
            StatusCode::BAD_REQUEST,
            "VALIDATION_ERROR",
            "settings object must contain at least one allowed field",
        ));
    }

    // Strict allowlist check BEFORE acquiring write lock
    for key in body.settings.keys() {
        if !SAFE_SETTINGS_FIELDS.contains(&key.as_str()) {
            return Err(v1_error(
                StatusCode::FORBIDDEN,
                "FIELD_NOT_DELEGATABLE",
                &format!("field '{key}' is not delegatable via safe settings"),
            ));
        }
    }

    let if_match = headers
        .get(header::IF_MATCH)
        .and_then(|v| v.to_str().ok())
        .map(|s| s.trim().trim_matches('"').to_string())
        .filter(|s| !s.is_empty());
    if let (Some(ref h), Some(ref b)) = (&if_match, &body.expected_revision) {
        if h != b {
            return Err(v1_error(
                StatusCode::BAD_REQUEST,
                "CONFLICTING_REVISION_PRECONDITION",
                "If-Match header conflicts with expected_revision body field",
            ));
        }
    }
    let expected_rev = if_match.or(body.expected_revision).ok_or_else(|| {
        v1_error(
            StatusCode::PRECONDITION_REQUIRED,
            "REVISION_REQUIRED",
            "expected_revision or If-Match header is required for safe settings updates",
        )
    })?;

    let lock = state.get_module_transition_lock(CONFIG_WRITE_LOCK).await;
    let _guard = lock.lock().await;

    // R3-A02 / R3-B02 mutation fence: re-validate live revocation inside CONFIG_WRITE_LOCK
    let _fresh = crate::auth::revalidate_principal_at_mutation_boundary(
        &state,
        &principal,
        crate::access::AccessScope::SettingsWriteSafe,
    )
    .await?;

    let mut cfg = read_config_snapshot(&state.config)?;
    let current_snap = safe_settings_snapshot(&cfg);
    let current_rev = safe_settings_revision(&current_snap);

    if expected_rev != current_rev {
        return Err((
            StatusCode::CONFLICT,
            Json(serde_json::json!({
                "error": {
                    "code": "SETTINGS_REVISION_CONFLICT",
                    "message": "safe settings revision mismatch; refresh and retry",
                    "details": {
                        "expected_revision": expected_rev,
                        "actual_revision": current_rev,
                    }
                }
            })),
        ));
    }

    for (key, val) in &body.settings {
        match key.as_str() {
            "language" => {
                let s = val.as_str().ok_or_else(|| {
                    v1_error(
                        StatusCode::BAD_REQUEST,
                        "INVALID_FIELD",
                        "language must be string",
                    )
                })?;
                if !matches!(
                    s,
                    "en" | "es" | "de" | "fr" | "it" | "ja" | "pt" | "ru" | "zh"
                ) {
                    return Err(v1_error(
                        StatusCode::BAD_REQUEST,
                        "INVALID_FIELD",
                        "language must be one of the 9 supported locales (en, es, de, fr, it, ja, pt, ru, zh)",
                    ));
                }
                cfg.language = s.to_string();
            }
            "theme" => {
                let s = val.as_str().ok_or_else(|| {
                    v1_error(
                        StatusCode::BAD_REQUEST,
                        "INVALID_FIELD",
                        "theme must be string",
                    )
                })?;
                if !matches!(s, "dark" | "light" | "system") {
                    return Err(v1_error(
                        StatusCode::BAD_REQUEST,
                        "INVALID_FIELD",
                        "theme must be 'dark', 'light', or 'system'",
                    ));
                }
                cfg.ui.theme = s.to_string();
            }
            "sidebar_collapsed" => {
                cfg.ui.sidebar_collapsed = val.as_bool().ok_or_else(|| {
                    v1_error(
                        StatusCode::BAD_REQUEST,
                        "INVALID_FIELD",
                        "sidebar_collapsed must be boolean",
                    )
                })?;
            }
            "cover_art_enabled" => {
                cfg.ui.cover_art_enabled = val.as_bool().ok_or_else(|| {
                    v1_error(
                        StatusCode::BAD_REQUEST,
                        "INVALID_FIELD",
                        "cover_art_enabled must be boolean",
                    )
                })?;
            }
            "scrobble_enabled" => {
                cfg.scrobble_enabled = val.as_bool().ok_or_else(|| {
                    v1_error(
                        StatusCode::BAD_REQUEST,
                        "INVALID_FIELD",
                        "scrobble_enabled must be boolean",
                    )
                })?;
            }
            "auto_backup_enabled" => {
                cfg.auto_backup_enabled = val.as_bool().ok_or_else(|| {
                    v1_error(
                        StatusCode::BAD_REQUEST,
                        "INVALID_FIELD",
                        "auto_backup_enabled must be boolean",
                    )
                })?;
            }
            "backup_max_keep" => {
                let n = val.as_u64().ok_or_else(|| {
                    v1_error(
                        StatusCode::BAD_REQUEST,
                        "INVALID_FIELD",
                        "backup_max_keep must be integer 1..=90",
                    )
                })?;
                if !(1..=90).contains(&n) {
                    return Err(v1_error(
                        StatusCode::BAD_REQUEST,
                        "INVALID_FIELD",
                        "backup_max_keep must be between 1 and 90",
                    ));
                }
                cfg.backup_max_keep = n as u32;
            }
            "max_remote_bitrate" => {
                let n = val.as_u64().ok_or_else(|| {
                    v1_error(
                        StatusCode::BAD_REQUEST,
                        "INVALID_FIELD",
                        "max_remote_bitrate must be integer 64000..=1411200",
                    )
                })?;
                if !(64_000..=1_411_200).contains(&n) {
                    return Err(v1_error(
                        StatusCode::BAD_REQUEST,
                        "INVALID_FIELD",
                        "max_remote_bitrate must be between 64000 and 1411200",
                    ));
                }
                cfg.max_remote_bitrate = n as u32;
            }
            _ => unreachable!(),
        }
    }

    persist_config_snapshot(&cfg)?;
    let next_snap = safe_settings_snapshot(&cfg);
    let next_rev = safe_settings_revision(&next_snap);

    let mut resp_headers = HeaderMap::new();
    if let Ok(v) = header::HeaderValue::from_str(&format!("\"{next_rev}\"")) {
        resp_headers.insert(header::ETAG, v);
    }

    Ok((
        resp_headers,
        Json(serde_json::json!({
            "status": "updated",
            "revision": next_rev,
            "settings": next_snap,
        })),
    ))
}
