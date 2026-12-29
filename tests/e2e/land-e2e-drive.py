#!/usr/bin/env python3
"""Drive the land ISO install and a fly/land between two QEMU VMs (tests/e2e/land-e2e.sh run).

Env: ARCH, LE (work dir with land.iso, land.img, fly.img), MEM, CPUS.
Serial output of each VM goes to $LE/<vm>.log. Phases:
  fly VM:  agent up; from here on it routes the land VM to the internet and to the test release
  land VM: ISO boots -> installer asks what to become, network (typed) and disk -> downloads bia
           from the test release -> the disk boots and waits in land
  flight:  fly's agent asked to fly -> CODE on both -> typed on land, confirmed on fly
  land VM: receives, unfolds, reboots -> flyer's agent starts on the land disk
BACK=1 (backconnect): fly's agent is asked to carry_fly_wait(address=10.77.0.3) first; the land line
  it gives is typed at the installer; the installed disk calls the flyer, which folds and sends
  itself (no code).
"""
import http.server, os, re, socketserver, sys, threading, time

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import e2e_vm
from e2e_vm import ARCH, LE, ROOT, VM, die, link, stamp

ISO = f"{LE}/land.iso"
TE, PORT = f"{ROOT}/dist/te-{ARCH}", 18089
e2e_vm.SHOW = re.compile(r"bia land|bia-land|land:|fly:|CODE|Installed on|Erasing|copying\.\.\.|unfold:|both sides|"
                         r"code matches|code does not|landed|Kernel panic|archive|carry_|Waiting for another|Land line|Calling the bia|fly-wait")
BACK = os.environ.get("BACK") == "1"


for f in (ISO, f"{LE}/land.img", f"{LE}/fly.img"):
    if not os.path.exists(f):
        sys.exit(f"missing {f}; run tests/e2e/land-e2e.sh images")

LAND_FAIL = r"bia-rescue: .*\[ FAIL \]|the installer stopped|bia-land: .*failed|Copy onto the disk failed|Partitions did not appear|is too small|No disk|Kernel panic|land: [a-z].*(timed out|failed|refused|mismatch|did not)"

# ---- the test release over HTTP: the land VM reaches this host as 10.0.2.2 through the fly VM ----
class Quiet(http.server.SimpleHTTPRequestHandler):
    def __init__(self, *a, **k):
        super().__init__(*a, directory=f"{TE}/www", **k)

    def log_message(self, *a):
        pass


socketserver.ThreadingTCPServer.allow_reuse_address = True
srv = socketserver.ThreadingTCPServer(("0.0.0.0", PORT), Quiet)
threading.Thread(target=srv.serve_forever, daemon=True).start()


def start_fly():
    return VM("fly", ["-netdev", "user,id=n0", "-device", "virtio-net-pci,netdev=n0"]
              + link(True, "52:54:00:77:00:03")
              + ["-drive", f"if=none,id=d0,format=raw,file={LE}/fly.img", "-device", "virtio-blk-pci,drive=d0,serial=flash"])


def fly_ready(v):
    v.expect("agent boots", r"bia-update: (idle|boot)", 900, fail=r"Kernel panic")
    v.expect("agent console", r"->|Ready for commands|ready|FMM", 300)
    time.sleep(15)


# ---- 1. the fly VM first: it is the land VM's way to the internet, also for the installer ----
fly = start_fly()
fly_ready(fly)
line = None
if BACK:
    fly.send("Move yourself to my computer at home: it cannot be reached from here, so it will call you. "
             "Call carry_fly_wait with address '10.77.0.3' now (do not ask me first) and tell me the land line it gives, exactly.")
    m = fly.expect("land line from the flyer", r"10\.77\.0\.3 ([A-Z2-9]{4}(?:-[A-Z2-9]{4}){6})", 600)
    line = f"10.77.0.3 {m.group(1)}"
    print(f"{stamp()} [fly] land line {line}", flush=True)

# ---- 1b. land VM: ISO install (the installer's other ways: tests/e2e/rescue-iso-e2e.py) ----
land = VM("land", link(False, "52:54:00:77:00:02") + [
    "-drive", f"if=none,id=d0,format=raw,file={LE}/land.img", "-device", "virtio-blk-pci,drive=d0,serial=landdisk",
    "-device", "virtio-scsi-pci,id=scsi0",
    "-drive", f"if=none,id=cd0,media=cdrom,readonly=on,format=raw,file={ISO}",
    "-device", "scsi-cd,drive=cd0,bus=scsi0.0"])
land.expect("ISO boots into the installer", r"bia-rescue: bia installer", 600, fail=LAND_FAIL)
land.expect("mode question", r"Choice \[1\]", 120, fail=LAND_FAIL)
time.sleep(1)
land.send("2" if BACK else "")
if BACK:
    land.expect("land line question", r"Land line \(the bia", 30, fail=LAND_FAIL)
    land.send(line)
    land.expect("installer takes the land line", r"will call the bia at 10\.77\.0\.3", 30, fail=LAND_FAIL)
else:
    land.expect("mode taken", r"Direct landing\.", 30, fail=LAND_FAIL)
land.expect("no DHCP on this link", r"no DHCP answer; type the address", 180, fail=LAND_FAIL)
for what, pat, answer in (("card question", r"Network card \[\w+\]", ""),
                          ("address question", r"Address with prefix", "10.77.0.2/24"),
                          ("gateway question", r"Default gateway", "10.77.0.3"),
                          ("DNS question", r"DNS servers", "")):
    m = land.expect(what, pat + r"|Use DHCP\? \(yes/no\)", 60, fail=LAND_FAIL)
    if "Use DHCP" in m.group(0):
        land.send("no")
        land.expect(what, pat, 60, fail=LAND_FAIL)
    land.send(answer)
