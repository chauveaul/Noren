//! The `custom/<name>` module (NORE-380), with waybar's behavior:
//!
//! - **Modes** (NORE-381): with `interval` (seconds) `exec` runs every interval; `"once"` runs
//!   it once; no `interval` runs it continuously and reads one update per line, restarting it
//!   after `restart-interval` seconds when it exits. Without `exec` the module shows `format`.
//! - **`exec-if`** gates each run; a failing check, empty output or a failing `exec` hides
//!   the module. **`exec-on-event`** (default true) re-runs `exec` after a click command.
//!   **`hide-empty-text`** hides it when the text is empty (NORE-382).
//! - **Output** (NORE-383): `return-type: json` reads `{text, alt, tooltip, class,
//!   percentage}` per line; otherwise lines are text, tooltip, class.
//! - **Signals** (NORE-384): `"signal": N` re-runs on `noren msg signal N`; `noren msg set`
//!   pushes output without a script.
//! - **Environment** (NORE-385): the login shell's, plus `NOREN_OUTPUT` (display name) and
//!   `WAYBAR_OUTPUT_NAME` (connector name).
//! - **Processes** (NORE-386): scripts run in their own process group, killed with the module
//!   (reload, removal); a continuous script that keeps dying is restarted with backoff.

use std::time::Duration;

use noren_format::Args;
use serde_json::Value;
use tokio::io::{AsyncBufReadExt, BufReader};

use crate::exec;
use crate::label::{maybe_escape, LabelConfig, LabelState};
use crate::runtime::{BoxFuture, Command, Content, Ctx, Module, TooltipContent};
use crate::schedule::Ticker;

/// One parsed script output.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Output {
    pub text: String,
    pub alt: String,
    /// `None`: no tooltip.
    pub tooltip: Option<String>,
    pub class: Vec<String>,
    pub percentage: Option<f64>,
}

/// Parses one `return-type: json` line.
pub fn parse_json(line: &str) -> Result<Output, String> {
    let v: Value = serde_json::from_str(line.trim()).map_err(|e| e.to_string())?;
    let Some(o) = v.as_object() else {
        return Err("expected a JSON object".into());
    };
    let s = |k: &str| match o.get(k) {
        Some(Value::String(s)) => s.clone(),
        Some(Value::Number(n)) => n.to_string(),
        _ => String::new(),
    };
    let class = match o.get("class") {
        Some(Value::String(c)) => c.split_whitespace().map(str::to_owned).collect(),
        Some(Value::Array(a)) => a
            .iter()
            .filter_map(Value::as_str)
            .map(str::to_owned)
            .collect(),
        _ => vec![],
    };
    let tooltip = s("tooltip");
    Ok(Output {
        text: s("text"),
        alt: s("alt"),
        tooltip: (!tooltip.is_empty()).then_some(tooltip),
        class,
        // waybar rounds to an integer percentage.
        percentage: o.get("percentage").and_then(Value::as_f64).map(f64::round),
    })
}

/// Parses plain output: line 1 text (also the tooltip by default), line 2 tooltip, line 3
/// class.
pub fn parse_plain(out: &str) -> Output {
    let mut o = Output::default();
    for (i, line) in out.trim_end_matches('\n').split('\n').enumerate() {
        match i {
            0 => {
                o.text = line.to_string();
                o.tooltip = Some(line.to_string());
            }
            1 => o.tooltip = Some(line.to_string()),
            2 => o.class.push(line.to_string()),
            _ => break,
        }
    }
    o
}

/// The custom module's options.
#[derive(Debug, Clone)]
pub struct CustomConfig {
    pub exec: Option<String>,
    pub exec_if: Option<String>,
    pub interval: Option<Duration>,
    pub once: bool,
    pub restart_interval: Option<Duration>,
    pub json: bool,
    pub signal: Option<u8>,
    pub exec_on_event: bool,
    pub hide_empty_text: bool,
    pub label: LabelConfig,
    /// `custom-graph/<name>`: the graph's options and the values so far.
    pub graph: Option<(
        crate::graph::GraphConfig,
        std::sync::Arc<crate::graph::History>,
    )>,
}

