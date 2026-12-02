# Plan: every gwae keybind is user-reprogrammable

## Today
- `binds.rs` `BINDS` is a static table, but only drives the HUD, help text and a test. It is not the dispatcher.
- `tui/input.rs::handle_key` hardcodes the real bindings three times: macOS Option glyphs (`˙ ∆ ˚ ¬ … œ ƒ ∂ ∫ ÷ ¿ Ó Ô  Ò`), Alt+letter, and Ctrl+Shift+j/k, plus Alt+arrows, Alt+Enter, scroll step sizes.
- `tui/app.rs` (~line 920) re-lists the same Option glyphs to decide what dismisses the explorer and what counts as a focus move.
- `tui/quit_confirm.rs` hardcodes Alt+Shift+q and its own y/n/esc keys.
- `keys.rs` renders labels with fixed macOS glyphs.

## Target model
1. **Command enum** (`binds::Command`): every bindable verb with a stable snake_case name: `focus_left`, `move_pane_up`, `spawn_agent`, `split_below`, `new_column`, `cycle_width`, `toggle_full_width`, `kill_pane`, `quit`, `explore`, `toggle_hud`, `scroll_up{lines}`, `scroll_down{lines}`, `passthrough`, `unbind`. Wraps `gwae_layout::Action` plus the TUI-only `Cmd`s.
2. **KeySpec**: parsed from strings like `alt+h`, `alt+shift+h`, `ctrl+shift+k`, `alt+enter`, `alt+pageup`, `alt+/`. Normalized once to `(mods, logical key)`.
3. **Option-glyph folding happens before lookup, not in the table.** Extend `apply_native_option` so a bare `˙` with no ALT flag is rewritten to `alt+h` using a macOS US layout reverse map (`option_glyphs.rs`, one place). Then the keymap only ever talks about `alt+h`, and the duplicated glyph arms in `handle_key` and `app.rs` disappear. Users on other layouts can override the glyph map in config.
4. **Keymap** = `HashMap<KeySpec, Command>` built as `defaults() ⊕ user overrides`. `BINDS` becomes the defaults source, so HUD, help, and dispatch share one table and can never drift.
5. **Modes**: separate keymaps for `normal`, `explorer`, `quit_confirm` (and future pickers). `app.rs` asks the keymap "is this a focus/nav command?" instead of matching glyphs.
6. **Labels**: `Bind::label()` renders from the live KeySpec via `keys.rs`, so the HUD shows the user's bindings.

## Config surface (`~/.config/gwae/config.toml`)
```toml
[keys]
"alt+h" = "focus_left"
"alt+n" = "new_column"
"alt+enter" = "unbind"
"alt+u" = { command = "scroll_up", lines = 10 }

[keys.quit_confirm]
"y" = "confirm"
"esc" = "cancel"

[keys.option_glyphs]
"˙" = "h"
```
- `unbind` returns the chord to the pane as raw bytes.
- `gwae keys` (new subcommand) prints the effective keymap, `gwae doctor` reports conflicts, unknown commands, and unparseable specs with line numbers.
- Hot reload via existing `reload.rs` / `config_io.rs`.

## Invariants to keep (tests already encode most)
- Destructive verbs (`kill_pane`, `quit`) never fire on key repeat, configurable per command with a `repeat = false` default for those.
- Plain Ctrl+j/k always reach the pane. Caps Lock never triggers shift chords. Alt+Shift+letter not bound is forwarded uppercased.
- Unbound keys always fall through to `key_bytes`.

## Steps (one commit each)
1. Add `KeySpec` parser + `Command` names + round-trip tests. No behavior change.
2. Move glyph folding into `option_glyphs.rs` and `apply_native_option`. Delete glyph arms from `handle_key`. Existing input tests must pass unchanged.
3. Build default `Keymap` from `BINDS` (fill in missing entries: Alt+arrows, Alt+r, Ctrl+Shift+j/k). Rewrite `handle_key(ev, &Keymap)` as normalize then lookup then fallback. Add a test that every `BINDS` entry dispatches to its effect.
4. Replace the glyph list in `app.rs` explorer-dismiss logic with keymap queries.
5. Mode keymaps for `quit_confirm` (and explorer).
6. `[keys]` config parsing, merge, validation, `gwae keys`, doctor checks, hot reload.
7. HUD and help render from the live keymap. README/CHANGELOG section with the command list.

## Merge status
`spawn-dir-lucky` is now merged with `main` (0 behind). Conflict was main's built-in dir picker drill-in vs this branch deleting that picker for yazi; resolved by keeping the yazi path. Unit tests pass (348). `agent_e2e` failures also fail on `main`, so they predate this.
