//! `michi-discovery-probe` — Independent LAN Discovery Diagnostic & Certification CLI (R16-12)
//!
//! Run from another host on the LAN (e.g. CachyOS with Fish shell) to verify whether
//! Michi Micro Server is truly discoverable without manual IP configuration:
//!   cargo run --package michi-connect --bin michi-discovery-probe -- --timeout 10 --format markdown
//!
//! Requires ZERO authentication tokens for public discovery & identity checks.
//! Every result carries explicit provenance: WHISKER | MDNS | HTTP | HTTPS | CONTRACT | NOT_RUN.

use mdns_sd::{ServiceDaemon, ServiceEvent};
use michi_connect::evaluate_system_interfaces;
use michi_identity::discovery::{DiscoveryEngine, MULTICAST_GROUP, MULTICAST_PORT};
use michi_identity::{IdentityManager, MdnsTxtRecord, TrustLevel, MDNS_SERVICE_FQDN};
use serde::Serialize;
use socket2::{Domain, Protocol, Socket, Type};
use std::collections::{BTreeMap, BTreeSet};
use std::net::{Ipv4Addr, SocketAddrV4};
use std::sync::Arc;
use std::time::{Duration, Instant};

#[derive(Debug, Clone, Serialize)]
struct ProbeCheck {
    provenance: &'static str,
    status: &'static str,
    detail: String,
}

#[derive(Debug, Clone, Serialize)]
struct DiscoveredEndpoint {
    michi_id: Option<String>,
    device_id: Option<String>,
    name: Option<String>,
    service: Option<String>,
    roles: Vec<String>,
    host: String,
    port: u16,
    transports: BTreeSet<String>,
    first_detected_ms: u64,
    whisker_verified: bool,
    mdns_txt_valid: Option<bool>,
    http_info_ok: bool,
    http_identity_verified: bool,
    http_identity_pop_verified: Option<bool>,
    http_capabilities_ok: bool,
    http_discovery_status_ok: bool,
    server_boot_id: Option<String>,
    michi_home_id: Option<String>,
    tls_ready: Option<bool>,
    tls_port: Option<u16>,
    duplicate_endpoints: Vec<String>,
    checks: Vec<ProbeCheck>,
}

#[derive(Debug, Serialize)]
struct ProbeReport {
    tool: &'static str,
    version: &'static str,
    started_at: String,
    elapsed_ms: u64,
    multicast_group: String,
    multicast_port: u16,
    mdns_service_type: &'static str,
    first_detection_ms: Option<u64>,
    whisker_packets_seen: u64,
    mdns_services_resolved: u64,
    duplicates_detected: usize,
    devices: Vec<DiscoveredEndpoint>,
    summary_checks: Vec<ProbeCheck>,
}

struct CliArgs {
    timeout_secs: u64,
    format: String,
    group: Ipv4Addr,
    port: u16,
    enable_whisker: bool,
    enable_mdns: bool,
    expect_michi_id: Option<String>,
    target_http: Option<String>,
}

