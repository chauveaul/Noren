//! One-shot subcommands: `validate`, `print-*`, `doctor`, `completions` (NORE-200, NORE-401).

use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::time::Duration;

use anyhow::Result;
use noren_config::Severity;

use crate::cli::Cli;
use crate::config::Sources;

/// `noren validate`: config (with includes) and style; returns the exit code.
pub fn validate(cli: &Cli, path: Option<PathBuf>, strict: bool) -> Result<i32> {
    let sources = Sources::new(path.or(cli.config.clone()), cli.style.clone(), None);
    let config_path = sources.config_path();
    let Some(config_path) = config_path else {
        println!("no config found (noren would use its bundled default)");
        return Ok(0);
    };
    let (mut errors, mut warnings) = (0, 0);
    match noren_config::load(&config_path, &noren_config::expand::process_var) {
        Ok(loaded) => {
            for w in &loaded.warnings {
                println!("warning: {w}");
                warnings += 1;
            }
            for d in noren_config::validate(&loaded.value, &|k| noren_modules::find(k).is_some()) {
                match d.severity {
                    Severity::Error => errors += 1,
                    Severity::Warning => warnings += 1,
                    Severity::Info => {}
                }
                println!("{d}");
            }
            if loaded.files.len() > 1 {
                println!("checked {} files (with includes)", loaded.files.len());
            }
        }
        Err(e) => {
            println!("error: {e}");
            errors += 1;
        }
    }
    let dark = false;
    for style in [
        sources.style_path(Some(&config_path), dark),
        sources.style_path(Some(&config_path), true),
    ]
    .into_iter()
    .flatten()
    .collect::<std::collections::BTreeSet<_>>()
    {
        match noren_css::Stylesheet::load(&style) {
            Ok(sheet) => {
                for d in &sheet.diagnostics {
                    match d.severity {
                        noren_css::Severity::Error => errors += 1,
                        noren_css::Severity::Warning => warnings += 1,
                        noren_css::Severity::Info => continue,
                    }
                    println!("{d}");
                }
            }
            Err(e) => {
                println!("error: {}: {e}", style.display());
                errors += 1;
            }
        }
    }
    println!(
        "{}: {errors} error(s), {warnings} warning(s)",
        config_path.display()
    );
    Ok(if errors > 0 || (strict && warnings > 0) {
        1
    } else {
        0
    })
}

pub fn print_schema() {
    let s = serde_json::to_string_pretty(&noren_config::json_schema()).expect("serializable");
    print_raw(&s);
}

/// Prints to stdout, ignoring a closed pipe (`noren print-schema | head`).
pub fn print_raw(s: &str) {
    let mut out = std::io::stdout().lock();
    let _ = out.write_all(s.as_bytes()).and_then(|()| {
        if s.ends_with('\n') {
            Ok(())
        } else {
            out.write_all(b"\n")
        }
    });
}

