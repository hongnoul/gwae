#![cfg(unix)]

use portable_pty::{native_pty_system, CommandBuilder, PtySize};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{channel, Receiver};
use std::time::Duration;

struct Session {
    rx: Receiver<Vec<u8>>,
    writer: Box<dyn Write + Send>,
    child: Box<dyn portable_pty::Child + Send + Sync>,
    _master: Box<dyn portable_pty::MasterPty + Send>,
    home: PathBuf,
}

fn temp_root() -> PathBuf {
    static NEXT_ID: AtomicUsize = AtomicUsize::new(0);
    let dir = std::path::Path::new("/tmp").to_path_buf().join(format!(
        "gwae-spawndir-e2e-{}-{}",
        std::process::id(),
        NEXT_ID.fetch_add(1, Ordering::Relaxed)
    ));
    std::fs::create_dir_all(dir.join("gwae")).expect("temp config dir");
    dir
}

impl Session {
    fn start(root: &Path, config: &str, pane_cmd: &str, cwd: &Path, args: &[&str]) -> Session {
        std::fs::write(root.join("gwae/gwae.toml"), config).expect("write config");
        let pair = native_pty_system()
            .openpty(PtySize {
                rows: 24,
                cols: 100,
                pixel_width: 0,
                pixel_height: 0,
            })
            .expect("openpty");
        let mut cmd = CommandBuilder::new(env!("CARGO_BIN_EXE_gwae"));
        cmd.env("XDG_CONFIG_HOME", root);
        cmd.env("TERM", "xterm-256color");
        cmd.env("HOME", root);
        cmd.env("XDG_DATA_HOME", root.join("data"));
        cmd.env("XDG_STATE_HOME", root.join("state"));
        cmd.env("SHELL", "/bin/sh");
        cmd.cwd(cwd);
        for a in args {
            cmd.arg(a);
        }
        cmd.arg("run");
        cmd.arg(pane_cmd);
        cmd.env("GWAE_NO_CONTROL", "1");
        let child = pair.slave.spawn_command(cmd).expect("spawn gwae");
        drop(pair.slave);

        let mut reader = pair.master.try_clone_reader().expect("reader");
        let writer = pair.master.take_writer().expect("writer");
        let (tx, rx) = channel::<Vec<u8>>();
        std::thread::spawn(move || {
            let mut buf = [0u8; 8192];
            while let Ok(n) = reader.read(&mut buf) {
                if n == 0 || tx.send(buf[..n].to_vec()).is_err() {
                    break;
                }
            }
        });
        Session {
            rx,
            writer,
            child,
            _master: pair.master,
            home: root.to_path_buf(),
        }
    }

    fn send(&mut self, bytes: &[u8]) {
        self.writer.write_all(bytes).expect("write keys");
        self.writer.flush().expect("flush");
    }

    fn drain(&self) -> String {
        let mut out = Vec::new();
        let mut idle = 0;
        let deadline = std::time::Instant::now() + Duration::from_secs(15);
        while std::time::Instant::now() < deadline {
            match self.rx.recv_timeout(Duration::from_millis(200)) {
                Ok(b) => {
                    out.extend_from_slice(&b);
                    idle = 0;
                }
                Err(_) => {
                    idle += 1;
                    if !out.is_empty() && idle >= 3 {
                        break;
                    }
                    if idle >= 15 {
                        break;
                    }
                }
            }
        }
        String::from_utf8_lossy(&out).into_owned()
    }

    fn kill(self) {
        drop(self);
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
        let _ = std::fs::remove_dir_all(&self.home);
    }
}

fn probe_script(root: &Path, name: &str) -> PathBuf {
    let script = root.join(format!("{name}.sh"));
    std::fs::write(
        &script,
        format!(
            "#!/bin/sh\npwd > \"{}\"\nsleep 60\n",
            root.join(name).display()
        ),
    )
    .expect("write probe");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755))
            .expect("probe is executable");
    }
    script
}

