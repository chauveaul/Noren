//! Command-line interface. Flags mirror waybar's (`-c`, `-s`, `-l`, `-b`) so existing launch
//! scripts keep working.

use std::path::PathBuf;

use clap::{Args, Parser, Subcommand, ValueEnum};

#[derive(Debug, Parser)]
#[command(
    name = "noren",
    version,
    about = "A waybar-compatible status bar for macOS",
    disable_version_flag = true
)]
pub struct Cli {
    /// Config file (default: ~/.config/noren/config, falling back to ~/.config/waybar/config).
    #[arg(short, long, value_name = "FILE", global = true)]
    pub config: Option<PathBuf>,

    /// Style sheet (default: style.css next to the config, same fallback).
    #[arg(short, long, value_name = "FILE")]
    pub style: Option<PathBuf>,

    /// Log level. `RUST_LOG` / `NOREN_LOG` take precedence and accept full filter directives.
    #[arg(short, long, value_enum, value_name = "LEVEL", global = true)]
    pub log_level: Option<LogLevel>,

    /// Only start the bar with this `id` (waybar's `-b/--bar`).
    #[arg(short, long, value_name = "ID")]
    pub bar: Option<String>,

    /// Print the module types compiled into this build and exit.
    #[arg(long)]
    pub list_modules: bool,

    /// Print the version (waybar's `-v`).
    #[arg(short = 'v', long, action = clap::ArgAction::Version)]
    pub version: (),

    #[command(subcommand)]
    pub command: Option<Command>,
}

#[derive(Debug, Subcommand)]
pub enum Command {
    /// Send a request to the running bar.
    Msg(MsgArgs),
    /// Check a config (default: the one noren would load) and its style sheet; exits 1 on
    /// errors.
    Validate {
        /// The config to check.
        path: Option<PathBuf>,
        /// Treat warnings as errors.
        #[arg(long)]
        strict: bool,
    },
    /// Print the bundled default config.
    PrintDefaultConfig,
    /// Print the bundled default style sheet.
    PrintDefaultStyle,
    /// Print the config's JSON Schema (for editor completion: `"$schema"`).
    PrintSchema,
    /// Check the environment: config, style, socket, permissions, login shell, displays.
    Doctor,
    /// The macOS permissions your config's modules need and their state; `open <name>` opens
    /// System Settings at its pane (accessibility, screen-recording, system-audio, location,
    /// bluetooth).
    Permissions {
        #[command(subcommand)]
        action: Option<PermissionsAction>,
    },
    /// The bundled themes: `list`, `print <name>`, or `apply <name>` (writes style.css next to
    /// your config; the running bar reloads it).
    Theme {
        #[command(subcommand)]
        action: ThemeAction,
    },
    /// Convert a Linux waybar config for macOS: compositor modules → niri/*, Linux commands →
    /// macOS ones, the notch. Keeps your comments; prints what it changed and what to check.
    Migrate {
        /// The waybar config (default: ~/.config/waybar/config.jsonc, config or config.json).
        src: Option<PathBuf>,
        /// Where to write it (default: ~/.config/noren/config.jsonc).
        #[arg(short, long, value_name = "FILE")]
        output: Option<PathBuf>,
        /// Print the result and the report; write nothing.
        #[arg(long)]
        dry_run: bool,
        /// Print a diff against the input and the report; write nothing.
        #[arg(long, conflicts_with = "dry_run")]
        diff: bool,
        /// Overwrite the output if it exists.
        #[arg(long)]
        force: bool,
        /// Treat the Mac as notched (default: detected from the built-in display).
        #[arg(long, conflicts_with = "no_notch")]
        notch: bool,
        /// Treat the Mac as not notched.
        #[arg(long)]
        no_notch: bool,
    },
    /// Ask GitHub whether a newer noren is out (only when you run it: noren never checks on its
    /// own, ADR-009).
    CheckUpdate,
    /// Write the man pages and the markdown CLI reference into DIR (packaging and docs).
    #[command(hide = true)]
    Man { dir: PathBuf },
    /// Print shell completions.
    Completions {
        #[arg(value_enum)]
        shell: clap_complete::Shell,
    },
    /// Output and input volume, mute and devices (CoreAudio; works without the bar).
    #[cfg(feature = "audio")]
    Audio {
        #[command(subcommand)]
        action: crate::audio_cli::AudioAction,
    },
    /// List the temperature sensors (names for the `temperature` module's `sensor`, and the
    /// order `thermal-zone` counts in).
    #[cfg(feature = "system")]
    Sensors {
        /// Print JSON instead of a table.
        #[arg(long)]
        json: bool,
    },
    /// Show or set display brightness: `noren brightness`, `noren brightness +5%`, `40%`.
    #[cfg(feature = "power")]
    Brightness {
        /// `+5%`, `-5%`, `40%`, `40` or `0.4`; omitted, print the brightness.
        #[arg(allow_hyphen_values = true)]
        value: Option<String>,
        /// The display: `builtin` or a display id (default: the built-in panel).
        #[arg(long)]
        device: Option<String>,
    },
    /// Add (or with --remove, drop) yabai signals that update `yabai/*` modules right away.
    /// They last until yabai restarts; put the printed lines in yabairc to keep them.
    YabaiSignals {
        #[arg(long)]
        remove: bool,
    },
    /// Start noren at login (a LaunchAgent).
    LoginItem {
        #[command(subcommand)]
        action: LoginAction,
    },
}

