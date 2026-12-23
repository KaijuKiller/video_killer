//! Thumbnails: VLC grabs a frame (video or picture) through its `yuv` video
//! output, we downscale it to a small RGB image cached on disk. It is shown
//! as a real image (kitty graphics protocol in Kitty and Ghostty, iTerm2
//! inline images elsewhere) or as coloured ASCII art.

use std::collections::HashMap;
use std::collections::hash_map::DefaultHasher;
use std::fs;
use std::hash::{Hash, Hasher};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::mpsc::{Sender, channel};
use std::sync::{Arc, Mutex};
use std::thread;

use crate::config::cache_dir;
use crate::media::Kind;
use crate::vlc;

const MAX_W: usize = 320;
const MAX_H: usize = 240;
/// Largest PNG kept for real-image previews (fits a full-height preview pane
/// on a 4K screen without looking soft).
const PNG_MAX_W: usize = 1280;
const PNG_MAX_H: usize = 720;

/// How the terminal draws images.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
pub enum Proto {
    /// Kitty graphics protocol (Kitty, Ghostty).
    Kitty,
    /// iTerm2 inline images (iTerm2, WezTerm, Konsole, VS Code, ...).
    Iterm,
}

pub struct Thumb {
    pub w: usize,
    pub h: usize,
    pub rgb: Vec<u8>,
    /// Size of the original picture / video frame.
    pub src_w: usize,
    pub src_h: usize,
    /// Image file handed to imgcat (original picture, or a generated PNG).
    pub image_file: PathBuf,
    /// Generated PNG of the frame or picture, up to PNG_MAX_W x PNG_MAX_H.
    pub png_file: PathBuf,
}

#[derive(Clone)]
pub enum ThumbState {
    Pending,
    Ready(Arc<Thumb>),
    Failed,
}

pub struct Thumbs {
    states: Arc<Mutex<HashMap<PathBuf, ThumbState>>>,
    tx: Option<Sender<(PathBuf, Kind)>>,
    /// Encoded image escape sequences, keyed by (file, cols, rows, protocol).
    inline_cache: HashMap<(PathBuf, u16, u16, Proto), Vec<u8>>,
    imgcat_bin: Option<PathBuf>,
}

fn which(name: &str) -> Option<PathBuf> {
    let paths = std::env::var_os("PATH")?;
    std::env::split_paths(&paths).map(|d| d.join(name)).find(|p| p.is_file())
}

/// The image protocol this terminal speaks, guessed from its environment.
pub fn detect_protocol() -> Option<Proto> {
    let var = |k: &str| std::env::var(k).unwrap_or_default();
    let tmux = std::env::var_os("TMUX").is_some();
    let (term, tp) = (var("TERM"), var("TERM_PROGRAM"));
    // tmux doesn't pass kitty graphics through.
    let kitty = matches!(term.as_str(), "xterm-kitty" | "xterm-ghostty")
        || tp.eq_ignore_ascii_case("ghostty")
        || std::env::var_os("KITTY_WINDOW_ID").is_some()
        || std::env::var_os("GHOSTTY_RESOURCES_DIR").is_some();
    if kitty && !tmux {
        return Some(Proto::Kitty);
    }
    if tmux && which("imgcat").is_none() {
        return None;
    }
    let iterm = matches!(tp.as_str(), "iTerm.app" | "WezTerm" | "vscode" | "Tabby" | "mintty")
        || var("LC_TERMINAL") == "iTerm2"
        || std::env::var_os("KONSOLE_VERSION").is_some();
    iterm.then_some(Proto::Iterm)
}

impl Thumbs {
    pub fn new(vlc_bin: Option<PathBuf>) -> Self {
        let states: Arc<Mutex<HashMap<PathBuf, ThumbState>>> = Default::default();
        let tx = vlc_bin.map(|vlc_bin| {
            let (tx, rx) = channel::<(PathBuf, Kind)>();
            let st = states.clone();
            thread::spawn(move || {
                let dir = cache_dir().join("thumbs");
                let _ = fs::create_dir_all(&dir);
                for (path, kind) in rx {
                    let r = generate(&vlc_bin, &dir, &path, kind);
                    st.lock().unwrap().insert(
                        path,
                        match r {
                            Some(t) => ThumbState::Ready(Arc::new(t)),
                            None => ThumbState::Failed,
                        },
                    );
                }
            });
            tx
        });
        Thumbs { states, tx, inline_cache: HashMap::new(), imgcat_bin: which("imgcat") }
    }

