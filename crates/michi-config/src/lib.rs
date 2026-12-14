use std::io::Write;
use std::{env, path::Path, path::PathBuf};

pub use michi_core::ResourceProfile;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UiConfig {
    pub theme: String,
    pub sidebar_collapsed: bool,
    pub cover_art_enabled: bool,
}

impl Default for UiConfig {
    fn default() -> Self {
        Self {
            theme: "dark".into(),
            sidebar_collapsed: false,
            cover_art_enabled: true,
        }
    }
}

#[derive(Debug, Clone)]
pub struct Config {
    pub port: u16,
    pub music_paths: Vec<PathBuf>,
    pub config_path: PathBuf,
    pub cache_path: PathBuf,
    pub database_url: String,
    pub version: &'static str,
    pub sync_peers: Vec<String>,
    pub sync_name: String,
    pub listenbrainz_token: Option<String>,
    pub lastfm_token: Option<String>,
    pub scrobble_enabled: bool,
    pub auth_username: Option<String>,
    pub auth_password: Option<String>,
    pub auth_enabled: bool,
    pub allow_registration: bool,
    pub server_id: Uuid,
    pub cors_origin: Option<String>,
    pub dev_mode: bool,
    pub resource_profile: michi_core::ResourceProfile,
    pub stream_profile: michi_core::StreamProfile,
    pub format_policy: michi_core::AudioFormatPolicy,
    pub max_remote_bitrate: u32,
    pub remote_sync: bool,
    pub language: String,
    pub ui: UiConfig,
    pub auto_backup_enabled: bool,
    pub backup_max_keep: u32,
    pub job_max_concurrent: u32,
    pub reconnect_delay_max: u32,
    pub opensubsonic_enabled: bool,
    pub trust_proxy: bool,
    pub trusted_proxies: Vec<std::net::IpAddr>,
    pub deployment_platform: String,
}

#[allow(dead_code)]
fn default_port() -> u16 {
    9090
}
#[allow(dead_code)]
fn default_music_paths() -> Vec<PathBuf> {
    vec![PathBuf::from("/music")]
}
#[allow(dead_code)]
fn default_lang() -> String {
    "en".into()
}
#[allow(dead_code)]
fn default_backup_keep() -> u32 {
    7
}
#[allow(dead_code)]
fn default_max_jobs() -> u32 {
    3
}
#[allow(dead_code)]
fn default_reconnect() -> u32 {
    300
}

impl Config {
    pub fn from_env() -> Self {
        let port = env::var("MICHI_PORT")
            .ok()
            .and_then(|v| v.parse::<u16>().ok())
            .unwrap_or(9090);

        let music_paths = {
            let paths: Vec<PathBuf> = env::var("MICHI_MUSIC_PATH")
                .or_else(|_| env::var("MICHI_MUSIC_PATHS"))
                .unwrap_or_else(|_| "/music".to_string())
                .split(',')
                .map(|s| PathBuf::from(s.trim()))
                .filter(|p| !p.as_os_str().is_empty())
                .collect();
            if paths.is_empty() {
                vec![PathBuf::from("/music")]
            } else {
                paths
            }
        };

        let config_path = env::var("MICHI_CONFIG_PATH")
            .map(PathBuf::from)
            .unwrap_or_else(|_| PathBuf::from("/config"));

        let cache_path = env::var("MICHI_CACHE_PATH")
            .map(PathBuf::from)
            .unwrap_or_else(|_| PathBuf::from("/cache"));

        let database_url = env::var("MICHI_DATABASE")
            .or_else(|_| env::var("MICHI_DATABASE_URL"))
            .unwrap_or_else(|_| "sqlite:///config/michi.db".to_string());

        let sync_peers = env::var("MICHI_SYNC_PEERS")
            .unwrap_or_default()
            .split(',')
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .collect();

        let sync_name = env::var("MICHI_SYNC_NAME").unwrap_or_else(|_| "default".to_string());

        let listenbrainz_token = env::var("MICHI_LISTENBRAINZ_TOKEN").ok();
        let lastfm_token = env::var("MICHI_LASTFM_TOKEN").ok();
        let scrobble_enabled = env::var("MICHI_SCROBBLE_ENABLED")
            .ok()
            .map(|v| v == "1" || v.to_lowercase() == "true")
            .unwrap_or(false);

        let auth_username = env::var("MICHI_AUTH_USERNAME")
            .ok()
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty());
        let auth_password = env::var("MICHI_AUTH_PASSWORD")
            .ok()
            .filter(|s| !s.is_empty());

