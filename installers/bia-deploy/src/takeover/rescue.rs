//! `bia-deploy takeover --rescue`: the same plan, run inside bia's rescue system booted from
//! the rescue ISO on a computer with no system to take over (bare metal, a fresh VM).
//!
//! Here, unlike on an old system, the network has to be brought up first and the disk has
//! to be chosen. The network comes, in this order, from a NoCloud disc (volume `cidata`, as
//! Proxmox-based hosts such as CubePath give their VMs instead of DHCP), from DHCP (klibc's
//! `ipconfig` in the initramfs), or from the person at the console. What it found is what
//! the installed bia gets too (seeded by MAC, as a takeover carries the old system's).
use super::{net, run_cmd, Ask};
use anyhow::{bail, Context, Result};
use std::fs;
use std::path::Path;
use std::process::Command;
use std::time::{Duration, Instant};

/// Where the plan goes for the rescue's takeover script (info, esp/).
pub const TK: &str = "/bia-takeover";

macro_rules! say {
    ($($t:tt)*) => { eprintln!($($t)*) };
}

/// What the person wants this computer to become (the land ISO's first question).
pub enum Mode {
    /// Waits in land mode on this network; a bia flies here after both screens show a code.
    Direct,
    /// Calls the bia at `from` (it waits with carry_fly_wait) with its land secret.
    Back { from: String, secret: String },
    /// A bia of its own.
    New,
}

pub fn pick_mode(ask: &mut Ask) -> Result<Mode> {
    say!("What should this computer become?");
    say!(
        "  1  land, direct: a bia on this network flies its agent here (both screens show a code)"
    );
    say!("  2  land, backconnect: a bia elsewhere (a server) gave you a land line; this computer calls it");
    say!("  3  a new bia with its own agent (asks for the cloud model key, language and name)");
    loop {
        match ask.line("Choice", "1")?.as_str() {
            "1" => {
                say!("Direct landing.");
                return Ok(Mode::Direct);
            }
            "2" => {
                say!("Backconnect landing.");
                break;
            }
            "3" => {
                say!("A new bia.");
                return Ok(Mode::New);
            }
            _ => say!("Type 1, 2 or 3."),
        }
    }
    loop {
        let l = ask.line(
            "Land line (the bia's address, a space, then its land secret)",
            "",
        )?;
        let (from, rest) = l
            .trim()
            .split_once(char::is_whitespace)
            .unwrap_or((l.trim(), ""));
        let secret: String = rest
            .chars()
            .filter(char::is_ascii_alphanumeric)
            .collect::<String>()
            .to_ascii_uppercase();
        if !from.is_empty() && secret.len() >= super::MIN_LAND_SECRET {
            say!("This computer will call the bia at {from} once it is installed.");
            return Ok(Mode::Back {
                from: from.to_string(),
                secret,
            });
        }
        say!("Type the address, a space, then the land secret (28 letters and digits), as that bia gave them.");
    }
}

fn sh(cmd: &str, args: &[&str]) -> bool {
    Command::new(cmd)
        .args(args)
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status()
        .is_ok_and(|s| s.success())
}

fn read(p: impl AsRef<Path>) -> String {
    fs::read_to_string(p).unwrap_or_default().trim().to_string()
}

/// Ethernet interfaces of real devices: (name, mac).
fn ethers() -> Vec<(String, String)> {
    let mut out = vec![];
    for e in fs::read_dir("/sys/class/net")
        .into_iter()
        .flatten()
        .flatten()
    {
        let n = e.file_name().to_string_lossy().to_string();
        let p = e.path();
        if read(p.join("type")) != "1" || !p.join("device").exists() {
            continue;
        }
        let mac = read(p.join("address")).to_ascii_lowercase();
        if mac.len() == 17 && mac != "00:00:00:00:00:00" {
            out.push((n, mac));
        }
    }
    out.sort();
    out
}

fn wireless(name: &str) -> bool {
    Path::new(&format!("/sys/class/net/{name}/wireless")).exists()
}

