#![cfg_attr(not(unix), allow(dead_code))]

use std::path::{Path, PathBuf};
use std::sync::mpsc::Sender;
use std::sync::OnceLock;
use std::time::Duration;

use serde::{Deserialize, Serialize};

pub const SOCKET_ENV: &str = "GWAE_SOCKET";
pub const CLIENT_SOCKET_ENV: &str = "JCODE_CLIENT_GWAE_SOCKET";
const DROPPED_ENV: &[&str] = &[
    "TERM",
    "GWAE_PANE",
    "GWAE_SOCKET",
    "GWAE_HOST_COLS",
    "GWAE_BIN",
    "TMUX",
    "TMUX_PANE",
    "TERM_SESSION_ID",
    "ITERM_SESSION_ID",
    "KITTY_WINDOW_ID",
    "KITTY_PID",
    "WEZTERM_PANE",
    "WINDOWID",
    "ALACRITTY_WINDOW_ID",
    "COLUMNS",
    "LINES",
];
const MAX_REQUEST: u64 = 1024 * 1024;
const MAX_ARGS: usize = 512;
const REPLY_TIMEOUT: Duration = Duration::from_millis(1500);
const CLIENT_TIMEOUT: Duration = Duration::from_millis(1800);

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SpawnRequest {
    pub argv: Vec<String>,
    #[serde(default)]
    pub cwd: Option<PathBuf>,
    #[serde(default)]
    pub env: Vec<(String, String)>,
    #[serde(default)]
    pub focus: bool,
    #[serde(default)]
    pub width: Option<gwae_layout::Width>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SpawnReply {
    pub ok: bool,
    #[serde(default)]
    pub pane: Option<u64>,
    #[serde(default)]
    pub error: Option<String>,
}

#[derive(Debug, Clone, Default)]
pub struct SpawnSpec {
    pub input: String,
    pub cwd: Option<PathBuf>,
    pub env: Vec<(String, String)>,
    pub argv: Option<Vec<String>>,
}

#[derive(Debug)]
pub struct ControlRequest {
    pub spawn: SpawnRequest,
    reply: Sender<Result<u64, String>>,
}

impl ControlRequest {
    pub fn respond(self, result: Result<u64, String>) {
        let _ = self.reply.send(result);
    }

    pub fn spec(&self) -> SpawnSpec {
        let path = self
            .spawn
            .env
            .iter()
            .rev()
            .find(|(k, _)| k == "PATH")
            .map(|(_, v)| v.clone())
            .or_else(|| std::env::var("PATH").ok())
            .unwrap_or_default();
        let program = self
            .spawn
            .argv
            .first()
            .and_then(|a| resolve_program(a, self.spawn.cwd.as_deref(), &path));
        SpawnSpec {
            input: shell_line(&self.spawn.argv),
            cwd: self.spawn.cwd.clone(),
            env: self.spawn.env.clone(),
            argv: program.map(|p| {
                std::iter::once(p.to_string_lossy().into_owned())
                    .chain(self.spawn.argv[1..].iter().cloned())
                    .collect()
            }),
        }
    }
}

#[cfg(unix)]
fn is_executable(p: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt;
    std::fs::metadata(p).is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
}

#[cfg(not(unix))]
fn is_executable(p: &Path) -> bool {
    p.is_file()
}

pub(crate) fn resolve_program(name: &str, cwd: Option<&Path>, path: &str) -> Option<PathBuf> {
    if name.is_empty() {
        return None;
    }
    if name.contains('/') {
        let p = Path::new(name);
        let full = match cwd {
            Some(dir) if p.is_relative() => dir.join(p),
            _ => p.to_path_buf(),
        };
        return is_executable(&full).then_some(full);
    }
    std::env::split_paths(path)
        .filter(|d| d.is_absolute())
        .map(|d| d.join(name))
        .find(|c| is_executable(c))
}

static OWN_SOCKET: OnceLock<PathBuf> = OnceLock::new();

pub fn own_socket() -> Option<&'static Path> {
    OWN_SOCKET.get().map(PathBuf::as_path)
}

pub fn socket_dir() -> PathBuf {
    socket_dir_from(&|k| std::env::var_os(k))
}

