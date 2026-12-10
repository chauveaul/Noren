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

/// `noren brightness [value] [--device d]`: prints, or sets then prints, a display's brightness.
#[cfg(feature = "power")]
pub fn brightness(value: Option<&str>, device: Option<&str>) -> Result<()> {
    use noren_modules::backlight::{pick, Device};
    let devices: Vec<Device> = noren_macos::brightness::panels()
        .into_iter()
        .map(|p| Device {
            id: p.id,
            builtin: p.builtin,
            percent: p.brightness as f64 * 100.0,
        })
        .collect();
    let Some(d) = pick(&devices, device) else {
        anyhow::bail!(
            "no display with adjustable brightness{}",
            device.map(|d| format!(" named {d:?}")).unwrap_or_default()
        );
    };
    if let Some(v) = value {
        let target = noren_modules::percent::parse(v, d.percent, "brightness")
            .map_err(anyhow::Error::msg)?;
        if !noren_macos::brightness::set(d.id, (target / 100.0) as f32) {
            anyhow::bail!("couldn't set display {}'s brightness", d.id);
        }
    }
    let now = noren_macos::brightness::get(d.id).unwrap_or_default() * 100.0;
    println!("{:.0}%", now);
    Ok(())
}

/// `noren sensors`: every temperature sensor, by name, with its `thermal-zone` index. `*`
/// marks what the `temperature` module shows by default.
#[cfg(feature = "system")]
pub fn sensors(json: bool) {
    use noren_modules::temperature::{select, zone_names, Config};
    let readings: Vec<(String, f64)> = noren_macos::sensors::temperatures()
        .into_iter()
        .map(|r| (r.name, r.celsius))
        .collect();
    let names = zone_names(&readings);
    let default = Config::from_config(&serde_json::json!({}));
    let rows: Vec<(usize, String, f64, bool)> = names
        .iter()
        .enumerate()
        .map(|(zone, name)| {
            let mine: Vec<f64> = readings
                .iter()
                .filter(|(n, _)| n == name)
                .map(|(_, c)| *c)
                .collect();
            let avg = mine.iter().sum::<f64>() / mine.len().max(1) as f64;
            // Part of the default pick if dropping it changes the default reading.
            let without: Vec<(String, f64)> = readings
                .iter()
                .filter(|(n, _)| n != name)
                .cloned()
                .collect();
            let used = select(&readings, &default) != select(&without, &default);
            (zone, name.clone(), avg, used)
        })
        .collect();
    if json {
        let v: Vec<serde_json::Value> = rows
            .iter()
            .map(|(zone, name, c, used)| {
                serde_json::json!({"thermal-zone": zone, "name": name, "celsius": (c * 10.0).round() / 10.0, "default": used})
            })
            .collect();
        println!("{}", serde_json::to_string_pretty(&v).unwrap_or_default());
        return;
    }
    if rows.is_empty() {
        println!("no temperature sensors found");
        return;
    }
    println!("zone  sensor              °C");
    for (zone, name, c, used) in &rows {
        println!(
            "{zone:>4}  {name:<18} {c:>5.1}{}",
            if *used { "  *" } else { "" }
        );
    }
    if let Some(c) = select(&readings, &default) {
        println!(
            "
* the default `temperature` reading: {c:.1} °C (the hottest)"
        );
    }
}

/// yabai events after which `yabai/*` should re-read.
const YABAI_EVENTS: &[&str] = &[
    "space_changed",
    "display_changed",
    "window_focused",
    "window_created",
    "window_destroyed",
    "window_title_changed",
    "application_front_switched",
];

