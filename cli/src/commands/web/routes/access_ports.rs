//! Open ports on the Access page as a flow: networks on the left, the host
//! firewall in the middle, the ports on the right (access.html.hbs).
//!
//! Each port is reached from one scope (every network, one VPN, this server
//! only, one address). The edge from its scope shows what the firewall does
//! with it (`firewall` in `neo.exposure.report`, nix/modules/core/exposure.nix).
//! The geometry is computed here, in percent of the diagram, so the page needs
//! no script: the SVG stretches with `preserveAspectRatio="none"`.
use serde::Serialize;

use super::access::{exposure_tags, Firewall, ReportPlaces, ReportPort};
use crate::commands::web::nix::sections::humanize;

/// One network the ports are reached from (left column).
#[derive(Serialize, Default, Debug)]
pub(super) struct FlowSource {
    id: String,
    label: String,
    detail: String,
    /// Icon in the template: globe, vpn, server, address.
    icon: &'static str,
    /// Networks inside "every network", as chips.
    networks: Vec<&'static str>,
    /// Vertical centre in percent of the diagram.
    y: f64,
}

/// One port (right column) and the edge to it.
#[derive(Serialize, Default, Debug)]
pub(super) struct FlowPort {
    port: u32,
    protocol: String,
    label: String,
    login: String,
    open: bool,
    described: bool,
    service: Option<String>,
    service_url: Option<String>,
    firewall: Firewall,
    firewall_label: &'static str,
    firewall_help: String,
    /// Colour of the edge and its firewall mark (Tailwind class).
    tone: &'static str,
    /// Badge colour of the firewall chip.
    chip: &'static str,
    /// Icon of the firewall mark: check, lock, cross, warn.
    mark: &'static str,
    /// The edge goes around the firewall (dashed).
    dashed: bool,
    /// Scope in words, for narrow screens (no diagram there).
    scope: String,
    y: f64,
    /// SVG path of the edge (viewBox 0 0 100 100).
    edge: String,
    /// Where the edge crosses the firewall, in percent.
    cross_y: f64,
    /// Quick-filter tags (access_filter.js), space-separated.
    pub(super) tags: String,
}

#[derive(Serialize, Default, Debug)]
pub(super) struct PortsFlow {
    sources: Vec<FlowSource>,
    pub(super) ports: Vec<FlowPort>,
    /// Number of rows, for the diagram height.
    rows: usize,
    /// Some port goes around the firewall (legend).
    any_docker: bool,
    any_blocked: bool,
    firewall_off: bool,
}

/// Where a port is reached from.
struct Scope {
    order: u8,
    id: String,
    label: String,
    detail: String,
    icon: &'static str,
}

fn scope(order: u8, id: String, label: String, detail: &str, icon: &'static str) -> Scope {
    Scope {
        order,
        id,
        label,
        detail: detail.into(),
        icon,
    }
}

fn scope_of(p: &ReportPort) -> Scope {
    if !p.is_wildcard() {
        let address = p.address.trim();
        return scope(
            4,
            format!("addr:{address}"),
            format!("Address {address}"),
            "Only traffic sent to this address",
            "address",
        );
    }
    match (p.interface.as_deref(), p.vpn_place()) {
        (None, _) => scope(
            0,
            "everywhere".into(),
            "Every network".into(),
            "Anyone who can reach this server",
            "globe",
        ),
        (_, Some("netbird")) => scope(
            1,
            "netbird".into(),
            "NetBird".into(),
            "Your NetBird devices only",
            "vpn",
        ),
        (_, Some("tailscale")) => scope(
            2,
            "tailscale".into(),
            "Tailscale".into(),
            "Your Tailscale devices only",
            "vpn",
        ),
        (Some(i), _) if i.starts_with("ve-") => scope(
            5,
            "server".into(),
            "This server".into(),
            "Programs on this server only",
            "server",
        ),
        (Some(i), _) => scope(
            3,
            format!("if:{i}"),
            format!("Network {i}"),
            "Only this network",
            "vpn",
        ),
    }
}

