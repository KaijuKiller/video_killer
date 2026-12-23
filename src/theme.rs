//! Colour roles and themes, following the Entropy style guide.
//!
//! Everything on screen is coloured by role (`pal().accent`, `pal().muted`…),
//! never by a literal colour. A theme swaps the values, never the roles.
//! Six themes, each calm (default) or Bright, plus System, which reads the
//! desktop palette (`$XDG_CONFIG_HOME/entropy/palette.toml`, then
//! `/etc/entropy/theme/palette.toml`) and reloads it on SIGUSR1.

use std::path::PathBuf;
use std::sync::RwLock;
use std::sync::atomic::{AtomicBool, Ordering};

use ratatui::style::Color;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pal {
    pub void: Color,
    pub bg: Color,
    pub surface: Color,
    pub raised: Color,
    pub border: Color,
    pub fg: Color,
    pub dim: Color,
    pub muted: Color,
    pub accent: Color,
    pub bright: Color,
    pub mid: Color,
    pub bar: Color,
    pub select: Color,
    pub ok: Color,
    pub warn: Color,
    pub error: Color,
    pub info: Color,
    /// Text on an accent fill (selected rows, buttons).
    pub on_accent: Color,
    /// Hottest tint for art (spectrum tops, peaks): bright towards white.
    pub hot: Color,
    /// Bright details: badge titles, heavy focus borders, edged selections.
    pub bright_mode: bool,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Theme {
    Entropy,
    Cobalt,
    Emerald,
    Amber,
    Amethyst,
    Mono,
    System,
}

pub const THEMES: [Theme; 7] =
    [Theme::Entropy, Theme::Cobalt, Theme::Emerald, Theme::Amber, Theme::Amethyst, Theme::Mono, Theme::System];

impl Theme {
    pub fn key(self) -> &'static str {
        match self {
            Theme::Entropy => "entropy",
            Theme::Cobalt => "cobalt",
            Theme::Emerald => "emerald",
            Theme::Amber => "amber",
            Theme::Amethyst => "amethyst",
            Theme::Mono => "mono",
            Theme::System => "system",
        }
    }
    pub fn name(self) -> &'static str {
        match self {
            Theme::Entropy => "Entropy",
            Theme::Cobalt => "Cobalt",
            Theme::Emerald => "Emerald",
            Theme::Amber => "Amber",
            Theme::Amethyst => "Amethyst",
            Theme::Mono => "Mono",
            Theme::System => "System",
        }
    }
    pub fn blurb(self) -> &'static str {
        match self {
            Theme::Entropy => "red & black (default)",
            Theme::Cobalt => "blue & black",
            Theme::Emerald => "green & black",
            Theme::Amber => "orange & black",
            Theme::Amethyst => "purple & black",
            Theme::Mono => "greys only",
            Theme::System => "follows the desktop",
        }
    }
    /// Parse a config value: "cobalt", "cobalt bright", "system".
    pub fn parse(s: &str) -> Option<(Theme, bool)> {
        let s = s.trim().to_ascii_lowercase();
        let (name, bright) = match s.strip_suffix("bright") {
            Some(n) => (n.trim().to_string(), true),
            None => (s, false),
        };
        THEMES.iter().find(|t| t.key() == name).map(|t| (*t, bright))
    }
    pub fn cycle(self, dir: i32) -> Theme {
        let i = THEMES.iter().position(|t| *t == self).unwrap_or(0) as i32;
        THEMES[(i + dir).rem_euclid(THEMES.len() as i32) as usize]
    }
}

const fn hex(v: u32) -> Color {
    Color::Rgb((v >> 16) as u8, (v >> 8) as u8, v as u8)
}

fn rgb(c: Color) -> (f32, f32, f32) {
    match c {
        Color::Rgb(r, g, b) => (r as f32, g as f32, b as f32),
        _ => (0.0, 0.0, 0.0),
    }
}