fn parse_args() -> CliArgs {
    let mut args = CliArgs {
        timeout_secs: 8,
        format: "markdown".to_string(),
        group: MULTICAST_GROUP.parse().unwrap(),
        port: MULTICAST_PORT,
        enable_whisker: true,
        enable_mdns: true,
        expect_michi_id: None,
        target_http: None,
    };

    let mut it = std::env::args().skip(1);
    while let Some(arg) = it.next() {
        match arg.as_str() {
            "--timeout" | "-t" => {
                if let Some(v) = it.next() {
                    if let Ok(s) = v.parse::<u64>() {
                        args.timeout_secs = s.max(1);
                    }
                }
            }
            "--format" | "-f" => {
                if let Some(v) = it.next() {
                    args.format = v.to_ascii_lowercase();
                }
            }
            "--group" => {
                if let Some(v) = it.next() {
                    if let Ok(ip) = v.parse::<Ipv4Addr>() {
                        args.group = ip;
                    }
                }
            }
            "--port" => {
                if let Some(v) = it.next() {
                    if let Ok(p) = v.parse::<u16>() {
                        args.port = p;
                    }
                }
            }
            "--no-mdns" => args.enable_mdns = false,
            "--no-whisker" => args.enable_whisker = false,
            "--expect-michi-id" => args.expect_michi_id = it.next(),
            "--http-url" => args.target_http = it.next(),
            "--help" | "-h" => {
                println!(
                    "michi-discovery-probe (KILLCRITIC R1.6)\n\
                     Usage: michi-discovery-probe [OPTIONS]\n\
                       -t, --timeout <secs>         Discovery window in seconds (default: 8)\n\
                       -f, --format <json|markdown> Output format (default: markdown)\n\
                           --group <ipv4>           Whisker multicast group (default: 224.0.0.167)\n\
                           --port <u16>             Whisker UDP port (default: 53318)\n\
                           --no-whisker             Skip Whisker UDP multicast listener\n\
                           --no-mdns                Skip mDNS / DNS-SD browser\n\
                           --http-url <url>         Also directly probe an explicit HTTP base URL\n\
                           --expect-michi-id <id>   Exit non-zero unless this verified michi_id is found"
                );
                std::process::exit(0);
            }
            _ => {}
        }
    }
    args
}

fn bind_multicast_listener(group: Ipv4Addr, port: u16) -> std::io::Result<tokio::net::UdpSocket> {
    let sock = Socket::new(Domain::IPV4, Type::DGRAM, Some(Protocol::UDP))?;
    sock.set_reuse_address(true)?;
    #[cfg(unix)]
    let _ = sock.set_reuse_port(true);
    sock.set_nonblocking(true)?;
    sock.bind(&SocketAddrV4::new(Ipv4Addr::UNSPECIFIED, port).into())?;

    let eval = evaluate_system_interfaces();
    let mut joined = 0usize;
    for (_, ip) in &eval.selected {
        if sock.join_multicast_v4(&group, ip).is_ok() {
            joined += 1;
        }
    }
    // Also join loopback so same-host / host-network container probes always receive multicast
    let _ = sock.join_multicast_v4(&group, &Ipv4Addr::LOCALHOST);
    if joined == 0 {
        let _ = sock.join_multicast_v4(&group, &Ipv4Addr::UNSPECIFIED);
    }

    let std_sock: std::net::UdpSocket = sock.into();
    tokio::net::UdpSocket::from_std(std_sock)
}