fn socket_dir_from(env: &dyn Fn(&str) -> Option<std::ffi::OsString>) -> PathBuf {
    #[cfg(unix)]
    let uid = unsafe { libc::getuid() };
    #[cfg(not(unix))]
    let uid = 0;
    let base = env("GWAE_TMPDIR")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("/tmp"));
    base.join(format!("gwae-{uid}"))
}

#[cfg(unix)]
fn dir_is_private(dir: &Path) -> Result<(), String> {
    use std::os::unix::fs::MetadataExt;
    let meta = std::fs::symlink_metadata(dir).map_err(|e| e.to_string())?;
    if !meta.file_type().is_dir() {
        return Err("not a directory".into());
    }
    if meta.uid() != unsafe { libc::getuid() } {
        return Err("owned by another user".into());
    }
    if meta.mode() & 0o077 != 0 {
        return Err(format!(
            "mode {:o} is group or world accessible",
            meta.mode() & 0o777
        ));
    }
    Ok(())
}

pub struct Listener {
    path: PathBuf,
}

impl Drop for Listener {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.path);
    }
}

fn forwardable(k: &str, v: &str) -> bool {
    !k.is_empty()
        && !k.contains('=')
        && !k.contains('\0')
        && !v.contains('\0')
        && !DROPPED_ENV.contains(&k)
}

pub(crate) fn shell_quote(arg: &str) -> String {
    format!("'{}'", arg.replace('\'', "'\\''"))
}

pub(crate) fn shell_line(argv: &[String]) -> String {
    argv.iter()
        .map(|a| shell_quote(a))
        .collect::<Vec<_>>()
        .join(" ")
}

pub(crate) fn sanitize(mut req: SpawnRequest) -> Result<SpawnRequest, String> {
    if req.argv.first().is_some_and(|a| a.trim().is_empty()) {
        return Err("empty command".into());
    }
    if req.argv.len() > MAX_ARGS {
        return Err(format!("too many arguments ({})", req.argv.len()));
    }
    if req.argv.iter().any(|a| a.contains('\0')) {
        return Err("argv contains NUL".into());
    }
    req.cwd = req.cwd.filter(|d| d.is_absolute() && d.is_dir());
    req.env.retain(|(k, v)| forwardable(k, v));
    Ok(req)
}

#[cfg(unix)]
pub fn listen<F>(deliver: F) -> Option<Listener>
where
    F: Fn(ControlRequest) -> bool + Send + 'static,
{
    use std::os::unix::fs::{DirBuilderExt, PermissionsExt};
    use std::os::unix::net::UnixListener;

    if std::env::var_os("GWAE_NO_CONTROL").is_some() {
        return None;
    }
    let dir = socket_dir();
    if let Err(e) = std::fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(&dir)
    {
        tracing::warn!("control: cannot create {}: {e}", dir.display());
        return None;
    }
    if let Err(e) = dir_is_private(&dir) {
        tracing::warn!("control: refusing {}: {e}", dir.display());
        return None;
    }
    let path = dir.join(format!("{}.sock", std::process::id()));
    let _ = std::fs::remove_file(&path);
    let listener = match UnixListener::bind(&path) {
        Ok(l) => l,
        Err(e) => {
            tracing::warn!("control: bind {}: {e}", path.display());
            return None;
        }
    };
    let _ = std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600));
    let _ = OWN_SOCKET.set(path.clone());
    let spawned = std::thread::Builder::new()
        .name("gwae-control".into())
        .spawn(move || {
            for conn in listener.incoming() {
                let Ok(stream) = conn else { continue };
                if !same_user(&stream) {
                    continue;
                }
                if !serve_one(stream, &deliver) {
                    break;
                }
            }
        });
    if let Err(e) = spawned {
        tracing::warn!("control: thread: {e}");
        let _ = std::fs::remove_file(&path);
        return None;
    }
    tracing::info!("control socket at {}", path.display());
    Some(Listener { path })
}

#[cfg(not(unix))]
pub fn listen<F>(_deliver: F) -> Option<Listener>
where
    F: Fn(ControlRequest) -> bool + Send + 'static,
{
    None
}

