//! All drawing. Red on black.

use ratatui::Frame;
use ratatui::buffer::Buffer;
use ratatui::layout::{Alignment, Constraint, Layout, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, BorderType, Borders, Clear, List, ListItem, Paragraph, Wrap};

use crate::app::{App, Audio, Focus, HomeItem, PRESETS, Screen};
use crate::config::ThumbMode;
use crate::dsp::{EQ_LABELS, eq_gain_at};
use crate::media::{Kind, fmt_secs, format_time, human_size};
use crate::thumbs::{Thumb, ThumbState};
use crate::vlc::{PCM_RATE, PEAK_BLOCK, PlayState};

pub const BG: Color = Color::Rgb(0, 0, 0);
pub const PANEL: Color = Color::Rgb(14, 0, 2);
pub const RED: Color = Color::Rgb(225, 22, 34);
pub const RED_HI: Color = Color::Rgb(255, 78, 78);
pub const RED_DIM: Color = Color::Rgb(125, 12, 18);
pub const RED_DARK: Color = Color::Rgb(58, 0, 6);
pub const TEXT: Color = Color::Rgb(236, 226, 226);
pub const MUTED: Color = Color::Rgb(135, 112, 112);
pub const WHITE: Color = Color::Rgb(255, 255, 255);

fn st(fg: Color) -> Style {
    Style::new().fg(fg).bg(BG)
}

fn panel(title: &str, focused: bool) -> Block<'_> {
    let (bc, tc) = if focused { (RED_HI, WHITE) } else { (RED_DIM, RED) };
    Block::new()
        .borders(Borders::ALL)
        .border_type(if focused { BorderType::Double } else { BorderType::Plain })
        .border_style(st(bc))
        .style(st(TEXT))
        .title(Line::from(vec![
            Span::styled("═ ", st(bc)),
            Span::styled(title.to_string(), Style::new().fg(tc).bg(BG).add_modifier(Modifier::BOLD)),
            Span::styled(" ═", st(bc)),
        ]))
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