    pub fn has_imgcat(&self) -> bool {
        self.imgcat_bin.is_some()
    }

    /// Returns the thumbnail state, queueing generation the first time.
    pub fn get(&self, path: &Path, kind: Kind) -> ThumbState {
        if !matches!(kind, Kind::Video | Kind::Image) {
            return ThumbState::Failed;
        }
        let mut st = self.states.lock().unwrap();
        if let Some(s) = st.get(path) {
            return s.clone();
        }
        match &self.tx {
            Some(tx) => {
                st.insert(path.to_path_buf(), ThumbState::Pending);
                let _ = tx.send((path.to_path_buf(), kind));
                ThumbState::Pending
            }
            None => ThumbState::Failed,
        }
    }

    pub fn clear_cache(&mut self) {
        self.states.lock().unwrap().clear();
        self.inline_cache.clear();
        let _ = fs::remove_dir_all(cache_dir().join("thumbs"));
    }

    /// Escape sequence that draws `t` in a `cols` x `rows` cell box, starting
    /// at the cursor. iTerm2: through the `imgcat` program when installed,
    /// otherwise speaking the protocol directly. `cell` is a cell's size in
    /// pixels, when the terminal reports it.
    pub fn inline_bytes(&mut self, t: &Thumb, cols: u16, rows: u16, proto: Proto, cell: Option<(f64, f64)>) -> &[u8] {
        let key = (t.image_file.clone(), cols, rows, proto);
        if proto == Proto::Kitty {
            return self.inline_cache.entry(key).or_insert_with(|| kitty_bytes(t, cols, rows, cell));
        }
        if !self.inline_cache.contains_key(&key) {
            let mut bytes = None;
            if let Some(bin) = &self.imgcat_bin {
                let out = Command::new(bin)
                    .arg("-W")
                    .arg(cols.to_string())
                    .arg("-H")
                    .arg(rows.to_string())
                    .arg(&t.image_file)
                    .stdin(Stdio::null())
                    .stderr(Stdio::null())
                    .output();
                if let Ok(o) = out
                    && o.status.success()
                    && !o.stdout.is_empty()
                {
                    let mut b = o.stdout;
                    while matches!(b.last(), Some(b'\n' | b'\r')) {
                        b.pop();
                    }
                    bytes = Some(b);
                }
            }
            let bytes = bytes.unwrap_or_else(|| {
                let data = fs::read(&t.image_file).unwrap_or_default();
                let mut b = Vec::new();
                let _ = write!(
                    b,
                    "\x1b]1337;File=inline=1;size={};width={cols};height={rows};preserveAspectRatio=1:{}\x07",
                    data.len(),
                    base64(&data)
                );
                b
            });
            self.inline_cache.insert(key.clone(), bytes);
        }
        &self.inline_cache[&key]
    }
}

/// Kitty graphics: deletes every image this program placed.
pub const KITTY_CLEAR: &[u8] = b"\x1b_Ga=d,d=A,q=2\x1b\\";

/// Kitty graphics: transmit `t`'s PNG and show it, as large as fits in
/// `cols` x `rows` cells with its shape kept, centred in that box.
fn kitty_bytes(t: &Thumb, cols: u16, rows: u16, cell: Option<(f64, f64)>) -> Vec<u8> {
    let Ok(png) = fs::read(&t.png_file) else { return Vec::new() };
    // Cells are about twice as tall as wide when the terminal doesn't say.
    let (cw, ch) = cell.filter(|(w, h)| *w > 0.0 && *h > 0.0).unwrap_or((1.0, 2.0));
    let (iw, ih) = (t.src_w.max(1) as f64, t.src_h.max(1) as f64);
    let zoom = (cols as f64 * cw / iw).min(rows as f64 * ch / ih);
    let c = ((iw * zoom / cw).round() as u16).clamp(1, cols.max(1));
    let r = ((ih * zoom / ch).round() as u16).clamp(1, rows.max(1));
    let (dx, dy) = ((cols - c) / 2, (rows - r) / 2);
    let mut out = Vec::new();
    // Move inside the box (relative to the cursor, which the caller placed).
    if dy > 0 {
        let _ = write!(out, "\x1b[{dy}B");
    }
    if dx > 0 {
        let _ = write!(out, "\x1b[{dx}C");
    }
    let data = base64(&png);
    let chunks: Vec<&[u8]> = data.as_bytes().chunks(4096).collect();
    for (i, part) in chunks.iter().enumerate() {
        let more = u8::from(i + 1 < chunks.len());
        if i == 0 {
            // a=T transmit and show; f=100 PNG; c/r size in cells; C=1 keep the
            // cursor where it is; q=2 no replies (they would arrive as input).
            let _ = write!(out, "\x1b_Ga=T,f=100,t=d,c={c},r={r},C=1,q=2,m={more};");
        } else {
            let _ = write!(out, "\x1b_Gm={more};");
        }
        out.extend_from_slice(part);
        out.extend_from_slice(b"\x1b\\");
    }
    out
}