#[cfg(unix)]
fn serve_one<F>(stream: std::os::unix::net::UnixStream, deliver: &F) -> bool
where
    F: Fn(ControlRequest) -> bool,
{
    use std::io::{BufRead, BufReader, Read, Write};

    let _ = stream.set_read_timeout(Some(CLIENT_TIMEOUT));
    let _ = stream.set_write_timeout(Some(CLIENT_TIMEOUT));
    let mut line = String::new();
    let read = match stream.try_clone() {
        Ok(s) => BufReader::new(s.take(MAX_REQUEST)).read_line(&mut line),
        Err(e) => Err(e),
    };
    let mut alive = true;
    let reply = match read {
        Err(e) => reply_err(format!("read: {e}")),
        Ok(_) => match serde_json::from_str::<SpawnRequest>(line.trim()) {
            Err(e) => reply_err(format!("bad request: {e}")),
            Ok(req) => match sanitize(req) {
                Err(e) => reply_err(e),
                Ok(spawn) => {
                    let (tx, rx) = std::sync::mpsc::channel();
                    if !deliver(ControlRequest { spawn, reply: tx }) {
                        alive = false;
                        reply_err("gwae is shutting down".into())
                    } else {
                        match rx.recv_timeout(REPLY_TIMEOUT) {
                            Ok(Ok(pane)) => SpawnReply {
                                ok: true,
                                pane: Some(pane),
                                error: None,
                            },
                            Ok(Err(e)) => reply_err(e),
                            Err(_) => reply_err("gwae did not answer in time".into()),
                        }
                    }
                }
            },
        },
    };
    let mut stream = stream;
    if let Ok(mut json) = serde_json::to_string(&reply) {
        json.push('\n');
        let _ = stream.write_all(json.as_bytes());
    }
    alive
}

fn reply_err(error: String) -> SpawnReply {
    SpawnReply {
        ok: false,
        pane: None,
        error: Some(error),
    }
}

#[cfg(unix)]
fn same_user(stream: &std::os::unix::net::UnixStream) -> bool {
    #[cfg(target_vendor = "apple")]
    {
        use std::os::unix::io::AsRawFd;
        let mut uid: libc::uid_t = 0;
        let mut gid: libc::gid_t = 0;
        let rc = unsafe { libc::getpeereid(stream.as_raw_fd(), &mut uid, &mut gid) };
        rc == 0 && uid == unsafe { libc::getuid() }
    }
    #[cfg(not(target_vendor = "apple"))]
    {
        let _ = stream;
        true
    }
}

pub(crate) fn choose_target(
    env: &dyn Fn(&str) -> Option<String>,
    discover: &dyn Fn() -> Vec<PathBuf>,
) -> Result<PathBuf, String> {
    if let Some(sock) = env(SOCKET_ENV) {
        return Ok(PathBuf::from(sock));
    }
    if let Some(sock) = env(CLIENT_SOCKET_ENV) {
        return Ok(PathBuf::from(sock));
    }
    let mut found = discover();
    match found.len() {
        0 => Err("no running gwae".into()),
        1 => Ok(found.remove(0)),
        n => Err(format!(
            "{n} gwae instances are running; run from inside a gwae pane or set {SOCKET_ENV}"
        )),
    }
}

#[cfg(unix)]
fn discover() -> Vec<PathBuf> {
    let dir = socket_dir();
    if dir_is_private(&dir).is_err() {
        return Vec::new();
    }
    let Ok(entries) = std::fs::read_dir(&dir) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for entry in entries.flatten() {
        let path = entry.path();
        if path.extension().and_then(|e| e.to_str()) != Some("sock") {
            continue;
        }
        let Some(pid) = path
            .file_stem()
            .and_then(|s| s.to_str())
            .and_then(|s| s.parse::<i32>().ok())
        else {
            continue;
        };
        let alive = pid > 1
            && (unsafe { libc::kill(pid, 0) } == 0
                || std::io::Error::last_os_error().raw_os_error() == Some(libc::EPERM));
        if !alive {
            let _ = std::fs::remove_file(&path);
            continue;
        }
        out.push(path);
    }
    out
}

