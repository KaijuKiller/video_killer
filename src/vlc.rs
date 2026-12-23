//! Everything that talks to VLC.
//!
//! * [`Player`] runs `vlc -I luaintf --lua-intf=video_killer`, our own Lua
//!   control interface (see `assets/video_killer.lua`). Commands are appended
//!   to a small command file, status comes back as `VKSTAT` lines on stdout.
//! * [`PcmStream`] runs a second, headless VLC that transcodes the audio file
//!   to raw stereo PCM on stdout. The visualizers read the real samples at the
//!   playback position reported by the player.

use std::collections::VecDeque;
use std::fs::{self, File, OpenOptions};
use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use crate::config::{Config, LoopMode, cache_dir, home_dir};

const LUA_SCRIPT: &str = include_str!("../assets/video_killer.lua");

/// Sample rate of the decoded analysis stream.
pub const PCM_RATE: u32 = 32000;
/// Samples per min/max block of the waveform overview.
pub const PEAK_BLOCK: usize = 256;

/// VLC's equalizer is at unity gain with a 12 dB preamp.
pub const VLC_PREAMP_OFFSET: f32 = 12.0;

static UNIQUE: AtomicU64 = AtomicU64::new(0);

pub fn unique_id() -> u64 {
    let t =
        std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos() as u64).unwrap_or(0);
    t ^ (std::process::id() as u64) << 32 ^ UNIQUE.fetch_add(1, Ordering::Relaxed)
}

/// The `vlc/` folder shipped next to the video_killer executable, if any.
pub fn bundle_dir() -> Option<PathBuf> {
    let exe = std::env::current_exe().ok()?;
    let exe = fs::canonicalize(&exe).unwrap_or(exe);
    let dir = exe.parent()?.join("vlc");
    dir.is_dir().then_some(dir)
}

/// The private VLC copy shipped with video_killer.
pub fn bundled_vlc() -> Option<PathBuf> {
    let dir = bundle_dir()?;
    let candidates: &[&str] = if cfg!(target_os = "macos") {
        &["VLC.app/Contents/MacOS/VLC"]
    } else if cfg!(windows) {
        &["vlc.exe"]
    } else {
        &["bin/vlc"]
    };
    candidates.iter().map(|c| dir.join(c)).find(|p| p.is_file())
}

pub fn is_bundled(vlc: &Path) -> bool {
    bundle_dir().map(|d| vlc.starts_with(d)).unwrap_or(false)
}

/// Order: path set in Options, bundled copy, system install.
pub fn find_vlc(cfg: &Config) -> Option<PathBuf> {
    let configured = cfg.vlc_path.trim();
    if !configured.is_empty() {
        let p = PathBuf::from(configured);
        if p.is_file() {
            return Some(p);
        }
        notice(format!("VLC path in Options is not a program ({configured}); using automatic detection"));
    }
    if let Some(p) = bundled_vlc() {
        return Some(p);
    }
    let names: &[&str] = if cfg!(windows) { &["vlc.exe"] } else { &["vlc"] };
    if let Some(paths) = std::env::var_os("PATH") {
        for dir in std::env::split_paths(&paths) {
            for n in names {
                let p = dir.join(n);
                if p.is_file() {
                    return Some(p);
                }
            }
        }
    }
    let fallbacks = [
        "/Applications/VLC.app/Contents/MacOS/VLC",
        "C:\\Program Files\\VideoLAN\\VLC\\vlc.exe",
        "C:\\Program Files (x86)\\VideoLAN\\VLC\\vlc.exe",
        "/snap/bin/vlc",
    ];
    fallbacks.iter().map(PathBuf::from).find(|p| p.is_file())
}

