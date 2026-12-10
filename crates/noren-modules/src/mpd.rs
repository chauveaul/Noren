//! `mpd` (NORE-360/361/362), after waybar's `modules/mpd/`: an async MPD client (TCP or a Unix
//! socket) that waits on `idle` for changes, re-reads `status` and `currentsong`, and reconnects
//! every `interval` (5 s) when the server is away.
//!
//! - `server` (`$MPD_HOST`, else `localhost`; a path means a Unix socket), `port` (`$MPD_PORT`,
//!   else 6600), `password`, `timeout`.
//! - `format`, `format-paused`, `format-stopped` (`stopped`), `format-disconnected`
//!   (`disconnected`), `tooltip-format` (`MPD (connected)`), `tooltip-format-disconnected`
//!   (`MPD (disconnected)`); `{artist}`, `{albumArtist}`, `{album}`, `{title}` (`*-len`,
//!   `ellipsis`, `unknown-tag`), `{date}`, `{volume}`, `{elapsedTime}`/`{totalTime}` (durations:
//!   `{elapsedTime:%M:%S}`), `{songPosition}`, `{queueLength}`, `{uri}`, `{filename}`,
//!   `{stateIcon}`, `{consumeIcon}`, `{randomIcon}`, `{repeatIcon}`, `{singleIcon}`.
//! - Classes `disconnected`, `stopped`, `playing`, `paused`.
//! - A left click toggles play/pause, a right click stops, as in waybar. While playing, the
//!   label is redrawn every `playing-interval` ms (1000) so `{elapsedTime}` moves.

use std::collections::HashMap;
use std::time::Duration;

use noren_format::{markup, Args, FormatString, Value as FmtValue};
use serde_json::Value;
use tokio::io::{AsyncBufReadExt, AsyncRead, AsyncWrite, AsyncWriteExt, BufReader};

use crate::mpris::truncate;
use crate::runtime::{BoxFuture, Command, Content, Ctx, Module, TooltipContent};

/// `key: value` lines up to `OK` (`Err` on `ACK`).
pub fn parse_pairs(lines: &[String]) -> HashMap<String, String> {
    let mut m = HashMap::new();
    for l in lines {
        if let Some((k, v)) = l.split_once(": ") {
            m.entry(k.to_string()).or_insert_with(|| v.to_string());
        }
    }
    m
}

/// What the label needs: `status` and `currentsong`, or nothing when disconnected.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Player {
    pub status: HashMap<String, String>,
    pub song: HashMap<String, String>,
}

impl Player {
    fn state(&self) -> &str {
        self.status
            .get("state")
            .map(String::as_str)
            .unwrap_or("stop")
    }
    fn flag(&self, k: &str) -> bool {
        self.status.get(k).is_some_and(|v| v == "1")
    }
    fn num(&self, k: &str) -> f64 {
        self.status
            .get(k)
            .and_then(|v| v.parse().ok())
            .unwrap_or(0.0)
    }
}

pub struct Config {
    raw: Value,
    format: String,
    unknown: String,
    ellipsis: String,
    tooltip: bool,
}

impl Config {
    pub fn from_config(c: &Value) -> Self {
        let s = |k: &str, d: &str| c.get(k).and_then(Value::as_str).unwrap_or(d).to_string();
        Config {
            raw: c.clone(),
            format: s("format", "{album} - {artist} - {title}"),
            unknown: s("unknown-tag", "N/A"),
            ellipsis: s("ellipsis", ""),
            tooltip: c.get("tooltip").and_then(Value::as_bool).unwrap_or(true),
        }
    }

    fn s(&self, k: &str) -> Option<String> {
        self.raw.get(k).and_then(Value::as_str).map(str::to_owned)
    }

    fn option_icon(&self, option: &str, on: bool) -> String {
        self.raw
            .get(format!("{option}-icons"))
            .and_then(|o| o.get(if on { "on" } else { "off" }))
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string()
    }
}

