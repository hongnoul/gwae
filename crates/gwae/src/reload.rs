use serde::{Deserialize, Serialize};
use std::path::PathBuf;

pub const HANDOVER_VAR: &str = "GWAE_RELOAD_HANDOVER";

#[allow(dead_code)]
pub const ENABLE_VAR: &str = "GWAE_DEV_RELOAD";

#[allow(dead_code)]
pub const WATCH_VAR: &str = "GWAE_DEV_WATCH";

#[allow(dead_code)]
pub fn watch_enabled() -> bool {
    matches!(
        std::env::var(WATCH_VAR).as_deref(),
        Ok("1") | Ok("true") | Ok("yes")
    )
}

#[allow(dead_code)]
pub type BuildLog = std::sync::Arc<std::sync::Mutex<String>>;

#[allow(dead_code)]
const BUILD_LOG_CAP: usize = 64 * 1024;

#[allow(dead_code)]
pub fn drain_build_output(child: &mut std::process::Child) -> BuildLog {
    let log: BuildLog = std::sync::Arc::new(std::sync::Mutex::new(String::new()));
    let mut readers: Vec<Box<dyn std::io::Read + Send>> = Vec::new();
    if let Some(e) = child.stderr.take() {
        readers.push(Box::new(e));
    }
    if let Some(o) = child.stdout.take() {
        readers.push(Box::new(o));
    }
    for mut reader in readers {
        let log = std::sync::Arc::clone(&log);
        std::thread::spawn(move || {
            use std::io::Read as _;
            let mut buf = [0u8; 4096];
            loop {
                match reader.read(&mut buf) {
                    Ok(0) | Err(_) => break,
                    Ok(n) => {
                        if let Ok(mut s) = log.lock() {
                            s.push_str(&String::from_utf8_lossy(&buf[..n]));
                            if s.len() > BUILD_LOG_CAP {
                                let mut cut = s.len() - BUILD_LOG_CAP / 2;
                                while cut < s.len() && !s.is_char_boundary(cut) {
                                    cut += 1;
                                }
                                *s = s[cut..].to_string();
                            }
                        }
                    }
                }
            }
        });
    }
    log
}

#[allow(dead_code)]
pub fn build_log_tail(log: &BuildLog, max_lines: usize) -> String {
    let Ok(text) = log.lock() else {
        return String::new();
    };
    let lines: Vec<&str> = text.lines().collect();
    let start = lines.len().saturating_sub(max_lines);
    lines[start..].join("\n")
}

#[allow(dead_code)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BuildPhase {
    Building,
    Linking,
    Signing,
}

#[allow(dead_code)]
#[derive(Debug, Clone)]
pub enum BuildOutcome {
    Ready,
    Failed(String),
}

#[allow(dead_code)]
pub fn source_mtime() -> Option<std::time::SystemTime> {
    let exe = std::env::current_exe().ok()?;
    let root = exe.parent()?.parent()?.parent()?;
    let mut newest: Option<std::time::SystemTime> = None;
    fn consider(p: &std::path::Path, newest: &mut Option<std::time::SystemTime>) {
        if let Ok(md) = std::fs::metadata(p) {
            if let Ok(m) = md.modified() {
                *newest = Some(newest.map_or(m, |n: std::time::SystemTime| n.max(m)));
            }
            if md.is_dir() {
                if let Ok(rd) = std::fs::read_dir(p) {
                    for e in rd.flatten() {
                        let path = e.path();
                        if let Some(name) = path.file_name().and_then(|n| n.to_str()) {
                            if name == "target" || name == ".git" {
                                continue;
                            }
                        }
                        consider(&path, newest);
                    }
                }
            }
        }
    }
    for rel in ["crates", "Cargo.toml", "Cargo.lock"] {
        consider(&root.join(rel), &mut newest);
    }
    newest
}

#[allow(dead_code)]
pub fn classify_phase(line: &str) -> BuildPhase {
    if line.contains("Linking") || line.contains("linking") {
        BuildPhase::Linking
    } else {
        BuildPhase::Building
    }
}

