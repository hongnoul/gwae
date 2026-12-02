use super::pty::{spawn_shell_with_input, Splash};
use super::render::chrome_rows;
use super::*;
use std::time::Duration;

const WARM_ID_BASE: PaneId = 1 << 48;
const WARM_STARTUP_DELAY: Duration = Duration::from_millis(1500);
const WARM_REFILL_DELAY: Duration = Duration::from_millis(400);
const WARM_RETRY_DELAY: Duration = Duration::from_secs(10);

const SPLASH_SETTLE: Duration = Duration::from_millis(1200);
const SPLASH_VEIL: Duration = Duration::from_secs(10);

struct WarmAgent {
    born: Instant,
    id: PaneId,
    pane: PtyPane,
    cwd: Option<std::path::PathBuf>,
    agent: String,
}

const DESTRUCTIVE_HOLD_WINDOW: Duration = Duration::from_millis(500);
const AUTO_REPEAT_GAP: Duration = Duration::from_millis(110);

fn expand_cmd_tildes(cmd: &str) -> String {
    let home = crate::config::home_dir();
    cmd.split_whitespace()
        .map(|w| match (w == "~" || w.starts_with("~/"), &home) {
            (true, Some(h)) => {
                let rest = w.trim_start_matches('~').trim_start_matches('/');
                if rest.is_empty() {
                    h.clone()
                } else {
                    h.join(rest)
                }
            }
            _ => std::path::PathBuf::from(w),
        })
        .map(|p| p.to_string_lossy().into_owned())
        .collect::<Vec<_>>()
        .join(" ")
}

pub(crate) fn agent_line(agent: &str) -> String {
    let agent = agent.trim();
    if agent.is_empty() {
        agent_gateway_cmd()
    } else {
        agent.to_string()
    }
}

#[allow(clippy::implicit_hasher)]
fn snapshot_session(
    layout: &Layout,
    panes: &HashMap<PaneId, PtyPane>,
    spawn_dir: Option<&std::path::Path>,
) -> crate::session::SessionState {
    let mut ids: Vec<PaneId> = layout.panes.keys().copied().collect();
    ids.sort_unstable();
    let records = ids
        .into_iter()
        .map(|pid| crate::session::PaneRecord {
            id: pid,
            cwd: panes
                .get(&pid)
                .and_then(|p| p.child.process_id())
                .and_then(crate::session::pid_cwd),
        })
        .collect();
    crate::session::SessionState {
        layout: layout.clone(),
        panes: records,
        spawn_dir: spawn_dir.map(|p| p.to_path_buf()),
    }
}

struct StripRunner {
    row: gwae_layout::RowId,
    cwd_file: std::path::PathBuf,
    chooser_file: std::path::PathBuf,
}

impl StripRunner {
    fn new(pid: PaneId, row: gwae_layout::RowId) -> Self {
        let base = std::env::temp_dir().join(format!("gwae-strip-{}-{pid}", std::process::id()));
        let r = StripRunner {
            row,
            cwd_file: base.with_extension("cwd"),
            chooser_file: base.with_extension("chosen"),
        };
        r.cleanup();
        r
    }

    fn env(&self) -> Vec<(String, String)> {
        vec![
            ("GWAE_CWD_FILE".into(), self.cwd_file.to_string_lossy().into_owned()),
            ("GWAE_CHOOSER_FILE".into(), self.chooser_file.to_string_lossy().into_owned()),
        ]
    }

    fn picked(&self) -> Option<std::path::PathBuf> {
        [&self.chooser_file, &self.cwd_file].iter().find_map(|f| {
            let text = std::fs::read_to_string(f).ok()?;
            let line = text.lines().map(str::trim).find(|l| !l.is_empty())?;
            let p = std::path::PathBuf::from(line);
            p.exists().then_some(p)
        })
    }

    fn dir_of(p: &std::path::Path) -> Option<std::path::PathBuf> {
        if p.is_dir() {
            Some(p.to_path_buf())
        } else {
            p.parent().filter(|d| d.is_dir()).map(|d| d.to_path_buf())
        }
    }

    fn cleanup(&self) {
        let _ = std::fs::remove_file(&self.cwd_file);
        let _ = std::fs::remove_file(&self.chooser_file);
    }
}

fn new_dir_picker(cfg: &Config, spawn_dir: Option<&std::path::Path>) -> DirPicker {
    let harness_label = crate::tui::shell_split(&cfg.agent)
        .first()
        .cloned()
        .unwrap_or_default();
    let hist = crate::spawndir::History::load();
    let all = crate::spawndir::candidates_with(spawn_dir, &cfg.agent_dir, &[], &[], &hist.paths());
    DirPicker::new(all, harness_label, spawn_dir.map(|p| p.to_path_buf()), hist)
}

fn focused_pane_cwd(
    layout: &Layout,
    panes: &HashMap<PaneId, PtyPane>,
    enabled: bool,
    hatchery_owner: Option<PaneId>,
) -> Option<std::path::PathBuf> {
    if !enabled {
        return None;
    }
    let pid = focused_pane(layout)?;
    if hatchery_owner == Some(pid) {
        return None;
    }
    let child = panes.get(&pid)?;
    let cwd = child.child.process_id().and_then(crate::session::pid_cwd)?;
    if cwd.is_dir() {
        Some(cwd)
    } else {
        None
    }
}

