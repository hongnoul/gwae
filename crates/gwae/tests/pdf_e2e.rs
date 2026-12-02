#![cfg(unix)]

use portable_pty::{native_pty_system, CommandBuilder, PtySize};
use std::io::{Read, Write};
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{channel, Receiver};
use std::time::{Duration, Instant};

const TIMEOUT: Duration = Duration::from_secs(20);

fn write_pdf_pages(path: &PathBuf, pages: usize) {
    const DEFAULT_PAGES: usize = 6;
    let pages = if pages == 0 { DEFAULT_PAGES } else { pages };
    let mut objects: Vec<String> = Vec::new();
    let kids: Vec<String> = (0..pages).map(|n| format!("{} 0 R", 3 + n * 2)).collect();
    objects.push("<< /Type /Catalog /Pages 2 0 R >>".into());
    objects.push(format!(
        "<< /Type /Pages /Kids [{}] /Count {pages} >>",
        kids.join(" ")
    ));
    let font_obj = 3 + pages * 2;
    for n in 0..pages {
        let mut text = String::new();
        for line in 0..40 {
            text.push_str(&format!(
                "BT /F1 11 Tf 40 {} Td (Page {} line {line}: ordinary paragraph text for rendering.) Tj ET\n",
                740 - line * 18,
                n + 1
            ));
        }
        objects.push(format!(
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] \
             /Resources << /Font << /F1 {font_obj} 0 R >> >> /Contents {} 0 R >>",
            4 + n * 2
        ));
        objects.push(format!(
            "<< /Length {} >>\nstream\n{text}endstream",
            text.len()
        ));
    }
    objects.push("<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".into());
    let mut pdf = String::from("%PDF-1.4\n");
    let mut offsets = Vec::new();
    for (n, body) in objects.iter().enumerate() {
        offsets.push(pdf.len());
        pdf.push_str(&format!("{} 0 obj\n{body}\nendobj\n", n + 1));
    }
    let start = pdf.len();
    pdf.push_str(&format!(
        "xref\n0 {}\n0000000000 65535 f \n",
        objects.len() + 1
    ));
    for off in &offsets {
        pdf.push_str(&format!("{off:010} 00000 n \n"));
    }
    pdf.push_str(&format!(
        "trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{start}\n%%EOF\n",
        objects.len() + 1
    ));
    std::fs::write(path, pdf).unwrap();
}

struct Session {
    child: Box<dyn portable_pty::Child + Send + Sync>,
    writer: Box<dyn Write + Send>,
    rx: Receiver<Vec<u8>>,
    _dir: PathBuf,
}

impl Session {
    fn start() -> Self {
        Self::start_with_pages(6)
    }

