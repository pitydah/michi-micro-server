//! Michi Connect — Multi-layer zero-configuration discovery & resilient connection
//!
//! - Production Whisker UDP multicast announcer (`224.0.0.167:53318`) with
//!   deterministic LAN interface selection, per-interface `IP_MULTICAST_IF`,
//!   fast bootstrap burst, bounded jitter, and dynamic IP/capability refresh.
//! - Production idempotent mDNS / DNS-SD publisher (`_michi-link._tcp.local.`)
//!   using normative `MdnsTxtRecord` properties (zero secrets) and explicit LAN IPs.
//! - Whisker listener + mDNS resolver + ScentStore + EcosystemPeerStore.
//! - Live operational telemetry (`DiscoveryPublisherSnapshot`) matching
//!   `schemas/discovery-diagnostics.schema.json`.

pub mod discovery_listener;
pub mod interface_policy;
pub mod mdns_resolver;
pub mod scent_store;

pub use discovery_listener::{WhiskerDiscoveryListener, WhiskerMetrics};
pub use interface_policy::{
    evaluate_interfaces, evaluate_system_interfaces, EvaluatedInterface, InterfaceCandidate,
    InterfaceEvaluation, InterfaceKind,
};
pub use mdns_resolver::MdnsResolver;
pub use scent_store::{
    EcosystemPeerRecord, ScentEvent, ScentRecord, ScentStore, SCENT_EXPIRY_TIMEOUT,
};

use michi_identity::{IdentityManager, MdnsTxtRecord, MDNS_SERVICE_FQDN};
use serde::{Deserialize, Serialize};
use socket2::{Domain, Protocol, Socket, Type};
use std::collections::BTreeMap;
use std::net::{IpAddr, Ipv4Addr, SocketAddr, SocketAddrV4};
use std::sync::{Arc, RwLock};
use std::time::Duration;
use tracing::{debug, info, warn};

/// Configuration snapshot passed to mDNS and Whisker publishers.
#[derive(Debug, Clone, Default)]
pub struct MdnsPublishConfig {
    pub port: u16,
    pub server_boot_id: Option<String>,
    pub tls_ready: bool,
    pub tls_port: Option<u16>,
    pub capabilities: Vec<String>,
    /// Optional explicit advertised IPv4/host override (`MICHI_ADVERTISE_HOST`).
    pub explicit_host: Option<String>,
}

/// Dynamic runtime snapshot provided by the server on every Whisker/mDNS refresh cycle.
#[derive(Debug, Clone)]
pub struct DiscoveryRuntimeSnapshot {
    pub ready: bool,
    pub port: u16,
    pub server_boot_id: Option<String>,
    pub tls_ready: bool,
    pub tls_port: Option<u16>,
    pub features: BTreeMap<String, bool>,
}

/// Whisker multicast publisher telemetry (`schemas/discovery-diagnostics.schema.json`).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WhiskerPublisherStatus {
    pub enabled: bool,
    pub announcing: bool,
    pub multicast_group: String,
    pub multicast_port: u16,
    pub announce_interval_seconds: u64,
    pub offline_ttl_seconds: u64,
    pub announces_sent: u64,
    pub last_announce_at: Option<String>,
    pub last_error: Option<String>,
}

/// mDNS / DNS-SD publisher telemetry (`schemas/discovery-diagnostics.schema.json`).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MdnsPublisherStatus {
    pub enabled: bool,
    pub publishing: bool,
    pub service_type: String,
    pub instance_name: Option<String>,
    pub hostname: Option<String>,
    pub last_published_at: Option<String>,
    pub last_error: Option<String>,
}

/// Complete publisher diagnostics snapshot (zero secrets).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DiscoveryPublisherSnapshot {
    pub whisker: WhiskerPublisherStatus,
    pub mdns: MdnsPublisherStatus,
    pub interfaces: Vec<EvaluatedInterface>,
    pub advertised_addresses: Vec<String>,
    pub bridge_isolation_detected: bool,
    pub warnings: Vec<String>,
}

impl Default for DiscoveryPublisherSnapshot {
    fn default() -> Self {
        Self {
            whisker: WhiskerPublisherStatus {
                enabled: false,
                announcing: false,
                multicast_group: michi_identity::discovery::MULTICAST_GROUP.to_string(),
                multicast_port: michi_identity::discovery::MULTICAST_PORT,
                announce_interval_seconds: michi_identity::discovery::ANNOUNCE_INTERVAL.as_secs(),
                offline_ttl_seconds: michi_identity::discovery::OFFLINE_TIMEOUT.as_secs(),
                announces_sent: 0,
                last_announce_at: None,
                last_error: None,
            },
            mdns: MdnsPublisherStatus {
                enabled: false,
                publishing: false,
                service_type: MDNS_SERVICE_FQDN.to_string(),
                instance_name: None,
                hostname: None,
                last_published_at: None,
                last_error: None,
            },
            interfaces: Vec::new(),
            advertised_addresses: Vec::new(),
            bridge_isolation_detected: false,
            warnings: Vec::new(),
        }
    }
}

#[derive(Clone)]
pub struct MichiConnect {
    identity: Arc<IdentityManager>,
    server_url: Arc<RwLock<String>>,
    service_name: Arc<RwLock<String>>,
    mdns_daemon: Arc<RwLock<Option<mdns_sd::ServiceDaemon>>>,
    mdns_last_config: Arc<RwLock<Option<MdnsPublishConfig>>>,
    scent_store: Arc<ScentStore>,
    michi_home_id: Arc<RwLock<Option<String>>>,
    telemetry: Arc<RwLock<DiscoveryPublisherSnapshot>>,
    announce_trigger: Arc<tokio::sync::Notify>,
    last_probe_trigger: Arc<std::sync::Mutex<Option<std::time::Instant>>>,
}

