use std::collections::HashMap;
use std::io::{Read, Write};
use std::sync::mpsc::Sender;
use std::time::Instant;

use gwae_layout::{Layout, PaneId};
use gwae_term::{Size as GridSize, TermGrid, Vt100Grid};
use portable_pty::{native_pty_system, Child as PtyChild, CommandBuilder, MasterPty, PtySize};

use super::render::chrome_rows;
use super::render::column_grid_sizes;
use crate::config::Config;
use crate::geometry::CellPixels;

use super::shell::default_shell;
use super::shell::shell_split;

pub enum PaneIo {
    Owned(Box<dyn MasterPty + Send>),
    #[cfg(unix)]
    Inherited(std::os::fd::RawFd),
}

impl PaneIo {
    pub fn resize(&self, size: PtySize) -> Result<(), String> {
        match self {
            PaneIo::Owned(m) => m.resize(size).map_err(|e| e.to_string()),
            #[cfg(unix)]
            PaneIo::Inherited(fd) => {
                let ws = libc::winsize {
                    ws_row: size.rows,
                    ws_col: size.cols,
                    ws_xpixel: size.pixel_width,
                    ws_ypixel: size.pixel_height,
                };
                let rc = unsafe { libc::ioctl(*fd, libc::TIOCSWINSZ, &ws) };
                if rc == -1 {
                    Err(std::io::Error::last_os_error().to_string())
                } else {
                    Ok(())
                }
            }
        }
    }

    #[cfg(unix)]
    pub fn raw_fd(&self) -> Option<std::os::fd::RawFd> {
        use std::os::fd::AsRawFd;
        match self {
            PaneIo::Owned(m) => m.as_raw_fd().map(|f| f.as_raw_fd()),
            PaneIo::Inherited(fd) => Some(*fd),
        }
    }
}

pub enum PaneProc {
    Owned(Box<dyn PtyChild + Send + Sync>),
    #[cfg(unix)]
    Adopted(Option<u32>),
}

impl PaneProc {
    pub fn process_id(&self) -> Option<u32> {
        match self {
            PaneProc::Owned(c) => c.process_id(),
            #[cfg(unix)]
            PaneProc::Adopted(pid) => *pid,
        }
    }

    pub fn kill(&mut self) {
        match self {
            PaneProc::Owned(c) => {
                let _ = c.kill();
            }
            #[cfg(unix)]
            PaneProc::Adopted(Some(pid)) => unsafe {
                libc::kill(*pid as libc::pid_t, libc::SIGKILL);
            },
            #[allow(unreachable_patterns)]
            _ => {}
        }
    }
}

pub struct PtyPane {
    pub master: PaneIo,
    pub writer: Box<dyn Write + Send>,
    pub child: PaneProc,
    pub grid: Vt100Grid,
    pub pty_size: PtySize,
    pub alive: bool,
    pub graphics_stream: crate::graphics_stream::Stream,
    pub graphics: crate::graphics::Graphics,
    pub legacy_images: crate::graphics_host::Legacy,
    pub image_activity: Option<u64>,
    pub image_view: Option<ImageView>,
    pub(crate) promote_streak: u32,
    pub(crate) veil_until: Option<std::time::Instant>,
    pub(crate) veil_splash: Option<std::sync::Arc<Splash>>,
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Splash {
    pub size: GridSize,
    pub cells: Vec<gwae_term::Cell>,
    pub inked: usize,
}

const SPLASH_READY_PERCENT: usize = 85;

fn inked(cell: &gwae_term::Cell) -> bool {
    !matches!(cell.ch, ' ' | '\0')
}

fn inked_cells(grid: &Vt100Grid) -> usize {
    let size = grid.size();
    let mut n = 0;
    for y in 0..size.rows {
        for x in 0..size.cols {
            if inked(&grid.cell(x, y)) {
                n += 1;
            }
        }
    }
    n
}

impl Splash {
    pub(crate) fn capture(grid: &Vt100Grid) -> Splash {
        let size = grid.size();
        let mut cells = Vec::with_capacity(size.cols as usize * size.rows as usize);
        for y in 0..size.rows {
            for x in 0..size.cols {
                cells.push(grid.cell(x, y));
            }
        }
        let inked = cells.iter().filter(|c| inked(c)).count();
        Splash { size, cells, inked }
    }

