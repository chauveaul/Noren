//! The module runtime (NORE-212, ADR-003): what a module is, what it publishes, the commands it
//! receives, and the supervisor that runs it.
//!
//! Each module instance is a tokio task on the worker runtime. It owns its state, publishes
//! [`Content`] through a [`Publisher`] (the host coalesces per instance and applies on the main
//! thread), and receives [`Command`]s (clicks, scrolls, signals, IPC) on a channel. A task that
//! panics is restarted with backoff and shows nothing in the meantime (NORE-217).

use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;
use std::time::Duration;

use serde_json::Value;
use tokio::sync::mpsc;

/// Identifies one running module instance to the host.
pub type InstanceId = u64;

/// A tooltip: Pango markup unless `markup` is false.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct TooltipContent {
    pub text: String,
    pub markup: bool,
}

/// What a module shows. The host applies it to every bar slot bound to the instance.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Content {
    /// The label text: Pango markup unless `markup` is false.
    pub text: String,
    pub markup: bool,
    /// `None`: no tooltip.
    pub tooltip: Option<TooltipContent>,
    /// Classes on the module's node, besides `module` and its `#instance` class: states
    /// (`warning`), status (`charging`), a custom module's `class`.
    pub classes: Vec<String>,
    /// Classes on `window#waybar` (`battery-critical`).
    pub bar_classes: Vec<String>,
    /// waybar hides a module whose format renders empty.
    pub visible: bool,
    /// A slider's position in 0..=1, for scale widgets.
    pub value: Option<f64>,
    /// Box modules (workspaces, tray): the widgets inside the module's box, in order. The
    /// label fields above are unused for them.
    pub children: Vec<Widget>,
}

/// One GTK widget inside a box module: `button`, `label`, `image` or `box`.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Widget {
    /// The CSS node name: `button`, `label`, `image`, `box`.
    pub tag: &'static str,
    /// The CSS id (`niri-workspace-1`).
    pub id: Option<String>,
    pub classes: Vec<String>,
    /// A label's text, Pango markup unless `markup` is false.
    pub text: String,
    pub markup: bool,
    /// An image's source: `app:<bundle id>`, `sf:<symbol>` or a file path; `#template`
    /// at the end tints it with the CSS `color`.
    pub image: Option<String>,
    /// An image's size in points (GTK `icon-size`).
    pub image_size: Option<f32>,
    /// An image's width / height (1 when unset: square).
    pub image_aspect: Option<f32>,
    /// A label's `min-length` / `max-length` in characters (ellipsized past the maximum).
    pub min_length: Option<usize>,
    pub max_length: Option<usize>,
    /// Hidden widgets take no space (GTK `hide()`).
    pub hidden: bool,
    /// ➕ May be dropped when the bar runs out of room, before whole modules are (tray icons).
    pub droppable: bool,
    pub tooltip: Option<TooltipContent>,
    /// Identifies the widget in [`Command::Event`]'s `target` when it's clicked.
    pub key: Option<String>,
    pub children: Vec<Widget>,
}

impl Widget {
    /// A widget with this CSS node name.
    pub fn new(tag: &'static str) -> Self {
        Widget {
            tag,
            ..Default::default()
        }
    }

    /// A markup label.
    pub fn label(text: impl Into<String>, markup: bool) -> Self {
        Widget {
            tag: "label",
            text: text.into(),
            markup,
            ..Default::default()
        }
    }

    /// An image of `size` points.
    pub fn image(source: impl Into<String>, size: f32) -> Self {
        Widget {
            tag: "image",
            image: Some(source.into()),
            image_size: Some(size),
            ..Default::default()
        }
    }

    /// An image `aspect` times wider than tall.
    pub fn aspect(mut self, aspect: f32) -> Self {
        self.image_aspect = Some(aspect);
        self
    }

    pub fn id(mut self, id: impl Into<String>) -> Self {
        self.id = Some(id.into());
        self
    }

    pub fn class(mut self, class: impl Into<String>) -> Self {
        self.classes.push(class.into());
        self
    }

    /// Adds `class` if `on`.
    pub fn class_if(self, class: &str, on: bool) -> Self {
        if on {
            self.class(class)
        } else {
            self
        }
    }

    pub fn key(mut self, key: impl Into<String>) -> Self {
        self.key = Some(key.into());
        self
    }

    pub fn tooltip(mut self, text: impl Into<String>, markup: bool) -> Self {
        self.tooltip = Some(TooltipContent {
            text: text.into(),
            markup,
        });
        self
    }

    pub fn child(mut self, w: Widget) -> Self {
        self.children.push(w);
        self
    }

    pub fn hidden(mut self, hidden: bool) -> Self {
        self.hidden = hidden;
        self
    }

    /// See [`Widget::droppable`].
    pub fn droppable(mut self) -> Self {
        self.droppable = true;
        self
    }
}