        if let Some(ref pwd) = auth_password {
            if pwd.trim().len() < 8 {
                panic!("CRITICAL: MICHI_AUTH_PASSWORD must be at least 8 non-whitespace characters for fail-closed security");
            }
        }
        if auth_username.is_some() && auth_password.is_none() {
            panic!("CRITICAL: MICHI_AUTH_USERNAME provided without MICHI_AUTH_PASSWORD (fail-closed startup)");
        }
        if auth_password.is_some() && auth_username.is_none() {
            panic!("CRITICAL: MICHI_AUTH_PASSWORD provided without MICHI_AUTH_USERNAME (fail-closed startup)");
        }

        let auth_enabled = auth_username.is_some() && auth_password.is_some();
        let allow_registration = env::var("MICHI_ALLOW_REGISTRATION")
            .ok()
            .map(|v| v == "1" || v.to_lowercase() == "true")
            .unwrap_or(false);

        let server_id = load_or_create_server_id(&config_path);

        let cors_origin = env::var("MICHI_CORS_ORIGIN").ok();
        let dev_mode = env::var("MICHI_DEV_MODE")
            .ok()
            .map(|v| v == "1" || v.to_lowercase() == "true")
            .unwrap_or(false);

        let opensubsonic_enabled = env::var("MICHI_OPENSUBSONIC_ENABLED")
            .ok()
            .map(|v| v == "1" || v.to_lowercase() == "true")
            .unwrap_or(false);

        let opensubsonic_dev_bypass = env::var("MICHI_DEV_ALLOW_OPENSUBSONIC_NO_AUTH")
            .ok()
            .map(|v| v == "1" || v.to_lowercase() == "true")
            .unwrap_or(false);

        if opensubsonic_enabled && !auth_enabled && !opensubsonic_dev_bypass {
            panic!("CRITICAL: MICHI_OPENSUBSONIC_ENABLED=true requires authentication to be configured. Set MICHI_AUTH_USERNAME and MICHI_AUTH_PASSWORD before enabling OpenSubsonic. To bypass in development only, set MICHI_DEV_ALLOW_OPENSUBSONIC_NO_AUTH=true.");
        }

        let trust_proxy = env::var("MICHI_TRUST_PROXY")
            .ok()
            .map(|v| v == "1" || v.to_lowercase() == "true")
            .unwrap_or(false);

        let trusted_proxies: Vec<std::net::IpAddr> = env::var("MICHI_TRUSTED_PROXIES")
            .unwrap_or_else(|_| "127.0.0.1,::1".to_string())
            .split(',')
            .filter_map(|s| s.trim().parse::<std::net::IpAddr>().ok())
            .collect();

        let deployment_platform = env::var("MICHI_DEPLOYMENT_PLATFORM")
            .unwrap_or_else(|_| "unknown".to_string())
            .trim()
            .to_lowercase();

        let mut config = Self {
            port,
            music_paths,
            config_path,
            cache_path,
            database_url,
            version: env!("CARGO_PKG_VERSION"),
            sync_peers,
            sync_name,
            listenbrainz_token,
            lastfm_token,
            scrobble_enabled,
            auth_username,
            auth_password,
            auth_enabled,
            allow_registration,
            server_id,
            cors_origin,
            dev_mode,
            resource_profile: michi_core::ResourceProfile::from_config_str("balanced"),
            stream_profile: michi_core::StreamProfile::from_config_str("original"),
            format_policy: michi_core::AudioFormatPolicy::from_config_str("lossless"),
            max_remote_bitrate: 320_000,
            remote_sync: false,
            language: "en".into(),
            ui: UiConfig {
                theme: "dark".into(),
                sidebar_collapsed: false,
                cover_art_enabled: true,
            },
            auto_backup_enabled: false,
            backup_max_keep: 7,
            job_max_concurrent: 3,
            reconnect_delay_max: 300,
            opensubsonic_enabled,
            trust_proxy,
            trusted_proxies,
            deployment_platform,
        };

