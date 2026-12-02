#![cfg(unix)]

use portable_pty::{native_pty_system, CommandBuilder, PtySize};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

struct Session {
    child: Box<dyn portable_pty::Child + Send + Sync>,
    _master: Box<dyn portable_pty::MasterPty + Send>,
    writer: Box<dyn Write + Send>,
    dir: PathBuf,
    bin: PathBuf,
    output: Arc<Mutex<Vec<u8>>>,
}

fn install_binary(src: &Path, dst: &Path) {
    let tmp = dst.with_extension("new");
    std::fs::copy(src, &tmp).expect("copy new binary");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(0o755))
            .expect("chmod new binary");
    }
    #[cfg(target_os = "macos")]
    {
        let _ = std::process::Command::new("codesign")
            .args(["-f", "-s", "-"])
            .arg(&tmp)
            .output();
    }
    std::fs::rename(&tmp, dst).expect("rename new binary into place");
}

impl Session {
    fn start(pane_cmd: &str) -> Session {
        static NEXT_ID: AtomicUsize = AtomicUsize::new(0);
        let dir = std::env::temp_dir().join(format!(
            "gwae-reload-e2e-{}-{}",
            std::process::id(),
            NEXT_ID.fetch_add(1, Ordering::Relaxed)
        ));
        std::fs::create_dir_all(dir.join("gwae")).expect("temp config dir");
        std::fs::write(dir.join("gwae/gwae.toml"), "").expect("write config");

        let bin = dir.join("gwae-bin");
        install_binary(Path::new(env!("CARGO_BIN_EXE_gwae")), &bin);

        let pair = native_pty_system()
            .openpty(PtySize {
                rows: 40,
                cols: 160,
                pixel_width: 0,
                pixel_height: 0,
            })
            .expect("openpty");
        let mut cmd = CommandBuilder::new(&bin);
        cmd.env("XDG_CONFIG_HOME", &dir);
        cmd.env("TERM", "xterm-256color");
        cmd.env("SHELL", "/bin/sh");
        cmd.env("GWAE_DEV_RELOAD", "1");
        cmd.env("HOME", &dir);
        cmd.arg("run");
        cmd.arg(pane_cmd);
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
            bin,
            output,
        }
    }

    fn type_line(&mut self, line: &str) {
        self.writer.write_all(line.as_bytes()).expect("write");
        self.writer.write_all(b"\r").expect("newline");
        self.writer.flush().expect("flush");
    }

    fn trigger_reload(&self) {
        install_binary(Path::new(env!("CARGO_BIN_EXE_gwae")), &self.bin);
    }

    fn install_broken_binary(&self) {
        let tmp = self.bin.with_extension("new");
        std::fs::write(&tmp, b"#!/nonexistent/interpreter\ngarbage\n").expect("write junk");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
        std::fs::rename(&tmp, &self.bin).expect("rename junk into place");
    }

    fn pid(&self) -> u32 {
        self.child.process_id().expect("gwae pid")
    }

    fn signal(&self, sig: libc::c_int) {
        unsafe {
            libc::kill(self.pid() as libc::pid_t, sig);
        }
    }

    fn screen(&self) -> String {
        String::from_utf8_lossy(&self.output.lock().expect("lock")).into_owned()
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
    panic!("{needle} never started; the test cannot prove anything");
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

fn alive(pid: u32) -> bool {
    let out = std::process::Command::new("ps")
        .args(["-o", "stat=", "-p", &pid.to_string()])
        .output()
        .expect("ps");
    let stat = String::from_utf8_lossy(&out.stdout);
    let stat = stat.trim();
    !stat.is_empty() && !stat.starts_with('Z')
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
fn a_reload_swaps_the_binary_and_keeps_the_pane_running() {
    const MARKER: &str = "sleep 24801";
    let _reap = Reaper(MARKER);

    let mut s = Session::start("sh -i");
    let gwae_pid = s.pid();
    s.type_line(&format!("{MARKER} &"));
    wait_until_running(MARKER);

    s.trigger_reload();
    std::thread::sleep(Duration::from_secs(6));

    assert!(
        alive(gwae_pid),
        "gwae must still be running, with the same pid: execve replaces the \
         image, it does not create a process"
    );
    assert!(
        any_running(MARKER),
        "the pane's work must survive a reload; that is the entire point"
    );
}

#[test]
fn a_reloaded_pane_actually_repaints_itself() {
    const MARK: &str = "RTPAINT24810";

    let script = std::env::temp_dir().join(format!("gwae-repaint-{}.sh", std::process::id()));
    std::fs::write(
        &script,
        format!(
            "#!/bin/sh\n\
             last=''\n\
             while : ; do\n\
             \tnow=$(stty size 2>/dev/null)\n\
             \tif [ \"$now\" != \"$last\" ] ; then\n\
             \t\tprintf '{MARK}\\n'\n\
             \t\tlast=$now\n\
             \tfi\n\
             \tsleep 0.02\n\
             done\n"
        ),
    )
    .expect("write repaint probe script");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755))
            .expect("chmod probe script");
    }

    let s = Session::start(&format!("sh {}", script.display()));
    let deadline = Instant::now() + Duration::from_secs(15);
    let mut before = 0;
    while Instant::now() < deadline {
        before = s.screen().matches(MARK).count();
        if before > 0 {
            break;
        }
        std::thread::sleep(Duration::from_millis(200));
    }
    assert!(
        before > 0,
        "precondition: the probe must have painted at least once before the \
         reload; got tail: {:?}",
        tail_of(&s.screen())
    );

    s.trigger_reload();
    let deadline = Instant::now() + Duration::from_secs(20);
    let mut after = before;
    while Instant::now() < deadline {
        after = s.screen().matches(MARK).count();
        if after > before {
            break;
        }
        std::thread::sleep(Duration::from_millis(200));
    }
    let _ = std::fs::remove_file(&script);

    assert!(
        after > before,
        "the reloaded pane never repainted ({before} paints before, {after} \
         after), so a real TUI comes back to an empty grid and stays blank \
         until the user types. A nudge that cannot survive a repaint-on-change \
         child is the black-pane bug. tail: {:?}",
        tail_of(&s.screen())
    );
}

