//! The network a cloud hands a VM on a NoCloud disc (volume label `cidata`), for bia's rescue.
//!
//! Proxmox-based hosts (CubePath among them) give every VM a small CD-ROM with its address and
//! no DHCP. Installed bia reads it with `bia-cidata` (Python); the rescue has no Python, so the
//! rescue ISO reads it here, with the same rules: cloud-init's network-config v1 or v2 (netplan),
//! interfaces matched by MAC (names differ between systems), a bare address is a single one
//! (/32, /128), and a gateway outside every local IPv4 subnet is reached on-link.
//!
//! The output is the rescue's network lines (as `takeover::net::rescue_lines` writes them):
//! `if <mac>`, `mtu <n>`, `addr <cidr>`, `route4 <gw> onlink|via`, `route6 <gw>`, `dns <ip>`,
//! and `dhcp` for an interface the disc leaves to DHCP.
use anyhow::{bail, Context, Result};
use serde_yaml::Value;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};

#[derive(Debug, Default, Clone, PartialEq)]
pub struct Iface {
    /// `52:54:00:7e:00:02`, lower case.
    pub mac: String,
    pub dhcp4: bool,
    pub auto6: bool,
    /// With prefix: `10.0.2.16/32`, `2001:db8::5/64`.
    pub addresses: Vec<String>,
    pub dns: Vec<String>,
    pub mtu: Option<u64>,
    pub gateway4: Option<Ipv4Addr>,
    pub gateway6: Option<Ipv6Addr>,
    pub onlink4: bool,
}

fn text(v: &Value) -> Option<String> {
    match v {
        Value::String(s) => Some(s.trim().to_string()),
        Value::Number(n) => Some(n.to_string()),
        Value::Bool(b) => Some(b.to_string()),
        _ => None,
    }
}

fn truthy(v: Option<&Value>) -> bool {
    match v {
        Some(Value::Bool(b)) => *b,
        Some(v) => text(v).is_some_and(|t| {
            matches!(t.to_ascii_lowercase().as_str(), "true" | "yes" | "on" | "1")
        }),
        None => false,
    }
}

/// `52:54:00:7E:00:02`, `525400-7e0002`, … → `52:54:00:7e:00:02`.
fn mac(v: &Value) -> Option<String> {
    let hex: String = text(v)?
        .chars()
        .filter(|c| c.is_ascii_hexdigit())
        .collect::<String>()
        .to_ascii_lowercase();
    if hex.len() != 12 {
        return None;
    }
    Some(
        (0..6)
            .map(|i| &hex[i * 2..i * 2 + 2])
            .collect::<Vec<_>>()
            .join(":"),
    )
}

fn netmask_prefix(nm: &str) -> Result<u8> {
    if nm.contains('.') {
        let m: Ipv4Addr = nm.parse().with_context(|| format!("netmask {nm}"))?;
        let bits = u32::from(m);
        if bits.leading_ones() + bits.trailing_zeros() != 32 {
            bail!("netmask {nm} is not contiguous");
        }
        Ok(bits.leading_ones() as u8)
    } else {
        Ok(nm.parse().with_context(|| format!("prefix {nm}"))?)
    }
}

/// `1.2.3.4` + netmask/prefix → `1.2.3.4/24`; a bare address is a single one.
fn with_prefix(address: &str, netmask: Option<&str>, prefix: Option<&str>) -> Result<String> {
    let a = address.trim();
    if let Some((ip, p)) = a.split_once('/') {
        let ip: IpAddr = ip.parse().with_context(|| format!("address {a}"))?;
        let p: u8 = p.parse().with_context(|| format!("address {a}"))?;
        if p > if ip.is_ipv4() { 32 } else { 128 } {
            bail!("address {a}: prefix too long");
        }
        return Ok(format!("{ip}/{p}"));
    }
    let ip: IpAddr = a.parse().with_context(|| format!("address {a}"))?;
    let p = match (prefix, netmask) {
        (Some(p), _) => netmask_prefix(p)?,
        (None, Some(nm)) => netmask_prefix(nm)?,
        (None, None) => {
            if ip.is_ipv4() {
                32
            } else {
                128
            }
        }
    };
    Ok(format!("{ip}/{p}"))
}

