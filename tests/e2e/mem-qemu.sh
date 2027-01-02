#!/bin/bash
# Memory notices in QEMU, on the real image: the work tree's agent (and its --memguard service)
# in dist/<arch>/root.img, with a scripted model on this computer (no keys, no cloud).
# The model starts bash jobs that eat memory and must be told, by job, before and after the kills.
#
#   tests/e2e/mem-qemu.sh images   build the agent, patch a copy of root.img, write the stick
#   tests/e2e/mem-qemu.sh run      boot it, play the scenario and check it, /poweroff
#   tests/e2e/mem-qemu.sh calls    the same image, another scenario: tool calls written as text
#                                  (confirmed by passphrase, copied ones refused; text-calls-drive.py)
#   tests/e2e/mem-qemu.sh console  the same image: console commands while no brain answers, after a
#                                  reboot and without a network (console-drive.py)
#   tests/e2e/mem-qemu.sh all      images + run
#
# Env: ARCH (arm64), MEM (4G), CPUS (4). Files in dist/me-<arch>/.
set -euo pipefail
SELF=$(cd "$(dirname "$0")" && pwd)/$(basename "$0")
cd "$(dirname "$SELF")/../.."
ROOT=$(pwd)
ARCH=${ARCH:-arm64}
ME=$ROOT/dist/me-$ARCH
case $ARCH in
  arm64) PLATFORM=linux/arm64 ;;
  x86_64) PLATFORM=linux/amd64 ;;
  *) echo "ARCH=$ARCH?"; exit 2 ;;
esac

do_images() {
  [ -f "dist/$ARCH/root.img" ] || { echo "no dist/$ARCH/root.img (make ARCH=$ARCH build)"; exit 1; }
  mkdir -p "$ME/bin"
  cp -c "dist/$ARCH/root.img" "$ME/root.img" 2>/dev/null || cp "dist/$ARCH/root.img" "$ME/root.img"
  docker run --rm --privileged --platform "$PLATFORM" -v "$ROOT":/work -v "bia-cache-$ARCH":/cache -w /work \
    -e CARGO_HOME=/cache/cargo -e CARGO_TARGET_DIR="/cache/target-$ARCH" -e ME="/work/dist/me-$ARCH" \
    "bia-build:$ARCH" bash -lc 'set -e
      cargo build --release -q -p bia-agent
      strip -o "$ME/bin/bia-agent" "$CARGO_TARGET_DIR/release/bia-agent"
      mkdir -p /mnt/r; mount -o loop "$ME/root.img" /mnt/r
      cat "$ME/bin/bia-agent" > /mnt/r/usr/local/sbin/bia-agent
      cat source/os/overlay/etc/systemd/system/bia.service > /mnt/r/etc/systemd/system/bia.service
      umount /mnt/r'
  cargo build --release -q -p bia-deploy
  rm -f "$ME/fresh.img"
  target/release/bia-deploy image --root "$ME/root.img" --esp source/flash --kern "dist/$ARCH" --arch "$ARCH" --out "$ME/fresh.img"
  truncate -s $(( ${STICK_GB:-12} << 30 )) "$ME/fresh.img"
  rm -f "$ME/root.img"
}

# every scenario starts from a copy of the image as built: what one leaves on the disk (its model's
# address, its chat) must not be there for the next
fresh() { rm -f "$1"; cp -c "$ME/fresh.img" "$1" 2>/dev/null || cp "$ME/fresh.img" "$1"; }

do_run() { fresh "$ME/stick.img"; ARCH=$ARCH LE=$ME python3 "$ROOT/tests/e2e/mem-qemu-drive.py"; }

do_calls() { fresh "$ME/stick.img"; ARCH=$ARCH LE=$ME python3 "$ROOT/tests/e2e/text-calls-drive.py"; }

do_console() {
  fresh "$ME/console.img"
  local rc=0
  ARCH=$ARCH LE=$ME python3 "$ROOT/tests/e2e/console-drive.py" || rc=$?
  rm -f "$ME/console.img"
  return $rc
}

case ${1:-} in
  images) do_images ;;
  run) do_run ;;
  calls) do_calls ;;
  console) do_console ;;
  all) do_images; do_run ;;
  *) sed -n '2,16p' "$SELF" >&2; exit 2 ;;
esac
