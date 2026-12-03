use axum::{extract::State, Json};
use serde::Serialize;

use crate::AppState;
// Platform-specific system metrics helpers

/// Read memory info from /proc/self/status
fn read_memory() -> (u64, u64) {
    if let Ok(content) = std::fs::read_to_string("/proc/self/status") {
        let mut rss = 0u64;
        let mut vm = 0u64;
        for line in content.lines() {
            if line.starts_with("VmRSS:") {
                rss = line
                    .split_whitespace()
                    .nth(1)
                    .and_then(|v| v.parse().ok())
                    .unwrap_or(0);
            }
            if line.starts_with("VmSize:") {
                vm = line
                    .split_whitespace()
                    .nth(1)
                    .and_then(|v| v.parse().ok())
                    .unwrap_or(0);
            }
        }
        return (rss / 1024, vm / 1024); // Convert KB to MB
    }
    (0, 0)
}

/// Read thread count from /proc/self/stat or /proc/self/task
fn read_thread_count() -> u32 {
    if let Ok(entries) = std::fs::read_dir("/proc/self/task") {
        return entries.count() as u32;
    }
    0
}

/// Read binary size
fn read_binary_size() -> u64 {
    if let Ok(exe) = std::env::current_exe() {
        if let Ok(meta) = std::fs::metadata(exe) {
            return meta.len();
        }
    }
    0
}

/// Read CPU usage from /proc/self/stat (utime + stime)
fn read_cpu_ticks() -> u64 {
    if let Ok(content) = std::fs::read_to_string("/proc/self/stat") {
        let parts: Vec<&str> = content.split_whitespace().collect();
        if parts.len() >= 15 {
            let utime: u64 = parts[13].parse().unwrap_or(0);
            let stime: u64 = parts[14].parse().unwrap_or(0);
            return utime + stime;
        }
    }
    0
}

fn read_total_cpu_ticks() -> u64 {
    if let Ok(content) = std::fs::read_to_string("/proc/stat") {
        for line in content.lines() {
            if line.starts_with("cpu ") {
                return line
                    .split_whitespace()
                    .skip(1)
                    .filter_map(|s| s.parse::<u64>().ok())
                    .sum();
            }
        }
    }
    0
}

fn free_disk_bytes(path: &std::path::Path) -> Option<u64> {
    #[cfg(unix)]
    {
        use std::os::unix::ffi::OsStrExt;
        #[repr(C)]
        struct Statvfs {
            f_bsize: u64,
            f_frsize: u64,
            f_blocks: u64,
            f_bfree: u64,
            f_bavail: u64,
            _rest: [u64; 10],
        }
        extern "C" {
            fn statvfs(path: *const std::ffi::c_char, buf: *mut Statvfs) -> i32;
        }
        let path_c = std::ffi::CString::new(path.as_os_str().as_bytes()).ok()?;
        let mut stat: Statvfs = unsafe { std::mem::zeroed() };
        if unsafe { statvfs(path_c.as_ptr(), &mut stat) } != 0 {
            return None;
        }
        Some(stat.f_frsize * stat.f_bavail)
    }
    #[cfg(not(unix))]
    {
        let _ = path;
        None
    }
}

#[derive(Debug, Serialize)]
pub struct PlayerCompatibility {
    pub supports_import_preflight: bool,
    pub supports_upload_mapping: bool,
    pub supports_commit_mapping: bool,
    pub supports_queue_transfer: bool,
    pub queue_restored: bool,
    pub playback_restored: bool,
    pub receiver_e2e_ready: bool,
    pub contract_status: String,
}

impl PlayerCompatibility {
    fn new(
        has_queue: bool,
        playback_restored: bool,
        has_receivers: bool,
        has_imports: bool,
    ) -> Self {
        let status = if has_queue && playback_restored {
            "CONTRACT_OK"
        } else if has_queue {
            "CONTRACT_PARTIAL"
        } else {
            "CONTRACT_OK"
        };
        Self {
            supports_import_preflight: has_imports,
            supports_upload_mapping: has_imports,
            supports_commit_mapping: has_imports,
            supports_queue_transfer: has_queue,
            queue_restored: has_queue,
            playback_restored,
            receiver_e2e_ready: has_receivers,
            contract_status: status.into(),
        }
    }
}

