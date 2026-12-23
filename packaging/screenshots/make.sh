#!/usr/bin/env bash
# Make the README screenshots in assets/screenshots/.
#
# Draws the screens off-screen (src/snapshot.rs, readme_screens) for a demo
# home folder with made-up music, videos and playlists, then renders them with
# xterm.js in the pre-installed Playwright Chromium. Needs Rust, Node.js and
# Playwright; no VLC (the player's track is synthetic). The demo home's path
# shows in the screens, so it defaults to /home/demo (DEMO_HOME to change).
set -euo pipefail
ROOT=$(cd "$(dirname "$0")/../.." && pwd)
DEMO=${DEMO_HOME:-/home/demo}
WORK=$(mktemp -d)
trap 'rm -rf "$WORK"' EXIT

# Demo home: an album, two playlists, some films (empty files with sizes).
rm -rf "$DEMO" && mkdir -p "$DEMO"/{"Music/Night Drive",Music/Playlists,Videos/Films,Videos/Shows,Videos/Playlists,Pictures,.config}
i=1
for t in "Signal Fires" "Low Tide" "Neon Harbour" "Glass Coast" "Static Bloom" "Afterglow" "Midnight Ferry" "Long Way Home"; do
    truncate -s 4M "$DEMO/Music/Night Drive/$(printf %02d $i) - $t.flac"; i=$((i + 1))
done
s=0
for f in "Fog over the bay.mkv" "Harbour at dusk.mkv" "Lighthouse.webm" "Night train.mp4" "Salt flats.mp4" "Tidal pools.mkv"; do
    truncate -s $((1000000000 + s * 97000000)) "$DEMO/Videos/Films/$f"; s=$(( (s + 3) % 7 ))
done
truncate -s 1200M "$DEMO/Videos/Coastline.mp4"
truncate -s 800M "$DEMO/Videos/Road trip.mkv"
touch "$DEMO/Pictures/"{harbour.jpg,lighthouse.png,dunes.jpg}
{ echo "#EXTM3U"; printf '%s\n' "$DEMO/Music/Night Drive/"0[1357]*; } > "$DEMO/Music/Playlists/Road trip.m3u8"
{ echo "#EXTM3U"; printf '%s\n' "$DEMO/Music/Night Drive/"0[2468]*; } > "$DEMO/Music/Playlists/Late night.m3u8"
{ echo "#EXTM3U"; echo "$DEMO/Videos/Coastline.mp4"; } > "$DEMO/Videos/Playlists/Coastline.m3u8"

# Screens as terminal output, then PNGs.
(cd "$ROOT" && HOME="$DEMO" XDG_CONFIG_HOME="$DEMO/.config" XDG_CACHE_HOME="$DEMO/.cache" \
    VK_README_DIR="$WORK/ans" cargo test -q readme_screens -- --ignored)
mkdir -p "$WORK/png" && (cd "$WORK" && npm init -y >/dev/null && npm i -s @xterm/xterm@5 >/dev/null)
NODE_PATH="$WORK/node_modules${NODE_PATH:+:$NODE_PATH}" node "$ROOT/packaging/screenshots/render.js" "$WORK/ans" "$WORK/png" 2
OUT="$ROOT/assets/screenshots"
mkdir -p "$OUT"
cp "$WORK"/png/{player,visualizer,browser,playlists,options}.png "$OUT/"
python3 - "$WORK/png" "$OUT/themes.png" <<'PY'
import sys
from PIL import Image
d, out = sys.argv[1:]
ims = [Image.open(f"{d}/theme-{n}.png") for n in ["entropy", "cobalt", "emerald", "amber", "amethyst", "mono"]]
w, h = ims[0].size; g = 24
sheet = Image.new("RGB", (w * 3 + g * 2, h * 2 + g), "#000")
for i, im in enumerate(ims):
    sheet.paste(im, ((i % 3) * (w + g), (i // 3) * (h + g)))
sheet.save(out, optimize=True)
PY
ls -l "$OUT"
