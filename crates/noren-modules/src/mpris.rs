//! `mpris` (NORE-353), after waybar's `modules/mpris/mpris.cpp`, on macOS's Now Playing: what
//! Control Center shows, from any app (browsers included).
//!
//! The source is noren's MediaRemote adapter running inside `/usr/bin/perl`
//! (`noren_macos::nowplaying`, ADR-008); it streams changes and takes commands. Without it
//! (`"backend": "applescript"`, or no perl), Music and Spotify are polled through AppleScript,
//! which asks for the Automation permission per app.
//!
//! - `{player}` is the app's name, lower-cased with `-` for spaces (`zen`, `music`, `spotify`,
//!   `google-chrome`), also the class; `player` (default: follow the active one) and
//!   `ignored-players` match it or the bundle id.
//! - `{status}` `playing`/`paused` (+ class); stopped hides it, as does `hide-on-paused`.
//! - `{title}`, `{artist}` (`prefer-album-artist`), `{album}`, `{length}`, `{position}`,
//!   `{dynamic}` with `dynamic-order`, `dynamic-importance-order`, `dynamic-len`,
//!   `dynamic-separator`, `*-len`, `ellipsis`, `truncate-hours`, `enable-tooltip-len-limits`;
//!   `{player_icon}`, `{status_icon}`; `format-<status>`, `tooltip-format(-<status>)`.
//! - Clicks without commands: left play/pause, middle and back previous, right and forward next.
//! - `interval` (0): with a value, the position is re-rendered that often.
//! - ➕ `{artwork}`: the cover art's file path (for an `image` module), empty without art.

use std::time::{Duration, SystemTime, UNIX_EPOCH};

use noren_format::{display_width, markup, Args, FormatString};
use serde_json::Value;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};

use crate::runtime::{BoxFuture, Command, Content, Ctx, Module, TooltipContent};
use noren_macos::nowplaying::cmd;

/// One Now Playing state, as the adapter (or AppleScript) reports it.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Track {
    pub has_info: bool,
    pub playing: bool,
    pub title: String,
    pub artist: String,
    pub album: String,
    pub album_artist: String,
    /// Seconds.
    pub duration: Option<f64>,
    /// Seconds at `timestamp`.
    pub elapsed: Option<f64>,
    pub rate: f64,
    /// Unix seconds when `elapsed` was taken.
    pub timestamp: Option<f64>,
    pub app: String,
    pub bundle: String,
    pub artwork: String,
}

impl Track {
    pub fn from_json(v: &Value) -> Track {
        let s = |k: &str| {
            v.get(k)
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_string()
        };
        let f = |k: &str| v.get(k).and_then(Value::as_f64);
        let b = |k: &str| {
            v.get(k)
                .and_then(|x| x.as_bool().or(x.as_i64().map(|i| i != 0)))
        };
        Track {
            has_info: b("has_info").unwrap_or(false),
            playing: b("playing").unwrap_or(false),
            title: s("title"),
            artist: s("artist"),
            album: s("album"),
            album_artist: s("album_artist"),
            duration: f("duration").filter(|d| *d > 0.0),
            elapsed: f("elapsed"),
            rate: f("rate").unwrap_or(0.0),
            timestamp: f("timestamp"),
            app: s("name"),
            bundle: s("bundle"),
            artwork: s("artwork"),
        }
    }

    /// waybar's player name: the app's name, lower-cased, spaces as `-`.
    pub fn player(&self) -> String {
        self.app.trim().to_lowercase().replace(' ', "-")
    }

    /// The position now (seconds), advancing while playing.
    pub fn position(&self, now: f64) -> Option<f64> {
        let e = self.elapsed?;
        let moved = match (self.playing, self.timestamp) {
            (true, Some(t)) => (now - t).max(0.0) * if self.rate > 0.0 { self.rate } else { 1.0 },
            _ => 0.0,
        };
        Some(match self.duration {
            Some(d) => (e + moved).min(d),
            None => e + moved,
        })
    }
}

/// `HH:MM:SS`.
pub fn hms(secs: f64) -> String {
    let s = secs.max(0.0) as u64;
    format!("{:02}:{:02}:{:02}", s / 3600, s % 3600 / 60, s % 60)
}

/// waybar's `getLengthStr`/`getPositionStr`: drop a leading `00:` when truncating.
fn short(t: &str, truncate: bool) -> String {
    if truncate && t.starts_with("00:") {
        t[3..].to_string()
    } else {
        t.to_string()
    }
}

