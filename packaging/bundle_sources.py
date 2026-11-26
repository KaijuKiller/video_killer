#!/usr/bin/env python3
"""License compliance for the bundled VLC (used by bundle-linux.sh).

Given the list of files copied into the bundle, find the distribution packages
they came from, copy each package's copyright file into the bundle's licenses
folder, and write SOURCES.txt: the exact source packages (name and version)
needed to rebuild everything bundled. packaging/collect-sources.sh downloads
them for publishing next to the release.

    bundle_sources.py native <origins.txt> <licenses-dir>
    bundle_sources.py cross  <origins.txt> <licenses-dir> <sysroot> <arch>
"""
import os
import shutil
import subprocess
import sys


def norm(rel):
    """Path relative to the root, merged-/usr style."""
    rel = os.path.normpath(rel).lstrip("/")
    for d in ("lib/", "bin/", "sbin/"):
        if rel.startswith(d):
            return "usr/" + rel
    return rel


def resolve(path, root):
    """Follow symlinks, treating absolute targets as relative to `root`."""
    for _ in range(40):
        if not os.path.islink(path):
            break
        t = os.readlink(path)
        path = os.path.join(root, t.lstrip("/")) if os.path.isabs(t) else os.path.normpath(
            os.path.join(os.path.dirname(path), t))
    return path


def native(origins):
    """Map host files to Debian/Ubuntu packages with dpkg."""
    want = {}
    for p in origins:
        real = os.path.realpath(p)
        cands = {p, real}
        for c in list(cands):
            if c.startswith("/usr/"):
                cands.add(c[4:])  # packages that still ship /lib/...
        want[p] = cands
    allp = sorted({c for cs in want.values() for c in cs})
    owner = {}
    for i in range(0, len(allp), 200):
        r = subprocess.run(["dpkg", "-S", *allp[i:i + 200]], capture_output=True, text=True)
        for line in r.stdout.splitlines():
            pkgs, _, path = line.partition(": ")
            if path and "diversion" not in pkgs:
                owner[path.strip()] = [x.strip().split(":")[0] for x in pkgs.split(",")]
    file_pkg = {}
    for p, cands in want.items():
        for c in cands:
            if c in owner:
                file_pkg[p] = owner[c]
                break
    pkgs = sorted({x for v in file_pkg.values() for x in v})
    info = {}
    if pkgs:
        out = subprocess.run(
            ["dpkg-query", "-W", "-f", "${Package}\t${Version}\t${source:Package}\t${source:Version}\n", *pkgs],
            capture_output=True, text=True).stdout
        for line in out.splitlines():
            pkg, ver, src, srcver = line.split("\t")
            info[pkg] = (ver, src or pkg, srcver or ver)
    copyright = {p: os.path.realpath(f"/usr/share/doc/{p}/copyright") for p in pkgs}
    return file_pkg, info, copyright


def cross(origins, sysroot):
    """Map files of an extracted package tree using the index written by arm64-sysroot.sh."""
    idx = os.path.join(sysroot, ".vk-index")
    owner = {}
    with open(os.path.join(idx, "files.tsv"), encoding="utf-8", errors="replace") as f:
        for line in f:
            pkg, _, path = line.rstrip("\n").partition("\t")
            owner.setdefault(norm(path), []).append(pkg)
    info = {}
    with open(os.path.join(idx, "packages.tsv")) as f:
        for line in f:
            pkg, ver, src, srcver = line.rstrip("\n").split("\t")
            info[pkg] = (ver, src, srcver)
    file_pkg = {}
    for p in origins:
        for c in (p, resolve(p, sysroot)):
            rel = norm(os.path.relpath(c, sysroot))
            if rel in owner:
                file_pkg[p] = owner[rel]
                break
    pkgs = sorted({x for v in file_pkg.values() for x in v})
    copyright = {p: resolve(os.path.join(sysroot, f"usr/share/doc/{p}/copyright"), sysroot) for p in pkgs}
    return file_pkg, info, copyright


def main():
    mode, origins_file, outdir = sys.argv[1:4]
    origins = sorted({l.strip() for l in open(origins_file) if l.strip()})
    if mode == "native":
        file_pkg, info, copyright = native(origins)
        arch, release = os.uname().machine, distro()
    else:
        sysroot, arch = sys.argv[4], sys.argv[5]
        file_pkg, info, copyright = cross(origins, sysroot)
        release = "Ubuntu 24.04 LTS (noble)"

    unresolved = [p for p in origins if p not in file_pkg]
    os.makedirs(outdir, exist_ok=True)
    copied = 0
    for pkg, src in copyright.items():
        if os.path.isfile(src):
            shutil.copyfile(src, os.path.join(outdir, f"{pkg}.copyright"))
            copied += 1

    # Full texts of the licenses the copyright files refer to
    # (/usr/share/common-licenses does not exist on non-Debian systems).
    common = os.path.join(outdir, "common-licenses")
    os.makedirs(common, exist_ok=True)
    for name in sorted(os.listdir("/usr/share/common-licenses")):
        src = os.path.realpath(os.path.join("/usr/share/common-licenses", name))
        if os.path.isfile(src):
            shutil.copyfile(src, os.path.join(common, name))

    sources = {}
    for pkg in sorted({x for v in file_pkg.values() for x in v}):
        ver, src, srcver = info.get(pkg, ("?", pkg, "?"))
        sources.setdefault((src, srcver), []).append(f"{pkg} {ver}")
    with open(os.path.join(outdir, "SOURCES.txt"), "w") as f:
        f.write(f"# Source packages of everything in this vlc/ folder\n"
                f"# Built from {release} packages for {arch}.\n"
                f"# Format: <source-package> <version>   # binary packages bundled\n"
                f"# Download them all with packaging/collect-sources.sh (in the video_killer\n"
                f"# source code), or from https://launchpad.net/ubuntu/+source/<name>/<version>\n")
        for (src, srcver), bins in sorted(sources.items()):
            f.write(f"{src} {srcver}   # {', '.join(bins)}\n")
    print(f"   {len(file_pkg)}/{len(origins)} files traced to {len(info and copyright)} packages, "
          f"{len(sources)} source packages, {copied} copyright files")
    if unresolved:
        print(f"   WARNING: {len(unresolved)} bundled files not traced to a package:")
        for p in unresolved[:20]:
            print(f"     {p}")
        sys.exit(1)


def distro():
    try:
        with open("/etc/os-release") as f:
            kv = dict(l.rstrip("\n").split("=", 1) for l in f if "=" in l)
        return kv.get("PRETTY_NAME", "?").strip('"')
    except OSError:
        return "?"


if __name__ == "__main__":
    main()