fn cache_key(path: &Path) -> String {
    let mut h = DefaultHasher::new();
    path.hash(&mut h);
    if let Ok(m) = fs::metadata(path) {
        m.len().hash(&mut h);
        if let Ok(t) = m.modified() {
            t.hash(&mut h);
        }
    }
    format!("{:016x}", h.finish())
}

fn generate(vlc_bin: &Path, dir: &Path, path: &Path, kind: Kind) -> Option<Thumb> {
    let key = cache_key(path);
    let raw = dir.join(format!("{key}.rgb"));
    let png = dir.join(format!("{key}.png"));
    let image_file = if kind == Kind::Image { path.to_path_buf() } else { png.clone() };
    let png_file = png.clone();

    if let Ok(data) = fs::read(&raw)
        && data.len() > 12
        && &data[..4] == b"VKT4"
        && png.exists()
    {
        let rd = |i: usize| u16::from_le_bytes([data[i], data[i + 1]]) as usize;
        let (w, h, src_w, src_h) = (rd(4), rd(6), rd(8), rd(10));
        if data.len() == 12 + w * h * 3 {
            return Some(Thumb { w, h, rgb: data[12..].to_vec(), src_w, src_h, image_file, png_file });
        }
    }

    let y4m = dir.join(format!("{key}.y4m"));
    // Skip intros: try a few seconds in, then the very start for short clips.
    let starts: &[f64] = if kind == Kind::Video { &[12.0, 0.0] } else { &[0.0] };
    let mut frame = None;
    for &s in starts {
        if vlc::grab_frame(vlc_bin, path, s, &y4m) {
            frame = read_y4m_frame(&y4m);
            if frame.is_some() {
                break;
            }
        }
    }
    let _ = fs::remove_file(&y4m);
    let (w, h, rgb, sar) = frame?;
    let (tw, th, small) = downscale(w, h, &rgb, MAX_W, MAX_H);
    // Report the size as displayed (non-square pixels stretched).
    let w_disp = ((w as f64 * sar).round() as usize).max(1);

    let mut out = Vec::with_capacity(12 + small.len());
    out.extend_from_slice(b"VKT4");
    for v in [tw, th, w_disp, h] {
        out.extend_from_slice(&(v.min(65535) as u16).to_le_bytes());
    }
    out.extend_from_slice(&small);
    // The PNG (shown as a real image) keeps more detail than the ASCII copy.
    let (pw, ph, big) = downscale(w, h, &rgb, PNG_MAX_W, PNG_MAX_H);
    let _ = fs::write(&png, encode_png(pw, ph, &big));
    let _ = fs::write(&raw, out);
    Some(Thumb { w: tw, h: th, rgb: small, src_w: w_disp, src_h: h, image_file, png_file })
}

/// Frame size of a video, from the thumbnail cache or by grabbing a frame.
pub fn source_size(vlc_bin: &Path, path: &Path) -> Option<(usize, usize)> {
    let dir = cache_dir().join("thumbs");
    let _ = fs::create_dir_all(&dir);
    generate(vlc_bin, &dir, path, Kind::Video).map(|t| (t.src_w, t.src_h))
}