pub fn draw(f: &mut Frame, app: &mut App) {
    let area = f.area();
    f.buffer_mut().set_style(area, st(TEXT));
    // Video inside the terminal: the picture covers the top of the window,
    // the controls sit directly underneath. No header/footer.
    if app.screen == Screen::Video && app.video.as_ref().is_some_and(|v| v.mode == crate::app::VideoMode::Embedded) {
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
    let [header, body, np, footer] = Layout::vertical([
        Constraint::Length(1),
        Constraint::Min(1),
        Constraint::Length(if now_playing_bar { 1 } else { 0 }),
        Constraint::Length(1),
    ])
    .areas(area);

    draw_header(f, app, header);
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
    draw_footer(f, app, footer);
    if app.show_help {
        draw_help(f, app, area);
    }
    draw_popup(f, app, area);
}

fn draw_header(f: &mut Frame, app: &mut App, area: Rect) {
    let section = match app.screen {
        Screen::Home => "Home".to_string(),
        Screen::Browser => app.browser.cat.title().to_string(),
        Screen::Player => "Now Playing".to_string(),
        Screen::Video => "Video".to_string(),
        Screen::Options => "Options".to_string(),
        Screen::Playlists => "Playlists".to_string(),
    };
    let clock = app.clock().to_string();
    let buf = f.buffer_mut();
    buf.set_style(area, Style::new().bg(RED_DARK).fg(TEXT));
    let bold = Style::new().bg(RED).fg(WHITE).add_modifier(Modifier::BOLD);
    put(buf, area.x, area.y, " ▶ VIDEO_KILLER ", bold, area.right());
    let mut sx = area.x + 17;
    if crate::offline::OFFLINE {
        let badge = if crate::offline::sandbox().enforced() { " OFFLINE " } else { " OFFLINE* " };
        put(buf, sx, area.y, badge, Style::new().bg(WHITE).fg(RED).add_modifier(Modifier::BOLD), area.right());
        sx += badge.chars().count() as u16 + 1;
    }
    put(buf, sx, area.y, &format!("› {section}"), Style::new().bg(RED_DARK).fg(TEXT), area.right().saturating_sub(8));
    let cx = area.right().saturating_sub(clock.len() as u16 + 2);
    put(
        buf,
        cx,
        area.y,
        &format!(" {clock} "),
        Style::new().bg(RED_DARK).fg(WHITE).add_modifier(Modifier::BOLD),
        area.right(),
    );
}

fn draw_footer(f: &mut Frame, app: &App, area: Rect) {
    let buf = f.buffer_mut();
    buf.set_style(area, Style::new().bg(RED_DARK).fg(TEXT));
    if let Some((m, _)) = &app.message {
        put(
            buf,
            area.x + 1,
            area.y,
            &format!("● {m}"),
            Style::new().bg(RED_DARK).fg(WHITE).add_modifier(Modifier::BOLD),
            area.right(),
        );
        return;
    }
    let hints: &[(&str, &str)] = match app.screen {
        Screen::Home => &[("↑↓", "select"), ("Enter", "open"), ("o", "options"), ("?", "help"), ("q", "quit")],
        Screen::Browser => &[
            ("Enter", "play/open"),
            ("←", "up"),
            ("p", "play all"),
            ("a", "add to playlist"),
            ("n", "now playing"),
            ("Esc", "home"),
            ("?", "help"),
        ],
        Screen::Player => &[
            ("z x c v b", "prev play pause stop next"),
            ("←→", "seek"),
            ("s/r", "shuffle/repeat"),
            ("w/f", "visualizer/full"),
            ("a", "add to playlist"),
            ("Esc", "browse"),
            ("?", "help"),
        ],
        Screen::Video => &[
            ("Space", "pause"),
            ("←→", "seek"),
            ("n/p", "next/prev"),
            ("↑↓", "volume"),
            ("f", "fullscreen"),
            ("q", "stop"),
        ],
        Screen::Playlists => &[
            ("Tab", "music/video"),
            ("Enter", "play"),
            ("→", "tracks"),
            ("n", "new"),
            ("r", "rename"),
            ("d", "delete"),
            ("s/m", "shuffle/repeat"),
            ("?", "help"),
        ],
        Screen::Options => &[("↑↓", "select"), ("←→", "change"), ("Enter", "edit"), ("Esc", "back")],
    };
    let mut x = area.x + 1;
    for (k, d) in hints {
        put(buf, x, area.y, k, Style::new().bg(RED_DARK).fg(RED_HI).add_modifier(Modifier::BOLD), area.right());
        x += k.chars().count() as u16 + 1;
        put(buf, x, area.y, d, Style::new().bg(RED_DARK).fg(TEXT), area.right());
        x += d.chars().count() as u16 + 2;
    }
}

fn draw_now_playing(f: &mut Frame, app: &App, area: Rect) {
    let Some(a) = &app.audio else { return };
    let buf = f.buffer_mut();
    buf.set_style(area, Style::new().bg(PANEL).fg(TEXT));
    let icon = match a.state() {
        PlayState::Playing => "▶",
        PlayState::Paused => "❚❚",
        _ => "■",
    };
    let (pos, len) = (a.position(), a.length());
    let label = format!(" {icon} {}  {} / {} ", a.title(), fmt_secs(pos), fmt_secs(len));
    let lw = (label.chars().count() as u16).min(area.width / 2);
    put(buf, area.x, area.y, &truncate(&label, lw as usize), Style::new().bg(PANEL).fg(RED_HI), area.x + lw);
    let bar = Rect { x: area.x + lw + 1, y: area.y, width: area.width.saturating_sub(lw + 2), height: 1 };
    seek_bar(buf, bar, if len > 0.0 { pos / len } else { 0.0 }, PANEL);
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

fn draw_logo(buf: &mut Buffer, area: Rect) {
    let text = "VIDEO_KILLER";
    let glyphs: Vec<&[&str; 5]> =
        text.chars().filter_map(|c| LOGO_FONT.iter().find(|(k, _)| *k == c).map(|(_, g)| g)).collect();
    let width: usize = glyphs.iter().map(|g| g[0].chars().count() + 1).sum::<usize>() - 1;
    if (area.width as usize) < width || area.height < 5 {
        put(
            buf,
            area.x + area.width.saturating_sub(12) / 2,
            area.y,
            "VIDEO_KILLER",
            st(RED).add_modifier(Modifier::BOLD),
            area.right(),
        );
        return;
    }
    let x0 = area.x + (area.width - width as u16) / 2;
    let colors = [RED_HI, RED, RED, RED_DIM, RED_DARK];
    for row in 0..5u16 {
        let mut x = x0;
        for g in &glyphs {
            for ch in g[row as usize].chars() {
                if ch != ' '
                    && let Some(c) = buf.cell_mut((x, area.y + row))
                {
                    c.set_char('█').set_fg(colors[row as usize]);
                }
                x += 1;
            }
            x += 1;
        }
    }
}

fn draw_home(f: &mut Frame, app: &mut App, area: Rect) {
    let logo_h = if area.height > 20 { 7 } else { 2 };
    let [logo, rest] = Layout::vertical([Constraint::Length(logo_h), Constraint::Min(0)]).areas(area);
    draw_logo(f.buffer_mut(), Rect { y: logo.y + 1, height: logo.height.saturating_sub(1), ..logo });

    let [menu, preview] = Layout::horizontal([Constraint::Length(30), Constraint::Min(10)]).margin(1).areas(rest);
    let items = app.home_items();
    app.home_sel = app.home_sel.min(items.len() - 1);
    let buf = f.buffer_mut();
    let row_h: u16 = if menu.height as usize >= items.len() * 3 { 3 } else { 1 };
    for (i, it) in items.iter().enumerate() {
        let y = menu.y + i as u16 * row_h;
        if y + row_h > menu.bottom() {
            break;
        }
        let sel = i == app.home_sel;
        let r = Rect { x: menu.x, y, width: menu.width, height: row_h };
        let (bg, fg) = if sel { (RED, WHITE) } else { (BG, TEXT) };
        buf.set_style(r, Style::new().bg(bg).fg(fg));
        let label = format!("  {}   {}", it.icon(), it.label().to_uppercase());
        let mid = y + row_h / 2;
        let style = Style::new().bg(bg).fg(if sel { WHITE } else { RED }).add_modifier(Modifier::BOLD);
        put(buf, menu.x, mid, &label, style, menu.right());
        if sel {
            put(buf, menu.right() - 2, mid, "▶", style, menu.right());
        }
    }

    // Right side: contents of the selected section, Kodi style.
    let sel = items[app.home_sel];
    let up = sel.label().to_uppercase();
    let block = panel(&up, false);
    let inner = block.inner(preview);
    f.render_widget(block, preview);
    let lines: Vec<Line> = match sel {
        HomeItem::Videos | HomeItem::Music | HomeItem::Pictures | HomeItem::Files => {
            let cat = match sel {
                HomeItem::Videos => crate::media::Category::Videos,
                HomeItem::Music => crate::media::Category::Music,
                HomeItem::Pictures => crate::media::Category::Pictures,
                _ => crate::media::Category::Files,
            };
            let dir = app.category_dir(cat);
            let mut v = vec![Line::styled(format!("{}", dir.display()), st(MUTED)), Line::raw("")];
            match crate::media::list_dir(&dir, cat, app.cfg.show_hidden) {
                Ok(entries) => {
                    let media: Vec<_> = entries.iter().filter(|e| e.kind != crate::media::Kind::Parent).collect();
                    let n_media = media.iter().filter(|e| e.kind.playable()).count();
                    let n_dirs = media.iter().filter(|e| e.kind == crate::media::Kind::Dir).count();
                    v.push(Line::styled(format!("{n_media} media files · {n_dirs} folders"), st(RED)));
                    v.push(Line::raw(""));
                    for e in media.iter().take(inner.height.saturating_sub(4) as usize) {
                        v.push(Line::from(vec![
                            Span::styled(e.kind.icon(), st(RED)),
                            Span::styled(e.name.clone(), st(TEXT)),
                        ]));
                    }
                }
                Err(e) => v.push(Line::styled(format!("cannot read: {e}"), st(RED_HI))),
            }
            v
        }
        HomeItem::Playlists => {
            let mut v = vec![];
            for kind in [crate::playlist::PlKind::Music, crate::playlist::PlKind::Video] {
                let lists = crate::playlist::list(&app.cfg, kind);
                v.push(Line::styled(
                    format!("{} playlists ({})", kind.label(), lists.len()),
                    st(RED).add_modifier(Modifier::BOLD),
                ));
                v.push(Line::styled(crate::playlist::dir(&app.cfg, kind).display().to_string(), st(MUTED)));
                for pl in lists.iter().take(6) {
                    v.push(Line::from(vec![Span::styled("≡ ", st(RED)), Span::styled(pl.name.clone(), st(TEXT))]));
                }
                if lists.is_empty() {
                    v.push(Line::styled("none yet: press a in the browser to add music or videos", st(MUTED)));
                }
                v.push(Line::raw(""));
            }
            v
        }
        HomeItem::NowPlaying => match &app.audio {
            Some(a) => vec![
                Line::styled(a.title(), st(WHITE).add_modifier(Modifier::BOLD)),
                Line::styled(format!("{} / {}", fmt_secs(a.position()), fmt_secs(a.length())), st(RED)),
                Line::raw(""),
                Line::styled(format!("Track {} of {}", a.index + 1, a.playlist.len()), st(MUTED)),
            ],
            None => vec![],
        },
        HomeItem::Options => vec![
            Line::styled("Playback, thumbnails, folders and VLC settings.", st(TEXT)),
            Line::raw(""),
            Line::styled(
                match &app.vlc_bin {
                    Some(p) => format!("VLC: {}", p.display()),
                    None => "VLC: not found".into(),
                },
                st(MUTED),
            ),
        ],
        HomeItem::Exit => vec![Line::styled("Leave video_killer.", st(TEXT))],
    };
    f.render_widget(Paragraph::new(lines).style(st(TEXT)), inner);
}

// --------------------------------------------------------------------- browser

fn draw_browser(f: &mut Frame, app: &mut App, area: Rect) {
    let [list_area, side] = Layout::horizontal([Constraint::Percentage(55), Constraint::Percentage(45)]).areas(area);
    let title = format!("{} ─ {}", app.browser.cat.title(), app.browser.cwd.display());
    let title = truncate(&title, list_area.width.saturating_sub(8) as usize);
    let block = panel(&title, true);
    let width = block.inner(list_area).width as usize;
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
                Kind::Dir | Kind::Parent => RED_HI,
                Kind::Other => MUTED,
                _ => TEXT,
            };
            ListItem::new(Line::from(vec![
                Span::styled(e.kind.icon(), st(RED)),
                Span::styled(name, st(color)),
                Span::raw(" ".repeat(pad)),
                Span::styled(size, st(MUTED)),
            ]))
        })
        .collect();
    let empty = items.is_empty();
    let list = List::new(items)
        .block(block)
        .style(st(TEXT))
        .highlight_style(Style::new().bg(RED).fg(WHITE).add_modifier(Modifier::BOLD));
    f.render_stateful_widget(list, list_area, &mut app.browser.list);
    if empty {
        let r = Rect { x: list_area.x + 2, y: list_area.y + 2, width: list_area.width.saturating_sub(4), height: 1 };
        f.render_widget(Paragraph::new("(nothing here)").style(st(MUTED)), r);
    }

    let [thumb_area, info_area] = Layout::vertical([Constraint::Percentage(62), Constraint::Min(6)]).areas(side);
    let block = panel("PREVIEW", false);
    let inner = block.inner(thumb_area);
    f.render_widget(block, thumb_area);
    let entry = app.browser.selected().cloned();
    if let Some(e) = &entry {
        draw_preview(f, app, e.kind, &e.path, inner);
    }

    let block = panel("INFO", false);
    let inner = block.inner(info_area);
    f.render_widget(block, info_area);
    if let Some(e) = entry {
        let mut lines = vec![
            Line::styled(e.name.clone(), st(WHITE).add_modifier(Modifier::BOLD)),
            Line::from(vec![Span::styled("Type     ", st(MUTED)), Span::styled(e.kind.label(), st(RED_HI))]),
        ];
        if !matches!(e.kind, Kind::Dir | Kind::Parent) {
            lines.push(Line::from(vec![
                Span::styled("Size     ", st(MUTED)),
                Span::styled(human_size(e.size), st(TEXT)),
            ]));
            if let Some(ext) = e.path.extension() {
                lines.push(Line::from(vec![
                    Span::styled("Format   ", st(MUTED)),
                    Span::styled(ext.to_string_lossy().to_uppercase(), st(TEXT)),
                ]));
            }
        }
        if let Some(m) = e.modified {
            lines.push(Line::from(vec![Span::styled("Modified ", st(MUTED)), Span::styled(format_time(m), st(TEXT))]));
        }
        let action = match e.kind {
            Kind::Video => "Enter ▶ play in VLC (fullscreen)",
            Kind::Image => "Enter ▶ view in VLC",
            Kind::Audio => "Enter ▶ play in the terminal player",
            Kind::Dir => "Enter ▶ open folder · p play all · a add to playlist",
            Kind::Parent => "Enter ▶ open folder",
            Kind::Playlist => "Enter ▶ play playlist · a add its items to another",
            Kind::Other => "not a media file",
        };
        lines.push(Line::raw(""));
        lines.push(Line::styled(action, st(RED)));
        if matches!(e.kind, Kind::Audio | Kind::Video) {
            lines.push(Line::styled("a ▶ add to a playlist", st(MUTED)));
        }
        f.render_widget(Paragraph::new(lines).wrap(Wrap { trim: true }).style(st(TEXT)), inner);
    }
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
                if app.inline_images {
                    app.image_req = Some((t, area));
                } else {
                    draw_ascii(f.buffer_mut(), area, &t);
                }
                return;
            }
            ThumbState::Pending => {
                let msg = "generating thumbnail…";
                let x = area.x + area.width.saturating_sub(msg.chars().count() as u16) / 2;
                put(f.buffer_mut(), x, area.y + area.height / 2, msg, st(MUTED), area.right());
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
            put(f.buffer_mut(), x, y + i as u16, l, st(if i % 2 == 0 { RED } else { RED_DIM }), area.right());
        }
    }
}

