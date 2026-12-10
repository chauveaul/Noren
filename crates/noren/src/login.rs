//! `noren login-item`: start noren at login with a LaunchAgent (NORE-107, NORE-108).
//!
//! A plain binary can't use `SMAppService.mainApp` (that needs an app bundle; the cask's app
//! wrapper can, later), so this writes `~/Library/LaunchAgents/<LABEL>.plist` and loads it with
//! `launchctl bootstrap`. launchd restarts noren if it crashes (not when it quits normally).
//! launchd's minimal `PATH` doesn't matter: commands run with the login shell's environment
//! (NORE-106).

use std::path::{Path, PathBuf};
use std::process::Command;

use anyhow::{bail, Context, Result};

use crate::cli::LoginAction;

/// The LaunchAgent label (and `XPC_SERVICE_NAME` when launchd starts us).
pub const LABEL: &str = "dev.noren.bar";

fn home() -> Result<PathBuf> {
    std::env::var_os("HOME")
        .map(PathBuf::from)
        .context("HOME isn't set")
}

fn plist_path() -> Result<PathBuf> {
    Ok(home()?
        .join("Library/LaunchAgents")
        .join(format!("{LABEL}.plist")))
}

fn xml_escape(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

/// The LaunchAgent for `exe`, logging to `log`.
pub fn plist(exe: &Path, log: &Path) -> String {
    let exe = xml_escape(&exe.to_string_lossy());
    let log = xml_escape(&log.to_string_lossy());
    format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>Label</key>
  <string>{LABEL}</string>
  <key>ProgramArguments</key>
  <array>
    <string>{exe}</string>
  </array>
  <key>RunAtLoad</key>
  <true/>
  <key>KeepAlive</key>
  <dict>
    <key>SuccessfulExit</key>
    <false/>
  </dict>
  <key>ThrottleInterval</key>
  <integer>10</integer>
  <key>ProcessType</key>
  <string>Interactive</string>
  <key>LimitLoadToSessionType</key>
  <string>Aqua</string>
  <key>StandardOutPath</key>
  <string>{log}</string>
  <key>StandardErrorPath</key>
  <string>{log}</string>
</dict>
</plist>
"#
    )
}

fn domain() -> String {
    // SAFETY: getuid has no preconditions.
    format!("gui/{}", unsafe { libc::getuid() })
}

fn launchctl(args: &[&str]) -> Result<bool> {
    let out = Command::new("/bin/launchctl")
        .args(args)
        .output()
        .context("running launchctl")?;
    Ok(out.status.success())
}

/// Whether the agent is installed and whether launchd has it loaded.
pub fn status() -> Result<(bool, bool)> {
    let installed = plist_path()?.is_file();
    let loaded = launchctl(&["print", &format!("{}/{LABEL}", domain())])?;
    Ok((installed, loaded))
}

pub fn run(action: LoginAction) -> Result<()> {
    let path = plist_path()?;
    match action {
        LoginAction::Enable => {
            let exe = std::env::current_exe()?.canonicalize()?;
            if exe.components().any(|c| c.as_os_str() == "target") {
                eprintln!(
                    "note: {} looks like a build directory; the login item will run this binary",
                    exe.display()
                );
            }
            // noren writes its own rotating log; this catches only what bypasses it (aborts).
            let log = home()?.join("Library/Logs/noren/launchd.log");
            std::fs::create_dir_all(path.parent().expect("has a parent"))?;
            std::fs::create_dir_all(log.parent().expect("has a parent"))?;
            std::fs::write(&path, plist(&exe, &log))?;
            // Replace a loaded older version.
            let _ = launchctl(&["bootout", &format!("{}/{LABEL}", domain())]);
            if !launchctl(&["bootstrap", &domain(), &path.to_string_lossy()])? {
                bail!(
                    "launchctl bootstrap failed; the agent is at {}",
                    path.display()
                );
            }
            println!(
                "noren starts at login ({}); logs go to {}",
                path.display(),
                log.display()
            );
        }
        LoginAction::Disable => {
            let _ = launchctl(&["bootout", &format!("{}/{LABEL}", domain())]);
            match std::fs::remove_file(&path) {
                Ok(()) => println!("removed {}", path.display()),
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                    println!("no login item installed")
                }
                Err(e) => return Err(e.into()),
            }
        }
        LoginAction::Status => {
            let (installed, loaded) = status()?;
            println!(
                "{}: {}, {}",
                path.display(),
                if installed {
                    "installed"
                } else {
                    "not installed"
                },
                if loaded { "loaded" } else { "not loaded" }
            );
        }
    }
    Ok(())
}

/// Whether launchd started this process as the login item.
pub fn started_by_launchd() -> bool {
    std::env::var("XPC_SERVICE_NAME").is_ok_and(|s| s == LABEL)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plist_shape() {
        let p = plist(
            Path::new("/opt/homebrew/bin/noren"),
            Path::new("/Users/u/Library/Logs/noren & co.log"),
        );
        assert!(p.contains("<string>dev.noren.bar</string>"));
        assert!(p.contains("<string>/opt/homebrew/bin/noren</string>"));
        assert!(p.contains("noren &amp; co.log"));
        assert!(p.contains("<key>SuccessfulExit</key>\n    <false/>"));
    }
}
