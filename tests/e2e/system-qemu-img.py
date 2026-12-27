#!/usr/bin/env python3
"""Image side of tests/e2e/system-qemu.sh, in the bia-build container (privileged).

  keys    the test's model onto the ESP of /se/stick.img (EFI/bia/models.json)
  check   after the run: the nightly archive on the disk
"""
import json, os, shutil, subprocess, sys, time

src = open("/work/tests/e2e/status-qemu-img.py").read().rsplit("\n{", 1)[0]  # its helpers
exec(src)
REAL = os.environ.get("MODEL") == "real"

if sys.argv[1] == "keys":
    esp = parts(STICK)[0]
    with Mount(STICK, "vfat", esp[0], esp[1]) as m:
        os.makedirs(f"{m}/EFI/bia", exist_ok=True)
        if REAL:
            shutil.copy("/work/models.json", f"{m}/EFI/bia/models.json")
        else:
            json.dump({"provider": "openai", "api_key": "mock-key", "model": "mock", "base_url": "http://10.0.77.2:18099/v1",
                       "enabled": True, "ctx": 64000}, open(f"{m}/EFI/bia/models.json", "w"))
    if REAL:  # a time zone where it is past four in the morning, when bia's night starts
        root = [p for p in parts(STICK) if p[2] == "BIAROOT"][0]
        off = (4 - time.gmtime().tm_hour + 12) % 24 - 12
        with Mount(STICK, "ext4", root[0], root[1]) as m:
            os.remove(f"{m}/etc/localtime") if os.path.lexists(f"{m}/etc/localtime") else None
            os.symlink(f"/usr/share/zoneinfo/Etc/GMT{-off:+d}" if off else "/usr/share/zoneinfo/Etc/UTC", f"{m}/etc/localtime")
else:
    root = [p for p in parts(STICK) if p[2] == "BIAROOT"][0]
    with Mount(STICK, "ext4", root[0], root[1], ro=True) as m:
        d = f"{m}/bia-archive"
        got = [f for f in os.listdir(d) if f.startswith("daily.unfold-")] if os.path.isdir(d) else []
        ok = len(got) == 1 and os.stat(d).st_mode & 0o777 == 0o700 and os.stat(f"{d}/{got[0]}").st_mode & 0o777 == 0o600
        names = sh("tar", "-tzf", f"{d}/{got[0]}", capture=True).splitlines() if ok else []
        want = ["home/bia/bia.toml"] + ([] if REAL else ["home/bia/MCPs/my-crm/db", "home/bia/files/state/models.json"])
        ok = ok and all(w in names for w in want) and not any(n.endswith(".gguf") for n in names)
        print(("  ok   " if ok else "  FAIL ") + f"one root-only archive on the disk, whole, without local models: {got}, {len(names)} entries")
        sys.exit(0 if ok else 1)
