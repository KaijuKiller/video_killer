# Changelog

All notable changes to video_killer. Versions follow [Semantic Versioning](https://semver.org/).

## [0.4.0] - Entropy restyle

### Added
- **Entropy restyle**: a top bar with the path and clock, an Options button, panes with
  counts, a status bar and key hints on every screen, popups titled in their border.
- **Themes**: Entropy (default), Cobalt, Emerald, Amber, Amethyst and Mono, each calm or
  Bright, plus System, which follows Entropy_OS's palette and reloads on `SIGUSR1`.
- **Logo styles**: red (default), colour bars, rainbow, SMPTE, test-card strip and
  outline, with a preview in Options.
- **Motion** option (blinking pause, scrolling title, sliding controls).
- **Hide controls after** (Off, 2, 3, 5, 10 s): the in-terminal video controls slide away
  when idle and return on a key or mouse movement.
- **Mouse** support: click, double-click, wheel, clickable seek bar and buttons.
- **Keys**: `F2`/`Ctrl+P` menu, `Ctrl+Q` quit anywhere, `1`–`9` places, `/` filter.
- Options grouped into Appearance, Playback, Video, Folders and Advanced.
- **Video inside Kitty and Ghostty**: videos play in the terminal, with the app's own
  controls under the picture (they slide away when idle); `f` switches to VLC's
  fullscreen window and back. Options → "Video in Kitty / Ghostty" turns it off. Other
  terminals keep VLC's window.
- **Kitty and Ghostty previews**: video and picture previews are shown as real images
  through the kitty graphics protocol (they were ASCII art there), sharper than before
  (up to 1280×720). Options → Thumbnails has a matching "Kitty graphics" choice.
- App icon, offline icon and playlist icon (with copies for each theme), desktop entries
  in the Linux tarball and Arch package, and a Nix flake.

### Changed
- Playlists screen: `e` renames and `r` repeats (was `r` and `m`), `1`/`2` switch between
  music and video and `Tab` moves between the panes.
- `Esc` no longer leaves the app from the home screen.
- Error messages are shown in the error colour.
- The Linux packages' third-party source code is one archive for both architectures,
  `video_killer-<version>-linux-third-party-sources.tar`, instead of one per
  architecture (the source packages are the same; this halves the download).

## [0.3.0] - first public release

### Added
- **Playlists**: music and video playlists, kept separate, saved as standard `.m3u8`
  files in `~/Music/Playlists` and `~/Videos/Playlists`. Add a file, folder (with
  sub-folders) or playlist file with `a`; play a whole folder with `p`; a Playlists
  screen to play, create, rename, delete and reorder. `.m3u`, `.m3u8` and `.pls` files
  open from the browser and the command line.
- **Shuffle** that plays every item once before repeating, and **repeat** off / all /
  one, remembered separately for music and video.
- **Continuous audio playback**: the next track is queued in the same VLC process,
  with its visualizer data decoded ahead of time.
- **Video playlists** play in a single VLC window (`n` / `p` for next / previous).
- **Visualizer** in the player's stack, with ten styles cycled with `w` / `W`
  (Waveform, Spectrum, Mirror, Spectrogram, Oscilloscope, Radar, stereo VU meters,
  Fire, Starfield, Tunnel) and a fullscreen mode (`f`).
- License files, third-party notices, and published source code for the bundled VLC.

### Changed
- Video opens fullscreen in VLC's window again by default; playing video inside the
  terminal is an opt-in beta option (X11 only).
- Folder playlists sort naturally ("2" before "10").

### Fixed
- Opening a track could start a different track of the same folder.
- Shuffle and repeat settings were not applied by VLC.

## [0.2.x] - pre-release builds

- Bundled private VLC for Linux (x86_64 and aarch64), Arch packages, Windows and
  macOS builds, offline (network-isolated) variant, automatic repair of
  "Permission denied" when starting VLC, experimental video inside the terminal.

## [0.1.0] - initial version

- Media browser with thumbnails (imgcat or ASCII art), audio player
  with spectrum, equalizer, waveform and playlist, fullscreen video with an
  auto-hiding progress bar, options menu.