impl Iface {
    fn add_gateway(&mut self, gw: &str, onlink: bool) -> Result<()> {
        match gw
            .trim()
            .parse::<IpAddr>()
            .with_context(|| format!("gateway {gw}"))?
        {
            IpAddr::V4(g) => {
                self.gateway4 = Some(g);
                self.onlink4 |= onlink;
            }
            IpAddr::V6(g) => self.gateway6 = Some(g),
        }
        Ok(())
    }

    /// A gateway outside every local IPv4 subnet (a /32) can only be reached on-link.
    fn settle(&mut self) {
        if let (Some(g), false) = (self.gateway4, self.onlink4) {
            let inside = self.addresses.iter().filter(|a| !a.contains(':')).any(|a| {
                let Some((ip, p)) = a.split_once('/') else {
                    return false;
                };
                let (Ok(ip), Ok(p)) = (ip.parse::<Ipv4Addr>(), p.parse::<u32>()) else {
                    return false;
                };
                let mask = if p == 0 {
                    0
                } else {
                    u32::MAX << (32 - p.min(32))
                };
                u32::from(ip) & mask == u32::from(g) & mask
            });
            self.onlink4 = !inside;
        }
    }
}

fn get<'a>(v: &'a Value, k: &str) -> Option<&'a Value> {
    v.as_mapping()?.get(Value::String(k.into()))
}

fn list(v: Option<&Value>) -> &[Value] {
    v.and_then(Value::as_sequence)
        .map(Vec::as_slice)
        .unwrap_or(&[])
}

fn parse_v2(net: &Value) -> Result<Vec<Iface>> {
    let mut out = vec![];
    let Some(eths) = get(net, "ethernets").and_then(Value::as_mapping) else {
        return Ok(out);
    };
    for (_, e) in eths {
        // matched by name only: bia names interfaces differently
        let Some(m) = get(e, "match")
            .and_then(|m| get(m, "macaddress"))
            .and_then(mac)
        else {
            continue;
        };
        let mut i = Iface {
            mac: m,
            dhcp4: truthy(get(e, "dhcp4")),
            auto6: truthy(get(e, "dhcp6")) || truthy(get(e, "accept-ra")),
            mtu: get(e, "mtu").and_then(text).and_then(|t| t.parse().ok()),
            ..Default::default()
        };
        for a in list(get(e, "addresses")) {
            // an address may be a key with options under it ({"1.2.3.4/24": {lifetime: …}})
            let a = match a {
                Value::Mapping(m) => m.keys().next().and_then(text),
                v => text(v),
            };
            if let Some(a) = a {
                i.addresses.push(with_prefix(&a, None, None)?);
            }
        }
        for k in ["gateway4", "gateway6"] {
            if let Some(g) = get(e, k).and_then(text) {
                i.add_gateway(&g, false)?;
            }
        }
        for r in list(get(e, "routes")) {
            let to = get(r, "to").and_then(text).unwrap_or_default();
            if matches!(to.as_str(), "default" | "0.0.0.0/0" | "::/0") {
                if let Some(via) = get(r, "via").and_then(text) {
                    i.add_gateway(&via, truthy(get(r, "on-link")))?;
                }
            }
        }
        if let Some(ns) = get(e, "nameservers") {
            i.dns = list(get(ns, "addresses")).iter().filter_map(text).collect();
        }
        out.push(i);
    }
    Ok(out)
}

