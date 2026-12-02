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

    fn drain_until(&self, needle: &str, timeout: Duration) -> String {
        let deadline = std::time::Instant::now() + timeout;
        let mut out = Vec::new();
        while std::time::Instant::now() < deadline {
            if let Ok(b) = self.rx.recv_timeout(Duration::from_millis(200)) {
                out.extend_from_slice(&b);
                let s = String::from_utf8_lossy(&out);
                if s.contains(needle) {
                    return s.into_owned();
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
const OPT_S: &[u8] = b"\x1bs";
const DOWN: &[u8] = b"\x1b[B";
const ENTER: &[u8] = b"\r";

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
fn the_picker_finds_projects_by_marker_whatever_the_layout() {
    let root = temp_root();
    std::fs::create_dir_all(root.join("wherever/alpha-proj/.git")).unwrap();
    std::fs::create_dir_all(root.join("Documents/clients/beta-proj/.hg")).unwrap();
    std::fs::create_dir_all(root.join("wherever/plain-dir")).unwrap();
    let mut s = Session::start(&root, "", "sleep 60", &root, &[]);
    let _ = s.drain();
    s.send(OPT_D);
    let out = s.drain_until("alpha-proj", Duration::from_secs(8));
    assert!(
        out.contains("alpha-proj") && out.contains("beta-proj"),
        "⌥+d should discover projects by marker, whatever the layout; got:\n{out}"
    );
    assert!(
        out.contains("\u{258f}"),
        "and the panel should name itself; got:\n{out}"
    );
    assert!(
        !out.contains("plain-dir"),
        "a directory with no project marker is not an initial suggestion; got:\n{out}"
    );
    s.send(b"plain-dir");
    let filtered = s.drain_until("~/wherever/plain-dir", Duration::from_secs(8));
    assert!(
        filtered.contains("~/wherever/plain-dir"),
        "ordinary directories should be searchable by name; got:\n{filtered}"
    );
    s.kill();
}

#[test]
fn picking_a_directory_moves_the_next_pane_there() {
    let root = temp_root();
    std::fs::create_dir_all(root.join("some/where/picked-proj/.git")).unwrap();
    let mut s = Session::start(&root, "", "sleep 60", &root, &[]);
    let _ = s.drain();
    s.send(OPT_D);
    let _ = s.drain_until("picked-proj", Duration::from_secs(8));
    s.send(b"picked");
    let filtered = s.drain_until("picked-proj", Duration::from_secs(8));
    assert!(
        filtered.contains("picked-proj"),
        "typing should filter to the match; got:\n{filtered}"
    );
    s.send(ENTER);
    let _ = s.drain();
    s.send(b"\x1b\r");
    let _ = s.drain();
    s.send(format!("pwd > {}\r", root.join("after").display()).as_bytes());
    let got = probe_result(&root, "after");
    assert!(
        got.ends_with("picked-proj"),
        "panes spawned after the pick should start there; got {got:?}"
    );
    s.kill();
}

#[test]
fn typing_a_name_and_pressing_enter_lands_in_the_repo_not_a_namesake_folder() {
    let root = temp_root();
    std::fs::create_dir_all(root.join("git/.git")).unwrap();
    std::fs::create_dir_all(root.join("git/hwatu/.git")).unwrap();
    std::fs::create_dir_all(root.join("git/hwatu/src")).unwrap();
    std::fs::create_dir_all(root.join("Documents/notes/hwatu")).unwrap();
    let mut s = Session::start(&root, "", "sleep 60", &root, &[]);
    let _ = s.drain();
    s.send(OPT_D);
    let listed = s.drain_until("~/git/hwatu", Duration::from_secs(8));
    assert!(
        listed.contains("~/git/hwatu"),
        "a repo inside a repo is still an initial suggestion; got:\n{listed}"
    );
    let _ = s.drain();
    s.send(b"hwatu");
    let _ = s.drain();
    s.send(ENTER);
    let drilled = s.drain_until("~/git/hwatu/src", Duration::from_secs(8));
    assert!(
        drilled.contains("~/git/hwatu/src"),
        "the first enter opens the repo, not ~/Documents/notes/hwatu; got:\n{drilled}"
    );
    s.send(ENTER);
    let _ = s.drain();
    s.send(b"\x1b\r");
    let _ = s.drain();
    s.send(format!("pwd > {}\r", root.join("after").display()).as_bytes());
    let got = probe_result(&root, "after");
    assert!(
        got.ends_with("git/hwatu"),
        "enter should take the repo, not ~/Documents/notes/hwatu; got {got:?}"
    );
    let hist =
        std::fs::read_to_string(root.join("state/gwae/spawn-history.json")).unwrap_or_default();
    assert!(
        hist.contains("git/hwatu") && hist.contains("\"hwatu\""),
        "the pick and its query are remembered; got {hist:?}"
    );
    s.kill();
}

fn lucky_root() -> PathBuf {
    let root = temp_root();
    for d in [
        "git/.git",
        "git/hwatu/.git",
        "git/hwatu/docs",
        "git/hwatu/src",
        "Documents/notes/hwatu",
    ] {
        std::fs::create_dir_all(root.join(d)).unwrap();
    }
    root
}

fn spawn_and_probe(s: &mut Session, root: &Path) -> String {
    let _ = s.drain();
    s.send(b"\x1b\r");
    let _ = s.drain();
    s.send(format!("pwd > {}\r", root.join("after").display()).as_bytes());
    probe_result(root, "after")
}

#[test]
fn after_the_lucky_enter_j_and_k_walk_the_subdirectories() {
    let root = lucky_root();
    let mut s = Session::start(&root, "", "sleep 60", &root, &[]);
    let _ = s.drain();
    s.send(OPT_D);
    let _ = s.drain_until("~/git/hwatu", Duration::from_secs(8));
    let _ = s.drain();
    s.send(b"hwatu");
    let _ = s.drain();
    s.send(ENTER);
    let locked = s.drain_until("~/git/hwatu/docs", Duration::from_secs(8));
    assert!(
        locked.contains("~/git/hwatu/docs"),
        "enter locks in the repo and lists its subdirectories; got:\n{locked}"
    );
    let _ = s.drain();
    s.send(b"j");
    let _ = s.drain();
    s.send(b"j");
    let _ = s.drain();
    s.send(ENTER);
    let got = spawn_and_probe(&mut s, &root);
    assert!(
        got.ends_with("git/hwatu/src"),
        "j moves down the subdirectory list instead of typing; got {got:?}"
    );
    s.kill();
}

#[test]
fn tab_cycles_to_the_next_suggestion() {
    let root = lucky_root();
    let mut s = Session::start(&root, "", "sleep 60", &root, &[]);
    let _ = s.drain();
    s.send(OPT_D);
    let _ = s.drain_until("~/git/hwatu", Duration::from_secs(8));
    let _ = s.drain();
    s.send(b"hwatu");
    let _ = s.drain();
    s.send(b"\t");
    let _ = s.drain();
    s.send(ENTER);
    let got = spawn_and_probe(&mut s, &root);
    assert!(
        got.ends_with("Documents/notes/hwatu"),
        "tab moves past the lucky suggestion to the next one; got {got:?}"
    );
    s.kill();
}

#[test]
fn enter_on_no_match_searches_deeper_then_picks() {
    let root = temp_root();
    std::fs::create_dir_all(root.join("a/b/c/d/e/f/buried-deep")).unwrap();
    let mut s = Session::start(&root, "", "sleep 60", &root, &[]);
    let _ = s.drain();
    s.send(OPT_D);
    let _ = s.drain();
    s.send(b"buried");
    let none = s.drain_until("deeper", Duration::from_secs(8));
    assert!(
        none.contains("search deeper"),
        "an empty list offers a deeper search; got:\n{none}"
    );
    s.send(ENTER);
    let found = s.drain_until("buried-deep", Duration::from_secs(8));
    assert!(
        found.contains("buried-deep"),
        "enter on no match should search past the normal depth; got:\n{found}"
    );
    s.send(ENTER);
    let _ = s.drain();
    s.send(b"\x1b\r");
    let _ = s.drain();
    s.send(format!("pwd > {}\r", root.join("after").display()).as_bytes());
    let got = probe_result(&root, "after");
    assert!(
        got.ends_with("f/buried-deep"),
        "the second enter picks the deep match; got {got:?}"
    );
    s.kill();
}

#[test]
fn the_picker_finds_a_directory_scaffolded_by_an_agent_in_the_same_session() {
    assert_same_session_scaffold_is_pickable("fresh-scaffold", "/fresh-scaffold");
}

#[test]
fn the_picker_keeps_long_scaffold_paths_visible_and_spawns_in_the_full_path() {
    assert_same_session_scaffold_is_pickable(
        &format!("{}/fresh-scaffold", "long-parent-".repeat(10)),
        "/fresh-scaffold",
    );
}

fn assert_same_session_scaffold_is_pickable(relative: &str, visible_label: &str) {
    let root = temp_root();
    std::fs::create_dir_all(root.join("workspace/.git")).unwrap();
    std::fs::create_dir_all(root.join("search-elsewhere")).unwrap();
    let mut s = Session::start(
        &root,
        "agent = \"/bin/sh\"\nagent_dir = \"~/workspace\"\nagent_dir_roots = [\"~/search-elsewhere\"]\n",
        "sleep 60",
        &root,
        &[],
    );
    let _ = s.drain();
    s.send(OPT_D);
    assert!(s
        .drain_until("\u{258f}", Duration::from_secs(8))
        .contains("\u{258f}"));
    s.send(b"\x1b");
    let _ = s.drain();

    s.send(b"\x1b;");
    let _ = s.drain();
    s.send(
        format!("mkdir -p '{relative}' && printf ready > \"$HOME/scaffold-ready\"\r").as_bytes(),
    );
    assert_eq!(probe_result(&root, "scaffold-ready"), "ready");
    let scaffold = root.join("workspace").join(relative);
    assert!(scaffold.is_dir());

    s.send(OPT_D);
    let _ = s.drain_until("\u{258f}", Duration::from_secs(8));
    s.send(b"fresh-scaffold");
    let out = s.drain_until(visible_label, Duration::from_secs(8));
    assert!(
        out.contains(visible_label),
        "a scaffold created by this session's agent must be searchable by name; got:\n{out}"
    );
    s.send(ENTER);
    let _ = s.drain();
    s.send(b"\x1b\r");
    let _ = s.drain();
    s.send(b"pwd > \"$HOME/after-scaffold\"\r");
    let got = probe_result(&root, "after-scaffold");
    assert_eq!(
        PathBuf::from(got),
        scaffold.canonicalize().unwrap(),
        "the next pane must actually start in the scaffolded directory"
    );
    s.kill();
}

#[test]
fn saving_from_the_picker_writes_agent_dir_to_the_config() {
    let root = temp_root();
    std::fs::create_dir_all(root.join("some/where/saved-proj/.git")).unwrap();
    let cfg = root.join("gwae/gwae.toml");
    let mut s = Session::start(
        &root,
        "# my config\nstartup_panes = 1\n",
        "sleep 60",
        &root,
        &[],
    );
    let _ = s.drain();
    s.send(OPT_D);
    let _ = s.drain_until("saved-proj", Duration::from_secs(8));
    s.send(b"saved");
    let filtered = s.drain_until("saved-proj", Duration::from_secs(8));
    assert!(
        filtered.contains("saved-proj"),
        "filtering should keep the match; got:\n{filtered}"
    );
    s.send(OPT_S);
    let _ = s.drain();
    let text = std::fs::read_to_string(&cfg).expect("config still readable");
    assert!(
        text.contains("agent_dir = "),
        "the pick should be persisted; got:\n{text}"
    );
    assert!(
        text.contains("saved-proj"),
        "with the directory that was highlighted; got:\n{text}"
    );
    assert!(
        text.contains("# my config") && text.contains("startup_panes = 1"),
        "and the rest of the file must survive; got:\n{text}"
    );
    s.kill();
}

#[test]
fn escape_cancels_the_picker_without_changing_anything() {
    let root = temp_root();
    std::fs::create_dir_all(root.join("some/where/other-proj/.git")).unwrap();
    let start = root.join("start-marker");
    std::fs::create_dir_all(&start).unwrap();
    let mut s = Session::start(&root, "", "sleep 60", &start, &[]);
    let _ = s.drain();
    s.send(OPT_D);
    let _ = s.drain();
    s.send(DOWN);
    let _ = s.drain();
    s.send(b"\x1b");
    let _ = s.drain();
    s.send(b"\x1b\r");
    let _ = s.drain();
    s.send(format!("pwd > {}\r", root.join("after").display()).as_bytes());
    let got = probe_result(&root, "after");
    assert!(
        got.ends_with("start-marker"),
        "esc must leave the spawn dir alone; got {got:?}"
    );
    s.kill();
}

#[test]
fn native_paste_puts_a_path_into_the_picker_filter() {
    let root = temp_root();
    std::fs::create_dir_all(root.join("some/where/proj-alpha/.git")).unwrap();
    let mut s = Session::start(&root, "", "sleep 60", &root, &[]);
    let _ = s.drain();
    s.send(OPT_D);
    let _ = s.drain_until("\u{258f}", Duration::from_secs(8));
    s.send(b"\x1b[200~zznativeword\rignored-second-line\x1b[201~");
    let out = s.drain_until("zznativeword", Duration::from_secs(8));
    assert!(
        out.contains("zznativeword"),
        "native paste must update the filter: {out}"
    );
    assert!(
        !out.contains("ignored-second-line"),
        "only the first path belongs in the filter: {out}"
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
fn a_fresh_hatchery_pick_beats_the_focused_cwd_until_focus_moves() {
    let root = temp_root();
    let repo = root.join("cd-repo");
    std::fs::create_dir_all(&repo).unwrap();
    std::fs::create_dir_all(root.join("some/where/hatch-proj/.git")).unwrap();
    let mut s = Session::start(&root, "", "sh", &root, &[]);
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
    let _ = s.drain_until("hatch-proj", Duration::from_secs(8));
    s.send(b"hatch-proj");
    let _ = s.drain_until("hatch-proj", Duration::from_secs(8));
    s.send(ENTER);
    let _ = s.drain();
    s.send(b"\x1b\r");
    let _ = s.drain();
    s.send(format!("pwd > {}\r", root.join("first").display()).as_bytes());
    let got = probe_result(&root, "first");
    assert!(
        got.ends_with("hatch-proj"),
        "a spawn right after the pick, from the same pane, must use the pick; got {got:?}"
    );
    s.send(b"\x1bh");
    let _ = s.drain();
    s.send(b"\x1b\r");
    let _ = s.drain();
    s.send(format!("pwd > {}\r", root.join("second").display()).as_bytes());
    let got = probe_result(&root, "second");
    assert!(
        got.ends_with("cd-repo"),
        "after focus moved, spawns follow the focused pane's cwd again; got {got:?}"
    );
    s.kill();
}
