#![cfg(unix)]

use portable_pty::{native_pty_system, CommandBuilder, PtySize};
use std::io::{Read, Write};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{channel, Receiver};
use std::time::{Duration, Instant};

struct Sandbox {
    dir: std::path::PathBuf,
    bin: std::path::PathBuf,
}

impl Sandbox {
    fn new(agents: &[&str]) -> Sandbox {
        static NEXT_ID: AtomicUsize = AtomicUsize::new(0);
        let dir = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!(
            "gwae-agent-e2e-{}-{}",
            std::process::id(),
            NEXT_ID.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = std::fs::remove_dir_all(&dir);
        let bin = dir.join("bin");
        std::fs::create_dir_all(&bin).expect("bin dir");
        std::fs::create_dir_all(dir.join("gwae")).expect("config dir");
        for a in agents {
            let p = bin.join(a);
            std::fs::write(
                &p,
                format!("#!/bin/sh\necho AGENT-RAN:{a}\nexec sleep 60\n"),
            )
            .expect("stub");
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o755))
                    .expect("chmod stub");
            }
        }
        Sandbox { dir, bin }
    }

    fn config_path(&self) -> std::path::PathBuf {
        self.dir.join("gwae/gwae.toml")
    }

    fn write_config(&self, body: &str) {
        std::fs::write(self.config_path(), body).expect("write config");
    }

    fn read_config(&self) -> String {
        std::fs::read_to_string(self.config_path()).unwrap_or_default()
    }

    fn spawn_tui(&self) -> Pty {
        self.spawn_with(&["run", "sleep 60"])
    }

    fn spawn_tui_bare(&self) -> Pty {
        self.spawn_with(&["run"])
    }

    fn spawn(&self, args: &[&str]) -> Pty {
        let mut v = vec!["agent"];
        v.extend_from_slice(args);
        self.spawn_with(&v)
    }

    fn spawn_with(&self, args: &[&str]) -> Pty {
        let pair = native_pty_system()
            .openpty(PtySize {
                rows: 24,
                cols: 100,
                pixel_width: 0,
                pixel_height: 0,
            })
            .expect("openpty");
        let mut cmd = CommandBuilder::new(env!("CARGO_BIN_EXE_gwae"));
        cmd.env("XDG_CONFIG_HOME", &self.dir);
        cmd.env("XDG_STATE_HOME", self.dir.join("state"));
        cmd.env("TERM", "xterm-256color");
        cmd.env("PATH", format!("{}:/bin:/usr/bin", self.bin.display()));
        cmd.env("SHELL", "/bin/sh");
        for a in args {
            cmd.arg(a);
        }
        cmd.env("GWAE_NO_CONTROL", "1");
        let child = pair.slave.spawn_command(cmd).expect("spawn agent");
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
        Pty {
            rx,
            writer,
            child,
            _master: pair.master,
        }
    }
}

impl Drop for Sandbox {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

struct Pty {
    rx: Receiver<Vec<u8>>,
    writer: Box<dyn Write + Send>,
    child: Box<dyn portable_pty::Child + Send + Sync>,
    _master: Box<dyn portable_pty::MasterPty + Send>,
}

impl Pty {
    fn wait_for(&self, needle: &str) -> String {
        let mut out = String::new();
        let deadline = Instant::now() + Duration::from_secs(20);
        while Instant::now() < deadline {
            if out.contains(needle) {
                return out;
            }
            match self.rx.recv_timeout(Duration::from_millis(250)) {
                Ok(b) => out.push_str(&String::from_utf8_lossy(&b)),
                Err(_) => continue,
            }
        }
        assert!(out.contains(needle), "never saw {needle:?} in:\n{out}");
        out
    }

    fn wait_for_all(&self, needles: &[&str]) -> String {
        let mut out = String::new();
        let deadline = Instant::now() + Duration::from_secs(20);
        while Instant::now() < deadline {
            if needles.iter().all(|n| out.contains(n)) {
                return out;
            }
            match self.rx.recv_timeout(Duration::from_millis(250)) {
                Ok(b) => out.push_str(&String::from_utf8_lossy(&b)),
                Err(_) => continue,
            }
        }
        let missing: Vec<&&str> = needles.iter().filter(|n| !out.contains(**n)).collect();
        panic!("never saw {missing:?} in:\n{out}");
    }

    fn collect_until_poking(
        &mut self,
        timeout: Duration,
        poke: &str,
        done: impl Fn(&str) -> bool,
    ) -> String {
        let mut out = String::new();
        let deadline = Instant::now() + timeout;
        let mut next_poke = Instant::now();
        while Instant::now() < deadline {
            if done(&out) {
                return out;
            }
            if Instant::now() >= next_poke {
                self.send(poke);
                next_poke = Instant::now() + Duration::from_millis(900);
            }
            if let Ok(b) = self.rx.recv_timeout(Duration::from_millis(200)) {
                out.push_str(&String::from_utf8_lossy(&b));
            }
        }
        assert!(done(&out), "condition never met in:\n{out}");
        out
    }

    fn collect_until(&self, timeout: Duration, done: impl Fn(&str) -> bool) -> String {
        let mut out = String::new();
        let deadline = Instant::now() + timeout;
        while Instant::now() < deadline {
            if done(&out) {
                return out;
            }
            if let Ok(b) = self.rx.recv_timeout(Duration::from_millis(250)) {
                out.push_str(&String::from_utf8_lossy(&b));
            }
        }
        assert!(done(&out), "condition never met in:\n{out}");
        out
    }