fn probe_result(root: &Path, name: &str) -> String {
    let path = root.join(name);
    let deadline = std::time::Instant::now() + Duration::from_secs(10);
    while std::time::Instant::now() < deadline {
        if let Ok(t) = std::fs::read_to_string(&path) {
            if !t.trim().is_empty() {
                return t.trim().to_string();
            }
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    String::new()
}

const OPT_D: &[u8] = b"\x1bd";

#[test]
fn a_pane_inherits_gwae_cwd_when_nothing_is_configured() {
    let root = temp_root();
    let work = root.join("inherited-marker");
    std::fs::create_dir_all(&work).unwrap();
    let script = probe_script(&root, "where");
    let s = Session::start(&root, "", script.to_str().unwrap(), &work, &[]);
    let got = probe_result(&root, "where");
    assert!(
        got.ends_with("inherited-marker"),
        "with no agent_dir the pane keeps gwae's own cwd; got {got:?}"
    );
    s.kill();
}

#[test]
fn agent_dir_moves_the_pane_and_expands_tilde() {
    let root = temp_root();
    let proj = root.join("configured-marker");
    std::fs::create_dir_all(&proj).unwrap();
    let script = probe_script(&root, "where");
    let s = Session::start(
        &root,
        "agent_dir = \"~/configured-marker\"\n",
        script.to_str().unwrap(),
        &root,
        &[],
    );
    let got = probe_result(&root, "where");
    assert!(
        got.ends_with("configured-marker"),
        "agent_dir should place the pane; got {got:?}"
    );
    let _ = proj;
    s.kill();
}

#[test]
fn dir_flag_beats_the_config_file() {
    let root = temp_root();
    std::fs::create_dir_all(root.join("configured-marker")).unwrap();
    let flagged = root.join("flagged-marker");
    std::fs::create_dir_all(&flagged).unwrap();
    let script = probe_script(&root, "where");
    let s = Session::start(
        &root,
        "agent_dir = \"~/configured-marker\"\n",
        script.to_str().unwrap(),
        &root,
        &["--dir", flagged.to_str().unwrap()],
    );
    let got = probe_result(&root, "where");
    assert!(
        got.ends_with("flagged-marker"),
        "--dir is this-run intent and must win; got {got:?}"
    );
    assert!(
        !got.ends_with("configured-marker"),
        "and the config value must not win; got {got:?}"
    );
    s.kill();
}

#[test]
fn a_missing_agent_dir_still_opens_the_pane() {
    let root = temp_root();
    let work = root.join("fallback-marker");
    std::fs::create_dir_all(&work).unwrap();
    let script = probe_script(&root, "where");
    let s = Session::start(
        &root,
        "agent_dir = \"~/definitely-not-here\"\n",
        script.to_str().unwrap(),
        &work,
        &[],
    );
    let got = probe_result(&root, "where");
    let _ = s.drain();
    assert!(
        got.ends_with("fallback-marker"),
        "a bad agent_dir must never stop a pane from opening; got {got:?}"
    );
    s.kill();
}

#[test]
fn an_agent_spawned_after_a_cd_opens_in_the_focused_cwd() {
    let root = temp_root();
    let repo = root.join("focused-repo");
    std::fs::create_dir_all(&repo).unwrap();
    let script = probe_script(&root, "where");
    let mut s = Session::start(
        &root,
        "agent = \"/bin/sh\"\nspawn_in_focused_cwd = true\n",
        "sh",
        &root,
        &[],
    );
    let _ = s.drain();
    let moved = root.join("moved-ok");
    s.send(format!("cd '{}' && touch '{}'\r", repo.display(), moved.display()).as_bytes());
    let deadline = std::time::Instant::now() + Duration::from_secs(10);
    while !moved.try_exists().unwrap_or(false) {
        assert!(
            std::time::Instant::now() < deadline,
            "cd handshake timed out"
        );
        std::thread::sleep(Duration::from_millis(100));
    }
    s.send(b"\x1b;");
    let _ = s.drain();
    s.send(format!("'{}' &\r", script.display()).as_bytes());
    let got = probe_result(&root, "where");
    assert!(
        !got.is_empty(),
        "the spawned harness pane must run the probe"
    );
    assert!(
        got.ends_with("focused-repo"),
        "with spawn_in_focused_cwd the new harness must open in the focused pane's cwd; got {got:?}"
    );
    s.kill();
}

#[test]
fn the_focused_cwd_follow_can_be_turned_off() {
    let root = temp_root();
    let repo = root.join("moved-repo");
    std::fs::create_dir_all(&repo).unwrap();
    let script = probe_script(&root, "where");
    let mut s = Session::start(
        &root,
        "agent = \"/bin/sh\"\nspawn_in_focused_cwd = false\n",
        "sh",
        &root,
        &[],
    );
    let _ = s.drain();
    let moved = root.join("moved-ok");
    s.send(format!("cd '{}' && touch '{}'\r", repo.display(), moved.display()).as_bytes());
    let deadline = std::time::Instant::now() + Duration::from_secs(10);
    while !moved.try_exists().unwrap_or(false) {
        assert!(
            std::time::Instant::now() < deadline,
            "cd handshake timed out"
        );
        std::thread::sleep(Duration::from_millis(100));
    }
    s.send(b"\x1b;");
    let _ = s.drain();
    s.send(format!("'{}' &\r", script.display()).as_bytes());
    let got = probe_result(&root, "where");
    assert!(
        !got.is_empty(),
        "the spawned harness pane must run the probe"
    );
    assert!(
        !got.ends_with("moved-repo"),
        "without the opt-out the spawn dir must keep winning; got {got:?}"
    );
    s.kill();
}

#[test]
fn a_shell_split_after_a_cd_opens_in_the_focused_cwd() {
    let root = temp_root();
    let repo = root.join("split-repo");
    std::fs::create_dir_all(&repo).unwrap();
    let script = probe_script(&root, "where");
    let mut s = Session::start(&root, "spawn_in_focused_cwd = true\n", "sh", &root, &[]);
    let _ = s.drain();
    let moved = root.join("moved-ok");
    s.send(format!("cd '{}' && touch '{}'\r", repo.display(), moved.display()).as_bytes());
    let deadline = std::time::Instant::now() + Duration::from_secs(10);
    while !moved.try_exists().unwrap_or(false) {
        assert!(
            std::time::Instant::now() < deadline,
            "cd handshake timed out"
        );
        std::thread::sleep(Duration::from_millis(100));
    }
    s.send(b"\x1bb");
    let _ = s.drain();
    s.send(format!("'{}' &\r", script.display()).as_bytes());
    let got = probe_result(&root, "where");
    assert!(!got.is_empty(), "the split shell pane must run the probe");
    assert!(
        got.ends_with("split-repo"),
        "with spawn_in_focused_cwd a shell split must open in the focused pane's cwd; got {got:?}"
    );
    s.kill();
}

#[test]
fn option_d_spawns_in_the_explorer_pick_and_other_panes_keep_their_cwd() {
    let root = temp_root();
    let repo = root.join("cd-repo");
    std::fs::create_dir_all(&repo).unwrap();
    let hatch = root.join("some/where/hatch-proj");
    std::fs::create_dir_all(&hatch).unwrap();
    std::fs::write(hatch.join("notes.txt"), "").unwrap();
    let config = format!(
        "[empty_strip]\ncommand = \"sh -c 'echo {}/notes.txt > $GWAE_CHOOSER_FILE'\"\nthen = \"shell\"\n",
        hatch.display()
    );
    let mut s = Session::start(&root, &config, "sh", &root, &[]);
    let _ = s.drain();
    let moved = root.join("moved-ok");
    s.send(format!("cd '{}' && touch '{}'\r", repo.display(), moved.display()).as_bytes());
    let deadline = std::time::Instant::now() + Duration::from_secs(10);
    while !moved.try_exists().unwrap_or(false) {
        assert!(
            std::time::Instant::now() < deadline,
            "cd handshake timed out"
        );
        std::thread::sleep(Duration::from_millis(100));
    }
    s.send(OPT_D);
    std::thread::sleep(Duration::from_millis(1500));
    let _ = s.drain();
    s.send(format!("pwd > {}\r", root.join("first").display()).as_bytes());
    let got = probe_result(&root, "first");
    assert!(
        got.ends_with("hatch-proj"),
        "option d opens a pane in the picked file's dir; got {got:?}"
    );
    s.send(b"\x1bh");
    let _ = s.drain();
    s.send(b"\x1b\r");
    let _ = s.drain();
    s.send(format!("pwd > {}\r", root.join("second").display()).as_bytes());
    let got = probe_result(&root, "second");
    assert!(
        got.ends_with("cd-repo"),
        "spawns from the original pane still follow its cwd; got {got:?}"
    );
    s.kill();
}