#[cfg(unix)]
fn send(path: &Path, req: &SpawnRequest) -> Result<u64, String> {
    use std::io::{BufRead, BufReader, Write};
    use std::os::unix::net::UnixStream;

    let mut stream = UnixStream::connect(path).map_err(|e| format!("connect: {e}"))?;
    let _ = stream.set_read_timeout(Some(CLIENT_TIMEOUT));
    let _ = stream.set_write_timeout(Some(CLIENT_TIMEOUT));
    let mut json = serde_json::to_string(req).map_err(|e| e.to_string())?;
    json.push('\n');
    stream
        .write_all(json.as_bytes())
        .map_err(|e| format!("write: {e}"))?;
    let mut line = String::new();
    BufReader::new(stream)
        .read_line(&mut line)
        .map_err(|e| format!("read: {e}"))?;
    let reply: SpawnReply =
        serde_json::from_str(line.trim()).map_err(|e| format!("bad reply: {e}"))?;
    match (reply.ok, reply.pane) {
        (true, Some(pane)) => Ok(pane),
        _ => Err(reply.error.unwrap_or_else(|| "refused".into())),
    }
}

#[cfg(unix)]
pub fn run_spawn(argv: Vec<String>, focus: bool, width: Option<gwae_layout::Width>) -> i32 {
    let env = |k: &str| std::env::var(k).ok().filter(|v| !v.trim().is_empty());
    let target = match choose_target(&env, &discover) {
        Ok(t) => t,
        Err(why) => {
            eprintln!("gwae spawn: {why}");
            return 3;
        }
    };
    let req = SpawnRequest {
        argv,
        cwd: std::env::current_dir().ok(),
        env: std::env::vars_os()
            .filter_map(|(k, v)| Some((k.into_string().ok()?, v.into_string().ok()?)))
            .filter(|(k, v)| forwardable(k, v))
            .collect(),
        focus,
        width,
    };
    match send(&target, &req) {
        Ok(pane) => {
            println!("{pane}");
            0
        }
        Err(e) => {
            eprintln!("gwae spawn: {}: {e}", target.display());
            4
        }
    }
}

#[cfg(not(unix))]
pub fn run_spawn(_argv: Vec<String>, _focus: bool, _width: Option<gwae_layout::Width>) -> i32 {
    eprintln!("gwae spawn: not supported on this platform");
    3
}

#[cfg(test)]
mod tests {
    use super::*;

    fn env_of(pairs: &'static [(&'static str, &'static str)]) -> impl Fn(&str) -> Option<String> {
        move |k| {
            pairs
                .iter()
                .find(|(n, _)| *n == k)
                .map(|(_, v)| v.to_string())
        }
    }

    #[cfg(unix)]
    #[test]
    fn socket_dir_ignores_tmpdir_and_honors_gwae_tmpdir() {
        let uid = unsafe { libc::getuid() };
        let only_tmpdir = |k: &str| (k == "TMPDIR").then(|| "/elsewhere".into());
        assert_eq!(
            socket_dir_from(&only_tmpdir),
            PathBuf::from(format!("/tmp/gwae-{uid}"))
        );
        let both = |k: &str| match k {
            "TMPDIR" => Some("/elsewhere".into()),
            "GWAE_TMPDIR" => Some("/hatch".into()),
            _ => None,
        };
        assert_eq!(
            socket_dir_from(&both),
            PathBuf::from(format!("/hatch/gwae-{uid}"))
        );
    }

