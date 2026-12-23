//! All drawing. Red on black.

use ratatui::Frame;
use ratatui::buffer::Buffer;
use ratatui::layout::{Constraint, Layout, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, BorderType, Borders, Clear, List, ListItem, Paragraph, Wrap};

use crate::app::{App, Audio, Focus, Hit, HomeItem, PRESETS, Screen};
use crate::config::ThumbMode;
use crate::dsp::{EQ_LABELS, eq_gain_at};
use crate::media::{Kind, fmt_secs, format_time, human_size};
use crate::theme::pal;
use crate::thumbs::{Thumb, ThumbState};
use crate::vlc::{PCM_RATE, PEAK_BLOCK, PlayState};

fn st(fg: Color) -> Style {
    Style::new().fg(fg).bg(pal().bg)
}

/// Bold, in the given colour, on bg.
fn bold(fg: Color) -> Style {
    st(fg).add_modifier(Modifier::BOLD)
}

/// Accent for key hints and the current place; bright in Bright themes (F2).
fn key_color() -> Color {
    let p = pal();
    if p.bright_mode { p.bright } else { p.accent }
}

/// A boxed pane titled in its top border (style guide A1/A2):
/// accent capitals (a badge in Bright), an optional count in muted on the
/// right, and an accent border only when focused (heavy in Bright).
fn pane<'a>(title: &str, count: Option<String>, focused: bool) -> Block<'a> {
    let p = pal();
    let border = if focused { p.accent } else { p.border };
    let title_span = if p.bright_mode {
        let bg = if focused { p.accent } else { p.bar };
        let fg = if focused { p.on_accent } else { p.fg };
        Span::styled(format!(" {} ", title.to_uppercase()), Style::new().bg(bg).fg(fg).add_modifier(Modifier::BOLD))
    } else {
        Span::styled(format!(" {} ", title.to_uppercase()), bold(p.accent))
    };
    let mut b = Block::new()
        .borders(Borders::ALL)
        .border_type(if focused && p.bright_mode { BorderType::Thick } else { BorderType::Plain })
        .border_style(st(border))
        .style(Style::new().bg(p.bg).fg(p.fg))
        .title(Line::from(title_span));
    if let Some(c) = count {
        b = b.title_top(Line::from(Span::styled(format!(" {c} "), st(p.muted))).right_aligned());
    }
    b
}

fn panel(title: &str, focused: bool) -> Block<'_> {
    pane(title, None, focused)
}

/// Row style for a selected list row: accent fill when its pane has focus,
/// select otherwise (A1).
fn sel_style(focused: bool) -> Style {
    let p = pal();
    if focused {
        Style::new().bg(p.accent).fg(p.on_accent).add_modifier(Modifier::BOLD)
    } else {
        Style::new().bg(p.select).fg(p.fg)
    }
}

fn put(buf: &mut Buffer, x: u16, y: u16, s: &str, style: Style, max_x: u16) {
    for (cx, ch) in (x..).zip(s.chars()) {
        if cx >= max_x {
            break;
        }
        if let Some(c) = buf.cell_mut((cx, y)) {
            c.set_char(ch).set_style(style);
        }
    }
}

/// Draw spans one after another; returns the x after the last one.
fn put_spans(buf: &mut Buffer, mut x: u16, y: u16, spans: &[(String, Style)], max_x: u16) -> u16 {
    for (s, style) in spans {
        put(buf, x, y, s, *style, max_x);
        x = x.saturating_add(s.chars().count() as u16);
    }
    x
}

fn width_of(s: &str) -> u16 {
    s.chars().count() as u16
}

fn truncate(s: &str, n: usize) -> String {
    if s.chars().count() <= n {
        s.to_string()
    } else if n <= 1 {
        "…".chars().take(n).collect()
    } else {
        let mut t: String = s.chars().take(n - 1).collect();
        t.push('…');
        t
    }
}

fn hit(app: &mut App, r: Rect, h: Hit) {
    app.hits.push((r, h));
}

pub fn draw(f: &mut Frame, app: &mut App) {
    let area = f.area();
    app.hits.clear();
    f.buffer_mut().set_style(area, Style::new().bg(pal().bg).fg(pal().fg));
    // Video inside the terminal: the picture covers the top of the window,
    // the controls sit directly underneath. No header/footer.
    if app.screen == Screen::Video
        && app
            .video
            .as_ref()
            .is_some_and(|v| matches!(v.mode, crate::app::VideoMode::Embedded | crate::app::VideoMode::Terminal))
    {
        draw_embedded_video(f, app, area);
        if app.show_help {
            draw_help(f, app, area);
        }
        return;
    }
    if app.screen == Screen::Player && app.viz.fullscreen && app.audio.is_some() {
        draw_viz_fullscreen(f, app, area);
        if app.show_help {
            draw_help(f, app, area);
        }
        draw_popup(f, app, area);
        return;
    }
    let now_playing_bar = app.audio.is_some() && app.screen != Screen::Player;
    let top_h = if area.height >= 14 { 3 } else { 1 };
    let [top, body, np, status, hints] = Layout::vertical([
        Constraint::Length(top_h),
        Constraint::Min(1),
        Constraint::Length(if now_playing_bar { 1 } else { 0 }),
        Constraint::Length(1),
        Constraint::Length(1),
    ])
    .areas(area);

    draw_top(f, app, top);
    match app.screen {
        Screen::Home => draw_home(f, app, body),
        Screen::Browser => draw_browser(f, app, body),
        Screen::Player => draw_player(f, app, body),
        Screen::Video => draw_video(f, app, body),
        Screen::Options => draw_options(f, app, body),
        Screen::Playlists => draw_playlists(f, app, body),
    }
    if now_playing_bar {
        draw_now_playing(f, app, np);
    }
    draw_status(f, app, status);
    draw_hints(f, app, hints);
    if app.show_help {
        draw_help(f, app, area);
    }
    draw_popup(f, app, area);
}

/// Where we are, as path segments; the last one is the current place.
fn place_path(app: &App) -> Vec<String> {
    match app.screen {
        Screen::Home => vec!["home".into()],
        Screen::Browser => {
            let mut v = vec![app.browser.cat.title().to_lowercase()];
            let root = app.category_dir(app.browser.cat);
            let cwd = &app.browser.cwd;
            match cwd.strip_prefix(&root) {
                Ok(rel) => v.extend(rel.iter().map(|c| c.to_string_lossy().into_owned())),
                Err(_) => v.push(cwd.display().to_string()),
            }
            v
        }
        Screen::Player => vec!["now playing".into()],
        Screen::Video => {
            let mut v = vec!["video".into()];
            if let Some(vd) = &app.video {
                v.push(crate::app::file_title(&vd.path));
            }
            v
        }
        Screen::Options => vec!["options".into(), crate::app::OPTION_CATS[app.options.cat].to_lowercase()],
        Screen::Playlists => vec!["playlists".into(), app.playlists.tab.label().to_lowercase()],
    }
}

/// Top box (A1 Pane layout): ◆ video_killer in the border, ◂ ▴ and the path
/// inside, the clock on the right; the Options button outside, to the right.
fn draw_top(f: &mut Frame, app: &mut App, area: Rect) {
    let p = pal();
    let btn_w: u16 = if area.width >= 50 { 11 } else { 0 };
    let box_area = Rect { width: area.width.saturating_sub(if btn_w > 0 { btn_w + 1 } else { 0 }), ..area };
    let clock = app.clock().to_string();
    let path = place_path(app);
    let buf = f.buffer_mut();

    let (row, inner_x, inner_r) = if area.height >= 3 {
        let mut name = vec![Span::styled(" ◆ ", bold(p.accent)), Span::styled("video_killer ", bold(p.fg))];
        if crate::offline::OFFLINE {
            let badge = if crate::offline::sandbox().enforced() { " offline " } else { " offline* " };
            name.push(Span::styled(badge, Style::new().bg(p.bar).fg(p.fg).add_modifier(Modifier::BOLD)));
            name.push(Span::styled(" ", st(p.border)));
        }
        let block = Block::new()
            .borders(Borders::ALL)
            .border_style(st(p.border))
            .style(Style::new().bg(p.bg).fg(p.fg))
            .title(Line::from(name));
        let inner = block.inner(box_area);
        ratatui::widgets::Widget::render(block, box_area, buf);
        (inner.y, inner.x + 1, inner.right().saturating_sub(1))
    } else {
        buf.set_style(area, Style::new().bg(p.bar).fg(p.dim));
        let x = put_spans(
            buf,
            area.x,
            area.y,
            &[
                (" ◆ ".into(), Style::new().bg(p.bar).fg(p.accent)),
                ("video_killer  ".into(), Style::new().bg(p.bar).fg(p.fg)),
            ],
            area.right(),
        );
        (area.y, x, area.right().saturating_sub(1))
    };
    let bg = if area.height >= 3 { p.bg } else { p.bar };

    // Navigation: ◂ back, ▴ parent folder (browser only).
    let can_up = app.screen == Screen::Browser && app.browser.cwd.parent().is_some();
    let nav = [("◂", true, Hit::Back), ("▴", can_up, Hit::Up)];
    let mut x = inner_x;
    let mut hits = vec![];
    for (sym, live, h) in nav {
        put(buf, x, row, sym, Style::new().bg(bg).fg(if live { p.dim } else { p.border }), inner_r);
        if live {
            hits.push((Rect { x: x.saturating_sub(1), y: row, width: 3, height: 1 }, h));
        }
        x += 2;
    }
    x += 1;

    // Path, shortened to …/last on narrow screens.
    let clock_w = width_of(&clock) + 1;
    let room = inner_r.saturating_sub(x + clock_w + 1) as usize;
    let sep = " › ";
    let mut segs = path.clone();
    let total =
        |s: &[String]| s.iter().map(|x| x.chars().count()).sum::<usize>() + sep.len() * s.len().saturating_sub(1);
    while segs.len() > 1 && total(&segs) > room {
        segs.remove(0);
        if segs[0] != "…" {
            segs.insert(0, "…".into());
            if segs.len() > 2 && total(&segs) > room {
                segs.remove(1);
            }
        }
    }
    let n = segs.len();
    for (i, s) in segs.iter().enumerate() {
        let last = i + 1 == n;
        let style = if last {
            Style::new().bg(bg).fg(key_color()).add_modifier(Modifier::BOLD)
        } else {
            Style::new().bg(bg).fg(p.dim)
        };
        let s =
            if last { truncate(s, room.saturating_sub(x.saturating_sub(inner_x) as usize).max(4)) } else { s.clone() };
        put(buf, x, row, &s, style, inner_r.saturating_sub(clock_w));
        x += width_of(&s);
        if !last {
            put(buf, x, row, sep, Style::new().bg(bg).fg(p.muted), inner_r);
            x += width_of(sep);
        }
    }
    put(buf, inner_r.saturating_sub(width_of(&clock)), row, &clock, Style::new().bg(bg).fg(p.dim), inner_r);

    // Options button: filled accent; in Bright also a bright edge.
    if btn_w > 0 {
        let b = Rect { x: area.right() - btn_w, y: area.y, width: btn_w, height: area.height };
        let fill = Style::new().bg(p.accent).fg(p.on_accent).add_modifier(Modifier::BOLD);
        buf.set_style(b, fill);
        if p.bright_mode && b.height >= 3 {
            let edge = Block::new()
                .borders(Borders::ALL)
                .border_type(BorderType::Plain)
                .border_style(Style::new().bg(p.accent).fg(p.bright));
            ratatui::widgets::Widget::render(edge, b, buf);
        }
        let label = "Options";
        let lx = b.x + (b.width - width_of(label)) / 2;
        put(buf, lx, b.y + b.height / 2, label, fill, b.right());
        hits.push((b, Hit::Options));
    }
    for (r, h) in hits {
        hit(app, r, h);
    }
}