fn default_route() -> Option<String> {
    let r = run_cmd("ip", &["-4", "route", "show", "default"]).ok()?;
    let l = r.lines().next()?.to_string();
    (!l.trim().is_empty()).then_some(l)
}

fn global_v4() -> Vec<String> {
    run_cmd("ip", &["-4", "-o", "addr", "show", "scope", "global"])
        .unwrap_or_default()
        .lines()
        .filter_map(|l| {
            let w: Vec<&str> = l.split_whitespace().collect();
            let i = w.iter().position(|x| *x == "inet")?;
            Some(format!("{} {}", w[1], w.get(i + 1)?))
        })
        .collect()
}

fn write_resolv(dns: &[String]) -> Result<()> {
    let dns: Vec<&String> = dns
        .iter()
        .filter(|d| d.parse::<std::net::IpAddr>().is_ok())
        .take(3)
        .collect();
    let text: String = if dns.is_empty() {
        "nameserver 1.1.1.1\nnameserver 8.8.8.8\n".into()
    } else {
        dns.iter().map(|d| format!("nameserver {d}\n")).collect()
    };
    fs::create_dir_all("/etc")?;
    let _ = fs::remove_file("/etc/resolv.conf");
    fs::write("/etc/resolv.conf", text)?;
    Ok(())
}

/// DHCP on one interface with klibc's ipconfig; its name servers.
fn dhcp(name: &str, secs: u32) -> Option<Vec<String>> {
    let _ = fs::remove_file(format!("/run/net-{name}.conf"));
    if !sh(
        "ipconfig",
        &["-t", &secs.to_string(), "-c", "dhcp", "-d", name],
    ) {
        return None;
    }
    let conf = read(format!("/run/net-{name}.conf"));
    if conf.is_empty()
        && global_v4()
            .iter()
            .all(|a| !a.starts_with(&format!("{name} ")))
    {
        return None;
    }
    Some(
        conf.lines()
            .filter_map(|l| {
                let (k, v) = l.split_once('=')?;
                (k.starts_with("IPV4DNS") && v.trim_matches('\'') != "0.0.0.0")
                    .then(|| v.trim_matches('\'').to_string())
            })
            .filter(|v| !v.is_empty())
            .collect(),
    )
}

fn flush(name: &str) {
    sh("ip", &["addr", "flush", "dev", name]);
    sh("ip", &["route", "flush", "dev", name]);
}

/// Static addresses and routes on the interface with this MAC (cidata or typed).
fn apply_static(name: &str, i: &net::Iface) -> Result<()> {
    flush(name);
    sh("ip", &["link", "set", name, "up"]);
    if let Some(m) = i.mtu {
        sh("ip", &["link", "set", name, "mtu", &m.to_string()]);
    }
    for a in &i.addresses {
        let v6 = a.contains(':');
        let mut args = vec![];
        if v6 {
            args.push("-6");
        }
        args.extend(["addr", "add", a.as_str(), "dev", name]);
        if !sh("ip", &args) && !v6 {
            bail!("ip addr add {a} dev {name} failed");
        }
    }
    if let Some(g) = &i.gateway4 {
        let ok = if i.onlink4 {
            sh("ip", &["route", "replace", g, "dev", name])
                && sh(
                    "ip",
                    &[
                        "route", "replace", "default", "via", g, "dev", name, "onlink",
                    ],
                )
        } else {
            sh(
                "ip",
                &["route", "replace", "default", "via", g, "dev", name],
            )
        };
        if !ok {
            bail!("no default route via {g} on {name}");
        }
    }
    if let Some(g) = &i.gateway6 {
        sh(
            "ip",
            &["-6", "route", "replace", "default", "via", g, "dev", name],
        );
    }
    Ok(())
}