#[allow(dead_code)]
pub fn first_error_line(output: &str) -> String {
    output
        .lines()
        .find(|l| l.contains("error"))
        .map(|l| {
            let l = l.trim();
            l.chars().take(120).collect::<String>()
        })
        .unwrap_or_else(|| "build failed".to_string())
}

#[allow(dead_code)]
pub fn build_outcome(
    build_ok: bool,
    stderr_tail: &str,
    exe: &std::path::Path,
    before: Option<std::time::SystemTime>,
) -> BuildOutcome {
    if !build_ok {
        return BuildOutcome::Failed(first_error_line(stderr_tail));
    }
    let after = binary_mtime(exe);
    let advanced = match (before, after) {
        (Some(b), Some(a)) => a > b,
        (None, Some(_)) => true,
        _ => false,
    };
    if !advanced {
        return BuildOutcome::Failed(String::new());
    }
    match is_loadable(exe) {
        Ok(()) => BuildOutcome::Ready,
        Err(e) => BuildOutcome::Failed(first_line(&e)),
    }
}

#[allow(dead_code)]
fn first_line(e: &str) -> String {
    e.lines().next().unwrap_or(e).trim().to_string()
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PaneHandover {
    pub id: u64,
    pub fd: i32,
    pub pid: Option<u32>,
    pub cols: u16,
    pub rows: u16,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Handover {
    pub layout: gwae_layout::Layout,
    pub panes: Vec<PaneHandover>,
    pub spawn_dir: Option<PathBuf>,
    pub from: PathBuf,
    #[serde(default)]
    pub boot_ago_ms: u64,
    #[serde(default)]
    pub hatchery_owner: Option<u64>,
}

impl Handover {
    #[allow(dead_code)]
    pub fn write(&self) -> Result<PathBuf, String> {
        let path = std::env::temp_dir().join(format!("gwae-reload-{}.json", std::process::id()));
        let text = serde_json::to_string(self).map_err(|e| format!("encode handover: {e}"))?;
        std::fs::write(&path, text).map_err(|e| format!("write handover: {e}"))?;
        Ok(path)
    }

    pub fn take() -> Option<Handover> {
        let path = std::env::var_os(HANDOVER_VAR)?;
        std::env::remove_var(HANDOVER_VAR);
        let text = std::fs::read_to_string(&path).ok();
        let _ = std::fs::remove_file(&path);
        match text.as_deref().map(serde_json::from_str::<Handover>) {
            Some(Ok(h)) => Some(h),
            Some(Err(e)) => {
                tracing::error!("reload handover is unreadable ({e}); starting fresh");
                None
            }
            None => {
                tracing::error!("reload handover file vanished; starting fresh");
                None
            }
        }
    }
}

#[allow(dead_code)]
pub fn enabled() -> bool {
    matches!(
        std::env::var(ENABLE_VAR).as_deref(),
        Ok("1") | Ok("true") | Ok("yes")
    )
}

#[cfg(unix)]
#[allow(dead_code)]
pub fn make_inheritable(fd: i32) -> Result<(), String> {
    use std::io::Error;
    let flags = unsafe { libc::fcntl(fd, libc::F_GETFD) };
    if flags == -1 {
        return Err(format!("F_GETFD on {fd}: {}", Error::last_os_error()));
    }
    let cleared = flags & !libc::FD_CLOEXEC;
    if unsafe { libc::fcntl(fd, libc::F_SETFD, cleared) } == -1 {
        return Err(format!("F_SETFD on {fd}: {}", Error::last_os_error()));
    }
    Ok(())
}

#[cfg(not(unix))]
#[allow(dead_code)]
pub fn make_inheritable(_fd: i32) -> Result<(), String> {
    Err("hot reload is unix-only".into())
}

#[cfg(unix)]
#[allow(dead_code)]
pub fn is_loadable(exe: &std::path::Path) -> Result<(), String> {
    let out = std::process::Command::new(exe)
        .arg("--version")
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .output()
        .map_err(|e| format!("cannot run new binary: {e}"))?;
    if out.status.success() {
        return Ok(());
    }
    #[cfg(unix)]
    {
        use std::os::unix::process::ExitStatusExt;
        if let Some(sig) = out.status.signal() {
            return Err(format!(
                "new binary was killed by signal {sig} on exec                  (code signature invalid? try `codesign -f -s - {}`)",
                exe.display()
            ));
        }
    }
    Err(format!(
        "new binary exited with {} on --version",
        out.status
    ))
}

#[cfg(not(unix))]
#[allow(dead_code)]
pub fn is_loadable(_exe: &std::path::Path) -> Result<(), String> {
    Err("hot reload is unix-only".into())
}

#[allow(dead_code)]
pub fn own_path() -> Result<PathBuf, String> {
    let path = std::env::current_exe().map_err(|e| format!("current_exe: {e}"))?;
    Ok(undeleted(path))
}

#[allow(dead_code)]
fn undeleted(path: PathBuf) -> PathBuf {
    const MARKER: &str = " (deleted)";
    if path.exists() {
        return path;
    }
    let Some(text) = path.to_str() else {
        return path;
    };
    let Some(trimmed) = text.strip_suffix(MARKER) else {
        return path;
    };
    let candidate = PathBuf::from(trimmed);
    if candidate.exists() {
        candidate
    } else {
        path
    }
}

#[allow(dead_code)]
pub fn binary_mtime(path: &std::path::Path) -> Option<std::time::SystemTime> {
    std::fs::metadata(path).ok()?.modified().ok()
}

#[cfg(unix)]
#[allow(dead_code)]
pub fn exec_into(
    exe: &std::path::Path,
    handover: &Handover,
) -> Result<std::convert::Infallible, String> {
    use std::ffi::CString;
    use std::os::unix::ffi::OsStrExt;

    is_loadable(exe)?;
    for p in &handover.panes {
        make_inheritable(p.fd)?;
    }
    let path = handover.write()?;
    std::env::set_var(HANDOVER_VAR, &path);

    let cexe = CString::new(exe.as_os_str().as_bytes()).map_err(|e| format!("exe path: {e}"))?;
    let argv = [cexe.as_ptr(), std::ptr::null()];
    unsafe {
        libc::execv(cexe.as_ptr(), argv.as_ptr());
    }
    let err = std::io::Error::last_os_error();
    std::env::remove_var(HANDOVER_VAR);
    let _ = std::fs::remove_file(&path);
    Err(format!("execv {}: {err}", exe.display()))
}

#[cfg(not(unix))]
#[allow(dead_code)]
pub fn exec_into(
    _exe: &std::path::Path,
    _handover: &Handover,
) -> Result<std::convert::Infallible, String> {
    Err("hot reload is unix-only".into())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    static ENV_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

    fn env_guard() -> std::sync::MutexGuard<'static, ()> {
        ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn sample() -> Handover {
        Handover {
            layout: gwae_layout::Layout::default(),
            panes: vec![PaneHandover {
                id: 7,
                fd: 11,
                pid: Some(4242),
                cols: 80,
                rows: 24,
            }],
            spawn_dir: Some(PathBuf::from("/tmp")),
            from: PathBuf::from("/usr/local/bin/gwae"),
            boot_ago_ms: 0,
            hatchery_owner: Some(7),
        }
    }

    #[test]
    fn old_handover_without_clock_field_still_parses() {
        let text = r#"{"layout":{"rows":[],"panes":{},"focus":{"row":0,"column":0,"pane":0},"next_pane":0,"next_row":0},"panes":[],"spawn_dir":null,"from":"/bin/gwae"}"#;
        let back: Handover = serde_json::from_str(text).expect("old handover parses");
        assert_eq!(back.boot_ago_ms, 0);
    }

    #[test]
    fn build_outcome_demands_fresh_mtime_and_loadable_image() {
        let exe = std::path::Path::new("/bin/sh");
        let before = binary_mtime(exe);
        assert!(matches!(
            build_outcome(false, "error: boom", exe, before),
            BuildOutcome::Failed(_)
        ));
        assert!(matches!(
            build_outcome(true, "", exe, before),
            BuildOutcome::Failed(m) if m.is_empty()
        ));
    }

    #[test]
    fn first_error_line_extracts_the_signal() {
        assert_eq!(
            first_error_line("compiling foo\nerror: expected `;`\nmore"),
            "error: expected `;`"
        );
        assert_eq!(first_error_line("all good"), "build failed");
    }

    #[test]
    fn a_chatty_build_finishes_only_when_its_output_is_drained() {
        fn spawn_chatty() -> std::process::Child {
            std::process::Command::new("sh")
                .arg("-c")
                .arg(
                    "i=0; while [ $i -lt 2000 ]; do \
                     echo 'aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa'; \
                     echo 'bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb' >&2; \
                     i=$((i+1)); done",
                )
                .stdin(std::process::Stdio::null())
                .stdout(std::process::Stdio::piped())
                .stderr(std::process::Stdio::piped())
                .spawn()
                .expect("spawn chatty child")
        }

        fn finishes_within(child: &mut std::process::Child, how_long: Duration) -> bool {
            let deadline = std::time::Instant::now() + how_long;
            while std::time::Instant::now() < deadline {
                if matches!(child.try_wait(), Ok(Some(_))) {
                    return true;
                }
                std::thread::sleep(Duration::from_millis(50));
            }
            false
        }

        let mut undrained = spawn_chatty();
        let undrained_finished = finishes_within(&mut undrained, Duration::from_secs(5));
        let _ = undrained.kill();
        let _ = undrained.wait();
        assert!(
            !undrained_finished,
            "precondition: an undrained chatty child is supposed to deadlock, \
             so this test can prove the drain is what fixes it. It finished, \
             which means the pipe buffer here is large enough to swallow the \
             test's output and the test is no longer proving anything"
        );

        let mut drained = spawn_chatty();
        let log = drain_build_output(&mut drained);
        assert!(
            finishes_within(&mut drained, Duration::from_secs(20)),
            "a drained build must finish; if this hangs, the dev session's \
             auto-build wedges and holds cargo's target lock"
        );
        let _ = drained.wait();

        std::thread::sleep(Duration::from_millis(300));
        let tail = build_log_tail(&log, 40);
        assert!(
            tail.contains("aaaa") && tail.contains("bbbb"),
            "both streams must be captured for the overlay; got {} chars",
            tail.len()
        );
    }

    #[test]
    fn the_build_log_stays_bounded_without_splitting_a_character() {
        let mut child = std::process::Command::new("sh")
            .arg("-c")
            .arg("i=0; while [ $i -lt 3000 ]; do printf '→→→→→→→→→→→→→→→→→→→→→→→→→→→→→→→→\\n'; i=$((i+1)); done")
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped())
            .spawn()
            .expect("spawn");
        let log = drain_build_output(&mut child);
        let _ = child.wait();
        std::thread::sleep(Duration::from_millis(300));

        let len = log.lock().expect("log").len();
        assert!(
            len <= BUILD_LOG_CAP,
            "the build log must stay bounded: {len} > {BUILD_LOG_CAP}"
        );
        assert!(
            build_log_tail(&log, 5).contains('→'),
            "the tail must still be readable text after truncation"
        );
    }

    #[test]
    fn draining_a_silent_child_yields_an_empty_tail() {
        let mut child = std::process::Command::new("true")
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped())
            .spawn()
            .expect("spawn");
        let log = drain_build_output(&mut child);
        let _ = child.wait();
        std::thread::sleep(Duration::from_millis(200));
        assert_eq!(build_log_tail(&log, 40), "");
    }

    #[test]
    fn watch_flag_is_opt_in() {
        let _env = env_guard();
        std::env::remove_var(WATCH_VAR);
        assert!(!watch_enabled());
        std::env::set_var(WATCH_VAR, "1");
        assert!(watch_enabled());
        std::env::remove_var(WATCH_VAR);
    }

    #[test]
    fn handover_round_trips_through_the_file() {
        let _env = env_guard();
        let h = sample();
        let path = h.write().expect("write");
        std::env::set_var(HANDOVER_VAR, &path);
        let back = Handover::take().expect("take");
        assert_eq!(back, h);
        assert!(!path.exists(), "handover file should be consumed");
        assert!(std::env::var_os(HANDOVER_VAR).is_none());
        assert!(Handover::take().is_none());
    }

    #[test]
    fn a_corrupt_handover_starts_fresh_instead_of_dying() {
        let _env = env_guard();
        let path =
            std::env::temp_dir().join(format!("gwae-reload-bad-{}.json", std::process::id()));
        std::fs::write(&path, "{not json").unwrap();
        std::env::set_var(HANDOVER_VAR, &path);
        assert!(Handover::take().is_none());
        assert!(!path.exists(), "even a bad handover is cleaned up");
    }

    #[test]
    fn a_missing_handover_file_starts_fresh() {
        let _env = env_guard();
        std::env::set_var(
            HANDOVER_VAR,
            std::env::temp_dir().join("gwae-reload-nope.json"),
        );
        assert!(Handover::take().is_none());
        assert!(std::env::var_os(HANDOVER_VAR).is_none());
    }

    #[test]
    fn reload_is_off_unless_asked_for() {
        let _env = env_guard();
        std::env::remove_var(ENABLE_VAR);
        assert!(!enabled());
        std::env::set_var(ENABLE_VAR, "0");
        assert!(!enabled());
        std::env::set_var(ENABLE_VAR, "1");
        assert!(enabled());
        std::env::remove_var(ENABLE_VAR);
    }

    #[cfg(unix)]
    #[test]
    fn make_inheritable_clears_cloexec() {
        let mut fds = [0i32; 2];
        assert_eq!(unsafe { libc::pipe(fds.as_mut_ptr()) }, 0);
        let fd = fds[0];
        unsafe { libc::fcntl(fd, libc::F_SETFD, libc::FD_CLOEXEC) };
        assert_ne!(
            unsafe { libc::fcntl(fd, libc::F_GETFD) } & libc::FD_CLOEXEC,
            0
        );
        make_inheritable(fd).expect("clear cloexec");
        assert_eq!(
            unsafe { libc::fcntl(fd, libc::F_GETFD) } & libc::FD_CLOEXEC,
            0,
            "the fd must survive execve"
        );
        unsafe {
            libc::close(fds[0]);
            libc::close(fds[1]);
        }
    }

    #[cfg(unix)]
    #[test]
    fn make_inheritable_reports_a_bad_fd() {
        assert!(make_inheritable(-1).is_err());
    }
}

#[cfg(test)]
mod deleted_path_tests {
    use super::*;

    #[test]
    fn a_replaced_binary_resolves_back_to_its_real_path() {
        let dir = std::env::temp_dir().join(format!("gwae-deleted-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("fixture directory");
        let real = dir.join("gwae-bin");
        std::fs::write(&real, b"new build").expect("write replacement build");

        let reported = PathBuf::from(format!("{} (deleted)", real.display()));
        assert!(!reported.exists(), "the reported name is not a real file");
        assert_eq!(undeleted(reported), real);
        assert!(
            binary_mtime(&undeleted(PathBuf::from(format!(
                "{} (deleted)",
                real.display()
            ))))
            .is_some(),
            "the watcher can stat the resolved path"
        );

        assert_eq!(undeleted(real.clone()), real);
        let literal = dir.join("odd (deleted)");
        std::fs::write(&literal, b"real file").expect("write literal file");
        assert_eq!(undeleted(literal.clone()), literal);

        let missing = dir.join("absent (deleted)");
        assert_eq!(undeleted(missing.clone()), missing);
        std::fs::remove_dir_all(&dir).ok();
    }
}
