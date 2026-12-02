//! End-to-end: which directory a new pane starts in.
//!
//! The unit tests in `spawndir` pin the resolution rules; these pin the thing
//! the user actually experiences, by making the pane's *first command* print
//! its working directory. A pane that opens in the wrong tree is the entire
//! bug this feature exists to fix, so the assertion is on real `pwd` output
//! from a real PTY child, not on a resolved `PathBuf`.

// Unix-only end to end: every session here drives a real PTY running
// `sh` syntax (and asserts with unix tooling); Windows has neither.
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
    /// Temp dir holding the config and the fake project tree.
    home: PathBuf,
}

/// A unique temp root per test, holding `gwae/gwae.toml` plus whatever
/// project directories the case needs.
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
    /// Launch gwae with `config`, running `pane_cmd` in the first pane, from
    /// the working directory `cwd`.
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
        // The picker's candidate scan and `~` expansion both key off HOME;
        // pointing it at the temp tree keeps the test off the real machine.
        cmd.env("HOME", root);
        cmd.env("XDG_DATA_HOME", root.join("data"));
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
        // `⌥+d` builds the candidate list on demand: marker scan + zoxide
        // query + dedup. On a cold macOS runner the scan can be slower than
        // the 600 ms the old drain gave it (3 * 200 ms idle), so the assertion
        // sampled an empty frame. `drain.rs` uses 30 * 200 ms for the same
        // reason. Keep this bounded (max 6s) rather than "until quiet", so
        // the test never hangs.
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
                    // Require multiple quiet polls *and* at least one chunk:
                    // an early empty drain (before the picker has painted)
                    // must not be mistaken for "done".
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

/// A pane is ~23 columns wide, so a temp path printed by `pwd` is wrapped and
/// interleaved with frame escapes: unreadable as an assertion. Instead the
/// pane *writes* its cwd to a file, and the test reads that. The file is proof
/// the child really started there, which is the property under test; the
/// screen rendering of it is the theme tests' business.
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

/// Wait for a probe file to appear and return its contents, trimmed.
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
        // `~` must expand: it is how a config file is actually written, and
        // an unexpanded one would fail spawn with a literal `~` directory.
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
    // Deliberately *not* under a directory called git/code/src: discovery
    // must key off the marker, not off a name gwae could have guessed.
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
        out.contains("spawn dir"),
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
    // Wait for the picker to have mounted and listed this run's project
    // before typing; otherwise the filter arrives while candidates are still
    // being walked and the first drain consumes an empty frame.
    let _ = s.drain_until("picked-proj", Duration::from_secs(8));
    // Type the filter, then take the top match for this session.
    s.send(b"picked");
    let filtered = s.drain_until("picked-proj", Duration::from_secs(8));
    assert!(
        filtered.contains("picked-proj"),
        "typing should filter to the match; got:\n{filtered}"
    );
    s.send(ENTER);
    let _ = s.drain();
    // A new column spawns a shell; ask it where it is.
    s.send(b"\x1b\r"); // ⌥+Enter: new column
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
fn the_picker_finds_a_directory_scaffolded_by_an_agent_in_the_same_session() {
    assert_same_session_scaffold_is_pickable("fresh-scaffold", "~/workspace/fresh-scaffold");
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
    // Open once before scaffolding, so this also pins same-session freshness.
    s.send(OPT_D);
    assert!(s
        .drain_until("spawn dir", Duration::from_secs(8))
        .contains("spawn dir"));
    s.send(b"\x1b");
    let _ = s.drain();

    // Use the real spawn-agent path. A shell stands in for the harness and
    // creates a plain directory inside its repo, without initializing Git.
    s.send(b"\x1b;");
    let _ = s.drain();
    s.send(
        format!("mkdir -p '{relative}' && printf ready > \"$HOME/scaffold-ready\"\r").as_bytes(),
    );
    assert_eq!(probe_result(&root, "scaffold-ready"), "ready");
    let scaffold = root.join("workspace").join(relative);
    assert!(scaffold.is_dir());

    s.send(OPT_D);
    let _ = s.drain_until("spawn dir", Duration::from_secs(8));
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
        // A comment and an unrelated key: the rewrite must preserve both,
        // since the config is a hand-edited file.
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
    let _ = s.drain_until("spawn dir", Duration::from_secs(8));
    // No clipboard helper or process-global PATH mutation: native paste is
    // the same event on every host and the picker owns it, not the child.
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

/// `spawn_in_focused_cwd = true` pins the whole contract this feature
/// exists for: a harness spawned from a pane that moved elsewhere opens in
/// *that* directory, not the spawn dir. The first pane is a live shell,
/// cd-s to a marked tree (the way a human ends up somewhere specific),
/// presses `\u{23}+;`, and the new agent pane's `pwd` file is the verdict.
#[test]
fn an_agent_spawned_after_a_cd_opens_in_the_focused_cwd() {
    let root = temp_root();
    let repo = root.join("focused-repo");
    std::fs::create_dir_all(&repo).unwrap();
    let script = probe_script(&root, "where");
    let mut s = Session::start(
        &root,
        // `/bin/sh` as the default harness keeps `\u{23}+;` on the direct-spawn
        // fast path (no picker), and a bare shell is a plain agent pane whose
        // cwd can be changed by typing.
        "agent = \"/bin/sh\"\nspawn_in_focused_cwd = true\n",
        // A bare shell first pane: it must process the cd below (a
        // non-interactive command like `sleep` ignores stdin).
        "sh",
        &root,
        &[],
    );
    let _ = s.drain();
    // Move the focused shell to the repo, then *prove* the cd happened
    // before spawning: a blind drain would race the child's read of the
    // chord and the verdict would describe an old cwd.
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
    // The new pane runs the harness (`/bin/sh` here); ask it where it is.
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

/// With the opt-out, a cd-ed focused pane must not hijack the spawn dir:
/// `\u{23}+;` keeps opening panes in the ordinary spawn-dir resolution.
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

/// A plain `\u{2325}+b` shell split stays in the focused strip, so with the
/// opt-in it opens in the focused pane's cwd too, not the session spawn dir.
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
    // ⌥+b: the split pane runs `$SHELL` (`/bin/sh` here).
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

/// A fresh `\u{2325}+d` pick outranks the focused pane's cwd until focus
/// moves: pick, then spawn from the same pane, lands in the pick. Once focus
/// leaves and comes back, the pane's own cwd wins again.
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
    // Pick a spawn dir from the cd-ed pane, then spawn without moving focus.
    s.send(OPT_D);
    let _ = s.drain_until("hatch-proj", Duration::from_secs(8));
    s.send(b"hatch-proj");
    let _ = s.drain_until("hatch-proj", Duration::from_secs(8));
    s.send(ENTER);
    let _ = s.drain();
    s.send(b"\x1b\r"); // ⌥+Enter: new column, focus moves to it
    let _ = s.drain();
    s.send(format!("pwd > {}\r", root.join("first").display()).as_bytes());
    let got = probe_result(&root, "first");
    assert!(
        got.ends_with("hatch-proj"),
        "a spawn right after the pick, from the same pane, must use the pick; got {got:?}"
    );
    // Focus back to the cd-ed pane: the pick no longer outranks its cwd.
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