impl CustomConfig {
    pub fn from_config(c: &Value) -> Self {
        let s = |k: &str| c.get(k).and_then(Value::as_str).map(str::to_owned);
        let secs = |k: &str| {
            c.get(k)
                .and_then(Value::as_f64)
                .filter(|s| s.is_finite() && *s > 0.0)
                .map(|s| Duration::from_secs_f64(s.max(0.05)))
        };
        CustomConfig {
            exec: s("exec").filter(|e| !e.trim().is_empty()),
            exec_if: s("exec-if").filter(|e| !e.trim().is_empty()),
            interval: secs("interval"),
            once: c.get("interval").and_then(Value::as_str) == Some("once"),
            restart_interval: secs("restart-interval"),
            json: c.get("return-type").and_then(Value::as_str) == Some("json"),
            signal: c
                .get("signal")
                .and_then(Value::as_u64)
                .and_then(|n| u8::try_from(n).ok()),
            exec_on_event: c
                .get("exec-on-event")
                .and_then(Value::as_bool)
                .unwrap_or(true),
            hide_empty_text: c
                .get("hide-empty-text")
                .and_then(Value::as_bool)
                .unwrap_or(false),
            label: LabelConfig::from_config(c, "{}", false),
            graph: None,
        }
    }

    /// The same options, drawn as a graph (`custom-graph/<name>`).
    pub fn graph_from_config(c: &Value) -> Self {
        CustomConfig {
            graph: Some((
                crate::graph::GraphConfig::from_config(c),
                Default::default(),
            )),
            ..Self::from_config(c)
        }
    }

    /// waybar's graph value for an output: JSON's `percentage`, or the first line's leading
    /// number (`42` or `42%`) for plain output.
    pub fn graph_value(&self, out: &Output) -> f64 {
        if self.json {
            return out.percentage.unwrap_or(0.0);
        }
        let t = out.text.trim();
        t.strip_suffix('%')
            .unwrap_or(t)
            .trim()
            .parse::<f64>()
            .ok()
            .filter(|v| v.is_finite())
            .unwrap_or(0.0)
    }

    /// A new output arrived: graphs add a point (redraws of the same output don't).
    pub fn arrived(&self, out: &Option<Output>) {
        if let (Some((g, history)), Some(o)) = (&self.graph, out) {
            history.push(self.graph_value(o), g.datapoints);
        }
    }

    /// Renders one output (waybar's `Custom::update`).
    pub fn render(&self, out: &Output, state: &LabelState) -> Content {
        if self.hide_empty_text && out.text.is_empty() {
            return Content::hidden();
        }
        let cfg = &self.label;
        let text = maybe_escape(cfg, &out.text);
        let icon = cfg.icons.get(out.percentage, Some(&out.alt), 100);
        let pct = out.percentage.map(|p| p as i64).unwrap_or(0);
        let args = Args::new()
            .arg("text", text.as_str())
            .arg("alt", out.alt.as_str())
            .arg("icon", icon.as_str())
            .arg("percentage", pct);
        let format = cfg.format(None, None, state.alt);
        let label = format.render(&args);
        if let Some((g, history)) = &self.graph {
            let tooltip = if !cfg.tooltip {
                None
            } else if let Some(f) = cfg.tooltip_format(None) {
                Some(f.render(&args))
            } else {
                out.tooltip.clone()
            };
            return Content {
                visible: true,
                classes: out.class.clone(),
                tooltip: tooltip
                    .filter(|t| !t.is_empty())
                    .map(|text| TooltipContent { text, markup: true }),
                children: vec![crate::graph::widget(&history.values(), g)],
                ..Default::default()
            };
        }
        if label.is_empty() {
            return Content::hidden();
        }
        let tooltip = if !cfg.tooltip {
            None
        } else if let Some(f) = cfg.tooltip_format(None) {
            Some(f.render(&args))
        } else if out.tooltip.as_deref() == Some(out.text.as_str()) {
            Some(label.clone())
        } else {
            out.tooltip.clone()
        };
        let classes = out.class.clone();
        Content {
            text: label,
            markup: true,
            tooltip: tooltip
                .filter(|t| !t.is_empty())
                .map(|text| TooltipContent { text, markup: true }),
            classes,
            bar_classes: vec![],
            visible: true,
            value: out.percentage.map(|p| (p / 100.0).clamp(0.0, 1.0)),
            ..Default::default()
        }
    }

