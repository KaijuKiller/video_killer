#!/usr/bin/env bash
# Build the Windows release on Linux: cross-compile with MinGW-w64, add the
# licenses, make the portable zip and the NSIS installer.
#
#   packaging/windows/build-windows.sh                 VLC is downloaded by setup.exe / get-vlc.cmd
#   BUNDLE_VLC=1 packaging/windows/build-windows.sh    include the official portable VLC
#
# Needs: cargo with target x86_64-pc-windows-gnu, x86_64-w64-mingw32-gcc,
# makensis, python3, curl (for BUNDLE_VLC). Output in dist/.
set -euo pipefail

ROOT=$(cd "$(dirname "$0")/../.." && pwd)
VERSION=$(sed -n 's/^version = "\(.*\)"/\1/p' "$ROOT/Cargo.toml" | head -1)
VLC_VERSION=${VLC_VERSION:-3.0.21}
TARGET=x86_64-pc-windows-gnu
DIST=$ROOT/dist
OUT=$DIST/windows/video_killer
NAME=video_killer-$VERSION-windows-x86_64

cd "$ROOT"
export CARGO_TARGET_X86_64_PC_WINDOWS_GNU_LINKER=${CARGO_TARGET_X86_64_PC_WINDOWS_GNU_LINKER:-x86_64-w64-mingw32-gcc}
cargo build --release --locked --target $TARGET
cargo build --release --locked --target $TARGET --features offline --target-dir target/offline

rm -rf "$DIST/windows"
mkdir -p "$OUT/licenses"
cp "target/$TARGET/release/video_killer.exe" "$OUT/video_killer.exe"
cp "target/offline/$TARGET/release/video_killer.exe" "$OUT/video_killer_offline.exe"
cp README.md LICENSE-MIT LICENSE-APACHE THIRD-PARTY-NOTICES.md "$OUT/"
cp packaging/windows/get-vlc.ps1 packaging/windows/get-vlc.cmd "$OUT/"
cp packaging/windows/licenses/* "$OUT/licenses/"
python3 packaging/third_party_licenses.py "$OUT/THIRD-PARTY-LICENSES.txt"

if [ "${BUNDLE_VLC:-0}" = 1 ]; then
    tmp=$(mktemp -d)
    curl -fL -o "$tmp/vlc.zip" "https://get.videolan.org/vlc/$VLC_VERSION/win64/vlc-$VLC_VERSION-win64.zip"
    python3 -c "import sys,zipfile; zipfile.ZipFile(sys.argv[1]).extractall(sys.argv[2])" "$tmp/vlc.zip" "$tmp/x"
    mv "$tmp/x/vlc-$VLC_VERSION" "$OUT/vlc"
    rm -rf "$tmp"
fi

(cd "$DIST/windows" && rm -f "../$NAME-portable.zip" && python3 - "../$NAME-portable.zip" <<'PY'
import os, sys, zipfile
with zipfile.ZipFile(sys.argv[1], "w", zipfile.ZIP_DEFLATED) as z:
    for dp, _, fns in os.walk("video_killer"):
        for f in fns:
            z.write(os.path.join(dp, f))
PY
)
makensis -V2 -DVERSION="$VERSION" -DVLC_VERSION="$VLC_VERSION" -DSRC="$OUT" \
    -DOUT="$DIST/$NAME-setup.exe" packaging/windows/installer.nsi
echo "== done: $DIST/$NAME-portable.zip, $DIST/$NAME-setup.exe"