/// The cloud's NoCloud disc, if there is one: its network-config.
fn cidata_disc() -> Option<String> {
    for m in [
        "isofs",
        "cdrom",
        "sr_mod",
        "virtio_scsi",
        "ata_piix",
        "ahci",
        "usb_storage",
    ] {
        sh("modprobe", &["-q", m]);
    }
    sh("udevadm", &["settle", "--timeout=10"]);
    for label in ["cidata", "CIDATA"] {
        let dev = run_cmd(
            "blkid",
            &[
                "-c",
                "/dev/null",
                "-l",
                "-o",
                "device",
                "-t",
                &format!("LABEL={label}"),
            ],
        )
        .unwrap_or_default();
        if dev.trim().is_empty() {
            continue;
        }
        let mnt = "/run/bia-cidata";
        let _ = fs::create_dir_all(mnt);
        if !sh("mount", &["-o", "ro", dev.trim(), mnt]) {
            say!("network: cannot mount the cloud's disc {}", dev.trim());
            continue;
        }
        let t = fs::read_to_string(format!("{mnt}/network-config")).ok();
        sh("umount", &[mnt]);
        if t.is_some() {
            say!("network: found the cloud's disc {} (cidata)", dev.trim());
        }
        return t;
    }
    None
}

/// A Wi-Fi tool from the ISO's /wifi (BIA_WIFI_DIR: bin/, lib/), or from PATH.
fn wifi_cmd(bin: &str) -> Command {
    match std::env::var("BIA_WIFI_DIR").ok().filter(|d| !d.is_empty()) {
        Some(d) => {
            let mut c = Command::new(format!("{d}/bin/{bin}"));
            c.env("LD_LIBRARY_PATH", format!("{d}/lib:/bia-rescue/lib"));
            c
        }
        None => Command::new(bin),
    }
}

fn wifi_out(bin: &str, args: &[&str]) -> Option<String> {
    let o = wifi_cmd(bin)
        .args(args)
        .stderr(std::process::Stdio::null())
        .output()
        .ok()?;
    o.status
        .success()
        .then(|| String::from_utf8_lossy(&o.stdout).to_string())
}

/// Network names in range (strongest first, as iw lists them), a few tries.
fn wifi_scan(name: &str) -> Vec<String> {
    sh("ip", &["link", "set", name, "up"]);
    for _ in 0..4 {
        let mut out: Vec<String> = vec![];
        for l in wifi_out("iw", &["dev", name, "scan"])
            .unwrap_or_default()
            .lines()
        {
            if let Some(ssid) = l.trim().strip_prefix("SSID: ") {
                let ssid = ssid.trim().to_string();
                if !ssid.is_empty() && !out.contains(&ssid) {
                    out.push(ssid);
                }
            }
        }
        if !out.is_empty() {
            return out;
        }
        std::thread::sleep(Duration::from_secs(2));
    }
    vec![]
}

/// wpa_supplicant's configuration: the name in hex and the key hashed (as bia-land writes it),
/// so no quoting can break it and the password itself is kept nowhere.
fn wpa_conf(ssid: &str, psk: Option<&str>) -> String {
    let hex: String = ssid.bytes().map(|b| format!("{b:02x}")).collect();
    format!(
        "ctrl_interface=/run/wpa_supplicant\nupdate_config=1\nnetwork={{\n    ssid={hex}\n    scan_ssid=1\n{}}}\n",
        match psk {
            Some(p) => format!("    psk={p}\n"),
            None => "    key_mgmt=NONE\n".into(),
        }
    )
}

