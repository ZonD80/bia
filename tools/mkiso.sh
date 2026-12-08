#!/bin/bash
# Build the bia installer ISO (the rescue ISO): bia's rescue system with bia-deploy in it.
#
# It boots (UEFI with shim and Debian's signed GRUB; on x86_64 also legacy BIOS) into the same
# rescue a takeover uses, which runs `bia-deploy takeover --rescue`: what the computer becomes
# (1 land direct, 2 land backconnect, 3 a new bia), the network (the cloud's cidata disc,
# DHCP, or typed), the disk; then it downloads bia from the release straight onto that disk,
# seeds it and boots it. No system image is on the ISO, so it is small (about 110 MB) and
# always installs the release it finds.
#
# Inputs: the release's boot bundle (bia-<arch>-boot.cpio: kernel, initramfs, rescue overlay,
# shim/GRUB; tools/os-bundle.py or `bia-deploy boot-bundle` makes it), bia-deploy, built here
# for Linux, and for Wi-Fi the system image the bundle's kernel came from (ROOTIMG,
# dist/$ARCH/root.img): its Wi-Fi drivers, firmware, wpa_supplicant and iw go into /wifi on
# the ISO's filesystem, which the installer mounts (too big to load into memory with the rest).
# Env: ARCH (x86_64), BUNDLE (dist/$ARCH/bia-$ARCH-boot.cpio), ROOTIMG, OUT
# (dist/$ARCH/bia-land.iso), and for tests ISO_DEFAULT (0 screen, 1 serial console; an installed bia on a disk always comes first) and
# EXTRA_CMDLINE (e.g. bia.release=http://… bia.deploy=--no-test), TEST_HOOK (a cpio.gz loaded last).
# Host (macOS) re-enters the bia-build container.
set -euo pipefail

ROOT=$(cd "$(dirname "$0")/.." && pwd)
ARCH=${ARCH:-x86_64}
case $ARCH in
  arm64) PLATFORM=linux/arm64; EFI_SUF=aa64; SERIAL=ttyAMA0 ;;
  x86_64) PLATFORM=linux/amd64; EFI_SUF=x64; SERIAL=ttyS0 ;;
  *) echo "unknown ARCH $ARCH"; exit 1 ;;
esac
EFI_UP=$(printf %s "$EFI_SUF" | tr a-z A-Z)