#[derive(Debug, Serialize)]
pub struct DiagnosticsReport {
    pub healthy: bool,
    pub degraded: bool,
    pub db: DbStatus,
    pub library: LibraryStatus,
    pub token_store: TokenStoreStatus,
    pub import_staging: ImportStagingStatus,
    pub playback: PlaybackStatus,
    pub events: EventsStatus,
    pub queues: QueuesStatus,
    pub disk: DiskStatus,
    pub receiver: ReceiverStatus,
    pub whisker: WhiskerStatus,
    pub discovery_publisher: serde_json::Value,
    pub ecosystem_peers: Vec<serde_json::Value>,
    pub player_compatibility: PlayerCompatibility,
    pub config: ConfigStatus,
    pub homeassistant: michi_homeassistant::HaRuntimeStatus,
    pub system: SystemStatus,
    pub warnings: Vec<String>,
}

#[derive(Debug, Serialize)]
pub struct WhiskerStatus {
    pub packets_received: u64,
    pub announces_verified: u64,
    pub signature_rejected: u64,
    pub timestamp_rejected: u64,
    pub replay_rejected: u64,
    pub non_stream_filtered: u64,
    pub scent_entries: usize,
    pub multicast_group: String,
    pub multicast_port: u16,
    pub interfaces_joined: usize,
    pub interface_names: Vec<String>,
    pub interface_ipv4: Vec<String>,
    pub provisional_mdns_count: usize,
    pub verified_stream_count: usize,
    pub offline_stream_count: usize,
    pub last_verified_announce_at: Option<u64>,
    pub last_packet_at: Option<u64>,
}

#[derive(Debug, Serialize)]
pub struct SystemStatus {
    pub memory_rss_mb: u64,
    pub memory_vm_mb: u64,
    pub binary_size_bytes: u64,
    pub thread_count: u32,
    pub cpu_usage_percent: f64,
    pub uptime_seconds: u64,
}

#[derive(Debug, Serialize)]
pub struct DbStatus {
    pub connected: bool,
    pub total_tracks: i64,
    pub total_playlists: i64,
    pub total_devices: i64,
    pub active_import_sessions: i64,
}

#[derive(Debug, Serialize)]
pub struct LibraryStatus {
    pub configured_paths: Vec<String>,
    pub paths_exist: Vec<bool>,
    pub total_tracks: i64,
}

#[derive(Debug, Serialize)]
pub struct TokenStoreStatus {
    pub active_tokens: usize,
    pub cleanup_active: bool,
}

#[derive(Debug, Serialize)]
pub struct ImportStagingStatus {
    pub staging_path: Option<String>,
    pub exists: bool,
    pub size_bytes: u64,
}

#[derive(Debug, Serialize)]
pub struct PlaybackStatus {
    pub engine_available: bool,
    pub lifecycle: Option<String>,
    pub track_id: Option<String>,
    pub playing: Option<bool>,
    pub position_ms: Option<u64>,
    pub volume: Option<u32>,
    pub restored: bool,
    pub has_queue: bool,
    pub projection: Option<crate::playback_projection::PlaybackProjectionHealth>,
}

#[derive(Debug, Serialize)]
pub struct EventsStatus {
    pub websocket: bool,
    pub auth_enabled: bool,
    pub recommended_polling: bool,
}

#[derive(Debug, Serialize)]
pub struct QueuesStatus {
    pub total_queues: i64,
    pub total_items: i64,
}

#[derive(Debug, Serialize)]
pub struct DiskStatus {
    pub music_path_free_bytes: Option<u64>,
    pub cache_path_free_bytes: Option<u64>,
}

#[derive(Debug, Serialize)]
pub struct ReceiverStatus {
    pub client_available: bool,
    pub registered_receivers: usize,
}

#[derive(Debug, Serialize)]
pub struct ConfigStatus {
    pub port: u16,
    pub music_paths: Vec<String>,
    pub config_path: String,
    pub cache_path: String,
    pub database_url: String,
    pub auth_enabled: bool,
    pub dev_mode: bool,
    pub server_id: String,
}