        // Load from config.json if present (env vars override)
        config.load_file_overrides();
        config.apply_env_overrides();
        config
    }

    fn load_file_overrides(&mut self) {
        let path = self.config_path.join("config.json");
        if let Ok(content) = std::fs::read_to_string(&path) {
            if let Ok(file_cfg) = serde_json::from_str::<Config>(&content) {
                self.port = file_cfg.port;
                if !file_cfg.music_paths.is_empty() {
                    self.music_paths = file_cfg.music_paths;
                }
                if !file_cfg.sync_peers.is_empty() {
                    self.sync_peers = file_cfg.sync_peers;
                }
                if !file_cfg.sync_name.is_empty() {
                    self.sync_name = file_cfg.sync_name;
                }
                if file_cfg.listenbrainz_token.is_some() {
                    self.listenbrainz_token = file_cfg.listenbrainz_token;
                }
                if file_cfg.lastfm_token.is_some() {
                    self.lastfm_token = file_cfg.lastfm_token;
                }
                self.scrobble_enabled = file_cfg.scrobble_enabled;
                self.allow_registration = file_cfg.allow_registration;
                self.dev_mode = file_cfg.dev_mode;
                self.resource_profile = file_cfg.resource_profile;
                self.stream_profile = file_cfg.stream_profile;
                self.format_policy = file_cfg.format_policy;
                self.max_remote_bitrate = file_cfg.max_remote_bitrate;
                self.remote_sync = file_cfg.remote_sync;
                self.language = file_cfg.language;
                self.ui = file_cfg.ui;
                self.auto_backup_enabled = file_cfg.auto_backup_enabled;
                self.backup_max_keep = file_cfg.backup_max_keep;
                self.job_max_concurrent = file_cfg.job_max_concurrent;
                self.reconnect_delay_max = file_cfg.reconnect_delay_max;
                self.cors_origin = file_cfg.cors_origin;
                self.opensubsonic_enabled = file_cfg.opensubsonic_enabled;
                self.trust_proxy = file_cfg.trust_proxy;
                if !file_cfg.trusted_proxies.is_empty() {
                    self.trusted_proxies = file_cfg.trusted_proxies;
                }
                if !file_cfg.deployment_platform.is_empty()
                    && file_cfg.deployment_platform != "unknown"
                {
                    self.deployment_platform = file_cfg.deployment_platform;
                }
            }
        }
    }

    pub fn read_file_config(&self) -> Option<Config> {
        let path = self.config_path.join("config.json");
        std::fs::read_to_string(&path)
            .ok()
            .and_then(|content| serde_json::from_str::<Config>(&content).ok())
            .map(|mut c| {
                c.config_path = self.config_path.clone();
                c.cache_path = self.cache_path.clone();
                c.database_url = self.database_url.clone();
                c
            })
    }

    pub fn get_env_overrides() -> std::collections::HashSet<String> {
        let mut overrides = std::collections::HashSet::new();
        let env_keys = [
            ("MICHI_PORT", "port"),
            ("MICHI_MUSIC_PATH", "music_paths"),
            ("MICHI_RESOURCE_PROFILE", "resource_profile"),
            ("MICHI_STREAM_PROFILE", "stream_profile"),
            ("MICHI_FORMAT_POLICY", "format_policy"),
            ("MICHI_SYNC_PEERS", "sync_peers"),
            ("MICHI_SYNC_NAME", "sync_name"),
            ("MICHI_SCROBBLE_ENABLED", "scrobble_enabled"),
            ("MICHI_ALLOW_REGISTRATION", "allow_registration"),
            ("MICHI_CORS_ORIGIN", "cors_origin"),
            ("MICHI_DEV_MODE", "dev_mode"),
            ("MICHI_MAX_REMOTE_BITRATE", "max_remote_bitrate"),
            ("MICHI_REMOTE_SYNC", "remote_sync"),
            ("MICHI_LANG", "language"),
            ("MICHI_AUTO_BACKUP", "auto_backup_enabled"),
            ("MICHI_BACKUP_KEEP", "backup_max_keep"),
            ("MICHI_MAX_JOBS", "job_max_concurrent"),
            ("MICHI_RECONNECT_MAX", "reconnect_delay_max"),
            ("MICHI_OPENSUBSONIC_ENABLED", "opensubsonic_enabled"),
            ("MICHI_TRUST_PROXY", "trust_proxy"),
            ("MICHI_TRUSTED_PROXIES", "trusted_proxies"),
            ("MICHI_DEPLOYMENT_PLATFORM", "deployment_platform"),
        ];

        for (env_var, field_name) in env_keys {
            if env::var(env_var).is_ok() {
                overrides.insert(field_name.to_string());
            }
        }
        overrides
    }

    pub fn compute_reconnect_backoff(attempt: u64, max_delay_secs: u64) -> std::time::Duration {
        let max_sec = max_delay_secs.max(1);
        let base = (attempt.saturating_mul(5)).min(max_sec);
        std::time::Duration::from_secs(base.max(1))
    }

    fn apply_env_overrides(&mut self) {
        if let Ok(v) = env::var("MICHI_PORT") {
            if let Ok(p) = v.parse::<u16>() {
                self.port = p;
            }
        }
        if let Ok(v) = env::var("MICHI_MUSIC_PATH") {
            let paths: Vec<PathBuf> = v
                .split(',')
                .map(|s| PathBuf::from(s.trim()))
                .filter(|p| !p.as_os_str().is_empty())
                .collect();
            if !paths.is_empty() {
                self.music_paths = paths;
            }
        }
        if let Ok(v) = env::var("MICHI_RESOURCE_PROFILE") {
            self.resource_profile = michi_core::ResourceProfile::from_config_str(&v);
        }
        if let Ok(v) = env::var("MICHI_STREAM_PROFILE") {
            self.stream_profile = michi_core::StreamProfile::from_config_str(&v);
        }
        if let Ok(v) = env::var("MICHI_FORMAT_POLICY") {
            self.format_policy = michi_core::AudioFormatPolicy::from_config_str(&v);
        }
        if let Ok(v) = env::var("MICHI_SYNC_PEERS") {
            self.sync_peers = v
                .split(',')
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
                .collect();
        }
        if let Ok(v) = env::var("MICHI_SYNC_NAME") {
            self.sync_name = v;
        }
        if let Ok(v) = env::var("MICHI_SCROBBLE_ENABLED") {
            self.scrobble_enabled = v == "1" || v.to_lowercase() == "true";
        }
        if let Ok(v) = env::var("MICHI_ALLOW_REGISTRATION") {
            self.allow_registration = v == "1" || v.to_lowercase() == "true";
        }
        if let Ok(v) = env::var("MICHI_CORS_ORIGIN") {
            self.cors_origin = Some(v);
        }
        if let Ok(v) = env::var("MICHI_DEV_MODE") {
            self.dev_mode = v == "1" || v.to_lowercase() == "true";
        }
        if let Ok(v) = env::var("MICHI_MAX_REMOTE_BITRATE") {
            if let Ok(p) = v.parse() {
                self.max_remote_bitrate = p;
            }
        }
        if let Ok(v) = env::var("MICHI_REMOTE_SYNC") {
            self.remote_sync = v == "1" || v.to_lowercase() == "true";
        }
        if let Ok(v) = env::var("MICHI_LANG") {
            self.language = v;
        }
        if let Ok(v) = env::var("MICHI_AUTO_BACKUP") {
            self.auto_backup_enabled = v == "1" || v.to_lowercase() == "true";
        }
        if let Ok(v) = env::var("MICHI_BACKUP_KEEP") {
            if let Ok(p) = v.parse() {
                self.backup_max_keep = p;
            }
        }
        if let Ok(v) = env::var("MICHI_MAX_JOBS") {
            if let Ok(p) = v.parse() {
                self.job_max_concurrent = p;
            }
        }
        if let Ok(v) = env::var("MICHI_RECONNECT_MAX") {
            if let Ok(p) = v.parse() {
                self.reconnect_delay_max = p;
            }
        }
        if let Ok(v) = env::var("MICHI_TRUST_PROXY") {
            self.trust_proxy = v == "1" || v.to_lowercase() == "true";
        }
        if let Ok(v) = env::var("MICHI_TRUSTED_PROXIES") {
            self.trusted_proxies = v
                .split(',')
                .filter_map(|s| s.trim().parse::<std::net::IpAddr>().ok())
                .collect();
        }
        if let Ok(v) = env::var("MICHI_DEPLOYMENT_PLATFORM") {
            let t = v.trim();
            if !t.is_empty() {
                self.deployment_platform = t.to_lowercase();
            }
        }
    }

    pub fn is_trusted_proxy(&self, peer_ip: &std::net::IpAddr) -> bool {
        if !self.trust_proxy {
            return false;
        }
        self.trusted_proxies.contains(peer_ip)
    }

    pub fn save_to_file(&self) -> Result<(), String> {
        let _ = std::fs::create_dir_all(&self.config_path);
        let path = self.config_path.join("config.json");
        let json = serde_json::to_string_pretty(self).map_err(|e| e.to_string())?;
        std::fs::write(&path, &json).map_err(|e| e.to_string())?;
        Ok(())
    }

    pub fn port(&self) -> u16 {
        self.port
    }

    pub fn version(&self) -> &str {
        self.version
    }

    pub fn primary_music_path(&self) -> Option<&Path> {
        self.music_paths.first().map(|p| p.as_path())
    }

    #[deprecated(since = "0.1.0", note = "use primary_music_path() instead")]
    pub fn music_path(&self) -> &Path {
        &self.music_paths[0]
    }

    pub fn human_resource_profile(&self) -> String {
        match self.resource_profile {
            michi_core::ResourceProfile::Eco => "Eco — minimal CPU/memory usage".into(),
            michi_core::ResourceProfile::Balanced => {
                "Balanced — good quality, moderate CPU usage".into()
            }
            michi_core::ResourceProfile::Performance => {
                "Performance — maximum quality, highest resources".into()
            }
            michi_core::ResourceProfile::Custom => "Custom — user-defined resource limits".into(),
        }
    }

    pub fn human_stream_profile(&self) -> String {
        match self.stream_profile.to_string().as_str() {
            "original" => "Original — no transcoding".into(),
            "high" => "High Quality — transcoded to high bitrate".into(),
            "medium" => "Medium — balanced quality".into(),
            "low" => "Efficient — low bitrate for remote".into(),
            _ => self.stream_profile.to_string(),
        }
    }

    pub fn human_format_policy(&self) -> String {
        match self.format_policy.to_string().as_str() {
            "lossless" => "Lossless — serve original files without conversion".into(),
            "transcoded" => "Transcoded — convert to compatible format on the fly".into(),
            "passthrough" => "Passthrough — let the client decide".into(),
            _ => self.format_policy.to_string(),
        }
    }
}