fn scale(c: Color, k: f32) -> Color {
    let (r, g, b) = rgb(c);
    Color::Rgb((r * k).round() as u8, (g * k).round() as u8, (b * k).round() as u8)
}

pub fn mix(a: Color, b: Color, t: f32) -> Color {
    let (ar, ag, ab) = rgb(a);
    let (br, bg, bb) = rgb(b);
    let m = |x: f32, y: f32| (x + (y - x) * t).round().clamp(0.0, 255.0) as u8;
    Color::Rgb(m(ar, br), m(ag, bg), m(ab, bb))
}

fn luminance(c: Color) -> f32 {
    let (r, g, b) = rgb(c);
    (0.299 * r + 0.587 * g + 0.114 * b) / 255.0
}

/// Calm Entropy, the built-in default.
pub const ENTROPY: Pal = Pal {
    void: hex(0x000000),
    bg: hex(0x0b0a0a),
    surface: hex(0x110e0f),
    raised: hex(0x1c1819),
    border: hex(0x8a1420),
    fg: hex(0xd8d0d0),
    dim: hex(0xaa9fa1),
    muted: hex(0x857b7d),
    accent: hex(0xd41f2f),
    bright: hex(0xff3d4f),
    mid: hex(0x8a1420),
    bar: hex(0x3b0a10),
    select: hex(0x3b0a10),
    ok: hex(0x7fa36b),
    warn: hex(0xd9a441),
    error: hex(0xd27891),
    info: hex(0x8a9bb3),
    on_accent: hex(0xffffff),
    hot: hex(0xff9ea7),
    bright_mode: false,
};

/// Entropy Bright.
pub const ENTROPY_BRIGHT: Pal = Pal {
    void: hex(0x000000),
    bg: hex(0x080404),
    surface: hex(0x0e0002),
    raised: hex(0x241214),
    border: hex(0x5a141e),
    fg: hex(0xece2e2),
    dim: hex(0xc0acac),
    muted: hex(0x877070),
    accent: hex(0xe11622),
    bright: hex(0xff4e4e),
    mid: hex(0xa8101b),
    bar: hex(0x7d0c12),
    select: hex(0x5a0a12),
    ok: hex(0x78c878),
    warn: hex(0xf0aa3c),
    error: hex(0xff4e4e),
    info: hex(0x8a9bb3),
    on_accent: hex(0xffffff),
    hot: hex(0xffa6a6),
    bright_mode: true,
};

fn finish(mut p: Pal) -> Pal {
    p.on_accent = if luminance(p.accent) > 0.55 { p.bg } else { hex(0xffffff) };
    p.hot = mix(p.bright, hex(0xffffff), 0.45);
    p
}

