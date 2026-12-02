# Changelog

All notable changes to this project will be documented in this file (keep-a-
changelog, updated per PR). The format is based on
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/).

## [Unreleased]

### Added
- **Empty strips open the lucky spawn dir picker again.** It only appears in
  an empty strip (no keybind). `j`/`k` move through the ranked list, `/`
  starts typing a query and `esc` stops typing (a second `esc` dismisses),
  and `enter` picks in one shot with no subdir drilling. The pick becomes the
  spawn dir and the `[empty_strip] command` (yazi by default) opens there in
  that strip. `⌥j`/`⌥k` keep traversing strips. The list keys live in the
  keymap as `[picker_keys]` (`down`, `up`, `pick`, `search`, `cancel`) and
  `gwae keys` prints them.
- **`gwae spawn` opens a plain shell and can take focus.** With no command
  it opens a shell pane in the caller's directory (no typed line, no veil),
  and `--focus` moves focus to the new pane. Panes get `GWAE_BIN`, the path
  of the running gwae, so scripts call the matching binary.
- **⌥d opens your explorer instead of a built-in picker.** It runs the
  `[empty_strip] command` (plain `yazi` when unset and installed) as a
  quarter-width column beside the focused pane, the same width empty strips
  use. `examples/yazi/` routes yazi's openers through `gwae spawn` so files
  open in a new pane beside yazi. The built-in spawn dir picker and its
  ranking, history and deep search are gone; `agent_dir` and `--dir` still
  set the starting directory.
- **Run any program in an empty strip.** `[empty_strip] command = "..."`
  runs that program (yazi, nvim, broot, a script) in a column when you land
  on an empty strip. It gets
  `GWAE_CWD_FILE` and `GWAE_CHOOSER_FILE`; when it exits, the path it wrote
  (a file means its directory) becomes the spawn dir and `then` runs there
  (`agent`, `shell`, `none` or any command, with `GWAE_PICKED` and
  `GWAE_PICKED_DIR` set). `cwd` sets where it starts (`~` by default) and
  `width` its column width while it runs (a quarter by default). See `examples/yazi-strip.toml`.
- **Agent panes open instantly.** gwae keeps one agent running in a hidden
  pane (in the cwd a new agent would get) and hands it over on `⌥+;`, so
  the agent UI is already drawn when the column appears. The next spare
  warms 400ms later. If the spare is missing or its cwd or agent no longer
  matches, the new pane stays blank until the agent takes the alt screen
  (or 3s) instead of flashing the typed command. While it starts, a pane
  with a matching agent, cwd and size shows a snapshot of a freshly started
  agent, so holding `⌥+;` fills every new column at once. Set
  `prewarm_agent = false` to skip the hidden agent.

### Fixed
- **Holding `⌥+q` stops when released.** Queued repeats of the same chord
  are dropped after each kill, and a held kill never quits gwae through the
  last pane.

### Removed
- **Agent status is gone.** The OSC 133 scan, the output-activity heuristic,
  and the jcode daemon poll were unreliable, and the poll used an
  unofficial interface. `⌥+g` smart jump is removed and `⌥+g` now reaches
  the pane. Dashboard tiles are blank squares (focused tile in the accent
  color) with no footer, and the destructive picker uses the accent color.
  Removed config: `[theme] running`, `idle`, `failed` and `[minimap] mode =
  "overlay"` / `"edge_ticks"`. A config still setting them fails to parse
  and gwae falls back to defaults: delete those lines (or set `mode =
  "off"`). `minimap.show_counts` and `minimap.max_width` are ignored. Pane
  status is no longer stored in reload/session data, so reloading into a
  pre-purge build starts panes fresh. Revert point: tag
  `pre-status-purge`.
- **Agents are just commands typed into a shell.** Harness detection, the
  `⌥+⇧+;` picker, and agent pane tracking are gone. `⌥+;` opens a shell and
  types the `agent` key (renamed from `default_agent`), asking for it once
  when unset. The first pane is a plain shell unless a startup command is
  set. Restored sessions bring every pane back as a shell in its saved cwd,
  without `--resume`. `⌃+⇧+J/K` always scrolls gwae's history.

### Added
- **`gwae spawn -- <cmd>`** opens a shell pane beside the focused one in the
  running gwae and types the command into it. Focus stays where it was.

### Fixed
- **Closing a pane no longer kills shared daemons it happened to start.**
  Teardown used to SIGKILL every `ppid` descendant of the pane, so a
  `setsid` daemon whose parent was still in the pane died with it. The
  shared jcode server is exactly that shape: the first jcode client to find
  no server spawns one, so closing that pane dropped every other pane's
  connection and they all "reloaded" onto a replacement. Reaping is now by
  session (`getsid`): everything in the pane's session dies (foreground
  work, `cmd &`, `nohup cmd &`, and orphans already reparented to init,
  which the old walk missed), while anything that called `setsid` to start
  its own session is left alone, the same contract tmux and screen keep.

## [1.9.0] - 2026-11-23

### Changed
- **`spawn_in_focused_cwd` is now on by default.** New panes (`⌥+;`, the
  `⌥+⇧+;` picker, `⌥+b`, `⌥+Enter`) open in the focused pane's live cwd.
  The `⌥+d` spawn dir still applies when there is no focused pane to
  follow (a fresh empty strip) or its cwd cannot be read. Set
  `spawn_in_focused_cwd = false` for the old always-spawn-dir behavior.
- **A fresh `⌥+d` pick wins until focus moves.** Picking a spawn dir and
  then spawning from the same pane lands in the pick, not in that pane's
  cwd. Once focus moves to any other pane, spawns follow the focused
  pane's cwd again.

- **New demo recording and an inverted (white-on-black) logo.**

### Removed
- **The `⌥+w` caffeinate / keep-awake feature is gone.** The toggle, the
  ☕ HUD badge, the lid helper, the `keep_awake` config key and the
  `GWAE_KEEP_AWAKE_*` env vars are removed. gwae no longer affects system
  or display sleep. An old `keep_awake` line in `gwae.toml` is ignored.

### Fixed
- **`spawn_in_focused_cwd` now covers `⌥+b` and `⌥+Enter` too.** 1.8.0
  documented the shell split as following the focused pane's cwd, but only
  `⌥+;` and the `⌥+⇧+;` picker captured it: a split below or a new column
  still opened in the session spawn dir. Every spawn into the focused strip
  now follows the focused pane, while a pane in a fresh empty strip (no
  focused pane to follow) keeps the ordinary spawn-dir resolution.

## [1.8.0] - 2026-10-22

### Fixed
- **Focusing right past a full-width pane peeks the next pane in instead of
  hurling it off-screen.** ⌥+l from a 100%-width column onto the quarter pane
  beside it used to jump the scroll to the quarter's left boundary — a whole
  viewport away — leaving the full pane entirely out of view. Scroll stops
  now also include every column's right-aligned position (that column pinned
  to the right viewport edge), so the nearest stop that reveals the focused
  column peeks it in from the right while keeping most of the previous pane
  on screen.
- **⌥ chords now work on non-US keyboard layouts.** The Option-glyph
  fallback (`˙∆˚¬`…) only exists on the US layout: with Korean 2-Set (or
  Cyrillic, Greek, …) active, macOS resolves Option+h to a bare `h`, so
  every ⌥ bind silently died until the user switched back to English. The
  native Option poll (`macos_option_held`) now re-tags bare printable ASCII
  keys as Alt chords while the physical Option key is down, but only when
  the re-tagged chord lands on a real gwae command — layouts that *type*
  ASCII via Option (German ⌥+l = `@`) and IME output still pass through to
  the pane untouched. Off macOS and under `GWAE_NO_NATIVE_MODIFIERS=1` the
  poll reads false, so nothing changes there.

