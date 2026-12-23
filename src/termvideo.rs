//! Video inside the terminal, for terminals with the kitty graphics protocol
//! (Kitty, Ghostty).
//!
//! VLC plays the file as usual (sound, clock, playlist, Lua control), but its
//! video output is `yuv`: it writes each decoded frame, at the moment it is due,
//! into a pipe as YUV4MPEG2. A thread here reads the pipe and keeps the latest
//! frame, scaled and converted to RGB. The main loop hands each new frame to
//! the terminal through a temporary file (the protocol's fast local path), so
//! picture and sound stay in sync on VLC's clock.

use std::collections::VecDeque;
use std::fs::{self, File};
use std::io::{self, BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;

use ratatui::layout::Rect;

use crate::thumbs::base64;

/// Largest frame passed to the terminal (it scales it to the cells anyway).
const MAX_W: usize = 1920;
const MAX_H: usize = 1080;

/// A decoded frame, already at its displayed shape (non-square pixels applied).
pub struct Frame {
    pub w: usize,
    pub h: usize,
    pub rgb: Vec<u8>,
    /// Counts frames, so the main loop can tell a new one.
    pub seq: u64,
}

#[derive(Default)]
struct Shared {
    latest: Option<Arc<Frame>>,
    /// Largest size wanted, in pixels (the picture area).
    max: (usize, usize),
    seq: u64,
}

/// The pipe VLC writes frames into, and the thread that reads it.
pub struct FrameSource {
    pub fifo: PathBuf,
    dir: PathBuf,
    shared: Arc<Mutex<Shared>>,
    stop: Arc<AtomicBool>,
}

/// Whether this terminal can show video this way: kitty graphics, on this
/// machine (the temporary files must be readable by the terminal).
pub fn available() -> bool {
    cfg!(unix)
        && crate::thumbs::detect_protocol() == Some(crate::thumbs::Proto::Kitty)
        && std::env::var_os("SSH_CONNECTION").is_none()
        && std::env::var_os("SSH_TTY").is_none()
}

impl FrameSource {
    pub fn new() -> Option<FrameSource> {
        if !cfg!(unix) {
            return None;
        }
        let nanos =
            std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.subsec_nanos()).unwrap_or(0);
        let dir = std::env::temp_dir().join(format!("video_killer-{}-{nanos}", std::process::id()));
        fs::create_dir_all(&dir).ok()?;
        let fifo = dir.join("frames.y4m");
        let made = Command::new("mkfifo").arg("-m").arg("600").arg(&fifo).status().is_ok_and(|s| s.success());
        if !made {
            let _ = fs::remove_dir_all(&dir);
            return None;
        }
        let shared = Arc::new(Mutex::new(Shared { max: (MAX_W, MAX_H), ..Default::default() }));
        let stop = Arc::new(AtomicBool::new(false));
        let (f, sh, st) = (fifo.clone(), shared.clone(), stop.clone());
        thread::spawn(move || read_frames(&f, &sh, &st));
        Some(FrameSource { fifo, dir, shared, stop })
    }

    /// Size of the picture area in pixels; frames are scaled to fit it.
    pub fn set_max(&self, w: usize, h: usize) {
        self.shared.lock().unwrap().max = (w.clamp(16, MAX_W), h.clamp(16, MAX_H));
    }

    pub fn latest(&self) -> Option<Arc<Frame>> {
        self.shared.lock().unwrap().latest.clone()
    }
}

impl Drop for FrameSource {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        // The reader may be waiting for VLC to open the pipe: open it for
        // writing ourselves, without blocking, to wake it up.
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            #[cfg(target_os = "linux")]
            const O_NONBLOCK: i32 = 0o4000;
            #[cfg(not(target_os = "linux"))]
            const O_NONBLOCK: i32 = 0x0004;
            let _ = fs::OpenOptions::new().write(true).custom_flags(O_NONBLOCK).open(&self.fifo);
        }
        let _ = fs::remove_dir_all(&self.dir);
    }
}

/// Reads YUV4MPEG2 streams from the pipe until stopped. VLC reopens the pipe
/// for each file of a playlist, so it is opened again after each end.
fn read_frames(fifo: &Path, shared: &Mutex<Shared>, stop: &AtomicBool) {
    while !stop.load(Ordering::SeqCst) {
        let Ok(file) = File::open(fifo) else { return };
        let mut r = BufReader::with_capacity(1 << 20, file);
        let mut line = Vec::new();
        if !read_line(&mut r, &mut line) || !line.starts_with(b"YUV4MPEG2") {
            continue;
        }
        let Some((w, h, sar)) = parse_header(&line) else { continue };
        let ysz = w * h;
        let csz = w.div_ceil(2) * h.div_ceil(2);
        let mut buf = vec![0u8; ysz + 2 * csz];
        while !stop.load(Ordering::SeqCst) {
            if !read_line(&mut r, &mut line) || !line.starts_with(b"FRAME") || r.read_exact(&mut buf).is_err() {
                break;
            }
            let max = shared.lock().unwrap().max;
            let (ow, oh, rgb) = to_rgb(&buf, w, h, sar, max);
            let mut s = shared.lock().unwrap();
            s.seq += 1;
            s.latest = Some(Arc::new(Frame { w: ow, h: oh, rgb, seq: s.seq }));
        }
    }
}

