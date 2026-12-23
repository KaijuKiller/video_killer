//! Application state and keyboard handling.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers, MouseButton, MouseEvent, MouseEventKind};
use ratatui::layout::Rect;
use ratatui::widgets::ListState;

use crate::config::{Config, LoopMode, home_dir};
use crate::dsp::{Analyzer, Rng};
use crate::media::{self, Category, Entry, Kind};
use crate::playlist::{self, PlKind, Playlist};
use crate::thumbs::{Thumb, Thumbs};
use crate::viz::Viz;
use crate::vlc::{self, PCM_RATE, PcmStream, PlayState, Player, PlayerOpts};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Screen {
    Home,
    Browser,
    Player,
    Video,
    Options,
    Playlists,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum HomeItem {
    Videos,
    Music,
    Pictures,
    Files,
    Playlists,
    NowPlaying,
}

impl HomeItem {
    pub fn label(self) -> &'static str {
        match self {
            HomeItem::Videos => "Videos",
            HomeItem::Music => "Music",
            HomeItem::Pictures => "Pictures",
            HomeItem::Files => "Files",
            HomeItem::Playlists => "Playlists",
            HomeItem::NowPlaying => "Now playing",
        }
    }
    /// The browser category this place opens, if any.
    pub fn category(self) -> Option<Category> {
        match self {
            HomeItem::Videos => Some(Category::Videos),
            HomeItem::Music => Some(Category::Music),
            HomeItem::Pictures => Some(Category::Pictures),
            HomeItem::Files => Some(Category::Files),
            _ => None,
        }
    }
    pub fn icon(self) -> &'static str {
        match self {
            HomeItem::Videos => "▶",
            HomeItem::Music => "♪",
            HomeItem::Pictures => "▣",
            HomeItem::Files => "▤",
            HomeItem::Playlists => "≡",
            HomeItem::NowPlaying => "◉",
        }
    }
}

pub struct Browser {
    pub cat: Category,
    pub cwd: PathBuf,
    pub entries: Vec<Entry>,
    pub list: ListState,
    pub error: Option<String>,
    pub sel_changed: Instant,
    /// Every entry of the folder; `entries` is this narrowed by `filter`.
    pub all: Vec<Entry>,
    /// Active filter (/), and the text being typed while the filter is open.
    pub filter: Option<String>,
    pub filter_typing: Option<String>,
}

impl Browser {
    pub fn selected(&self) -> Option<&Entry> {
        self.list.selected().and_then(|i| self.entries.get(i))
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Focus {
    Main,
    Eq,
    Playlist,
}

pub struct Audio {
    pub player: Option<Player>,
    pub pcm: PcmStream,
    pub playlist: Vec<PathBuf>,
    pub index: usize,
    pub pl_sel: usize,
    pub focus: Focus,
    /// 0 = preamp, 1..=10 = bands
    pub eq_sel: usize,
    pub bars: Vec<f32>,
    pub peaks: Vec<(f32, Instant)>,
    pub last_viz: Instant,
    pub started: Instant,
    /// Name of the saved playlist being played (None: the track's folder).
    pub playlist_name: Option<String>,
    /// Shuffle order (a permutation of playlist indices) when shuffle is on.
    pub order: Vec<usize>,
    /// Track handed to VLC to play after the current one.
    pub queued: Option<usize>,
    /// Analysis of the queued track, decoded ahead of time.
    next_pcm: Option<(usize, PcmStream)>,
    pub show_eq: bool,
    pub show_wave: bool,
    pub show_pl: bool,
    pub remaining: bool,
    pub stopped: bool,
    pub file_size: u64,
    pub length_hint: f64,
    pub spawned_at: Instant,
    pub preset: usize,
    analyzer: Analyzer,
    scratch: Vec<f32>,
    fresh: Vec<f32>,
    lbuf: Vec<f32>,
    rbuf: Vec<f32>,
}

impl Audio {
    pub fn path(&self) -> &Path {
        &self.playlist[self.index]
    }
    pub fn title(&self) -> String {
        file_title(self.path())
    }
    pub fn status(&self) -> Option<vlc::Status> {
        self.player.as_ref().map(|p| p.status())
    }
    pub fn position(&self) -> f64 {
        self.status().map(|s| s.position()).unwrap_or(0.0)
    }
    pub fn length(&self) -> f64 {
        let l = self.status().map(|s| s.length()).unwrap_or(0.0);
        if l > 0.0 { l } else { self.length_hint }
    }
    pub fn state(&self) -> PlayState {
        if self.stopped {
            return PlayState::Stopped;
        }
        self.status().map(|s| s.state).unwrap_or(PlayState::Stopped)
    }
}

/// Text rows under an embedded video used by the controls.
pub const VIDEO_CONTROL_ROWS: u16 = 4;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum VideoMode {
    /// Drawn by us inside the terminal (kitty graphics: Kitty, Ghostty),
    /// controls underneath.
    Terminal,
    /// Drawn inside the terminal window, controls underneath (X11).
    Embedded,
    /// VLC's own fullscreen window with its auto-hiding progress bar.
    Fullscreen,
    /// VLC's own window (when embedding is not possible).
    Window,
}

pub struct Video {
    pub player: Player,
    /// The video playing now (changes as a playlist advances).
    pub path: PathBuf,
    /// All videos of the playlist (just `path` for a single video).
    pub list: Vec<PathBuf>,
    pub list_name: Option<String>,
    pub kind: Kind,
    /// Frame size of the source (display aspect), when known.
    pub size: Option<(usize, usize)>,
    pub mode: VideoMode,
    /// Terminal rows covered by the embedded picture.
    pub pic_rows: u16,
    /// Fullscreen mode: VLC has been fullscreen steadily for a second.
    pub fs_seen: bool,
    /// Since when VLC reports the current fullscreen state (debouncing).
    pub fs_state_since: (bool, Instant),
    pub spawned_at: Instant,
    pub last_key: Instant,
    /// Embedded controls: rows slid down out of view (0 = fully shown), and
    /// when the last row step happened.
    pub ctrl_off: u16,
    pub ctrl_step: Instant,
    /// Terminal mode: the pipe of decoded frames.
    pub frames: Option<crate::termvideo::FrameSource>,
}

pub const PRESETS: &[(&str, f32, [f32; 10])] = &[
    ("Flat", 0.0, [0.0; 10]),
    ("Rock", 0.0, [5.0, 3.0, -3.0, -5.0, -2.0, 2.0, 5.0, 7.0, 7.0, 7.0]),
    ("Pop", 0.0, [-1.0, 3.0, 5.0, 5.0, 3.5, -0.5, -1.5, -1.5, -1.0, -1.0]),
    ("Classical", 0.0, [0.0, 0.0, 0.0, 0.0, 0.0, 0.0, -4.0, -4.0, -4.0, -6.0]),
    ("Club", 0.0, [0.0, 0.0, 5.0, 3.5, 3.5, 3.5, 2.0, 0.0, 0.0, 0.0]),
    ("Dance", 0.0, [6.0, 4.5, 1.5, 0.0, 0.0, -3.5, -4.5, -4.5, 0.0, 0.0]),
    ("Full Bass", -4.0, [6.0, 6.0, 6.0, 3.5, 1.0, -2.5, -5.0, -6.0, -6.5, -6.5]),
    ("Full Treble", -4.0, [-6.0, -6.0, -6.0, -2.5, 1.5, 6.5, 9.0, 9.0, 9.0, 10.0]),
    ("Headphones", 0.0, [3.0, 7.0, 3.5, -2.0, -1.5, 1.0, 3.0, 6.0, 7.5, 8.5]),
    ("Live", 0.0, [-3.0, 0.0, 2.5, 3.0, 3.0, 3.0, 2.5, 1.5, 1.5, 1.5]),
    ("Techno", 0.0, [5.0, 3.5, 0.0, -3.5, -3.0, 0.0, 5.0, 6.0, 6.0, 5.5]),
];

/// The Playlists screen.
pub struct PlaylistsState {
    pub tab: PlKind,
    pub sel: usize,
    pub item_sel: usize,
    /// Focus on the right pane (the selected playlist's items).
    pub items_focus: bool,
    pub lists: Vec<Playlist>,
    pub items: Vec<PathBuf>,
}

/// What an "Add to playlist" choice does.
#[derive(Clone)]
pub enum AddChoice {
    Existing(Playlist),
    New(PlKind),
}

#[derive(Clone)]
pub enum InputAction {
    /// Create a playlist, then add these items (may be empty).
    NewPlaylist(PlKind, Vec<PathBuf>),
    Rename(Playlist),
}

/// Modal popups (drawn over the current screen, they take all keys).
pub enum Popup {
    AddTo {
        music: Vec<PathBuf>,
        video: Vec<PathBuf>,
        choices: Vec<AddChoice>,
        sel: usize,
    },
    Input {
        title: String,
        text: String,
        action: InputAction,
    },
    /// "Delete playlist …?" with Delete / Cancel buttons (`yes`: Delete is chosen).
    Confirm {
        text: String,
        delete: Playlist,
        yes: bool,
    },
    /// F2 / Ctrl+P: every place and command.
    Menu {
        sel: usize,
    },
}

/// An entry of the F2 menu.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum MenuItem {
    Place(HomeItem),
    Options,
    Help,
    Quit,
}

impl MenuItem {
    pub fn label(self) -> &'static str {
        match self {
            MenuItem::Place(h) => h.label(),
            MenuItem::Options => "Options",
            MenuItem::Help => "Help",
            MenuItem::Quit => "Quit",
        }
    }
    pub fn key(self) -> &'static str {
        match self {
            MenuItem::Place(_) => "",
            MenuItem::Options => "o",
            MenuItem::Help => "F1",
            MenuItem::Quit => "Ctrl+Q",
        }
    }
}

/// Something on screen the mouse can click (recorded while drawing).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Hit {
    /// The Options button beside the top box.
    Options,
    /// ◂ in the top box: back (as Esc).
    Back,
    /// ▴ in the top box: parent folder.
    Up,
    /// A numbered place in the PLACES pane.
    Place(usize),
    /// A row of the file list.
    FileRow(usize),
    /// A playlist (left) or one of its items (right) on the Playlists screen.
    PlaylistRow(usize),
    PlaylistItem(usize),
    /// A tab on the Playlists screen (0 music, 1 video).
    Tab(usize),
    /// A row of the player's playlist pane.
    TrackRow(usize),
    /// A row of the open popup.
    PopupRow(usize),
    /// A category or setting row in Options.
    OptionCat(usize),
    OptionRow(usize),
    /// A transport button in the player (z x c v b).
    Transport(char),
    /// The seek bar: (x of its first cell, width).
    Seek(u16, u16),
}

/// Options categories (left pane of the Options screen).
pub const OPTION_CATS: [&str; 5] = ["Appearance", "Playback", "Video", "Folders", "Advanced"];

pub struct OptionsState {
    /// Selected category, and whether the settings pane (right) has focus.
    pub cat: usize,
    pub page_focus: bool,
    pub sel: usize,
    pub editing: Option<String>,
}

/// One setting of the Options screen.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Opt {
    Theme,
    Bright,
    Logo,
    Motion,
    Thumbs,
    Hidden,
    SeekStep,
    Volume,
    VizStyle,
    Fullscreen,
    TermVideo,
    Embed,
    Output,
    BarBelow,
    HideAfter,
    MusicDir,
    VideoDir,
    PicturesDir,
    VlcPath,
    Network,
    ClearCache,
}

impl Opt {
    /// Index into OPTION_CATS.
    pub fn category(self) -> usize {
        match self {
            Opt::Theme | Opt::Bright | Opt::Logo | Opt::Motion | Opt::Thumbs | Opt::Hidden => 0,
            Opt::SeekStep | Opt::Volume | Opt::VizStyle => 1,
            Opt::Fullscreen | Opt::TermVideo | Opt::Embed | Opt::Output | Opt::BarBelow | Opt::HideAfter => 2,
            Opt::MusicDir | Opt::VideoDir | Opt::PicturesDir => 3,
            Opt::VlcPath | Opt::Network | Opt::ClearCache => 4,
        }
    }
    /// Settings changed with ◂ ▸ (the rest are text or actions).
    pub fn cycles(self) -> bool {
        !matches!(
            self,
            Opt::MusicDir | Opt::VideoDir | Opt::PicturesDir | Opt::VlcPath | Opt::Network | Opt::ClearCache
        )
    }
}