async fn probe_http_endpoint(client: &reqwest::Client, entry: &mut DiscoveredEndpoint) {
    let base = if entry.host.contains(':') && !entry.host.starts_with('[') {
        format!("http://[{}]:{}", entry.host, entry.port)
    } else {
        format!("http://{}:{}", entry.host, entry.port)
    };

    // 1. GET /api/v1/server/info (public, unauthenticated)
    match client
        .get(format!("{base}/api/v1/server/info"))
        .send()
        .await
    {
        Ok(resp) if resp.status().is_success() => {
            if let Ok(info) = resp.json::<serde_json::Value>().await {
                entry.http_info_ok = true;
                entry.checks.push(ProbeCheck {
                    provenance: "HTTP",
                    status: "PASS",
                    detail: format!("GET {base}/api/v1/server/info returned 200 OK"),
                });
                let mid = info
                    .get("michi_id")
                    .and_then(|v| v.as_str())
                    .map(str::to_string);
                let pk = info
                    .get("public_key")
                    .and_then(|v| v.as_str())
                    .map(str::to_string);
                if entry.name.is_none() {
                    entry.name = info
                        .get("name")
                        .and_then(|v| v.as_str())
                        .map(str::to_string);
                }
                if entry.service.is_none() {
                    entry.service = info
                        .get("service")
                        .and_then(|v| v.as_str())
                        .map(str::to_string);
                }
                entry.server_boot_id = info
                    .get("server_boot_id")
                    .and_then(|v| v.as_str())
                    .map(str::to_string);
                entry.michi_home_id = info
                    .get("michi_home_id")
                    .and_then(|v| v.as_str())
                    .map(str::to_string);
                entry.tls_ready = info.get("tls_ready").and_then(|v| v.as_bool());
                entry.tls_port = info
                    .get("tls_port")
                    .and_then(|v| v.as_u64())
                    .map(|p| p as u16);

                if let (Some(mid_s), Some(pk_s)) = (mid, pk) {
                    let derived_ok = IdentityManager::derive_michi_id(&pk_s)
                        .map(|d| d.to_base64url() == mid_s)
                        .unwrap_or(false);
                    let matches_prior = entry
                        .michi_id
                        .as_deref()
                        .map(|prev| prev == mid_s)
                        .unwrap_or(true);
                    entry.http_identity_verified = derived_ok && matches_prior;
                    if entry.michi_id.is_none() {
                        entry.michi_id = Some(mid_s.clone());
                    }
                    entry.checks.push(ProbeCheck {
                        provenance: "CONTRACT",
                        status: if entry.http_identity_verified {
                            "PASS"
                        } else {
                            "FAIL"
                        },
                        detail: format!(
                            "BLAKE3(public_key)==michi_id verified={derived_ok}, matches_discovery={matches_prior}"
                        ),
                    });
                }
            }
        }
        Ok(resp) => {
            entry.checks.push(ProbeCheck {
                provenance: "HTTP",
                status: "FAIL",
                detail: format!("GET {base}/api/v1/server/info returned {}", resp.status()),
            });
        }
        Err(e) => {
            entry.checks.push(ProbeCheck {
                provenance: "HTTP",
                status: "FAIL",
                detail: format!("GET {base}/api/v1/server/info failed: {e}"),
            });
        }
    }

    // 2. GET /api/v1/capabilities (public)
    match client
        .get(format!("{base}/api/v1/capabilities"))
        .send()
        .await
    {
        Ok(resp) if resp.status().is_success() => {
            entry.http_capabilities_ok = true;
            entry.checks.push(ProbeCheck {
                provenance: "HTTP",
                status: "PASS",
                detail: format!("GET {base}/api/v1/capabilities returned 200 OK"),
            });
        }
        Ok(resp) => {
            entry.checks.push(ProbeCheck {
                provenance: "HTTP",
                status: "FAIL",
                detail: format!("GET {base}/api/v1/capabilities returned {}", resp.status()),
            });
        }
        Err(e) => {
            entry.checks.push(ProbeCheck {
                provenance: "HTTP",
                status: "FAIL",
                detail: format!("GET {base}/api/v1/capabilities failed: {e}"),
            });
        }
    }

    // 3. GET /api/v1/discovery/status (public diagnostics)
    match client
        .get(format!("{base}/api/v1/discovery/status"))
        .send()
        .await
    {
        Ok(resp) if resp.status().is_success() => {
            entry.http_discovery_status_ok = true;
            entry.checks.push(ProbeCheck {
                provenance: "HTTP",
                status: "PASS",
                detail: format!("GET {base}/api/v1/discovery/status returned 200 OK"),
            });
        }
        Ok(resp) => {
            entry.checks.push(ProbeCheck {
                provenance: "HTTP",
                status: "WARN",
                detail: format!(
                    "GET {base}/api/v1/discovery/status returned {} (older server?)",
                    resp.status()
                ),
            });
        }
        Err(_) => {}
    }

    // 4. POST /api/v1/identity/prove (R1.7 optional public Ed25519 endpoint PoP)
    let pop_nonce = format!(
        "probe_{}",
        uuid::Uuid::new_v4().to_string().replace('-', "")
    );
    match client
        .post(format!("{base}/api/v1/identity/prove"))
        .json(&serde_json::json!({ "client_nonce": pop_nonce }))
        .send()
        .await
    {
        Ok(resp) if resp.status().is_success() => {
            if let Ok(proof) = resp
                .json::<michi_identity::EndpointIdentityProofResponse>()
                .await
            {
                let pop_ok = michi_identity::verify_endpoint_identity_proof(
                    &proof,
                    &pop_nonce,
                    entry.michi_id.as_deref(),
                )
                .unwrap_or(false);
                entry.http_identity_pop_verified = Some(pop_ok);
                entry.checks.push(ProbeCheck {
                    provenance: "CONTRACT",
                    status: if pop_ok { "PASS" } else { "FAIL" },
                    detail: format!(
                        "POST {base}/api/v1/identity/prove Ed25519 PoP verified={pop_ok} (domain={})",
                        proof.proof_domain
                    ),
                });
            }
        }
        Ok(resp) if resp.status().as_u16() == 404 => {
            entry.http_identity_pop_verified = None;
        }
        Ok(resp) => {
            entry.http_identity_pop_verified = Some(false);
            entry.checks.push(ProbeCheck {
                provenance: "HTTP",
                status: "WARN",
                detail: format!(
                    "POST {base}/api/v1/identity/prove returned {}",
                    resp.status()
                ),
            });
        }
        Err(_) => {}
    }

    if entry.tls_ready == Some(true) {
        entry.checks.push(ProbeCheck {
            provenance: "HTTPS",
            status: "NOT_RUN",
            detail: "HTTPS SPKI verification requires explicit CA/pin context (not trust-all)"
                .to_string(),
        });
    } else {
        entry.checks.push(ProbeCheck {
            provenance: "HTTPS",
            status: "NOT_RUN",
            detail: "Server reports tls_ready=false; public discovery active, Home/AirCat requires TLS setup".to_string(),
        });
    }
}

