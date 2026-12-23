//! video_killer — a terminal media browser powered by VLC.

mod app;
mod config;
mod dsp;
mod media;
mod offline;
mod playlist;
#[cfg(test)]
mod snapshot;
mod termvideo;
mod theme;
mod thumbs;
mod ui;
mod viz;
mod vlc;

use std::io::Write;
use std::time::Duration;

use ratatui::crossterm::cursor::MoveTo;
use ratatui::crossterm::event::{self, DisableMouseCapture, EnableMouseCapture, Event, KeyEventKind};
use ratatui::crossterm::queue;
use ratatui::layout::Rect;

fn main() -> std::io::Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.iter().any(|a| a == "-h" || a == "--help") {
        println!("video_killer — terminal media browser (VLC backend)\n\nusage: video_killer [FILE|DIR]");
        return Ok(());
    }
    let mut app = app::App::new();
    if let Some(arg) = args.first() {
        let p = std::fs::canonicalize(arg).unwrap_or_else(|_| arg.into());
        if p.is_dir() {
            app.browser.cat = media::Category::Files;
            app.load_dir(p, None);
            app.screen = app::Screen::Browser;
        } else if p.is_file() {
            if let Some(dir) = p.parent() {
                app.browser.cat = media::Category::Files;
                app.load_dir(dir.to_path_buf(), Some(&p));
                app.screen = app::Screen::Browser;
            }
            match media::kind_of(&p) {
                media::Kind::Audio => app.play_audio(p),
                k @ (media::Kind::Video | media::Kind::Image) => app.play_video(p, k),
                media::Kind::Playlist => app.open_playlist_file(&p),
                _ => {}
            }
        }
    }

    let mut terminal = ratatui::init();
    let _ = ratatui::crossterm::execute!(std::io::stdout(), EnableMouseCapture);
    // Leave mouse reporting off if we panic (ratatui's hook restores the rest).
    let hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let _ = ratatui::crossterm::execute!(std::io::stdout(), DisableMouseCapture);
        hook(info);
    }));
    let result = run(&mut terminal, &mut app);
    let _ = ratatui::crossterm::execute!(std::io::stdout(), DisableMouseCapture);
    ratatui::restore();
    // Players and decoders are stopped by their Drop impls.
    drop(app);
    result
}

fn run(terminal: &mut ratatui::DefaultTerminal, app: &mut app::App) -> std::io::Result<()> {
    // The inline image currently drawn on screen (file, area).
    let mut shown_image: Option<(std::path::PathBuf, Rect)> = None;
    let mut shown_kitty = false;
    // Video inside the terminal: the painter, and the last frame drawn.
    let mut painter: Option<termvideo::Painter> = None;
    let mut painted: Option<(u64, Rect)> = None;
    loop {
        app.tick();
        app.image_req = None;
        terminal.draw(|f| ui::draw(f, app))?;

        // Image previews are drawn on top of the ratatui frame.
        let want = app.image_req.take();
        let want_key = want.as_ref().map(|(t, r)| (t.image_file.clone(), *r));
        if want_key != shown_image {
            if shown_image.is_some() {
                // Wipe the old image: full repaint. Kitty images are separate
                // from the text, so delete them first.
                if shown_kitty {
                    let mut out = std::io::stdout();
                    out.write_all(thumbs::KITTY_CLEAR)?;
                    out.flush()?;
                    shown_kitty = false;
                }
                terminal.clear()?;
                terminal.draw(|f| ui::draw(f, app))?;
                app.image_req = None;
            }
            if let Some((thumb, r)) = want
                && let Some(proto) = app.image_proto
            {
                let cell = ratatui::crossterm::terminal::window_size()
                    .ok()
                    .filter(|w| w.width > 0 && w.height > 0 && w.columns > 0 && w.rows > 0)
                    .map(|w| (w.width as f64 / w.columns as f64, w.height as f64 / w.rows as f64));
                let bytes = app.thumbs.inline_bytes(&thumb, r.width, r.height, proto, cell).to_vec();
                shown_kitty = proto == thumbs::Proto::Kitty;
                let mut out = std::io::stdout();
                queue!(out, MoveTo(r.x, r.y))?;
                out.write_all(&bytes)?;
                out.flush()?;
            }
            shown_image = want_key;
        }

        // Video inside the terminal (kitty graphics): draw each new frame.
        let size = terminal.size()?;
        match app.terminal_frame(size.width) {
            Some((frame, area)) => {
                if painted != Some((frame.seq, area)) {
                    let cell = termvideo::cell_size();
                    painter.get_or_insert_with(Default::default).paint(&mut std::io::stdout(), &frame, area, cell)?;
                    painted = Some((frame.seq, area));
                }
            }
            None if painter.is_some() => {
                painter = None;
                painted = None;
                // This deletes every image, previews too: draw them again.
                shown_image = None;
                shown_kitty = false;
                let mut out = std::io::stdout();
                out.write_all(thumbs::KITTY_CLEAR)?;
                out.flush()?;
                terminal.clear()?;
            }
            None => {}
        }

        let timeout = app.frame_ms();
        if event::poll(Duration::from_millis(timeout))? {
            match event::read()? {
                Event::Key(k) if k.kind == KeyEventKind::Press => app.on_key(k),
                Event::Mouse(m) => app.on_mouse(m),
                Event::Resize(..) => {
                    app.on_resize();
                    painted = None;
                    if std::mem::take(&mut shown_kitty) || painter.is_some() {
                        std::io::stdout().write_all(thumbs::KITTY_CLEAR)?;
                    }
                    shown_image = None;
                    terminal.clear()?;
                }
                _ => {}
            }
        }
        if app.quit {
            if shown_kitty || painter.is_some() {
                let mut out = std::io::stdout();
                out.write_all(thumbs::KITTY_CLEAR)?;
                out.flush()?;
            }
            return Ok(());
        }
    }
}