/// Private "home" for the VLC processes video_killer starts (Linux/BSD):
/// VLC's per-user data (including our Lua interface) lives here instead of
/// in the user's own VLC folders, so an installed VLC is never touched.
fn private_data_home() -> PathBuf {
    std::env::var_os("XDG_DATA_HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| home_dir().join(".local/share"))
        .join("video_killer/vlc-home")
}

/// Directory where VLC looks for user Lua interface scripts.
fn lua_intf_dir() -> PathBuf {
    if cfg!(all(unix, not(target_os = "macos"))) {
        return private_data_home().join("vlc/lua/intf");
    }
    if cfg!(target_os = "macos") {
        home_dir().join("Library/Application Support/org.videolan.vlc/lua/intf")
    } else if cfg!(windows) {
        std::env::var_os("APPDATA").map(PathBuf::from).unwrap_or_else(home_dir).join("vlc\\lua\\intf")
    } else {
        std::env::var_os("XDG_DATA_HOME")
            .map(PathBuf::from)
            .unwrap_or_else(|| home_dir().join(".local/share"))
            .join("vlc/lua/intf")
    }
}

/// Remove command files left behind by sessions that were killed (more than
/// a day old; running sessions keep theirs).
pub fn cleanup_stale_commands() {
    let Ok(rd) = fs::read_dir(cache_dir()) else { return };
    for e in rd.flatten() {
        let old = e
            .metadata()
            .and_then(|m| m.modified())
            .ok()
            .and_then(|t| t.elapsed().ok())
            .is_some_and(|age| age > Duration::from_secs(24 * 3600));
        if old && e.file_name().to_string_lossy().starts_with("cmd-") {
            let _ = fs::remove_file(e.path());
        }
    }
}

/// Install (or refresh) the Lua control interface. Returns an error string on failure.
pub fn install_lua() -> Result<(), String> {
    let dir = lua_intf_dir();
    let path = dir.join("video_killer.lua");
    if fs::read_to_string(&path).map(|s| s == LUA_SCRIPT).unwrap_or(false) {
        return Ok(());
    }
    fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    fs::write(&path, LUA_SCRIPT).map_err(|e| format!("{}: {e}", path.display()))
}

// ---------------------------------------------------------------------------
// file:// URIs
// ---------------------------------------------------------------------------

/// Local path -> file:// URI (percent-encoded, Windows drive paths supported).
pub fn path_to_uri(p: &Path) -> String {
    let abs = fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf());
    let mut s = abs.to_string_lossy().replace('\\', "/");
    if let Some(rest) = s.strip_prefix("//?/") {
        s = rest.to_string();
    }
    if !s.starts_with('/') {
        s.insert(0, '/');
    }
    let mut url = String::from("file://");
    for &b in s.as_bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'.' | b'_' | b'~' | b'/' | b':' => url.push(b as char),
            _ => url.push_str(&format!("%{b:02X}")),
        }
    }
    url
}

/// file:// URI (as VLC reports it) -> local path.
pub fn uri_to_path(uri: &str) -> PathBuf {
    let Some(rest) = uri.strip_prefix("file://") else { return PathBuf::from(uri) };
    let bytes = rest.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        let hex = |b: u8| (b as char).to_digit(16).map(|d| d as u8);
        if bytes[i] == b'%'
            && i + 2 < bytes.len()
            && let (Some(h), Some(l)) = (hex(bytes[i + 1]), hex(bytes[i + 2]))
        {
            out.push(h * 16 + l);
            i += 3;
            continue;
        }
        out.push(bytes[i]);
        i += 1;
    }
    let s = String::from_utf8_lossy(&out).into_owned();
    // file:///C:/x -> C:/x on Windows
    if cfg!(windows) && s.len() > 2 && s.as_bytes()[2] == b':' {
        return PathBuf::from(&s[1..]);
    }
    PathBuf::from(s)
}

// ---------------------------------------------------------------------------
// Messages for the UI from places that have no access to it
// ---------------------------------------------------------------------------

static NOTICES: Mutex<Vec<String>> = Mutex::new(Vec::new());

pub fn notice(s: String) {
    NOTICES.lock().unwrap().push(s);
}

pub fn take_notices() -> Vec<String> {
    std::mem::take(&mut *NOTICES.lock().unwrap())
}

// ---------------------------------------------------------------------------
// Starting VLC, with automatic recovery from "Permission denied"
// ---------------------------------------------------------------------------

/// Root of a bundled VLC (`<root>/bin/vlc` with `<root>/lib/libvlccore.so.9`).
fn bundle_root_of(vlc: &Path) -> Option<PathBuf> {
    let root = vlc.parent()?.parent()?;
    (vlc.file_name()? == "vlc" && root.join("lib/libvlccore.so.9").is_file()).then(|| root.to_path_buf())
}

/// Copy of the bundled VLC in the user's data folder, used when the bundle's
/// own folder does not allow running programs.
static RELOCATED: Mutex<Option<PathBuf>> = Mutex::new(None);

fn effective_vlc(vlc: &Path) -> PathBuf {
    match RELOCATED.lock().unwrap().clone() {
        Some(r) if is_bundled(vlc) => r,
        _ => vlc.to_path_buf(),
    }
}

/// Give the file its executable permission back if it was lost.
#[cfg(unix)]
fn make_executable(p: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt;
    let Ok(m) = fs::metadata(p) else { return false };
    let mode = m.permissions().mode();
    if mode & 0o111 == 0o111 {
        return false;
    }
    fs::set_permissions(p, fs::Permissions::from_mode(mode | 0o755)).is_ok()
}
#[cfg(not(unix))]
fn make_executable(_: &Path) -> bool {
    false
}

#[cfg(unix)]
fn copy_tree(from: &Path, to: &Path) -> std::io::Result<()> {
    fs::create_dir_all(to)?;
    for e in fs::read_dir(from)? {
        let e = e?;
        let (src, dst) = (e.path(), to.join(e.file_name()));
        let ft = e.file_type()?;
        if ft.is_symlink() {
            std::os::unix::fs::symlink(fs::read_link(&src)?, &dst)?;
        } else if ft.is_dir() {
            copy_tree(&src, &dst)?;
        } else {
            fs::copy(&src, &dst)?;
        }
    }
    Ok(())
}

