//! End-to-end: reading back through a pane's scrollback.
//!
//! Three routes reach it, all asserted here against the shipped binary: the
//! long-standing `⌥+↑`/`⌥+↓` chords, the jcode-style `Ctrl+Shift+J`/`K`
//! three-line scroll, and the mouse wheel over the pane (which scrolls gwae's
//! history for a plain shell, exactly like jcode's transcript).
//!
//! It drives the real binary through a PTY and reconstructs the screen from
//! the frames it paints, because gwae repaints *incrementally*: the bytes
//! for one frame carry only the cells that changed, so asserting on the raw
//! stream would be asserting on a diff rather than on what a user sees.
//! Set `GWAE_E2E_BIN` to replay against a release or pre-fix executable.

// Unix-only end to end: every session here drives a real PTY running
// `sh` syntax (and asserts with unix tooling); Windows has neither.
#![cfg(unix)]

use gwae_term::{Size, TermGrid, Vt100Grid};
use portable_pty::{native_pty_system, CommandBuilder, PtySize};
use std::io::{Read, Write};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{channel, Receiver};
use std::time::{Duration, Instant};

const ROWS: u16 = 30;
const COLS: u16 = 100;

/// Alt+Up / Alt+Down as a terminal with a modifier-aware CSI sends them.
const ALT_UP: &[u8] = b"\x1b[1;3A";
const ALT_DOWN: &[u8] = b"\x1b[1;3B";

fn executable() -> std::ffi::OsString {
    let path =
        std::env::var_os("GWAE_E2E_BIN").unwrap_or_else(|| env!("CARGO_BIN_EXE_gwae").into());
    eprintln!("scroll acceptance executable: {path:?}");
    path
}

struct Session {
    rx: Receiver<Vec<u8>>,
    writer: Box<dyn Write + Send>,
    child: Box<dyn portable_pty::Child + Send + Sync>,
    _master: Box<dyn portable_pty::MasterPty + Send>,
    /// Stateful decoding preserves escape sequences and UTF-8 split across reads.
    screen: Vt100Grid,
}

impl Session {
    fn start() -> Session {
        static NEXT_ID: AtomicUsize = AtomicUsize::new(0);
        let dir = std::env::temp_dir().join(format!(
            "gwae-scrollback-e2e-{}-{}",
            std::process::id(),
            NEXT_ID.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("gwae")).expect("temp config dir");
        // One full-width column and no minimap, so the pane owns the screen
        // and the line numbers below are not competing with chrome.
        std::fs::write(
            dir.join("gwae/gwae.toml"),
            "onboarded = true\ndefault_column_width = \"full\"\n[minimap]\nshow = false\n",
        )
        .expect("write config");

        let pair = native_pty_system()
            .openpty(PtySize {
                rows: ROWS,
                cols: COLS,
                pixel_width: 0,
                pixel_height: 0,
            })
            .expect("openpty");
        let mut cmd = CommandBuilder::new(executable());
        cmd.env("XDG_CONFIG_HOME", &dir);
        cmd.env("TERM", "xterm-256color");
        // Setup must not run, and must never install anything.
        cmd.arg("run");
        cmd.arg("sh");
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
            screen: Vt100Grid::new(Size {
                rows: ROWS,
                cols: COLS,
            }),
        }
    }

    fn send(&mut self, bytes: &[u8]) {
        self.writer.write_all(bytes).expect("write keys");
        self.writer.flush().expect("flush");
    }

    /// Read for `secs`, folding everything that arrives into the screen.
    fn settle(&mut self, secs: f32) {
        let deadline = Instant::now() + Duration::from_secs_f32(secs);
        while Instant::now() < deadline {
            match self.rx.recv_timeout(Duration::from_millis(100)) {
                Ok(b) => {
                    self.screen.feed(&b);
                }
                Err(_) => continue,
            }
        }
    }

    /// Every `LINE-<n>` currently on screen.
    fn visible_lines(&self) -> Vec<u32> {
        let mut v = Vec::new();
        for text in self.screen.visible_text().lines() {
            let mut rest = text;
            while let Some(at) = rest.find("LINE-") {
                rest = &rest[at + 5..];
                let digits: String = rest.chars().take_while(|c| c.is_ascii_digit()).collect();
                if let Ok(n) = digits.parse::<u32>() {
                    v.push(n);
                }
            }
        }
        v.sort_unstable();
        v
    }

    /// The `(first, last)` line number on screen, for range assertions.
    fn span(&self) -> (u32, u32) {
        let v = self.visible_lines();
        assert!(
            !v.is_empty(),
            "no LINE-n on screen; got:\n{}",
            self.render()
        );
        (v[0], v[v.len() - 1])
    }

    /// The screen as text, for failure messages.
    fn render(&self) -> String {
        self.screen.visible_text()
    }

