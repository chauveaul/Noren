//! Command-line interface. Flags mirror waybar's (`-c`, `-s`, `-l`, `-b`) so existing launch
//! scripts keep working.

use std::path::PathBuf;

use clap::{Args, Parser, Subcommand, ValueEnum};

#[derive(Debug, Parser)]
#[command(
    name = "noren",
    version,
    about = "A waybar-compatible status bar for macOS"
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

    #[command(subcommand)]
    pub command: Option<Command>,
}

#[derive(Debug, Subcommand)]
pub enum Command {
    /// Send a request to the running bar.
    Msg(MsgArgs),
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
