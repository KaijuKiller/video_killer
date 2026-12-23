//! Persistent options, stored as simple `key=value` lines in
//! `$XDG_CONFIG_HOME/video_killer/config` (or `~/.config/video_killer/config`).

use std::fs;
use std::path::PathBuf;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ThumbMode {
    Auto,
    Kitty,
    Imgcat,
    Ascii,
    Off,
}

impl ThumbMode {
    pub fn label(self) -> &'static str {
        match self {
            ThumbMode::Auto => "Auto",
            ThumbMode::Kitty => "Kitty graphics",
            ThumbMode::Imgcat => "imgcat",
            ThumbMode::Ascii => "ASCII art",
            ThumbMode::Off => "Off",
        }
    }
    pub fn next(self) -> Self {
        match self {
            ThumbMode::Auto => ThumbMode::Kitty,
            ThumbMode::Kitty => ThumbMode::Imgcat,
            ThumbMode::Imgcat => ThumbMode::Ascii,
            ThumbMode::Ascii => ThumbMode::Off,
            ThumbMode::Off => ThumbMode::Auto,
        }
    }
    pub fn prev(self) -> Self {
        match self {
            ThumbMode::Auto => ThumbMode::Off,
            ThumbMode::Kitty => ThumbMode::Auto,
            ThumbMode::Imgcat => ThumbMode::Kitty,
            ThumbMode::Ascii => ThumbMode::Imgcat,
            ThumbMode::Off => ThumbMode::Ascii,
        }
    }
    fn parse(s: &str) -> Self {
        match s {
            "kitty" => ThumbMode::Kitty,
            "imgcat" => ThumbMode::Imgcat,
            "ascii" => ThumbMode::Ascii,
            "off" => ThumbMode::Off,
            _ => ThumbMode::Auto,
        }
    }
    fn key(self) -> &'static str {
        match self {
            ThumbMode::Auto => "auto",
            ThumbMode::Kitty => "kitty",
            ThumbMode::Imgcat => "imgcat",
            ThumbMode::Ascii => "ascii",
            ThumbMode::Off => "off",
        }
    }
}

/// Playlist repeat mode.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum LoopMode {
    Off,
    All,
    One,
}

impl LoopMode {
    pub fn next(self) -> Self {
        match self {
            LoopMode::Off => LoopMode::All,
            LoopMode::All => LoopMode::One,
            LoopMode::One => LoopMode::Off,
        }
    }
    pub fn key(self) -> &'static str {
        match self {
            LoopMode::Off => "off",
            LoopMode::All => "all",
            LoopMode::One => "one",
        }
    }
    pub fn label(self) -> &'static str {
        match self {
            LoopMode::Off => "LOOP OFF",
            LoopMode::All => "LOOP ALL",
            LoopMode::One => "LOOP ONE",
        }
    }
    fn parse(s: &str) -> Self {
        match s {
            "all" => LoopMode::All,
            "one" => LoopMode::One,
            _ => LoopMode::Off,
        }
    }
}

#[derive(Clone, Debug)]
pub struct Config {
    /// Open videos fullscreen in their own VLC window (otherwise inside the terminal).
    pub start_fullscreen: bool,
    /// Draw the video inside the terminal window (X11 terminals).
    pub embed_video: bool,
    /// Kitty / Ghostty: play video inside the terminal (kitty graphics).
    pub terminal_video: bool,
    /// Force VLC's plain X11 video output (for systems where OpenGL output fails).
    pub x11_output: bool,
    pub bar_below: bool,
    pub osd_timeout: u32,
    pub thumb_mode: ThumbMode,
    pub show_hidden: bool,
    pub seek_step: u32,
    pub volume: u32,
    pub music_dir: String,
    pub video_dir: String,
    pub pictures_dir: String,
    pub vlc_path: String,
    pub eq_enabled: bool,
    pub eq_preamp: f32,
    pub eq_bands: [f32; 10],
    pub music_shuffle: bool,
    pub music_loop: LoopMode,
    pub video_shuffle: bool,
    pub video_loop: LoopMode,
    /// Visualizer style shown in the waveform panel (index into viz::STYLES).
    pub viz_style: usize,
    /// Colour theme (style guide F2) and its Bright variant.
    pub theme: crate::theme::Theme,
    pub bright: bool,
    /// Home screen logo style (index into ui::LOGO_STYLES; 0 = red, follows the theme).
    pub logo_style: usize,
    /// Animations (sliding controls, marquee, blinking): off holds everything still.
    pub motion: bool,
}

pub fn home_dir() -> PathBuf {
    std::env::var_os("HOME")
        .or_else(|| std::env::var_os("USERPROFILE"))
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."))
}

fn default_dir(name: &str) -> String {
    let p = home_dir().join(name);
    if p.is_dir() { p } else { home_dir() }.to_string_lossy().into_owned()
}

impl Default for Config {
    fn default() -> Self {
        Config {
            start_fullscreen: true,
            embed_video: false,
            terminal_video: true,
            x11_output: false,
            bar_below: true,
            osd_timeout: 3,
            thumb_mode: ThumbMode::Auto,
            show_hidden: false,
            seek_step: 10,
            volume: 100,
            music_dir: default_dir("Music"),
            video_dir: default_dir("Videos"),
            pictures_dir: default_dir("Pictures"),
            vlc_path: String::new(),
            eq_enabled: true,
            eq_preamp: 0.0,
            eq_bands: [0.0; 10],
            music_shuffle: false,
            music_loop: LoopMode::All,
            video_shuffle: false,
            video_loop: LoopMode::Off,
            viz_style: 0,
            // On Entropy_OS (a desktop palette exists) apps follow the desktop.
            theme: if crate::theme::desktop_has_palette() {
                crate::theme::Theme::System
            } else {
                crate::theme::Theme::Entropy
            },
            bright: false,
            logo_style: 0,
            motion: true,
        }
    }
}

