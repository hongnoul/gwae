#[cfg(test)]
use crate::keys;
use crate::theme::{Palette, ThemeConfig};
use gwae_layout::Width;
use serde::de::{self, Visitor};
use serde::Deserialize;
use std::fmt;
use std::path::PathBuf;

fn default_input_poll_ms() -> u64 {
    1
}

pub fn home_dir() -> Option<PathBuf> {
    if let Some(h) = std::env::var_os("HOME").filter(|s| !s.is_empty()) {
        return Some(PathBuf::from(h));
    }
    #[cfg(windows)]
    if let Some(h) = std::env::var_os("USERPROFILE").filter(|s| !s.is_empty()) {
        return Some(PathBuf::from(h));
    }
    None
}

fn default_startup_hud() -> bool {
    false
}

fn default_prewarm_agent() -> bool {
    true
}

fn default_spawn_in_focused_cwd() -> bool {
    true
}

#[derive(Debug, Clone, Deserialize)]
#[serde(default)]
pub struct EmptyStrip {
    pub command: String,
    pub cwd: String,
    pub width: Width,
    pub then: String,
}

impl Default for EmptyStrip {
    fn default() -> Self {
        EmptyStrip {
            command: String::new(),
            cwd: "~".into(),
            width: Width::DEFAULT,
            then: "agent".into(),
        }
    }
}

pub const DEFAULT_STRIP_COMMAND: &str = "yazi";