pub struct App {
    pub cfg: Config,
    pub vlc_bin: Option<PathBuf>,
    pub screen: Screen,
    pub home_sel: usize,
    pub browser: Browser,
    pub audio: Option<Audio>,
    pub video: Option<Video>,
    pub options: OptionsState,
    pub options_return: Screen,
    pub thumbs: Thumbs,
    /// How previews are drawn as real images; None for ASCII art.
    pub image_proto: Option<crate::thumbs::Proto>,
    pub message: Option<(String, Instant)>,
    /// The message is an error (shown in the error colour).
    pub message_is_error: bool,
    pub quit: bool,
    pub image_req: Option<(Arc<Thumb>, Rect)>,
    pub show_help: bool,
    /// X11 window of the terminal we run in ($WINDOWID), for embedded video.
    pub x11_window: Option<u64>,
    pub viz: Viz,
    pub playlists: PlaylistsState,
    pub popup: Option<Popup>,
    /// Clickable regions of the last frame (later entries are on top).
    pub hits: Vec<(Rect, Hit)>,
    /// Last mouse position (for hover), and the last click (double-click detection).
    pub mouse: Option<(u16, u16)>,
    last_click: Option<(Hit, Instant)>,
    clock: (String, Instant),
    rng: Rng,
}

pub fn file_title(p: &Path) -> String {
    p.file_stem()
        .or_else(|| p.file_name())
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_else(|| p.display().to_string())
}

/// The terminal's X11 window, if we run in an X11 terminal that exports
/// WINDOWID (xterm, urxvt, alacritty, kitty, st, wezterm, konsole…).
fn terminal_x11_window() -> Option<u64> {
    if !cfg!(all(unix, not(target_os = "macos"))) || std::env::var_os("DISPLAY").is_none() {
        return None;
    }
    // On a Wayland desktop, WINDOWID (exported by e.g. Konsole) is not a real
    // X11 window: VLC would fall back to opening windows of its own.
    let wayland = std::env::var_os("WAYLAND_DISPLAY").is_some()
        || std::env::var("XDG_SESSION_TYPE").is_ok_and(|t| t.eq_ignore_ascii_case("wayland"));
    if wayland {
        return None;
    }
    let id = std::env::var("WINDOWID").ok()?;
    let id = id.trim();
    let n = match id.strip_prefix("0x") {
        Some(hex) => u64::from_str_radix(hex, 16).ok()?,
        None => id.parse().ok()?,
    };
    if n == 0 {
        return None;
    }
    // Make sure the window exists when a tool to check is installed.
    for (tool, args) in [
        ("xwininfo", vec!["-id".to_string(), n.to_string()]),
        ("xdotool", vec!["getwindowname".to_string(), n.to_string()]),
    ] {
        let r = std::process::Command::new(tool)
            .args(&args)
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status();
        if let Ok(st) = r {
            return st.success().then_some(n);
        }
    }
    Some(n)
}

#[cfg(windows)]
fn local_clock() -> String {
    #[repr(C)]
    #[derive(Default)]
    struct SystemTime {
        year: u16,
        month: u16,
        day_of_week: u16,
        day: u16,
        hour: u16,
        minute: u16,
        second: u16,
        millis: u16,
    }
    unsafe extern "system" {
        fn GetLocalTime(t: *mut SystemTime);
    }
    let mut t = SystemTime::default();
    // SAFETY: GetLocalTime only writes the struct we pass.
    unsafe { GetLocalTime(&mut t) };
    format!("{:02}:{:02}", t.hour, t.minute)
}

#[cfg(not(windows))]
fn local_clock() -> String {
    std::process::Command::new("date")
        .arg("+%H:%M")
        .output()
        .ok()
        .filter(|o| o.status.success())
        .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
        .unwrap_or_else(|| {
            let s =
                std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
            format!("{:02}:{:02}", (s / 3600) % 24, (s / 60) % 60)
        })
}

impl App {
    pub fn new() -> App {
        let cfg = Config::load();
        crate::theme::apply(cfg.theme, cfg.bright);
        crate::theme::install_reload_signal();
        let vlc_bin = vlc::find_vlc(&cfg);
        let thumbs = Thumbs::new(vlc_bin.clone());
        let mut app = App {
            browser: Browser {
                cat: Category::Videos,
                cwd: PathBuf::from(&cfg.video_dir),
                entries: vec![],
                list: ListState::default(),
                error: None,
                sel_changed: Instant::now(),
                all: vec![],
                filter: None,
                filter_typing: None,
            },
            cfg,
            vlc_bin,
            screen: Screen::Home,
            home_sel: 0,
            audio: None,
            video: None,
            options: OptionsState { cat: 0, page_focus: false, sel: 0, editing: None },
            options_return: Screen::Home,
            thumbs,
            image_proto: None,
            message: None,
            message_is_error: false,
            quit: false,
            image_req: None,
            show_help: false,
            x11_window: terminal_x11_window(),
            viz: Viz::new(0),
            playlists: PlaylistsState {
                tab: PlKind::Music,
                sel: 0,
                item_sel: 0,
                items_focus: false,
                lists: vec![],
                items: vec![],
            },
            popup: None,
            hits: vec![],
            mouse: None,
            last_click: None,
            clock: (local_clock(), Instant::now()),
            rng: Rng::new(),
        };
        app.update_inline_mode();
        app.viz = Viz::new(app.cfg.viz_style);
        vlc::cleanup_stale_commands();
        if app.vlc_bin.is_none() {
            app.toast_err("VLC was not found — use the release folder with the bundled vlc/ directory, install VLC, or set its path in Options");
        } else if let Err(e) = vlc::install_lua() {
            app.toast_err(&format!("Could not install the VLC control script: {e}"));
        } else if crate::offline::OFFLINE && !crate::offline::sandbox().enforced() {
            app.toast_err(&format!("Offline mode without OS sandbox: {}", crate::offline::sandbox().describe()));
        }
        app
    }

    pub fn update_inline_mode(&mut self) {
        use crate::config::ThumbMode::*;
        use crate::thumbs::Proto;
        self.image_proto = match self.cfg.thumb_mode {
            Auto => crate::thumbs::detect_protocol(),
            Kitty => Some(Proto::Kitty),
            Imgcat => Some(Proto::Iterm),
            Ascii | Off => None,
        };
    }

    pub fn toast(&mut self, s: &str) {
        self.message = Some((s.to_string(), Instant::now()));
        self.message_is_error = false;
    }

    /// A message about something that went wrong (error colour, F1).
    pub fn toast_err(&mut self, s: &str) {
        self.message = Some((s.to_string(), Instant::now()));
        self.message_is_error = true;
    }

    pub fn clock(&mut self) -> &str {
        if self.clock.1.elapsed() > Duration::from_secs(15) {
            self.clock = (local_clock(), Instant::now());
        }
        &self.clock.0
    }

    pub fn home_items(&self) -> Vec<HomeItem> {
        let mut v = vec![HomeItem::Videos, HomeItem::Music, HomeItem::Pictures, HomeItem::Files, HomeItem::Playlists];
        if self.audio.is_some() {
            v.push(HomeItem::NowPlaying);
        }
        v
    }

    pub fn category_dir(&self, cat: Category) -> PathBuf {
        let d = match cat {
            Category::Videos => &self.cfg.video_dir,
            Category::Music => &self.cfg.music_dir,
            Category::Pictures => &self.cfg.pictures_dir,
            Category::Files => return home_dir(),
        };
        let p = PathBuf::from(d);
        if p.is_dir() { p } else { home_dir() }
    }

    // ------------------------------------------------------------------ browser

    pub fn open_category(&mut self, cat: Category) {
        let dir = self.category_dir(cat);
        self.browser.cat = cat;
        self.load_dir(dir, None);
        self.screen = Screen::Browser;
    }

    pub fn load_dir(&mut self, dir: PathBuf, select: Option<&Path>) {
        match media::list_dir(&dir, self.browser.cat, self.cfg.show_hidden) {
            Ok(entries) => {
                let idx = select
                    .and_then(|s| entries.iter().position(|e| e.path == s))
                    .unwrap_or(if entries.len() > 1 { 1 } else { 0 });
                if self.browser.cwd != dir {
                    self.browser.filter = None;
                    self.browser.filter_typing = None;
                }
                self.browser.all = entries;
                self.browser.entries = self.filtered_entries();
                self.browser.cwd = dir;
                self.browser.error = None;
                self.browser.list = ListState::default();
                if !self.browser.entries.is_empty() {
                    self.browser.list.select(Some(idx));
                }
            }
            Err(e) => {
                self.toast_err(&format!("Cannot open {}: {e}", dir.display()));
            }
        }
        self.browser.sel_changed = Instant::now();
    }

    /// The folder's entries narrowed by the filter (case-insensitive; ".." stays).
    fn filtered_entries(&self) -> Vec<Entry> {
        let q = self.browser.filter_typing.as_ref().or(self.browser.filter.as_ref()).map(|q| q.to_lowercase());
        match q.filter(|q| !q.is_empty()) {
            None => self.browser.all.clone(),
            Some(q) => self
                .browser
                .all
                .iter()
                .filter(|e| e.kind == Kind::Parent || e.name.to_lowercase().contains(&q))
                .cloned()
                .collect(),
        }
    }

    /// Re-apply the filter, keeping the selection when it is still listed.
    fn refilter(&mut self) {
        let keep = self.browser.selected().map(|e| e.path.clone());
        self.browser.entries = self.filtered_entries();
        let idx = keep
            .and_then(|k| self.browser.entries.iter().position(|e| e.path == k))
            .unwrap_or(if self.browser.entries.len() > 1 { 1 } else { 0 });
        self.browser.list = ListState::default();
        if !self.browser.entries.is_empty() {
            self.browser.list.select(Some(idx));
        }
        self.browser.sel_changed = Instant::now();
    }

    fn browser_move(&mut self, delta: i64) {
        let n = self.browser.entries.len() as i64;
        if n == 0 {
            return;
        }
        let cur = self.browser.list.selected().unwrap_or(0) as i64;
        let next = (cur + delta).clamp(0, n - 1);
        self.browser.list.select(Some(next as usize));
        self.browser.sel_changed = Instant::now();
    }

    fn browser_up(&mut self) {
        let cwd = self.browser.cwd.clone();
        if let Some(parent) = cwd.parent() {
            self.load_dir(parent.to_path_buf(), Some(&cwd));
        }
    }

    fn browser_activate(&mut self) {
        let Some(e) = self.browser.selected().cloned() else { return };
        match e.kind {
            Kind::Parent => self.browser_up(),
            Kind::Dir => self.load_dir(e.path, None),
            Kind::Audio => self.play_audio(e.path),
            Kind::Video | Kind::Image => self.play_video(e.path, e.kind),
            Kind::Playlist => self.open_playlist_file(&e.path),
            Kind::Other => self.toast_err("Not a media format VLC can play"),
        }
    }

    // ------------------------------------------------------------------ playback

    fn vlc(&mut self) -> Option<PathBuf> {
        if self.vlc_bin.is_none() {
            self.vlc_bin = vlc::find_vlc(&self.cfg);
        }
        if self.vlc_bin.is_none() {
            self.toast_err("VLC was not found — use the release folder with the bundled vlc/ directory, install VLC, or set its path in Options");
        }
        self.vlc_bin.clone()
    }

    fn eq_values(&self) -> (f32, [f32; 10]) {
        if self.cfg.eq_enabled { (self.cfg.eq_preamp, self.cfg.eq_bands) } else { (0.0, [0.0; 10]) }
    }

    fn spawn_audio_player(&mut self, path: &Path, start: f64) -> Option<Player> {
        let vlc = self.vlc()?;
        let opts = PlayerOpts {
            video: false,
            fullscreen: false,
            osd_timeout: self.cfg.osd_timeout,
            seek_step: self.cfg.seek_step,
            volume: self.cfg.volume,
            eq: self.eq_values(),
            start,
            pad_bottom: 0,
            bar_cells: 30,
            embed: None,
            x11_output: false,
            frames: None,
            start_paused: false,
            shuffle: false,
            loop_mode: LoopMode::Off,
        };
        match Player::spawn(&vlc, &[path.to_path_buf()], &opts) {
            Ok(p) => Some(p),
            Err(e) => {
                self.toast_err(&e);
                None
            }
        }
    }

    /// Open one audio file: its folder becomes the playlist.
    pub fn play_audio(&mut self, path: PathBuf) {
        let playlist = media::sibling_audio(&path);
        let index = playlist.iter().position(|p| p == &path).unwrap_or(0);
        self.play_audio_list(playlist, index, None);
    }

