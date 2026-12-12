//! `noren`: a waybar-compatible status bar for macOS.

mod animate;
#[cfg(feature = "audio")]
mod audio_cli;
mod bars;
mod cli;
mod commands;
mod config;
mod host;
mod ipc;
mod logging;
mod login;
mod man;
mod msg;
mod popover;
mod tooltip;

use anyhow::Result;
use clap::Parser;

use crate::cli::{Cli, Command};

fn main() -> Result<()> {
    reexec_inside_bundle();
    let cli = Cli::parse();
    logging::init(cli.log_level)?;
    // NORE-486: NOREN_LANG, else macOS's preferred languages, else LANG; English otherwise.
    let languages: Vec<String> = std::env::var("NOREN_LANG")
        .ok()
        .into_iter()
        .chain(noren_macos::permissions::preferred_languages())
        .chain(std::env::var("LANG").ok())
        .collect();
    noren_core::i18n::set_languages(&languages);
    if cli.command.is_some() {
        // One-shot commands behave like other Unix tools when their reader goes away
        // (`noren doctor | head`): exit quietly instead of panicking on a broken pipe. The bar
        // itself keeps ignoring SIGPIPE, as IPC clients hang up at will.
        // SAFETY: restoring a signal's default disposition before any thread exists.
        unsafe { libc::signal(libc::SIGPIPE, libc::SIG_DFL) };
    }

    match cli.command {
        Some(Command::Msg(args)) => msg::run(args),
        Some(Command::Validate { ref path, strict }) => {
            let code = commands::validate(&cli, path.clone(), strict)?;
            std::process::exit(code)
        }
        Some(Command::PrintDefaultConfig) => {
            commands::print_raw(noren_config::DEFAULT_CONFIG);
            Ok(())
        }
        Some(Command::PrintDefaultStyle) => {
            commands::print_raw(noren_config::DEFAULT_STYLE);
            Ok(())
        }
        Some(Command::PrintSchema) => {
            commands::print_schema();
            Ok(())
        }
        Some(Command::Doctor) => {
            let code = commands::doctor(&cli)?;
            std::process::exit(code)
        }
        Some(Command::Permissions { ref action }) => {
            let code = commands::permissions(&cli, action.as_ref())?;
            std::process::exit(code)
        }
        Some(Command::Man { ref dir }) => man::write(dir),
        Some(Command::Theme { ref action }) => commands::theme(&cli, action),
        Some(Command::Migrate {
            ref src,
            ref output,
            dry_run,
            diff,
            force,
            notch,
            no_notch,
        }) => {
            let notch = if notch || no_notch { Some(notch) } else { None };
            let code = commands::migrate(
                src.as_deref(),
                output.as_deref(),
                dry_run,
                diff,
                force,
                notch,
            )?;
            std::process::exit(code)
        }
        Some(Command::CheckUpdate) => {
            let code = commands::check_update()?;
            std::process::exit(code)
        }
        Some(Command::Completions { shell }) => {
            commands::completions(shell);
            Ok(())
        }
        Some(Command::LoginItem { action }) => login::run(action),
        Some(Command::YabaiSignals { remove }) => commands::yabai_signals(remove),
        #[cfg(feature = "audio")]
        Some(Command::Audio { action }) => audio_cli::run(action),
        #[cfg(feature = "power")]
        Some(Command::Brightness { value, device }) => {
            commands::brightness(value.as_deref(), device.as_deref())
        }
        #[cfg(feature = "system")]
        Some(Command::Sensors { json }) => {
            commands::sensors(json);
            Ok(())
        }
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
    tracing::info!(version = env!("CARGO_PKG_VERSION"), "starting noren");
    tracing::debug!(
        modules = noren_modules::COMPILED.len(),
        "compiled-in modules"
    );
    let sources = config::Sources::new(cli.config.clone(), cli.style.clone(), cli.bar.clone());
    let socket = noren_ipc::default_socket_path();
    if let Err(e) = ipc::lock(&socket) {
        if login::started_by_launchd() {
            // A login item next to a manually started bar: not a crash, don't get restarted.
            tracing::info!("{e:#}");
            std::process::exit(0);
        }
        return Err(e);
    }
    let mtm = noren_macos::MainThreadMarker::new()
        .ok_or_else(|| anyhow::anyhow!("noren must start on the main thread"))?;
    noren_macos::app::run(mtm, move |mtm| match bars::App::new(mtm, sources) {
        Ok(app) => {
            bars::APP.with(|a| *a.borrow_mut() = Some(app));
            bars::with_app(|a| a.start(socket));
            bars::with_app(|a| a.request_location(mtm));
            bars::spawn_watcher();
            bars::spawn_visibility_poller();
            bars::spawn_animation_ticker();
        }
        Err(e) => {
            tracing::error!("{e:#}");
            noren_macos::app::quit(mtm);
        }
    });
    Ok(())
}

/// Started through a link to the app's binary (Homebrew's `noren` is one), macOS takes the
/// link's path as the program and doesn't see Noren.app: no bundle id, so no Location, Bluetooth
/// or audio capture, and `noren doctor` reports them as needing the app. Run again from the real
/// path, keeping the arguments and environment. If exec fails, carry on as before.
fn reexec_inside_bundle() {
    use std::os::unix::process::CommandExt;
    let Ok(exe) = std::env::current_exe() else {
        return;
    };
    let Ok(real) = std::fs::canonicalize(&exe) else {
        return;
    };
    if let Some(real) = bundle_target(&exe, &real) {
        let err = std::process::Command::new(real)
            .args(std::env::args_os().skip(1))
            .exec();
        eprintln!("noren: couldn't run {}: {err}", real.display());
    }
}

/// The binary to run instead, when `exe` is a link into an app bundle's `Contents/MacOS`.
fn bundle_target<'a>(
    exe: &std::path::Path,
    real: &'a std::path::Path,
) -> Option<&'a std::path::Path> {
    let in_bundle = real
        .parent()
        .is_some_and(|dir| dir.ends_with("Contents/MacOS"))
        && real
            .ancestors()
            .any(|a| a.extension().is_some_and(|e| e == "app"));
    (exe != real && in_bundle).then_some(real)
}

#[cfg(test)]
mod bundle_tests {
    use super::bundle_target;
    use std::path::Path;

    #[test]
    fn links_into_the_app_run_the_app() {
        let real = Path::new("/Applications/Noren.app/Contents/MacOS/noren");
        assert_eq!(
            bundle_target(Path::new("/opt/homebrew/bin/noren"), real),
            Some(real)
        );
        // Already the real path: nothing to do (and no loop after the exec).
        assert_eq!(bundle_target(real, real), None);
        // A link to a bare binary stays as it is.
        let bare = Path::new("/Users/me/src/noren/target/release/noren");
        assert_eq!(bundle_target(Path::new("/usr/local/bin/noren"), bare), None);
    }
}