/// One header line (without the newline); false at the end of the stream.
fn read_line(r: &mut impl BufRead, line: &mut Vec<u8>) -> bool {
    line.clear();
    match r.read_until(b'\n', line) {
        Ok(n) if n > 0 && line.ends_with(b"\n") && n < 1024 => {
            line.pop();
            true
        }
        _ => false,
    }
}

/// Width, height and pixel aspect ratio from a YUV4MPEG2 header (I420 only).
fn parse_header(line: &[u8]) -> Option<(usize, usize, f64)> {
    let text = std::str::from_utf8(line).ok()?;
    let (mut w, mut h, mut sar) = (0, 0, 1.0);
    for t in text.split_ascii_whitespace().skip(1) {
        let (k, v) = t.split_at(1);
        match k {
            "W" => w = v.parse().ok()?,
            "H" => h = v.parse().ok()?,
            "A" => {
                if let Some((a, b)) = v.split_once(':')
                    && let (Ok(a), Ok(b)) = (a.parse::<f64>(), b.parse::<f64>())
                    && a > 0.0
                    && b > 0.0
                {
                    sar = a / b;
                }
            }
            "C" if !v.starts_with("420") => return None,
            _ => {}
        }
    }
    (w > 0 && h > 0).then_some((w, h, sar))
}

/// I420 to RGB, scaled (nearest pixel) to fit `max` at the displayed shape.
/// BT.709 colours for HD, BT.601 below, limited range.
fn to_rgb(yuv: &[u8], w: usize, h: usize, sar: f64, max: (usize, usize)) -> (usize, usize, Vec<u8>) {
    let dw = w as f64 * sar;
    let scale = (max.0 as f64 / dw).min(max.1 as f64 / h as f64).min(1.0);
    let ow = ((dw * scale).round() as usize).max(1);
    let oh = ((h as f64 * scale).round() as usize).max(1);
    let (cw, ysz) = (w.div_ceil(2), w * h);
    let csz = cw * h.div_ceil(2);
    let (u_plane, v_plane) = (&yuv[ysz..ysz + csz], &yuv[ysz + csz..]);
    // Coefficients × 1024: (V→R, U→G, V→G, U→B).
    let (vr, ug, vg, ub) = if h >= 720 { (1836, 218, 546, 2163) } else { (1634, 401, 832, 2066) };
    let xs: Vec<usize> = (0..ow).map(|x| (x * w / ow).min(w - 1)).collect();
    let mut out = Vec::with_capacity(ow * oh * 3);
    for oy in 0..oh {
        let sy = (oy * h / oh).min(h - 1);
        let (yrow, crow) = (&yuv[sy * w..sy * w + w], (sy / 2) * cw);
        for &sx in &xs {
            let y = (yrow[sx] as i32 - 16).max(0) * 1192;
            let u = u_plane[crow + sx / 2] as i32 - 128;
            let v = v_plane[crow + sx / 2] as i32 - 128;
            let c = |x: i32| ((x + 512) >> 10).clamp(0, 255) as u8;
            out.push(c(y + vr * v));
            out.push(c(y - ug * u - vg * v));
            out.push(c(y + ub * u));
        }
    }
    (ow, oh, out)
}

/// Shows frames in the terminal with the kitty graphics protocol. Two image
/// ids take turns, so the old frame is removed only after the new one is up.
#[derive(Default)]
pub struct Painter {
    turn: bool,
    files: VecDeque<PathBuf>,
    n: u64,
}

const IDS: [u32; 2] = [0x766b_0001, 0x766b_0002];