/// Fail-closed, atomic installation `server_id` loader/initializer (R6-E03).
/// - If `server_id` already exists on disk, it MUST be readable and a valid UUID;
///   corrupt or unreadable existing files fail closed and NEVER regenerate a new UUID.
/// - On initial creation, writes an exclusive temp file, calls `sync_all()`, atomically
///   renames into place, and fsyncs the parent directory.
pub fn try_load_or_create_server_id(config_path: &Path) -> Result<Uuid, String> {
    let file_path = config_path.join("server_id");
    match std::fs::symlink_metadata(&file_path) {
        Ok(meta) => {
            if !meta.is_file() {
                return Err(format!(
                    "existing server_id path '{}' is not a regular file; refusing to regenerate installation identity",
                    file_path.display()
                ));
            }
            let existing = std::fs::read_to_string(&file_path).map_err(|e| {
                format!(
                    "existing server_id file '{}' is unreadable ({e}); refusing to regenerate installation identity",
                    file_path.display()
                )
            })?;
            return Uuid::parse_str(existing.trim()).map_err(|e| {
                format!(
                    "existing server_id file '{}' is corrupt/invalid UUID ({e}); refusing to silently regenerate installation identity",
                    file_path.display()
                )
            });
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            // R6-E03 / TC08: Refuse to silently mint a brand-new server_id if existing cryptographic
            // installation identity files are already present in config_path (prevents accidental
            // identity regeneration when server_id is lost, while still allowing authentic legacy
            // pre-identity v0.2.0 DB-only upgrades).
            const EXISTING_IDENTITY_MARKERS: &[&str] = &[
                "cursor_hmac.key",
                "receiver_credentials.key",
                "home_root_authority.key",
                "tls.key",
                "server.key",
                "identity.key",
                "michi_identity.json",
                "home_root.json",
                "home_identity.json",
            ];
            for marker in EXISTING_IDENTITY_MARKERS {
                if config_path.join(marker).exists() {
                    return Err(format!(
                        "server_id file '{}' is missing inside an existing installation directory (found '{marker}'); refusing to silently mint a new installation identity",
                        file_path.display()
                    ));
                }
            }
        }
        Err(e) => {
            return Err(format!(
                "cannot inspect server_id path '{}' ({e}); refusing to regenerate installation identity",
                file_path.display()
            ));
        }
    }

    if let Some(parent) = file_path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| {
            format!(
                "cannot create config directory '{}': {e} (mount a persistent writable volume at MICHI_CONFIG_PATH)",
                parent.display()
            )
        })?;
    }

    let id = Uuid::new_v4();
    let tmp_path = config_path.join(format!(".server_id.{}.tmp", Uuid::new_v4().simple()));
    let mut f = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&tmp_path)
        .map_err(|e| {
            format!(
                "cannot create temporary server_id file '{}': {e}",
                tmp_path.display()
            )
        })?;
    if let Err(e) = f.write_all(id.to_string().as_bytes()) {
        drop(f);
        let _ = std::fs::remove_file(&tmp_path);
        return Err(format!(
            "failed to write server_id to '{}': {e}",
            tmp_path.display()
        ));
    }
    if let Err(e) = f.sync_all() {
        drop(f);
        let _ = std::fs::remove_file(&tmp_path);
        return Err(format!(
            "failed to fsync server_id temp file '{}': {e}",
            tmp_path.display()
        ));
    }
    drop(f);
    if let Err(e) = std::fs::rename(&tmp_path, &file_path) {
        let _ = std::fs::remove_file(&tmp_path);
        return Err(format!(
            "failed to atomically rename server_id to '{}': {e}",
            file_path.display()
        ));
    }
    if let Some(parent) = file_path.parent() {
        if let Ok(dir) = std::fs::File::open(parent) {
            let _ = dir.sync_all();
        }
    }
    Ok(id)
}