/// Bracketed status field: [label] with brackets in mid (A1/F5).
fn field(label: &str) -> Vec<(String, Style)> {
    let p = pal();
    let on = Style::new().bg(p.bar);
    vec![("[".into(), on.fg(p.mid)), (label.to_string(), on.fg(p.fg)), ("]".into(), on.fg(p.mid))]
}

/// Status bar: one line on bar. Messages on the left (errors in the error
/// colour), bracketed fields on the right.
fn draw_status(f: &mut Frame, app: &App, area: Rect) {
    use crate::config::LoopMode;
    let p = pal();
    let on = Style::new().bg(p.bar);
    let buf = f.buffer_mut();
    buf.set_style(area, on.fg(p.dim));

    let left: String;
    let mut fields: Vec<String> = vec![];
    let loop_label = |l: LoopMode| match l {
        LoopMode::Off => "repeat off",
        LoopMode::All => "repeat all",
        LoopMode::One => "repeat one",
    };
    match app.screen {
        Screen::Home => {
            let places = app.home_items();
            let sel = places[app.home_sel.min(places.len() - 1)];
            left = format!("{} places · {}", places.len(), sel.label().to_lowercase());
        }
        Screen::Browser => {
            let n = app.browser.entries.iter().filter(|e| e.kind != Kind::Parent).count();
            let mut s = format!("{n} item{}", if n == 1 { "" } else { "s" });
            if let Some(e) = app.browser.selected()
                && !matches!(e.kind, Kind::Dir | Kind::Parent)
            {
                s.push_str(&format!(" · {} · {}", e.kind.label().to_lowercase(), human_size(e.size)));
            }
            left = s;
            if let Some(q) = &app.browser.filter {
                fields.push(format!("filter {q}"));
            }
            if app.cfg.show_hidden {
                fields.push("hidden shown".into());
            }
        }
        Screen::Player => {
            left = match &app.audio {
                Some(a) => format!(
                    "track {} of {}{}",
                    a.index + 1,
                    a.playlist.len(),
                    a.playlist_name.as_ref().map(|n| format!(" · {n}")).unwrap_or_default()
                ),
                None => String::new(),
            };
            fields.push(format!("shuffle {}", if app.cfg.music_shuffle { "●" } else { "○" }));
            fields.push(loop_label(app.cfg.music_loop).into());
            fields.push(format!("eq {}", if app.cfg.eq_enabled { "on" } else { "off" }));
        }
        Screen::Video => {
            left = match &app.video {
                Some(v) if v.list.len() > 1 => {
                    let n = v.list.iter().position(|x| x == &v.path).map(|i| i + 1).unwrap_or(1);
                    format!("video {n} of {}", v.list.len())
                }
                _ => "VLC window".into(),
            };
            fields.push(format!("shuffle {}", if app.cfg.video_shuffle { "●" } else { "○" }));
            fields.push(loop_label(app.cfg.video_loop).into());
        }
        Screen::Options => {
            left = "settings save as you change them · ~/.config/video_killer/config".into();
        }
        Screen::Playlists => {
            let st_ = &app.playlists;
            left = format!("{} playlists · {} items", st_.lists.len(), st_.items.len());
            let (sh, lp) = match st_.tab {
                crate::playlist::PlKind::Music => (app.cfg.music_shuffle, app.cfg.music_loop),
                crate::playlist::PlKind::Video => (app.cfg.video_shuffle, app.cfg.video_loop),
            };
            fields.push(format!("shuffle {}", if sh { "●" } else { "○" }));
            fields.push(loop_label(lp).into());
        }
    }
    if app.audio.is_some() || app.video.is_some() {
        fields.push(format!("vol {}%", app.cfg.volume));
    }

    // Fields, right-aligned.
    let spans: Vec<(String, Style)> = fields
        .iter()
        .enumerate()
        .flat_map(|(i, f)| {
            let mut v = field(f);
            if i > 0 {
                v.insert(0, (" ".into(), on));
            }
            v
        })
        .collect();
    let fw: u16 = spans.iter().map(|(s, _)| width_of(s)).sum();
    let fx = area.right().saturating_sub(fw + 1);
    put_spans(buf, fx, area.y, &spans, area.right());

    let max = fx.saturating_sub(2);
    match &app.message {
        Some((m, _)) => {
            let style = if app.message_is_error { on.fg(p.error) } else { on.fg(p.fg) }.add_modifier(Modifier::BOLD);
            let mark = if app.message_is_error { "✖ " } else { "● " };
            put(
                buf,
                area.x + 1,
                area.y,
                &truncate(&format!("{mark}{m}"), max.saturating_sub(area.x + 1) as usize),
                style,
                max,
            );
        }
        None => {
            put(buf, area.x + 1, area.y, &truncate(&left, max.saturating_sub(area.x + 1) as usize), on.fg(p.dim), max)
        }
    }
}

fn screen_hints(app: &App) -> Vec<(&'static str, &'static str)> {
    if let Some(q) = &app.browser.filter_typing
        && app.screen == Screen::Browser
    {
        let _ = q;
        return vec![("type", "filter"), ("⏎", "keep"), ("Esc", "clear")];
    }
    match app.screen {
        Screen::Home => vec![
            ("1-9", "place"),
            ("⏎", "open"),
            ("n", "now playing"),
            ("o", "options"),
            ("F2", "menu"),
            ("F1", "help"),
            ("q", "quit"),
        ],
        Screen::Browser => vec![
            ("⏎", "open"),
            ("←", "up"),
            ("/", "filter"),
            ("p", "play all"),
            ("a", "add to playlist"),
            (".", "hidden"),
            ("Esc", "home"),
            ("F1", "help"),
        ],
        Screen::Player => vec![
            ("z x c v b", "prev play pause stop next"),
            ("←→", "seek"),
            ("s r", "shuffle repeat"),
            ("w f", "visualizer full"),
            ("Tab", "pane"),
            ("Esc", "browse"),
            ("F1", "help"),
        ],
        Screen::Video => {
            vec![
                ("Space", "pause"),
                ("←→", "seek"),
                ("↑↓", "volume"),
                ("n p", "next prev"),
                ("f", "fullscreen"),
                ("q", "stop"),
            ]
        }
        Screen::Playlists => vec![
            ("1 2", "music video"),
            ("⏎", "play"),
            ("Tab", "pane"),
            ("n", "new"),
            ("e", "rename"),
            ("d", "delete"),
            ("s r", "shuffle repeat"),
            ("F1", "help"),
        ],
        Screen::Options => vec![("Tab", "pane"), ("↑↓", "select"), ("←→", "change"), ("⏎", "edit"), ("Esc", "back")],
    }
}

/// Key hints: key in accent bold, label in muted, " · " between (A1).
fn draw_hints(f: &mut Frame, app: &App, area: Rect) {
    let p = pal();
    let mut hints = screen_hints(app);
    if app.audio.is_none() {
        hints.retain(|(k, _)| *k != "n");
    }
    let buf = f.buffer_mut();
    let mut x = area.x + 1;
    for (i, (k, d)) in hints.iter().enumerate() {
        let need = width_of(k) + 1 + width_of(d) + if i > 0 { 3 } else { 0 };
        if x + need > area.right() {
            break;
        }
        if i > 0 {
            put(buf, x, area.y, " · ", st(p.border), area.right());
            x += 3;
        }
        x = put_spans(
            buf,
            x,
            area.y,
            &[(k.to_string(), bold(key_color())), (format!(" {d}"), st(p.muted))],
            area.right(),
        );
    }
}

fn draw_now_playing(f: &mut Frame, app: &App, area: Rect) {
    let Some(a) = &app.audio else { return };
    let p = pal();
    let buf = f.buffer_mut();
    buf.set_style(area, Style::new().bg(p.surface).fg(p.fg));
    let icon = match a.state() {
        PlayState::Playing => "▶",
        PlayState::Paused => "❚❚",
        _ => "■",
    };
    let (pos, len) = (a.position(), a.length());
    let lw = (area.width / 2).max(10);
    let x = put_spans(
        buf,
        area.x + 1,
        area.y,
        &[
            (format!("{icon} "), Style::new().bg(p.surface).fg(p.bright)),
            (a.title(), Style::new().bg(p.surface).fg(p.fg)),
        ],
        area.x + lw - 14,
    );
    let t = format!("  {} / {}", fmt_secs(pos), fmt_secs(len));
    put(buf, x.min(area.x + lw - 14), area.y, &t, Style::new().bg(p.surface).fg(p.dim), area.x + lw);
    let bar = Rect { x: area.x + lw + 1, y: area.y, width: area.width.saturating_sub(lw + 2), height: 1 };
    seek_bar(buf, bar, if len > 0.0 { pos / len } else { 0.0 }, p.surface);
}

// --------------------------------------------------------------------- home

const LOGO_FONT: &[(char, [&str; 5])] = &[
    ('V', ["█   █", "█   █", "█   █", " █ █ ", "  █  "]),
    ('I', ["███", " █ ", " █ ", " █ ", "███"]),
    ('D', ["████ ", "█   █", "█   █", "█   █", "████ "]),
    ('E', ["████", "█   ", "███ ", "█   ", "████"]),
    ('O', [" ███ ", "█   █", "█   █", "█   █", " ███ "]),
    ('_', ["    ", "    ", "    ", "    ", "████"]),
    ('K', ["█  █", "█ █ ", "██  ", "█ █ ", "█  █"]),
    ('L', ["█   ", "█   ", "█   ", "█   ", "████"]),
    ('R', ["████ ", "█   █", "████ ", "█  █ ", "█   █"]),
];

/// Home screen logo styles (Options › Appearance › Logo style).
pub const LOGO_STYLES: [&str; 6] =
    ["Red", "Colour bars", "One bar per letter", "Full SMPTE", "Test-card strip", "Horizontal bars"];

/// 75% colour bars: grey, yellow, cyan, green, magenta, red, blue.
const BARS: [Color; 7] = [
    Color::Rgb(191, 191, 191),
    Color::Rgb(191, 191, 0),
    Color::Rgb(0, 191, 191),
    Color::Rgb(0, 191, 0),
    Color::Rgb(191, 0, 191),
    Color::Rgb(191, 0, 0),
    Color::Rgb(0, 0, 191),
];
/// The reversed strip under the bars of the full pattern.
const CASTLE: [Color; 7] = [
    Color::Rgb(0, 0, 191),
    Color::Rgb(43, 43, 43),
    Color::Rgb(191, 0, 191),
    Color::Rgb(43, 43, 43),
    Color::Rgb(0, 191, 191),
    Color::Rgb(43, 43, 43),
    Color::Rgb(191, 191, 191),
];

/// Rows the logo needs in a style (the test-card strip adds one).
fn logo_rows(style: usize) -> u16 {
    if style == 4 { 6 } else { 5 }
}