    #[cfg(unix)]
    #[test]
    fn a_shared_socket_dir_is_refused() {
        use std::os::unix::fs::PermissionsExt;
        let d = std::env::temp_dir().join(format!("gwae-ctl-perm-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        std::fs::set_permissions(&d, std::fs::Permissions::from_mode(0o700)).unwrap();
        assert!(dir_is_private(&d).is_ok());
        std::fs::set_permissions(&d, std::fs::Permissions::from_mode(0o755)).unwrap();
        assert!(dir_is_private(&d).is_err());
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn own_gwae_socket_wins_over_everything() {
        let env = env_of(&[
            (SOCKET_ENV, "/mine.sock"),
            (CLIENT_SOCKET_ENV, "/client.sock"),
        ]);
        let got = choose_target(&env, &|| vec![PathBuf::from("other")]).unwrap();
        assert_eq!(got, PathBuf::from("/mine.sock"));
    }

    #[test]
    fn jcode_client_socket_is_next() {
        let env = env_of(&[(CLIENT_SOCKET_ENV, "/client.sock")]);
        let got = choose_target(&env, &|| vec![PathBuf::from("other")]).unwrap();
        assert_eq!(got, PathBuf::from("/client.sock"));
    }

    #[test]
    fn a_single_live_instance_is_used() {
        let env = env_of(&[]);
        let got = choose_target(&env, &|| vec![PathBuf::from("only")]).unwrap();
        assert_eq!(got, PathBuf::from("only"));
    }

    #[test]
    fn zero_or_many_instances_are_errors() {
        let env = env_of(&[]);
        assert!(choose_target(&env, &Vec::new).is_err());
        let two = || vec![PathBuf::from("a"), PathBuf::from("b")];
        assert!(choose_target(&env, &two).is_err());
    }

    #[cfg(unix)]
    #[test]
    fn spawn_requests_resolve_to_a_direct_program_or_fall_back_to_the_shell() {
        let req = |argv: &[&str], path: &str| {
            let (tx, _rx) = std::sync::mpsc::channel();
            ControlRequest {
                spawn: SpawnRequest {
                    argv: argv.iter().map(|s| s.to_string()).collect(),
                    cwd: Some(PathBuf::from("/")),
                    env: vec![("PATH".into(), path.into())],
                    focus: false,
                    width: None,
                },
                reply: tx,
            }
            .spec()
        };
        let found = req(&["sh", "-c", "exit 0"], "relative/dir:/bin");
        assert_eq!(
            found.argv,
            Some(vec!["/bin/sh".into(), "-c".into(), "exit 0".into()])
        );
        assert_eq!(found.input, "'sh' '-c' 'exit 0'");
        assert_eq!(req(&["some-alias-gwae-test"], "/bin").argv, None);
        assert_eq!(req(&["sh"], "relative/only").argv, None);
        assert_eq!(req(&["bin/sh"], "").argv, Some(vec!["/bin/sh".into()]));
        assert_eq!(req(&["/etc/hosts"], "").argv, None);
    }

    #[cfg(unix)]
    #[test]
    fn shell_line_quotes_spaces_and_single_quotes() {
        let argv: Vec<String> = ["echo", "a b", "it's", "", "$HOME;`x`"]
            .iter()
            .map(|s| s.to_string())
            .collect();
        let line = shell_line(&argv);
        assert_eq!(line, r#"'echo' 'a b' 'it'\''s' '' '$HOME;`x`'"#);
        let out = std::process::Command::new("/bin/sh")
            .arg("-c")
            .arg(format!("printf '[%s]' {}", shell_line(&argv[1..])))
            .output()
            .unwrap();
        assert_eq!(
            String::from_utf8_lossy(&out.stdout),
            "[a b][it's][][$HOME;`x`]"
        );
    }

    #[test]
    fn sanitize_rejects_blank_commands_and_filters_env_and_cwd() {
        let base = SpawnRequest {
            argv: vec![],
            cwd: None,
            env: vec![],
            focus: false,
            width: None,
        };
        assert!(
            sanitize(base.clone()).is_ok(),
            "no argv opens a plain shell"
        );
        let blank = SpawnRequest {
            argv: vec![" ".into()],
            ..base.clone()
        };
        assert!(sanitize(blank).is_err());
        let req = SpawnRequest {
            argv: vec!["jcode".into(), "--resume".into(), "a b'c".into()],
            cwd: Some(PathBuf::from("relative/dir")),
            env: vec![
                ("JCODE_SOCKET".into(), "/s".into()),
                ("TERM".into(), "xterm-ghostty".into()),
                ("GWAE_PANE".into(), "3".into()),
                ("GWAE_SOCKET".into(), "/x".into()),
                ("TMUX".into(), "/t".into()),
                ("NUL".into(), "a\0b".into()),
            ],
            focus: true,
            width: None,
        };
        let got = sanitize(req).unwrap();
        assert_eq!(got.argv[2], "a b'c", "argv passes through byte-for-byte");
        assert_eq!(got.cwd, None, "a relative cwd is dropped");
        assert_eq!(got.env, vec![("JCODE_SOCKET".into(), "/s".into())]);
        assert!(got.focus);
    }
}
