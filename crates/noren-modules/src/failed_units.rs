//! `systemd-failed-units` (NORE-339), after waybar's `systemd_failed_units.cpp`, as launchd
//! jobs: a job that isn't running and last exited with a non-zero status has failed. Exits by
//! signal (launchd's negative statuses, e.g. `-9` when macOS reclaims an idle agent) don't
//! count.
//!
//! `user` reads the user's launchd domain (`launchctl list`). The system domain needs root, so
//! `system` contributes nothing and `{system_state}` is `unknown` unless noren runs as root.
//! `{nr_failed}`, `{nr_failed_user}`, `{nr_failed_system}`, `{user_state}`/`{system_state}`
//! (`running`/`degraded`), `{overall_state}` (`ok`/`degraded`, also the class),
//! `{failed_units_list}` (tooltip only; `tooltip-unit-format`, default `{name}: {description}`,
//! with `{description}` "exited with status N" and `{scope}`), `format-ok`, `hide-on-ok`
//! (true). Polled every `interval` (60 s).

use std::time::Duration;

use noren_format::{markup, Args, FormatString};
use serde_json::Value;

use crate::runtime::{BoxFuture, Content, Ctx, Module, TooltipContent};
use crate::schedule::Ticker;

#[derive(Debug, Clone, PartialEq)]
pub struct Failed {
    pub name: String,
    pub status: i64,
    pub scope: &'static str,
}

/// Failed jobs in `launchctl list` output (`PID\tStatus\tLabel`).
pub fn parse(list: &str, scope: &'static str) -> Vec<Failed> {
    list.lines()
        .skip(1)
        .filter_map(|l| {
            let mut f = l.split('\t');
            let (pid, status, name) = (f.next()?, f.next()?, f.next()?);
            let status: i64 = status.trim().parse().ok()?;
            (pid.trim() == "-" && status > 0).then(|| Failed {
                name: name.trim().to_string(),
                status,
                scope,
            })
        })
        .collect()
}

pub struct Config {
    format: String,
    format_ok: String,
    tooltip_format: String,
    tooltip_format_ok: String,
    unit_format: String,
    hide_on_ok: bool,
    user: bool,
    system: bool,
    tooltip: bool,
    interval: Duration,
}

impl Config {
    pub fn from_config(c: &Value) -> Self {
        let s = |k: &str| c.get(k).and_then(Value::as_str).map(str::to_owned);
        let b = |k: &str, d: bool| c.get(k).and_then(Value::as_bool).unwrap_or(d);
        let format = s("format").unwrap_or_else(|| "{nr_failed} failed".into());
        Config {
            format_ok: s("format-ok").unwrap_or_else(|| format.clone()),
            format,
            tooltip_format: s("tooltip-format").unwrap_or_else(|| {
                "System: {system_state}\nUser: {user_state}\nFailed units ({nr_failed}):\n{failed_units_list}".into()
            }),
            tooltip_format_ok: s("tooltip-format-ok")
                .unwrap_or_else(|| "System: {system_state}\nUser: {user_state}".into()),
            unit_format: s("tooltip-unit-format").unwrap_or_else(|| "{name}: {description}".into()),
            hide_on_ok: b("hide-on-ok", true),
            user: b("user", true),
            system: b("system", true),
            tooltip: b("tooltip", true),
            interval: Ticker::interval_from(c, 60.0),
        }
    }
}

