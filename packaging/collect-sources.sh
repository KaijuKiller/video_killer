#!/usr/bin/env bash
# Download the complete corresponding source code of the bundled VLC and its
# libraries (GPL/LGPL compliance), as listed in the bundles' SOURCES.txt files,
# and pack it as one archive for publishing next to the release:
#
#   packaging/collect-sources.sh \
#       dist/linux-x86_64/video_killer/vlc/licenses/SOURCES.txt \
#       dist/linux-aarch64/video_killer/vlc/licenses/SOURCES.txt \
#       dist/video_killer-0.4.0-linux-third-party-sources.tar
#
# Give one SOURCES.txt per bundle, then the output file. Source packages are the
# same for every architecture, so each is stored once; every list is kept as
# SOURCES-<arch>.txt. Uses a private apt configuration (deb-src entries for
# Ubuntu 24.04 "noble"); nothing is installed or changed on the system.
set -euo pipefail

[ $# -ge 2 ] || { echo "usage: collect-sources.sh <SOURCES.txt>... <output.tar>" >&2; exit 2; }
OUT_TAR=${!#}
LISTS=("${@:1:$#-1}")
MIRROR=${MIRROR:-http://archive.ubuntu.com/ubuntu}
SECURITY=${SECURITY_MIRROR:-http://security.ubuntu.com/ubuntu}
SUITE=${SUITE:-noble}

WORK=$(mktemp -d)
trap 'rm -rf "$WORK"' EXIT
mkdir -p "$WORK"/{etc/apt/sources.list.d,etc/apt/preferences.d,var/lib/apt/lists/partial,var/cache/apt/archives/partial,var/lib/dpkg}
touch "$WORK/var/lib/dpkg/status"
cat > "$WORK/etc/apt/sources.list" <<EOF
deb-src [trusted=yes] $MIRROR $SUITE main restricted universe multiverse
deb-src [trusted=yes] $MIRROR $SUITE-updates main restricted universe multiverse
deb-src [trusted=yes] $SECURITY $SUITE-security main restricted universe multiverse
EOF
APT_OPTS=(-o "Dir=$WORK" -o "Dir::State::status=$WORK/var/lib/dpkg/status"
          -o "Dir::Etc::TrustedParts=/etc/apt/trusted.gpg.d" -o "Debug::NoLocking=1")
apt-get "${APT_OPTS[@]}" update >/dev/null

NAME=$(basename "$OUT_TAR" .tar)
DEST="$WORK/$NAME"
mkdir -p "$DEST"
# Each bundle's list, named after its architecture ("# Built from ... for x86_64.").
n=0
for list in "${LISTS[@]}"; do
    n=$((n + 1))
    arch=$(sed -n '1,5s/^# Built from .* for \([A-Za-z0-9_]*\)\.$/\1/p' "$list" | head -1)
    cp "$list" "$DEST/SOURCES-${arch:-$n}.txt"
done
# Optional download cache shared between runs (SRC_CACHE=/some/dir).
CACHE=${SRC_CACHE:-$WORK/cache}
mkdir -p "$CACHE"

# The Ubuntu archive only keeps the newest version of each package; older
# ones stay available forever on Launchpad.
fetch_launchpad() {
    local src=$1 ver=$2 nover=${2#*:}
    local base="https://launchpad.net/ubuntu/+archive/primary/+sourcefiles/$src/$ver"
    local dsc="${src}_${nover}.dsc"
    curl -fsSL -o "$CACHE/$dsc" "$base/$dsc" || return 1
    for f in $(awk '/^Files:/{f=1;next} /^[A-Za-z-]+:/{f=0} f && /^ / && NF==3 {print $3}' "$CACHE/$dsc"); do
        [ -s "$CACHE/$f" ] || curl -fsSL -o "$CACHE/$f" "$base/$f" || return 1
    done
}

# Files of a source package, from its .dsc.
dsc_files() {
    echo "$1"
    awk '/^Files:/{f=1;next} /^[A-Za-z-]+:/{f=0} f && /^ / && NF==3 {print $3}' "$CACHE/$1"
}

missing=()
total=0
declare -A seen=()
while read -r src ver _; do
    [[ -z "$src" || "$src" == \#* ]] && continue
    [ -n "${seen[$src=$ver]:-}" ] && continue
    seen[$src=$ver]=1
    total=$((total + 1))
    dsc="${src}_${ver#*:}.dsc"
    if [ ! -s "$CACHE/$dsc" ]; then
        (cd "$CACHE" && apt-get "${APT_OPTS[@]}" source --download-only "$src=$ver" >/dev/null 2>&1) ||
            fetch_launchpad "$src" "$ver" || { missing+=("$src $ver"); continue; }
    fi
    for f in $(dsc_files "$dsc"); do
        ln -f "$CACHE/$f" "$DEST/$f" 2>/dev/null || cp "$CACHE/$f" "$DEST/$f"
    done
done < <(cat "${LISTS[@]}")

cat > "$DEST/README.txt" <<EOF
Complete corresponding source code of the third-party software bundled in the
matching video_killer Linux release packages (VLC media player and the
libraries it uses), as Ubuntu 24.04 source packages: for each package an .dsc
file, the upstream .orig tarball(s) and the Ubuntu changes (.debian.tar / .diff).
One archive covers every architecture: the source packages are the same.

Unpack one with:   dpkg-source -x <package>_<version>.dsc
SOURCES-<arch>.txt lists, for each architecture's package, which source
packages it uses and which binary packages each one produced.
EOF
if [ ${#missing[@]} -gt 0 ]; then
    printf '%s\n' "${missing[@]}" > "$DEST/MISSING.txt"
    echo "WARNING: ${#missing[@]} of $total source packages could not be downloaded:" >&2
    printf '  %s\n' "${missing[@]}" >&2
fi
mkdir -p "$(dirname "$OUT_TAR")"
tar -C "$WORK" -cf "$OUT_TAR" "$NAME"
echo "== $OUT_TAR: $((total - ${#missing[@]}))/$total source packages, $(du -h "$OUT_TAR" | cut -f1)"
[ ${#missing[@]} -eq 0 ]