fn draw_logo(buf: &mut Buffer, area: Rect, style: usize) {
    let p = pal();
    let text = "VIDEO_KILLER";
    let glyphs: Vec<&[&str; 5]> =
        text.chars().filter_map(|c| LOGO_FONT.iter().find(|(k, _)| *k == c).map(|(_, g)| g)).collect();
    let width: usize = glyphs.iter().map(|g| g[0].chars().count() + 1).sum::<usize>() - 1;
    if (area.width as usize) < width || area.height < 5 {
        let x = area.x + area.width.saturating_sub(12) / 2;
        put(buf, x, area.y, "VIDEO_KILLER", bold(p.accent), area.right());
        return;
    }
    let x0 = area.x + (area.width - width as u16) / 2;
    let band = |x: usize| (x * 7 / width).min(6);
    let red = [p.bright, p.accent, p.accent, p.mid, p.bar];
    for row in 0..5usize {
        let mut x = 0usize;
        for (li, g) in glyphs.iter().enumerate() {
            for ch in g[row].chars() {
                if ch != ' ' {
                    let fg = match style {
                        1 => BARS[band(x)],
                        2 => BARS[li % 7],
                        3 => (if row < 4 { BARS } else { CASTLE })[band(x)],
                        4 => Color::Rgb(232, 232, 232),
                        5 => BARS[row],
                        _ => red[row],
                    };
                    if let Some(c) = buf.cell_mut((x0 + x as u16, area.y + row as u16)) {
                        c.set_char('█').set_fg(fg).set_bg(p.bg);
                    }
                }
                x += 1;
            }
            x += 1;
        }
    }
    if style == 4 && area.height >= 6 {
        for x in 0..width {
            if let Some(c) = buf.cell_mut((x0 + x as u16, area.y + 5)) {
                c.set_char('▀').set_fg(BARS[band(x)]).set_bg(p.bg);
            }
        }
    }
}

/// The PLACES pane: numbered entries, the number is the shortcut (A1).
fn draw_places(f: &mut Frame, app: &mut App, area: Rect, focused: bool, current: Option<usize>) {
    let p = pal();
    let items = app.home_items();
    let block = pane("Places", None, focused);
    let inner = block.inner(area);
    f.render_widget(block, area);
    let mut hits = vec![];
    let buf = f.buffer_mut();
    for (i, it) in items.iter().enumerate() {
        let y = inner.y + i as u16;
        if y >= inner.bottom() {
            break;
        }
        let row = Rect { x: inner.x, y, width: inner.width, height: 1 };
        let sel = Some(i) == current;
        let base = if sel { sel_style(focused) } else { st(p.fg) };
        buf.set_style(row, base);
        let num = if sel { base } else { st(p.muted) };
        let icon = if sel { base } else { st(p.accent) };
        put_spans(
            buf,
            row.x,
            y,
            &[(format!(" {} ", i + 1), num), (format!("{} ", it.icon()), icon), (it.label().to_string(), base)],
            row.right(),
        );
        hits.push((row, Hit::Place(i)));
    }
    for (r, h) in hits {
        hit(app, r, h);
    }
}

fn kv<'a>(k: &str, v: impl Into<String>) -> Line<'a> {
    let p = pal();
    Line::from(vec![Span::styled(format!("{k:<10}"), st(p.muted)), Span::styled(v.into(), st(p.fg))])
}

fn draw_home(f: &mut Frame, app: &mut App, area: Rect) {
    let p = pal();
    let lrows = logo_rows(app.cfg.logo_style);
    let logo_h = if area.height > 20 { lrows + 2 } else { 0 };
    let [logo, rest] = Layout::vertical([Constraint::Length(logo_h), Constraint::Min(0)]).areas(area);
    if logo_h > 0 {
        draw_logo(f.buffer_mut(), Rect { y: logo.y + 1, height: lrows, ..logo }, app.cfg.logo_style);
    }

    let items = app.home_items();
    app.home_sel = app.home_sel.min(items.len() - 1);
    let places_w = if rest.width >= 60 { 26 } else { rest.width };
    let [places, preview] = Layout::horizontal([Constraint::Length(places_w), Constraint::Min(0)]).areas(rest);
    let sel_i = app.home_sel;
    draw_places(f, app, places, true, Some(sel_i));
    if preview.width < 20 {
        return;
    }

    // Right side: what the selected place holds.
    let sel = items[app.home_sel];
    let (lines, count): (Vec<Line>, Option<String>) = match sel {
        HomeItem::Videos | HomeItem::Music | HomeItem::Pictures | HomeItem::Files => {
            let cat = match sel {
                HomeItem::Videos => crate::media::Category::Videos,
                HomeItem::Music => crate::media::Category::Music,
                HomeItem::Pictures => crate::media::Category::Pictures,
                _ => crate::media::Category::Files,
            };
            let dir = app.category_dir(cat);
            let mut v = vec![Line::styled(dir.display().to_string(), st(p.dim)), Line::raw("")];
            let mut count = None;
            match crate::media::list_dir(&dir, cat, app.cfg.show_hidden) {
                Ok(entries) => {
                    let media: Vec<_> = entries.iter().filter(|e| e.kind != Kind::Parent).collect();
                    let n_media = media.iter().filter(|e| e.kind.playable()).count();
                    let n_dirs = media.iter().filter(|e| e.kind == Kind::Dir).count();
                    v.push(kv("files", n_media.to_string()));
                    v.push(kv("folders", n_dirs.to_string()));
                    v.push(Line::raw(""));
                    v.push(Line::styled("CONTENTS", bold(p.accent)));
                    for e in media.iter().take(preview.height.saturating_sub(9) as usize) {
                        v.push(Line::from(vec![
                            Span::styled(e.kind.icon(), st(p.accent)),
                            Span::styled(e.name.clone(), st(p.fg)),
                        ]));
                    }
                    count = Some(format!("{}", media.len()));
                }
                Err(e) => v.push(Line::styled(format!("cannot read: {e}"), st(p.error))),
            }
            (v, count)
        }
        HomeItem::Playlists => {
            let mut v = vec![];
            let mut total = 0;
            for kind in [crate::playlist::PlKind::Music, crate::playlist::PlKind::Video] {
                let lists = crate::playlist::list(&app.cfg, kind);
                total += lists.len();
                v.push(Line::from(vec![
                    Span::styled(kind.label().to_uppercase(), bold(p.accent)),
                    Span::styled(format!("  {}", lists.len()), st(p.muted)),
                ]));
                v.push(Line::styled(crate::playlist::dir(&app.cfg, kind).display().to_string(), st(p.dim)));
                for pl in lists.iter().take(6) {
                    v.push(Line::from(vec![Span::styled("≡ ", st(p.accent)), Span::styled(pl.name.clone(), st(p.fg))]));
                }
                if lists.is_empty() {
                    v.push(Line::styled("none yet · a in the browser adds music or videos", st(p.muted)));
                }
                v.push(Line::raw(""));
            }
            (v, Some(total.to_string()))
        }
        HomeItem::NowPlaying => match &app.audio {
            Some(a) => (
                vec![
                    Line::styled(a.title(), bold(p.fg)),
                    Line::raw(""),
                    kv("time", format!("{} / {}", fmt_secs(a.position()), fmt_secs(a.length()))),
                    kv("track", format!("{} of {}", a.index + 1, a.playlist.len())),
                ],
                None,
            ),
            None => (vec![], None),
        },
    };
    let block = pane(sel.label(), count, false);
    let inner = block.inner(preview);
    f.render_widget(block, preview);
    f.render_widget(
        Paragraph::new(lines).style(st(p.fg)),
        Rect { x: inner.x + 1, width: inner.width.saturating_sub(2), ..inner },
    );
}

// --------------------------------------------------------------------- browser

fn draw_browser(f: &mut Frame, app: &mut App, area: Rect) {
    let p = pal();
    // Narrow screens: the preview hides first, then the places (A1).
    let show_places = area.width >= 100;
    let show_preview = area.width >= 60;
    let places_w = if show_places { 22 } else { 0 };
    let [places, list_area, side] = Layout::horizontal([
        Constraint::Length(places_w),
        Constraint::Min(20),
        Constraint::Percentage(if show_preview { 40 } else { 0 }),
    ])
    .areas(area);
    if show_places {
        let cur = app.home_items().iter().position(|h| h.category() == Some(app.browser.cat));
        draw_places(f, app, places, false, cur);
    }

    let n = app.browser.entries.iter().filter(|e| e.kind != Kind::Parent).count();
    let title = app.browser.cat.title().to_string();
    let block = pane(&title, Some(n.to_string()), true);
    let inner = block.inner(list_area);
    let width = inner.width as usize;
    let items: Vec<ListItem> = app
        .browser
        .entries
        .iter()
        .map(|e| {
            let size = if matches!(e.kind, Kind::Dir | Kind::Parent) { String::new() } else { human_size(e.size) };
            let name_w = width.saturating_sub(size.len() + 4);
            let name = truncate(&e.name, name_w);
            let pad = width.saturating_sub(2 + name.chars().count() + size.len() + 1);
            let color = match e.kind {
                Kind::Dir | Kind::Parent => p.fg,
                Kind::Other => p.muted,
                _ => p.fg,
            };
            ListItem::new(Line::from(vec![
                Span::styled(e.kind.icon(), st(p.accent)),
                Span::styled(name, st(color)),
                Span::raw(" ".repeat(pad)),
                Span::styled(size, st(p.muted)),
            ]))
        })
        .collect();
    let empty = items.is_empty();
    let list = List::new(items).block(block).style(st(p.fg)).highlight_style(sel_style(true));
    f.render_stateful_widget(list, list_area, &mut app.browser.list);
    let offset = app.browser.list.offset();
    for row in 0..inner.height {
        let i = offset + row as usize;
        if i >= app.browser.entries.len() {
            break;
        }
        hit(app, Rect { y: inner.y + row, height: 1, ..inner }, Hit::FileRow(i));
    }
    if empty {
        let r = Rect { x: list_area.x + 2, y: list_area.y + 2, width: list_area.width.saturating_sub(4), height: 1 };
        let msg = if app.browser.filter.is_some() { "(nothing matches the filter)" } else { "(nothing here)" };
        f.render_widget(Paragraph::new(msg).style(st(p.muted)), r);
    }
    // Filter being typed: on the list's bottom border.
    if let Some(q) = &app.browser.filter_typing {
        let y = list_area.bottom().saturating_sub(1);
        let s = format!(" / {q}█ ");
        put(f.buffer_mut(), list_area.x + 2, y, &s, bold(key_color()), list_area.right().saturating_sub(1));
    }
    if !show_preview {
        return;
    }

    let block = pane("Preview", None, false);
    let inner = block.inner(side);
    f.render_widget(block, side);
    let entry = app.browser.selected().cloned();
    let Some(e) = entry else { return };
    let info_h = 8u16.min(inner.height / 2);
    let [thumb_area, info_area] = Layout::vertical([Constraint::Min(3), Constraint::Length(info_h)]).areas(inner);
    draw_preview(
        f,
        app,
        e.kind,
        &e.path,
        Rect { x: thumb_area.x + 1, width: thumb_area.width.saturating_sub(2), ..thumb_area },
    );

    let mut lines = vec![Line::styled(e.name.clone(), bold(p.fg))];
    lines.push(kv("type", e.kind.label().to_lowercase()));
    if !matches!(e.kind, Kind::Dir | Kind::Parent) {
        lines.push(kv("size", human_size(e.size)));
        if let Some(ext) = e.path.extension() {
            lines.push(kv("format", ext.to_string_lossy().to_uppercase()));
        }
    }
    if let Some(m) = e.modified {
        lines.push(kv("modified", format_time(m)));
    }
    let action = match e.kind {
        Kind::Video => "⏎ play · a add to playlist",
        Kind::Image => "⏎ view in VLC",
        Kind::Audio => "⏎ play · a add to playlist",
        Kind::Dir => "⏎ open · p play all · a add to playlist",
        Kind::Parent => "⏎ open folder",
        Kind::Playlist => "⏎ play playlist · a add its items",
        Kind::Other => "not a media file",
    };
    lines.push(Line::styled(action, st(p.dim)));
    f.render_widget(
        Paragraph::new(lines).wrap(Wrap { trim: true }).style(st(p.fg)),
        Rect { x: info_area.x + 1, width: info_area.width.saturating_sub(2), ..info_area },
    );
}