/// The palette of a built-in theme (System is resolved by `load_system`).
pub fn builtin(theme: Theme, bright: bool) -> Pal {
    // Calm ramps: bright, accent, mid, deep.
    let calm = |b: u32, a: u32, m: u32, d: u32| {
        finish(Pal {
            bright: hex(b),
            accent: hex(a),
            mid: hex(m),
            border: hex(m),
            bar: hex(d),
            select: hex(d),
            ..ENTROPY
        })
    };
    // Bright: tile background, accent, bright; the rest follows Entropy Bright's ratios.
    let loud = |bg: u32, a: u32, b: u32| {
        let accent = hex(a);
        finish(Pal {
            bg: hex(bg),
            surface: mix(hex(bg), accent, 0.04),
            raised: mix(hex(0x181818), accent, 0.12),
            border: scale(accent, 0.4),
            fg: hex(0xece6e6),
            dim: hex(0xc0b8b9),
            muted: hex(0x877e80),
            accent,
            bright: hex(b),
            mid: scale(accent, 0.75),
            bar: scale(accent, 0.56),
            select: scale(accent, 0.4),
            ..ENTROPY_BRIGHT
        })
    };
    match (theme, bright) {
        (Theme::Entropy | Theme::System, false) => ENTROPY,
        (Theme::Entropy | Theme::System, true) => ENTROPY_BRIGHT,
        (Theme::Cobalt, false) => calm(0x6fa3ff, 0x2f6fd4, 0x1f468a, 0x0a1a3b),
        (Theme::Cobalt, true) => loud(0x00040e, 0x2f6fe0, 0x5aa0ff),
        (Theme::Emerald, false) => calm(0x7fd88a, 0x3f9e4a, 0x24642c, 0x0e2a12),
        (Theme::Emerald, true) => loud(0x000e04, 0x16b85a, 0x4ee08a),
        (Theme::Amber, false) => calm(0xf2c063, 0xe0a43a, 0x8a5a14, 0x3b2608),
        (Theme::Amber, true) => loud(0x0e0800, 0xe8891a, 0xffb04e),
        (Theme::Amethyst, false) => calm(0xc48aff, 0x9a4fd4, 0x5a248a, 0x260a3b),
        (Theme::Amethyst, true) => loud(0x08000e, 0x9a3ee6, 0xc07cff),
        (Theme::Mono, false) => calm(0xece6e6, 0xb5abac, 0x3d3638, 0x1e1b1c),
        (Theme::Mono, true) => loud(0x0a0a0a, 0xc8c8c8, 0xffffff),
    }
}

fn parse_hex(v: &str) -> Option<Color> {
    let v = v.trim().trim_matches('"').trim_matches('\'');
    let h = v.strip_prefix('#')?;
    if h.len() != 6 {
        return None;
    }
    u32::from_str_radix(h, 16).ok().map(hex)
}

/// Read a desktop palette.toml. Unknown keys are ignored; missing ones fall
/// back to Entropy (calm, or Bright when `[meta] bright = true`).
pub fn parse_palette(text: &str) -> Pal {
    let mut section = String::new();
    let mut vals: Vec<(String, String)> = vec![];
    // Simple line parser that understands sections and `key = value`.
    for line in text.lines() {
        let t = line.trim();
        if t.is_empty() || t.starts_with('#') {
            continue;
        }
        if let Some(s) = t.strip_prefix('[').and_then(|s| s.strip_suffix(']')) {
            section = s.trim().to_string();
            continue;
        }
        let Some((k, v)) = t.split_once('=') else { continue };
        // Drop a trailing comment after a quoted value.
        let v = v.trim();
        let v = match v.strip_prefix('"') {
            Some(rest) => rest.split('"').next().unwrap_or("").to_string(),
            None => v.split_whitespace().next().unwrap_or("").to_string(),
        };
        let k = k.trim().trim_matches('"');
        let full = if section.is_empty() { k.to_string() } else { format!("{section}.{k}") };
        vals.push((full, v));
    }
    let get = |k: &str| vals.iter().rev().find(|(n, _)| n == k).map(|(_, v)| v.as_str());
    let bright = get("meta.bright").is_some_and(|v| v == "true");
    let mut p = if bright { ENTROPY_BRIGHT } else { ENTROPY };
    let fields: [(&str, &mut Color); 17] = [
        ("bg.void", &mut p.void),
        ("bg.base", &mut p.bg),
        ("bg.surface", &mut p.surface),
        ("bg.raised", &mut p.raised),
        ("bg.line", &mut p.border),
        ("fg.primary", &mut p.fg),
        ("fg.secondary", &mut p.dim),
        ("fg.muted", &mut p.muted),
        ("red.primary", &mut p.accent),
        ("red.bright", &mut p.bright),
        ("red.mid", &mut p.mid),
        ("red.dim", &mut p.bar),
        ("red.deep", &mut p.select),
        ("status.ok", &mut p.ok),
        ("status.warn", &mut p.warn),
        ("status.error", &mut p.error),
        ("status.info", &mut p.info),
    ];
    for (k, slot) in fields {
        if let Some(c) = get(k).and_then(parse_hex) {
            *slot = c;
        }
    }
    p.bright_mode = bright;
    finish(p)
}