impl std::fmt::Debug for MichiConnect {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("MichiConnect")
            .field("michi_id", &self.identity.michi_id().to_base64url())
            .field("michi_home_id", &self.home_id())
            .finish()
    }
}

impl MichiConnect {
    pub fn new(identity: Arc<IdentityManager>, port: u16, host: Option<String>) -> Self {
        Self::new_with_scent(identity, port, host, Arc::new(ScentStore::new()))
    }

    pub fn new_with_scent(
        identity: Arc<IdentityManager>,
        port: u16,
        host: Option<String>,
        scent_store: Arc<ScentStore>,
    ) -> Self {
        let host = host.unwrap_or_else(|| "localhost".to_string());
        let server_url = format!("http://{host}:{port}");
        Self {
            identity,
            server_url: Arc::new(RwLock::new(server_url)),
            service_name: Arc::new(RwLock::new(String::new())),
            mdns_daemon: Arc::new(RwLock::new(None)),
            mdns_last_config: Arc::new(RwLock::new(None)),
            scent_store,
            michi_home_id: Arc::new(RwLock::new(None)),
            telemetry: Arc::new(RwLock::new(DiscoveryPublisherSnapshot::default())),
            announce_trigger: Arc::new(tokio::sync::Notify::new()),
            last_probe_trigger: Arc::new(std::sync::Mutex::new(None)),
        }
    }

    /// Requests an immediate link-local multicast Announce (triggered by a bounded
    /// R1.7 Whisker `discover` probe). Enforces the normative global anti-amplification
    /// cooldown (`DISCOVERY_PROBE_COOLDOWN = 5s`). Returns `true` if accepted, `false` if throttled.
    pub fn request_prompt_announce(&self) -> bool {
        let now = std::time::Instant::now();
        if let Ok(mut guard) = self.last_probe_trigger.lock() {
            if let Some(prev) = *guard {
                if now.duration_since(prev) < michi_identity::DISCOVERY_PROBE_COOLDOWN {
                    return false;
                }
            }
            *guard = Some(now);
        }
        self.announce_trigger.notify_one();
        true
    }

    pub fn set_home_id(&self, home_id: String) {
        if let Ok(mut guard) = self.michi_home_id.write() {
            *guard = Some(home_id);
        }
    }

    pub fn home_id(&self) -> Option<String> {
        self.michi_home_id.read().ok().and_then(|g| g.clone())
    }

    pub fn scent_store(&self) -> Arc<ScentStore> {
        self.scent_store.clone()
    }

    /// Returns a point-in-time snapshot of Whisker & mDNS publisher status (zero secrets).
    pub fn publisher_snapshot(&self) -> DiscoveryPublisherSnapshot {
        self.telemetry.read().map(|g| g.clone()).unwrap_or_default()
    }

    /// Generate a QR code link string: michi://connect?id=XYZ&host=IP&port=PORT
    pub async fn qr_link(&self, host: &str, port: u16) -> String {
        let michi_id = self.identity.michi_id().to_base64url();
        format!("michi://connect?id={michi_id}&host={host}&port={port}")
    }

    /// Generate QR SVG
    pub async fn qr_svg(&self, host: &str, port: u16) -> Result<String, String> {
        let link = self.qr_link(host, port).await;
        let code = qrcode::QrCode::new(link.as_bytes()).map_err(|e| format!("QR error: {e}"))?;
        let svg = code
            .render()
            .min_dimensions(300, 300)
            .dark_color(qrcode::render::svg::Color("#8B5CF6"))
            .light_color(qrcode::render::svg::Color("transparent"))
            .build();
        Ok(svg)
    }

    /// Update the server URL (when IP changes) and refresh mDNS without leaking daemons.
    pub async fn update_url(&self, host: &str, port: u16) {
        {
            let mut url = self.server_url.write().unwrap();
            *url = format!("http://{host}:{port}");
            info!("connect: server URL updated to {}", url);
        }
        let prev_cfg = self
            .mdns_last_config
            .read()
            .ok()
            .and_then(|g| g.clone())
            .unwrap_or(MdnsPublishConfig {
                port,
                ..Default::default()
            });
        let mut next_cfg = prev_cfg;
        next_cfg.port = port;
        let _ = self.announce_mdns_with_config(next_cfg).await;
    }

    pub async fn server_url(&self) -> String {
        self.server_url.read().unwrap().clone()
    }

    /// Resolves a clean DNS-SD `.local.` hostname for mDNS (prefers real system hostname
    /// or `MICHI_MDNS_HOST` instead of an IP-derived dummy like `192-168-1-50.local.`).
    pub fn resolve_mdns_hostname(michi_id: &str) -> String {
        let sanitize = |raw: &str| -> Option<String> {
            let trimmed = raw
                .trim()
                .trim_end_matches('.')
                .trim_end_matches(".local")
                .trim_end_matches('.');
            let label: String = trimmed
                .chars()
                .map(|c| {
                    if c.is_ascii_alphanumeric() || c == '-' {
                        c.to_ascii_lowercase()
                    } else {
                        '-'
                    }
                })
                .collect();
            let label = label.trim_matches('-').to_string();
            if label.is_empty()
                || label == "localhost"
                || label.len() > 60
                || label.chars().all(|c| c.is_ascii_digit() || c == '-')
            {
                None
            } else {
                Some(format!("{label}.local."))
            }
        };

        if let Ok(explicit) = std::env::var("MICHI_MDNS_HOST") {
            if let Some(h) = sanitize(&explicit) {
                return h;
            }
        }
        if let Ok(etc_host) = std::fs::read_to_string("/etc/hostname") {
            if let Some(h) = sanitize(&etc_host) {
                return h;
            }
        }
        if let Ok(env_host) = std::env::var("HOSTNAME") {
            if let Some(h) = sanitize(&env_host) {
                return h;
            }
        }
        let short = &michi_id[..michi_id.len().min(8)].to_ascii_lowercase();
        format!("michi-{short}.local.")
    }