### Changed
- **First run / `gwae init` no longer writes default launch panes.** The
  "panes" step that appended a quarter-width harness pane plus a half-width
  `yazi ~` pane to a fresh config is gone: a new machine starts with just the
  single default pane, and `[[startup_pane]]` / `startup_command` remain
  purely opt-in keys you add by hand.
- **Logs can no longer corrupt the screen.** `tracing` output went to stderr,
  which inside the TUI is the same terminal the frames are painted on; a log
  line emitted mid-frame raced the synchronized-update writer and left fragments like a stray `p` on
  screen. When stderr is a TTY the log now goes to
  `$XDG_STATE_HOME/gwae/gwae.log` (truncated per run); a piped stderr keeps
  the old behavior, and `GWAE_LOG` still controls the filter.
- **Bottom-left toasts are gone.** The one-line bottom-left notes (config
  reloaded/error, hot-reload failure, update notice, paste and drag-copy
  confirmations, spawn-dir picks, agent-pick and dud-exit
  hints, bad `agent_dir` warning) are removed entirely. Error-grade cases are
  logged via tracing instead; the update check still runs for the cache
  `gwae doctor` reads.
- **Empty boxes are blank again.** The placeholder pal sprites (bot, invader,
  ghost, cat, frog, crab, slime, dino) are removed entirely: empty skeleton
  boxes now paint only their frame over the plain background, and pane swaps
  no longer redeal any art.
- **Hidden panes keep their images in the host terminal; strip cycling no
  longer re-uploads them.** The host image cache used to delete every texture
  not painted in the current frame, so navigating away from a strip with an
  image-heavy pane (a pdfpane textbook page is ~1 MiB of PNG, ~1.4 MiB of
  base64) and back re-pushed the whole transfer through the single render
  thread and forced the host terminal to re-decode it, hitching all pane
  navigation both ways. Textures now persist across hides and reveals cost
  zero image bytes. Memory in the host terminal stays bounded by the existing
  128 MiB budget, now enforced as least-recently-painted-first eviction; a
  pane that *is* painted and stopped referencing a texture (child delete,
  replaced source) still frees it immediately, closed panes are swept on
  reconciliation, and the 30s self-heal refresh now applies only to visible
  textures (a hidden one can't be re-uploaded, so flagging it would repaint
  forever). A reveal whose texture went refresh-stale while hidden (the
  common "read another strip for a minute, come back" pattern) also ships
  zero image bytes: the self-heal re-upload is deferred ~5s into an idle
  frame instead of landing inside the navigation paint, verified live
  (reveal after a 35s hide: 0 uploads in the reveal frame, heal arrives
  seconds later).

### Added
- **`spawn_in_focused_cwd` config key: agent spawns can follow the focused
  pane's working directory.** Off by default (`agent_dir` keeps winning).
  With `spawn_in_focused_cwd = true`, a `⌥+;` fast spawn, an `⌥+⇧+;` picker
  spawn, and a plain `⌥+b` shell split all start the new pane in the
  focused pane's *live* cwd (libproc, so a shell that `cd`-ed reports where
  it is, not where it was born). The `⌥+d` session pick and the config
  value stay untouched: the override is per-spawn, and whenever the focused
  pane's cwd cannot be read the ordinary spawn-dir resolution applies.
  The single-strip case is unchanged by construction (the focused pane's
  cwd only differs from the spawn dir once some pane has moved).
- **Two launch-time config keys: `startup_command` and `startup_hud`.**
  `startup_command = "yazi ~"` makes pane 1.1 open a tool instead of the agent
  harness/gateway, for sessions that start by looking around rather than by
  prompting; the string is shell-split and a leading `~` expands, since panes
  exec directly with no shell to do it. An explicit `gwae run <cmd>` and
  session resurrection both still outrank it. `startup_hud = false` drops the
  one-shot cheat-sheet flash at launch for users who already know the binds;
  `⌥+/` still brings it up. Both default to today's behavior.
- **Session resurrection (dev-gated): quit gwae, relaunch, get your session
  back.** With `GWAE_SESSION_RESTORE=1`, the layout tree, each pane's live
  working directory (libproc at save time, so a shell that `cd`-ed restores
  where it *is*), and the `⌥+d` spawn dir are continuously
  snapshotted to `$XDG_STATE_HOME/gwae/session.json` (atomic temp+rename,
  written only when the bytes changed). A cold launch rebuilds the strip:
  shells respawn in their old cwd, and jcode panes respawn on their *exact*
  conversation via `jcode --resume <session id>`, with the id captured from
  the same daemon poll that powers the HUD status — unambiguous even with
  many agent panes in one directory. Other harnesses respawn fresh rather
  than guess at a "most recent" session that may belong to another pane.
  Every quit is a saved quit, so no new keybinds: `⌥+⇧+q` resumes next
  launch, a deliberate `exit` of the last pane ends the session for good,
  and `gwae --new` starts fresh (the old state archives to `.bak`). A hot
  reload handover and an explicit `gwae run <cmd>` both outrank
  resurrection. Not shipped as default behavior: the gate mirrors
  `GWAE_DEV_RELOAD`.

### Fixed
- **IME preedit (Hangul, Japanese, Chinese, dead keys) now renders at the
  typing position, not the screen edge.** OS input methods anchor the
  composing text and candidate window to the host terminal's *real* cursor,
  but gwae hides that cursor and left it wherever the last diff run finished,
  so composition painted over the right side of the screen and the typed
  character only appeared after the full commit round-trip. Each frame now
  parks the hidden host cursor on the focused pane's cursor cell (inside the
  synchronized update, so no flicker), which puts the preedit overlay exactly
  where you are typing — the same cursor contract tmux honors, so anything
  else cursor-anchored (screen readers, emoji/dictation pickers) lands right
  too. Covered by
  `renderer_reports_focused_cursor_in_screen_cells_for_ime_anchor` and the
  real-binary `ime_cursor_e2e` acceptance test.
- **Native Ghostty fullscreen keeps keystrokes via a rekey daemon.**
  The `focus` stage recommended non-native fullscreen, which surrenders the
  fullscreen Space, swipe, and animations. A new Swift LaunchAgent
  (`scripts/macos/gwae-focus-fix.swift`, `com.gwae.focus-fix`) watches for
  Ghostty activation and Space changes and re-asserts key focus through
  Ghostty's AppleScript `focus` verb, so native fullscreen survives the
  main-but-not-key return path with no clicks. `gwae setup --only focus`
  compiles the embedded source and loads the agent; non-native fullscreen
  stays as the no-daemon fallback. Double-repair failures log with the
  Automation-permission fix, and `gwae-focus-fix --once` proves the
  primitive without waiting for a Space switch.

- **The rekey daemon never yanks you out of another workspace.** Swiping
  away from Ghostty's fullscreen Space leaves Ghostty the *global*
  frontmost app until a click lands, so the Space-change trigger could
  fire mid-swipe and the focus assert dragged the user back to Ghostty's
  Space while they were clicking UI elsewhere. Every assert is now gated,
  at assert time, on Ghostty being frontmost *and* having a window on the
  active Space (per-Space CGWindowList, layer 0); either failing stands
  the repair down. Failure warnings also carry osascript's stderr so a
  TCC Automation denial (-1743) is distinguishable from a transient
  mid-transition error.

- **One repair assert per activation: the daemon never fights the user.**
  Two failure modes fell out of the gated repair in real use. First,
  fixed-instant gates sampled the 300-600ms Space swipe mid-flight, read
  "not on active Space", and stood down exactly when the repair was
  needed, so returning to gwae still dropped keys. Second, the corrective
  poll loop asserted up to three times per activation, and Ghostty's
  `focus` verb *activates* Ghostty, so each repeat was a chance to steal
  focus back from whatever the user had just switched to, and it did,
  constantly. The repair now waits out the transition (max 1.2s), re-checks
  both gates across a settle pause, fires exactly one assert, and returns.
  A missed repair costs one click; repeated asserts are structurally gone.
  The final race (an app switch in the 50-150ms between the daemon's gates
  passing and osascript executing) is closed inside the AppleScript itself:
  it re-reads the frontmost bundle id via System Events immediately before
  the focus verb and returns `skip` unless Ghostty is still front.

