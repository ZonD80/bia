#!/bin/bash
# Build the Wi-Fi test hook for the installer ISO (rescue-iso-e2e.py CASE=wifi), inside bia-build:
#
#   rescue-iso-wifi-hook.sh <root.img> <out.cpio.gz>
#
# QEMU has no Wi-Fi card. The hook (/bia-rescue/test-hook, run by the rescue's install mode
# before bia-deploy) loads mac80211_hwsim with two radios from the ISO's /wifi drivers and makes
# the second one a WPA2 access point ("bia-test", password "bia-test-123") with hostapd, bridged
# to the wired card. The wired card then has no address of its own (its DHCP answers go to the
# bridge), so the installer's only way out is Wi-Fi: it must scan, join, get DHCP over the air
# from QEMU's user network and download bia through the access point.
set -euo pipefail
IMG=${1:?root.img}
OUT=${2:?out.cpio.gz}
command -v hostapd >/dev/null || { apt-get update -qq; DEBIAN_FRONTEND=noninteractive apt-get install -y -qq --no-install-recommends hostapd cpio >/dev/null; }
command -v cpio >/dev/null || { apt-get update -qq; apt-get install -y -qq cpio >/dev/null; }
S=$(mktemp -d)
R=$(mktemp -d)
mount -o loop,ro "$IMG" "$R"
trap 'umount "$R"; rm -rf "$S" "$R"' EXIT
mkdir -p "$S/bia-rescue" "$S/bia-test/bin" "$S/bia-test/lib" "$S/bia-test/mod"
cp "$(command -v hostapd)" "$S/bia-test/bin/"
ldd "$(command -v hostapd)" | awk '$2 == "=>" && $3 ~ /^\// && $1 !~ /^(libc\.so|libm\.so|ld-linux)/ { print $3 }' | while read -r l; do cp -L "$l" "$S/bia-test/lib/"; done
kver=$(ls "$R/lib/modules" | sort -V | tail -1)
for m in net/802/stp net/llc/llc net/bridge/bridge; do
  f=$(ls "$R/lib/modules/$kver/kernel/$m".ko* | head -1)
  case $f in *.xz) xz -dc "$f" ;; *.zst) zstd -qdc "$f" ;; *) cat "$f" ;; esac > "$S/bia-test/mod/$(basename "$m").ko"
done
cat > "$S/bia-test/hostapd.conf" <<'EOF'
interface=wlan1
bridge=br0
driver=nl80211
ssid=bia-test
hw_mode=g
channel=6
wpa=2
wpa_passphrase=bia-test-123
wpa_key_mgmt=WPA-PSK
rsn_pairwise=CCMP
EOF
cat > "$S/bia-rescue/test-hook" <<'EOF'
#!/bia-rescue/bin/bash
# rescue-iso-e2e.py CASE=wifi: a simulated WPA2 access point bridged to the wired card
T=/bia-test
say() { printf 'test-hook: %s\n' "$*"; }
[ -n "${BIA_WIFI_DIR:-}" ] || { say "no Wi-Fi drivers on the ISO"; exit 1; }
modprobe -d "$BIA_WIFI_DIR" mac80211_hwsim radios=2 || { say "mac80211_hwsim did not load"; exit 1; }
for m in llc stp bridge; do insmod "$T/mod/$m.ko" 2>/dev/null; done
for i in {1..20}; do [ -e /sys/class/net/wlan1 ] && break; sleep 0.5; done
eth=
for n in /sys/class/net/*; do
  [ -e "$n/device" ] && [ ! -e "$n/wireless" ] && [ "$(cat "$n/type")" = 1 ] && { eth=$(basename "$n"); break; }
done
ip link add br0 type bridge
ip link set "$eth" master br0
ip link set "$eth" up
ip link set br0 up
LD_LIBRARY_PATH=$T/lib:/bia-rescue/lib "$T/bin/hostapd" -d -B -P /run/hostapd.pid "$T/hostapd.conf" >/run/hostapd.log 2>&1 \
  || { say "hostapd failed:"; sed -n '/key_mgmt_suites/,/AP-DISABLED/p' /run/hostapd.log | grep -v "No channel number\|Ignored\|Drv\|^  \|Allowed channel\|freq=\|send_mlme\|Subscribe\|Register frame\|RX frame\|Flush\|nl80211: \(TX\|Supported\|interface\)" | head -60 | sed 's/^/test-hook:   /'; say "modules: $(cut -d' ' -f1 /proc/modules | tr '\n' ' ')"; say "crypto: $(grep '^name' /proc/crypto | grep -i 'ccm\|aes\|ctr' | awk '{print $3}' | sort -u | tr '\n' ' ')"; dmesg | tail -15 | sed 's/^/test-hook: dmesg /'; ls "$BIA_WIFI_DIR/lib/modules/$(uname -r)/kernel" | sed 's/^/test-hook: dir /'; exit 1; }
say "access point bia-test on wlan1, bridged to $eth"
EOF
chmod 755 "$S/bia-rescue/test-hook"
(cd "$S" && find . -mindepth 1 | sort | cpio -o -H newc -R 0:0 --quiet) | gzip -9n > "$OUT"
echo "test hook $OUT ($(du -h "$OUT" | cut -f1), kernel $kver)"