/// Coloured ASCII art thumbnail (fallback when the terminal has no imgcat).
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
            let fg = if lum < 24.0 { RED_DARK } else { Color::Rgb(r8.max(30), g8, b8) };
            if let Some(cell) = buf.cell_mut((x0 + c as u16, y0 + r as u16)) {
                cell.set_char(if ch == ' ' { '.' } else { ch }).set_fg(fg).set_bg(BG);
            }
        }
    }
}

// --------------------------------------------------------------------- winamp player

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
            ('◆', WHITE)
        } else if i < knob {
            ('━', RED)
        } else {
            ('─', RED_DIM)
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
                RED_DIM
            } else if frac < 0.7 {
                RED
            } else if frac < 0.9 {
                RED_HI
            } else {
                Color::Rgb(255, 170, 150)
            };
            let mut ch = EIGHTHS[fill];
            let mut fg = color;
            if fill < 8 && pk > 0 && pk / 8 == row && pk > level {
                ch = '▔';
                fg = Color::Rgb(255, 200, 200);
                if pk % 8 < 4 {
                    ch = '▁';
                }
            }
            for dx in 0..2 {
                if let Some(c) = buf.cell_mut((x + dx, y)) {
                    c.set_char(ch).set_fg(fg).set_bg(BG);
                }
            }
        }
    }
}

