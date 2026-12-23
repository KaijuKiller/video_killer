#!/usr/bin/env bash
# Build a self-contained Linux release of video_killer with a private VLC.
#
#   packaging/bundle-linux.sh
#       native build (x86_64 or aarch64), copying the VLC installed on this machine
#   ARCH=aarch64 SYSROOT=/path/to/arm64-root packaging/bundle-linux.sh
#       cross build for 64-bit ARM (Raspberry Pi 4/5) from an x86_64 machine,
#       copying VLC from an extracted arm64 package tree (see packaging/arm64-sysroot.sh)
#
# Output: dist/linux-<arch>/video_killer/ and dist/video_killer-<version>-linux-<arch>.tar.gz
#
# Needs cargo, patchelf and readelf; VLC 3.x on the build machine (native)
# or in the sysroot (cross). The result runs on Linux systems with the same
# or newer glibc, whether or not VLC is installed there.
#
# Layout:
#   video_killer/
#     video_killer               standard build
#     video_killer_offline       offline (network-isolated) build
#     vlc/bin/vlc                private VLC
#     vlc/lib/                   libvlc, libvlccore and every library they need
#     vlc/lib/vlc/plugins/       VLC plugins (+ plugins.dat cache)
#     vlc/lib/vlc/lua/           VLC lua scripts
#     vlc/share/vlc/             VLC data
#     vlc/licenses/              copyright files of everything bundled
set -euo pipefail

ROOT=$(cd "$(dirname "$0")/.." && pwd)
ARCH=${ARCH:-$(uname -m)}
SYSROOT=${SYSROOT:-}
case "$ARCH" in
    x86_64) TRIPLET=x86_64-linux-gnu; RUST_TARGET=x86_64-unknown-linux-gnu ;;
    aarch64) TRIPLET=aarch64-linux-gnu; RUST_TARGET=aarch64-unknown-linux-gnu ;;
    *) echo "unsupported ARCH $ARCH" >&2; exit 1 ;;
esac
DIST=$ROOT/dist
OUT=$DIST/linux-$ARCH/video_killer
B=$OUT/vlc
VERSION_APP=$(sed -n 's/^version = "\(.*\)"/\1/p' "$ROOT/Cargo.toml" | head -1)
TARBALL=$DIST/video_killer-$VERSION_APP-linux-$ARCH.tar.gz
command -v patchelf >/dev/null || { echo "patchelf is required" >&2; exit 1; }

if [ -n "$SYSROOT" ]; then
    VLC_BIN=$SYSROOT/usr/bin/vlc
    LIBDIR=$SYSROOT/usr/lib/$TRIPLET
else
    VLC_BIN=${VLC_BIN:-$(command -v vlc || true)}
    [ -x "$VLC_BIN" ] || { echo "VLC is not installed on this build machine" >&2; exit 1; }
    VLCCORE=$(ldd "$VLC_BIN" | awk '/libvlc.so/{print $3}' | xargs ldd | awk '/libvlccore.so/{print $3}')
    LIBDIR=$(dirname "$(readlink -f "$VLCCORE")")
fi
[ -d "$LIBDIR/vlc/plugins" ] || { echo "cannot find VLC plugins in $LIBDIR/vlc" >&2; exit 1; }
echo "Building for $ARCH using VLC from $LIBDIR"

# Libraries that must come from the host system: the C runtime, GPU drivers,
# the display server and audio stack, and font configuration. Everything else
# is bundled.
EXCLUDE='^(ld-linux.*|linux-vdso.*|libc\.so.*|libm\.so.*|libdl\.so.*|libpthread\.so.*|librt\.so.*|libresolv\.so.*|libutil\.so.*|libnsl\.so.*|libanl\.so.*|libmvec\.so.*|libBrokenLocale\.so.*|libstdc\+\+\.so.*|libgcc_s\.so.*|libGL\.so.*|libGLX.*|libGLdispatch.*|libOpenGL.*|libEGL.*|libGLESv.*|libgbm\.so.*|libdrm.*|libvulkan.*|libX11.*|libX11-xcb.*|libxcb.*|libXau.*|libXdmcp.*|libXext.*|libXrender.*|libXfixes.*|libXi\.so.*|libXinerama.*|libXrandr.*|libxshmfence.*|libxkbcommon.*|libwayland-.*|libasound\.so.*|libjack.*|libpipewire.*|libfontconfig.*|libfreetype.*|libexpat.*|libudev.*|libsystemd.*)$'

# Plugins that are not needed by video_killer or depend on a desktop toolkit
# or GPU-vendor libraries.
SKIP_PLUGIN_DIRS='gui|vdpau|vaapi'

