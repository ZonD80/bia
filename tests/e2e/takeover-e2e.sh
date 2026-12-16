#!/bin/bash
# End-to-end QEMU test of taking over a running Linux (tools/takeover.sh → bia-deploy takeover).
#
#   tests/e2e/takeover-e2e.sh images  local "release" in dist/te-<arch>/www: bia-<arch>.img.xz
#                                     (work tree overlay, agent, MCPs), the Linux bia-deploy
#                                     tarball, bia-os.json with both; the Ubuntu cloud image
#   tests/e2e/takeover-e2e.sh run     boot Ubuntu (UEFI, no display device) with cloud-init from
#                                     www/; it runs takeover.sh unattended with a config (./models.json
#                                     keys, setup instructions). The driver downloads root.p12 from
#                                     the gate page, lets it reboot, watches the rescue write bia,
#                                     then signs in to bia with that key and checks it
#   tests/e2e/takeover-e2e.sh all     images + run
#
# LAND=1: the takeover ends in land mode (--land with a land secret); a second VM (fly.img,
# bia with ./models.json) is asked to fly its agent there through the host's port forward with
# that secret; the server unfolds the agent and boots it (images: also builds fly.img).
# LAND=agent: no takeover by the test: the flyer's agent gets ssh access to Ubuntu and is
# asked in plain words to prepare it as a land and fly there (takeover.sh over ssh itself).
# DREAM=1: then the night work on long-term memory with the real brain (dream now on three
# seeded days, the facts ledger, the live context) and a whole-memory rebuild after root's yes.
# DEPLOY=1: this computer's `bia-deploy server` takes Ubuntu over through ssh (password login
# as ubuntu, sudo with that password) instead of cloud-init running takeover.sh.
# NET=onlink: Ubuntu runs on a static /32 with an on-link gateway before the takeover.
# STREAM=1 MEM=2G: too little RAM for the image: the rescue streams it over the network the takeover seeded.
# The local release has a boot bundle (bia-<arch>-boot.cpio), so a streaming takeover downloads only
# that; BOOT_BUNDLE=0 (images) leaves it out, as in releases before 2.7.0 (the image is downloaded).
# RESTORE=1 (with NET=onlink): then the disk boots as restored onto a new VM: new MAC, no usable
# DHCP, a cidata disc naming a new address (Proxmox hosts such as CubePath); bia must answer there.
# FIRMWARE=bios (ARCH=x86_64): SeaBIOS, the takeover goes through GRUB custom.cfg + grub-reboot.
# LVM=1: instead of the cloud image, a real Ubuntu Server install with the installer's guided LVM
# layout (/boot a plain ~2 GB ext4 partition, / a logical volume), built once by
# takeover-e2e-lvm.py into cache/noble-lvm-<firmware>.qcow2. The image does not fit /boot: UEFI
# stages it on / (GRUB reads LVM); legacy BIOS stages only the boot files in /boot and streams.
# LVM_STAGING=root (with LVM=1): --staging /bia-takeover --stream: the boot files on LVM too, so
# GRUB itself must read LVM on BIOS as well.
#
# Env: ARCH (arm64), MEM (6G), CPUS (4), XZ_LEVEL (1), DISK_GB (16), TIMEOUT (minutes, 40).
set -euo pipefail
SELF=$(cd "$(dirname "$0")" && pwd)/$(basename "$0")
cd "$(dirname "$SELF")/../.."
ROOT=$(pwd)
ARCH=${ARCH:-arm64}
TE=$ROOT/dist/te-$ARCH
case $ARCH in
  arm64) PLATFORM=linux/arm64; UBUNTU=noble-server-cloudimg-arm64.img ;;
  x86_64) PLATFORM=linux/amd64; UBUNTU=noble-server-cloudimg-amd64.img ;;
  *) echo "ARCH=$ARCH?"; exit 2 ;;
esac
mkdir -p "$TE/cache" "$TE/www/rel"

