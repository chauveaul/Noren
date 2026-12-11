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

/// `noren theme` (NORE-517).
pub fn theme(cli: &Cli, action: &crate::cli::ThemeAction) -> Result<()> {
    use crate::cli::ThemeAction;
    use noren_config::themes::{find, THEMES};
    let get = |name: &str| {
        find(name).ok_or_else(|| {
            anyhow::anyhow!(
                "no theme {name}; there's {}",
                THEMES.iter().map(|t| t.name).collect::<Vec<_>>().join(", ")
            )
        })
    };
    match action {
        ThemeAction::List => {
            for t in THEMES {
                println!("{:<12} {}", t.name, t.about);
            }
            println!("\nScreenshots: https://chauveaul.github.io/Noren/themes.html");
        }
        ThemeAction::Print { name } => print!("{}", get(name)?.css),
        ThemeAction::Apply { name } => {
            let t = get(name)?;
            let sources = Sources::new(cli.config.clone(), cli.style.clone(), cli.bar.clone());
            let dir = sources
                .config_path()
                .and_then(|p| p.parent().map(std::path::Path::to_path_buf))
                .unwrap_or_else(|| {
                    std::path::PathBuf::from(std::env::var("HOME").unwrap_or_default())
                        .join(".config/noren")
                });
            std::fs::create_dir_all(&dir)?;
            let style = dir.join("style.css");
            if style.exists() {
                std::fs::copy(&style, dir.join("style.css.bak"))?;
                println!(
                    "kept the old style as {}",
                    dir.join("style.css.bak").display()
                );
            }
            std::fs::write(&style, t.css)?;
            println!("wrote {} ({})", style.display(), t.name);
        }
    }
    Ok(())
}

/// `noren migrate` (NORE-511/513).
pub fn migrate(
    src: Option<&std::path::Path>,
    output: Option<&std::path::Path>,
    dry_run: bool,
    diff: bool,
    force: bool,
    notch: Option<bool>,
) -> Result<i32> {
    use std::path::PathBuf;
    let home = PathBuf::from(std::env::var("HOME").unwrap_or_default());
    let src = match src {
        Some(p) => p.to_path_buf(),
        None => ["config.jsonc", "config", "config.json"]
            .iter()
            .map(|n| home.join(".config/waybar").join(n))
            .find(|p| p.is_file())
            .ok_or_else(|| anyhow::anyhow!("no waybar config in ~/.config/waybar; name one"))?,
    };
    let text =
        std::fs::read_to_string(&src).map_err(|e| anyhow::anyhow!("{}: {e}", src.display()))?;
    let notch = notch.unwrap_or_else(|| {
        noren_macos::MainThreadMarker::new().is_some_and(|mtm| {
            noren_macos::display::displays(mtm)
                .iter()
                .any(|d| d.builtin && d.notch.is_some())
        })
    });
    let m = noren_config::migrate::migrate(&text, notch);
    let errors = noren_config::jsonc::parse(&m.text)
        .map(|(v, _)| {
            noren_config::validate(&v, &|k| noren_modules::find(k).is_some())
                .into_iter()
                .filter(|d| d.severity == Severity::Error)
                .count()
        })
        .unwrap_or(1);
    let report = noren_config::migrate::report(&m.changes);
    if dry_run {
        print!("{}", m.text);
        eprint!("\n{report}");
        return Ok(0);
    }
    if diff {
        let tmp = std::env::temp_dir().join(format!("noren-migrate-{}.jsonc", std::process::id()));
        std::fs::write(&tmp, &m.text)?;
        let _ = std::process::Command::new("/usr/bin/diff")
            .arg("-u")
            .arg("--label")
            .arg(src.display().to_string())
            .arg("--label")
            .arg("migrated")
            .arg(&src)
            .arg(&tmp)
            .status();
        let _ = std::fs::remove_file(&tmp);
        eprint!("\n{report}");
        return Ok(0);
    }
    let out = output
        .map(std::path::Path::to_path_buf)
        .unwrap_or_else(|| home.join(".config/noren/config.jsonc"));
    if out.exists() && !force {
        anyhow::bail!(
            "{} exists; pass --force to replace it, or -o elsewhere",
            out.display()
        );
    }
    if let Some(dir) = out.parent() {
        std::fs::create_dir_all(dir)?;
    }
    std::fs::write(&out, &m.text)?;
    print!("{report}");
    println!("wrote {}", out.display());
    // The style sheet comes along unchanged (waybar's CSS works as is).
    if let (Some(from), Some(to)) = (src.parent(), out.parent()) {
        let (style, dest) = (from.join("style.css"), to.join("style.css"));
        if style.is_file() && !dest.exists() && from != to {
            std::fs::copy(&style, &dest)?;
            println!("copied {} → {}", style.display(), dest.display());
        }
    }
    if errors > 0 {
        println!(
            "`noren validate {}` still finds {errors} error(s)",
            out.display()
        );
    }
    Ok(0)
}