pub async fn diagnostics_handler(State(state): State<AppState>) -> Json<DiagnosticsReport> {
    let mut warnings: Vec<String> = Vec::new();
    let mut degraded = false;

    // Real DB ping check
    let db_ping = sqlx::query_scalar::<_, i64>("SELECT 1")
        .fetch_one(&state.db)
        .await;
    let db_connected = db_ping.is_ok();
    if !db_connected {
        warnings.push("database connection ping failed".into());
    }

    let (total_tracks, _total_albums, _total_artists) =
        match michi_db::library_stats(&state.db).await {
            Ok(s) => (s.tracks, s.albums, s.artists),
            Err(e) => {
                warnings.push(format!("library_stats failed: {e}"));
                degraded = true;
                (0, 0, 0)
            }
        };

    let total_devices = match michi_db::list_link_devices(&state.db).await {
        Ok(d) => d.len() as i64,
        Err(e) => {
            warnings.push(format!("list_link_devices failed: {e}"));
            degraded = true;
            0
        }
    };

    let total_playlists = match michi_db::list_playlists(&state.db, None).await {
        Ok(p) => p.len() as i64,
        Err(e) => {
            warnings.push(format!("list_playlists failed: {e}"));
            degraded = true;
            0
        }
    };

    let configured_paths: Vec<String> = state
        .config
        .music_paths
        .iter()
        .map(|p| p.to_string_lossy().to_string())
        .collect();
    let paths_exist: Vec<bool> = state
        .config
        .music_paths
        .iter()
        .map(|p| p.exists())
        .collect();

    let staging = crate::routes::v1::import::get_staging_dir(
        &state.config.music_paths,
        &state.config.cache_path,
    );
    let staging_path = Some(staging.to_string_lossy().to_string());
    let staging_exists = staging.exists();
    let staging_size = if staging_exists {
        dir_size(&staging).unwrap_or(0)
    } else {
        0
    };

    let active_import_sessions: i64 = match sqlx::query_scalar(
        "SELECT COUNT(*) FROM import_sessions WHERE status NOT IN ('committed', 'completed', 'rolled_back', 'expired')",
    )
    .fetch_one(&state.db)
    .await
    {
        Ok(count) => count,
        Err(e) => {
            warnings.push(format!("query active import sessions failed: {e}"));
            degraded = true;
            0
        }
    };

    let registered_receivers = state
        .receiver_manager
        .registry()
        .await
        .read()
        .await
        .list()
        .len();

    let active_token_count = total_devices.max(0) as usize;

    // Compute CPU% with a 200ms sample window
    let cpu_percent = {
        let (before_proc, before_total) =
            tokio::task::spawn_blocking(|| (read_cpu_ticks(), read_total_cpu_ticks()))
                .await
                .unwrap_or((0, 0));
        tokio::time::sleep(std::time::Duration::from_millis(200)).await;
        let (after_proc, after_total) =
            tokio::task::spawn_blocking(|| (read_cpu_ticks(), read_total_cpu_ticks()))
                .await
                .unwrap_or((0, 0));
        let proc_delta = after_proc.saturating_sub(before_proc);
        let total_delta = after_total.saturating_sub(before_total);
        let num_cores = std::thread::available_parallelism()
            .map(|n| n.get() as f64)
            .unwrap_or(1.0);
        if total_delta > 0 {
            (proc_delta as f64 / total_delta as f64) * 100.0 * num_cores
        } else {
            0.0
        }
    };

    let (
        engine_available,
        engine_lifecycle,
        engine_track_id,
        engine_playing,
        engine_position_ms,
        engine_volume,
    ) = match state.playback_engine.snapshot().await {
        Ok(snap) => {
            let is_playing = matches!(
                snap.lifecycle,
                michi_playback::PlaybackLifecycle::AudioFlowing
                    | michi_playback::PlaybackLifecycle::Playing
            );
            (
                true,
                Some(snap.lifecycle.as_str().to_string()),
                snap.track_id.map(|i| i.to_string()),
                Some(is_playing),
                Some(snap.position_ms),
                Some(snap.volume as u32),
            )
        }
        Err(e) => {
            warnings.push(format!("playback engine snapshot failed: {e}"));
            degraded = true;
            (false, None, None, None, None, None)
        }
    };

    let total_queues: i64 = match sqlx::query_scalar("SELECT COUNT(*) FROM queues")
        .fetch_one(&state.db)
        .await
    {
        Ok(c) => c,
        Err(e) => {
            warnings.push(format!("query queues count failed: {e}"));
            degraded = true;
            0
        }
    };

    let total_queue_items: i64 = match sqlx::query_scalar("SELECT COUNT(*) FROM queue_items")
        .fetch_one(&state.db)
        .await
    {
        Ok(c) => c,
        Err(e) => {
            warnings.push(format!("query queue_items count failed: {e}"));
            degraded = true;
            0
        }
    };

    // Check if playback was restored
    let playback_restored = match michi_db::get_latest_playback_session(&state.db).await {
        Ok(Some(s)) => s.restored,
        Ok(None) => false,
        Err(e) => {
            warnings.push(format!("get_latest_playback_session failed: {e}"));
            degraded = true;
            false
        }
    };

    let projection_health = state.playback_projection_health.read().await.clone();
    if !projection_health.healthy {
        degraded = true;
        warnings.push("playback projection coordinator is currently unhealthy".into());
    }

    // Disk free
    let music_free = state.config.music_paths.first().and_then(|p| {
        if p.exists() {
            free_disk_bytes(p)
        } else {
            None
        }
    });
    let cache_free = if state.config.cache_path.exists() {
        free_disk_bytes(&state.config.cache_path)
    } else {
        None
    };

    // Warnings
    if !state.config.music_paths.iter().any(|p| p.exists()) {
        warnings.push("no music paths exist on disk".into());
    }
    if state.config.auth_enabled && state.config.auth_username.is_none() {
        warnings.push("auth enabled but no username configured".into());
    }
    if staging_size > 1_000_000_000 {
        warnings.push(format!(
            ".import staging is large ({} MB). Commits pending?",
            staging_size / 1_000_000
        ));
    }
    if let Some(free) = music_free {
        if free < 1_000_000_000 {
            warnings.push(format!(
                "low disk space on music path: {} MB free",
                free / 1_000_000
            ));
        }
    }

    let (memory_rss_mb, memory_vm_mb) = read_memory();
    let thread_count = read_thread_count();
    let binary_size_bytes = read_binary_size();
    let uptime_seconds = state.started_at.elapsed().as_secs();

    let healthy = db_connected;
    if !warnings.is_empty() {
        degraded = true;
    }

    let disabled_mods = state.disabled_modules.read().await;
    let mut homeassistant = michi_homeassistant::get_runtime_status();
    if disabled_mods.contains("homeassistant") {
        homeassistant.enabled = false;
    }
    drop(disabled_mods);

    let whisker = {
        let all_scent = state.scent_store.list();
        let mut provisional_mdns_count = 0;
        let mut verified_stream_count = 0;
        let mut offline_stream_count = 0;

        for r in &all_scent {
            match state.scent_store.effective_presence_now(r) {
                michi_connect::scent_store::EffectivePresence::VerifiedOnline => {
                    verified_stream_count += 1;
                }
                michi_connect::scent_store::EffectivePresence::ProvisionalMdns => {
                    provisional_mdns_count += 1;
                }
                michi_connect::scent_store::EffectivePresence::Offline => {
                    offline_stream_count += 1;
                }
            }
        }

        let joined = state
            .whisker_metrics
            .joined_interfaces
            .read()
            .unwrap()
            .clone();
        let interface_names = joined.iter().map(|i| i.name.clone()).collect();
        let interface_ipv4 = joined.iter().map(|i| i.ip.to_string()).collect();

        let last_verified = state
            .whisker_metrics
            .last_verified_announce_at
            .load(std::sync::atomic::Ordering::Relaxed);
        let last_packet = state
            .whisker_metrics
            .last_packet_at
            .load(std::sync::atomic::Ordering::Relaxed);

        WhiskerStatus {
            packets_received: state
                .whisker_metrics
                .packets_received
                .load(std::sync::atomic::Ordering::Relaxed),
            announces_verified: state
                .whisker_metrics
                .announces_verified
                .load(std::sync::atomic::Ordering::Relaxed),
            signature_rejected: state
                .whisker_metrics
                .signature_rejected
                .load(std::sync::atomic::Ordering::Relaxed),
            timestamp_rejected: state
                .whisker_metrics
                .timestamp_rejected
                .load(std::sync::atomic::Ordering::Relaxed),
            replay_rejected: state
                .whisker_metrics
                .replay_rejected
                .load(std::sync::atomic::Ordering::Relaxed),
            non_stream_filtered: state
                .whisker_metrics
                .non_stream_filtered
                .load(std::sync::atomic::Ordering::Relaxed),
            scent_entries: verified_stream_count + provisional_mdns_count,
            multicast_group: state
                .whisker_metrics
                .multicast_group
                .read()
                .unwrap()
                .clone(),
            multicast_port: state
                .whisker_metrics
                .multicast_port
                .load(std::sync::atomic::Ordering::Relaxed),
            interfaces_joined: joined.len(),
            interface_names,
            interface_ipv4,
            provisional_mdns_count,
            verified_stream_count,
            offline_stream_count,
            last_verified_announce_at: if last_verified > 0 {
                Some(last_verified)
            } else {
                None
            },
            last_packet_at: if last_packet > 0 {
                Some(last_packet)
            } else {
                None
            },
        }
    };

    let discovery_publisher =
        crate::routes::v1::server::build_discovery_diagnostics_json(&state).await;

    // R16-10 / R171-03 / R172-02: Project observed ecosystem peers (Mobile ML-006, Player, Stream, Server)
    // with strictly orthogonal states. Fail CLOSED on Home revocation/membership storage errors:
    // NEVER default a DB error to `revoked = false` or `home_member = false` as certainty.
    let home_id = state.home_root_authority.home_id();
    let now_ms = chrono::Utc::now().timestamp_millis();
    let revocations_res = michi_db::list_home_revocations_db(&state.db, &home_id).await;
    let members_res = michi_db::list_home_members(&state.db, &home_id).await;
    let home_trust_store_available = revocations_res.is_ok() && members_res.is_ok();
    let (revoked_ids, enrolled_ids): (
        std::collections::HashSet<String>,
        std::collections::HashSet<String>,
    ) = match (revocations_res, members_res) {
        (Ok(revs), Ok(members)) => {
            let rev_set: std::collections::HashSet<String> = revs
                .into_iter()
                .map(|r| r.revoked_device_michi_id)
                .collect();
            let mem_set: std::collections::HashSet<String> = members
                .into_iter()
                .filter(|m| {
                    !m.revoked && m.home_id == home_id && !rev_set.contains(&m.device_michi_id)
                })
                .map(|m| m.device_michi_id)
                .collect();
            (rev_set, mem_set)
        }
        (rev_err, mem_err) => {
            tracing::error!(
                rev_ok = rev_err.is_ok(),
                mem_ok = mem_err.is_ok(),
                "diagnostics: Home revocation/membership store unreadable; failing closed"
            );
            (
                std::collections::HashSet::new(),
                std::collections::HashSet::new(),
            )
        }
    };
    let degraded = degraded || !home_trust_store_available;
    let healthy = healthy && home_trust_store_available;
    let ecosystem_peers: Vec<serde_json::Value> = state
        .scent_store
        .list_ecosystem_peers()
        .into_iter()
        .map(|p| {
            let (
                home_trust_state,
                revoked_json,
                home_member_json,
                is_authenticated,
                receiver_available,
                controller_available,
            ) = if !home_trust_store_available {
                (
                    "degraded",
                    serde_json::Value::Null,
                    serde_json::Value::Null,
                    false,
                    false,
                    false,
                )
            } else {
                let is_revoked = revoked_ids.contains(&p.michi_id);
                let is_home_member = !is_revoked && enrolled_ids.contains(&p.michi_id);
                let is_auth = !is_revoked
                    && state
                        .aircat_security
                        .has_active_home_session(&p.michi_id, now_ms);
                let recv_avail = !is_revoked && p.roles.iter().any(|r| r == "audio_receiver");
                let ctrl_avail = !is_revoked
                    && p.roles.iter().any(|r| {
                        r == "remote_controller" || r == "mobile_player" || r == "desktop_player"
                    });
                (
                    "verified",
                    serde_json::Value::Bool(is_revoked),
                    serde_json::Value::Bool(is_home_member),
                    is_auth,
                    recv_avail,
                    ctrl_avail,
                )
            };
            serde_json::json!({
                "michi_id": p.michi_id,
                "device_id": p.device_id,
                "name": p.name,
                "service": p.service,
                "device_type": p.device_type,
                "version": p.version,
                "roles": p.roles,
                "host": p.host,
                "port": p.port,
                "observed_source_ip": p.observed_source_ip,
                "presence_mode": p.presence_mode,
                "presence_generation": p.presence_generation,
                "signed_timestamp_ms": p.signed_timestamp_ms,
                "ttl_seconds": p.ttl_seconds,
                "capabilities": p.capabilities,
                "source": p.source,
                "last_seen_at": p.last_seen_at,
                "discovered": true,
                "signed_identity": p.verified,
                "endpoint_advertised": p.endpoint_advertised,
                "reachable": p.reachable_http,
                "verified": p.verified,
                "home_trust_state": home_trust_state,
                "home_member": home_member_json,
                "authenticated": is_authenticated,
                "revoked": revoked_json,
                "receiver_available": receiver_available,
                "controller_available": controller_available,
            })
        })
        .collect();

    Json(DiagnosticsReport {
        healthy,
        degraded,
        db: DbStatus {
            connected: db_connected,
            total_tracks,
            total_playlists,
            total_devices,
            active_import_sessions,
        },
        library: LibraryStatus {
            configured_paths,
            paths_exist,
            total_tracks,
        },
        token_store: TokenStoreStatus {
            active_tokens: active_token_count,
            cleanup_active: true,
        },
        import_staging: ImportStagingStatus {
            staging_path,
            exists: staging_exists,
            size_bytes: staging_size,
        },
        playback: PlaybackStatus {
            engine_available,
            lifecycle: engine_lifecycle,
            track_id: engine_track_id,
            playing: engine_playing,
            position_ms: engine_position_ms,
            volume: engine_volume,
            restored: playback_restored,
            has_queue: total_queues > 0,
            projection: Some(projection_health),
        },
        events: EventsStatus {
            websocket: true,
            auth_enabled: state.config.auth_enabled,
            recommended_polling: true,
        },
        queues: QueuesStatus {
            total_queues,
            total_items: total_queue_items,
        },
        disk: DiskStatus {
            music_path_free_bytes: music_free,
            cache_path_free_bytes: cache_free,
        },
        receiver: ReceiverStatus {
            client_available: registered_receivers > 0,
            registered_receivers,
        },
        whisker,
        discovery_publisher,
        ecosystem_peers,
        player_compatibility: PlayerCompatibility::new(
            total_queues > 0,
            playback_restored,
            registered_receivers > 0,
            active_import_sessions > 0,
        ),
        homeassistant,
        system: SystemStatus {
            memory_rss_mb,
            memory_vm_mb,
            binary_size_bytes,
            thread_count,
            cpu_usage_percent: cpu_percent,
            uptime_seconds,
        },
        config: ConfigStatus {
            port: state.config.port(),
            music_paths: state
                .config
                .music_paths
                .iter()
                .map(|p| p.to_string_lossy().to_string())
                .collect(),
            config_path: state.config.config_path.to_string_lossy().to_string(),
            cache_path: state.config.cache_path.to_string_lossy().to_string(),
            database_url: state.config.database_url.clone(),
            auth_enabled: state.config.auth_enabled,
            dev_mode: state.config.dev_mode,
            server_id: state.config.server_id.to_string(),
        },
        warnings,
    })
}

fn dir_size(path: &std::path::Path) -> Option<u64> {
    let mut total: u64 = 0;
    if let Ok(entries) = std::fs::read_dir(path) {
        for entry in entries.flatten() {
            if let Ok(meta) = entry.metadata() {
                if meta.is_file() {
                    total += meta.len();
                } else if meta.is_dir() {
                    total += dir_size(&entry.path()).unwrap_or(0);
                }
            }
        }
    }
    Some(total)
}