/// waybar's `update()`, given the failed jobs per domain (`None`: not readable).
pub fn render(cfg: &Config, user: Option<&[Failed]>, system: Option<&[Failed]>) -> Content {
    let state = |f: Option<&[Failed]>| match f {
        None => "unknown",
        Some([]) => "running",
        Some(_) => "degraded",
    };
    let (nu, ns) = (user.map_or(0, <[_]>::len), system.map_or(0, <[_]>::len));
    let n = nu + ns;
    let overall = if n == 0 { "ok" } else { "degraded" };
    if overall == "ok" && cfg.hide_on_ok {
        return Content::hidden();
    }
    let args = || {
        Args::new()
            .arg("nr_failed", n as i64)
            .arg("nr_failed_user", nu as i64)
            .arg("nr_failed_system", ns as i64)
            .arg("system_state", state(system))
            .arg("user_state", state(user))
            .arg("overall_state", overall)
    };
    let text = FormatString::new(if n == 0 { &cfg.format_ok } else { &cfg.format }).render(&args());
    let tooltip = cfg.tooltip.then(|| {
        let list: Vec<String> = system
            .unwrap_or_default()
            .iter()
            .chain(user.unwrap_or_default())
            .map(|f| {
                let a = Args::new()
                    .arg("name", markup::escape(&f.name))
                    .arg("description", format!("exited with status {}", f.status))
                    .arg("load_state", "loaded")
                    .arg("active_state", "failed")
                    .arg("sub_state", "failed")
                    .arg("scope", f.scope);
                format!("- {}", FormatString::new(&cfg.unit_format).render(&a))
            })
            .collect();
        let tf = if overall == "ok" {
            &cfg.tooltip_format_ok
        } else {
            &cfg.tooltip_format
        };
        TooltipContent {
            text: FormatString::new(tf).render(&args().arg("failed_units_list", list.join("\n"))),
            markup: true,
        }
    });
    Content {
        visible: !text.is_empty(),
        text,
        markup: true,
        tooltip: tooltip.filter(|t| !t.text.is_empty()),
        classes: vec![overall.to_string()],
        ..Default::default()
    }
}

fn launchctl_list() -> Option<String> {
    let out = std::process::Command::new("/bin/launchctl")
        .arg("list")
        .output()
        .ok()?;
    out.status
        .success()
        .then(|| String::from_utf8_lossy(&out.stdout).into_owned())
}

pub fn create(config: &Value) -> Box<dyn Module> {
    Box::new(FailedUnits(Config::from_config(config)))
}

struct FailedUnits(Config);

impl Module for FailedUnits {
    fn run(self: Box<Self>, mut ctx: Ctx) -> BoxFuture {
        Box::pin(async move {
            let cfg = self.0;
            let mut ticker = Ticker::new(cfg.interval, false);
            loop {
                // SAFETY: geteuid can't fail.
                let root = unsafe { libc::geteuid() } == 0;
                let listed = tokio::task::spawn_blocking(launchctl_list)
                    .await
                    .ok()
                    .flatten();
                // As root `launchctl list` is the system domain; otherwise the user's.
                let (user, system) = match (&listed, root) {
                    (Some(l), false) => (Some(parse(l, "user")), None),
                    (Some(l), true) => (None, Some(parse(l, "system"))),
                    (None, _) => (None, None),
                };
                let user = user.filter(|_| cfg.user);
                let system = system.filter(|_| cfg.system);
                ctx.publish(render(&cfg, user.as_deref(), system.as_deref()));
                tokio::select! {
                    _ = ticker.tick() => {}
                    cmd = ctx.commands.recv() => if cmd.is_none() { return },
                }
            }
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    const LIST: &str = "PID\tStatus\tLabel\n-\t0\tcom.ok\n412\t0\tcom.running\n-\t-9\tcom.apple.reclaimed\n-\t78\tcom.divx.agent\n-\t127\thomebrew.mxcl.rpc\n";

    #[test]
    fn parses_launchctl() {
        let f = parse(LIST, "user");
        assert_eq!(
            f.iter().map(|f| f.name.as_str()).collect::<Vec<_>>(),
            ["com.divx.agent", "homebrew.mxcl.rpc"]
        );
        assert_eq!(f[1].status, 127);
    }

    #[test]
    fn renders_like_waybar() {
        let cfg = Config::from_config(&json!({}));
        let f = parse(LIST, "user");
        let c = render(&cfg, Some(&f), None);
        assert_eq!(c.text, "2 failed");
        assert_eq!(c.classes, ["degraded"]);
        assert_eq!(
            c.tooltip.unwrap().text,
            "System: unknown\nUser: degraded\nFailed units (2):\n- com.divx.agent: exited with status 78\n- homebrew.mxcl.rpc: exited with status 127"
        );
        assert!(!render(&cfg, Some(&[]), None).visible, "hide-on-ok");
        let show = Config::from_config(&json!({"hide-on-ok": false, "format-ok": "✓"}));
        let c = render(&show, Some(&[]), None);
        assert_eq!((c.text.as_str(), c.classes[0].as_str()), ("✓", "ok"));
    }
}