    /// Play a list of audio files starting at `index`.
    pub fn play_audio_list(&mut self, list: Vec<PathBuf>, index: usize, name: Option<String>) {
        let list: Vec<PathBuf> = list.into_iter().filter(|p| p.is_file()).collect();
        if list.is_empty() {
            self.toast_err("Nothing to play: the files are missing");
            return;
        }
        let index = index.min(list.len() - 1);
        self.video = None;
        let (show_eq, show_wave, show_pl, remaining, preset, focus) = match &self.audio {
            Some(a) => (a.show_eq, a.show_wave, a.show_pl, a.remaining, a.preset, a.focus),
            None => (true, true, true, false, 0, Focus::Main),
        };
        self.audio = None; // stop the current track first
        let order = if self.cfg.music_shuffle { playlist::shuffled(list.len(), index, &mut self.rng) } else { vec![] };
        self.audio = Some(Audio {
            player: None,
            pcm: PcmStream::empty(),
            pl_sel: index,
            playlist: list,
            index,
            focus,
            eq_sel: 1,
            bars: vec![],
            peaks: vec![],
            last_viz: Instant::now(),
            started: Instant::now(),
            playlist_name: name,
            order,
            queued: None,
            next_pcm: None,
            show_eq,
            show_wave,
            show_pl,
            remaining,
            stopped: true,
            file_size: 0,
            length_hint: 0.0,
            spawned_at: Instant::now(),
            preset,
            analyzer: Analyzer::new(2048),
            scratch: vec![],
            fresh: vec![],
            lbuf: vec![],
            rbuf: vec![],
        });
        self.start_track(index);
        if self.audio.as_ref().is_some_and(|a| a.player.is_some()) {
            self.screen = Screen::Player;
        }
    }

    /// (Re)start playback of playlist entry `i` in a fresh VLC.
    fn start_track(&mut self, i: usize) {
        let Some(vlc) = self.vlc() else { return };
        let Some(a) = &mut self.audio else { return };
        if i >= a.playlist.len() {
            return;
        }
        a.player = None; // stop the old VLC first
        let path = a.playlist[i].clone();
        let player = self.spawn_audio_player(&path, 0.0);
        let Some(a) = &mut self.audio else { return };
        if player.is_none() {
            a.stopped = true;
            return;
        }
        a.pcm = match a.next_pcm.take() {
            Some((j, p)) if j == i => p,
            _ => PcmStream::start(&vlc, &path),
        };
        a.player = player;
        a.index = i;
        a.pl_sel = i;
        a.stopped = false;
        a.started = Instant::now();
        a.spawned_at = Instant::now();
        a.file_size = std::fs::metadata(&path).map(|m| m.len()).unwrap_or(0);
        a.length_hint = 0.0;
        a.queued = None;
        if self.cfg.music_shuffle && a.order.len() != a.playlist.len() {
            a.order = playlist::shuffled(a.playlist.len(), i, &mut self.rng);
        }
        self.queue_next();
    }

    /// The entry to play after the current one, following shuffle and loop.
    /// `manual` = the user pressed "next" (always moves on).
    fn audio_next_index(&mut self, manual: bool) -> Option<usize> {
        let a = self.audio.as_mut()?;
        let n = a.playlist.len();
        if n == 0 {
            return None;
        }
        let looping = self.cfg.music_loop;
        if !manual && looping == LoopMode::One {
            return Some(a.index);
        }
        if self.cfg.music_shuffle && n > 1 {
            if a.order.len() != n {
                a.order = playlist::shuffled(n, a.index, &mut self.rng);
            }
            let pos = a.order.iter().position(|&x| x == a.index).unwrap_or(0);
            if pos + 1 < n {
                return Some(a.order[pos + 1]);
            }
            if looping == LoopMode::Off && !manual {
                return None;
            }
            // Every track has played: new bag that doesn't start with this one.
            let mut first = self.rng.below(n);
            if first == a.index {
                first = (first + 1) % n;
            }
            a.order = playlist::shuffled(n, first, &mut self.rng);
            return Some(first);
        }
        if a.index + 1 < n {
            Some(a.index + 1)
        } else if looping != LoopMode::Off || manual {
            Some(0)
        } else {
            None
        }
    }

    /// Hand the next track to VLC so it starts without a gap, and decode its
    /// visualizer data ahead of time. Call after any change of track or mode.
    fn queue_next(&mut self) {
        let next = self.audio_next_index(false);
        let vlc = self.vlc_bin.clone();
        let Some(a) = &mut self.audio else { return };
        let Some(p) = &a.player else { return };
        match next {
            // Same track again (loop one, or a one-track list): let VLC repeat it.
            Some(i) if i == a.index => {
                p.set_next(None);
                p.set_loop(LoopMode::One);
                a.next_pcm = None;
            }
            Some(i) => {
                p.set_loop(LoopMode::Off);
                p.set_next(Some(&a.playlist[i]));
                if a.next_pcm.as_ref().is_none_or(|(j, _)| *j != i) {
                    a.next_pcm = vlc.map(|v| (i, PcmStream::start(&v, &a.playlist[i])));
                }
            }
            None => {
                p.set_loop(LoopMode::Off);
                p.set_next(None);
                a.next_pcm = None;
            }
        }
        a.queued = next;
    }

    /// VLC moved on to the queued track by itself.
    fn on_track_changed(&mut self, i: usize) {
        let vlc = self.vlc_bin.clone();
        let Some(a) = &mut self.audio else { return };
        if a.pl_sel == a.index {
            a.pl_sel = i;
        }
        a.index = i;
        let path = a.playlist[i].clone();
        a.pcm = match a.next_pcm.take() {
            Some((j, p)) if j == i => p,
            _ => vlc.map(|v| PcmStream::start(&v, &path)).unwrap_or_else(PcmStream::empty),
        };
        a.started = Instant::now();
        a.file_size = std::fs::metadata(&path).map(|m| m.len()).unwrap_or(0);
        a.length_hint = 0.0;
        a.queued = None;
        self.queue_next();
    }

    fn play_index(&mut self, idx: usize) {
        if self.audio.is_some() {
            self.start_track(idx);
        }
    }

    fn next_track(&mut self, manual: bool) {
        match self.audio_next_index(manual) {
            Some(i) => self.start_track(i),
            None => {
                if let Some(a) = &mut self.audio {
                    a.player = None;
                    a.stopped = true;
                    a.next_pcm = None;
                }
            }
        }
    }

    fn prev_track(&mut self) {
        let Some(a) = &self.audio else { return };
        if a.position() > 3.0 {
            if let Some(p) = &a.player {
                p.seek(0.0);
            }
            return;
        }
        let n = a.playlist.len();
        let i = if self.cfg.music_shuffle && a.order.len() == n {
            let pos = a.order.iter().position(|&x| x == a.index).unwrap_or(0);
            a.order[if pos == 0 { n - 1 } else { pos - 1 }]
        } else if a.index == 0 {
            n - 1
        } else {
            a.index - 1
        };
        self.play_index(i);
    }

    fn audio_play(&mut self) {
        let Some(a) = &self.audio else { return };
        if let Some(p) = &a.player {
            if a.state() == PlayState::Paused {
                p.toggle_pause();
            } else {
                p.seek(0.0);
            }
            return;
        }
        let i = a.index;
        self.start_track(i);
    }

    fn audio_stop(&mut self) {
        if let Some(a) = &mut self.audio {
            if let Some(p) = &a.player {
                a.length_hint = p.status().length();
            }
            a.player = None;
            a.stopped = true;
            a.queued = None;
        }
    }

    fn toggle_music_shuffle(&mut self) {
        self.cfg.music_shuffle = !self.cfg.music_shuffle;
        if let Some(a) = &mut self.audio {
            a.order = if self.cfg.music_shuffle {
                playlist::shuffled(a.playlist.len(), a.index, &mut self.rng)
            } else {
                vec![]
            };
        }
        self.cfg.save();
        self.queue_next();
        self.toast(if self.cfg.music_shuffle { "Shuffle on" } else { "Shuffle off" });
    }

    fn cycle_music_loop(&mut self) {
        self.cfg.music_loop = self.cfg.music_loop.next();
        self.cfg.save();
        self.queue_next();
        self.toast(&format!("Repeat: {}", self.cfg.music_loop.label().to_lowercase()));
    }

    fn push_eq(&mut self) {
        let (pre, bands) = self.eq_values();
        if let Some(Audio { player: Some(p), .. }) = &self.audio {
            p.set_eq(pre, &bands);
        }
        self.cfg.save();
    }

    fn change_volume(&mut self, delta: i32) {
        self.cfg.volume = (self.cfg.volume as i32 + delta).clamp(0, 200) as u32;
        if let Some(Audio { player: Some(p), .. }) = &self.audio {
            p.set_volume(self.cfg.volume);
        }
        self.cfg.save();
    }

    pub fn play_video(&mut self, path: PathBuf, kind: Kind) {
        self.play_video_list(vec![path], 0, None, kind);
    }

    /// Play videos one after another in a single VLC window (VLC's own
    /// playlist, with the video shuffle / loop settings).
    pub fn play_video_list(&mut self, list: Vec<PathBuf>, index: usize, name: Option<String>, kind: Kind) {
        let list: Vec<PathBuf> = list.into_iter().filter(|p| p.is_file()).collect();
        if list.is_empty() {
            self.toast_err("Nothing to play: the files are missing");
            return;
        }
        let index = index.min(list.len() - 1);
        self.audio = None;
        self.video = None;
        let Some(vlc) = self.vlc() else { return };
        let size = crate::thumbs::source_size(&vlc, &list[index]);
        let mode = if self.terminal_video_ok() {
            VideoMode::Terminal
        } else if self.cfg.start_fullscreen {
            VideoMode::Fullscreen
        } else if self.embed_layout(size).is_some() {
            VideoMode::Embedded
        } else {
            VideoMode::Window
        };
        self.video = self.start_video(&vlc, list, index, name, kind, size, mode, 0.0, false);
        if self.video.is_some() {
            self.screen = Screen::Video;
        }
    }

    /// Video can be drawn inside this terminal (kitty graphics).
    pub fn terminal_video_ok(&self) -> bool {
        self.cfg.terminal_video && crate::termvideo::available()
    }

    /// The mode that shows video inside the terminal here, if any.
    fn inline_mode(&self, size: Option<(usize, usize)>) -> Option<VideoMode> {
        if self.terminal_video_ok() {
            Some(VideoMode::Terminal)
        } else if self.embed_layout(size).is_some() {
            Some(VideoMode::Embedded)
        } else {
            None
        }
    }

    /// Terminal mode, video screen showing: the newest frame and the area
    /// above the controls to draw it in. None while help or a popup is up.
    pub fn terminal_frame(&self, cols: u16) -> Option<(std::sync::Arc<crate::termvideo::Frame>, Rect)> {
        let v = self.video.as_ref()?;
        if self.screen != Screen::Video || v.mode != VideoMode::Terminal || self.show_help || self.popup.is_some() {
            return None;
        }
        let frame = v.frames.as_ref()?.latest()?;
        Some((frame, Rect { x: 0, y: 0, width: cols, height: v.pic_rows }))
    }

    /// Terminal mode: rows for the picture (above the controls), and the
    /// picture area's size in pixels.
    fn terminal_layout() -> (u16, (usize, usize)) {
        let (cols, rows) = ratatui::crossterm::terminal::size().unwrap_or((80, 24));
        let pic_rows = rows.saturating_sub(VIDEO_CONTROL_ROWS).max(1);
        let (cw, ch) = crate::termvideo::cell_size().unwrap_or((10.0, 20.0));
        (pic_rows, ((cols as f64 * cw) as usize, (pic_rows as f64 * ch) as usize))
    }

    /// Where an embedded video goes: (terminal window id, zoom, picture rows).
    /// None when the terminal can't host the video (not X11, unknown pixel
    /// size, option off, unknown video size).
    pub fn embed_layout(&self, size: Option<(usize, usize)>) -> Option<(u64, f64, u16)> {
        if !self.cfg.embed_video {
            return None;
        }
        let xid = self.x11_window?;
        let (w, h) = size.filter(|(w, h)| *w > 0 && *h > 0)?;
        let ws = ratatui::crossterm::terminal::window_size().ok()?;
        if ws.width == 0 || ws.height == 0 || ws.rows < 8 || ws.columns < 20 {
            return None;
        }
        let cell_h = ws.height as f64 / ws.rows as f64;
        // Leave VIDEO_CONTROL_ROWS text rows under the picture for the controls,
        // plus half a row of slack for the terminal's inner border.
        let max_h = (ws.rows - VIDEO_CONTROL_ROWS) as f64 * cell_h - cell_h / 2.0;
        let zoom = (max_h / h as f64).min(ws.width as f64 / w as f64);
        let pic_rows = ((h as f64 * zoom + cell_h / 2.0) / cell_h).ceil() as u16;
        Some((xid, zoom, pic_rows.min(ws.rows - VIDEO_CONTROL_ROWS)))
    }