pub fn load_or_create_server_id(config_path: &Path) -> Uuid {
    match try_load_or_create_server_id(config_path) {
        Ok(id) => id,
        Err(msg) => {
            eprintln!("FATAL: {msg}\nServer identity cannot be safely loaded/persisted — refusing to start.");
            std::process::exit(1);
        }
    }
}

// ── Custom serde for Config: serialize profile enums as strings ──

use serde::ser::SerializeStruct;

impl Serialize for Config {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: serde::Serializer,
    {
        let mut s = serializer.serialize_struct("Config", 23)?;
        s.serialize_field("port", &self.port)?;
        s.serialize_field("music_paths", &self.music_paths)?;
        s.serialize_field("sync_peers", &self.sync_peers)?;
        s.serialize_field("sync_name", &self.sync_name)?;
        s.serialize_field("listenbrainz_token", &self.listenbrainz_token)?;
        s.serialize_field("lastfm_token", &self.lastfm_token)?;
        s.serialize_field("scrobble_enabled", &self.scrobble_enabled)?;
        s.serialize_field("allow_registration", &self.allow_registration)?;
        s.serialize_field("dev_mode", &self.dev_mode)?;
        s.serialize_field("resource_profile", &self.resource_profile.to_string())?;
        s.serialize_field("stream_profile", &self.stream_profile.to_string())?;
        s.serialize_field("format_policy", &self.format_policy.to_string())?;
        s.serialize_field("max_remote_bitrate", &self.max_remote_bitrate)?;
        s.serialize_field("remote_sync", &self.remote_sync)?;
        s.serialize_field("language", &self.language)?;
        s.serialize_field("ui", &self.ui)?;
        s.serialize_field("auto_backup_enabled", &self.auto_backup_enabled)?;
        s.serialize_field("backup_max_keep", &self.backup_max_keep)?;
        s.serialize_field("job_max_concurrent", &self.job_max_concurrent)?;
        s.serialize_field("reconnect_delay_max", &self.reconnect_delay_max)?;
        s.serialize_field("cors_origin", &self.cors_origin)?;
        s.serialize_field("trust_proxy", &self.trust_proxy)?;
        s.serialize_field("trusted_proxies", &self.trusted_proxies)?;
        s.serialize_field("deployment_platform", &self.deployment_platform)?;
        s.end()
    }
}