/// waybar's `utf8_truncate`: at most `max` columns, ending in `ellipsis` when cut.
pub fn truncate(s: &str, ellipsis: &str, max: usize) -> String {
    if max == 0 {
        return String::new();
    }
    if display_width(s) <= max {
        return s.to_string();
    }
    let el = display_width(ellipsis);
    if max < el {
        return String::new();
    }
    let mut out = String::new();
    let mut w = 0;
    for c in s.chars() {
        let cw = display_width(c.encode_utf8(&mut [0; 4]));
        if w + cw > max - el {
            break;
        }
        out.push(c);
        w += cw;
    }
    out + ellipsis
}

pub struct Config {
    raw: Value,
    player: Option<String>,
    ignored: Vec<String>,
    format: String,
    tooltip_format: String,
    tooltip: bool,
    lens: [Option<usize>; 4],
    order: Vec<String>,
    importance: Vec<String>,
    separator: String,
    ellipsis: String,
    truncate_hours: bool,
    tooltip_limits: bool,
    album_artist: bool,
    hide_on_paused: bool,
    interval: Option<Duration>,
    applescript: bool,
}

const DYNAMIC: [&str; 5] = ["title", "artist", "album", "position", "length"];

impl Config {
    pub fn from_config(c: &Value) -> Self {
        let s = |k: &str| c.get(k).and_then(Value::as_str).map(str::to_owned);
        let b = |k: &str, d: bool| c.get(k).and_then(Value::as_bool).unwrap_or(d);
        let len = |k: &str| {
            c.get(k)
                .and_then(Value::as_i64)
                .filter(|n| *n >= 0)
                .map(|n| n as usize)
        };
        let list = |k: &str| -> Vec<String> {
            c.get(k)
                .and_then(Value::as_array)
                .map(|a| {
                    a.iter()
                        .filter_map(|v| v.as_str().map(str::to_owned))
                        .collect()
                })
                .unwrap_or_else(|| DYNAMIC.iter().map(|s| s.to_string()).collect())
        };
        let format = s("format").unwrap_or_else(|| "{player} ({status}): {dynamic}".into());
        Config {
            raw: c.clone(),
            player: s("player").filter(|p| p != "playerctld"),
            ignored: c
                .get("ignored-players")
                .and_then(Value::as_array)
                .map(|a| {
                    a.iter()
                        .filter_map(|v| v.as_str().map(str::to_owned))
                        .collect()
                })
                .unwrap_or_default(),
            tooltip_format: s("tooltip-format")
                .unwrap_or_else(|| "{player} ({status}): {dynamic}".into()),
            format,
            tooltip: b("tooltip", true),
            lens: [
                len("title-len"),
                len("artist-len"),
                len("album-len"),
                len("dynamic-len"),
            ],
            order: list("dynamic-order"),
            importance: list("dynamic-importance-order"),
            separator: s("dynamic-separator").unwrap_or_else(|| " - ".into()),
            ellipsis: s("ellipsis").unwrap_or_else(|| "…".into()),
            truncate_hours: b("truncate-hours", true),
            tooltip_limits: b("enable-tooltip-len-limits", false),
            album_artist: b("prefer-album-artist", false),
            hide_on_paused: b("hide-on-paused", false),
            interval: c
                .get("interval")
                .and_then(Value::as_f64)
                .filter(|i| *i > 0.0)
                .map(Duration::from_secs_f64),
            applescript: s("backend").as_deref() == Some("applescript"),
        }
    }

    fn icon(&self, key: &str, name: &str) -> String {
        self.raw
            .get(key)
            .and_then(|o| o.get(name).or_else(|| o.get("default")))
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string()
    }

    fn wanted(&self, t: &Track) -> bool {
        let p = t.player();
        let matches = |n: &String| *n == p || *n == t.bundle || n.eq_ignore_ascii_case(&t.app);
        self.player.as_ref().is_none_or(matches) && !self.ignored.iter().any(matches)
    }
}

/// The track's fields, truncated or not: (artist, album, title, length, position).
fn fields(cfg: &Config, t: &Track, truncated: bool, now: f64) -> [String; 5] {
    let cut = |s: &str, n: Option<usize>| match (truncated, n) {
        (true, Some(n)) => truncate(s, &cfg.ellipsis, n),
        _ => s.to_string(),
    };
    let artist = if cfg.album_artist && !t.album_artist.is_empty() {
        &t.album_artist
    } else {
        &t.artist
    };
    let length = t
        .duration
        .map(|d| short(&hms(d), truncated && cfg.truncate_hours))
        .unwrap_or_default();
    let position = t
        .position(now)
        .map(|p| short(&hms(p), truncated && cfg.truncate_hours && length.len() < 6))
        .unwrap_or_default();
    [
        cut(artist, cfg.lens[1]),
        cut(&t.album, cfg.lens[2]),
        cut(&t.title, cfg.lens[0]),
        length,
        position,
    ]
}