/// `noren check-update` (NORE-501): the newest release on GitHub against this build, and how
/// to upgrade given where this binary lives.
pub fn check_update() -> Result<i32> {
    let current = env!("CARGO_PKG_VERSION");
    let out = std::process::Command::new("/usr/bin/curl")
        .args([
            "-fsSL",
            "--max-time",
            "10",
            "-H",
            "Accept: application/vnd.github+json",
            "https://api.github.com/repos/chauveaul/Noren/releases?per_page=20",
        ])
        .output()?;
    if !out.status.success() {
        anyhow::bail!(
            "couldn't reach GitHub: {}",
            String::from_utf8_lossy(&out.stderr).trim()
        );
    }
    use serde_json::Value;
    let releases: Vec<Value> = serde_json::from_slice(&out.stdout)?;
    let tags: Vec<&str> = releases
        .iter()
        .filter(|r| r.get("draft").and_then(Value::as_bool) != Some(true))
        .filter_map(|r| r.get("tag_name").and_then(Value::as_str))
        .collect();
    let Some(tag) = noren_core::version::newer(current, tags.iter().copied()) else {
        println!("noren {current} is the latest");
        return Ok(0);
    };
    let exe = std::env::current_exe().unwrap_or_default();
    let exe = exe.canonicalize().unwrap_or(exe);
    let how = if exe.starts_with("/nix/store") {
        "update the flake input (nix flake update noren) and rebuild".to_string()
    } else if exe.to_string_lossy().contains("/Caskroom/")
        || std::path::Path::new("/opt/homebrew/Caskroom/noren").exists()
        || std::path::Path::new("/usr/local/Caskroom/noren").exists()
    {
        "brew upgrade --cask noren".to_string()
    } else if std::path::Path::new("/opt/homebrew/Caskroom/noren@beta").exists() {
        "brew upgrade --cask noren@beta".to_string()
    } else {
        format!("download it from https://github.com/chauveaul/Noren/releases/tag/{tag}")
    };
    println!(
        "noren {} is out (you have {current}): {how}",
        tag.trim_start_matches('v')
    );
    Ok(0)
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

    // NORE-427: the fonts the style asks for.
    if let Some(mtm) = noren_macos::MainThreadMarker::new() {
        let mut lists: Vec<Vec<String>> = vec![];
        for dark in [false, true] {
            let sheet =
                crate::config::load_style(sources.style_path(config.as_deref(), dark).as_deref());
            for l in sheet.font_families() {
                if !lists.contains(&l) {
                    lists.push(l);
                }
            }
        }
        for line in font_report(&lists, &|f| noren_render::font_installed(mtm, f)) {
            match line.strip_prefix("✗ ") {
                Some(rest) => check(false, rest.to_string()),
                None => println!("{line}"),
            }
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

    println!("· updates: `noren check-update` (noren never checks on its own)");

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

/// `noren doctor`'s font lines for the style's `font-family` lists: ✓ when each list's first
/// font is installed, ! when a later one stands in, ✗ when none is (the system font is used, and
/// Nerd Font icons become boxes).
fn font_report(lists: &[Vec<String>], installed: &dyn Fn(&str) -> bool) -> Vec<String> {
    let hint = |f: &str| {
        if f.to_ascii_lowercase().contains("nerd font") {
            " (Nerd Fonts install with Homebrew: `brew search --cask nerd-font`)"
        } else {
            ""
        }
    };
    let mut ok: Vec<&str> = vec![];
    let mut lines = vec![];
    for list in lists.iter().filter(|l| !l.is_empty()) {
        let first = list[0].as_str();
        if installed(first) {
            if !ok.contains(&first) {
                ok.push(first);
            }
            continue;
        }
        match list[1..].iter().find(|f| installed(f)) {
            Some(f) => lines.push(format!(
                "! font \"{first}\" isn't installed; using \"{f}\"{}",
                hint(first)
            )),
            None => lines.push(format!(
                "✗ none of the fonts {} is installed; text uses the system font{}",
                list.iter()
                    .map(|f| format!("\"{f}\""))
                    .collect::<Vec<_>>()
                    .join(", "),
                hint(first)
            )),
        }
    }
    if !ok.is_empty() {
        lines.insert(0, format!("✓ fonts: {}", ok.join(", ")));
    }
    lines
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

#[cfg(test)]
mod tests {
    use super::font_report;

    fn l(v: &[&str]) -> Vec<String> {
        v.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn font_report_lines() {
        let have = |f: &str| matches!(f, "Hack Nerd Font" | "monospace" | "SF Pro");
        let lines = font_report(
            &[
                l(&["JetBrainsMono Nerd Font", "Hack Nerd Font", "monospace"]),
                l(&["SF Pro"]),
                l(&["Iosevka", "Fira Code"]),
                l(&[]),
            ],
            &have,
        );
        assert_eq!(
            lines,
            [
                "✓ fonts: SF Pro",
                "! font \"JetBrainsMono Nerd Font\" isn't installed; using \"Hack Nerd Font\" (Nerd Fonts install with Homebrew: `brew search --cask nerd-font`)",
                "✗ none of the fonts \"Iosevka\", \"Fira Code\" is installed; text uses the system font",
            ]
        );
        assert!(font_report(&[l(&["monospace"])], &have) == ["✓ fonts: monospace"]);
    }
}
