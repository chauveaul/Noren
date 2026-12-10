//! Running shell commands for modules and click actions (NORE-240).
//!
//! - Commands run as `/bin/sh -c <cmd>`, like waybar.
//! - The environment is the user's **login shell** environment (NORE-106): a bar started by
//!   launchd has launchd's minimal `PATH`, so `brew`-installed tools would be missing. It is
//!   read once, in the background, from `$SHELL -l -i -c env`, with a timeout and a fallback
//!   that adds the usual Homebrew directories.
//! - Every command gets its own process group. Click commands are detached (they outlive a
//!   reload); script processes of `custom` modules are killed with their group when the module
//!   goes away (NORE-386).
//! - Exits are reaped on the runtime and logged at debug, stderr at debug.

use std::collections::HashMap;
use std::process::Stdio;
use std::sync::OnceLock;
use std::time::Duration;

use tokio::io::{AsyncBufReadExt, BufReader};
use tokio::process::{Child, Command};

/// Where Homebrew and the system keep binaries, for the fallback `PATH`.
const FALLBACK_PATH: &str =
    "/opt/homebrew/bin:/opt/homebrew/sbin:/usr/local/bin:/usr/bin:/bin:/usr/sbin:/sbin";

/// How long the login shell gets to print its environment.
const SHELL_TIMEOUT: Duration = Duration::from_secs(5);

static LOGIN_ENV: OnceLock<HashMap<String, String>> = OnceLock::new();

/// Parses `env -0` output, which follows the marker the probe prints first.
fn parse_env(out: &[u8], marker: &[u8]) -> Option<HashMap<String, String>> {
    let start = out.windows(marker.len()).position(|w| w == marker)? + marker.len();
    let mut env = HashMap::new();
    for entry in out[start..].split(|b| *b == 0) {
        let entry = String::from_utf8_lossy(entry);
        if let Some((k, v)) = entry.split_once('=') {
            if !k.is_empty() && !k.contains('\n') {
                env.insert(k.to_string(), v.to_string());
            }
        }
    }
    (!env.is_empty()).then_some(env)
}

/// The process environment with the Homebrew directories appended to `PATH`.
fn fallback_env() -> HashMap<String, String> {
    let mut env: HashMap<String, String> = std::env::vars().collect();
    let path = env.get("PATH").cloned().unwrap_or_default();
    let mut parts: Vec<&str> = path.split(':').filter(|p| !p.is_empty()).collect();
    for p in FALLBACK_PATH.split(':') {
        if !parts.contains(&p) {
            parts.push(p);
        }
    }
    env.insert("PATH".into(), parts.join(":"));
    env
}

/// Runs the login shell and reads its environment; `None` on any failure or timeout.
fn probe_login_env(shell: &str) -> Option<HashMap<String, String>> {
    const MARKER: &str = "__NOREN_ENV__";
    // `-i` too: many people set PATH in .zshrc / .bashrc, which only interactive shells read.
    // The marker skips whatever the rc files print.
    let script = format!("printf '\\0{MARKER}'; env -0");
    let mut child = std::process::Command::new(shell)
        .args(["-l", "-i", "-c", &script])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    let mut stdout = child.stdout.take()?;
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let mut buf = Vec::new();
        let _ = std::io::Read::read_to_end(&mut stdout, &mut buf);
        let _ = tx.send(buf);
    });
    let out = rx.recv_timeout(SHELL_TIMEOUT).ok();
    let _ = child.kill();
    let _ = child.wait();
    let mut marker = vec![0u8];
    marker.extend_from_slice(MARKER.as_bytes());
    parse_env(&out?, &marker)
}

/// Starts reading the login environment in the background, so the first click doesn't wait.
pub fn prime_login_env() {
    std::thread::Builder::new()
        .name("noren-login-env".into())
        .spawn(|| {
            login_env();
        })
        .ok();
}

/// The environment commands run with.
pub fn login_env() -> &'static HashMap<String, String> {
    LOGIN_ENV.get_or_init(|| {
        let shell = std::env::var("SHELL").unwrap_or_else(|_| "/bin/zsh".into());
        match probe_login_env(&shell) {
            Some(mut env) => {
                // Keep what noren itself was given that the shell doesn't set (NOREN_*).
                for (k, v) in std::env::vars() {
                    env.entry(k).or_insert(v);
                }
                tracing::debug!(shell, "using the login shell environment");
                env
            }
            None => {
                tracing::warn!(shell, "couldn't read the login shell environment; using noren's own with Homebrew paths added");
                fallback_env()
            }
        }
    })
}

/// A `sh -c` command with the login environment, in its own process group.
pub fn command(cmd: &str, extra_env: &[(&str, String)]) -> Command {
    let mut c = Command::new("/bin/sh");
    c.arg("-c")
        .arg(cmd)
        .env_clear()
        .envs(login_env())
        .envs(extra_env.iter().map(|(k, v)| (*k, v.as_str())))
        .stdin(Stdio::null())
        .process_group(0);
    c
}

