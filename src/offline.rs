//! The "offline" build variant (`cargo build --features offline`).
//!
//! VLC's command line options cannot remove its network code (`--access`
//! does not stop `http://`), so the offline variant blocks networking for
//! every VLC process it starts, at two levels:
//!
//! 1. **Sandbox (enforced by the OS)**
//!    * Linux: each VLC process is started in its own unprivileged user +
//!      network namespace. It has no network interfaces at all (not even an
//!      active loopback), so nothing in VLC can reach the network. Local
//!      files, the audio server (PulseAudio / PipeWire), X11 and Wayland
//!      all use socket *files*, which keep working.
//!    * macOS: VLC runs under `sandbox-exec` with a profile that denies all
//!      IP traffic.
//! 2. **VLC options** that switch off features which reach out to the network
//!    (metadata/art lookups, extra interfaces and service discovery from the
//!    user's vlcrc, stream output), and media is passed as `file://` URLs so
//!    VLC only ever uses its local file access.
//!
//! If the sandbox is unavailable (for example user namespaces are disabled by
//! the distribution), playback still works with level 2 only and the UI says so.

use std::path::Path;
use std::process::Command;
#[cfg(any(target_os = "linux", target_os = "macos"))]
use std::process::Stdio;
use std::sync::{Mutex, OnceLock};

pub const OFFLINE: bool = cfg!(feature = "offline");

#[derive(Clone, Debug)]
pub enum Sandbox {
    /// Linux user + network namespace.
    #[cfg_attr(not(target_os = "linux"), allow(dead_code))]
    NetNamespace,
    /// macOS sandbox-exec profile.
    #[cfg_attr(not(target_os = "macos"), allow(dead_code))]
    MacProfile,
    /// No OS sandbox; only VLC options. Contains the reason.
    OptionsOnly(String),
}

impl Sandbox {
    pub fn describe(&self) -> String {
        match self {
            Sandbox::NetNamespace => "sandboxed: VLC has no network interfaces".into(),
            Sandbox::MacProfile => "sandboxed: sandbox-exec denies all IP traffic".into(),
            Sandbox::OptionsOnly(why) => format!("VLC options only ({why})"),
        }
    }
    pub fn enforced(&self) -> bool {
        !matches!(self, Sandbox::OptionsOnly(_))
    }
}

static SANDBOX: OnceLock<Sandbox> = OnceLock::new();
static DISABLED: Mutex<Option<String>> = Mutex::new(None);

/// Detected once at startup by actually starting a sandboxed test process;
/// switched off for the session if the system later refuses to start VLC in it.
pub fn sandbox() -> Sandbox {
    if let Some(why) = DISABLED.lock().unwrap().clone() {
        return Sandbox::OptionsOnly(why);
    }
    SANDBOX.get_or_init(detect).clone()
}

/// Stop using the OS sandbox for the rest of the session.
pub fn disable_sandbox(why: String) {
    *DISABLED.lock().unwrap() = Some(why);
}

#[cfg(target_os = "linux")]
mod linux {
    use std::os::raw::c_int;
    use std::os::unix::process::CommandExt;
    use std::process::Command;

    unsafe extern "C" {
        fn unshare(flags: c_int) -> c_int;
    }
    const CLONE_NEWUSER: c_int = 0x1000_0000;
    const CLONE_NEWNET: c_int = 0x4000_0000;

    /// Start the child in fresh user + network namespaces (no root needed).
    pub fn isolate(cmd: &mut Command) {
        // SAFETY: unshare(2) is async-signal-safe and only affects the
        // freshly forked, single-threaded child.
        unsafe {
            cmd.pre_exec(|| {
                if unshare(CLONE_NEWUSER | CLONE_NEWNET) == 0 { Ok(()) } else { Err(std::io::Error::last_os_error()) }
            });
        }
    }
}