    /// Parses a whole run's stdout (interval / once mode).
    fn parse_run(&self, stdout: &str) -> Option<Output> {
        if self.json {
            let line = stdout.lines().rev().find(|l| !l.trim().is_empty())?;
            match parse_json(line) {
                Ok(o) => Some(o),
                Err(e) => {
                    tracing::warn!("custom module: invalid JSON output ({e}): {line}");
                    None
                }
            }
        } else {
            Some(parse_plain(stdout))
        }
    }
}

/// The module: `custom/<name>`, or `custom-graph/<name>` drawn as a graph.
pub struct Custom {
    graph: bool,
}

pub fn create(_: &Value) -> Box<dyn Module> {
    Box::new(Custom { graph: false })
}

pub fn create_graph(_: &Value) -> Box<dyn Module> {
    Box::new(Custom { graph: true })
}

impl Module for Custom {
    fn run(self: Box<Self>, ctx: Ctx) -> BoxFuture {
        Box::pin(run(ctx, self.graph))
    }
}

fn env(ctx: &Ctx) -> Vec<(&'static str, String)> {
    vec![
        ("NOREN_OUTPUT", ctx.output.name.clone()),
        ("WAYBAR_OUTPUT_NAME", ctx.output.connector.clone()),
    ]
}

async fn run(mut ctx: Ctx, graph: bool) {
    let cfg = if graph {
        CustomConfig::graph_from_config(&ctx.config)
    } else {
        CustomConfig::from_config(&ctx.config)
    };
    let mut state = LabelState::default();
    let mut last: Option<Output> = None;
    let env = env(&ctx);
    let show = |ctx: &Ctx, last: &Option<Output>, state: &LabelState| match last {
        Some(o) => ctx.publish(cfg.render(o, state)),
        None => ctx.publish(Content::hidden()),
    };

    let Some(exec) = cfg.exec.clone() else {
        // Static: `format` with empty text; still reacts to alt toggles and `set`.
        last = Some(Output::default());
        show(&ctx, &last, &state);
        while let Some(c) = ctx.commands.recv().await {
            match c {
                Command::Event { name, .. } if state.handle_event(&cfg.label, &name) => {
                    show(&ctx, &last, &state)
                }
                Command::Set(v) => {
                    last = parse_json(&v.to_string()).ok();
                    cfg.arrived(&last);
                    show(&ctx, &last, &state);
                }
                _ => {}
            }
        }
        return;
    };

    if cfg.interval.is_none() && !cfg.once {
        continuous(ctx, cfg, exec, env).await;
        return;
    }

    let mut ticker = Ticker::new(
        cfg.interval.unwrap_or(Duration::from_secs(3600 * 24 * 365)),
        false,
    );
    // The first tick is immediate: take it, the first run happens right below.
    ticker.tick().await;
    let mut run_now = true;
    loop {
        if run_now {
            last = if let Some(check) = &cfg.exec_if {
                if exec::succeeds(check, &env).await {
                    run_exec(&cfg, &exec, &env).await
                } else {
                    None
                }
            } else {
                run_exec(&cfg, &exec, &env).await
            };
            cfg.arrived(&last);
            show(&ctx, &last, &state);
            run_now = false;
        }
        tokio::select! {
            () = ticker.tick(), if !cfg.once => run_now = true,
            c = ctx.commands.recv() => {
                let Some(c) = c else { return };
                match c {
                    Command::Event {
                        name, ran_command, ..
                    } => {
                        if state.handle_event(&cfg.label, &name) {
                            show(&ctx, &last, &state);
                        }
                        if ran_command && cfg.exec_on_event {
                            run_now = true;
                        }
                    }
                    Command::Signal(n) if Some(n) == cfg.signal => run_now = true,
                    Command::Refresh => run_now = true,
                    Command::Set(v) => {
                        last = parse_json(&v.to_string()).ok();
                        cfg.arrived(&last);
                        show(&ctx, &last, &state);
                    }
                    _ => {}
                }
                if run_now {
                    ticker.reset();
                    ticker.tick().await;
                }
            }
        }
    }
}

/// One run of `exec`: `None` hides the module (failure, empty output).
async fn run_exec(cfg: &CustomConfig, exec: &str, env: &[(&str, String)]) -> Option<Output> {
    match exec::output(exec, env).await {
        Ok((out, true)) if !out.is_empty() => cfg.parse_run(&out),
        Ok((_, true)) => None,
        Ok((_, false)) => {
            tracing::debug!(command = exec, "exited with an error; hiding the module");
            None
        }
        Err(e) => {
            tracing::warn!(command = exec, "couldn't run: {e}");
            None
        }
    }
}

