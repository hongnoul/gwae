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
        Self::start_with_helper(
            config,
            "#!/bin/sh\nprintf '\\033]0;watchdog\\007'\nexec sleep 60\n",
            140,
            false,
        )
    }

    fn start_with_helper(config: &str, helper: &str, cols: u16, all_panes: bool) -> Session {
        static NEXT_ID: AtomicUsize = AtomicUsize::new(0);
        let root = std::env::var_os("JCODE_SCRATCH_DIR")
            .map(std::path::PathBuf::from)
            .unwrap_or_else(std::env::temp_dir);
        let dir = root.join(format!(
            "gwae-hud-e2e-{}-{}",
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

    fn peek(&mut self, ms: u64) -> String {
        let mut out = Vec::new();
        let deadline = std::time::Instant::now() + Duration::from_millis(ms);
        while std::time::Instant::now() < deadline {
            if let Ok(b) = self.rx.recv_timeout(Duration::from_millis(20)) {
                self.screen.feed(&b);
                out.extend_from_slice(&b);
            }
        }
        String::from_utf8_lossy(&out).into_owned()
    }

    fn kill(self) {}
}

impl Drop for Session {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

fn alt(key: u8) -> Vec<u8> {
    vec![0x1b, key]
}
const ALT_ENTER: &[u8] = b"\x1b\r";

fn widen(s: &mut Session, n: usize) {
    for _ in 0..n {
        s.send(ALT_ENTER);
        std::thread::sleep(Duration::from_millis(150));
    }
    let _ = s.drain();
}

fn visible(raw: &str) -> String {
    let mut out = String::new();
    let mut chars = raw.chars().peekable();
    while let Some(c) = chars.next() {
        if c != '\u{1b}' {
            out.push(c);
            continue;
        }
        match chars.next() {
            Some('[') => {
                for c in chars.by_ref() {
                    if ('\u{40}'..='\u{7e}').contains(&c) {
                        break;
                    }
                }
            }
            Some(']') => {
                for c in chars.by_ref() {
                    if c == '\u{7}' || c == '\u{1b}' {
                        break;
                    }
                }
            }
            _ => {}
        }
    }
    out
}

const PLAIN_BG: gwae_term::CColor = gwae_term::CColor::Rgb(0x3f, 0x3f, 0x3f);
const RUNNING_BG: gwae_term::CColor = gwae_term::CColor::Rgb(0x00, 0x90, 0xff);
const IDLE_BG: gwae_term::CColor = gwae_term::CColor::Rgb(0xff, 0xb0, 0x00);
const FAILED_BG: gwae_term::CColor = gwae_term::CColor::Rgb(0xff, 0x00, 0x00);
const FOCUS_BG: gwae_term::CColor = gwae_term::CColor::Rgb(0xff, 0xff, 0xff);
const TILE_BGS: [gwae_term::CColor; 5] = [PLAIN_BG, RUNNING_BG, IDLE_BG, FAILED_BG, FOCUS_BG];

fn tiles_on(grid: &impl gwae_term::TermGrid, cols: u16) -> Vec<(u16, u16, gwae_term::CColor)> {
    let mut out = Vec::new();
    for y in 0..30u16 {
        let mut x = 1u16;
        while x < cols {
            let c = grid.cell(x, y);
            if c.ch == ' ' && TILE_BGS.contains(&c.style.bg) {
                let bg = c.style.bg;
                let start = x;
                while x < cols && grid.cell(x, y).ch == ' ' && grid.cell(x, y).style.bg == bg {
                    x += 1;
                }
                let run = x - start;
                for i in 0..run / 2 {
                    out.push((start + i * 2, y, bg));
                }
            } else {
                x += 1;
            }
        }
    }
    out
}

fn tiles(s: &Session) -> Vec<(u16, u16, gwae_term::CColor)> {
    tiles_on(&s.screen, 140)
}

fn panel_up(s: &Session) -> bool {
    !tiles(s).is_empty()
}

#[test]
fn holding_the_modifier_reveals_a_dashboard_that_names_its_panes() {
    let mut s = Session::start("");
    let _ = s.drain();
    widen(&mut s, 3);

    let shown = visible(&reveal_raw(&mut s));
    assert_eq!(tiles(&s).len(), 4, "one tile per pane; got:\n{shown:?}");
    for token in ["attention", "1-9", "hjkl"] {
        assert!(
            !shown.contains(token),
            "dashboard must not carry hints, found {token:?}:\n{shown:?}"
        );
    }
    std::thread::sleep(Duration::from_millis(400));
    let _ = s.drain();
    let after = s.screen.visible_text();
    assert!(
        !panel_up(&s),
        "the panel must not outlive the hold; got:\n{after:?}"
    );
    s.kill();
}

#[test]
fn a_lone_pane_still_reveals_its_dashboard() {
    let mut s = Session::start("startup_panes = 1\n");
    let _ = s.drain();

    let shown = visible(&reveal_raw(&mut s));
    assert!(
        panel_up(&s),
        "one pane still paints a dashboard; got:\n{shown:?}"
    );
    s.kill();
}

#[test]
fn option_digits_reach_the_pane_instead_of_jumping() {
    let mut s = Session::start("");
    let _ = s.drain();
    widen(&mut s, 3);

    let before = live_columns(&mut s);
    s.send(&alt(b'2'));
    let shown = visible(&s.peek(150));
    s.kill();
    assert!(
        !shown.contains("column 2"),
        "no jump toast for Option+2; got:\n{shown:?}"
    );
    assert_eq!(before.len(), 4, "four columns stay alive: {before:?}");
}

fn tile_addresses(s: &Session) -> Vec<usize> {
    (1..=tiles(s).len()).collect()
}

fn live_columns(s: &mut Session) -> Vec<usize> {
    let deadline = std::time::Instant::now() + Duration::from_secs(15);
    loop {
        s.send(&alt(b'h'));
        s.peek(150);
        let addrs = tile_addresses(s);
        if !addrs.is_empty() {
            return addrs;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "dashboard never revealed tiles: {}",
            s.screen.visible_text()
        );
    }
}

fn reveal_raw(s: &mut Session) -> String {
    reveal_raw_with(s, b'h')
}

fn reveal_raw_with(s: &mut Session, key: u8) -> String {
    let deadline = std::time::Instant::now() + Duration::from_secs(15);
    loop {
        s.send(&alt(key));
        let raw = s.peek(150);
        if panel_up(s) {
            return raw;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "dashboard never appeared; last got:\n{:?}",
            visible(&raw)
        );
    }
}

fn reveal_until(s: &mut Session, cond: impl Fn(&str) -> bool, what: &str) -> String {
    let deadline = std::time::Instant::now() + Duration::from_secs(15);
    loop {
        s.send(&alt(b'h'));
        s.peek(150);
        let text = s.screen.visible_text();
        if panel_up(s) && cond(&text) {
            return text;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "{what}; last got:\n{text:?}"
        );
    }
}

#[test]
fn dashboard_window_follows_focus_past_max_rows() {
    let mut s = Session::start("startup_panes = 1\n");
    let _ = s.drain();
    for _ in 0..7 {
        s.send(&alt(b'j'));
        std::thread::sleep(Duration::from_millis(200));
        s.send(ALT_ENTER);
        std::thread::sleep(Duration::from_millis(250));
    }
    let _ = s.drain();
    let bottom = reveal_until(
        &mut s,
        |t| t.contains("+2 strip"),
        "eight strips never counted",
    );
    assert!(
        bottom.contains('↑') && !bottom.contains('↓'),
        "bottom focus cuts above only; got:\n{bottom:?}"
    );
    for _ in 0..7 {
        s.send(&alt(b'k'));
        std::thread::sleep(Duration::from_millis(150));
    }
    let _ = s.drain();
    let top = reveal_until(&mut s, |t| t.contains("+2 strip"), "strips lost walking up");
    assert!(
        top.contains('↓') && !top.contains('↑'),
        "top focus cuts below only; got:\n{top:?}"
    );
    s.kill();
}

#[test]
fn held_kill_drops_queued_repeats_and_stops_at_the_last_pane() {
    const KILL_REPEAT: &[u8] = b"\x1b[113;3:2u";
    let mut s = Session::start("startup_panes = 4\n");
    let _ = s.drain();

    assert_eq!(
        live_columns(&mut s),
        vec![1, 2, 3, 4],
        "four panes start alive"
    );

    s.send(&alt(b'q'));
    s.send(&KILL_REPEAT.repeat(5));
    std::thread::sleep(Duration::from_millis(800));
    let _ = s.drain();
    assert_eq!(
        live_columns(&mut s),
        vec![1, 2, 3],
        "a press followed by a queued backlog of repeats kills exactly one pane"
    );

    for _ in 0..6 {
        s.send(KILL_REPEAT);
        std::thread::sleep(Duration::from_millis(60));
    }
    std::thread::sleep(Duration::from_millis(300));
    let _ = s.drain();
    assert_eq!(
        live_columns(&mut s),
        vec![1],
        "live held repeats keep closing panes but never quit through the last one"
    );
    s.kill();
}

#[test]
fn dashboard_has_no_footer() {
    let mut s = Session::start("");
    let _ = s.drain();
    widen(&mut s, 3);
    let shown = visible(&reveal_raw(&mut s));
    assert!(panel_up(&s), "dashboard still appears: {shown:?}");
    let t = tiles(&s);
    assert!(!t.is_empty(), "tiles remain: {shown:?}");
    let y = t.iter().map(|t| t.1).max().unwrap() + 1;
    let (x0, x1) = (t.first().unwrap().0, t.last().unwrap().0 + 2);
    let below: String = (x0..x1).map(|x| s.screen.cell(x, y).ch).collect();
    assert!(
        !below.chars().any(char::is_alphanumeric),
        "no footer under the tiles: {below:?}"
    );
    for token in ["attention", "1-9 col", "hjkl", "keys"] {
        assert!(
            !shown.contains(token),
            "no hint footer, found {token:?}: {shown:?}"
        );
    }
    s.kill();
}

#[test]
fn terminal_dashboard_addresses_use_native_colors_without_palette_queries() {
    use gwae_term::{CColor, Size, TermGrid, Vt100Grid};
    let mut s = Session::start("");
    let _ = s.drain();
    widen(&mut s, 3);
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(15);
    let raw = loop {
        s.send(&alt(b'h'));
        let raw = s.peek(150);
        let mut probe = Vt100Grid::new(Size {
            cols: 140,
            rows: 30,
        });
        probe.feed(raw.as_bytes());
        if tiles_on(&probe, 140).len() >= 2 {
            break raw;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "dashboard never painted a populated minimap row; last got:\n{:?}",
            visible(&raw)
        );
    };
    s.kill();
    for q in ["\x1b]10;?", "\x1b]11;?", "\x1b]4;"] {
        assert!(!raw.contains(q), "no palette query {q:?} may be emitted");
    }
    let mut grid = Vt100Grid::new(Size {
        cols: 140,
        rows: 30,
    });
    grid.feed(raw.as_bytes());
    let found = tiles_on(&grid, 140);
    assert!(
        found.len() >= 2,
        "must inspect real tiles, got {}",
        found.len()
    );
    let mut bold = 0;
    for (x, y, _) in found {
        let c = grid.cell(x, y);
        assert!(
            matches!(c.style.bg, CColor::Rgb(..)),
            "tile at ({x}, {y}) bg {:?}",
            c.style.bg
        );
        assert!(
            matches!(c.style.fg, CColor::Rgb(..)),
            "tile at ({x}, {y}) fg {:?}",
            c.style.fg
        );
        assert!(!c.style.underline, "no focus underline at ({x}, {y})");
        bold += usize::from(c.style.bold);
    }
    assert!(bold > 0, "the focused tile stays bold");
}