    pub(crate) fn cell(&self, x: u16, y: u16) -> gwae_term::Cell {
        if x >= self.size.cols || y >= self.size.rows {
            return gwae_term::Cell::default();
        }
        self.cells[y as usize * self.size.cols as usize + x as usize]
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ImageView {
    pub promoted_at: u64,
    pub commits: u32,
}

impl PtyPane {
    pub(crate) fn veiled(&mut self) -> bool {
        let Some(t) = self.veil_until else {
            return false;
        };
        let hold = std::time::Instant::now() < t
            && self.image_activity.is_none()
            && (!self.grid.alternate_screen() || !self.agent_screen_ready());
        if !hold {
            self.veil_until = None;
            self.veil_splash = None;
        }
        hold
    }

    fn agent_screen_ready(&self) -> bool {
        let inked = inked_cells(&self.grid);
        match self.veil_splash.as_deref() {
            Some(sp) => inked * 100 >= sp.inked * SPLASH_READY_PERCENT,
            None => inked > 0,
        }
    }

    pub(crate) fn promote_streak(&self) -> u32 {
        self.promote_streak
    }
    pub(crate) fn set_promote_streak(&mut self, streak: u32) {
        self.promote_streak = streak;
    }
}

pub(crate) const IMAGE_PROMOTE_COMMITS: u32 = 2;

pub(crate) fn feed_pane_output(
    pane: &mut PtyPane,
    bytes: &[u8],
    graphics_enabled: bool,
    promote: bool,
) {
    use crate::graphics_stream::Event;
    let mut streak = pane.promote_streak();
    for event in pane.graphics_stream.feed(bytes) {
        let before = pane.grid.screen_epoch();
        match &event {
            Event::Text(bytes) | Event::Apc(bytes) => pane.grid.feed(bytes),
            Event::Oversized => {
                pane.graphics.abort_transfer();
                pane.legacy_images.abort_transfer();
                pane.grid.feed(b"\x18")
            }
        };
        if pane.grid.screen_epoch() != before {
            pane.graphics.clear_all();
            pane.legacy_images = Default::default();
            pane.image_activity = None;
            pane.image_view = None;
            streak = 0;
        }
        let mut replies = pane.grid.take_pty_replies();
        if let Event::Apc(apc) = event {
            if graphics_enabled {
                let graphics_gen = pane.graphics.generation();
                let legacy_rev = pane.legacy_images.revision();
                let outcome = pane.graphics.command(
                    &apc,
                    pane.grid.cursor_position(),
                    (
                        pane.pty_size.pixel_width / pane.pty_size.cols.max(1),
                        pane.pty_size.pixel_height / pane.pty_size.rows.max(1),
                    ),
                );
                if outcome.unsupported {
                    tracing::debug!("unsupported pane graphics feature");
                }
                pane.legacy_images.delete_command(&apc);
                if let Some(id) = outcome.committed_image {
                    pane.legacy_images.forget_image(id);
                }
                if outcome.legacy {
                    pane.legacy_images.accept(&apc);
                    if let Some(id) = pane.legacy_images.take_committed_image() {
                        pane.graphics.forget_image(id);
                    }
                }
                if let Some((row, col)) = outcome.cursor {
                    pane.grid.set_graphics_cursor(row, col);
                }
                if pane.graphics.generation() != graphics_gen
                    || pane.legacy_images.revision() != legacy_rev
                {
                    pane.image_activity = Some(pane.image_activity.unwrap_or(0).wrapping_add(1));
                }
                if promote && outcome.committed_image.is_some() {
                    streak += 1;
                    if streak >= IMAGE_PROMOTE_COMMITS && pane.image_view.is_none() {
                        pane.image_view = Some(ImageView {
                            promoted_at: pane.image_activity.unwrap_or(0),
                            commits: streak,
                        });
                    }
                }
                replies.extend_from_slice(&outcome.replies);
            }
        }
        if !replies.is_empty() {
            let _ = pane.writer.write_all(&replies);
            let _ = pane.writer.flush();
        }
    }
    pane.set_promote_streak(streak);
}

pub(crate) enum PaneMsg {
    Output(PaneId, Vec<u8>),
    Exited(PaneId),
    Input(crossterm::event::Event),
    Control(crate::control::ControlRequest),
}

#[cfg(unix)]
pub(crate) fn session_members(leader: u32) -> Vec<u32> {
    let Ok(out) = std::process::Command::new("ps")
        .args(["-Ao", "pid="])
        .output()
    else {
        return Vec::new();
    };
    let text = String::from_utf8_lossy(&out.stdout);
    let pids = text
        .lines()
        .filter_map(|l| l.trim().parse::<u32>().ok())
        .collect::<Vec<_>>();
    members_of_session(leader, &pids, |pid| {
        let sid = unsafe { libc::getsid(pid as libc::pid_t) };
        (sid > 0).then_some(sid as u32)
    })
}

#[cfg(unix)]
fn members_of_session(leader: u32, pids: &[u32], sid_of: impl Fn(u32) -> Option<u32>) -> Vec<u32> {
    if leader <= 1 {
        return Vec::new();
    }
    let mut out = Vec::new();
    for &pid in pids {
        if pid <= 1 || pid == leader || out.contains(&pid) {
            continue;
        }
        if sid_of(pid) == Some(leader) {
            out.push(pid);
        }
    }
    out
}

pub(crate) fn kill_pane_tree(child: &mut PaneProc) {
    #[cfg(unix)]
    {
        let root = child.process_id();
        let kids = root.map(session_members).unwrap_or_default();
        if let Some(p) = root {
            unsafe {
                libc::kill(-(p as libc::pid_t), libc::SIGKILL);
            }
            crate::reap::unregister(p);
        }
        child.kill();
        for pid in kids {
            unsafe {
                libc::kill(pid as libc::pid_t, libc::SIGKILL);
            }
        }
    }
    #[cfg(not(unix))]
    {
        child.kill();
    }
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn spawn_pane(
    id: PaneId,
    cmd: &str,
    gw: u16,
    gh: u16,
    tx: Sender<PaneMsg>,
    cwd: Option<&std::path::Path>,
    cell_pixels: CellPixels,
    host_cols: u16,
) -> Result<PtyPane, String> {
    spawn_pane_env(id, cmd, &[], gw, gh, tx, cwd, cell_pixels, host_cols)
}

#[allow(clippy::too_many_arguments)]
fn spawn_pane_env(
    id: PaneId,
    cmd: &str,
    extra_env: &[(String, String)],
    gw: u16,
    gh: u16,
    tx: Sender<PaneMsg>,
    cwd: Option<&std::path::Path>,
    cell_pixels: CellPixels,
    host_cols: u16,
) -> Result<PtyPane, String> {
    let argv = if cmd.trim().is_empty() {
        vec![default_shell()]
    } else {
        shell_split(cmd)
    };
    spawn_pane_argv(id, argv, extra_env, gw, gh, tx, cwd, cell_pixels, host_cols)
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn spawn_pane_argv(
    id: PaneId,
    argv: Vec<String>,
    extra_env: &[(String, String)],
    gw: u16,
    gh: u16,
    tx: Sender<PaneMsg>,
    cwd: Option<&std::path::Path>,
    cell_pixels: CellPixels,
    host_cols: u16,
) -> Result<PtyPane, String> {
    let pty = native_pty_system();
    let size = cell_pixels.pty_size(gw, gh);
    let pair = pty.openpty(size).map_err(|e| format!("openpty: {e}"))?;
    let master = pair.master;
    let slave = pair.slave;
    if argv.is_empty() {
        return Err("empty command".into());
    }
    let mut cb = CommandBuilder::new(&argv[0]);
    for a in &argv[1..] {
        cb.arg(a);
    }
    if let Some(dir) = cwd {
        cb.cwd(dir);
    }
    for (k, v) in extra_env {
        cb.env(k, v);
    }
    cb.env("GWAE_PANE", id.to_string());
    if let Ok(exe) = std::env::current_exe() {
        cb.env("GWAE_BIN", exe);
    }
    cb.env("TERM", "xterm-256color");
    if host_cols > 0 {
        cb.env("GWAE_HOST_COLS", host_cols.to_string());
    }
    if let Some(sock) = crate::control::own_socket() {
        cb.env(crate::control::SOCKET_ENV, sock);
    }
    let child = slave.spawn_command(cb).map_err(|e| format!("spawn: {e}"))?;
    drop(slave);
    if let Some(p) = child.process_id() {
        crate::reap::register(p);
    }

    let mut reader = master
        .try_clone_reader()
        .map_err(|e| format!("reader: {e}"))?;
    let writer = master.take_writer().map_err(|e| format!("writer: {e}"))?;

    let tid = id;
    std::thread::spawn(move || {
        let mut buf = [0u8; 4096];
        loop {
            match reader.read(&mut buf) {
                Ok(0) | Err(_) => {
                    let _ = tx.send(PaneMsg::Exited(tid));
                    break;
                }
                Ok(n) => {
                    if tx.send(PaneMsg::Output(tid, buf[..n].to_vec())).is_err() {
                        break;
                    }
                }
            }
        }
    });

    master.resize(size).map_err(|e| format!("resize: {e}"))?;

    Ok(PtyPane {
        master: PaneIo::Owned(master),
        writer,
        child: PaneProc::Owned(child),
        grid: Vt100Grid::new(GridSize { cols: gw, rows: gh }),
        pty_size: size,
        alive: true,
        graphics_stream: Default::default(),
        graphics: Default::default(),
        legacy_images: Default::default(),
        image_view: None,
        promote_streak: 0,
        veil_until: None,
        veil_splash: None,
        image_activity: None,
    })
}

pub(crate) const AGENT_VEIL: std::time::Duration = std::time::Duration::from_secs(3);

#[allow(clippy::too_many_arguments)]
pub(crate) fn spawn_shell_with_input(
    id: PaneId,
    input: &str,
    extra_env: &[(String, String)],
    gw: u16,
    gh: u16,
    tx: Sender<PaneMsg>,
    cwd: Option<&std::path::Path>,
    cell_pixels: CellPixels,
    host_cols: u16,
) -> Result<PtyPane, String> {
    let mut pane = spawn_pane_env(id, "", extra_env, gw, gh, tx, cwd, cell_pixels, host_cols)?;
    pane.veil_until = Some(std::time::Instant::now() + AGENT_VEIL);
    let mut line = input.as_bytes().to_vec();
    line.push(b'\n');
    pane.writer
        .write_all(&line)
        .and_then(|_| pane.writer.flush())
        .map_err(|e| format!("typeahead: {e}"))?;
    Ok(pane)
}

#[cfg(unix)]
pub(crate) fn adopt_pane(
    id: PaneId,
    fd: std::os::fd::RawFd,
    pid: Option<u32>,
    cols: u16,
    rows: u16,
    tx: Sender<PaneMsg>,
) -> Result<PtyPane, String> {
    use std::os::fd::FromRawFd;

    if let Some(p) = pid {
        crate::reap::register(p);
    }

    let read_fd = unsafe { libc::dup(fd) };
    if read_fd == -1 {
        return Err(format!("dup pane fd: {}", std::io::Error::last_os_error()));
    }
    let reader_file = unsafe { std::fs::File::from_raw_fd(read_fd) };
    let write_fd = unsafe { libc::dup(fd) };
    if write_fd == -1 {
        return Err(format!("dup pane fd: {}", std::io::Error::last_os_error()));
    }
    let writer_file = unsafe { std::fs::File::from_raw_fd(write_fd) };

    let tid = id;
    let mut reader = reader_file;
    std::thread::spawn(move || {
        let mut buf = [0u8; 4096];
        loop {
            match reader.read(&mut buf) {
                Ok(0) | Err(_) => {
                    let _ = tx.send(PaneMsg::Exited(tid));
                    break;
                }
                Ok(n) => {
                    if tx.send(PaneMsg::Output(tid, buf[..n].to_vec())).is_err() {
                        break;
                    }
                }
            }
        }
    });

    Ok(PtyPane {
        master: PaneIo::Inherited(fd),
        writer: Box::new(writer_file),
        child: PaneProc::Adopted(pid),
        grid: Vt100Grid::new(GridSize { cols, rows }),
        pty_size: PtySize {
            cols,
            rows,
            pixel_width: 0,
            pixel_height: 0,
        },
        alive: true,
        graphics_stream: Default::default(),
        graphics: Default::default(),
        legacy_images: Default::default(),
        image_view: None,
        promote_streak: 0,
        veil_until: None,
        veil_splash: None,
        image_activity: None,
    })
}

#[must_use = "the pane sizes must be restored or every pane is left one row too tall"]
pub(crate) fn nudge_repaint(panes: &mut HashMap<PaneId, PtyPane>) -> RepaintRestore {
    let mut pending = Vec::new();
    for (id, p) in panes.iter_mut() {
        let grown = PtySize {
            rows: p.pty_size.rows.saturating_add(1),
            ..p.pty_size
        };
        if p.master.resize(grown).is_ok() {
            pending.push((*id, p.pty_size));
            p.pty_size = grown;
        }
    }
    RepaintRestore {
        pending,
        at: Instant::now() + REPAINT_SETTLE,
    }
}

pub(crate) const REPAINT_SETTLE: std::time::Duration = std::time::Duration::from_millis(400);

#[derive(Debug)]
pub(crate) struct RepaintRestore {
    pending: Vec<(PaneId, PtySize)>,
    at: Instant,
}

impl Default for RepaintRestore {
    fn default() -> Self {
        Self {
            pending: Vec::new(),
            at: Instant::now(),
        }
    }
}

impl RepaintRestore {
    pub(crate) fn is_pending(&self) -> bool {
        !self.pending.is_empty()
    }

    pub(crate) fn covers(&self, id: PaneId) -> bool {
        self.pending.iter().any(|(pid, _)| *pid == id)
    }

    pub(crate) fn due_at(&self) -> Instant {
        self.at
    }

    pub(crate) fn maybe_apply(&mut self, panes: &mut HashMap<PaneId, PtyPane>) -> bool {
        if self.pending.is_empty() || Instant::now() < self.at {
            return false;
        }
        for (id, size) in self.pending.drain(..) {
            if let Some(p) = panes.get_mut(&id) {
                if p.master.resize(size).is_ok() {
                    p.pty_size = size;
                }
            }
        }
        true
    }
}

pub(crate) fn pane_grid_sizes(
    layout: &Layout,
    host: GridSize,
    cfg: &Config,
) -> Vec<(PaneId, GridSize)> {
    layout
        .rows
        .iter()
        .flat_map(|r| &r.columns)
        .flat_map(|col| {
            let sizes =
                column_grid_sizes(col.width, col.panes.len(), host, 0, true, chrome_rows(cfg));
            col.panes.iter().copied().zip(sizes).map(|(pid, size)| {
                (
                    pid,
                    GridSize {
                        cols: size.cols.max(2),
                        rows: size.rows.max(1),
                    },
                )
            })
        })
        .collect()
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn sync_panes(
    layout: &mut Layout,
    panes: &mut HashMap<PaneId, PtyPane>,
    tx: &Sender<PaneMsg>,
    geometry: (GridSize, CellPixels),
    typeahead: &mut HashMap<PaneId, crate::control::SpawnSpec>,
    cwd: Option<&std::path::Path>,
    focused_cwd: Option<&std::path::Path>,
    cfg: &Config,
) -> Result<(), String> {
    let mut wanted: Vec<PaneId> = Vec::new();
    for row in &layout.rows {
        for col in &row.columns {
            for pid in &col.panes {
                wanted.push(*pid);
            }
        }
    }
    panes.retain(|pid, pane| {
        if wanted.contains(pid) {
            true
        } else {
            kill_pane_tree(&mut pane.child);
            false
        }
    });
    for (pid, size) in pane_grid_sizes(layout, geometry.0, cfg) {
        if panes.contains_key(&pid) {
            continue;
        }
        if let Some(spec) = typeahead.remove(&pid) {
            if let Some(argv) = spec.argv.clone() {
                let pane = spawn_pane_argv(
                    pid,
                    argv,
                    &spec.env,
                    size.cols,
                    size.rows,
                    tx.clone(),
                    spec.cwd.as_deref().or(focused_cwd).or(cwd),
                    geometry.1,
                    geometry.0.cols,
                )?;
                panes.insert(pid, pane);
                tracing::debug!(pid, "spawned requested program directly");
                continue;
            }
            if spec.input.trim().is_empty() {
                let pane = spawn_pane_env(
                    pid,
                    "",
                    &spec.env,
                    size.cols,
                    size.rows,
                    tx.clone(),
                    spec.cwd.as_deref().or(focused_cwd).or(cwd),
                    geometry.1,
                    geometry.0.cols,
                )?;
                panes.insert(pid, pane);
                continue;
            }
            let pane = spawn_shell_with_input(
                pid,
                &spec.input,
                &spec.env,
                size.cols,
                size.rows,
                tx.clone(),
                spec.cwd.as_deref().or(focused_cwd).or(cwd),
                geometry.1,
                geometry.0.cols,
            )?;
            panes.insert(pid, pane);
            tracing::debug!(pid, "spawned shell with typeahead");
            continue;
        }
        let pane = spawn_pane(
            pid,
            "",
            size.cols,
            size.rows,
            tx.clone(),
            focused_cwd.or(cwd),
            geometry.1,
            geometry.0.cols,
        )?;
        panes.insert(pid, pane);
        tracing::debug!(pid, "spawned pane");
    }
    Ok(())
}

#[cfg(test)]
#[cfg(unix)]
mod tests {
    use super::*;

    #[test]
    fn session_membership_is_by_sid_not_ancestry() {
        let sids = [(1, 1), (100, 100), (101, 100), (102, 100), (200, 200)];
        let sid_of = |pid| sids.iter().find(|(p, _)| *p == pid).map(|(_, s)| *s);
        let pids: Vec<u32> = sids.iter().map(|(p, _)| *p).collect();
        assert_eq!(members_of_session(100, &pids, sid_of), vec![101, 102]);
    }

    #[test]
    fn session_membership_refuses_init_and_vanished_pids() {
        let pids = [1, 5, 6];
        assert!(members_of_session(1, &pids, |_| Some(1)).is_empty());
        assert!(members_of_session(0, &pids, |_| Some(0)).is_empty());
        assert_eq!(
            members_of_session(5, &pids, |p| (p == 6).then_some(5)),
            vec![6]
        );
    }

    #[test]
    fn live_setsid_child_is_outside_our_session() {
        use std::os::unix::process::CommandExt;
        let mut leader = std::process::Command::new("/bin/sh");
        leader.args([
            "-c",
            "sleep 30 & perl -MPOSIX -e 'fork and exit; setsid() or die; exec @ARGV' sleep 31 & wait",
        ]);
        unsafe {
            leader.pre_exec(|| {
                libc::setsid();
                Ok(())
            });
        }
        let mut leader = leader.spawn().unwrap();
        let lpid = leader.id();
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        while session_members(lpid).is_empty() && std::time::Instant::now() < deadline {
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
        let find_daemon = || {
            std::process::Command::new("pgrep")
                .args(["-f", "^sleep 31$"])
                .output()
                .ok()
                .and_then(|o| {
                    String::from_utf8_lossy(&o.stdout)
                        .lines()
                        .next()
                        .and_then(|l| l.trim().parse::<u32>().ok())
                })
        };
        let mut daemon = find_daemon();
        while daemon.is_none() && std::time::Instant::now() < deadline {
            std::thread::sleep(std::time::Duration::from_millis(50));
            daemon = find_daemon();
        }
        std::thread::sleep(std::time::Duration::from_millis(100));
        let members = session_members(lpid);
        unsafe {
            libc::kill(-(lpid as libc::pid_t), libc::SIGKILL);
            if let Some(d) = daemon {
                libc::kill(d as libc::pid_t, libc::SIGKILL);
            }
        }
        let _ = leader.wait();
        let daemon = daemon.expect("setsid child never started");
        assert!(
            !members.is_empty(),
            "the plain job is in the leader's session"
        );
        assert!(
            !members.contains(&daemon),
            "a setsid daemon left the session and must not be reaped"
        );
    }

    #[test]
    fn owned_and_inherited_pty_resize_preserve_pixel_dimensions() {
        let pair = native_pty_system().openpty(PtySize::default()).unwrap();
        let owned = PaneIo::Owned(pair.master);
        let size = CellPixels {
            width: 8,
            height: 16,
        }
        .pty_size(38, 22);
        owned.resize(size).unwrap();
        let PaneIo::Owned(ref master) = owned else {
            unreachable!()
        };
        assert_eq!(master.get_size().unwrap(), size);

        let inherited = PaneIo::Inherited(owned.raw_fd().unwrap());
        let next = CellPixels {
            width: 10,
            height: 20,
        }
        .pty_size(78, 28);
        inherited.resize(next).unwrap();
        assert_eq!(master.get_size().unwrap(), next);
    }

    #[test]
    fn reload_nudge_repaints_with_no_bytes_and_restores_the_size() {
        use std::io::Write;
        use std::sync::{Arc, Mutex};

        #[derive(Clone, Default)]
        struct Sink(Arc<Mutex<Vec<u8>>>);
        impl Write for Sink {
            fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
                self.0.lock().unwrap().extend_from_slice(bytes);
                Ok(bytes.len())
            }
            fn flush(&mut self) -> std::io::Result<()> {
                Ok(())
            }
        }

        let pair = native_pty_system().openpty(PtySize::default()).unwrap();
        let size = PtySize {
            rows: 24,
            cols: 80,
            pixel_width: 0,
            pixel_height: 0,
        };
        pair.master.resize(size).expect("set initial size");
        let sink = Sink::default();
        let mut panes = HashMap::from([(
            1u64,
            PtyPane {
                master: PaneIo::Owned(pair.master),
                writer: Box::new(sink.clone()),
                child: PaneProc::Adopted(None),
                grid: Vt100Grid::new(GridSize { cols: 80, rows: 24 }),
                pty_size: size,
                alive: true,
                graphics_stream: Default::default(),
                graphics: Default::default(),
                legacy_images: Default::default(),
                image_view: None,
                promote_streak: 0,
                veil_until: None,
                veil_splash: None,
                image_activity: None,
            },
        )]);

        let mut restore = nudge_repaint(&mut panes);
        let grown = match &panes[&1].master {
            PaneIo::Owned(m) => m.get_size().expect("size after nudge"),
            #[cfg(unix)]
            PaneIo::Inherited(_) => unreachable!("owned in this test"),
        };
        assert_eq!(
            grown.rows,
            size.rows + 1,
            "the nudge must change the size for real; an identical size is a \
             no-op that leaves the pane blank"
        );
        assert!(restore.is_pending(), "the restore must still be owed");

        assert!(
            !restore.maybe_apply(&mut panes),
            "the restore must wait: applied immediately, the child never sees \
             two distinct sizes and never repaints"
        );
        std::thread::sleep(REPAINT_SETTLE + std::time::Duration::from_millis(20));
        assert!(restore.maybe_apply(&mut panes), "the restore must fire");
        let back = match &panes[&1].master {
            PaneIo::Owned(m) => m.get_size().expect("size after restore"),
            #[cfg(unix)]
            PaneIo::Inherited(_) => unreachable!("owned in this test"),
        };
        assert_eq!(
            (back.rows, back.cols),
            (size.rows, size.cols),
            "the pane must end at its true size, or the frame no longer fits"
        );
        assert!(!restore.is_pending(), "the restore must be consumed once");

        assert!(
            sink.0.lock().unwrap().is_empty(),
            "the reload repaint must send no input bytes to the child: any \
             byte here is a keystroke the child may act on (Ctrl-L cleared \
             jcode's transcript, which is the bug this replaced)"
        );
    }

    #[test]
    fn the_restore_covers_every_pane_and_tolerates_one_disappearing() {
        fn pane(size: PtySize) -> PtyPane {
            let pair = native_pty_system().openpty(PtySize::default()).unwrap();
            pair.master.resize(size).expect("size");
            PtyPane {
                master: PaneIo::Owned(pair.master),
                writer: Box::new(std::io::sink()),
                child: PaneProc::Adopted(None),
                grid: Vt100Grid::new(GridSize {
                    cols: size.cols,
                    rows: size.rows,
                }),
                pty_size: size,
                alive: true,
                graphics_stream: Default::default(),
                graphics: Default::default(),
                legacy_images: Default::default(),
                image_view: None,
                promote_streak: 0,
                veil_until: None,
                veil_splash: None,
                image_activity: None,
            }
        }

        let size = PtySize {
            rows: 30,
            cols: 100,
            pixel_width: 0,
            pixel_height: 0,
        };
        let mut panes: HashMap<PaneId, PtyPane> = (1u64..=4).map(|id| (id, pane(size))).collect();

        let mut restore = nudge_repaint(&mut panes);
        for id in 1u64..=4 {
            let grown = match &panes[&id].master {
                PaneIo::Owned(m) => m.get_size().expect("size"),
                #[cfg(unix)]
                PaneIo::Inherited(_) => unreachable!(),
            };
            assert_eq!(
                grown.rows,
                size.rows + 1,
                "pane {id} must be nudged too: a reload with several agents \
                 must not repaint only the first"
            );
        }

        panes.remove(&3);
        std::thread::sleep(REPAINT_SETTLE + std::time::Duration::from_millis(20));
        assert!(
            restore.maybe_apply(&mut panes),
            "a closed pane must not cancel the restore for the others"
        );
        for id in [1u64, 2, 4] {
            let back = match &panes[&id].master {
                PaneIo::Owned(m) => m.get_size().expect("size"),
                #[cfg(unix)]
                PaneIo::Inherited(_) => unreachable!(),
            };
            assert_eq!(
                (back.rows, back.cols),
                (size.rows, size.cols),
                "pane {id} must be restored to its true size"
            );
        }
    }

    #[test]
    fn a_fresh_session_owes_no_repaint_restore() {
        let mut restore = RepaintRestore::default();
        let mut panes: HashMap<PaneId, PtyPane> = HashMap::new();
        assert!(!restore.is_pending());
        assert!(
            !restore.maybe_apply(&mut panes),
            "a default restore must never claim to have done anything"
        );
    }

    #[cfg(unix)]
    mod graphics_feed_tests {
        use super::super::super::input::focused_pane;
        use super::super::super::render::tests::no_map;
        use super::super::super::render::{render_frame, render_frame_with_images};
        use super::*;
        use crate::geometry::CellPixels;
        use crate::theme::Palette;
        use gwae_term::{Size as GridSize, TermGrid, Vt100Grid};
        use std::io::Write;
        use std::sync::{Arc, Mutex};

        #[derive(Clone, Default)]
        struct Replies(Arc<Mutex<Vec<u8>>>);

        impl Replies {
            fn bytes(&self) -> Vec<u8> {
                self.0.lock().unwrap().clone()
            }
        }

        impl Write for Replies {
            fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
                self.0.lock().unwrap().extend_from_slice(bytes);
                Ok(bytes.len())
            }

            fn flush(&mut self) -> std::io::Result<()> {
                Ok(())
            }
        }

        fn pane_with_replies() -> (PtyPane, Replies) {
            let replies = Replies::default();
            let mut grid = Vt100Grid::new(GridSize { cols: 20, rows: 10 });
            grid.set_cell_size(8, 16);
            (
                PtyPane {
                    master: PaneIo::Inherited(-1),
                    writer: Box::new(replies.clone()),
                    child: PaneProc::Adopted(None),
                    grid,
                    pty_size: CellPixels {
                        width: 8,
                        height: 16,
                    }
                    .pty_size(20, 10),
                    alive: true,
                    graphics_stream: Default::default(),
                    graphics: Default::default(),
                    legacy_images: Default::default(),
                    image_view: None,
                    promote_streak: 0,
                    veil_until: None,
                    veil_splash: None,
                    image_activity: None,
                },
                replies,
            )
        }

        #[test]
        fn native_overlay_is_visible_over_styled_text_and_no_host_means_no_placeholders() {
            let (mut pane, _) = pane_with_replies();
            feed_pane_output(
                &mut pane,
                b"\x1b[?25l\x1b[1;4;7mX\x1b[H\x1b_Ga=T,i=7,f=24,s=1,v=1,C=1;AQID\x1b\\",
                true,
                true,
            );
            let layout = Layout::new(1);
            let pid = focused_pane(&layout).unwrap();
            let mut panes = HashMap::from([(pid, pane)]);
            let mut out = Vec::new();
            let mut host = crate::graphics_host::Host::default();
            host.begin();
            render_frame_with_images(
                &mut out,
                &layout,
                &mut panes,
                80,
                24,
                0,
                &Palette::default(),
                &no_map(),
                None,
                Some(&mut host),
            );
            let cell = out[81];
            assert_eq!(cell.ch, crate::graphics_host::PLACEHOLDER);
            assert!(!cell.style.bold && !cell.style.underline && !cell.style.inverse);
            panes
                .get_mut(&pid)
                .unwrap()
                .grid
                .feed("\x1b[H\u{10eeee}\u{305}\u{305}".as_bytes());
            render_frame(
                &mut out,
                &layout,
                &mut panes,
                80,
                24,
                0,
                &Palette::default(),
                &no_map(),
                None,
            );
            assert!(out
                .iter()
                .all(|c| c.ch != crate::graphics_host::PLACEHOLDER));
        }

        #[test]
        fn veil_lifts_when_an_inline_program_draws_an_image() {
            let (mut pane, _) = pane_with_replies();
            pane.veil_until = Some(std::time::Instant::now() + std::time::Duration::from_secs(60));
            feed_pane_output(&mut pane, b"$ pdfpane a.pdf\r\n", true, false);
            assert!(pane.veiled());
            feed_pane_output(
                &mut pane,
                b"\x1b_Ga=T,i=7,f=24,s=1,v=1,C=1;AQID\x1b\\",
                true,
                false,
            );
            assert!(!pane.veiled());
            assert!(pane.veil_until.is_none());
        }

        #[test]
        fn veil_lifts_for_pdfpane_virtual_placements() {
            let (mut pane, _) = pane_with_replies();
            pane.veil_until = Some(std::time::Instant::now() + std::time::Duration::from_secs(60));
            feed_pane_output(&mut pane, b"$ pdfpane a.pdf\r\n\x1b[?25l", true, true);
            assert!(pane.veiled());
            feed_pane_output(
                &mut pane,
                concat!(
                    "\x1b_Ga=T,U=1,t=d,f=100,q=2,i=9,s=1,v=1,c=2,r=2,p=1,m=1;",
                    "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mP8z8BQ\x1b\\",
                    "\x1b_Gq=2,m=0;DwAEhQGAhKmMIQAAAABJRU5ErkJggg==\x1b\\",
                    "\x1b_Ga=p,U=1,i=9,p=1,c=2,r=2,q=2\x1b\\",
                )
                .as_bytes(),
                true,
                true,
            );
            assert!(!pane.veiled());
        }

        #[test]
        fn image_activity_token_tracks_commits_placements_and_clears() {
            let (mut pane, _) = pane_with_replies();
            assert_eq!(pane.image_activity, None);
            feed_pane_output(&mut pane, b"hello", true, true);
            assert_eq!(pane.image_activity, None);
            feed_pane_output(
                &mut pane,
                b"\x1b_Ga=T,i=7,f=24,s=1,v=1,C=1;AQID\x1b\\",
                true,
                true,
            );
            assert_eq!(pane.image_activity, Some(1));
            feed_pane_output(
                &mut pane,
                b"\x1b_Ga=q,i=7,f=24,s=1,v=1;AQID\x1b\\",
                true,
                true,
            );
            assert_eq!(pane.image_activity, Some(1));
            assert!(pane.graphics.source(7).is_some());
            feed_pane_output(&mut pane, b"\x1b_Ga=p,i=7,C=1\x1b\\", true, true);
            assert_eq!(pane.image_activity, Some(2));
            feed_pane_output(&mut pane, b"\x1b[?1049h", true, true);
            assert_eq!(pane.image_activity, None);
        }

        #[test]
        fn promotion_disabled_never_promotes_even_on_sustained_commits() {
            let (mut pane, _) = pane_with_replies();
            for id in [7, 8, 9] {
                feed_pane_output(
                    &mut pane,
                    format!("\x1b_Ga=T,i={id},f=24,s=1,v=1,C=1;AQID\x1b\\").as_bytes(),
                    true,
                    false,
                );
            }
            assert_eq!(pane.image_view, None);
            assert_eq!(pane.promote_streak(), 0);
            assert!(pane.image_activity.is_some());
            assert!(pane.graphics.source(9).is_some());
        }

        #[test]
        fn sustained_native_commits_promote_to_image_view() {
            let (mut pane, _) = pane_with_replies();
            assert_eq!(pane.image_view, None);
            feed_pane_output(
                &mut pane,
                b"\x1b_Ga=T,i=7,f=24,s=1,v=1,C=1;AQID\x1b\\",
                true,
                true,
            );
            assert_eq!(pane.image_view, None);
            assert_eq!(pane.promote_streak(), 1);
            feed_pane_output(
                &mut pane,
                b"\x1b_Ga=T,i=8,f=24,s=1,v=1,C=1;AQID\x1b\\",
                true,
                true,
            );
            assert_eq!(
                pane.image_view,
                Some(ImageView {
                    promoted_at: pane.image_activity.unwrap(),
                    commits: 2,
                })
            );
            feed_pane_output(
                &mut pane,
                b"\x1b_Ga=T,i=9,f=24,s=1,v=1,C=1;AQID\x1b\\",
                true,
                true,
            );
            assert_eq!(pane.image_view.unwrap().commits, 2);
        }

        #[test]
        fn queries_placements_and_single_thumbnails_never_promote() {
            let (mut pane, _) = pane_with_replies();
            feed_pane_output(
                &mut pane,
                b"\x1b_Ga=T,i=7,f=24,s=1,v=1,C=1;AQID\x1b\\",
                true,
                true,
            );
            feed_pane_output(
                &mut pane,
                b"\x1b_Ga=q,i=7,f=24,s=1,v=1;AQID\x1b\\",
                true,
                true,
            );
            feed_pane_output(&mut pane, b"\x1b_Ga=p,i=7,C=1\x1b\\", true, true);
            assert_eq!(pane.image_view, None);
            assert_eq!(pane.promote_streak(), 1);
            feed_pane_output(
                &mut pane,
                b"\x1b_Ga=T,U=1,q=2,i=7,p=1,f=24,s=1,v=1,c=1,r=1;AQID\x1b\\",
                true,
                true,
            );
            assert_eq!(pane.image_view, None);
        }

        #[test]
        fn text_screen_change_demotes_and_resets_the_streak() {
            let (mut pane, _) = pane_with_replies();
            for id in [7, 8] {
                feed_pane_output(
                    &mut pane,
                    format!("\x1b_Ga=T,i={id},f=24,s=1,v=1,C=1;AQID\x1b\\").as_bytes(),
                    true,
                    true,
                );
            }
            assert!(pane.image_view.is_some());
            feed_pane_output(&mut pane, b"\x1b[?1049h", true, true);
            assert_eq!(pane.image_view, None);
            assert_eq!(pane.promote_streak(), 0);
            assert_eq!(pane.image_activity, None);
            for id in [7, 8] {
                feed_pane_output(
                    &mut pane,
                    format!("\x1b_Ga=T,i={id},f=24,s=1,v=1,C=1;AQID\x1b\\").as_bytes(),
                    true,
                    true,
                );
            }
            assert!(pane.image_view.is_some());
        }

        #[test]
        fn native_eviction_pressure_leaves_legacy_images_alone() {
            let (mut pane, _) = pane_with_replies();
            for id in 2..2 + crate::graphics::MAX_IMAGES as u32 {
                feed_pane_output(&mut pane, b"\x1b_Ga=d,d=a\x1b\\", true, true);
                feed_pane_output(
                    &mut pane,
                    format!("\x1b_Ga=T,i={id},f=24,s=1,v=1,C=1;AQID\x1b\\").as_bytes(),
                    true,
                    true,
                );
            }
            feed_pane_output(
                &mut pane,
                b"\x1b_Ga=T,U=1,q=2,i=7,p=1,f=24,s=1,v=2,c=1,r=1,m=1;AAAA\x1b\\",
                true,
                true,
            );
            feed_pane_output(&mut pane, b"\x1b_Gm=0;BAUG\x1b\\", true, true);
            assert!(pane
                .graphics
                .source(2 + crate::graphics::MAX_IMAGES as u32 - 1)
                .is_some());
            assert_eq!(pane.graphics.placements().len(), 1);
        }

        #[test]
        fn dispatcher_replaces_native_source_only_after_successful_legacy_commit() {
            let (mut pane, _) = pane_with_replies();
            feed_pane_output(
                &mut pane,
                b"\x1b_Ga=T,i=7,f=24,s=1,v=1,C=1;AQID\x1b\\",
                true,
                true,
            );
            feed_pane_output(
                &mut pane,
                b"\x1b_Ga=T,U=1,q=2,i=7,p=1,f=24,s=1,v=2,c=1,r=1,m=1;AAAA\x1b\\",
                true,
                true,
            );
            assert!(pane.graphics.source(7).is_some());
            feed_pane_output(&mut pane, b"\x1b_Gm=0;BAUG\x1b\\", true, true);
            assert!(pane.graphics.source(7).is_none());
            feed_pane_output(
                &mut pane,
                b"\x1b_Ga=T,i=7,f=24,s=1,v=1,C=1;AQID\x1b\\",
                true,
                true,
            );
            assert!(pane.graphics.source(7).is_some());
            pane.grid
                .feed("\x1b[H\x1b[38;2;0;0;7m\x1b[58;2;0;0;1m\u{10eeee}\u{305}\u{305}".as_bytes());
            let mut host = crate::graphics_host::Host::default();
            host.begin();
            pane.legacy_images.begin_row();
            assert_eq!(
                pane.legacy_images
                    .cell(1, pane.grid.cell(0, 0), &mut host)
                    .ch,
                ' '
            );
            assert!(
                host.pending.is_empty(),
                "replaced legacy source cannot be uploaded"
            );
        }

        #[test]
        fn mixed_text_and_apcs_use_each_command_cursor_at_every_split() {
            let input = concat!(
                "aé",
                "\x1b_Ga=T,i=1,f=24,s=1,v=1,C=1;AAAA\x1b\\",
                "XY\x1b[4;6H",
                "\x1b_Ga=T,i=2,f=24,s=1,v=1,C=1;AQID\x1b\\",
                "Z"
            )
            .as_bytes();
            for split in 0..=input.len() {
                let (mut pane, replies) = pane_with_replies();
                feed_pane_output(&mut pane, &input[..split], true, true);
                feed_pane_output(&mut pane, &input[split..], true, true);
                let placements = pane.graphics.placements();
                assert_eq!(placements.len(), 2, "split {split}");
                assert_eq!(
                    (placements[0].row, placements[0].col),
                    (0, 2),
                    "split {split}"
                );
                assert_eq!(
                    (placements[1].row, placements[1].col),
                    (3, 5),
                    "split {split}"
                );
                assert_eq!(pane.grid.cursor_position(), (3, 6), "split {split}");
                assert_eq!(pane.grid.cell(0, 0).ch, 'a');
                assert_eq!(pane.grid.cell(1, 0).ch, 'é');
                assert_eq!(pane.grid.cell(2, 0).ch, 'X');
                assert_eq!(pane.grid.cell(3, 0).ch, 'Y');
                assert_eq!(pane.grid.cell(5, 3).ch, 'Z');
                assert_eq!(&**pane.graphics.source(2).unwrap().pixels, &[1, 2, 3]);
                assert_eq!(
                    replies.bytes(),
                    b"\x1b_Gi=1;OK\x1b\\\x1b_Gi=2;OK\x1b\\",
                    "split {split}"
                );
                assert!(pane.grid.take_pty_replies().is_empty());
            }
        }

        #[test]
        fn graphics_cursor_advance_precedes_following_text_and_cursor_query() {
            let input = b"ab\x1b_Ga=T,i=4,f=24,s=1,v=1,c=3,r=2;AAAA\x1b\\Z\x1b[6n";
            for split in 0..=input.len() {
                let (mut pane, replies) = pane_with_replies();
                feed_pane_output(&mut pane, &input[..split], true, true);
                feed_pane_output(&mut pane, &input[split..], true, true);
                let placement = &pane.graphics.placements()[0];
                assert_eq!((placement.row, placement.col), (0, 2), "split {split}");
                assert_eq!((placement.pixel_width, placement.pixel_height), (24, 32));
                assert_eq!(pane.grid.cell(5, 2).ch, 'Z', "split {split}");
                assert_eq!(pane.grid.cursor_position(), (2, 6), "split {split}");
                assert_eq!(
                    replies.bytes(),
                    b"\x1b_Gi=4;OK\x1b\\\x1b[3;7R",
                    "split {split}"
                );
            }
        }

        #[test]
        fn final_image_chunk_uses_final_cursor_and_only_then_acknowledges() {
            let first = b"\x1b[2;3H\x1b_Ga=T,i=9,f=24,s=2,v=2,C=1,m=1;AAAA\x1b\\BEFORE";
            let last = b"\x1b[8;12H\x1b_Gm=0;/wAAAP8AAAD/\x1b\\!\x1b[6n";
            for split in 0..=last.len() {
                let (mut pane, replies) = pane_with_replies();
                feed_pane_output(&mut pane, first, true, true);
                assert!(replies.bytes().is_empty());
                assert!(pane.graphics.source(9).is_none());
                assert!(pane.graphics.placements().is_empty());
                feed_pane_output(&mut pane, &last[..split], true, true);
                feed_pane_output(&mut pane, &last[split..], true, true);
                let placement = &pane.graphics.placements()[0];
                assert_eq!((placement.row, placement.col), (7, 11), "split {split}");
                assert_eq!(pane.graphics.source(9).unwrap().pixels.len(), 12);
                assert_eq!(pane.grid.cell(11, 7).ch, '!');
                assert_eq!(pane.grid.cursor_position(), (7, 12));
                assert_eq!(
                    replies.bytes(),
                    b"\x1b_Gi=9;OK\x1b\\\x1b[8;13R",
                    "split {split}"
                );
            }
        }

        #[test]
        fn graphics_and_terminal_query_replies_keep_exact_stream_order() {
            let input = concat!(
                "\x1b[14t",
                "\x1b_Ga=q,i=31,f=24,s=1,v=1;AAAA\x1b\\",
                "\x1b[16t\x1b[18t\x1b[c\x1b[5n\x1b[3;7H\x1b[6n",
                "\x1b_Ga=t,i=2,f=24,s=1,v=1;AQID\x1b\\",
                "\x1b[16tXY\x1b[6n",
                "\x1b_Ga=q,i=32,f=24,s=1,v=1;AAAA\x1b\\"
            )
            .as_bytes();
            let expected = concat!(
                "\x1b[4;160;160t\x1b_Gi=31;OK\x1b\\",
                "\x1b[6;16;8t\x1b[8;10;20t\x1b[?6c\x1b[0n\x1b[3;7R",
                "\x1b_Gi=2;OK\x1b\\\x1b[6;16;8t\x1b[3;9R\x1b_Gi=32;OK\x1b\\"
            )
            .as_bytes();
            for split in 0..=input.len() {
                let (mut pane, replies) = pane_with_replies();
                feed_pane_output(&mut pane, &input[..split], true, true);
                feed_pane_output(&mut pane, &input[split..], true, true);
                assert_eq!(replies.bytes(), expected, "split {split}");
                assert!(pane.grid.take_pty_replies().is_empty());
            }
            let (mut pane, replies) = pane_with_replies();
            for byte in input {
                feed_pane_output(&mut pane, std::slice::from_ref(byte), true, true);
            }
            assert_eq!(replies.bytes(), expected, "one byte per read");
        }

        #[test]
        fn exact_tdf_probe_is_acknowledged_only_when_graphics_are_enabled() {
            let input = b"\x1b_Gi=31,s=1,v=1,a=q,t=d,f=24;AAAA\x1b\\\x1b[c\x1b[16t\x1b[5n";
            for enabled in [false, true] {
                for split in 0..=input.len() {
                    let (mut pane, replies) = pane_with_replies();
                    feed_pane_output(&mut pane, &input[..split], enabled, true);
                    feed_pane_output(&mut pane, &input[split..], enabled, true);
                    let expected: &[u8] = if enabled {
                        b"\x1b_Gi=31;OK\x1b\\\x1b[?6c\x1b[6;16;8t\x1b[0n"
                    } else {
                        b"\x1b[?6c\x1b[6;16;8t\x1b[0n"
                    };
                    assert_eq!(
                        replies.bytes(),
                        expected,
                        "enabled={enabled}, split {split}"
                    );
                    assert!(
                        pane.graphics.source(31).is_none(),
                        "a query never stores pixels"
                    );
                    assert!(pane.graphics.placements().is_empty());
                    assert_eq!(pane.grid.cursor_position(), (0, 0));
                    assert_eq!(pane.grid.visible_text(), "");
                }
            }
        }

        #[test]
        fn separate_panes_reuse_ids_without_cross_routing_partial_streams_or_replies() {
            let (first, first_replies) = pane_with_replies();
            let (second, second_replies) = pane_with_replies();
            let mut panes = HashMap::from([(11u64, first), (22u64, second)]);
            feed_pane_output(
                panes.get_mut(&11).unwrap(),
                b"\x1b_Ga=T,i=7,f=24,s=1,v=2,C=1,m=1;AA",
                true,
                true,
            );
            feed_pane_output(
                panes.get_mut(&22).unwrap(),
                b"\x1b[5;7H\x1b_Ga=T,i=7,f=24,s=1,v=1,C=1;AQID\x1b\\\x1b[6n",
                true,
                true,
            );
            assert!(first_replies.bytes().is_empty());
            assert!(panes[&11].graphics.source(7).is_none());
            let second_expected = b"\x1b_Gi=7;OK\x1b\\\x1b[5;7R";
            assert_eq!(second_replies.bytes(), second_expected);
            feed_pane_output(panes.get_mut(&11).unwrap(), b"AA\x1b\\", true, true);
            assert!(
                first_replies.bytes().is_empty(),
                "a non-final chunk never acknowledges"
            );
            feed_pane_output(
                panes.get_mut(&11).unwrap(),
                b"\x1b[3;4H\x1b_Gm=0;BAUG\x1b\\\x1b[6n",
                true,
                true,
            );
            assert_eq!(first_replies.bytes(), b"\x1b_Gi=7;OK\x1b\\\x1b[3;4R");
            assert_eq!(second_replies.bytes(), second_expected);
            assert_eq!(
                &**panes[&11].graphics.source(7).unwrap().pixels,
                &[0, 0, 0, 4, 5, 6]
            );
            assert_eq!(&**panes[&22].graphics.source(7).unwrap().pixels, &[1, 2, 3]);
            let first_placement = &panes[&11].graphics.placements()[0];
            let second_placement = &panes[&22].graphics.placements()[0];
            assert_eq!((first_placement.row, first_placement.col), (2, 3));
            assert_eq!((second_placement.row, second_placement.col), (4, 6));
            feed_pane_output(
                panes.get_mut(&11).unwrap(),
                b"\x1b_Ga=d,d=A;\x1b\\",
                true,
                true,
            );
            assert!(panes[&11].graphics.source(7).is_none());
            assert!(panes[&11].graphics.placements().is_empty());
            assert!(panes[&22].graphics.source(7).is_some());
            assert_eq!(panes[&22].graphics.placements().len(), 1);
            assert_eq!(second_replies.bytes(), second_expected);
        }

        #[test]
        fn alternate_screen_enter_and_leave_in_one_text_event_clear_graphics() {
            for mode in [47, 1047, 1049] {
                let (mut pane, _) = pane_with_replies();
                feed_pane_output(
                    &mut pane,
                    b"\x1b_Ga=T,i=1,f=24,s=1,v=1,C=1;AAAA\x1b\\",
                    true,
                    true,
                );
                feed_pane_output(
                    &mut pane,
                    b"\x1b_Ga=T,i=9,f=24,s=1,v=2,C=1,m=1;AAAA\x1b\\",
                    true,
                    true,
                );
                assert!(pane.graphics.source(1).is_some());
                assert_eq!(pane.graphics.placements().len(), 1);
                let text = format!("\x1b[?{mode}hALT\x1b[?{mode}l");
                let events = crate::graphics_stream::Stream::default().feed(text.as_bytes());
                assert_eq!(
                    events,
                    vec![crate::graphics_stream::Event::Text(
                        text.as_bytes().to_vec()
                    )]
                );
                let epoch = pane.grid.screen_epoch();
                feed_pane_output(&mut pane, text.as_bytes(), true, true);
                assert!(!pane.grid.alternate_screen(), "mode {mode}");
                assert_ne!(pane.grid.screen_epoch(), epoch, "mode {mode}");
                assert!(pane.graphics.source(1).is_none(), "mode {mode}");
                assert!(pane.graphics.placements().is_empty(), "mode {mode}");
                feed_pane_output(&mut pane, b"\x1b_Gm=0;AQID\x1b\\", true, true);
                assert!(pane.graphics.source(9).is_none(), "mode {mode}");
                assert!(pane.graphics.placements().is_empty(), "mode {mode}");
            }
        }

        #[test]
        fn ris_clears_visible_and_pending_graphics_at_every_split() {
            let reset = b"\x1bc";
            for split in 0..=reset.len() {
                let (mut pane, _) = pane_with_replies();
                feed_pane_output(
                    &mut pane,
                    b"\x1b_Ga=T,i=1,f=24,s=1,v=1,C=1;AAAA\x1b\\",
                    true,
                    true,
                );
                feed_pane_output(
                    &mut pane,
                    b"\x1b_Ga=T,i=9,f=24,s=1,v=2,C=1,m=1;AAAA\x1b\\",
                    true,
                    true,
                );
                assert!(pane.graphics.source(1).is_some());
                feed_pane_output(&mut pane, &reset[..split], true, true);
                feed_pane_output(&mut pane, &reset[split..], true, true);
                assert!(pane.graphics.source(1).is_none(), "split {split}");
                assert!(pane.graphics.placements().is_empty(), "split {split}");
                feed_pane_output(&mut pane, b"\x1b_Gm=0;AQID\x1b\\", true, true);
                assert!(pane.graphics.source(9).is_none(), "split {split}");
                assert!(pane.graphics.placements().is_empty(), "split {split}");
            }
        }

        #[test]
        fn cancelling_an_opaque_apc_keeps_grid_and_graphics_parser_synchronized() {
            let input = b"A\x1b_Xopaque\x1b_Ga=T,i=3,f=24,s=1,v=1,C=1;AAAA\x1b\\B\x1b[6n";
            for split in 0..=input.len() {
                let (mut pane, replies) = pane_with_replies();
                feed_pane_output(&mut pane, &input[..split], true, true);
                feed_pane_output(&mut pane, &input[split..], true, true);
                assert_eq!(pane.grid.visible_text(), "AB", "split {split}");
                let placement = &pane.graphics.placements()[0];
                assert_eq!((placement.row, placement.col), (0, 1));
                assert_eq!(
                    replies.bytes(),
                    b"\x1b_Gi=3;OK\x1b\\\x1b[1;3R",
                    "split {split}"
                );
            }
        }

        #[test]
        fn discarded_oversized_continuation_cannot_commit_a_partial_image() {
            let (mut pane, replies) = pane_with_replies();
            feed_pane_output(
                &mut pane,
                b"\x1b_Ga=T,i=1,f=24,s=1,v=1,C=1;AQID\x1b\\",
                true,
                true,
            );
            feed_pane_output(
                &mut pane,
                b"\x1b_Ga=t,i=9,f=24,s=1,v=1,m=1;\x1b\\",
                true,
                true,
            );
            let mut oversized = b"\x1b_Gm=1;".to_vec();
            oversized.extend(std::iter::repeat_n(b'A', 64 * 1024));
            oversized.extend_from_slice(b"\x1b\\");
            feed_pane_output(&mut pane, &oversized, true, true);
            feed_pane_output(&mut pane, b"\x1b_Gm=0;AAAA\x1b\\Z\x1b[6n", true, true);
            assert!(
                pane.graphics.source(9).is_none(),
                "dropping an oversized continuation must invalidate the pending transfer"
            );
            assert!(
                !replies
                    .bytes()
                    .windows(b"\x1b_Gi=9;OK".len())
                    .any(|s| s == b"\x1b_Gi=9;OK"),
                "an image with discarded payload cannot be acknowledged as successful"
            );
            assert_eq!(&**pane.graphics.source(1).unwrap().pixels, &[1, 2, 3]);
            assert_eq!(pane.graphics.placements().len(), 1);
            assert_eq!(pane.grid.visible_text(), "Z");
            assert!(replies.bytes().ends_with(b"\x1b[1;2R"));
        }
    }
}
