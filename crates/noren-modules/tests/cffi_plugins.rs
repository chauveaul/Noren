//! Native plugins end to end (NORE-406/410): the C example from `noren-plugin` and the Rust
//! one, built for real and run through the `cffi/<name>` module and supervisor.
#![cfg(feature = "scripting")]

use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use noren_modules::runtime::{
    supervise, Command, Content, InstanceId, OutputInfo, Publisher, Sink,
};
use serde_json::{json, Value};
use tokio::sync::mpsc;

#[derive(Default)]
struct Collect(Mutex<Vec<Content>>);
impl Sink for Collect {
    fn publish(&self, _: InstanceId, content: Content) {
        self.0.lock().unwrap().push(content);
    }
}

fn plugin_dir() -> PathBuf {
    [env!("CARGO_MANIFEST_DIR"), "..", "noren-plugin"]
        .iter()
        .collect()
}

/// Compiles examples/hello.c into a dylib in a temp dir; `None` without clang.
fn build_c_example() -> Option<PathBuf> {
    let dir = std::env::temp_dir().join(format!("noren-cffi-test-{}", std::process::id()));
    std::fs::create_dir_all(&dir).ok()?;
    let out = dir.join("libhello_c.dylib");
    let ok = std::process::Command::new("xcrun")
        .args(["clang", "-dynamiclib", "-I"])
        .arg(plugin_dir().join("include"))
        .arg(plugin_dir().join("examples/hello.c"))
        .arg("-o")
        .arg(&out)
        .status()
        .map(|s| s.success())
        .unwrap_or(false);
    ok.then_some(out)
}

async fn wait(sink: &Collect, done: impl Fn(&Content) -> bool) -> Content {
    let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
    loop {
        let last = sink.0.lock().unwrap().last().cloned();
        if let Some(c) = last {
            if done(&c) || tokio::time::Instant::now() > deadline {
                return c;
            }
        } else if tokio::time::Instant::now() > deadline {
            panic!("no output");
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

fn start(
    config: Value,
) -> (
    Arc<Collect>,
    mpsc::UnboundedSender<Command>,
    tokio::task::JoinHandle<()>,
) {
    let sink = Arc::new(Collect::default());
    let (tx, rx) = mpsc::unbounded_channel();
    let task = tokio::spawn(supervise(
        "cffi/hello".into(),
        config,
        OutputInfo::default(),
        Publisher::new(1, sink.clone()),
        noren_modules::cffi::create,
        rx,
    ));
    (sink, tx, task)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn c_plugin_updates_and_actions() {
    let Some(lib) = build_c_example() else {
        eprintln!("no clang: skipped");
        return;
    };
    let (sink, tx, task) = start(json!({
        "module_path": lib.to_str().unwrap(),
        "greeting": "hi",
        "format": "[{}]"
    }));
    let c = wait(&sink, |c| c.text.starts_with("[hi 1/")).await;
    assert_eq!(c.text, "[hi 1/0]");
    assert_eq!(c.classes, ["idle"]);
    assert_eq!(c.tooltip.unwrap().text, "updates/clicks");
    tx.send(Command::Action("bump".into())).unwrap();
    let c = wait(&sink, |c| c.text.contains("/1")).await;
    assert_eq!(c.text, "[hi 2/1]");
    assert_eq!(c.classes, ["clicked"]);
    drop(tx);
    task.abort();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn rust_plugin_and_bad_paths() {
    // The Rust example, if it's been built (`cargo build -p noren-plugin --example hello`).
    let target: PathBuf = [
        env!("CARGO_MANIFEST_DIR"),
        "..",
        "..",
        "target",
        "debug",
        "examples",
        "libhello.dylib",
    ]
    .iter()
    .collect();
    if target.exists() {
        let (sink, tx, task) =
            start(json!({"module_path": target.to_str().unwrap(), "prefix": "up"}));
        let c = wait(&sink, |c| c.text.starts_with("up ")).await;
        assert!(c.text.ends_with('s'), "{}", c.text);
        tx.send(Command::Action("bump".into())).unwrap();
        let c = wait(&sink, |c| c.classes.contains(&"bumped".to_string())).await;
        assert_eq!(c.tooltip.unwrap().text, "bumped 1 times");
        drop(tx);
        task.abort();
    }
    // A missing library hides the module instead of failing the bar.
    let (sink, tx, task) = start(json!({"module_path": "/nonexistent/libnope.dylib"}));
    let c = wait(&sink, |c| !c.visible).await;
    assert!(!c.visible);
    drop(tx);
    task.abort();
}