fn firewall_text(state: Firewall, scope: &str) -> (&'static str, String) {
    match state {
        Firewall::Allowed => (
            "Firewall lets it in",
            "A firewall rule opens this port to every network.".into(),
        ),
        Firewall::Interface => (
            "Firewall: this network only",
            format!("The firewall opens this port only for {scope}. It drops the same port from every other network."),
        ),
        Firewall::Docker => (
            "Skips the firewall",
            "No firewall rule opens this port, but Docker publishes it. Docker's rules come before the firewall, so every network reaches it anyway.".into(),
        ),
        Firewall::Blocked => (
            "Blocked by the firewall",
            "Something listens on this port, but the firewall drops traffic from outside.".into(),
        ),
        Firewall::Off => (
            "Firewall is off",
            "The firewall is switched off, so nothing filters this port.".into(),
        ),
        Firewall::Unknown => ("Unknown", "Neo does not know what the firewall does with this port.".into()),
    }
}

/// (tone, chip, mark) of a firewall state.
fn firewall_style(state: Firewall) -> (&'static str, &'static str, &'static str) {
    match state {
        Firewall::Allowed => ("text-success", "badge-success", "check"),
        Firewall::Interface => ("text-info", "badge-info", "lock"),
        Firewall::Blocked => ("text-base-content/40", "badge-ghost", "cross"),
        _ => ("text-warning", "badge-warning", "warn"),
    }
}

fn port_tags(p: &ReportPort, scope_id: &str) -> String {
    let internet = scope_id == "everywhere" && p.firewall != Firewall::Blocked;
    exposure_tags(
        internet,
        p.open || !p.described,
        &[
            (p.firewall.skipped(), "skipsfw"),
            (!p.described || p.firewall == Firewall::Off, "risk"),
        ],
    )
}

fn round2(x: f64) -> f64 {
    (x * 100.0).round() / 100.0
}

fn centre(row: usize, rows: usize) -> f64 {
    round2((row as f64 + 0.5) * 100.0 / rows as f64)
}

