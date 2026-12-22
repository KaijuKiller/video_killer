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