#[tokio::main]
async fn main() {
    let args = parse_args();
    let started_at = chrono::Utc::now().to_rfc3339();
    let t0 = Instant::now();
    let deadline = t0 + Duration::from_secs(args.timeout_secs);

    let tmp_dir = std::env::temp_dir().join(format!("michi-probe-{}", uuid::Uuid::new_v4()));
    let _ = std::fs::create_dir_all(&tmp_dir);
    let verifier_id = Arc::new(
        IdentityManager::load_or_generate(&tmp_dir, "michi-discovery-probe", "probe").unwrap(),
    );
    let engine = DiscoveryEngine::new(verifier_id);

    let mut summary_checks: Vec<ProbeCheck> = Vec::new();
    let mut devices: BTreeMap<String, DiscoveredEndpoint> = BTreeMap::new();
    let mut first_detection_ms: Option<u64> = None;
    let mut whisker_packets_seen: u64 = 0;
    let mut mdns_services_resolved: u64 = 0;
    let mut duplicates_detected: usize = 0;

    // Optional explicit HTTP probe seed
    if let Some(ref url_str) = args.target_http {
        if let Ok(parsed) = reqwest::Url::parse(url_str) {
            if let Some(host) = parsed.host_str() {
                let port = parsed.port_or_known_default().unwrap_or(9090);
                let key = format!("http:{host}:{port}");
                let mut transports = BTreeSet::new();
                transports.insert("HTTP".to_string());
                devices.insert(
                    key,
                    DiscoveredEndpoint {
                        michi_id: None,
                        device_id: None,
                        name: None,
                        service: None,
                        roles: Vec::new(),
                        host: host.to_string(),
                        port,
                        transports,
                        first_detected_ms: 0,
                        whisker_verified: false,
                        mdns_txt_valid: None,
                        http_info_ok: false,
                        http_identity_verified: false,
                        http_identity_pop_verified: None,
                        http_capabilities_ok: false,
                        http_discovery_status_ok: false,
                        server_boot_id: None,
                        michi_home_id: None,
                        tls_ready: None,
                        tls_port: None,
                        duplicate_endpoints: Vec::new(),
                        checks: Vec::new(),
                    },
                );
            }
        }
    }

    // 1. Whisker UDP Multicast socket
    let whisker_sock = if args.enable_whisker {
        match bind_multicast_listener(args.group, args.port) {
            Ok(s) => {
                summary_checks.push(ProbeCheck {
                    provenance: "WHISKER",
                    status: "PASS",
                    detail: format!("Joined UDP multicast {}:{}", args.group, args.port),
                });
                Some(s)
            }
            Err(e) => {
                summary_checks.push(ProbeCheck {
                    provenance: "WHISKER",
                    status: "FAIL",
                    detail: format!("Failed to bind/join {}:{}: {e}", args.group, args.port),
                });
                None
            }
        }
    } else {
        summary_checks.push(ProbeCheck {
            provenance: "WHISKER",
            status: "NOT_RUN",
            detail: "Disabled via --no-whisker".to_string(),
        });
        None
    };

    // 2. mDNS / DNS-SD browser
    let mdns_rx = if args.enable_mdns {
        match ServiceDaemon::new() {
            Ok(daemon) => match daemon.browse(MDNS_SERVICE_FQDN) {
                Ok(rx) => {
                    summary_checks.push(ProbeCheck {
                        provenance: "MDNS",
                        status: "PASS",
                        detail: format!("Browsing {MDNS_SERVICE_FQDN}"),
                    });
                    Some((daemon, rx))
                }
                Err(e) => {
                    let _ = daemon.shutdown();
                    summary_checks.push(ProbeCheck {
                        provenance: "MDNS",
                        status: "FAIL",
                        detail: format!("mDNS browse failed: {e}"),
                    });
                    None
                }
            },
            Err(e) => {
                summary_checks.push(ProbeCheck {
                    provenance: "MDNS",
                    status: "FAIL",
                    detail: format!("mDNS daemon failed: {e}"),
                });
                None
            }
        }
    } else {
        summary_checks.push(ProbeCheck {
            provenance: "MDNS",
            status: "NOT_RUN",
            detail: "Disabled via --no-mdns".to_string(),
        });
        None
    };

    // Event loop across Whisker UDP + mDNS channel until timeout
    let mut udp_buf = [0u8; 8192];
    while Instant::now() < deadline {
        // Drain mDNS events non-blockingly
        if let Some((_, ref rx)) = mdns_rx {
            while let Ok(ev) = rx.try_recv() {
                if let ServiceEvent::ServiceResolved(info) = ev {
                    mdns_services_resolved += 1;
                    let elapsed = t0.elapsed().as_millis() as u64;
                    if first_detection_ms.is_none() {
                        first_detection_ms = Some(elapsed);
                    }
                    let mut props: Vec<(String, String)> = Vec::new();
                    for p in info.get_properties().iter() {
                        props.push((p.key().to_string(), p.val_str().to_string()));
                    }
                    let txt_valid = MdnsTxtRecord::validate_txt_keys(&props).is_ok();
                    let mid = info.get_property_val_str("michi_id").map(str::to_string);
                    let service = info.get_property_val_str("service").map(str::to_string);
                    let roles: Vec<String> = info
                        .get_property_val_str("roles")
                        .map(|r| r.split(',').map(str::to_string).collect())
                        .unwrap_or_default();
                    let addr = info
                        .get_addresses()
                        .iter()
                        .find(|ip| ip.is_ipv4())
                        .or_else(|| info.get_addresses().iter().next())
                        .map(|ip| ip.to_string())
                        .unwrap_or_else(|| info.get_hostname().trim_end_matches('.').to_string());
                    let port = info.get_port();
                    let key = mid.clone().unwrap_or_else(|| format!("mdns:{addr}:{port}"));
                    let ep = format!("{addr}:{port}");

                    let entry = devices.entry(key).or_insert_with(|| DiscoveredEndpoint {
                        michi_id: mid.clone(),
                        device_id: None,
                        name: Some(info.get_fullname().to_string()),
                        service: service.clone(),
                        roles: roles.clone(),
                        host: addr.clone(),
                        port,
                        transports: BTreeSet::new(),
                        first_detected_ms: elapsed,
                        whisker_verified: false,
                        mdns_txt_valid: Some(txt_valid),
                        http_info_ok: false,
                        http_identity_verified: false,
                        http_identity_pop_verified: None,
                        http_capabilities_ok: false,
                        http_discovery_status_ok: false,
                        server_boot_id: info
                            .get_property_val_str("server_boot_id")
                            .map(str::to_string),
                        michi_home_id: info
                            .get_property_val_str("michi_home_id")
                            .map(str::to_string),
                        tls_ready: info
                            .get_property_val_str("tls_ready")
                            .and_then(|s| s.parse::<bool>().ok()),
                        tls_port: info
                            .get_property_val_str("tls_port")
                            .and_then(|s| s.parse::<u16>().ok()),
                        duplicate_endpoints: Vec::new(),
                        checks: Vec::new(),
                    });
                    entry.transports.insert("MDNS".to_string());
                    entry.mdns_txt_valid = Some(txt_valid);
                    if format!("{}:{}", entry.host, entry.port) != ep
                        && !entry.duplicate_endpoints.contains(&ep)
                    {
                        entry.duplicate_endpoints.push(ep);
                        duplicates_detected += 1;
                    }
                    entry.checks.push(ProbeCheck {
                        provenance: "MDNS",
                        status: if txt_valid { "PASS" } else { "FAIL" },
                        detail: format!(
                            "Resolved {} at {}:{} (txt_allowlist_valid={})",
                            info.get_fullname(),
                            addr,
                            port,
                            txt_valid
                        ),
                    });
                }
            }
        }

        // Poll Whisker UDP with 100ms slice so mDNS stays responsive
        if let Some(ref sock) = whisker_sock {
            let remaining = deadline.saturating_duration_since(Instant::now());
            let slice = remaining.min(Duration::from_millis(100));
            if let Ok(Ok((n, src))) =
                tokio::time::timeout(slice, sock.recv_from(&mut udp_buf)).await
            {
                whisker_packets_seen += 1;
                if let Ok(ann) =
                    serde_json::from_slice::<michi_identity::types::Announce>(&udp_buf[..n])
                {
                    let elapsed = t0.elapsed().as_millis() as u64;
                    if first_detection_ms.is_none() {
                        first_detection_ms = Some(elapsed);
                    }
                    let trust = engine.verify_announce(&ann, Some(src));
                    let verified_mid = match trust {
                        Ok(TrustLevel::Verified(mid)) => Some(mid),
                        _ => None,
                    };
                    let key = verified_mid
                        .clone()
                        .or_else(|| ann.michi_id.clone())
                        .unwrap_or_else(|| format!("whisker:{}:{}", ann.host, ann.port));
                    let ep = format!("{}:{}", ann.host, ann.port);
                    let entry = devices.entry(key).or_insert_with(|| DiscoveredEndpoint {
                        michi_id: verified_mid.clone().or_else(|| ann.michi_id.clone()),
                        device_id: Some(ann.device_id.clone()),
                        name: Some(ann.name.clone()),
                        service: Some(ann.service.as_str().to_string()),
                        roles: ann.roles.iter().map(|r| r.as_str().to_string()).collect(),
                        host: ann.host.clone(),
                        port: ann.port,
                        transports: BTreeSet::new(),
                        first_detected_ms: elapsed,
                        whisker_verified: verified_mid.is_some(),
                        mdns_txt_valid: None,
                        http_info_ok: false,
                        http_identity_verified: false,
                        http_identity_pop_verified: None,
                        http_capabilities_ok: false,
                        http_discovery_status_ok: false,
                        server_boot_id: None,
                        michi_home_id: ann.michi_home_id.clone(),
                        tls_ready: None,
                        tls_port: None,
                        duplicate_endpoints: Vec::new(),
                        checks: Vec::new(),
                    });
                    entry.transports.insert("WHISKER".to_string());
                    if verified_mid.is_some() {
                        entry.whisker_verified = true;
                        entry.michi_id = verified_mid;
                    }
                    if format!("{}:{}", entry.host, entry.port) != ep
                        && !entry.duplicate_endpoints.contains(&ep)
                    {
                        entry.duplicate_endpoints.push(ep);
                        duplicates_detected += 1;
                    }
                    entry.checks.push(ProbeCheck {
                        provenance: "WHISKER",
                        status: if entry.whisker_verified {
                            "PASS"
                        } else {
                            "FAIL"
                        },
                        detail: format!(
                            "Received {} from {} (announced {}:{}, verified={})",
                            ann.service.as_str(),
                            src,
                            ann.host,
                            ann.port,
                            entry.whisker_verified
                        ),
                    });
                }
            }
        } else {
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
    }

    if let Some((daemon, _)) = mdns_rx {
        let _ = daemon.shutdown();
    }

    // 3. Probe HTTP /api/v1/server/info + /api/v1/capabilities + /api/v1/discovery/status
    let http_client = reqwest::Client::builder()
        .timeout(Duration::from_secs(3))
        .build()
        .unwrap();
    let mut device_list: Vec<DiscoveredEndpoint> = devices.into_values().collect();
    for dev in &mut device_list {
        probe_http_endpoint(&http_client, dev).await;
    }

    if mdns_services_resolved > 0 && whisker_packets_seen == 0 && args.enable_whisker {
        summary_checks.push(ProbeCheck {
            provenance: "WHISKER",
            status: "WARN",
            detail: format!(
                "mDNS resolved {} service(s) but 0 Whisker UDP packets were received on {}:{}. On Linux desktops with ufw/firewalld (e.g. CachyOS), inbound UDP {} may be blocked locally (allow with `sudo ufw allow {}/udp`).",
                mdns_services_resolved, args.group, args.port, args.port, args.port
            ),
        });
    }

    let report = ProbeReport {
        tool: "michi-discovery-probe",
        version: env!("CARGO_PKG_VERSION"),
        started_at,
        elapsed_ms: t0.elapsed().as_millis() as u64,
        multicast_group: args.group.to_string(),
        multicast_port: args.port,
        mdns_service_type: MDNS_SERVICE_FQDN,
        first_detection_ms,
        whisker_packets_seen,
        mdns_services_resolved,
        duplicates_detected,
        devices: device_list,
        summary_checks,
    };

    let _ = std::fs::remove_dir_all(&tmp_dir);

    if args.format == "json" {
        println!("{}", serde_json::to_string_pretty(&report).unwrap());
    } else {
        println!("# Michi Discovery Probe Report (R1.6)\n");
        println!("- **Started:** {}", report.started_at);
        println!("- **Window:** {} ms", report.elapsed_ms);
        println!(
            "- **First Detection:** {}",
            report
                .first_detection_ms
                .map(|m| format!("{m} ms"))
                .unwrap_or_else(|| "NONE".to_string())
        );
        println!(
            "- **Whisker:** {}:{} (packets seen: {})",
            report.multicast_group, report.multicast_port, report.whisker_packets_seen
        );
        println!(
            "- **mDNS:** `{}` (services resolved: {})",
            report.mdns_service_type, report.mdns_services_resolved
        );
        println!(
            "- **Duplicates Detected:** {}\n",
            report.duplicates_detected
        );

        println!("## Transport Checks\n");
        for c in &report.summary_checks {
            println!("- `[{}]` **{}** — {}", c.provenance, c.status, c.detail);
        }

        println!("\n## Discovered Devices ({})\n", report.devices.len());
        if report.devices.is_empty() {
            println!("No Michi devices discovered within the timeout window.");
        } else {
            for d in &report.devices {
                let transports: Vec<&str> = d.transports.iter().map(String::as_str).collect();
                println!(
                    "### {} (`{}`)\n- **Endpoint:** `{}:{}`\n- **Michi ID:** `{}`\n- **Service:** `{}`\n- **Transports:** `{}`\n- **First Detected:** {} ms\n- **Whisker Verified:** {} | **mDNS TXT Valid:** {:?} | **HTTP Identity Verified:** {} | **Capabilities OK:** {} | **TLS Ready:** {:?}\n",
                    d.name.as_deref().unwrap_or("Unknown"),
                    d.service.as_deref().unwrap_or("unknown"),
                    d.host,
                    d.port,
                    d.michi_id.as_deref().unwrap_or("none"),
                    d.service.as_deref().unwrap_or("unknown"),
                    transports.join(", "),
                    d.first_detected_ms,
                    d.whisker_verified,
                    d.mdns_txt_valid,
                    d.http_identity_verified,
                    d.http_capabilities_ok,
                    d.tls_ready,
                );
            }
        }
    }

    if let Some(expected_mid) = args.expect_michi_id {
        let found = report.devices.iter().any(|d| {
            d.michi_id.as_deref() == Some(expected_mid.as_str())
                && (d.whisker_verified || d.http_identity_verified)
        });
        if !found {
            eprintln!("FAIL: expected verified michi_id '{expected_mid}' was not discovered");
            std::process::exit(2);
        }
    }
}