    fn start_with_pages(pages: usize) -> Self {
        static NEXT_ID: AtomicUsize = AtomicUsize::new(0);
        let dir = std::env::var_os("JCODE_SCRATCH_DIR")
            .map(PathBuf::from)
            .unwrap_or_else(std::env::temp_dir)
            .join(format!(
                "gwae-pdf-e2e-{}-{}",
                std::process::id(),
                NEXT_ID.fetch_add(1, Ordering::Relaxed)
            ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("gwae")).unwrap();
        let pdf = dir.join("page.pdf");
        write_pdf_pages(&pdf, pages);
        std::fs::write(
            dir.join("gwae/gwae.toml"),
            "default_column_width = 'full'\nstartup_panes = 1\n\
             [minimap]\nshow = false\n\
             [update]\ncheck = false\n",
        )
        .unwrap();
        let pair = native_pty_system()
            .openpty(PtySize {
                rows: 50,
                cols: 140,
                pixel_width: 1400,
                pixel_height: 1000,
            })
            .unwrap();
        let mut cmd = CommandBuilder::new(
            std::env::var_os("GWAE_E2E_BIN").unwrap_or_else(|| env!("CARGO_BIN_EXE_gwae").into()),
        );
        cmd.env_clear();
        cmd.cwd(&dir);
        cmd.env("PATH", std::env::var_os("PATH").unwrap());
        cmd.env("HOME", &dir);
        cmd.env("XDG_CONFIG_HOME", &dir);
        cmd.env("TMPDIR", &dir);
        cmd.env("TERM", "xterm-256color");
        cmd.env("SHELL", "/bin/sh");
        cmd.env("LC_ALL", "en_US.UTF-8");
        cmd.env("GWAE_NO_UPDATE_CHECK", "1");
        cmd.env("GWAE_KITTY_KEYBOARD", "0");
        cmd.env("GWAE_KITTY_GRAPHICS", "1");
        cmd.env("GWAE_LOG", "off");
        cmd.arg("run");
        cmd.arg(format!("tdf -f {}", pdf.display()));
        eprintln!("PDF acceptance command: {:?}", cmd.get_argv());
        cmd.env("GWAE_NO_CONTROL", "1");
        let child = pair
            .slave
            .spawn_command(cmd)
            .expect("tdf >= 0.5 must be installed on PATH");
        drop(pair.slave);
        let writer = pair.master.take_writer().unwrap();
        let mut reader = pair.master.try_clone_reader().unwrap();
        let (tx, rx) = channel();
        std::thread::spawn(move || {
            let mut buf = [0; 65536];
            while let Ok(n) = reader.read(&mut buf) {
                if n == 0 || tx.send(buf[..n].to_vec()).is_err() {
                    break;
                }
            }
        });
        Self {
            child,
            writer,
            rx,
            _dir: dir,
        }
    }

    fn drain_until_quiet(&self, quiet: Duration) -> Vec<u8> {
        let deadline = Instant::now() + TIMEOUT;
        let mut all = Vec::new();
        loop {
            match self.rx.recv_timeout(quiet) {
                Ok(bytes) => all.extend_from_slice(&bytes),
                Err(_) => return all,
            }
            if Instant::now() >= deadline {
                return all;
            }
        }
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

#[test]
#[ignore]
fn real_tdf_page_redraws_stay_within_a_streamable_frame_budget() {
    let mut s = Session::start();
    let startup = s.drain_until_quiet(Duration::from_millis(1500));
    assert!(
        !startup.is_empty(),
        "gwae produced no output at all; tdf never started"
    );
    let image_packets = startup
        .windows(6)
        .filter(|w| **w == b"\x1b_Ga=T"[..])
        .count();
    assert!(
        image_packets > 0,
        "no host image transfer was emitted, so this ran the text fallback \
         and measures nothing: {} bytes of startup output",
        startup.len()
    );
    let compressed = startup.windows(4).filter(|w| **w == b",o=z"[..]).count();
    assert_eq!(
        compressed, image_packets,
        "some image transfers were sent uncompressed"
    );

    for n in 0..3 {
        let start = Instant::now();
        s.writer
            .write_all(if n % 2 == 0 { b"l" } else { b"h" })
            .unwrap();
        s.writer.flush().unwrap();
        let frame = s.drain_until_quiet(Duration::from_millis(700));
        let elapsed = start.elapsed();
        eprintln!("page turn: {} bytes in {elapsed:?}", frame.len());
        assert!(
            frame.len() < 256 * 1024,
            "{} bytes per page turn is not streamable at interactive rates \
             (this cost ~818 KB before uploads were compressed)",
            frame.len()
        );
    }
}

fn rss_mb(pid: u32) -> Option<f64> {
    let out = std::process::Command::new("ps")
        .args(["-o", "rss=", "-p", &pid.to_string()])
        .output()
        .ok()?;
    let text = String::from_utf8(out.stdout).ok()?;
    Some(text.trim().parse::<f64>().ok()? / 1024.0)
}

fn pids_matching(pattern: &str) -> Vec<u32> {
    let out = std::process::Command::new("pgrep")
        .args(["-f", pattern])
        .output();
    let Ok(out) = out else { return Vec::new() };
    String::from_utf8_lossy(&out.stdout)
        .split_whitespace()
        .filter_map(|p| p.parse().ok())
        .collect()
}

fn cpu_seconds(pid: u32) -> Option<f64> {
    let out = std::process::Command::new("ps")
        .args(["-o", "time=", "-p", &pid.to_string()])
        .output()
        .ok()?;
    let text = String::from_utf8(out.stdout).ok()?;
    let text = text.trim();
    if text.is_empty() {
        return None;
    }
    let mut seconds = 0.0;
    for part in text.split(':') {
        seconds = seconds * 60.0 + part.parse::<f64>().ok()?;
    }
    Some(seconds)
}

#[test]
#[ignore]
fn a_pdf_left_open_on_screen_costs_almost_nothing() {
    let s = Session::start();
    let pid = s.child.process_id().expect("gwae pid");
    std::thread::sleep(Duration::from_secs(4));
    let Some(start) = cpu_seconds(pid) else {
        return;
    };
    let t0 = Instant::now();
    std::thread::sleep(Duration::from_secs(5));
    let end = cpu_seconds(pid).expect("gwae still running");
    let wall = t0.elapsed().as_secs_f64();
    let pct = (end - start) / wall * 100.0;
    eprintln!("idle with a PDF on screen: {pct:.2}% of a core");
    assert!(
        pct < 5.0,
        "a still PDF burned {pct:.2}% of a core; it is being re-rendered every frame"
    );
}

#[test]
#[ignore]
fn sustained_page_turning_keeps_up_with_input() {
    let mut s = Session::start();
    let pid = s.child.process_id().expect("gwae pid");
    std::thread::sleep(Duration::from_secs(4));
    let _ = s.drain_until_quiet(Duration::from_millis(500));
    let Some(start) = cpu_seconds(pid) else {
        return;
    };
    let t0 = Instant::now();
    let mut bytes = 0;
    for n in 0..20 {
        s.writer
            .write_all(if n % 2 == 0 { b"l" } else { b"h" })
            .unwrap();
        s.writer.flush().unwrap();
        std::thread::sleep(Duration::from_millis(120));
        while let Ok(chunk) = s.rx.try_recv() {
            bytes += chunk.len();
        }
    }
    let wall = t0.elapsed().as_secs_f64();
    let end = cpu_seconds(pid).expect("gwae still running");
    let pct = (end - start) / wall * 100.0;
    eprintln!("20 page turns: {pct:.2}% of a core, {bytes} bytes to the host");
    assert!(
        pct < 30.0,
        "page turning burned {pct:.2}% of a core; the render thread is saturating"
    );
    assert!(
        bytes < 4 * 1024 * 1024,
        "{bytes} bytes for 20 page turns is not streamable \
         (this cost ~16.4 MB before uploads were compressed)"
    );
}

#[test]
#[ignore]
fn still_page_emits_no_image_bytes_on_idle_frames() {
    let mut s = Session::start();
    let startup = s.drain_until_quiet(Duration::from_millis(1500));
    let startup_packets = startup
        .windows(6)
        .filter(|w| **w == b"\x1b_Ga=T"[..])
        .count();
    assert!(
        startup_packets > 0,
        "no host image transfer was emitted, so this ran the text fallback \
         and measures nothing: {} bytes of startup output",
        startup.len()
    );
    let _ = s.drain_until_quiet(Duration::from_millis(500));
    let idle = s.drain_until_quiet(Duration::from_millis(2000));
    let idle_packets = idle.windows(6).filter(|w| **w == b"\x1b_Ga=T"[..]).count();
    eprintln!(
        "idle 2s window: {} bytes, {idle_packets} image transfers",
        idle.len()
    );
    assert_eq!(
        idle_packets, 0,
        "a still page re-uploaded {idle_packets} image transfers on idle frames"
    );
    s.writer.write_all(b"l").unwrap();
    s.writer.flush().unwrap();
    let turn = s.drain_until_quiet(Duration::from_millis(700));
    let turn_packets = turn.windows(6).filter(|w| **w == b"\x1b_Ga=T"[..]).count();
    eprintln!(
        "page turn: {} bytes, {turn_packets} image transfers",
        turn.len()
    );
    assert!(
        turn_packets > 0,
        "page turn produced no image traffic; the viewer did not navigate"
    );
}

#[test]
#[ignore]
fn deep_page_navigation_keeps_rendering_past_sixty_turns() {
    let mut s = Session::start_with_pages(80);
    let startup = s.drain_until_quiet(Duration::from_millis(1500));
    assert!(
        startup.windows(6).any(|w| w == b"\x1b_Ga=T"),
        "no host image transfer was emitted, so this ran the text fallback \
         and measures nothing: {} bytes of startup output",
        startup.len()
    );
    let _ = s.drain_until_quiet(Duration::from_millis(500));
    let gwae_pid = s.child.process_id();
    let mut dark_turns = Vec::new();
    for n in 1..=70 {
        s.writer.write_all(b"l").unwrap();
        s.writer.flush().unwrap();
        let frame = s.drain_until_quiet(Duration::from_millis(700));
        let mut uploads = frame.windows(6).filter(|w| **w == b"\x1b_Ga=T"[..]).count();
        eprintln!("turn {n}: {} bytes, {uploads} uploads", frame.len());
        if uploads == 0 {
            let grace = s.drain_until_quiet(Duration::from_millis(2000));
            uploads += grace.windows(6).filter(|w| **w == b"\x1b_Ga=T"[..]).count();
            eprintln!(
                "turn {n}: dark after 700ms, grace saw {} bytes, {uploads} uploads total",
                grace.len()
            );
        }
        if uploads == 0 {
            dark_turns.push(n);
        }
        if n % 10 == 0 {
            let tdfs = pids_matching("gwae-pdf-e2e");
            let rss: Vec<String> = tdfs
                .iter()
                .map(|p| format!("{p}: {:.0}MB", rss_mb(*p).unwrap_or(-1.0)))
                .collect();
            eprintln!("turn {n}: gwae pid {gwae_pid:?}, tdf rss: {rss:?}");
        }
    }
    let tdfs = pids_matching("gwae-pdf-e2e");
    let gwae_cpu = gwae_pid.and_then(cpu_seconds);
    assert!(
        dark_turns.is_empty(),
        "pages went black (no host image upload) on turns {dark_turns:?}; \
         the child image quota wedged again (gwae pid: {gwae_pid:?} cpu: {gwae_cpu:?}s, \
         tdf pids: {tdfs:?})"
    );
}

fn input_latency(s: &mut Session, key: &[u8]) -> Option<Duration> {
    let _ = s.drain_until_quiet(Duration::from_millis(400));
    let sent = Instant::now();
    s.writer.write_all(key).unwrap();
    s.writer.flush().unwrap();
    let first = s.rx.recv_timeout(Duration::from_secs(5)).ok()?;
    assert!(!first.is_empty());
    Some(sent.elapsed())
}

#[test]
#[ignore]
fn continuous_zoom_and_scroll_stay_responsive() {
    let mut s = Session::start();
    std::thread::sleep(Duration::from_secs(4));
    let mut worst = Duration::ZERO;
    let mut samples = Vec::new();
    for _ in 0..10 {
        if let Some(d) = input_latency(&mut s, b"z") {
            worst = worst.max(d);
            samples.push(d);
        }
    }
    assert!(!samples.is_empty(), "tdf never responded to zoom input");
    let total: Duration = samples.iter().sum();
    let mean = total / samples.len() as u32;
    eprintln!(
        "zoom toggle: mean {:?}, worst {:?} over {} samples",
        mean,
        worst,
        samples.len()
    );
    assert!(
        worst < Duration::from_millis(150),
        "worst zoom response was {worst:?}; the re-raster path is felt"
    );
}