echo "== building binaries"
cd "$ROOT"
if [ -n "$SYSROOT" ]; then
    export CARGO_TARGET_AARCH64_UNKNOWN_LINUX_GNU_LINKER=${CARGO_TARGET_AARCH64_UNKNOWN_LINUX_GNU_LINKER:-aarch64-linux-gnu-gcc}
    cargo build --release --locked --target "$RUST_TARGET"
    cargo build --release --locked --target "$RUST_TARGET" --features offline --target-dir target/offline
    APP=target/$RUST_TARGET/release/video_killer
    APP_OFF=target/offline/$RUST_TARGET/release/video_killer
else
    cargo build --release --locked
    cargo build --release --locked --features offline --target-dir target/offline
    APP=target/release/video_killer
    APP_OFF=target/offline/release/video_killer
fi

rm -rf "$OUT"
mkdir -p "$B/bin" "$B/lib/vlc" "$B/share" "$B/licenses"
# Every file copied from the distribution, for the license/source manifest.
ORIGINS="$DIST/linux-$ARCH/origins.txt"
: > "$ORIGINS"
cp "$APP" "$OUT/video_killer"
cp "$APP_OFF" "$OUT/video_killer_offline"
cp "$ROOT/README.md" "$ROOT/LICENSE-MIT" "$ROOT/LICENSE-APACHE" "$ROOT/THIRD-PARTY-NOTICES.md" "$OUT/"
python3 "$ROOT/packaging/third_party_licenses.py" "$OUT/THIRD-PARTY-LICENSES.txt"
# Desktop entries and icons, laid out as under /usr (share/applications, share/icons).
install -Dm644 "$ROOT/packaging/linux/video_killer.desktop" "$OUT/share/applications/video_killer.desktop"
install -Dm644 "$ROOT/packaging/linux/video_killer_offline.desktop" "$OUT/share/applications/video_killer_offline.desktop"
mkdir -p "$OUT/share/icons"
cp -a "$ROOT/assets/icons/hicolor" "$OUT/share/icons/"

echo "== copying VLC"
cp "$VLC_BIN" "$B/bin/vlc"
cp -L "$LIBDIR"/libvlc.so.5 "$LIBDIR"/libvlccore.so.9 "$B/lib/"
cp -a "$LIBDIR/vlc/plugins" "$LIBDIR/vlc/lua" "$B/lib/vlc/"
for f in "$LIBDIR"/vlc/libvlc_*.so.*; do
    [ -L "$f" ] && continue
    cp "$f" "$B/lib/vlc/"
done
(cd "$B/lib/vlc" && for f in libvlc_*.so.*.*.*; do
    [ -e "$f" ] || continue
    soname=$(patchelf --print-soname "$f"); [ "$soname" = "$f" ] || mv "$f" "$soname"
done)
for d in $(ls "$B/lib/vlc/plugins" | grep -E "^($SKIP_PLUGIN_DIRS)$" || true); do rm -rf "$B/lib/vlc/plugins/$d"; done
find "$B/lib/vlc/plugins" -name '*vdpau*' -delete
rm -f "$B/lib/vlc/plugins/plugins.dat"
[ -d "$SYSROOT/usr/share/vlc" ] && cp -a "$SYSROOT/usr/share/vlc" "$B/share/"

echo "== resolving shared libraries"
elfs() { find "$B/bin" "$B/lib" -type f \( -name '*.so*' -o -path "$B/bin/*" \); }
if [ -z "$SYSROOT" ]; then
    export LD_LIBRARY_PATH="$B/lib:$B/lib/vlc"
    deps() { elfs | xargs ldd 2>/dev/null | awk '/=> \//{print $1, $3}' | sort -u; }
else
    # No ldd for a foreign architecture: follow DT_NEEDED with readelf.
    SEARCH="$SYSROOT/usr/lib/$TRIPLET $SYSROOT/lib/$TRIPLET $SYSROOT/usr/lib/$TRIPLET/pulseaudio $SYSROOT/usr/lib $SYSROOT/lib"
    deps() {
        elfs | while read -r f; do readelf -d "$f" 2>/dev/null | sed -n 's/.*(NEEDED).*\[\(.*\)\]/\1/p'; done | sort -u |
        while read -r name; do
            for d in $SEARCH; do
                if [ -e "$d/$name" ]; then echo "$name $d/$name"; break; fi
            done
        done
    }
fi
for pass in 1 2 3 4 5 6; do
    added=0
    while read -r name path; do
        [ -n "$path" ] || continue
        [[ "$name" =~ $EXCLUDE ]] && continue
        { [ -e "$B/lib/$name" ] || [ -e "$B/lib/vlc/$name" ]; } && continue
        cp -L "$path" "$B/lib/$name"
        echo "$path" >> "$ORIGINS"
        added=$((added + 1))
    done < <(deps)
    echo "   pass $pass: added $added libraries"
    [ "$added" -eq 0 ] && break
done