pub fn run_tui(command: Option<String>, cfg: Config, cli_dir: Option<String>) -> Result<(), i32> {
    use std::io;
    let mut cfg = cfg;
    let mut pal = cfg.palette();
    let mut stdout = io::stdout();
    #[cfg_attr(not(unix), allow(unused_variables))]
    let boot = Instant::now();
    crate::reap::install();
    let _reap_guard = crate::reap::Guard;
    enable_raw_mode().map_err(|e| {
        eprintln!("raw mode: {e}");
        1
    })?;
    if let Err(e) = execute!(stdout, EnterAlternateScreen, cursor::Hide) {
        eprintln!("enter alt screen: {e}");
        let _ = disable_raw_mode();
        return Err(1);
    }
    let _ = stdout.write_all(b"\x1b[?7l");
    let _ = stdout.flush();
    let kitty_env = std::env::var("GWAE_KITTY_KEYBOARD")
        .ok()
        .map(|v| v.trim().to_ascii_lowercase());
    let kitty_keyboard = match kitty_env.as_deref() {
        Some("0") | Some("false") | Some("off") | Some("no") => {
            tracing::info!("kitty keyboard protocol disabled via GWAE_KITTY_KEYBOARD=0");
            false
        }
        Some("1") | Some("true") | Some("on") | Some("yes") => matches!(
            execute!(
                stdout,
                PushKeyboardEnhancementFlags(
                    KeyboardEnhancementFlags::DISAMBIGUATE_ESCAPE_CODES
                        | KeyboardEnhancementFlags::REPORT_EVENT_TYPES
                        | KeyboardEnhancementFlags::REPORT_ALTERNATE_KEYS,
                )
            ),
            Ok(())
        ),
        _ if is_ghostty() => {
            tracing::info!(
                "kitty keyboard protocol skipped under Ghostty for Hangul IME (set GWAE_KITTY_KEYBOARD=1 to force)"
            );
            false
        }
        _ => matches!(
            execute!(
                stdout,
                PushKeyboardEnhancementFlags(
                    KeyboardEnhancementFlags::DISAMBIGUATE_ESCAPE_CODES
                        | KeyboardEnhancementFlags::REPORT_EVENT_TYPES
                        | KeyboardEnhancementFlags::REPORT_ALTERNATE_KEYS,
                )
            ),
            Ok(())
        ),
    };
    if kitty_keyboard {
        tracing::info!("kitty keyboard protocol enabled (bare Alt hover)");
    }
    if let Err(e) = execute!(stdout, EnableBracketedPaste, EnableMouseCapture) {
        tracing::warn!("enable paste/mouse: {e}");
    }
    let host_kitty_graphics = host_supports_kitty_graphics();
    if host_kitty_graphics {
        tracing::info!("host supports kitty graphics; pane image passthrough enabled");
    }
    let (cols, mut rows) = term_size().map_err(|e| {
        eprintln!("size: {e}");
        restore_terminal(&mut stdout, kitty_keyboard);
        1
    })?;
    let mut cols = cols.max(1);
    rows = rows.max(2);
    let mut cell_pixels = CellPixels::measure().unwrap_or_default();
    if std::env::var_os("GWAE_DEBUG_SIZE").is_some() {
        eprintln!("[gwae] initial terminal size -> {cols} cols x {rows} rows");
    }
    let mut spawn_dir: Option<std::path::PathBuf> =
        crate::spawndir::resolve(cli_dir.as_deref(), &cfg.agent_dir);
    {
        let raw = cli_dir
            .as_deref()
            .filter(|s| !s.trim().is_empty())
            .unwrap_or(cfg.spawn_dir());
        let fell_back = spawn_dir == crate::spawndir::inherited();
        if fell_back && !raw.trim().is_empty() {
            if let Err(e) = crate::spawndir::check(raw) {
                tracing::warn!("agent_dir: {e}; panes opened in gwae's cwd");
            }
        }
    }
    let handover = crate::reload::Handover::take();
    let session_path = crate::session::enabled()
        .then(crate::session::default_path)
        .flatten();
    let restored: Option<crate::session::SessionState> = match (&handover, &command) {
        (None, None) => session_path.as_deref().and_then(crate::session::load),
        _ => None,
    };
    let mut layout = match &handover {
        Some(h) => h.layout.clone(),
        None => match &restored {
            Some(s) if !s.layout.panes.is_empty() => s.layout.clone(),
            _ if !cfg.startup_pane.is_empty() => {
                Layout::with_widths(&cfg.startup_pane.iter().map(|p| p.width).collect::<Vec<_>>())
            }
            _ => Layout::new(cfg.startup_panes.max(1)),
        },
    };
    if let Some(h) = &handover {
        if h.spawn_dir.is_some() {
            spawn_dir = h.spawn_dir.clone();
        }
    }
    if let Some(s) = &restored {
        if let Some(dir) = &s.spawn_dir {
            if dir.is_dir() {
                spawn_dir = Some(dir.clone());
            }
        }
    }
    let update_slot = crate::update::spawn_check(cfg.update.check, cfg.update.source_detected());
    let (tx, rx) = channel::<PaneMsg>();
    let _control = {
        let tx = tx.clone();
        crate::control::listen(move |req| tx.send(PaneMsg::Control(req)).is_ok())
    };
    {
        let tx = tx.clone();
        std::thread::spawn(move || loop {
            match event::read() {
                Ok(ev) => {
                    if tx.send(PaneMsg::Input(ev)).is_err() {
                        break;
                    }
                }
                Err(e) => {
                    tracing::warn!("input forwarder: event read: {e}");
                    std::thread::sleep(std::time::Duration::from_millis(50));
                }
            }
        });
    }
    let mut panes: HashMap<PaneId, PtyPane> = HashMap::new();
    let initial = command.clone().unwrap_or_default();
    let initial_sizes: HashMap<_, _> = pane_grid_sizes(&layout, GridSize { cols, rows }, &cfg)
        .into_iter()
        .collect();
    let mut pane_ids: Vec<PaneId> = layout.panes.keys().copied().collect();
    pane_ids.sort_unstable();
    #[cfg(unix)]
    if let Some(h) = &handover {
        {
            for hp in &h.panes {
                match adopt_pane(hp.id, hp.fd, hp.pid, hp.cols, hp.rows, tx.clone()) {
                    Ok(p) => {
                        panes.insert(hp.id, p);
                    }
                    Err(e) => {
                        tracing::error!("adopt pane {}: {e}", hp.id);
                    }
                }
            }
        }
    }
    let reloading = handover.is_some();
    let restore_recs: HashMap<PaneId, crate::session::PaneRecord> = restored
        .as_ref()
        .map(|s| s.panes.iter().map(|r| (r.id, r.clone())).collect())
        .unwrap_or_default();
    let restoring = !restore_recs.is_empty();
    for (i, pid) in pane_ids.iter().enumerate() {
        if reloading {
            break;
        }
        let rec = restore_recs.get(pid);
        let cmd = if rec.is_some() {
            String::new()
        } else if i == 0 && !restoring {
            if initial.trim().is_empty() {
                let standing = cfg
                    .startup_pane
                    .first()
                    .map(|p| p.command.as_str())
                    .filter(|c| !c.trim().is_empty())
                    .unwrap_or(&cfg.startup_command);
                if !standing.trim().is_empty() {
                    expand_cmd_tildes(standing)
                } else {
                    String::new()
                }
            } else {
                initial.clone()
            }
        } else if !restoring {
            cfg.startup_pane
                .get(i)
                .map(|p| p.command.as_str())
                .filter(|c| !c.trim().is_empty())
                .map(expand_cmd_tildes)
                .unwrap_or_default()
        } else {
            String::new()
        };
        let pane_dir: Option<&std::path::Path> = match rec {
            Some(r) => r
                .cwd
                .as_deref()
                .filter(|d| d.is_dir())
                .or(spawn_dir.as_deref()),
            None => spawn_dir.as_deref(),
        };
        let size = initial_sizes[pid];
        match spawn_pane(
            *pid,
            &cmd,
            size.cols,
            size.rows,
            tx.clone(),
            pane_dir,
            cell_pixels,
            cols,
        ) {
            Ok(p) => {
                panes.insert(*pid, p);
            }
            Err(e) => {
                eprintln!("spawn: {e}");
                restore_terminal(&mut stdout, kitty_keyboard);
                return Err(1);
            }
        }
    }
    let mut frame: Vec<Cell> = Vec::new();
    let mut last: Vec<Cell> = Vec::new();
    let mut host_cursor_parked: Option<(u16, u16)> = None;
    let mut buf: Vec<u8> = Vec::new();
    let mut host_images = crate::graphics_host::Host::default();
    let mut dirty = true;
    let native_modifiers =
        native_modifier_poll_enabled(std::env::var("GWAE_NO_NATIVE_MODIFIERS").ok().as_deref());
    let mut bare_alt_held = false;
    let mut chord_alt_until: Option<Instant> = None;
    let mut destructive_held: Option<(KeyCode, KeyModifiers, Instant)> = None;
    let mut last_destructive_prev: Option<Instant> = None;
    let mut last_alt_held = false;
    let mut hud_active: bool = cfg.startup_hud && !reloading;
    let mut hud_plan: Option<HudPlan> = None;
    let mut typeahead: HashMap<PaneId, crate::control::SpawnSpec> = HashMap::new();
    let mut warm: Option<WarmAgent> = None;
    let mut warm_next_id: PaneId = WARM_ID_BASE;
    let mut warm_due: Option<Instant> = Some(Instant::now() + WARM_STARTUP_DELAY);
    let mut pane_alias: HashMap<PaneId, PaneId> = HashMap::new();
    let mut splash: Option<(String, Option<std::path::PathBuf>, std::sync::Arc<Splash>)> = None;
    let mut cold_agents: Vec<(PaneId, String, Option<std::path::PathBuf>)> = Vec::new();
    let mut explorers: HashMap<PaneId, StripRunner> = HashMap::new();
    let mut repaint_restore = RepaintRestore::default();
    if reloading {
        repaint_restore = nudge_repaint(&mut panes);
    }
    let mut last_title: String = String::new();
    let cfg_path = Config::default_path();
    let mut cfg_mtime = Config::mtime(&cfg_path);
    let mut reload_check = Instant::now();
    let mut session_save_check = Instant::now();
    let mut session_last_json: Option<String> = None;
    let mut session_ended = false;
    #[cfg(unix)]
    let hot_reload = crate::reload::enabled();
    #[cfg(unix)]
    let exe_path = crate::reload::own_path().ok();
    #[cfg(unix)]
    let mut exe_mtime = exe_path.as_deref().and_then(crate::reload::binary_mtime);
    #[cfg(unix)]
    let mut exe_changed_at: Option<Instant> = None;
    #[cfg(unix)]
    let auto_build = crate::reload::watch_enabled() && hot_reload;
    #[cfg(unix)]
    let mut src_mtime = auto_build.then(crate::reload::source_mtime).flatten();
    #[cfg(unix)]
    let mut src_changed_at: Option<Instant> = None;
    #[cfg(unix)]
    let mut build_child: Option<std::process::Child> = None;
    #[cfg(unix)]
    let mut build_output: Option<std::sync::Arc<std::sync::Mutex<String>>> = None;
    #[cfg(unix)]
    let mut build_phase: Option<crate::reload::BuildPhase> = None;
    #[cfg(unix)]
    let mut build_before: Option<std::time::SystemTime> = None;
    #[cfg(unix)]
    let mut build_cooldown_until: Option<Instant> = None;
    #[cfg(unix)]
    let mut build_error: Option<String> = None;
    #[cfg(unix)]
    let mut exec_attempts: Vec<Instant> = Vec::new();
    #[cfg(unix)]
    let mut watch_held: Option<String> = None;
    #[cfg(unix)]
    let mut exe_wait_start: Option<Instant> = None;
    let mut size_check = Instant::now();
    let mut last_activity = Instant::now();
    let mut dir_pick: Option<DirPicker> = None;
    let mut pick_auto = false;
    let mut pick_dismissed_row: Option<gwae_layout::RowId> = None;
    let mut quit_confirm = false;
    let mut selection: Option<Selection<PaneId>> = None;
    let mut needs_sync = false;
    let mut pending_focused_cwd: Option<std::path::PathBuf> = None;
    let mut hatchery_owner: Option<PaneId> = handover.as_ref().and_then(|h| h.hatchery_owner);
    let mut pending_input: std::collections::VecDeque<Event> = std::collections::VecDeque::new();

    'main: loop {
        let mut next_msg = if dirty || !pending_input.is_empty() {
            rx.try_recv().ok()
        } else {
            let mut tick = input_poll_interval(cfg.input_poll_ms, last_activity.elapsed());
            if let Some(due) = panes
                .values()
                .filter_map(|p| p.veil_until)
                .chain(warm_due.filter(|_| warm.is_none() && cfg.prewarm_agent))
                .min()
            {
                let until = due.saturating_duration_since(Instant::now());
                tick = tick.min(until.max(std::time::Duration::from_millis(1)));
            }
            if repaint_restore.is_pending() {
                let until = repaint_restore
                    .due_at()
                    .saturating_duration_since(Instant::now());
                tick = tick.min(until.max(std::time::Duration::from_millis(1)));
            }
            rx.recv_timeout(tick).ok()
        };
        while let Some(msg) = next_msg.take() {
            last_activity = Instant::now();
            match msg {
                PaneMsg::Input(ev) => {
                    pending_input.push_back(ev);
                }
                PaneMsg::Control(req) => {
                    let v = Viewport::new(cols);
                    let f = FollowScroll::default();
                    let prev = focused_pane(&layout);
                    let _ = layout.apply(Action::SpawnAgent, v, f);
                    match focused_pane(&layout).filter(|p| Some(*p) != prev) {
                        Some(pid) => {
                            typeahead.insert(pid, req.spec());
                            if let Some(p) = prev {
                                let _ = layout.apply(Action::FocusPane(p), v, f);
                            }
                            tracing::info!(pid, "control: opened requested pane");
                            needs_sync = true;
                            dirty = true;
                            req.respond(Ok(pid));
                        }
                        None => req.respond(Err("layout refused a new pane".into())),
                    }
                }
                PaneMsg::Output(pid, bytes) => {
                    let pid = pane_alias.get(&pid).copied().unwrap_or(pid);
                    if let Some(w) = warm.as_mut().filter(|w| w.id == pid) {
                        w.pane
                            .grid
                            .set_cell_size(cell_pixels.width, cell_pixels.height);
                        feed_pane_output(&mut w.pane, &bytes, host_kitty_graphics, false);
                    } else if let Some(p) = panes.get_mut(&pid) {
                        p.grid.set_cell_size(cell_pixels.width, cell_pixels.height);
                        feed_pane_output(
                            p,
                            &bytes,
                            host_kitty_graphics,
                            cfg.image_pane == crate::config::ImagePane::Auto,
                        );
                        dirty = true;
                    }
                }
                PaneMsg::Exited(pid) => {
                    let pid = pane_alias.remove(&pid).unwrap_or(pid);
                    if warm.as_ref().is_some_and(|w| w.id == pid) {
                        warm = None;
                        warm_due = Some(Instant::now() + WARM_RETRY_DELAY);
                        next_msg = rx.try_recv().ok();
                        continue;
                    }
                    if let Some(p) = panes.get_mut(&pid) {
                        p.alive = false;
                    }
                    if let Some(ex) = explorers.remove(&pid) {
                        pick_dismissed_row = Some(ex.row);
                        let picked = ex.picked();
                        let dir = picked.as_deref().and_then(StripRunner::dir_of);
                        if let Some(d) = &dir {
                            spawn_dir = Some(d.clone());
                            hatchery_owner = None;
                        }
                        let env = picked
                            .iter()
                            .map(|p| ("GWAE_PICKED".to_string(), p.to_string_lossy().into_owned()))
                            .chain(dir.iter().map(|d| {
                                ("GWAE_PICKED_DIR".to_string(), d.to_string_lossy().into_owned())
                            }))
                            .collect::<Vec<_>>();
                        let next = dir.clone().and_then(|d| {
                            let line = match cfg.empty_strip.then() {
                                crate::config::StripThen::Agent => agent_line(&cfg.agent),
                                crate::config::StripThen::Shell => String::new(),
                                crate::config::StripThen::Command(c) => c,
                                crate::config::StripThen::Nothing => return None,
                            };
                            Some((line, d))
                        });
                        let v = Viewport::new(cols);
                        let f = FollowScroll::default();
                        match (next, layout.locate_pane(pid)) {
                            (Some((line, d)), Some((row, col, _))) => {
                                if let Some(mut old) = panes.remove(&pid) {
                                    kill_pane_tree(&mut old.child);
                                }
                                if let Some(c) =
                                    layout.row_mut(row).and_then(|r| r.columns.get_mut(col))
                                {
                                    c.width = cfg.default_column_width;
                                }
                                let _ = layout.apply(Action::FocusPane(pid), v, f);
                                typeahead.insert(
                                    pid,
                                    crate::control::SpawnSpec {
                                        input: line,
                                        cwd: Some(d),
                                        env,
                                    },
                                );
                            }
                            _ => {
                                let _ = layout.apply(Action::ClosePane(pid), v, f);
                            }
                        }
                        ex.cleanup();
                        needs_sync = true;
                        dirty = true;
                        next_msg = rx.try_recv().ok();
                        continue;
                    }
                    let total = layout_pane_count(&layout);
                    let in_layout = layout.locate_pane(pid).is_some();
                    if in_layout && total <= 1 {
                        if let Some(path) = session_path.as_deref() {
                            crate::session::discard(path);
                        }
                        session_ended = true;
                        break 'main;
                    }
                    if in_layout {
                        let v = Viewport::new(cols);
                        let f = FollowScroll::default();
                        let _ = layout.apply(Action::ClosePane(pid), v, f);
                        needs_sync = true;
                    } else {
                        panes.remove(&pid);
                    }
                    dirty = true;
                }
            }
            next_msg = rx.try_recv().ok();
        }

        if repaint_restore.maybe_apply(&mut panes) {
            dirty = true;
        }

        if size_check.elapsed() >= SIZE_POLL {
            size_check = Instant::now();
            if let Some(measured) = CellPixels::measure() {
                cell_pixels = measured;
            }
            if refresh_size(&mut cols, &mut rows) {
                layout.clamp_scrolls(Viewport::new(cols));
                dirty = true;
            }
        }

        if session_path.is_some() && session_save_check.elapsed() >= crate::session::SAVE_POLL {
            session_save_check = Instant::now();
            let snap = snapshot_session(&layout, &panes, spawn_dir.as_deref());
            if let (Some(path), Some(json)) =
                (session_path.as_deref(), crate::session::serialize(&snap))
            {
                if session_last_json.as_deref() != Some(json.as_str()) {
                    match crate::session::save_serialized(path, &json) {
                        Ok(()) => session_last_json = Some(json),
                        Err(e) => tracing::warn!("session save: {e}"),
                    }
                }
            }
        }
        if reload_check.elapsed() >= CONFIG_POLL {
            reload_check = Instant::now();
            let now = Config::mtime(&cfg_path);
            if now != cfg_mtime {
                cfg_mtime = now;
                match Config::load_checked(&cfg_path) {
                    Ok(new) => {
                        cfg.adopt_appearance(new);
                        pal = cfg.palette();
                        dirty = true;
                    }
                    Err(e) => {
                        tracing::warn!("config error: {}", first_line(&e));
                        dirty = true;
                    }
                }
            }
        }
        #[cfg(unix)]
        if auto_build && watch_held.is_none() {
            if let Some(child) = build_child.as_mut() {
                match child.try_wait() {
                    Ok(Some(status)) => {
                        build_child = None;
                        let stderr_tail = build_output
                            .take()
                            .map(|log| crate::reload::build_log_tail(&log, 40))
                            .unwrap_or_default();
                        let outcome = crate::reload::build_outcome(
                            status.success(),
                            &stderr_tail,
                            exe_path.as_deref().unwrap_or(std::path::Path::new("")),
                            build_before,
                        );
                        build_phase = None;
                        match outcome {
                            crate::reload::BuildOutcome::Ready => {
                                build_error = None;
                                if let Some(exe) = exe_path.as_deref() {
                                    let _ = std::process::Command::new("codesign")
                                        .args(["-f", "-s", "-"])
                                        .arg(exe)
                                        .output();
                                }
                            }
                            crate::reload::BuildOutcome::Failed(msg) => {
                                if msg.is_empty() {
                                } else {
                                    build_error = Some(msg);
                                }
                                build_cooldown_until =
                                    Some(Instant::now() + std::time::Duration::from_secs(5));
                            }
                        }
                        dirty = true;
                    }
                    Ok(None) => {}
                    Err(_) => {
                        build_child = None;
                        build_output = None;
                        build_phase = None;
                    }
                }
            } else {
                let now_src = crate::reload::source_mtime();
                if now_src != src_mtime {
                    src_mtime = now_src;
                    src_changed_at = Some(Instant::now());
                } else if src_changed_at
                    .map(|t| t.elapsed() >= std::time::Duration::from_millis(500))
                    .unwrap_or(false)
                    && !build_cooldown_until
                        .map(|t| Instant::now() < t)
                        .unwrap_or(false)
                {
                    src_changed_at = None;
                    build_before = exe_path.as_deref().and_then(crate::reload::binary_mtime);
                    let mut cmd = std::process::Command::new("cargo");
                    cmd.args(["build", "--offline"])
                        .stdin(std::process::Stdio::null())
                        .stdout(std::process::Stdio::piped())
                        .stderr(std::process::Stdio::piped());
                    if let Some(exe) = exe_path.as_deref() {
                        if let Some(root) = exe
                            .parent()
                            .and_then(|p| p.parent())
                            .and_then(|p| p.parent())
                        {
                            cmd.current_dir(root);
                        }
                    }
                    match cmd.spawn() {
                        Ok(mut child) => {
                            build_output = Some(crate::reload::drain_build_output(&mut child));
                            build_child = Some(child);
                            build_phase = Some(crate::reload::BuildPhase::Building);
                            build_error = None;
                            dirty = true;
                        }
                        Err(_) => {
                            build_cooldown_until =
                                Some(Instant::now() + std::time::Duration::from_secs(5));
                        }
                    }
                }
            }
        }
        #[cfg(unix)]
        if hot_reload {
            if let Some(exe) = exe_path.as_deref() {
                let now = crate::reload::binary_mtime(exe);
                if now != exe_mtime {
                    exe_mtime = now;
                    exe_changed_at = Some(Instant::now());
                } else if exe_changed_at
                    .map(|t| t.elapsed() >= BINARY_SETTLE)
                    .unwrap_or(false)
                {
                    exe_changed_at = None;
                    exec_attempts.retain(|t| t.elapsed() < std::time::Duration::from_secs(60));
                    if exec_attempts.len() >= 3 {
                        watch_held =
                            Some("reload held: 3 execs in 60s — rebuild manually".to_string());
                        tracing::error!("hot reload held: crash-loop guard fired");
                        dirty = true;
                    } else {
                        let quiet =
                            last_activity.elapsed() >= std::time::Duration::from_millis(300);
                        let waited_long_enough =
                            exe_wait_start.get_or_insert(Instant::now()).elapsed()
                                >= std::time::Duration::from_secs(2);
                        if !quiet && !waited_long_enough {
                            exe_changed_at = Some(Instant::now());
                        } else {
                            exe_wait_start = None;
                            exec_attempts.push(Instant::now());
                            tracing::info!("hot reload: binary changed, execing new image");
                            let _ = stdout.write_all(&host_images.clear());
                            restore_terminal(&mut stdout, kitty_keyboard);
                            if let Some(mut w) = warm.take() {
                                kill_pane_tree(&mut w.pane.child);
                                warm_due = Some(Instant::now() + WARM_RETRY_DELAY);
                            }
                            match perform_reload(
                                &layout,
                                &panes,
                                spawn_dir.as_deref(),
                                hatchery_owner,
                                boot,
                            ) {
                                Ok(never) => match never {},
                                Err(e) => {
                                    tracing::error!("hot reload failed: {e}");
                                    if let Err(e) = re_enter_terminal(&mut stdout) {
                                        tracing::error!("restore after failed reload: {e}");
                                        break 'main;
                                    }
                                    last.clear();
                                    dirty = true;
                                }
                            }
                        }
                    }
                }
            }
        }

        if let Some(text) = update_slot.lock().ok().and_then(|mut g| g.take()) {
            tracing::info!("{text}");
        }

        if !pending_input.is_empty() {
            last_activity = Instant::now();
            'drain: loop {
                let ev: std::io::Result<Event> = match pending_input.pop_front() {
                    Some(ev) => Ok(ev),
                    None => break 'drain,
                };
                if hatchery_owner.is_some() && hatchery_owner != focused_pane(&layout) {
                    hatchery_owner = None;
                }
                match ev {
                    Ok(Event::Paste(text)) => {
                        selection.take_if(|s| !s.dragging);
                        hud_active = false;
                        dirty = true;
                        if quit_confirm {
                            quit_confirm = false;
                            continue;
                        }
                        if let Some(pick) = dir_pick.as_mut() {
                            let query = picker_paste_query(&text);
                            if !query.is_empty() {
                                pick.query.push_str(&query);
                                pick.sel = 0;
                            }
                            continue;
                        }
                        if let Some(p) = focused_pane(&layout).and_then(|pid| panes.get_mut(&pid)) {
                            let bracketed = p.grid.wants_bracketed_paste();
                            let bytes = select::paste_bytes(&text, bracketed);
                            if !bytes.is_empty() {
                                p.grid.scroll_to_bottom();
                                if let Err(e) =
                                    bytes.chunks(select::PASTE_CHUNK).try_for_each(|chunk| {
                                        p.writer.write_all(chunk).and_then(|()| p.writer.flush())
                                    })
                                {
                                    tracing::warn!("native paste: {e}");
                                }
                            }
                        }
                    }
                    Ok(Event::Key(ke))
                        if matches!(ke.kind, KeyEventKind::Press | KeyEventKind::Repeat) =>
                    {
                        let ke = apply_native_option(&ke, native_modifiers && macos_option_held());
                        let hud_was_active = hud_active;
                        if selection.take_if(|s| !s.dragging).is_some() {
                            dirty = true;
                        }
                        if hud_active {
                            hud_active = false;
                            dirty = true;
                        }
                        let bare_alt = is_alt_modifier(&ke);
                        if bare_alt {
                            if !bare_alt_held {
                                bare_alt_held = true;
                                dirty = true;
                            }
                        } else {
                            let alt_chord = ke.modifiers.contains(KeyModifiers::ALT)
                                || matches!(
                                    ke.code,
                                    KeyCode::Char('\u{2d9}')
                                        | KeyCode::Char('\u{2206}')
                                        | KeyCode::Char('\u{2da}')
                                        | KeyCode::Char('\u{ac}')
                                        | KeyCode::Char('\u{2026}')
                                        | KeyCode::Char('\u{153}')
                                        | KeyCode::Char('\u{d3}')
                                        | KeyCode::Char('\u{d4}')
                                        | KeyCode::Char('\u{f8ff}')
                                        | KeyCode::Char('\u{d2}')
                                        | KeyCode::Char('\u{192}')
                                        | KeyCode::Char('\u{2202}')
                                        | KeyCode::Char('\u{2211}')
                                        | KeyCode::Char('\u{222b}')
                                        | KeyCode::Char('\u{f7}')
                                        | KeyCode::Char('\u{bf}')
                                        | KeyCode::Char('\u{da}')
                                        | KeyCode::Char('\u{f8}')
                                );
                            if alt_chord {
                                chord_alt_until = Some(Instant::now() + Duration::from_millis(180));
                                dirty = true;
                            }
                        }
                        if quit_confirm {
                            let now = Instant::now();
                            let held = ke.kind == KeyEventKind::Repeat
                                || destructive_held.is_some_and(|(code, mods, at)| {
                                    code == ke.code
                                        && mods == ke.modifiers
                                        && now.duration_since(at) < DESTRUCTIVE_HOLD_WINDOW
                                });
                            if held {
                                destructive_held = Some((ke.code, ke.modifiers, now));
                                continue;
                            }
                            let confirmed = matches!(handle_key(&ke), Some(Cmd::Quit))
                                || matches!(ke.code, KeyCode::Enter);
                            if confirmed {
                                break 'main;
                            }
                            quit_confirm = false;
                            dirty = true;
                            continue;
                        }
                        let nav_is_noop = match handle_key(&ke) {
                            Some(Cmd::Act(
                                a @ (Action::FocusLeft
                                | Action::FocusRight
                                | Action::FocusUp
                                | Action::FocusDown
                                | Action::MovePaneLeft
                                | Action::MovePaneRight
                                | Action::MovePaneUp
                                | Action::MovePaneDown),
                            )) => {
                                let mut probe = layout.clone();
                                let _ =
                                    probe.apply(a, Viewport::new(cols), FollowScroll::default());
                                probe.focus.row == layout.focus.row
                                    && probe.rows.len() == layout.rows.len()
                            }
                            _ => false,
                        };
                        if pick_auto && dir_pick.is_some() && nav_is_noop {
                            continue;
                        }
                        if pick_auto
                            && dir_pick.is_some()
                            && (matches!(
                                ke.code,
                                KeyCode::Char('\u{2206}') | KeyCode::Char('\u{2da}')
                            ) || (ke.modifiers.contains(KeyModifiers::ALT)
                                && !matches!(
                                    ke.code,
                                    KeyCode::Char('s') | KeyCode::Char('\u{df}')
                                )))
                        {
                            dir_pick = None;
                            pick_auto = false;
                            pick_dismissed_row = Some(layout.focus.row);
                            dirty = true;
                        }
                        if let Some(pick) = dir_pick.as_mut() {
                            let alt = ke.modifiers.contains(KeyModifiers::ALT);
                            let mut chosen: Option<(std::path::PathBuf, bool)> = None;
                            let mut close = false;
                            if !pick.nav(&ke) {
                                match ke.code {
                                    KeyCode::Esc => close = true,
                                    KeyCode::Backspace => {
                                        pick.query.pop();
                                        pick.sel = 0;
                                    }
                                    KeyCode::Enter => {
                                        if let Some(c) = pick.current() {
                                            if !pick.drill(&c) {
                                                chosen = Some((c.path, false));
                                                close = true;
                                            }
                                        } else if pick.can_deepen() {
                                            pick.deepen();
                                        } else {
                                            close = true;
                                        }
                                    }
                                    KeyCode::Char('s') if alt => {
                                        if let Some(c) = pick.current() {
                                            chosen = Some((c.path, true));
                                        }
                                        close = true;
                                    }
                                    KeyCode::Char('\u{df}') => {
                                        if let Some(c) = pick.current() {
                                            chosen = Some((c.path, true));
                                        }
                                        close = true;
                                    }
                                    KeyCode::Char(c)
                                        if !alt
                                            && !ke.modifiers.contains(KeyModifiers::CONTROL) =>
                                    {
                                        pick.query.push(c);
                                        pick.sel = 0;
                                    }
                                    _ => {}
                                }
                            }
                            if let Some((path, _)) = &chosen {
                                pick.remember(path);
                            }
                            let harness_for_save = pick.harness_label.clone();
                            let on_empty_strip = layout.row_is_empty(layout.focus.row);
                            let spawn_into_strip =
                                (pick_auto || on_empty_strip) && chosen.is_some();
                            if close {
                                dir_pick = None;
                                if pick_auto || on_empty_strip {
                                    pick_dismissed_row = Some(layout.focus.row);
                                }
                                pick_auto = false;
                            }
                            if spawn_into_strip {
                                pending_input.push_front(Event::Key(
                                    crossterm::event::KeyEvent::new(
                                        KeyCode::Char('\u{2026}'),
                                        KeyModifiers::NONE,
                                    ),
                                ));
                            }
                            if let Some((path, save)) = chosen {
                                spawn_dir = Some(path.clone());
                                hatchery_owner = focused_pane(&layout);
                                let shown = crate::spawndir::tilde(&path);
                                if save {
                                    if let Err(e) =
                                        write_harness_dir(&cfg_path, &harness_for_save, &shown)
                                    {
                                        tracing::warn!("spawn dir save error: {e}");
                                    }
                                }
                                cfg_mtime = Config::mtime(&cfg_path);
                            }
                            dirty = true;
                            continue;
                        }
                        if let Some(cmd) = handle_key(&ke) {
                            let kills = matches!(cmd, Cmd::Act(Action::KillPane));
                            if kills {
                                let now = Instant::now();
                                last_destructive_prev = destructive_held
                                    .filter(|&(code, mods, _)| {
                                        code == ke.code && mods == ke.modifiers
                                    })
                                    .map(|(_, _, at)| at);
                                destructive_held = Some((ke.code, ke.modifiers, now));
                                while let Some(Event::Key(next)) = pending_input.front() {
                                    let next = apply_native_option(
                                        next,
                                        native_modifiers && macos_option_held(),
                                    );
                                    let same = next.code == ke.code
                                        && next.modifiers == ke.modifiers
                                        && next.kind != KeyEventKind::Release;
                                    if !same {
                                        break;
                                    }
                                    pending_input.pop_front();
                                }
                            } else if !cmd.is_repeatable() {
                                let now = Instant::now();
                                let held = ke.kind == KeyEventKind::Repeat
                                    || destructive_held.is_some_and(|(code, mods, at)| {
                                        code == ke.code
                                            && mods == ke.modifiers
                                            && now.duration_since(at) < AUTO_REPEAT_GAP
                                    });
                                last_destructive_prev = destructive_held
                                    .filter(|&(code, mods, _)| {
                                        code == ke.code && mods == ke.modifiers
                                    })
                                    .map(|(_, _, at)| at);
                                destructive_held = Some((ke.code, ke.modifiers, now));
                                if held {
                                    continue;
                                }
                            } else {
                                destructive_held = None;
                            }
                            match cmd {
                                Cmd::Quit => {
                                    quit_confirm = true;
                                    dirty = true;
                                }
                                Cmd::ToggleHud => {
                                    hud_active = !hud_was_active;
                                    dirty = true;
                                }
                                Cmd::DirPick => {
                                    dir_pick = Some(new_dir_picker(&cfg, spawn_dir.as_deref()));
                                    dirty = true;
                                }
                                Cmd::ScrollBack(d) => {
                                    if let Some(pid) = focused_pane(&layout) {
                                        if let Some(p) = panes.get_mut(&pid) {
                                            if p.grid.alternate_screen() {
                                                let key: &[u8] =
                                                    if d > 0 { b"\x1b[A" } else { b"\x1b[B" };
                                                for _ in 0..d.abs().min(20) {
                                                    let _ = p.writer.write_all(key);
                                                }
                                                let _ = p.writer.flush();
                                            } else if p.grid.scroll_by(d) {
                                                dirty = true;
                                            }
                                        }
                                    }
                                }
                                Cmd::Act(a) => {
                                    let v = Viewport::new(cols);
                                    let f = FollowScroll::default();
                                    if a == Action::KillPane && layout_pane_count(&layout) <= 1 {
                                        if last_destructive_prev.is_some_and(|at| {
                                            at.elapsed() < DESTRUCTIVE_HOLD_WINDOW + AUTO_REPEAT_GAP
                                        }) {
                                            continue;
                                        }
                                        break 'main;
                                    }
                                    if a == Action::SpawnAgent {
                                        let focused_cwd = focused_pane_cwd(
                                            &layout,
                                            &panes,
                                            cfg.spawn_follows_focused_cwd(),
                                            hatchery_owner,
                                        );
                                        let line = agent_line(&cfg.agent);
                                        let effective_cwd =
                                            focused_cwd.clone().or_else(|| spawn_dir.clone());
                                        let _ = layout.apply(a, v, f);
                                        warm_due = Some(Instant::now() + WARM_REFILL_DELAY);
                                        let ready = warm
                                            .take_if(|w| w.agent == line && w.cwd == effective_cwd);
                                        if let (Some(pid), Some(w)) = (focused_pane(&layout), ready)
                                        {
                                            if w.pane.grid.alternate_screen()
                                                && w.born.elapsed() >= SPLASH_SETTLE
                                            {
                                                splash = Some((
                                                    w.agent.clone(),
                                                    w.cwd.clone(),
                                                    std::sync::Arc::new(Splash::capture(
                                                        &w.pane.grid,
                                                    )),
                                                ));
                                            }
                                            pane_alias.insert(w.id, pid);
                                            panes.insert(pid, w.pane);
                                            tracing::debug!(pid, "adopted prewarmed agent pane");
                                        } else if let Some(pid) = focused_pane(&layout) {
                                            cold_agents.push((
                                                pid,
                                                line.clone(),
                                                effective_cwd.clone(),
                                            ));
                                            typeahead.insert(
                                                pid,
                                                crate::control::SpawnSpec {
                                                    input: agent_line(&cfg.agent),
                                                    ..Default::default()
                                                },
                                            );
                                        }
                                        pending_focused_cwd = focused_cwd;
                                        needs_sync = true;
                                        dirty = true;
                                        continue;
                                    }
                                    if matches!(a, Action::SplitBelow | Action::NewColumn) {
                                        pending_focused_cwd = focused_pane_cwd(
                                            &layout,
                                            &panes,
                                            cfg.spawn_follows_focused_cwd(),
                                            hatchery_owner,
                                        );
                                    }
                                    let _ = layout.apply(a, v, f);
                                    needs_sync = true;
                                    dirty = true;
                                    if a == Action::KillPane {
                                        break 'drain;
                                    }
                                }
                                Cmd::Input(bytes) => {
                                    if let Some(pid) = focused_pane(&layout) {
                                        if let Some(p) = panes.get_mut(&pid) {
                                            p.veil_until = None;
                                            if p.grid.scroll_to_bottom() {
                                                dirty = true;
                                            }
                                            let _ = p.writer.write_all(&bytes);
                                            let _ = p.writer.flush();
                                        }
                                    }
                                }
                                Cmd::None => {}
                            }
                        }
                    }
                    Ok(Event::Key(ke)) if ke.kind == KeyEventKind::Release => {
                        if !is_alt_modifier(&ke) {
                            destructive_held = None;
                        }
                        if is_alt_modifier(&ke) && bare_alt_held {
                            bare_alt_held = false;
                            chord_alt_until = None;
                            dirty = true;
                        } else if ke.modifiers.contains(KeyModifiers::ALT) || is_alt_modifier(&ke) {
                        }
                    }
                    Ok(Event::Mouse(me)) => {
                        if let Some(plan) = &hud_plan {
                            let r = plan.rect;
                            let on_panel = me.column >= r.x
                                && me.row >= r.y
                                && me.column < r.x.saturating_add(r.w)
                                && me.row < r.y.saturating_add(r.h);
                            if on_panel {
                                if matches!(me.kind, MouseEventKind::Down(MouseButton::Left)) {
                                    if let Some(pid) = hud_pane_at(plan, me.column, me.row) {
                                        if focused_pane(&layout) != Some(pid) {
                                            let v = Viewport::new(cols);
                                            let f = FollowScroll::default();
                                            let _ = layout.apply(Action::FocusPane(pid), v, f);
                                            dirty = true;
                                        }
                                    }
                                }
                                continue;
                            }
                        }
                        let chrome = chrome_rows(&cfg);
                        let views =
                            focused_pane_views_with_chrome(&layout, cols, rows, 0, true, chrome);
                        let hit = selection
                            .filter(|s| s.dragging)
                            .and_then(|s| clamped_pane_point(&views, s.pane, me.column, me.row))
                            .or_else(|| pane_at(&views, me.column, me.row));
                        let mut handled = false;
                        let hit_is_peek = hit
                            .and_then(|(pid, _, _)| {
                                views.iter().find(|v| v.pid == pid).map(|v| v.peek)
                            })
                            .unwrap_or(false);
                        if hit_is_peek {
                            if matches!(me.kind, MouseEventKind::Down(MouseButton::Left)) {
                                if let Some((pid, _, _)) = hit {
                                    if focused_pane(&layout) != Some(pid) {
                                        let v = Viewport::new(cols);
                                        let f = FollowScroll::default();
                                        let _ = layout.apply(Action::FocusPane(pid), v, f);
                                        dirty = true;
                                    }
                                }
                            }
                            handled = true;
                        } else if let Some((pid, gx, gy)) = hit {
                            let child_wants_mouse = panes
                                .get(&pid)
                                .map(|p| p.grid.wants_mouse())
                                .unwrap_or(false);
                            let continuing_selection = selection
                                .is_some_and(|s| s.dragging && s.pane == pid)
                                && matches!(
                                    me.kind,
                                    MouseEventKind::Drag(MouseButton::Left)
                                        | MouseEventKind::Up(MouseButton::Left)
                                );
                            let role = if continuing_selection {
                                MouseRole::Select
                            } else {
                                mouse_role(me.kind, me.modifiers, child_wants_mouse)
                            };
                            match role {
                                MouseRole::Wheel => {
                                    if let Some(p) = panes.get_mut(&pid) {
                                        if p.grid.alternate_screen() {
                                            let key = wheel_alt_screen_keys(me.kind);
                                            for _ in 0..WHEEL_SCROLL_LINES {
                                                let _ = p.writer.write_all(key);
                                            }
                                            let _ = p.writer.flush();
                                        } else if p.grid.scroll_by(wheel_scroll_delta(me.kind)) {
                                            dirty = true;
                                        }
                                    }
                                    handled = true;
                                }
                                MouseRole::Select => {
                                    let point = select::Point::new(gx, gy);
                                    match me.kind {
                                        MouseEventKind::Down(MouseButton::Left) => {
                                            if selection.is_some() {
                                                dirty = true;
                                            }
                                            selection = Some(Selection {
                                                pane: pid,
                                                anchor: point,
                                                cursor: point,
                                                dragging: true,
                                            });
                                            if focused_pane(&layout) != Some(pid) {
                                                let v = Viewport::new(cols);
                                                let f = FollowScroll::default();
                                                let _ = layout.apply(Action::FocusPane(pid), v, f);
                                                dirty = true;
                                            }
                                        }
                                        MouseEventKind::Drag(MouseButton::Left) => {
                                            if let Some(s) = selection.as_mut() {
                                                if s.dragging && s.cursor != point {
                                                    s.cursor = point;
                                                    dirty = true;
                                                }
                                            }
                                        }
                                        MouseEventKind::Up(MouseButton::Left) => {
                                            let Some(s) = selection.as_mut().filter(|s| s.dragging)
                                            else {
                                                continue;
                                            };
                                            s.cursor = point;
                                            s.dragging = false;
                                            let done = selection.filter(|s| !s.is_empty());
                                            match done {
                                                Some(s) => {
                                                    let text = panes
                                                        .get(&s.pane)
                                                        .map(|p| select::selected_text(&p.grid, &s))
                                                        .unwrap_or_default();
                                                    let _ = select::copy_to_clipboard(
                                                        &text,
                                                        &mut stdout,
                                                    );
                                                }
                                                None => selection = None,
                                            }
                                            dirty = true;
                                        }
                                        _ => {}
                                    }
                                    handled = true;
                                }
                                MouseRole::Forward | MouseRole::Local => {}
                            }
                        }
                        if let Some((pid, gx, gy)) = (!handled)
                            .then(|| pane_at(&views, me.column, me.row))
                            .flatten()
                        {
                            if matches!(me.kind, MouseEventKind::Down(MouseButton::Left))
                                && focused_pane(&layout) != Some(pid)
                            {
                                let v = Viewport::new(cols);
                                let f = FollowScroll::default();
                                let _ = layout.apply(Action::FocusPane(pid), v, f);
                                dirty = true;
                            }
                            if let Some(p) = panes.get_mut(&pid) {
                                if p.grid.wants_mouse() {
                                    if let Some(bytes) = sgr_mouse_report(&me, gx, gy) {
                                        let _ = p.writer.write_all(&bytes);
                                        let _ = p.writer.flush();
                                    }
                                }
                            }
                        }
                    }
                    Ok(Event::Resize(c, r)) => {
                        cols = c.max(1);
                        rows = r.max(2);
                        if let Some(measured) = CellPixels::measure() {
                            cell_pixels = measured;
                        }
                        layout.clamp_scrolls(Viewport::new(cols));
                        dirty = true;
                    }
                    Ok(_) => {}
                    Err(e) => {
                        tracing::warn!("event read: {e}");
                    }
                }
            }
        }

        for (pid, size) in pane_grid_sizes(&layout, GridSize { cols, rows }, &cfg) {
            if let Some(p) = panes.get_mut(&pid) {
                if p.grid.size() != size {
                    p.grid.resize(size);
                    dirty = true;
                }
                p.grid.set_cell_size(cell_pixels.width, cell_pixels.height);
                if repaint_restore.covers(pid) {
                    continue;
                }
                let pty_size = cell_pixels.pty_size(size.cols, size.rows);
                if p.pty_size != pty_size {
                    match p.master.resize(pty_size) {
                        Ok(()) => p.pty_size = pty_size,
                        Err(e) => tracing::warn!(pid, "resize pane: {e}"),
                    }
                    dirty = true;
                }
            }
        }

        let effective = focused_pane_cwd(&layout, &panes, true, hatchery_owner)
            .map(|p| {
                let home = std::env::var_os("HOME").map(std::path::PathBuf::from);
                match home.as_deref().and_then(|h| p.strip_prefix(h).ok()) {
                    Some(rest) if rest.as_os_str().is_empty() => "~".to_string(),
                    Some(rest) => format!("~/{}", rest.display()),
                    None => p.display().to_string(),
                }
            })
            .unwrap_or_else(|| "gwae".to_string());
        if effective != last_title {
            last_title = effective.clone();
            if let Err(e) = emit_title(&mut stdout, &effective) {
                tracing::warn!("set title: {e}");
            }
        }

        let now_for_hud = Instant::now();
        if panes
            .values()
            .any(|p| p.veil_until.is_some_and(|t| now_for_hud >= t))
        {
            dirty = true;
        }
        if let Some(t) = chord_alt_until {
            if now_for_hud >= t {
                chord_alt_until = None;
            }
        }
        let chord_alt_held = chord_alt_until.is_some();
        let effective_alt_held =
            bare_alt_held || chord_alt_held || (native_modifiers && macos_option_held());
        if effective_alt_held != last_alt_held {
            dirty = true;
            last_alt_held = effective_alt_held;
        }
        let strip_empty = layout.focused_row().is_some_and(|r| r.columns.is_empty());
        if !strip_empty {
            pick_dismissed_row = None;
        }
        if strip_empty && dir_pick.is_none() && pick_dismissed_row != Some(layout.focus.row) {
            let run = cfg.empty_strip.run();
            if let crate::config::StripRun::Command(line) = run {
                let row = layout.focus.row;
                let start = cfg
                    .empty_strip
                    .start_dir()
                    .or_else(|| spawn_dir.clone())
                    .or_else(|| std::env::current_dir().ok());
                let v = Viewport::new(cols);
                let _ = layout.apply(Action::SpawnAgent, v, FollowScroll::default());
                if let Some(pid) = focused_pane(&layout) {
                    if let Some(c) = layout
                        .row_mut(row)
                        .and_then(|r| r.columns.iter_mut().find(|c| c.panes.contains(&pid)))
                    {
                        c.width = cfg.empty_strip.width;

                    }
                    let _ = layout.apply(Action::FocusPane(pid), v, FollowScroll::default());
                    let ex = StripRunner::new(pid, row);
                    typeahead.insert(
                        pid,
                        crate::control::SpawnSpec {
                            input: line,
                            cwd: start,
                            env: ex.env(),
                        },
                    );
                    explorers.insert(pid, ex);
                }
                needs_sync = true;
            } else if run == crate::config::StripRun::Nothing {
                pick_dismissed_row = Some(layout.focus.row);
            } else {
                dir_pick = Some(new_dir_picker(&cfg, spawn_dir.as_deref()));
                pick_auto = true;
            }
            dirty = true;
        }
        if pick_auto && !strip_empty {
            dir_pick = None;
            pick_auto = false;
            dirty = true;
        }
        let show_hud = hud_active;
        let show_center_minimap = effective_alt_held && !hud_active && cfg.minimap.show;
        let hud_facts = if show_center_minimap && !show_hud {
            HudFacts {
                build: {
                    #[cfg(unix)]
                    {
                        if let Some(p) = build_phase {
                            Some(match p {
                                crate::reload::BuildPhase::Building => {
                                    crate::tui::BuildPill::Building
                                }
                                crate::reload::BuildPhase::Linking => {
                                    crate::tui::BuildPill::Linking
                                }
                                crate::reload::BuildPhase::Signing => {
                                    crate::tui::BuildPill::Signing
                                }
                            })
                        } else if build_error.as_deref().is_some_and(|s| !s.is_empty()) {
                            Some(crate::tui::BuildPill::Failed)
                        } else {
                            None
                        }
                    }
                    #[cfg(not(unix))]
                    {
                        None
                    }
                },
                held: {
                    #[cfg(unix)]
                    {
                        watch_held.clone()
                    }
                    #[cfg(not(unix))]
                    {
                        None
                    }
                },
            }
        } else {
            HudFacts::default()
        };
        hud_plan = (show_center_minimap && !show_hud)
            .then(|| plan_center_minimap(cols, rows, &layout, &cfg.minimap))
            .flatten();
        if host_kitty_graphics && host_images.refresh_due() {
            dirty = true;
        }
        macro_rules! run_sync {
            () => {{
                needs_sync = false;
                if let Err(e) = sync_panes(
                    &mut layout,
                    &mut panes,
                    &tx,
                    (GridSize { cols, rows }, cell_pixels),
                    &mut typeahead,
                    spawn_dir.as_deref(),
                    pending_focused_cwd.as_deref(),
                    &cfg,
                ) {
                    tracing::error!("sync panes: {e}");
                }
                pending_focused_cwd = None;
                for (pid, agent, cwd) in cold_agents.drain(..) {
                    let Some((s_agent, s_cwd, sp)) = splash.as_ref() else {
                        continue;
                    };
                    if *s_agent != agent || *s_cwd != cwd {
                        continue;
                    }
                    if let Some(p) = panes.get_mut(&pid) {
                        if p.grid.size() == sp.size && p.veil_until.is_some() {
                            p.veil_splash = Some(sp.clone());
                            p.veil_until = Some(Instant::now() + SPLASH_VEIL);
                        }
                    }
                }
                if let Some(w) = warm.as_mut() {
                    if !layout.panes.is_empty() && w.agent != agent_line(&cfg.agent) {
                        kill_pane_tree(&mut w.pane.child);
                        warm = None;
                    }
                }
                if host_kitty_graphics {
                    let live: std::collections::HashSet<u64> = panes.keys().copied().collect();
                    let deletes = host_images.retain_panes(&live);
                    if !deletes.is_empty() {
                        let _ = stdout.write_all(&deletes);
                        let _ = stdout.flush();
                    }
                }
            }};
        }
        if needs_sync && !cold_agents.is_empty() && splash.is_some() {
            run_sync!();
        }
        if dirty {
            host_images.begin();
            let host_cursor = render_frame_with_images(
                &mut frame,
                &layout,
                &mut panes,
                cols,
                rows,
                0,
                &pal,
                &cfg.minimap,
                selection.as_ref(),
                host_kitty_graphics.then_some(&mut host_images),
            );
            host_images.finish();
            if show_hud {
                draw_center_hud(&mut frame, cols, rows, &pal);
            }
            if show_center_minimap && !show_hud {
                if let Some(plan) = &hud_plan {
                    paint_center_minimap(&mut frame, cols, rows, &layout, plan, &pal, &hud_facts);
                }
            }
            if let Some(pick) = &dir_pick {
                draw_dir_picker(&mut frame, cols, rows, pick, &pal);
            }
            if quit_confirm {
                draw_quit_confirm(&mut frame, cols, rows, layout_pane_count(&layout), &pal);
            }
            buf.clear();
            paint(&mut buf, &frame, &last, cols, rows);
            let park = host_cursor.filter(|&p| Some(p) != host_cursor_parked);
            if !buf.is_empty() || !host_images.pending.is_empty() || park.is_some() {
                let _ = stdout.write_all(b"\x1b[?2026h");
                let _ = stdout.write_all(&host_images.pending);
                let _ = stdout.write_all(&buf);
                if let Some((sx, sy)) = host_cursor {
                    let _ = stdout.write_all(format!("\x1b[{};{}H", sy + 1, sx + 1).as_bytes());
                    host_cursor_parked = Some((sx, sy));
                } else {
                    host_cursor_parked = None;
                }
                let _ = stdout.write_all(b"\x1b[?2026l");
                let _ = stdout.flush();
                last = frame.clone();
            }
            dirty = false;
        }

        if let Some(w) = warm.as_ref() {
            let stale = splash.as_ref().is_none_or(|(agent, cwd, sp)| {
                *agent != w.agent || *cwd != w.cwd || sp.size != w.pane.grid.size()
            });
            if stale && w.pane.grid.alternate_screen() && w.born.elapsed() >= SPLASH_SETTLE {
                splash = Some((
                    w.agent.clone(),
                    w.cwd.clone(),
                    std::sync::Arc::new(Splash::capture(&w.pane.grid)),
                ));
            }
        }
        if warm.is_none()
            && cfg.prewarm_agent
            && !needs_sync
            && warm_due.is_some_and(|t| Instant::now() >= t)
        {
            warm_due = None;
            let line = agent_line(&cfg.agent);
            let cwd = focused_pane_cwd(
                &layout,
                &panes,
                cfg.spawn_follows_focused_cwd(),
                hatchery_owner,
            )
            .or_else(|| spawn_dir.clone());
            let size = {
                let mut probe = layout.clone();
                let _ = probe.apply(
                    Action::SpawnAgent,
                    Viewport::new(cols),
                    FollowScroll::default(),
                );
                focused_pane(&probe)
                    .filter(|pid| layout.locate_pane(*pid).is_none())
                    .and_then(|pid| {
                        pane_grid_sizes(&probe, GridSize { cols, rows }, &cfg)
                            .into_iter()
                            .find(|(p, _)| *p == pid)
                            .map(|(_, s)| s)
                    })
                    .unwrap_or(GridSize { cols, rows })
            };
            let id = warm_next_id;
            warm_next_id += 1;
            match spawn_shell_with_input(
                id,
                &line,
                &[],
                size.cols,
                size.rows,
                tx.clone(),
                cwd.as_deref(),
                cell_pixels,
                cols,
            ) {
                Ok(pane) => {
                    tracing::debug!(id, "prewarmed agent pane");
                    warm = Some(WarmAgent {
                        born: Instant::now(),
                        id,
                        pane,
                        cwd,
                        agent: line,
                    });
                }
                Err(e) => {
                    tracing::warn!("prewarm agent: {e}");
                    warm_due = Some(Instant::now() + WARM_RETRY_DELAY);
                }
            }
        }

        if needs_sync {
            run_sync!();
        }
    }

    if let Some(mut w) = warm.take() {
        kill_pane_tree(&mut w.pane.child);
    }
    if let Some(path) = session_path.as_deref().filter(|_| !session_ended) {
        if layout.panes.is_empty() {
            crate::session::discard(path);
        } else {
            let snap = snapshot_session(&layout, &panes, spawn_dir.as_deref());
            if let Some(json) = crate::session::serialize(&snap) {
                if let Err(e) = crate::session::save_serialized(path, &json) {
                    tracing::warn!("session save at quit: {e}");
                }
            }
        }
    }
    for p in panes.values_mut() {
        kill_pane_tree(&mut p.child);
    }
    crate::reap::reap_all();
    let _ = stdout.write_all(&host_images.clear());
    restore_terminal(&mut stdout, kitty_keyboard);
    Ok(())
}

