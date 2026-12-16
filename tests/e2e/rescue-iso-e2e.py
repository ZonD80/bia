#!/usr/bin/env python3
"""End-to-end QEMU test of the bia installer ISO (the rescue ISO, tools/mkiso.sh).

  ARCH=arm64 CASE=<case> python3 tests/e2e/rescue-iso-e2e.py

A VM with a blank 16 GB disk boots the ISO on its serial console, answers the installer, and
the rescue downloads bia from the test release ($TE/www, tests/e2e/takeover-e2e.sh images)
straight onto the disk, seeds it and boots it. Cases:

  new     DHCP (QEMU user net); choice 3, a new bia with ./models.json's key (checked with the
          provider), named Nova; root's certificate is fetched from the gate; the installed
          bia's agent answers with its name.
  cidata  a CubePath-style NoCloud disc (static 10.0.2.16/32, on-link gateway, MAC match) is
          attached; the installer must take its network, not DHCP; choice 1 (land, direct):
          the installed disk waits in land on 10.0.2.16.
  back    DHCP found but declined; the address is typed (10.0.2.17/24); choice 2 (land,
          backconnect) with a land line: the installed disk calls that bia.
  wifi    no wired way out: a test hook (rescue-iso-wifi-hook.sh) makes a simulated WPA2 access
          point bridged to the wired card; the installer scans, joins "bia-test" with its
          password, gets DHCP over the air and downloads bia through it; choice 1. The installed
          disk (no Wi-Fi card at its next start) must hold the Wi-Fi seed: <mac>.wpa with the
          hashed key and a stanza pointing at it.

Env: ARCH (arm64), CASE, FIRMWARE (uefi; bios: SeaBIOS, x86_64 only), TE (dist/te-$ARCH), MEM (4G), CPUS (4), REBUILD=0 to reuse the test ISO.
Logs: $TE/riso/<case>-<firmware>.log (serial), the ISO in $TE/riso/bia-installer-test.iso.
"""
import http.server, json, os, re, socketserver, ssl, subprocess, sys, threading, time, urllib.request

ROOT = os.path.dirname(os.path.dirname(os.path.dirname(os.path.abspath(__file__))))
ARCH = os.environ.get("ARCH", "arm64")
CASE = os.environ.get("CASE", "new")
FIRMWARE = os.environ.get("FIRMWARE", "uefi")
TE = os.environ.get("TE", f"{ROOT}/dist/te-{ARCH}")
WORK = f"{TE}/riso"
os.makedirs(WORK, exist_ok=True)
os.environ["LE"] = WORK
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import e2e_vm
from e2e_vm import VM, die, stamp

PORT, GATE = 18089, 18443
MAC = "52:54:00:7e:00:02"
ISO = f"{WORK}/bia-installer-test{'-wifi' if CASE == 'wifi' else ''}.iso"
PLATFORM = {"arm64": "linux/arm64", "x86_64": "linux/amd64"}[ARCH]
FAIL = r"bia-rescue: .*\[ FAIL \]|Kernel panic|the installer stopped|^error: "
e2e_vm.SHOW = re.compile(r"bia-rescue:|network|== |What should|Choice|Land line|Disk|Type /dev|Kernel panic|"
                         r"bia-seed|bia land|land:|Calling the bia|error")
if CASE not in ("new", "cidata", "back", "wifi"):
    sys.exit(f"CASE must be new, cidata, back or wifi, not {CASE}")
bundle = f"{TE}/www/rel/bia-{ARCH}-boot.cpio"
for f in (bundle, f"{TE}/www/rel/bia-os.json"):
    if not os.path.exists(f):
        sys.exit(f"missing {f}; run ARCH={ARCH} tests/e2e/takeover-e2e.sh images")


# ---- the test release over HTTP (the guest reaches the host as 10.0.2.2) ----
class Quiet(http.server.SimpleHTTPRequestHandler):
    def __init__(self, *a, **k):
        super().__init__(*a, directory=f"{TE}/www", **k)

    def log_message(self, *a):
        pass


socketserver.ThreadingTCPServer.allow_reuse_address = True
srv = socketserver.ThreadingTCPServer(("0.0.0.0", PORT), Quiet)
threading.Thread(target=srv.serve_forever, daemon=True).start()