pub fn config_dir() -> PathBuf {
    std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| home_dir().join(".config"))
        .join("video_killer")
}

pub fn cache_dir() -> PathBuf {
    std::env::var_os("XDG_CACHE_HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| home_dir().join(".cache"))
        .join("video_killer")
}

/// Bumped when a default changes in a way older saved configs must not override.
const CONFIG_VERSION: u32 = 3;

fn bool_val(v: &str) -> bool {
    matches!(v, "1" | "true" | "on" | "yes")
}

impl Config {
    pub fn load() -> Self {
        let mut c = Config::default();
        let Ok(text) = fs::read_to_string(config_dir().join("config")) else {
            return c;
        };
        let mut version = 0u32;
        for line in text.lines() {
            let line = line.trim();
            if line.starts_with('#') {
                continue;
            }
            let Some((k, v)) = line.split_once('=') else { continue };
            let (k, v) = (k.trim(), v.trim());
            match k {
                "config_version" => version = v.parse().unwrap_or(0),
                "start_fullscreen" => c.start_fullscreen = bool_val(v),
                "embed_video" => c.embed_video = bool_val(v),
                "terminal_video" => c.terminal_video = bool_val(v),
                "x11_output" => c.x11_output = bool_val(v),
                "bar_below" => c.bar_below = bool_val(v),
                "osd_timeout" => c.osd_timeout = v.parse().unwrap_or(3).min(30),
                "thumbnails" => c.thumb_mode = ThumbMode::parse(v),
                "show_hidden" => c.show_hidden = bool_val(v),
                "seek_step" => c.seek_step = v.parse().unwrap_or(10).clamp(1, 600),
                "volume" => c.volume = v.parse().unwrap_or(100).min(200),
                "music_dir" => c.music_dir = v.to_string(),
                "video_dir" => c.video_dir = v.to_string(),
                "pictures_dir" => c.pictures_dir = v.to_string(),
                "vlc_path" => c.vlc_path = v.to_string(),
                "eq_enabled" => c.eq_enabled = bool_val(v),
                "eq_preamp" => c.eq_preamp = v.parse().unwrap_or(0.0),
                "music_shuffle" => c.music_shuffle = bool_val(v),
                "music_loop" => c.music_loop = LoopMode::parse(v),
                "video_shuffle" => c.video_shuffle = bool_val(v),
                "video_loop" => c.video_loop = LoopMode::parse(v),
                "viz_style" => c.viz_style = v.parse().unwrap_or(0),
                "theme" => {
                    if let Some((t, b)) = crate::theme::Theme::parse(v) {
                        c.theme = t;
                        c.bright = b;
                    }
                }
                "logo_style" => c.logo_style = v.parse().unwrap_or(0),
                "motion" => c.motion = bool_val(v),
                "eq_bands" => {
                    for (i, b) in v.split_whitespace().take(10).enumerate() {
                        c.eq_bands[i] = b.parse().unwrap_or(0.0);
                    }
                }
                _ => {}
            }
        }
        if version < CONFIG_VERSION {
            // 0.2.0 saved "inside the terminal" as the default; go back to
            // fullscreen VLC with the overlay bar (embedding is opt-in now).
            c.start_fullscreen = true;
            c.embed_video = false;
        }
        c
    }

    /// The `theme` value as the style guide names it: "cobalt", "cobalt bright", "system".
    pub fn theme_value(&self) -> String {
        if self.bright && self.theme != crate::theme::Theme::System {
            format!("{} bright", self.theme.key())
        } else {
            self.theme.key().to_string()
        }
    }

    /// Seconds before video controls hide; None = never (option "Off").
    pub fn hide_after(&self) -> Option<u32> {
        (self.osd_timeout > 0).then_some(self.osd_timeout)
    }

    pub fn save(&self) {
        let dir = config_dir();
        let _ = fs::create_dir_all(&dir);
        let bands: Vec<String> = self.eq_bands.iter().map(|b| format!("{b:.1}")).collect();
        let text = format!(
            "# video_killer configuration\n\
             config_version={CONFIG_VERSION}\nstart_fullscreen={}\nembed_video={}\nx11_output={}\nbar_below={}\nosd_timeout={}\nthumbnails={}\nshow_hidden={}\n\
             seek_step={}\nvolume={}\nmusic_dir={}\nvideo_dir={}\npictures_dir={}\n\
             vlc_path={}\neq_enabled={}\neq_preamp={:.1}\neq_bands={}\n\
             music_shuffle={}\nmusic_loop={}\nvideo_shuffle={}\nvideo_loop={}\nviz_style={}\n\
             theme={}\nlogo_style={}\nmotion={}\nterminal_video={}\n",
            self.start_fullscreen,
            self.embed_video,
            self.x11_output,
            self.bar_below,
            self.osd_timeout,
            self.thumb_mode.key(),
            self.show_hidden,
            self.seek_step,
            self.volume,
            self.music_dir,
            self.video_dir,
            self.pictures_dir,
            self.vlc_path,
            self.eq_enabled,
            self.eq_preamp,
            bands.join(" "),
            self.music_shuffle,
            self.music_loop.key(),
            self.video_shuffle,
            self.video_loop.key(),
            self.viz_style,
            self.theme_value(),
            self.logo_style,
            self.motion,
            self.terminal_video,
        );
        let _ = fs::write(dir.join("config"), text);
    }
}
