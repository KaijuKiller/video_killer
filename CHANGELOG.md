# Changelog

All notable changes to video_killer. Versions follow [Semantic Versioning](https://semver.org/).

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

- Kodi-style browser with thumbnails (imgcat or ASCII art), Winamp-style audio player
  with spectrum, equalizer, waveform and playlist, fullscreen video with an
  auto-hiding progress bar, options menu.