const MAC_PROFILE: &str = "(version 1)(allow default)\
(deny network-outbound (remote ip))\
(deny network-inbound (local ip))\
(deny network-bind (local ip))";

#[cfg(target_os = "linux")]
fn detect() -> Sandbox {
    // Prove isolation: inside the namespace only the (down) loopback exists.
    let mut c = Command::new("/bin/sh");
    c.args(["-c", "tail -n +3 /proc/net/dev"]);
    linux::isolate(&mut c);
    match c.stderr(Stdio::null()).stdin(Stdio::null()).output() {
        Ok(o) if o.status.success() => {
            let text = String::from_utf8_lossy(&o.stdout);
            let ifaces: Vec<&str> = text.lines().filter_map(|l| l.split(':').next()).map(str::trim).collect();
            if ifaces.iter().all(|i| *i == "lo") {
                Sandbox::NetNamespace
            } else {
                Sandbox::OptionsOnly("network namespace still had interfaces".into())
            }
        }
        Ok(_) => Sandbox::OptionsOnly("could not inspect sandbox".into()),
        Err(e) => Sandbox::OptionsOnly(format!("user namespaces unavailable: {e}")),
    }
}

#[cfg(target_os = "macos")]
fn detect() -> Sandbox {
    let ok = Command::new("/usr/bin/sandbox-exec")
        .args(["-p", MAC_PROFILE, "/usr/bin/true"])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .map(|s| s.success())
        .unwrap_or(false);
    if ok { Sandbox::MacProfile } else { Sandbox::OptionsOnly("sandbox-exec unavailable".into()) }
}

#[cfg(not(any(target_os = "linux", target_os = "macos")))]
fn detect() -> Sandbox {
    Sandbox::OptionsOnly("no OS sandbox on this platform".into())
}

/// Options that switch off VLC features which contact the network.
/// `player` adds the ones that would clash with the PCM decoder's own `--sout`.
fn offline_args(c: &mut Command, player: bool) {
    c.args([
        "--no-metadata-network-access",
        // The user's vlcrc could enable e.g. the http/telnet interfaces,
        // UPnP/SAP discovery or streaming; force them off.
        "--extraintf=",
        "--control=",
        "--services-discovery=",
    ]);
    if player {
        c.arg("--sout=");
    }
}

/// Build the command used for every VLC process. `use_sandbox` = false
/// starts VLC without the OS sandbox (VLC options still apply).
pub fn vlc_command(vlc: &Path, player: bool, use_sandbox: bool) -> Command {
    if !OFFLINE {
        return Command::new(vlc);
    }
    let sb = if use_sandbox { sandbox() } else { Sandbox::OptionsOnly(String::new()) };
    let mut c = match sb {
        Sandbox::MacProfile => {
            let mut c = Command::new("/usr/bin/sandbox-exec");
            c.args(["-p", MAC_PROFILE]).arg(vlc);
            c
        }
        _ => Command::new(vlc),
    };
    #[cfg(target_os = "linux")]
    if matches!(sb, Sandbox::NetNamespace) {
        linux::isolate(&mut c);
    }
    offline_args(&mut c, player);
    c
}

/// How a local file is handed to VLC. Offline builds use an explicit
/// `file://` URL so VLC can only treat it as a local file.
pub fn media_arg(path: &Path) -> std::ffi::OsString {
    if !OFFLINE || !cfg!(unix) {
        return path.as_os_str().to_owned();
    }
    let abs = std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    let mut url = String::from("file://");
    for &b in abs.as_os_str().as_encoded_bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'.' | b'_' | b'~' | b'/' => url.push(b as char),
            _ => url.push_str(&format!("%{b:02X}")),
        }
    }
    url.into()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    #[cfg(unix)]
    fn file_url_encoding() {
        if OFFLINE {
            let u = media_arg(Path::new("/tmp/a b#c.mp3"));
            assert_eq!(u.to_string_lossy(), "file:///tmp/a%20b%23c.mp3");
        }
    }
}