fn on_path(bin: &str) -> bool {
    std::env::var_os("PATH")
        .is_some_and(|path| std::env::split_paths(&path).any(|d| d.join(bin).is_file()))
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StripRun {
    Nothing,
    Command(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StripThen {
    Agent,
    Shell,
    Nothing,
    Command(String),
}

impl EmptyStrip {
    pub fn run(&self) -> StripRun {
        match self.command.trim() {
            "" if on_path("yazi") => StripRun::Command(format!("exec {DEFAULT_STRIP_COMMAND}")),
            "" | "none" | "off" => StripRun::Nothing,
            c => StripRun::Command(format!("exec {c}")),
        }
    }

    pub fn start_dir(&self) -> Option<PathBuf> {
        match self.cwd.trim() {
            "" | "spawn" => None,
            c => Some(crate::spawndir::expand(c)).filter(|p| p.is_dir()),
        }
    }

    pub fn then(&self) -> StripThen {
        match self.then.trim() {
            "" | "agent" => StripThen::Agent,
            "shell" => StripThen::Shell,
            "none" | "off" => StripThen::Nothing,
            c => StripThen::Command(c.to_string()),
        }
    }
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct StartupPane {
    pub width: Width,
    pub command: String,
}

#[derive(Debug, Clone, Copy, Default, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum ImagePane {
    #[default]
    Auto,
    Off,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(default)]
pub struct Config {
    pub default_column_width: Width,
    pub agent: String,
    pub agent_dir: String,
    pub empty_strip: EmptyStrip,
    #[serde(default = "default_spawn_in_focused_cwd")]
    pub spawn_in_focused_cwd: bool,
    #[serde(default = "default_prewarm_agent")]
    pub prewarm_agent: bool,
    pub startup_panes: usize,
    #[serde(rename = "startup_pane", default)]
    pub startup_pane: Vec<StartupPane>,
    #[serde(default)]
    pub startup_command: String,
    #[serde(default = "default_startup_hud")]
    pub startup_hud: bool,
    pub theme: ThemeConfig,
    pub image_pane: ImagePane,
    pub minimap: Minimap,
    #[serde(default = "default_input_poll_ms")]
    pub input_poll_ms: u64,
    pub update: Update,
    #[serde(default)]
    pub keys: std::collections::BTreeMap<String, String>,
    #[serde(default)]
    pub option_glyphs: std::collections::BTreeMap<String, String>,
    #[serde(default)]
    pub picker_keys: std::collections::BTreeMap<String, String>,
}

impl Default for Config {
    fn default() -> Self {
        Config {
            default_column_width: Width::DEFAULT,
            agent: String::new(),
            agent_dir: String::new(),
            empty_strip: EmptyStrip::default(),
            spawn_in_focused_cwd: default_spawn_in_focused_cwd(),
            prewarm_agent: default_prewarm_agent(),
            startup_panes: 1,
            startup_command: String::new(),
            startup_pane: Vec::new(),
            startup_hud: default_startup_hud(),
            theme: ThemeConfig::default(),
            image_pane: ImagePane::default(),
            minimap: Minimap::default(),
            input_poll_ms: default_input_poll_ms(),
            update: Update::default(),
            keys: Default::default(),
            option_glyphs: Default::default(),
            picker_keys: Default::default(),
        }
    }
}

impl Config {
    pub fn default_path() -> PathBuf {
        if let Ok(xdg) = std::env::var("XDG_CONFIG_HOME") {
            return PathBuf::from(xdg).join("gwae/gwae.toml");
        }
        home_dir()
            .unwrap_or_default()
            .join(".config/gwae/gwae.toml")
    }

    pub fn palette(&self) -> Palette {
        self.theme.resolve()
    }

    pub fn adopt_appearance(&mut self, new: Config) {
        let Config {
            startup_panes,
            startup_pane,
            agent_dir,
            ..
        } = self.clone();
        *self = Config {
            startup_panes,
            startup_pane,
            agent_dir,
            ..new
        };
    }

    pub fn keymap(&self) -> (crate::keymap::Keymap, Vec<String>) {
        let (km, mut warnings) = crate::keymap::Keymap::build(&self.keys, &self.option_glyphs);
        let km = km.with_picker_overrides(&self.picker_keys, &mut warnings);
        (km, warnings)
    }

    pub fn install_keymap(&self) {
        let (km, warnings) = self.keymap();
        for w in &warnings {
            tracing::warn!("config: {w}");
        }
        crate::keymap::install(km);
    }

    pub fn spawn_dir(&self) -> &str {
        &self.agent_dir
    }

    pub fn spawn_follows_focused_cwd(&self) -> bool {
        self.spawn_in_focused_cwd
    }

    pub fn load(path: &std::path::Path) -> Config {
        match Config::load_checked(path) {
            Ok(c) => c,
            Err(e) => {
                tracing::warn!("ignoring config {path:?}: {e}");
                Config::default()
            }
        }
    }

    pub fn load_checked(path: &std::path::Path) -> Result<Config, String> {
        match std::fs::read_to_string(path) {
            Ok(text) => toml::from_str(&text).map_err(|e| e.to_string()),
            Err(_) => Ok(Config::default()),
        }
    }

    pub fn mtime(path: &std::path::Path) -> Option<std::time::SystemTime> {
        std::fs::metadata(path).ok()?.modified().ok()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum MinimapMode {
    #[default]
    Off,
}

impl<'de> Deserialize<'de> for MinimapMode {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        struct V;
        impl<'de> Visitor<'de> for V {
            type Value = MinimapMode;
            fn expecting(&self, f: &mut fmt::Formatter) -> fmt::Result {
                f.write_str("off (plus legacy reserved / reserved_quasimode as off)")
            }
            fn visit_str<E>(self, v: &str) -> Result<Self::Value, E>
            where
                E: de::Error,
            {
                match v.to_ascii_lowercase().as_str() {
                    "off" => Ok(MinimapMode::Off),
                    "reserved" | "reserved_quasimode" => Ok(MinimapMode::Off),
                    _ => Err(de::Error::unknown_variant(v, &["off"])),
                }
            }
            fn visit_string<E>(self, v: String) -> Result<Self::Value, E>
            where
                E: de::Error,
            {
                self.visit_str(&v)
            }
        }
        deserializer.deserialize_any(V)
    }
}

#[derive(Debug, Clone, Deserialize)]
#[serde(default)]
pub struct Update {
    pub check: bool,
    pub source: String,
}

impl Default for Update {
    fn default() -> Self {
        Update {
            check: true,
            source: String::new(),
        }
    }
}

impl Update {
    pub fn source(&self) -> Option<crate::update::Source> {
        if self.source.trim().is_empty() {
            return None;
        }
        match crate::update::Source::parse(&self.source) {
            Some(s) => Some(s),
            None => {
                tracing::warn!(
                    "unknown update.source {:?}; detecting instead. Valid: {}",
                    self.source,
                    crate::update::Source::NAMES.join(", ")
                );
                None
            }
        }
    }

    pub fn bad_source(&self) -> Option<&str> {
        let s = self.source.trim();
        if s.is_empty() || crate::update::Source::parse(s).is_some() {
            return None;
        }
        Some(s)
    }

    pub fn source_detected(&self) -> crate::update::Source {
        crate::update::detect(&crate::update::probe(self.source()))
    }
}

#[derive(Debug, Clone, Copy, Deserialize)]
#[serde(default)]
pub struct Minimap {
    pub show: bool,
    pub mode: MinimapMode,
    pub max_rows: u16,
}

impl Minimap {
    pub fn chrome_rows(&self) -> u16 {
        0
    }
}

impl Default for Minimap {
    fn default() -> Self {
        Minimap {
            show: true,
            mode: MinimapMode::default(),
            max_rows: 6,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gwae_term::CColor;

    fn parse(toml: &str) -> Config {
        toml::from_str(toml).expect("config parses")
    }

    #[test]
    fn keys_table_rebinds_through_the_keymap() {
        use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
        let cfg = parse(
            "[keys]\n\"alt+n\" = \"new_column\"\n\"alt+q\" = \"unbind\"\n\"alt+z\" = \"bogus\"\n[option_glyphs]\n\"ħ\" = \"alt+n\"\n",
        );
        let (km, warnings) = cfg.keymap();
        assert_eq!(warnings.len(), 1, "{warnings:?}");
        let new_col = Some(crate::keymap::Command::Act(gwae_layout::Action::NewColumn));
        assert_eq!(
            km.lookup(&KeyEvent::new(KeyCode::Char('n'), KeyModifiers::ALT)),
            new_col
        );
        assert_eq!(
            km.lookup(&KeyEvent::new(KeyCode::Char('ħ'), KeyModifiers::NONE)),
            new_col
        );
        assert_eq!(
            km.lookup(&KeyEvent::new(KeyCode::Char('q'), KeyModifiers::ALT)),
            None
        );
    }

    #[test]
    fn cheat_sheet_labels_name_the_platform_modifier() {
        let m = keys::mod_key();
        let ctrl = keys::ctrl_key();
        assert_eq!(m, "⌥");
        let mut chords = 0;
        for b in crate::binds::BINDS {
            let label = b.label();
            assert!(
                !label.contains("Alt"),
                "label {label:?} uses the wrong platform's modifier name"
            );
            match b.trigger {
                crate::binds::Trigger::Chord(_)
                | crate::binds::Trigger::ShiftChord(_)
                | crate::binds::Trigger::EnterChord
                | crate::binds::Trigger::ModProse(_) => {
                    chords += 1;
                    assert!(label.contains(m), "label {label:?} does not mention {m:?}");
                }
                crate::binds::Trigger::CtrlShift(_) => {
                    chords += 1;
                    assert!(
                        label.contains(ctrl),
                        "label {label:?} does not mention {ctrl:?}"
                    );
                }
                crate::binds::Trigger::Prose(_) => {}
            }
        }
        assert!(chords > 0, "some labels are chords");
    }

    #[test]
    fn cheat_sheet_does_not_teach_dead_keys() {
        let m = keys::mod_key();
        let ctrl = keys::ctrl_key();
        for b in crate::binds::BINDS {
            let label = b.label();
            assert!(
                !label.to_lowercase().starts_with("press "),
                "label {label:?} omits the modifier"
            );
            match b.trigger {
                crate::binds::Trigger::Prose(_) => {
                    assert!(
                        label == keys::paste_key() || label == "click",
                        "prose label {label:?} names no modifier and is not a known exception"
                    );
                }
                _ => {
                    assert!(
                        label.contains(m) || label.contains(ctrl),
                        "label {label:?} names no modifier"
                    );
                }
            }
        }
    }

    #[test]
    fn retired_mouse_keys_are_ignored_not_fatal() {
        let cfg = parse("mouse = false\nscroll_lines = 7\nstartup_panes = 2\n");
        assert_eq!(cfg.startup_panes, 2);
    }

    #[test]
    fn defaults_apply_when_omitted() {
        let cfg = parse("");
        assert_eq!(cfg.startup_panes, 1);
        assert_eq!(cfg.palette(), Palette::RETRO);
    }

    #[test]
    fn theme_overrides_layer_on_retro() {
        let cfg = parse("[theme]\naccent = \"#ff00ff\"\n");
        assert_eq!(cfg.palette().accent, CColor::Rgb(0xff, 0x00, 0xff));
        assert_eq!(cfg.palette().base, Palette::RETRO.base);
    }

    #[test]
    fn retired_theme_keys_are_ignored_not_fatal() {
        let cfg = parse(
            "theme = \"nord\"\nbackground = 235\nfocus_color = 36\nskeleton_color = \"#333333\"\n",
        );
        assert_eq!(cfg.startup_panes, 1);
        assert_eq!(cfg.palette(), Palette::RETRO);
        let cfg = parse("[theme]\naccent = \"#ff0000\"\n");
        assert_eq!(cfg.palette().accent, CColor::Rgb(0xff, 0, 0));
    }

    #[test]
    fn startup_command_and_hud_default_to_shell_without_flash() {
        assert_eq!(parse("").startup_command, "");
        assert!(!parse("").startup_hud);
        assert_eq!(
            parse("startup_command = \"yazi ~\"").startup_command,
            "yazi ~"
        );
        assert!(parse("startup_hud = true").startup_hud);
    }

    #[test]
    fn startup_panes_parses() {
        let cfg = parse("startup_panes = 2");
        assert_eq!(cfg.startup_panes, 2);
    }

    #[test]
    fn startup_pane_list_parses_widths_and_commands() {
        let cfg = parse(
            "[[startup_pane]]\nwidth = \"quarter\"\n\n\
             [[startup_pane]]\nwidth = \"half\"\ncommand = \"yazi ~\"\n",
        );
        assert_eq!(cfg.startup_pane.len(), 2);
        assert_eq!(
            cfg.startup_pane[0].width,
            Width::Preset(gwae_layout::Preset::Quarter)
        );
        assert_eq!(cfg.startup_pane[0].command, "");
        assert_eq!(
            cfg.startup_pane[1].width,
            Width::Preset(gwae_layout::Preset::Half)
        );
        assert_eq!(cfg.startup_pane[1].command, "yazi ~");
        assert!(parse("").startup_pane.is_empty());
        let cfg = parse("[[startup_pane]]\ncommand = \"htop\"\n");
        assert_eq!(cfg.startup_pane[0].width, Width::DEFAULT);
    }

    #[test]
    fn image_pane_defaults_to_auto_parses_off_and_rejects_unknown() {
        assert_eq!(parse("").image_pane, ImagePane::Auto);
        assert_eq!(parse("image_pane = \"auto\"").image_pane, ImagePane::Auto);
        assert_eq!(parse("image_pane = \"off\"").image_pane, ImagePane::Off);
        assert!(toml::from_str::<Config>("image_pane = \"tiles\"").is_err());
    }

    #[test]
    fn retired_minimap_modes_are_parse_errors() {
        for m in ["overlay", "edge_ticks", "edgeticks"] {
            let src = format!("[minimap]\nmode = \"{m}\"\n");
            assert!(
                toml::from_str::<Config>(&src).is_err(),
                "{m} must be rejected"
            );
        }
        for m in ["off", "reserved", "reserved_quasimode"] {
            let cfg = parse(&format!("[minimap]\nmode = \"{m}\"\n"));
            assert_eq!(cfg.minimap.mode, MinimapMode::Off);
        }
    }

    #[test]
    fn retired_minimap_max_width_is_ignored_not_fatal() {
        let cfg = parse("[minimap]\nmax_width = 40\nmax_rows = 5\n");
        assert_eq!(cfg.minimap.max_rows, 5);
    }

    #[test]
    fn retired_minimap_show_counts_is_ignored_not_fatal() {
        for v in ["true", "false"] {
            let cfg = parse(&format!("[minimap]\nshow_counts = {v}\nmax_rows = 4\n"));
            assert_eq!(cfg.minimap.max_rows, 4);
        }
    }

    #[test]
    fn empty_strip_defaults_to_yazi_when_installed_and_takes_any_command() {
        let d = parse("");
        let auto = if on_path("yazi") {
            StripRun::Command(format!("exec {DEFAULT_STRIP_COMMAND}"))
        } else {
            StripRun::Nothing
        };
        assert_eq!(d.empty_strip.run(), auto);
        assert_eq!(d.empty_strip.then(), StripThen::Agent);
        assert_eq!(d.empty_strip.start_dir(), home_dir().filter(|h| h.is_dir()));
        assert_eq!(
            parse("[empty_strip]\ncwd = \"spawn\"\n")
                .empty_strip
                .start_dir(),
            None
        );
        assert_eq!(d.empty_strip.width, Width::DEFAULT);
        let y = parse("[empty_strip]\ncommand = \"yazi --cwd-file=$GWAE_CWD_FILE\"\nwidth = \"half\"\nthen = \"nvim $GWAE_PICKED\"\n");
        assert_eq!(
            y.empty_strip.run(),
            StripRun::Command("exec yazi --cwd-file=$GWAE_CWD_FILE".into())
        );
        assert_eq!(
            y.empty_strip.width,
            Width::Preset(gwae_layout::Preset::Half)
        );
        assert_eq!(
            y.empty_strip.then(),
            StripThen::Command("nvim $GWAE_PICKED".into())
        );
        assert_eq!(
            parse("[empty_strip]\ncommand = \"none\"\nthen = \"shell\"\n")
                .empty_strip
                .run(),
            StripRun::Nothing
        );
        assert_eq!(
            parse("[empty_strip]\nthen = \"shell\"\n")
                .empty_strip
                .then(),
            StripThen::Shell
        );
    }

    #[test]
    fn retired_spawndir_keys_are_ignored_not_fatal() {
        let cfg = parse("harness_dirs = { jcode = \"~/git/gwae\" }\nagent_dirs = [\"~/notes\"]\nagent_dir_roots = [\"~/work\"]\nagent_dir = \"~/git\"\n");
        assert_eq!(cfg.spawn_dir(), "~/git");
    }

    #[test]
    fn retired_agents_key_is_ignored_not_fatal() {
        let cfg = parse("agents = [\"zz\"]\nagent = \"claude\"\n");
        assert_eq!(cfg.agent, "claude");
    }

    #[test]
    fn retired_default_agent_key_loads_and_is_ignored() {
        let cfg = parse("default_agent = \"claude\"\nstartup_panes = 2\n");
        assert_eq!(cfg.agent, "");
        assert_eq!(cfg.startup_panes, 2);
    }

    #[test]
    fn prewarm_agent_defaults_on_and_parses_false() {
        assert!(parse("").prewarm_agent);
        assert!(Config::default().prewarm_agent);
        assert!(!parse("prewarm_agent = false").prewarm_agent);
    }

    #[test]
    fn spawn_in_focused_cwd_defaults_on_and_parses_false() {
        assert!(parse("").spawn_in_focused_cwd);
        assert!(parse("startup_hud = false").spawn_in_focused_cwd);
        assert!(Config::default().spawn_in_focused_cwd);
        assert!(parse("spawn_in_focused_cwd = true").spawn_in_focused_cwd);
        assert!(!parse("spawn_in_focused_cwd = false").spawn_in_focused_cwd);
    }

    #[test]
    fn live_reload_adopts_the_override_but_keeps_session_state() {
        let mut live = parse("startup_panes = 3\nagent_dir = \"~/live\"\n");
        live.adopt_appearance(parse(
            "agent = \"claude\"\nstartup_panes = 9\nagent_dir = \"~/file\"\n",
        ));
        assert_eq!(live.agent, "claude");
        assert_eq!(live.startup_panes, 3);
        assert_eq!(live.agent_dir, "~/live");
    }
}
