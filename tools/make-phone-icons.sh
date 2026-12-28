#!/bin/bash
# Icons of bia phone connect (installers/android-phone) from brand/potato.svg: the potato with a
# phone. macOS: headless Chrome renders, sips scales (like tools/make-icons.sh).
#
#   mipmap-*/ic_launcher.png                     plain launcher icon
#   mipmap-*/ic_launcher_foreground.png, -anydpi-v26   adaptive icon (Android 8+)
#   drawable-*/ic_status.png                     status bar: Android draws its alpha in one colour
# PREVIEW_DIR=<folder> also keeps the big renders there.
set -euo pipefail
cd "$(dirname "$0")/.."
CHROME=${CHROME:-"/Applications/Google Chrome.app/Contents/MacOS/Google Chrome"}
[ -x "$CHROME" ] || { echo "need Google Chrome (set CHROME=…)" >&2; exit 1; }
RES=installers/android-phone/app/src/main/res
TMP=$(mktemp -d)
trap 'rm -rf "$TMP"' EXIT

python3 - brand/potato.svg "$TMP" <<'PY'
import re, sys
src, tmp = sys.argv[1], sys.argv[2]
svg = open(src).read()
inner = svg[svg.index(">", svg.index("<svg")) + 1 : svg.rindex("</svg>")]
inner = re.sub(r'\s*<!-- contact shadow -->\s*<ellipse[^>]*url\(#ground\)[^>]*/>', "", inner)
body = re.search(r'<path id="body" d="([^"]+)"', svg).group(1)
handset = ("M6.62 10.79c1.44 2.83 3.76 5.14 6.59 6.59l2.2-2.2c.27-.27.67-.36 1.02-.24 1.12.37 2.33.57 3.57.57.55 0 1 .45 1 1V20"
           "c0 .55-.45 1-1 1-9.39 0-17-7.61-17-17 0-.55.45-1 1-1h3.5c.55 0 1 .45 1 1 0 1.25.2 2.45.57 3.57.11.35.03.74-.25 1.02z")
phone = f'''
  <defs>
    <linearGradient id="screen" x1="0" y1="0" x2="0" y2="1">
      <stop offset="0%" stop-color="#4fd07f"/><stop offset="100%" stop-color="#1f9d57"/>
    </linearGradient>
  </defs>
  <g transform="rotate(10 192 160)">
    <rect x="163" y="112" width="60" height="100" rx="11" fill="#1e1206" opacity="0.35" filter="url(#soft)"/>
    <rect x="162" y="108" width="60" height="100" rx="11" fill="#15181b"/>
    <rect x="162.8" y="108.8" width="58.4" height="98.4" rx="10.2" fill="none" stroke="#8b9299" stroke-width="1.6"/>
    <rect x="167" y="117" width="50" height="80" rx="4" fill="url(#screen)"/>
    <rect x="184" y="111.6" width="16" height="2.6" rx="1.3" fill="#5d646b"/>
    <path transform="translate(171 136) scale(1.75)" d="{handset}" fill="#fff"/>
  </g>'''
def wrap(box, content): return f'<svg viewBox="{box}" xmlns="http://www.w3.org/2000/svg">{content}</svg>\n'
open(f"{tmp}/mark.svg", "w").write(wrap("36 22 200 200", inner + phone))
# adaptive: 108 dp canvas, only the middle 66 dp circle is always visible
open(f"{tmp}/fore.svg", "w").write(wrap("-35 -50 344 344", inner + phone))
# one colour: potato, electrodes and wires; the optic and a gap around the phone are cut out
open(f"{tmp}/status.svg", "w").write(wrap("36 22 200 200", f'''
  <defs><mask id="m" maskUnits="userSpaceOnUse" x="0" y="0" width="260" height="260">
    <rect width="260" height="260" fill="#fff"/>
    <circle cx="112" cy="122" r="25" fill="#000"/>
    <rect x="142" y="86" width="100" height="150" rx="22" fill="#000"/>
  </mask></defs>
  <g mask="url(#m)" fill="#fff"><path d="{body}"/>
    <path d="M97 74L88 32M170 74L179 36" stroke="#fff" stroke-width="16" stroke-linecap="round"/></g>
  <circle cx="112" cy="122" r="11" fill="#fff"/>
  <path fill="#fff" fill-rule="evenodd" d="M168 98h48a14 14 0 0 1 14 14v94a14 14 0 0 1-14 14h-48a14 14 0 0 1-14-14v-94a14 14 0 0 1 14-14zM170 116v74h44v-74z"/>'''))
PY

render() { # svg out.png size
  printf '<html><body style="margin:0;background:transparent"><img src="file://%s" width="%s" height="%s"></body></html>' "$1" "$3" "$3" >"$TMP/r.html"
  "$CHROME" --headless=new --disable-gpu --hide-scrollbars --allow-file-access-from-files --user-data-dir="$TMP/chrome" \
    --default-background-color=00000000 --window-size="$3,$3" --screenshot="$2" "file://$TMP/r.html" >/dev/null 2>&1
  [ -s "$2" ] || { echo "render failed: $1" >&2; exit 1; }
}
scale() { sips -z "$3" "$3" "$1" --out "$2" >/dev/null; }
for n in mark fore status; do render "$TMP/$n.svg" "$TMP/$n.png" 1024; done
for d in "mdpi 48 108 24" "hdpi 72 162 36" "xhdpi 96 216 48" "xxhdpi 144 324 72" "xxxhdpi 192 432 96"; do
  read -r q icon fore status <<<"$d"
  mkdir -p "$RES/mipmap-$q" "$RES/drawable-$q"
  scale "$TMP/mark.png" "$RES/mipmap-$q/ic_launcher.png" "$icon"
  scale "$TMP/fore.png" "$RES/mipmap-$q/ic_launcher_foreground.png" "$fore"
  scale "$TMP/status.png" "$RES/drawable-$q/ic_status.png" "$status"
done
mkdir -p "$RES/mipmap-anydpi-v26"
cat >"$RES/mipmap-anydpi-v26/ic_launcher.xml" <<'X'
<?xml version="1.0" encoding="utf-8"?>
<adaptive-icon xmlns:android="http://schemas.android.com/apk/res/android">
    <background android:drawable="@color/icon_background" />
    <foreground android:drawable="@mipmap/ic_launcher_foreground" />
</adaptive-icon>
X
cat >"$RES/values/colors.xml" <<'X'
<?xml version="1.0" encoding="utf-8"?>
<resources>
    <color name="icon_background">#E9ECEF</color>
</resources>
X
[ -z "${PREVIEW_DIR:-}" ] || cp "$TMP"/{mark,fore,status}.png "$PREVIEW_DIR/"
echo "icons in $RES"
