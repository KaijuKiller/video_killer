//! Thumbnails: VLC grabs a frame (video or picture) through its `yuv` video
//! output, we downscale it to a small RGB image cached on disk. It is shown
//! either through `imgcat` (iTerm2 inline images) or as coloured ASCII art.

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

pub struct Thumb {
    pub w: usize,
    pub h: usize,
    pub rgb: Vec<u8>,
    /// Size of the original picture / video frame.
    pub src_w: usize,
    pub src_h: usize,
    /// Image file handed to imgcat (original picture, or a generated PNG).
    pub image_file: PathBuf,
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
    /// Encoded imgcat escape sequences, keyed by (file, cols, rows).
    inline_cache: HashMap<(PathBuf, u16, u16), Vec<u8>>,
    imgcat_bin: Option<PathBuf>,
}

fn which(name: &str) -> Option<PathBuf> {
    let paths = std::env::var_os("PATH")?;
    std::env::split_paths(&paths).map(|d| d.join(name)).find(|p| p.is_file())
}

/// Heuristic for terminals that implement the iTerm2 inline image protocol.
pub fn terminal_supports_inline_images() -> bool {
    if std::env::var_os("TMUX").is_some() && which("imgcat").is_none() {
        return false;
    }
    let tp = std::env::var("TERM_PROGRAM").unwrap_or_default();
    let lc = std::env::var("LC_TERMINAL").unwrap_or_default();
    matches!(tp.as_str(), "iTerm.app" | "WezTerm" | "vscode" | "Tabby" | "mintty")
        || lc == "iTerm2"
        || std::env::var_os("KONSOLE_VERSION").is_some()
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

    /// Escape sequence that draws `t` in a `cols` x `rows` cell box. Uses the
    /// `imgcat` program when installed, otherwise speaks the same iTerm2
    /// protocol directly.
    pub fn inline_bytes(&mut self, t: &Thumb, cols: u16, rows: u16) -> &[u8] {
        let key = (t.image_file.clone(), cols, rows);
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

    if let Ok(data) = fs::read(&raw)
        && data.len() > 12
        && &data[..4] == b"VKT3"
    {
        let rd = |i: usize| u16::from_le_bytes([data[i], data[i + 1]]) as usize;
        let (w, h, src_w, src_h) = (rd(4), rd(6), rd(8), rd(10));
        if data.len() == 12 + w * h * 3 && (kind == Kind::Image || png.exists()) {
            return Some(Thumb { w, h, rgb: data[12..].to_vec(), src_w, src_h, image_file });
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
    out.extend_from_slice(b"VKT3");
    for v in [tw, th, w_disp, h] {
        out.extend_from_slice(&(v.min(65535) as u16).to_le_bytes());
    }
    out.extend_from_slice(&small);
    let _ = fs::write(&raw, out);
    if kind == Kind::Video {
        let _ = fs::write(&png, encode_png(tw, th, &small));
    }
    Some(Thumb { w: tw, h: th, rgb: small, src_w: w_disp, src_h: h, image_file })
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
    fn crc() {
        assert_eq!(crc32(b"IEND"), 0xAE42_6082);
    }
}