fn draw_preview(f: &mut Frame, app: &mut App, kind: Kind, path: &std::path::Path, area: Rect) {
    if area.width < 4 || area.height < 2 {
        return;
    }
    let mode = app.cfg.thumb_mode;
    if matches!(kind, Kind::Video | Kind::Image) && mode != ThumbMode::Off {
        // Wait until the selection settles before spawning VLC for a frame.
        if app.browser.sel_changed.elapsed().as_millis() < 120 {
            return;
        }
        match app.thumbs.get(path, kind) {
            ThumbState::Ready(t) => {
                if app.image_proto.is_some() {
                    app.image_req = Some((t, area));
                } else {
                    draw_ascii(f.buffer_mut(), area, &t);
                }
                return;
            }
            ThumbState::Pending => {
                let msg = "generating thumbnail…";
                let x = area.x + area.width.saturating_sub(msg.chars().count() as u16) / 2;
                put(f.buffer_mut(), x, area.y + area.height / 2, msg, st(pal().muted), area.right());
                return;
            }
            ThumbState::Failed => {}
        }
    }
    let art: &[&str] = match kind {
        Kind::Audio => &[
            "        ▄▄▄▄▄▄▄▄█",
            "        █      █",
            "        █      █",
            "        █      █",
            "     ▄▄▄█   ▄▄▄█",
            "    █████  █████",
            "     ▀▀▀    ▀▀▀ ",
        ],
        Kind::Video => &[
            "  ┌───────────────┐",
            "  │ ▓▓  ▓▓  ▓▓  ▓▓│",
            "  │               │",
            "  │      ▶        │",
            "  │               │",
            "  │ ▓▓  ▓▓  ▓▓  ▓▓│",
            "  └───────────────┘",
        ],
        Kind::Image => &[
            "  ┌───────────────┐",
            "  │        ▄▄     │",
            "  │       ▀▀▀▀    │",
            "  │   ▲           │",
            "  │  ▲▲▲  ▲       │",
            "  │ ▲▲▲▲▲▲▲▲      │",
            "  └───────────────┘",
        ],
        Kind::Dir | Kind::Parent => &[
            "  ▄▄▄▄▄▄           ",
            "  █████████████████",
            "  █               █",
            "  █               █",
            "  █               █",
            "  █████████████████",
        ],
        Kind::Playlist => &[
            "  ┌───────────────┐",
            "  │ ♪ ━━━━━━━━━   │",
            "  │ ♪ ━━━━━━━     │",
            "  │ ♪ ━━━━━━━━━━  │",
            "  │ ♪ ━━━━━━      │",
            "  └───────────────┘",
        ],
        Kind::Other => &["  ┌──────────┐", "  │ ░░░░░░░  │", "  │ ░░░░░    │", "  │ ░░░░░░░  │", "  └──────────┘"],
    };
    let h = art.len() as u16;
    let w = art.iter().map(|l| l.chars().count()).max().unwrap_or(0) as u16;
    let x = area.x + area.width.saturating_sub(w) / 2;
    let y = area.y + area.height.saturating_sub(h) / 2;
    for (i, l) in art.iter().enumerate() {
        if y + (i as u16) < area.bottom() {
            put(
                f.buffer_mut(),
                x,
                y + i as u16,
                l,
                st(if i % 2 == 0 { pal().accent } else { pal().mid }),
                area.right(),
            );
        }
    }
}

/// Coloured ASCII art thumbnail (fallback when the terminal shows no images).
pub fn draw_ascii(buf: &mut Buffer, area: Rect, t: &Thumb) {
    const RAMP: &[u8] = b" .:-=+*#%@";
    let aspect = t.w as f32 / t.h as f32;
    let mut cols = area.width as f32;
    let mut rows = cols / aspect / 2.0;
    if rows > area.height as f32 {
        rows = area.height as f32;
        cols = rows * 2.0 * aspect;
    }
    let (cols, rows) = (cols.max(1.0) as usize, rows.max(1.0) as usize);
    let x0 = area.x + (area.width - cols as u16) / 2;
    let y0 = area.y + (area.height - rows as u16) / 2;
    for r in 0..rows {
        let sy0 = r * t.h / rows;
        let sy1 = ((r + 1) * t.h / rows).max(sy0 + 1);
        for c in 0..cols {
            let sx0 = c * t.w / cols;
            let sx1 = ((c + 1) * t.w / cols).max(sx0 + 1);
            let mut acc = [0u32; 3];
            let mut n = 0;
            for y in sy0..sy1 {
                for x in sx0..sx1 {
                    let i = (y * t.w + x) * 3;
                    acc[0] += t.rgb[i] as u32;
                    acc[1] += t.rgb[i + 1] as u32;
                    acc[2] += t.rgb[i + 2] as u32;
                    n += 1;
                }
            }
            let (r8, g8, b8) = ((acc[0] / n) as u8, (acc[1] / n) as u8, (acc[2] / n) as u8);
            let lum = 0.299 * r8 as f32 + 0.587 * g8 as f32 + 0.114 * b8 as f32;
            let ch = RAMP[((lum / 256.0) * RAMP.len() as f32) as usize % RAMP.len()] as char;
            // Keep very dark pixels visible as a dim red texture.
            let fg = if lum < 24.0 { pal().bar } else { Color::Rgb(r8.max(30), g8, b8) };
            if let Some(cell) = buf.cell_mut((x0 + c as u16, y0 + r as u16)) {
                cell.set_char(if ch == ' ' { '.' } else { ch }).set_fg(fg).set_bg(pal().bg);
            }
        }
    }
}

// --------------------------------------------------------------------- audio player

const DIGITS: [[&str; 5]; 11] = [
    ["111", "101", "101", "101", "111"],
    ["001", "001", "001", "001", "001"],
    ["111", "001", "111", "100", "111"],
    ["111", "001", "111", "001", "111"],
    ["101", "101", "111", "001", "001"],
    ["111", "100", "111", "001", "111"],
    ["111", "100", "111", "101", "111"],
    ["111", "001", "001", "001", "001"],
    ["111", "101", "111", "101", "111"],
    ["111", "101", "111", "001", "111"],
    ["000", "000", "111", "000", "000"], // minus
];

/// Draw big half-block digits like `-03:45`. Returns width used.
fn big_time(buf: &mut Buffer, x: u16, y: u16, text: &str, color: Color, max_x: u16) -> u16 {
    let mut cx = x;
    for ch in text.chars() {
        if ch == ':' {
            put(buf, cx, y, "▄", st(color), max_x);
            put(buf, cx, y + 1, "▄", st(color), max_x);
            cx += 2;
            continue;
        }
        let idx = match ch {
            '0'..='9' => ch as usize - '0' as usize,
            '-' => 10,
            _ => {
                cx += 2;
                continue;
            }
        };
        let g = DIGITS[idx];
        for row in 0..3 {
            for col in 0..3 {
                let top = g[row * 2].as_bytes()[col] == b'1';
                let bot = row * 2 + 1 < 5 && g[row * 2 + 1].as_bytes()[col] == b'1';
                let c = match (top, bot) {
                    (true, true) => '█',
                    (true, false) => '▀',
                    (false, true) => '▄',
                    _ => ' ',
                };
                if c != ' ' {
                    put(buf, cx + col as u16, y + row as u16, &c.to_string(), st(color), max_x);
                }
            }
        }
        cx += 4;
    }
    cx - x
}

fn seek_bar(buf: &mut Buffer, r: Rect, frac: f64, bg: Color) {
    if r.width < 3 {
        return;
    }
    let w = r.width as usize;
    let knob = ((frac.clamp(0.0, 1.0)) * (w - 1) as f64).round() as usize;
    for i in 0..w {
        let (ch, fg) = if i == knob {
            ('◆', pal().bright)
        } else if i < knob {
            ('━', pal().accent)
        } else {
            ('─', pal().mid)
        };
        if let Some(c) = buf.cell_mut((r.x + i as u16, r.y)) {
            c.set_char(ch).set_fg(fg).set_bg(bg);
        }
    }
}

fn spectrum(buf: &mut Buffer, r: Rect, bars: &[f32], peaks: &[(f32, std::time::Instant)]) {
    const EIGHTHS: [char; 9] = [' ', '▁', '▂', '▃', '▄', '▅', '▆', '▇', '█'];
    let h = r.height as usize;
    for (i, &v) in bars.iter().enumerate() {
        let x = r.x + (i * 3) as u16;
        if x + 1 >= r.right() {
            break;
        }
        let level = (v * (h * 8) as f32).round() as usize;
        let pk = peaks.get(i).map(|p| (p.0 * (h * 8) as f32).round() as usize).unwrap_or(0);
        for row in 0..h {
            let y = r.bottom() - 1 - row as u16;
            let fill = level.saturating_sub(row * 8).min(8);
            let frac = row as f32 / h.max(1) as f32;
            let color = if frac < 0.35 {
                pal().mid
            } else if frac < 0.7 {
                pal().accent
            } else if frac < 0.9 {
                pal().bright
            } else {
                pal().hot
            };
            let mut ch = EIGHTHS[fill];
            let mut fg = color;
            if fill < 8 && pk > 0 && pk / 8 == row && pk > level {
                ch = '▔';
                fg = pal().hot;
                if pk % 8 < 4 {
                    ch = '▁';
                }
            }
            for dx in 0..2 {
                if let Some(c) = buf.cell_mut((x + dx, y)) {
                    c.set_char(ch).set_fg(fg).set_bg(pal().bg);
                }
            }
        }
    }
}

use crate::viz::Braille;

