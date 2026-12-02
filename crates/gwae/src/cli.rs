use clap::{Parser, Subcommand};

#[derive(Debug, Parser)]
#[command(
    name = "gwae",
    version,
    about = "gwae: a scrolling terminal multiplexer for macOS. Panes never shrink.",
    long_about = "A terminal-native, daemon-free multiplexer for macOS. Panes live on an infinite 2D \
                  grid of strips; Option+hjkl moves focus. Install with Homebrew: brew install hongnoul/tap/gwae."
)]
pub struct Cli {
    #[command(subcommand)]
    pub command: Option<Command>,
    #[arg(long, global = true, value_name = "PATH")]
    pub dir: Option<String>,
    #[arg(long, global = true)]
    pub new: bool,
}

#[derive(Debug, Subcommand)]
pub enum Command {
    Run {
        command: Option<String>,
    },
    Agent,
    Init {
        #[arg(long)]
        print: bool,
    },
    Setup {
        #[arg(long)]
        check: bool,
        #[arg(long, short = 'y')]
        yes: bool,
        #[arg(long, value_name = "STAGE")]
        only: Option<String>,
        #[arg(long)]
        print: bool,
    },
    #[command(alias = "update")]
    Upgrade,
    Uninstall {
        #[arg(long, short = 'y')]
        yes: bool,
    },
    Doctor,
    #[command(about = "Print the effective keybindings, including [keys] overrides from the config")]
    Keys,
    Spawn {
        #[arg(
            long,
            help = "Focus the new pane instead of staying in the current one"
        )]
        focus: bool,
        #[arg(
            trailing_var_arg = true,
            allow_hyphen_values = true,
            help = "The command and its arguments, typed into the new pane's shell. Omit for a plain shell"
        )]
        argv: Vec<String>,
    },
}