    #[allow(clippy::too_many_arguments)]
    fn start_video(
        &mut self,
        vlc: &Path,
        list: Vec<PathBuf>,
        index: usize,
        list_name: Option<String>,
        kind: Kind,
        size: Option<(usize, usize)>,
        mode: VideoMode,
        start: f64,
        paused: bool,
    ) -> Option<Video> {
        let embed = if mode == VideoMode::Embedded { self.embed_layout(size) } else { None };
        let mode = if mode == VideoMode::Embedded && embed.is_none() { VideoMode::Window } else { mode };
        let frames = if mode == VideoMode::Terminal { crate::termvideo::FrameSource::new() } else { None };
        let mode = if mode == VideoMode::Terminal && frames.is_none() { VideoMode::Window } else { mode };
        let term_rows = frames.as_ref().map(|f| {
            let (rows, (w, h)) = Self::terminal_layout();
            f.set_max(w, h);
            rows
        });
        // Separate window: reserve a strip under the picture for VLC's own bar.
        let pad_bottom = match size {
            Some((w, h)) if self.cfg.bar_below && kind == Kind::Video && embed.is_none() && frames.is_none() => {
                // Portrait video stacks the bar over three lines: more room.
                let frac = if w < h { 0.32 } else { 0.2 };
                ((h as f64 * frac).round() as u32 + 1) & !1
            }
            _ => 0,
        };
        // VLC's OSD font scales with the frame height (~33 characters per
        // height); keep the bar to ~70% of the width so it never wraps.
        let bar_cells = match size {
            Some((w, h)) if h > 0 => {
                let total_h = (h as u32 + pad_bottom) as f64;
                ((0.7 * w as f64 * 33.0 / total_h) as u32).clamp(8, 48)
            }
            _ => 30,
        };
        let opts = PlayerOpts {
            video: true,
            fullscreen: mode == VideoMode::Fullscreen,
            osd_timeout: self.cfg.osd_timeout,
            seek_step: self.cfg.seek_step,
            volume: self.cfg.volume,
            eq: (0.0, [0.0; 10]),
            start,
            pad_bottom,
            bar_cells,
            embed: embed.map(|(xid, zoom, _)| (xid, zoom)),
            x11_output: self.cfg.x11_output,
            frames: frames.as_ref().map(|f| f.fifo.clone()),
            start_paused: paused,
            shuffle: self.cfg.video_shuffle && list.len() > 1,
            loop_mode: self.cfg.video_loop,
        };
        // VLC starts with the first file given: start from `index`, keeping
        // the rest of the playlist after it (wrapping round when looping).
        let mut files: Vec<PathBuf> = list[index..].to_vec();
        if self.cfg.video_loop != LoopMode::Off {
            files.extend_from_slice(&list[..index]);
        }
        match Player::spawn(vlc, &files, &opts) {
            Ok(player) => Some(Video {
                player,
                path: list[index].clone(),
                list,
                list_name,
                kind,
                size,
                mode,
                pic_rows: term_rows.or(embed.map(|e| e.2)).unwrap_or(0),
                fs_seen: false,
                fs_state_since: (false, Instant::now()),
                spawned_at: Instant::now(),
                last_key: Instant::now(),
                ctrl_off: 0,
                ctrl_step: Instant::now(),
                frames,
            }),
            Err(e) => {
                self.toast_err(&e);
                None
            }
        }
    }

    /// Restart the current video in another mode at the same position.
    fn switch_video_mode(&mut self, mode: VideoMode) {
        let Some(v) = self.video.take() else { return };
        let Some(vlc) = self.vlc() else { return };
        let st = v.player.status();
        let (pos, paused) = (st.position(), st.state == PlayState::Paused);
        let index = v.list.iter().position(|p| p == &v.path).unwrap_or(0);
        let (list, name, kind, size) = (v.list.clone(), v.list_name.clone(), v.kind, v.size);
        drop(v); // stop the old VLC first so only one window exists
        self.video = self.start_video(&vlc, list, index, name, kind, size, mode, pos, paused);
        if self.video.is_none() {
            self.screen = Screen::Browser;
        }
    }

    /// Terminal resized: keep an embedded video fitted above the controls.
    pub fn on_resize(&mut self) {
        let Some(v) = &self.video else { return };
        if v.mode == VideoMode::Terminal {
            let (rows, (w, h)) = Self::terminal_layout();
            let v = self.video.as_mut().unwrap();
            v.pic_rows = rows;
            if let Some(f) = &v.frames {
                f.set_max(w, h);
            }
            return;
        }
        if v.mode != VideoMode::Embedded {
            return;
        }
        match self.embed_layout(v.size) {
            Some((_, zoom, rows)) => {
                let v = self.video.as_mut().unwrap();
                v.player.set_zoom(zoom);
                v.pic_rows = rows;
            }
            None => self.switch_video_mode(VideoMode::Window),
        }
    }

    // ------------------------------------------------------------------ tick

    /// Milliseconds to wait for input before the next frame.
    pub fn frame_ms(&self) -> u64 {
        match (&self.video, self.screen) {
            (Some(v), Screen::Video) if v.mode == VideoMode::Terminal => 8,
            (Some(v), Screen::Video) if v.mode == VideoMode::Embedded => {
                if v.ctrl_off != self.controls_target() {
                    20
                } else {
                    100
                }
            }
            (_, Screen::Player) => 33,
            _ => 100,
        }
    }

    /// Where the in-terminal video controls should be: 0 shown, VIDEO_CONTROL_ROWS hidden.
    /// They stay up while paused, while the pointer is over them, and when
    /// "Hide controls after" is Off.
    fn controls_target(&self) -> u16 {
        let Some(v) = &self.video else { return 0 };
        let Some(secs) = self.cfg.hide_after() else { return 0 };
        if v.player.status().state != PlayState::Playing || self.popup.is_some() || self.message.is_some() {
            return 0;
        }
        if let Some((_, y)) = self.mouse
            && y >= v.pic_rows
        {
            return 0;
        }
        if v.last_key.elapsed() < Duration::from_secs(secs as u64) { 0 } else { VIDEO_CONTROL_ROWS }
    }

    /// Slide the embedded controls one row at a time (~80 ms a row, style
    /// guide F7); with Motion off they jump.
    fn step_controls(&mut self) {
        let target = self.controls_target();
        let motion = self.cfg.motion;
        let Some(v) = &mut self.video else { return };
        if v.ctrl_off == target {
            v.ctrl_step = Instant::now();
            return;
        }
        if !motion {
            v.ctrl_off = target;
        } else if v.ctrl_step.elapsed() >= Duration::from_millis(80) {
            v.ctrl_off = if v.ctrl_off < target { v.ctrl_off + 1 } else { v.ctrl_off - 1 };
            v.ctrl_step = Instant::now();
        }
    }

    pub fn tick(&mut self) {
        self.step_controls();
        // Desktop palette changed (SIGUSR1 from Settings): recolour.
        crate::theme::poll_reload();
        // Messages from the VLC launcher (repairs, fallbacks).
        let notices = vlc::take_notices();
        if let Some(last) = notices.last() {
            self.toast(last);
        }
        if let Some((_, t)) = &self.message
            && t.elapsed() > Duration::from_secs(5)
        {
            self.message = None;
        }

        // Fullscreen VLC window left fullscreen (f / Esc pressed in VLC):
        // go back to the video inside the terminal.
        let mut back_to_embedded = false;
        let inline = self.video.as_ref().and_then(|v| self.inline_mode(v.size));
        let can_embed = inline.is_some();
        if let Some(v) = &mut self.video
            && v.mode == VideoMode::Fullscreen
            && v.player.alive()
        {
            // Window managers can report fullscreen on/off briefly while the
            // window is mapped; only act on a state that has held a while.
            let fs = v.player.status().fullscreen;
            if fs != v.fs_state_since.0 {
                v.fs_state_since = (fs, Instant::now());
            }
            let held = v.fs_state_since.1.elapsed();
            if fs && held > Duration::from_millis(1000) {
                v.fs_seen = true;
            } else if !fs && v.fs_seen && can_embed && held > Duration::from_millis(500) {
                back_to_embedded = true;
            }
        }
        if back_to_embedded && let Some(m) = inline {
            self.switch_video_mode(m);
        }

        // Video finished or failed?
        if let Some(v) = &mut self.video
            && (!v.player.alive() || v.player.poll_exit())
        {
            let quick = v.spawned_at.elapsed() < Duration::from_secs(2);
            let failed = !v.player.status().got_status;
            let err = v.player.last_error();
            self.video = None;
            if self.screen == Screen::Video {
                self.screen = Screen::Browser;
            }
            if quick || failed {
                self.toast_err(&format!("VLC exited: {}", err.unwrap_or_else(|| "unknown error".into())));
            }
        }

        // Video playlist moved on to another file.
        let mut refit = false;
        if let Some(v) = &mut self.video
            && let Some(item) = v.player.status().item
            && item != v.path
            && v.list.contains(&item)
        {
            v.path = item;
            refit = v.mode == VideoMode::Embedded;
        }
        if refit && let Some(vlc) = self.vlc_bin.clone() {
            // Embedded (beta): fit the new video's size.
            let path = self.video.as_ref().map(|v| v.path.clone()).unwrap_or_default();
            let size = crate::thumbs::source_size(&vlc, &path);
            if let Some(v) = &mut self.video {
                v.size = size;
            }
            self.on_resize();
        }

        // VLC started the queued track by itself (continuous playback).
        let mut changed = None;
        if let Some(a) = &self.audio
            && let (Some(p), Some(q)) = (&a.player, a.queued)
            && q != a.index
            && p.status().item.as_deref() == Some(a.playlist[q].as_path())
        {
            changed = Some(q);
        }
        if let Some(q) = changed {
            self.on_track_changed(q);
        }

        // Audio track finished?
        let mut advance = false;
        if let Some(a) = &mut self.audio
            && let Some(p) = &mut a.player
            && !p.alive()
        {
            let st = p.status();
            if !st.got_status || a.spawned_at.elapsed() < Duration::from_millis(1500) {
                let err = p.last_error().unwrap_or_else(|| "unknown error".into());
                a.player = None;
                a.stopped = true;
                self.message = Some((format!("VLC exited: {err}"), Instant::now()));
                self.message_is_error = true;
            } else {
                advance = true;
            }
        }
        if advance {
            self.next_track(false);
        }
        self.update_viz();
    }

    fn update_viz(&mut self) {
        let eq = self.eq_values();
        let Some(a) = &mut self.audio else {
            self.viz.silence();
            return;
        };
        let now = Instant::now();
        let dt = now.duration_since(a.last_viz).as_secs_f32().min(0.2);
        a.last_viz = now;
        let state = a.state();
        let pos = a.position();
        let n = a.analyzer.size();
        let nbars = a.bars.len().max(1);
        if state == PlayState::Playing && a.pcm.window(pos, n, &mut a.scratch) {
            let eq_ref = (eq.0, &eq.1);
            a.analyzer.bars(&a.scratch, PCM_RATE as f32, nbars, Some(eq_ref), &mut a.fresh);
            a.pcm.window_lr(pos, 1024, &mut a.lbuf, &mut a.rbuf);
            self.viz.analyze(&a.scratch, &a.lbuf, &a.rbuf, Some(eq_ref));
        } else {
            a.fresh.clear();
            a.fresh.resize(nbars, 0.0);
            self.viz.silence();
        }
        // Falloff with peak caps (main window spectrum).
        if a.bars.len() != nbars {
            a.bars = vec![0.0; nbars];
        }
        if a.peaks.len() != nbars {
            a.peaks = vec![(0.0, now); nbars];
        }
        for i in 0..nbars {
            let f = a.fresh.get(i).copied().unwrap_or(0.0);
            a.bars[i] = if f > a.bars[i] { f } else { (a.bars[i] - dt * 1.6).max(f) };
            let (pk, t) = a.peaks[i];
            if a.bars[i] >= pk {
                a.peaks[i] = (a.bars[i], now);
            } else if now.duration_since(t) > Duration::from_millis(400) {
                a.peaks[i] = ((pk - dt * 0.9).max(a.bars[i]), t);
            }
        }
    }

