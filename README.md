# video_killer

A stripped-down media browser for the terminal, in red and black (or one of five other themes), with an audio player and visualizer. It is written in Rust with
[ratatui](https://ratatui.rs) (its only direct dependency) and uses
[VLC](https://www.videolan.org/vlc/) for all playback and decoding. Release packages
include their own copy of VLC, so nothing else needs to be installed.

![The music player: big time digits, spectrum, equalizer, visualizer and playlist](assets/screenshots/player.png)

- **Home**: numbered places (Videos, Music, Pictures, Files, Playlists, Now playing) with a
  preview of each, under the video_killer logo. The Options button sits top right; `F2`
  opens a menu with everything else.
- **Look**: themes Entropy (red and black, the default), Cobalt, Emerald, Amber, Amethyst
  and Mono, each in a calm or a Bright variant, and six logo styles. On Entropy_OS the
  System theme follows the desktop's palette. Motion can be turned off.
- **Mouse**: click to select, double-click to open, the wheel scrolls; the seek bar and
  transport buttons are clickable.
- **Browser**: file list with type icons and sizes. The preview pane shows a thumbnail for
  videos and pictures, and an info pane shows type, size, format and date.
- **Audio** plays inside the terminal in a stack UI:
  - **Main window**: big time digits, a spectrum analyzer, a scrolling title, bitrate,
    volume, a seek bar and transport buttons.
  - **Equalizer**: preamp plus 10 bands (60 Hz – 16 kHz). It drives VLC's real equalizer
    live, and shows a response curve and presets.
  - **Visualizer**: ten styles you cycle with `w` / `W`: Waveform (whole-track overview plus
    scope), Spectrum, Mirror, Spectrogram, Oscilloscope, Radar, VU meters (stereo), Fire,
    Starfield and Tunnel. `f` makes it fill the terminal; a status line appears for a few
    seconds after a key press. The style you pick is remembered.
  - **Playlist**: the playlist or folder being played. Tracks follow each other in the same
    VLC process, without a restart between them.
- **Playlists**: music and video playlists, kept separate, saved as standard `.m3u8` files in
  `~/Music/Playlists` and `~/Videos/Playlists`, so VLC and other players can open them too.
  - In the browser, `a` adds a file, a whole folder (with its sub-folders) or a playlist file
    to a new or existing playlist. `p` plays a whole folder straight away.
  - The Playlists screen lets you play, create, rename, delete and reorder playlists, and
    remove items.
  - **Shuffle** plays every item once in random order before any repeats. **Repeat** is
    off, all or one. Music and video each keep their own setting.
  - `.m3u`, `.m3u8` and `.pls` files open from the browser or the command line.
- **Video** in Kitty and Ghostty plays inside the terminal, with the app's own controls
  under the picture. They slide away after "Hide controls after" (Off, 2, 3, 5 or 10 s)
  and come back on any key or mouse movement. `f` switches to VLC's fullscreen window
  and `f` or `Esc` there comes back, at the same position. Turn it off in Options →
  "Video in Kitty / Ghostty". It needs the terminal on the same computer (not over SSH)
  and doesn't work inside tmux.
- In other terminals, **video** opens fullscreen in a VLC window with an auto-hiding progress bar below the
  picture; any key brings the bar back. `f` toggles fullscreen and `Esc` leaves it,
  without restarting the video. Video playlists play in a single window.
  - **Experimental:** Options → "Video inside terminal, X11 (beta)" draws the video inside the
    terminal window instead, with the app's own controls under the picture. They slide
    away after "Hide controls after" (Off, 2, 3, 5 or 10 s) and come back on any key or
    mouse movement. It only works
    in an X11 session, in terminals that set `WINDOWID` (xterm, urxvt, alacritty, kitty, st,
    WezTerm). It is unavailable on Wayland desktops, macOS and Windows. In this mode `f`
    switches to VLC's fullscreen window, which restarts the player at the same position.
- **Options**: fullscreen start, playing inside the terminal, video output, bar placement
  and timeout, thumbnail mode, hidden files, seek step, volume, folders and the VLC path.
  They are saved to `~/.config/video_killer/config`.

## Screenshots

| | |
|---|---|
| ![Browser: places, a folder of films and the preview pane](assets/screenshots/browser.png) | ![Fullscreen visualizer, Mirror style](assets/screenshots/visualizer.png) |
| **Browser** with places, sizes and a preview pane | **Visualizer** filling the terminal (`f`), one of ten styles |
| ![Playlists screen with music and video tabs](assets/screenshots/playlists.png) | ![Options, Appearance page with the logo preview](assets/screenshots/options.png) |
| **Playlists**, saved as standard `.m3u8` files | **Options**: theme, Bright, logo style, motion and more |

![The home screen in the six themes, each with a different logo style](assets/screenshots/themes.png)

*The six themes (Bright variant), each shown with a different logo style: Entropy, Cobalt,
Emerald / Amber, Amethyst, Mono.*

## Downloads

Get them from the [Releases page](https://github.com/KaijuKiller/video_killer/releases).
`<version>` is the release number, for example `0.4.0`.

| Platform | Portable (run from any folder) | Installable |
|---|---|---|
| Linux x86_64 / Arch | `video_killer-<version>-linux-x86_64.tar.gz` (VLC included) | `video-killer-bin-<version>-1-x86_64.pkg.tar.zst` → `sudo pacman -U <file>` |
| Raspberry Pi 4/5, Arch Linux ARM (aarch64) | `video_killer-<version>-linux-aarch64.tar.gz` (VLC included) | `video-killer-bin-<version>-1-aarch64.pkg.tar.zst` → `sudo pacman -U <file>` |
| Windows 10/11 x64 | `video_killer-<version>-windows-x86_64-portable.zip` (if it has no `vlc` folder, run `get-vlc.cmd` once) | `video_killer-<version>-windows-x86_64-setup.zip`: run the `setup.exe` inside (downloads VLC during setup if not included) |
| macOS 11+ (Apple Silicon and Intel) | `video_killer-<version>-macos-universal.tar.gz` (if it has no `vlc` folder, run `./get-vlc.sh` once) | `video_killer-<version>-macos-universal.pkg`, or `install.command` from the tarball |

On Nix or NixOS, `nix run github:KaijuKiller/video_killer` runs it with nixpkgs' VLC
(`nix profile install github:KaijuKiller/video_killer` to install it).

`SHA256SUMS` lists the checksums of every file. The `*-linux-third-party-sources.tar` and
`vlc-*.tar.xz` files are the source code of the bundled VLC (see [License](#license)); you
don't need them to use the app.

The Arch packages install into `/opt/video_killer` and add `video_killer` and
`video_killer_offline` to your PATH. They don't depend on or conflict with Arch's `vlc`
package. Remove them with `sudo pacman -R video-killer-bin`. To upgrade, `sudo pacman -U`
the newer file.

The macOS binaries are not notarized, so the first time macOS may say the app "cannot
be verified". The installers clear that flag; for the portable version, run
`xattr -dr com.apple.quarantine video_killer` in Terminal.

## Run (Linux)

```bash
tar xzf video_killer-<version>-linux-x86_64.tar.gz
cd video_killer
./video_killer                # home screen
./video_killer ~/Music        # open a folder
./video_killer song.flac      # play a file directly
./video_killer mix.m3u8       # play a playlist
./video_killer_offline        # same, with VLC cut off from the network
```

Keep the `vlc/` folder next to the executables. You can move the whole
`video_killer` folder anywhere.

**Bundled VLC and an installed VLC don't conflict.**
- The bundled VLC loads only its own libraries and plugins. Its library path is set
  only for the VLC processes video_killer starts, never system-wide.
- video_killer's VLC never reads or writes your own VLC settings (`--ignore-config`).
- Its Lua control script and VLC user data live in `~/.local/share/video_killer/vlc-home`,
  not in your `~/.local/share/vlc`.
- Nothing is installed or registered on the system.

Which VLC is used: the VLC path in Options if set, otherwise the bundled `vlc/` folder,
otherwise a system-wide VLC. Options → VLC executable shows which one is active. On
Windows and macOS the app looks for `vlc\vlc.exe` or `vlc/VLC.app` next to it; the portable
packages contain one, and `get-vlc.cmd` / `get-vlc.sh` can download it again if removed.

**Requirements:** 64-bit Linux with glibc 2.39 or newer (Ubuntu 24.04+, Debian 13+,
Fedora 40+, Arch and similar), and a normal desktop for video (X11 or Wayland via
XWayland, PulseAudio/PipeWire or ALSA). Graphics drivers, the display server and fonts
come from your system. VLC refuses to run as root, so run video_killer as a normal user.

### Troubleshooting

**"Permission denied (os error 13)" when opening a file:** the system refused to start
VLC. The app repairs this automatically and shows what it did at the bottom of the screen:
- If `vlc/bin/vlc` lost its executable permission (some archive tools, USB sticks or
  network shares do this), the permission is restored.
- `video_killer_offline` only: if the system blocks the network sandbox (for example
  AppArmor on Ubuntu 24.04+), VLC is started without it and the badge changes to **OFFLINE\***.
- If the folder is on a drive that can't run programs (mounted `noexec`), the bundled VLC
  is copied once to `~/.local/share/video_killer/runtime/` and runs from there.
- A VLC path in Options that isn't a program is ignored.

If it still fails, move the `video_killer` folder into your home folder, or run
`chmod +x video_killer/vlc/bin/vlc`.

Set `VIDEO_KILLER_VLC_ARGS` to pass extra options to VLC, for example
`VIDEO_KILLER_VLC_ARGS=--aout=alsa ./video_killer` if PulseAudio isn't available.

## Offline variant

`video_killer_offline` is the same app built with VLC's networking locked out.
VLC itself is unchanged: video, audio, the EQ, visualizers and thumbnails all work
the same with local files.

What it does (see `src/offline.rs`):

- **OS sandbox for every VLC process.** This covers the player, the audio analyser and the
  thumbnail grabber.
  - **Linux:** each VLC starts in its own unprivileged network namespace, so it has
    no network interfaces at all. Local files, PulseAudio/PipeWire, X11 and Wayland
    keep working because they use local socket files. No root is needed.
  - **macOS:** VLC runs under `sandbox-exec` with a profile that denies all IP traffic.
- **VLC options**: no metadata or album art lookups, and no extra interfaces, service
  discovery (UPnP, SAP and similar) or stream output, even if your `vlcrc` enables them.
  Media is passed as `file://` URLs.
- The header shows an **OFFLINE** badge, and Options → Network shows how it is enforced.
  If the kernel blocks unprivileged user namespaces (for example a hardened distro or a
  container), the badge reads **OFFLINE\*** and only the VLC options apply.
  On Ubuntu 24.04+ this happens when `kernel.apparmor_restrict_unprivileged_userns=1`.

## Keys

Press `F1` (or `?`) on any screen for the full list.

| Where | Keys |
|---|---|
| Anywhere | `F1` help · `F2`/`Ctrl+P` menu · `o` options · `q` quit · `Ctrl+Q` quit from anywhere |
| Home | `↑↓`/`jk` move · `Enter` open · `1`–`9` jump to a place · `n` now playing |
| Browser | `↑↓`/`jk` move · `Enter`/`→` open or play · `←`/`Backspace` parent · `/` filter · `1`–`9` jump to a place · `.` hidden files · `n` now playing · `Space` pause music · `p` play folder · `a` add to playlist · `Esc` clear filter, then home |
| Audio | `z x c v b` prev/play/pause/stop/next · `Space` pause · `←→` `[ ]` seek · `< >` big seek · `+ -` volume · `Tab` focus main/EQ/playlist · `e` EQ on/off · `p` next preset · `s` shuffle · `r` repeat off/all/one · `t` remaining time · `a` add to playlist · `1 2 3` toggle EQ/visualizer/playlist · `Esc` back (music keeps playing) |
| Equalizer focus | `←→` pick band · `↑↓` ±1 dB · `0` reset band |
| Visualizer (audio player) | `w` / `W` next / previous style · `f` fullscreen on/off · `Esc` leave fullscreen |
| Playlists screen | `1`/`2` music/video · `Tab` or `→`/`←` into/out of items · `Enter` play · `n` new · `e` rename · `d` delete playlist or item · `Shift+↑↓` (or `K`/`J`) move item · `s` shuffle · `r` repeat |
| Options | `Tab`/`→` into the page, `Esc` back to the categories · `1`–`5` category · `←→` change · `Enter` edit |
| Video | `Space` pause · `←→` seek · `PgUp/PgDn` big seek · `↑↓` volume · `n`/`p` next/previous (playlists) · `s` shuffle · `r` repeat · `f` fullscreen on/off · `Esc` leave fullscreen · `q` stop |

## How it works

- **Playback control**: VLC runs with a small Lua control interface
  (`assets/video_killer.lua`, installed into `~/.local/share/video_killer/vlc-home`). The
  TUI appends commands such as pause, seek, volume, EQ, "play this next" and OSD to a
  command file; the script reports position, length, state and the current item every
  40 ms on stdout. For video, the same script draws the progress bar with VLC's OSD and
  watches VLC's `key-pressed` variable to bring the bar back.
- **Visualizers**: a second, headless VLC transcodes the track to 32 kHz stereo PCM on
  stdout. The spectrum (its own FFT), oscilloscope and VU meters read the real samples
  at the current playback position, with the EQ curve applied so the display matches
  what you hear. The next track of a playlist is decoded ahead of time.
- **Video in Kitty and Ghostty**: VLC plays the file as usual (sound, timing, playlist),
  but writes each decoded frame, at the moment it is due, into a pipe (its `yuv` video
  output). video_killer scales the newest frame to the picture area and passes it to the
  terminal with the kitty graphics protocol, through a temporary file the terminal reads
  and deletes. Picture and sound follow VLC's clock, so they stay in sync.
- **Thumbnails**: VLC grabs one frame through its `yuv` video output. The frame is
  downscaled and cached in `~/.cache/video_killer/thumbs`. Kitty and Ghostty show it as
  a real image through the kitty graphics protocol. Terminals with iTerm2 inline images
  (iTerm2, WezTerm and others) show it with `imgcat`, or speak the same protocol
  directly if `imgcat` isn't installed. Otherwise it is drawn as coloured ASCII art.
  You can force any of these in Options (Thumbnails).

## Building

Needs Rust 1.88 or newer and VLC 3.x (installed, or a `vlc/` folder next to the binary).

```bash
cargo build --release                      # standard build
cargo build --release --features offline   # offline build
```

Release packages (each script writes to `dist/`):

| Platform | Command | Produces |
|---|---|---|
| Linux x86_64 | `packaging/bundle-linux.sh` (on Ubuntu 24.04 with VLC and `patchelf` installed) | portable tarball with a private VLC |
| Raspberry Pi (aarch64), cross-built | `packaging/arm64-sysroot.sh /tmp/arm64` then `ARCH=aarch64 SYSROOT=/tmp/arm64 packaging/bundle-linux.sh` | portable tarball |
| Arch Linux / Arch Linux ARM | `cd packaging/arch && makepkg -si` (with the tarball next to the PKGBUILD) | `video-killer-bin-*.pkg.tar.zst` |
| Nix / NixOS (uses nixpkgs' VLC) | `nix build` (or `nix build .#offline`), `nix run github:KaijuKiller/video_killer` | `result/bin/video_killer`, desktop entry and icons |
| Windows x64 (built on Linux with MinGW-w64 and NSIS) | `BUNDLE_VLC=1 packaging/windows/build-windows.sh` | portable zip and `setup.exe` |
| macOS (universal, on a Mac) | `packaging/macos/bundle-macos.sh` | tarball and `.pkg` |
| Source of the bundled VLC (Linux) | `packaging/collect-sources.sh <x86_64 bundle>/vlc/licenses/SOURCES.txt <aarch64 bundle>/vlc/licenses/SOURCES.txt <out.tar>` | one archive with the exact Ubuntu source packages for both |

`.github/workflows/release.yml` runs all of these on GitHub's machines. To release:
bump `version` in `Cargo.toml` and `pkgver` in `packaging/arch/PKGBUILD`, add a section to
`CHANGELOG.md`, commit, and push a tag `v<version>`. The workflow publishes every package,
`SHA256SUMS` and the third-party source code as a GitHub release.

## Development

```bash
cargo fmt
cargo clippy --all-targets -- -D warnings
cargo test
python3 packaging/third_party_licenses.py   # after changing dependencies
packaging/screenshots/make.sh               # remake the README screenshots after UI changes
```

`.github/workflows/ci.yml` checks all of this on every push and pull request, including
the Windows and macOS code and the minimum Rust version.

## License

video_killer is licensed under either of

- Apache License, Version 2.0 ([LICENSE-APACHE](LICENSE-APACHE))
- MIT license ([LICENSE-MIT](LICENSE-MIT))

at your option. Unless you explicitly state otherwise, any contribution you submit for
inclusion in this project, as defined in the Apache-2.0 license, is dual licensed as above,
without any additional terms or conditions.

Release packages also contain third-party software under its own licenses; see
[THIRD-PARTY-NOTICES.md](THIRD-PARTY-NOTICES.md):

- **Rust crates and the Rust standard library**: permissive licenses, with full texts in
  [THIRD-PARTY-LICENSES.txt](THIRD-PARTY-LICENSES.txt).
- **VLC media player**, bundled unmodified: GNU GPL v2+ / LGPL v2.1+. Its license files
  are in each package (`vlc/licenses` on Linux), and its complete source code is
  published with every release.

## Acknowledgements

- [VLC media player](https://www.videolan.org/vlc/) by VideoLAN does all the decoding and
  playback. video_killer is not affiliated with or endorsed by VideoLAN; VLC is a
  trademark of VideoLAN.
- [ratatui](https://ratatui.rs) and [crossterm](https://github.com/crossterm-rs/crossterm)
  draw the terminal interface.
