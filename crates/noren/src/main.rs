//! `noren`: a waybar-compatible status bar for macOS.

mod cli;
mod logging;
mod msg;

use anyhow::Result;
use clap::Parser;

use crate::cli::{Cli, Command};

fn main() -> Result<()> {
    let cli = Cli::parse();
    logging::init(cli.log_level)?;

    match cli.command {
        Some(Command::Msg(args)) => msg::run(args),
        None if cli.list_modules => {
            for m in noren_modules::COMPILED {
                println!("{:<24} {}", m.name, m.group.feature());
            }
            Ok(())
        }
        None => run_bar(&cli),
    }
}

fn run_bar(cli: &Cli) -> Result<()> {
    let env = noren_config::ConfigEnv::from_process();
    let config = cli
        .config
        .clone()
        .or_else(|| noren_config::find_first(&env, noren_config::CONFIG_NAMES, |p| p.is_file()));
    let style = cli
        .style
        .clone()
        .or_else(|| noren_config::find_first(&env, noren_config::STYLE_NAMES, |p| p.is_file()));
    tracing::info!(version = env!("CARGO_PKG_VERSION"), "starting noren");
    tracing::info!(config = ?config, style = ?style, "resolved files");
    tracing::debug!(
        modules = noren_modules::COMPILED.len(),
        "compiled-in modules"
    );
    // The bar window arrives in M1 (NSPanel shell). Until then the binary only resolves its
    // inputs, which keeps the CLI and logging testable from day one.
    tracing::warn!("the bar itself is not implemented yet (milestone M1)");
    Ok(())
}