    /// Test-only: play `list[index]` in the music player at `pos` of `len`
    /// seconds, with `pcm` as its decoded audio, without VLC (screenshots).
    #[cfg(test)]
    pub fn demo_audio(&mut self, list: Vec<PathBuf>, index: usize, pos: f64, len: f64, pcm: PcmStream) {
        self.play_audio_list(list.clone(), index, None);
        let a = self.audio.as_mut().expect("audio");
        a.player = Some(vlc::Player::fake(&list[index], pos, len));
        a.pcm = pcm;
        a.stopped = false;
        a.length_hint = len;
        a.file_size = (len * 320_000.0 / 8.0) as u64;
        self.message = None; // "VLC not found" from the real start attempt
        self.screen = Screen::Player;
    }

    /// Test-only: run the visualizer analysis `n` times (screenshots).
    #[cfg(test)]
    pub fn demo_viz_frames(&mut self, n: usize) {
        for _ in 0..n {
            self.update_viz();
        }
    }

    /// The UI tells us how many spectrum bars fit; resize the analyzer output.
    pub fn set_bar_count(&mut self, n: usize) {
        if let Some(a) = &mut self.audio
            && a.bars.len() != n
        {
            a.bars = vec![0.0; n];
            a.peaks.clear();
        }
    }

    // ------------------------------------------------------------------ keys

    /// Typing into a text field (filter, option value, name): letters are text.
    fn typing(&self) -> bool {
        self.options.editing.is_some()
            || (self.screen == Screen::Browser && self.browser.filter_typing.is_some())
            || matches!(self.popup, Some(Popup::Input { .. }))
    }

    pub fn on_key(&mut self, k: KeyEvent) {
        let ctrl = k.modifiers.contains(KeyModifiers::CONTROL);
        if let Some(v) = &mut self.video {
            v.last_key = Instant::now();
        }
        // Ctrl+Q (and Ctrl+C) quit from anywhere (A5).
        if ctrl && matches!(k.code, KeyCode::Char('q') | KeyCode::Char('c')) {
            self.quit = true;
            return;
        }
        if self.show_help {
            self.show_help = false;
            return;
        }
        // F2 / Ctrl+P: the menu, from anywhere but a text field.
        let menu_key = k.code == KeyCode::F(2) || (ctrl && k.code == KeyCode::Char('p'));
        if menu_key && !self.typing() && !matches!(self.popup, Some(Popup::Menu { .. })) {
            self.popup = Some(Popup::Menu { sel: 0 });
            return;
        }
        if self.popup.is_some() {
            return self.key_popup(k);
        }
        if k.code == KeyCode::F(1) || (k.code == KeyCode::Char('?') && !self.typing()) {
            self.show_help = true;
            return;
        }
        if self.screen == Screen::Browser && self.browser.filter_typing.is_some() {
            return self.key_filter(k);
        }
        match self.screen {
            Screen::Playlists => self.key_playlists(k),
            Screen::Home => self.key_home(k),
            Screen::Browser => self.key_browser(k),
            Screen::Player => self.key_player(k),
            Screen::Video => self.key_video(k),
            Screen::Options => self.key_options(k),
        }
    }

    fn open_options(&mut self) {
        if self.screen != Screen::Options {
            self.options_return = self.screen;
        }
        self.options.page_focus = false;
        self.options.sel = 0;
        self.options.editing = None;
        self.screen = Screen::Options;
    }

    fn key_home(&mut self, k: KeyEvent) {
        let items = self.home_items();
        self.home_sel = self.home_sel.min(items.len() - 1);
        match k.code {
            KeyCode::Up | KeyCode::Char('k') => self.home_sel = (self.home_sel + items.len() - 1) % items.len(),
            KeyCode::Down | KeyCode::Char('j') | KeyCode::Tab => self.home_sel = (self.home_sel + 1) % items.len(),
            KeyCode::Home | KeyCode::Char('g') => self.home_sel = 0,
            KeyCode::End | KeyCode::Char('G') => self.home_sel = items.len() - 1,
            // 1…9 open the numbered place.
            KeyCode::Char(c @ '1'..='9') => {
                if let Some(h) = items.get(c as usize - '1' as usize).copied() {
                    self.open_place(h);
                }
            }
            // Esc never quits from the main screen (A5); q does.
            KeyCode::Char('q') => self.quit = true,
            KeyCode::Char('o') => self.open_options(),
            KeyCode::Char('n') if self.audio.is_some() => self.screen = Screen::Player,
            KeyCode::Enter | KeyCode::Right | KeyCode::Char('l') => match items[self.home_sel] {
                HomeItem::Videos => self.open_category(Category::Videos),
                HomeItem::Music => self.open_category(Category::Music),
                HomeItem::Pictures => self.open_category(Category::Pictures),
                HomeItem::Files => self.open_category(Category::Files),
                HomeItem::Playlists => self.open_playlists(None),
                HomeItem::NowPlaying => self.screen = Screen::Player,
            },
            _ => {}
        }
    }

    fn key_browser(&mut self, k: KeyEvent) {
        match k.code {
            KeyCode::Up | KeyCode::Char('k') => self.browser_move(-1),
            KeyCode::Down | KeyCode::Char('j') => self.browser_move(1),
            KeyCode::PageUp => self.browser_move(-10),
            KeyCode::PageDown => self.browser_move(10),
            KeyCode::Home | KeyCode::Char('g') => self.browser_move(-1_000_000),
            KeyCode::End | KeyCode::Char('G') => self.browser_move(1_000_000),
            KeyCode::Enter | KeyCode::Right | KeyCode::Char('l') => self.browser_activate(),
            KeyCode::Backspace | KeyCode::Left | KeyCode::Char('h') => self.browser_up(),
            KeyCode::Char('/') => {
                self.browser.filter_typing = Some(self.browser.filter.clone().unwrap_or_default());
            }
            // Esc clears a filter first, then goes home.
            KeyCode::Esc if self.browser.filter.is_some() => {
                self.browser.filter = None;
                self.refilter();
            }
            KeyCode::Esc => self.screen = Screen::Home,
            KeyCode::Char('q') => self.quit = true,
            KeyCode::Char(c @ '1'..='9') => {
                if let Some(h) = self.home_items().get(c as usize - '1' as usize).copied() {
                    self.open_place(h);
                }
            }
            KeyCode::Char('o') => self.open_options(),
            KeyCode::Char('.') => {
                self.cfg.show_hidden = !self.cfg.show_hidden;
                self.cfg.save();
                let cwd = self.browser.cwd.clone();
                let sel = self.browser.selected().map(|e| e.path.clone());
                self.load_dir(cwd, sel.as_deref());
            }
            KeyCode::Char('n') if self.audio.is_some() => self.screen = Screen::Player,
            KeyCode::Char(' ') => {
                if let Some(Audio { player: Some(p), .. }) = &self.audio {
                    p.toggle_pause();
                }
            }
            KeyCode::Char('a') => {
                if let Some(e) = self.browser.selected().cloned()
                    && e.kind != Kind::Parent
                {
                    self.open_add_to(&e.path);
                }
            }
            KeyCode::Char('p') => {
                if let Some(e) = self.browser.selected().cloned() {
                    self.play_all(&e.path, e.kind);
                }
            }
            _ => {}
        }
    }

    // ------------------------------------------------------------------ mouse

    /// Mouse (A5): click selects, double-click opens, the wheel scrolls.
    pub fn on_mouse(&mut self, m: MouseEvent) {
        self.mouse = Some((m.column, m.row));
        if let Some(v) = &mut self.video {
            // Any movement brings the video controls back.
            v.last_key = Instant::now();
        }
        match m.kind {
            MouseEventKind::ScrollUp => self.on_key(KeyEvent::new(KeyCode::Up, KeyModifiers::NONE)),
            MouseEventKind::ScrollDown => self.on_key(KeyEvent::new(KeyCode::Down, KeyModifiers::NONE)),
            MouseEventKind::Down(MouseButton::Left) => {
                if self.show_help {
                    self.show_help = false;
                    return;
                }
                let found = self
                    .hits
                    .iter()
                    .rev()
                    .find(|(r, _)| r.contains(ratatui::layout::Position { x: m.column, y: m.row }))
                    .map(|(_, h)| *h);
                let Some(h) = found else { return };
                let double =
                    matches!(self.last_click, Some((prev, t)) if prev == h && t.elapsed() < Duration::from_millis(400));
                self.last_click = if double { None } else { Some((h, Instant::now())) };
                self.click(h, double, m.column);
            }
            _ => {}
        }
    }

    fn press(&mut self, code: KeyCode) {
        self.on_key(KeyEvent::new(code, KeyModifiers::NONE));
    }

    fn click(&mut self, h: Hit, double: bool, x: u16) {
        match h {
            Hit::Options => self.open_options(),
            Hit::Back => {
                if self.screen != Screen::Home {
                    self.press(KeyCode::Esc);
                }
            }
            Hit::Up => self.browser_up(),
            Hit::Place(i) => {
                if self.screen == Screen::Home && !double {
                    self.home_sel = i;
                } else if let Some(p) = self.home_items().get(i).copied() {
                    self.open_place(p);
                }
            }
            Hit::FileRow(i) => {
                self.browser.list.select(Some(i));
                self.browser.sel_changed = Instant::now();
                if double {
                    self.browser_activate();
                }
            }
            Hit::Tab(i) => self.press(KeyCode::Char(if i == 0 { '1' } else { '2' })),
            Hit::PlaylistRow(i) => {
                let st = &mut self.playlists;
                st.items_focus = false;
                if st.sel != i {
                    st.sel = i;
                    st.item_sel = 0;
                    self.refresh_playlists();
                }
                if double {
                    self.press(KeyCode::Enter);
                }
            }
            Hit::PlaylistItem(i) => {
                self.playlists.items_focus = true;
                self.playlists.item_sel = i;
                if double {
                    self.press(KeyCode::Enter);
                }
            }
            Hit::TrackRow(i) => {
                if let Some(a) = &mut self.audio {
                    a.focus = Focus::Playlist;
                    a.pl_sel = i;
                }
                if double {
                    self.play_index(i);
                }
            }
            Hit::PopupRow(i) => match &mut self.popup {
                Some(Popup::AddTo { sel, .. }) | Some(Popup::Menu { sel }) => {
                    *sel = i;
                    if double {
                        self.press(KeyCode::Enter);
                    }
                }
                _ => {}
            },
            Hit::OptionCat(i) => {
                self.options.cat = i;
                self.options.page_focus = false;
                self.options.sel = 0;
            }
            Hit::OptionRow(i) => {
                self.options.page_focus = true;
                self.options.sel = i;
                if double {
                    self.press(KeyCode::Enter);
                }
            }
            Hit::Transport(c) => self.press(KeyCode::Char(c)),
            Hit::Seek(x0, w) => {
                let frac = (x.saturating_sub(x0) as f64 / w.max(1) as f64).clamp(0.0, 1.0);
                let len = self.audio.as_ref().map(|a| a.length()).unwrap_or(0.0);
                if len > 0.0 {
                    self.seek_abs(frac * len);
                }
            }
        }
    }

    /// Keys while typing a filter (/): letters narrow the list live.
    fn key_filter(&mut self, k: KeyEvent) {
        let Some(q) = &mut self.browser.filter_typing else { return };
        match k.code {
            KeyCode::Enter => {
                let q = q.trim().to_string();
                self.browser.filter = (!q.is_empty()).then_some(q);
                self.browser.filter_typing = None;
            }
            KeyCode::Esc => {
                self.browser.filter = None;
                self.browser.filter_typing = None;
            }
            KeyCode::Backspace => {
                if q.pop().is_none() {
                    self.browser.filter_typing = None;
                    self.browser.filter = None;
                }
            }
            KeyCode::Up => return self.browser_move(-1),
            KeyCode::Down => return self.browser_move(1),
            KeyCode::Char(c) => q.push(c),
            _ => return,
        }
        self.refilter();
    }