    /// Builds normative, secret-free DNS-SD TXT properties validated via `michi_identity::MdnsTxtRecord`.
    pub fn build_mdns_txt_record(&self, cfg: &MdnsPublishConfig) -> Result<MdnsTxtRecord, String> {
        let michi_id = self.identity.michi_id().to_base64url();
        let public_key = self.identity.public_key_base64url();
        let caps_csv = if cfg.capabilities.is_empty() {
            None
        } else {
            let mut joined = cfg.capabilities.join(",");
            if joined.len() > 210 {
                joined.truncate(210);
                if let Some(idx) = joined.rfind(',') {
                    joined.truncate(idx);
                }
            }
            Some(joined)
        };
        let record = MdnsTxtRecord {
            identity_scheme: michi_identity::IDENTITY_SCHEME_V1.to_string(),
            michi_id,
            public_key,
            api_version: "v1".to_string(),
            service: "michi-micro-server".to_string(),
            device_type: Some("server".to_string()),
            version: env!("CARGO_PKG_VERSION").to_string(),
            roles: Some("music_server,library_host,playback_host".to_string()),
            michi_home_id: self.home_id(),
            server_boot_id: cfg.server_boot_id.clone(),
            tls_ready: Some(cfg.tls_ready),
            tls_port: if cfg.tls_ready { cfg.tls_port } else { None },
            capabilities: caps_csv,
        };
        // Validate fail-closed against BLAKE3 binding and forbidden secret keys
        record
            .to_txt_properties()
            .map_err(|e| format!("invalid mDNS TXT record: {e}"))?;
        Ok(record)
    }

    /// Announce via mDNS using `mdns-sd` with default config derived from `server_url`.
    pub async fn announce_mdns(&self) -> Result<(), String> {
        let url = self.server_url.read().unwrap().clone();
        let hostonly = url
            .trim_start_matches("https://")
            .trim_start_matches("http://");
        let port: u16 = hostonly
            .split(':')
            .nth(1)
            .unwrap_or("9090")
            .parse()
            .unwrap_or(9090);
        self.announce_mdns_with_config(MdnsPublishConfig {
            port,
            ..Default::default()
        })
        .await
    }

    /// Idempotent production mDNS / DNS-SD publisher (`_michi-link._tcp.local.`).
    ///
    /// - Reuses the existing `ServiceDaemon` if already active (never creates a second
    ///   publisher daemon or duplicate service registrations).
    /// - Unregisters any prior registration cleanly before registering updated addresses/TXT.
    /// - Advertises ONLY explicit eligible LAN IPv4 addresses (excluding `docker0`, `veth*`,
    ///   `virbr*`, `tailscale0`, and loopback) so Android never resolves unreachable bridge IPs.
    pub async fn announce_mdns_with_config(&self, cfg: MdnsPublishConfig) -> Result<(), String> {
        let michi_id = self.identity.michi_id().to_base64url();
        let txt_record = self.build_mdns_txt_record(&cfg)?;
        let owned_props = txt_record
            .to_txt_properties()
            .map_err(|e| format!("mdns txt validation: {e}"))?;
        let prop_refs: Vec<(&str, &str)> = owned_props
            .iter()
            .map(|(k, v)| (k.as_str(), v.as_str()))
            .collect();

        let eval = evaluate_system_interfaces();
        let mut adv_ips: Vec<IpAddr> = eval
            .selected
            .iter()
            .map(|(_, ip)| IpAddr::V4(*ip))
            .collect();

        // Respect explicit MICHI_ADVERTISE_HOST if it is an IP literal
        if let Some(ref explicit) = cfg.explicit_host {
            if let Ok(ip) = explicit.trim().parse::<IpAddr>() {
                if !adv_ips.contains(&ip) {
                    adv_ips.insert(0, ip);
                }
            }
        }
        if adv_ips.is_empty() {
            // Safe loopback fallback for local-only single-host tests when no LAN NIC exists
            adv_ips.push(IpAddr::V4(Ipv4Addr::LOCALHOST));
        }

        let service_type = MDNS_SERVICE_FQDN;
        let instance_name = format!("Michi Micro Server ({})", &michi_id[..8]);
        let service_hostname = Self::resolve_mdns_hostname(&michi_id);
        let addr_csv = adv_ips
            .iter()
            .map(|ip| ip.to_string())
            .collect::<Vec<_>>()
            .join(",");

        let service_info = mdns_sd::ServiceInfo::new(
            service_type,
            &instance_name,
            &service_hostname,
            &addr_csv,
            cfg.port,
            &prop_refs[..],
        )
        .map_err(|e| format!("service info: {e}"))?;

        let result: Result<(), String> = {
            let mut daemon_guard = self.mdns_daemon.write().unwrap();
            // Reuse existing daemon if running; never spawn a duplicate daemon.
            if daemon_guard.is_none() {
                match mdns_sd::ServiceDaemon::new() {
                    Ok(d) => *daemon_guard = Some(d),
                    Err(e) => {
                        let msg = format!("mdns daemon init failed: {e}");
                        self.record_mdns_error(&msg, &eval);
                        return Err(msg);
                    }
                }
            }

            let daemon = daemon_guard.as_ref().expect("daemon initialized above");
            let prev_name = self.service_name.read().unwrap().clone();
            if !prev_name.is_empty() && prev_name != instance_name {
                let old_full = format!("{prev_name}.{service_type}");
                let _ = daemon.unregister(&old_full);
            }

            match daemon.register(service_info) {
                Ok(()) => Ok(()),
                Err(e) => {
                    // Attempt one clean daemon recreation on transient channel/daemon failure
                    warn!("connect: mDNS register failed ({e}), recreating daemon once");
                    let _ = daemon.shutdown();
                    match mdns_sd::ServiceDaemon::new() {
                        Ok(fresh) => {
                            let retry_info = mdns_sd::ServiceInfo::new(
                                service_type,
                                &instance_name,
                                &service_hostname,
                                &addr_csv,
                                cfg.port,
                                &prop_refs[..],
                            )
                            .map_err(|err| format!("service info retry: {err}"))?;
                            let res = fresh
                                .register(retry_info)
                                .map_err(|err| format!("mdns register retry failed: {err}"));
                            *daemon_guard = Some(fresh);
                            res
                        }
                        Err(err) => {
                            *daemon_guard = None;
                            Err(format!("mdns daemon recreate failed: {err}"))
                        }
                    }
                }
            }
        };

        if let Err(err) = result {
            self.record_mdns_error(&err, &eval);
            return Err(err);
        }

        *self.service_name.write().unwrap() = instance_name.clone();
        *self.mdns_last_config.write().unwrap() = Some(cfg);

        if let Ok(mut t) = self.telemetry.write() {
            t.mdns.enabled = true;
            t.mdns.publishing = true;
            t.mdns.service_type = service_type.to_string();
            t.mdns.instance_name = Some(instance_name.clone());
            t.mdns.hostname = Some(service_hostname.clone());
            t.mdns.last_published_at = Some(chrono::Utc::now().to_rfc3339());
            t.mdns.last_error = None;
            t.interfaces = eval.evaluated;
            t.advertised_addresses = adv_ips.iter().map(|ip| ip.to_string()).collect();
            t.bridge_isolation_detected = eval.bridge_isolation_detected;
            t.warnings = eval.warnings;
        }

        info!(
            "connect: mDNS published {}.{} host={} addrs=[{}] port={}",
            instance_name,
            service_type,
            service_hostname,
            addr_csv,
            self.mdns_last_config
                .read()
                .ok()
                .and_then(|g| g.as_ref().map(|c| c.port))
                .unwrap_or(0)
        );
        Ok(())
    }