use crate::viz::Braille;

fn draw_player(f: &mut Frame, app: &mut App, area: Rect) {
    if app.audio.is_none() {
        f.render_widget(Paragraph::new("Nothing is playing.").style(st(MUTED)), area);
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
    draw_main_window(f.buffer_mut(), a, &cfg, main, spec_h, left_w);
    if eq_h > 0 {
        draw_eq_window(f.buffer_mut(), a, &cfg, eq);
    }
    if wave_h > 0 {
        draw_viz_panel(f.buffer_mut(), a, &mut app.viz, wave);
    }
    if show_pl && pl.height >= 3 {
        draw_playlist(f, a, pl);
    }
}

fn draw_main_window(buf: &mut Buffer, a: &Audio, cfg: &crate::config::Config, r: Rect, spec_h: u16, left_w: u16) {
    let block = panel("VIDEO_KILLER", a.focus == Focus::Main);
    let inner = block.inner(r);
    ratatui::widgets::Widget::render(block, r, buf);
    if inner.width < 20 || inner.height < 5 {
        return;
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
    let blink_off = state == PlayState::Paused && (a.started.elapsed().as_millis() / 500) % 2 == 1;
    put(
        buf,
        inner.x + 1,
        inner.y + 1,
        icon,
        st(if state == PlayState::Playing { RED_HI } else { MUTED }),
        inner.right(),
    );
    let shown = if a.remaining && len > 0.0 { len - pos } else { pos };
    let mut t = fmt_secs(shown);
    if a.remaining && len > 0.0 {
        t = format!("-{t}");
    }
    if !blink_off {
        big_time(buf, inner.x + 4, inner.y, &t, RED_HI, inner.x + left_w);
    }
    let spec = Rect { x: inner.x + 1, y: inner.y + 3, width: left_w.saturating_sub(1), height: spec_h };
    spectrum(buf, spec, &a.bars, &a.peaks);

    // Right: marquee + info + volume + flags
    let rx = inner.x + left_w + 1;
    let rw = inner.right().saturating_sub(rx + 1);
    let right = inner.right() - 1;
    for y in inner.y..inner.y + 3 + spec_h {
        put(buf, rx - 1, y, "│", st(RED_DARK), inner.right());
    }
    let full =
        format!("{}. {} ({})   ***   ", a.index + 1, a.title(), if len > 0.0 { fmt_secs(len) } else { "--:--".into() });
    let chars: Vec<char> = full.chars().collect();
    let text: String = if chars.len() - 9 <= rw as usize {
        full.trim_end_matches(&[' ', '*'][..]).to_string()
    } else {
        let off = (a.started.elapsed().as_millis() / 180) as usize % chars.len();
        (0..rw as usize).map(|i| chars[(off + i) % chars.len()]).collect()
    };
    buf.set_style(Rect { x: rx, y: inner.y, width: rw, height: 1 }, Style::new().bg(PANEL));
    put(buf, rx + 1, inner.y, &text, Style::new().fg(WHITE).bg(PANEL), right);

    let kbps = if len > 0.0 { (a.file_size as f64 * 8.0 / len / 1000.0).round() as u64 } else { 0 };
    let ext = a.path().extension().map(|e| e.to_string_lossy().to_uppercase()).unwrap_or_default();
    let info = format!(
        "{} kbps  {}  {}/{}",
        if kbps > 0 { kbps.to_string() } else { "---".into() },
        ext,
        a.index + 1,
        a.playlist.len()
    );
    put(buf, rx + 1, inner.y + 1, &info, st(RED), right);

    // Volume slider
    let vol_label = format!("VOL {:>3}% ", cfg.volume);
    put(buf, rx + 1, inner.y + 2, &vol_label, st(MUTED), right);
    let vx = rx + 1 + vol_label.len() as u16;
    let vw = right.saturating_sub(vx + 1).min(30);
    let filled = (cfg.volume as f32 / 200.0 * vw as f32).round() as u16;
    for i in 0..vw {
        let (ch, fg) =
            if i < filled { ('▮', if i as f32 / vw as f32 > 0.5 { RED_HI } else { RED }) } else { ('▯', RED_DARK) };
        put(buf, vx + i, inner.y + 2, &ch.to_string(), st(fg), right);
    }

    let flag = |on: bool, s: &str| -> (String, Style) {
        (format!("[{s}]"), if on { Style::new().fg(WHITE).bg(RED).add_modifier(Modifier::BOLD) } else { st(RED_DIM) })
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
        put(buf, rx + 1, inner.y + 5, &analysed, st(MUTED), right);
    }
    if spec_h >= 4 {
        let preset = PRESETS[a.preset].0;
        put(buf, rx + 1, inner.y + 6, &format!("preset: {preset}"), st(MUTED), right);
    }

    // Seek bar and transport buttons across the full width.
    let sy = inner.y + 3 + spec_h;
    seek_bar(
        buf,
        Rect { x: inner.x + 1, y: sy, width: inner.width - 2, height: 1 },
        if len > 0.0 { pos / len } else { 0.0 },
        BG,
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
            Style::new().bg(RED).fg(WHITE).add_modifier(Modifier::BOLD)
        } else {
            Style::new().bg(RED_DARK).fg(TEXT)
        };
        put(buf, bx, by, &s, style, inner.right());
        bx += s.chars().count() as u16;
        put(buf, bx, by, key, st(MUTED), inner.right());
        bx += 2;
    }
    let total = format!("{} / {}", fmt_secs(pos), if len > 0.0 { fmt_secs(len) } else { "--:--".into() });
    let tx = inner.right().saturating_sub(total.len() as u16 + 1);
    if tx > bx {
        put(buf, tx, by, &total, st(RED), inner.right());
    }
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
    let on_style = if on { Style::new().bg(RED).fg(WHITE).add_modifier(Modifier::BOLD) } else { st(RED_DIM) };
    put(buf, inner.x + 1, inner.y, "[ON]", on_style, inner.right());
    let sel_name = if a.eq_sel == 0 { "PREAMP" } else { EQ_LABELS[a.eq_sel - 1] };
    let sel_val = if a.eq_sel == 0 { cfg.eq_preamp } else { cfg.eq_bands[a.eq_sel - 1] };
    let head = format!("{}  {:+.0} dB   preset {}", sel_name, sel_val, PRESETS[a.preset].0);
    put(buf, inner.x + 6, inner.y, &head, st(if focused { WHITE } else { RED }), inner.right());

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
                Some(p) => br.vline(x, p, y, RED_HI),
                None => br.set(x, y, RED_HI),
            }
            prev = Some(y);
        }
        br.render(buf, cr);
    }

    let rows = inner.height - 2; // slider rows
    let top = inner.y + 1;
    let label_y = inner.bottom() - 1;
    put(buf, inner.x, top, "+12", st(MUTED), inner.right());
    put(buf, inner.x + 1, top + rows / 2, "0", st(MUTED), inner.right());
    put(buf, inner.x, top + rows - 1, "-12", st(MUTED), inner.right());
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
                        WHITE
                    } else if on {
                        RED_HI
                    } else {
                        MUTED
                    },
                )
            } else if in_fill && on {
                ('┃', RED)
            } else {
                ('│', RED_DARK)
            };
            put(buf, cx, y, &ch.to_string(), st(fg), inner.right());
            if row == knob {
                put(buf, cx - 1, y, "▐", st(fg), inner.right());
                put(buf, cx + 1, y, "▌", st(fg), inner.right());
            }
        }
        let label = if i == 0 { "PRE" } else { EQ_LABELS[i - 1] };
        let lx = cx.saturating_sub(label.len() as u16 / 2);
        put(buf, lx, label_y, label, if selected { Style::new().fg(WHITE).bg(RED) } else { st(RED) }, inner.right());
    }
}