    fn key_player(&mut self, k: KeyEvent) {
        let step = self.cfg.seek_step as f64;
        self.viz.last_key = Instant::now();
        // Visualizer keys work everywhere in the player.
        match k.code {
            KeyCode::Char('w') | KeyCode::Char('W') => {
                self.viz.cycle(k.code == KeyCode::Char('w'));
                self.cfg.viz_style = self.viz.style;
                self.cfg.save();
                if let Some(a) = &mut self.audio {
                    a.show_wave = true;
                }
                if !self.viz.fullscreen {
                    self.toast(&format!("Visualizer: {}", self.viz.name()));
                }
                return;
            }
            KeyCode::Char('f') | KeyCode::F(11) => {
                self.viz.fullscreen = !self.viz.fullscreen;
                return;
            }
            KeyCode::Esc if self.viz.fullscreen => {
                self.viz.fullscreen = false;
                return;
            }
            KeyCode::Char('a') => {
                if let Some(a) = &self.audio {
                    let path = a.path().to_path_buf();
                    self.open_add_to(&path);
                }
                return;
            }
            _ => {}
        }
        let focus = self.audio.as_ref().map(|a| a.focus).unwrap_or(Focus::Main);
        // Panel specific keys first.
        match (focus, k.code) {
            (Focus::Eq, KeyCode::Left) => return self.eq_select(-1),
            (Focus::Eq, KeyCode::Right) => return self.eq_select(1),
            (Focus::Eq, KeyCode::Up) => return self.eq_adjust(1.0),
            (Focus::Eq, KeyCode::Down) => return self.eq_adjust(-1.0),
            (Focus::Eq, KeyCode::Char('0')) => return self.eq_adjust(f32::NAN),
            (Focus::Playlist, KeyCode::Up) => return self.pl_move(-1),
            (Focus::Playlist, KeyCode::Down) => return self.pl_move(1),
            (Focus::Playlist, KeyCode::PageUp) => return self.pl_move(-10),
            (Focus::Playlist, KeyCode::PageDown) => return self.pl_move(10),
            (Focus::Playlist, KeyCode::Enter) => {
                let i = self.audio.as_ref().map(|a| a.pl_sel).unwrap_or(0);
                return self.play_index(i);
            }
            (Focus::Main, KeyCode::Up) => return self.change_volume(5),
            (Focus::Main, KeyCode::Down) => return self.change_volume(-5),
            (Focus::Main, KeyCode::Left) => return self.seek_rel(-step),
            (Focus::Main, KeyCode::Right) => return self.seek_rel(step),
            _ => {}
        }
        match k.code {
            KeyCode::Esc | KeyCode::Backspace | KeyCode::Char('q') => {
                self.screen = Screen::Browser;
                if self.browser.entries.is_empty() {
                    self.open_category(Category::Music);
                }
            }
            KeyCode::Tab => {
                if let Some(a) = &mut self.audio {
                    a.focus = next_focus(a, a.focus);
                }
            }
            KeyCode::BackTab => {
                if let Some(a) = &mut self.audio {
                    let mut f = a.focus;
                    for _ in 0..2 {
                        f = next_focus(a, f);
                    }
                    a.focus = f;
                }
            }
            KeyCode::Char('z') => self.prev_track(),
            KeyCode::Char('x') => self.audio_play(),
            KeyCode::Char('c') | KeyCode::Char(' ') => {
                if let Some(a) = &self.audio {
                    match &a.player {
                        Some(p) => p.toggle_pause(),
                        None => self.audio_play(),
                    }
                }
            }
            KeyCode::Char('v') => self.audio_stop(),
            KeyCode::Char('b') => self.next_track(true),
            KeyCode::Char('[') | KeyCode::Char(',') => self.seek_rel(-step),
            KeyCode::Char(']') | KeyCode::Char('.') => self.seek_rel(step),
            KeyCode::Char('{') | KeyCode::Char('<') => self.seek_rel(-step * 6.0),
            KeyCode::Char('}') | KeyCode::Char('>') => self.seek_rel(step * 6.0),
            KeyCode::Char('+') | KeyCode::Char('=') => self.change_volume(5),
            KeyCode::Char('-') | KeyCode::Char('_') => self.change_volume(-5),
            KeyCode::Char('s') => self.toggle_music_shuffle(),
            KeyCode::Char('r') => self.cycle_music_loop(),
            KeyCode::Char('t') => {
                if let Some(a) = &mut self.audio {
                    a.remaining = !a.remaining;
                }
            }
            KeyCode::Char('e') => {
                self.cfg.eq_enabled = !self.cfg.eq_enabled;
                self.push_eq();
            }
            KeyCode::Char('p') => {
                let Some(a) = &mut self.audio else { return };
                a.preset = (a.preset + 1) % PRESETS.len();
                let (name, pre, bands) = PRESETS[a.preset];
                self.cfg.eq_preamp = pre;
                self.cfg.eq_bands = bands;
                self.cfg.eq_enabled = true;
                self.push_eq();
                self.toast(&format!("EQ preset: {name}"));
            }
            KeyCode::Char('1') => self.toggle_panel(1),
            KeyCode::Char('2') => self.toggle_panel(2),
            KeyCode::Char('3') => self.toggle_panel(3),
            KeyCode::Char('o') => self.open_options(),
            KeyCode::Home => self.seek_abs(0.0),
            KeyCode::Char('j') => self.pl_move(1),
            KeyCode::Char('k') => self.pl_move(-1),
            KeyCode::Enter => {
                let i = self.audio.as_ref().map(|a| a.pl_sel).unwrap_or(0);
                self.play_index(i);
            }
            _ => {}
        }
    }

    fn toggle_panel(&mut self, which: u8) {
        if let Some(a) = &mut self.audio {
            match which {
                1 => a.show_eq = !a.show_eq,
                2 => a.show_wave = !a.show_wave,
                _ => a.show_pl = !a.show_pl,
            }
            if (a.focus == Focus::Eq && !a.show_eq) || (a.focus == Focus::Playlist && !a.show_pl) {
                a.focus = Focus::Main;
            }
        }
    }

    fn seek_rel(&mut self, d: f64) {
        if let Some(Audio { player: Some(p), .. }) = &self.audio {
            p.seek_rel(d);
        }
    }

    fn seek_abs(&mut self, t: f64) {
        if let Some(Audio { player: Some(p), .. }) = &self.audio {
            p.seek(t);
        }
    }

    fn pl_move(&mut self, d: i64) {
        if let Some(a) = &mut self.audio {
            let n = a.playlist.len() as i64;
            a.pl_sel = (a.pl_sel as i64 + d).clamp(0, n - 1) as usize;
        }
    }

    fn eq_select(&mut self, d: i64) {
        if let Some(a) = &mut self.audio {
            a.eq_sel = (a.eq_sel as i64 + d).clamp(0, 10) as usize;
        }
    }

    fn eq_adjust(&mut self, d: f32) {
        let Some(a) = &self.audio else { return };
        let v = if a.eq_sel == 0 { &mut self.cfg.eq_preamp } else { &mut self.cfg.eq_bands[a.eq_sel - 1] };
        *v = if d.is_nan() { 0.0 } else { (*v + d).clamp(-12.0, 12.0) };
        self.cfg.eq_enabled = true;
        self.push_eq();
    }

    fn key_video(&mut self, k: KeyEvent) {
        let step = self.cfg.seek_step as f64;
        let inline = self.video.as_ref().and_then(|v| self.inline_mode(v.size));
        let Some(v) = &mut self.video else {
            self.screen = Screen::Browser;
            return;
        };
        v.last_key = Instant::now();
        let mode = v.mode;
        let p = &v.player;
        // Every key in the TUI also brings back the on-video progress bar.
        let in_term = matches!(mode, VideoMode::Embedded | VideoMode::Terminal);
        if !in_term {
            p.show_osd();
        }
        match k.code {
            KeyCode::Char(' ') | KeyCode::Char('c') => p.toggle_pause(),
            KeyCode::Left | KeyCode::Char('[') => p.seek_rel(-step),
            KeyCode::Right | KeyCode::Char(']') => p.seek_rel(step),
            KeyCode::PageDown | KeyCode::Char('{') => p.seek_rel(-step * 6.0),
            KeyCode::PageUp | KeyCode::Char('}') => p.seek_rel(step * 6.0),
            KeyCode::Home => p.seek(0.0),
            KeyCode::Char('n') => p.next(),
            KeyCode::Char('p') => p.prev(),
            KeyCode::Char('s') => {
                self.cfg.video_shuffle = !self.cfg.video_shuffle;
                p.set_shuffle(self.cfg.video_shuffle);
                self.cfg.save();
            }
            KeyCode::Char('r') => {
                self.cfg.video_loop = self.cfg.video_loop.next();
                p.set_loop(self.cfg.video_loop);
                self.cfg.save();
            }
            KeyCode::Char('f') | KeyCode::F(11) => match mode {
                VideoMode::Embedded | VideoMode::Terminal => self.switch_video_mode(VideoMode::Fullscreen),
                VideoMode::Fullscreen if inline.is_some() => self.switch_video_mode(inline.unwrap()),
                _ => p.toggle_fullscreen(),
            },
            KeyCode::Up | KeyCode::Char('+') | KeyCode::Char('=') => {
                self.cfg.volume = (self.cfg.volume + 5).min(200);
                p.set_volume(self.cfg.volume);
                self.cfg.save();
            }
            KeyCode::Down | KeyCode::Char('-') => {
                self.cfg.volume = self.cfg.volume.saturating_sub(5);
                p.set_volume(self.cfg.volume);
                self.cfg.save();
            }
            KeyCode::Esc if mode == VideoMode::Fullscreen && inline.is_some() => {
                self.switch_video_mode(inline.unwrap());
            }
            // VLC's own window is fullscreen: Esc leaves fullscreen (next Esc stops).
            KeyCode::Esc if !in_term && p.status().fullscreen => {
                p.toggle_fullscreen();
            }
            KeyCode::Char('q') | KeyCode::Esc | KeyCode::Char('v') | KeyCode::Backspace => {
                self.video = None;
                self.screen = Screen::Browser;
            }
            _ => {}
        }
    }

    // ------------------------------------------------------------------ options

    pub fn option_rows(&self, cat: usize) -> Vec<(Opt, &'static str, String)> {
        use crate::theme::Theme;
        let c = &self.cfg;
        let onoff = |b: bool| if b { "On".to_string() } else { "Off".to_string() };
        let vlc = if c.vlc_path.is_empty() {
            match &self.vlc_bin {
                Some(p) if vlc::is_bundled(p) => format!("auto · bundled ({})", p.display()),
                Some(p) => format!("auto · system ({})", p.display()),
                None => "auto (not found)".into(),
            }
        } else {
            c.vlc_path.clone()
        };
        let thumbs = match c.thumb_mode {
            crate::config::ThumbMode::Auto => format!(
                "Auto ({})",
                if self.image_proto.is_none() {
                    "ASCII art"
                } else if self.image_proto == Some(crate::thumbs::Proto::Kitty) {
                    "Kitty graphics"
                } else if self.thumbs.has_imgcat() {
                    "imgcat"
                } else {
                    "inline images, imgcat not installed"
                }
            ),
            crate::config::ThumbMode::Imgcat if !self.thumbs.has_imgcat() => {
                "imgcat (not installed: built-in protocol)".to_string()
            }
            m => m.label().to_string(),
        };
        let term_video = match (c.terminal_video, crate::termvideo::available()) {
            (false, _) => "Off (VLC window)".to_string(),
            (true, true) => "On".to_string(),
            (true, false) => "On · not available here (needs Kitty or Ghostty, not over SSH or in tmux)".to_string(),
        };
        let embed = match (&self.x11_window, c.embed_video) {
            (_, false) => "Off (separate VLC window)".to_string(),
            (Some(_), true) => "On (experimental)".to_string(),
            (None, true) => {
                "On · not available here (needs an X11 session and a terminal that sets WINDOWID)".to_string()
            }
        };
        let theme = format!("{}: {}", c.theme.name(), c.theme.blurb());
        let bright = if c.theme == Theme::System {
            format!("{} (from the desktop)", onoff(crate::theme::pal().bright_mode))
        } else {
            onoff(c.bright)
        };
        let hide = match c.hide_after() {
            None => "Off (always shown)".to_string(),
            Some(s) => format!("{s} s"),
        };
        let all = [
            (Opt::Theme, "Theme", theme),
            (Opt::Bright, "Bright", bright),
            (Opt::Logo, "Logo style", crate::ui::LOGO_STYLES[c.logo_style.min(5)].to_string()),
            (Opt::Motion, "Motion", onoff(c.motion)),
            (Opt::Thumbs, "Thumbnails", thumbs),
            (Opt::Hidden, "Show hidden files", onoff(c.show_hidden)),
            (Opt::SeekStep, "Seek step", format!("{} s", c.seek_step)),
            (Opt::Volume, "Volume", format!("{}%", c.volume)),
            (Opt::VizStyle, "Visualizer", crate::viz::STYLES[c.viz_style % crate::viz::STYLES.len()].to_string()),
            (Opt::Fullscreen, "Start videos in fullscreen", onoff(c.start_fullscreen)),
            (Opt::TermVideo, "Video in Kitty / Ghostty", term_video),
            (Opt::Embed, "Video inside terminal, X11 (beta)", embed),
            (Opt::Output, "Video output", if c.x11_output { "X11 (compatible)".into() } else { "Auto".into() }),
            (Opt::BarBelow, "Fullscreen bar below picture", onoff(c.bar_below)),
            (Opt::HideAfter, "Hide controls after", hide),
            (Opt::MusicDir, "Music folder", c.music_dir.clone()),
            (Opt::VideoDir, "Videos folder", c.video_dir.clone()),
            (Opt::PicturesDir, "Pictures folder", c.pictures_dir.clone()),
            (Opt::VlcPath, "VLC executable", vlc),
            (
                Opt::Network,
                "Network",
                if crate::offline::OFFLINE {
                    format!("OFFLINE · {}", crate::offline::sandbox().describe())
                } else {
                    "standard build (VLC networking available)".into()
                },
            ),
            (Opt::ClearCache, "Clear thumbnail cache", String::new()),
        ];
        all.into_iter().filter(|(o, _, _)| o.category() == cat).collect()
    }

