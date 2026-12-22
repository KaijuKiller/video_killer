#!/usr/bin/env python3
"""Draw video_killer's icons in the Entropy_OS OS10 style.

256-unit grid; tile = the Bright theme's bg; outline = Bright accent, 14 units,
miter joins, its shape naming the kind of thing (a screen for an app, a page
for a file); one glyph in Bright bright; at most two small details in fg.
No text, gradients or rounding. Icons always use the Bright values.

Writes:
  assets/icons/hicolor/scalable/apps/video_killer.svg
  assets/icons/hicolor/scalable/apps/video_killer_offline.svg
  assets/icons/hicolor/scalable/mimetypes/video_killer-playlist.svg
and the same three in each theme's Bright colours under
  assets/icons/themes/Entropy-<Theme>/scalable/...
for Entropy_OS icon themes (Entropy itself uses the hicolor copies).

Run from anywhere:  python3 packaging/icons/generate.py
"""

from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
OUT = ROOT / "assets" / "icons"

# Bright palettes: tile (bg), accent, bright. Details are fg.
THEMES = {
    "Entropy": ("#080404", "#e11622", "#ff4e4e"),
    "Cobalt": ("#00040e", "#2f6fe0", "#5aa0ff"),
    "Emerald": ("#000e04", "#16b85a", "#4ee08a"),
    "Amber": ("#0e0800", "#e8891a", "#ffb04e"),
    "Amethyst": ("#08000e", "#9a3ee6", "#c07cff"),
    "Mono": ("#0a0a0a", "#c8c8c8", "#ffffff"),
}
FG = "#ece2e2"


def screen(t, a):
    return (
        f'<rect width="256" height="256" fill="{t}"/>'
        f'<path d="M31 57h194v142h-194z" fill="{t}" stroke="{a}" stroke-width="14" stroke-linejoin="miter"/>'
    )


def app_icon(t, a, b):
    # A play button over the app's own seek bar (bar and knob are the two details).
    return (
        screen(t, a)
        + f'<path d="M106 84v66l54-33z" fill="{b}"/>'
        + f'<rect x="56" y="168" width="144" height="8" fill="{FG}"/>'
        + f'<rect x="132" y="162" width="14" height="20" fill="{FG}"/>'
    )


def offline_icon(t, a, b):
    # The app icon with a square badge; the dash means networking off.
    return (
        app_icon(t, a, b)
        + f'<rect x="168" y="160" width="62" height="62" fill="{t}" stroke="{a}" stroke-width="12"/>'
        + f'<rect x="183" y="186" width="32" height="10" fill="{FG}"/>'
    )


def playlist_icon(t, a, b):
    # A page (folded corner) with list lines and a play mark.
    return (
        f'<rect width="256" height="256" fill="{t}"/>'
        f'<path d="M55 31h104l42 42v152h-146z" fill="{t}" stroke="{a}" stroke-width="14" stroke-linejoin="miter"/>'
        f'<path d="M159 31v42h42" stroke="{a}" stroke-width="14" fill="none" stroke-linejoin="miter"/>'
        f'<rect x="84" y="104" width="88" height="12" fill="{b}"/>'
        f'<rect x="84" y="132" width="88" height="12" fill="{b}"/>'
        f'<rect x="84" y="160" width="52" height="12" fill="{b}"/>'
        f'<path d="M150 152v28l22-14z" fill="{FG}"/>'
    )


ICONS = {
    "apps/video_killer.svg": app_icon,
    "apps/video_killer_offline.svg": offline_icon,
    "mimetypes/video_killer-playlist.svg": playlist_icon,
}


def svg(body):
    return (
        '<svg xmlns="http://www.w3.org/2000/svg" width="256" height="256" viewBox="0 0 256 256">'
        + body
        + "</svg>\n"
    )


def main():
    for theme, colours in THEMES.items():
        base = OUT / "hicolor" / "scalable" if theme == "Entropy" else OUT / "themes" / f"Entropy-{theme}" / "scalable"
        for rel, draw in ICONS.items():
            path = base / rel
            path.parent.mkdir(parents=True, exist_ok=True)
            path.write_text(svg(draw(*colours)))
            print(path.relative_to(ROOT))


if __name__ == "__main__":
    main()
