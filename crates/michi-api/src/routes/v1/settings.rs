use crate::AppState;
use axum::{extract::State, http::StatusCode, Json};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

// Shared wire representation: compare the same values returned by GET, not serialized Rust enum names.
fn settings_values(cfg: &michi_config::Config) -> serde_json::Value {
    serde_json::json!({
        "resource_profile": cfg.resource_profile.to_string(),
        "stream_profile": cfg.stream_profile.to_string(),
        "format_policy": cfg.format_policy.to_string(),
        "language": cfg.language,
        "theme": cfg.ui.theme,
        "sidebar_collapsed": cfg.ui.sidebar_collapsed,
        "cover_art_enabled": cfg.ui.cover_art_enabled,
        "effective_scan_workers": cfg.resource_profile.scan_concurrency(),
        "effective_transcode_workers": cfg.resource_profile.max_transcodes(),
        "effective_db_pool": cfg.resource_profile.db_pool_size(),
        "auto_backup_enabled": cfg.auto_backup_enabled,
        "backup_max_keep": cfg.backup_max_keep,
        "job_max_concurrent": cfg.job_max_concurrent,
        "reconnect_delay_max": cfg.reconnect_delay_max,
        "max_remote_bitrate": cfg.max_remote_bitrate,
        "remote_sync": cfg.remote_sync,
        "scrobble_enabled": cfg.scrobble_enabled,
        "dev_mode": cfg.dev_mode,
        "sync_name": cfg.sync_name,
        "sync_peers": cfg.sync_peers,
    })
}

pub(crate) const CONFIG_WRITE_LOCK: &str = "webui_settings_write";

// Caller holds CONFIG_WRITE_LOCK for mutations. Read-only callers may use the atomic snapshot.
pub(crate) fn read_config_snapshot(
    startup: &michi_config::Config,
) -> Result<michi_config::Config, (StatusCode, Json<serde_json::Value>)> {
    let disk = startup.read_file_config();
    if !configured_file_available(&startup.config_path.join("config.json"), disk.is_some()) {
        return Err(v1_error(
            StatusCode::CONFLICT,
            "SETTINGS_CONFLICT",
            "saved configuration could not be read",
            None,
        ));
    }
    Ok(disk.unwrap_or_else(|| startup.clone()))
}

pub(crate) fn persist_config_snapshot(
    cfg: &michi_config::Config,
) -> Result<(), (StatusCode, Json<serde_json::Value>)> {
    let save_error = || {
        v1_error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "SAVE_ERROR",
            "configuration could not be persisted or durability could not be confirmed",
            None,
        )
    };
    let json = serde_json::to_vec_pretty(cfg).map_err(|_| save_error())?;
    atomic_settings_write(&cfg.config_path.join("config.json"), &json).map_err(|_| save_error())
}

fn configured_file_available(path: &std::path::Path, has_config: bool) -> bool {
    match std::fs::symlink_metadata(path) {
        Ok(metadata) => metadata.is_file() && has_config,
        Err(err) => err.kind() == std::io::ErrorKind::NotFound && !has_config,
    }
}

// Write an entire validated snapshot in the same directory; never truncate the live file.
fn atomic_settings_write(path: &std::path::Path, bytes: &[u8]) -> std::io::Result<()> {
    use std::io::Write;
    let parent = path
        .parent()
        .ok_or_else(|| std::io::Error::from(std::io::ErrorKind::InvalidInput))?;
    std::fs::create_dir_all(parent)?;
    let mut temp = tempfile::NamedTempFile::new_in(parent)?;
    temp.write_all(bytes)?;
    temp.as_file().sync_all()?;
    temp.persist(path).map_err(|err| err.error)?;
    #[cfg(unix)]
    std::fs::File::open(parent)?.sync_all()?;
    Ok(())
}

fn sync_peers_revision(peers: &[String]) -> String {
    // JSON preserves exact order and string boundaries; this is a concurrency token, not authorization.
    hex::encode(Sha256::digest(
        serde_json::to_vec(peers).expect("string list serialization"),
    ))
}

fn v1_error(
    status: StatusCode,
    code: &str,
    message: &str,
    field: Option<&str>,
) -> (StatusCode, Json<serde_json::Value>) {
    let mut details = serde_json::Map::new();
    if let Some(f) = field {
        details.insert(
            "field".to_string(),
            serde_json::Value::String(f.to_string()),
        );
    }
    (
        status,
        Json(serde_json::json!({
            "error": {
                "code": code,
                "message": message,
                "details": details
            }
        })),
    )
}