fn draw_player(f: &mut Frame, app: &mut App, area: Rect) {
    if app.audio.is_none() {
        f.render_widget(Paragraph::new("Nothing is playing.").style(st(pal().muted)), area);
        return;
    }
    let width = area.width.min(100);
    let area = Rect { x: area.x + (area.width - width) / 2, width, ..area };

    let (show_eq, show_wave, show_pl) = {
        let a = app.audio.as_ref().unwrap();
        (a.show_eq, a.show_wave, a.show_pl)
    };
    let mut spec_h: u16 = 4;
    let mut eq_h: u16 = if show_eq { 11 } else { 0 };
    let mut wave_h: u16 = if show_wave { 8 } else { 0 };
    let pl_min: u16 = if show_pl { 5 } else { 0 };
    // Shrink panels on small terminals.
    let need = |s: u16, e: u16, w: u16| 7 + s + e + w + pl_min;
    while need(spec_h, eq_h, wave_h) > area.height {
        if wave_h > 6 {
            wave_h -= 1;
        } else if eq_h > 7 {
            eq_h -= 1;
        } else if spec_h > 2 {
            spec_h -= 1;
        } else if wave_h > 0 {
            wave_h = 0;
        } else if eq_h > 0 {
            eq_h = 0;
        } else {
            break;
        }
    }
    // Spare rows: half go to the visualizer (up to 8 more).
    if wave_h > 0 {
        let used = 7 + spec_h + eq_h + wave_h + pl_min + 3;
        wave_h += (area.height.saturating_sub(used) / 2).min(8);
    }
    let main_h = 7 + spec_h;
    let [main, eq, wave, pl] = Layout::vertical([
        Constraint::Length(main_h),
        Constraint::Length(eq_h),
        Constraint::Length(wave_h),
        Constraint::Min(0),
    ])
    .areas(area);

    // Spectrum bar count depends on width: computed before drawing.
    let left_w = (main.width.saturating_sub(2) as f32 * 0.42) as u16;
    app.set_bar_count(((left_w + 1) / 3).max(4) as usize);

    let cfg = app.cfg.clone();
    let a = app.audio.as_ref().unwrap();
    let mut hits = draw_main_window(f.buffer_mut(), a, &cfg, main, spec_h, left_w);
    if eq_h > 0 {
        draw_eq_window(f.buffer_mut(), a, &cfg, eq);
    }
    if wave_h > 0 {
        draw_viz_panel(f.buffer_mut(), a, &mut app.viz, wave);
    }
    if show_pl && pl.height >= 3 {
        hits.extend(draw_playlist(f, a, pl));
    }
    for (r, h) in hits {
        hit(app, r, h);
    }
}

/// The player pane; returns its clickable parts (seek bar, transport buttons).
fn draw_main_window(
    buf: &mut Buffer,
    a: &Audio,
    cfg: &crate::config::Config,
    r: Rect,
    spec_h: u16,
    left_w: u16,
) -> Vec<(Rect, Hit)> {
    let mut hits = vec![];
    let block = panel("Player", a.focus == Focus::Main);
    let inner = block.inner(r);
    ratatui::widgets::Widget::render(block, r, buf);
    if inner.width < 20 || inner.height < 5 {
        return hits;
    }
    let state = a.state();
    let (pos, len) = (a.position(), a.length());

    // Left: state + big time + spectrum
    let icon = match state {
        PlayState::Playing => "▶",
        PlayState::Paused => "❚❚",
        PlayState::Opening => "…",
        PlayState::Stopped => "■",
    };
    // Paused time blinks, unless Motion is off (F7).
    let blink_off = cfg.motion && state == PlayState::Paused && (a.started.elapsed().as_millis() / 500) % 2 == 1;
    put(
        buf,
        inner.x + 1,
        inner.y + 1,
        icon,
        st(if state == PlayState::Playing { pal().bright } else { pal().muted }),
        inner.right(),
    );
    let shown = if a.remaining && len > 0.0 { len - pos } else { pos };
    let mut t = fmt_secs(shown);
    if a.remaining && len > 0.0 {
        t = format!("-{t}");
    }
    if !blink_off {
        big_time(buf, inner.x + 4, inner.y, &t, pal().bright, inner.x + left_w);
    }
    let spec = Rect { x: inner.x + 1, y: inner.y + 3, width: left_w.saturating_sub(1), height: spec_h };
    spectrum(buf, spec, &a.bars, &a.peaks);

    // Right: marquee + info + volume + flags
    let rx = inner.x + left_w + 1;
    let rw = inner.right().saturating_sub(rx + 1);
    let right = inner.right() - 1;
    for y in inner.y..inner.y + 3 + spec_h {
        put(buf, rx - 1, y, "│", st(pal().bar), inner.right());
    }
    let full =
        format!("{}. {} ({})   ***   ", a.index + 1, a.title(), if len > 0.0 { fmt_secs(len) } else { "--:--".into() });
    let chars: Vec<char> = full.chars().collect();
    let text: String = if !cfg.motion {
        truncate(full.trim_end_matches(&[' ', '*'][..]), rw.saturating_sub(1) as usize)
    } else if chars.len() - 9 <= rw as usize {
        full.trim_end_matches(&[' ', '*'][..]).to_string()
    } else {
        let off = (a.started.elapsed().as_millis() / 180) as usize % chars.len();
        (0..rw as usize).map(|i| chars[(off + i) % chars.len()]).collect()
    };
    buf.set_style(Rect { x: rx, y: inner.y, width: rw, height: 1 }, Style::new().bg(pal().surface));
    put(buf, rx + 1, inner.y, &text, Style::new().fg(pal().fg).bg(pal().surface), right);

    let kbps = if len > 0.0 { (a.file_size as f64 * 8.0 / len / 1000.0).round() as u64 } else { 0 };
    let ext = a.path().extension().map(|e| e.to_string_lossy().to_uppercase()).unwrap_or_default();
    let info = format!(
        "{} kbps  {}  {}/{}",
        if kbps > 0 { kbps.to_string() } else { "---".into() },
        ext,
        a.index + 1,
        a.playlist.len()
    );
    put(buf, rx + 1, inner.y + 1, &info, st(pal().accent), right);

    // Volume slider
    let vol_label = format!("VOL {:>3}% ", cfg.volume);
    put(buf, rx + 1, inner.y + 2, &vol_label, st(pal().muted), right);
    let vx = rx + 1 + vol_label.len() as u16;
    let vw = right.saturating_sub(vx + 1).min(30);
    let filled = (cfg.volume as f32 / 200.0 * vw as f32).round() as u16;
    for i in 0..vw {
        let (ch, fg) = if i < filled {
            ('▮', if i as f32 / vw as f32 > 0.5 { pal().bright } else { pal().accent })
        } else {
            ('▯', pal().bar)
        };
        put(buf, vx + i, inner.y + 2, &ch.to_string(), st(fg), right);
    }

    let flag = |on: bool, s: &str| -> (String, Style) {
        (
            format!("[{s}]"),
            if on {
                Style::new().fg(pal().on_accent).bg(pal().accent).add_modifier(Modifier::BOLD)
            } else {
                st(pal().mid)
            },
        )
    };
    let mut fx = rx + 1;
    for (txt, style) in [
        flag(cfg.music_shuffle, "SHUFFLE"),
        flag(cfg.music_loop != crate::config::LoopMode::Off, cfg.music_loop.label()),
        flag(cfg.eq_enabled, "EQ"),
        flag(a.remaining, "-TIME"),
    ] {
        put(buf, fx, inner.y + 4, &txt, style, right);
        fx += txt.len() as u16 + 1;
    }
    let pcm = a.pcm.data.lock().unwrap();
    let analysed = if pcm.done {
        "analysis: complete".to_string()
    } else if len > 0.0 {
        format!("analysis: {:>3.0}%", (pcm.len() as f64 / PCM_RATE as f64 / len * 100.0).min(99.0))
    } else {
        "analysis: …".to_string()
    };
    drop(pcm);
    if spec_h >= 3 {
        put(buf, rx + 1, inner.y + 5, &analysed, st(pal().muted), right);
    }
    if spec_h >= 4 {
        let preset = PRESETS[a.preset].0;
        put(buf, rx + 1, inner.y + 6, &format!("preset: {preset}"), st(pal().muted), right);
    }

    // Seek bar and transport buttons across the full width.
    let sy = inner.y + 3 + spec_h;
    hits.push((
        Rect { x: inner.x + 1, y: sy, width: inner.width - 2, height: 1 },
        Hit::Seek(inner.x + 1, inner.width - 2),
    ));
    seek_bar(
        buf,
        Rect { x: inner.x + 1, y: sy, width: inner.width - 2, height: 1 },
        if len > 0.0 { pos / len } else { 0.0 },
        pal().bg,
    );
    let by = sy + 1;
    let buttons = [
        ("|◀", "z", false),
        ("▶", "x", state == PlayState::Playing),
        ("❚❚", "c", state == PlayState::Paused),
        ("■", "v", state == PlayState::Stopped),
        ("▶|", "b", false),
    ];
    let mut bx = inner.x + 1;
    for (sym, key, lit) in buttons {
        let s = format!(" {sym} ");
        let style = if lit {
            Style::new().bg(pal().accent).fg(pal().on_accent).add_modifier(Modifier::BOLD)
        } else {
            Style::new().bg(pal().raised).fg(pal().fg)
        };
        put(buf, bx, by, &s, style, inner.right());
        hits.push((
            Rect { x: bx, y: by, width: width_of(&s), height: 1 },
            Hit::Transport(key.chars().next().unwrap_or(' ')),
        ));
        bx += s.chars().count() as u16;
        put(buf, bx, by, key, st(pal().muted), inner.right());
        bx += 2;
    }
    let total = format!("{} / {}", fmt_secs(pos), if len > 0.0 { fmt_secs(len) } else { "--:--".into() });
    let tx = inner.right().saturating_sub(total.len() as u16 + 1);
    if tx > bx {
        put(buf, tx, by, &total, st(pal().dim), inner.right());
    }
    hits
}