/// Logs a child's stderr lines at debug.
fn log_stderr(child: &mut Child, cmd: &str) {
    if let Some(err) = child.stderr.take() {
        let cmd = cmd.to_owned();
        tokio::spawn(async move {
            let mut lines = BufReader::new(err).lines();
            while let Ok(Some(l)) = lines.next_line().await {
                tracing::debug!(command = %cmd, "stderr: {l}");
            }
        });
    }
}

/// Runs a click command (or `on-update`) detached: nothing waits for it, its exit is reaped
/// and logged. Needs a tokio runtime; outside one (tests) the command runs on a thread.
pub fn spawn_detached(cmd: &str, extra_env: &[(&str, String)]) {
    if cmd.trim().is_empty() {
        return;
    }
    if tokio::runtime::Handle::try_current().is_err() {
        let mut c = std::process::Command::new("/bin/sh");
        c.arg("-c")
            .arg(cmd)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        for (k, v) in extra_env {
            c.env(k, v);
        }
        if let Ok(mut child) = c.spawn() {
            std::thread::spawn(move || child.wait());
        }
        return;
    }
    let mut c = command(cmd, extra_env);
    c.stdout(Stdio::null()).stderr(Stdio::piped());
    match c.spawn() {
        Ok(mut child) => {
            log_stderr(&mut child, cmd);
            let cmd = cmd.to_owned();
            tokio::spawn(async move {
                match child.wait().await {
                    Ok(s) if s.success() => tracing::debug!(command = %cmd, "finished"),
                    Ok(s) => tracing::debug!(command = %cmd, "exited with {s}"),
                    Err(e) => tracing::warn!(command = %cmd, "wait failed: {e}"),
                }
            });
        }
        Err(e) => tracing::warn!(command = %cmd, "couldn't start: {e}"),
    }
}

/// Kills a process group when dropped: a module's script and everything it started.
#[derive(Debug)]
pub struct GroupGuard(pub Option<u32>);

impl Drop for GroupGuard {
    fn drop(&mut self) {
        if let Some(pid) = self.0 {
            // SAFETY: killpg only sends a signal; a stale pgid fails with ESRCH.
            unsafe {
                libc::killpg(pid as libc::pid_t, libc::SIGTERM);
            }
        }
    }
}

/// Runs `cmd` to completion and returns its stdout (lossy UTF-8) and whether it succeeded.
/// The process group is killed if the future is dropped (module removed mid-run).
pub async fn output(cmd: &str, extra_env: &[(&str, String)]) -> std::io::Result<(String, bool)> {
    let mut c = command(cmd, extra_env);
    c.stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    let mut child = c.spawn()?;
    let _guard = GroupGuard(child.id());
    log_stderr(&mut child, cmd);
    let mut stdout = child.stdout.take().expect("piped");
    let mut buf = Vec::new();
    // Cap runaway output at 1 MiB.
    let read = tokio::io::AsyncReadExt::take(&mut stdout, 1 << 20);
    tokio::pin!(read);
    tokio::io::AsyncReadExt::read_to_end(&mut read, &mut buf).await?;
    let status = child.wait().await?;
    std::mem::forget(_guard); // exited normally: nothing left to kill in the group's leader
    Ok((String::from_utf8_lossy(&buf).into_owned(), status.success()))
}

/// Runs `cmd` and reports only whether it succeeded (`exec-if`).
pub async fn succeeds(cmd: &str, extra_env: &[(&str, String)]) -> bool {
    let mut c = command(cmd, extra_env);
    c.stdout(Stdio::null())
        .stderr(Stdio::null())
        .kill_on_drop(true);
    match c.spawn() {
        Ok(mut child) => {
            let _guard = GroupGuard(child.id());
            let ok = child.wait().await.map(|s| s.success()).unwrap_or(false);
            std::mem::forget(_guard);
            ok
        }
        Err(_) => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn env_parsing() {
        let out = b"motd noise\n\0__NOREN_ENV__PATH=/a:/b\0HOME=/Users/u\0WEIRD=x=y\0\0";
        let env = parse_env(out, b"\0__NOREN_ENV__").unwrap();
        assert_eq!(env["PATH"], "/a:/b");
        assert_eq!(env["WEIRD"], "x=y");
        assert_eq!(env.len(), 3);
        assert!(parse_env(b"no marker", b"\0__NOREN_ENV__").is_none());
    }

    #[test]
    fn fallback_adds_homebrew() {
        let env = fallback_env();
        assert!(env["PATH"].split(':').any(|p| p == "/opt/homebrew/bin"));
    }

    #[test]
    fn login_shell_probe_finds_a_path() {
        // sh is always there; zsh/bash rc files may not be.
        let env = probe_login_env("/bin/sh").expect("sh prints its environment");
        assert!(env.contains_key("PATH"));
    }

    #[tokio::test]
    async fn output_and_exit_status() {
        let (out, ok) = output("printf 'a\\nb'; echo err >&2", &[("X", "1".into())])
            .await
            .unwrap();
        assert_eq!(out, "a\nb");
        assert!(ok);
        let (out, ok) = output("echo $X; exit 3", &[("X", "hi".into())])
            .await
            .unwrap();
        assert_eq!(out, "hi\n");
        assert!(!ok);
        assert!(succeeds("true", &[]).await);
        assert!(!succeeds("false", &[]).await);
    }
}