/// `noren yabai-signals [--remove]`.
pub fn yabai_signals(remove: bool) -> Result<()> {
    let exe = std::env::current_exe()?;
    let update = format!(
        "{} msg update yabai/workspaces; {} msg update yabai/window",
        exe.display(),
        exe.display()
    );
    let mut failed = 0;
    for ev in YABAI_EVENTS {
        let label = format!("noren_{ev}");
        let args: Vec<String> = if remove {
            vec!["-m".into(), "signal".into(), "--remove".into(), label]
        } else {
            vec![
                "-m".into(),
                "signal".into(),
                "--add".into(),
                format!("label={label}"),
                format!("event={ev}"),
                format!("action={update}"),
            ]
        };
        let ok = std::process::Command::new("yabai")
            .args(&args)
            .status()
            .map(|s| s.success())
            .unwrap_or(false);
        if !ok {
            failed += 1;
        }
        if !remove {
            println!("yabai -m signal --add label=noren_{ev} event={ev} action=\"{update}\"");
        }
    }
    if failed > 0 {
        anyhow::bail!("{failed} yabai signal command(s) failed: is yabai running?");
    }
    Ok(())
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
/// Prints the permissions the config uses (or all of them, unused ones marked) and returns
/// how many are missing for a module that needs them.
fn permission_report(config: Option<&std::path::Path>) -> i32 {
    use noren_core::permissions::{used, Permission};
    use noren_macos::permissions::{state, State};
    let value = config
        .and_then(|p| crate::config::load(Some(p), None).ok())
        .map(|l| l.value)
        .or_else(|| {
            noren_config::load::parse_str(noren_config::DEFAULT_CONFIG, "default".as_ref()).ok()
        })
        .unwrap_or_default();
    let used = used(&value);
    let mut missing = 0;
    for p in Permission::ALL {
        let st = state(p);
        let users = used.iter().find(|(q, _)| *q == p).map(|(_, u)| u);
        let Some(users) = users else {
            println!(
                "· {}",
                noren_core::i18n::tr(
                    "report-unused",
                    &[("permission", &p.title()), ("state", &st.describe())]
                )
            );
            continue;
        };
        let required = users.iter().any(|(_, n)| n.required);
        let bad = !st.ok();
        // Degraded modules warn (!); a module that can't work without it fails (✗).
        if bad && required {
            missing += 1;
        }
        println!(
            "{} {}",
            if !bad {
                "✓"
            } else if required {
                "✗"
            } else {
                "!"
            },
            noren_core::i18n::tr(
                "report-line",
                &[("permission", &p.title()), ("state", &st.describe())]
            )
        );
        for (name, need) in users {
            println!("    {name}: {}", need.reason());
        }
        if bad && st != State::NeedsBundle {
            println!(
                "    {}",
                noren_core::i18n::tr("report-fix", &[("pane", &p.pane()), ("name", p.name())])
            );
        }
    }
    missing
}

/// `noren permissions [open <name>]`.
pub fn permissions(cli: &Cli, action: Option<&crate::cli::PermissionsAction>) -> Result<i32> {
    match action {
        Some(crate::cli::PermissionsAction::Open { name }) => {
            let p = noren_core::permissions::Permission::parse(name)
                .ok_or_else(|| anyhow::anyhow!("unknown permission {name}"))?;
            noren_macos::permissions::open_settings(p)?;
            Ok(0)
        }
        None => {
            let sources = Sources::new(cli.config.clone(), cli.style.clone(), cli.bar.clone());
            let missing = permission_report(sources.config_path().as_deref());
            Ok(i32::from(missing > 0))
        }
    }
}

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

    // NORE-110/114: each permission the config's modules use, and its state.
    let missing_permissions = permission_report(config.as_deref());

    // NORE-465/467: where logs go, and the last crash if there was one.
    if let Some(dir) = crate::logging::log_dir() {
        println!(
            "· logs: {}/noren.log (and Console.app, subsystem io.github.chauveaul.noren)",
            dir.display()
        );
    }
    match crate::logging::latest_crash() {
        Some((path, when)) => {
            let ago = when.elapsed().map(|d| d.as_secs() / 3600).unwrap_or(0);
            println!("! last crash report: {} ({ago} h ago)", path.display());
        }
        None => println!("✓ no crash reports"),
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
    Ok(if problems + missing_permissions > 0 {
        1
    } else {
        0
    })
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