#[cfg(test)]
mod tests {
    #[cfg(unix)]
    use super::super::render::focused_pane_views;
    use super::*;
    #[cfg(unix)]
    use crate::theme::Palette;

    #[test]
    fn configured_command_tildes_expand_to_home() {
        let home = crate::config::home_dir().unwrap();
        let h = home.to_string_lossy();
        assert_eq!(expand_cmd_tildes("yazi ~"), format!("yazi {h}"));
        assert_eq!(
            expand_cmd_tildes("yazi ~/git"),
            format!("yazi {}", home.join("git").to_string_lossy())
        );
        assert_eq!(expand_cmd_tildes("echo a~b"), "echo a~b");
        assert_eq!(expand_cmd_tildes("yazi"), "yazi");
    }

    #[cfg(unix)]
    #[test]
    fn four_quarter_panes_render_to_screen_edge_e2e() {
        use gwae_layout::{Preset, Width};
        let cols: u16 = 342;
        let rows: u16 = 8;
        let mut layout = Layout::new(1);
        if let Some(r) = layout.row_mut(layout.focus.row) {
            r.columns.clear();
        }
        let row = layout.focus.row;
        let fills = ['A', 'B', 'C', 'D'];
        let mut pids = Vec::new();
        for _ in fills {
            let p = layout.alloc_pane();
            layout.add_column(row, Width::Preset(Preset::Quarter), vec![p]);
            pids.push(p);
        }
        let ranges = layout
            .column_x_ranges(row, cols)
            .expect("ranges for the four-quarter row");
        assert_eq!(ranges.last().unwrap().1, cols as u32);

        let views = focused_pane_views(&layout, cols, rows, 0, true);
        let grid_w = |i: usize| {
            views
                .iter()
                .find(|v| v.col == i)
                .map(|v| v.grid_cols)
                .expect("view for column")
        };
        let (tx, rx) = channel::<PaneMsg>();
        let mut panes: HashMap<PaneId, PtyPane> = HashMap::new();
        for (i, pid) in pids.iter().enumerate() {
            let w = grid_w(i);
            let cmd = format!(
                "sh -c \"for i in $(seq 1 {w}); do printf '%s' {}; done; echo\"",
                fills[i]
            );
            let pane = spawn_pane(
                *pid,
                &cmd,
                w,
                rows,
                tx.clone(),
                None,
                CellPixels::default(),
                0,
            )
            .expect("spawn pane");
            panes.insert(*pid, pane);
        }
        let deadline = std::time::Instant::now() + Duration::from_secs(5);
        while std::time::Instant::now() < deadline {
            let done = pids.iter().enumerate().all(|(i, pid)| {
                let w = grid_w(i);
                panes
                    .get(pid)
                    .map(|p| p.grid.cell(w.saturating_sub(1), 0).ch == fills[i])
                    .unwrap_or(false)
            });
            if done {
                break;
            }
            match rx.recv_timeout(Duration::from_millis(100)) {
                Ok(PaneMsg::Output(pid, bytes)) => {
                    if let Some(p) = panes.get_mut(&pid) {
                        p.grid.feed(&bytes);
                    }
                }
                Ok(PaneMsg::Exited(_)) | Ok(PaneMsg::Input(_)) | Ok(PaneMsg::Control(_)) => {}
                Err(_) => {}
            }
        }

        let mut out = Vec::new();
        render_frame(
            &mut out,
            &layout,
            &mut panes,
            cols,
            rows,
            0,
            &Palette::default(),
            &crate::config::Minimap::default(),
            None,
        );
        let row1 = cols as usize;
        for (i, v) in views.iter().enumerate() {
            assert!(
                v.grid_cols <= v.rect.w,
                "pane {} grid wider than its paintable rect",
                fills[i]
            );
            for x in v.rect.x..v.rect.x + v.grid_cols {
                assert_eq!(
                    out[row1 + x as usize].ch,
                    fills[i],
                    "screen x={x} must show pane {} content",
                    fills[i]
                );
            }
        }
        assert_eq!(
            out[cols as usize - 1].ch,
            '╮',
            "the rightmost column's frame reaches the screen edge"
        );
        assert_eq!(
            out[row1 + cols as usize - 2].ch,
            'D',
            "pane D's content runs up to its frame"
        );
        for p in panes.values_mut() {
            kill_pane_tree(&mut p.child);
        }
    }