/// waybar's `getDynamicStr` (with markup).
pub fn dynamic(cfg: &Config, t: &Track, truncated: bool, now: f64) -> String {
    let [artist, album, title, length, position] = fields(cfg, t, truncated, now);
    let has = |k: &str| cfg.order.iter().any(|o| o == k);
    let mut show = [
        !artist.is_empty() && has("artist"),
        !album.is_empty() && has("album"),
        !title.is_empty() && has("title"),
        !length.is_empty() && has("length"),
        !position.is_empty() && has("position"),
    ];
    if let (true, Some(max)) = (truncated, cfg.lens[3]) {
        let sep = display_width(&cfg.separator);
        let limit = max + sep;
        let mut lens = [
            display_width(&artist),
            display_width(&album),
            display_width(&title),
            length.len(),
            position.len(),
        ];
        for (i, s) in show.iter().enumerate() {
            if *s {
                lens[i] += sep;
            }
        }
        // waybar adds the separator to the album length a second time for the title; kept.
        if show[2] {
            lens[1] += sep;
        }
        let mut total = 0;
        for item in &cfg.importance {
            let i = match item.as_str() {
                "artist" => 0,
                "album" => 1,
                "title" => 2,
                "length" => 3,
                "position" => 4,
                _ => continue,
            };
            if total + lens[i] > limit {
                show[i] = false;
            } else if show[i] {
                total += lens[i];
                if i == 3 {
                    lens[4] = lens[4].max(2) - 2;
                } else if i == 4 {
                    lens[3] = lens[3].max(2) - 2;
                }
            }
        }
    }
    let (artist, album, title) = (
        markup::escape(&artist),
        markup::escape(&album),
        markup::escape(&title),
    );
    let mut out = String::new();
    let mut time_shown = false;
    let mut previous_shown = false;
    let mut previous = "";
    for o in &cfg.order {
        let text = match o.as_str() {
            "artist" if show[0] => Some(&artist),
            "album" if show[1] => Some(&album),
            "title" if show[2] => Some(&title),
            _ => None,
        };
        if let Some(text) = text {
            if previous_shown && previous != "length" && previous != "position" {
                out += &cfg.separator;
            }
            out += text;
            previous_shown = true;
        } else if (o == "length" || o == "position") && !time_shown && (show[3] || show[4]) {
            out += "<small>";
            if previous_shown {
                out.push(' ');
            }
            out.push('[');
            if show[4] {
                out += &position;
                if show[3] {
                    out.push('/');
                }
            }
            if show[3] {
                out += &length;
            }
            out += "] </small>";
            time_shown = true;
        }
        previous = o;
    }
    out
}

/// waybar's `update()`.
pub fn render(cfg: &Config, t: Option<&Track>, now: f64) -> Content {
    let Some(t) = t.filter(|t| t.has_info && cfg.wanted(t)) else {
        return Content::hidden();
    };
    let status = if t.playing { "playing" } else { "paused" };
    if !t.playing && cfg.hide_on_paused {
        return Content::hidden();
    }
    let player = t.player();
    let args = |truncated: bool, limits: bool| {
        let [artist, album, title, ..] = fields(cfg, t, limits, now);
        let length = t.duration.map(hms).unwrap_or_default();
        let length = short(
            &length,
            cfg.truncate_hours && (truncated || length.len() > 5),
        );
        let pos = t.position(now).map(hms).unwrap_or_default();
        let pos = short(
            &pos,
            cfg.truncate_hours && length.len() < 6 && (truncated || pos.len() > 5),
        );
        Args::new()
            .arg("player", markup::escape(&player))
            .arg("status", status)
            .arg("artist", markup::escape(&artist))
            .arg("title", markup::escape(&title))
            .arg("album", markup::escape(&album))
            .arg("length", length)
            .arg("position", pos)
            .arg("dynamic", dynamic(cfg, t, limits, now))
            .arg("player_icon", cfg.icon("player-icons", &player))
            .arg("status_icon", cfg.icon("status-icons", status))
            .arg("artwork", t.artwork.clone())
    };
    let get = |k: String| cfg.raw.get(&k).and_then(Value::as_str).map(str::to_owned);
    let format = get(format!("format-{status}")).unwrap_or_else(|| cfg.format.clone());
    let tooltip_format =
        get(format!("tooltip-format-{status}")).unwrap_or_else(|| cfg.tooltip_format.clone());
    let text = FormatString::new(&format).render(&args(true, true));
    let tooltip = cfg.tooltip.then(|| TooltipContent {
        text: FormatString::new(&tooltip_format)
            .render(&args(cfg.tooltip_limits, cfg.tooltip_limits)),
        markup: true,
    });
    let mut classes = vec![status.to_string()];
    if !player.is_empty() {
        classes.push(player);
    }
    Content {
        visible: !text.is_empty(),
        text,
        markup: true,
        tooltip: tooltip.filter(|t| !t.text.is_empty()),
        classes,
        ..Default::default()
    }
}