/// `noren doctor`: what noren sees, and whether it's healthy (NORE-403).
pub fn doctor(cli: &Cli) -> Result<i32> {
    let mut problems = 0;
    let mut check = |ok: bool, what: String| {
        println!("{} {what}", if ok { "✓" } else { "✗" });
        if !ok {
            problems += 1;
        }
    };
    println!(
        "noren {} ({} module types compiled in)",
        env!("CARGO_PKG_VERSION"),
        noren_modules::COMPILED.len()
    );
    if let Ok(out) = std::process::Command::new("/usr/bin/sw_vers")
        .arg("-productVersion")
        .output()
    {
        println!("macOS {}", String::from_utf8_lossy(&out.stdout).trim());
    }

    let sources = Sources::new(cli.config.clone(), cli.style.clone(), cli.bar.clone());
    let config = sources.config_path();
    match &config {
        Some(p) => match crate::config::load(Some(p), None) {
            Ok(l) => {
                let errors =
                    noren_config::validate(&l.value, &|k| noren_modules::find(k).is_some())
                        .iter()
                        .filter(|d| d.severity == Severity::Error)
                        .count();
                check(
                    errors == 0,
                    format!(
                        "config {} ({errors} error(s); `noren validate` for details)",
                        p.display()
                    ),
                );
            }
            Err(e) => check(false, format!("config {e}")),
        },
        None => check(true, "no config file; the bundled default is used".into()),
    }
    for dark in [false, true] {
        let label = if dark { "dark" } else { "light" };
        match sources.style_path(config.as_deref(), dark) {
            Some(p) => check(p.is_file(), format!("style ({label}) {}", p.display())),
            None => check(true, format!("style ({label}): the bundled default")),
        }
    }

    let socket = noren_ipc::default_socket_path();
    match running_version(&socket) {
        Some(v) => check(true, format!("running: {v} on {}", socket.display())),
        None => check(true, format!("not running (socket {})", socket.display())),
    }

    let env = noren_modules::exec::login_env();
    let path = env.get("PATH").cloned().unwrap_or_default();
    let has_brew = path
        .split(':')
        .any(|p| p == "/opt/homebrew/bin" || p == "/usr/local/bin");
    check(has_brew, format!("commands run with PATH={path}"));

    match crate::login::status() {
        Ok((installed, loaded)) => println!(
            "· login item: {}",
            match (installed, loaded) {
                (true, true) => "enabled",
                (true, false) => "installed but not loaded (`noren login-item enable`)",
                (false, _) => "off (`noren login-item enable` to start at login)",
            }
        ),
        Err(e) => println!("· login item: {e}"),
    }

    // The tray needs Accessibility (list and click menu-bar extras) and Screen Recording (their
    // icons); without them it hides, or shows names. Problems only when a tray is configured.
    let tray = config
        .as_deref()
        .and_then(|p| crate::config::load(Some(p), None).ok())
        .is_some_and(|l| l.value.to_string().contains("\"tray"));
    for (granted, what, pane) in [
        (
            noren_macos::tray::accessibility(false),
            "Accessibility (tray: list and click menu-bar extras)",
            "Privacy & Security → Accessibility",
        ),
        (
            noren_macos::tray::screen_recording(false),
            "Screen Recording (tray: icons; names without it)",
            "Privacy & Security → Screen & System Audio Recording",
        ),
    ] {
        if tray {
            let hint = if granted {
                String::new()
            } else {
                format!(": grant it in System Settings → {pane}")
            };
            check(granted, format!("{what}{hint}"));
        } else {
            println!(
                "· {what}: {}",
                if granted {
                    "granted"
                } else {
                    "not granted (no tray configured)"
                }
            );
        }
    }

    {
        use noren_macos::location;
        let bundle = location::bundle_id();
        println!(
            "· Location (network: Wi-Fi name): services {}, {}",
            if location::services_enabled() {
                "on"
            } else {
                "off"
            },
            match (&bundle, location::status()) {
                (None, _) => "only Noren.app can ask (scripts/bundle.sh)".to_string(),
                (Some(_), Some(s)) => format!("{s:?} for this app"),
                (Some(_), None) => "CoreLocation unavailable".to_string(),
            }
        );
    }

    if let Some(mtm) = noren_macos::MainThreadMarker::new() {
        let mut displays = noren_macos::display::displays(mtm);
        let wm = noren_modules::niri::outputs();
        println!(
            "· window manager IPC: {}",
            if wm.is_empty() {
                "none (connector-style names: eDP-1, DP-n)".to_string()
            } else {
                format!("{} output(s) from makiwm/niri", wm.len())
            }
        );
        noren_core::output::assign_names(&mut displays, &|d| {
            let f = d.frame;
            noren_modules::niri::match_output(&wm, (f.x, f.y, f.w, f.h), &d.name)
                .map(|o| o.name.clone())
        });
        for d in displays {
            println!(
                "· display {} ({}): {}×{} @{}x{}",
                d.name,
                d.connector,
                d.frame.w,
                d.frame.h,
                d.scale,
                if d.notch.is_some() { ", notch" } else { "" }
            );
        }
    }
    Ok(if problems > 0 { 1 } else { 0 })
}

/// Asks a running bar for its version.
fn running_version(socket: &Path) -> Option<String> {
    let mut s = std::os::unix::net::UnixStream::connect(socket).ok()?;
    s.set_read_timeout(Some(Duration::from_secs(2))).ok()?;
    s.write_all(noren_ipc::encode_line(&noren_ipc::Request::Version).as_bytes())
        .ok()?;
    let mut line = String::new();
    BufReader::new(&s).read_line(&mut line).ok()?;
    match noren_ipc::decode_line::<noren_ipc::Reply>(&line).ok()? {
        noren_ipc::Reply::Ok(noren_ipc::Response::Version(v)) => Some(v),
        _ => None,
    }
}

pub fn completions(shell: clap_complete::Shell) {
    let mut cmd = <Cli as clap::CommandFactory>::command();
    clap_complete::generate(shell, &mut cmd, "noren", &mut std::io::stdout());
}