    #[cfg(unix)]
    #[test]
    fn widened_last_pane_wraps_at_logical_width_e2e() {
        use gwae_layout::{Action, FollowScroll, Preset, Viewport, Width};
        let cols: u16 = 80;
        let rows: u16 = 10;
        let mut layout = Layout::new(1);
        if let Some(r) = layout.row_mut(layout.focus.row) {
            r.columns.clear();
        }
        let row = layout.focus.row;
        let mut pids = Vec::new();
        for _ in 0..4 {
            let p = layout.alloc_pane();
            layout.add_column(row, Width::Preset(Preset::Quarter), vec![p]);
            pids.push(p);
        }
        layout.focus.column = 3;
        let vp = Viewport::new(cols);
        for _ in 0..2 {
            let _ = layout.apply(Action::CycleWidth, vp, FollowScroll::default());
        }
        let views = focused_pane_views(&layout, cols, rows, 0, true);
        let v = views.iter().find(|v| v.col == 3).unwrap();
        assert_eq!(v.grid_cols, 38, "pane 4 keeps its logical grid width");
        assert!(
            v.grid_cols <= v.rect.w,
            "every grid column must be paintable: grid {} vs rect {}",
            v.grid_cols,
            v.rect.w
        );

        let (tx, rx) = channel::<PaneMsg>();
        let cmd = format!("sh -c \"printf '%s' {}\"", "D".repeat(v.grid_cols as usize));
        let pane = spawn_pane(
            pids[3],
            &cmd,
            v.grid_cols,
            rows,
            tx.clone(),
            None,
            CellPixels::default(),
            0,
        )
        .expect("spawn pane");
        let mut panes: HashMap<PaneId, PtyPane> = HashMap::new();
        panes.insert(pids[3], pane);
        let deadline = std::time::Instant::now() + Duration::from_secs(5);
        while std::time::Instant::now() < deadline {
            let done = panes
                .get(&pids[3])
                .map(|p| p.grid.cell(v.grid_cols.saturating_sub(1), 0).ch == 'D')
                .unwrap_or(false);
            if done {
                break;
            }
            match rx.recv_timeout(Duration::from_millis(100)) {
                Ok(PaneMsg::Output(pid, bytes)) => {
                    if let Some(p) = panes.get_mut(&pid) {
                        p.grid.feed(&bytes);
                    }
                }
                Ok(PaneMsg::Exited(_)) | Ok(PaneMsg::Input(_)) | Ok(PaneMsg::Control(_)) => {}
                Err(_) => {}
            }
        }
        let p = panes.get(&pids[3]).expect("pane 4 live");
        assert_eq!(
            p.grid.cell(0, 0).ch,
            'D',
            "line starts at the first grid cell"
        );
        assert_eq!(
            p.grid.cell(v.grid_cols.saturating_sub(1), 0).ch,
            'D',
            "38-char line fills the logical row without wrapping early"
        );
        assert_eq!(
            p.grid.cell(0, 1).ch,
            ' ',
            "nothing spills to row 1: no early wrap at the visible width"
        );
        for p in panes.values_mut() {
            kill_pane_tree(&mut p.child);
        }
    }