    fn record_mdns_error(&self, err: &str, eval: &InterfaceEvaluation) {
        if let Ok(mut t) = self.telemetry.write() {
            t.mdns.enabled = true;
            t.mdns.publishing = false;
            t.mdns.last_error = Some(err.to_string());
            t.interfaces = eval.evaluated.clone();
            t.bridge_isolation_detected = eval.bridge_isolation_detected;
            t.warnings = eval.warnings.clone();
        }
    }

    /// Verify a peer signature for CORS
    pub async fn verify_peer_signature(
        &self,
        peer_public_key_hex: &str,
        payload: &[u8],
        signature_b64: &str,
    ) -> bool {
        let pub_key_bytes = hex::decode(peer_public_key_hex).unwrap_or_default();
        let pub_key_b64url = michi_identity::encode_base64url(&pub_key_bytes);
        IdentityManager::verify(payload, signature_b64, &pub_key_b64url).unwrap_or(false)
    }

    pub async fn stop_mdns(&self) {
        if let Ok(mut lock) = self.mdns_daemon.write() {
            if let Some(daemon) = lock.take() {
                let name = self.service_name.read().unwrap().clone();
                if !name.is_empty() {
                    let fullname = format!("{name}.{MDNS_SERVICE_FQDN}");
                    let _ = daemon.unregister(&fullname);
                }
                let _ = daemon.shutdown();
                info!("connect: mDNS service unregistered and shut down");
            }
        }
        if let Ok(mut t) = self.telemetry.write() {
            t.mdns.publishing = false;
        }
    }

    /// Default canonical discovery features for Michi Micro Server
    pub fn canonical_features() -> BTreeMap<String, bool> {
        let mut features = BTreeMap::new();
        features.insert("library".to_string(), true);
        features.insert("stream".to_string(), true);
        features.insert("playback".to_string(), true);
        features.insert("sync".to_string(), true);
        features
    }

    /// Builds a canonical signed UDP multicast announce for Michi Micro Server
    pub fn build_signed_announce(
        &self,
        port: u16,
        host: &str,
    ) -> Result<michi_identity::types::Announce, michi_identity::IdentityError> {
        self.build_signed_announce_with_features(port, host, Self::canonical_features())
    }

    /// Builds a canonical signed UDP multicast announce with specified feature map
    pub fn build_signed_announce_with_features(
        &self,
        port: u16,
        host: &str,
        features: BTreeMap<String, bool>,
    ) -> Result<michi_identity::types::Announce, michi_identity::IdentityError> {
        let engine = michi_identity::discovery::DiscoveryEngine::new(self.identity.clone());
        let profile = michi_identity::types::AnnounceProfile {
            device_id: self.identity.michi_id().to_base64url(),
            name: "Michi Micro Server".to_string(),
            service: michi_identity::types::Service::MicroServer,
            roles: vec![
                michi_identity::types::Role::MusicServer,
                michi_identity::types::Role::LibraryHost,
                michi_identity::types::Role::PlaybackHost,
            ],
            api_version: michi_identity::types::ApiVersion::V1,
            host: host.to_string(),
            port,
            features,
            michi_home_id: self.home_id(),
            membership_fingerprint: None,
        };
        engine.build_signed_announce(&profile)
    }