fn tail_of(screen: &str) -> String {
    let tail: Vec<char> = screen.chars().rev().take(1200).collect();
    tail.into_iter().rev().collect()
}

#[test]
fn teardown_still_reaps_detached_work_after_a_reload() {
    const MARKER: &str = "sleep 24802";
    let _reap = Reaper(MARKER);

    let mut s = Session::start("sh -i");
    s.type_line(&format!("nohup {MARKER} >/dev/null 2>&1 &"));
    wait_until_running(MARKER);

    s.trigger_reload();
    std::thread::sleep(Duration::from_secs(6));
    assert!(
        any_running(MARKER),
        "precondition: the job should still be running after the reload"
    );

    s.signal(libc::SIGTERM);

    assert!(
        gone_within(MARKER, Duration::from_secs(10)),
        "a detached job survived SIGTERM after a hot reload: the new image \
         did not re-arm the reaper, so gwae now leaks processes it promises \
         to kill"
    );
}

#[test]
fn sighup_still_reaps_after_a_reload() {
    const MARKER: &str = "sleep 24803";
    let _reap = Reaper(MARKER);

    let mut s = Session::start("sh -i");
    s.type_line(&format!("nohup {MARKER} >/dev/null 2>&1 &"));
    wait_until_running(MARKER);

    s.trigger_reload();
    std::thread::sleep(Duration::from_secs(6));

    s.signal(libc::SIGHUP);
    assert!(
        gone_within(MARKER, Duration::from_secs(10)),
        "closing the window after a reload left a detached job running"
    );
}

#[test]
fn a_broken_new_binary_is_refused_and_the_session_survives() {
    const MARKER: &str = "sleep 24804";
    let _reap = Reaper(MARKER);

    let mut s = Session::start("sh -i");
    let gwae_pid = s.pid();
    s.type_line(&format!("{MARKER} &"));
    wait_until_running(MARKER);

    s.install_broken_binary();
    std::thread::sleep(Duration::from_secs(6));

    assert!(
        alive(gwae_pid),
        "a broken build must not take the session down; the reload should be \
         refused before this process commits to becoming the new image"
    );
    assert!(
        any_running(MARKER),
        "and the pane's work must be untouched by a refused reload"
    );
    let log = s.dir.join(".local/state/gwae/gwae.log");
    let logged = std::fs::read_to_string(&log).unwrap_or_default();
    assert!(
        logged.contains("reload"),
        "the refusal should be recorded in {} rather than vanishing; got:\n{logged}",
        log.display()
    );
}