    #[cfg(unix)]
    #[test]
    fn identical_grids_paint_identically_across_scroll_states_e2e() {
        use gwae_layout::{Action, FollowScroll, Preset, Viewport, Width};
        let cols: u16 = 342;
        let rows: u16 = 8;
        let n = 8usize;
        let mut layout = Layout::new(1);
        if let Some(r) = layout.row_mut(layout.focus.row) {
            r.columns.clear();
        }
        let row = layout.focus.row;
        let mut pids = Vec::new();
        for _ in 0..n {
            let p = layout.alloc_pane();
            layout.add_column(row, Width::Preset(Preset::Quarter), vec![p]);
            pids.push(p);
        }
        let (tx, _rx) = channel::<PaneMsg>();
        let mut panes: HashMap<PaneId, PtyPane> = HashMap::new();
        for pid in &pids {
            let pane = spawn_pane(
                *pid,
                "sleep 30",
                80,
                rows,
                tx.clone(),
                None,
                CellPixels::default(),
                0,
            )
            .expect("spawn pane");
            panes.insert(*pid, pane);
        }

        let vp = Viewport::new(cols);
        let f = FollowScroll::default();
        let mut out = Vec::new();
        let mut boundary_sets: Vec<(i32, Vec<u16>)> = Vec::new();
        let mut paint = |layout: &Layout, panes: &mut HashMap<PaneId, PtyPane>| -> Vec<u16> {
            render_frame(
                &mut out,
                layout,
                panes,
                cols,
                rows,
                0,
                &Palette::default(),
                &crate::config::Minimap::default(),
                None,
            );
            let y = 2usize;
            (0..cols)
                .filter(|x| out[y * cols as usize + *x as usize].ch == '│')
                .collect()
        };
        let mut boundary_scroll = 0;
        boundary_sets.push((boundary_scroll, paint(&layout, &mut panes)));
        for _ in 0..n - 1 {
            boundary_scroll = layout.apply(Action::FocusRight, vp, f).unwrap();
            boundary_sets.push((boundary_scroll, paint(&layout, &mut panes)));
        }
        for _ in 0..n - 1 {
            boundary_scroll = layout.apply(Action::FocusLeft, vp, f).unwrap();
            boundary_sets.push((boundary_scroll, paint(&layout, &mut panes)));
        }
        let first = &boundary_sets[0].1;
        assert!(
            !first.is_empty(),
            "skeleton frame painted no vertical edges"
        );
        for (scroll, set) in &boundary_sets {
            assert_eq!(
                set, first,
                "grid boundaries moved at scroll={scroll}: {set:?} != {first:?}"
            );
        }
        let stops: std::collections::HashSet<i32> = boundary_sets.iter().map(|(s, _)| *s).collect();
        assert!(
            stops.len() >= 4,
            "expected several scroll stops, got {stops:?}"
        );
        for p in panes.values_mut() {
            kill_pane_tree(&mut p.child);
        }
    }

    #[test]
    fn spawn_agent_types_the_agent_key_or_the_prompt() {
        assert_eq!(agent_line("x"), "x");
        assert_eq!(agent_line("  jcode --fast "), "jcode --fast");
        assert!(agent_line("").ends_with(" agent"), "{}", agent_line(""));
        assert!(agent_line("   ").ends_with(" agent"));
    }
}
