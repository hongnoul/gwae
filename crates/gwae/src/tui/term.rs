use std::io::Write;
use std::time::Duration;

use crossterm::cursor;
use crossterm::event::{DisableBracketedPaste, DisableMouseCapture, PopKeyboardEnhancementFlags};
#[cfg(unix)]
use crossterm::event::{EnableBracketedPaste, EnableMouseCapture};
use crossterm::execute;
use crossterm::terminal::{disable_raw_mode, size as term_size, LeaveAlternateScreen};
#[cfg(unix)]
use crossterm::terminal::{enable_raw_mode, EnterAlternateScreen};

pub(crate) fn restore_terminal(stdout: &mut std::io::Stdout, kitty_keyboard: bool) {
    if kitty_keyboard {
        let _ = execute!(stdout, PopKeyboardEnhancementFlags);
    }
    let _ = stdout.write_all(b"\x1b[?7h");
    let _ = stdout.flush();
    let _ = execute!(stdout, DisableBracketedPaste, DisableMouseCapture);
    let _ = execute!(stdout, LeaveAlternateScreen, cursor::Show);
    let _ = disable_raw_mode();
}

#[cfg(unix)]
pub(crate) fn re_enter_terminal(stdout: &mut std::io::Stdout) -> Result<(), String> {
    enable_raw_mode().map_err(|e| format!("raw mode: {e}"))?;
    execute!(stdout, EnterAlternateScreen, cursor::Hide).map_err(|e| format!("alt screen: {e}"))?;
    let _ = stdout.write_all(b"\x1b[?7l");
    let _ = stdout.flush();
    let _ = execute!(stdout, EnableBracketedPaste, EnableMouseCapture);
    Ok(())
}

pub(crate) fn refresh_size(cols: &mut u16, rows: &mut u16) -> bool {
    match term_size() {
        Ok((c, r)) => {
            let c = c.max(1);
            let r = r.max(2);
            if c != *cols || r != *rows {
                if std::env::var_os("GWAE_DEBUG_SIZE").is_some() {
                    eprintln!("[gwae] terminal size -> {c} cols x {r} rows");
                }
                *cols = c;
                *rows = r;
                true
            } else {
                false
            }
        }
        Err(_) => false,
    }
}

pub(crate) const CONFIG_POLL: Duration = Duration::from_millis(400);

#[cfg(unix)]
pub(crate) const BINARY_SETTLE: Duration = Duration::from_millis(300);

pub(crate) const SIZE_POLL: Duration = Duration::from_millis(250);

pub(crate) const IDLE_AFTER: Duration = Duration::from_millis(750);

pub(crate) const IDLE_POLL_MS: u64 = 30;

pub(crate) fn input_poll_interval(configured_ms: u64, since_activity: Duration) -> Duration {
    let base = configured_ms.clamp(1, 50);
    let ms = if since_activity < IDLE_AFTER {
        base
    } else {
        base.max(IDLE_POLL_MS)
    };
    Duration::from_millis(ms)
}

pub(crate) fn first_line(s: &str) -> &str {
    s.lines().next().unwrap_or(s).trim()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_busy_session_polls_at_the_configured_rate() {
        for ms in [1u64, 2, 8, 50] {
            assert_eq!(
                input_poll_interval(ms, Duration::from_millis(0)),
                Duration::from_millis(ms),
                "fresh activity at {ms}ms"
            );
            assert_eq!(
                input_poll_interval(ms, IDLE_AFTER - Duration::from_millis(1)),
                Duration::from_millis(ms)
            );
        }
    }

    #[test]
    fn an_idle_session_backs_off_to_far_fewer_wakeups() {
        let idle = input_poll_interval(2, IDLE_AFTER);
        assert_eq!(idle, Duration::from_millis(IDLE_POLL_MS));
        let busy = input_poll_interval(2, Duration::from_millis(0));
        assert!(
            idle.as_micros() >= busy.as_micros() * 10,
            "idle backoff {idle:?} must be >=10x the busy interval {busy:?}"
        );
        assert!(idle <= Duration::from_millis(33), "{idle:?} too sluggish");
    }

    #[test]
    fn the_backoff_never_polls_more_often_than_configured() {
        let cfg = 50;
        assert_eq!(
            input_poll_interval(cfg, Duration::from_secs(60)),
            Duration::from_millis(cfg)
        );
        assert_eq!(
            input_poll_interval(0, Duration::from_millis(0)),
            Duration::from_millis(1)
        );
        assert_eq!(
            input_poll_interval(9999, Duration::from_millis(0)),
            Duration::from_millis(50)
        );
    }
}