impl<'de> Deserialize<'de> for Config {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        #[derive(Deserialize)]
        struct ConfigHelper {
            port: Option<u16>,
            music_paths: Option<Vec<PathBuf>>,
            sync_peers: Option<Vec<String>>,
            sync_name: Option<String>,
            listenbrainz_token: Option<String>,
            lastfm_token: Option<String>,
            scrobble_enabled: Option<bool>,
            allow_registration: Option<bool>,
            dev_mode: Option<bool>,
            resource_profile: Option<String>,
            stream_profile: Option<String>,
            format_policy: Option<String>,
            max_remote_bitrate: Option<u32>,
            remote_sync: Option<bool>,
            language: Option<String>,
            ui: Option<UiConfig>,
            auto_backup_enabled: Option<bool>,
            backup_max_keep: Option<u32>,
            job_max_concurrent: Option<u32>,
            reconnect_delay_max: Option<u32>,
            cors_origin: Option<String>,
            opensubsonic_enabled: Option<bool>,
            trust_proxy: Option<bool>,
            trusted_proxies: Option<Vec<std::net::IpAddr>>,
            deployment_platform: Option<String>,
        }

        let h = ConfigHelper::deserialize(deserializer)?;
        // Build directly from defaults to avoid recursion:
        // from_env() -> load_file_overrides() -> Deserialize -> from_env() -> ...
        let mut cfg = Config {
            port: 9090,
            music_paths: vec![PathBuf::from("/music")],
            config_path: PathBuf::from("/config"),
            cache_path: PathBuf::from("/cache"),
            database_url: "sqlite:///config/michi.db".to_string(),
            version: env!("CARGO_PKG_VERSION"),
            sync_peers: Vec::new(),
            sync_name: "default".to_string(),
            listenbrainz_token: None,
            lastfm_token: None,
            scrobble_enabled: false,
            auth_username: None,
            auth_password: None,
            auth_enabled: false,
            allow_registration: false,
            server_id: uuid::Uuid::new_v4(),
            cors_origin: None,
            dev_mode: false,
            resource_profile: michi_core::ResourceProfile::from_config_str("balanced"),
            stream_profile: michi_core::StreamProfile::from_config_str("original"),
            format_policy: michi_core::AudioFormatPolicy::from_config_str("lossless"),
            max_remote_bitrate: 320_000,
            remote_sync: false,
            language: "en".into(),
            ui: UiConfig::default(),
            auto_backup_enabled: false,
            backup_max_keep: 7,
            job_max_concurrent: 3,
            reconnect_delay_max: 300,
            opensubsonic_enabled: false,
            trust_proxy: false,
            trusted_proxies: vec!["127.0.0.1".parse().unwrap(), "::1".parse().unwrap()],
            deployment_platform: h
                .deployment_platform
                .unwrap_or_else(|| "unknown".to_string()),
        };
        if let Some(v) = h.port {
            cfg.port = v;
        }
        if let Some(v) = h.music_paths {
            if !v.is_empty() {
                cfg.music_paths = v;
            }
        }
        if let Some(v) = h.sync_peers {
            cfg.sync_peers = v;
        }
        if let Some(v) = h.sync_name {
            cfg.sync_name = v;
        }
        if let Some(v) = h.listenbrainz_token {
            cfg.listenbrainz_token = Some(v);
        }
        if let Some(v) = h.lastfm_token {
            cfg.lastfm_token = Some(v);
        }
        if let Some(v) = h.scrobble_enabled {
            cfg.scrobble_enabled = v;
        }
        if let Some(v) = h.allow_registration {
            cfg.allow_registration = v;
        }
        if let Some(v) = h.dev_mode {
            cfg.dev_mode = v;
        }
        if let Some(ref v) = h.resource_profile {
            cfg.resource_profile = michi_core::ResourceProfile::from_config_str(v);
        }
        if let Some(ref v) = h.stream_profile {
            cfg.stream_profile = michi_core::StreamProfile::from_config_str(v);
        }
        if let Some(ref v) = h.format_policy {
            cfg.format_policy = michi_core::AudioFormatPolicy::from_config_str(v);
        }
        if let Some(v) = h.max_remote_bitrate {
            cfg.max_remote_bitrate = v;
        }
        if let Some(v) = h.remote_sync {
            cfg.remote_sync = v;
        }
        if let Some(v) = h.language {
            cfg.language = v;
        }
        if let Some(v) = h.ui {
            cfg.ui = v;
        }
        if let Some(v) = h.auto_backup_enabled {
            cfg.auto_backup_enabled = v;
        }
        if let Some(v) = h.backup_max_keep {
            cfg.backup_max_keep = v;
        }
        if let Some(v) = h.job_max_concurrent {
            cfg.job_max_concurrent = v;
        }
        if let Some(v) = h.reconnect_delay_max {
            cfg.reconnect_delay_max = v;
        }
        if let Some(v) = h.cors_origin {
            cfg.cors_origin = Some(v);
        }
        if let Some(v) = h.opensubsonic_enabled {
            cfg.opensubsonic_enabled = v;
        }
        if let Some(v) = h.trust_proxy {
            cfg.trust_proxy = v;
        }
        if let Some(v) = h.trusted_proxies {
            cfg.trusted_proxies = v;
        }
        Ok(cfg)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_empty_auth_vars_do_not_enable_auth() {
        // Use a writable temp dir so load_or_create_server_id can persist server_id.
        let tmp = tempfile::tempdir().expect("tempdir");
        let config_path = tmp.path().to_str().unwrap().to_string();

        temp_env::with_vars(
            [
                ("MICHI_AUTH_USERNAME", Some("")),
                ("MICHI_AUTH_PASSWORD", Some("")),
                ("MICHI_CONFIG_PATH", Some(config_path.as_str())),
            ],
            || {
                let cfg = Config::from_env();
                assert!(!cfg.auth_enabled);
                assert_eq!(cfg.auth_username, None);
                assert_eq!(cfg.auth_password, None);
            },
        );

        let res = std::panic::catch_unwind(|| {
            temp_env::with_vars(
                [
                    ("MICHI_AUTH_USERNAME", Some("admin")),
                    ("MICHI_AUTH_PASSWORD", Some("")),
                    ("MICHI_CONFIG_PATH", Some(config_path.as_str())),
                ],
                || {
                    let _ = Config::from_env();
                },
            );
        });
        assert!(
            res.is_err(),
            "Must panic on empty password when username is set"
        );

        temp_env::with_vars(
            [
                ("MICHI_AUTH_USERNAME", Some("admin")),
                ("MICHI_AUTH_PASSWORD", Some("securepass123")),
                ("MICHI_CONFIG_PATH", Some(config_path.as_str())),
            ],
            || {
                let cfg = Config::from_env();
                assert!(cfg.auth_enabled);
                assert_eq!(cfg.auth_username.as_deref(), Some("admin"));
                assert_eq!(cfg.auth_password.as_deref(), Some("securepass123"));
            },
        );
    }