impl Content {
    /// A visible markup label.
    pub fn markup(text: impl Into<String>) -> Self {
        Content {
            text: text.into(),
            markup: true,
            visible: true,
            ..Default::default()
        }
    }

    /// A hidden module.
    pub fn hidden() -> Self {
        Content::default()
    }
}

/// A scroll step after accumulation (NORE-239).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ScrollDir {
    Up,
    Down,
    Left,
    Right,
}

impl ScrollDir {
    /// waybar's event name: `on-scroll-up`, …
    pub fn event(self) -> &'static str {
        match self {
            ScrollDir::Up => "on-scroll-up",
            ScrollDir::Down => "on-scroll-down",
            ScrollDir::Left => "on-scroll-left",
            ScrollDir::Right => "on-scroll-right",
        }
    }
}

/// Something the host tells a module.
#[derive(Debug, Clone, PartialEq)]
pub enum Command {
    /// A pointer event, by waybar event name (`on-click-right`, `on-double-click`,
    /// `on-click-release`, `on-scroll-up`). `ran_command` says whether the host ran the
    /// module's configured command for it (custom modules then re-run `exec`, as
    /// `exec-on-event` asks).
    Event {
        name: String,
        ran_command: bool,
        /// The [`Widget::key`] of the innermost keyed widget under the pointer, for box
        /// modules (which workspace button was clicked).
        target: Option<String>,
    },
    /// An internal action from the `actions` map (`"actions": {"on-click-right": "mode"}`).
    Action(String),
    /// `noren msg signal N` (waybar: `SIGRTMIN+N`).
    Signal(u8),
    /// Re-read now: after waking from sleep, or `noren msg update`.
    Refresh,
    /// `noren msg set <module> <json>`: push new output to a custom module.
    Set(Value),
    /// A slider was dragged or scrolled to this position (0..=1).
    SetValue(f64),
}

/// The display a module instance runs for (waybar: the bar's output).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct OutputInfo {
    /// `Built-in Retina Display`.
    pub name: String,
    /// The connector-style name (`eDP-1`), or the makiwm output name.
    pub connector: String,
    /// The `CGDirectDisplayID` (0 if unknown).
    pub display_id: u32,
}

impl OutputInfo {
    /// Whether a window manager's output name means this display: its connector, its name, or
    /// `display:<CGDirectDisplayID>` (how the yabai and Spaces backends name displays).
    pub fn matches(&self, name: &str) -> bool {
        name == self.connector
            || name == self.name
            || (self.display_id != 0 && name == format!("display:{}", self.display_id))
    }
}

/// Where module output goes. Implemented by the host.
pub trait Sink: Send + Sync {
    fn publish(&self, id: InstanceId, content: Content);
}

/// A module's handle on its sink.
#[derive(Clone)]
pub struct Publisher {
    id: InstanceId,
    sink: Arc<dyn Sink>,
}

impl std::fmt::Debug for Publisher {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Publisher").field("id", &self.id).finish()
    }
}

impl Publisher {
    pub fn new(id: InstanceId, sink: Arc<dyn Sink>) -> Self {
        Publisher { id, sink }
    }

    pub fn publish(&self, content: Content) {
        self.sink.publish(self.id, content);
    }
}

/// Everything a running module gets.
#[derive(Debug)]
pub struct Ctx {
    /// The config key: `battery#bat2`, `custom/media`.
    pub name: String,
    /// The module's config object (`Null` when the config has none).
    pub config: Value,
    pub output: OutputInfo,
    pub publisher: Publisher,
    pub commands: mpsc::UnboundedReceiver<Command>,
}

impl Ctx {
    pub fn publish(&self, content: Content) {
        self.publisher.publish(content);
    }
}

pub type BoxFuture = Pin<Box<dyn Future<Output = ()> + Send>>;

/// A module type. `run` returns when the module has nothing more to do (a static module), or
/// never; the host aborts the task when the module is removed.
pub trait Module: Send + 'static {
    fn run(self: Box<Self>, ctx: Ctx) -> BoxFuture;
}

/// Whether one instance serves every bar or each bar gets its own (NORE-218).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Instancing {
    /// One task per output (window titles, workspaces, custom scripts that read
    /// `$WAYBAR_OUTPUT_NAME`).
    PerOutput,
    /// One task shared by every bar with the same module config (clock, cpu, battery).
    Shared,
}

/// Builds a module from its config.
pub type Factory = fn(&Value) -> Box<dyn Module>;

/// A module type's registration.
#[derive(Debug, Clone, Copy)]
pub struct Registration {
    /// The base type (`custom`, `clock`, `niri/workspaces`).
    pub kind: &'static str,
    pub instancing: Instancing,
    pub factory: Factory,
}