- **Swiping into gwae's Space focuses gwae, no click needed.** The repair
  paths all gated on Ghostty being frontmost, but after a swipe into its
  fullscreen Space macOS keeps the *previous* app frontmost until a click,
  so the gates killed the repair in exactly the scenario the daemon existed
  for; only cmd-tab returns ever repaired. Space changes now probe the
  destination until the per-Space window list settles: when full-width
  Ghostty windows cover ≥90% of a display's height (the two-window
  signature of its fullscreen Space — tab bar plus content view, robust
  to helper apps' join-all-Spaces windows), Ghostty is activated and
  focused unconditionally, because that Space holds nothing else to
  steal from. Every other destination leaves the
  daemon inert, so other workspaces are untouchable by construction.
  cmd-tab keeps the conservative gated assert; missing window-list
  permission falls back to the gated path.

## [1.7.0] - 2026-09-23

### Fixed
- **`gwae doctor` now catches the macOS fullscreen focus trap, per terminal.**
  A terminal in native fullscreen owns its own Space; returning to it can
  leave the window main-but-not-key, so every keystroke is dropped until a
  click. The old remedy (a kitty-only NSWorkspace daemon) died with the docs
  purge and silently stopped mattering when the terminal changed. A new
  `focus` setup stage detects kitty or Ghostty, reads the config the terminal
  actually loads, and prints the one-line non-native-fullscreen fix when it
  is missing. Info-only: gwae never writes another program's config.

- **Windows panes open PowerShell, not a missing `sh`.** Fresh panes and the agent fallback inherited `$SHELL` (else `sh`), which is unset and not on PATH on stock Windows, so a bare `gwae` launch spawned a command ConPTY cannot run. Both paths now share one `tui::default_shell` helper: unix keeps `$SHELL`-else-`sh`, Windows falls back to `powershell.exe`.
- **A broken remembered agent no longer kills the session at launch.** `harness.json` remembering a command that still resolves but exits immediately (a broken wrapper, a one-shot recorded by accident) made a bare `gwae` launch flash one frame and exit 0 with no explanation: pane 1.1 spawned the command directly, it died, and the last-pane-exits rule quit the mux. Within a 5-second startup grace window, a sole agent pane's instant death now falls back to the gateway picker in the same pane, shows a toast naming the dead command, and drops the poisoned `last`/MRU entries so the next launch is clean. A long-lived harness exiting later still quits gwae as before, and an explicit `gwae run cmd` is untouched (being specific still wins, including fast one-shot commands).

### Changed
- **Pane status is three honest states: `»` working, `!` wants you, `✗` failed.** The green `✓` is retired: it was unreachable by construction. A shell emits its success marker and its next prompt in the same PTY read, so the tick was overwritten before a single frame drew it, and harnesses like jcode emit no OSC 133 at all — success at a prompt *is* waiting for input. `✗` is the opposite fix, it was equally invisible and is now real: a shell's failure verdict (`133;D;n`, n≠0) survives the prompt marker that follows it and clears on the next command start, and a jcode session the daemon reports as `failed`/`error`/`crashed` paints `✗` instead of the generic `!` (un-failing to `»` the moment a retry starts generating). Old dev-reload handovers carrying `Done` load as `Idle`; a `[theme] done` color override is accepted and ignored like the retired `preset` key.
- **The curl installer is the primary route, on macOS and Linux.** `install.sh` now detects Linux (`x86_64`/`aarch64` gnu targets) alongside macOS; Homebrew stays supported on macOS. A new PowerShell installer (`irm https://hongnoul.github.io/gwae/install.ps1 | iex`) covers Windows: checksum-verified download into `%LOCALAPPDATA%\gwae\bin`, user-scope PATH, and the same `install.toml` receipt (read from `%LOCALAPPDATA%\gwae\state`) so `gwae upgrade` prints the PowerShell one-liner there. Releases build all five targets; CI compiles and tests Windows again.
- **`input_poll_ms` is retired as a latency recommendation.** The knob now paces only periodic housekeeping (size re-check, note expiry, status flips); keystrokes and pane output wake the event-driven loop directly. `gwae doctor`/`gwae setup` no longer count it as "leaving latency on the table" at any value, and no fix is offered for it. The key still parses, existing configs keep working, and first-run still writes the default silently.
- **The event loop is event-driven; echo latency dropped ~7x.** The main loop used to block only in `event::poll(input_poll_ms)`, draining pane output between polls, so every echoed byte waited out the rest of a poll tick plus a housekeeping pass (~2.5 ms p50 measured in a real-PTY harness). A dedicated input thread now forwards host terminal events into the same channel the PTY readers use, and the loop's single blocking wait (`recv_timeout`) wakes instantly for a keystroke or a pane byte; `input_poll_ms` now paces only periodic work (size re-check, note expiry, status flips). Pane spawn also stopped taxing the keypress: the ⌥+Enter frame paints first and the openpty+fork reconcile runs after the flush, cutting spawn-to-first-frame from ~5 ms to ~0.5 ms. Measured against herdr 0.9.1 in the same harness (3 interleaved rounds, 60 echo samples each): echo p50 0.34 ms vs 0.48–0.50 ms and p90 0.36–0.38 ms vs 0.54 ms in every round; spawn p50 0.48–0.52 ms vs 0.63–0.70 ms. Worst-case echo usually led too (0.44–0.51 ms vs 0.64–0.75 ms) with one outlier round at 0.91 ms — gwae wins every percentile metric, in-process with no server.

## [1.6.1] - 2026-09-22

### Changed
- **First-run agent pick is an interactive selector.** The onboarding harness list now moves a highlight with `↑`/`↓` or `j`/`k`, picks with Enter, skips with `s`/Esc, and still accepts a bare digit; `t` opens the typed-command escape hatch. Non-tty, `NO_COLOR`, and `TERM=dumb` sessions fall back to the numbered line prompt.

## [1.6.0] - 2026-09-22

### Fixed
- **A done agent no longer paints `Running` forever.** A finished jcode client keeps emitting maintenance output (periodic redraws, ambient notification toasts), which the output-activity heuristic mistook for work. gwae now polls the jcode daemon's `clients:map` on a background thread every 3s and reconciles heuristic tiles against it in both directions: a `Running` tile whose session reports settled demotes to `Idle`, and a quiet `Idle` tile whose session is still generating holds at `Running` instead of flapping to attention mid-turn. Panes the daemon covers skip the heuristic entirely, so the two never fight over a frame. Only `Running`/`Idle` tiles are touched, so real `Done`/`Failed`/OSC 133 facts still win; panes the daemon does not know (no title match, no daemon, stale snapshot) keep the heuristic. Set `GWAE_NO_HARNESS_STATUS=1` to disable the poll.
- **The Option-hold dashboard appears with a lone pane.** Holding `⌥` with a single pane used to paint nothing; it now shows a one-tile dashboard with its tally, so the hold always answers where focus is.

### Changed
- **Installer output is modern and pipe-clean.** `install.sh` shows a bold banner, green `✓`/red `✗` status marks, past-tense confirmations, and curl's progress bar for the download, all gated on a tty (`NO_COLOR` and `TERM=dumb` respected), so `curl | bash` looks polished while redirected runs stay byte-plain for grep.
- **The spatial dashboard follows focus past `max_rows`.** The centered `⌥` panel and the corner `overlay` used to pin the first rows, stranding focus past line 6 with no tile. Both now window around the focused strip (centered in the middle, pinned at the ends), with cut strips counted (`⋯ +N↑`/`↓` on the panel, `+N↑`/`+N↓` in the overlay summary). Click-to-focus and the overlay chevron track the window.
- **Plain panes claim no status.** Non-agent PTY panes (shells, TUIs) paint a neutral `·` tile, count in the dashboard total with no tally segment, and never trigger attention or smart-jump. `Running` is now asserted only on evidence: an OSC 133 `C` marker or output from a known agent pane. Shells with real OSC 133 integration still report real status.
- **True HMR in `make dev`.** With `WATCH=1` (default), the dev session watches its own sources and rebuilds itself: a dim `building…` pill reads on the HUD frame while the panes keep showing the last good image. Only a clean, signed, loadable binary triggers the exec; failures stay invisible with the error held for the `⌥+/` overlay. The exec prefers a quiet window (300ms silence or 2s max), and 3 reloads in 60s pins the last good image with a `reload held` note. Set `WATCH=0` for the old manual `make dev-build` flow.