/// Copy the bundled VLC into ~/.local/share/video_killer/runtime/ and return
/// the new executable. Done once; later runs reuse the copy.
#[cfg(unix)]
fn relocate(vlc: &Path) -> Result<PathBuf, String> {
    static LOCK: Mutex<()> = Mutex::new(());
    let _guard = LOCK.lock().unwrap();
    if let Some(r) = RELOCATED.lock().unwrap().clone() {
        return Ok(r);
    }
    let root = bundle_root_of(vlc).ok_or("not a bundled VLC")?;
    let core = fs::metadata(root.join("lib/libvlccore.so.9")).map_err(|e| e.to_string())?;
    let version = fs::read_to_string(root.join("VERSION")).unwrap_or_default();
    let id = format!(
        "{:x}",
        version.len() as u64 ^ core.len() ^ (fs::metadata(root.join("lib")).map(|m| m.len()).unwrap_or(0) << 20)
    );
    let base = private_data_home().parent().map(Path::to_path_buf).unwrap_or_else(private_data_home).join("runtime");
    let dest = base.join(format!("vlc-{id}"));
    let exe = dest.join("bin/vlc");
    if !exe.is_file() {
        let tmp = base.join(format!(".vlc-{id}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&tmp);
        copy_tree(&root, &tmp).map_err(|e| format!("copying VLC to {}: {e}", base.display()))?;
        let _ = fs::remove_dir_all(&dest);
        fs::rename(&tmp, &dest).map_err(|e| e.to_string())?;
    }
    make_executable(&exe);
    *RELOCATED.lock().unwrap() = Some(exe.clone());
    Ok(exe)
}
#[cfg(not(unix))]
fn relocate(_: &Path) -> Result<PathBuf, String> {
    Err("not supported on this platform".into())
}

fn explain(vlc: &Path, e: &std::io::Error) -> String {
    if e.kind() == std::io::ErrorKind::PermissionDenied {
        format!(
            "cannot start {}: {e}. The system does not allow running it — the file is not \
             executable or its drive is mounted without permission to run programs. Move the \
             video_killer folder into your home folder, or run: chmod +x \"{}\"",
            vlc.display(),
            vlc.display()
        )
    } else if e.kind() == std::io::ErrorKind::NotFound {
        format!("cannot start {}: file not found", vlc.display())
    } else {
        format!("cannot start {}: {e}", vlc.display())
    }
}

/// Start a VLC process. On "Permission denied" it repairs what it can:
/// restores a lost executable bit, retries without the offline sandbox if the
/// system refuses it, and copies a bundled VLC to a folder that allows
/// running programs. Each repair is reported through [`notice`].
pub fn spawn_vlc(vlc: &Path, player: bool, setup: impl Fn(&mut Command)) -> Result<Child, String> {
    let attempt = |vlc: &Path, sandbox: bool| {
        let mut c = command_with(vlc, player, sandbox);
        setup(&mut c);
        c.spawn()
    };
    let mut vlc = effective_vlc(vlc);
    let (mut chmod_tried, mut relocate_tried) = (false, false);
    loop {
        let sandbox = crate::offline::OFFLINE && crate::offline::sandbox().enforced();
        let err = match attempt(&vlc, sandbox) {
            Ok(c) => return Ok(c),
            Err(e) => e,
        };
        if err.kind() != std::io::ErrorKind::PermissionDenied {
            return Err(explain(&vlc, &err));
        }
        if !chmod_tried {
            chmod_tried = true;
            if make_executable(&vlc) {
                notice(format!("Restored the executable permission of {}", vlc.display()));
                continue;
            }
        }
        if sandbox && let Ok(c) = attempt(&vlc, false) {
            let why = "the system refused to start VLC inside the network sandbox".to_string();
            notice(format!("Offline sandbox switched off: {why}"));
            crate::offline::disable_sandbox(why);
            return Ok(c);
        }
        if !relocate_tried && bundle_root_of(&vlc).is_some() {
            relocate_tried = true;
            notice("This folder does not allow running programs; copying the bundled VLC to your home folder…".into());
            match relocate(&vlc) {
                Ok(p) => {
                    notice(format!(
                        "Using the bundled VLC from {}",
                        p.parent().and_then(Path::parent).unwrap_or(&p).display()
                    ));
                    vlc = p;
                    continue;
                }
                Err(e) => return Err(format!("{} (copy failed: {e})", explain(&vlc, &err))),
            }
        }
        return Err(explain(&vlc, &err));
    }
}

/// Arguments and environment for a VLC launch, re-applied on each retry.
#[derive(Default)]
struct Spec {
    args: Vec<std::ffi::OsString>,
    envs: Vec<(std::ffi::OsString, std::ffi::OsString)>,
}

impl Spec {
    fn arg(&mut self, a: impl AsRef<std::ffi::OsStr>) -> &mut Self {
        self.args.push(a.as_ref().to_owned());
        self
    }
    fn args<I, S>(&mut self, it: I) -> &mut Self
    where
        I: IntoIterator<Item = S>,
        S: AsRef<std::ffi::OsStr>,
    {
        for a in it {
            self.arg(a);
        }
        self
    }
    fn env(&mut self, k: impl AsRef<std::ffi::OsStr>, v: impl AsRef<std::ffi::OsStr>) -> &mut Self {
        self.envs.push((k.as_ref().to_owned(), v.as_ref().to_owned()));
        self
    }
    fn apply(&self, c: &mut Command) {
        c.args(&self.args);
        for (k, v) in &self.envs {
            c.env(k, v);
        }
    }
}

/// Build the command for any VLC process (player, audio analyser, thumbnails).
///
/// * Never reads or writes the user's own VLC settings (`--ignore-config`).
/// * On Linux the bundled VLC gets its library and data paths pointed at the
///   bundle, so it never mixes with a system-wide VLC install.
/// * `VIDEO_KILLER_VLC_ARGS` adds extra VLC options (for troubleshooting,
///   e.g. `--aout=alsa`).
fn command_with(vlc: &Path, player: bool, sandbox: bool) -> Command {
    let mut c = crate::offline::vlc_command(vlc, player, sandbox);
    c.arg("--ignore-config");
    if let Ok(extra) = std::env::var("VIDEO_KILLER_VLC_ARGS") {
        c.args(extra.split_whitespace());
    }
    c.env_remove("VLC_PLUGIN_PATH");
    if cfg!(all(unix, not(target_os = "macos"))) {
        let home = private_data_home();
        let _ = fs::create_dir_all(&home);
        c.env("XDG_DATA_HOME", home);
        if is_bundled(vlc) || bundle_root_of(vlc).is_some() {
            if let Some(b) = bundle_root_of(vlc).or_else(bundle_dir) {
                let mut libs = vec![b.join("lib"), b.join("lib/vlc")];
                if let Some(old) = std::env::var_os("LD_LIBRARY_PATH") {
                    libs.extend(std::env::split_paths(&old));
                }
                if let Ok(joined) = std::env::join_paths(libs) {
                    c.env("LD_LIBRARY_PATH", joined);
                }
                c.env("VLC_DATA_PATH", b.join("share/vlc"));
            }
        } else {
            c.env_remove("VLC_DATA_PATH");
        }
    }
    c
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum PlayState {
    Opening,
    Playing,
    Paused,
    Stopped,
}

#[derive(Clone, Debug)]
pub struct Status {
    pub state: PlayState,
    /// Last time value reported by VLC (microseconds).
    pub time_us: i64,
    pub length_us: i64,
    pub volume: i32,
    pub fullscreen: bool,
    /// When `time_us` last changed; used to interpolate between reports.
    anchor: Instant,
    pub alive: bool,
    pub got_status: bool,
    /// The file VLC is currently playing (playlists).
    pub item: Option<PathBuf>,
}

impl Status {
    /// Smoothly interpolated playback position in seconds.
    pub fn position(&self) -> f64 {
        let base = self.time_us as f64 / 1e6;
        if self.state == PlayState::Playing {
            let dt = self.anchor.elapsed().as_secs_f64().min(0.5);
            let p = base + dt;
            if self.length_us > 0 { p.min(self.length_us as f64 / 1e6) } else { p }
        } else {
            base
        }
    }
    pub fn length(&self) -> f64 {
        self.length_us as f64 / 1e6
    }
}

pub struct PlayerOpts {
    pub video: bool,
    pub fullscreen: bool,
    pub osd_timeout: u32,
    pub seek_step: u32,
    /// Volume in percent (100 = normal).
    pub volume: u32,
    /// (preamp dB, bands dB) — applied through VLC's equalizer filter.
    pub eq: (f32, [f32; 10]),
    pub start: f64,
    /// Black strip (pixels) added under the picture for the progress bar.
    pub pad_bottom: u32,
    /// Length of the on-video progress bar in characters.
    pub bar_cells: u32,
    /// Draw the video inside this X11 window (the terminal) at this zoom,
    /// aligned to the top. No VLC overlay or hotkeys: the TUI has the controls.
    pub embed: Option<(u64, f64)>,
    /// Use VLC's plain X11 video output instead of OpenGL.
    pub x11_output: bool,
    /// Write decoded frames into this pipe (YUV4MPEG2) instead of opening a
    /// window: video inside a kitty-graphics terminal. The TUI has the controls.
    pub frames: Option<PathBuf>,
    pub start_paused: bool,
    /// Playlist modes for a list of videos handed to one VLC.
    pub shuffle: bool,
    pub loop_mode: LoopMode,
}

pub struct Player {
    child: Child,
    cmd_path: PathBuf,
    cmd: Mutex<File>,
    status: Arc<Mutex<Status>>,
    stderr: Arc<Mutex<VecDeque<String>>>,
}

pub fn eq_bands_arg(bands: &[f32; 10]) -> String {
    bands.iter().map(|b| format!("{b:.1}")).collect::<Vec<_>>().join(" ")
}

impl Player {
    /// Start VLC on one file, or (video playlists) several files played in order.
    pub fn spawn(vlc: &Path, files: &[PathBuf], o: &PlayerOpts) -> Result<Player, String> {
        install_lua()?;
        let dir = cache_dir();
        fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
        let cmd_path = dir.join(format!("cmd-{:x}", unique_id()));
        let mut cmd_file =
            OpenOptions::new().create(true).truncate(true).write(true).open(&cmd_path).map_err(|e| e.to_string())?;
        // Initial volume (VLC scale: 256 == 100%) is the first command read.
        let _ = writeln!(cmd_file, "vol {}", o.volume * 256 / 100);
        let _ = cmd_file.flush();

        let mut c = Spec::default();
        if o.video && cfg!(target_os = "macos") {
            // macOS needs the Cocoa interface to open a video window.
            c.args(["--intf=macosx", "--extraintf=luaintf"]);
        } else {
            c.arg("--intf=luaintf");
        }
        c.args([
            "--lua-intf=video_killer",
            "--play-and-exit",
            "--quiet",
            "--no-metadata-network-access",
            "--audio-filter=equalizer",
        ]);
        c.arg(if o.shuffle { "--random" } else { "--no-random" });
        c.arg(if o.loop_mode == LoopMode::All { "--loop" } else { "--no-loop" });
        c.arg(if o.loop_mode == LoopMode::One { "--repeat" } else { "--no-repeat" });
        c.arg(format!("--equalizer-bands={}", eq_bands_arg(&o.eq.1)));
        c.arg(format!("--equalizer-preamp={:.1}", o.eq.0 + VLC_PREAMP_OFFSET));
        if o.start > 0.5 {
            c.arg(format!("--start-time={:.2}", o.start));
        }
        if o.start_paused {
            c.arg("--start-paused");
        }
        if o.video && o.x11_output && o.frames.is_none() && cfg!(all(unix, not(target_os = "macos"))) {
            c.arg("--vout=xcb_x11");
        }
        if let (true, Some(fifo)) = (o.video, &o.frames) {
            c.args([
                "--vout=yuv",
                "--yuv-yuv4mpeg2",
                "--yuv-chroma=I420",
                "--no-video-title-show",
                "--no-osd",
                "--no-fullscreen",
                "--image-duration=-1",
            ]);
            c.arg(format!("--yuv-file={}", fifo.display()));
        } else if let (true, Some((xid, zoom))) = (o.video, o.embed) {
            c.args([
                "--no-video-title-show",
                "--no-keyboard-events",
                "--no-mouse-events",
                "--no-autoscale",
                "--align=4",
                "--no-fullscreen",
                "--no-osd",
                "--image-duration=-1",
            ]);
            c.arg(format!("--drawable-xid={xid}"));
            c.arg(format!("--zoom={zoom:.4}"));
        } else if o.video {
            c.args([
                "--no-video-title-show",
                "--video-title=video_killer",
                "--key-quit=q",
                "--key-toggle-fullscreen=f",
                "--key-leave-fullscreen=Esc",
                "--key-play-pause=Space",
                "--key-jump+short=Right",
                "--key-jump-short=Left",
                "--key-jump+medium=Page Up",
                "--key-jump-medium=Page Down",
                "--key-vol-up=Up",
                "--key-vol-down=Down",
                "--key-vol-mute=m",
                "--image-duration=-1",
            ]);
            if o.pad_bottom > 0 {
                c.arg("--video-filter=croppadd");
                c.arg(format!("--croppadd-paddbottom={}", o.pad_bottom));
            }
            c.arg(format!("--short-jump-size={}", o.seek_step.max(1)));
            c.arg(format!("--medium-jump-size={}", (o.seek_step * 6).max(1)));
            if o.fullscreen {
                c.arg("--fullscreen");
            } else {
                c.arg("--no-fullscreen");
            }
        } else {
            c.args(["--no-video", "--no-osd"]);
        }
        c.arg("--");
        for f in files {
            c.arg(crate::offline::media_arg(f));
        }
        c.env("VK_CMD", &cmd_path)
            .env("VK_OSD", if o.video && o.embed.is_none() && o.frames.is_none() { "1" } else { "0" })
            .env("VK_OSD_TIMEOUT", if o.osd_timeout == 0 { "86400".to_string() } else { o.osd_timeout.to_string() })
            .env("VK_BAR_CELLS", o.bar_cells.to_string());

        let mut child = spawn_vlc(vlc, true, |cmd| {
            c.apply(cmd);
            cmd.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
        })?;
        let status = Arc::new(Mutex::new(Status {
            state: PlayState::Opening,
            time_us: (o.start * 1e6) as i64,
            length_us: 0,
            volume: (o.volume * 256 / 100) as i32,
            fullscreen: o.fullscreen,
            anchor: Instant::now(),
            alive: true,
            got_status: false,
            item: files.first().cloned(),
        }));
        let stderr = Arc::new(Mutex::new(VecDeque::new()));

        let out = child.stdout.take().unwrap();
        let st = status.clone();
        thread::spawn(move || {
            for line in BufReader::new(out).lines() {
                let Ok(line) = line else { break };
                if let Some(uri) = line.strip_prefix("VKITEM ") {
                    st.lock().unwrap().item = Some(uri_to_path(uri.trim_end()));
                    continue;
                }
                let mut it = line.split_whitespace();
                if it.next() != Some("VKSTAT") {
                    continue;
                }
                let f: Vec<&str> = it.collect();
                if f.len() < 5 {
                    continue;
                }
                let mut s = st.lock().unwrap();
                let t = f[0].parse().unwrap_or(0);
                if t != s.time_us {
                    s.time_us = t;
                    s.anchor = Instant::now();
                }
                s.length_us = f[1].parse().unwrap_or(0);
                let new_state = match f[2] {
                    "playing" => PlayState::Playing,
                    "paused" => PlayState::Paused,
                    _ if !s.got_status || s.state == PlayState::Opening => PlayState::Opening,
                    _ => PlayState::Stopped,
                };
                if new_state != s.state {
                    s.anchor = Instant::now();
                }
                s.state = new_state;
                s.volume = f[3].parse().unwrap_or(s.volume);
                s.fullscreen = f[4] == "1";
                s.got_status = true;
            }
            let mut s = st.lock().unwrap();
            s.alive = false;
            s.state = PlayState::Stopped;
        });
        let err = child.stderr.take().unwrap();
        let se = stderr.clone();
        thread::spawn(move || {
            for line in BufReader::new(err).lines().map_while(Result::ok) {
                let mut q = se.lock().unwrap();
                q.push_back(line);
                if q.len() > 20 {
                    q.pop_front();
                }
            }
        });

        Ok(Player { child, cmd_path, cmd: Mutex::new(cmd_file), status, stderr })
    }

    pub fn status(&self) -> Status {
        self.status.lock().unwrap().clone()
    }

    pub fn alive(&self) -> bool {
        self.status.lock().unwrap().alive
    }

    /// Last meaningful error line VLC printed (used when it fails to start).
    pub fn last_error(&self) -> Option<String> {
        let q = self.stderr.lock().unwrap();
        q.iter()
            .rev()
            .find(|l| {
                let l = l.to_lowercase();
                (l.contains("error") || l.contains("root") || l.contains("cannot"))
                    && !l.contains("dbus")
                    && !l.contains("globalhotkeys")
            })
            .or(q.back())
            .cloned()
    }

    fn send(&self, line: &str) {
        let mut f = self.cmd.lock().unwrap();
        let _ = writeln!(f, "{line}");
        let _ = f.flush();
    }

    pub fn toggle_pause(&self) {
        self.send("pause");
        // Reflect the change immediately; VLC confirms within ~40ms.
        let mut s = self.status.lock().unwrap();
        s.time_us = (s.position() * 1e6) as i64;
        s.anchor = Instant::now();
        s.state = match s.state {
            PlayState::Playing => PlayState::Paused,
            PlayState::Paused => PlayState::Playing,
            x => x,
        };
    }

    pub fn seek(&self, secs: f64) {
        let mut s = self.status.lock().unwrap();
        let len = s.length();
        let secs = if len > 0.0 { secs.clamp(0.0, (len - 0.25).max(0.0)) } else { secs.max(0.0) };
        self.send(&format!("seek {secs:.3}"));
        s.time_us = (secs * 1e6) as i64;
        s.anchor = Instant::now();
    }

    pub fn seek_rel(&self, delta: f64) {
        let p = self.status().position();
        self.seek(p + delta);
    }

    /// Volume in percent, 0..=200.
    pub fn set_volume(&self, pct: u32) {
        self.send(&format!("vol {}", pct.min(200) * 256 / 100));
    }

    pub fn set_eq(&self, preamp: f32, bands: &[f32; 10]) {
        self.send(&format!("preamp {:.1}", preamp + VLC_PREAMP_OFFSET));
        for (i, b) in bands.iter().enumerate() {
            self.send(&format!("eq {i} {b:.1}"));
        }
    }

    /// Change the zoom of an embedded video (terminal resized).
    pub fn set_zoom(&self, zoom: f64) {
        self.send(&format!("zoom {zoom:.4}"));
    }

    pub fn toggle_fullscreen(&self) {
        self.send("fullscreen");
    }

    /// Queue `next` to play right after the current item (None: nothing),
    /// replacing anything queued before. Gives continuous audio playback.
    pub fn set_next(&self, next: Option<&Path>) {
        match next {
            Some(p) => self.send(&format!("setnext {}", path_to_uri(p))),
            None => self.send("setnext"),
        }
    }

    pub fn next(&self) {
        self.send("next");
    }

    pub fn prev(&self) {
        self.send("prev");
    }

    pub fn set_shuffle(&self, on: bool) {
        self.send(if on { "random on" } else { "random off" });
    }

    pub fn set_loop(&self, mode: LoopMode) {
        self.send(&format!("loop {}", mode.key()));
    }

    pub fn show_osd(&self) {
        self.send("osd");
    }

    pub fn quit(&mut self) {
        self.send("quit");
        let deadline = Instant::now() + Duration::from_millis(400);
        while Instant::now() < deadline {
            if let Ok(Some(_)) = self.child.try_wait() {
                return;
            }
            thread::sleep(Duration::from_millis(20));
        }
        let _ = self.child.kill();
        let _ = self.child.wait();
    }

    /// Reap the process if it exited.
    pub fn poll_exit(&mut self) -> bool {
        matches!(self.child.try_wait(), Ok(Some(_)))
    }
}

impl Drop for Player {
    fn drop(&mut self) {
        if !self.poll_exit() {
            self.quit();
        }
        let _ = fs::remove_file(&self.cmd_path);
    }
}

// ---------------------------------------------------------------------------
// Decoded PCM for the visualizers
// ---------------------------------------------------------------------------

#[derive(Default)]
pub struct Pcm {
    /// Stereo samples at PCM_RATE (mono files are duplicated by VLC).
    pub left: Vec<i16>,
    pub right: Vec<i16>,
    /// (min, max) of each PEAK_BLOCK samples of the mono mix, for the
    /// whole-track waveform.
    pub peaks: Vec<(i16, i16)>,
    pub done: bool,
}

impl Pcm {
    /// Number of decoded sample frames.
    pub fn len(&self) -> usize {
        self.left.len()
    }
}

pub struct PcmStream {
    pub data: Arc<Mutex<Pcm>>,
    child: Arc<Mutex<Option<Child>>>,
}

impl PcmStream {
    /// No data (used before the first track starts).
    pub fn empty() -> PcmStream {
        let pcm = Pcm { done: true, ..Default::default() };
        PcmStream { data: Arc::new(Mutex::new(pcm)), child: Arc::new(Mutex::new(None)) }
    }

    pub fn start(vlc: &Path, file: &Path) -> PcmStream {
        let data = Arc::new(Mutex::new(Pcm::default()));
        let child_slot = Arc::new(Mutex::new(None));
        let spawned = spawn_vlc(vlc, false, |c| {
            c.args(["--intf=dummy", "--quiet", "--no-video", "--no-sout-video", "--no-sub-autodetect-file"])
                .arg(format!(
                    "--sout=#transcode{{acodec=s16l,channels=2,samplerate={PCM_RATE}}}:std{{access=file,mux=raw,dst=-}}"
                ))
                .arg("--play-and-exit")
                .arg("--")
                .arg(crate::offline::media_arg(file))
                .arg("vlc://quit")
                .stdin(Stdio::null())
                .stdout(Stdio::piped())
                .stderr(Stdio::null());
        });
        match spawned {
            Ok(mut child) => {
                let mut out = child.stdout.take().unwrap();
                *child_slot.lock().unwrap() = Some(child);
                let d = data.clone();
                let slot = child_slot.clone();
                thread::spawn(move || {
                    let mut buf = vec![0u8; 1 << 16];
                    // Bytes of an incomplete 4-byte frame (L lo, L hi, R lo, R hi).
                    let mut pending: Vec<u8> = Vec::with_capacity(4);
                    loop {
                        let n = match out.read(&mut buf) {
                            Ok(0) | Err(_) => break,
                            Ok(n) => n,
                        };
                        pending.extend_from_slice(&buf[..n]);
                        let whole = pending.len() / 4 * 4;
                        let mut l = Vec::with_capacity(whole / 4);
                        let mut r = Vec::with_capacity(whole / 4);
                        for f in pending[..whole].as_chunks::<4>().0 {
                            l.push(i16::from_le_bytes([f[0], f[1]]));
                            r.push(i16::from_le_bytes([f[2], f[3]]));
                        }
                        pending.drain(..whole);
                        let mut p = d.lock().unwrap();
                        p.left.extend_from_slice(&l);
                        p.right.extend_from_slice(&r);
                        let full = p.left.len() / PEAK_BLOCK;
                        while p.peaks.len() < full {
                            let i = p.peaks.len() * PEAK_BLOCK;
                            let (mut mn, mut mx) = (i16::MAX, i16::MIN);
                            for k in i..i + PEAK_BLOCK {
                                let m = ((p.left[k] as i32 + p.right[k] as i32) / 2) as i16;
                                mn = mn.min(m);
                                mx = mx.max(m);
                            }
                            p.peaks.push((mn, mx));
                        }
                    }
                    d.lock().unwrap().done = true;
                    if let Some(mut c) = slot.lock().unwrap().take() {
                        let _ = c.wait();
                    }
                });
            }
            Err(_) => data.lock().unwrap().done = true,
        }
        PcmStream { data, child: child_slot }
    }

    /// Copy `n` mono (L+R)/2 samples centred on `t` seconds (zero padded).
    /// Returns false when that part of the track is not decoded yet.
    pub fn window(&self, t: f64, n: usize, out: &mut Vec<f32>) -> bool {
        out.clear();
        let p = self.data.lock().unwrap();
        let start = (t * PCM_RATE as f64) as i64 - n as i64 / 2;
        if (start + n as i64) as usize > p.len() && !p.done {
            out.resize(n, 0.0);
            return false;
        }
        for i in 0..n as i64 {
            let idx = start + i;
            let v = if idx >= 0 && (idx as usize) < p.len() {
                (p.left[idx as usize] as f32 + p.right[idx as usize] as f32) / 65536.0
            } else {
                0.0
            };
            out.push(v);
        }
        true
    }

    /// Like `window`, but left and right channels separately.
    pub fn window_lr(&self, t: f64, n: usize, l: &mut Vec<f32>, r: &mut Vec<f32>) -> bool {
        l.clear();
        r.clear();
        let p = self.data.lock().unwrap();
        let start = (t * PCM_RATE as f64) as i64 - n as i64 / 2;
        if (start + n as i64) as usize > p.len() && !p.done {
            l.resize(n, 0.0);
            r.resize(n, 0.0);
            return false;
        }
        for i in 0..n as i64 {
            let idx = start + i;
            let ok = idx >= 0 && (idx as usize) < p.len();
            l.push(if ok { p.left[idx as usize] as f32 / 32768.0 } else { 0.0 });
            r.push(if ok { p.right[idx as usize] as f32 / 32768.0 } else { 0.0 });
        }
        true
    }
}

impl Drop for PcmStream {
    fn drop(&mut self) {
        if let Some(mut c) = self.child.lock().unwrap().take() {
            let _ = c.kill();
            let _ = c.wait();
        }
    }
}

/// Grab one video frame as a YUV4MPEG2 file using VLC's `yuv` video output.
/// Works for videos and for still images.
pub fn grab_frame(vlc: &Path, file: &Path, start: f64, out: &Path) -> bool {
    let _ = fs::remove_file(out);
    let mut c = Spec::default();
    c.args(["--intf=dummy", "--quiet", "--no-audio", "--vout=yuv", "--yuv-chroma=I420"])
        .arg("--yuv-yuv4mpeg2")
        .arg(format!("--yuv-file={}", out.display()))
        .args(["--no-sub-autodetect-file", "--no-osd", "--play-and-exit", "--image-duration=0.3"]);
    if start > 0.0 {
        c.arg(format!("--start-time={start:.1}")).arg(format!("--stop-time={:.1}", start + 0.4));
    } else {
        c.arg("--stop-time=0.4");
    }
    c.arg("--").arg(crate::offline::media_arg(file)).arg("vlc://quit");
    let spawned = spawn_vlc(vlc, false, |cmd| {
        c.apply(cmd);
        cmd.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
    });
    let Ok(mut child) = spawned else { return false };
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        match child.try_wait() {
            Ok(Some(_)) => break,
            Ok(None) if Instant::now() < deadline => thread::sleep(Duration::from_millis(30)),
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                break;
            }
        }
    }
    fs::metadata(out).map(|m| m.len() > 64).unwrap_or(false)
}

// ---------------------------------------------------------------------------
// Stand-ins for screenshots and tests (no VLC needed)

#[cfg(test)]
impl Player {
    /// A player with no VLC behind it, playing `item` at `pos` of `len` seconds.
    pub fn fake(item: &Path, pos: f64, len: f64) -> Player {
        let status = Status {
            state: PlayState::Playing,
            time_us: (pos * 1e6) as i64,
            length_us: (len * 1e6) as i64,
            volume: 256,
            fullscreen: false,
            anchor: Instant::now(),
            alive: true,
            got_status: true,
            item: Some(item.to_path_buf()),
        };
        Player {
            child: Command::new("sleep").arg("30").spawn().expect("sleep"),
            cmd_path: PathBuf::from("/nonexistent/video_killer-fake-cmd"),
            cmd: Mutex::new(File::create("/dev/null").expect("/dev/null")),
            status: Arc::new(Mutex::new(status)),
            stderr: Arc::default(),
        }
    }
}

#[cfg(test)]
impl PcmStream {
    /// Fully decoded stereo samples at PCM_RATE.
    pub fn from_samples(left: Vec<i16>, right: Vec<i16>) -> PcmStream {
        let peaks = left
            .chunks(PEAK_BLOCK)
            .zip(right.chunks(PEAK_BLOCK))
            .filter(|(l, _)| l.len() == PEAK_BLOCK)
            .map(|(l, r)| {
                let m = l.iter().zip(r).map(|(a, b)| ((*a as i32 + *b as i32) / 2) as i16);
                m.fold((i16::MAX, i16::MIN), |(lo, hi), v| (lo.min(v), hi.max(v)))
            })
            .collect();
        let pcm = Pcm { left, right, peaks, done: true };
        PcmStream { data: Arc::new(Mutex::new(pcm)), child: Arc::new(Mutex::new(None)) }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn uri_roundtrip() {
        let dir = std::env::temp_dir().join(format!("vk uri ü #{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let f = dir.join("a b%c.mp3");
        fs::write(&f, b"x").unwrap();
        let uri = path_to_uri(&f);
        assert!(uri.starts_with("file:///") && !uri.contains(' '), "{uri}");
        assert_eq!(uri_to_path(&uri), fs::canonicalize(&f).unwrap());
        assert_eq!(uri_to_path("file:///x/%E2%96%B6%zz"), PathBuf::from("/x/▶%zz"));
        fs::remove_dir_all(&dir).unwrap();
    }
}