/// Continuous mode: one update per line, restarted with `restart-interval` (and backoff when
/// it keeps dying fast).
async fn continuous(
    mut ctx: Ctx,
    cfg: CustomConfig,
    exec: String,
    env: Vec<(&'static str, String)>,
) {
    let mut state = LabelState::default();
    let mut last: Option<Output> = None;
    let mut quick_exits = 0u32;
    loop {
        if let Some(check) = &cfg.exec_if {
            if !exec::succeeds(check, &env).await {
                ctx.publish(Content::hidden());
                match cfg.restart_interval {
                    Some(d) => {
                        tokio::time::sleep(d).await;
                        continue;
                    }
                    None => return idle(ctx).await,
                }
            }
        }
        let mut c = exec::command(&exec, &env);
        c.stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::null())
            .kill_on_drop(true);
        let mut child = match c.spawn() {
            Ok(ch) => ch,
            Err(e) => {
                tracing::warn!(command = %exec, "couldn't start: {e}");
                return idle(ctx).await;
            }
        };
        let guard = exec::GroupGuard(child.id());
        let started = tokio::time::Instant::now();
        let mut lines = BufReader::new(child.stdout.take().expect("piped")).lines();
        loop {
            tokio::select! {
                line = lines.next_line() => match line {
                    Ok(Some(line)) => {
                        let out = if cfg.json {
                            match parse_json(&line) {
                                Ok(o) => Some(o),
                                Err(e) => {
                                    tracing::warn!(command = %exec, "invalid JSON line ({e}): {line}");
                                    continue;
                                }
                            }
                        } else if line.is_empty() {
                            None
                        } else {
                            Some(parse_plain(&line))
                        };
                        last = out;
                        cfg.arrived(&last);
                        match &last {
                            Some(o) => ctx.publish(cfg.render(o, &state)),
                            None => ctx.publish(Content::hidden()),
                        }
                    }
                    _ => break,
                },
                c = ctx.commands.recv() => match c {
                    None => return,
                    Some(Command::Event { name, .. }) => {
                        if state.handle_event(&cfg.label, &name) {
                            if let Some(o) = &last {
                                ctx.publish(cfg.render(o, &state));
                            }
                        }
                    }
                    Some(Command::Set(v)) => {
                        if let Ok(o) = parse_json(&v.to_string()) {
                            last = Some(o);
                            cfg.arrived(&last);
                            if let Some(o) = &last {
                                ctx.publish(cfg.render(o, &state));
                            }
                        }
                    }
                    Some(_) => {}
                },
            }
        }
        let status = child.wait().await;
        drop(guard);
        let ok = status.as_ref().is_ok_and(|s| s.success());
        tracing::debug!(command = %exec, ?status, "continuous script exited");
        if !ok {
            ctx.publish(Content::hidden());
        }
        let Some(restart) = cfg.restart_interval else {
            return idle(ctx).await;
        };
        // Runaway protection: a script that dies within a second, again and again, backs off.
        quick_exits = if started.elapsed() < Duration::from_secs(1) {
            quick_exits + 1
        } else {
            0
        };
        let backoff =
            restart.max(Duration::from_secs(1) * 2u32.saturating_pow(quick_exits.min(6)) / 2);
        if quick_exits > 3 {
            tracing::warn!(command = %exec, "script keeps exiting; retrying in {backoff:?}");
        }
        tokio::time::sleep(backoff).await;
    }
}

/// Nothing more to run: keep draining commands so the host's sends succeed.
async fn idle(mut ctx: Ctx) {
    while ctx.commands.recv().await.is_some() {}
}