#[test]
fn reload_does_nothing_unless_it_is_enabled() {
    const MARKER: &str = "sleep 24805";
    let _reap = Reaper(MARKER);

    let dir = std::env::temp_dir().join(format!("gwae-reload-off-{}", std::process::id()));
    std::fs::create_dir_all(dir.join("gwae")).expect("config dir");
    std::fs::write(dir.join("gwae/gwae.toml"), "").expect("config");
    let bin = dir.join("gwae-bin");
    install_binary(Path::new(env!("CARGO_BIN_EXE_gwae")), &bin);

    let pair = native_pty_system()
        .openpty(PtySize {
            rows: 40,
            cols: 160,
            pixel_width: 0,
            pixel_height: 0,
        })
        .expect("openpty");
    let mut cmd = CommandBuilder::new(&bin);
    cmd.env("XDG_CONFIG_HOME", &dir);
    cmd.env("TERM", "xterm-256color");
    cmd.env("SHELL", "/bin/sh");
    cmd.arg("run");
    cmd.arg("sh -i");
    cmd.env("GWAE_NO_CONTROL", "1");
    let mut child = pair.slave.spawn_command(cmd).expect("spawn");
    drop(pair.slave);
    let mut writer = pair.master.take_writer().expect("writer");
    let mut reader = pair.master.try_clone_reader().expect("reader");
    std::thread::spawn(move || {
        let mut b = [0u8; 8192];
        while let Ok(n) = reader.read(&mut b) {
            if n == 0 {
                break;
            }
        }
    });
    std::thread::sleep(Duration::from_secs(3));
    let pid = child.process_id().expect("pid");
    writer
        .write_all(format!("{MARKER} &\r").as_bytes())
        .expect("write");
    writer.flush().expect("flush");
    wait_until_running(MARKER);

    install_binary(Path::new(env!("CARGO_BIN_EXE_gwae")), &bin);
    std::thread::sleep(Duration::from_secs(5));

    assert!(alive(pid), "the session should be untouched");
    assert!(
        any_running(MARKER),
        "and so should its panes: nothing opted into reloading"
    );

    let _ = child.kill();
    let _ = child.wait();
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_multi_pane_layout_survives_a_reload() {
    const A: &str = "sleep 24806";
    const B: &str = "sleep 24807";
    let _ra = Reaper(A);
    let _rb = Reaper(B);

    let mut s = Session::start("sh -i");
    let gwae_pid = s.pid();
    s.type_line(&format!("nohup {A} >/dev/null 2>&1 &"));
    wait_until_running(A);
    s.writer.write_all(b"\x1b\r").expect("new column");
    s.writer.flush().expect("flush");
    std::thread::sleep(Duration::from_secs(3));
    s.type_line(&format!("nohup {B} >/dev/null 2>&1 &"));
    wait_until_running(B);

    s.trigger_reload();
    std::thread::sleep(Duration::from_secs(6));

    assert!(
        alive(gwae_pid),
        "the session must survive with the same pid"
    );
    assert!(
        any_running(A) && any_running(B),
        "both panes' children must survive: A={} B={}",
        any_running(A),
        any_running(B)
    );

    let screen = s.screen();
    assert!(
        screen.contains('│'),
        "the reloaded screen should still be drawing pane chrome"
    );

    s.signal(libc::SIGTERM);
    let a_gone = gone_within(A, Duration::from_secs(15));
    let b_gone = gone_within(B, Duration::from_secs(15));
    assert!(
        a_gone && b_gone,
        "every adopted pane must be re-registered with the reaper, not just \
         the first: pane A reaped={a_gone}, pane B reaped={b_gone}"
    );
}

#[test]
fn a_picked_spawn_directory_survives_a_reload() {
    let mut s = Session::start("sh -i");
    std::fs::create_dir_all(s.dir.join("wherever/picked-proj/.git")).expect("project");

    s.writer.write_all(b"\x1bd").expect("open picker");
    s.writer.flush().expect("flush");
    std::thread::sleep(Duration::from_secs(2));
    let deadline = Instant::now() + Duration::from_secs(8);
    while Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(200));
        let snap = s.screen();
        if snap.contains("picked-proj") {
            break;
        }
    }
    s.writer.write_all(b"picked").expect("filter");
    s.writer.flush().expect("flush");
    std::thread::sleep(Duration::from_millis(1500));
    let deadline2 = Instant::now() + Duration::from_secs(4);
    while Instant::now() < deadline2 {
        std::thread::sleep(Duration::from_millis(100));
        if s.screen().contains("picked-proj") {
            break;
        }
    }
    s.writer.write_all(b"\r").expect("choose");
    s.writer.flush().expect("flush");
    std::thread::sleep(Duration::from_secs(2));

    s.trigger_reload();
    std::thread::sleep(Duration::from_secs(6));

    s.writer.write_all(b"\x1b\r").expect("new column");
    s.writer.flush().expect("flush");
    std::thread::sleep(Duration::from_secs(3));
    let probe = s.dir.join("after-reload-cwd");
    s.type_line(&format!("pwd > {}", probe.display()));

    let deadline = Instant::now() + Duration::from_secs(10);
    let mut got = String::new();
    while Instant::now() < deadline {
        if let Ok(t) = std::fs::read_to_string(&probe) {
            if !t.trim().is_empty() {
                got = t.trim().to_string();
                break;
            }
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    assert!(
        got.ends_with("picked-proj"),
        "a pane spawned after the reload should still start in the picked \
         directory; got {got:?}"
    );
}

#[test]
fn an_agent_pane_survives_a_reload_as_the_same_process() {
    let mut s = Session::start("sh -i");
    std::fs::write(s.dir.join("gwae/gwae.toml"), "agent = \"/bin/cat\"\n")
        .expect("config with an identifiable agent");
    std::thread::sleep(Duration::from_secs(2));

    s.writer.write_all(b"\x1b;").expect("spawn agent");
    s.writer.flush().expect("flush");
    std::thread::sleep(Duration::from_secs(4));

    let before = agent_children(s.pid());
    assert_eq!(
        before.len(),
        1,
        "precondition: ⌥+; should have started exactly one agent; got {:?}. \
         children were: {:?}",
        before,
        all_children(s.pid())
    );

    s.trigger_reload();
    std::thread::sleep(Duration::from_secs(6));

    let after = agent_children(s.pid());
    assert_eq!(
        after, before,
        "the agent must be the same process after the reload: killing and \
         restarting it would lose exactly the work this feature exists to keep"
    );
}

fn all_children(parent: u32) -> Vec<String> {
    let out = std::process::Command::new("ps")
        .args(["-Ao", "pid=,ppid=,command="])
        .output()
        .expect("ps");
    String::from_utf8_lossy(&out.stdout)
        .lines()
        .filter(|l| l.split_whitespace().nth(1) == Some(&parent.to_string()))
        .map(|l| l.trim().to_string())
        .collect()
}

fn agent_children(parent: u32) -> Vec<String> {
    let out = std::process::Command::new("ps")
        .args(["-Ao", "pid=,ppid=,command="])
        .output()
        .expect("ps");
    let text = String::from_utf8_lossy(&out.stdout);
    let rows: Vec<(String, String, String)> = text
        .lines()
        .filter_map(|l| {
            let mut f = l.split_whitespace();
            Some((
                f.next()?.to_string(),
                f.next()?.to_string(),
                f.next()?.to_string(),
            ))
        })
        .collect();
    let shells: Vec<&String> = rows
        .iter()
        .filter(|(_, ppid, _)| *ppid == parent.to_string())
        .map(|(pid, _, _)| pid)
        .collect();
    let mut pids: Vec<String> = rows
        .iter()
        .filter(|(_, ppid, cmd)| shells.contains(&ppid) && cmd.ends_with("cat"))
        .map(|(pid, _, _)| pid.clone())
        .collect();
    pids.sort();
    pids
}