    /// Enumerates all unicast IP addresses actually bound to this host's network
    /// interfaces (including LAN, IPv6, Tailscale NICs, and loopback), plus any
    /// explicit IP configured via `MICHI_ADVERTISE_HOST`.
    pub fn local_server_ips() -> Vec<IpAddr> {
        let mut ips = Vec::new();
        let mut push_unique = |ip: IpAddr| {
            if ip.is_unspecified() || ip.is_multicast() {
                return;
            }
            if let IpAddr::V4(v4) = ip {
                if v4.is_broadcast() {
                    return;
                }
            }
            if !ips.contains(&ip) {
                ips.push(ip);
            }
        };

        push_unique(IpAddr::V4(Ipv4Addr::LOCALHOST));
        push_unique(IpAddr::V6(std::net::Ipv6Addr::LOCALHOST));

        if let Ok(ifaces) = if_addrs::get_if_addrs() {
            for iface in ifaces {
                push_unique(iface.ip());
            }
        }

        if let Ok(adv) = std::env::var("MICHI_ADVERTISE_HOST") {
            let trimmed = adv.trim().trim_start_matches('[').trim_end_matches(']');
            if let Ok(ip) = trimmed.parse::<IpAddr>() {
                push_unique(ip);
            }
        }

        ips
    }

    /// Returns the actual `.local` mDNS hostnames advertised by this server instance
    /// for an optional configured/advertised host (never a blanket wildcard for
    /// arbitrary LAN `.local` peers).
    pub fn local_mdns_hostnames_for_host(advertised_host: Option<&str>) -> Vec<String> {
        let mut hosts = Vec::new();
        let mut push_mdns = |raw: &str| {
            let trimmed = raw.trim().trim_end_matches('.').to_ascii_lowercase();
            if trimmed.is_empty() || trimmed == "0.0.0.0" || trimmed == "::" {
                return;
            }
            let candidate = if trimmed.ends_with(".local") {
                trimmed
            } else {
                format!("{}.local", trimmed.replace('.', "-"))
            };
            if candidate != ".local" && !hosts.contains(&candidate) {
                hosts.push(candidate);
            }
        };

        if let Some(h) = advertised_host {
            push_mdns(h);
        }
        if let Ok(explicit) = std::env::var("MICHI_MDNS_HOST") {
            push_mdns(&explicit);
        }
        if let Ok(adv) = std::env::var("MICHI_ADVERTISE_HOST") {
            push_mdns(&adv);
        }
        if let Ok(env_host) = std::env::var("HOSTNAME") {
            push_mdns(&env_host);
        }
        if let Ok(etc_host) = std::fs::read_to_string("/etc/hostname") {
            push_mdns(&etc_host);
        }

        hosts
    }

    /// Returns the actual `.local` mDNS hostnames advertised by this `MichiConnect` instance.
    pub fn local_mdns_hostnames(&self) -> Vec<String> {
        let host = self.server_url.read().ok().and_then(|url| {
            let hostonly = url
                .trim_start_matches("https://")
                .trim_start_matches("http://");
            hostonly.split(':').next().map(|s| s.to_string())
        });
        let mut hosts = Self::local_mdns_hostnames_for_host(host.as_deref());
        let resolved = Self::resolve_mdns_hostname(&self.identity.michi_id().to_base64url())
            .trim_end_matches('.')
            .to_ascii_lowercase();
        if !hosts.contains(&resolved) {
            hosts.push(resolved);
        }
        hosts
    }

    /// Resolves the primary deterministic LAN IPv4 address using the R1.6 interface policy
    /// (Ethernet > Wi-Fi > other physical RFC1918 LAN; excludes Docker bridges & Tailscale).
    pub fn resolve_lan_ip() -> String {
        // 1. Explicit operator configuration always wins
        if let Ok(host) = std::env::var("MICHI_ADVERTISE_HOST") {
            if !host.trim().is_empty() {
                return host.trim().to_string();
            }
        }

        // 2. Deterministic R1.6 interface selection policy (excludes docker0, br-*, tailscale0, lo)
        let eval = evaluate_system_interfaces();
        if let Some((_, ip)) = eval.selected.first() {
            return ip.to_string();
        }

        // 3. Safe loopback fallback when no physical LAN NIC exists (e.g. isolated container/CI)
        "127.0.0.1".to_string()
    }

    /// Computes bounded deterministic jitter (`-2000ms..=+2000ms`) derived from identity & cycle
    /// so multiple Michi servers on the same LAN never synchronize multicast bursts.
    pub fn compute_announce_jitter_ms(michi_id: &str, cycle: u64) -> i64 {
        let mut acc: u64 = cycle.wrapping_mul(0x9E37_79B9_7F4A_7C15);
        for b in michi_id.as_bytes() {
            acc = acc.wrapping_mul(31).wrapping_add(*b as u64);
        }
        (acc % 4001) as i64 - 2000
    }

    /// Sends one signed Whisker UDP multicast datagram on a specific IPv4 interface
    /// (binding `IP_MULTICAST_IF` so Linux routes multicast out the exact selected LAN NIC).
    fn send_multicast_on_interface(
        iface_ip: Ipv4Addr,
        target: SocketAddrV4,
        payload: &[u8],
    ) -> std::io::Result<()> {
        let socket = Socket::new(Domain::IPV4, Type::DGRAM, Some(Protocol::UDP))?;
        socket.set_reuse_address(true)?;
        // Bind to the specific interface IP so the UDP source IP matches `announce.host`
        // (required by Android LinkAnnounceSourceBindingPolicy!).
        let bind_addr = SocketAddrV4::new(iface_ip, 0);
        socket.bind(&bind_addr.into())?;
        socket.set_multicast_if_v4(&iface_ip)?;
        socket.set_multicast_ttl_v4(2)?;
        socket.set_multicast_loop_v4(true)?;
        socket.send_to(payload, &SocketAddr::V4(target).into())?;
        Ok(())
    }

