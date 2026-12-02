#[cfg(unix)]
use std::sync::atomic::{AtomicUsize, Ordering};

#[cfg(unix)]
const MAX_PANES: usize = 256;

#[cfg(unix)]
static PIDS: [AtomicUsize; MAX_PANES] = {
    #[allow(clippy::declare_interior_mutable_const)]
    const Z: AtomicUsize = AtomicUsize::new(0);
    [Z; MAX_PANES]
};

#[cfg(unix)]
static INSTALLED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

pub fn register(pid: u32) {
    #[cfg(unix)]
    {
        if pid == 0 {
            return;
        }
        for slot in PIDS.iter() {
            if slot
                .compare_exchange(0, pid as usize, Ordering::SeqCst, Ordering::SeqCst)
                .is_ok()
            {
                return;
            }
        }
        tracing::warn!(
            pid,
            "pane registry full; pane not covered by signal teardown"
        );
    }
    #[cfg(not(unix))]
    let _ = pid;
}

#[cfg(unix)]
pub fn unregister(pid: u32) {
    for slot in PIDS.iter() {
        let _ = slot.compare_exchange(pid as usize, 0, Ordering::SeqCst, Ordering::SeqCst);
    }
}

#[cfg(unix)]
pub fn tracked() -> Vec<u32> {
    PIDS.iter()
        .map(|s| s.load(Ordering::SeqCst))
        .filter(|&p| p != 0)
        .map(|p| p as u32)
        .collect()
}

pub fn reap_all() {
    #[cfg(unix)]
    for pid in tracked() {
        let kids = crate::tui::session_members(pid);
        unsafe {
            libc::kill(-(pid as libc::pid_t), libc::SIGKILL);
            libc::kill(pid as libc::pid_t, libc::SIGKILL);
        }
        for k in kids {
            unsafe {
                libc::kill(k as libc::pid_t, libc::SIGKILL);
            }
        }
        unregister(pid);
    }
}

#[cfg(unix)]
unsafe fn reap_all_signal_safe() {
    for slot in PIDS.iter() {
        let pid = slot.swap(0, Ordering::SeqCst);
        if pid == 0 {
            continue;
        }
        let pid = pid as libc::pid_t;
        libc::kill(-pid, libc::SIGKILL);
        libc::kill(pid, libc::SIGKILL);
    }
}

#[cfg(unix)]
static PENDING_SIGNAL: AtomicUsize = AtomicUsize::new(0);
#[cfg(unix)]
static SWEEP_DONE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

#[cfg(unix)]
extern "C" fn on_signal(signo: libc::c_int) {
    unsafe {
        SWEEP_DONE.store(false, Ordering::SeqCst);
        PENDING_SIGNAL.store(signo as usize, Ordering::SeqCst);
        let fd = WAKE_WRITE.load(Ordering::SeqCst);
        if fd >= 0 {
            let byte = 1u8;
            let _ = libc::write(
                fd as libc::c_int,
                &byte as *const u8 as *const libc::c_void,
                1,
            );
            let mut spins = 0;
            while !SWEEP_DONE.load(Ordering::SeqCst) && spins < 100 {
                let ts = libc::timespec {
                    tv_sec: 0,
                    tv_nsec: 20_000_000,
                };
                libc::nanosleep(&ts, std::ptr::null_mut());
                spins += 1;
            }
        }
        reap_all_signal_safe();
        restore_terminal_signal_safe();
        libc::signal(signo, libc::SIG_DFL);
        libc::raise(signo);
    }
}

#[cfg(unix)]
static WAKE_WRITE: std::sync::atomic::AtomicI32 = std::sync::atomic::AtomicI32::new(-1);

#[cfg(unix)]
unsafe fn restore_terminal_signal_safe() {
    const RESTORE: &[u8] =
        b"\x1b[<u\x1b[?1000l\x1b[?1002l\x1b[?1003l\x1b[?1006l\x1b[?2004l\x1b[?7h\x1b[?1049l\x1b[?25h";
    let mut off = 0usize;
    while off < RESTORE.len() {
        let n = libc::write(
            libc::STDOUT_FILENO,
            RESTORE[off..].as_ptr() as *const libc::c_void,
            RESTORE.len() - off,
        );
        if n <= 0 {
            break;
        }
        off += n as usize;
    }
}