/// Read the first frame of a YUV4MPEG2 (I420) file and convert it to RGB.
fn read_y4m_frame(path: &Path) -> Option<(usize, usize, Vec<u8>, f64)> {
    let data = fs::read(path).ok()?;
    let nl = data.iter().position(|&b| b == b'\n')?;
    let header = std::str::from_utf8(&data[..nl]).ok()?;
    if !header.starts_with("YUV4MPEG2") {
        return None;
    }
    let (mut w, mut h) = (0usize, 0usize);
    let mut sar = 1.0f64;
    for tok in header.split_whitespace() {
        if let Some(v) = tok.strip_prefix('W') {
            w = v.parse().ok()?;
        } else if let Some(v) = tok.strip_prefix('H') {
            h = v.parse().ok()?;
        } else if let Some(v) = tok.strip_prefix('A') {
            // pixel aspect ratio n:d (anamorphic video)
            if let Some((n, d)) = v.split_once(':') {
                let (n, d): (f64, f64) = (n.parse().unwrap_or(0.0), d.parse().unwrap_or(0.0));
                if n > 0.0 && d > 0.0 {
                    sar = n / d;
                }
            }
        }
    }
    if w == 0 || h == 0 {
        return None;
    }
    let rest = &data[nl + 1..];
    let fnl = rest.iter().position(|&b| b == b'\n')?;
    let px = &rest[fnl + 1..];
    let (cw, ch) = (w.div_ceil(2), h.div_ceil(2));
    if px.len() < w * h + 2 * cw * ch {
        return None;
    }
    let (yp, up, vp) = (&px[..w * h], &px[w * h..w * h + cw * ch], &px[w * h + cw * ch..]);
    let mut rgb = Vec::with_capacity(w * h * 3);
    for y in 0..h {
        for x in 0..w {
            let yy = yp[y * w + x] as f32;
            let u = up[(y / 2) * cw + x / 2] as f32 - 128.0;
            let v = vp[(y / 2) * cw + x / 2] as f32 - 128.0;
            // BT.601 limited range
            let c = (yy - 16.0) * 1.164;
            rgb.push((c + 1.596 * v).clamp(0.0, 255.0) as u8);
            rgb.push((c - 0.392 * u - 0.813 * v).clamp(0.0, 255.0) as u8);
            rgb.push((c + 2.017 * u).clamp(0.0, 255.0) as u8);
        }
    }
    Some((w, h, rgb, sar))
}

/// Box-filter downscale preserving aspect ratio.
pub fn downscale(w: usize, h: usize, rgb: &[u8], mw: usize, mh: usize) -> (usize, usize, Vec<u8>) {
    let scale = (mw as f64 / w as f64).min(mh as f64 / h as f64).min(1.0);
    let tw = ((w as f64 * scale).round() as usize).max(1);
    let th = ((h as f64 * scale).round() as usize).max(1);
    let mut out = Vec::with_capacity(tw * th * 3);
    for ty in 0..th {
        let y0 = ty * h / th;
        let y1 = ((ty + 1) * h / th).max(y0 + 1);
        for tx in 0..tw {
            let x0 = tx * w / tw;
            let x1 = ((tx + 1) * w / tw).max(x0 + 1);
            let mut acc = [0u32; 3];
            let mut n = 0u32;
            for y in y0..y1 {
                for x in x0..x1 {
                    let i = (y * w + x) * 3;
                    acc[0] += rgb[i] as u32;
                    acc[1] += rgb[i + 1] as u32;
                    acc[2] += rgb[i + 2] as u32;
                    n += 1;
                }
            }
            out.extend(acc.iter().map(|a| (a / n) as u8));
        }
    }
    (tw, th, out)
}

// ---------------------------------------------------------------------------
// Minimal PNG writer (stored / uncompressed deflate) and base64
// ---------------------------------------------------------------------------

fn crc32(data: &[u8]) -> u32 {
    let mut c = 0xFFFF_FFFFu32;
    for &b in data {
        c ^= b as u32;
        for _ in 0..8 {
            c = if c & 1 != 0 { 0xEDB8_8320 ^ (c >> 1) } else { c >> 1 };
        }
    }
    !c
}

fn chunk(out: &mut Vec<u8>, kind: &[u8; 4], data: &[u8]) {
    out.extend_from_slice(&(data.len() as u32).to_be_bytes());
    let mut body = Vec::with_capacity(4 + data.len());
    body.extend_from_slice(kind);
    body.extend_from_slice(data);
    out.extend_from_slice(&body);
    out.extend_from_slice(&crc32(&body).to_be_bytes());
}