fn parse_v1(net: &Value) -> Result<(Vec<Iface>, Vec<String>)> {
    let (mut out, mut dns) = (vec![], vec![]);
    for c in list(get(net, "config")) {
        let t = get(c, "type").and_then(text).unwrap_or_default();
        if t == "nameserver" {
            dns.extend(list(get(c, "address")).iter().filter_map(text));
            continue;
        }
        let Some(m) = get(c, "mac_address")
            .and_then(mac)
            .filter(|_| t == "physical")
        else {
            continue;
        };
        let mut i = Iface {
            mac: m,
            mtu: get(c, "mtu").and_then(text).and_then(|t| t.parse().ok()),
            ..Default::default()
        };
        for s in list(get(c, "subnets")) {
            let st = get(s, "type").and_then(text).unwrap_or_default();
            match st.as_str() {
                "dhcp" | "dhcp4" => i.dhcp4 = true,
                "dhcp6" | "ipv6_slaac" | "ipv6_dhcpv6-stateless" | "ipv6_dhcpv6-stateful" => {
                    i.auto6 = true
                }
                "static" | "static6" => {
                    if let Some(a) = get(s, "address").and_then(text) {
                        let nm = get(s, "netmask").and_then(text);
                        let p = get(s, "prefix").and_then(text);
                        i.addresses
                            .push(with_prefix(&a, nm.as_deref(), p.as_deref())?);
                        if let Some(g) = get(s, "gateway").and_then(text) {
                            i.add_gateway(&g, false)?;
                        }
                        i.dns
                            .extend(list(get(s, "dns_nameservers")).iter().filter_map(text));
                    }
                }
                _ => {}
            }
            for r in list(get(s, "routes")) {
                let n = get(r, "network").and_then(text).unwrap_or_default();
                if matches!(n.as_str(), "0.0.0.0" | "::") {
                    if let Some(g) = get(r, "gateway").and_then(text) {
                        i.add_gateway(&g, false)?;
                    }
                }
            }
        }
        out.push(i);
    }
    Ok((out, dns))
}

/// A network-config file → the interfaces it configures (by MAC) and its name servers.
pub fn parse(src: &str) -> Result<(Vec<Iface>, Vec<String>)> {
    let doc: Value = serde_yaml::from_str(src).context("network-config is not YAML")?;
    let net = get(&doc, "network").unwrap_or(&doc);
    let v1 = get(net, "version").and_then(text).as_deref() == Some("1");
    let (mut ifaces, dns) = if v1 {
        parse_v1(net)?
    } else {
        (parse_v2(net)?, vec![])
    };
    for i in &mut ifaces {
        i.settle();
    }
    ifaces.retain(|i| i.dhcp4 || i.auto6 || !i.addresses.is_empty());
    let mut all: Vec<String> = vec![];
    for d in ifaces.iter().flat_map(|i| i.dns.iter()).chain(dns.iter()) {
        if d.parse::<IpAddr>().is_ok() && !all.contains(d) {
            all.push(d.clone());
        }
    }
    all.truncate(3);
    Ok((ifaces, all))
}