fn draw_eq_window(buf: &mut Buffer, a: &Audio, cfg: &crate::config::Config, r: Rect) {
    let focused = a.focus == Focus::Eq;
    let block = panel("EQUALIZER", focused);
    let inner = block.inner(r);
    ratatui::widgets::Widget::render(block, r, buf);
    if inner.height < 4 || inner.width < 30 {
        return;
    }
    let on = cfg.eq_enabled;
    let on_style =
        if on { Style::new().bg(pal().accent).fg(pal().on_accent).add_modifier(Modifier::BOLD) } else { st(pal().mid) };
    put(buf, inner.x + 1, inner.y, "[ON]", on_style, inner.right());
    let sel_name = if a.eq_sel == 0 { "PREAMP" } else { EQ_LABELS[a.eq_sel - 1] };
    let sel_val = if a.eq_sel == 0 { cfg.eq_preamp } else { cfg.eq_bands[a.eq_sel - 1] };
    let head = format!("{}  {:+.0} dB   preset {}", sel_name, sel_val, PRESETS[a.preset].0);
    put(buf, inner.x + 6, inner.y, &head, st(if focused { pal().fg } else { pal().accent }), inner.right());

    // EQ response curve, top right.
    let cw = inner.width.saturating_sub(head.len() as u16 + 10).min(30);
    if cw > 8 {
        let cr = Rect { x: inner.right() - cw - 1, y: inner.y, width: cw, height: 1 };
        let mut br = Braille::new(cr);
        let dw = br.dots_w();
        let mut prev: Option<usize> = None;
        for x in 0..dw {
            let f = 40.0 * (400.0f32).powf(x as f32 / dw as f32);
            let g = if on { eq_gain_at(f, 0.0, &cfg.eq_bands) } else { 0.0 };
            let y = (((12.0 - g) / 24.0) * 3.0).round().clamp(0.0, 3.0) as usize;
            match prev {
                Some(p) => br.vline(x, p, y, pal().bright),
                None => br.set(x, y, pal().bright),
            }
            prev = Some(y);
        }
        br.render(buf, cr);
    }

    let rows = inner.height - 2; // slider rows
    let top = inner.y + 1;
    let label_y = inner.bottom() - 1;
    put(buf, inner.x, top, "+12", st(pal().muted), inner.right());
    put(buf, inner.x + 1, top + rows / 2, "0", st(pal().muted), inner.right());
    put(buf, inner.x, top + rows - 1, "-12", st(pal().muted), inner.right());
    let avail = inner.width.saturating_sub(5);
    let slot = (avail / 12).max(3);
    let x0 = inner.x + 5;
    for i in 0..11usize {
        // slot 0: preamp, slot 1: gap, slots 2..12: bands
        let col = if i == 0 { 0 } else { i + 1 } as u16;
        let cx = x0 + col * slot + slot / 2;
        if cx >= inner.right() {
            break;
        }
        let v = if i == 0 { cfg.eq_preamp } else { cfg.eq_bands[i - 1] };
        let knob = (((12.0 - v) / 24.0) * (rows - 1) as f32).round() as u16;
        let zero = (rows - 1) / 2;
        let selected = focused && a.eq_sel == i;
        for row in 0..rows {
            let y = top + row;
            let in_fill = (row >= knob.min(zero)) && (row <= knob.max(zero));
            let (ch, fg) = if row == knob {
                (
                    '█',
                    if selected {
                        pal().fg
                    } else if on {
                        pal().bright
                    } else {
                        pal().muted
                    },
                )
            } else if in_fill && on {
                ('┃', pal().accent)
            } else {
                ('│', pal().bar)
            };
            put(buf, cx, y, &ch.to_string(), st(fg), inner.right());
            if row == knob {
                put(buf, cx - 1, y, "▐", st(fg), inner.right());
                put(buf, cx + 1, y, "▌", st(fg), inner.right());
            }
        }
        let label = if i == 0 { "PRE" } else { EQ_LABELS[i - 1] };
        let lx = cx.saturating_sub(label.len() as u16 / 2);
        put(
            buf,
            lx,
            label_y,
            label,
            if selected { Style::new().fg(pal().on_accent).bg(pal().accent) } else { st(pal().accent) },
            inner.right(),
        );
    }
}

/// The visualizer panel of the stack (style cycled with w / W).
fn draw_viz_panel(buf: &mut Buffer, a: &Audio, viz: &mut crate::viz::Viz, r: Rect) {
    let title = format!("VISUALIZER · {}", viz.name().to_uppercase());
    let block = panel(&title, false)
        .title_top(Line::from(Span::styled(" w style · f fullscreen ", st(pal().muted))).right_aligned());
    let inner = block.inner(r);
    ratatui::widgets::Widget::render(block, r, buf);
    render_viz(buf, a, viz, inner);
}

fn render_viz(buf: &mut Buffer, a: &Audio, viz: &mut crate::viz::Viz, area: Rect) {
    let len = a.length();
    let pos = a.position();
    let pcm = a.pcm.data.lock().unwrap();
    let total_blocks =
        if len > 0.0 { ((len * PCM_RATE as f64) / PEAK_BLOCK as f64).ceil() as usize } else { pcm.peaks.len() };
    let track = crate::viz::TrackView {
        peaks: &pcm.peaks,
        total_blocks,
        pos: if len > 0.0 { (pos / len).clamp(0.0, 1.0) } else { 0.0 },
    };
    viz.render(buf, area, &track);
}

/// Visualizer filling the whole terminal; a status line appears at the
/// bottom for a few seconds after a key press (and while paused).
fn draw_viz_fullscreen(f: &mut Frame, app: &mut App, area: Rect) {
    let Some(a) = app.audio.as_ref() else { return };
    let buf = f.buffer_mut();
    render_viz(buf, a, &mut app.viz, area);
    let state = a.state();
    let show = app.viz.last_key.elapsed().as_secs_f32() < 3.0 || state != PlayState::Playing || app.message.is_some();
    if !show || area.height < 3 {
        return;
    }
    let (pos, len) = (a.position(), a.length());
    let bar = Rect { x: area.x, y: area.bottom() - 2, width: area.width, height: 1 };
    let info = Rect { y: area.bottom() - 1, ..bar };
    buf.set_style(Rect { height: 2, ..bar }, Style::new().bg(pal().bg));
    seek_bar(
        buf,
        Rect { x: bar.x + 1, width: bar.width.saturating_sub(2), ..bar },
        if len > 0.0 { pos / len } else { 0.0 },
        pal().bg,
    );
    let icon = match state {
        PlayState::Playing => "▶",
        PlayState::Paused => "❚❚",
        _ => "■",
    };
    let left = format!(" {icon} {} / {}  {}", fmt_secs(pos), fmt_secs(len), a.title());
    let right = match &app.message {
        Some((m, _)) => format!("● {m} "),
        None => format!("{} · w/W style · f exit fullscreen ", app.viz.name()),
    };
    let rx = info.right().saturating_sub(right.chars().count() as u16);
    put(
        buf,
        info.x,
        info.y,
        &truncate(&left, rx.saturating_sub(info.x + 1) as usize),
        st(pal().bright).add_modifier(Modifier::BOLD),
        rx,
    );
    put(buf, rx, info.y, &right, st(pal().muted), info.right());
}

fn draw_playlist(f: &mut Frame, a: &Audio, r: Rect) -> Vec<(Rect, Hit)> {
    let mut hits = vec![];
    let focused = a.focus == Focus::Playlist;
    let title = match &a.playlist_name {
        Some(n) => format!("Playlist · {n}"),
        None => "Playlist · this folder".to_string(),
    };
    let block = pane(&title, Some(a.playlist.len().to_string()), focused);
    let inner = block.inner(r);
    f.render_widget(block, r);
    let h = inner.height as usize;
    if h == 0 {
        return hits;
    }
    let sel = a.pl_sel;
    let start = if sel >= h { sel + 1 - h } else { 0 }.min(a.playlist.len().saturating_sub(h));
    let buf = f.buffer_mut();
    for (row, i) in (start..a.playlist.len()).take(h).enumerate() {
        let y = inner.y + row as u16;
        let current = i == a.index;
        let selected = i == sel;
        let name = crate::app::file_title(&a.playlist[i]);
        let mut style = st(if current { pal().bright } else { pal().fg });
        if selected {
            style = sel_style(focused);
        }
        hits.push((Rect { x: inner.x, y, width: inner.width, height: 1 }, Hit::TrackRow(i)));
        if current {
            style = style.add_modifier(Modifier::BOLD);
        }
        buf.set_style(Rect { x: inner.x, y, width: inner.width, height: 1 }, style);
        let mark = if current { "▶" } else { " " };
        let line = format!("{mark} {:>3}. {}", i + 1, name);
        put(buf, inner.x, y, &truncate(&line, inner.width as usize - 1), style, inner.right());
        if current {
            let len = a.length();
            if len > 0.0 {
                let t = fmt_secs(len);
                put(buf, inner.right() - t.len() as u16 - 1, y, &t, style, inner.right());
            }
        }
    }
    hits
}

// --------------------------------------------------------------------- video

/// Controls under a video that VLC draws into the top of the terminal window.
/// When idle they slide down out of view one row at a time (`ctrl_off`).
fn draw_embedded_video(f: &mut Frame, app: &mut App, area: Rect) {
    let p = pal();
    let Some(v) = &app.video else { return };
    let s = v.player.status();
    let buf = f.buffer_mut();
    buf.set_style(area, Style::new().bg(p.void).fg(p.fg));
    let top = area.y + v.pic_rows.min(area.height.saturating_sub(crate::app::VIDEO_CONTROL_ROWS));
    let off = v.ctrl_off;
    let (x0, w) = (area.x + 1, area.width.saturating_sub(2));
    let right = area.right().saturating_sub(1);
    let (pos, len) = (s.position(), s.length());
    let on = Style::new().bg(p.bg);
    // Row i of the strip, after sliding; None once it has left the screen.
    let row_y = |i: u16| {
        let y = top + i + off;
        (y < area.bottom() && i + off < crate::app::VIDEO_CONTROL_ROWS).then_some(y)
    };
    // The strip's background, with a border line on its top edge.
    for i in 0..crate::app::VIDEO_CONTROL_ROWS {
        if let Some(y) = row_y(i) {
            buf.set_style(Rect { x: area.x, y, width: area.width, height: 1 }, on);
            if i == 0 {
                put(buf, area.x, y, &"─".repeat(area.width as usize), on.fg(p.border), area.right());
            }
        }
    }

    // 1: state, title, place in the list · [vol] · time
    if let Some(y) = row_y(0) {
        let icon = match s.state {
            PlayState::Opening => "…",
            PlayState::Playing => "▶",
            PlayState::Paused => "❚❚",
            PlayState::Stopped => "■",
        };
        let mut spans = vec![
            (format!(" {icon} "), on.fg(p.bright)),
            (crate::app::file_title(&v.path), on.fg(p.fg).add_modifier(Modifier::BOLD)),
        ];
        if v.list.len() > 1 {
            let n = v.list.iter().position(|x| x == &v.path).map(|i| i + 1).unwrap_or(1);
            spans.push((format!(" · {n}/{} ", v.list.len()), on.fg(p.muted)));
        } else {
            spans.push((" ".into(), on));
        }
        let mut rspans: Vec<(String, Style)> = vec![(" ".into(), on)];
        rspans.extend(field(&format!("vol {}%", app.cfg.volume)).into_iter().map(|(t, st_)| (t, st_.bg(p.bg))));
        if v.kind == Kind::Video {
            rspans.push((format!("  {}", fmt_secs(pos)), on.fg(p.fg).add_modifier(Modifier::BOLD)));
            rspans.push((format!(" / {} ", fmt_secs(len)), on.fg(p.muted)));
        }
        let rw: u16 = rspans.iter().map(|(t, _)| width_of(t)).sum();
        let rx = right.saturating_sub(rw);
        put_spans(buf, x0, y, &spans, rx.saturating_sub(1));
        put_spans(buf, rx, y, &rspans, area.right());
    }
    // 2: seek bar
    if let Some(y) = row_y(1) {
        if v.kind == Kind::Video {
            seek_bar(buf, Rect { x: x0, y, width: w, height: 1 }, if len > 0.0 { pos / len } else { 0.0 }, p.bg);
        } else {
            put(buf, x0, y, &"─".repeat(w as usize), on.fg(p.border), right);
        }
    }
    // 3: keys
    if let Some(y) = row_y(2) {
        let hints: &[(&str, &str)] = &[
            ("Space", "pause"),
            ("←→", "seek"),
            ("↑↓", "volume"),
            ("n p", "next prev"),
            ("f", "fullscreen"),
            ("q", "stop"),
        ];
        let mut x = x0;
        for (i, (k, d)) in hints.iter().enumerate() {
            if i > 0 {
                put(buf, x, y, " · ", on.fg(p.border), right);
                x += 3;
            }
            x = put_spans(
                buf,
                x,
                y,
                &[(k.to_string(), on.fg(key_color()).add_modifier(Modifier::BOLD)), (format!(" {d}"), on.fg(p.muted))],
                right,
            );
        }
    }
    // 4: messages
    if let Some(y) = row_y(3)
        && let Some((m, _)) = &app.message
    {
        let style = if app.message_is_error { on.fg(p.error) } else { on.fg(p.fg) };
        put(buf, x0, y, &format!("● {m}"), style, right);
    }
}

