#![cfg(unix)]

use portable_pty::{native_pty_system, CommandBuilder, PtySize};
use std::io::{Read, Write};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

struct Session {
    child: Box<dyn portable_pty::Child + Send + Sync>,
    _master: Box<dyn portable_pty::MasterPty + Send>,
    writer: Box<dyn Write + Send>,
    dir: std::path::PathBuf,
    output: Arc<Mutex<Vec<u8>>>,
}

impl Session {
    fn start() -> Session {
        static NEXT_ID: AtomicUsize = AtomicUsize::new(0);
        let dir = std::env::temp_dir().join(format!(
            "gwae-teardown-e2e-{}-{}",
            std::process::id(),
            NEXT_ID.fetch_add(1, Ordering::Relaxed)
        ));
        std::fs::create_dir_all(dir.join("gwae")).expect("temp config dir");
        std::fs::write(dir.join("gwae/gwae.toml"), "").expect("write config");

        let pair = native_pty_system()
            .openpty(PtySize {
                rows: 40,
                cols: 160,
                pixel_width: 0,
                pixel_height: 0,
            })
            .expect("openpty");
        let mut cmd = CommandBuilder::new(env!("CARGO_BIN_EXE_gwae"));
        cmd.env("XDG_CONFIG_HOME", &dir);
        cmd.env("TERM", "xterm-256color");
        cmd.env("SHELL", "/bin/sh");
        cmd.arg("run");
        cmd.arg("sh -i");
        cmd.env("GWAE_NO_CONTROL", "1");
        let child = pair.slave.spawn_command(cmd).expect("spawn gwae");
        drop(pair.slave);

        let writer = pair.master.take_writer().expect("writer");
        let mut reader = pair.master.try_clone_reader().expect("reader");
        let output = Arc::new(Mutex::new(Vec::new()));
        let sink = Arc::clone(&output);
        std::thread::spawn(move || {
            let mut b = [0u8; 8192];
            while let Ok(n) = reader.read(&mut b) {
                if n == 0 {
                    break;
                }
                sink.lock().expect("lock").extend_from_slice(&b[..n]);
            }
        });

        std::thread::sleep(Duration::from_secs(3));
        Session {
            child,
            _master: pair.master,
            writer,
            dir,
            output,
        }
    }

    fn type_line(&mut self, line: &str) {
        self.writer.write_all(line.as_bytes()).expect("write");
        self.writer.write_all(b"\r").expect("write newline");
        self.writer.flush().expect("flush");
    }

    fn force_quit(&mut self) {
        self.writer.write_all(b"\x1bQ").expect("write chord");
        self.writer.flush().expect("flush");
        std::thread::sleep(Duration::from_millis(600));
        self.writer.write_all(b"\r").expect("write confirm");
        self.writer.flush().expect("flush");
    }

