//! Test-only: draw screens into an off-screen buffer and write them as HTML,
//! to look at the UI without a terminal.
//!
//! VK_SNAPSHOT_DIR=/some/dir cargo test snapshot -- --ignored

use std::fmt::Write as _;

use ratatui::Terminal;
use ratatui::backend::TestBackend;
use ratatui::buffer::Buffer;
use ratatui::style::{Color, Modifier};

use crate::app::{App, Screen};

fn css(c: Color, fallback: &str) -> String {
    match c {
        Color::Rgb(r, g, b) => format!("#{r:02x}{g:02x}{b:02x}"),
        _ => fallback.to_string(),
    }
}

pub fn to_html(buf: &Buffer, title: &str) -> String {
    let mut out = String::new();
    let _ = write!(
        out,
        "<!doctype html><meta charset=utf-8><title>{title}</title><style>body{{margin:0;background:#000}}pre{{margin:0;font:16px/1.2 'DejaVu Sans Mono',monospace}}span{{white-space:pre}}</style><pre>"
    );
    let a = buf.area;
    for y in 0..a.height {
        for x in 0..a.width {
            let c = &buf[(x, y)];
            let fg = css(c.fg, "#d8d0d0");
            let bg = css(c.bg, "#000000");
            let b = if c.modifier.contains(Modifier::BOLD) { "font-weight:bold;" } else { "" };
            let sym = match c.symbol() {
                "<" => "&lt;",
                ">" => "&gt;",
                "&" => "&amp;",
                "" => " ",
                s => s,
            };
            let _ = write!(out, "<span style=\"color:{fg};background:{bg};{b}\">{sym}</span>");
        }
        out.push('\n');
    }
    out.push_str("</pre>");
    out
}

pub fn render(app: &mut App, w: u16, h: u16) -> Buffer {
    let mut t = Terminal::new(TestBackend::new(w, h)).unwrap();
    t.draw(|f| crate::ui::draw(f, app)).unwrap();
    t.backend().buffer().clone()
}

#[test]
#[ignore]
fn snapshot() {
    let Some(dir) = std::env::var_os("VK_SNAPSHOT_DIR") else { return };
    let dir = std::path::PathBuf::from(dir);
    let mut app = App::new();
    app.message = None;
    type Setup = Box<dyn Fn(&mut App)>;
    let shots: Vec<(&str, Setup)> = vec![
        ("home", Box::new(|a: &mut App| a.screen = Screen::Home)),
        (
            "browser",
            Box::new(|a: &mut App| {
                a.open_category(crate::media::Category::Videos);
            }),
        ),
        ("options", Box::new(|a: &mut App| a.screen = Screen::Options)),
        ("playlists", Box::new(|a: &mut App| a.open_playlists(None))),
        (
            "help",
            Box::new(|a: &mut App| {
                a.screen = Screen::Home;
                a.show_help = true;
            }),
        ),
        (
            "menu",
            Box::new(|a: &mut App| {
                a.screen = Screen::Home;
                a.popup = Some(crate::app::Popup::Menu { sel: 1 });
            }),
        ),
        (
            "confirm",
            Box::new(|a: &mut App| {
                a.open_playlists(None);
                a.popup = Some(crate::app::Popup::Confirm {
                    text: "Delete playlist \"Road trip\"? Its media files are not touched.".into(),
                    delete: crate::playlist::Playlist {
                        name: "Road trip".into(),
                        path: "/nonexistent".into(),
                        kind: crate::playlist::PlKind::Music,
                    },
                    yes: false,
                });
            }),
        ),
        (
            "bright",
            Box::new(|a: &mut App| {
                a.popup = None;
                crate::theme::apply(crate::theme::Theme::Entropy, true);
                a.open_category(crate::media::Category::Videos);
            }),
        ),
        (
            "cobalt_bars",
            Box::new(|a: &mut App| {
                crate::theme::apply(crate::theme::Theme::Cobalt, false);
                a.cfg.logo_style = 1;
                a.screen = Screen::Home;
            }),
        ),
        (
            "amber_bright_smpte",
            Box::new(|a: &mut App| {
                crate::theme::apply(crate::theme::Theme::Amber, true);
                a.cfg.logo_style = 3;
                a.screen = Screen::Home;
            }),
        ),
        (
            "mono_strip",
            Box::new(|a: &mut App| {
                crate::theme::apply(crate::theme::Theme::Mono, false);
                a.cfg.logo_style = 4;
                a.screen = Screen::Home;
            }),
        ),
        (
            "filter",
            Box::new(|a: &mut App| {
                crate::theme::apply(crate::theme::Theme::Entropy, false);
                a.open_category(crate::media::Category::Videos);
                a.on_key(ratatui::crossterm::event::KeyEvent::new(
                    ratatui::crossterm::event::KeyCode::Char('/'),
                    ratatui::crossterm::event::KeyModifiers::NONE,
                ));
                for c in "co".chars() {
                    a.on_key(ratatui::crossterm::event::KeyEvent::new(
                        ratatui::crossterm::event::KeyCode::Char(c),
                        ratatui::crossterm::event::KeyModifiers::NONE,
                    ));
                }
            }),
        ),
    ];
    for (name, setup) in shots {
        setup(&mut app);
        let buf = render(&mut app, 140, 42);
        std::fs::write(dir.join(format!("{name}.html")), to_html(&buf, name)).unwrap();
        app.show_help = false;
    }
}