/// The visualizer panel of the stack (style cycled with w / W).
fn draw_viz_panel(buf: &mut Buffer, a: &Audio, viz: &mut crate::viz::Viz, r: Rect) {
    let title = format!("VISUALIZER · {}", viz.name().to_uppercase());
    let block =
        panel(&title, false).title_top(Line::from(Span::styled(" w style · f fullscreen ", st(MUTED))).right_aligned());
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
    buf.set_style(Rect { height: 2, ..bar }, Style::new().bg(BG));
    seek_bar(
        buf,
        Rect { x: bar.x + 1, width: bar.width.saturating_sub(2), ..bar },
        if len > 0.0 { pos / len } else { 0.0 },
        BG,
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
        st(RED_HI).add_modifier(Modifier::BOLD),
        rx,
    );
    put(buf, rx, info.y, &right, st(MUTED), info.right());
}

fn draw_playlist(f: &mut Frame, a: &Audio, r: Rect) {
    let focused = a.focus == Focus::Playlist;
    let title = match &a.playlist_name {
        Some(n) => format!("PLAYLIST · {n} · {}", a.playlist.len()),
        None => format!("PLAYLIST · this folder · {}", a.playlist.len()),
    };
    let block = panel(&title, focused);
    let inner = block.inner(r);
    f.render_widget(block, r);
    let h = inner.height as usize;
    if h == 0 {
        return;
    }
    let sel = a.pl_sel;
    let start = if sel >= h { sel + 1 - h } else { 0 }.min(a.playlist.len().saturating_sub(h));
    let buf = f.buffer_mut();
    for (row, i) in (start..a.playlist.len()).take(h).enumerate() {
        let y = inner.y + row as u16;
        let current = i == a.index;
        let selected = i == sel;
        let name = crate::app::file_title(&a.playlist[i]);
        let mut style = st(if current { WHITE } else { RED });
        if selected && focused {
            style = Style::new().bg(RED).fg(WHITE);
        } else if selected {
            style = Style::new().bg(RED_DARK).fg(WHITE);
        }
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
}

// --------------------------------------------------------------------- video

/// Controls under a video that VLC draws into the top of the terminal window.
fn draw_embedded_video(f: &mut Frame, app: &mut App, area: Rect) {
    let Some(v) = &app.video else { return };
    let s = v.player.status();
    let buf = f.buffer_mut();
    buf.set_style(area, Style::new().bg(BG).fg(TEXT));
    let top = area.y + v.pic_rows.min(area.height.saturating_sub(crate::app::VIDEO_CONTROL_ROWS));
    let (x0, w) = (area.x + 1, area.width.saturating_sub(2));
    let right = area.right().saturating_sub(1);
    let (pos, len) = (s.position(), s.length());

    // 1: progress bar
    if v.kind == Kind::Video {
        seek_bar(buf, Rect { x: x0, y: top, width: w, height: 1 }, if len > 0.0 { pos / len } else { 0.0 }, BG);
    } else {
        put(buf, x0, top, &"─".repeat(w as usize), st(RED_DIM), right);
    }

    // 2: state + time, title, volume
    let icon = match s.state {
        PlayState::Opening => "…",
        PlayState::Playing => "▶",
        PlayState::Paused => "❚❚",
        PlayState::Stopped => "■",
    };
    let time =
        if v.kind == Kind::Video { format!("{icon} {} / {}", fmt_secs(pos), fmt_secs(len)) } else { icon.to_string() };
    put(buf, x0, top + 1, &time, st(RED_HI).add_modifier(Modifier::BOLD), right);
    let vol = format!("VOL {}%", app.cfg.volume);
    let vol_x = right.saturating_sub(vol.len() as u16);
    put(buf, vol_x, top + 1, &vol, st(RED), right);
    let tx = x0 + time.chars().count() as u16 + 3;
    let title = crate::app::file_title(&v.path);
    let room = vol_x.saturating_sub(tx + 2) as usize;
    put(buf, tx, top + 1, &truncate(&title, room), st(WHITE), vol_x.saturating_sub(1));

    // 3: keys
    let hints: &[(&str, &str)] = &[
        ("Space", "pause"),
        ("←→", "seek"),
        ("PgUp/Dn", "big seek"),
        ("↑↓", "volume"),
        ("f", "fullscreen"),
        ("q", "stop"),
    ];
    let mut x = x0;
    for (k, d) in hints {
        put(buf, x, top + 2, k, st(RED_HI).add_modifier(Modifier::BOLD), right);
        x += k.chars().count() as u16 + 1;
        put(buf, x, top + 2, d, st(MUTED), right);
        x += d.chars().count() as u16 + 2;
    }

    // 4: messages
    if let Some((m, _)) = &app.message {
        put(buf, x0, top + 3, &format!("● {m}"), st(WHITE), right);
    }
}

fn draw_video(f: &mut Frame, app: &mut App, area: Rect) {
    let Some(v) = &app.video else { return };
    let s = v.player.status();
    let w = area.width.min(90);
    let h = area.height.min(14);
    let r = Rect { x: area.x + (area.width - w) / 2, y: area.y + (area.height - h) / 2, width: w, height: h };
    let block = panel(if v.kind == Kind::Image { "PICTURE" } else { "VIDEO" }, true);
    let inner = block.inner(r);
    f.render_widget(block, r);
    let buf = f.buffer_mut();
    let title = crate::app::file_title(&v.path);
    put(
        buf,
        inner.x + 2,
        inner.y + 1,
        &truncate(&title, inner.width as usize - 4),
        st(WHITE).add_modifier(Modifier::BOLD),
        inner.right(),
    );
    let state = match s.state {
        PlayState::Opening => "opening…",
        PlayState::Playing => "▶ playing",
        PlayState::Paused => "❚❚ paused",
        PlayState::Stopped => "■ stopped",
    };
    let where_ = if s.fullscreen { "fullscreen" } else { "windowed" };
    put(
        buf,
        inner.x + 2,
        inner.y + 2,
        &format!("{state} · VLC window ({where_}) · volume {}%", app.cfg.volume),
        st(RED),
        inner.right(),
    );
    if v.list.len() > 1 {
        let n = v.list.iter().position(|p| p == &v.path).map(|i| i + 1).unwrap_or(1);
        let mut line = format!("{} · video {n} of {}", v.list_name.as_deref().unwrap_or("playlist"), v.list.len());
        if app.cfg.video_shuffle {
            line.push_str(" · SHUFFLE");
        }
        if app.cfg.video_loop != crate::config::LoopMode::Off {
            line.push_str(&format!(" · {}", app.cfg.video_loop.label()));
        }
        line.push_str("   (n next · p previous · s shuffle · r repeat)");
        put(buf, inner.x + 2, inner.y + 3, &truncate(&line, inner.width as usize - 4), st(MUTED), inner.right());
    }
    if v.kind == Kind::Video {
        let (pos, len) = (s.position(), s.length());
        seek_bar(
            buf,
            Rect { x: inner.x + 2, y: inner.y + 4, width: inner.width - 4, height: 1 },
            if len > 0.0 { pos / len } else { 0.0 },
            BG,
        );
        let t = format!("{} / {}", fmt_secs(pos), fmt_secs(len));
        put(buf, inner.right() - t.len() as u16 - 2, inner.y + 5, &t, st(RED_HI), inner.right());
    }
    let help = [
        "Keys work here and in the VLC window:",
        "Space pause · ←/→ seek · PgUp/PgDn big seek · ↑/↓ volume",
        if app.x11_window.is_some() && app.cfg.embed_video {
            "f / Esc back into the terminal window · q stop"
        } else {
            "f fullscreen on/off · Esc leave fullscreen · q stop"
        },
        "Any key shows the progress bar on the video again.",
    ];
    for (i, l) in help.iter().enumerate() {
        let y = inner.y + 7 + i as u16;
        if y < inner.bottom() {
            put(buf, inner.x + 2, y, l, st(if i == 0 { MUTED } else { TEXT }), inner.right());
        }
    }
}

// --------------------------------------------------------------------- options

fn draw_options(f: &mut Frame, app: &mut App, area: Rect) {
    let w = area.width.min(90);
    let r = Rect { x: area.x + (area.width - w) / 2, width: w, ..area };
    let block = panel("OPTIONS", true);
    let inner = block.inner(r);
    f.render_widget(block, r);
    let rows = app.option_rows();
    let buf = f.buffer_mut();
    let label_w = 30u16;
    let spacing: u16 = if inner.height as usize >= rows.len() * 2 + 2 { 2 } else { 1 };
    let first = if spacing == 1 { 0 } else { 1 };
    // Scroll so the selected row stays visible on short terminals.
    let visible = (inner.height.saturating_sub(first + 1) / spacing).max(1) as usize;
    let skip = app.options.sel.saturating_sub(visible - 1);
    for (i, (label, value)) in rows.iter().enumerate().skip(skip) {
        let y = inner.y + first + (i - skip) as u16 * spacing;
        if y + 1 >= inner.bottom() {
            break;
        }
        let sel = i == app.options.sel;
        let row = Rect { x: inner.x + 1, y, width: inner.width - 2, height: 1 };
        let base = if sel { Style::new().bg(RED).fg(WHITE) } else { st(TEXT) };
        buf.set_style(row, base);
        put(buf, row.x + 1, y, label, base.add_modifier(Modifier::BOLD), row.right());
        let vx = row.x + label_w;
        let vw = row.width.saturating_sub(label_w + 1) as usize;
        if sel && let Some(edit) = &app.options.editing {
            let shown: String = {
                let n = edit.chars().count();
                edit.chars().skip(n.saturating_sub(vw.saturating_sub(2))).collect()
            };
            let es = Style::new().bg(BG).fg(WHITE);
            buf.set_style(Rect { x: vx, y, width: vw as u16, height: 1 }, es);
            put(buf, vx, y, &format!("{shown}█"), es, row.right());
            continue;
        }
        let shown = if value.is_empty() {
            String::new()
        } else if i <= 8 {
            format!("◀ {value} ▶")
        } else {
            value.clone()
        };
        put(buf, vx, y, &truncate(&shown, vw), base.fg(if sel { WHITE } else { RED_HI }), row.right());
    }
    let hint = if app.options.editing.is_some() {
        "Type a value · Enter save · Esc cancel"
    } else {
        "Settings are saved automatically to ~/.config/video_killer/config"
    };
    if inner.height > 2 {
        put(buf, inner.x + 2, inner.bottom() - 1, hint, st(MUTED), inner.right());
    }
}

// --------------------------------------------------------------------- help

fn draw_help(f: &mut Frame, app: &App, area: Rect) {
    let lines: Vec<(&str, &str)> = match app.screen {
        Screen::Player => vec![
            ("z / x / c / v / b", "previous / play / pause / stop / next"),
            ("Space", "pause / resume"),
            ("← → or [ ]", "seek by the seek step"),
            ("< > or { }", "seek 6× further"),
            ("↑ ↓ or + -", "volume (main panel focused)"),
            ("Tab / Shift+Tab", "focus main · equalizer · playlist"),
            ("EQ: ← → ↑ ↓ 0", "pick band · adjust gain · reset band"),
            ("Playlist: ↑ ↓ Enter", "choose and play a track"),
            ("e / p", "equalizer on/off · next preset"),
            ("s / r / t", "shuffle · repeat off/all/one · remaining time"),
            ("w / W", "next / previous visualizer style"),
            ("f  (Esc)", "fullscreen visualizer on/off"),
            ("a", "add this track to a playlist"),
            ("1 / 2 / 3", "show/hide equalizer · visualizer · playlist"),
            ("Esc", "back to the browser (music keeps playing)"),
        ],
        Screen::Playlists => vec![
            ("Tab / 1 / 2", "music or video playlists"),
            ("↑ ↓", "choose a playlist (or a track on the right)"),
            ("→ / ←", "go into / out of the playlist's items"),
            ("Enter", "play the playlist (from the chosen item)"),
            ("n", "new empty playlist"),
            ("r / F2", "rename the playlist"),
            ("d / Del", "delete playlist · remove the chosen item"),
            ("Shift+↑↓ / K J", "move the chosen item up / down"),
            ("s / m", "shuffle · repeat off/all/one"),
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
        _ => vec![
            ("↑ ↓ / j k", "move"),
            ("Enter / →", "open folder or play media"),
            ("← / Backspace", "parent folder"),
            ("Space", "pause/resume music in the background"),
            ("n", "back to the music player"),
            (".", "show/hide hidden files"),
            ("p", "play a whole folder (with sub-folders)"),
            ("a", "add file / folder to a playlist"),
            ("o", "options"),
            ("Esc", "home"),
            ("Ctrl+C", "quit"),
        ],
    };
    let w = 64.min(area.width);
    let h = (lines.len() as u16 + 4).min(area.height);
    let r = Rect { x: area.x + (area.width - w) / 2, y: area.y + (area.height - h) / 2, width: w, height: h };
    f.render_widget(Clear, r);
    let block = panel("KEYS", true);
    let inner = block.inner(r);
    f.render_widget(block, r);
    let text: Vec<Line> = lines
        .iter()
        .map(|(k, d)| {
            Line::from(vec![
                Span::styled(format!("{k:<22}"), st(RED_HI).add_modifier(Modifier::BOLD)),
                Span::styled(*d, st(TEXT)),
            ])
        })
        .collect();
    f.render_widget(
        Paragraph::new(text).style(st(TEXT)).alignment(Alignment::Left),
        Rect { y: inner.y + 1, height: inner.height.saturating_sub(1), ..inner },
    );
}

// --------------------------------------------------------------------- playlists

fn draw_playlists(f: &mut Frame, app: &mut App, area: Rect) {
    use crate::playlist::PlKind;
    let st_ = &app.playlists;
    let [tabs, body] = Layout::vertical([Constraint::Length(2), Constraint::Min(3)]).areas(area);
    let buf = f.buffer_mut();
    // Tabs + playback modes
    let mut x = tabs.x + 1;
    for kind in [PlKind::Music, PlKind::Video] {
        let label = format!(" {} {} ", if kind == PlKind::Music { "♪" } else { "▶" }, kind.label().to_uppercase());
        let style = if st_.tab == kind {
            Style::new().bg(RED).fg(WHITE).add_modifier(Modifier::BOLD)
        } else {
            Style::new().bg(RED_DARK).fg(TEXT)
        };
        put(buf, x, tabs.y, &label, style, tabs.right());
        x += label.chars().count() as u16 + 1;
    }
    let (shuffle, looping) = match st_.tab {
        PlKind::Music => (app.cfg.music_shuffle, app.cfg.music_loop),
        PlKind::Video => (app.cfg.video_shuffle, app.cfg.video_loop),
    };
    let modes = format!("shuffle {} · {}   ", if shuffle { "ON" } else { "off" }, looping.label().to_lowercase());
    put(buf, tabs.right().saturating_sub(modes.chars().count() as u16), tabs.y, &modes, st(MUTED), tabs.right());
    let folder = crate::playlist::dir(&app.cfg, st_.tab).display().to_string();
    put(buf, tabs.x + 1, tabs.y + 1, &truncate(&folder, tabs.width as usize - 2), st(RED_DIM), tabs.right());

    let [left, right] = Layout::horizontal([Constraint::Percentage(38), Constraint::Percentage(62)]).areas(body);
    let lists_title = format!("{} PLAYLISTS", st_.tab.label().to_uppercase());
    let block = panel(&lists_title, !st_.items_focus);
    let inner = block.inner(left);
    f.render_widget(block, left);
    let st_ = &app.playlists;
    let buf = f.buffer_mut();
    if st_.lists.is_empty() {
        let hint = [
            "No playlists yet.",
            "",
            "n          new empty playlist",
            "a (browser) add a file or a",
            "           whole folder",
            "p (browser) play a folder",
        ];
        for (i, l) in hint.iter().enumerate() {
            put(buf, inner.x + 1, inner.y + i as u16, l, st(if i == 0 { TEXT } else { MUTED }), inner.right());
        }
    }
    let h = inner.height as usize;
    let start = st_.sel.saturating_sub(h.saturating_sub(1));
    for (row, (i, pl)) in st_.lists.iter().enumerate().skip(start).take(h).enumerate() {
        let y = inner.y + row as u16;
        let sel = i == st_.sel;
        let style = match (sel, st_.items_focus) {
            (true, false) => Style::new().bg(RED).fg(WHITE).add_modifier(Modifier::BOLD),
            (true, true) => Style::new().bg(RED_DARK).fg(WHITE),
            _ => st(TEXT),
        };
        buf.set_style(Rect { x: inner.x, y, width: inner.width, height: 1 }, style);
        put(buf, inner.x, y, &truncate(&format!(" ≡ {}", pl.name), inner.width as usize), style, inner.right());
    }

    let sel_name = st_.lists.get(st_.sel).map(|p| p.name.clone()).unwrap_or_default();
    let what = if st_.tab == PlKind::Music { "tracks" } else { "videos" };
    let items_title =
        if sel_name.is_empty() { "ITEMS".to_string() } else { format!("{sel_name} · {} {what}", st_.items.len()) };
    let block = panel(&items_title, st_.items_focus);
    let inner = block.inner(right);
    f.render_widget(block, right);
    let st_ = &app.playlists;
    let buf = f.buffer_mut();
    if st_.items.is_empty() && !st_.lists.is_empty() {
        put(buf, inner.x + 1, inner.y, "Empty. Add music or videos with a in the browser.", st(MUTED), inner.right());
    }
    let h = inner.height as usize;
    let start = st_.item_sel.saturating_sub(h.saturating_sub(1));
    for (row, (i, p)) in st_.items.iter().enumerate().skip(start).take(h).enumerate() {
        let y = inner.y + row as u16;
        let sel = st_.items_focus && i == st_.item_sel;
        let missing = !p.is_file();
        let style = if sel { Style::new().bg(RED).fg(WHITE) } else { st(if missing { MUTED } else { TEXT }) };
        buf.set_style(Rect { x: inner.x, y, width: inner.width, height: 1 }, style);
        let mut line = format!("{:>4}. {}", i + 1, crate::app::file_title(p));
        if missing {
            line.push_str("  (missing)");
        }
        put(buf, inner.x, y, &truncate(&line, inner.width as usize), style, inner.right());
    }
}

/// Modal popups: add-to-playlist picker, name input, delete confirmation.
fn draw_popup(f: &mut Frame, app: &App, area: Rect) {
    use crate::app::{AddChoice, Popup};
    use crate::playlist::PlKind;
    let Some(p) = &app.popup else { return };
    let (title, lines, sel): (String, Vec<Line>, Option<usize>) = match p {
        Popup::AddTo { music, video, choices, sel } => {
            let mut v = vec![];
            let mut parts = vec![];
            if !music.is_empty() {
                parts.push(format!("♪ {} track{}", music.len(), if music.len() == 1 { "" } else { "s" }));
            }
            if !video.is_empty() {
                parts.push(format!("▶ {} video{}", video.len(), if video.len() == 1 { "" } else { "s" }));
            }
            v.push(Line::styled(format!("Adding {}", parts.join(" and ")), st(MUTED)));
            v.push(Line::raw(""));
            for c in choices {
                v.push(match c {
                    AddChoice::New(k) => {
                        Line::styled(format!("+ New {} playlist…", k.label().to_lowercase()), st(RED_HI))
                    }
                    AddChoice::Existing(pl) => Line::styled(
                        format!("{} {}", if pl.kind == PlKind::Music { "♪" } else { "▶" }, pl.name),
                        st(TEXT),
                    ),
                });
            }
            v.push(Line::raw(""));
            v.push(Line::styled("↑↓ choose · Enter add · Esc cancel", st(MUTED)));
            ("ADD TO PLAYLIST".into(), v, Some(*sel + 2))
        }
        Popup::Input { title, text, .. } => (
            title.to_uppercase(),
            vec![
                Line::styled("Name:", st(MUTED)),
                Line::from(vec![
                    Span::styled(text.clone(), st(WHITE).add_modifier(Modifier::BOLD)),
                    Span::styled("█", st(RED_HI)),
                ]),
                Line::raw(""),
                Line::styled("Enter save · Esc cancel", st(MUTED)),
            ],
            None,
        ),
        Popup::Confirm { text, .. } => {
            let mut v: Vec<Line> = word_wrap(text, 54).into_iter().map(|l| Line::styled(l, st(TEXT))).collect();
            v.push(Line::raw(""));
            v.push(Line::styled("y delete · n keep", st(RED_HI)));
            ("DELETE PLAYLIST".into(), v, None)
        }
    };
    let w = 60.min(area.width.saturating_sub(2)).max(20);
    let h = (lines.len() as u16 + 3).min(area.height.saturating_sub(2)).max(5);
    let r =
        Rect { x: area.x + (area.width - w) / 2, y: area.y + (area.height.saturating_sub(h)) / 2, width: w, height: h };
    f.render_widget(Clear, r);
    let block = panel(&title, true);
    let inner = block.inner(r);
    f.render_widget(block, r);
    let inner = Rect {
        x: inner.x + 1,
        y: inner.y + 1,
        width: inner.width.saturating_sub(2),
        height: inner.height.saturating_sub(1),
    };
    // Keep the selected choice visible in long lists.
    let skip = match sel {
        Some(s) if s >= inner.height as usize => s + 1 - inner.height as usize,
        _ => 0,
    };
    let buf = f.buffer_mut();
    for (row, (i, line)) in lines.iter().enumerate().skip(skip).enumerate() {
        if row as u16 >= inner.height {
            break;
        }
        let y = inner.y + row as u16;
        if Some(i) == sel {
            buf.set_style(Rect { x: inner.x, y, width: inner.width, height: 1 }, Style::new().bg(RED).fg(WHITE));
            let text: String = line.spans.iter().map(|s| s.content.as_ref()).collect();
            put(
                buf,
                inner.x + 1,
                y,
                &truncate(&text, inner.width as usize - 1),
                Style::new().bg(RED).fg(WHITE).add_modifier(Modifier::BOLD),
                inner.right(),
            );
        } else {
            buf.set_line(inner.x + 1, y, line, inner.width.saturating_sub(1));
        }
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
