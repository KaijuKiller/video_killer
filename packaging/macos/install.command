#!/bin/sh
# Installer for video_killer on macOS. Double-click in Finder (or run in
# Terminal). Installs into /Applications/video_killer, adds the commands
# `video_killer` and `video_killer_offline` to /usr/local/bin, and downloads a
# private VLC if the folder does not contain one yet.
set -e
HERE=$(cd "$(dirname "$0")" && pwd)
TARGET=/Applications/video_killer

echo "Installing video_killer into $TARGET (you may be asked for your password)"
sudo mkdir -p "$TARGET"
sudo cp -R "$HERE/." "$TARGET/"
sudo xattr -dr com.apple.quarantine "$TARGET" 2>/dev/null || true
sudo mkdir -p /usr/local/bin
sudo ln -sf "$TARGET/video_killer" /usr/local/bin/video_killer
sudo ln -sf "$TARGET/video_killer_offline" /usr/local/bin/video_killer_offline

if [ ! -d "$TARGET/vlc/VLC.app" ]; then
    if [ -d /Applications/VLC.app ]; then
        echo "Using your installed /Applications/VLC.app"
    else
        sudo sh "$TARGET/get-vlc.sh" || echo "VLC download failed; install VLC from videolan.org later."
    fi
fi
echo
echo "Done. Open Terminal and run: video_killer"
echo "To uninstall: sudo rm -rf $TARGET /usr/local/bin/video_killer /usr/local/bin/video_killer_offline"