    #[test]
    fn test_password_without_username_panics() {
        let tmp = tempfile::tempdir().expect("tempdir");
        let config_path = tmp.path().to_str().unwrap().to_string();

        let res = std::panic::catch_unwind(|| {
            temp_env::with_vars(
                [
                    ("MICHI_AUTH_USERNAME", None),
                    ("MICHI_AUTH_PASSWORD", Some("password123")),
                    ("MICHI_CONFIG_PATH", Some(config_path.as_str())),
                ],
                || {
                    let _ = Config::from_env();
                },
            );
        });
        assert!(
            res.is_err(),
            "Must panic when password is provided without username"
        );
    }

    #[test]
    fn test_opensubsonic_without_auth_panics_in_non_dev_mode() {
        let tmp = tempfile::tempdir().expect("tempdir");
        let config_path = tmp.path().to_str().unwrap().to_string();

        let res = std::panic::catch_unwind(|| {
            temp_env::with_vars(
                [
                    ("MICHI_OPENSUBSONIC_ENABLED", Some("true")),
                    ("MICHI_DEV_ALLOW_OPENSUBSONIC_NO_AUTH", None),
                    ("MICHI_AUTH_USERNAME", None),
                    ("MICHI_AUTH_PASSWORD", None),
                    ("MICHI_CONFIG_PATH", Some(config_path.as_str())),
                ],
                || {
                    let _ = Config::from_env();
                },
            );
        });
        assert!(
            res.is_err(),
            "Must panic when OpenSubsonic is enabled without auth and without dev bypass"
        );

        // With explicit dev bypass, it must not panic
        temp_env::with_vars(
            [
                ("MICHI_OPENSUBSONIC_ENABLED", Some("true")),
                ("MICHI_DEV_ALLOW_OPENSUBSONIC_NO_AUTH", Some("true")),
                ("MICHI_AUTH_USERNAME", None),
                ("MICHI_AUTH_PASSWORD", None),
                ("MICHI_CONFIG_PATH", Some(config_path.as_str())),
            ],
            || {
                let cfg = Config::from_env();
                assert!(cfg.opensubsonic_enabled);
                assert!(!cfg.auth_enabled);
            },
        );
    }