/// Join a Wi-Fi network on `name`, asked at the console: (wpa_supplicant configuration, name).
fn join_wifi(ask: &mut Ask, name: &str) -> Result<(String, String)> {
    say!("{name} is Wi-Fi. Looking for networks.");
    let list = wifi_scan(name);
    if list.is_empty() {
        say!("No networks found (no firmware for this Wi-Fi chip, or nothing in range). A hidden network can still be typed.");
    }
    for (i, n) in list.iter().enumerate() {
        say!("  {}  {n}", i + 1);
    }
    let ssid = loop {
        let a = ask.line(
            "Wi-Fi network (number or name)",
            if list.is_empty() { "" } else { "1" },
        )?;
        match a.parse::<usize>() {
            Ok(k) if (1..=list.len()).contains(&k) => break list[k - 1].clone(),
            _ if !a.is_empty() => break a,
            _ => {}
        }
    };
    let psk = loop {
        let p = ask.secret(&format!(
            "Password for {ssid} (Enter: open network; not shown as you type)"
        ))?;
        if p.is_empty() {
            break None;
        }
        if (8..=63).contains(&p.chars().count()) {
            let out = wifi_out("wpa_passphrase", &[&ssid, &p]).unwrap_or_default();
            if let Some(h) = out.lines().find_map(|l| {
                l.trim()
                    .strip_prefix("psk=")
                    .filter(|h| h.len() == 64 && h.chars().all(|c| c.is_ascii_hexdigit()))
            }) {
                break Some(h.to_string());
            }
        }
        say!("A Wi-Fi password has 8 to 63 characters.");
    };
    let conf = wpa_conf(&ssid, psk.as_deref());
    let path = format!("/run/bia-wpa-{name}.conf");
    fs::write(&path, &conf)?;
    // one wpa_supplicant per card: a second try replaces the first. Its state comes from
    // `iw … link` (wpa_cli would need a writable /tmp for its own socket).
    let pid = format!("/run/bia-wpa-{name}.pid");
    let log = format!("/run/bia-wpa-{name}.log");
    let stop = || {
        if let Ok(p) = read(&pid).parse::<i32>() {
            #[cfg(unix)]
            unsafe {
                libc::kill(p, libc::SIGTERM)
            };
            #[cfg(not(unix))]
            let _ = p;
            std::thread::sleep(Duration::from_millis(500));
        }
        let _ = fs::remove_file(&pid);
    };
    stop();
    fs::create_dir_all("/run/wpa_supplicant")?;
    if !wifi_cmd("wpa_supplicant")
        .args(["-B", "-i", name, "-c", &path, "-P", &pid, "-f", &log])
        .stdout(std::process::Stdio::null())
        .status()
        .is_ok_and(|s| s.success())
    {
        bail!("wpa_supplicant did not start on {name}: {}", wpa_tail(&log));
    }
    let end = Instant::now() + Duration::from_secs(40);
    while Instant::now() < end {
        if wifi_out("iw", &["dev", name, "link"]).is_some_and(|s| s.starts_with("Connected to")) {
            say!("Wi-Fi {ssid} joined on {name}.");
            return Ok((conf, ssid));
        }
        std::thread::sleep(Duration::from_millis(500));
    }
    let why = wpa_tail(&log);
    stop();
    bail!("could not join {ssid} on {name} (wrong password, or out of range){why}")
}

/// The reason wpa_supplicant gives, from its log (its last events).
fn wpa_tail(log: &str) -> String {
    let t = fs::read_to_string(log).unwrap_or_default();
    let ev: Vec<&str> = t
        .lines()
        .filter(|l| {
            l.contains("CTRL-EVENT")
                || l.contains("WRONG_KEY")
                || l.contains("rror")
                || l.contains("ailed")
        })
        .collect();
    if ev.is_empty() {
        String::new()
    } else {
        format!("\n  {}", ev[ev.len().saturating_sub(4)..].join("\n  "))
    }
}

pub struct Network {
    /// For the installed bia (seeded by MAC).
    pub ifaces: Vec<net::Iface>,
    /// Where it came from, for the plan.
    pub how: String,
}

fn wait_for_ethers() -> Vec<(String, String)> {
    let end = Instant::now() + Duration::from_secs(20);
    loop {
        let e = ethers();
        if !e.is_empty() || Instant::now() > end {
            return e;
        }
        std::thread::sleep(Duration::from_millis(500));
    }
}

