#![cfg(unix)]

use gwae_term::{Size, TermGrid, Vt100Grid};
use portable_pty::{native_pty_system, CommandBuilder, PtySize};
use std::io::{Read, Write};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{channel, Receiver};
use std::time::Duration;

struct Session {
    rx: Receiver<Vec<u8>>,
    writer: Box<dyn Write + Send>,
    child: Box<dyn portable_pty::Child + Send + Sync>,
    _master: Box<dyn portable_pty::MasterPty + Send>,
    screen: Vt100Grid,
    dir: std::path::PathBuf,
}

impl Session {
    fn start(config: &str) -> Session {
        Self::start_with_helper(config, "#!/bin/sh\nexec sleep 60\n", 140, false)
    }

    fn start_with_helper(config: &str, helper: &str, cols: u16, all_panes: bool) -> Session {
        static NEXT_ID: AtomicUsize = AtomicUsize::new(0);
        let root = std::env::var_os("JCODE_SCRATCH_DIR")
            .map(std::path::PathBuf::from)
            .unwrap_or_else(std::env::temp_dir);
        let dir = root.join(format!(
            "gwae-strip-e2e-{}-{}",
            std::process::id(),
            NEXT_ID.fetch_add(1, Ordering::Relaxed)
        ));
        std::fs::create_dir_all(dir.join("gwae")).expect("temp config dir");
        std::fs::write(dir.join("gwae/gwae.toml"), config).expect("write config");
        let helper_path = dir.join("hud-helper.sh");
        std::fs::write(&helper_path, helper).expect("write pane helper");
        #[cfg(unix)]
        if all_panes {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&helper_path, std::fs::Permissions::from_mode(0o700))
                .expect("executable helper shell");
        }