/// The rescue's network lines for these interfaces (see the module text).
pub fn rescue_lines(ifaces: &[Iface], dns: &[String]) -> String {
    let mut s = String::new();
    for i in ifaces {
        s.push_str(&format!("if {}\n", i.mac));
        if let Some(m) = i.mtu.filter(|m| (576..=65535).contains(m)) {
            s.push_str(&format!("mtu {m}\n"));
        }
        let v4 = i.addresses.iter().any(|a| !a.contains(':'));
        if i.dhcp4 && !v4 {
            s.push_str("dhcp\n");
        }
        for a in &i.addresses {
            s.push_str(&format!("addr {a}\n"));
        }
        if let Some(g) = i.gateway4 {
            s.push_str(&format!(
                "route4 {g} {}\n",
                if i.onlink4 { "onlink" } else { "via" }
            ));
        }
        if let Some(g) = i.gateway6 {
            s.push_str(&format!("route6 {g}\n"));
        }
    }
    for d in dns {
        s.push_str(&format!("dns {d}\n"));
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    /// CubePath's disc for VPS 29887 (2026-11-27), as tests/e2e/takeover-e2e-drive.py RESTORE uses it:
    /// an unquoted MAC, a /32 and an on-link gateway.
    const CUBEPATH: &str = "network:
  version: 2
  ethernets:
    public:
      match:
        macaddress: 52:54:00:7e:00:02
      accept-ra: false
      addresses:
      - 10.0.2.16/32
      routes:
      - to: default
        via: 10.0.2.2
        on-link: true
      nameservers:
        addresses:
        - 10.0.2.3
";

    #[test]
    fn cubepath_disc() {
        let (ifs, dns) = parse(CUBEPATH).unwrap();
        assert_eq!(ifs.len(), 1);
        let i = &ifs[0];
        assert_eq!(i.mac, "52:54:00:7e:00:02");
        assert_eq!(i.addresses, vec!["10.0.2.16/32"]);
        assert_eq!(i.gateway4, Some("10.0.2.2".parse().unwrap()));
        assert!(i.onlink4 && !i.dhcp4 && !i.auto6);
        assert_eq!(dns, vec!["10.0.2.3"]);
        assert_eq!(
            rescue_lines(&ifs, &dns),
            "if 52:54:00:7e:00:02\naddr 10.0.2.16/32\nroute4 10.0.2.2 onlink\ndns 10.0.2.3\n"
        );
    }

    #[test]
    fn gateway_outside_the_subnet_is_on_link_without_saying_so() {
        let t = "version: 2\nethernets:\n  e:\n    match: {macaddress: \"AA-BB-CC-DD-EE-FF\"}\n    addresses: [203.0.113.5/32]\n    gateway4: 203.0.113.1\n";
        let (ifs, _) = parse(t).unwrap();
        assert_eq!(ifs[0].mac, "aa:bb:cc:dd:ee:ff");
        assert!(ifs[0].onlink4);
        let t = "version: 2\nethernets:\n  e:\n    match: {macaddress: aa:bb:cc:dd:ee:ff}\n    addresses: [192.168.1.5/24]\n    gateway4: 192.168.1.1\n";
        let (ifs, _) = parse(t).unwrap();
        assert!(!ifs[0].onlink4);
        assert!(rescue_lines(&ifs, &[]).contains("route4 192.168.1.1 via\n"));
    }

    #[test]
    fn version_1_with_netmask_and_dhcp() {
        let t = "version: 1
config:
  - type: physical
    name: eth0
    mac_address: '52:54:00:12:34:56'
    mtu: 1450
    subnets:
      - type: static
        address: 198.51.100.7
        netmask: 255.255.255.0
        gateway: 198.51.100.1
        dns_nameservers: [9.9.9.9]
      - type: static6
        address: 2001:db8::7/64
  - type: physical
    mac_address: '52:54:00:12:34:57'
    subnets: [{type: dhcp}]
  - type: nameserver
    address: [1.1.1.1, 9.9.9.9]
";
        let (ifs, dns) = parse(t).unwrap();
        assert_eq!(ifs.len(), 2);
        assert_eq!(ifs[0].addresses, vec!["198.51.100.7/24", "2001:db8::7/64"]);
        assert!(!ifs[0].onlink4);
        assert_eq!(dns, vec!["9.9.9.9", "1.1.1.1"]);
        let l = rescue_lines(&ifs, &dns);
        assert!(
            l.starts_with("if 52:54:00:12:34:56\nmtu 1450\naddr 198.51.100.7/24\n"),
            "{l}"
        );
        assert!(l.contains("if 52:54:00:12:34:57\ndhcp\n"), "{l}");
    }

    #[test]
    fn name_only_matches_and_garbage_are_skipped() {
        let (ifs, _) = parse("version: 2\nethernets:\n  eth0:\n    dhcp4: true\n").unwrap();
        assert!(ifs.is_empty());
        assert!(parse(": : :\n\t-").is_err());
        assert!(parse("version: 2\nethernets:\n  e:\n    match: {macaddress: 52:54:00:7e:00:02}\n    addresses: [nonsense]\n").is_err());
    }
}