# ---- the ISO, with the test release and the serial console as default ----
if os.environ.get("REBUILD", "1") != "0" or not os.path.exists(ISO):
    print(f"{stamp()} building the test ISO", flush=True)
    env = dict(os.environ, ARCH=ARCH, BUNDLE=bundle, OUT=ISO, ISO_DEFAULT="1", ROOTIMG=f"{TE}/root.img",
               EXTRA_CMDLINE=f"bia.release=http://10.0.2.2:{PORT}/rel")
    if CASE == "wifi":
        r = subprocess.run(["docker", "run", "--rm", "--privileged", "--platform", PLATFORM, "-v", f"{TE}:/ie",
                            "-v", f"{ROOT}:/work:ro", f"bia-build:{ARCH}", "bash", "/work/tests/e2e/rescue-iso-wifi-hook.sh",
                            "/ie/root.img", "/ie/riso/wifi-hook.cpio.gz"])
        if r.returncode != 0:
            sys.exit("the Wi-Fi test hook did not build")
        env["TEST_HOOK"] = f"{WORK}/wifi-hook.cpio.gz"
    r = subprocess.run([f"{ROOT}/tools/mkiso.sh"], env=env)
    if r.returncode != 0:
        sys.exit("tools/mkiso.sh failed")
print(f"{stamp()} ISO {os.path.getsize(ISO) >> 20} MiB", flush=True)

disk = f"{WORK}/{CASE}-{FIRMWARE}.img"
if os.path.exists(disk):
    os.remove(disk)
subprocess.run(["qemu-img", "create", "-q", "-f", "raw", disk, "16G"], check=True)
extra = ["-netdev", f"user,id=n0,hostfwd=tcp:127.0.0.1:{GATE}-:8443",
         "-device", f"virtio-net-pci,netdev=n0,mac={MAC}",
         "-drive", f"if=none,id=d0,format=raw,file={disk}", "-device", "virtio-blk-pci,drive=d0,serial=biadisk",
         "-device", "virtio-scsi-pci,id=scsi0",
         "-drive", f"if=none,id=cd0,media=cdrom,readonly=on,format=raw,file={ISO}",
         "-device", "scsi-cd,drive=cd0,bus=scsi0.0,bootindex=0"]
if CASE == "cidata":
    # CubePath's disc (tests/e2e/takeover-e2e-drive.py RESTORE): no DHCP there, a /32 and an on-link gateway
    disc = f"{WORK}/cidata"
    os.makedirs(disc, exist_ok=True)
    open(f"{disc}/meta-data", "w").write("instance-id: riso-cidata\n")
    open(f"{disc}/user-data", "w").write("#cloud-config\n")
    open(f"{disc}/network-config", "w").write(f"""network:
  version: 2
  ethernets:
    public:
      match:
        macaddress: {MAC}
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
""")
    subprocess.run(["mkisofs", "-quiet", "-V", "cidata", "-J", "-r", "-o", f"{WORK}/cidata.iso", disc], check=True)
    extra += ["-drive", f"if=none,id=cd1,media=cdrom,readonly=on,format=raw,file={WORK}/cidata.iso",
              "-device", "scsi-cd,drive=cd1,bus=scsi0.0"]

if FIRMWARE == "bios" and ARCH != "x86_64":
    sys.exit("legacy BIOS is x86_64 only")
vm = VM(f"{CASE}-{FIRMWARE}", extra, FIRMWARE)
vm.expect("ISO boots into the rescue", r"bia-rescue: bia installer", 600, fail=FAIL)
if CASE == "wifi":  # printed before bia-deploy starts
    vm.expect("Wi-Fi drivers from the ISO", r"bia-rescue: Wi-Fi drivers ready", 120, fail=FAIL)
    vm.expect("access point up", r"test-hook: access point bia-test", 60, fail=FAIL + r"|test-hook: (no|mac80211|hostapd)")
vm.expect("mode question", r"Choice \[1\]", 180, fail=FAIL)
time.sleep(1)
vm.send({"new": "3", "cidata": "1", "back": "2", "wifi": "1"}[CASE])
LINE = "10.0.2.2:4791 ABCD-EFGH-JKLM-NPQR-STUV-WXYZ-2345"
if CASE == "back":
    vm.expect("land line question", r"Land line \(the bia", 30, fail=FAIL)
    vm.send(LINE)
    vm.expect("land line taken", r"will call the bia at 10\.0\.2\.2:4791", 30, fail=FAIL)

# ---- network ----
if CASE == "cidata":
    m = vm.expect("network from the cloud's disc", r"network \(([^)]*)\): (\S+ \S+)", 180, fail=FAIL)
    if m.group(1) != "the cloud's cidata disc" or "10.0.2.16/32" not in m.group(2):
        die(f"expected the cidata network 10.0.2.16/32, got {m.group(0)!r}", vm)
    if re.search(r"DHCP on eth", vm.text()):
        die("the installer asked DHCP although the cloud's disc gave the network", vm)