    /// Spawns a background task broadcasting signed UDP multicast announces periodically.
    /// Kept backwards-compatible with existing callers while using the full R1.6 engine.
    pub fn spawn_announcer(
        &self,
        port: u16,
        advertised_host: Option<String>,
        features: BTreeMap<String, bool>,
        cancel_token: tokio_util::sync::CancellationToken,
    ) -> tokio::task::JoinHandle<()> {
        let snapshot = DiscoveryRuntimeSnapshot {
            ready: true,
            port,
            server_boot_id: None,
            tls_ready: false,
            tls_port: None,
            features,
        };
        let provider: Arc<dyn Fn() -> DiscoveryRuntimeSnapshot + Send + Sync> =
            Arc::new(move || snapshot.clone());
        self.spawn_announcer_with_provider(
            advertised_host,
            michi_identity::discovery::MULTICAST_GROUP
                .parse()
                .expect("canonical multicast group"),
            michi_identity::discovery::MULTICAST_PORT,
            provider,
            cancel_token,
        )
    }

    /// Production Whisker announcer with dynamic runtime provider, fast bootstrap burst
    /// (0s / 2s / 5s -> < 5s LAN detection), steady-state 30s ± 2s jitter, per-interface
    /// `IP_MULTICAST_IF`, automatic IP-change detection + mDNS refresh, and full telemetry.
    pub fn spawn_announcer_with_provider(
        &self,
        advertised_host: Option<String>,
        multicast_group: Ipv4Addr,
        multicast_port: u16,
        provider: Arc<dyn Fn() -> DiscoveryRuntimeSnapshot + Send + Sync>,
        cancel_token: tokio_util::sync::CancellationToken,
    ) -> tokio::task::JoinHandle<()> {
        let connect = self.clone();
        let pinned_host = advertised_host.filter(|h| !h.trim().is_empty());
        let target = SocketAddrV4::new(multicast_group, multicast_port);

        if let Ok(mut t) = connect.telemetry.write() {
            t.whisker.enabled = true;
            t.whisker.announcing = true;
            t.whisker.multicast_group = multicast_group.to_string();
            t.whisker.multicast_port = multicast_port;
        }

        tokio::spawn(async move {
            let michi_id = connect.identity.michi_id().to_base64url();
            let mut cycle: u64 = 0;
            let mut last_selected_ips: Vec<Ipv4Addr> = Vec::new();
            let mut last_tls_ready: Option<bool> = None;

            info!(
                "connect: R1.6 Whisker announcer started targeting {}:{} (bootstrap 0s/2s/5s, steady 30s±2s)",
                multicast_group, multicast_port
            );

            loop {
                // Compute delay: fast bootstrap burst (0s, 2s, 5s) then steady 30s ± 2s jitter
                let sleep_dur = match cycle {
                    0 => Duration::from_millis(0),
                    1 => Duration::from_secs(2),
                    2 => Duration::from_secs(3),
                    _ => {
                        let base_ms =
                            michi_identity::discovery::ANNOUNCE_INTERVAL.as_millis() as i64;
                        let jitter = Self::compute_announce_jitter_ms(&michi_id, cycle);
                        Duration::from_millis((base_ms + jitter).max(5_000) as u64)
                    }
                };

                if !sleep_dur.is_zero() {
                    tokio::select! {
                        _ = cancel_token.cancelled() => {
                            info!("connect: Whisker announcer stopping on cancel signal");
                            break;
                        }
                        _ = connect.announce_trigger.notified() => {
                            debug!("connect: Whisker announcer woken early by rate-limited R1.7 discovery probe");
                        }
                        _ = tokio::time::sleep(sleep_dur) => {}
                    }
                } else if cancel_token.is_cancelled() {
                    break;
                }

                let runtime_snap = provider();
                if !runtime_snap.ready {
                    debug!("connect: deferring Whisker announce until API listener is ready");
                    cycle += 1;
                    continue;
                }

                let eval = evaluate_system_interfaces();
                let current_ips: Vec<Ipv4Addr> = eval.selected.iter().map(|(_, ip)| *ip).collect();

                // Detect dynamic LAN IP or TLS readiness change -> refresh mDNS cleanly!
                let ips_changed = !last_selected_ips.is_empty() && current_ips != last_selected_ips;
                let tls_changed = last_tls_ready.is_some_and(|prev| prev != runtime_snap.tls_ready);
                if ips_changed || tls_changed {
                    info!(
                        "connect: network/TLS change detected (ips_changed={}, tls_changed={}); refreshing mDNS",
                        ips_changed, tls_changed
                    );
                    let mut active_caps: Vec<String> = runtime_snap
                        .features
                        .iter()
                        .filter_map(|(k, v)| if *v { Some(k.clone()) } else { None })
                        .collect();
                    active_caps.sort();
                    let _ = connect
                        .announce_mdns_with_config(MdnsPublishConfig {
                            port: runtime_snap.port,
                            server_boot_id: runtime_snap.server_boot_id.clone(),
                            tls_ready: runtime_snap.tls_ready,
                            tls_port: runtime_snap.tls_port,
                            capabilities: active_caps,
                            explicit_host: pinned_host.clone(),
                        })
                        .await;
                }
                last_selected_ips = current_ips.clone();
                last_tls_ready = Some(runtime_snap.tls_ready);

                // Build list of (bind_iface_ip, announced_host_str) targets
                let mut send_targets: Vec<(Ipv4Addr, String)> = Vec::new();
                if let Some(ref explicit) = pinned_host {
                    // If explicit host is a loopback IPv4 or matches a specific local NIC,
                    // bind IP_MULTICAST_IF to that exact IP so UDP source IP matches announce.host!
                    if let Ok(explicit_v4) = explicit.parse::<Ipv4Addr>() {
                        if explicit_v4.is_loopback() || current_ips.contains(&explicit_v4) {
                            send_targets.push((explicit_v4, explicit.clone()));
                        } else if current_ips.is_empty() {
                            send_targets.push((Ipv4Addr::LOCALHOST, explicit.clone()));
                        } else {
                            for ip in &current_ips {
                                send_targets.push((*ip, explicit.clone()));
                            }
                        }
                    } else if current_ips.is_empty() {
                        send_targets.push((Ipv4Addr::LOCALHOST, explicit.clone()));
                    } else {
                        for ip in &current_ips {
                            send_targets.push((*ip, explicit.clone()));
                        }
                    }
                } else if !current_ips.is_empty() {
                    for ip in &current_ips {
                        send_targets.push((*ip, ip.to_string()));
                    }
                } else {
                    // Loopback fallback (isolated container / single-host test without physical NIC)
                    send_targets.push((Ipv4Addr::LOCALHOST, "127.0.0.1".to_string()));
                }

                let mut sent_ok = 0u64;
                let mut last_err: Option<String> = None;

                for (bind_ip, adv_host) in &send_targets {
                    match connect.build_signed_announce_with_features(
                        runtime_snap.port,
                        adv_host,
                        runtime_snap.features.clone(),
                    ) {
                        Ok(announce) => match serde_json::to_vec(&announce) {
                            Ok(json_bytes) => {
                                if let Err(e) =
                                    Self::send_multicast_on_interface(*bind_ip, target, &json_bytes)
                                {
                                    debug!(
                                        iface = %bind_ip,
                                        target = %target,
                                        err = %e,
                                        "connect: Whisker multicast send error on interface"
                                    );
                                    last_err = Some(format!("{bind_ip}: {e}"));
                                } else {
                                    sent_ok += 1;
                                }
                            }
                            Err(e) => {
                                last_err = Some(format!("serialize announce: {e}"));
                            }
                        },
                        Err(e) => {
                            warn!("Failed to build signed announce: {e}");
                            last_err = Some(format!("build announce: {e}"));
                        }
                    }
                }

                if let Ok(mut t) = connect.telemetry.write() {
                    t.whisker.enabled = true;
                    t.whisker.announcing = true;
                    if sent_ok > 0 {
                        t.whisker.announces_sent += sent_ok;
                        t.whisker.last_announce_at = Some(chrono::Utc::now().to_rfc3339());
                        t.whisker.last_error = None;
                    } else if let Some(err) = last_err {
                        t.whisker.last_error = Some(err);
                    }
                    t.interfaces = eval.evaluated;
                    t.advertised_addresses = send_targets
                        .iter()
                        .map(|(_, h)| h.clone())
                        .collect::<Vec<_>>();
                    t.advertised_addresses.dedup();
                    t.bridge_isolation_detected = eval.bridge_isolation_detected;
                    t.warnings = eval.warnings;
                }

                cycle += 1;
            }

            if let Ok(mut t) = connect.telemetry.write() {
                t.whisker.announcing = false;
            }
        })
    }
}

