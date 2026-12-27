#!/bin/bash
# The whole system in QEMU, from dist/<arch>/root.img as built (make ARCH=<arch> build): where
# commands start, the nightly archive with an accident, and share sessions used from outside.
#
#   tests/e2e/system-qemu.sh images   the stick (bia-deploy image) with the test's model on its ESP
#   tests/e2e/system-qemu.sh run      boot it; a scripted model on this computer calls the real
#                                     tools, this computer is the visitor of the share page
#   tests/e2e/system-qemu.sh all      both
#
# MODEL=real: ./models.json instead of the script, and only the night, as bia's own scheduler starts it
# (about 25 minutes): does a real model check for updates, then make the archive? Env: ARCH (arm64), MEM (4G), CPUS (4),
# TIMEOUT (minutes, 15). Files in dist/sy-<arch>/ (with MODEL=real the stick holds the keys:
# deleted after the run).
set -euo pipefail
SELF=$(cd "$(dirname "$0")" && pwd)/$(basename "$0")
cd "$(dirname "$SELF")/../.."
ROOT=$(pwd)
ARCH=${ARCH:-arm64}
SY=$ROOT/dist/sy-$ARCH
case $ARCH in arm64) PLATFORM=linux/arm64 ;; x86_64) PLATFORM=linux/amd64 ;; *) echo "ARCH=$ARCH?"; exit 2 ;; esac
mkdir -p "$SY"
image_tool() {
  docker run --rm -i --privileged --platform "$PLATFORM" -v "$SY":/se:rw -v "$ROOT":/work:ro \
    -e MODEL="${MODEL:-script}" "bia-build:$ARCH" python3 /work/tests/e2e/system-qemu-img.py "$@"
}
do_images() {
  pgrep -q qemu-system 2>/dev/null && { echo "QEMU is running; stop it first" >&2; exit 1; }
  cargo build --release -q -p bia-deploy
  rm -f "$SY/stick.img"
  target/release/bia-deploy image --root "dist/$ARCH/root.img" --esp source/flash --kern "dist/$ARCH" --arch "$ARCH" --out "$SY/stick.img"
  truncate -s $((24 << 30)) "$SY/stick.img"
  image_tool keys
}
do_run() {
  ARCH=$ARCH LE=$SY MEM=${MEM:-4G} CPUS=${CPUS:-4} python3 -I "$ROOT/tests/e2e/system-qemu-drive.py"
  image_tool check
  [ "${MODEL:-script}" != real ] || rm -f "$SY/stick.img"
}
case ${1:-} in
  images) do_images ;;
  run) do_run ;;
  all) do_images; do_run ;;
  *) sed -n '2,17p' "$SELF" >&2; exit 2 ;;
esac