pub(super) fn build(ports: &[ReportPort], places: &ReportPlaces) -> PortsFlow {
    let mut rows: Vec<(Scope, &ReportPort)> = ports.iter().map(|p| (scope_of(p), p)).collect();
    rows.sort_by(|(a, pa), (b, pb)| {
        (a.order, &a.id, pa.port, &pa.protocol).cmp(&(b.order, &b.id, pb.port, &pb.protocol))
    });
    let n = rows.len();

    let mut sources: Vec<FlowSource> = Vec::new();
    let mut members: Vec<Vec<usize>> = Vec::new();
    for (i, (sc, _)) in rows.iter().enumerate() {
        match sources.iter().position(|s| s.id == sc.id) {
            Some(k) => members[k].push(i),
            None => {
                let networks = if sc.id == "everywhere" {
                    let mut v = vec!["Internet", "Home network"];
                    if places.netbird {
                        v.push("NetBird");
                    }
                    if places.tailscale {
                        v.push("Tailscale");
                    }
                    v
                } else {
                    Vec::new()
                };
                sources.push(FlowSource {
                    id: sc.id.clone(),
                    label: sc.label.clone(),
                    detail: sc.detail.clone(),
                    icon: sc.icon,
                    networks,
                    y: 0.0,
                });
                members.push(vec![i]);
            }
        }
    }
    for (s, m) in sources.iter_mut().zip(&members) {
        let sum: f64 = m.iter().map(|&i| centre(i, n)).sum();
        s.y = round2(sum / m.len() as f64);
    }

    let flow_ports: Vec<FlowPort> = rows
        .iter()
        .enumerate()
        .map(|(i, (sc, p))| {
            let src = sources.iter().find(|s| s.id == sc.id);
            let ys = src.map_or(0.0, |s| s.y);
            let scope = src.map_or(String::new(), |s| s.label.clone());
            let yp = centre(i, n);
            let (edge, cross_y) = if p.firewall == Firewall::Blocked {
                // Ends at the firewall.
                (format!("M0 {ys} C25 {ys} 25 {yp} 50 {yp}"), yp)
            } else {
                (
                    format!("M0 {ys} C50 {ys} 50 {yp} 100 {yp}"),
                    round2((ys + yp) / 2.0),
                )
            };
            let (firewall_label, firewall_help) = firewall_text(p.firewall, &scope);
            let (tone, chip, mark) = firewall_style(p.firewall);
            FlowPort {
                port: p.port,
                protocol: p.protocol.to_uppercase(),
                label: p.label.clone(),
                login: if p.described {
                    p.login.clone()
                } else {
                    "Unknown".into()
                },
                open: p.open,
                described: p.described,
                service_url: p
                    .service
                    .as_ref()
                    .map(|s| format!("/configuration/option/{s}")),
                service: p.service.as_ref().map(|s| humanize(s)),
                firewall: p.firewall,
                firewall_label,
                firewall_help,
                tone,
                chip,
                mark,
                dashed: p.firewall.skipped(),
                tags: port_tags(p, &sc.id),
                scope,
                y: yp,
                edge,
                cross_y,
            }
        })
        .collect();

    PortsFlow {
        any_docker: flow_ports.iter().any(|p| p.firewall == Firewall::Docker),
        any_blocked: flow_ports.iter().any(|p| p.firewall == Firewall::Blocked),
        firewall_off: flow_ports.iter().any(|p| p.firewall == Firewall::Off),
        rows: n,
        sources,
        ports: flow_ports,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn port(port: u32, iface: Option<&str>, firewall: Firewall) -> ReportPort {
        ReportPort {
            protocol: "tcp".into(),
            port,
            interface: iface.map(str::to_string),
            described: true,
            label: format!("Port {port}"),
            login: "x".into(),
            firewall,
            ..Default::default()
        }
    }

    #[test]
    fn groups_ports_by_scope_and_centres_sources() {
        let ports = vec![
            port(9982, Some("ve-streamproxy"), Firewall::Interface),
            port(443, None, Firewall::Allowed),
            port(9980, None, Firewall::Docker),
            port(5353, Some("wt0"), Firewall::Interface),
        ];
        let places = ReportPlaces {
            netbird: true,
            ..Default::default()
        };
        let f = build(&ports, &places);
        let order: Vec<u32> = f.ports.iter().map(|p| p.port).collect();
        assert_eq!(order, [443, 9980, 5353, 9982]);
        let ids: Vec<&str> = f.sources.iter().map(|s| s.id.as_str()).collect();
        assert_eq!(ids, ["everywhere", "netbird", "server"]);
        // Every network owns rows 0 and 1 of 4: centres 12.5 and 37.5.
        assert_eq!(f.sources[0].y, 25.0);
        assert_eq!(
            f.sources[0].networks,
            ["Internet", "Home network", "NetBird"]
        );
        assert_eq!(f.ports[1].edge, "M0 25 C50 25 50 37.5 100 37.5");
        assert_eq!(f.ports[1].firewall_label, "Skips the firewall");
        assert_eq!(f.ports[1].tags, "internet skipsfw");
        assert_eq!(f.ports[2].tags, "");
        assert!(f.any_docker);
        assert_eq!(f.ports[2].scope, "NetBird");
    }

    #[test]
    fn blocked_edge_stops_at_the_firewall() {
        let f = build(
            &[port(8080, None, Firewall::Blocked)],
            &ReportPlaces::default(),
        );
        assert_eq!(f.ports[0].edge, "M0 50 C25 50 25 50 50 50");
        assert!(f.any_blocked);
    }

    #[test]
    fn bound_address_is_its_own_scope() {
        let mut p = port(9982, None, Firewall::Docker);
        p.address = "10.233.0.1".into();
        let f = build(&[p], &ReportPlaces::default());
        assert_eq!(f.sources[0].label, "Address 10.233.0.1");
    }
}
