//! Carry: fold a backup, unfold it, or fly it onto a machine that is landing.
mod archive;
mod debs;
mod docker;
mod fly;
mod migrate;
mod morph;
mod rescue;
mod update;

use bia_mcp::{arg_bool, arg_str, arg_str_opt, arg_u32_opt, Server};
use serde_json::json;
use std::io::{BufRead, BufReader, Write};
use std::time::Duration;

fn console_line(s: &str) {
    eprintln!("{s}");
    let _ = std::io::stderr().flush();
}

fn watch_code(path: &str) {
    let Ok(f) = std::fs::File::open(path) else {
        return;
    };
    let mut lines = BufReader::new(f);
    loop {
        let mut line = String::new();
        match lines.read_line(&mut line) {
            Ok(0) | Err(_) => break,
            Ok(_) => {
                let t = line.trim();
                if t.is_empty() {
                    continue;
                }
                match fly::confirm(t) {
                    Ok(s) => console_line(&s),
                    Err(e) => console_line(&e),
                }
            }
        }
    }
}

/// The first VT plus every active kernel console (ttyS0 on x86, ttyAMA0 on arm64).
fn land_terminals() -> Vec<String> {
    let mut v = vec!["/dev/tty1".to_string()];
    let active = std::fs::read_to_string("/sys/class/tty/console/active").unwrap_or_default();
    for c in active.split_whitespace() {
        let dev = format!("/dev/{c}");
        if c != "tty0" && !v.contains(&dev) && std::path::Path::new(&dev).exists() {
            v.push(dev);
        }
    }
    if v.len() == 1 {
        v.push("/dev/ttyS0".into());
    }
    v
}

fn port_arg(args: &serde_json::Value) -> u16 {
    arg_u32_opt(args, "port")
        .and_then(|n| u16::try_from(n).ok())
        .filter(|n| *n != 0)
        .unwrap_or(fly::TCP_PORT)
}

fn timeout_arg(args: &serde_json::Value, default: u64) -> Duration {
    let secs = arg_u32_opt(args, "timeout_secs")
        .map(|n| n as u64)
        .filter(|n| *n > 0)
        .unwrap_or(default);
    Duration::from_secs(secs.min(7200))
}