    fn signal(&mut self, sig: libc::c_int) {
        let pid = self.child.process_id().expect("gwae pid");
        unsafe {
            libc::kill(pid as libc::pid_t, sig);
        }
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

fn any_running(needle: &str) -> bool {
    let out = std::process::Command::new("ps")
        .args(["-Ao", "command="])
        .output()
        .expect("ps");
    String::from_utf8_lossy(&out.stdout)
        .lines()
        .filter(|l| !l.contains("-Ao"))
        .any(|l| l.contains(needle))
}

fn wait_until_running(needle: &str) {
    let deadline = Instant::now() + Duration::from_secs(10);
    while Instant::now() < deadline {
        if any_running(needle) {
            return;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    panic!("{needle} never started; the test cannot prove anything about teardown");
}

fn gone_within(needle: &str, how_long: Duration) -> bool {
    let deadline = Instant::now() + how_long;
    while Instant::now() < deadline {
        if !any_running(needle) {
            return true;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    false
}

struct Reaper(&'static str);
impl Drop for Reaper {
    fn drop(&mut self) {
        let _ = std::process::Command::new("pkill")
            .args(["-9", "-f", self.0])
            .output();
    }
}

#[test]
fn force_quit_kills_a_nohupped_background_job() {
    const MARKER: &str = "sleep 24601";
    let _reap = Reaper(MARKER);

    let mut s = Session::start();
    s.type_line(&format!("nohup {MARKER} >/dev/null 2>&1 &"));
    wait_until_running(MARKER);

    s.force_quit();

    assert!(
        gone_within(MARKER, Duration::from_secs(10)),
        "a nohupped job survived the force quit; \
         quitting promises running commands are terminated immediately"
    );
}

#[test]
fn force_quit_kills_a_whole_detached_tree() {
    const PARENT: &str = "sleep 24602";
    const CHILD: &str = "sleep 24603";
    let _reap_p = Reaper(PARENT);
    let _reap_c = Reaper(CHILD);

    let mut s = Session::start();
    s.type_line(&format!(
        "nohup sh -c 'nohup {CHILD} >/dev/null 2>&1 & {PARENT}' >/dev/null 2>&1 &"
    ));
    wait_until_running(PARENT);
    wait_until_running(CHILD);

    s.force_quit();

    assert!(
        gone_within(PARENT, Duration::from_secs(10)),
        "the detached parent survived the force quit"
    );
    assert!(
        gone_within(CHILD, Duration::from_secs(10)),
        "the detached grandchild survived the force quit; \
         teardown must walk the whole tree, not just one generation"
    );
}

#[test]
fn closing_the_last_pane_kills_its_detached_work() {
    const MARKER: &str = "sleep 24604";
    let _reap = Reaper(MARKER);

    let mut s = Session::start();
    s.type_line(&format!("nohup {MARKER} >/dev/null 2>&1 &"));
    wait_until_running(MARKER);

    s.writer.write_all(b"\x1bq").expect("write chord");
    s.writer.flush().expect("flush");

    assert!(
        gone_within(MARKER, Duration::from_secs(10)),
        "closing the pane left its detached job running"
    );
}

#[test]
fn sigterm_kills_detached_work() {
    const MARKER: &str = "sleep 24605";
    let _reap = Reaper(MARKER);

    let mut s = Session::start();
    s.type_line(&format!("nohup {MARKER} >/dev/null 2>&1 &"));
    wait_until_running(MARKER);

    s.signal(libc::SIGTERM);

    assert!(
        gone_within(MARKER, Duration::from_secs(10)),
        "a detached job survived SIGTERM to gwae; being killed must tear down \
         the panes exactly like quitting does"
    );
}

#[test]
fn sighup_kills_detached_work() {
    const MARKER: &str = "sleep 24606";
    let _reap = Reaper(MARKER);

    let mut s = Session::start();
    s.type_line(&format!("nohup {MARKER} >/dev/null 2>&1 &"));
    wait_until_running(MARKER);

    s.signal(libc::SIGHUP);

    assert!(
        gone_within(MARKER, Duration::from_secs(10)),
        "a detached job survived SIGHUP; closing the terminal window must not \
         leave background processes behind"
    );
}

#[test]
fn sigterm_kills_ordinary_pane_work() {
    const MARKER: &str = "sleep 24607";
    let _reap = Reaper(MARKER);

    let mut s = Session::start();
    s.type_line(&format!("{MARKER} &"));
    wait_until_running(MARKER);

    s.signal(libc::SIGTERM);

    assert!(
        gone_within(MARKER, Duration::from_secs(10)),
        "an ordinary background job in a pane survived SIGTERM to gwae"
    );
}

#[test]
fn signal_death_restores_the_terminal() {
    let mut s = Session::start();
    s.output.lock().expect("lock").clear();
    s.signal(libc::SIGTERM);
    std::thread::sleep(Duration::from_secs(1));
    let tail = String::from_utf8_lossy(&s.output.lock().expect("lock")).into_owned();
    assert!(
        tail.contains("\x1b[?1049l"),
        "dying by signal must leave the alternate screen; got {tail:?}"
    );
    assert!(
        tail.contains("\x1b[?25h"),
        "dying by signal must show the cursor again; got {tail:?}"
    );
}

#[test]
fn signal_death_preserves_the_exit_status() {
    let mut s = Session::start();
    let pid = s.child.process_id().expect("gwae pid") as libc::pid_t;
    s.signal(libc::SIGTERM);

    let mut status: libc::c_int = 0;
    let deadline = Instant::now() + Duration::from_secs(10);
    let mut reaped = false;
    while Instant::now() < deadline {
        let r = unsafe { libc::waitpid(pid, &mut status, libc::WNOHANG) };
        if r == pid {
            reaped = true;
            break;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    assert!(
        reaped,
        "gwae did not exit within 10s of SIGTERM; teardown must never wedge \
         a process that was told to die"
    );
    let termsig = status & 0x7f;
    assert_eq!(
        termsig,
        libc::SIGTERM,
        "gwae must die of the signal it was sent (raw wait status {status:#x}); \
         supervisors read 128+signo, so exiting normally here would lie"
    );
}

#[test]
fn closing_a_pane_spares_a_setsid_daemon() {
    const DAEMON: &str = "sleep 24608";
    const JOB: &str = "sleep 24609";
    let _reap_d = Reaper(DAEMON);
    let _reap_j = Reaper(JOB);

    let mut s = Session::start();
    s.type_line(&format!(
        "perl -MPOSIX -e 'if (fork) {{ sleep 60 }} else {{ setsid() or die; exec @ARGV }}' {DAEMON} >/dev/null 2>&1 &"
    ));
    s.type_line(&format!("nohup {JOB} >/dev/null 2>&1 &"));
    wait_until_running(DAEMON);
    wait_until_running(JOB);

    s.writer.write_all(b"\x1bq").expect("write chord");
    s.writer.flush().expect("flush");

    assert!(
        gone_within(JOB, Duration::from_secs(10)),
        "the pane's nohupped job survived; session reaping must still catch it"
    );
    std::thread::sleep(Duration::from_millis(500));
    assert!(
        any_running(DAEMON),
        "a setsid daemon was killed with the pane; it started its own session \
         and must outlive the terminal like it does under tmux"
    );
}