/// Bring up the network as described in the module text. `asked`: what the plan's config gave
/// (network.interfaces), applied as typed.
pub fn bring_up(ask: &mut Ask, asked: Option<&[net::Iface]>) -> Result<Network> {
    sh("ip", &["link", "set", "lo", "up"]);
    let eths = wait_for_ethers();
    if eths.is_empty() {
        bail!("no network card found; bia needs the internet to install");
    }
    for (n, _) in &eths {
        sh("ip", &["link", "set", n, "up"]);
    }
    let name_of = |mac: &str| eths.iter().find(|(_, m)| m == mac).map(|(n, _)| n.clone());

    if let Some(list) = asked {
        let mut dns = vec![];
        for i in list {
            let n = name_of(&i.mac.to_ascii_lowercase())
                .with_context(|| format!("no network card with MAC {}", i.mac))?;
            if i.dhcp4 && i.addresses.iter().all(|a| a.contains(':')) {
                dns.extend(dhcp(&n, 30).with_context(|| format!("no DHCP answer on {n}"))?);
            }
            apply_static(&n, i).or_else(|e| {
                if i.addresses.is_empty() {
                    Ok(())
                } else {
                    Err(e)
                }
            })?;
            dns.extend(i.dns.iter().cloned());
        }
        write_resolv(&dns)?;
        return Ok(Network {
            ifaces: list.to_vec(),
            how: "config".into(),
        });
    }

    let mut found: Option<Network> = None;
    // Wi-Fi cards joined here: name → (wpa_supplicant configuration, network name)
    let mut joined: std::collections::HashMap<String, (String, String)> = Default::default();
    // 1. the cloud's disc
    if let Some(text) = cidata_disc() {
        match crate::cidata::parse(&text) {
            Ok((ifs, dns)) if !ifs.is_empty() => {
                let mut out = vec![];
                let mut all_dns = dns.clone();
                for c in &ifs {
                    let Some(n) = name_of(&c.mac) else {
                        say!(
                            "network: the cloud's disc names {}, which is not here",
                            c.mac
                        );
                        continue;
                    };
                    let i = net::Iface {
                        mac: c.mac.clone(),
                        name: n.clone(),
                        dhcp4: c.dhcp4 && c.addresses.iter().all(|a| a.contains(':')),
                        addresses: c.addresses.clone(),
                        gateway4: c.gateway4.map(|g| g.to_string()),
                        onlink4: c.onlink4,
                        gateway6: c.gateway6.map(|g| g.to_string()),
                        auto6: c.auto6,
                        dns: c.dns.clone(),
                        mtu: c.mtu.map(|m| m as u32),
                        wpa: None,
                    };
                    if i.dhcp4 {
                        if let Some(d) = dhcp(&n, 30) {
                            all_dns.extend(d);
                        }
                    }
                    if let Err(e) = apply_static(&n, &i) {
                        say!("network: {e:#}");
                    }
                    out.push(i);
                }
                write_resolv(&all_dns)?;
                if default_route().is_some() {
                    found = Some(Network {
                        ifaces: out,
                        how: "the cloud's cidata disc".into(),
                    });
                } else {
                    say!("network: the cloud's disc gave no working default route");
                }
            }
            Ok(_) => say!("network: the cloud's disc configures no interface here"),
            Err(e) => say!("network: the cloud's disc is unreadable: {e:#}"),
        }
    }
    // 2. DHCP on each card with a cable
    if found.is_none() {
        let end = Instant::now() + Duration::from_secs(8);
        let mut wired: Vec<(String, String)>;
        loop {
            wired = eths
                .iter()
                .filter(|(n, _)| !wireless(n) && read(format!("/sys/class/net/{n}/carrier")) == "1")
                .cloned()
                .collect();
            if !wired.is_empty() || Instant::now() > end {
                break;
            }
            std::thread::sleep(Duration::from_millis(500));
        }
        for (n, mac) in &wired {
            say!("network: asking for an address by DHCP on {n}");
            if let Some(dns) = dhcp(n, 20) {
                if default_route().is_some() {
                    write_resolv(&dns)?;
                    found = Some(Network {
                        ifaces: vec![net::Iface {
                            mac: mac.clone(),
                            name: n.clone(),
                            dhcp4: true,
                            ..Default::default()
                        }],
                        how: "DHCP".into(),
                    });
                    break;
                }
            }
            flush(n);
        }
    }
    // 3. Wi-Fi, when no cable answered
    if found.is_none() && ask.interactive() {
        if let Some((n, mac)) = eths.iter().find(|(n, _)| wireless(n)).cloned() {
            say!("network: no wired network answered");
            match join_wifi(ask, &n) {
                Ok((conf, ssid)) => {
                    joined.insert(n.clone(), (conf.clone(), ssid.clone()));
                    say!("network: asking for an address by DHCP on {n}");
                    match dhcp(&n, 30) {
                        Some(dns) if default_route().is_some() => {
                            write_resolv(&dns)?;
                            found = Some(Network {
                                ifaces: vec![net::Iface {
                                    mac,
                                    name: n.clone(),
                                    dhcp4: true,
                                    wpa: Some(conf),
                                    ..Default::default()
                                }],
                                how: format!("Wi-Fi {ssid}, DHCP"),
                            });
                        }
                        _ => say!("No DHCP answer on Wi-Fi {ssid}."),
                    }
                }
                Err(e) => say!("{e:#}"),
            }
        }
    }
    if let Some(f) = &found {
        say!(
            "network ({}): {} via {}",
            f.how,
            global_v4().join(", "),
            default_route()
                .and_then(|r| r.split_whitespace().nth(2).map(str::to_string))
                .unwrap_or_default()
        );
        if !ask.interactive()
            || ask
                .line("Use this network? (yes/no)", "yes")?
                .starts_with('y')
        {
            return Ok(found.unwrap());
        }
        for i in &f.ifaces {
            flush(&i.name);
        }
    } else if !ask.interactive() {
        bail!("no network: no cloud disc and no DHCP answer; give network.interfaces in a config");
    } else {
        say!("network: no cloud disc and no DHCP answer; type the address");
    }
    // 3. typed at the console
    loop {
        say!("Network cards:");
        for (n, m) in &eths {
            let carrier = read(format!("/sys/class/net/{n}/carrier")) == "1";
            say!(
                "  {n}  {m}{}{}",
                if wireless(n) { "  (Wi-Fi)" } else { "" },
                if carrier { "  (cable in)" } else { "" }
            );
        }
        let first = eths
            .iter()
            .find(|(n, _)| read(format!("/sys/class/net/{n}/carrier")) == "1")
            .unwrap_or(&eths[0])
            .0
            .clone();
        let n = ask.line("Network card", &first)?;
        let Some((n, mac)) = eths.iter().find(|(x, _)| *x == n).cloned() else {
            say!("No card {n}.");
            continue;
        };
        if wireless(&n) && !joined.contains_key(&n) {
            match join_wifi(ask, &n) {
                Ok(j) => {
                    joined.insert(n.clone(), j);
                }
                Err(e) => {
                    say!("{e:#}");
                    continue;
                }
            }
        }
        let wpa = joined.get(&n).map(|(c, _)| c.clone());
        if ask.line("Use DHCP? (yes/no)", "no")?.starts_with('y') {
            match dhcp(&n, 30) {
                Some(dns) if default_route().is_some() => {
                    write_resolv(&dns)?;
                    say!("network (DHCP): {}", global_v4().join(", "));
                    return Ok(Network {
                        ifaces: vec![net::Iface {
                            mac,
                            name: n,
                            dhcp4: true,
                            wpa,
                            ..Default::default()
                        }],
                        how: "DHCP".into(),
                    });
                }
                _ => {
                    say!("No DHCP answer on {n}.");
                    flush(&n);
                    continue;
                }
            }
        }
        let a = ask.line(
            "Address with prefix (e.g. 192.168.1.20/24; a single address is /32)",
            "",
        )?;
        let g = ask.line("Default gateway", "")?;
        let d = ask.line("DNS servers (space-separated)", "1.1.1.1 8.8.8.8")?;
        let mut i = net::Iface {
            mac,
            name: n.clone(),
            addresses: vec![a.trim().to_string()],
            gateway4: Some(g.trim().to_string()).filter(|g| !g.is_empty()),
            dns: d.split_whitespace().map(str::to_string).collect(),
            wpa,
            ..Default::default()
        };
        if let Err(e) = i.validate() {
            say!("{e:#}");
            continue;
        }
        if let Some(g) = &i.gateway4 {
            i.onlink4 = !net::in_subnet(&i.addresses[0], g);
        }
        if let Err(e) = apply_static(&n, &i) {
            say!("{e:#}");
            flush(&n);
            continue;
        }
        write_resolv(&i.dns)?;
        say!(
            "Static {} via {}",
            i.addresses[0],
            i.gateway4.as_deref().unwrap_or("(none)")
        );
        return Ok(Network {
            ifaces: vec![i],
            how: "typed".into(),
        });
    }
}