/// Clicks go through the hit areas the last frame recorded: a single click
/// on a place selects it, a double click opens it, the Options button opens
/// Options and Back returns.
#[test]
fn mouse_clicks_follow_hits() {
    use ratatui::crossterm::event::{KeyModifiers, MouseButton, MouseEvent, MouseEventKind};
    let mut app = App::new();
    app.screen = Screen::Home;
    let click = |app: &mut App, hit: crate::app::Hit| {
        render(app, 140, 40);
        let r = app.hits.iter().rev().find(|(_, h)| *h == hit).map(|(r, _)| *r).expect("hit drawn");
        app.on_mouse(MouseEvent {
            kind: MouseEventKind::Down(MouseButton::Left),
            column: r.x,
            row: r.y,
            modifiers: KeyModifiers::NONE,
        });
    };
    click(&mut app, crate::app::Hit::Place(1));
    assert_eq!(app.home_sel, 1);
    assert_eq!(app.screen, Screen::Home);
    click(&mut app, crate::app::Hit::Place(1));
    assert_eq!(app.screen, Screen::Browser);
    click(&mut app, crate::app::Hit::Options);
    assert_eq!(app.screen, Screen::Options);
    click(&mut app, crate::app::Hit::OptionCat(2));
    assert_eq!(app.options.cat, 2);
    click(&mut app, crate::app::Hit::Back);
    assert_eq!(app.screen, Screen::Browser);
}

/// The buffer as terminal output (24-bit colour escape codes), for a real
/// terminal renderer to draw (README screenshots).
pub fn to_ansi(buf: &Buffer) -> String {
    let mut out = String::new();
    let a = buf.area;
    for y in 0..a.height {
        let mut last: Option<(Color, Color, bool)> = None;
        for x in 0..a.width {
            let c = &buf[(x, y)];
            if c.symbol().is_empty() {
                continue; // second half of a wide character
            }
            let style = (c.fg, c.bg, c.modifier.contains(Modifier::BOLD));
            if last != Some(style) {
                let rgb = |c: Color, d: (u8, u8, u8)| match c {
                    Color::Rgb(r, g, b) => (r, g, b),
                    _ => d,
                };
                let (fr, fg, fb) = rgb(style.0, (0xd8, 0xd0, 0xd0));
                let (br, bg, bb) = rgb(style.1, (0, 0, 0));
                let bold = if style.2 { "1" } else { "22" };
                let _ = write!(out, "\x1b[0;{bold};38;2;{fr};{fg};{fb};48;2;{br};{bg};{bb}m");
                last = Some(style);
            }
            out.push_str(c.symbol());
        }
        out.push_str("\x1b[0m");
        if y + 1 < a.height {
            out.push_str("\r\n");
        }
    }
    out
}

