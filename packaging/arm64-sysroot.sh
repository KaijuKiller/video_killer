#!/usr/bin/env bash
# Download Ubuntu 24.04 arm64 packages of VLC and everything it depends on and
# unpack them into a folder ("sysroot") that bundle-linux.sh can copy from:
#
#   packaging/arm64-sysroot.sh /tmp/arm64-root
#   ARCH=aarch64 SYSROOT=/tmp/arm64-root packaging/bundle-linux.sh
#
# Runs on an x86_64 Ubuntu/Debian machine. Nothing is installed on the system:
# a private apt configuration is used and packages are only unpacked.
set -euo pipefail

ROOT_DIR=${1:?usage: arm64-sysroot.sh <output-dir>}
MIRROR=${MIRROR:-http://ports.ubuntu.com/ubuntu-ports}
SUITE=${SUITE:-noble}
PKGS=${PKGS:-"vlc-bin vlc-plugin-base vlc-plugin-video-output libc6-dev"}

WORK=$(mktemp -d)
trap 'rm -rf "$WORK"' EXIT
mkdir -p "$WORK"/{etc/apt/sources.list.d,etc/apt/preferences.d,var/lib/apt/lists/partial,var/cache/apt/archives/partial,var/lib/dpkg}
touch "$WORK/var/lib/dpkg/status"
cat > "$WORK/etc/apt/sources.list" <<EOF
deb [arch=arm64 trusted=yes] $MIRROR $SUITE main universe
deb [arch=arm64 trusted=yes] $MIRROR $SUITE-updates main universe
deb [arch=arm64 trusted=yes] $MIRROR $SUITE-security main universe
EOF
APT_OPTS=(-o "Dir=$WORK" -o "Dir::State::status=$WORK/var/lib/dpkg/status"
          -o "APT::Architecture=arm64" -o "APT::Architectures=arm64"
          -o "Dir::Etc::TrustedParts=/etc/apt/trusted.gpg.d" -o "Debug::NoLocking=1")

apt-get "${APT_OPTS[@]}" update
# Full dependency closure of the packages, as apt would install it.
mapfile -t ALL < <(apt-get "${APT_OPTS[@]}" install --print-uris -y $PKGS 2>/dev/null | sed -n "s/^'\([^']*\)'.*/\1/p")
echo "downloading ${#ALL[@]} packages"
mkdir -p "$WORK/debs" "$ROOT_DIR"
(cd "$WORK/debs" && printf '%s\n' "${ALL[@]}" | xargs -n 16 -P 4 curl -fsSL --remote-name-all)
for deb in "$WORK"/debs/*.deb; do dpkg-deb -x "$deb" "$ROOT_DIR"; done
# Index for bundle-linux.sh (license compliance): which package each file
# came from, and each package's source package and version.
IDX="$ROOT_DIR/.vk-index"
mkdir -p "$IDX"
: > "$IDX/files.tsv"
: > "$IDX/packages.tsv"
for deb in "$WORK"/debs/*.deb; do
    pkg=$(dpkg-deb -f "$deb" Package)
    ver=$(dpkg-deb -f "$deb" Version)
    src=$(dpkg-deb -f "$deb" Source)
    srcname=${src%% *}
    srcver=$(printf '%s' "$src" | sed -n 's/.*(\(.*\)).*/\1/p')
    printf '%s\t%s\t%s\t%s\n' "$pkg" "$ver" "${srcname:-$pkg}" "${srcver:-$ver}" >> "$IDX/packages.tsv"
    # paths as "usr/lib/...": merged-/usr, like the sysroot after the step below
    dpkg-deb --fsys-tarfile "$deb" | tar -t | sed -e 's#^\./##' -e 's#^\(lib\|bin\|sbin\)/#usr/\1/#' |
        grep -v '/$' | sed "s#^#$pkg\t#" >> "$IDX/files.tsv"
done
# Merged-/usr layout like a real system (the dynamic loader is /lib/ld-linux-aarch64.so.1).
for d in lib bin sbin; do
    if [ -d "$ROOT_DIR/$d" ] && [ ! -L "$ROOT_DIR/$d" ]; then
        mkdir -p "$ROOT_DIR/usr/$d"
        cp -a "$ROOT_DIR/$d/." "$ROOT_DIR/usr/$d/"
        rm -rf "${ROOT_DIR:?}/$d"
    fi
    [ -e "$ROOT_DIR/$d" ] || ln -s "usr/$d" "$ROOT_DIR/$d"
done
echo "arm64 sysroot ready in $ROOT_DIR"