/// Disks bia can go onto: not the medium this rescue booted from (an ISO 9660 filesystem
/// or a cidata disc), not RAM or loop devices.
fn disks() -> Vec<(String, u64, String)> {
    let mut out = vec![];
    for e in fs::read_dir("/sys/block").into_iter().flatten().flatten() {
        let n = e.file_name().to_string_lossy().to_string();
        if ["loop", "ram", "sr", "zram", "fd", "dm-", "md", "nbd"]
            .iter()
            .any(|p| n.starts_with(p))
        {
            continue;
        }
        let size = read(e.path().join("size")).parse::<u64>().unwrap_or(0) * 512;
        if size < (4 << 30) {
            continue;
        }
        let dev = format!("/dev/{n}");
        let probe = run_cmd("blkid", &["-p", "-o", "export", &dev]).unwrap_or_default();
        let boot_medium = |t: &str| {
            t.contains("TYPE=iso9660")
                || t.lines()
                    .any(|l| matches!(l, "LABEL=cidata" | "LABEL=CIDATA" | "LABEL=BIARESCUE"))
        };
        if boot_medium(&probe) {
            continue;
        }
        let parts = run_cmd("lsblk", &["-nro", "LABEL,FSTYPE", &dev]).unwrap_or_default();
        if parts.lines().any(|l| {
            l.starts_with("BIARESCUE") || l.ends_with(" iso9660") || l.starts_with("cidata")
        }) {
            continue;
        }
        let model = read(e.path().join("device/model"));
        out.push((dev, size, model));
    }
    out.sort();
    out
}

