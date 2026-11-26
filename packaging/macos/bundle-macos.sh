#!/usr/bin/env bash
# Build the macOS release on a Mac: universal (Apple Silicon + Intel) binaries,
# a private copy of VLC.app, a portable .tar.gz and an installer .pkg.
#
#   packaging/macos/bundle-macos.sh
#
# Needs: Rust with targets aarch64-apple-darwin and x86_64-apple-darwin,
# Xcode command line tools (lipo, hdiutil, pkgbuild) and internet access
# (downloads VLC from videolan.org). Set VLC_APP=/Applications/VLC.app to
# copy an already installed VLC instead of downloading.
set -euo pipefail

ROOT=$(cd "$(dirname "$0")/../.." && pwd)
DIST=$ROOT/dist
OUT=$DIST/video_killer
VLC_VERSION=${VLC_VERSION:-3.0.21}
VERSION=$(sed -n 's/^version = "\(.*\)"/\1/p' "$ROOT/Cargo.toml" | head -1)
NAME=video_killer-$VERSION-macos-universal

cd "$ROOT"
for t in aarch64-apple-darwin x86_64-apple-darwin; do
    cargo build --release --locked --target "$t"
    cargo build --release --locked --target "$t" --features offline --target-dir target/offline
done

rm -rf "$OUT" && mkdir -p "$OUT/vlc"
lipo -create -output "$OUT/video_killer" \
    target/aarch64-apple-darwin/release/video_killer target/x86_64-apple-darwin/release/video_killer
lipo -create -output "$OUT/video_killer_offline" \
    target/offline/aarch64-apple-darwin/release/video_killer target/offline/x86_64-apple-darwin/release/video_killer
codesign --force -s - "$OUT/video_killer" "$OUT/video_killer_offline"
cp README.md LICENSE-MIT LICENSE-APACHE THIRD-PARTY-NOTICES.md packaging/macos/get-vlc.sh packaging/macos/install.command "$OUT/"
python3 packaging/third_party_licenses.py "$OUT/THIRD-PARTY-LICENSES.txt"
chmod +x "$OUT/get-vlc.sh" "$OUT/install.command"

if [ -n "${VLC_APP:-}" ]; then
    cp -R "$VLC_APP" "$OUT/vlc/VLC.app"
else
    dmg=$DIST/vlc.dmg
    curl -fL -o "$dmg" "https://get.videolan.org/vlc/$VLC_VERSION/macosx/vlc-$VLC_VERSION-universal.dmg"
    mnt=$(mktemp -d)
    hdiutil attach -nobrowse -readonly -mountpoint "$mnt" "$dmg"
    cp -R "$mnt/VLC.app" "$OUT/vlc/VLC.app"
    hdiutil detach "$mnt"
    rm -f "$dmg"
fi

# Portable: unpack anywhere and run ./video_killer from Terminal.
(cd "$DIST" && tar -czf "$NAME.tar.gz" video_killer)

# Installer: /Applications/video_killer + commands in /usr/local/bin.
pkgroot=$(mktemp -d)
scripts=$(mktemp -d)
mkdir -p "$pkgroot/Applications"
cp -R "$OUT" "$pkgroot/Applications/video_killer"
cat > "$scripts/postinstall" <<'EOF'
#!/bin/sh
mkdir -p /usr/local/bin
ln -sf /Applications/video_killer/video_killer /usr/local/bin/video_killer
ln -sf /Applications/video_killer/video_killer_offline /usr/local/bin/video_killer_offline
xattr -dr com.apple.quarantine /Applications/video_killer 2>/dev/null || true
exit 0
EOF
chmod +x "$scripts/postinstall"
pkgbuild --root "$pkgroot" --scripts "$scripts" --identifier org.video-killer.pkg \
    --version "$VERSION" --install-location / "$DIST/$NAME.pkg"
echo "done: $DIST/$NAME.tar.gz and $DIST/$NAME.pkg"