    fn option_text(&mut self, o: Opt) -> Option<&mut String> {
        match o {
            Opt::MusicDir => Some(&mut self.cfg.music_dir),
            Opt::VideoDir => Some(&mut self.cfg.video_dir),
            Opt::PicturesDir => Some(&mut self.cfg.pictures_dir),
            Opt::VlcPath => Some(&mut self.cfg.vlc_path),
            _ => None,
        }
    }

    fn option_change(&mut self, o: Opt, dir: i32) {
        let c = &mut self.cfg;
        match o {
            Opt::Theme => {
                c.theme = c.theme.cycle(dir);
                crate::theme::apply(c.theme, c.bright);
            }
            Opt::Bright => {
                if c.theme == crate::theme::Theme::System {
                    self.toast("System follows the desktop's Bright setting");
                    return;
                }
                c.bright = !c.bright;
                crate::theme::apply(c.theme, c.bright);
            }
            Opt::Logo => {
                c.logo_style = (c.logo_style as i32 + dir).rem_euclid(crate::ui::LOGO_STYLES.len() as i32) as usize
            }
            Opt::Motion => c.motion = !c.motion,
            Opt::Fullscreen => c.start_fullscreen = !c.start_fullscreen,
            Opt::TermVideo => c.terminal_video = !c.terminal_video,
            Opt::Embed => c.embed_video = !c.embed_video,
            Opt::Output => c.x11_output = !c.x11_output,
            Opt::BarBelow => c.bar_below = !c.bar_below,
            Opt::HideAfter => {
                // Off, 2, 3, 5, 10 s.
                const STEPS: [u32; 5] = [0, 2, 3, 5, 10];
                let cur = STEPS.iter().position(|&s| s >= c.osd_timeout).unwrap_or(2) as i32;
                c.osd_timeout = STEPS[(cur + dir).clamp(0, STEPS.len() as i32 - 1) as usize];
            }
            Opt::Thumbs => {
                c.thumb_mode = if dir < 0 { c.thumb_mode.prev() } else { c.thumb_mode.next() };
                self.update_inline_mode();
            }
            Opt::Hidden => c.show_hidden = !c.show_hidden,
            Opt::SeekStep => {
                const STEPS: [u32; 6] = [5, 10, 15, 30, 60, 120];
                let cur = STEPS.iter().position(|&s| s >= c.seek_step).unwrap_or(1) as i32;
                c.seek_step = STEPS[(cur + dir).clamp(0, STEPS.len() as i32 - 1) as usize];
            }
            Opt::Volume => {
                c.volume = (c.volume as i32 + dir * 5).clamp(0, 200) as u32;
                if let Some(Audio { player: Some(p), .. }) = &self.audio {
                    p.set_volume(self.cfg.volume);
                }
            }
            Opt::VizStyle => {
                self.viz.cycle(dir > 0);
                self.cfg.viz_style = self.viz.style;
            }
            Opt::ClearCache => {
                self.thumbs.clear_cache();
                self.toast("Thumbnail cache cleared");
            }
            Opt::MusicDir | Opt::VideoDir | Opt::PicturesDir | Opt::VlcPath | Opt::Network => {}
        }
        self.cfg.save();
    }

    fn key_options(&mut self, k: KeyEvent) {
        let rows = self.option_rows(self.options.cat);
        let n = rows.len().max(1);
        let sel = self.options.sel.min(n - 1);
        let opt = rows.get(sel).map(|r| r.0);
        if let Some(buf) = &mut self.options.editing {
            match k.code {
                KeyCode::Enter => {
                    let v = buf.trim().to_string();
                    self.options.editing = None;
                    if let Some(o) = opt {
                        if let Some(t) = self.option_text(o) {
                            *t = v;
                        }
                        if o == Opt::VlcPath {
                            self.vlc_bin = vlc::find_vlc(&self.cfg);
                            self.thumbs = Thumbs::new(self.vlc_bin.clone());
                        }
                    }
                    self.cfg.save();
                }
                KeyCode::Esc => self.options.editing = None,
                KeyCode::Backspace => {
                    buf.pop();
                }
                KeyCode::Char(ch) => buf.push(ch),
                _ => {}
            }
            return;
        }
        let ncat = OPTION_CATS.len();
        if !self.options.page_focus {
            match k.code {
                KeyCode::Up | KeyCode::Char('k') => self.options.cat = (self.options.cat + ncat - 1) % ncat,
                KeyCode::Down | KeyCode::Char('j') => self.options.cat = (self.options.cat + 1) % ncat,
                KeyCode::Char(c @ '1'..='5') => self.options.cat = c as usize - '1' as usize,
                KeyCode::Right | KeyCode::Char('l') | KeyCode::Enter | KeyCode::Tab => {
                    self.options.page_focus = true;
                    self.options.sel = 0;
                }
                KeyCode::Esc | KeyCode::Backspace | KeyCode::Left | KeyCode::Char('h') => {
                    self.screen = self.options_return
                }
                KeyCode::Char('q') => self.quit = true,
                _ => {}
            }
            return;
        }
        match k.code {
            KeyCode::Up | KeyCode::Char('k') => self.options.sel = (sel + n - 1) % n,
            KeyCode::Down | KeyCode::Char('j') => self.options.sel = (sel + 1) % n,
            KeyCode::Char(c @ '1'..='5') => {
                self.options.cat = c as usize - '1' as usize;
                self.options.sel = 0;
            }
            KeyCode::Left | KeyCode::Char('h') => {
                if let Some(o) = opt {
                    if self.option_text(o).is_some() || o == Opt::Network || o == Opt::ClearCache {
                        self.options.page_focus = false;
                    } else {
                        self.option_change(o, -1);
                    }
                }
            }
            KeyCode::Right | KeyCode::Char('l') => {
                if let Some(o) = opt {
                    self.option_change(o, 1);
                }
            }
            KeyCode::Enter | KeyCode::Char(' ') => {
                if let Some(o) = opt {
                    if let Some(t) = self.option_text(o) {
                        let cur = t.clone();
                        self.options.editing = Some(cur);
                    } else {
                        self.option_change(o, 1);
                    }
                }
            }
            KeyCode::Tab | KeyCode::BackTab | KeyCode::Esc | KeyCode::Backspace => self.options.page_focus = false,
            KeyCode::Char('q') => self.quit = true,
            _ => {}
        }
    }
}

fn next_focus(a: &Audio, f: Focus) -> Focus {
    let order = [Focus::Main, Focus::Eq, Focus::Playlist];
    let mut i = order.iter().position(|x| *x == f).unwrap_or(0);
    for _ in 0..3 {
        i = (i + 1) % 3;
        let ok = match order[i] {
            Focus::Main => true,
            Focus::Eq => a.show_eq,
            Focus::Playlist => a.show_pl,
        };
        if ok {
            return order[i];
        }
    }
    Focus::Main
}

// ---------------------------------------------------------------------------
// Playlists
// ---------------------------------------------------------------------------

impl App {
    /// Open the Playlists screen (optionally on a given tab).
    pub fn open_playlists(&mut self, tab: Option<PlKind>) {
        if let Some(t) = tab {
            self.playlists.tab = t;
        }
        self.playlists.items_focus = false;
        self.refresh_playlists();
        self.screen = Screen::Playlists;
    }

    /// Re-read the playlist folder and the selected playlist's items.
    pub fn refresh_playlists(&mut self) {
        let st = &mut self.playlists;
        st.lists = playlist::list(&self.cfg, st.tab);
        st.sel = st.sel.min(st.lists.len().saturating_sub(1));
        st.items = st.lists.get(st.sel).map(|p| playlist::load(&p.path)).unwrap_or_default();
        st.item_sel = st.item_sel.min(st.items.len().saturating_sub(1));
        if st.items.is_empty() {
            st.items_focus = false;
        }
    }

    fn selected_playlist(&self) -> Option<Playlist> {
        self.playlists.lists.get(self.playlists.sel).cloned()
    }

    fn save_selected_items(&mut self) {
        if let Some(pl) = self.selected_playlist()
            && let Err(e) = playlist::save(&pl.path, &self.playlists.items)
        {
            self.toast_err(&format!("Could not save {}: {e}", pl.name));
        }
    }

    /// Play a saved playlist (or a playlist file) from item `start`.
    fn play_playlist(&mut self, kind: PlKind, items: Vec<PathBuf>, start: usize, name: String) {
        let want = kind.media();
        let total = items.len();
        // Keep the chosen item selected even if missing entries are dropped.
        let start_path = items.get(start).cloned();
        let list: Vec<PathBuf> = items.into_iter().filter(|p| media::kind_of(p) == want && p.is_file()).collect();
        let skipped = total - list.len();
        if list.is_empty() {
            self.toast(&format!("\"{name}\" has nothing playable"));
            return;
        }
        let start = start_path.and_then(|p| list.iter().position(|x| *x == p)).unwrap_or(0);
        match kind {
            PlKind::Music => self.play_audio_list(list, start, Some(name)),
            PlKind::Video => self.play_video_list(list, start, Some(name), Kind::Video),
        }
        if skipped > 0 {
            self.toast(&format!("{skipped} missing or unsupported item(s) skipped"));
        }
    }

    /// Enter on an .m3u/.m3u8/.pls file in the browser.
    pub fn open_playlist_file(&mut self, path: &Path) {
        let name = file_title(path);
        match playlist::kind_of_file(path) {
            Some(kind) => self.play_playlist(kind, playlist::load(path), 0, name),
            None => self.toast(&format!("\"{name}\" has nothing playable")),
        }
    }

    /// `p` in the browser: play a folder (recursively) or file as a playlist.
    fn play_all(&mut self, path: &Path, kind: Kind) {
        match kind {
            Kind::Audio | Kind::Video | Kind::Image => return self.browser_activate(),
            Kind::Playlist => return self.open_playlist_file(path),
            Kind::Other => return self.toast("Not a media file"),
            Kind::Dir | Kind::Parent => {}
        }
        let name = file_title(path);
        let music = playlist::collect(path, PlKind::Music, self.cfg.show_hidden);
        let video = playlist::collect(path, PlKind::Video, self.cfg.show_hidden);
        // Videos section prefers videos; elsewhere music first.
        let prefer_video = self.browser.cat == Category::Videos;
        let (kind, list) = match (music.is_empty(), video.is_empty()) {
            (true, true) => return self.toast("No music or videos in this folder"),
            (false, true) => (PlKind::Music, music),
            (true, false) => (PlKind::Video, video),
            (false, false) if prefer_video => (PlKind::Video, video),
            (false, false) => (PlKind::Music, music),
        };
        let n = list.len();
        match kind {
            PlKind::Music => self.play_audio_list(list, 0, Some(name)),
            PlKind::Video => self.play_video_list(list, 0, Some(name), Kind::Video),
        }
        self.toast(&format!(
            "Playing {n} {} from this folder",
            if kind == PlKind::Music { "tracks" } else { "videos" }
        ));
    }

