//! `user` (NORE-337), after waybar's `modules/user.cpp`: `box#user > [image, label]`.
//!
//! `{user}` (the login name, upper-cased as waybar does), `{work_d}`/`{work_H}`/`{work_M}`/
//! `{work_S}` (uptime) and `{up_H}`/`{up_M}`/`{up_d}`/`{up_m}`/`{up_Y}` (boot time, local),
//! `format` (`{user} {work_H}:{work_M}`), `interval` (60 s). With `icon`, the `avatar`
//! (default `~/.face`) at `width`×`height` (20); missing, the image is dropped. With
//! `open-on-click`, a left click opens `open-path` (default: home) in Finder.

use std::time::{Duration, SystemTime, UNIX_EPOCH};

use noren_format::{Args, FormatString};
use serde_json::Value;

use crate::runtime::{BoxFuture, Command, Content, Ctx, Module, TooltipContent, Widget};
use crate::schedule::Ticker;

pub struct Config {
    format: String,
    icon: bool,
    avatar: String,
    size: f32,
    aspect: f32,
    open: Option<String>,
    tooltip: bool,
    interval: Duration,
}

fn home() -> String {
    std::env::var("HOME").unwrap_or_default()
}

impl Config {
    pub fn from_config(c: &Value) -> Self {
        let n = |k: &str| c.get(k).and_then(Value::as_f64).unwrap_or(20.0).max(1.0);
        let (w, h) = (n("width"), n("height"));
        let open = c
            .get("open-on-click")
            .and_then(Value::as_bool)
            .unwrap_or(false)
            .then(|| {
                c.get("open-path")
                    .and_then(Value::as_str)
                    .filter(|p| !p.is_empty())
                    .map(str::to_owned)
                    .unwrap_or_else(home)
            });
        Config {
            format: c
                .get("format")
                .and_then(Value::as_str)
                .unwrap_or("{user} {work_H}:{work_M}")
                .to_string(),
            icon: c.get("icon").and_then(Value::as_bool).unwrap_or(false),
            avatar: c
                .get("avatar")
                .and_then(Value::as_str)
                .map(str::to_owned)
                .unwrap_or_else(|| format!("{}/.face", home())),
            size: h as f32,
            aspect: (w / h) as f32,
            open,
            tooltip: c.get("tooltip").and_then(Value::as_bool).unwrap_or(true),
            interval: Ticker::interval_from(c, 60.0),
        }
    }
}

/// Local calendar fields of a Unix time: (year, month, day, hour, minute).
fn local(t: i64) -> (i64, u32, u32, u32, u32) {
    // SAFETY: localtime_r into a zeroed tm.
    unsafe {
        let mut tm: libc::tm = std::mem::zeroed();
        let tt = t as libc::time_t;
        libc::localtime_r(&tt, &mut tm);
        (
            tm.tm_year as i64 + 1900,
            tm.tm_mon as u32 + 1,
            tm.tm_mday as u32,
            tm.tm_hour as u32,
            tm.tm_min as u32,
        )
    }
}

/// The label text from the login name, the boot time and now (Unix seconds).
pub fn text(format: &str, user: &str, boot: i64, now: i64) -> String {
    let up = (now - boot).max(0);
    let (y, mo, d, h, mi) = local(boot);
    let args = Args::new()
        .arg("user", user.to_uppercase())
        .arg("work_d", up / 86_400)
        .arg("work_H", format!("{:02}", up % 86_400 / 3600))
        .arg("work_M", format!("{:02}", up % 3600 / 60))
        .arg("work_S", format!("{:02}", up % 60))
        .arg("up_H", format!("{h:02}"))
        .arg("up_M", format!("{mi:02}"))
        .arg("up_d", format!("{d:02}"))
        .arg("up_m", format!("{mo:02}"))
        .arg("up_Y", y);
    FormatString::new(format).render(&args)
}

pub fn render(cfg: &Config, label: String) -> Content {
    let avatar = cfg.icon && std::path::Path::new(&cfg.avatar).exists();
    Content {
        visible: !label.is_empty(),
        tooltip: cfg.tooltip.then(|| TooltipContent {
            text: label.clone(),
            markup: true,
        }),
        children: vec![
            Widget::image(cfg.avatar.clone(), cfg.size)
                .aspect(cfg.aspect)
                .hidden(!avatar),
            Widget::label(label, true),
        ],
        ..Default::default()
    }
}

pub fn create(config: &Value) -> Box<dyn Module> {
    Box::new(User(Config::from_config(config)))
}

struct User(Config);

impl Module for User {
    fn run(self: Box<Self>, mut ctx: Ctx) -> BoxFuture {
        Box::pin(async move {
            let cfg = self.0;
            let user = noren_macos::system::login_name();
            let boot = noren_macos::system::boot_time().unwrap_or(0);
            let mut ticker = Ticker::new(cfg.interval, false);
            loop {
                let now = SystemTime::now()
                    .duration_since(UNIX_EPOCH)
                    .map(|d| d.as_secs() as i64)
                    .unwrap_or(0);
                ctx.publish(render(&cfg, text(&cfg.format, &user, boot, now)));
                tokio::select! {
                    _ = ticker.tick() => {}
                    cmd = ctx.commands.recv() => match cmd {
                        None => return,
                        Some(Command::Event { name, .. }) if name == "on-click" => {
                            if let Some(p) = &cfg.open {
                                crate::exec::spawn_detached(&format!("open {}", shell_quote(p)), &[]);
                            }
                            continue;
                        }
                        Some(_) => continue,
                    },
                }
            }
        })
    }
}

fn shell_quote(s: &str) -> String {
    format!("'{}'", s.replace('\'', "'\\''"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn uptime_fields() {
        let boot = 1_700_000_000;
        let now = boot + 2 * 86_400 + 3 * 3600 + 4 * 60 + 5;
        assert_eq!(
            text(
                "{user} {work_d}d {work_H}:{work_M}:{work_S}",
                "meze",
                boot,
                now
            ),
            "MEZE 2d 03:04:05"
        );
        let (y, ..) = local(boot);
        assert_eq!(text("{up_Y}", "x", boot, now), y.to_string());
        let cfg =
            Config::from_config(&json!({"icon": true, "avatar": "/nonexistent.png", "width": 40}));
        let c = render(&cfg, "X".into());
        assert!(c.children[0].hidden, "missing avatar is dropped");
        assert_eq!(c.children[0].image_aspect, Some(2.0));
    }
}