fn main() {
    if std::env::args().any(|a| a == "--land") {
        let ctx = bia_mcp::Ctx::console();
        for path in land_terminals() {
            std::thread::spawn(move || watch_code(&path));
        }
        match fly::land(&ctx, fly::TCP_PORT, Duration::from_secs(30 * 24 * 3600)) {
            Ok(s) => {
                console_line(&s);
            }
            Err(e) => {
                console_line(&format!("land: {e}"));
                std::process::exit(1);
            }
        }
        return;
    }
    let args: Vec<String> = std::env::args().skip(1).collect();
    // Docker on its own (crate::docker): a kept export put back by hand, or exported for a test.
    if args.first().map(String::as_str) == Some("--docker-import")
        || args.first().map(String::as_str) == Some("--docker-export")
    {
        let Some(dir) = args.get(1) else {
            console_line("--docker-import / --docker-export needs a folder");
            std::process::exit(2);
        };
        let dir = std::path::Path::new(dir);
        let ctx = bia_mcp::Ctx::console();
        if args[0] == "--docker-export" {
            match docker::export(&ctx, dir) {
                Ok(Some(e)) => console_line(&format!(
                    "docker: exported {} containers, {} images, {} volumes ({} bytes) into {}",
                    e.containers,
                    e.images,
                    e.volumes,
                    e.bytes,
                    dir.display()
                )),
                Ok(None) => console_line("docker: nothing to export"),
                Err(e) => {
                    console_line(&format!("docker: {e}"));
                    std::process::exit(1);
                }
            }
        } else {
            let keep = dir.with_extension("failed");
            match docker::import(&ctx, dir, &keep) {
                Some(l) if l.contains("did not come back") => {
                    console_line(l.trim());
                    std::process::exit(1);
                }
                Some(l) => console_line(l.trim()),
                None => {
                    console_line("docker: no docker.json there");
                    std::process::exit(1);
                }
            }
        }
        std::process::exit(0);
    }
    if args.first().map(String::as_str) == Some("--fold-to") {
        let ctx = bia_mcp::Ctx::console();
        let dest = args.get(1).map(String::as_str).unwrap_or("");
        if dest.is_empty() {
            console_line("fold-to needs a path");
            std::process::exit(1);
        }
        match archive::fold_into(&ctx, std::path::Path::new(dest)) {
            Ok(n) => console_line(&format!("{dest}\n{n} bytes")),
            Err(e) => {
                console_line(&format!("fold: {e}"));
                std::process::exit(1);
            }
        }
        return;
    }
    // bia-update start: earlier backups in /home/bia/files would ride along in the update's
    // fold; it refuses with this list unless asked to include them. $2: who starts it again.
    if args.first().map(String::as_str) == Some("--check-backups") {
        let (again, include) = match args.get(1).map(String::as_str) {
            Some("console") => (
                "type /update again".to_string(),
                "type /update backups".to_string(),
            ),
            _ => (
                "call carry_update again".to_string(),
                "call carry_update with include_backups=true".to_string(),
            ),
        };
        if let Err(e) =
            archive::refuse_old_backups_as(std::path::Path::new("/"), None, &again, &include)
        {
            println!("{e}");
            std::process::exit(1);
        }
        return;
    }
    if args.first().map(String::as_str) == Some("--finish-update") {
        let ctx = bia_mcp::Ctx::console();
        let tar = args.get(1).map(String::as_str).unwrap_or("");
        let stash = args.get(2).map(String::as_str).unwrap_or("");
        if tar.is_empty() || stash.is_empty() {
            console_line("finish-update needs the archive path and the local MCP directory");
            std::process::exit(1);
        }
        match archive::finish_update(&ctx, std::path::Path::new(tar), std::path::Path::new(stash)) {
            Ok(s) => console_line(&s),
            Err(e) => {
                console_line(&format!("update: {e}"));
                std::process::exit(1);
            }
        }
        return;
    }
    if args.first().map(String::as_str) == Some("--fold-from") {
        let ctx = bia_mcp::Ctx::console();
        let root = args.get(1).map(String::as_str).unwrap_or("");
        let dest = args.get(2).map(String::as_str).unwrap_or("");
        if root.is_empty() || dest.is_empty() {
            console_line("fold-from needs the root mount and the archive path");
            std::process::exit(1);
        }
        match archive::fold_root(&ctx, std::path::Path::new(root), std::path::Path::new(dest)) {
            Ok(n) => console_line(&format!("{dest}\n{n} bytes")),
            Err(e) => {
                console_line(&format!("fold: {e}"));
                std::process::exit(1);
            }
        }
        return;
    }
    Server::new("carry", env!("CARGO_PKG_VERSION"))
        .tool(
            "fold",
            "Save a gzip backup of /home/bia under /home/bia/files. It includes settings, chats, passwords, Chrome, Telegram, the model, MCP binaries for aarch64 and x86_64, and Docker (containers, their images and volume data; running containers pause for a moment while volumes are read). It also lists each manually installed package with its version, architecture, and apt origin. The file is named name.unfold-<bytes>.tar.gz, where <bytes> is the unpacked size. Refuses while earlier backups lie in /home/bia/files (they would be packed again): ask the owner whether to delete them, or pass include_backups=true. Refuses when the disk has less free space than /home/bia. If it refuses for space, ask the user and call again with force=true only after they confirm. Returns the file path. The file contains passwords.",
            json!({"type": "object", "properties": {
                "path": {"type": "string", "description": "where to write the backup, under /home/bia/files. Omit for carry/fold-<time>.unfold-<bytes>.tar.gz"},
                "force": {"type": "boolean", "description": "true folds even when free space is below the folder size. Ask the user first. Default false."},
                "include_backups": {"type": "boolean", "description": "true packs earlier backups in /home/bia/files too (carry/*.tar.gz, *.unfold-*.tar.gz). Without it the fold refuses while any are there and lists them. Default false."},
                "daily": {"type": "boolean", "description": "true makes the nightly archive instead: /bia-archive/daily.unfold-<bytes>.tar.gz, outside /home/bia, one file that replaces yesterday's; without local models, caches, earlier backups and Docker. When parts of /home/bia have disappeared since the last one, it stops and lists them: you decide whether to keep that archive or replace it. path, force and include_backups do not apply. Default false."},
                "replace": {"type": "boolean", "description": "with daily=true: replace the last archive although parts of /home/bia are gone: you looked, and they are fine to lose. Default false."}
            }}),
            |ctx, a| if arg_bool(&a, "daily", false) {
                archive::fold_daily(ctx, arg_bool(&a, "replace", false))
            } else {
                archive::fold(ctx, arg_str_opt(&a, "path"), arg_bool(&a, "force", false), arg_bool(&a, "include_backups", false))
            },
        )
        .tool(
            "unfold",
            "Read a gzip backup and put it on this computer, then reboot. path is the backup file under /home/bia/files. A name like name.unfold-<bytes>.tar.gz carries the unpacked size. An older backup without that size still unfolds: ask the user to confirm, then call again with force=true. Also ask and pass force=true when free space is below <bytes>. Do not pass force before they confirm. MCP binaries already on this machine are kept; the archive only fills missing ones. After reboot, say that this boot restored from a carry archive. If packages did not install or MCP binaries were not copied, repair them yourself after reboot; ask the user first only before a destructive step.",
            json!({"type": "object", "required": ["path"], "properties": {
                "path": {"type": "string", "description": "backup file under /home/bia/files, or daily for the nightly archive in /bia-archive. Older names without .unfold-<bytes> need force after the user confirms."},
                "force": {"type": "boolean", "description": "true unfolds an older backup that has no unpacked size in the name, or unfolds when free space is below that size. Ask the user first. Default false."}
            }}),
            |ctx, a| archive::unfold(ctx, arg_str(&a, "path")?, archive::Mode::Restore, arg_bool(&a, "force", false)),
        )
        .tool(
            "discover",
            "List computers on this local network that wait for a backup (UDP broadcast; never finds a server on the internet: use carry_fly with host). Returns ip and name, one per line.",
            json!({"type": "object", "properties": {
                "timeout_secs": {"type": "integer", "description": "seconds to listen. Default 3."}
            }}),
            |ctx, a| {
                let hosts = fly::discover(ctx, timeout_arg(&a, 3));
                if hosts.is_empty() {
                    Ok("no machine is landing on this network. A server on the internet is not found by discover: call carry_fly with host (its address) and secret (its land secret; saved ones are used by themselves).".into())
                } else {
                    Ok(hosts.iter().map(|h| h.label()).collect::<Vec<_>>().join("\n"))
                }
            },
        )
        .tool(
            "land",
            "Wait here for another computer to send its backup. Both screens show the same 6-digit code. Call carry_confirm with that code only after the user says the two screens match. Then this computer reboots with the other computer's settings. Network address and hostname stay.",
            json!({"type": "object", "properties": {
                "port": {"type": "integer", "description": "optional. Default 4791."},
                "timeout_secs": {"type": "integer", "description": "give up after this many seconds if nobody connects. Default 600."}
            }}),
            |ctx, a| fly::land(ctx, port_arg(&a), timeout_arg(&a, 600)),
        )
        .tool(
            "fly",
            "Send this computer's backup to a waiting computer: host=its ip or name (a server on the internet in land mode also needs secret). host is an ip from carry_discover or any address you know. If you omit host and exactly one computer is waiting, send to that one. If several are waiting, do not send. Both screens show a 6-digit code. Call carry_confirm only after the user says they match. A server taken over in land mode (by root, or by you: carry_new_land_secret) waits somewhere on the internet with a land secret instead: pass its address as host and the land secret as secret, with timeout_secs up to 1800 while it is still installing; then no code is shown, both sides prove the secret and the backup travels encrypted. Refuses before folding while earlier backups lie in /home/bia/files (they would travel too): ask the owner whether to delete them, or pass include_backups=true. A computer this one cannot reach (at home, behind a router): use carry_fly_wait instead. This computer keeps running. The other one reboots.",
            json!({"type": "object", "properties": {
                "host": {"type": "string", "description": "ip or name of the waiting computer. Omit to look for one on this network."},
                "port": {"type": "integer", "description": "optional. Default 4791."},
                "secret": {"type": "string", "description": "the land secret root got when taking over that server (only for such servers)"},
                "timeout_secs": {"type": "integer", "description": "seconds to wait for the connection. Default 30."},
                "include_backups": {"type": "boolean", "description": "true also sends earlier backups in /home/bia/files (carry/*.tar.gz, *.unfold-*.tar.gz). Without it the flight refuses before folding while any are there and lists them. Default false."}
            }}),
            |ctx, a| fly::fly_with(ctx, arg_str_opt(&a, "host"), arg_u32_opt(&a, "port").and_then(|n| u16::try_from(n).ok()), timeout_arg(&a, 30), arg_str_opt(&a, "secret"), arg_bool(&a, "include_backups", false)),
        )
        .tool(
            "new_land_secret",
            "Start making a server you reach over ssh (Ubuntu, Debian; not a bia) a land for this agent: makes a land secret (140 bits), saves it for host, and returns the exact steps (check over ssh, takeover.sh --land, carry_fly). Ask root first: the takeover erases that server. The secret is deleted (here too) once an agent has landed.",
            json!({"type": "object", "properties": {
                "host": {"type": "string", "description": "the server's address or name: save the secret for it"}
            }}),
            |_, a| fly::new_secret_for(arg_str_opt(&a, "host")),
        )
        .tool(
            "fly_wait",
            "Fly this agent to a computer that cannot be reached from here (home, behind a router): it calls in with a land line. Makes a land secret, waits on TCP 4791 (for 72 h, also across reboots and updates) and returns the land line and the steps for root: boot the bia land ISO from a USB stick there and type the land line, or run takeover.sh --land --land-from on an Ubuntu/Debian computer. That computer then calls in; this one folds and sends itself and keeps running; a system notice on channel carry says how it went. Ask root first: that computer's disk is erased. Called again it returns the same line; cancel=true stops and deletes the secret.",
            json!({"type": "object", "properties": {
                "address": {"type": "string", "description": "the public address or name of THIS machine that the other computer dials (host or host:port). Omit to use this machine's public IPv4; pass it when this machine is behind NAT."},
                "port": {"type": "integer", "description": "TCP port to wait on. Default 4791."},
                "hours": {"type": "integer", "description": "how long to wait. Default 72, at most 720."},
                "include_backups": {"type": "boolean", "description": "true also sends earlier backups in /home/bia/files. Default false (refuses while any are there)."},
                "renew": {"type": "boolean", "description": "true makes a new land secret even while a wait runs (the old one stops working)."},
                "cancel": {"type": "boolean", "description": "true stops waiting and deletes the land secret."}
            }}),
            |_, a| fly::back::fly_wait(arg_str_opt(&a, "address"), arg_u32_opt(&a, "port").and_then(|n| u16::try_from(n).ok()).filter(|n| *n != 0), arg_u32_opt(&a, "hours"), arg_bool(&a, "include_backups", false), arg_bool(&a, "cancel", false), arg_bool(&a, "renew", false)),
        )
        .tool(
            "confirm",
            "Send the 6-digit code shown on this screen. Call this only after the user says it matches the other screen. A wrong code cancels the transfer.",
            json!({"type": "object", "required": ["code"], "properties": {
                "code": {"type": "string", "description": "the 6 digits on this screen"}
            }}),
            |_, a| fly::confirm(arg_str(&a, "code")?),
        )
        .tool(
            "morph",
            "Fold an agent from another disk onto this boot, then reboot. Required: disk=/dev/... for the partition that holds that agent (use bash lsblk -f). Refuses if disk is on the same physical disk as /.",
            json!({"type": "object", "required": ["disk"], "properties": {
                "disk": {"type": "string", "description": "block device with the agent to fold, e.g. /dev/sda2"}
            }}),
            |ctx, a| morph::morph(ctx, Some(arg_str(&a, "disk")?)),
        )
        .tool(
            "update",
            "Update this computer's OS. Source: the other bia system attached to it (the flash stick when running from the internal disk, or the internal disk when running from the flash) — preferred; when none is attached, the newest bia release from GitHub over the internet (downloaded, checked and unpacked first; needs about twice the image size free). Folds this agent into /bia-update, reboots into the rescue image, which copies the new system onto this one while it does not run, then this computer boots and unfolds the agent (settings, chats, files, packages). The source must have a higher version unless force=true. Refuses before anything starts while earlier backups lie in /home/bia/files (the update would fold and copy them too): ask the owner whether to delete them, or pass include_backups=true. Not automatic; call only when the user asks to update. The computer reboots several times; tell the user before calling. Progress (download, fold, rescue copy, unfold) is appended to /bia-update/update.log: read it with tail -n 20 /bia-update/update.log instead of probing processes or mounts; it is kept after the update finishes.",
            json!({"type": "object", "properties": {
                "from": {"type": "string", "description": "optional: a partition to update from, e.g. /dev/sdb3 (lsblk -f), or internet for the newest GitHub release even when a flash stick is attached. Omit to use the attached bia system, else the internet."},
                "force": {"type": "boolean", "description": "true installs the source even when its release is not newer. Ask the user first. Default false."},
                "include_backups": {"type": "boolean", "description": "true carries earlier backups in /home/bia/files through the update too (carry/*.tar.gz, *.unfold-*.tar.gz). Without it the update refuses before anything starts while any are there and lists them. Default false."}
            }}),
            |ctx, a| update::update(ctx, arg_str_opt(&a, "from"), arg_bool(&a, "force", false), arg_bool(&a, "include_backups", false)),
        )
        .tool(
            "rescue",
            "From a flash boot: repair or overwrite the internal disk (BIADISK) with this flash system. Folds the disk's agent into the disk's /bia-update, reboots into the rescue image, which copies this flash onto the disk offline and refreshes its bootloader, then the disk boots and unfolds its agent. Use when the disk will not boot. For a normal version bump prefer carry_update on the system being updated. Optional disk=/dev/... for the BIADISK partition or whole disk; omit to find LABEL=BIADISK. Progress is in /bia-update/update.log (this flash's until it reboots, then the disk's).",
            json!({"type": "object", "properties": {
                "disk": {"type": "string", "description": "BIADISK partition or whole disk, e.g. /dev/sda2 or /dev/sda. Omit to find LABEL=BIADISK."}
            }}),
            |ctx, a| rescue::rescue(ctx, arg_str_opt(&a, "disk")),
        )
        .tool(
            "fsck",
            "Check and repair this computer's root filesystem (BIAROOT/BIADISK) offline: reboots into the rescue image, which runs e2fsck -f -y while the disk is not mounted, then boots this system again. The result (repaired, clean, or errors left) arrives as a notice at that boot. Use when the system reports filesystem errors (\"Bad message\", EXT4 checksum errors in dmesg, tune2fs state \"with errors\"). Every boot already checks the disk automatically; this forces a full check. Tell the user first: the computer is offline for a few minutes. Back up with carry_fold first when files matter.",
            json!({"type": "object", "properties": {}}),
            |ctx, _| rescue::fsck(ctx),
        )
        .tool(
            "to_disk",
            "Copy this whole computer onto a disk so that disk can boot. Required: disk=/dev/sda (whole disk), or partition=/dev/... (disk is inferred). Does not change the disk you are using now. Then reboots into that disk (BootNext 'bia disk'). On a legacy BIOS boot it powers off instead: tell the user to remove the flash stick and turn the computer on. Empty disk: full EFI+root wipe install. Windows already there: also pass partition=/dev/... , or shrink_from+size_mib, or size_mib alone; disk alone on Windows lists volumes. wipe=true erases the whole disk including Windows. Choose devices with bash lsblk.",
            json!({"type": "object", "properties": {
                "disk": {"type": "string", "description": "whole-disk device, e.g. /dev/sda or /dev/nvme0n1"},
                "partition": {"type": "string", "description": "existing block device to format as BIADISK (Windows-coexist). Not the Windows system volume."},
                "shrink_from": {"type": "string", "description": "partition to shrink; creates a new BIADISK of size_mib after it"},
                "size_mib": {"type": "integer", "description": "MiB for the new BIADISK (with shrink_from, or alone from free space)"},
                "wipe": {"type": "boolean", "description": "if true, erase the whole disk even when Windows is present"}
            }}),
            |ctx, a| {
                migrate::to_disk(
                    ctx,
                    migrate::ToDiskArgs {
                        disk: arg_str_opt(&a, "disk").map(|s| s.to_string()),
                        partition: arg_str_opt(&a, "partition").map(|s| s.to_string()),
                        shrink_from: arg_str_opt(&a, "shrink_from").map(|s| s.to_string()),
                        size_mib: arg_u32_opt(&a, "size_mib"),
                        wipe: arg_bool(&a, "wipe", false),
                    },
                )
            },
        )
        .tool(
            "to_flash",
            "Copy this whole computer onto a flash/USB drive so that drive can boot. Required: disk=/dev/... for the stick (lsblk). Does not change the disk you are using now. Then shut down.",
            json!({"type": "object", "required": ["disk"], "properties": {
                "disk": {"type": "string", "description": "whole-disk device for the flash stick, e.g. /dev/sdb"}
            }}),
            |ctx, a| migrate::to_flash(ctx, Some(arg_str(&a, "disk")?)),
        )
        .run_with(fly::back::resume);
}