    fn send(&mut self, s: &str) {
        self.writer.write_all(s.as_bytes()).expect("write");
        self.writer.flush().expect("flush");
    }

    fn kill(mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn screen_text(raw: &str) -> String {
    let mut out = String::new();
    let mut chars = raw.chars();
    while let Some(c) = chars.next() {
        if c == '\x1b' {
            match chars.next() {
                Some('[') => {
                    for c in chars.by_ref() {
                        if c.is_ascii_alphabetic() || c == '~' {
                            break;
                        }
                    }
                }
                Some(']') => {
                    for c in chars.by_ref() {
                        if c == '\x07' || c == '\\' {
                            break;
                        }
                    }
                }
                _ => {}
            }
        } else {
            out.push(c);
        }
    }
    out.split_whitespace().collect::<Vec<_>>().join(" ")
}

#[test]
fn the_prompt_saves_the_agent_key_keeps_comments_and_runs_it() {
    let sb = Sandbox::new(&["zz"]);
    sb.write_config("# keep me\nstartup_panes = 2\n\n[minimap]\nmax_rows = 4\n");
    let mut p = sb.spawn(&[]);
    p.wait_for("Command for");
    p.send("zz\n");
    p.wait_for_all(&["saved to", "AGENT-RAN:zz"]);
    let cfg = sb.read_config();
    assert!(cfg.starts_with("# keep me\n"), "{cfg}");
    let v: toml::Value = toml::from_str(&cfg).expect("still valid toml");
    assert_eq!(v["agent"].as_str(), Some("zz"));
    assert_eq!(v["minimap"]["max_rows"].as_integer(), Some(4));
    assert!(v["minimap"].get("agent").is_none(), "{cfg}");
    p.kill();
}

#[test]
fn an_empty_answer_writes_nothing_and_exits() {
    let sb = Sandbox::new(&[]);
    sb.write_config("startup_panes = 1\n");
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_gwae"))
        .arg("agent")
        .env("XDG_CONFIG_HOME", &sb.dir)
        .env("PATH", format!("{}:/bin:/usr/bin", sb.bin.display()))
        .env("SHELL", "/bin/sh")
        .stdin(std::process::Stdio::null())
        .output()
        .expect("run gwae agent");
    assert!(out.status.success(), "status: {:?}", out.status);
    assert_eq!(sb.read_config(), "startup_panes = 1\n");
}

#[test]
fn spawn_agent_types_the_configured_agent_into_a_shell() {
    let sb = Sandbox::new(&["xx"]);
    sb.write_config("agent = \"xx\"\n");
    let mut p = sb.spawn_tui();
    std::thread::sleep(Duration::from_millis(700));
    p.send("\x1b;");
    p.collect_until(Duration::from_secs(10), |raw| {
        screen_text(raw).contains("AGENT-RAN:xx")
    });
    p.kill();
}

#[test]
fn spawn_agent_with_no_agent_key_types_the_prompt() {
    let sb = Sandbox::new(&[]);
    sb.write_config("startup_panes = 1\n");
    let mut p = sb.spawn_tui();
    std::thread::sleep(Duration::from_millis(700));
    p.send("\x1b;");
    p.collect_until(Duration::from_secs(10), |raw| {
        screen_text(raw).contains("Command for")
    });
    p.kill();
}

#[test]
fn an_explicit_run_command_still_wins_in_the_first_pane() {
    let sb = Sandbox::new(&["claude"]);
    sb.write_config("agent = \"claude\"\n");
    let mut p = sb.spawn_with(&["run", "sh"]);
    std::thread::sleep(Duration::from_millis(700));
    p.send("echo SHELL-IS-ALIVE\n");
    let seen = p.collect_until(Duration::from_secs(15), |raw| {
        screen_text(raw).contains("SHELL-IS-ALIVE")
    });
    assert!(!screen_text(&seen).contains("AGENT-RAN"), "{seen}");
    p.kill();
}

#[test]
fn an_agent_pane_is_a_shell_that_outlives_its_harness() {
    let sb = Sandbox::new(&[]);
    let quick = sb.bin.join("quick-agent");
    std::fs::write(&quick, "#!/bin/sh\necho QUICK-RAN\nexit 0\n").expect("stub");
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&quick, std::fs::Permissions::from_mode(0o755)).expect("chmod");
    }
    sb.write_config("agent = \"quick-agent\"\n");
    let mut p = sb.spawn_tui();
    std::thread::sleep(Duration::from_millis(700));
    p.send("\x1b;");
    p.collect_until(Duration::from_secs(15), |raw| {
        screen_text(raw).contains("QUICK-RAN")
    });
    p.send("echo SHELL-ALIVE-$((40+2))\n");
    p.collect_until(Duration::from_secs(15), |raw| {
        screen_text(raw).contains("SHELL-ALIVE-42")
    });
    p.kill();
}

#[test]
fn the_first_pane_is_a_plain_shell_even_with_an_agent_set() {
    let sb = Sandbox::new(&["claude"]);
    sb.write_config("agent = \"claude\"\n");
    let mut p = sb.spawn_tui_bare();
    std::thread::sleep(Duration::from_millis(1500));
    p.send("echo FIRST-IS-SHELL\n");
    let seen = p.collect_until_poking(Duration::from_secs(15), "\x1b/", |raw| {
        screen_text(raw).contains("FIRST-IS-SHELL")
    });
    assert!(!screen_text(&seen).contains("AGENT-RAN"), "{seen}");
    p.kill();
}