echo "== making the bundle relocatable"
# Plugins pointed at the system VLC directory; point them inside the bundle.
find "$B/lib/vlc/plugins" -name '*.so' | while read -r f; do
    if patchelf --print-rpath "$f" | grep -q .; then
        patchelf --set-rpath '$ORIGIN/../..' "$f"
    fi
done
patchelf --set-rpath '$ORIGIN/../lib' "$B/bin/vlc"

echo "== plugin cache"
CACHEGEN="$LIBDIR/vlc/vlc-cache-gen"
if [ -z "$SYSROOT" ] && [ -x "$CACHEGEN" ]; then
    "$CACHEGEN" "$B/lib/vlc/plugins" || echo "   (cache generation failed; VLC will scan plugins at startup)"
elif [ -n "$SYSROOT" ] && command -v "qemu-$ARCH-static" >/dev/null; then
    LD_LIBRARY_PATH="$B/lib:$B/lib/vlc" "qemu-$ARCH-static" -L "$SYSROOT" "$CACHEGEN" "$B/lib/vlc/plugins" ||
        echo "   (cache generation failed; VLC will scan plugins at startup)"
else
    echo "   (skipped; VLC will scan plugins at first start)"
fi

echo "== licenses and source manifest"
# The files that came from the distribution, by where they were copied from.
{
    echo "$VLC_BIN"
    readlink -f "$LIBDIR/libvlc.so.5"
    readlink -f "$LIBDIR/libvlccore.so.9"
    (cd "$B/lib/vlc/plugins" && find . -type f ! -name plugins.dat) | sed "s#^\.#$LIBDIR/vlc/plugins#"
    (cd "$B/lib/vlc/lua" && find . -type f) | sed "s#^\.#$LIBDIR/vlc/lua#"
    for f in "$B"/lib/vlc/libvlc_*.so.*; do echo "$LIBDIR/vlc/$(basename "$f")"; done
    [ -d "$B/share/vlc" ] && (cd "$B/share/vlc" && find . -type f) | sed "s#^\.#$SYSROOT/usr/share/vlc#"
} >> "$ORIGINS"
if [ -n "$SYSROOT" ]; then
    python3 "$ROOT/packaging/bundle_sources.py" cross "$ORIGINS" "$B/licenses" "$SYSROOT" "$ARCH"
else
    python3 "$ROOT/packaging/bundle_sources.py" native "$ORIGINS" "$B/licenses"
fi
cat > "$B/licenses/README" <<EOF
This folder contains VLC media player (https://www.videolan.org/vlc/) and the
libraries it depends on, copied unmodified from Ubuntu 24.04 ($ARCH) binary
packages; only their library search paths (RUNPATH) were adjusted so they load
from this folder. VLC is free software, licensed under the GNU GPL v2 or later,
with libVLC under the GNU LGPL v2.1 or later; the libraries are under their own
free licenses.

  *.copyright       copyright and license file of each package bundled
  common-licenses/  full texts of the licenses those files refer to
                    (GPL-2, GPL-3, LGPL-2.1, Apache-2.0, ...)
  SOURCES.txt       the exact source packages (name and version) of everything
                    bundled here

Source code: the complete corresponding source code of all of the above is
published next to this release, as
  video_killer-$VERSION_APP-linux-third-party-sources.tar
on the project's GitHub Releases page (one archive for every Linux package;
this package's list is SOURCES-$ARCH.txt in it). It can also be rebuilt from
SOURCES.txt with packaging/collect-sources.sh in the video_killer source code.

video_killer is not affiliated with or endorsed by VideoLAN. VLC is a trademark
of VideoLAN.
EOF
{ strings "$B/lib/libvlccore.so.9" | grep -m1 -E '^3\.[0-9]+\.[0-9]+ [A-Z][a-z]+' || echo "VLC 3"; } > "$B/VERSION"

echo "== checking that everything resolves"
if [ -z "$SYSROOT" ]; then
    missing=$(elfs | xargs ldd 2>/dev/null | grep "not found" | sort -u || true)
else
    missing=$(elfs | while read -r f; do readelf -d "$f" 2>/dev/null | sed -n 's/.*(NEEDED).*\[\(.*\)\]/\1/p'; done | sort -u |
        while read -r name; do
            [[ "$name" =~ $EXCLUDE ]] && continue
            [ -e "$B/lib/$name" ] || [ -e "$B/lib/vlc/$name" ] || echo "$name not found"
        done)
fi
if [ -n "$missing" ]; then echo "$missing"; echo "WARNING: unresolved libraries above"; fi

(cd "$DIST/linux-$ARCH" && tar -czf "$TARBALL" video_killer)
echo "== done: $OUT ($(du -sh "$OUT" | cut -f1)), $TARBALL ($(du -sh "$TARBALL" | cut -f1))"