/// waybar's `setLabel`.
pub fn render(cfg: &Config, p: Option<&Player>) -> Content {
    let Some(p) = p else {
        let text = cfg
            .s("format-disconnected")
            .unwrap_or_else(|| "disconnected".into());
        return Content {
            visible: !text.is_empty(),
            text,
            markup: true,
            tooltip: cfg.tooltip.then(|| TooltipContent {
                text: cfg
                    .s("tooltip-format-disconnected")
                    .unwrap_or_else(|| "MPD (disconnected)".into()),
                markup: true,
            }),
            classes: vec!["disconnected".into()],
            ..Default::default()
        };
    };
    let stopped = p.state() == "stop" || p.song.is_empty();
    let (format, class) = if stopped {
        (
            cfg.s("format-stopped").unwrap_or_else(|| "stopped".into()),
            "stopped",
        )
    } else if p.state() == "play" {
        (cfg.format.clone(), "playing")
    } else {
        (
            cfg.s("format-paused").unwrap_or_else(|| cfg.format.clone()),
            "paused",
        )
    };
    let tag = |k: &str| {
        p.song
            .get(k)
            .cloned()
            .unwrap_or_else(|| cfg.unknown.clone())
            .replace('\n', " ")
    };
    let cut = |k: &str, len_key: &str, truncated: bool| {
        let v = tag(k);
        let v = match (truncated, cfg.raw.get(len_key).and_then(Value::as_u64)) {
            (true, Some(n)) => truncate(&v, &cfg.ellipsis, n as usize),
            _ => v,
        };
        markup::escape(&v)
    };
    let state_icon = if stopped {
        String::new()
    } else {
        cfg.raw
            .get("state-icons")
            .and_then(|o| {
                o.get(if p.state() == "play" {
                    "playing"
                } else {
                    "paused"
                })
            })
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string()
    };
    let uri = p.song.get("file").cloned().unwrap_or_default();
    let (date, song_pos, queue, volume, elapsed, total) = if stopped {
        (String::new(), 0, 0, 0, 0, 0)
    } else {
        (
            markup::escape(&tag("Date")),
            p.num("song") as i64 + 1,
            p.num("playlistlength") as i64,
            p.num("volume").max(0.0) as i64,
            p.num("elapsed") as i64,
            p.num("duration").max(
                p.song
                    .get("Time")
                    .and_then(|t| t.parse().ok())
                    .unwrap_or(0.0),
            ) as i64,
        )
    };
    let args = |truncated: bool| {
        Args::new()
            .arg("artist", cut("Artist", "artist-len", truncated))
            .arg(
                "albumArtist",
                cut("AlbumArtist", "album-artist-len", truncated),
            )
            .arg("album", cut("Album", "album-len", truncated))
            .arg("title", cut("Title", "title-len", truncated))
            .arg("date", date.clone())
            .arg("volume", volume)
            .arg("elapsedTime", FmtValue::Duration(elapsed))
            .arg("totalTime", FmtValue::Duration(total))
            .arg("songPosition", song_pos)
            .arg("queueLength", queue)
            .arg("stateIcon", state_icon.clone())
            .arg("consumeIcon", cfg.option_icon("consume", p.flag("consume")))
            .arg("randomIcon", cfg.option_icon("random", p.flag("random")))
            .arg("repeatIcon", cfg.option_icon("repeat", p.flag("repeat")))
            .arg("singleIcon", cfg.option_icon("single", p.flag("single")))
            .arg(
                "filename",
                markup::escape(uri.rsplit('/').next().unwrap_or_default()),
            )
            .arg("uri", markup::escape(&uri))
    };
    let text = FormatString::new(&format).render(&args(true));
    let tooltip = cfg.tooltip.then(|| TooltipContent {
        text: FormatString::new(
            &cfg.s("tooltip-format")
                .unwrap_or_else(|| "MPD (connected)".into()),
        )
        .render(&args(false)),
        markup: true,
    });
    Content {
        visible: !text.is_empty(),
        text,
        markup: true,
        tooltip,
        classes: vec![class.into()],
        ..Default::default()
    }
}

// ---------- the client ----------

/// One MPD connection.
pub struct Client<S> {
    r: BufReader<tokio::io::ReadHalf<S>>,
    w: tokio::io::WriteHalf<S>,
}

impl<S: AsyncRead + AsyncWrite> Client<S> {
    /// Reads the `OK MPD x.y.z` greeting.
    pub async fn new(stream: S) -> std::io::Result<Self> {
        let (r, w) = tokio::io::split(stream);
        let mut c = Client {
            r: BufReader::new(r),
            w,
        };
        let mut hello = String::new();
        c.r.read_line(&mut hello).await?;
        if !hello.starts_with("OK MPD") {
            return Err(std::io::Error::other(format!("not MPD: {hello:?}")));
        }
        Ok(c)
    }