/// Four minutes of synthetic music at PCM_RATE: drums, bass, chords and a
/// melody, with quiet and loud sections (so the waveform has a shape).
fn demo_track(secs: f64) -> (Vec<i16>, Vec<i16>) {
    use std::f64::consts::TAU;
    let rate = crate::vlc::PCM_RATE as f64;
    let n = (secs * rate) as usize;
    let (mut l, mut r) = (Vec::with_capacity(n), Vec::with_capacity(n));
    let beat = 0.5; // 120 bpm
    // A minor, F, C, G: one chord a bar (4 beats).
    let roots = [55.0, 43.65, 65.41, 49.0];
    let chords: [[f64; 3]; 4] =
        [[220.0, 261.63, 329.63], [174.61, 220.0, 261.63], [261.63, 329.63, 392.0], [196.0, 246.94, 293.66]];
    let mut seed: u32 = 0x1234_5678;
    let mut prev_noise = 0.0;
    for i in 0..n {
        let t = i as f64 / rate;
        // Section loudness: intro, verse, chorus, verse, chorus, outro.
        let (drums, bass, lead, gain) = match t {
            t if t < 16.0 => (0.0, 0.0, 0.0, 0.5 + t / 32.0),
            t if t < 64.0 => (1.0, 1.0, 0.0, 0.8),
            t if t < 96.0 => (1.0, 1.0, 1.0, 1.0),
            t if t < 144.0 => (1.0, 1.0, 0.3, 0.8),
            t if t < 192.0 => (1.0, 1.0, 1.0, 1.0),
            t => (0.7, 1.0, 0.5, (1.0 - (t - 192.0) / (secs - 192.0)).max(0.0)),
        };
        let bar = ((t / (4.0 * beat)) as usize) % 4;
        let tb = t % beat; // time in the beat
        let kick = drums * 0.55 * (-tb * 22.0).exp() * (TAU * (45.0 * tb + 30.0 * (1.0 - (-tb * 30.0).exp()))).sin();
        seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        let noise = (seed >> 9) as f64 / (1u32 << 23) as f64 * 2.0 - 1.0;
        let hiss = noise - prev_noise; // crude high-pass: hi-hat
        prev_noise = noise;
        let th = (t + beat / 2.0) % beat;
        let hat = drums * 0.07 * (-th * 60.0).exp() * hiss;
        let snare = drums
            * 0.12
            * (-(t % (2.0 * beat) - beat).abs().max(0.0) * 40.0).exp()
            * noise
            * if t % (2.0 * beat) >= beat { 1.0 } else { 0.0 };
        let f = roots[bar];
        let bass_v = bass
            * 0.22
            * (1.0 - 0.5 * (tb / beat))
            * ((TAU * f * t).sin() + 0.5 * (TAU * 2.0 * f * t).sin() + 0.25 * (TAU * 3.0 * f * t).sin());
        let lfo = 0.75 + 0.25 * (TAU * 0.25 * t).sin();
        let pad: f64 =
            chords[bar].iter().map(|&c| (TAU * c * t).sin() + 0.3 * (TAU * 2.0 * c * t + 0.5).sin()).sum::<f64>()
                * 0.045
                * lfo;
        let step = ((t / (beat / 2.0)) as usize) % 8; // eighth notes
        let note = chords[bar][[0, 1, 2, 1, 2, 0, 2, 1][step]] * 2.0;
        let ts = t % (beat / 2.0);
        let lead_v = lead * 0.10 * (-ts * 6.0).exp() * ((TAU * note * t).sin() + 0.4 * (TAU * 3.0 * note * t).sin());
        let mono = kick + snare + bass_v;
        let left = gain * (mono + hat * 0.6 + pad * 1.2 + lead_v * 0.7);
        let right = gain * (mono + hat * 1.4 + pad * 0.8 + lead_v * 1.3);
        l.push((left.clamp(-1.0, 1.0) * 26000.0) as i16);
        r.push((right.clamp(-1.0, 1.0) * 26000.0) as i16);
    }
    (l, r)
}