fn now() -> f64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs_f64())
        .unwrap_or(0.0)
}

/// A click's MediaRemote command, when no command is configured for it.
pub fn click_command(event: &str) -> Option<u8> {
    Some(match event {
        "on-click" => cmd::TOGGLE,
        "on-click-middle" | "on-click-backward" => cmd::PREVIOUS,
        "on-click-right" | "on-click-forward" => cmd::NEXT,
        _ => return None,
    })
}

// ---------- AppleScript fallback (NORE-355) ----------

/// Polls Music and Spotify (whichever is running and not stopped).
fn applescript_track() -> Option<Track> {
    for app in ["Spotify", "Music"] {
        let script = format!(
            r#"if application "{app}" is running then
tell application "{app}"
if player state is stopped then return ""
set AppleScript's text item delimiters to (ASCII character 31)
return {{player state as text, name of current track, artist of current track, album of current track, (duration of current track) as text, (player position) as text}} as text
end tell
end if
return """#
        );
        let out = std::process::Command::new("/usr/bin/osascript")
            .arg("-e")
            .arg(&script)
            .output()
            .ok()?;
        let line = String::from_utf8_lossy(&out.stdout).trim().to_string();
        if line.is_empty() {
            continue;
        }
        let f: Vec<&str> = line.split('\u{1f}').collect();
        let num = |i: usize| {
            f.get(i)
                .and_then(|v| v.replace(',', ".").parse::<f64>().ok())
        };
        // Spotify reports milliseconds.
        let duration = num(4).map(|d| if app == "Spotify" { d / 1000.0 } else { d });
        return Some(Track {
            has_info: true,
            playing: f.first() == Some(&"playing"),
            title: f.get(1).unwrap_or(&"").to_string(),
            artist: f.get(2).unwrap_or(&"").to_string(),
            album: f.get(3).unwrap_or(&"").to_string(),
            duration,
            elapsed: num(5),
            rate: 1.0,
            timestamp: Some(now()),
            app: app.to_string(),
            ..Default::default()
        });
    }
    None
}

fn applescript_command(app: &str, c: u8) {
    let verb = match c {
        cmd::NEXT => "next track",
        cmd::PREVIOUS => "previous track",
        _ => "playpause",
    };
    crate::exec::spawn_detached(
        &format!("osascript -e 'tell application \"{app}\" to {verb}'"),
        &[],
    );
}

pub fn create(config: &Value) -> Box<dyn Module> {
    Box::new(Mpris(Config::from_config(config)))
}

struct Mpris(Config);

impl Module for Mpris {
    fn run(self: Box<Self>, mut ctx: Ctx) -> BoxFuture {
        Box::pin(async move {
            let cfg = self.0;
            let mut track: Option<Track> = None;
            let spawned = if cfg.applescript {
                None
            } else {
                noren_macos::nowplaying::command().and_then(|c| {
                    let mut c = tokio::process::Command::from(c);
                    c.stdin(std::process::Stdio::piped())
                        .stdout(std::process::Stdio::piped())
                        .stderr(std::process::Stdio::null())
                        .kill_on_drop(true);
                    c.spawn().ok()
                })
            };
            let mut redraw = cfg.interval.map(tokio::time::interval);
            match spawned {
                Some(mut child) => {
                    let mut stdin = child.stdin.take();
                    let Some(stdout) = child.stdout.take() else {
                        return;
                    };
                    let mut lines = BufReader::new(stdout).lines();
                    loop {
                        ctx.publish(render(&cfg, track.as_ref(), now()));
                        tokio::select! {
                            line = lines.next_line() => match line {
                                Ok(Some(l)) => {
                                    if let Ok(v) = serde_json::from_str::<Value>(&l) {
                                        if let Some(e) = v.get("error") {
                                            tracing::warn!("mpris: Now Playing adapter: {e}");
                                        }
                                        track = Some(Track::from_json(&v));
                                    }
                                }
                                _ => {
                                    tracing::warn!("mpris: the Now Playing adapter exited");
                                    ctx.publish(Content::hidden());
                                    return;
                                }
                            },
                            _ = async { match redraw.as_mut() { Some(r) => { r.tick().await; } None => std::future::pending().await } } => {}
                            c = ctx.commands.recv() => match c {
                                None => return,
                                Some(Command::Event { name, ran_command, .. }) => {
                                    if let (false, Some(n), Some(w)) = (ran_command, click_command(&name), stdin.as_mut()) {
                                        let _ = w.write_all(format!("cmd {n}\n").as_bytes()).await;
                                    }
                                }
                                Some(Command::Refresh) => {
                                    if let Some(w) = stdin.as_mut() {
                                        let _ = w.write_all(b"refresh\n").await;
                                    }
                                }
                                Some(_) => {}
                            },
                        }
                    }
                }
                None => {
                    let mut poll = tokio::time::interval(Duration::from_secs(2));
                    loop {
                        tokio::select! {
                            _ = poll.tick() => {
                                track = tokio::task::spawn_blocking(applescript_track).await.ok().flatten();
                            }
                            c = ctx.commands.recv() => match c {
                                None => return,
                                Some(Command::Event { name, ran_command, .. }) => {
                                    if let (false, Some(n), Some(t)) = (ran_command, click_command(&name), track.as_ref()) {
                                        applescript_command(&t.app, n);
                                    }
                                }
                                Some(_) => {}
                            },
                        }
                        ctx.publish(render(&cfg, track.as_ref(), now()));
                    }
                }
            }
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn zen() -> Track {
        Track::from_json(&json!({
            "pid": 88815, "album": "", "has_info": 1, "timestamp": 1000.0,
            "bundle": "app.zen-browser.zen",
            "title": "A Day of Street Photography in PARIS | Sony A7V + Prime",
            "elapsed": 682.8, "duration": 2839.36, "rate": 0, "artist": "Pierre T. Lambert",
            "name": "Zen", "playing": 0
        }))
    }

    #[test]
    fn default_format_and_classes() {
        let cfg = Config::from_config(&json!({}));
        let c = render(&cfg, Some(&zen()), 1000.0);
        assert_eq!(
            c.text,
            "zen (paused): A Day of Street Photography in PARIS | Sony A7V + Prime - Pierre T. Lambert<small> [11:22/47:19] </small>"
        );
        assert_eq!(c.classes, ["paused", "zen"]);
        assert!(
            !render(
                &Config::from_config(&json!({"hide-on-paused": true})),
                Some(&zen()),
                0.0
            )
            .visible
        );
        assert!(!render(&cfg, None, 0.0).visible);
    }

    #[test]
    fn lengths_order_and_truncation() {
        let cfg = Config::from_config(&json!({
            "format": "{status_icon} {dynamic}",
            "status-icons": {"paused": "⏸", "default": "▶"},
            "dynamic-order": ["artist", "title"],
            "title-len": 12,
            "ellipsis": "…"
        }));
        assert_eq!(
            render(&cfg, Some(&zen()), 0.0).text,
            "⏸ Pierre T. Lambert - A Day of St…"
        );
        // dynamic-len drops the least important parts first.
        let cfg = Config::from_config(&json!({
            "format": "{dynamic}",
            "dynamic-len": 20,
            "dynamic-importance-order": ["artist", "title", "position", "length"]
        }));
        assert_eq!(render(&cfg, Some(&zen()), 0.0).text, "Pierre T. Lambert");
        assert_eq!(truncate("héllo wörld", "…", 6), "héllo…");
        assert_eq!(truncate("short", "…", 6), "short");
    }

    #[test]
    fn players_positions_and_clicks() {
        let mut t = zen();
        t.playing = true;
        t.rate = 1.0;
        assert_eq!(t.position(1010.0).map(|p| p.round()), Some(693.0));
        assert_eq!(hms(3725.0), "01:02:05");
        let only_music = Config::from_config(&json!({"player": "music"}));
        assert!(!render(&only_music, Some(&t), 0.0).visible);
        let ignore = Config::from_config(&json!({"ignored-players": ["app.zen-browser.zen"]}));
        assert!(!render(&ignore, Some(&t), 0.0).visible);
        assert_eq!(click_command("on-click"), Some(cmd::TOGGLE));
        assert_eq!(click_command("on-click-forward"), Some(cmd::NEXT));
        assert_eq!(click_command("on-scroll-up"), None);
    }
}
