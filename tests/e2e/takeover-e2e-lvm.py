"""Build the LVM base disk for the takeover e2e (tests/e2e/takeover-e2e.sh with LVM=1).

A real Ubuntu Server 24.04 install from the live-server ISO, unattended (autoinstall), with the
installer's own guided LVM layout: /boot as a plain ext4 partition of about 2 GB and / as a logical
volume (on BIOS a bios_grub partition, on UEFI an ESP). That is how most hand-installed Ubuntu
servers look, and the layout where takeover's staging and GRUB's view of the disk differ from a
cloud image (whose / is one plain partition).

The installed system is made to behave like a cloud image for the test: cloud-init enabled again
(NoCloud from QEMU's SMBIOS serial, as takeover-e2e-drive.py passes it; the network configured by
cloud-init for whatever card boots, not the installer's MAC-bound netplan) and the kernel console on
the serial line. Output: $TE/cache/noble-lvm-<firmware>.qcow2 (and, for UEFI, its NVRAM next to it
as .vars.fd, so the installed boot entry is kept).

Env: ARCH, TE, FIRMWARE (uefi|bios), DISK_GB (16), MEM (4G), CPUS (4), INSTALL_TIMEOUT (minutes, 90).
"""
import hashlib, http.server, json, os, re, shutil, socketserver, subprocess, sys, threading, time, urllib.request

ARCH = os.environ.get("ARCH", "arm64")
TE = os.environ["TE"]
FIRMWARE = os.environ.get("FIRMWARE", "uefi")
DISK_GB = os.environ.get("DISK_GB", "16")
MEM, CPUS = os.environ.get("LVM_MEM", "4G"), os.environ.get("CPUS", "4")
TIMEOUT = int(os.environ.get("INSTALL_TIMEOUT", "90")) * 60
FW = "/opt/homebrew/share/qemu"
CACHE = f"{TE}/cache"
OUT = f"{CACHE}/noble-lvm-{FIRMWARE}.qcow2"
WORK = f"{TE}/lvm-install"
if ARCH == "arm64" and FIRMWARE != "uefi":
    sys.exit("arm64 boots only UEFI")
UARCH = {"arm64": "arm64", "x86_64": "amd64"}[ARCH]
SUMS = ("https://cdimage.ubuntu.com/releases/24.04/release" if ARCH == "arm64"
        else "https://releases.ubuntu.com/24.04")
CONSOLE = "ttyAMA0" if ARCH == "arm64" else "ttyS0,115200"
t0 = time.time()


def say(msg):
    m, s = divmod(int(time.time() - t0), 60)
    print(f"[{m:3d}:{s:02d}] lvm-base: {msg}", flush=True)


def sha256(p):
    h = hashlib.sha256()
    with open(p, "rb") as f:
        while c := f.read(16 << 20):
            h.update(c)
    return h.hexdigest()


# ---- the newest 24.04 point release of the live-server ISO, checked against SHA256SUMS ----
sums = urllib.request.urlopen(f"{SUMS}/SHA256SUMS", timeout=60).read().decode()
isos = re.findall(rf"^([0-9a-f]{{64}}) \*(ubuntu-24\.04(?:\.(\d+))?-live-server-{UARCH}\.iso)$", sums, re.M)
if not isos:
    sys.exit(f"no live-server-{UARCH} ISO in {SUMS}/SHA256SUMS")
want_sha, name, _ = max(isos, key=lambda x: int(x[2] or 0))
iso = f"{CACHE}/{name}"
if not os.path.exists(iso) or sha256(iso) != want_sha:
    say(f"downloading {name}")
    subprocess.run(["curl", "-fL", "-o", iso + ".part", f"{SUMS}/{name}"], check=True)
    if sha256(iso + ".part") != want_sha:
        sys.exit(f"{name}: SHA-256 does not match SHA256SUMS")
    os.replace(iso + ".part", iso)
say(f"installer {name}")

shutil.rmtree(WORK, ignore_errors=True)
os.makedirs(f"{WORK}/www")
subprocess.run(["bsdtar", "-xf", iso, "-C", WORK, "casper/vmlinuz", "casper/initrd"], check=True)

# ---- autoinstall: guided LVM, then make the target behave like a cloud image ----
# password "ubuntu" (SHA-512 crypt)
pw = subprocess.run(["openssl", "passwd", "-6", "-salt", "biatakeovere2e", "ubuntu"],
                    capture_output=True, text=True, check=True).stdout.strip()