#[cfg(unix)]
fn spawn_reaper_thread() {
    let mut fds = [0 as libc::c_int; 2];
    if unsafe { libc::pipe(fds.as_mut_ptr()) } != 0 {
        tracing::warn!("reaper pipe failed; signal teardown falls back to group kill");
        return;
    }
    let (read_fd, write_fd) = (fds[0], fds[1]);
    WAKE_WRITE.store(write_fd, Ordering::SeqCst);
    std::thread::Builder::new()
        .name("gwae-reaper".into())
        .spawn(move || loop {
            let mut byte = [0u8; 1];
            let n = unsafe { libc::read(read_fd, byte.as_mut_ptr() as *mut libc::c_void, 1) };
            if n <= 0 {
                if n < 0
                    && std::io::Error::last_os_error().kind() == std::io::ErrorKind::Interrupted
                {
                    continue;
                }
                return;
            }
            reap_all();
            SWEEP_DONE.store(true, Ordering::SeqCst);
        })
        .map(|_| ())
        .unwrap_or_else(|e| tracing::warn!("reaper thread: {e}"));
}

pub fn install() {
    #[cfg(unix)]
    {
        if INSTALLED.swap(true, std::sync::atomic::Ordering::SeqCst) {
            return;
        }
        spawn_reaper_thread();
        for &sig in &[libc::SIGHUP, libc::SIGTERM, libc::SIGINT, libc::SIGQUIT] {
            unsafe {
                libc::signal(sig, on_signal as *const () as libc::sighandler_t);
            }
        }
        let prev = std::panic::take_hook();
        std::panic::set_hook(Box::new(move |info| {
            reap_all();
            unsafe { restore_terminal_signal_safe() };
            prev(info);
        }));
    }
}

pub struct Guard;

impl Drop for Guard {
    fn drop(&mut self) {
        reap_all();
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use std::process::Command;

    fn alive(pid: u32) -> bool {
        unsafe { libc::kill(pid as libc::pid_t, 0) == 0 }
    }

    fn wait_gone(pid: u32) -> bool {
        for _ in 0..200 {
            if !alive(pid) {
                return true;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        false
    }

    #[test]
    fn register_then_unregister_leaves_no_trace() {
        register(4242);
        assert!(tracked().contains(&4242), "registered pid must be tracked");
        unregister(4242);
        assert!(!tracked().contains(&4242), "unregistered pid must be gone");
    }

    #[test]
    fn register_ignores_pid_zero() {
        register(0);
        assert!(!tracked().contains(&0), "pid 0 is not a pane");
    }

    #[test]
    fn reap_all_kills_a_registered_process() {
        let mut child = Command::new("sh")
            .args(["-c", "exec sleep 300"])
            .spawn()
            .expect("spawn sleep");
        let pid = child.id();
        register(pid);
        reap_all();
        let _ = child.wait();
        assert!(!alive(pid), "reap_all must kill the registered process");
        assert!(
            !tracked().contains(&pid),
            "a reaped pid must be deregistered so a second reap is a no-op"
        );
    }

    #[test]
    fn reap_all_kills_a_backgrounded_grandchild() {
        let dir = std::env::temp_dir().join(format!("gwae-reap-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("tmp dir");
        let pidfile = dir.join("bg.pid");
        let mut cmd = Command::new("sh");
        cmd.arg("-c")
            .arg(format!("sleep 300 & echo $! > {}; wait", pidfile.display()));
        unsafe {
            use std::os::unix::process::CommandExt;
            cmd.pre_exec(|| {
                libc::setsid();
                Ok(())
            });
        }
        let mut child = cmd.spawn().expect("spawn shell");
        let shell_pid = child.id();
        let mut bg_pid = 0u32;
        for _ in 0..200 {
            if let Ok(s) = std::fs::read_to_string(&pidfile) {
                if let Ok(p) = s.trim().parse::<u32>() {
                    bg_pid = p;
                    break;
                }
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        assert!(bg_pid != 0, "background job must report its pid");
        register(shell_pid);
        reap_all();
        let _ = child.wait();
        assert!(
            wait_gone(bg_pid),
            "a backgrounded grandchild ({bg_pid}) must not survive teardown"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn guard_reaps_on_drop() {
        let mut child = Command::new("sh")
            .args(["-c", "exec sleep 300"])
            .spawn()
            .expect("spawn sleep");
        let pid = child.id();
        register(pid);
        {
            let _g = Guard;
        }
        let _ = child.wait();
        assert!(!alive(pid), "dropping the guard must reap live panes");
    }

    #[test]
    fn install_is_idempotent() {
        install();
        install();
        assert!(INSTALLED.load(std::sync::atomic::Ordering::SeqCst));
    }
}