elif CASE == "wifi":
    vm.expect("no wired way out", r"network: no wired network answered", 180, fail=FAIL)
    m = vm.expect("networks in range", r"Looking for networks\.\r?\n((?:[ \t]+\d+[ \t]+\S[^\n]*\n)+)", 120, fail=FAIL)
    nets = dict((name.strip(), num) for num, name in re.findall(r"^\s+(\d+)\s+(\S[^\r\n]*)", m.group(1), re.M))
    print(f"{stamp()} networks offered: {list(nets)}", flush=True)
    if "bia-test" not in nets:
        die(f"the scan did not find bia-test: {nets}", vm)
    vm.expect("network question", r"Wi-Fi network \(number or name\)", 30, fail=FAIL)
    vm.send(nets["bia-test"])
    vm.expect("password question", r"Password for bia-test", 30, fail=FAIL)
    vm.send("bia-test-123", secret=True)
    m = vm.expect("joined", r"Wi-Fi bia-test joined on (\S+)\.", 90, fail=FAIL + r"|could not join")
    wlan = m.group(1)
    m = vm.expect("DHCP over Wi-Fi", r"network \(Wi-Fi bia-test, DHCP\): (\S+) (\S+)", 120, fail=FAIL)
    if m.group(1) != wlan:
        die(f"the address is on {m.group(1)}, not the Wi-Fi card {wlan}", vm)
    if "bia-test-123" in vm.text():
        die("the Wi-Fi password was echoed on the console", vm)
else:
    m = vm.expect("network by DHCP", r"network \(DHCP\): (\S+ \S+)", 180, fail=FAIL)
vm.expect("network confirmation", r"Use this network\? \(yes/no\) \[yes\]", 30, fail=FAIL)
if CASE == "back":
    vm.send("no")
    vm.expect("card question", r"Network card \[\w+\]", 30, fail=FAIL)
    vm.send("")
    vm.expect("DHCP question", r"Use DHCP\? \(yes/no\) \[no\]", 30, fail=FAIL)
    vm.send("")
    vm.expect("address question", r"Address with prefix", 30, fail=FAIL)
    vm.send("10.0.2.17/24")
    vm.expect("gateway question", r"Default gateway", 30, fail=FAIL)
    vm.send("10.0.2.2")
    vm.expect("DNS question", r"DNS servers", 30, fail=FAIL)
    vm.send("10.0.2.3")
    vm.expect("static network up", r"Static 10\.0\.2\.17/24 via 10\.0\.2\.2", 30, fail=FAIL)
else:
    vm.send("")

# ---- a new bia: key, model, language, name ----
fmm = None
if CASE == "new":
    fmm = json.load(open(f"{ROOT}/models.json"))
    fmm = fmm["models"][0] if "models" in fmm else fmm  # a models.json list: its first brain
    vm.expect("key question", r"API key for bia's model", 60, fail=FAIL)
    vm.send(fmm["api_key"], secret=True)
    vm.expect("model question", r"Model \(", 60, fail=FAIL)
    vm.send(fmm.get("model", ""))
    vm.expect("language question", r"Owner's language", 30, fail=FAIL)
    vm.send("en")
    vm.expect("name question", r"bia's name", 30, fail=FAIL)
    vm.send("Nova")
    vm.expect("gender question", r"bia's gender", 30, fail=FAIL)
    vm.send("")
    vm.expect("setup question", r"Setup instructions", 30, fail=FAIL)
    vm.send("")
    vm.expect("public address question", r"Public address or DNS name", 30, fail=FAIL)
    vm.send("")

# ---- disk ----
m = vm.expect("disk list", r"Disks that can be installed on:\r?\n((?:[ \t]+\S+[^\n]*\n)+)", 120, fail=FAIL)
disks = re.findall(r"^\s+(\S+)", m.group(1), re.M)
print(f"{stamp()} disks offered: {disks}", flush=True)
if disks != ["vda"]:
    die(f"expected only vda (not the ISO or the cloud's disc), got {disks}", vm)
vm.expect("disk question", r"Disk \[vda\]", 30, fail=FAIL)
vm.send("")
vm.expect("plan", r"== bia takeover plan", 120, fail=FAIL)
vm.expect("wipe confirmation", r"Type /dev/vda to continue", 60, fail=FAIL)
vm.send("/dev/vda")

if CASE == "new":
    vm.expect("model answers", r"\n  bia: \S", 300, fail=FAIL + r"|did not answer")
    m = vm.expect("gate URL", r"https://\S+?:8443/([0-9a-f]{32})/", 300, fail=FAIL)
    token = m.group(1)
    ctx = ssl.create_default_context()
    ctx.check_hostname, ctx.verify_mode = False, ssl.CERT_NONE
    p12 = urllib.request.urlopen(f"https://127.0.0.1:{GATE}/{token}/root.p12", context=ctx, timeout=60).read()
    open(f"{WORK}/root.p12", "wb").write(p12)
    print(f"{stamp()} root.p12 from the gate ({len(p12)} bytes)", flush=True)
    if fmm["api_key"] in vm.text():
        die("the API key was echoed on the console", vm)