pub fn pick_disk(ask: &mut Ask, given: Option<&str>) -> Result<String> {
    if let Some(d) = given {
        return Ok(d.to_string());
    }
    let list = disks();
    if list.is_empty() {
        bail!("no disk of 4 GiB or more to install bia on");
    }
    if !ask.interactive() {
        if list.len() == 1 {
            return Ok(list[0].0.clone());
        }
        bail!("several disks; name one with --disk");
    }
    say!("Disks that can be installed on:");
    for (d, s, m) in &list {
        say!(
            "  {}  {}  {m}",
            d.trim_start_matches("/dev/"),
            super::mib(*s)
        );
    }
    loop {
        let a = ask.line("Disk", list[0].0.trim_start_matches("/dev/"))?;
        let a = format!("/dev/{}", a.trim().trim_start_matches("/dev/"));
        if list.iter().any(|(d, _, _)| *d == a) {
            return Ok(a);
        }
        say!("Type one of the disk names above.");
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn wpa_conf_hides_the_name_and_password() {
        let psk = "ab".repeat(32);
        let c = super::wpa_conf("Home \"5G\"", Some(&psk));
        assert!(
            c.contains("    ssid=486f6d6520223547220a".trim_end_matches("0a")),
            "{c}"
        );
        assert!(c.contains(&format!("    psk={psk}\n")));
        assert!(!c.contains("Home"));
        assert!(super::wpa_conf("x", None).contains("    key_mgmt=NONE\n"));
    }
}