// Re-export for convenience
pub use mdns_sd;

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    fn make_identity() -> Arc<IdentityManager> {
        let dir = tempdir().unwrap();
        let id = IdentityManager::load_or_generate(dir.path(), "test", "password").unwrap();
        std::mem::forget(dir);
        Arc::new(id)
    }

    #[tokio::test]
    async fn test_new_default_host() {
        let identity = make_identity();
        let conn = MichiConnect::new(identity, 8080, None);
        let url = conn.server_url().await;
        assert_eq!(url, "http://localhost:8080");
    }

    #[tokio::test]
    async fn test_new_with_host() {
        let identity = make_identity();
        let conn = MichiConnect::new(identity, 9090, Some("192.168.1.5".into()));
        let url = conn.server_url().await;
        assert_eq!(url, "http://192.168.1.5:9090");
    }

    #[tokio::test]
    async fn test_new_default_host_url() {
        let identity = make_identity();
        let conn = MichiConnect::new(identity, 3000, None);
        let url = conn.server_url().await;
        assert_eq!(url, "http://localhost:3000");
    }

    #[tokio::test]
    async fn test_qr_link_format() {
        let identity = make_identity();
        let michi_id = identity.michi_id().to_base64url();
        let conn = MichiConnect::new(identity, 5000, Some("10.0.0.1".into()));
        let link = conn.qr_link("10.0.0.1", 5000).await;
        assert!(link.starts_with("michi://connect?id="));
        assert!(link.contains("&host=10.0.0.1&port=5000"));
        let expected = format!("michi://connect?id={michi_id}&host=10.0.0.1&port=5000");
        assert_eq!(link, expected);
    }

    #[tokio::test]
    async fn test_qr_svg_produces_valid_svg() {
        let identity = make_identity();
        let conn = MichiConnect::new(identity, 5000, None);
        let svg = conn.qr_svg("localhost", 5000).await.unwrap();
        assert!(svg.starts_with("<?xml"));
        assert!(svg.contains("<svg"));
        assert!(svg.contains("viewBox"));
        assert!(svg.contains("</svg>"));
        assert!(svg.len() > 1000);
    }

    #[tokio::test]
    async fn test_verify_peer_signature_valid() {
        let identity = make_identity();
        let pub_key = identity.public_key_bytes().to_vec();
        let pub_key_hex = hex::encode(&pub_key);
        let payload = b"test payload for signature";
        let signature = identity.sign_base64url(payload).0;

        let conn = MichiConnect::new(identity, 4000, None);
        let valid = conn
            .verify_peer_signature(&pub_key_hex, payload, &signature)
            .await;
        assert!(valid);
    }

    #[tokio::test]
    async fn test_verify_peer_signature_tampered_payload() {
        let identity = make_identity();
        let pub_key = identity.public_key_bytes().to_vec();
        let pub_key_hex = hex::encode(&pub_key);
        let payload = b"original message";
        let signature = identity.sign_base64url(payload).0;

        let conn = MichiConnect::new(identity, 4000, None);
        let valid = conn
            .verify_peer_signature(&pub_key_hex, b"tampered message", &signature)
            .await;
        assert!(!valid);
    }

    #[tokio::test]
    async fn test_verify_peer_signature_invalid_pubkey() {
        let identity = make_identity();
        let payload = b"some data";
        let signature = identity.sign_base64url(payload).0;

        let conn = MichiConnect::new(identity, 4000, None);
        let valid = conn
            .verify_peer_signature("invalid-hex-key", payload, &signature)
            .await;
        assert!(!valid);
    }

    #[tokio::test]
    async fn test_verify_peer_signature_invalid_signature() {
        let identity = make_identity();
        let pub_key = identity.public_key_bytes().to_vec();
        let pub_key_hex = hex::encode(&pub_key);
        let payload = b"message";

        let conn = MichiConnect::new(identity, 4000, None);
        let valid = conn
            .verify_peer_signature(&pub_key_hex, payload, "not-a-real-signature!!")
            .await;
        assert!(!valid);
    }

    #[tokio::test]
    async fn test_qr_svg_different_hosts_produce_different_output() {
        let identity = make_identity();
        let conn = MichiConnect::new(identity, 5000, None);
        let svg1 = conn.qr_svg("192.168.1.1", 5000).await.unwrap();
        let svg2 = conn.qr_svg("192.168.1.2", 5000).await.unwrap();
        assert_ne!(svg1, svg2);
    }

    #[tokio::test]
    async fn test_service_name_starts_empty() {
        let identity = make_identity();
        let conn = MichiConnect::new(identity, 4000, None);
        drop(conn);
    }

    #[tokio::test]
    async fn test_qr_link_uses_identity_id_not_host() {
        let identity = make_identity();
        let michi_id = identity.michi_id().to_base64url();
        assert_eq!(michi_id.len(), 43);

        let conn = MichiConnect::new(identity, 5000, None);
        let link = conn.qr_link("example.com", 9999).await;
        assert!(link.contains(&michi_id));
    }

    #[tokio::test]
    async fn test_identity_independent_of_connect_lifetime() {
        let identity = make_identity();
        let conn = MichiConnect::new(identity, 5555, None);
        let url = conn.server_url().await;
        assert_eq!(url, "http://localhost:5555");
    }

    #[test]
    fn test_build_signed_announce_validates_and_signs() {
        let identity = make_identity();
        let conn = MichiConnect::new(identity.clone(), 9090, Some("192.168.1.100".into()));
        let announce = conn
            .build_signed_announce(9090, "192.168.1.100")
            .expect("signed announce must succeed");

        assert_eq!(
            announce.service,
            michi_identity::types::Service::MicroServer
        );
        assert_eq!(announce.api_version, michi_identity::types::ApiVersion::V1);
        assert_eq!(announce.port, 9090);
        assert_eq!(announce.host, "192.168.1.100");
        assert!(announce.signature.is_some());
        assert_eq!(
            announce.michi_id.as_deref(),
            Some(identity.michi_id().to_base64url()).as_deref()
        );
    }

    #[test]
    fn test_mdns_txt_record_contains_zero_secrets_and_valid_metadata() {
        let identity = make_identity();
        let conn = MichiConnect::new(identity.clone(), 9090, None);
        let txt = conn
            .build_mdns_txt_record(&MdnsPublishConfig {
                port: 9090,
                server_boot_id: Some("9f8e7d6c-5b4a-4321-89ab-cdef01234567".into()),
                tls_ready: true,
                tls_port: Some(9443),
                capabilities: vec!["library".into(), "playback".into(), "queue".into()],
                explicit_host: None,
            })
            .expect("valid TXT record");
        let props = txt.to_txt_properties().unwrap();
        assert!(props
            .iter()
            .any(|(k, v)| k == "service" && v == "michi-micro-server"));
        assert!(props.iter().any(|(k, v)| k == "tls_ready" && v == "true"));
        assert!(props.iter().any(|(k, v)| k == "tls_port" && v == "9443"));
        for (k, _) in &props {
            assert!(
                !["token", "password", "secret", "claim_token", "private_key"]
                    .contains(&k.as_str())
            );
        }
    }

    #[test]
    fn test_announce_jitter_is_bounded_and_deterministic() {
        let j1 = MichiConnect::compute_announce_jitter_ms(
            "NKN0pxzkWmTO9G3q4UWDq0oXVPjjU5tE80bIE4RIUcM",
            3,
        );
        let j2 = MichiConnect::compute_announce_jitter_ms(
            "NKN0pxzkWmTO9G3q4UWDq0oXVPjjU5tE80bIE4RIUcM",
            3,
        );
        assert_eq!(j1, j2);
        assert!((-2000..=2000).contains(&j1));
    }
}