    /// Sends a command and reads its response lines (`Err` on `ACK`).
    pub async fn command(&mut self, cmd: &str) -> std::io::Result<Vec<String>> {
        self.w.write_all(format!("{cmd}\n").as_bytes()).await?;
        let mut lines = vec![];
        loop {
            let mut l = String::new();
            if self.r.read_line(&mut l).await? == 0 {
                return Err(std::io::Error::new(
                    std::io::ErrorKind::UnexpectedEof,
                    "MPD closed",
                ));
            }
            let l = l.trim_end_matches('\n').to_string();
            if l == "OK" {
                return Ok(lines);
            }
            if l.starts_with("ACK") {
                return Err(std::io::Error::other(l));
            }
            lines.push(l);
        }
    }

    pub async fn player(&mut self) -> std::io::Result<Player> {
        Ok(Player {
            status: parse_pairs(&self.command("status").await?),
            song: parse_pairs(&self.command("currentsong").await?),
        })
    }
}

/// `server` / `port` with waybar's defaults.
fn address(c: &Value) -> (String, u16) {
    let server = c
        .get("server")
        .and_then(Value::as_str)
        .map(str::to_owned)
        .or_else(|| std::env::var("MPD_HOST").ok())
        .unwrap_or_else(|| "localhost".into());
    let port = c
        .get("port")
        .and_then(Value::as_u64)
        .map(|p| p as u16)
        .or_else(|| std::env::var("MPD_PORT").ok().and_then(|p| p.parse().ok()))
        .unwrap_or(6600);
    (server, port)
}

trait Stream: AsyncRead + AsyncWrite + Unpin + Send {}
impl<T: AsyncRead + AsyncWrite + Unpin + Send> Stream for T {}

async fn connect(c: &Value) -> std::io::Result<Client<Box<dyn Stream>>> {
    let (server, port) = address(c);
    let timeout = Duration::from_secs(c.get("timeout").and_then(Value::as_u64).unwrap_or(30));
    let stream: Box<dyn Stream> = if server.starts_with('/') || server.starts_with('~') {
        let path = server.replacen('~', &std::env::var("HOME").unwrap_or_default(), 1);
        Box::new(tokio::time::timeout(timeout, tokio::net::UnixStream::connect(path)).await??)
    } else {
        Box::new(
            tokio::time::timeout(
                timeout,
                tokio::net::TcpStream::connect((server.as_str(), port)),
            )
            .await??,
        )
    };
    let mut client = Client::new(stream).await?;
    if let Some(pw) = c.get("password").and_then(Value::as_str) {
        client.command(&format!("password {pw}")).await?;
    }
    Ok(client)
}

type Conn = Client<Box<dyn Stream>>;
type Idle = std::pin::Pin<
    Box<dyn std::future::Future<Output = (Conn, std::io::Result<Vec<String>>)> + Send>,
>;

/// Parks `conn` in `idle` until something changes.
fn idle_on(mut conn: Conn) -> Idle {
    Box::pin(async move {
        let r = conn.command("idle player mixer options playlist").await;
        (conn, r)
    })
}

pub fn create(config: &Value) -> Box<dyn Module> {
    Box::new(Mpd(Config::from_config(config)))
}

struct Mpd(Config);

