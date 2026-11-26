//! Saved playlists: plain `.m3u8` files (the format VLC, Winamp and most
//! players use) in `<music folder>/Playlists` and `<videos folder>/Playlists`.
//! Music and video playlists are kept separate.

use std::cmp::Ordering;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

use crate::config::Config;
use crate::media::{Kind, kind_of};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum PlKind {
    Music,
    Video,
}

impl PlKind {
    pub fn label(self) -> &'static str {
        match self {
            PlKind::Music => "Music",
            PlKind::Video => "Video",
        }
    }
    pub fn media(self) -> Kind {
        match self {
            PlKind::Music => Kind::Audio,
            PlKind::Video => Kind::Video,
        }
    }
    pub fn other(self) -> PlKind {
        match self {
            PlKind::Music => PlKind::Video,
            PlKind::Video => PlKind::Music,
        }
    }
}

#[derive(Clone, Debug)]
pub struct Playlist {
    pub name: String,
    pub path: PathBuf,
    pub kind: PlKind,
}

/// Folder holding playlists of one kind (created on demand).
pub fn dir(cfg: &Config, kind: PlKind) -> PathBuf {
    let base = match kind {
        PlKind::Music => &cfg.music_dir,
        PlKind::Video => &cfg.video_dir,
    };
    PathBuf::from(base).join("Playlists")
}

pub fn is_playlist_file(p: &Path) -> bool {
    matches!(p.extension().map(|e| e.to_string_lossy().to_ascii_lowercase()).as_deref(), Some("m3u" | "m3u8" | "pls"))
}

/// Saved playlists of one kind, sorted by name.
pub fn list(cfg: &Config, kind: PlKind) -> Vec<Playlist> {
    let mut v: Vec<Playlist> = fs::read_dir(dir(cfg, kind))
        .map(|rd| {
            rd.flatten()
                .map(|e| e.path())
                .filter(|p| p.is_file() && is_playlist_file(p))
                .map(|path| Playlist {
                    name: path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default(),
                    path,
                    kind,
                })
                .collect()
        })
        .unwrap_or_default();
    v.sort_by(|a, b| natural_cmp(&a.name, &b.name));
    v
}

/// Read a playlist file. Relative entries are relative to the playlist's
/// folder; `file://` URIs are decoded; network URLs are skipped.
pub fn load(path: &Path) -> Vec<PathBuf> {
    let Ok(bytes) = fs::read(path) else { return vec![] };
    let text = String::from_utf8_lossy(&bytes);
    let base = path.parent().unwrap_or(Path::new("."));
    let is_pls = path.extension().is_some_and(|e| e.eq_ignore_ascii_case("pls"));
    let mut out = Vec::new();
    for line in text.lines() {
        let line = line.trim().trim_start_matches('\u{feff}');
        let entry = if is_pls {
            match line.split_once('=') {
                Some((k, v)) if k.trim().to_ascii_lowercase().starts_with("file") => v.trim(),
                _ => continue,
            }
        } else {
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            line
        };
        let p = if entry.starts_with("file://") {
            crate::vlc::uri_to_path(entry)
        } else if entry.contains("://") {
            continue;
        } else {
            let p = PathBuf::from(entry);
            if p.is_absolute() { p } else { base.join(p) }
        };
        out.push(p);
    }
    out
}

/// Write an extended M3U (UTF-8) playlist with absolute paths.
pub fn save(path: &Path, items: &[PathBuf]) -> std::io::Result<()> {
    if let Some(d) = path.parent() {
        fs::create_dir_all(d)?;
    }
    let mut s = String::from("#EXTM3U\n");
    for p in items {
        let title = p.file_stem().map(|t| t.to_string_lossy().into_owned()).unwrap_or_default();
        s.push_str(&format!("#EXTINF:-1,{title}\n{}\n", p.display()));
    }
    let tmp = path.with_extension("m3u8.tmp");
    fs::File::create(&tmp)?.write_all(s.as_bytes())?;
    fs::rename(&tmp, path)
}

/// Turn a name typed by the user into a safe file name.
pub fn sanitize(name: &str) -> String {
    let s: String =
        name.trim()
            .chars()
            .map(|c| {
                if matches!(c, '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|') || c.is_control() {
                    '_'
                } else {
                    c
                }
            })
            .collect();
    s.trim_matches('.').trim().chars().take(100).collect()
}

/// Create an empty playlist. Errors if the name is empty or taken.
pub fn create(cfg: &Config, kind: PlKind, name: &str) -> Result<Playlist, String> {
    let name = sanitize(name);
    if name.is_empty() {
        return Err("playlist name is empty".into());
    }
    let path = dir(cfg, kind).join(format!("{name}.m3u8"));
    if path.exists() {
        return Err(format!("a {} playlist named \"{name}\" already exists", kind.label().to_lowercase()));
    }
    save(&path, &[]).map_err(|e| e.to_string())?;
    Ok(Playlist { name, path, kind })
}

pub fn rename(pl: &Playlist, new_name: &str) -> Result<PathBuf, String> {
    let name = sanitize(new_name);
    if name.is_empty() {
        return Err("playlist name is empty".into());
    }
    let ext = pl.path.extension().map(|e| e.to_string_lossy().into_owned()).unwrap_or_else(|| "m3u8".into());
    let to = pl.path.with_file_name(format!("{name}.{ext}"));
    if to != pl.path && to.exists() {
        return Err(format!("\"{name}\" already exists"));
    }
    fs::rename(&pl.path, &to).map_err(|e| e.to_string())?;
    Ok(to)
}