pub fn system_palette_paths() -> Vec<PathBuf> {
    let user = std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| crate::config::home_dir().join(".config"))
        .join("entropy/palette.toml");
    vec![user, PathBuf::from("/etc/entropy/theme/palette.toml")]
}

/// True on Entropy_OS (a desktop palette exists): apps default to System there.
pub fn desktop_has_palette() -> bool {
    system_palette_paths().iter().any(|p| p.is_file())
}

fn load_system() -> Pal {
    for path in system_palette_paths() {
        if let Ok(text) = std::fs::read_to_string(&path) {
            return parse_palette(&text);
        }
    }
    ENTROPY
}

static PAL: RwLock<Pal> = RwLock::new(ENTROPY);
static CURRENT: RwLock<(Theme, bool)> = RwLock::new((Theme::Entropy, false));
static RELOAD: AtomicBool = AtomicBool::new(false);

/// The palette in use.
pub fn pal() -> Pal {
    *PAL.read().unwrap_or_else(|e| e.into_inner())
}

/// Switch to a theme (System reads the desktop palette now).
pub fn apply(theme: Theme, bright: bool) {
    let pal = if theme == Theme::System { load_system() } else { builtin(theme, bright) };
    *PAL.write().unwrap_or_else(|e| e.into_inner()) = pal;
    *CURRENT.write().unwrap_or_else(|e| e.into_inner()) = (theme, bright);
}

/// Called every tick: re-read the desktop palette after SIGUSR1.
/// Returns true when the palette was reloaded.
pub fn poll_reload() -> bool {
    if !RELOAD.swap(false, Ordering::Relaxed) {
        return false;
    }
    let (theme, bright) = *CURRENT.read().unwrap_or_else(|e| e.into_inner());
    apply(theme, bright);
    true
}

#[cfg(unix)]
pub fn install_reload_signal() {
    #[cfg(any(
        target_os = "macos",
        target_os = "ios",
        target_os = "freebsd",
        target_os = "openbsd",
        target_os = "netbsd",
        target_os = "dragonfly"
    ))]
    const SIGUSR1: i32 = 30;
    #[cfg(not(any(
        target_os = "macos",
        target_os = "ios",
        target_os = "freebsd",
        target_os = "openbsd",
        target_os = "netbsd",
        target_os = "dragonfly"
    )))]
    const SIGUSR1: i32 = 10;
    unsafe extern "C" {
        fn signal(sig: i32, handler: extern "C" fn(i32)) -> usize;
    }
    extern "C" fn on_usr1(_: i32) {
        // Only an atomic store: async-signal-safe.
        RELOAD.store(true, Ordering::Relaxed);
    }
    // SAFETY: the handler only performs an atomic store.
    unsafe {
        signal(SIGUSR1, on_usr1);
    }
}

#[cfg(not(unix))]
pub fn install_reload_signal() {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_names() {
        assert_eq!(Theme::parse("cobalt bright"), Some((Theme::Cobalt, true)));
        assert_eq!(Theme::parse("System"), Some((Theme::System, false)));
        assert_eq!(Theme::parse("ocean"), None);
    }

    #[test]
    fn palette_toml() {
        let p = parse_palette("[meta]\nbright = true\n[red]\nprimary = \"#2f6fe0\" # blue\nbogus = 1\n");
        assert!(p.bright_mode);
        assert_eq!(p.accent, hex(0x2f6fe0));
        assert_eq!(p.bg, ENTROPY_BRIGHT.bg);
        let calm = parse_palette("");
        assert_eq!(calm.accent, ENTROPY.accent);
        assert!(!calm.bright_mode);
    }

    #[test]
    fn light_accent_gets_dark_text() {
        assert_eq!(builtin(Theme::Mono, false).on_accent, ENTROPY.bg);
        assert_eq!(builtin(Theme::Entropy, false).on_accent, hex(0xffffff));
    }
}