#[cfg(test)]
mod tests {
    #[test]
    fn graphs_take_percentage_or_leading_number() {
        let json = CustomConfig::graph_from_config(
            &serde_json::json!({"return-type": "json", "datapoints": 3}),
        );
        let plain = CustomConfig::graph_from_config(&serde_json::json!({}));
        assert_eq!(
            json.graph_value(&parse_json(r#"{"text": "x", "percentage": 42}"#).unwrap()),
            42.0
        );
        assert_eq!(
            json.graph_value(&parse_json(r#"{"text": "77"}"#).unwrap()),
            0.0,
            "JSON: percentage only"
        );
        assert_eq!(plain.graph_value(&parse_plain("63%\nload")), 63.0);
        assert_eq!(plain.graph_value(&parse_plain("busy")), 0.0);
        for v in [10.0, 20.0, 30.0, 40.0] {
            json.arrived(&Some(Output {
                percentage: Some(v),
                ..Default::default()
            }));
        }
        assert_eq!(json.graph.as_ref().unwrap().1.values(), [20.0, 30.0, 40.0]);
        let c = json.render(&Output::default(), &LabelState::default());
        assert!(c.visible && c.text.is_empty());
        assert!(c.children[0]
            .image
            .as_deref()
            .is_some_and(|i| i.starts_with("svg:<svg")));
    }

    use super::*;
    use serde_json::json;

    #[test]
    fn json_lines() {
        let o = parse_json(r#"{"text": "♪ song", "alt": "playing", "tooltip": "Artist", "class": ["a", "b"], "percentage": 41.6}"#).unwrap();
        assert_eq!(o.text, "♪ song");
        assert_eq!(o.alt, "playing");
        assert_eq!(o.tooltip.as_deref(), Some("Artist"));
        assert_eq!(o.class, ["a", "b"]);
        assert_eq!(o.percentage, Some(42.0));
        let o = parse_json(r#"{"text": 3, "class": "x y"}"#).unwrap();
        assert_eq!(
            (o.text.as_str(), o.class.clone(), o.tooltip),
            ("3", vec!["x".to_string(), "y".to_string()], None)
        );
        assert!(parse_json("not json").is_err());
        assert!(parse_json("[1]").is_err());
    }

    #[test]
    fn plain_lines() {
        let o = parse_plain("text\ntip\nwarn\nignored\n");
        assert_eq!(
            (o.text.as_str(), o.tooltip.as_deref(), o.class.clone()),
            ("text", Some("tip"), vec!["warn".to_string()])
        );
        let o = parse_plain("only\n");
        assert_eq!(o.tooltip.as_deref(), Some("only"));
    }

    #[test]
    fn rendering() {
        let cfg = CustomConfig::from_config(&json!({
            "format": "{icon} {text}", "format-icons": {"playing": "▶", "default": "⏸"},
            "escape": true
        }));
        let st = LabelState::default();
        let c = cfg.render(
            &Output {
                text: "a & b".into(),
                alt: "playing".into(),
                tooltip: Some("a & b".into()),
                ..Default::default()
            },
            &st,
        );
        assert_eq!(c.text, "▶ a &amp; b");
        assert_eq!(
            c.tooltip.unwrap().text,
            "▶ a &amp; b",
            "tooltip == text uses the formatted label"
        );
        assert!(c.classes.is_empty());

        let cfg = CustomConfig::from_config(
            &json!({"tooltip-format": "{alt}: {percentage}%", "hide-empty-text": true}),
        );
        let c = cfg.render(
            &Output {
                text: "x".into(),
                alt: "vol".into(),
                percentage: Some(30.0),
                ..Default::default()
            },
            &st,
        );
        assert_eq!(c.text, "x");
        assert_eq!(c.tooltip.unwrap().text, "vol: 30%");
        assert_eq!(c.value, Some(0.3));
        assert!(!cfg.render(&Output::default(), &st).visible);

        let cfg = CustomConfig::from_config(&json!({"format": "\u{f135}", "on-click": "x"}));
        let c = cfg.render(&Output::default(), &st);
        assert_eq!(c.text, "\u{f135}");
        assert!(c.visible, "a static icon shows");
        let cfg = CustomConfig::from_config(&json!({"tooltip": false}));
        assert!(cfg
            .render(
                &Output {
                    text: "t".into(),
                    tooltip: Some("t".into()),
                    ..Default::default()
                },
                &st
            )
            .tooltip
            .is_none());
    }

    #[test]
    fn modes() {
        let c = CustomConfig::from_config(&json!({"exec": "x", "interval": "once"}));
        assert!(c.once && c.interval.is_none());
        let c = CustomConfig::from_config(
            &json!({"exec": "x", "interval": 5, "signal": 8, "exec-on-event": false}),
        );
        assert_eq!(c.interval, Some(Duration::from_secs(5)));
        assert_eq!(c.signal, Some(8));
        assert!(!c.exec_on_event);
        let c = CustomConfig::from_config(&json!({"exec": " ", "return-type": "json"}));
        assert!(c.exec.is_none() && c.json);
    }
}