### Added
- **First run configures in the native terminal.** The very first `gwae` launch (no config file yet) runs a one-time setup on stdin/stdout at full terminal width before the TUI opens: the `⌥+;` agent pick (full-width picker, no cramped pane) and the latency knob. `gwae init` runs the same flow on demand. Non-tty sessions skip every prompt, so scripts and CI never block. The flow prints step headers, green `✓` completions, and yellow `!` action lines, honoring `NO_COLOR`, `TERM=dumb`, and non-tty output with plain text.
- **`gwae uninstall` removes what the installer put down.** Homebrew installs defer to `brew uninstall`; curl and unknown installs remove the binary, the receipt, and the PATH profile lines the installer wrote, printing the plan first (`--yes` skips the prompt).
- **Curl installer is back as the Homebrew fallback.** `curl -fsSL https://hongnoul.github.io/gwae/install.sh | bash` installs the macOS bottle to `~/.local/bin` with required checksum verification, ad-hoc signing, an atomic install, a guarded PATH snippet for your shell profile (zsh, bash, fish), and the exact one-line export that activates it in the current terminal. Re-running it is the upgrade: `gwae upgrade` on a curl install prints the pinned re-run command. Homebrew stays the primary install.
- **DEV badge on the Option HUD in dev sessions.** With `GWAE_DEV_RELOAD=1`, the centered HUD and dashboard stamp `DEV` on the bottom frame row, so the dev tab is visually distinct from a stable tab. Stable sessions render a plain frame.
- **Placeholder pals.** Empty skeleton boxes paint one centered monochrome sprite (bot, invader, ghost, cat) in half-block cells instead of staying blank. The art is deterministic per box position, uses only the skeleton palette color, carries no text, and tiny boxes stay blank.
- **Vim-style picker navigation.** The spawn-dir (`⌥+d`) and agent (`⌥+;`) pickers move with `⌃`/`⌥`+`j`/`k` (and `⌃`/`⌥`+`n`/`p`) in addition to arrows. Bare `j`/`k` still filter, since paths contain both.
- **`⌥+Shift+;` always asks.** The chord now opens the harness picker every time, ignoring `default_agent`, the remembered pick, and the lone-install fast path that `⌥+;` takes. The add-pane-to-bottom strip spawn is removed completely: the pick lands in a normal pane. The overlay names a live override (it still wins for the next `⌥+;`), and the pick is remembered in the state file like any other.

## [1.5.0] - 2026-09-17

### Changed
- **White focus ring is the retro default.** The cyan accent is retired: fresh runs paint a white focus ring on true black. Cyan is still available as a `[theme] accent` override.

### Fixed
- **PDF pages stay rendered past ~63 page turns.** tdf allocates a fresh image id per page and clears placements each turn with lowercase `d=a`, which keeps image data for re-display, so gwae accumulated one stored source per page until the 64-image quota rejected every later transmit with `ENOSPC`: no placements, no host tiles, pitch black. Under quota pressure gwae now evicts the oldest sources without placements first, per the Kitty spec, and only fails when every stored image is still placed. Caught by a live-trace reproduction and a 70-turn acceptance test.

### Changed
- **Zero-config harness spawn.** `⌥+;` no longer needs `default_agent` set: a lone installed harness launches itself with no UI, several open a native overlay picker (filter, ⏎ to spawn, `just a shell` row, any typed command that resolves), and the pick is remembered in `$XDG_STATE_HOME/gwae/harness.json` so later presses go straight there. Picking never rewrites `gwae.toml`; `default_agent` stays only as an explicit dotfile/script override, and the `agents` list is retired (old configs still parse; typed commands that resolve are remembered instead).
- **Homebrew is the absolute source of truth for deployments.** `brew install hongnoul/tap/gwae` is the one supported install and `brew upgrade gwae` the one supported upgrade. Releases build the two macOS bottles only and bump the tap. The repo is macOS-only: every shortcut, clipboard path, and doc assumes Option on a Mac.
- **Retro chrome is enforced.** gwae paints its own colors instead of inheriting the terminal scheme: true-black panels with high-contrast functional colors (white focus, blue running, amber idle, green done, red failed, white text). Focus tiles keep an underline on top of the fill, so focus never depends on color alone.
- **Manual `[theme]` overrides, no picker.** Any chrome key (`base`, `surface`, `overlay`, `accent`, `text`, `label`, `running`, `idle`, `done`, `failed`) can be overridden with a 256-color index, a hex RGB string, or `"default"` for the terminal's own color. Unset keys keep retro, a save repaints the running session, and retired preset names parse as "no overrides".

### Removed
- **Windows and Linux support.** No Windows zip, no Linux bottles, no scoop bucket, no AUR, no nix flake, no install scripts. Old configs spelling `windows` / `scoop` / `winget` / `zip` as the update source resolve to `unknown` so detection runs instead. Old binaries keep running but get no updates.
- **Option+number column jump.** `⌥+1..9` (and multi-digit `⌥+1 2`) no longer focuses columns. Nobody used it, and it stole digits the focused pane owns (readline word ops, vim counts). Option+digits now reach the child as Meta `ESC+digit`. Includes the jump accumulator, the `JumpToColumn` layout action, and the dashboard pending-number preview.

## [1.4.1] - 2026-09-13

### Fixed
- **Hot reload works on Linux again.** A rebuild unlinks the running image, so Linux resolves `/proc/self/exe` to `"<path> (deleted)"`. Stat'ing that name fails, so the dev watcher never saw the new build's mtime and the session never swapped itself in place. The running binary's path is now resolved back to the real file when, and only when, the reported name does not exist and the trimmed one does. macOS was unaffected. Caught by the real-PTY reload acceptance test on Linux CI.

## [1.4.0] - 2026-09-13