impl Painter {
    /// Draw `frame` as large as fits in `area` (cells), centred, keeping its
    /// shape. `cell` is a cell's size in pixels (assumed 1:2 if unknown).
    pub fn paint(
        &mut self,
        out: &mut impl Write,
        frame: &Frame,
        area: Rect,
        cell: Option<(f64, f64)>,
    ) -> io::Result<()> {
        if area.width == 0 || area.height == 0 {
            return Ok(());
        }
        let (c, r) = fit_cells(frame.w, frame.h, area.width, area.height, cell);
        let (x, y) = (area.x + (area.width - c) / 2, area.y + (area.height - r) / 2);
        // The protocol's temporary-file medium: the terminal reads the file
        // and deletes it. The name must contain "tty-graphics-protocol".
        self.n += 1;
        let path = std::env::temp_dir().join(format!(
            "tty-graphics-protocol-video_killer-{}-{}.rgb",
            std::process::id(),
            self.n
        ));
        fs::write(&path, &frame.rgb)?;
        self.files.push_back(path.clone());
        // A terminal that didn't take a file leaves it behind: keep at most a
        // few around.
        while self.files.len() > 8 {
            if let Some(old) = self.files.pop_front() {
                let _ = fs::remove_file(old);
            }
        }
        self.turn = !self.turn;
        let (id, old) = if self.turn { (IDS[0], IDS[1]) } else { (IDS[1], IDS[0]) };
        let name = base64(path.as_os_str().as_encoded_bytes());
        write!(
            out,
            "\x1b[{};{}H\x1b_Ga=T,f=24,s={},v={},t=t,i={id},p=1,c={c},r={r},C=1,q=2;{name}\x1b\\\x1b_Ga=d,d=I,i={old},q=2\x1b\\",
            y + 1,
            x + 1,
            frame.w,
            frame.h,
        )?;
        out.flush()
    }
}

impl Drop for Painter {
    fn drop(&mut self) {
        for f in self.files.drain(..) {
            let _ = fs::remove_file(f);
        }
    }
}

/// Cells that a `w` x `h` picture takes when as large as fits `cols` x `rows`.
pub fn fit_cells(w: usize, h: usize, cols: u16, rows: u16, cell: Option<(f64, f64)>) -> (u16, u16) {
    let (cw, ch) = cell.filter(|(a, b)| *a > 0.0 && *b > 0.0).unwrap_or((1.0, 2.0));
    let zoom = (cols as f64 * cw / w.max(1) as f64).min(rows as f64 * ch / h.max(1) as f64);
    let c = ((w as f64 * zoom / cw).round() as u16).clamp(1, cols.max(1));
    let r = ((h as f64 * zoom / ch).round() as u16).clamp(1, rows.max(1));
    (c, r)
}

/// A cell's size in pixels, when the terminal reports it.
pub fn cell_size() -> Option<(f64, f64)> {
    ratatui::crossterm::terminal::window_size()
        .ok()
        .filter(|w| w.width > 0 && w.height > 0 && w.columns > 0 && w.rows > 0)
        .map(|w| (w.width as f64 / w.columns as f64, w.height as f64 / w.rows as f64))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn header() {
        assert_eq!(parse_header(b"YUV4MPEG2 W1920 H1080 F25:1 Ip A1:1"), Some((1920, 1080, 1.0)));
        assert_eq!(parse_header(b"YUV4MPEG2 W720 H576 F25:1 Ip A16:15 C420jpeg"), Some((720, 576, 16.0 / 15.0)));
        assert_eq!(parse_header(b"YUV4MPEG2 W720 H576 C444"), None);
    }

    #[test]
    fn colours_and_scaling() {
        // 4x2 frame: left half white, right half pure red (BT.601 values).
        let (w, h) = (4, 2);
        let mut yuv = vec![235, 235, 81, 81, 235, 235, 81, 81];
        yuv.extend([128, 90]); // U
        yuv.extend([128, 240]); // V
        let (ow, oh, rgb) = to_rgb(&yuv, w, h, 1.0, (2, 2));
        assert_eq!((ow, oh), (2, 1));
        assert!(rgb[..3].iter().all(|&c| c >= 250), "{rgb:?}");
        assert!(rgb[3] >= 250 && rgb[4] <= 5 && rgb[5] <= 5, "{rgb:?}");
        // Non-square pixels: 720x576 at 16:15 shows as 768x576.
        let yuv = vec![128u8; 720 * 576 * 3 / 2];
        let (ow, oh, _) = to_rgb(&yuv, 720, 576, 16.0 / 15.0, (MAX_W, MAX_H));
        assert_eq!((ow, oh), (768, 576));
    }

    #[test]
    fn fits() {
        // 16:9 in 100x30 cells of 10x20 px: limited by height.
        // 16:9 in 100x30 cells of 10x20 px (1000x600 px): full width, 28 rows.
        assert_eq!(fit_cells(1920, 1080, 100, 30, Some((10.0, 20.0))), (100, 28));
        // Portrait in the same box: full height.
        assert_eq!(fit_cells(1080, 1920, 100, 30, Some((10.0, 20.0))), (34, 30));
    }
}