/// Restart delays after a module task panics: 1 s doubling to 60 s, reset after a minute of
/// running cleanly.
#[derive(Debug, Clone)]
pub struct Backoff {
    next: Duration,
}

impl Default for Backoff {
    fn default() -> Self {
        Backoff {
            next: Duration::from_secs(1),
        }
    }
}

impl Backoff {
    pub const MAX: Duration = Duration::from_secs(60);

    /// The delay before the next restart, given how long the last run lasted.
    pub fn after(&mut self, ran_for: Duration) -> Duration {
        if ran_for >= Self::MAX {
            self.next = Duration::from_secs(1);
        }
        let d = self.next;
        self.next = (self.next * 2).min(Self::MAX);
        d
    }
}

/// Runs a module under supervision: a panic logs, hides the module and restarts it after a
/// backoff with a fresh instance and a fresh command channel fed from the same sender.
pub fn supervise(
    name: String,
    config: Value,
    output: OutputInfo,
    publisher: Publisher,
    factory: Factory,
    mut commands: mpsc::UnboundedReceiver<Command>,
) -> BoxFuture {
    Box::pin(async move {
        let mut backoff = Backoff::default();
        loop {
            // Forward commands through a per-run channel, so a restarted instance keeps
            // receiving from the host's sender.
            let (tx, rx) = mpsc::unbounded_channel();
            let ctx = Ctx {
                name: name.clone(),
                config: config.clone(),
                output: output.clone(),
                publisher: publisher.clone(),
                commands: rx,
            };
            let module = factory(&config);
            let started = tokio::time::Instant::now();
            let task = tokio::spawn(module.run(ctx));
            let abort = task.abort_handle();
            let forward = async {
                while let Some(c) = commands.recv().await {
                    if tx.send(c).is_err() {
                        break;
                    }
                }
            };
            tokio::pin!(task);
            let result = tokio::select! {
                r = &mut task => r,
                () = forward => {
                    // The host dropped its sender: the instance is going away.
                    abort.abort();
                    return;
                }
            };
            match result {
                Ok(()) => {
                    // Finished on its own (a static module). Keep the channel open so the
                    // host's sends don't fail, but there's nothing left to run.
                    while commands.recv().await.is_some() {}
                    return;
                }
                Err(e) if e.is_panic() => {
                    let delay = backoff.after(started.elapsed());
                    tracing::error!(module = %name, "module panicked; restarting in {delay:?}");
                    publisher.publish(Content::hidden());
                    tokio::time::sleep(delay).await;
                }
                Err(_) => return,
            }
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    #[derive(Default)]
    struct Collect(Mutex<Vec<(InstanceId, Content)>>);
    impl Sink for Collect {
        fn publish(&self, id: InstanceId, content: Content) {
            self.0.lock().unwrap().push((id, content));
        }
    }

    #[test]
    fn backoff_doubles_and_resets() {
        let mut b = Backoff::default();
        let short = Duration::from_millis(10);
        let got: Vec<u64> = (0..8).map(|_| b.after(short).as_secs()).collect();
        assert_eq!(got, [1, 2, 4, 8, 16, 32, 60, 60]);
        assert_eq!(b.after(Duration::from_secs(61)).as_secs(), 1);
    }

    struct Echo;
    impl Module for Echo {
        fn run(self: Box<Self>, mut ctx: Ctx) -> BoxFuture {
            Box::pin(async move {
                while let Some(c) = ctx.commands.recv().await {
                    match c {
                        Command::Action(a) if a == "panic" => panic!("asked to"),
                        Command::Action(a) => ctx.publish(Content::markup(a)),
                        _ => {}
                    }
                }
            })
        }
    }

    #[tokio::test(start_paused = true)]
    async fn supervisor_restarts_after_panic() {
        let sink = Arc::new(Collect::default());
        let (tx, rx) = mpsc::unbounded_channel();
        let task = tokio::spawn(supervise(
            "echo".into(),
            Value::Null,
            OutputInfo::default(),
            Publisher::new(7, sink.clone()),
            |_| Box::new(Echo),
            rx,
        ));
        tx.send(Command::Action("one".into())).unwrap();
        tokio::time::sleep(Duration::from_millis(10)).await;
        tx.send(Command::Action("panic".into())).unwrap();
        tokio::time::sleep(Duration::from_millis(10)).await;
        // During the backoff the module is hidden; afterwards it runs again.
        tokio::time::sleep(Duration::from_secs(2)).await;
        tx.send(Command::Action("two".into())).unwrap();
        tokio::time::sleep(Duration::from_millis(10)).await;
        let got: Vec<String> = sink
            .0
            .lock()
            .unwrap()
            .iter()
            .map(|(_, c)| c.text.clone())
            .collect();
        assert_eq!(got, ["one", "", "two"]);
        drop(tx);
        tokio::time::timeout(Duration::from_secs(1), task)
            .await
            .unwrap()
            .unwrap();
    }
}