pub fn encode_png(w: usize, h: usize, rgb: &[u8]) -> Vec<u8> {
    let mut raw = Vec::with_capacity(h * (w * 3 + 1));
    for y in 0..h {
        raw.push(0); // filter: none
        raw.extend_from_slice(&rgb[y * w * 3..(y + 1) * w * 3]);
    }
    let mut z = vec![0x78, 0x01];
    let chunks: Vec<&[u8]> = raw.chunks(65535).collect();
    for (i, c) in chunks.iter().enumerate() {
        z.push(if i + 1 == chunks.len() { 1 } else { 0 });
        z.extend_from_slice(&(c.len() as u16).to_le_bytes());
        z.extend_from_slice(&(!(c.len() as u16)).to_le_bytes());
        z.extend_from_slice(c);
    }
    let (mut a, mut b) = (1u32, 0u32);
    for &x in &raw {
        a = (a + x as u32) % 65521;
        b = (b + a) % 65521;
    }
    z.extend_from_slice(&((b << 16) | a).to_be_bytes());

    let mut out = vec![0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A];
    let mut ihdr = Vec::new();
    ihdr.extend_from_slice(&(w as u32).to_be_bytes());
    ihdr.extend_from_slice(&(h as u32).to_be_bytes());
    ihdr.extend_from_slice(&[8, 2, 0, 0, 0]);
    chunk(&mut out, b"IHDR", &ihdr);
    chunk(&mut out, b"IDAT", &z);
    chunk(&mut out, b"IEND", &[]);
    out
}

pub fn base64(data: &[u8]) -> String {
    const T: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut s = String::with_capacity(data.len().div_ceil(3) * 4);
    for c in data.chunks(3) {
        let n = (c[0] as u32) << 16 | (*c.get(1).unwrap_or(&0) as u32) << 8 | *c.get(2).unwrap_or(&0) as u32;
        s.push(T[(n >> 18) as usize & 63] as char);
        s.push(T[(n >> 12) as usize & 63] as char);
        s.push(if c.len() > 1 { T[(n >> 6) as usize & 63] as char } else { '=' });
        s.push(if c.len() > 2 { T[n as usize & 63] as char } else { '=' });
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn b64() {
        assert_eq!(base64(b"Man"), "TWFu");
        assert_eq!(base64(b"Ma"), "TWE=");
        assert_eq!(base64(b"M"), "TQ==");
    }
    #[test]
    fn kitty_sequence() {
        let dir = std::env::temp_dir().join(format!("vk-kitty-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let png_file = dir.join("t.png");
        // Noise, so the PNG (stored, uncompressed) needs several 4096-byte chunks.
        let rgb: Vec<u8> = (0..64 * 36 * 3).map(|i: u32| (i.wrapping_mul(2_654_435_761) >> 24) as u8).collect();
        fs::write(&png_file, encode_png(64, 36, &rgb)).unwrap();
        // A 16:9 picture in a 40x40 cell box, cells 10x20 px: 400 px wide, so
        // 225 px tall = 11 rows, centred 14 rows down.
        let t = Thumb { w: 64, h: 36, rgb, src_w: 1920, src_h: 1080, image_file: png_file.clone(), png_file };
        let b = String::from_utf8(kitty_bytes(&t, 40, 40, Some((10.0, 20.0)))).unwrap();
        assert!(b.starts_with("\x1b[14B\x1b_Ga=T,f=100,t=d,c=40,r=11,C=1,q=2,m=1;"), "{}", &b[..60]);
        let parts: Vec<&str> = b.split("\x1b\\").filter(|p| !p.is_empty()).collect();
        assert!(parts.len() > 2);
        assert!(parts[1..parts.len() - 1].iter().all(|p| p.starts_with("\x1b_Gm=1;")));
        assert!(parts.last().unwrap().starts_with("\x1b_Gm=0;"));
        let data: String = parts.iter().map(|p| &p[p.find(';').unwrap() + 1..]).collect();
        assert_eq!(data, base64(&fs::read(&t.png_file).unwrap()));
        assert!(parts.iter().all(|p| p.len() - p.find(';').unwrap() - 1 <= 4096));
        // Tall box, no pixel size: assume 1:2 cells; centred sideways.
        let b = String::from_utf8(kitty_bytes(&t, 100, 10, None)).unwrap();
        assert!(b.starts_with("\x1b[32C\x1b_Ga=T,f=100,t=d,c=36,r=10,"), "{}", &b[..50]);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn crc() {
        assert_eq!(crc32(b"IEND"), 0xAE42_6082);
    }
}
