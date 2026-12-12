//! The example scripts (examples/scripts, NORE-412): all parse as sh, and the ones that don't
//! depend on this Mac's state print valid custom-module JSON.

use std::path::{Path, PathBuf};
use std::process::Command;

fn scripts() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/scripts")
}

fn json(out: &[u8]) -> serde_json::Value {
    let s = String::from_utf8_lossy(out);
    serde_json::from_str(s.trim()).unwrap_or_else(|e| panic!("{e}: {s}"))
}

fn tmp(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("noren-examples-{}-{name}", std::process::id()));
    std::fs::create_dir_all(&d).unwrap();
    d
}

#[test]
fn every_script_parses() {
    let mut n = 0;
    for e in std::fs::read_dir(scripts()).unwrap().flatten() {
        let p = e.path();
        if p.extension().is_some_and(|x| x == "sh") {
            let ok = Command::new("sh")
                .arg("-n")
                .arg(&p)
                .status()
                .unwrap()
                .success();
            assert!(ok, "{}", p.display());
            n += 1;
        }
    }
    assert!(n >= 10, "{n} scripts");
}

#[test]
fn weather_parses_wttr() {
    use std::os::unix::fs::PermissionsExt;
    let bin = tmp("weather");
    let curl = bin.join("curl");
    std::fs::write(
        &curl,
        "#!/bin/sh\nprintf '%s' '☀️ |+21°C|Sunny|40%|→5km/h|Lyon'\n",
    )
    .unwrap();
    std::fs::set_permissions(&curl, std::fs::Permissions::from_mode(0o755)).unwrap();
    let path = format!(
        "{}:{}",
        bin.display(),
        std::env::var("PATH").unwrap_or_default()
    );
    let out = Command::new(scripts().join("weather.sh"))
        .arg("Lyon")
        .env("PATH", path)
        .output()
        .unwrap();
    let v = json(&out.stdout);
    assert_eq!(v["text"], "☀️ +21°C");
    assert!(v["tooltip"].as_str().unwrap().starts_with("Lyon\nSunny"));
    let _ = std::fs::remove_dir_all(&bin);
}

#[test]
fn pomodoro_cycles() {
    let dir = tmp("pomodoro");
    let run = |arg: Option<&str>| {
        let mut c = Command::new(scripts().join("pomodoro.sh"));
        c.env("TMPDIR", format!("{}/", dir.display()))
            .env("POMODORO_WORK", "600")
            // No notifications from tests.
            .env("POMODORO_NOTIFY", "0");
        if let Some(a) = arg {
            c.arg(a);
        }
        c.output().unwrap().stdout
    };
    assert_eq!(json(&run(None))["class"], "idle");
    run(Some("toggle"));
    let v = json(&run(None));
    assert_eq!(v["class"], "work");
    // A slow runner can cross a second boundary between the toggle and this read.
    let text = v["text"].as_str().unwrap();
    assert!(text == "10:00" || text == "09:59", "{text}");
    run(Some("toggle"));
    assert_eq!(json(&run(None))["class"], "paused");
    run(Some("reset"));
    assert_eq!(json(&run(None))["class"], "idle");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn git_reports_branch_and_changes() {
    let repo = tmp("git");
    let git = |args: &[&str]| {
        Command::new("git")
            .args(args)
            .current_dir(&repo)
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .output()
            .unwrap()
    };
    if !git(&["init", "-q", "-b", "trunk"]).status.success() {
        return; // no git here
    }
    std::fs::write(repo.join("a.txt"), "x").unwrap();
    let out = Command::new(scripts().join("git.sh"))
        .arg(&repo)
        .output()
        .unwrap();
    let v = json(&out.stdout);
    assert_eq!(v["text"], "trunk +1");
    assert_eq!(v["class"], "dirty");
    let _ = std::fs::remove_dir_all(&repo);
}