# ---- the rescue writes bia ----
vm.expect("ready", r"== ready: bia's rescue now downloads bia", 300, fail=FAIL)
vm.expect("network check", r"bia-rescue: network \.+ \[ OK \]", 300, fail=FAIL)
vm.expect("written", r"bia-rescue: writing \.+ \[ OK \]", 1800, fail=FAIL)
vm.expect("verified", r"bia-rescue: verifying \.+ \[ OK \]", 900, fail=FAIL)
vm.expect("seeds", r"bia-rescue: keys, certificates and network settings \.+ \[ OK \]", 120, fail=FAIL)
vm.expect("boots bia", r"takeover done: booting bia", 120, fail=FAIL)

# ---- the installed disk (the ISO stays in: UEFI boots bia's entry first) ----
BOOT_FAIL = r"Kernel panic|bia-rescue: bia installer"
# (bia-seed writes to the journal; the console shows what came of the seeds)
if CASE == "new":
    vm.expect("agent boots", r"bia-update: (idle|boot)", 900, fail=BOOT_FAIL + r"|bia land \(wait\)")
    vm.expect("agent console", r"->|Ready for commands|ready|FMM", 300)
    time.sleep(20)
    vm.send("What is your name? Answer with the name only.")
    vm.expect("the model answers with the name from the installer", r"Nova", 300)
elif CASE == "wifi":
    vm.expect("waits in land", r"bia land \(wait\)", 900, fail=BOOT_FAIL)
    vm.expect("internet (wired DHCP: no Wi-Fi card at this start)", r"Internet reachable", 600, fail=BOOT_FAIL)
elif CASE == "cidata":
    vm.expect("waits in land", r"bia land \(wait\)", 900, fail=BOOT_FAIL)
    vm.expect("cidata address on the installed bia", r"eth0\s+UP\s+10\.0\.2\.16/32", 300, fail=BOOT_FAIL)
    vm.expect("internet", r"Internet reachable", 300, fail=BOOT_FAIL)
    vm.expect("land listening (direct: no land secret)", r"land: listening on 0\.0\.0\.0:4791", 600,
              fail=BOOT_FAIL + r"|with this machine's land secret|Calling the bia")
else:
    vm.expect("waits in land", r"bia land \(wait\)", 900, fail=BOOT_FAIL)
    vm.expect("seeded network", r"bia land: network from the takeover", 120, fail=BOOT_FAIL)
    vm.expect("typed address on the installed bia", r"eth0\s+UP\s+10\.0\.2\.17/24", 120, fail=BOOT_FAIL)
    vm.expect("internet", r"Internet reachable", 300, fail=BOOT_FAIL)
    vm.expect("calls the bia", r"Calling the bia at 10\.0\.2\.2:4791", 300, fail=BOOT_FAIL)
if re.search(r"bia-rescue: bia installer", vm.text()[vm.cursor:]):
    die("the installer ran again after the install", vm)
vm.mon("quit")
if "can't find command" in vm.text():  # the ISO's GRUB lacks a module the installed menu uses
    die("GRUB: " + re.search(r"can't find command[^\r\n]*", vm.text()).group(0))
if CASE == "wifi":
    # the seed on the installed disk: BIAROOT (partition 3), read with an offset loop mount
    time.sleep(3)
    disk = f"{WORK}/wifi-{FIRMWARE}.img"
    with open(disk, "rb") as f:  # GPT: entries from LBA 2, 128 bytes each; partition 3 = BIAROOT
        f.seek(1024 + 2 * 128 + 32)
        start = int.from_bytes(f.read(8), "little")
    out = subprocess.run(["docker", "run", "--rm", "--privileged", "--platform", PLATFORM, "-v", f"{WORK}:/w", f"bia-build:{ARCH}",
                          "bash", "-c", f"""set -e
mkdir -p /m; mount -o ro,noload,loop,offset={start * 512} /w/wifi-{FIRMWARE}.img /m
cd /m/etc/bia/net; for f in *; do echo "== $f $(stat -c %a "$f")"; sed 's/psk=[0-9a-f]*/psk=<hashed>/' "$f"; done"""],
                         capture_output=True, text=True)
    print(out.stdout + out.stderr, flush=True)
    t = out.stdout
    if not re.search(r"== \w{12}\.wpa 600\n(?s:.*?)ssid=6269612d74657374\n(?s:.*?)psk=<hashed>", t):
        die("no Wi-Fi seed (<mac>.wpa with bia-test and a hashed key, mode 600) on the installed disk")
    if not re.search(r"iface @IF@ inet dhcp\n    wpa-conf /etc/bia/net/\w{12}\.wpa", t):
        die("the Wi-Fi card's stanza does not point at its .wpa file")
    if "bia-test-123" in t:
        die("the Wi-Fi password itself is on the disk")
print(f"{stamp()} rescue ISO e2e ({ARCH} {FIRMWARE} {CASE}): passed", flush=True)