open(f"{WORK}/www/meta-data", "w").write("instance-id: lvm-base-install\n")
open(f"{WORK}/www/vendor-data", "w").write("")
tty = CONSOLE.split(",")[0]
# each command quoted as a YAML (JSON) string: "lvm-base: / is …" would otherwise read as a mapping
late = "\n".join("    - " + json.dumps(c) for c in [
    "rm -f /target/etc/cloud/cloud-init.disabled /target/etc/cloud/ds-identify.cfg",
    "rm -f /target/etc/cloud/cloud.cfg.d/99-installer.cfg /target/etc/cloud/cloud.cfg.d/subiquity-disable-cloudinit-networking.cfg",
    # the installer's netplan matches the install VM's MAC: drop it and let cloud-init configure
    # whatever card boots next (as on a cloud image), or the test VM has no network
    "rm -f /target/etc/cloud/cloud.cfg.d/90-installer-network.cfg /target/etc/netplan/*.yaml",
    "curtin in-target -- cloud-init clean --logs",
    f"sed -i 's|^GRUB_CMDLINE_LINUX_DEFAULT=.*|GRUB_CMDLINE_LINUX_DEFAULT=\"console=tty0 console={CONSOLE}\"|; s|^GRUB_TIMEOUT=.*|GRUB_TIMEOUT=1|' /target/etc/default/grub",
    "curtin in-target -- update-grub",
    f"echo \"lvm-base: / is $(findmnt -no SOURCE /target), /boot is $(findmnt -no SOURCE /target/boot)\" > /dev/{tty}",
])
open(f"{WORK}/www/user-data", "w").write(f"""#cloud-config
autoinstall:
  version: 1
  refresh-installer: {{update: false}}
  locale: en_US.UTF-8
  keyboard: {{layout: us}}
  identity: {{hostname: ubuntu-lvm, username: ubuntu, password: "{pw}"}}
  ssh: {{install-server: true, allow-pw: true}}
  storage:
    layout: {{name: lvm, sizing-policy: all}}
  updates: security
  shutdown: poweroff
  late-commands:
{late}
""")


class Quiet(http.server.SimpleHTTPRequestHandler):
    def __init__(self, *a, **k):
        super().__init__(*a, directory=f"{WORK}/www", **k)

    def log_message(self, *a):
        pass


srv = socketserver.ThreadingTCPServer(("0.0.0.0", 0), Quiet)
threading.Thread(target=srv.serve_forever, daemon=True).start()
seed = f"http://10.0.2.2:{srv.server_address[1]}/"

disk = f"{WORK}/disk.qcow2"
subprocess.run(["qemu-img", "create", "-q", "-f", "qcow2", disk, f"{DISK_GB}G"], check=True)
vars_fd = f"{WORK}/vars.fd"
if ARCH == "arm64":
    shutil.copyfile(f"{FW}/edk2-arm-vars.fd", vars_fd)
    cmd = ["qemu-system-aarch64", "-M", "virt", "-accel", "hvf", "-cpu", "host",
           "-drive", f"if=pflash,format=raw,readonly=on,file={FW}/edk2-aarch64-code.fd",
           "-drive", f"if=pflash,format=raw,file={vars_fd}"]
else:
    cmd = ["qemu-system-x86_64", "-M", "q35", "-accel", "tcg,thread=multi", "-cpu", "max", "-vga", "none"]
    if FIRMWARE == "uefi":
        shutil.copyfile(f"{FW}/edk2-i386-vars.fd", vars_fd)
        cmd += ["-drive", f"if=pflash,format=raw,readonly=on,file={FW}/edk2-x86_64-code.fd",
                "-drive", f"if=pflash,format=raw,file={vars_fd}"]
log = f"{WORK}/serial.log"
cmd += ["-smp", CPUS, "-m", MEM, "-device", "virtio-rng-pci",
        "-kernel", f"{WORK}/casper/vmlinuz", "-initrd", f"{WORK}/casper/initrd",
        "-append", f"autoinstall ds=nocloud;s={seed} console={CONSOLE} ---",
        "-drive", f"if=none,id=d0,format=qcow2,file={disk}", "-device", "virtio-blk-pci,drive=d0",
        "-drive", f"if=none,id=cd,media=cdrom,readonly=on,file={iso}",
        "-device", "virtio-scsi-pci,id=scsi0", "-device", "scsi-cd,drive=cd,bus=scsi0.0",
        "-netdev", "user,id=n0", "-device", "virtio-net-pci,netdev=n0",
        "-display", "none", "-serial", f"file:{log}", "-no-reboot"]
say(f"installing Ubuntu Server with LVM ({ARCH}, {FIRMWARE}); serial log {log}")
proc = subprocess.Popen(cmd, stdout=subprocess.DEVNULL, stderr=open(f"{WORK}/qemu.err", "w"))
end = time.time() + TIMEOUT
last = 0
while proc.poll() is None:
    if time.time() > end:
        proc.kill()
        sys.exit(f"the install did not finish in {TIMEOUT // 60} min; see {log}")
    if os.path.exists(log) and re.search(r"An error occurred\. Press enter|Malformed autoinstall|finish: subiquity/Install/install: FAIL",
                                         open(log, errors="replace").read()):
        proc.kill()
        print(open(log, errors="replace").read()[-3000:])
        sys.exit(f"the installer failed; see {log}")
    if time.time() - last > 120:
        tail = open(log, errors="replace").read()[-4000:] if os.path.exists(log) else ""
        steps = [x for x in re.findall(r"(?:start|finish): subiquity/[\w/]+[^\r\n]{0,60}|curtin command [\w-]+", tail)
                 if "status_GET" not in x]
        if steps:
            say(steps[-1].strip())
        last = time.time()
    time.sleep(5)
text = open(log, errors="replace").read()
if proc.returncode != 0 or "lvm-base: / is /dev/mapper/" not in text:
    print(text[-3000:])
    sys.exit(f"the install failed or / is not on LVM (QEMU exit {proc.returncode}); see {log}")
say(re.search(r"lvm-base: / is \S+, /boot is \S+", text).group(0))
os.replace(disk, OUT)
if os.path.exists(vars_fd) and FIRMWARE == "uefi":
    shutil.copyfile(vars_fd, OUT + ".vars.fd")
shutil.rmtree(WORK, ignore_errors=True)
say(f"ready: {OUT}")