#[derive(Serialize)]
pub struct SettingsResponse {
    pub port: u16,
    pub music_paths: Vec<String>,
    pub resource_profile: String,
    pub resource_profile_human: String,
    pub stream_profile: String,
    pub stream_profile_human: String,
    pub format_policy: String,
    pub format_policy_human: String,
    pub effective_scan_workers: usize,
    pub effective_transcode_workers: usize,
    pub effective_db_pool: u32,
    pub sync_peers: Vec<String>,
    pub sync_name: String,
    pub cors_origin: Option<String>,
    pub auth_enabled: bool,
    pub dev_mode: bool,
    pub scrobble_enabled: bool,
    pub ffmpeg_available: bool,
    pub language: String,
    pub theme: String,
    pub sidebar_collapsed: bool,
    pub cover_art_enabled: bool,
    pub auto_backup_enabled: bool,
    pub backup_max_keep: u32,
    pub job_max_concurrent: u32,
    pub reconnect_delay_max: u32,
    pub max_remote_bitrate: u32,
    pub remote_sync: bool,
    pub version: String,
    pub deployment_platform: String,
    pub commit: Option<String>,
    pub active: serde_json::Value,
    pub configured: serde_json::Value,
    pub restart_required: bool,
    pub pending_restart_fields: Vec<String>,
    pub effective_sources: std::collections::HashMap<String, String>,
    pub env_overrides: Vec<String>,
    pub sync_peers_revision: Option<String>,
    pub configured_available: bool,
}

