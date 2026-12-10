//! A Rust noren plugin: shows the seconds since it loaded, refreshed by a timer thread, and
//! counts `bump` actions.
//!   cargo build -p noren-plugin --example hello   → target/debug/examples/libhello.dylib
//!   "cffi/hello": {"module_path": "…/libhello.dylib", "prefix": "up", "actions": {"on-click": "bump"}}

use std::time::{Duration, Instant};

use noren_plugin::{Content, Host, Plugin};

struct Hello {
    host: Host,
    prefix: String,
    started: Instant,
    bumps: u32,
}

impl Plugin for Hello {
    fn init(host: Host, config: &serde_json::Map<String, serde_json::Value>) -> Option<Self> {
        // A background timer: queue_update is thread-safe.
        std::thread::spawn(move || loop {
            std::thread::sleep(Duration::from_secs(1));
            host.queue_update();
        });
        Some(Hello {
            host,
            prefix: config
                .get("prefix")
                .and_then(|v| v.as_str())
                .unwrap_or("up")
                .to_string(),
            started: Instant::now(),
            bumps: 0,
        })
    }

    fn update(&mut self) {
        self.host.set(&Content {
            text: format!("{} {}s", self.prefix, self.started.elapsed().as_secs()),
            tooltip: Some(format!("bumped {} times", self.bumps)),
            class: if self.bumps > 0 {
                vec!["bumped".into()]
            } else {
                vec![]
            },
            ..Default::default()
        });
    }

    fn action(&mut self, name: &str) {
        if name == "bump" {
            self.bumps += 1;
            self.host.queue_update();
        }
    }
}

noren_plugin::export!(Hello);
