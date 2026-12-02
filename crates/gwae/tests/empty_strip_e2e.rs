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

fn picker_open(s: &Session) -> bool {
    screen(s)
        .iter()
        .any(|r| r.contains("space to search") || r.contains('\u{258f}'))
}

#[test]
fn an_empty_strip_opens_the_lucky_dir_picker_and_escape_dismisses_it() {
    let mut s = Session::start("");
    std::thread::sleep(Duration::from_millis(800));
    let _ = s.drain();
    s.send(b"\x1bj");
    std::thread::sleep(Duration::from_millis(600));
    let _ = s.drain();
    assert!(
        picker_open(&s),
        "an empty strip shows the spawn dir picker, got {:#?}",
        screen(&s)
    );
    s.send(b" ");
    std::thread::sleep(Duration::from_millis(300));
    let _ = s.drain();
    assert!(
        screen(&s).iter().any(|r| r.contains(" \u{258f}")),
        "slash starts typing, got {:#?}",
        screen(&s)
    );
    s.send(b"\x1b");
    std::thread::sleep(Duration::from_millis(300));
    let _ = s.drain();
    assert!(
        screen(&s).iter().any(|r| r.contains("space to search")),
        "esc stops typing but keeps the picker, got {:#?}",
        screen(&s)
    );
    s.send(b"\x1b");
    std::thread::sleep(Duration::from_millis(400));
    let _ = s.drain();
    let shown = screen(&s);
    assert!(
        !picker_open(&s) && !shown.iter().any(|r| r.contains('\u{256d}')),
        "a second esc dismisses the picker and leaves the strip empty, got {shown:#?}"
    );
    s.send(b"\x1bk");
    std::thread::sleep(Duration::from_millis(400));
    let _ = s.drain();
    assert!(
        screen(&s).iter().any(|r| r.contains('\u{256d}')),
        "option k leaves the strip"
    );
}

#[test]
fn option_k_traverses_strips_instead_of_moving_the_picker_selection() {
    let mut s = Session::start("");
    std::thread::sleep(Duration::from_millis(800));
    let _ = s.drain();
    s.send(b"\x1bj");
    std::thread::sleep(Duration::from_millis(500));
    let _ = s.drain();
    s.send(b"jk");
    std::thread::sleep(Duration::from_millis(300));
    let _ = s.drain();
    assert!(picker_open(&s), "plain j and k stay in the picker");
    s.send(b"\x1bk");
    std::thread::sleep(Duration::from_millis(500));
    let _ = s.drain();
    assert!(
        !picker_open(&s) && screen(&s).iter().any(|r| r.contains('\u{256d}')),
        "option k goes back to the first strip, got {:#?}",
        screen(&s)
    );
}

#[test]
fn enter_in_the_lucky_picker_runs_the_explorer_in_the_picked_dir_in_that_strip() {
    let mut s =
        Session::start("[empty_strip]\ncommand = \"sh -c 'echo STRIP_AT_$PWD; sleep 30'\"\n");
    std::fs::create_dir_all(s.dir.join("aprojects/deeper")).expect("subdir");
    std::thread::sleep(Duration::from_millis(800));
    let _ = s.drain();
    s.send(b"\x1bj");
    std::thread::sleep(Duration::from_millis(500));
    let _ = s.drain();
    s.send(b" aprojects\r");
    assert!(
        wait_for(&mut s, "STRIP_AT_"),
        "enter runs the explorer right away, got {:#?}",
        screen(&s)
    );
    let shown = screen(&s);
    assert!(
        flat(&s).contains("/aprojects") && !flat(&s).contains("/deeper"),
        "the explorer starts in the picked dir without drilling into subdirs, got {shown:#?}"
    );
    assert!(!picker_open(&s), "enter closes the picker, got {shown:#?}");
    assert!(
        !shown[0].contains('\u{252c}'),
        "the explorer lands in the empty strip, not beside the first pane, got {:?}",
        shown[0]
    );
}

#[test]
fn option_d_runs_the_command_in_the_current_strip_and_spawns_there() {
    let mut s = Session::start(
        "agent = \"echo AGENT_AT_$PWD\"\n[empty_strip]\ncommand = \"sh -c 'sleep 1; mkdir -p chosen; touch chosen/f; echo $PWD/chosen/f > $GWAE_CHOOSER_FILE'\"\n",
    );
    std::thread::sleep(Duration::from_millis(800));
    let _ = s.drain();
    s.send(b"\x1bd");
    std::thread::sleep(Duration::from_millis(400));
    let _ = s.drain();
    let top = screen(&s)[0].trim_end().to_string();
    assert!(
        top.contains('┬') && top.chars().count() < 100,
        "option d opens the explorer as a default-width column beside focus, got {top:?}"
    );
    assert!(
        wait_for(&mut s, "/chosen"),
        "option d picks and spawns the agent in the chosen dir, got {:#?}",
        screen(&s)
    );
    assert!(flat(&s).contains("AGENT_AT_"));
    let top = screen(&s)[0].clone();
    assert!(
        top.contains('┬'),
        "the agent joins the current strip next to the existing pane, got {top:?}"
    );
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
fn option_d_in_an_empty_strip_runs_the_command_and_spawns_the_agent_where_it_quits() {
    let mut s = Session::start(
        "agent = \"echo AGENT_AT_$PWD\"\n[empty_strip]\ncommand = \"sh -c 'sleep 1; mkdir -p picked; cd picked; pwd > $GWAE_CWD_FILE'\"\n",
    );
    std::thread::sleep(Duration::from_millis(800));
    let _ = s.drain();
    s.send(b"\x1bj");
    std::thread::sleep(Duration::from_millis(500));
    let _ = s.drain();
    assert!(
        !flat(&s).contains("/picked"),
        "an empty strip no longer runs the command on its own"
    );
    s.send(b"\x1bd");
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
    s.send(b"\x1bd");
    assert!(
        wait_for(&mut s, "notes.txt"),
        "then runs in the file's dir with GWAE_PICKED, got {:#?}",
        screen(&s)
    );
    let joined = flat(&s);
    assert!(
        joined.contains("/deep:/"),
        "cwd is the file's parent: {joined}"
    );
}