pub async fn get_settings_handler(State(state): State<AppState>) -> Json<SettingsResponse> {
    let lock = state.get_module_transition_lock(CONFIG_WRITE_LOCK).await;
    let _guard = lock.lock().await;
    let cfg = &state.config;
    let disk_cfg = cfg.read_file_config();
    let env_overrides_set = michi_config::Config::get_env_overrides();

    let all_fields = [
        "resource_profile",
        "stream_profile",
        "format_policy",
        "auto_backup_enabled",
        "backup_max_keep",
        "job_max_concurrent",
        "reconnect_delay_max",
        "max_remote_bitrate",
        "remote_sync",
        "scrobble_enabled",
        "dev_mode",
        "sync_name",
        "sync_peers",
    ];

    let mut effective_sources = std::collections::HashMap::new();
    for f in all_fields {
        if env_overrides_set.contains(f) {
            effective_sources.insert(f.to_string(), "environment".to_string());
        } else if disk_cfg.is_some() {
            effective_sources.insert(f.to_string(), "file".to_string());
        } else {
            effective_sources.insert(f.to_string(), "default".to_string());
        }
    }

    let mut pending_restart_fields = Vec::new();
    if let Some(ref d) = disk_cfg {
        if d.resource_profile != cfg.resource_profile
            && !env_overrides_set.contains("resource_profile")
        {
            pending_restart_fields.push("resource_profile".to_string());
        }
        if d.stream_profile != cfg.stream_profile && !env_overrides_set.contains("stream_profile") {
            pending_restart_fields.push("stream_profile".to_string());
        }
        if d.format_policy != cfg.format_policy && !env_overrides_set.contains("format_policy") {
            pending_restart_fields.push("format_policy".to_string());
        }
        if d.auto_backup_enabled != cfg.auto_backup_enabled
            && !env_overrides_set.contains("auto_backup_enabled")
        {
            pending_restart_fields.push("auto_backup_enabled".to_string());
        }
        if d.backup_max_keep != cfg.backup_max_keep
            && !env_overrides_set.contains("backup_max_keep")
        {
            pending_restart_fields.push("backup_max_keep".to_string());
        }
        if d.job_max_concurrent != cfg.job_max_concurrent
            && !env_overrides_set.contains("job_max_concurrent")
        {
            pending_restart_fields.push("job_max_concurrent".to_string());
        }
        if d.reconnect_delay_max != cfg.reconnect_delay_max
            && !env_overrides_set.contains("reconnect_delay_max")
        {
            pending_restart_fields.push("reconnect_delay_max".to_string());
        }
        if d.max_remote_bitrate != cfg.max_remote_bitrate
            && !env_overrides_set.contains("max_remote_bitrate")
        {
            pending_restart_fields.push("max_remote_bitrate".to_string());
        }
        if d.remote_sync != cfg.remote_sync && !env_overrides_set.contains("remote_sync") {
            pending_restart_fields.push("remote_sync".to_string());
        }
        if d.scrobble_enabled != cfg.scrobble_enabled
            && !env_overrides_set.contains("scrobble_enabled")
        {
            pending_restart_fields.push("scrobble_enabled".to_string());
        }
        if d.dev_mode != cfg.dev_mode && !env_overrides_set.contains("dev_mode") {
            pending_restart_fields.push("dev_mode".to_string());
        }
        if d.sync_name != cfg.sync_name && !env_overrides_set.contains("sync_name") {
            pending_restart_fields.push("sync_name".to_string());
        }
        if d.sync_peers != cfg.sync_peers && !env_overrides_set.contains("sync_peers") {
            pending_restart_fields.push("sync_peers".to_string());
        }
    }

    let restart_required = !pending_restart_fields.is_empty();

    let active_val = settings_values(cfg);
    let configured_val = disk_cfg
        .as_ref()
        .map(settings_values)
        .unwrap_or_else(|| active_val.clone());
    let configured_available =
        configured_file_available(&cfg.config_path.join("config.json"), disk_cfg.is_some());

    let revision = if !configured_available {
        None
    } else if let Some(ref disk) = disk_cfg {
        Some(sync_peers_revision(&disk.sync_peers))
    } else if matches!(cfg.config_path.join("config.json").try_exists(), Ok(false)) {
        Some(sync_peers_revision(&cfg.sync_peers))
    } else {
        None
    };
    let mut env_overrides_list: Vec<String> = env_overrides_set.into_iter().collect();
    env_overrides_list.sort();

    Json(SettingsResponse {
        port: cfg.port(),
        music_paths: cfg
            .music_paths
            .iter()
            .map(|p| p.display().to_string())
            .collect(),
        resource_profile: cfg.resource_profile.to_string(),
        resource_profile_human: cfg.human_resource_profile(),
        stream_profile: cfg.stream_profile.to_string(),
        stream_profile_human: cfg.human_stream_profile(),
        format_policy: cfg.format_policy.to_string(),
        format_policy_human: cfg.human_format_policy(),
        effective_scan_workers: cfg.resource_profile.scan_concurrency(),
        effective_transcode_workers: cfg.resource_profile.max_transcodes(),
        effective_db_pool: cfg.resource_profile.db_pool_size(),
        sync_peers: cfg.sync_peers.clone(),
        sync_name: cfg.sync_name.clone(),
        cors_origin: cfg.cors_origin.clone(),
        auth_enabled: cfg.auth_enabled,
        dev_mode: cfg.dev_mode,
        scrobble_enabled: cfg.scrobble_enabled,
        ffmpeg_available: michi_streaming::check_ffmpeg(),
        language: disk_cfg
            .as_ref()
            .map(|d| d.language.clone())
            .unwrap_or_else(|| cfg.language.clone()),
        theme: disk_cfg
            .as_ref()
            .map(|d| d.ui.theme.clone())
            .unwrap_or_else(|| cfg.ui.theme.clone()),
        sidebar_collapsed: disk_cfg
            .as_ref()
            .map(|d| d.ui.sidebar_collapsed)
            .unwrap_or(cfg.ui.sidebar_collapsed),
        cover_art_enabled: disk_cfg
            .as_ref()
            .map(|d| d.ui.cover_art_enabled)
            .unwrap_or(cfg.ui.cover_art_enabled),
        auto_backup_enabled: cfg.auto_backup_enabled,
        backup_max_keep: cfg.backup_max_keep,
        job_max_concurrent: cfg.job_max_concurrent,
        reconnect_delay_max: cfg.reconnect_delay_max,
        max_remote_bitrate: cfg.max_remote_bitrate,
        remote_sync: cfg.remote_sync,
        version: cfg.version().to_string(),
        deployment_platform: cfg.deployment_platform.clone(),
        commit: crate::assets::build_commit(),
        active: active_val,
        configured: configured_val,
        restart_required,
        pending_restart_fields,
        effective_sources,
        env_overrides: env_overrides_list,
        sync_peers_revision: revision,
        configured_available,
    })
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct ExpectedSettingValue {
    pub field: String,
    pub value: serde_json::Value,
}

#[derive(Deserialize, Serialize)]
pub struct UpdateSettingsBody {
    pub resource_profile: Option<String>,
    pub stream_profile: Option<String>,
    pub format_policy: Option<String>,
    pub language: Option<String>,
    pub theme: Option<String>,
    pub sidebar_collapsed: Option<bool>,
    pub cover_art_enabled: Option<bool>,
    pub auto_backup_enabled: Option<bool>,
    pub backup_max_keep: Option<u32>,
    pub job_max_concurrent: Option<u32>,
    pub reconnect_delay_max: Option<u32>,
    pub max_remote_bitrate: Option<u32>,
    pub remote_sync: Option<bool>,
    pub scrobble_enabled: Option<bool>,
    pub dev_mode: Option<bool>,
    pub sync_name: Option<String>,
    pub sync_peers: Option<Vec<String>>,
    /// Optional compare-and-set precondition; existing clients may omit it.
    pub expected_sync_peers_revision: Option<String>,
    /// Optional scalar CAS, one requested field only. Legacy callers can omit this.
    pub expected_setting_value: Option<ExpectedSettingValue>,
}

fn validate_scalar_precondition(
    body: &UpdateSettingsBody,
    configured: &serde_json::Value,
    overrides: &std::collections::HashSet<String>,
) -> Result<(), (StatusCode, Json<serde_json::Value>)> {
    let Some(expected) = &body.expected_setting_value else {
        return Ok(());
    };
    let serialized = serde_json::to_value(body).expect("settings request serialization");
    let fields: Vec<_> = serialized
        .as_object()
        .expect("settings object")
        .iter()
        .filter(|(key, value)| !key.starts_with("expected_") && !value.is_null())
        .map(|(key, _)| key.as_str())
        .collect();
    if fields.as_slice() != [expected.field.as_str()]
        || expected.field == "sync_peers"
        || body.expected_sync_peers_revision.is_some()
    {
        return Err(v1_error(
            StatusCode::BAD_REQUEST,
            "VALIDATION_ERROR",
            "scalar precondition must match exactly one scalar setting",
            None,
        ));
    }
    if overrides.contains(&expected.field)
        || configured.get(expected.field.as_str()) != Some(&expected.value)
    {
        return Err(v1_error(
            StatusCode::CONFLICT,
            "SETTINGS_CONFLICT",
            "setting changed or is managed by the environment; reload before editing",
            Some(&expected.field),
        ));
    }
    Ok(())
}

pub async fn update_settings_handler(
    State(state): State<AppState>,
    Json(body): Json<UpdateSettingsBody>,
) -> Result<Json<serde_json::Value>, (StatusCode, Json<serde_json::Value>)> {
    // 1. Strict Validation of Enums
    let parsed_resource_profile = if let Some(ref v) = body.resource_profile {
        Some(
            michi_core::ResourceProfile::from_config_str_strict(v).map_err(|e| {
                v1_error(
                    StatusCode::BAD_REQUEST,
                    "VALIDATION_ERROR",
                    e,
                    Some("resource_profile"),
                )
            })?,
        )
    } else {
        None
    };

    let parsed_stream_profile = if let Some(ref v) = body.stream_profile {
        Some(
            michi_core::StreamProfile::from_config_str_strict(v).map_err(|e| {
                v1_error(
                    StatusCode::BAD_REQUEST,
                    "VALIDATION_ERROR",
                    e,
                    Some("stream_profile"),
                )
            })?,
        )
    } else {
        None
    };

    let parsed_format_policy = if let Some(ref v) = body.format_policy {
        Some(
            michi_core::AudioFormatPolicy::from_config_str_strict(v).map_err(|e| {
                v1_error(
                    StatusCode::BAD_REQUEST,
                    "VALIDATION_ERROR",
                    e,
                    Some("format_policy"),
                )
            })?,
        )
    } else {
        None
    };

    // 2. Strict Range and Format Validation
    if let Some(v) = body.job_max_concurrent {
        if !(1..=32).contains(&v) {
            return Err(v1_error(
                StatusCode::BAD_REQUEST,
                "VALIDATION_ERROR",
                "job_max_concurrent must be between 1 and 32",
                Some("job_max_concurrent"),
            ));
        }
    }

    if let Some(v) = body.backup_max_keep {
        if !(1..=100).contains(&v) {
            return Err(v1_error(
                StatusCode::BAD_REQUEST,
                "VALIDATION_ERROR",
                "backup_max_keep must be between 1 and 100",
                Some("backup_max_keep"),
            ));
        }
    }

    if let Some(v) = body.reconnect_delay_max {
        if !(5..=3600).contains(&v) {
            return Err(v1_error(
                StatusCode::BAD_REQUEST,
                "VALIDATION_ERROR",
                "reconnect_delay_max must be between 5 and 3600 seconds",
                Some("reconnect_delay_max"),
            ));
        }
    }

    if let Some(v) = body.max_remote_bitrate {
        if !(32000..=20000000).contains(&v) {
            return Err(v1_error(
                StatusCode::BAD_REQUEST,
                "VALIDATION_ERROR",
                "max_remote_bitrate must be between 32000 and 20000000 bps",
                Some("max_remote_bitrate"),
            ));
        }
    }

    if let Some(ref peers) = body.sync_peers {
        for peer in peers {
            let is_http_origin = reqwest::Url::parse(peer)
                .ok()
                .is_some_and(|url| matches!(url.scheme(), "http" | "https"));
            if !is_http_origin || crate::sync_peer_endpoint(peer).is_none() {
                return Err(v1_error(
                    StatusCode::BAD_REQUEST,
                    "VALIDATION_ERROR",
                    "sync peer must be an HTTP(S) origin or the /api/sync endpoint without credentials, query or fragment",
                    Some("sync_peers"),
                ));
            }
        }
    }

    // Serialize GET/PUT within this API instance. This is not a lock on external file writers.
    let lock = state.get_module_transition_lock(CONFIG_WRITE_LOCK).await;
    let _guard = lock.lock().await;
    if body.sync_peers.is_some() && michi_config::Config::get_env_overrides().contains("sync_peers")
    {
        return Err(v1_error(
            StatusCode::CONFLICT,
            "SETTINGS_CONFLICT",
            "sync peers are managed by the environment",
            Some("sync_peers"),
        ));
    }
    // Every settings mutation persists the whole config, not only the requested field.
    let mut cfg = read_config_snapshot(&state.config)?;
    validate_scalar_precondition(
        &body,
        &settings_values(&cfg),
        &michi_config::Config::get_env_overrides(),
    )?;
    if let Some(ref expected) = body.expected_sync_peers_revision {
        if body.sync_peers.is_none() || expected != &sync_peers_revision(&cfg.sync_peers) {
            return Err(v1_error(
                StatusCode::CONFLICT,
                "SETTINGS_CONFLICT",
                "sync peers changed; reload before editing",
                Some("sync_peers"),
            ));
        }
    }

    if let Some(rp) = parsed_resource_profile {
        cfg.resource_profile = rp;
    }
    if let Some(sp) = parsed_stream_profile {
        cfg.stream_profile = sp;
    }
    if let Some(fp) = parsed_format_policy {
        cfg.format_policy = fp;
    }
    if let Some(ref v) = body.language {
        cfg.language = v.clone();
    }
    if let Some(ref v) = body.theme {
        cfg.ui.theme = v.clone();
    }
    if let Some(v) = body.sidebar_collapsed {
        cfg.ui.sidebar_collapsed = v;
    }
    if let Some(v) = body.cover_art_enabled {
        cfg.ui.cover_art_enabled = v;
    }
    if let Some(v) = body.auto_backup_enabled {
        cfg.auto_backup_enabled = v;
    }
    if let Some(v) = body.backup_max_keep {
        cfg.backup_max_keep = v;
    }
    if let Some(v) = body.job_max_concurrent {
        cfg.job_max_concurrent = v;
    }
    if let Some(v) = body.reconnect_delay_max {
        cfg.reconnect_delay_max = v;
    }
    if let Some(v) = body.max_remote_bitrate {
        cfg.max_remote_bitrate = v;
    }
    if let Some(v) = body.remote_sync {
        cfg.remote_sync = v;
    }
    if let Some(v) = body.scrobble_enabled {
        cfg.scrobble_enabled = v;
    }
    if let Some(v) = body.dev_mode {
        cfg.dev_mode = v;
    }
    if let Some(ref v) = body.sync_name {
        cfg.sync_name = v.clone();
    }
    if let Some(ref v) = body.sync_peers {
        cfg.sync_peers = v.clone();
    }

    persist_config_snapshot(&cfg)?;

    // Restart required for all settings except UI preferences
    let restart_required = body.resource_profile.is_some()
        || body.stream_profile.is_some()
        || body.format_policy.is_some()
        || body.auto_backup_enabled.is_some()
        || body.backup_max_keep.is_some()
        || body.job_max_concurrent.is_some()
        || body.reconnect_delay_max.is_some()
        || body.max_remote_bitrate.is_some()
        || body.remote_sync.is_some()
        || body.scrobble_enabled.is_some()
        || body.dev_mode.is_some()
        || body.sync_name.is_some()
        || body.sync_peers.is_some();

    Ok(Json(serde_json::json!({
        "status": "settings_updated",
        "restart_required": restart_required,
        "note": if restart_required { serde_json::Value::String("Some settings require a restart to take effect".into()) } else { serde_json::Value::Null }
    })))
}

#[cfg(test)]
mod qh_sync_peer_revision_tests {
    use super::*;
    #[test]
    fn existing_unreadable_config_blocks_all_settings_mutations() {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("config.json");
        assert!(configured_file_available(&path, false));
        std::fs::write(&path, b"bad json").unwrap();
        assert!(!configured_file_available(&path, false));
        assert!(configured_file_available(&path, true));
        std::fs::remove_file(&path).unwrap();
        std::fs::create_dir(&path).unwrap();
        assert!(!configured_file_available(&path, false));
    }
    #[test]
    fn scalar_precondition_is_field_scoped_and_type_exact() {
        let configured = serde_json::json!({"theme":"dark", "job_max_concurrent":2});
        let mut overrides = std::collections::HashSet::new();
        let request = |value| serde_json::from_value::<UpdateSettingsBody>(value).unwrap();
        let good = request(
            serde_json::json!({"theme":"light", "expected_setting_value":{"field":"theme","value":"dark"}}),
        );
        assert!(validate_scalar_precondition(&good, &configured, &overrides).is_ok());
        assert_eq!(
            validate_scalar_precondition(&good, &serde_json::json!({"theme":"system"}), &overrides)
                .unwrap_err()
                .0,
            StatusCode::CONFLICT
        );
        overrides.insert("theme".into());
        assert_eq!(
            validate_scalar_precondition(&good, &configured, &overrides)
                .unwrap_err()
                .0,
            StatusCode::CONFLICT
        );
        for invalid in [
            serde_json::json!({"theme":"light","job_max_concurrent":3,"expected_setting_value":{"field":"theme","value":"dark"}}),
            serde_json::json!({"theme":"light","expected_setting_value":{"field":"job_max_concurrent","value":2}}),
        ] {
            assert_eq!(
                validate_scalar_precondition(&request(invalid), &configured, &overrides)
                    .unwrap_err()
                    .0,
                StatusCode::BAD_REQUEST
            );
        }
        let wrong_type = request(
            serde_json::json!({"job_max_concurrent":3,"expected_setting_value":{"field":"job_max_concurrent","value":"2"}}),
        );
        assert_eq!(
            validate_scalar_precondition(&wrong_type, &configured, &overrides)
                .unwrap_err()
                .0,
            StatusCode::CONFLICT
        );
        assert!(validate_scalar_precondition(
            &request(serde_json::json!({"theme":"light"})),
            &configured,
            &overrides
        )
        .is_ok());
    }
    #[test]
    fn atomic_write_replaces_complete_content_and_keeps_failed_destination() {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("config.json");
        atomic_settings_write(&path, b"old").unwrap();
        atomic_settings_write(&path, b"new complete snapshot").unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), b"new complete snapshot");
        let directory = temp.path().join("directory");
        std::fs::create_dir(&directory).unwrap();
        assert!(atomic_settings_write(&directory, b"bad").is_err());
        assert!(directory.is_dir());
        assert_eq!(std::fs::read_dir(temp.path()).unwrap().count(), 2);
    }
    #[test]
    fn exact_order_and_boundaries_matter() {
        let a = vec!["https://a".to_string(), "http://b".to_string()];
        let b = vec![a[1].clone(), a[0].clone()];
        assert_eq!(sync_peers_revision(&a).len(), 64);
        assert_ne!(sync_peers_revision(&a), sync_peers_revision(&b));
        assert_ne!(sync_peers_revision(&a), sync_peers_revision(&[a.join(",")]));
        assert_ne!(sync_peers_revision(&a), sync_peers_revision(&[]));
    }
}