/// Kind of a playlist file judged by its contents (first media entry).
pub fn kind_of_file(path: &Path) -> Option<PlKind> {
    load(path).iter().find_map(|p| match kind_of(p) {
        Kind::Audio => Some(PlKind::Music),
        Kind::Video => Some(PlKind::Video),
        _ => None,
    })
}

/// All media files of one kind inside `path` (recursively for folders),
/// in natural order ("2 track" before "10 track"). Symlinked folders are not
/// followed, to avoid loops. At most 20 000 files.
pub fn collect(path: &Path, kind: PlKind, show_hidden: bool) -> Vec<PathBuf> {
    let want = kind.media();
    let mut out = Vec::new();
    if path.is_file() {
        if kind_of(path) == want {
            out.push(path.to_path_buf());
        } else if is_playlist_file(path) {
            out.extend(load(path).into_iter().filter(|p| kind_of(p) == want));
        }
        return out;
    }
    fn walk(dir: &Path, want: Kind, hidden: bool, out: &mut Vec<PathBuf>) {
        let Ok(rd) = fs::read_dir(dir) else { return };
        let mut entries: Vec<(String, PathBuf, bool)> = rd
            .flatten()
            .filter_map(|e| {
                let name = e.file_name().to_string_lossy().into_owned();
                if !hidden && name.starts_with('.') {
                    return None;
                }
                let ft = e.file_type().ok()?;
                let is_dir = ft.is_dir();
                Some((name, e.path(), is_dir))
            })
            .collect();
        entries.sort_by(|a, b| natural_cmp(&a.0, &b.0));
        // Files of this folder first, then sub-folders (album order).
        for (_, p, is_dir) in &entries {
            if !is_dir && kind_of(p) == want {
                out.push(p.clone());
            }
        }
        for (_, p, is_dir) in &entries {
            if out.len() >= 20_000 {
                return;
            }
            if *is_dir {
                walk(p, want, hidden, out);
            }
        }
    }
    walk(path, want, show_hidden, &mut out);
    out
}

/// Case-insensitive comparison that orders digit runs by value.
pub fn natural_cmp(a: &str, b: &str) -> Ordering {
    let (a, b) = (a.to_lowercase(), b.to_lowercase());
    let (mut ai, mut bi) = (a.chars().peekable(), b.chars().peekable());
    loop {
        match (ai.peek().copied(), bi.peek().copied()) {
            (None, None) => return Ordering::Equal,
            (None, _) => return Ordering::Less,
            (_, None) => return Ordering::Greater,
            (Some(x), Some(y)) if x.is_ascii_digit() && y.is_ascii_digit() => {
                let mut na = String::new();
                while let Some(c) = ai.peek().copied().filter(char::is_ascii_digit) {
                    na.push(c);
                    ai.next();
                }
                let mut nb = String::new();
                while let Some(c) = bi.peek().copied().filter(char::is_ascii_digit) {
                    nb.push(c);
                    bi.next();
                }
                let (ta, tb) = (na.trim_start_matches('0'), nb.trim_start_matches('0'));
                let o = ta.len().cmp(&tb.len()).then_with(|| ta.cmp(tb));
                if o != Ordering::Equal {
                    return o;
                }
            }
            (Some(x), Some(y)) => {
                if x != y {
                    return x.cmp(&y);
                }
                ai.next();
                bi.next();
            }
        }
    }
}

/// Shuffle "bag": every item plays once in random order before any repeats.
pub fn shuffled(n: usize, first: usize, rng: &mut crate::dsp::Rng) -> Vec<usize> {
    let mut v: Vec<usize> = (0..n).filter(|&i| i != first).collect();
    for i in (1..v.len()).rev() {
        let j = rng.below(i + 1);
        v.swap(i, j);
    }
    if first < n {
        v.insert(0, first);
    }
    v
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn natural_order() {
        let mut v = vec!["10 b", "2 a", "1 c", "Track 03", "track 1"];
        v.sort_by(|a, b| natural_cmp(a, b));
        assert_eq!(v, ["1 c", "2 a", "10 b", "track 1", "Track 03"]);
    }

    #[test]
    fn shuffle_is_permutation_starting_with_first() {
        let mut rng = crate::dsp::Rng::new();
        let s = shuffled(10, 4, &mut rng);
        assert_eq!(s[0], 4);
        let mut t = s.clone();
        t.sort();
        assert_eq!(t, (0..10).collect::<Vec<_>>());
    }

    #[test]
    fn m3u_roundtrip_and_formats() {
        let dir = std::env::temp_dir().join(format!("vk-pl-test-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let items = vec![dir.join("a b.mp3"), dir.join("ünï #1.flac")];
        let p = dir.join("x.m3u8");
        save(&p, &items).unwrap();
        assert_eq!(load(&p), items);
        fs::write(dir.join("y.m3u"), "#EXTM3U\nrel.mp3\nhttp://radio/stream\nfile:///tmp/a%20b.mp3\n").unwrap();
        assert_eq!(load(&dir.join("y.m3u")), vec![dir.join("rel.mp3"), PathBuf::from("/tmp/a b.mp3")]);
        fs::write(dir.join("z.pls"), "[playlist]\nFile1=/m/one.mp3\nTitle1=x\nFile2=two.ogg\nNumberOfEntries=2\n")
            .unwrap();
        assert_eq!(load(&dir.join("z.pls")), vec![PathBuf::from("/m/one.mp3"), dir.join("two.ogg")]);
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn sanitize_names() {
        assert_eq!(sanitize("  my/mix: 2024?  "), "my_mix_ 2024_");
        assert_eq!(sanitize(".."), "");
    }
}
