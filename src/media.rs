//! File system browsing and media type detection.

use std::fs;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    Parent,
    Dir,
    Video,
    Audio,
    Image,
    Playlist,
    Other,
}

impl Kind {
    pub fn icon(self) -> &'static str {
        match self {
            Kind::Parent => "⮐ ",
            Kind::Dir => "▸ ",
            Kind::Video => "▶ ",
            Kind::Audio => "♪ ",
            Kind::Image => "▣ ",
            Kind::Playlist => "≡ ",
            Kind::Other => "· ",
        }
    }
    pub fn label(self) -> &'static str {
        match self {
            Kind::Parent => "Parent folder",
            Kind::Dir => "Folder",
            Kind::Video => "Video",
            Kind::Audio => "Audio",
            Kind::Image => "Picture",
            Kind::Playlist => "Playlist",
            Kind::Other => "File",
        }
    }
    pub fn playable(self) -> bool {
        matches!(self, Kind::Video | Kind::Audio | Kind::Image | Kind::Playlist)
    }
}

/// Which section of the home menu the browser was opened from.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Category {
    Videos,
    Music,
    Pictures,
    Files,
}

impl Category {
    pub fn title(self) -> &'static str {
        match self {
            Category::Videos => "Videos",
            Category::Music => "Music",
            Category::Pictures => "Pictures",
            Category::Files => "Files",
        }
    }
    fn accepts(self, k: Kind) -> bool {
        match self {
            Category::Videos => k == Kind::Video || k == Kind::Playlist,
            Category::Music => k == Kind::Audio || k == Kind::Playlist,
            Category::Pictures => k == Kind::Image,
            Category::Files => true,
        }
    }
}

const VIDEO: &[&str] = &[
    "mp4", "mkv", "avi", "mov", "wmv", "flv", "webm", "m4v", "mpg", "mpeg", "ts", "m2ts", "mts", "3gp", "ogv", "vob",
    "divx", "asf", "rm", "rmvb", "f4v",
];
const AUDIO: &[&str] = &[
    "mp3", "flac", "wav", "ogg", "oga", "opus", "m4a", "aac", "wma", "aiff", "aif", "alac", "ape", "mka", "mpc", "wv",
    "ac3", "dts", "mid", "midi", "mod", "xm", "it", "s3m",
];
const IMAGE: &[&str] = &["jpg", "jpeg", "png", "gif", "bmp", "webp", "tif", "tiff", "tga"];

pub fn kind_of(path: &Path) -> Kind {
    if path.is_dir() {
        return Kind::Dir;
    }
    let ext = path.extension().map(|e| e.to_string_lossy().to_ascii_lowercase()).unwrap_or_default();
    let ext = ext.as_str();
    if VIDEO.contains(&ext) {
        Kind::Video
    } else if AUDIO.contains(&ext) {
        Kind::Audio
    } else if IMAGE.contains(&ext) {
        Kind::Image
    } else if matches!(ext, "m3u" | "m3u8" | "pls") {
        Kind::Playlist
    } else {
        Kind::Other
    }
}

#[derive(Clone, Debug)]
pub struct Entry {
    pub path: PathBuf,
    pub name: String,
    pub kind: Kind,
    pub size: u64,
    pub modified: Option<SystemTime>,
}

pub fn list_dir(dir: &Path, cat: Category, show_hidden: bool) -> std::io::Result<Vec<Entry>> {
    let mut out = Vec::new();
    for de in fs::read_dir(dir)?.flatten() {
        let name = de.file_name().to_string_lossy().into_owned();
        if !show_hidden && name.starts_with('.') {
            continue;
        }
        let path = de.path();
        let kind = kind_of(&path);
        if kind != Kind::Dir && !cat.accepts(kind) {
            continue;
        }
        let md = fs::metadata(&path).ok();
        out.push(Entry {
            path,
            name,
            kind,
            size: md.as_ref().map(|m| m.len()).unwrap_or(0),
            modified: md.and_then(|m| m.modified().ok()),
        });
    }
    out.sort_by(|a, b| {
        (a.kind != Kind::Dir)
            .cmp(&(b.kind != Kind::Dir))
            .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
    });
    if let Some(parent) = dir.parent() {
        out.insert(
            0,
            Entry { path: parent.to_path_buf(), name: "..".into(), kind: Kind::Parent, size: 0, modified: None },
        );
    }
    Ok(out)
}

/// Audio files in the same directory as `file` (the Winamp style playlist).
pub fn sibling_audio(file: &Path) -> Vec<PathBuf> {
    let Some(dir) = file.parent() else { return vec![file.to_path_buf()] };
    let mut v: Vec<PathBuf> = fs::read_dir(dir)
        .map(|rd| rd.flatten().map(|d| d.path()).filter(|p| kind_of(p) == Kind::Audio).collect())
        .unwrap_or_default();
    v.sort_by(|a, b| {
        let name = |p: &PathBuf| p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        crate::playlist::natural_cmp(&name(a), &name(b))
    });
    if !v.iter().any(|p| p == file) {
        v.push(file.to_path_buf());
    }
    v
}

pub fn human_size(n: u64) -> String {
    const U: [&str; 5] = ["B", "KB", "MB", "GB", "TB"];
    let mut f = n as f64;
    let mut i = 0;
    while f >= 1024.0 && i < U.len() - 1 {
        f /= 1024.0;
        i += 1;
    }
    if i == 0 { format!("{n} B") } else { format!("{f:.1} {}", U[i]) }
}

/// Days since epoch -> (year, month, day), proleptic Gregorian (UTC).
pub fn format_time(t: SystemTime) -> String {
    let secs = t.duration_since(SystemTime::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0) as i64;
    let days = secs.div_euclid(86400);
    let rem = secs.rem_euclid(86400);
    // civil_from_days (Howard Hinnant)
    let z = days + 719468;
    let era = z.div_euclid(146097);
    let doe = z - era * 146097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = if m <= 2 { y + 1 } else { y };
    format!("{y:04}-{m:02}-{d:02} {:02}:{:02} UTC", rem / 3600, (rem % 3600) / 60)
}

pub fn fmt_secs(s: f64) -> String {
    let s = s.max(0.0) as u64;
    if s >= 3600 {
        format!("{}:{:02}:{:02}", s / 3600, (s % 3600) / 60, s % 60)
    } else {
        format!("{:02}:{:02}", s / 60, s % 60)
    }
}