do_images() {
  [ -f models.json ] || { echo "need ./models.json (bia runs on its model keys)"; exit 1; }
  [ -f "dist/$ARCH/root.img" ] || { echo "no dist/$ARCH/root.img (make ARCH=$ARCH build)"; exit 1; }
  echo "== root.img with the work tree's overlay scripts, agent and MCPs"
  cp "dist/$ARCH/root.img" "$TE/root.img"
  docker run --rm -i --privileged --platform "$PLATFORM" -e ARCH="$ARCH" -e MODE=dd \
    -v "$TE":/ie:rw -v "$ROOT":/work:ro "bia-build:$ARCH" python3 /work/tests/e2e/img-e2e-img.py patch
  echo "== rescue image from the work tree (rescue/takeover changes)"
  docker run --rm -i --privileged --platform "$PLATFORM" -v "$TE":/ie:rw -v "$ROOT":/work:ro "bia-build:$ARCH" bash -c '
    set -e; mkdir -p /mnt/r; mount -o loop /ie/root.img /mnt/r
    trap "umount /mnt/r" EXIT
    cp -r /work/source/os/overlay/usr/local/share/bia/rescue/. /mnt/r/usr/local/share/bia/rescue/
    bash /work/builders/rescue.sh /mnt/r /mnt/r/usr/local/share/bia/rescue.cpio.gz'
  tools/esp-kernel.sh "$TE/root.img" "dist/$ARCH"
  cargo build --release -q -p bia-deploy
  local img=$TE/www/rel/bia-$ARCH.img
  rm -f "$img" "$img.xz"
  target/release/bia-deploy image --root "$TE/root.img" --esp source/flash --kern "dist/$ARCH" --arch "$ARCH" --out "$img"
  echo "== xz -${XZ_LEVEL:-1} -T0"
  xz -"${XZ_LEVEL:-1}" -T0 -k -f "$img"
  rm -f "$TE/www/rel/bia-$ARCH-boot.cpio"
  [ "${BOOT_BUNDLE:-1}" = 0 ] || target/release/bia-deploy boot-bundle --image "$img" --arch "$ARCH" --out "$TE/www/rel/bia-$ARCH-boot.cpio"
  echo "== Linux bia-deploy ($ARCH)"
  docker run --rm --platform "$PLATFORM" -v "$ROOT":/work -v "bia-cache-$ARCH":/cache -w /work \
    -e CARGO_TARGET_DIR=/cache/flash-target "bia-build:$ARCH" \
    bash -lc 'export CARGO_HOME=${CARGO_HOME:-/cache/cargo}; cargo build --release -q -p bia-deploy && mkdir -p /work/dist/te-'"$ARCH"'/tool/bia-deploy && cp /cache/flash-target/release/bia-deploy /work/dist/te-'"$ARCH"'/tool/bia-deploy/'
  tar -C "$TE/tool" -czf "$TE/www/rel/bia-deploy-linux-$ARCH.tar.gz" bia-deploy
  python3 - "$TE/www/rel" "$ARCH" <<'PY'
import hashlib, json, os, sys
d, arch = sys.argv[1:]
def sha(p):
    h = hashlib.sha256()
    with open(p, "rb") as f:
        while c := f.read(16 << 20):
            h.update(c)
    return h.hexdigest()
img, xz, tool = f"{d}/bia-{arch}.img", f"{d}/bia-{arch}.img.xz", f"{d}/bia-deploy-linux-{arch}.tar.gz"
entry = {"image": {
    "file": os.path.basename(xz), "size": os.path.getsize(xz), "sha256": sha(xz),
    "raw_size": os.path.getsize(img), "raw_sha256": sha(img)}}
boot = f"{d}/bia-{arch}-boot.cpio"
if os.path.exists(boot):
    entry["boot"] = {"file": os.path.basename(boot), "size": os.path.getsize(boot), "sha256": sha(boot)}
json.dump({"version": "1.1.4", "tag": "e2e", "os": {arch: entry},
    "tools": {os.path.basename(tool): {"file": os.path.basename(tool), "size": os.path.getsize(tool), "sha256": sha(tool)}}},
    open(f"{d}/bia-os.json", "w"), indent=2)
PY
  rm -f "$img"
  cp tools/takeover.sh "$TE/www/takeover.sh"
  if [ ! -f "$TE/cache/$UBUNTU" ]; then
    echo "== Ubuntu cloud image"
    curl -fL -o "$TE/cache/$UBUNTU.part" "https://cloud-images.ubuntu.com/noble/current/$UBUNTU"
    mv "$TE/cache/$UBUNTU.part" "$TE/cache/$UBUNTU"
  fi
  [ -z "${LVM:-}" ] || lvm_base
  if [ -n "${LAND:-}" ]; then
    echo "== fly.img (bia with ./models.json, flies to the taken-over server)"
    ARCH=$ARCH IMG="$TE/fly.img" IMAGE_MB="${IMAGE_MB:-12288}" tools/mkimage.sh
    head -c 8 /dev/urandom | od -An -tx1 | tr -d ' \n' > "$TE/token"
    rm -f "$TE/fly_key" "$TE/fly_key.pub"
    ssh-keygen -q -t ed25519 -N "" -C bia-fly-e2e -f "$TE/fly_key"
    docker run --rm -i --privileged --platform "$PLATFORM" -e ARCH="$ARCH" \
      -v "$TE":/ut:rw -v "$ROOT":/work:ro "bia-build:$ARCH" python3 /work/tests/e2e/takeover-e2e-img.py prep-fly "$(cat "$TE/token")"
  fi
  ls -l "$TE/www/rel"
}

lvm_base() {
  [ -f "$TE/cache/noble-lvm-${FIRMWARE:-uefi}.qcow2" ] && return
  echo "== Ubuntu Server with LVM (autoinstall, once)"
  ARCH=$ARCH TE=$TE FIRMWARE=${FIRMWARE:-uefi} DISK_GB=${DISK_GB:-16} python3 tests/e2e/takeover-e2e-lvm.py
}

do_run() {
  pgrep -q qemu-system 2>/dev/null && { echo "QEMU is running; stop it first" >&2; exit 1; }
  [ -z "${DEPLOY:-}" ] || cargo build --release -q -p bia-deploy
  rm -f "$TE/disk.qcow2"
  if [ -n "${LVM:-}" ]; then
    lvm_base
    UBUNTU=noble-lvm-${FIRMWARE:-uefi}.qcow2
  fi
  qemu-img create -q -f qcow2 -F qcow2 -b "$TE/cache/$UBUNTU" "$TE/disk.qcow2" "${DISK_GB:-16}G"
  LVM=${LVM:-} LVM_STAGING=${LVM_STAGING:-} ARCH=$ARCH TE=$TE LE=$TE UBUNTU=$UBUNTU LAND=${LAND:-} DEPLOY=${DEPLOY:-} DREAM=${DREAM:-} RESTORE=${RESTORE:-} STREAM=${STREAM:-} MEM=${MEM:-6G} NET=${NET:-dhcp} FIRMWARE=${FIRMWARE:-uefi} python3 tests/e2e/takeover-e2e-drive.py
}

case ${1:-all} in
  images) do_images ;;
  run) do_run ;;
  lvm-base) lvm_base ;;
  all) do_images; do_run ;;
  *) echo "usage: $0 images|run|all"; exit 2 ;;
esac
