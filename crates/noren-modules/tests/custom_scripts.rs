//! The custom-module compatibility corpus (NORE-387): 20 scripts in the styles waybar users
//! write (plain, JSON, continuous, gated, per-output), each run through the real module and
//! supervisor, checking what the bar would show.
#![cfg(feature = "scripting")]

use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use noren_modules::runtime::{supervise, Content, InstanceId, OutputInfo, Publisher, Sink};
use serde_json::{json, Value};
use tokio::sync::mpsc;

#[derive(Default)]
struct Collect(Mutex<Vec<Content>>);
impl Sink for Collect {
    fn publish(&self, _: InstanceId, content: Content) {
        self.0.lock().unwrap().push(content);
    }
}

fn script(name: &str) -> String {
    let p: PathBuf = [env!("CARGO_MANIFEST_DIR"), "tests", "scripts", name]
        .iter()
        .collect();
    format!("sh '{}'", p.display())
}

/// Runs the module until `done` holds for the latest content (or 5 s pass) and returns it.
async fn run(config: Value, done: impl Fn(&Content) -> bool) -> Content {
    let sink = Arc::new(Collect::default());
    let (tx, rx) = mpsc::unbounded_channel();
    let task = tokio::spawn(supervise(
        "custom/test".into(),
        config,
        OutputInfo {
            name: "Built-in Retina Display".into(),
            connector: "eDP-1".into(),
            ..Default::default()
        },
        Publisher::new(1, sink.clone()),
        noren_modules::custom::create,
        rx,
    ));
    let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
    let last = loop {
        let last = sink.0.lock().unwrap().last().cloned();
        if let Some(c) = &last {
            if done(c) || tokio::time::Instant::now() > deadline {
                break last.unwrap();
            }
        } else if tokio::time::Instant::now() > deadline {
            panic!("no output");
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    };
    drop(tx);
    task.abort();
    last
}

/// A script, its module config, when to stop waiting, and what to check.
type Case = (
    &'static str,
    Value,
    Box<dyn Fn(&Content) -> bool + Send>,
    Box<dyn Fn(&Content) + Send>,
);

fn any(_: &Content) -> bool {
    true
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn corpus() {
    let cases: Vec<Case> = vec![
        (
            "01-plain.sh",
            json!({"interval": 30}),
            Box::new(any),
            Box::new(|c: &Content| {
                assert_eq!(c.text, "hello");
                assert_eq!(c.tooltip.as_ref().unwrap().text, "hello");
            }),
        ),
        (
            "02-plain-three-lines.sh",
            json!({"interval": 30}),
            Box::new(any),
            Box::new(|c: &Content| {
                assert_eq!(c.text, "text");
                assert_eq!(c.tooltip.as_ref().unwrap().text, "tip");
                assert!(c.classes.contains(&"warn".to_string()));
            }),
        ),
        (
            "03-json.sh",
            json!({"interval": 30, "return-type": "json", "format": "{} !"}),
            Box::new(any),
            Box::new(|c: &Content| {
                assert_eq!(c.text, "42 !");
                assert_eq!(c.tooltip.as_ref().unwrap().text, "answer");
                assert!(c.classes.contains(&"ok".to_string()));
            }),
        ),
        (
            "04-json-percentage.sh",
            json!({"interval": 30, "return-type": "json", "format": "{icon} {percentage}%", "format-icons": ["low", "mid", "high"]}),
            Box::new(any),
            Box::new(|c: &Content| {
                assert_eq!(c.text, "high 70%");
                assert_eq!(c.value, Some(0.7));
            }),
        ),
        (
            "05-media.sh",
            json!({"interval": 30, "return-type": "json", "format": "{icon} {}", "format-icons": {"playing": "▶", "paused": "⏸"}, "max-length": 40}),
            Box::new(any),
            Box::new(|c: &Content| {
                assert_eq!(c.text, "▶ Song - Artist");
                assert!(c.classes.contains(&"playing".to_string()));
            }),
        ),
        (
            "06-json-class-array.sh",
            json!({"interval": 30, "return-type": "json"}),
            Box::new(any),
            Box::new(|c: &Content| {
                assert!(c.classes.starts_with(&["a".to_string(), "b".to_string()]));
            }),
        ),
        (
            "07-escape.sh",
            json!({"interval": 30, "escape": true}),
            Box::new(any),
            Box::new(|c: &Content| {
                assert_eq!(c.text, "Tom &amp; Jerry &lt;3");
            }),
        ),
        (
            "08-exit-nonzero.sh",
            json!({"interval": 30}),
            Box::new(any),
            Box::new(|c: &Content| {
                assert!(!c.visible);
            }),
        ),
        (
            "09-empty.sh",
            json!({"interval": 30}),
            Box::new(any),
            Box::new(|c: &Content| {
                assert!(!c.visible);
            }),
        ),
        (
            "10-gated.sh",
            json!({"interval": 30, "exec-if": "false"}),
            Box::new(any),
            Box::new(|c: &Content| {
                assert!(!c.visible, "exec-if failed");
            }),
        ),
        (
            "10-gated.sh",
            json!({"interval": 30, "exec-if": "true"}),
            Box::new(any),
            Box::new(|c: &Content| {
                assert_eq!(c.text, "gated");
            }),
        ),
        (
            "11-once.sh",
            json!({"interval": "once"}),
            Box::new(any),
            Box::new(|c: &Content| {
                assert_eq!(c.text, "42");
            }),
        ),
        (
            "12-output-env.sh",
            json!({"interval": 30}),
            Box::new(any),
            Box::new(|c: &Content| {
                assert_eq!(c.text, "on eDP-1");
            }),
        ),
        (
            "13-continuous.sh",
            json!({}),
            Box::new(|c: &Content| c.text == "second"),
            Box::new(|c: &Content| {
                assert_eq!(c.text, "second");
            }),
        ),
        (
            "14-continuous-json.sh",
            json!({"return-type": "json"}),
            Box::new(|c: &Content| c.text == "tick 3"),
            Box::new(|c: &Content| {
                assert_eq!(c.text, "tick 3");
            }),
        ),
        (
            "15-hide-empty-text.sh",
            json!({"interval": 30, "return-type": "json", "hide-empty-text": true, "format": "{icon}", "format-icons": "x"}),
            Box::new(any),
            Box::new(|c: &Content| {
                assert!(!c.visible);
            }),
        ),
        (
            "16-emoji.sh",
            json!({"interval": 30, "max-length": 5}),
            Box::new(any),
            Box::new(|c: &Content| {
                assert_eq!(c.text, "🔋 85% · état");
            }),
        ),
        (
            "17-swaync.sh",
            json!({"interval": 30, "return-type": "json", "format": "{icon}", "format-icons": {"notification": "N", "none": "-"}}),
            Box::new(any),
            Box::new(|c: &Content| {
                assert_eq!(c.text, "N");
                assert!(c.visible);
                assert!(c.tooltip.is_none(), "an empty tooltip is no tooltip");
            }),
        ),
        (
            "18-pango.sh",
            json!({"interval": 30}),
            Box::new(any),
            Box::new(|c: &Content| {
                assert_eq!(c.text, "<span color=\"#fab387\">☀ 21°C</span>");
                assert!(c.markup);
            }),
        ),
        (
            "19-tooltip-format.sh",
            json!({"interval": 30, "return-type": "json", "tooltip-format": "{alt} at {percentage}%"}),
            Box::new(any),
            Box::new(|c: &Content| {
                assert_eq!(c.tooltip.as_ref().unwrap().text, "busy at 93%");
            }),
        ),
        (
            "20-updates-script.sh",
            json!({"interval": 30, "return-type": "json", "format": " {}"}),
            Box::new(any),
            Box::new(|c: &Content| {
                assert_eq!(c.text, " 3");
                assert_eq!(
                    c.tooltip.as_ref().unwrap().text,
                    "vim 9.1\ngit 2.47\nrust 1.91"
                );
                assert!(c.classes.contains(&"has-updates".to_string()));
            }),
        ),
    ];
    assert!(cases.len() >= 20);
    for (name, mut config, done, check) in cases {
        config["exec"] = json!(script(name));
        let c = run(config, done).await;
        eprintln!("{name}: {:?}", c.text);
        check(&c);
    }
}

/// `noren msg signal N` re-runs a signal-bound script; clicks re-run it too.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn signals_and_events_rerun() {
    use noren_modules::runtime::Command;
    let dir = std::env::temp_dir().join(format!("noren-signal-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let counter = dir.join("n");
    std::fs::write(&counter, "0").unwrap();
    let exec = format!(
        "n=$(cat '{0}'); n=$((n+1)); echo $n > '{0}'; echo run $n",
        counter.display()
    );
    let sink = Arc::new(Collect::default());
    let (tx, rx) = mpsc::unbounded_channel();
    let task = tokio::spawn(supervise(
        "custom/sig".into(),
        json!({"exec": exec, "interval": 3600, "signal": 8}),
        OutputInfo::default(),
        Publisher::new(1, sink.clone()),
        noren_modules::custom::create,
        rx,
    ));
    let wait_for = |want: &'static str| {
        let sink = sink.clone();
        async move {
            for _ in 0..200 {
                if sink
                    .0
                    .lock()
                    .unwrap()
                    .last()
                    .is_some_and(|c| c.text == want)
                {
                    return;
                }
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
            panic!("never showed {want:?}: {:?}", sink.0.lock().unwrap().last());
        }
    };
    wait_for("run 1").await;
    tx.send(Command::Signal(9)).unwrap();
    tx.send(Command::Signal(8)).unwrap();
    wait_for("run 2").await;
    tx.send(Command::Event {
        name: "on-click".into(),
        ran_command: true,
        target: None,
    })
    .unwrap();
    wait_for("run 3").await;
    tx.send(Command::Event {
        name: "on-click".into(),
        ran_command: false,
        target: None,
    })
    .unwrap();
    tx.send(Command::Set(json!({"text": "pushed"}))).unwrap();
    wait_for("pushed").await;
    task.abort();
    let _ = std::fs::remove_dir_all(&dir);
}
