//! Runs module instances on the worker runtime and brings their output to the main thread
//! (NORE-212, ADR-003).
//!
//! - Instances are keyed by (config name, module config, output if per-output): every bar
//!   showing the same shared module (one clock config on three displays) binds to one task, and
//!   a reload keeps the tasks whose key didn't change (NORE-210).
//! - Output is coalesced per instance: a module that publishes ten times between two main-loop
//!   turns costs one apply. The main thread is woken with one block on the main dispatch queue
//!   per batch.

use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use noren_modules::runtime::{
    supervise, Command, Content, InstanceId, Instancing, OutputInfo, Publisher, Registration, Sink,
};
use serde_json::Value;
use tokio::sync::mpsc;

/// Collects the latest content per instance until the main thread takes it.
#[derive(Default)]
pub struct MainSink {
    pending: Mutex<HashMap<InstanceId, Content>>,
    scheduled: AtomicBool,
    /// When each instance published, over the last minute (NORE-468).
    history: Mutex<HashMap<InstanceId, std::collections::VecDeque<std::time::Instant>>>,
}

impl MainSink {
    /// Updates `id` published in the last minute.
    pub fn updates_per_minute(&self, id: InstanceId) -> u32 {
        let mut h = self.history.lock().unwrap_or_else(|e| e.into_inner());
        let Some(q) = h.get_mut(&id) else { return 0 };
        let cutoff = std::time::Instant::now() - std::time::Duration::from_secs(60);
        while q.front().is_some_and(|t| *t < cutoff) {
            q.pop_front();
        }
        q.len() as u32
    }

    /// Takes everything published since the last call.
    pub fn take(&self) -> HashMap<InstanceId, Content> {
        self.scheduled.store(false, Ordering::SeqCst);
        std::mem::take(&mut *self.pending.lock().unwrap_or_else(|e| e.into_inner()))
    }
}

impl Sink for MainSink {
    fn publish(&self, id: InstanceId, content: Content) {
        {
            let mut h = self.history.lock().unwrap_or_else(|e| e.into_inner());
            let q = h.entry(id).or_default();
            q.push_back(std::time::Instant::now());
            // Bounded: a runaway module can't grow this past one minute at 100 Hz.
            while q.len() > 6000 {
                q.pop_front();
            }
        }
        self.pending
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(id, content);
        if !self.scheduled.swap(true, Ordering::SeqCst) {
            schedule_drain();
        }
    }
}

/// Wakes the main thread to apply pending output. If the app is busy (a re-entrant AppKit
/// callback), tries again on the next turn.
fn schedule_drain() {
    noren_macos::on_main(|_| {
        if !crate::bars::with_app(|app| app.apply_updates()) {
            schedule_drain();
        }
    });
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
struct Key {
    name: String,
    config: String,
    output: Option<String>,
}

struct Instance {
    id: InstanceId,
    tx: mpsc::UnboundedSender<Command>,
    /// The latest output, for bars created after it was published.
    last: Option<Content>,
}

/// One module a bar wants running.
pub struct Want<'a> {
    pub name: &'a str,
    pub config: &'a Value,
    pub output: &'a OutputInfo,
    pub registration: &'static Registration,
}

pub struct Host {
    rt: tokio::runtime::Runtime,
    pub sink: Arc<MainSink>,
    next_id: InstanceId,
    instances: HashMap<Key, Instance>,
}

impl Host {
    pub fn new() -> std::io::Result<Host> {
        let rt = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .thread_name("noren-worker")
            .enable_all()
            .build()?;
        Ok(Host {
            rt,
            sink: Arc::new(MainSink::default()),
            next_id: 1,
            instances: HashMap::new(),
        })
    }

    pub fn handle(&self) -> tokio::runtime::Handle {
        self.rt.handle().clone()
    }

    /// Makes the running instances exactly `wanted`, reusing unchanged ones. Returns the
    /// instance for each want, in order.
    pub fn sync(&mut self, wanted: &[Want]) -> Vec<InstanceId> {
        let mut ids = Vec::with_capacity(wanted.len());
        let mut keep = HashSet::new();
        for w in wanted {
            let key = Key {
                name: w.name.to_string(),
                config: w.config.to_string(),
                output: (w.registration.instancing == Instancing::PerOutput)
                    .then(|| w.output.connector.clone()),
            };
            let id = match self.instances.get(&key) {
                Some(i) => i.id,
                None => {
                    let id = self.next_id;
                    self.next_id += 1;
                    let (tx, rx) = mpsc::unbounded_channel();
                    let publisher = Publisher::new(id, self.sink.clone());
                    let _guard = self.rt.enter();
                    self.rt.spawn(supervise(
                        w.name.to_string(),
                        w.config.clone(),
                        w.output.clone(),
                        publisher,
                        w.registration.factory,
                        rx,
                    ));
                    tracing::debug!(module = w.name, id, "started");
                    self.instances
                        .insert(key.clone(), Instance { id, tx, last: None });
                    id
                }
            };
            keep.insert(key);
            ids.push(id);
        }
        // Dropping an instance's sender stops its supervisor, which aborts the module task
        // (and its scripts' process groups).
        self.instances.retain(|k, i| {
            let kept = keep.contains(k);
            if !kept {
                tracing::debug!(module = k.name, id = i.id, "stopped");
            }
            kept
        });
        ids
    }

    /// Records output the main thread applied, so a new bar can show it right away.
    pub fn remember(&mut self, id: InstanceId, content: &Content) {
        if let Some(i) = self.instances.values_mut().find(|i| i.id == id) {
            i.last = Some(content.clone());
        }
    }

    pub fn last(&self, id: InstanceId) -> Option<&Content> {
        self.instances
            .values()
            .find(|i| i.id == id)
            .and_then(|i| i.last.as_ref())
    }

    /// Sends a command to one instance.
    pub fn send(&self, id: InstanceId, cmd: Command) {
        if let Some(i) = self.instances.values().find(|i| i.id == id) {
            let _ = i.tx.send(cmd);
        }
    }

    /// Sends a command to every instance (signals, refresh after wake).
    pub fn broadcast(&self, cmd: &Command) {
        for i in self.instances.values() {
            let _ = i.tx.send(cmd.clone());
        }
    }

    /// The instances running, by config name (for `noren msg list`).
    pub fn running(&self) -> Vec<(InstanceId, String)> {
        let mut v: Vec<_> = self
            .instances
            .iter()
            .map(|(k, i)| (i.id, k.name.clone()))
            .collect();
        v.sort();
        v
    }
}