impl Module for Mpd {
    fn run(self: Box<Self>, mut ctx: Ctx) -> BoxFuture {
        Box::pin(async move {
            let cfg = self.0;
            let retry = Duration::from_secs(
                cfg.raw
                    .get("interval")
                    .and_then(Value::as_u64)
                    .unwrap_or(5)
                    .max(1),
            );
            let tick = Duration::from_millis(
                cfg.raw
                    .get("playing-interval")
                    .and_then(Value::as_u64)
                    .unwrap_or(1000)
                    .max(100),
            );
            loop {
                // Two connections: one parked in `idle`, one for reads and commands.
                let conns = async {
                    Ok::<_, std::io::Error>((connect(&cfg.raw).await?, connect(&cfg.raw).await?))
                }
                .await;
                let (idle, mut cmd) = match conns {
                    Ok(c) => c,
                    Err(e) => {
                        tracing::debug!("mpd: {e}");
                        ctx.publish(render(&cfg, None));
                        tokio::select! {
                            _ = tokio::time::sleep(retry) => continue,
                            c = ctx.commands.recv() => if c.is_none() { return } else { continue },
                        }
                    }
                };
                let mut player = match cmd.player().await {
                    Ok(p) => p,
                    Err(_) => continue,
                };
                let mut idle_fut = idle_on(idle);
                loop {
                    ctx.publish(render(&cfg, Some(&player)));
                    let playing = player.state() == "play";
                    tokio::select! {
                        (conn, r) = &mut idle_fut => {
                            if r.is_err() { break }
                            idle_fut = idle_on(conn);
                        }
                        _ = tokio::time::sleep(tick), if playing => {}
                        c = ctx.commands.recv() => match c {
                            None => return,
                            Some(Command::Event { name, .. }) => {
                                let action = match name.as_str() {
                                    "on-click" if playing => Some("pause 1"),
                                    "on-click" => Some("play"),
                                    "on-click-right" => Some("stop"),
                                    _ => None,
                                };
                                if let Some(a) = action {
                                    if cmd.command(a).await.is_err() { break }
                                }
                            }
                            Some(_) => {}
                        },
                    }
                    match cmd.player().await {
                        Ok(p) => player = p,
                        Err(_) => break,
                    }
                }
                ctx.publish(render(&cfg, None));
            }
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn player(state: &str) -> Player {
        let s = |l: &[&str]| parse_pairs(&l.iter().map(|x| x.to_string()).collect::<Vec<_>>());
        Player {
            status: s(&[
                &format!("state: {state}"),
                "volume: 70",
                "repeat: 1",
                "random: 0",
                "single: 0",
                "consume: 0",
                "song: 2",
                "playlistlength: 12",
                "elapsed: 75.3",
                "duration: 241.0",
            ]),
            song: s(&[
                "file: music/Daft Punk/Discovery/03 Digital Love.flac",
                "Artist: Daft Punk",
                "Album: Discovery",
                "Title: Digital Love",
                "Date: 2001",
            ]),
        }
    }

    #[test]
    fn labels_like_waybar() {
        let cfg = Config::from_config(&json!({
            "format": "{stateIcon} {artist} - {title} ({elapsedTime:%M:%S}/{totalTime:%M:%S}) {repeatIcon}",
            "state-icons": {"playing": "▶", "paused": "⏸"},
            "repeat-icons": {"on": "R"},
            "title-len": 8,
            "ellipsis": "…"
        }));
        let c = render(&cfg, Some(&player("play")));
        assert_eq!(c.text, "▶ Daft Punk - Digital… (01:15/04:01) R");
        assert_eq!(c.classes, ["playing"]);
        assert_eq!(c.tooltip.unwrap().text, "MPD (connected)");
        let c = render(&cfg, Some(&player("pause")));
        assert_eq!(c.classes, ["paused"]);
        let c = render(&cfg, Some(&player("stop")));
        assert_eq!(
            (c.text.as_str(), c.classes[0].as_str()),
            ("stopped", "stopped")
        );
        let c = render(&cfg, None);
        assert_eq!(
            (c.text.as_str(), c.classes[0].as_str()),
            ("disconnected", "disconnected")
        );
        let plain = Config::from_config(
            &json!({"format": "{filename} #{songPosition}/{queueLength} {volume}% {date}"}),
        );
        assert_eq!(
            render(&plain, Some(&player("play"))).text,
            "03 Digital Love.flac #3/12 70% 2001"
        );
        let unknown = Config::from_config(&json!({"format": "{albumArtist}"}));
        assert_eq!(render(&unknown, Some(&player("play"))).text, "N/A");
    }

    #[tokio::test]
    async fn talks_to_a_server() {
        use tokio::io::duplex;
        let (a, mut b) = duplex(4096);
        let server = tokio::spawn(async move {
            b.write_all(b"OK MPD 0.23.5\n").await.unwrap();
            let mut r = BufReader::new(&mut b);
            let mut line = String::new();
            r.read_line(&mut line).await.unwrap();
            assert_eq!(line, "status\n");
            let w = r.into_inner();
            w.write_all(b"state: play\nvolume: 50\nOK\n").await.unwrap();
            let mut r = BufReader::new(w);
            line.clear();
            r.read_line(&mut line).await.unwrap();
            assert_eq!(line, "currentsong\n");
            r.into_inner()
                .write_all(b"ACK [50@0] {currentsong} no song\n")
                .await
                .unwrap();
        });
        let mut c = Client::new(a).await.unwrap();
        let s = parse_pairs(&c.command("status").await.unwrap());
        assert_eq!(s["state"], "play");
        assert!(c.command("currentsong").await.is_err());
        server.await.unwrap();
    }
}