if [ "$(uname -s)" != Linux ] || [ ! -f /work/builders/build.sh ]; then
  if ! docker image inspect "bia-build:$ARCH" >/dev/null 2>&1; then
    echo "no bia-build:$ARCH — run: make ARCH=$ARCH builder"
    exit 1
  fi
  rel() { case $1 in "$ROOT"/*) echo "/work/${1#"$ROOT"/}" ;; *) echo "$1" ;; esac; }
  exec docker run --rm --privileged --platform "$PLATFORM" \
    -v "$ROOT":/work -v "bia-cache-$ARCH":/cache \
    -e ARCH="$ARCH" -e BUNDLE="$(rel "${BUNDLE:-$ROOT/dist/$ARCH/bia-$ARCH-boot.cpio}")" \
    -e OUT="$(rel "${OUT:-$ROOT/dist/$ARCH/bia-land.iso}")" \
    -e ROOTIMG="$(rel "${ROOTIMG:-$ROOT/dist/$ARCH/root.img}")" -e TEST_HOOK="$(rel "${TEST_HOOK:-}")" -e WIFI_REQUIRED="${WIFI_REQUIRED:-}" \
    -e ISO_DEFAULT="${ISO_DEFAULT:-0}" -e EXTRA_CMDLINE="${EXTRA_CMDLINE:-}" \
    "bia-build:$ARCH" /work/tools/mkiso.sh
fi

BUNDLE=${BUNDLE:-/work/dist/$ARCH/bia-$ARCH-boot.cpio}
OUT=${OUT:-/work/dist/$ARCH/bia-land.iso}
ROOTIMG=${ROOTIMG:-/work/dist/$ARCH/root.img}
ISO_DEFAULT=${ISO_DEFAULT:-0}
EXTRA_CMDLINE=${EXTRA_CMDLINE:-}
[ -f "$BUNDLE" ] || { echo "no boot bundle $BUNDLE (bia-deploy boot-bundle --image bia-$ARCH.img.xz …)"; exit 1; }
need=(xorriso mcopy mkfs.vfat cpio depmod)
[ "$ARCH" = x86_64 ] && need+=(grub-mkimage)
for t in "${need[@]}"; do
  if ! command -v "$t" >/dev/null 2>&1; then
    apt-get update -qq
    pkgs="xorriso mtools dosfstools cpio kmod"
    [ "$ARCH" = x86_64 ] && pkgs="$pkgs grub-pc-bin grub-common"
    # shellcheck disable=SC2086
    DEBIAN_FRONTEND=noninteractive apt-get install -y --no-install-recommends $pkgs >/dev/null
    break
  fi
done

CACHE=${CACHE:-/cache}
STAGE="$CACHE/iso-stage-$ARCH"
WORK="$CACHE/iso-work-$ARCH"
rm -rf "$STAGE" "$WORK"
mkdir -p "$STAGE/boot/grub" "$STAGE/EFI/debian" "$WORK/bundle" "$WORK/deploy/bia-rescue/bin" "$WORK/deploy/bia-rescue/lib" "$(dirname "$OUT")"

echo "== boot bundle $BUNDLE"
(cd "$WORK/bundle" && cpio -idm --quiet < "$BUNDLE")
for f in vmlinuz-lts initramfs-lts rescue.cpio.gz; do
  [ -s "$WORK/bundle/$f" ] || { echo "the bundle has no $f"; exit 1; }
  cp "$WORK/bundle/$f" "$STAGE/boot/$f"
done
rescue_files=$(zcat "$STAGE/boot/rescue.cpio.gz" | cpio -t --quiet 2>/dev/null)
printf '%s\n' "$rescue_files" | grep -qx 'bia-rescue/install' \
  || { echo "the bundle's rescue has no install mode (bia 2.7.0 or newer is needed)"; exit 1; }

echo "== bia-deploy for Linux ($ARCH)"
export CARGO_HOME=${CARGO_HOME:-/cache/cargo} CARGO_TARGET_DIR=${CARGO_TARGET_DIR:-/cache/flash-target}
(cd /work && cargo build --release -q -p bia-deploy)
install -m 0755 "$CARGO_TARGET_DIR/release/bia-deploy" "$WORK/deploy/bia-rescue/bin/bia-deploy"
strip "$WORK/deploy/bia-rescue/bin/bia-deploy"
# its libraries, unless the rescue has them already (same Debian: the rescue's are the same files)
have=$(printf '%s\n' "$rescue_files" | sed -n 's|^bia-rescue/lib/||p')
for lib in $(ldd "$WORK/deploy/bia-rescue/bin/bia-deploy" | awk '$2 == "=>" && $3 ~ /^\// { print $3 }'); do
  printf '%s\n' "$have" | grep -qx "$(basename "$lib")" || cp -L "$lib" "$WORK/deploy/bia-rescue/lib/"
done
(cd "$WORK/deploy" && find . -mindepth 1 | sort | cpio -o -H newc -R 0:0 --quiet) | gzip -9n > "$STAGE/boot/deploy.cpio.gz"
echo "   deploy.cpio.gz $(du -h "$STAGE/boot/deploy.cpio.gz" | cut -f1) (libraries added: $(ls "$WORK/deploy/bia-rescue/lib" | tr '\n' ' '))"

# ---- Wi-Fi from the system image: drivers (with what they need), firmware, tools ----
kver=$(zcat "$STAGE/boot/rescue.cpio.gz" | (cd "$WORK" && cpio -id --quiet bia-rescue/version) && awk '{ print $3 }' "$WORK/bia-rescue/version")
if [ -f "$ROOTIMG" ]; then
  echo "== Wi-Fi for kernel $kver from $ROOTIMG"
  R=$WORK/root
  mkdir -p "$R"
  mount -o loop,ro "$ROOTIMG" "$R"
  trap 'umount "$R" 2>/dev/null || true' EXIT
  M=$R/lib/modules/$kver
  [ -d "$M" ] || { echo "$ROOTIMG has no modules for kernel $kver (the bundle's); build them from the same system"; exit 1; }
  W=$STAGE/wifi
  mkdir -p "$W/lib/modules/$kver" "$W/bin" "$W/lib" "$W/firmware"
  declare -A MOD=()
  add() { # a module path relative to $M, with its dependencies
    local rel=$1 dep
    [ -n "${MOD[$rel]:-}" ] && return 0
    MOD[$rel]=1
    for dep in $(awk -v f="$rel:" '$1 == f { $1 = ""; print }' "$M/modules.dep"); do add "$dep"; done
  }
  for rel in $(cut -d: -f1 "$M/modules.dep" | grep -E '^kernel/(drivers/net/wireless|net/wireless|net/mac80211)/'); do add "$rel"; done
  # the ciphers mac80211 asks the crypto API for by name (WPA2 CCMP, WPA3 GCMP/CMAC, TKIP);
  # no dependency points at them, and the kernel's own module loader would look in /lib/modules
  for rel in $(cut -d: -f1 "$M/modules.dep" | grep -E '^kernel/(crypto/(ccm|ctr|gcm|cmac|gmac|gf128mul|ghash-generic|aes_generic|seqiv|geniv|michael_mic|arc4|ecb|cbc|aead|cryptomgr)|lib/crypto/(libarc4|libaes|gf128mul)|arch/[^/]+/crypto/(aes|ghash)[^/]*)\.ko'); do add "$rel"; done
  for rel in "${!MOD[@]}"; do
    mkdir -p "$W/lib/modules/$kver/$(dirname "$rel")"
    cp "$M/$rel" "$W/lib/modules/$kver/$rel"
  done
  cp "$M"/modules.order "$M"/modules.builtin* "$W/lib/modules/$kver/" 2>/dev/null || true
  depmod -b "$W" "$kver"
  # firmware of PC Wi-Fi chips (not router/access-point SoCs: Qualcomm IPQ/QCN, MediaTek
  # MT7615/22/7915+/798x), and of chips with many API versions only the two newest: the
  # driver falls back from its highest API to what is there.
  (cd "$R/lib/firmware" && for f in regulatory.db* iwlwifi-* intel/iwlwifi \
       ath10k/QCA6174 ath10k/QCA9377 ath11k/QCA2066 ath11k/QCA6390 ath11k/QCA6698AQ ath11k/WCN6855 ath12k/WCN7850 \
       ath9k_htc htc_*.fw ar5523.bin ath6k brcm/brcmfmac* cypress \
       mediatek/WIFI_* mediatek/mt7601u.bin mediatek/mt761* mediatek/mt765* mediatek/mt766* \
       rtlwifi rtw88 rtw89 mrvl/*sdio* mrvl/*usb* mrvl/pcie* libertas; do
     if [ -e "$f" ]; then echo "$f"; fi; done | sort -u | while read -r f; do
       mkdir -p "$W/firmware/$(dirname "$f")"; cp -rL "$f" "$W/firmware/$(dirname "$f")/"; done)
  # iwlwifi-<chip>-<api>.ucode, rtw89/<chip>_fw[-<n>].bin: keep the two newest of each chip
  (cd "$W/firmware" && for f in iwlwifi-*-[0-9]*.ucode; do [ -e "$f" ] && echo "${f%-*} ${f##*-}"; done \
     | sort -k1,1 -k2,2Vr | awk '{ n[$1]++ } n[$1] > 2 { print $1 "-" $2 }' | xargs -r rm -f)
  (cd "$W/firmware/rtw89" 2>/dev/null && ls | sed -n 's/^\(rtw[0-9a-z]*_fw\)\(-\([0-9]*\)\)\{0,1\}\.bin$/\1 \3 &/p' \
     | sort -k1,1 -k2,2nr | awk '{ n[$1]++ } n[$1] > 2 { print $3 }' | xargs -r rm -f)
  # tools with their libraries (the rescue's loader, the same Debian)
  declare -A LIB=()
  for b in /sbin/wpa_supplicant /sbin/wpa_cli /usr/bin/wpa_passphrase /sbin/iw; do
    real=$(chroot "$R" readlink -f "$b")
    cp -L "$R$real" "$W/bin/$(basename "$b")"
    while read -r lib; do [ -n "$lib" ] && LIB[$lib]=1; done < <(chroot "$R" /usr/bin/ldd "$real" 2>/dev/null | awk '$2 == "=>" && $3 ~ /^\// { print $3 }')
  done
  for lib in "${!LIB[@]}"; do cp -L "$R$lib" "$W/lib/"; done
  umount "$R"; trap - EXIT
  # the kernel reads firmware.xz itself (FW_LOADER_COMPRESS_XZ; its decoder knows CRC32 only)
  find "$W/firmware" -type f ! -name 'regulatory.db*' -print0 | xargs -0 -P "$(nproc)" -n 16 xz -9 -C crc32
  echo "   wifi: ${#MOD[@]} modules, $(du -sh "$W/firmware" | cut -f1) firmware, tools: $(ls "$W/bin" | tr '\n' ' ')"
else
  [ -z "${WIFI_REQUIRED:-}" ] || { echo "no $ROOTIMG: a release ISO needs it for Wi-Fi"; exit 1; }
  echo "== no $ROOTIMG: an installer without Wi-Fi"
fi

# ---- GRUB menu: the same for BIOS GRUB, signed GRUB on a CD and on a USB stick ----
echo "bia installer ISO" > "$STAGE/bia-installer-iso"
# tests only: one more initrd (rescue-iso-e2e.py: a simulated Wi-Fi access point)
test_initrd=
if [ -n "${TEST_HOOK:-}" ]; then
  cp "$TEST_HOOK" "$STAGE/boot/test.cpio.gz"
  test_initrd=" /boot/test.cpio.gz"
fi
cmd="rdinit=/bia-rescue/init bia.install=1 panic=30"
cat > "$WORK/grub.cfg" <<EOF
set timeout=8
set default=$ISO_DEFAULT
if serial --unit=0 --speed=115200; then
  terminal_input --append serial
  terminal_output --append serial
fi
search --no-floppy --set=root --file /bia-installer-iso
# bia is installed already (its ESP is BIABOOT): start it unless the installer is picked, so a
# firmware that keeps booting this medium first does not install again
if search --no-floppy --set=bia_disk --label BIABOOT; then
  set default=disk
  menuentry "bia (installed on this computer)" --id disk {
    # its own menu (same GRUB): it finds its kernel and root by their labels
    set root=\$bia_disk
    if [ "\$grub_platform" = efi ]; then
      configfile (\$bia_disk)/EFI/BOOT/grub.cfg
    else
      configfile (\$bia_disk)/boot/grub/grub.cfg
    fi
  }
fi
menuentry "bia installer" --hotkey=b {
  echo "loading bia's installer..."
  linux /boot/vmlinuz-lts $cmd console=$SERIAL,115200 console=tty0 $EXTRA_CMDLINE
  initrd /boot/initramfs-lts /boot/rescue.cpio.gz /boot/deploy.cpio.gz$test_initrd
}
menuentry "bia installer (serial console)" --hotkey=s {
  echo "loading bia's installer..."
  linux /boot/vmlinuz-lts $cmd console=tty0 console=$SERIAL,115200 $EXTRA_CMDLINE
  initrd /boot/initramfs-lts /boot/rescue.cpio.gz /boot/deploy.cpio.gz$test_initrd
}
EOF
cp "$WORK/grub.cfg" "$STAGE/boot/grub/grub.cfg"
# signed GRUB booted from the CD reads (cd0)/EFI/debian/grub.cfg
cp "$WORK/grub.cfg" "$STAGE/EFI/debian/grub.cfg"

echo "== EFI boot image (shim + Debian's signed GRUB)"
for f in "shim$EFI_SUF.efi" "grub$EFI_SUF.efi" "mm$EFI_SUF.efi"; do
  [ -s "$WORK/bundle/efi/$f" ] || { echo "the bundle has no efi/$f"; exit 1; }
done
FAT="$STAGE/boot/efiboot.img"
rm -f "$FAT"
mkfs.vfat -C -n BIAEFI "$FAT" 8192 >/dev/null
mmd -i "$FAT" ::/EFI ::/EFI/BOOT ::/EFI/debian
mcopy -i "$FAT" "$WORK/bundle/efi/shim$EFI_SUF.efi" "::/EFI/BOOT/BOOT$EFI_UP.EFI"
mcopy -i "$FAT" "$WORK/bundle/efi/grub$EFI_SUF.efi" "$WORK/bundle/efi/mm$EFI_SUF.efi" ::/EFI/BOOT/
# from a USB stick (the ISO's GPT ESP) signed GRUB reads its own partition's config
mcopy -i "$FAT" "$WORK/grub.cfg" ::/EFI/BOOT/grub.cfg
mcopy -i "$FAT" "$WORK/grub.cfg" ::/EFI/debian/grub.cfg

BIOS=()
if [ "$ARCH" = x86_64 ]; then
  echo "== legacy BIOS boot image (GRUB i386-pc)"
  grub-mkimage -O i386-pc-eltorito -p /boot/grub -o "$STAGE/boot/grub/eltorito.img" \
    biosdisk iso9660 part_msdos part_gpt fat ext2 regexp probe normal linux search search_fs_file search_label configfile echo \
    serial terminal test gzio sleep reboot halt
  BIOS=(-b boot/grub/eltorito.img -no-emul-boot -boot-load-size 4 -boot-info-table --grub2-boot-info
        --grub2-mbr /usr/lib/grub/i386-pc/boot_hybrid.img)
fi

echo "== $OUT"
rm -f "$OUT"
xorriso -as mkisofs -quiet \
  -V BIAINSTALL -J -R -iso-level 3 \
  "${BIOS[@]}" \
  -eltorito-alt-boot -e boot/efiboot.img -no-emul-boot -isohybrid-gpt-basdat \
  -o "$OUT" "$STAGE"
rm -rf "$STAGE" "$WORK"
ls -lh "$OUT"
echo "== boot it (CD or USB stick): it asks what this computer becomes, finds the network, installs bia from the release"
