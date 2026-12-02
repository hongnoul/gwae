#![cfg(unix)]

use portable_pty::{native_pty_system, CommandBuilder, PtySize};
use std::io::Read;
use std::time::{Duration, Instant};

fn cpu_seconds(pid: u32) -> Option<f64> {
    let out = std::process::Command::new("ps")
        .args(["-o", "time=", "-p", &pid.to_string()])
        .output()
        .ok()?;
    let s = String::from_utf8_lossy(&out.stdout).trim().to_string();
    if s.is_empty() {
        return None;
    }
    let s = s.rsplit('-').next().unwrap_or(&s);
    let mut secs = 0.0;
    for (i, part) in s.rsplit(':').enumerate() {
        let v: f64 = part.parse().ok()?;
        secs += v * 60f64.powi(i as i32);
    }
    Some(secs)
}

struct Idle {
    child: Box<dyn portable_pty::Child + Send + Sync>,
    _master: Box<dyn portable_pty::MasterPty + Send>,
    dir: std::path::PathBuf,
}

impl Idle {
    fn start() -> Idle {
        let dir = std::env::temp_dir().join(format!("gwae-idle-cpu-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("gwae")).expect("temp config dir");
        std::fs::write(dir.join("gwae/gwae.toml"), "input_poll_ms = 1\n").expect("write config");

        let pair = native_pty_system()
            .openpty(PtySize {
                rows: 50,
                cols: 200,
                pixel_width: 0,
                pixel_height: 0,
            })
            .expect("openpty");
        let mut cmd = CommandBuilder::new(env!("CARGO_BIN_EXE_gwae"));
        cmd.env("XDG_CONFIG_HOME", &dir);
        cmd.env("TERM", "xterm-256color");
        cmd.arg("run");
        cmd.arg("sleep 120");
        cmd.env("GWAE_NO_CONTROL", "1");
        let child = pair.slave.spawn_command(cmd).expect("spawn gwae");
        drop(pair.slave);

        let mut reader = pair.master.try_clone_reader().expect("reader");
        std::thread::spawn(move || {
            let mut buf = [0u8; 8192];
            while let Ok(n) = reader.read(&mut buf) {
                if n == 0 {
                    break;
                }
            }
        });

        Idle {
            child,
            _master: pair.master,
            dir,
        }
    }

    fn pid(&self) -> u32 {
        self.child.process_id().expect("child pid")
    }
}

impl Drop for Idle {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

#[test]
fn an_untouched_session_barely_uses_the_cpu() {
    let s = Idle::start();
    let pid = s.pid();

    std::thread::sleep(Duration::from_secs(3));

    let Some(start) = cpu_seconds(pid) else {
        return;
    };
    let t0 = Instant::now();
    std::thread::sleep(Duration::from_secs(5));
    let end = cpu_seconds(pid).expect("gwae still running after the idle window");
    let wall = t0.elapsed().as_secs_f64();

    let used = end - start;
    let pct = used / wall * 100.0;
    assert!(
        pct < 1.5,
        "idle gwae burned {pct:.2}% of a core ({used:.2}s CPU over {wall:.2}s wall); \
         it should be near zero when nothing on screen is changing"
    );
}