#[derive(Debug, Clone, Copy, Subcommand)]
pub enum LoginAction {
    /// Install and load the LaunchAgent.
    Enable,
    /// Unload and remove it.
    Disable,
    /// Say whether it's installed and running.
    Status,
}

#[derive(Debug, Args)]
pub struct MsgArgs {
    /// Socket to use (default: $NOREN_SOCKET, else $TMPDIR/noren-<uid>.sock).
    #[arg(long, value_name = "PATH")]
    pub socket: Option<PathBuf>,

    /// Print the raw JSON reply.
    #[arg(long)]
    pub json: bool,

    #[command(subcommand)]
    pub request: MsgRequest,
}

#[derive(Debug, Subcommand)]
pub enum MsgRequest {
    /// Print the running bar's version.
    Version,
    /// Print the control protocol version.
    Protocol,
    /// Reload config and style (same as `SIGUSR2`).
    Reload,
    /// Toggle bar visibility (same as `SIGUSR1`).
    Toggle {
        bar: Option<String>,
    },
    Show {
        bar: Option<String>,
    },
    Hide {
        bar: Option<String>,
    },
    /// Change a bar's mode: dock, hide, invisible or overlay.
    SetMode {
        mode: String,
        #[arg(long)]
        bar: Option<String>,
    },
    /// Refresh custom modules with `"signal": N` (replaces `pkill -RTMIN+N waybar`).
    Signal {
        number: u8,
    },
    /// Re-read modules now: all, or one by name (`battery#bat2`) or type (`battery`).
    Update {
        module: Option<String>,
    },
    /// Show output on a custom module, as if its script printed it:
    /// `noren msg set custom/vpn '{"text": "on", "class": "connected"}'`.
    Set {
        module: String,
        /// A JSON object (`text`, `tooltip`, `class`, `alt`, `percentage`), or plain text.
        value: String,
    },
    /// Run a module's internal action (what its `actions` map can name).
    Action {
        module: String,
        action: String,
    },
    /// Open a module's menu (`menu-file`) at the pointer, as its `menu` click would; for a
    /// keybinding: `noren msg menu custom/power`.
    Menu {
        module: String,
        #[arg(long)]
        bar: Option<String>,
    },
    /// List running modules and what they show.
    List,
    /// Print bars and modules as JSON.
    State,
    /// Print a bar's style tree (ids, classes, states, sizes) for CSS debugging.
    Inspect {
        #[arg(long)]
        bar: Option<String>,
        /// List each selector in the style sheet and how many nodes it matches (✓ now,
        /// ~ only on hover or another pointer state, · nothing), to find rules that never apply.
        #[arg(long)]
        selectors: bool,
    },
    /// Print one JSON line per module update until interrupted.
    Subscribe,
    /// Outline every box in the bars (`on`) or stop (`off`), for layout debugging.
    Debug {
        #[arg(value_parser = ["on", "off"])]
        state: String,
    },
    /// Write a bar, drawn offscreen at its display's scale, to a PNG (no Screen Recording
    /// needed).
    Screenshot {
        path: std::path::PathBuf,
        #[arg(long)]
        bar: Option<String>,
    },
}