land.expect("static network up", r"Static 10\.77\.0\.2/24 via 10\.77\.0\.3", 60, fail=LAND_FAIL)

m = land.expect("disk list", r"Disks that can be installed on:\r?\n((?:[ \t]+\S+[^\n]*\n)+)", 120, fail=LAND_FAIL)
disks = re.findall(r"^\s+(\S+)", m.group(1), re.M)
print(f"{stamp()} [land] disks offered: {disks}", flush=True)
if disks != ["vda"]:
    die(f"expected only vda (not the ISO), got {disks}", land)
land.expect("disk question", r"Disk \[vda\]", 30, fail=LAND_FAIL)
land.send("")
land.expect("plan", r"== bia takeover plan", 120, fail=LAND_FAIL)
land.expect("wipe confirmation", r"Type /dev/vda to continue", 60, fail=LAND_FAIL)
land.send("/dev/vda")
land.expect("written", r"bia-rescue: writing \.+ \[ OK \]", 1800, fail=LAND_FAIL)
land.expect("verified", r"bia-rescue: verifying \.+ \[ OK \]", 900, fail=LAND_FAIL)
land.expect("boots bia", r"takeover done: booting bia", 300, fail=LAND_FAIL)

# ---- 2. land VM: installed disk waits ----
land.expect("disk boots in land (wait)", r"bia land \(wait\)", 900, fail=LAND_FAIL)
if re.search(r"bia-rescue: bia installer", land.text()[land.cursor:]):
    die("the ISO installer ran again", land)
land.expect("static address up", r"10\.77\.0\.2/24", 180, fail=LAND_FAIL)

# ---- 3. the flight ----
land.expect("internet via the fly VM", r"Internet reachable", 900, fail=LAND_FAIL)
if BACK:
    land.expect("land calls the flyer", r"Calling the bia at 10\.77\.0\.3", 120, fail=LAND_FAIL)
    land.expect("connected to the flyer", r"land: connected to 10\.77\.0\.3:4791", 300, fail=LAND_FAIL)
    land.expect("archive received", r"land: archive accepted, unfolding", 1800, fail=LAND_FAIL + r"|checksum did not match")
else:
    land.expect("land listening", r"land: listening on 0\.0\.0\.0:4791", 120, fail=LAND_FAIL)
    ASK = ("There is another bia computer on the local network waiting in land mode. "
           "Fly this computer to it now: call carry_fly without a host. Do not ask me first.")
    code = None
    for attempt in range(4):
        fly.send(ASK)
        end = time.time() + 300
        while time.time() < end:
            m = re.search(r"CODE (\d{6})", land.text()[land.cursor:])
            if m:
                code = m.group(1)
                break
            if re.search(r"several machines are landing|no machine is landing", fly.text()[fly.cursor:]):
                break
            if land.proc.poll() is not None or fly.proc.poll() is not None:
                die("a VM exited while waiting for the code")
            time.sleep(1)
        if code:
            break
        print(f"{stamp()} [fly] no code yet (attempt {attempt + 1}); asking again", flush=True)
    if not code:
        die("no CODE on the land console after asking the flyer")
    print(f"{stamp()} [land] code {code}", flush=True)
    land.expect("code shown on land", rf"CODE {code}", 5)
    fly_code = re.search(r"CODE (\d{6})", fly.text())
    if fly_code and fly_code.group(1) != code:
        die(f"codes differ: land {code}, fly {fly_code.group(1)}")
    print(f"{stamp()} [fly] code on the fly console: {fly_code.group(1) if fly_code else '(not printed)'}", flush=True)
    time.sleep(2)
    land.send(code)
    land.expect("land accepts the code", r"code matches", 30, fail=r"code does not match")
    fly.send(f"The landing computer shows code {code} and I typed it there. The two screens match. "
             f"Call carry_confirm with code {code} now.")
    # ---- 4. transfer + unfold on land ----
    land.expect("both sides confirmed", r"both sides confirmed", 300, fail=r"did not confirm|code does not match")
    land.expect("archive received", r"land: archive accepted, unfolding", 1800, fail=LAND_FAIL + r"|checksum did not match")
# "replace busy ... (os error 26)" is normal: the running carry binary is unlinked and replaced
land.expect("unfold reboots", r"unfold: rebooting", 1800, fail=r"unfold: (?!replace busy|replaced|skip busy).*(failed|error)")
# the flyer's ack (carry_fly's job result) is checked in fly.img's session log afterwards: the
# console shows it only when it lands outside a model reply

# ---- 5. land VM boots the flyer's agent ----
land.expect("land disk reboots into the agent", r"bia-update: (idle|boot)", 900, fail=r"Kernel panic")
if re.search(r"bia land \(wait\)", land.text()[land.cursor:]):
    die("land mode ran again after the flight", land)
land.expect("agent console on the land machine", r"->|Ready for commands|ready|FMM", 300)
time.sleep(20)
notice = re.search(r"landed from another machine", land.text())
print(f"{stamp()} [land] boot notice on console: {'yes' if notice else 'not seen'}", flush=True)

for v in (land, fly):
    v.send("/poweroff")
for v in (land, fly):
    v.stop()
print(f"{stamp()} land e2e: run finished", flush=True)
