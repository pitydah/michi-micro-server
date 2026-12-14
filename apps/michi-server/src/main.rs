use anyhow::Result;
use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::RwLock;
use tracing::{info, warn};

#[allow(dead_code)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WorkerState {
    Starting,
    Running,
    Idle,
    Waiting,
    Blocked,
    Stopped,
    Failed,
}

struct Watchdog {
    health: Arc<RwLock<Vec<WorkerHealth>>>,
}

#[derive(Clone)]
struct WorkerHealth {
    name: &'static str,
    last_heartbeat: Arc<RwLock<tokio::time::Instant>>,
    state: Arc<RwLock<WorkerState>>,
}

impl WorkerHealth {
    fn new(name: &'static str) -> Self {
        Self {
            name,
            last_heartbeat: Arc::new(RwLock::new(tokio::time::Instant::now())),
            state: Arc::new(RwLock::new(WorkerState::Idle)),
        }
    }

    #[allow(dead_code)]
    async fn set_state(&self, new_state: WorkerState) {
        *self.state.write().await = new_state;
        *self.last_heartbeat.write().await = tokio::time::Instant::now();
    }

    async fn tick(&self) {
        *self.last_heartbeat.write().await = tokio::time::Instant::now();
    }
}

impl Watchdog {
    fn new() -> Self {
        Self {
            health: Arc::new(RwLock::new(Vec::new())),
        }
    }

    async fn register(&self, name: &'static str) -> WorkerHealth {
        let wh = WorkerHealth::new(name);
        self.health.write().await.push(wh.clone());
        wh
    }

    async fn run(&self) {
        let health = self.health.clone();
        tokio::spawn(async move {
            let mut interval = tokio::time::interval(Duration::from_secs(10));
            loop {
                interval.tick().await;
                let now = tokio::time::Instant::now();
                let workers = health.read().await;
                for w in workers.iter() {
                    let st = *w.state.read().await;
                    if st == WorkerState::Running {
                        let last = *w.last_heartbeat.read().await;
                        if now.duration_since(last) > Duration::from_secs(15) {
                            warn!(
                                "watchdog: worker '{}' in state {:?} last heartbeat {}s ago, may be hung",
                                w.name,
                                st,
                                now.duration_since(last).as_secs()
                            );
                        }
                    }
                }
            }
        });
    }
}

fn main() -> Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| "michi=info,tower_http=info".into()),
        )
        .init();

    let config = michi_config::Config::from_env();
    let threads = match config.resource_profile {
        michi_config::ResourceProfile::Eco => 2,
        michi_config::ResourceProfile::Performance => std::thread::available_parallelism()
            .map(|n| n.get())
            .unwrap_or(4),
        _ => 4, // Balanced / default micro server footprint (4 worker threads)
    };
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(threads)
        .enable_all()
        .build()?;
    runtime.block_on(async_main(config))
}