fn draw_video(f: &mut Frame, app: &mut App, area: Rect) {
    let p = pal();
    let Some(v) = &app.video else { return };
    let s = v.player.status();
    let w = area.width.min(90);
    let h = area.height.min(16);
    let r = Rect { x: area.x + (area.width - w) / 2, y: area.y + (area.height - h) / 2, width: w, height: h };
    let block = pane(if v.kind == Kind::Image { "Picture" } else { "Video" }, None, true);
    let inner = block.inner(r);
    f.render_widget(block, r);
    let inner = Rect { x: inner.x + 2, width: inner.width.saturating_sub(4), ..inner };
    let state = match s.state {
        PlayState::Opening => "opening…",
        PlayState::Playing => "playing",
        PlayState::Paused => "paused",
        PlayState::Stopped => "stopped",
    };
    let icon = match s.state {
        PlayState::Playing => "▶ ",
        PlayState::Paused => "❚❚ ",
        _ => "",
    };
    let mut lines = vec![
        Line::from(vec![Span::styled(icon, st(p.bright)), Span::styled(crate::app::file_title(&v.path), bold(p.fg))]),
        Line::raw(""),
        kv("state", state),
        kv("window", format!("VLC, {}", if s.fullscreen { "fullscreen" } else { "windowed" })),
    ];
    if v.list.len() > 1 {
        let n = v.list.iter().position(|x| x == &v.path).map(|i| i + 1).unwrap_or(1);
        lines.push(kv(
            "playlist",
            format!("{} · {n} of {}", v.list_name.as_deref().unwrap_or("this folder"), v.list.len()),
        ));
    }
    lines.push(Line::raw(""));
    let (pos, len) = (s.position(), s.length());
    let bar_y = inner.y + lines.len() as u16;
    if v.kind == Kind::Video {
        lines.push(Line::raw(""));
        lines.push(Line::from(vec![
            Span::styled(fmt_secs(pos), bold(p.fg)),
            Span::styled(format!(" / {}", fmt_secs(len)), st(p.muted)),
        ]));
        lines.push(Line::raw(""));
    }
    lines.push(Line::styled(
        "Keys work here and in the VLC window. Any key shows the bar on the video again.",
        st(p.dim),
    ));
    lines.push(Line::styled(
        if app.x11_window.is_some() && app.cfg.embed_video {
            "f or Esc goes back into the terminal window"
        } else {
            "f fullscreen on/off · Esc leave fullscreen · q stop"
        },
        st(p.dim),
    ));
    f.render_widget(Paragraph::new(lines).wrap(Wrap { trim: true }).style(st(p.fg)), inner);
    if v.kind == Kind::Video {
        let bar = Rect { x: inner.x, y: bar_y, width: inner.width, height: 1 };
        seek_bar(f.buffer_mut(), bar, if len > 0.0 { pos / len } else { 0.0 }, p.bg);
    }
}

// --------------------------------------------------------------------- options

fn draw_options(f: &mut Frame, app: &mut App, area: Rect) {
    use crate::app::OPTION_CATS;
    let p = pal();
    let cats_w = 22u16.min(area.width / 3);
    let [cats, page] = Layout::horizontal([Constraint::Length(cats_w), Constraint::Min(10)]).areas(area);
    let page_focus = app.options.page_focus;
    let mut hits = vec![];

    // Categories, numbered: the number is the shortcut.
    let block = pane("Options", None, !page_focus);
    let inner = block.inner(cats);
    f.render_widget(block, cats);
    let buf = f.buffer_mut();
    for (i, c) in OPTION_CATS.iter().enumerate() {
        let y = inner.y + i as u16;
        if y >= inner.bottom() {
            break;
        }
        let r = Rect { x: inner.x, y, width: inner.width, height: 1 };
        let sel = i == app.options.cat;
        let base = if sel { sel_style(!page_focus) } else { st(p.fg) };
        buf.set_style(r, base);
        let num = if sel { base } else { st(p.muted) };
        put_spans(buf, r.x, y, &[(format!(" {} ", i + 1), num), (c.to_string(), base)], r.right());
        hits.push((r, Hit::OptionCat(i)));
    }

    let rows = app.option_rows(app.options.cat);
    app.options.sel = app.options.sel.min(rows.len().saturating_sub(1));
    let block = pane(OPTION_CATS[app.options.cat], None, page_focus);
    let inner = block.inner(page);
    f.render_widget(block, page);
    let inner = Rect { x: inner.x + 1, width: inner.width.saturating_sub(2), ..inner };
    let label_w = 30u16.min(inner.width / 2);
    let spacing: u16 = if inner.height as usize >= rows.len() * 2 + 10 { 2 } else { 1 };
    let buf = f.buffer_mut();
    let mut y = inner.y + if spacing == 2 { 1 } else { 0 };
    for (i, (opt, label, value)) in rows.iter().enumerate() {
        if y >= inner.bottom() {
            break;
        }
        let sel = page_focus && i == app.options.sel;
        let row = Rect { x: inner.x, y, width: inner.width, height: 1 };
        let base = if sel { sel_style(true) } else { st(p.fg) };
        buf.set_style(row, base);
        put(buf, row.x + 1, y, label, base, row.x + label_w);
        let vx = row.x + label_w;
        let vw = row.width.saturating_sub(label_w + 1) as usize;
        hits.push((row, Hit::OptionRow(i)));
        if sel && let Some(edit) = &app.options.editing {
            let n = edit.chars().count();
            let shown: String = edit.chars().skip(n.saturating_sub(vw.saturating_sub(2))).collect();
            let es = Style::new().bg(p.surface).fg(p.fg);
            buf.set_style(Rect { x: vx, y, width: vw as u16, height: 1 }, es);
            put(buf, vx, y, &format!("{shown}█"), es, row.right());
        } else if opt.cycles() {
            let arrows = if sel { base } else { st(p.mid) };
            let val = if sel { base } else { st(p.fg) };
            put_spans(
                buf,
                vx,
                y,
                &[("◂ ".into(), arrows), (truncate(value, vw.saturating_sub(4)), val), (" ▸".into(), arrows)],
                row.right(),
            );
        } else {
            put(buf, vx, y, &truncate(value, vw), if sel { base } else { st(p.dim) }, row.right());
        }
        y += spacing;
    }

    // Appearance: a live preview of the logo style.
    if app.options.cat == 0 {
        let lrows = logo_rows(app.cfg.logo_style);
        let py = y + 1;
        if py + lrows + 2 <= inner.bottom() {
            put(buf, inner.x + 1, py, "PREVIEW", bold(p.accent), inner.right());
            draw_logo(buf, Rect { x: inner.x, y: py + 2, width: inner.width, height: lrows }, app.cfg.logo_style);
        }
    }
    for (r, h) in hits {
        hit(app, r, h);
    }
}

/// A centred popup (A6): surface background, accent border (heavy in Bright),
/// the title in the border. Returns the area inside, with a one-cell margin.
fn popup_frame(f: &mut Frame, area: Rect, title: &str, w: u16, h: u16) -> Rect {
    let p = pal();
    let w = w.min(area.width.saturating_sub(2)).max(20.min(area.width));
    let h = h.min(area.height.saturating_sub(2)).max(5.min(area.height));
    let r =
        Rect { x: area.x + (area.width - w) / 2, y: area.y + (area.height.saturating_sub(h)) / 2, width: w, height: h };
    f.render_widget(Clear, r);
    let title = if p.bright_mode {
        Span::styled(format!(" {title} "), Style::new().bg(p.accent).fg(p.on_accent).add_modifier(Modifier::BOLD))
    } else {
        Span::styled(format!(" {title} "), Style::new().bg(p.surface).fg(p.accent).add_modifier(Modifier::BOLD))
    };
    let block = Block::new()
        .borders(Borders::ALL)
        .border_type(if p.bright_mode { BorderType::Thick } else { BorderType::Plain })
        .border_style(Style::new().bg(p.surface).fg(p.accent))
        .style(Style::new().bg(p.surface).fg(p.fg))
        .title(Line::from(title));
    let inner = block.inner(r);
    f.render_widget(block, r);
    Rect {
        x: inner.x + 1,
        y: inner.y + 1,
        width: inner.width.saturating_sub(2),
        height: inner.height.saturating_sub(1),
    }
}

/// The hint line at the bottom of a popup, in dim: "⏎ select · ← back · Esc close".
fn popup_hint(buf: &mut Buffer, inner: Rect, hint: &str) {
    let p = pal();
    let y = inner.bottom().saturating_sub(1);
    buf.set_style(Rect { y, height: 1, ..inner }, Style::new().bg(p.surface));
    put(buf, inner.x, y, &truncate(hint, inner.width as usize), Style::new().bg(p.surface).fg(p.dim), inner.right());
}

// --------------------------------------------------------------------- help

fn draw_help(f: &mut Frame, app: &App, area: Rect) {
    let lines: Vec<(&str, &str)> = match app.screen {
        Screen::Player => vec![
            ("z x c v b", "previous · play · pause · stop · next"),
            ("Space", "pause / resume"),
            ("← → or [ ]", "seek by the seek step"),
            ("< > or { }", "seek 6× further"),
            ("↑ ↓ or + -", "volume (player pane focused)"),
            ("Tab / Shift+Tab", "player · equalizer · playlist pane"),
            ("EQ: ← → ↑ ↓ 0", "pick band · adjust gain · reset band"),
            ("Playlist: ↑ ↓ ⏎", "choose and play a track"),
            ("e / p", "equalizer on/off · next preset"),
            ("s / r / t", "shuffle · repeat off/all/one · remaining time"),
            ("w / W", "next / previous visualizer style"),
            ("f", "fullscreen visualizer on/off"),
            ("a", "add this track to a playlist"),
            ("1 / 2 / 3", "show/hide equalizer · visualizer · playlist"),
            ("Esc", "back to the browser (music keeps playing)"),
        ],
        Screen::Playlists => vec![
            ("1 / 2", "music or video playlists"),
            ("Tab", "playlists · items pane"),
            ("↑ ↓", "choose a playlist (or an item on the right)"),
            ("→ / ←", "go into / out of the playlist's items"),
            ("⏎", "play the playlist (from the chosen item)"),
            ("n", "new empty playlist"),
            ("e", "rename the playlist"),
            ("d / Del", "delete playlist · remove the chosen item"),
            ("Shift+↑↓ / K J", "move the chosen item up / down"),
            ("s / r", "shuffle · repeat off/all/one"),
            ("Esc", "home"),
        ],
        Screen::Video => vec![
            ("Space", "pause / resume"),
            ("← →", "seek by the seek step"),
            ("PgUp PgDn", "seek 6× further"),
            ("↑ ↓", "volume"),
            ("f / Esc", "toggle fullscreen / leave fullscreen"),
            ("n / p", "next / previous video (playlists)"),
            ("s / r", "shuffle · repeat off/all/one"),
            ("m", "mute (VLC window)"),
            ("q", "stop and close the video"),
        ],
        Screen::Options => vec![
            ("Tab / ← →", "categories · settings pane"),
            ("↑ ↓", "choose"),
            ("← →", "change the setting"),
            ("⏎", "edit a folder or path"),
            ("1…5", "jump to a category"),
            ("Esc", "back"),
        ],
        _ => vec![
            ("1…9", "jump to a place"),
            ("↑ ↓ / j k", "move"),
            ("⏎ / →", "open folder or play media"),
            ("← / Backspace", "parent folder"),
            ("/", "filter this folder"),
            ("Space", "pause/resume music in the background"),
            ("n", "back to the music player"),
            (".", "show/hide hidden files"),
            ("p", "play a whole folder (with sub-folders)"),
            ("a", "add file / folder to a playlist"),
            ("o", "options"),
            ("F2 / Ctrl+P", "menu"),
            ("Esc", "back (home)"),
            ("q / Ctrl+Q", "quit"),
        ],
    };
    let p = pal();
    let inner = popup_frame(f, area, "Keys", 66, lines.len() as u16 + 5);
    let buf = f.buffer_mut();
    for (i, (k, d)) in lines.iter().enumerate() {
        let y = inner.y + i as u16;
        if y + 2 > inner.bottom() {
            break;
        }
        put_spans(
            buf,
            inner.x,
            y,
            &[
                (format!("{k:<20}"), Style::new().bg(p.surface).fg(key_color()).add_modifier(Modifier::BOLD)),
                (d.to_string(), Style::new().bg(p.surface).fg(p.fg)),
            ],
            inner.right(),
        );
    }
    popup_hint(buf, inner, "any key closes");
}