    #[test]
    fn test_load_file_overrides_trusted_proxies() {
        let tmp = tempfile::tempdir().expect("tempdir");
        let config_path = tmp.path().to_str().unwrap().to_string();

        let json_content = r#"{
            "trust_proxy": true,
            "trusted_proxies": ["10.0.0.1", "192.168.1.50"]
        }"#;
        std::fs::write(tmp.path().join("config.json"), json_content).unwrap();

        temp_env::with_vars(
            [
                ("MICHI_CONFIG_PATH", Some(config_path.as_str())),
                ("MICHI_TRUST_PROXY", None),
                ("MICHI_TRUSTED_PROXIES", None),
            ],
            || {
                let cfg = Config::from_env();
                assert!(cfg.trust_proxy);
                assert_eq!(cfg.trusted_proxies.len(), 2);
                assert!(cfg.is_trusted_proxy(&"10.0.0.1".parse().unwrap()));
                assert!(cfg.is_trusted_proxy(&"192.168.1.50".parse().unwrap()));
                assert!(!cfg.is_trusted_proxy(&"1.1.1.1".parse().unwrap()));
            },
        );
    }

    #[test]
    fn test_compute_reconnect_backoff() {
        assert_eq!(Config::compute_reconnect_backoff(0, 300).as_secs(), 1);
        assert_eq!(Config::compute_reconnect_backoff(1, 300).as_secs(), 5);
        assert_eq!(Config::compute_reconnect_backoff(2, 300).as_secs(), 10);
        assert_eq!(Config::compute_reconnect_backoff(3, 300).as_secs(), 15);
        assert_eq!(Config::compute_reconnect_backoff(20, 60).as_secs(), 60);
    }

    #[test]
    fn test_get_env_overrides() {
        temp_env::with_vars(
            [
                ("MICHI_RESOURCE_PROFILE", Some("performance")),
                ("MICHI_DEV_MODE", Some("true")),
            ],
            || {
                let overrides = Config::get_env_overrides();
                assert!(overrides.contains("resource_profile"));
                assert!(overrides.contains("dev_mode"));
                assert!(!overrides.contains("stream_profile"));
            },
        );
    }
}