    /// `a`: choose a playlist to add a file, folder or playlist file to.
    fn open_add_to(&mut self, path: &Path) {
        let music = playlist::collect(path, PlKind::Music, self.cfg.show_hidden);
        let video = playlist::collect(path, PlKind::Video, self.cfg.show_hidden);
        if music.is_empty() && video.is_empty() {
            return self.toast("Only music and video files can go in a playlist");
        }
        let mut choices = Vec::new();
        for (kind, items) in [(PlKind::Music, &music), (PlKind::Video, &video)] {
            if items.is_empty() {
                continue;
            }
            choices.push(AddChoice::New(kind));
            choices.extend(playlist::list(&self.cfg, kind).into_iter().map(AddChoice::Existing));
        }
        self.popup = Some(Popup::AddTo { music, video, choices, sel: 0 });
    }

    /// Append items to a playlist file, skipping ones already in it.
    fn add_items(&mut self, pl: &Playlist, items: &[PathBuf]) {
        let mut cur = playlist::load(&pl.path);
        let before = cur.len();
        for p in items {
            if !cur.contains(p) {
                cur.push(p.clone());
            }
        }
        let added = cur.len() - before;
        match playlist::save(&pl.path, &cur) {
            Ok(()) => {
                let what = if pl.kind == PlKind::Music { "track" } else { "video" };
                let dup = items.len() - added;
                let mut msg = format!("Added {added} {what}{} to \"{}\"", if added == 1 { "" } else { "s" }, pl.name);
                if dup > 0 {
                    msg.push_str(&format!(" ({dup} already in it)"));
                }
                self.toast(&msg);
            }
            Err(e) => self.toast_err(&format!("Could not save {}: {e}", pl.name)),
        }
        if self.screen == Screen::Playlists {
            self.refresh_playlists();
        }
    }

    fn key_popup(&mut self, k: KeyEvent) {
        let Some(popup) = self.popup.take() else { return };
        match popup {
            Popup::AddTo { music, video, choices, mut sel } => match k.code {
                KeyCode::Up | KeyCode::Char('k') => {
                    sel = sel.saturating_sub(1);
                    self.popup = Some(Popup::AddTo { music, video, choices, sel });
                }
                KeyCode::Down | KeyCode::Char('j') => {
                    sel = (sel + 1).min(choices.len().saturating_sub(1));
                    self.popup = Some(Popup::AddTo { music, video, choices, sel });
                }
                KeyCode::Enter => match choices.get(sel).cloned() {
                    Some(AddChoice::Existing(pl)) => {
                        let items = if pl.kind == PlKind::Music { music } else { video };
                        self.add_items(&pl, &items);
                    }
                    Some(AddChoice::New(kind)) => {
                        let items = if kind == PlKind::Music { music } else { video };
                        self.popup = Some(Popup::Input {
                            title: format!("New {} playlist", kind.label().to_lowercase()),
                            text: String::new(),
                            action: InputAction::NewPlaylist(kind, items),
                        });
                    }
                    None => {}
                },
                KeyCode::Esc | KeyCode::Char('q') => {}
                _ => self.popup = Some(Popup::AddTo { music, video, choices, sel }),
            },
            Popup::Input { title, mut text, action } => match k.code {
                KeyCode::Enter => match action {
                    InputAction::NewPlaylist(kind, items) => match playlist::create(&self.cfg, kind, &text) {
                        Ok(pl) => {
                            if items.is_empty() {
                                self.toast(&format!("Created \"{}\"", pl.name));
                            } else {
                                self.add_items(&pl, &items);
                            }
                            if self.screen == Screen::Playlists {
                                self.refresh_playlists();
                                if let Some(i) = self.playlists.lists.iter().position(|p| p.path == pl.path) {
                                    self.playlists.sel = i;
                                    self.refresh_playlists();
                                }
                            }
                        }
                        Err(e) => {
                            self.toast_err(&e);
                            self.popup =
                                Some(Popup::Input { title, text, action: InputAction::NewPlaylist(kind, items) });
                        }
                    },
                    InputAction::Rename(pl) => match playlist::rename(&pl, &text) {
                        Ok(_) => {
                            self.toast(&format!("Renamed to \"{}\"", playlist::sanitize(&text)));
                            self.refresh_playlists();
                        }
                        Err(e) => {
                            self.toast_err(&e);
                            self.popup = Some(Popup::Input { title, text, action: InputAction::Rename(pl) });
                        }
                    },
                },
                KeyCode::Esc => {}
                KeyCode::Backspace => {
                    text.pop();
                    self.popup = Some(Popup::Input { title, text, action });
                }
                KeyCode::Char(c) => {
                    if text.chars().count() < 80 {
                        text.push(c);
                    }
                    self.popup = Some(Popup::Input { title, text, action });
                }
                _ => self.popup = Some(Popup::Input { title, text, action }),
            },
            Popup::Confirm { text, delete, yes } => match k.code {
                KeyCode::Char('y') | KeyCode::Char('Y') => self.delete_playlist(&delete),
                KeyCode::Enter if yes => self.delete_playlist(&delete),
                KeyCode::Enter | KeyCode::Char('n') | KeyCode::Char('N') | KeyCode::Esc => {}
                KeyCode::Left
                | KeyCode::Right
                | KeyCode::Tab
                | KeyCode::BackTab
                | KeyCode::Char('h')
                | KeyCode::Char('l') => self.popup = Some(Popup::Confirm { text, delete, yes: !yes }),
                _ => self.popup = Some(Popup::Confirm { text, delete, yes }),
            },
            Popup::Menu { mut sel } => {
                let items = self.menu_items();
                match k.code {
                    KeyCode::Up | KeyCode::Char('k') => {
                        sel = (sel + items.len() - 1) % items.len();
                        self.popup = Some(Popup::Menu { sel });
                    }
                    KeyCode::Down | KeyCode::Char('j') | KeyCode::Tab => {
                        sel = (sel + 1) % items.len();
                        self.popup = Some(Popup::Menu { sel });
                    }
                    KeyCode::Enter | KeyCode::Right | KeyCode::Char('l') => {
                        self.run_menu(items[sel.min(items.len() - 1)])
                    }
                    KeyCode::Char(c @ '1'..='9') => {
                        let i = c as usize - '1' as usize;
                        if let Some(it) = items.get(i).copied() {
                            self.run_menu(it);
                        } else {
                            self.popup = Some(Popup::Menu { sel });
                        }
                    }
                    KeyCode::Esc | KeyCode::Left | KeyCode::F(2) | KeyCode::Char('q') => {}
                    _ => self.popup = Some(Popup::Menu { sel }),
                }
            }
        }
    }

    fn delete_playlist(&mut self, pl: &Playlist) {
        match std::fs::remove_file(&pl.path) {
            Ok(()) => self.toast(&format!("Deleted \"{}\"", pl.name)),
            Err(e) => self.toast_err(&format!("Could not delete: {e}")),
        }
        self.refresh_playlists();
    }

    pub fn menu_items(&self) -> Vec<MenuItem> {
        let mut v: Vec<MenuItem> = self.home_items().into_iter().map(MenuItem::Place).collect();
        v.extend([MenuItem::Options, MenuItem::Help, MenuItem::Quit]);
        v
    }

    fn run_menu(&mut self, it: MenuItem) {
        match it {
            MenuItem::Place(h) => self.open_place(h),
            MenuItem::Options => self.open_options(),
            MenuItem::Help => self.show_help = true,
            MenuItem::Quit => self.quit = true,
        }
    }

    /// Open a place of the PLACES pane (home, browser, menu, 1…9).
    pub fn open_place(&mut self, h: HomeItem) {
        if let Some(i) = self.home_items().iter().position(|x| *x == h) {
            self.home_sel = i;
        }
        match h {
            HomeItem::Playlists => self.open_playlists(None),
            HomeItem::NowPlaying => self.screen = Screen::Player,
            other => {
                if let Some(cat) = other.category() {
                    self.open_category(cat);
                }
            }
        }
    }

    fn key_playlists(&mut self, k: KeyEvent) {
        let shift = k.modifiers.contains(KeyModifiers::SHIFT);
        let st = &mut self.playlists;
        match k.code {
            // Tab moves between the panes (A5); 1 and 2 pick the tab.
            KeyCode::Tab | KeyCode::BackTab => {
                st.items_focus = !st.items_focus && !st.items.is_empty();
            }
            KeyCode::Char('1') | KeyCode::Char('2') => {
                st.tab = if k.code == KeyCode::Char('1') { PlKind::Music } else { PlKind::Video };
                st.sel = 0;
                st.item_sel = 0;
                st.items_focus = false;
                self.refresh_playlists();
            }
            // Move items within the playlist: Shift+↑/↓ or K/J.
            KeyCode::Up | KeyCode::Down | KeyCode::Char('K') | KeyCode::Char('J')
                if st.items_focus && (shift || matches!(k.code, KeyCode::Char('K') | KeyCode::Char('J'))) =>
            {
                let up = matches!(k.code, KeyCode::Up | KeyCode::Char('K'));
                let i = st.item_sel;
                let j = if up { i.checked_sub(1) } else { (i + 1 < st.items.len()).then_some(i + 1) };
                if let Some(j) = j {
                    st.items.swap(i, j);
                    st.item_sel = j;
                    self.save_selected_items();
                }
            }
            KeyCode::Up | KeyCode::Char('k') => {
                if st.items_focus {
                    st.item_sel = st.item_sel.saturating_sub(1);
                } else if st.sel > 0 {
                    st.sel -= 1;
                    st.item_sel = 0;
                    self.refresh_playlists();
                }
            }
            KeyCode::Down | KeyCode::Char('j') => {
                if st.items_focus {
                    st.item_sel = (st.item_sel + 1).min(st.items.len().saturating_sub(1));
                } else if st.sel + 1 < st.lists.len() {
                    st.sel += 1;
                    st.item_sel = 0;
                    self.refresh_playlists();
                }
            }
            KeyCode::Right | KeyCode::Char('l') if !st.items.is_empty() => st.items_focus = true,
            KeyCode::Left | KeyCode::Char('h') => st.items_focus = false,
            KeyCode::Enter => {
                if let Some(pl) = self.selected_playlist() {
                    let start = if self.playlists.items_focus { self.playlists.item_sel } else { 0 };
                    let items = self.playlists.items.clone();
                    self.play_playlist(pl.kind, items, start, pl.name);
                }
            }
            KeyCode::Char('n') => {
                let kind = st.tab;
                self.popup = Some(Popup::Input {
                    title: format!("New {} playlist", kind.label().to_lowercase()),
                    text: String::new(),
                    action: InputAction::NewPlaylist(kind, vec![]),
                });
            }
            // e renames (F2 is the menu everywhere, r is repeat as in the player).
            KeyCode::Char('e') => {
                if let Some(pl) = self.selected_playlist() {
                    self.popup = Some(Popup::Input {
                        title: "Rename playlist".into(),
                        text: pl.name.clone(),
                        action: InputAction::Rename(pl),
                    });
                }
            }
            KeyCode::Char('d') | KeyCode::Delete => {
                if st.items_focus {
                    if st.item_sel < st.items.len() {
                        st.items.remove(st.item_sel);
                        st.item_sel = st.item_sel.min(st.items.len().saturating_sub(1));
                        if st.items.is_empty() {
                            st.items_focus = false;
                        }
                        self.save_selected_items();
                    }
                } else if let Some(pl) = self.selected_playlist() {
                    self.popup = Some(Popup::Confirm {
                        text: format!("Delete playlist \"{}\"? Its media files are not touched.", pl.name),
                        delete: pl,
                        yes: false,
                    });
                }
            }
            KeyCode::Char('s') => {
                let on = match st.tab {
                    PlKind::Music => {
                        self.toggle_music_shuffle();
                        return;
                    }
                    PlKind::Video => {
                        self.cfg.video_shuffle = !self.cfg.video_shuffle;
                        self.cfg.video_shuffle
                    }
                };
                self.cfg.save();
                self.toast(if on { "Video shuffle on" } else { "Video shuffle off" });
            }
            KeyCode::Char('r') => match st.tab {
                PlKind::Music => self.cycle_music_loop(),
                PlKind::Video => {
                    self.cfg.video_loop = self.cfg.video_loop.next();
                    self.cfg.save();
                    self.toast(&format!("Video repeat: {}", self.cfg.video_loop.label().to_lowercase()));
                }
            },
            KeyCode::Char('o') => self.open_options(),
            KeyCode::Char('N') if self.audio.is_some() => self.screen = Screen::Player,
            KeyCode::Esc | KeyCode::Backspace => self.screen = Screen::Home,
            KeyCode::Char('q') => self.quit = true,
            _ => {}
        }
    }
}
