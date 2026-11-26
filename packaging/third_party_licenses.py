#!/usr/bin/env python3
"""Write THIRD-PARTY-LICENSES.txt: the licenses of every Rust crate compiled
into the video_killer binaries (for all release targets), plus the Rust
standard library.

    python3 packaging/third_party_licenses.py [output-file]

Run from anywhere; needs cargo and the crates downloaded (cargo fetch).
Identical license texts are printed once, followed by the crates using them.
"""
import hashlib
import json
import os
import re
import subprocess
import sys

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
OUT = sys.argv[1] if len(sys.argv) > 1 else os.path.join(ROOT, "THIRD-PARTY-LICENSES.txt")
TARGETS = [
    "x86_64-unknown-linux-gnu",
    "aarch64-unknown-linux-gnu",
    "x86_64-pc-windows-gnu",
    "aarch64-apple-darwin",
    "x86_64-apple-darwin",
]
LICENSE_FILE = re.compile(r"^(licen[cs]e|copying|notice|unlicense|copyright)", re.I)


def run(*args):
    return subprocess.run(args, cwd=ROOT, check=True, capture_output=True, text=True).stdout


def shipped_crates():
    """(name, version) of crates linked into the binary on any release target."""
    found = set()
    for t in TARGETS:
        out = run("cargo", "tree", "--locked", "-e", "normal", "--all-features",
                  "--target", t, "--prefix", "none", "--format", "{p}")
        for line in out.splitlines():
            parts = line.replace(" (*)", "").split()
            if len(parts) >= 2 and parts[0] != "video_killer":
                found.add((parts[0], parts[1].lstrip("v")))
    return found


def license_files(pkg_dir):
    try:
        names = sorted(n for n in os.listdir(pkg_dir) if LICENSE_FILE.match(n))
    except OSError:
        return []
    return [os.path.join(pkg_dir, n) for n in names if os.path.isfile(os.path.join(pkg_dir, n))]


def read(path):
    with open(path, encoding="utf-8", errors="replace") as f:
        return f.read().replace("\r\n", "\n").strip("\n") + "\n"


def main():
    meta = json.loads(run("cargo", "metadata", "--locked", "--format-version", "1", "--all-features"))
    pkgs = {(p["name"], p["version"]): p for p in meta["packages"]}
    wanted = shipped_crates()
    missing = wanted - set(pkgs)
    if missing:
        sys.exit(f"crates not in cargo metadata: {sorted(missing)}")

    # A few crates ship without license files; use those of a crate from the
    # same repository (e.g. winapi-x86_64-pc-windows-gnu -> winapi).
    by_repo = {}
    for p in pkgs.values():
        files = license_files(os.path.dirname(p["manifest_path"]))
        if files and p.get("repository"):
            by_repo.setdefault(p["repository"].rstrip("/"), files)

    texts = {}  # hash -> (text, [crate labels])
    rows = []
    for name, version in sorted(wanted):
        p = pkgs[(name, version)]
        files = license_files(os.path.dirname(p["manifest_path"]))
        note = ""
        if not files:
            files = by_repo.get((p.get("repository") or "").rstrip("/"), [])
            note = " (license files taken from the same repository)"
        if not files:
            sys.exit(f"no license text found for {name} {version} ({p.get('license')})")
        rows.append((name, version, p.get("license") or p.get("license_file") or "see text", p.get("repository") or ""))
        for f in files:
            text = read(f)
            key = hashlib.sha256(re.sub(r"\s+", " ", text).strip().encode()).hexdigest()
            texts.setdefault(key, [text, []])[1].append(f"{name} {version}{note} [{os.path.basename(f)}]")

    version = next(p["version"] for p in meta["packages"] if p["name"] == "video_killer")
    w = []
    w.append(f"THIRD-PARTY SOFTWARE LICENSES - video_killer {version}\n")
    w.append("=" * 78 + "\n\n")
    w.append(
        "video_killer is licensed under MIT OR Apache-2.0 (see LICENSE-MIT and\n"
        "LICENSE-APACHE). Its binaries also contain the Rust standard library and\n"
        "the Rust crates listed below, under their own licenses, reproduced in full\n"
        "further down. The bundled VLC media player is NOT covered here: see\n"
        "THIRD-PARTY-NOTICES.md and the vlc/licenses folder of the release.\n\n"
    )
    w.append("Rust standard library - MIT OR Apache-2.0 - Copyright The Rust Project\n"
             "Contributors - https://github.com/rust-lang/rust (license texts below: the\n"
             "MIT and Apache-2.0 texts used by the crates are the same licenses).\n\n")
    w.append(f"{len(rows)} crates:\n\n")
    width = max(len(f"{n} {v}") for n, v, _, _ in rows)
    for n, v, lic, repo in rows:
        w.append(f"  {f'{n} {v}':<{width}}  {lic:<40}  {repo}\n")
    for i, (text, users) in enumerate(sorted(texts.values(), key=lambda t: t[1][0]), 1):
        w.append("\n" + "=" * 78 + "\n")
        w.append(f"License text {i}, used by:\n")
        for u in users:
            w.append(f"  - {u}\n")
        w.append("-" * 78 + "\n\n")
        w.append(text)
    with open(OUT, "w", encoding="utf-8") as f:
        f.write("".join(w))
    print(f"wrote {OUT}: {len(rows)} crates, {len(texts)} distinct license texts")


if __name__ == "__main__":
    main()