/// waybar's log levels, accepted verbatim so `-l warning` keeps working.
#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum LogLevel {
    Trace,
    Debug,
    Info,
    #[value(alias = "warn")]
    Warning,
    Error,
    /// waybar's `critical`; tracing has no level above error.
    Critical,
    Off,
}

#[cfg(test)]
mod tests {
    use clap::CommandFactory;

    use super::*;

    #[test]
    fn cli_is_well_formed() {
        Cli::command().debug_assert();
    }

    #[test]
    fn accepts_waybar_style_flags() {
        let cli = Cli::try_parse_from([
            "noren",
            "-c",
            "/a/config",
            "-s",
            "/a/s.css",
            "-l",
            "warning",
        ])
        .unwrap();
        assert_eq!(
            cli.config.as_deref(),
            Some(std::path::Path::new("/a/config"))
        );
        assert_eq!(cli.log_level, Some(LogLevel::Warning));
        let cli = Cli::try_parse_from(["noren", "--log-level", "warn"]).unwrap();
        assert_eq!(cli.log_level, Some(LogLevel::Warning));
    }

    #[test]
    fn parses_new_subcommands() {
        let cli =
            Cli::try_parse_from(["noren", "msg", "set", "custom/x", "{\"text\":\"a\"}"]).unwrap();
        assert!(matches!(
            cli.command,
            Some(Command::Msg(MsgArgs {
                request: MsgRequest::Set { .. },
                ..
            }))
        ));
        let cli = Cli::try_parse_from(["noren", "validate", "/x/config", "--strict"]).unwrap();
        assert!(matches!(
            cli.command,
            Some(Command::Validate { strict: true, .. })
        ));
        let cli = Cli::try_parse_from(["noren", "completions", "zsh"]).unwrap();
        assert!(matches!(cli.command, Some(Command::Completions { .. })));
        let cli = Cli::try_parse_from(["noren", "login-item", "enable"]).unwrap();
        assert!(matches!(
            cli.command,
            Some(Command::LoginItem {
                action: LoginAction::Enable
            })
        ));
        // waybar's -v prints the version.
        let e = Cli::try_parse_from(["noren", "-v"]).unwrap_err();
        assert_eq!(e.kind(), clap::error::ErrorKind::DisplayVersion);
    }

    #[test]
    fn parses_msg_subcommands() {
        let cli = Cli::try_parse_from(["noren", "msg", "signal", "8"]).unwrap();
        assert!(matches!(
            cli.command,
            Some(Command::Msg(MsgArgs {
                request: MsgRequest::Signal { number: 8 },
                ..
            }))
        ));
    }
}

#[derive(Debug, clap::Subcommand)]
pub enum PermissionsAction {
    /// Open System Settings at a permission's pane.
    Open {
        #[arg(value_parser = clap::builder::PossibleValuesParser::new(
            noren_core::permissions::Permission::ALL.map(|p| p.name())
        ))]
        name: String,
    },
}

#[derive(Debug, clap::Subcommand)]
pub enum ThemeAction {
    /// List the themes.
    List,
    /// Print a theme's style sheet.
    Print { name: String },
    /// Write a theme as style.css next to your config (the old one is kept as style.css.bak).
    Apply { name: String },
}