async fn async_main(config: michi_config::Config) -> Result<()> {
    // Guard: OpenSubsonic must not run without authentication.
    // An unauthenticated OpenSubsonic endpoint exposes the entire library to anyone on the network.
    if config.opensubsonic_enabled && !config.auth_enabled {
        let dev_bypass = std::env::var("MICHI_DEV_ALLOW_OPENSUBSONIC_NO_AUTH")
            .map(|v| v == "1" || v.to_lowercase() == "true")
            .unwrap_or(false);
        if !dev_bypass {
            eprintln!(
                "FATAL: MICHI_OPENSUBSONIC_ENABLED=true requires authentication to be configured.\n\
                 Set MICHI_AUTH_USERNAME and MICHI_AUTH_PASSWORD before enabling OpenSubsonic.\n\
                 To bypass this check in development only, set MICHI_DEV_ALLOW_OPENSUBSONIC_NO_AUTH=true."
            );
            std::process::exit(1);
        }
        warn!("OpenSubsonic running without authentication — MICHI_DEV_ALLOW_OPENSUBSONIC_NO_AUTH override active. NOT safe for production.");
    }

    info!(
        version = %config.version(),
        port = %config.port(),
        music_path = %config.primary_music_path()
            .map(|p| p.display().to_string())
            .unwrap_or_else(|| "none".to_string()),
        database = %config.database_url,
        "starting Michi Micro Server",
    );

    let pool =
        michi_db::init_pool_with_size(&config.database_url, config.resource_profile.db_pool_size())
            .await?;

    let identity = Arc::new(michi_identity::IdentityManager::load_or_generate(
        &config.config_path,
        "Michi Micro Server",
        "",
    )?);
    info!("michi_id: {}...", &identity.michi_id().to_base64url()[..12]);

    let watchdog = Watchdog::new();
    watchdog.run().await;

    let sync_health = watchdog.register("sync_peer").await;
    let _ingest_health = watchdog.register("ingest").await;
    let _playback_health = watchdog.register("playback").await;

    let admin_user_id = match michi_api::init_admin_user(&config, &pool).await {
        Ok(id) => id,
        Err(e) => {
            tracing::error!("FATAL: Administrator initialization failed: {e}");
            return Err(anyhow::anyhow!("Administrator initialization failed: {e}"));
        }
    };
    let state = michi_api::AppState::new_with_identity(
        config.clone(),
        pool,
        admin_user_id,
        identity.clone(),
    );
    if let Err(e) = state.bootstrap_runtime().await {
        tracing::error!("runtime bootstrap failed: {}", e);
    }

    // R6-E04 / TC06: Real Sync watchdog reflecting live disabled_modules, runtime errors, and actual
    // peer connectivity (NEVER infers healthy sync from local WebSocket subscriber counts).
    let sync_h = sync_health.clone();
    let sync_state = state.clone();
    tokio::spawn(async move {
        loop {
            tokio::time::sleep(Duration::from_secs(5)).await;
            let disabled = sync_state.disabled_modules.read().await.contains("sync");
            if disabled {
                sync_h.set_state(WorkerState::Stopped).await;
                continue;
            }
            let rt_err = sync_state
                .module_runtime_info
                .read()
                .await
                .get("sync")
                .and_then(|i| i.last_error.clone());
            if rt_err.is_some() {
                sync_h.set_state(WorkerState::Failed).await;
                continue;
            }
            let peer_snap = sync_state.sync_peer_health.snapshot();
            if peer_snap.configured_peers == 0 {
                sync_h.set_state(WorkerState::Idle).await;
            } else if peer_snap.connected_peers > 0 {
                sync_h.set_state(WorkerState::Running).await;
                sync_h.tick().await;
            } else if peer_snap.consecutive_failures > 0 {
                sync_h.set_state(WorkerState::Failed).await;
            } else {
                sync_h.set_state(WorkerState::Idle).await;
            }
        }
    });

    let playback_h = _playback_health.clone();
    let playback_engine = state.playback_engine.clone();
    tokio::spawn(async move {
        playback_h.set_state(WorkerState::Running).await;
        loop {
            tokio::time::sleep(Duration::from_secs(3)).await;
            match tokio::time::timeout(Duration::from_secs(1), playback_engine.snapshot()).await {
                Ok(Ok(_snap)) => {
                    playback_h.tick().await;
                }
                Ok(Err(e)) => {
                    warn!("playback engine watchdog query failed: {}", e);
                    playback_h.set_state(WorkerState::Failed).await;
                }
                Err(_) => {
                    warn!("playback engine watchdog timed out after 1s (engine hung)");
                    playback_h.set_state(WorkerState::Blocked).await;
                }
            }
        }
    });

    let app = michi_api::create_router(state.clone());

    let app = if config.opensubsonic_enabled {
        let (scanning, last_scan_count) = state.scan_coordinator.status_handles();
        let os_router =
            michi_opensubsonic::routes::router(michi_opensubsonic::routes::OsAppState {
                db: state.db.clone(),
                music_paths: config.music_paths.clone(),
                cache_path: config.cache_path.clone(),
                auth_username: config.auth_username.clone(),
                auth_password: config.auth_password.clone(),
                auth_enabled: config.auth_enabled,
                scan_status: michi_opensubsonic::routes::ScanStatusProvider {
                    scanning,
                    last_scan_count,
                },
                scan_trigger: Some(std::sync::Arc::new(
                    michi_api::scan_coordinator::AppStateScanTrigger::new(state.clone()),
                )),
            });
        info!("OpenSubsonic compatibility API enabled at /rest/*");
        app.merge(os_router)
    } else {
        info!("OpenSubsonic compatibility API disabled (set MICHI_OPENSUBSONIC_ENABLED=true to enable)");
        app
    };

    // Start sync peer connections (respeta módulo sync)
    let sync_token = state
        .module_tokens
        .read()
        .await
        .get("sync")
        .cloned()
        .unwrap_or_default();
    michi_api::start_sync_peers(&state, sync_token);

    // Start Home Assistant MQTT integration (respeta módulo homeassistant)
    if std::env::var("MICHI_MQTT_HOST").is_ok() {
        let ha_dm = state.disabled_modules.clone();
        if !ha_dm.read().await.contains("homeassistant") {
            let ha_config = config.clone();
            let ha_engine = state.playback_engine.clone();
            let ha_db = state.db.clone();
            let ha_commander: std::sync::Arc<dyn michi_homeassistant::HaPlaybackCommander> =
                std::sync::Arc::new(michi_api::playback_authority::AppStateHaCommander::new(
                    state.clone(),
                ));
            let _ha_shutdown = state.shutdown_token.clone();
            let ha_cancel = state
                .module_tokens
                .read()
                .await
                .get("homeassistant")
                .cloned()
                .unwrap_or_default();
            tokio::spawn(async move {
                tokio::select! {
                    _ = ha_cancel.cancelled() => {
                        info!("homeassistant module cancelled, HA not started");
                    }
                    _ = async {
                        if ha_dm.read().await.contains("homeassistant") {
                            info!("homeassistant module disabled at startup");
                            futures_util::future::pending::<()>().await;
                        }
                        michi_homeassistant::run(ha_config, ha_engine, ha_db, ha_commander).await;
                    } => {}
                }
                info!("homeassistant stopped");
            });
        } else {
            info!("homeassistant module disabled, not starting");
        }
    } else {
        info!("MICHI_MQTT_HOST not set, Home Assistant integration disabled");
    }

    // Bind HTTP listener and mark ready BEFORE starting mDNS/Whisker advertising (R16-01/R16-02).
    let addr = SocketAddr::from(([0, 0, 0, 0], config.port));
    let listener = tokio::net::TcpListener::bind(addr).await?;
    let actual_port = listener.local_addr()?.port();
    state
        .http_listener_ready
        .store(true, std::sync::atomic::Ordering::SeqCst);
    info!("listening on http://0.0.0.0:{}", actual_port);

    let advertised_host = michi_connect::MichiConnect::resolve_lan_ip();
    info!("advertised LAN host: {}", advertised_host);

    let _ = rustls::crypto::ring::default_provider().install_default();

    // Bind and activate AirCat HTTPS/TLS listener BEFORE advertising capabilities
    // over mDNS/Whisker so AirCat capability flags are only published when TLS is active.
    if let Some(tls_info) = state.aircat_tls.read().await.clone() {
        let cert_bytes = std::fs::read(&tls_info.cert_path)?;
        let key_bytes = std::fs::read(&tls_info.key_path)?;
        let certs: Vec<rustls::pki_types::CertificateDer<'static>> =
            rustls_pemfile::certs(&mut cert_bytes.as_slice())
                .collect::<std::result::Result<Vec<_>, _>>()?;
        let key = rustls_pemfile::private_key(&mut key_bytes.as_slice())?.ok_or_else(|| {
            anyhow::anyhow!("no private key found in {}", tls_info.key_path.display())
        })?;
        let mut tls_cfg = rustls::ServerConfig::builder()
            .with_no_client_auth()
            .with_single_cert(certs, key)?;
        // Explicitly negotiate HTTP/1.1 over TLS so RFC 6455 WebSocket upgrades (`wss://`)
        // succeed reliably across Chromium, Android OkHttp, and rustls/tungstenite clients.
        tls_cfg.alpn_protocols = vec![b"http/1.1".to_vec()];
        let acceptor = tokio_rustls::TlsAcceptor::from(Arc::new(tls_cfg));
        let tls_addr = SocketAddr::from(([0, 0, 0, 0], tls_info.tls_port));
        let tls_listener = tokio::net::TcpListener::bind(tls_addr).await?;
        state.set_aircat_tls_listener_ready(true);
        info!(
            "AirCat HTTPS/TLS listener active on https://0.0.0.0:{} (spki={})",
            tls_info.tls_port, tls_info.tls_spki_sha256
        );
        let tls_app = app.clone();
        let tls_shutdown = state.shutdown_token.clone();
        tokio::spawn(async move {
            loop {
                tokio::select! {
                    _ = tls_shutdown.cancelled() => break,
                    accept_res = tls_listener.accept() => {
                        let Ok((tcp_stream, peer)) = accept_res else {
                            continue;
                        };
                        let acceptor = acceptor.clone();
                        let tls_app_conn = tls_app.clone();
                        tokio::spawn(async move {
                            let Ok(Ok(tls_stream)) = tokio::time::timeout(
                                Duration::from_secs(10),
                                acceptor.accept(tcp_stream),
                            )
                            .await
                            else {
                                return;
                            };
                            let io = hyper_util::rt::TokioIo::new(tls_stream);
                            let svc = hyper::service::service_fn(
                                move |req: hyper::Request<hyper::body::Incoming>| {
                                    let mut axum_req = req.map(axum::body::Body::new);
                                    axum_req
                                        .extensions_mut()
                                        .insert(axum::extract::ConnectInfo(peer));
                                    axum_req
                                        .extensions_mut()
                                        .insert(michi_api::AirCatTlsVerifiedConnection);
                                    let svc = tls_app_conn.clone();
                                    async move { tower::ServiceExt::oneshot(svc, axum_req).await }
                                },
                            );
                            let _ = hyper_util::server::conn::auto::Builder::new(
                                hyper_util::rt::TokioExecutor::new(),
                            )
                            .serve_connection_with_upgrades(io, svc)
                            .await;
                        });
                    }
                }
            }
        });
    } else {
        info!(
            "AirCat HTTPS/TLS listener not active (configure /config/tls.crt + /config/tls.key with matching SAN for AirCat original-file transfers)"
        );
    }

    // Use the single shared MichiConnect owned by AppState so /api/v1/discovery/status,
    // /api/v1/server/info, /api/v1/diagnostics, and WebUI all observe live publisher telemetry.
    let michi_connect = state.michi_connect.clone();
    michi_connect.set_home_id(state.home_root_authority.home_id());

    let explicit_advertise_host = std::env::var("MICHI_ADVERTISE_HOST")
        .ok()
        .filter(|h| !h.trim().is_empty());
    let initial_caps = michi_api::server_caps::ServerCapabilities::from_state(&state).await;
    let initial_features = initial_caps.discovery_features();
    let initial_tls_ready = state.is_aircat_tls_ready().await;
    let initial_tls_port = if initial_tls_ready {
        state.aircat_tls.read().await.as_ref().map(|t| t.tls_port)
    } else {
        None
    };
    let mut active_cap_names: Vec<String> = initial_features
        .iter()
        .filter_map(|(k, v)| if *v { Some(k.clone()) } else { None })
        .collect();
    active_cap_names.sort();

    if let Err(e) = michi_connect
        .announce_mdns_with_config(michi_connect::MdnsPublishConfig {
            port: actual_port,
            server_boot_id: Some(state.queue_coordinator.server_boot_id().to_string()),
            tls_ready: initial_tls_ready,
            tls_port: initial_tls_port,
            capabilities: active_cap_names,
            explicit_host: explicit_advertise_host.clone(),
        })
        .await
    {
        warn!("initial mDNS publish failed (Whisker UDP multicast will continue): {e}");
    }

    // Start persistent discovery runtime (Whisker multicast listener, mDNS resolver, Scent sweeper, bridge)
    state.start_discovery_services();

    // Spawn R1.6 production Whisker UDP multicast announcer (fast bootstrap 0s/2s/5s + steady 30s±2s,
    // per-interface IP_MULTICAST_IF, automatic IP-change + mDNS refresh, dynamic readiness/TLS state).
    let announcer_cancel = tokio_util::sync::CancellationToken::new();
    let provider_state = state.clone();
    let provider_features = initial_features.clone();
    let provider_tls_port = initial_tls_port;
    let runtime_provider: Arc<dyn Fn() -> michi_connect::DiscoveryRuntimeSnapshot + Send + Sync> =
        Arc::new(move || {
            let ready = provider_state
                .http_listener_ready
                .load(std::sync::atomic::Ordering::SeqCst);
            let tls_ready = provider_state
                .aircat_tls_listener_ready
                .load(std::sync::atomic::Ordering::Acquire)
                && provider_tls_port.is_some();
            let mut features = provider_features.clone();
            // Keep AirCat/TLS capability flags strictly synced with real runtime TLS readiness
            if !tls_ready {
                features.insert("aircat_original_v1".into(), false);
                features.insert("home_tls_spki_pinned".into(), false);
                features.insert("aircat_manifest_v1".into(), false);
                features.insert("aircat_authorize_v1".into(), false);
                features.insert("aircat_original_download_v1".into(), false);
            }
            michi_connect::DiscoveryRuntimeSnapshot {
                ready,
                port: actual_port,
                server_boot_id: Some(
                    provider_state
                        .queue_coordinator
                        .server_boot_id()
                        .to_string(),
                ),
                tls_ready,
                tls_port: if tls_ready { provider_tls_port } else { None },
                features,
            }
        });
    let announcer_handle = michi_connect.spawn_announcer_with_provider(
        explicit_advertise_host,
        michi_identity::discovery::MULTICAST_GROUP
            .parse()
            .expect("canonical multicast group"),
        michi_identity::discovery::MULTICAST_PORT,
        runtime_provider,
        announcer_cancel.clone(),
    );

    // Graceful shutdown: SIGINT + SIGTERM
    let shutdown_state = state.clone();
    let shutdown_tx = state.tx.clone();
    let shutdown_db = state.db.clone();

    axum::serve(
        listener,
        app.into_make_service_with_connect_info::<SocketAddr>(),
    )
    .with_graceful_shutdown(async move {
        use tokio::signal::unix::{signal, SignalKind};

        let mut sigint = signal(SignalKind::interrupt()).expect("failed to install SIGINT handler");
        let mut sigterm =
            signal(SignalKind::terminate()).expect("failed to install SIGTERM handler");

        tokio::select! {
            _ = sigint.recv() => {
                info!("received SIGINT, starting graceful shutdown...");
            }
            _ = sigterm.recv() => {
                info!("received SIGTERM, starting graceful shutdown...");
            }
        }

        announcer_cancel.cancel();
        let _ = announcer_handle.await;
        michi_connect.stop_mdns().await;

        shutdown_state
            .shutdown_and_wait(Duration::from_secs(15))
            .await;

        let _ = shutdown_tx.send("shutdown".to_string());
        tokio::time::sleep(Duration::from_millis(500)).await;

        let _ = sqlx::query("PRAGMA wal_checkpoint(TRUNCATE)")
            .execute(&shutdown_db)
            .await;
        info!("WAL checkpoint complete");

        info!("shutdown complete");
    })
    .await?;

    Ok(())
}
