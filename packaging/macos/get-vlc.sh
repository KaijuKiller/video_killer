#!/bin/sh
# Download the official VLC for macOS (universal) and place a private copy in
# the `vlc` folder next to video_killer. Your own /Applications/VLC.app (if
# any) is not touched.
set -e
VERSION=${VLC_VERSION:-3.0.21}
HERE=$(cd "$(dirname "$0")" && pwd)
DEST="$HERE/vlc/VLC.app"
if [ -d "$DEST" ]; then echo "VLC is already in $DEST"; exit 0; fi
TMP=$(mktemp -d)
echo "Downloading VLC $VERSION from videolan.org ..."
curl -fL -o "$TMP/vlc.dmg" "https://get.videolan.org/vlc/$VERSION/macosx/vlc-$VERSION-universal.dmg"
hdiutil attach -nobrowse -readonly -mountpoint "$TMP/mnt" "$TMP/vlc.dmg" >/dev/null
mkdir -p "$HERE/vlc"
cp -R "$TMP/mnt/VLC.app" "$DEST"
hdiutil detach "$TMP/mnt" >/dev/null
rm -rf "$TMP"
xattr -dr com.apple.quarantine "$DEST" 2>/dev/null || true
echo "Done: video_killer will use $DEST"