// --------------------------------------------------------------------- playlists

fn draw_playlists(f: &mut Frame, app: &mut App, area: Rect) {
    use crate::playlist::PlKind;
    let p = pal();
    let [tabs, body] = Layout::vertical([Constraint::Length(2), Constraint::Min(3)]).areas(area);
    let tab = app.playlists.tab;
    let mut hits = vec![];
    let buf = f.buffer_mut();
    // Numbered tabs: the number is the shortcut; the active tab is filled.
    let mut x = tabs.x + 1;
    for (i, kind) in [PlKind::Music, PlKind::Video].into_iter().enumerate() {
        let label = format!(" {} {} ", i + 1, kind.label().to_uppercase());
        let style = if tab == kind {
            Style::new().bg(p.accent).fg(p.on_accent).add_modifier(Modifier::BOLD)
        } else {
            Style::new().bg(p.raised).fg(p.fg)
        };
        put(buf, x, tabs.y, &label, style, tabs.right());
        hits.push((Rect { x, y: tabs.y, width: width_of(&label), height: 1 }, Hit::Tab(i)));
        x += width_of(&label) + 1;
    }
    let folder = crate::playlist::dir(&app.cfg, tab).display().to_string();
    put(buf, x + 1, tabs.y, &truncate(&folder, tabs.right().saturating_sub(x + 2) as usize), st(p.dim), tabs.right());

    let st_ = &app.playlists;
    let [left, right] = Layout::horizontal([Constraint::Percentage(38), Constraint::Percentage(62)]).areas(body);
    let block = pane("Playlists", Some(st_.lists.len().to_string()), !st_.items_focus);
    let inner = block.inner(left);
    f.render_widget(block, left);
    let st_ = &app.playlists;
    let buf = f.buffer_mut();
    if st_.lists.is_empty() {
        let hint = [
            ("No playlists yet.", p.fg),
            ("", p.muted),
            ("n  new empty playlist", p.muted),
            ("a  in the browser: add a file", p.muted),
            ("   or a whole folder", p.muted),
        ];
        for (i, (l, c)) in hint.iter().enumerate() {
            put(buf, inner.x + 1, inner.y + i as u16, l, st(*c), inner.right());
        }
    }
    let h = inner.height as usize;
    let start = st_.sel.saturating_sub(h.saturating_sub(1));
    for (row, (i, pl)) in st_.lists.iter().enumerate().skip(start).take(h).enumerate() {
        let y = inner.y + row as u16;
        let r = Rect { x: inner.x, y, width: inner.width, height: 1 };
        let style = if i == st_.sel { sel_style(!st_.items_focus) } else { st(p.fg) };
        buf.set_style(r, style);
        let mark_style = if i == st_.sel { style } else { st(p.accent) };
        put_spans(
            buf,
            inner.x,
            y,
            &[(" ≡ ".into(), mark_style), (truncate(&pl.name, inner.width as usize - 3), style)],
            inner.right(),
        );
        hits.push((r, Hit::PlaylistRow(i)));
    }

    let sel_name = st_.lists.get(st_.sel).map(|p| p.name.clone()).unwrap_or_default();
    let title = if sel_name.is_empty() { "Items".to_string() } else { sel_name };
    let block = pane(&title, Some(st_.items.len().to_string()), st_.items_focus);
    let inner = block.inner(right);
    f.render_widget(block, right);
    let st_ = &app.playlists;
    let buf = f.buffer_mut();
    if st_.items.is_empty() && !st_.lists.is_empty() {
        put(buf, inner.x + 1, inner.y, "Empty · a in the browser adds music or videos", st(p.muted), inner.right());
    }
    let h = inner.height as usize;
    let start = st_.item_sel.saturating_sub(h.saturating_sub(1));
    for (row, (i, path)) in st_.items.iter().enumerate().skip(start).take(h).enumerate() {
        let y = inner.y + row as u16;
        let r = Rect { x: inner.x, y, width: inner.width, height: 1 };
        let missing = !path.is_file();
        let selected = i == st_.item_sel && st_.items_focus;
        let style = if selected { sel_style(true) } else { st(if missing { p.muted } else { p.fg }) };
        buf.set_style(r, style);
        let num_style = if selected { style } else { st(p.mid) };
        let mut name = crate::app::file_title(path);
        if missing {
            name.push_str("  (missing)");
        }
        put_spans(
            buf,
            inner.x,
            y,
            &[(format!("{:>4} ", i + 1), num_style), (truncate(&name, inner.width as usize - 5), style)],
            inner.right(),
        );
        hits.push((r, Hit::PlaylistItem(i)));
    }
    for (r, h) in hits {
        hit(app, r, h);
    }
}

/// Modal popups: add-to-playlist picker, name input, delete confirmation, menu.
fn draw_popup(f: &mut Frame, app: &mut App, area: Rect) {
    use crate::app::{AddChoice, Popup};
    use crate::playlist::PlKind;
    let p = pal();
    let on = Style::new().bg(p.surface);
    let Some(popup) = &app.popup else { return };
    // (title, lines, selected line, hint, width)
    let (title, lines, sel, hint, w): (String, Vec<Line>, Option<usize>, &str, u16) = match popup {
        Popup::AddTo { music, video, choices, sel } => {
            let mut v = vec![];
            let mut parts = vec![];
            if !music.is_empty() {
                parts.push(format!("♪ {} track{}", music.len(), if music.len() == 1 { "" } else { "s" }));
            }
            if !video.is_empty() {
                parts.push(format!("▶ {} video{}", video.len(), if video.len() == 1 { "" } else { "s" }));
            }
            v.push(Line::styled(format!("Adding {}", parts.join(" and ")), on.fg(p.dim)));
            v.push(Line::raw(""));
            for c in choices {
                v.push(match c {
                    AddChoice::New(k) => {
                        Line::styled(format!("+ New {} playlist…", k.label().to_lowercase()), on.fg(p.bright))
                    }
                    AddChoice::Existing(pl) => Line::styled(
                        format!("{} {}", if pl.kind == PlKind::Music { "♪" } else { "▶" }, pl.name),
                        on.fg(p.fg),
                    ),
                });
            }
            ("Add to playlist".into(), v, Some(*sel + 2), "⏎ add · Esc close", 60)
        }
        Popup::Input { title, text, .. } => (
            title.clone(),
            vec![
                Line::styled("Name", on.fg(p.muted)),
                Line::from(vec![
                    Span::styled(text.clone(), on.fg(p.fg).add_modifier(Modifier::BOLD)),
                    Span::styled("█", on.fg(p.bright)),
                ]),
            ],
            None,
            "⏎ save · Esc cancel",
            60,
        ),
        Popup::Confirm { text, yes, .. } => {
            let mut v: Vec<Line> = word_wrap(text, 52).into_iter().map(|l| Line::styled(l, on.fg(p.fg))).collect();
            v.push(Line::raw(""));
            // Buttons: the chosen one is filled with accent; Delete is in bright (A6).
            let button = |label: &str, chosen: bool, danger: bool| {
                if chosen {
                    Span::styled(
                        format!(" {label} "),
                        Style::new().bg(p.accent).fg(p.on_accent).add_modifier(Modifier::BOLD),
                    )
                } else {
                    Span::styled(
                        format!(" {label} "),
                        Style::new().bg(p.raised).fg(if danger { p.bright } else { p.fg }),
                    )
                }
            };
            v.push(Line::from(vec![
                button("Delete", *yes, true),
                Span::styled("  ", on),
                button("Cancel", !*yes, false),
            ]));
            ("Delete playlist".into(), v, None, "← → choose · ⏎ confirm · y delete · Esc cancel", 60)
        }
        Popup::Menu { sel } => {
            let items = app.menu_items();
            let v = items
                .iter()
                .enumerate()
                .map(|(i, it)| {
                    let num = if i < 9 { format!("{} ", i + 1) } else { "  ".into() };
                    let label = format!("{num}{:<22}{}", it.label(), it.key());
                    Line::styled(label, on.fg(p.fg))
                })
                .collect();
            ("Menu".into(), v, Some(*sel), "⏎ select · ← back · Esc close", 40)
        }
    };
    let h = lines.len() as u16 + 5;
    let inner = popup_frame(f, area, &title, w, h);
    let body = Rect { height: inner.height.saturating_sub(2), ..inner };
    // Keep the selected choice visible in long lists.
    let skip = match sel {
        Some(s) if s >= body.height as usize => s + 1 - body.height as usize,
        _ => 0,
    };
    let mut hits = vec![];
    let buf = f.buffer_mut();
    for (row, (i, line)) in lines.iter().enumerate().skip(skip).enumerate() {
        if row as u16 >= body.height {
            break;
        }
        let y = body.y + row as u16;
        let r = Rect { x: body.x, y, width: body.width, height: 1 };
        if Some(i) == sel {
            let style = Style::new().bg(p.accent).fg(p.on_accent).add_modifier(Modifier::BOLD);
            buf.set_style(r, style);
            let text: String = line.spans.iter().map(|s| s.content.as_ref()).collect();
            put(buf, body.x + 1, y, &truncate(&text, body.width as usize - 1), style, body.right());
        } else {
            buf.set_line(body.x + 1, y, line, body.width.saturating_sub(1));
        }
        if sel.is_some() {
            let first = match app.popup {
                Some(Popup::AddTo { .. }) => 2,
                _ => 0,
            };
            if i >= first {
                hits.push((r, Hit::PopupRow(i - first)));
            }
        }
    }
    popup_hint(buf, inner, hint);
    for (r, h) in hits {
        hit(app, r, h);
    }
}

/// Split text into lines of at most `width` characters at spaces.
fn word_wrap(text: &str, width: usize) -> Vec<String> {
    let mut lines = vec![];
    let mut cur = String::new();
    for word in text.split_whitespace() {
        if !cur.is_empty() && cur.chars().count() + 1 + word.chars().count() > width {
            lines.push(std::mem::take(&mut cur));
        }
        if !cur.is_empty() {
            cur.push(' ');
        }
        cur.push_str(word);
    }
    if !cur.is_empty() {
        lines.push(cur);
    }
    lines
}
