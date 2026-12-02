#![cfg(unix)]

use portable_pty::{native_pty_system, CommandBuilder, PtySize};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

struct Gwae {
    child: Box<dyn portable_pty::Child + Send + Sync>,
    _master: Box<dyn portable_pty::MasterPty + Send>,
    output: Arc<Mutex<Vec<u8>>>,
    writer: Mutex<Box<dyn Write + Send>>,
    dir: PathBuf,
}

impl Gwae {
    fn start() -> Gwae {
        Self::start_with(true)
    }

    fn start_with(control: bool) -> Gwae {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let dir = std::env::temp_dir().join(format!(
            "gwae-spawn-e2e-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        std::fs::create_dir_all(dir.join("cfg/gwae")).expect("cfg dir");
        std::fs::create_dir_all(dir.join("tmp")).expect("tmp dir");
        std::fs::write(dir.join("cfg/gwae/gwae.toml"), "startup_hud = false\n").expect("cfg");
        let pair = native_pty_system()
            .openpty(PtySize {
                rows: 40,
                cols: 200,
                pixel_width: 0,
                pixel_height: 0,
            })
            .expect("openpty");
        let mut cmd = CommandBuilder::new(env!("CARGO_BIN_EXE_gwae"));
        cmd.env("XDG_CONFIG_HOME", dir.join("cfg"));
        cmd.env("GWAE_TMPDIR", dir.join("tmp"));
        cmd.env("TERM", "xterm-256color");
        cmd.env("SHELL", "/bin/sh");
        cmd.env("GWAE_NO_HARNESS_STATUS", "1");
        cmd.env("GWAE_NO_NATIVE_MODIFIERS", "1");
        if !control {
            cmd.env("GWAE_NO_CONTROL", "1");
        }
        cmd.arg("run");
        cmd.arg("sh -i");
        let child = pair.slave.spawn_command(cmd).expect("spawn gwae");
        drop(pair.slave);
        let mut reader = pair.master.try_clone_reader().expect("reader");
        let writer = Mutex::new(pair.master.take_writer().expect("writer"));
        let output = Arc::new(Mutex::new(Vec::new()));
        let sink = Arc::clone(&output);
        std::thread::spawn(move || {
            let mut b = [0u8; 8192];
            while let Ok(n) = reader.read(&mut b) {
                if n == 0 {
                    break;
                }
                sink.lock().unwrap().extend_from_slice(&b[..n]);
            }
        });
        let g = Gwae {
            child,
            _master: pair.master,
            output,
            writer,
            dir,
        };
        if control {
            let deadline = Instant::now() + Duration::from_secs(10);
            while Instant::now() < deadline && g.sockets().is_empty() {
                std::thread::sleep(Duration::from_millis(50));
            }
            assert_eq!(g.sockets().len(), 1, "gwae never bound its control socket");
        }
        g
    }

    fn tmp(&self) -> PathBuf {
        self.dir.join("tmp")
    }

    fn sockets(&self) -> Vec<PathBuf> {
        let Ok(dirs) = std::fs::read_dir(self.tmp()) else {
            return Vec::new();
        };
        dirs.flatten()
            .filter(|d| d.file_name().to_string_lossy().starts_with("gwae-"))
            .flat_map(|d| std::fs::read_dir(d.path()).into_iter().flatten().flatten())
            .map(|e| e.path())
            .filter(|p| p.extension().is_some_and(|e| e == "sock"))
            .collect()
    }

    fn type_line(&self, line: &str) {
        let mut w = self.writer.lock().unwrap();
        w.write_all(line.as_bytes()).unwrap();
        w.write_all(b"\r").unwrap();
        w.flush().unwrap();
    }

    fn screen_has(&self, needle: &str, within: Duration) -> bool {
        let deadline = Instant::now() + within;
        while Instant::now() < deadline {
            if String::from_utf8_lossy(&self.output.lock().unwrap()).contains(needle) {
                return true;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        false
    }
}

impl Drop for Gwae {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

fn spawn_cmd(
    tmp: &Path,
    cwd: &Path,
    extra: &[(&str, &str)],
    argv: &[&str],
) -> std::process::Output {
    let mut c = Command::new(env!("CARGO_BIN_EXE_gwae"));
    c.env_clear()
        .env("PATH", std::env::var("PATH").unwrap_or_default())
        .env("HOME", std::env::var("HOME").unwrap_or_default())
        .env("GWAE_TMPDIR", tmp)
        .current_dir(cwd)
        .arg("spawn")
        .arg("--")
        .args(argv);
    for (k, v) in extra {
        c.env(k, v);
    }
    c.output().expect("run gwae spawn")
}

fn pid_cwd(needle: &str) -> Option<String> {
    let out = Command::new("pgrep").args(["-f", needle]).output().ok()?;
    let pid = String::from_utf8_lossy(&out.stdout)
        .lines()
        .next()?
        .trim()
        .to_string();
    let lsof = Command::new("lsof")
        .args(["-a", "-p", &pid, "-d", "cwd", "-Fn"])
        .output()
        .ok()?;
    String::from_utf8_lossy(&lsof.stdout)
        .lines()
        .find_map(|l| l.strip_prefix('n').map(str::to_string))
}

struct Reaper(&'static str);
impl Drop for Reaper {
    fn drop(&mut self) {
        let _ = Command::new("pkill").args(["-9", "-f", self.0]).output();
    }
}

#[test]
fn spawn_opens_a_shell_pane_running_the_exact_argv() {
    let _reap = Reaper("sleep 31337");
    let g = Gwae::start();
    let work = g.dir.join("work dir");
    std::fs::create_dir_all(&work).unwrap();
    let out = spawn_cmd(
        &g.tmp(),
        &work,
        &[("SPAWN_E2E_VAR", "forwarded")],
        &[
            "/bin/sh",
            "-c",
            "printf 'SPAWNED-%s-%s\\n' \"$1\" \"$SPAWN_E2E_VAR\"; exec sleep 31337",
            "sh",
            "it's here",
        ],
    );
    assert!(
        out.status.success(),
        "gwae spawn failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(
        g.screen_has("SPAWNED-it's here-forwarded", Duration::from_secs(10)),
        "the requested pane never ran its argv byte-for-byte with the caller's env"
    );
    let cwd = pid_cwd("sleep 31337").expect("spawned pane process");
    assert_eq!(
        std::fs::canonicalize(&cwd).unwrap(),
        std::fs::canonicalize(&work).unwrap(),
        "the pane must start in the caller's cwd"
    );
    g.type_line("echo FOCUS-KEPT-$((40+2))");
    assert!(
        g.screen_has("FOCUS-KEPT-42", Duration::from_secs(5)),
        "an external spawn must not steal focus from the pane being typed in"
    );
}

#[test]
fn no_control_binds_no_socket() {
    let g = Gwae::start_with(false);
    assert!(
        g.screen_has("$", Duration::from_secs(10)),
        "gwae never drew its shell"
    );
    std::thread::sleep(Duration::from_millis(500));
    assert!(g.sockets().is_empty(), "GWAE_NO_CONTROL must bind nothing");
}

#[test]
fn no_running_gwae_declines_and_reaps_stale_sockets() {
    let tmp = std::env::temp_dir().join(format!("gwae-spawn-e2e-stale-{}", std::process::id()));
    let uid = unsafe { libc::getuid() };
    let dir = tmp.join(format!("gwae-{uid}"));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::set_permissions(&dir, std::os::unix::fs::PermissionsExt::from_mode(0o700)).unwrap();
    let stale = dir.join("2147483646.sock");
    std::fs::write(&stale, "").unwrap();
    let out = spawn_cmd(&tmp, &tmp, &[], &["true"]);
    let _ = std::fs::remove_dir_all(&tmp);
    assert_eq!(out.status.code(), Some(3));
    assert!(!stale.exists(), "a dead instance's socket must be removed");
}
