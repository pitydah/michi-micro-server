//! Deterministic network interface classification & selection policy for Michi Link
//! LAN discovery (Whisker UDP multicast + mDNS / DNS-SD).
//!
//! Policy invariants (R16-02 / R16-03 / R16-05):
//! - Ranks eligible physical LAN IPv4 interfaces deterministically:
//!   Ethernet > Wi-Fi > other physical RFC1918 LAN > other non-virtual IPv4.
//! - Excludes loopback (`127.0.0.0/8`), link-local (`169.254.0.0/16`),
//!   container/VM bridges (`docker*`, `br-*`, `veth*`, `virbr*`, `podman*`,
//!   `cni*`, `flannel*`, `kube*`, `cali*`, `lxc*`, `incus*`), and VPN/Tailscale
//!   interfaces (`tailscale*`, `utun*`, `wg*`, `tun*`, `tap*`, `zt*`, CGNAT
//!   `100.64.0.0/10`) from LAN multicast/mDNS advertisement.
//! - Never invents multicast over Tailscale (Tailscale is an explicit unicast/QR transport).
//! - Detects container-bridge-only isolation (e.g. Docker bridge mode without
//!   `network_mode: host`) so diagnostics can clearly tell operators why LAN
//!   devices cannot auto-discover the server.

use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::net::{IpAddr, Ipv4Addr};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum InterfaceKind {
    Ethernet,
    Wifi,
    LanOther,
    Tailscale,
    ContainerBridge,
    Loopback,
    LinkLocal,
    Other,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InterfaceCandidate {
    pub name: String,
    pub ip: Ipv4Addr,
    pub is_loopback: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EvaluatedInterface {
    pub name: String,
    pub ip: String,
    pub kind: InterfaceKind,
    pub selected: bool,
    pub reason: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InterfaceEvaluation {
    pub evaluated: Vec<EvaluatedInterface>,
    pub selected: Vec<(String, Ipv4Addr)>,
    pub bridge_isolation_detected: bool,
    pub warnings: Vec<String>,
}

pub fn is_rfc1918(ip: Ipv4Addr) -> bool {
    let o = ip.octets();
    o[0] == 10 || (o[0] == 172 && (16..=31).contains(&o[1])) || (o[0] == 192 && o[1] == 168)
}

/// RFC 6598 Shared Address Space (`100.64.0.0/10`) used by Tailscale and CGNAT overlays.
pub fn is_cgnat_or_tailscale_ip(ip: Ipv4Addr) -> bool {
    let o = ip.octets();
    o[0] == 100 && (64..=127).contains(&o[1])
}

pub fn is_tailscale_or_vpn_name(name: &str) -> bool {
    let l = name.to_ascii_lowercase();
    l.starts_with("tailscale")
        || l.starts_with("ts")
        || l.starts_with("utun")
        || l.starts_with("wg")
        || l.starts_with("tun")
        || l.starts_with("tap")
        || l.starts_with("zt")
        || l.starts_with("nordlynx")
        || l.starts_with("mullvad")
        || l.starts_with("ppp")
}

pub fn is_container_or_virtual_bridge(name: &str) -> bool {
    let l = name.to_ascii_lowercase();
    l.starts_with("docker")
        || l.starts_with("br-")
        || l.starts_with("veth")
        || l.starts_with("virbr")
        || l.starts_with("podman")
        || l.starts_with("cni")
        || l.starts_with("flannel")
        || l.starts_with("kube")
        || l.starts_with("cali")
        || l.starts_with("lxc")
        || l.starts_with("incus")
        || l.starts_with("vboxnet")
        || l.starts_with("vmnet")
}

pub fn is_ethernet_name(name: &str) -> bool {
    let l = name.to_ascii_lowercase();
    l.starts_with("eth")
        || l.starts_with("enp")
        || l.starts_with("eno")
        || l.starts_with("ens")
        || l.starts_with("enx")
        || l.starts_with("em")
        || l.starts_with("lan")
        || l == "en0"
        || l == "en1"
}

pub fn is_wifi_name(name: &str) -> bool {
    let l = name.to_ascii_lowercase();
    l.starts_with("wlan")
        || l.starts_with("wlp")
        || l.starts_with("wlx")
        || l.starts_with("wl")
        || l.starts_with("wifi")
        || l.starts_with("ath")
}

/// Heuristic: inside a Linux container running in Docker bridge mode, the container's
/// sole non-loopback NIC is often named `eth0` with an IP in `172.17.0.0/16` (or `172.18..31.0.0/16`)
/// while `/.dockerenv` (or container cgroup) is present.
pub fn is_likely_docker_bridge_eth0(name: &str, ip: Ipv4Addr, inside_container: bool) -> bool {
    if !inside_container {
        return false;
    }
    let l = name.to_ascii_lowercase();
    let o = ip.octets();
    (l == "eth0" || l.starts_with("eth")) && o[0] == 172 && (17..=31).contains(&o[1])
}

pub fn running_inside_container() -> bool {
    std::path::Path::new("/.dockerenv").exists()
        || std::path::Path::new("/run/.containerenv").exists()
}

/// Pure, deterministic evaluator for LAN discovery interface selection.
pub fn evaluate_interfaces(
    candidates: &[InterfaceCandidate],
    inside_container: bool,
) -> InterfaceEvaluation {
    let mut evaluated = Vec::with_capacity(candidates.len());
    let mut eligible: Vec<(u8, String, Ipv4Addr)> = Vec::new();
    let mut seen_ips: HashSet<Ipv4Addr> = HashSet::new();
    let mut saw_container_bridge = false;

    for c in candidates {
        let o = c.ip.octets();
        if c.is_loopback || c.ip.is_loopback() || o[0] == 127 {
            evaluated.push(EvaluatedInterface {
                name: c.name.clone(),
                ip: c.ip.to_string(),
                kind: InterfaceKind::Loopback,
                selected: false,
                reason: "excluded_loopback".to_string(),
            });
            continue;
        }
        if c.ip.is_unspecified() || c.ip.is_broadcast() || c.ip.is_multicast() {
            evaluated.push(EvaluatedInterface {
                name: c.name.clone(),
                ip: c.ip.to_string(),
                kind: InterfaceKind::Other,
                selected: false,
                reason: "excluded_non_unicast".to_string(),
            });
            continue;
        }
        if o[0] == 169 && o[1] == 254 {
            evaluated.push(EvaluatedInterface {
                name: c.name.clone(),
                ip: c.ip.to_string(),
                kind: InterfaceKind::LinkLocal,
                selected: false,
                reason: "excluded_link_local".to_string(),
            });
            continue;
        }
        if is_tailscale_or_vpn_name(&c.name) || is_cgnat_or_tailscale_ip(c.ip) {
            evaluated.push(EvaluatedInterface {
                name: c.name.clone(),
                ip: c.ip.to_string(),
                kind: InterfaceKind::Tailscale,
                selected: false,
                reason: "excluded_vpn_or_tailscale_no_multicast".to_string(),
            });
            continue;
        }
        if is_container_or_virtual_bridge(&c.name) {
            saw_container_bridge = true;
            evaluated.push(EvaluatedInterface {
                name: c.name.clone(),
                ip: c.ip.to_string(),
                kind: InterfaceKind::ContainerBridge,
                selected: false,
                reason: "excluded_container_or_virtual_bridge".to_string(),
            });
            continue;
        }
        if is_likely_docker_bridge_eth0(&c.name, c.ip, inside_container) {
            saw_container_bridge = true;
            evaluated.push(EvaluatedInterface {
                name: c.name.clone(),
                ip: c.ip.to_string(),
                kind: InterfaceKind::ContainerBridge,
                selected: false,
                reason: "excluded_docker_bridge_container_eth0".to_string(),
            });
            continue;
        }

        let (kind, rank) = if is_ethernet_name(&c.name) {
            (
                InterfaceKind::Ethernet,
                if is_rfc1918(c.ip) { 0u8 } else { 3u8 },
            )
        } else if is_wifi_name(&c.name) {
            (
                InterfaceKind::Wifi,
                if is_rfc1918(c.ip) { 1u8 } else { 4u8 },
            )
        } else {
            (
                InterfaceKind::LanOther,
                if is_rfc1918(c.ip) { 2u8 } else { 5u8 },
            )
        };

        let is_new = seen_ips.insert(c.ip);
        if is_new {
            eligible.push((rank, c.name.clone(), c.ip));
            evaluated.push(EvaluatedInterface {
                name: c.name.clone(),
                ip: c.ip.to_string(),
                kind,
                selected: true,
                reason: if is_rfc1918(c.ip) {
                    "selected_physical_lan_rfc1918".to_string()
                } else {
                    "selected_physical_lan_unicast".to_string()
                },
            });
        } else {
            evaluated.push(EvaluatedInterface {
                name: c.name.clone(),
                ip: c.ip.to_string(),
                kind,
                selected: false,
                reason: "excluded_duplicate_ip".to_string(),
            });
        }
    }

    // Deterministic sort: rank ASC, interface name ASC, IP octets ASC
    eligible.sort_by(|a, b| {
        a.0.cmp(&b.0)
            .then_with(|| a.1.cmp(&b.1))
            .then_with(|| a.2.cmp(&b.2))
    });
    let selected: Vec<(String, Ipv4Addr)> = eligible
        .into_iter()
        .map(|(_, name, ip)| (name, ip))
        .collect();

    let bridge_isolation_detected = selected.is_empty() && saw_container_bridge;
    let mut warnings = Vec::new();
    if bridge_isolation_detected {
        warnings.push(
            "Container bridge networking detected (no physical LAN IPv4 interface visible). \
             Whisker UDP multicast (224.0.0.167:53318) and mDNS (_michi-link._tcp.local.) cannot cross \
             Docker bridge NAT to Android/LAN devices. Deploy with `network_mode: host` (recommended for \
             ZimaOS/CasaOS/Linux) or set MICHI_ADVERTISE_HOST to the host LAN IP and use manual/QR onboarding."
                .to_string(),
        );
    } else if selected.is_empty() {
        warnings.push(
            "No eligible non-loopback LAN IPv4 interface found for multicast/mDNS discovery."
                .to_string(),
        );
    }

    InterfaceEvaluation {
        evaluated,
        selected,
        bridge_isolation_detected,
        warnings,
    }
}

/// Enumerate host IPv4 interfaces and evaluate them with the deterministic R1.6 policy.
pub fn evaluate_system_interfaces() -> InterfaceEvaluation {
    let mut candidates = Vec::new();
    if let Ok(ifaces) = if_addrs::get_if_addrs() {
        for iface in ifaces {
            if let IpAddr::V4(v4) = iface.ip() {
                let is_loopback = iface.is_loopback();
                candidates.push(InterfaceCandidate {
                    name: iface.name,
                    ip: v4,
                    is_loopback,
                });
            }
        }
    }
    evaluate_interfaces(&candidates, running_inside_container())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_ethernet_prioritized_over_wifi_and_docker_tailscale_excluded() {
        let candidates = vec![
            InterfaceCandidate {
                name: "lo".into(),
                ip: Ipv4Addr::new(127, 0, 0, 1),
                is_loopback: true,
            },
            InterfaceCandidate {
                name: "docker0".into(),
                ip: Ipv4Addr::new(172, 17, 0, 1),
                is_loopback: false,
            },
            InterfaceCandidate {
                name: "br-abcdef1234".into(),
                ip: Ipv4Addr::new(172, 20, 0, 1),
                is_loopback: false,
            },
            InterfaceCandidate {
                name: "tailscale0".into(),
                ip: Ipv4Addr::new(100, 100, 50, 12),
                is_loopback: false,
            },
            InterfaceCandidate {
                name: "wlan0".into(),
                ip: Ipv4Addr::new(192, 168, 1, 88),
                is_loopback: false,
            },
            InterfaceCandidate {
                name: "enp3s0".into(),
                ip: Ipv4Addr::new(192, 168, 1, 50),
                is_loopback: false,
            },
        ];

        let eval = evaluate_interfaces(&candidates, false);
        assert!(!eval.bridge_isolation_detected);
        assert!(eval.warnings.is_empty());
        assert_eq!(eval.selected.len(), 2);
        // Ethernet first, Wi-Fi second
        assert_eq!(
            eval.selected[0],
            ("enp3s0".into(), Ipv4Addr::new(192, 168, 1, 50))
        );
        assert_eq!(
            eval.selected[1],
            ("wlan0".into(), Ipv4Addr::new(192, 168, 1, 88))
        );
    }

    #[test]
    fn test_docker_bridge_only_container_detects_isolation() {
        let candidates = vec![
            InterfaceCandidate {
                name: "lo".into(),
                ip: Ipv4Addr::new(127, 0, 0, 1),
                is_loopback: true,
            },
            InterfaceCandidate {
                name: "eth0".into(),
                ip: Ipv4Addr::new(172, 17, 0, 2),
                is_loopback: false,
            },
        ];

        let eval = evaluate_interfaces(&candidates, true);
        assert!(eval.selected.is_empty());
        assert!(eval.bridge_isolation_detected);
        assert!(!eval.warnings.is_empty());
    }
}
