//! noren's exclusive zones against a fake makiwm (NORE-432, NORE-433): it starts after noren,
//! takes zones per connection the way makiwm 0.4.12 does (and forgets them when the
//! connection closes), restarts, and an older makiwm that doesn't know the request.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use noren_modules::niri::{self, ZoneClaim};
use serde_json::{json, Value};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::net::UnixListener;
use tokio::sync::watch;

fn socket(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("noren-zone-{}-{name}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let p = dir.join("niri.sock");
    let _ = std::fs::remove_file(&p);
    p
}

/// Zones by connection, then output: what makiwm would be holding.
type Held = Arc<Mutex<HashMap<u64, HashMap<String, f64>>>>;

/// A fake makiwm with one output, `Built-in Retina Display` at (0, 0, 1800, 1169). With
/// `supports_zones: false` it answers like makiwm 0.4.11.
fn fake_makiwm(path: &Path, held: Held, supports_zones: bool) -> tokio::task::JoinHandle<()> {
    let _ = std::fs::remove_file(path);
    let listener = UnixListener::bind(path).unwrap();
    tokio::spawn(async move {
        let mut next = 0;
        let mut conns = tokio::task::JoinSet::new();
        loop {
            let (s, _) = listener.accept().await.unwrap();
            next += 1;
            let (client, held) = (next, held.clone());
            conns.spawn(async move {
                let (r, mut w) = s.into_split();
                let mut lines = BufReader::new(r).lines();
                while let Ok(Some(line)) = lines.next_line().await {
                    let req: Value = serde_json::from_str(&line).unwrap();
                    let reply = if req == json!("Outputs") {
                        json!({"Ok": {"Outputs": {"Built-in Retina Display": {
                            "name": "Built-in Retina Display", "model": "Built-in Retina Display",
                            "logical": {"x": 0, "y": 0, "width": 1800, "height": 1169}}}}})
                    } else if let Some(z) = req.get("SetExclusiveZone") {
                        if supports_zones {
                            let output = z["output"].as_str().unwrap().to_string();
                            let top = z.get("top").and_then(Value::as_f64).unwrap_or(0.0);
                            let mut held = held.lock().unwrap();
                            let mine = held.entry(client).or_default();
                            if top > 0.0 {
                                mine.insert(output, top);
                            } else {
                                mine.remove(&output);
                            }
                            json!({"Ok": "Handled"})
                        } else {
                            json!({"Err": "invalid request: unknown variant `SetExclusiveZone`, expected one of `Version`, `Outputs`"})
                        }
                    } else {
                        json!({"Err": "unexpected"})
                    };
                    w.write_all(format!("{reply}\n").as_bytes()).await.unwrap();
                }
                // The connection closed: makiwm drops what it held.
                held.lock().unwrap().remove(&client);
            });
        }
    })
}

/// The top zone makiwm holds on the built-in display, across connections.
fn top(held: &Held) -> Option<f64> {
    held.lock()
        .unwrap()
        .values()
        .filter_map(|m| m.get("Built-in Retina Display").copied())
        .reduce(f64::max)
}

async fn wait_for(held: &Held, what: &str, want: Option<f64>) {
    tokio::time::timeout(Duration::from_secs(10), async {
        while top(held) != want {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    })
    .await
    .unwrap_or_else(|_| panic!("timed out waiting for {what}: {:?}", top(held)));
}

fn claim(top: f64) -> Vec<ZoneClaim> {
    vec![ZoneClaim {
        display: "Built-in Retina Display".into(),
        frame: (0.0, 0.0, 1800.0, 1169.0),
        top,
        ..Default::default()
    }]
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn zones_follow_the_bar_and_survive_makiwm_restarts() {
    let path = socket("restart");
    let held: Held = Arc::default();
    let (tx, rx) = watch::channel(claim(46.0));

    // noren first, makiwm later (login items start in any order).
    let task = tokio::spawn(niri::hold_exclusive_zones_at(Some(path.clone()), rx));
    tokio::time::sleep(Duration::from_millis(300)).await;
    let server = fake_makiwm(&path, held.clone(), true);
    wait_for(&held, "the first zone", Some(46.0)).await;

    // The bar changes height.
    tx.send(claim(62.0)).unwrap();
    wait_for(&held, "the new height", Some(62.0)).await;

    // makiwm restarts: its zones are gone until noren reconnects and sends them again.
    server.abort();
    let _ = server.await;
    held.lock().unwrap().clear();
    let server = fake_makiwm(&path, held.clone(), true);
    wait_for(&held, "zones after the restart", Some(62.0)).await;

    // The bar stops reserving (hidden, overlay): the zone is dropped, not left behind.
    tx.send(vec![]).unwrap();
    wait_for(&held, "the zone dropped", None).await;

    // noren quits: the task ends and its connection closes.
    tx.send(claim(46.0)).unwrap();
    wait_for(&held, "the zone again", Some(46.0)).await;
    drop(tx);
    tokio::time::timeout(Duration::from_secs(5), task)
        .await
        .expect("the zone task stops with noren")
        .unwrap();
    wait_for(&held, "the zone released on exit", None).await;
    server.abort();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_older_makiwm_is_left_alone() {
    let path = socket("old");
    let held: Held = Arc::default();
    let server = fake_makiwm(&path, held.clone(), false);
    let (tx, rx) = watch::channel(claim(46.0));
    let task = tokio::spawn(niri::hold_exclusive_zones_at(Some(path.clone()), rx));
    tokio::time::sleep(Duration::from_millis(300)).await;
    // Changes don't error or loop; nothing is held.
    tx.send(claim(62.0)).unwrap();
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert_eq!(top(&held), None);
    assert!(!task.is_finished());
    drop(tx);
    tokio::time::timeout(Duration::from_secs(5), task)
        .await
        .expect("the zone task stops with noren")
        .unwrap();
    server.abort();
}

#[test]
fn requests_map_displays_to_outputs() {
    let outputs = niri::parse_outputs(&json!({"Outputs": {
        "Built-in Retina Display": {"name": "Built-in Retina Display", "model": "Built-in Retina Display",
            "logical": {"x": 0, "y": 0, "width": 1800, "height": 1169}},
        "DELL U2720Q": {"name": "DELL U2720Q", "model": "DELL U2720Q",
            "logical": {"x": 1800, "y": -200, "width": 2560, "height": 1440}}}}));
    // Matched by frame even when noren's display name differs; unknown displays are skipped.
    let claims = vec![
        ZoneClaim {
            display: "Color LCD".into(),
            frame: (0.0, 0.0, 1800.0, 1169.0),
            top: 46.0,
            ..Default::default()
        },
        ZoneClaim {
            display: "Projector".into(),
            frame: (9000.0, 0.0, 800.0, 600.0),
            top: 30.0,
            ..Default::default()
        },
    ];
    let (reqs, now) = niri::zone_requests(&claims, &outputs, &["DELL U2720Q".to_string()]);
    assert_eq!(now, vec!["Built-in Retina Display".to_string()]);
    assert_eq!(
        reqs,
        vec![
            json!({"SetExclusiveZone": {"output": "Built-in Retina Display",
                "top": 46.0, "right": 0.0, "bottom": 0.0, "left": 0.0}}),
            // Claimed before, not now: dropped.
            json!({"SetExclusiveZone": {"output": "DELL U2720Q"}}),
        ]
    );
}
