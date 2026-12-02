#![cfg(unix)]

use portable_pty::{native_pty_system, CommandBuilder, PtySize};
use std::io::Read;
use std::sync::atomic::{AtomicUsize, Ordering as AtomicOrdering};
use std::sync::mpsc::channel;
use std::time::Duration;

fn frame_count(out: &[u8]) -> usize {
    out.windows(8).filter(|w| *w == b"\x1b[?2026h").count()
}

fn paint_with_config(config_body: &str) -> String {
    paint_with_config_raw(&format!("{config_body}\n"))
}

fn paint_with_config_raw(config_body: &str) -> String {
    static NEXT_ID: AtomicUsize = AtomicUsize::new(0);
    let dir = std::env::temp_dir().join(format!(
        "gwae-theme-e2e-{}-{}",
        std::process::id(),
        NEXT_ID.fetch_add(1, AtomicOrdering::Relaxed)
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("gwae")).expect("temp config dir");
    std::fs::write(dir.join("gwae/gwae.toml"), config_body).expect("write config");

    let pty = native_pty_system();
    let pair = pty
        .openpty(PtySize {
            rows: 24,
            cols: 100,
            pixel_width: 0,
            pixel_height: 0,
        })
        .expect("openpty");
    let mut cmd = CommandBuilder::new(env!("CARGO_BIN_EXE_gwae"));
    cmd.env("XDG_CONFIG_HOME", &dir);
    cmd.env("TERM", "xterm-256color");
    cmd.arg("run");
    cmd.arg("sleep 30");
    cmd.env("GWAE_NO_CONTROL", "1");
    let mut child = pair.slave.spawn_command(cmd).expect("spawn gwae");
    drop(pair.slave);

    let mut reader = pair.master.try_clone_reader().expect("reader");
    let (tx, rx) = channel::<Vec<u8>>();
    std::thread::spawn(move || {
        let mut buf = [0u8; 8192];
        loop {
            match reader.read(&mut buf) {
                Ok(0) | Err(_) => break,
                Ok(n) => {
                    if tx.send(buf[..n].to_vec()).is_err() {
                        break;
                    }
                }
            }
        }
    });

    let mut out = Vec::new();
    let mut idle = 0;
    let deadline = std::time::Instant::now() + Duration::from_secs(30);
    while std::time::Instant::now() < deadline {
        if frame_count(&out) >= 1 && idle >= 4 {
            break;
        }
        match rx.recv_timeout(Duration::from_millis(200)) {
            Ok(b) => {
                out.extend_from_slice(&b);
                idle = 0;
            }
            Err(_) => idle += 1,
        }
    }
    let _ = child.kill();
    let _ = child.wait();
    drop(pair.master);
    let _ = std::fs::remove_dir_all(&dir);
    assert!(
        frame_count(&out) >= 1,
        "gwae never repainted after the resize; captured {} bytes",
        out.len()
    );
    String::from_utf8_lossy(&out).into_owned()
}

fn fg_seq(r: u8, g: u8, b: u8) -> String {
    format!("38;2;{r};{g};{b}")
}

fn bg_seq(r: u8, g: u8, b: u8) -> String {
    format!("48;2;{r};{g};{b}")
}

fn fgs_in(painted: &str) -> Vec<String> {
    let mut v: Vec<String> = painted
        .split("38;2;")
        .skip(1)
        .filter_map(|t| t.split('m').next().map(|s| s.to_string()))
        .collect();
    v.sort();
    v.dedup();
    v
}

fn assert_retro_chrome(painted: &str, ctx: &str) {
    assert!(
        painted.contains(&fg_seq(0xff, 0xff, 0xff)),
        "{ctx} must paint the retro white focus accent; saw {fgs:?}",
        fgs = fgs_in(painted),
    );
    assert!(
        painted.contains("\x1b[1m"),
        "{ctx} must paint the focus ring bold; capture has no SGR bold",
    );
    assert!(
        painted.contains(&fg_seq(0x3f, 0x3f, 0x3f)),
        "{ctx} must paint dim gray unfocused chrome; saw {fgs:?}",
        fgs = fgs_in(painted),
    );
    assert!(
        painted.contains(&bg_seq(0x00, 0x00, 0x00)),
        "{ctx} must paint true-black panel backgrounds",
    );
    assert!(
        !painted.contains("38;5;6"),
        "{ctx} must not inherit the terminal cyan for focus; saw {fgs:?}",
        fgs = fgs_in(painted),
    );
}

#[test]
fn default_config_paints_retro_chrome() {
    let painted = paint_with_config("");
    assert_retro_chrome(&painted, "a default run");
}

#[test]
fn theme_overrides_repaint_only_the_named_keys() {
    let painted = paint_with_config("[theme]\naccent = \"#ff00ff\"\ntext = \"#00ff00\"\n");
    assert!(
        painted.contains(&fg_seq(0xff, 0x00, 0xff)),
        "the accent override must reach the wire; saw {fgs:?}",
        fgs = fgs_in(&painted),
    );
    assert!(
        !painted.contains(&fg_seq(0xff, 0xff, 0xff)),
        "retro white must be gone once overridden; saw {fgs:?}",
        fgs = fgs_in(&painted),
    );
    assert!(
        painted.contains(&bg_seq(0x00, 0x00, 0x00)),
        "unrelated keys keep the retro default",
    );
}

#[test]
fn retired_preset_names_still_start_on_retro() {
    for config in [
        "theme = \"nord\"\n",
        "[theme]\npreset = \"nord\"\n",
        "focus_color = \"#040506\"\n",
    ] {
        let painted = paint_with_config(config);
        assert_retro_chrome(&painted, &format!("config {config:?}"));
    }
}

#[test]
fn an_unparseable_config_still_starts_on_retro() {
    let painted = paint_with_config_raw("this is not valid toml <<<\n");
    assert_retro_chrome(&painted, "a broken config");
}