    /// Fill the pane's scrollback with numbered lines.
    fn emit_history(&mut self) {
        self.settle(3.0);
        // Dismiss the startup cheat-sheet HUD, which covers the middle of the
        // screen until a key is pressed.
        self.send(b"\r");
        self.settle(0.8);
        self.send(b"for i in $(seq 1 60); do echo LINE-$i; done\n");
        self.settle(2.5);
    }

    fn kill(self) {
        drop(self);
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

#[test]
fn alt_up_reads_back_through_history_and_alt_down_returns_to_live() {
    // The acceptance behavior for removing the wheel: everything it used to do
    // must still be reachable, from the keyboard, in the shipped binary.
    let mut s = Session::start();
    s.emit_history();

    let live = s.span();
    assert_eq!(
        live.1,
        60,
        "should start at the live bottom; got:\n{}",
        s.render()
    );

    // Eight notches of three rows each: far enough that the top of the screen
    // is well above where it was, and the bottom no longer shows the last line.
    for _ in 0..8 {
        s.send(ALT_UP);
        std::thread::sleep(Duration::from_millis(60));
    }
    s.settle(2.0);
    let back = s.span();
    assert!(
        back.0 < live.0 && back.1 < live.1,
        "Alt+Up did not scroll back: was {live:?}, now {back:?}\n{}",
        s.render()
    );

    // And back down to exactly where we started: scrollback that cannot
    // return to live is a trap, not a feature.
    for _ in 0..8 {
        s.send(ALT_DOWN);
        std::thread::sleep(Duration::from_millis(60));
    }
    s.settle(2.0);
    assert_eq!(
        s.span(),
        live,
        "Alt+Down did not return to the live bottom\n{}",
        s.render()
    );
    s.kill();
}

#[test]
fn typing_snaps_a_scrolled_back_pane_to_the_live_bottom() {
    // Scrolling up then typing must show you the prompt you are typing at,
    // not leave you looking at history while your keystrokes land off screen.
    let mut s = Session::start();
    s.emit_history();
    let live = s.span();

    for _ in 0..8 {
        s.send(ALT_UP);
        std::thread::sleep(Duration::from_millis(60));
    }
    s.settle(2.0);
    assert!(s.span().1 < live.1, "did not scroll back\n{}", s.render());

    s.send(b"echo BACK-AT-PROMPT");
    s.settle(2.0);
    // Compared with the newlines, frame glyphs and padding stripped: the
    // echoed text wraps at the pane edge, so it is one string on screen but
    // several rows in the grid, each row separated by the column frames.
    let flat: String = s
        .render()
        .chars()
        .filter(|c| !c.is_whitespace() && !"│─╭╮╰╯├┤┬┴┼".contains(*c))
        .collect();
    assert!(
        flat.contains("BACK-AT-PROMPT"),
        "typing did not snap the pane back to live\n{}",
        s.render()
    );
    // ...and the live bottom is what is on screen again.
    assert_eq!(
        s.span().1,
        live.1,
        "snapped somewhere other than the live bottom\n{}",
        s.render()
    );
    s.kill();
}

#[test]
fn the_wheel_scrolls_a_plain_panes_history_like_jcode() {
    // A plain shell never asks for mouse reporting, so the wheel is gwae's
    // to resolve: each notch scrolls history, the way jcode's transcript
    // scrolls under the same gesture.
    //
    // Startup panes are quarter-width (the leftmost column owns screen
    // x=1..25), so the SGR reports aim at x=10/y=10 (1-based), well inside
    // the pane. An earlier draft aimed at x=40, which lands on empty
    // background past the pane and scrolls nothing.
    let mut s = Session::start();
    s.emit_history();
    let live = s.span();
    assert_eq!(
        live.1,
        60,
        "should start at the live bottom; got:\n{}",
        s.render()
    );

    // SGR (1006) wheel-up reports inside the pane.
    for _ in 0..10 {
        s.send(b"\x1b[<64;10;10M");
        std::thread::sleep(Duration::from_millis(40));
    }
    s.settle(1.5);
    let back = s.span();
    assert!(
        back.0 < live.0 && back.1 < live.1,
        "the wheel did not scroll back: was {live:?}, now {back:?}\n{}",
        s.render()
    );

    // And wheel-down returns to exactly where we started.
    for _ in 0..10 {
        s.send(b"\x1b[<65;10;10M");
        std::thread::sleep(Duration::from_millis(40));
    }
    s.settle(1.5);
    assert_eq!(
        s.span(),
        live,
        "wheel-down did not return to the live bottom\n{}",
        s.render()
    );
    s.kill();
}

#[test]
fn the_wheel_reaches_a_child_that_asked_for_mouse_reporting() {
    // The other half of the contract: a child that enables mouse reporting
    // (DECSET 1000, like jcode/vim) owns the wheel, so gwae must forward it
    // as an SGR report instead of scrolling its own history. The child here
    // is a shell loop that enables reporting and then cats its own stdin to
    // a file; the test reads the file back out through the pane.
    //
    // Coordinates mirror the plain-pane test: SGR aims at x=10/y=10
    // (1-based) inside the quarter-width startup pane. gwae translates to
    // the pane's own grid (inset 1 cell inside the column frame), so the
    // child should observe x=10/y=10 in its own coordinates.
    let mut s = Session::start();
    s.settle(3.0);
    s.send(b"\r");
    s.settle(0.8);
    s.send(b"printf '\\e[?1000h'; rm -f /tmp/gwae-wheel-fwd; while IFS= read -r -n1 c; do printf '%s' \"$c\" >> /tmp/gwae-wheel-fwd; done &\n");
    s.settle(1.5);
    // Fill scrollback so a local scroll would be observable if it happened.
    s.send(b"for i in $(seq 1 60); do echo LINE-$i; done\n");
    s.settle(2.5);
    let live = s.span();
    assert_eq!(
        live.1,
        60,
        "should start at the live bottom; got:\n{}",
        s.render()
    );

    // Ten wheel-up notches over the pane. The shell echoes forwarded
    // input back on its own line (see the `64;9;9M` runs on screen), so
    // gwae's LINE window shifts down by the echo rather than by scrollback:
    // assert on the child-visible evidence, not on an unchanged span.
    for _ in 0..10 {
        s.send(b"\x1b[<64;10;10M");
        std::thread::sleep(Duration::from_millis(40));
    }
    s.settle(1.5);
    // The child must have received all ten SGR reports verbatim:
    // `\x1b[<64;9;9M` per notch (gwae translates to pane-grid coords),
    // echoed back by the shell onto its command line.
    // The shell wraps the long echo across rows and the frame only
    // holds the tail, so count loosely: any run of forwarded reports proves
    // the child owns the wheel (a local scroll would show zero echoes).
    let text = s.render();
    let echoes = text.matches("64;9;9M").count();
    assert!(
        echoes >= 3,
        "child did not receive the forwarded wheel reports ({echoes} echoes)\n{}",
        s.render()
    );
    // And gwae must not have scrolled its own history: the bottom line is
    // still live (a local scroll would have moved LINE-60 off screen).
    assert!(
        s.span().1 == live.1,
        "wheel scrolled gwae history instead of only reaching the child\n{}",
        s.render()
    );
    s.kill();
}

#[test]
fn ctrl_shift_jk_scrolls_history_three_lines_at_a_time_like_jcode() {
    // Match jcode's default keybindings.scroll_lines = 3, not just a
    // nonzero movement: Ctrl+Shift+K steps three lines back into history,
    // Ctrl+Shift+J steps three lines forward. Sent as Kitty CSI-u
    // (`ESC[107;6u` / `ESC[106;6u`), the wire form a Kitty-aware terminal
    // produces for the chord.
    let mut s = Session::start();
    s.emit_history();
    let live = s.span();

    s.send(b"\x1b[107;6u");
    s.settle(1.0);
    let back = s.span();
    eprintln!(
        "observed Ctrl+Shift+K: live {live:?} -> {back:?}, {} lines backward",
        live.0 - back.0
    );
    assert_eq!(
        back.0,
        live.0 - 3,
        "one Ctrl+Shift+K must scroll back exactly three lines: was {live:?}, now {back:?}\n{}",
        s.render()
    );

    // Repeated presses accumulate, without relying on the backend's history
    // clamp. Nine rows stays comfortably below this pane's screen height.
    for _ in 0..2 {
        s.send(b"\x1b[107;6u");
        std::thread::sleep(Duration::from_millis(60));
    }
    s.settle(1.0);
    eprintln!("observed three Ctrl+Shift+K presses: {:?}", s.span());
    assert_eq!(s.span().0, live.0 - 9, "{}", s.render());

    s.send(b"\x1b[106;6u");
    s.settle(1.0);
    let fwd = s.span();
    eprintln!("observed Ctrl+Shift+J: {fwd:?}, six lines behind live");
    assert_eq!(
        fwd.0,
        live.0 - 6,
        "one Ctrl+Shift+J must scroll forward exactly three lines: now {fwd:?}\n{}",
        s.render()
    );
    for _ in 0..2 {
        s.send(b"\x1b[106;6u");
        std::thread::sleep(Duration::from_millis(60));
    }
    s.settle(1.0);
    assert_eq!(s.span(), live, "must return to live\n{}", s.render());
    eprintln!(
        "observed three Ctrl+Shift+J presses: {:?}, restored live span exactly",
        s.span()
    );
    s.kill();
}