        let pair = native_pty_system()
            .openpty(PtySize {
                rows: 30,
                cols,
                pixel_width: 0,
                pixel_height: 0,
            })
            .expect("openpty");
        let executable =
            std::env::var_os("GWAE_E2E_BIN").unwrap_or_else(|| env!("CARGO_BIN_EXE_gwae").into());
        let mut cmd = CommandBuilder::new(executable);
        cmd.env_clear();
        cmd.cwd(&dir);
        cmd.env("HOME", &dir);
        cmd.env("XDG_CONFIG_HOME", &dir);
        cmd.env("XDG_CACHE_HOME", dir.join("cache"));
        cmd.env("XDG_DATA_HOME", dir.join("data"));
        cmd.env("TERM", "xterm-256color");
        cmd.env(
            "SHELL",
            if all_panes {
                helper_path.as_os_str()
            } else {
                "/bin/sh".as_ref()
            },
        );
        cmd.env("PATH", "/usr/bin:/bin");
        cmd.env("ENV", "/dev/null");
        cmd.env("GWAE_NO_UPDATE_CHECK", "1");
        cmd.env("GWAE_LOG", "off");
        cmd.env("GWAE_NO_NATIVE_MODIFIERS", "1");
        cmd.arg("run");
        cmd.arg("/bin/sh hud-helper.sh");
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
            screen: Vt100Grid::new(Size { rows: 30, cols }),
            dir,
        }
    }

    fn send(&mut self, bytes: &[u8]) {
        self.writer.write_all(bytes).expect("write keys");
        self.writer.flush().expect("flush");
    }

    fn drain(&mut self) -> String {
        let mut out = Vec::new();
        let mut idle = 0;
        let deadline = std::time::Instant::now() + Duration::from_secs(15);
        while std::time::Instant::now() < deadline {
            match self.rx.recv_timeout(Duration::from_millis(200)) {
                Ok(b) => {
                    self.screen.feed(&b);
                    out.extend_from_slice(&b);
                    idle = 0;
                }
                Err(_) => {
                    idle += 1;
                    if idle >= 3 {
                        break;
                    }
                }
            }
        }
        String::from_utf8_lossy(&out).into_owned()
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

fn screen(s: &Session) -> Vec<String> {
    (0..30)
        .map(|y| (0..140).map(|x| s.screen.cell(x, y).ch).collect())
        .collect()
}

#[test]
fn an_empty_strip_opens_the_spawn_dir_picker_and_enter_spawns_into_it() {
    let mut s = Session::start("");
    std::thread::sleep(Duration::from_millis(800));
    let _ = s.drain();
    std::fs::create_dir_all(s.dir.join("aprojects")).expect("subdir");
    s.send(b"\x1bj");
    std::thread::sleep(Duration::from_millis(400));
    let _ = s.drain();
    let shown = screen(&s);
    assert!(
        shown.iter().any(|r| r.contains("\u{258f}")),
        "empty strip shows the spawn dir picker, got {shown:#?}"
    );
    s.send(b"aprojects\r");
    std::thread::sleep(Duration::from_millis(800));
    let _ = s.drain();
    let shown = screen(&s);
    assert!(
        !shown.iter().any(|r| r.contains("\u{258f}")),
        "enter closes the picker, got {shown:#?}"
    );
    assert!(
        shown.iter().any(|r| r.contains('╭')),
        "a pane was spawned into the strip, got {shown:#?}"
    );
}

#[test]
fn escape_dismisses_the_strip_picker_and_option_k_leaves_the_strip() {
    let mut s = Session::start("");
    std::thread::sleep(Duration::from_millis(800));
    let _ = s.drain();
    s.send(b"\x1bj");
    std::thread::sleep(Duration::from_millis(400));
    let _ = s.drain();
    s.send(b"\x1b");
    std::thread::sleep(Duration::from_millis(400));
    let _ = s.drain();
    let shown = screen(&s);
    assert!(
        !shown.iter().any(|r| r.contains("\u{258f}")),
        "esc dismisses the picker for this strip, got {shown:#?}"
    );
    assert!(
        !shown.iter().any(|r| r.contains('╭')),
        "an empty strip has no pane frame, got {shown:#?}"
    );
    s.send(b"\x1bk");
    std::thread::sleep(Duration::from_millis(400));
    let _ = s.drain();
    s.send(b"\x1bj");
    std::thread::sleep(Duration::from_millis(400));
    let _ = s.drain();
    let shown = screen(&s);
    assert!(
        shown.iter().any(|r| r.contains("\u{258f}")),
        "re-entering the strip opens the picker again, got {shown:#?}"
    );
}

#[test]
fn option_j_on_the_last_empty_strip_keeps_the_picker() {
    let mut s = Session::start("");
    std::thread::sleep(Duration::from_millis(800));
    let _ = s.drain();
    s.send(b"\x1bj");
    std::thread::sleep(Duration::from_millis(400));
    let _ = s.drain();
    s.send(b"\x1bj");
    std::thread::sleep(Duration::from_millis(400));
    let _ = s.drain();
    let shown = screen(&s);
    assert!(
        shown.iter().any(|r| r.contains("\u{258f}")),
        "option j past the empty strip is ignored, got {shown:#?}"
    );
}

#[test]
fn option_h_and_l_on_an_empty_strip_keep_the_picker() {
    let mut s = Session::start("");
    std::thread::sleep(Duration::from_millis(800));
    let _ = s.drain();
    s.send(b"\x1bj");
    std::thread::sleep(Duration::from_millis(400));
    let _ = s.drain();
    for key in [b"\x1bh", b"\x1bl"] {
        s.send(key);
        std::thread::sleep(Duration::from_millis(400));
        let _ = s.drain();
        let shown = screen(&s);
        assert!(
            shown.iter().any(|r| r.contains("\u{258f}")),
            "{key:?} on an empty strip is ignored, got {shown:#?}"
        );
    }
}

#[test]
fn kitty_escape_dismisses_the_strip_picker() {
    let mut s = Session::start("");
    std::thread::sleep(Duration::from_millis(800));
    let _ = s.drain();
    s.send(b"\x1b[106;3u");
    std::thread::sleep(Duration::from_millis(400));
    let _ = s.drain();
    assert!(
        screen(&s).iter().any(|r| r.contains("\u{258f}")),
        "picker opens"
    );
    s.send(b"\x1b[27u");
    std::thread::sleep(Duration::from_millis(400));
    let _ = s.drain();
    let shown = screen(&s);
    assert!(
        !shown.iter().any(|r| r.contains("\u{258f}")),
        "kitty esc dismisses the picker, got {shown:#?}"
    );
}

#[test]
fn escape_dismisses_a_manually_reopened_strip_picker() {
    let mut s = Session::start("");
    std::thread::sleep(Duration::from_millis(800));
    let _ = s.drain();
    s.send(b"\x1bj");
    std::thread::sleep(Duration::from_millis(400));
    let _ = s.drain();
    s.send(b"\x1b");
    std::thread::sleep(Duration::from_millis(400));
    let _ = s.drain();
    s.send(b"\x1bd");
    std::thread::sleep(Duration::from_millis(400));
    let _ = s.drain();
    assert!(
        screen(&s).iter().any(|r| r.contains("\u{258f}")),
        "picker reopened"
    );
    s.send(b"\x1b");
    std::thread::sleep(Duration::from_millis(400));
    let _ = s.drain();
    let shown = screen(&s);
    assert!(
        !shown.iter().any(|r| r.contains("\u{258f}")),
        "esc dismisses the manually opened picker, got {shown:#?}"
    );
}

#[test]
fn option_k_leaves_the_strip_while_the_picker_is_open() {
    let mut s = Session::start("");
    std::thread::sleep(Duration::from_millis(800));
    let _ = s.drain();
    for (down, up) in [
        (&b"\x1bj"[..], &b"\x1bk"[..]),
        (b"\x1b[106;3u", b"\x1b[107;3u"),
    ] {
        s.send(down);
        std::thread::sleep(Duration::from_millis(400));
        let _ = s.drain();
        assert!(
            screen(&s).iter().any(|r| r.contains("\u{258f}")),
            "picker opens"
        );
        s.send(up);
        std::thread::sleep(Duration::from_millis(400));
        let _ = s.drain();
        let shown = screen(&s);
        assert!(
            !shown.iter().any(|r| r.contains("\u{258f}")),
            "option k leaves the empty strip, got {shown:#?}"
        );
    }
}

fn flat(s: &Session) -> String {
    screen(s)
        .iter()
        .flat_map(|r| r.split('│').map(str::trim_end).collect::<Vec<_>>())
        .collect()
}

fn wait_for(s: &mut Session, needle: &str) -> bool {
    for _ in 0..30 {
        std::thread::sleep(Duration::from_millis(200));
        let _ = s.drain();
        if flat(s).contains(needle) {
            return true;
        }
    }
    false
}

#[test]
fn an_empty_strip_runs_the_configured_command_and_spawns_the_agent_where_it_quits() {
    let mut s = Session::start(
        "agent = \"echo AGENT_AT_$PWD\"\n[empty_strip]\ncommand = \"sh -c 'sleep 1; mkdir -p picked; cd picked; pwd > $GWAE_CWD_FILE'\"\n",
    );
    std::thread::sleep(Duration::from_millis(800));
    let _ = s.drain();
    s.send(b"\x1bj");
    std::thread::sleep(Duration::from_millis(500));
    let _ = s.drain();
    assert!(
        !screen(&s).iter().any(|r| r.contains("\u{258f}")),
        "the configured command replaces the built-in picker"
    );
    assert!(
        wait_for(&mut s, "/picked"),
        "agent spawned in the chosen dir, got {:#?}",
        screen(&s)
    );
    assert!(flat(&s).contains("AGENT_AT_"));
}

#[test]
fn a_chosen_file_runs_then_in_its_directory() {
    let mut s = Session::start(
        "[empty_strip]\ncommand = \"sh -c 'mkdir -p deep; touch deep/notes.txt; echo $PWD/deep/notes.txt > $GWAE_CHOOSER_FILE'\"\nthen = \"echo THEN_IN_$PWD:$GWAE_PICKED\"\n",
    );
    std::thread::sleep(Duration::from_millis(800));
    let _ = s.drain();
    s.send(b"\x1bj");
    assert!(
        wait_for(&mut s, "notes.txt"),
        "then runs in the file's dir with GWAE_PICKED, got {:#?}",
        screen(&s)
    );
    let joined = flat(&s);
    assert!(joined.contains("/deep:/"), "cwd is the file's parent: {joined}");
}

#[test]
fn quitting_the_command_without_a_choice_deletes_the_strip_and_lands_on_the_one_above() {
    let mut s = Session::start_with_helper(
        "[empty_strip]\ncommand = \"sh -c 'echo STRIP_CMD; sleep 1'\"\n",
        "#!/bin/sh\necho UPPER_STRIP\nexec sleep 60\n",
        140,
        false,
    );
    std::thread::sleep(Duration::from_millis(800));
    let _ = s.drain();
    s.send(b"\x1bj");
    std::thread::sleep(Duration::from_millis(2500));
    let _ = s.drain();
    let shown = screen(&s);
    assert!(!shown.iter().any(|r| r.contains("\u{258f}")), "no picker, got {shown:#?}");
    assert!(!flat(&s).contains("STRIP_CMD"), "the command pane is gone, got {shown:#?}");
    assert!(flat(&s).contains("UPPER_STRIP"), "focus resolves to the strip above, got {shown:#?}");
    std::thread::sleep(Duration::from_millis(1500));
    let _ = s.drain();
    assert!(
        !flat(&s).contains("STRIP_CMD"),
        "the command does not reopen, got {:#?}",
        screen(&s)
    );
}