### Changed
- **Split below moved to `⌥+b`.** `⌥+s` collided with jcode's typing-scroll-lock toggle, so gwae swallowed the chord before the agent pane saw it. Splitting a column is now `⌥+b` ("below"), including the macOS `∫` glyph fallback when Option is not mapped to Meta. The directory picker's save key is unchanged.
- **One default paste action.** `Cmd+V` (the terminal's native paste shortcut) now owns pane-aware multiline handling and delivery feedback. The separate gwae `⌥+v` clipboard-reading shortcut is removed, including its picker handling and special agent routing. HUD/cow hints advertise native paste only. Unbound Option+V still belongs to the child, and native agent paste is delivered once for the agent to interpret.

### Fixed
- **Image panes no longer slow down the whole session.** Host image uploads are sent with the Kitty protocol's `o=z` zlib option instead of raw base64. Every pane is painted from one thread, so one pane's output volume was the entire frame budget: a full-pane page raster cost ~7.4 MB of host output per redraw. Measured with real tdf inside a real gwae PTY, startup host output drops from 855,885 to 81,053 bytes and a page turn from ~818 KB to ~44 KB, and a representative page raster compresses 137x in 2.4 ms. Real Ghostty acknowledges these transfers with `OK`.
- **Pane-local PDF graphics.** A bounded Kitty subset validates direct RGB/RGBA transfers, answers the requesting child, and composites clipped images through owned host IDs. Real tdf now selects Kitty mode, with reversible fit/fill, zoom and page navigation verified through its actual Yazi opener. Quiet legacy placeholder uploads are validated rather than forwarded, including bounded PNG inflation. This is partial protocol support, not a claim of full Kitty compatibility or completed Ghostty visual acceptance. See [graphics validation](docs/GWAE-GRAPHICS-VALIDATION.md).
- **Native `Cmd+V` preserves multiline paste.** gwae requests bracketed paste from the host and re-emits delimiters according to the focused child's mode, so supporting shells buffer pasted commands until Enter without needing `⌥+v`. Consecutive blank lines are no longer collapsed. Pasted text cannot trigger gwae keybindings, confirm a force quit, or escape the directory-picker filter. The mode is restored on exit and re-enabled after a failed hot reload.
- **PTY drag-to-copy works again.** Releasing a selection copies its text to the clipboard with a confirmation. Mouse-aware children retain ordinary drags; Shift-drag selects through gwae, even if Shift is released first. Plain clicks, blank selections, and stray releases do not overwrite the clipboard. Native helpers have a bounded wait, with an explicitly unconfirmed OSC 52 fallback for remote terminals. Real PTY regressions cover selected-text paste, Unicode, pane-edge clamping, and helper failures.

## [1.3.2] - 2026-09-09

### Changed
- **Faster keyboard scrollback.** `Ctrl+Shift+J/K` now moves plain-pane history three lines per press, matching jcode's default `keybindings.scroll_lines = 3`. Agent panes still forward the chord to their harness, and mouse-wheel scrolling is unchanged.
- **Onboarding defaults to White Phosphor.** Fresh setup highlights the monochrome CRT theme on true black. Existing saved themes remain selected on re-runs, and configs without a theme keep the Catppuccin Mocha fallback.

### Fixed
- **Focusing idle panes no longer flashes a running status.** PTY dimensions now stay independent of viewport rounding, and hidden panes receive their logical size before being revealed. Navigation no longer triggers redraws that the activity heuristic mistakes for new work.
- **Pane content reflows through resize cycles.** Plain terminal output now wraps and unwraps with the pane instead of permanently losing its right-hand tail. The reflowing terminal core preserves retained scrollback, hard line breaks, styles, and Unicode, and removes the old one-screen scrollback limit. Real PTY regressions cover width cycles, fullscreen transitions, and host resizing with child `SIGWINCH` redraws.
- `⌥+d` directory-name search finds fresh agent-scaffolded folders without project markers, including inside existing repos and under the session's spawn directory outside the configured search roots. Discovery refreshes on every open while the initial project suggestions stay uncluttered.
- Onboarding omits the decorative banner when it cannot fit above the question, keeping the selected theme and key hints visible in short terminals.

## [1.3.0] - 2026-09-06

### Added
- **`⌥+v` pastes the clipboard into plain panes.** Shells that grab the key themselves (fish binds `ESC+v` to `edit_command_buffer`, the "external editor requested" error without `$VISUAL`/`$EDITOR`) can never receive a forwarded paste, so gwae claims the chord: it reads the system clipboard (`pbpaste` / `wl-paste` / `xclip` / `xsel`) and bracket-writes it per the child's own `DECSET 2004` state, with a toast confirming. Agent panes forward `ESC+v` to the inner jcode untouched so its smart paste stays authoritative, and `⌥+v` in the spawn-dir picker pastes a path into the filter. See [`docs/COPY-PASTE.md`](docs/COPY-PASTE.md).

### Changed
- **Default `input_poll_ms` is now 1ms.** The event loop polls pane output and HUD status at the recommended rate out of the box; the 30ms idle backoff (after 750ms quiet) keeps an untouched session cheap, so the faster default costs nothing at rest.

### Fixed
- **Terminal-preset dashboard stays readable.** The `terminal` theme override keeps tile addresses in the terminal's own colors (no guessed fills, underline marks focus) with contrast-aware ink, so bright palettes never produce yellow-on-yellow tiles.
- **Widened last pane overflows instead of shrinking its neighbors.** The last pane's grid uses the full unclamped width, and narrow viewports no longer trigger false edge peeks.
- Removed the `⌥+z` width-cycle keybind.

## [1.2.0] - 2026-09-05

### Added
- **Setup asks the harness first.** Onboarding leads with the Agent harness question (built from what is actually on `PATH`, capped at nine so digit shortcuts stay unambiguous), so a user who bails after two questions has still picked their harness and their colors. The agent gateway no longer asks twice: on a fresh machine it hands the first pick to onboarding and execs what onboarding saved.
- **Scroll pane history like jcode.** `Ctrl+Shift+J/K` and the mouse wheel scroll the focused pane's scrollback, with the offset clamped on resize and feed. CapsLock no longer fakes the scroll chord, and `Ctrl+Shift` still reaches kitty-aware inner panes (jcode scroll vs prompt preserved).
- **Centered `⌥`-hold dashboard with a status tally.** The hold panel leads with which agent needs you (glyph + digit + pane title, idle/failed age) above the keybinds, with proportional strip widths and single-pane key hints.

### Removed
- Clipboard features: `⌥+c`/`⌥+v`/`⌥+Shift+c`, drag-to-clipboard, OSC 52, image copy (`shot.rs`, `image_clipboard`), bracketed-paste handling. Host native paste/copy is used instead.

### Fixed
- Spawn-dir picker keeps the typed path as the top pick and saves the harness choice on close; per-harness default directories via `harness_dirs`.
- Splash shows on every `gwae init`, keeps the animated banner through the whole flow, and drops the scrolling tagline.
- `⌥+d` candidates build on demand so cold runners no longer sample an empty picker (spawndir e2e de-flaked).

## [1.1.0] - 2026-08-28

### Added
- **Panes start where you meant: `⌥+d` spawn-directory picker.** Every new pane opened where the session was launched, no matter which project you were looking at. `agent_dir` in the config helped, but it was a file you had to edit and it made every pane start in the same place. New panes now start in a chosen directory that survives the session: set it with `gwae --dir`, `agent_dir` in the config, or `⌥+d` in the running session. `⌥+d` finds your projects automatically (by `.git`/`.hg`/`.jj` marker, so any layout works) along with your `zoxide` history, lets you type to filter, and previews the choice before it commits. The directory is kept in memory and carried across hot reloads, so the next pane you open — `⌥+Enter`, `⌥+;`, `⌥+Shift+Enter` — lands in the same tree until you change it, without ever touching the file. See [`docs/SPAWN-DIR.md`](docs/SPAWN-DIR.md).

- **Copy/paste that works the way `⌥+c`/`⌥+v` do everywhere else.** `⌥+c` copies the live drag-selection if there is one, else the whole visible pane; `⌥+v` pastes the system clipboard into the focused pane with bracketed paste when the child asked for it, and asks for confirmation before pasting a large block so a 200-line agent transcript cannot be submitted line-by-line by accident. The live clipboard chords are `⌥+c`/`⌥+v` (`⌥+y` survives as an alias),mouse drag still copies on release, and terminals that already paste with `⌘+V`/`Ctrl+Shift+V` keep working — gwae re-brackets that payload so a multi-line paste lands as one undoable block. See [`docs/COPY-PASTE.md`](docs/COPY-PASTE.md).

- **Hot reload in dev: `GWAE_DEV_RELOAD=1`.** Rebuild and the running gwae swaps in the new build in place, keeping every pane and its agent alive — same pid, same PTYs, no daemon. A PTY master is just an fd, and fds survive `execve` once `FD_CLOEXEC` is cleared, so the process hands its panes to a new image of itself (serialize layout + fds + pids, clear cloexec, restore terminal, `execve` own path, re-arm reap, repaint). Signal handlers do *not* survive `execve` (they reset to `SIG_DFL`), so a reloaded gwae that forgets to re-arm the reaper looks healthy and then leaks every detached job on the next `SIGHUP` — adoption re-registers each pid before anything else. The reload path refuses a broken binary (old image is still alive) and installs atomically (write, codesign, rename) so an in-place Mach-O overwrite does not SIGKILL the session mid-`execve`. See [`docs/ARCHITECTURE.md`](docs/ARCHITECTURE.md#hot-reload-dev-new-code-same-panes).

- **Centered `⌥`-hold dashboard that says which agent needs you, not just which column.** The old minimap showed a column digit and a status glyph. The panel now leads each tile with glyph + digit + the pane's own window title (`»1 jcode  »2 claude  !3 cargo… 3m`), shortened the way a human would (`user@host: ~/git/gwae → gwae`) and stripped of control characters. `▸` marks the pane `⌥+g` would jump to, idle/failed tiles carry how long they have been silent, a rule under each strip marks the viewport, typing `⌥+1 0` previews column 10 while the digits are in flight, clicking a tile focuses that pane, and the session dims behind the panel so the reveal is unmissable. Single pane degrades to key hints instead of drawing nothing. Proportional strip widths so a 2-column strip does not paint as wide as a 6-column one. Covered by `hud_e2e`.

- **The front page answers what/who/how in ten seconds.** README led with two taglines and ~120 lines of essay before Quick start, and no install command was visible above the fold. Hero is now one sentence, the demo, and three install lines; the narrative, benchmarks, and capability comparison live in `docs/WHY.md` with footnotes. Demo GIF re-encoded to 2.0 MB (rescaled to display width, 10 fps, 200-color diff palette) and caption now names what a frame actually shows.

### Fixed
- **Ghostty + macOS Hangul (and other CJK IMEs) typed broken/duplicated Korean inside gwae.** `REPORT_ALL_KEYS_AS_ESCAPE_CODES` reports every key as CSI-u, so the OS IME composition never commits as normal UTF-8. The bare-`⌥` HUD previously needed `REPORT_ALL` to see a lone Option press, but `chord_alt_until` already covers that via the repeated-chord fallback and the bare-modifier path. Kitty keyboard protocol now requests only disambiguation/alt-shift fixes (no `REPORT_ALL`), with `GWAE_KITTY_KEYBOARD=0` to disable entirely.

- **Peek/squish rendering at the viewport edge.** Clipped neighbours at the edge were rendered as truncated text. Now clipped neighbours `< 10` cols are culled or shown as a 3-cell dim peek with `›` when adjacent to focus; focused pane never peeks; small viewports where panes are naturally `< 10` still draw full; peek slivers carry no cursor/selection/mouse forward and click focuses the pane. Requires `full_unclamped >= MIN` to trigger, fixing false peek at narrow widths (35–40 cols).

### Added
- **`gwae upgrade`: getting the next release onto machines that already have
  gwae.** Launch shipped five ways to install gwae and no way to move to the
  version after it, which meant every future release reached only the people
  who happened to check GitHub. The rule is that gwae upgrades **the way it
  was installed, or not at all**: it runs the routes it owns (re-run
  `install.sh`, `brew upgrade`, `cargo install --locked --force`) and only
  *prints* the command for the routes another package manager owns (Nix
  store paths, AUR and distro packages, a checkout you built yourself).
  Overwriting a file Homebrew or pacman tracks would leave that manager
  describing a machine that no longer exists, and the user would find out
  during some unrelated upgrade weeks later.

  The install source is decided from evidence, not guessed: your config
  first, then a receipt `install.sh` now leaves in `$XDG_STATE_HOME/gwae`,
  and only then the binary's path. That order matters because the paths are
  genuinely ambiguous — `~/.local/bin` is also where people drop hand-built
  binaries, and `/usr/local/bin` is Homebrew on Intel macOS but a distro
  package on Linux. When nothing is conclusive gwae says `unknown` and
  refuses to act rather than running some package manager's command on a
  hunch. `gwae doctor` prints the detected route and whether it was a fact
  or a guess.

- **A once-a-day check that tells you a release exists.** One line, shown
  once per session, always ending in the exact command for *your* machine
  (`gwae 1.0.2 is out (you have 1.0.1) · run: brew upgrade gwae`) — an
  "update available" with no route just makes the reader redo research we
  already did. It runs on a background thread so startup never waits on it,
  a failed check is silently ignored rather than reported as a network
  complaint, and the request is an unauthenticated `HEAD` of the
  `releases/latest` redirect carrying nothing about you, your machine, or
  your version. Not `api.github.com`, whose 60-requests-per-hour-per-IP
  limit is shared by everyone behind one office NAT — being quietly rate
  limited into "no updates, ever" would be the worst failure this feature
  could have. Off via `check = false` under `[update]`, or
  `GWAE_NO_UPDATE_CHECK=1` for machines whose config you do not own.

  Reasoning and the full route table: [`docs/UPDATES.md`](docs/UPDATES.md).

## [1.0.1] - 2026-08-26

A maintenance release about staying out of the way: an idle session no longer
warms the laptop, and quitting gwae now really does take its processes with it,
whichever way you quit.

### Fixed
- **Quitting gwae leaves nothing running.** The force-quit overlay promises
  running commands are terminated immediately, and that is the one moment a
  user trusts a multiplexer. It was only true for jobs that stayed in the
  pane's process group: `nohup thing &`, a `setsid` daemon, or anything a
  pane's shell put in its own group via job control all survived and kept
  running with no window left to find them in. Teardown now walks the real
  process tree (collected before the root is signalled, since a dead root's
  children are reparented to init and become unfindable) and kills the group,
  the root, and every descendant deepest-first.

- **Being *killed* tears down the panes too, not just quitting.** `kill gwae`,
  closing the host terminal window (SIGHUP), a panic, or a failure during
  startup all bypassed teardown entirely and leaked the same detached work.
  Every exit path now funnels into one reaper: signal handlers for
  HUP/TERM/INT/QUIT, a panic hook, a drop guard over the TUI, and a final
  sweep on the normal path. The signal path does only async-signal-safe work
  and hands the process-table walk to a thread parked since startup, waiting
  on it with a 2s bound, because a mux that refuses to die when told to is
  worse than one that leaks. gwae still dies of the signal it was sent, so
  supervisors reading `128+signo` see the truth, and the terminal is handed
  back usable (alternate screen left, cursor shown) instead of stranding you
  in a black rectangle.

- **An idle session no longer burns ~3.5% of a core.** With nothing on screen
  changing, the render loop still polled the terminal size 500x a second; on
  macOS each of those opens and closes `/dev/tty`, which was ~75% of gwae's
  entire CPU time. The size check is now a 250ms backstop (the event path
  still handles every resize the host reports, instantly), and the input poll
  relaxes to 30ms after 750ms of quiet, snapping back on the first keystroke
  or byte of pane output. Measured on an idle 200x50 session: 3.4% -> 0.9%.

- **macOS: keystrokes dropped until you click, after switching Spaces.** kitty
  in native fullscreen owns its own Space; returning to it leaves the window
  `AXMain` but never key, so GLFW believes nothing is focused and discards
  every keystroke. kitty 0.48.2 carries the upstream fix for the windowed case
  but it is guarded on `!focusedWindowId` and does not cover native
  fullscreen. `docs/MACOS-FOCUS.md` documents both remedies and ships
  `gwae-focus-fix`, an NSWorkspace observer that re-focuses the window.

### Changed
- The E2E harness no longer hangs on an animating screen. `press()` drained
  "until output goes quiet", which never happens once the onboarding banner
  animates, and `screen()` could capture a half-written frame. Draining is now
  bounded and `screen()` returns a frame known to have been written end to
  end, so the suite reports a result instead of having to be killed by hand.

## [1.0.0] - 2026-08-25

First stable release. gwae ships as one static binary for macOS, Linux,
and Windows with the scrolling strip grid, quantized viewport, OSC 133 agent
dashboard, smart-jump, guided onboarding, Kitty graphics passthrough, theme
presets, and live-PTY E2E coverage. MIT licensed.

### Added
- **`⌥+↑` / `⌥+↓` read back through a pane's scrollback.** With the wheel no
  longer claimed by gwae (see Removed), the keyboard is the only route into
  a pane's history, so it needed one: `⌥+↑`/`⌥+↓` move three rows a notch, and
  `⌥+Shift+↑/↓` or `⌥+PageUp/PageDown` move about a screenful. Typing snaps the
  pane back to live, and a full-screen app on the alternate screen (vim,
  `less`) has no scrollback of ours to move, so it gets the arrow keys it
  expects instead. Covered by `tests/scrollback_e2e.rs`, which drives the real
  binary and reconstructs the painted screen.

- **Onboarding offers to install `btm`.** The last question of the guided setup
  offers [bottom](https://github.com/ClementTsang/bottom), the system monitor
  that makes a good permanent neighbour to an agent pane, defaulting to yes. On
  macOS a yes installs Homebrew first when it is missing: that is gwae's
  implementation detail, so it happens silently rather than becoming a second
  question about a package manager the user may never have heard of. The offer
  is skipped entirely when `btm` is already installed (a question whose only
  honest answer is "already done" teaches people that setup asks things it
  already knows), and `GWAE_NO_INSTALL=1` turns it off for unattended runs.
  The summary reports what actually happened on the machine, not what was
  answered: "yes" and "installed" are different claims.

- **`gwae tune` reports input latency across all three layers.** A keystroke
  crosses macOS, your terminal, and gwae — and gwae twice, since what
  you see is the program's echo making the return trip. Tuning only gwae's
  own knob therefore fixes a third of the problem. `tune` probes all three and
  says which are slower than they need to be, with the exact command for each.
  It writes **only gwae's own config**; macOS globals and your terminal's
  config are printed for you to apply, never edited silently. First-run
  onboarding offers the same thing once, right after you pick an agent, and
  stays silent when there is nothing to fix. `doctor` carries a summary line,
  and `docs/LATENCY.md` explains the reasoning (including why removing
  gwae's wait entirely would make typing *worse*, not better).

- **The first pane opens on your agent, not a bare shell.** gwae exists to
  drive agent harnesses, but every launch dropped you at a shell prompt to
  type the harness name yourself. Pane 1.1 now runs the same agent gateway
  `⌥+;` uses, so startup has exactly two outcomes: your configured agent is
  already running, or you get the selector and pick one (which is then saved,
  making every later launch the first case). `gwae run <cmd>` still wins,
  since that is you being specific.

- **Detection is no longer limited to an allowlist.** The picker only knew a
  fixed list of harnesses, so anything newer than the release — or a personal
  wrapper script — was invisible. It now merges three sources: `agents` from
  your config, the names it can label, and a scan of `PATH` for agent-shaped
  commands. You can also just type a command at the prompt. The scan skips
  system directories, without which a stock macOS `PATH` offers `ssh-agent`,
  `KernelEventAgent`, `b64encode` and the disk tool `gpt` above the real
  entries.

- **`⌥+;` now works before you have picked an agent.** It ran `default_agent`
  blind, so on a machine without that harness installed the pane's child died
  the instant it spawned and left a blank box with no explanation — the same
  thing that happens if you typo the command. The key now opens an *agent
  gateway* (`gwae agent`) in the pane: when `default_agent` resolves it
  `exec`s it immediately and paints nothing, and otherwise it lists the
  harnesses actually found on your `PATH` (`jcode`, `claude`, `codex`,
  `gemini`, `opencode`, `crush`, `aider`, `cursor-agent`, `amp`, `goose`),
  runs the one you choose, and saves it as `default_agent` so the next `;` is
  instant. Choosing nothing, or having nothing installed, opens a plain
  `$SHELL` with a note saying why. Because the gateway `exec`s, the pane's
  process *is* the harness: same pid, same PTY, and its own window title still
  reaches the host. `gwae doctor` reports the same resolution, and
  `gwae agent --print` shows it without prompting or running anything.

- **`⌥+<number>` reaches columns past 9.** `⌥+1..9` jumped on the keystroke,
  which capped addressable columns at nine: there is no `⌥+10` key, so a wide
  strip could only be reached by walking `⌥+l`. Holding `⌥` is already a mode
  (it reveals the HUD/minimap), so digits typed while it is down now accumulate
  into one number and commit when the modifier is released — `⌥` + `1` `2`
  focuses column 12. A pending number is echoed along the bottom row so a
  half-typed address is never mistaken for a dropped keystroke. Terminals that
  do not report a bare `⌥` release (no Kitty keyboard protocol) commit on a
  500ms idle instead, and any other chord commits immediately, so single-digit
  jumps feel exactly as they did.

### Changed
- **Onboarding is one question per screen, driven with the arrow keys.** The
  guided setup was a single long transcript of numbered lists that scrolled
  past as you answered, and every question needed a number followed by Enter.
  It now clears to one question at a time: `↑↓` or `j`/`k` moves the highlight,
  `→`/`l`/`⏎` goes to the next question, `←`/`h`/`⌫` goes *back* to the
  previous one with your earlier answer still selected, and a digit picks an
  option outright without an Enter. The flow ends on a summary screen listing
  every setting as it now stands and the file it landed in — itself a step you
  can back out of, so an answer you regret on the way out is fixable without
  re-running setup.

- **Latency tuning is applied silently, before the first question.** It used to
  be a prompt at the end of onboarding, which asked users to adjudicate a
  number they cannot evaluate. `input_poll_ms` has exactly one right answer, so
  gwae now sets it in its own config file before setup draws anything, and
  the summary screen reports only what is left for the user to do (kitty and
  macOS settings, which gwae will never edit for them).

- **The inset skeleton frames now ship off.** Framing every column and insetting
  its content by a cell is a strong look, and it was both the default and a
  setup question. Panes are now full-bleed out of the box, with focus shown as
  an accent background tint; `skeleton = true` brings the frames back for
  anyone who wants them, and setup no longer asks. Placeholder boxes are no
  longer coupled to the frames, so an empty grid still shows where panes go
  (and still advertises the keybindings via `[cowsay]`) either way.

- **`default_agent` now defaults to unset rather than `"jcode"`.** Defaulting
  to one vendor's harness meant every user who had not installed *that* tool
  hit the dead-pane path above on their first `⌥+;`. Unset is now a normal
  state that the gateway resolves interactively, so first run works no matter
  which agent you use. An explicit `default_agent` keeps behaving exactly as
  before.

- **Key hints now name the platform's own modifier.** The cowsay hints and the
  cheat-sheet HUD hard-coded macOS vocabulary (`⌥`, `↵`, `⇧`), which is
  meaningless on Linux/Windows where the same key is `Alt` and the glyphs may
  not even exist in the terminal font. Both surfaces resolve key names through
  a new `keys` module, so they read `Alt+g` / `Enter` off macOS and can never
  disagree with each other.

### Removed
- **Mouse wheel scrollback, and the `mouse` / `scroll_lines` keys.** gwae
  captured the wheel to scroll the pane under the cursor, which meant it also
  had to translate the wheel into arrow keys for alt-screen pagers, and it put
  two knobs in the config (and two questions in setup) for behavior most users
  never asked to change. The wheel now goes to a child that requested mouse
  reporting, verbatim in its own coordinates, and nowhere else. Mouse capture
  itself stays on, since click-to-focus and drag-to-copy depend on it. Old
  configs keep loading: the keys are simply no longer read. Scrollback moves
  with the new `⌥+↑/↓` binding below.

### Fixed
- **Hints no longer teach bindings that do not exist.** The default cowsay list
  advertised `c` for "new pane" (never implemented) and told users to "press ;"
  with no modifier at all, which just types a semicolon into the focused pane;
  the HUD listed the same phantom `c` and labelled `q` as "quit" when it kills
  a pane (`⇧q` quits). The hint list is rewritten from the real key table and
  covered by tests that fail if a hint names a dead binding.

### Added
- **Empty grid cells now document themselves with a cowsay hint**: an empty
  placeholder box showed only its big block-font `strip.cell` identifier, which
  says *where* you are but not what to do about it. Each empty box now draws a
  small cow under the identifier speaking a keybinding hint (`Alt-Enter opens a
  column here`, `Press ; to spawn an agent`, ...), so a fresh workspace teaches
  its own bindings. The art is generated in-process (no `cowsay(1)` dependency)
  and wrapped to the box width. Which box says what is chosen by hashing the
  cell's position, never randomly, so a box always says the same thing and idle
  gwae still paints zero cells per frame. The identifier always wins: boxes
  too narrow (under 23 cells) or too short for both degrade to the label alone
  rather than a clipped cow. Configure via `[cowsay]` `enabled` / `messages`;
  both are picked up by live config reload.
- **Kitty graphics passthrough: images now render inside panes**: vt100 (the
  hosted emulator) silently swallows Kitty graphics APCs, so any child that
  drew images (jcode diagrams/screenshots, `kitten icat`) showed nothing.
  gwae now scans each pane's raw output with a chunk-safe state machine,
  forwards complete `ESC _ G … ESC \` sequences verbatim to the host terminal
  (when the host speaks the protocol: Kitty/Ghostty/WezTerm by env, or forced
  via `GWAE_KITTY_GRAPHICS=1/0`), and preserves the combining diacritics on
  `U+10EEEE` Unicode-placeholder cells through the grid and the painter, so
  virtual placements land exactly inside their pane and clip with it. Graphics
  *queries* (`a=q`) are dropped rather than forwarded because the host's reply
  cannot be routed back to the child. Combining marks on ordinary text
  (é as `e`+U+0301) also survive the grid now instead of being stripped.
- **The minimap is now an agent dashboard**: each pane's tile is tinted by
  live status - blue `»` working, amber `!` wants attention, green `✓` done,
  red `✗` failed (non-zero exit) - with the pane's `⌥+digit` column address in
  its first cell, a `❯` chevron marking the focused strip, and a one-line
  summary above the map tallying panes by status (`5 »2 !1 ✓1 ✗1`). Status is
  driven by OSC 133 shell integration when the pane emits it (`A` prompt,
  `C` running, `D;n` done/failed); panes without shell integration fall back
  to an output-activity heuristic (a few seconds of silence → wants
  attention). The map now appears whenever more than one pane exists, not
  only with multiple strips. Configurable under `[minimap]`
  (`show`, `max_width`, `max_rows`, `show_counts`).
- **Smart-jump (`⌥+g`)**: jump straight to the pane that needs
  you - failed beats waiting-for-input beats done, nearest first in layout
  order - crossing strips and following with the scroll. Does nothing while
  every other pane is happily working.
- **Touchpad/wheel scrolling scrolls the pane, not the host terminal**: gwae
  now captures the mouse, so a scroll gesture moves the scrollback of the pane
  under the cursor instead of falling through to the host terminal (where it
  scrolled the host's own buffer and walked the shell's previous/next prompt
  history). Panes that requested mouse reporting receive the event verbatim in
  their own grid coordinates; a pane on the alternate screen without mouse
  reporting (e.g. `less`) receives arrow keys. Typing snaps a scrolled-back
  pane back to the live bottom. Configurable with `mouse` and `scroll_lines`.

### Fixed
- **Pane close keeps the focus position**: closing a pane (`⌥+q` or process
  exit) used to always shift focus to the left neighbor. Focus now stays in
  the same slot, taking over the column that compacts in from the right, and
  only moves left when the closed pane was the rightmost one.
- **SGR attributes no longer bleed across a row ("line overflow")**: the
  painter reset attributes once per row but SGR codes are additive, so an
  underlined/bold run (e.g. a popup's underlined entries) leaked its
  attributes into every later run on that row, drawing underlines out to the
  right screen edge. The painter now resets attributes at the start of every
  style run.
- **Rightmost pane no longer overflows the viewport**: column x-positions are
  now computed by rounding *cumulative boundaries* (accumulated in exact
  twelfths of a cell) instead of summing per-column `ceil` widths. On viewport
  widths not divisible by 4, four quarter columns previously came out 1-3
  cells too wide and the excess clipped the rightmost pane; they now tile the
  viewport exactly, each within 1 cell of its ideal share.

### Added
- **Panes close naturally on process exit**: when a pane's child process ends
  (shell `exit`, agent quits, crash), the pane is removed from the layout and
  the strip collapses exactly like `⌥+q`: columns compact leftward and focus
  **stays in the same slot**, landing on the column that slides in from the
  right (or the pane above in a stack), and only falls to the left neighbor
  when nothing is left to the right.
  Closing the last pane quits gwae. Previously an exited pane lingered as a
  dead frozen pane and `⌥+q` was the only way to clear it.
- **Fixed-width panes**: every column now renders at its own fixed preset
  fraction of the viewport (new columns default to `1/4`), and a strip that
  grows past the edge keeps column sizes and **scrolls right** instead of
  shrinking all columns to fit. `⌥+r` (Option key on macOS) cycles the focused
  width `1/3 → 1/2 → 1/4`.
- **Focused-pane accent frame**: the focused pane is now ringed with a 1-cell
  accent frame (default `#7aa2f7`, themeable via `config.focus_color`) instead
  of a faint gray background tint. The frame is an overlay on the pane's edge
  cells, so it never shifts or resizes the pane, and it stays visible over
  panes that paint their own background.
- **Spawn an agent pane with `;`**: `⌥+;` (the Option key on macOS)
  spawns a new pane running the configured agent harness (`config.default_agent`,
  default `jcode`) at the rightmost of the focused strip and switches focus to
  it. Configurable via `default_agent = "claude"` (or any command).
- **Keybinding tweaks**: `⌥+q` now kills the focused pane (matching `⌥+x`)
  instead of quitting; quit is `⌥+Shift+q`. On macOS the `⌥+;` / `⌥+q`
  chords work out of the box (Option+`;` = `…`, Option+`q` = `œ`), no
  Option-as-Alt needed.
- **M0 renderer**: single-process, multi-pane PTY cell renderer. The `gwae`
  binary spawns real panes, composes them into one 2D cell buffer, diffs and
  paints frames, and streams pane output live. Full 300x80 repaint measured at
  ~0.05 ms.
- **Content-width / horizontal-overflow scroll**: a pane's logical grid width
  is decoupled from its visible column width (`config.content_width`, default
  240). `⌥+Left/Right` pans across overflowing content.
- Interactive keybindings: focus (`⌥+hjkl`), move (`⌥+Shift+hjkl`), new
  column (`⌥+a`/`⌥+Enter`), split below (`⌥+s`), cycle width (`⌥+r/z`),
  kill pane (`⌥+x`), row viewport scroll (`⌥+[/]`), column jump (`⌥+1..9`),
  quit (`⌥+q`). (`⌥` is the Option key on macOS, Alt elsewhere.)
- `Makefile` with `build` / `install` / `check` / `test` targets.
- Timeline: README status/usage, e2e PTY render test, `pane_window` unit tests.
- Cargo workspace scaffold with four crates:
  `gwae` (bin), `gwae-layout`, `gwae-term`, `gwae-testkit`.
- `gwae-layout`: the pure 2D grid-of-strips core (rows/columns/panes,
  follow-focus scroll, verbs) with `proptest` invariant properties.
- `gwae-term`: the `TermGrid` emulator facade (ADR-004) + `NullGrid`.
- `gwae-testkit`: `FakeTerminal` for scripted/rendered-frame tests.
- `gwae` bin: `clap` CLI (`run`/`new`/`setup`/`doctor`) + TOML config loader.
- MIT license, docs (ARCHITECTURE / LAYOUT-SPEC / COMPARISON / CONFIG / ROADMAP),
  CI workflow, packaging scaffolding, scripts, issue templates.