/// Screens for the README, as terminal output. Uses the fixture home that
/// the snapshot script sets up (HOME, XDG_CONFIG_HOME):
///
/// VK_README_DIR=/some/dir cargo test readme_screens -- --ignored
#[test]
#[ignore]
fn readme_screens() {
    let Some(dir) = std::env::var_os("VK_README_DIR") else { return };
    let dir = std::path::PathBuf::from(dir);
    std::fs::create_dir_all(&dir).unwrap();
    let save = |name: &str, buf: &Buffer| std::fs::write(dir.join(format!("{name}.ans")), to_ansi(buf)).unwrap();
    let (w, h) = (120, 38);
    let home = crate::config::home_dir();
    let album = home.join("Music/Night Drive");
    let tracks: Vec<_> = std::fs::read_dir(&album)
        .unwrap()
        .map(|e| e.unwrap().path())
        .collect::<std::collections::BTreeSet<_>>()
        .into_iter()
        .collect();
    let len = 227.0;
    let (l, r) = demo_track(len);

    let mut app = App::new();
    crate::theme::apply(crate::theme::Theme::Entropy, false);

    // Home (without the "VLC was not found" message: no VLC where this runs)
    app.message = None;
    app.screen = Screen::Home;
    save("home", &render(&mut app, w, h));

    // Music player: main window, EQ, visualizer and playlist.
    app.demo_audio(tracks.clone(), 2, 83.0, len, crate::vlc::PcmStream::from_samples(l.clone(), r.clone()));
    // EQ preset "Rock" (p steps through the presets), so the sliders have a shape.
    for _ in 0..1 {
        app.on_key(ratatui::crossterm::event::KeyEvent::new(
            ratatui::crossterm::event::KeyCode::Char('p'),
            ratatui::crossterm::event::KeyModifiers::NONE,
        ));
    }
    app.message = None; // the "EQ preset" notice
    let ph = 46; // tall enough to show more of the playlist
    for _ in 0..12 {
        render(&mut app, w, ph);
        app.demo_viz_frames(1);
        std::thread::sleep(std::time::Duration::from_millis(30));
    }
    save("player", &render(&mut app, w, ph));

    // Fullscreen visualizer
    app.viz.style = crate::viz::STYLES.iter().position(|s| *s == "Mirror").unwrap();
    app.viz.fullscreen = true;
    for _ in 0..30 {
        render(&mut app, w, h);
        app.demo_viz_frames(1);
        std::thread::sleep(std::time::Duration::from_millis(30));
    }
    save("visualizer", &render(&mut app, w, h));
    app.viz.fullscreen = false;
    app.viz.style = 0;

    // Browser, in a folder of films
    app.open_category(crate::media::Category::Videos);
    let key = |app: &mut App, k| {
        app.on_key(ratatui::crossterm::event::KeyEvent::new(k, ratatui::crossterm::event::KeyModifiers::NONE))
    };
    key(&mut app, ratatui::crossterm::event::KeyCode::Enter); // Films
    key(&mut app, ratatui::crossterm::event::KeyCode::Down);
    key(&mut app, ratatui::crossterm::event::KeyCode::Down);
    save("browser", &render(&mut app, w, h));

    // Playlists
    app.open_playlists(None);
    save("playlists", &render(&mut app, w, h));

    // Options, Appearance
    app.on_key(ratatui::crossterm::event::KeyEvent::new(
        ratatui::crossterm::event::KeyCode::Char('o'),
        ratatui::crossterm::event::KeyModifiers::NONE,
    ));
    app.options.page_focus = true;
    save("options", &render(&mut app, w, h));

    // The home screen in every theme (Bright), for a gallery.
    app.audio = None;
    app.screen = Screen::Home;
    for (i, t) in crate::theme::THEMES.iter().filter(|t| **t != crate::theme::Theme::System).enumerate() {
        crate::theme::apply(*t, true);
        app.cfg.logo_style = [0, 1, 2, 3, 4, 5][i % 6];
        save(&format!("theme-{}", t.key()), &render(&mut app, 100, 30));
    }
    crate::theme::apply(crate::theme::Theme::Entropy, false);
}
