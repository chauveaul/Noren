//! `tray` (NORE-366): other apps' menu-bar extras, as waybar's StatusNotifierItem tray. See
//! `docs/spikes/tray.md`.
//!
//! A worker thread enumerates the extras through Accessibility and captures the composited
//! menu bar with ScreenCaptureKit, cropping each item. Captures become templates (tinted with
//! the CSS `color`) unless they're coloured. A click is `AXPress`, a right click `AXShowMenu`:
//! the app opens its menu under the item's real spot in the system menu bar.
//!
//! Options: waybar's `icon-size` (16), `spacing`, `show-passive-items` (items macOS hides behind
//! its "Show Hidden Menu Bar Items" chevron), `reverse-direction`; noren's `ignore` (bundle ids,
//! keys, titles or descriptions), `order` (bundle ids or keys first, in that order),
//! `show-system-items` (`com.apple.menuextra.*` identifiers, off by default since the native
//! modules cover them), `icons` (false: no capture, text labels) and `icon-interval` (seconds
//! between recaptures when nothing moved, 10).
//!
//! A "⋯" button at the end (`.tray-chooser`; noren's `chooser`, default on, and
//! `chooser-position`, `end` or `start`) opens a menu
//! of every extra: show or hide each one in the bar, or open it. The picks are kept in
//! `~/Library/Application Support/noren/tray.json`. When the bar runs out of room, icons
//! drop out (innermost first) before whole modules do; the chooser keeps them reachable.
//!
//! Without Accessibility the tray is hidden; without Screen Recording it shows labels.

use std::collections::{BTreeSet, HashMap, HashSet};
use std::hash::{Hash, Hasher};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use noren_macos::tray::{self as sys, Extra, Rect};
use serde_json::Value;

use noren_format::markup;

use crate::runtime::{BoxFuture, Command, Content, Ctx, Module, Widget};

const SYSTEM_BUNDLES: &[&str] = &["com.apple.MenuBarAgent", "com.apple.controlcenter"];

#[derive(Debug, Clone)]
pub struct Options {
    pub icon_size: f32,
    pub show_passive: bool,
    pub reverse: bool,
    pub ignore: Vec<String>,
    pub order: Vec<String>,
    pub show_system: Vec<String>,
    pub icons: bool,
    /// Seconds between icon recaptures when nothing moved (`icon-interval`, 10). Each capture
    /// briefly shows macOS's purple screen-capture indicator.
    pub icon_interval: u64,
    /// The "⋯" chooser button (`chooser`, true).
    pub chooser: bool,
    /// Where the chooser sits (`chooser-position`): `end` (default) or `start`, before
    /// `reverse-direction`.
    pub chooser_first: bool,
}

fn strings(c: &Value, k: &str) -> Vec<String> {
    c.get(k)
        .and_then(Value::as_array)
        .map(|a| {
            a.iter()
                .filter_map(Value::as_str)
                .map(str::to_owned)
                .collect()
        })
        .unwrap_or_default()
}

impl Options {
    pub fn from_config(c: &Value) -> Self {
        Options {
            icon_size: c.get("icon-size").and_then(Value::as_f64).unwrap_or(16.0) as f32,
            show_passive: c
                .get("show-passive-items")
                .and_then(Value::as_bool)
                .unwrap_or(false),
            reverse: c
                .get("reverse-direction")
                .and_then(Value::as_bool)
                .unwrap_or(false),
            ignore: strings(c, "ignore"),
            order: strings(c, "order"),
            show_system: strings(c, "show-system-items"),
            icons: c.get("icons").and_then(Value::as_bool).unwrap_or(true),
            icon_interval: c
                .get("icon-interval")
                .and_then(Value::as_u64)
                .unwrap_or(10)
                .max(1),
            chooser: c.get("chooser").and_then(Value::as_bool).unwrap_or(true),
            chooser_first: c.get("chooser-position").and_then(Value::as_str) == Some("start"),
        }
    }
}

/// The chooser's picks: keys hidden from, or shown in, the bar against the defaults.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Choices {
    pub hidden: BTreeSet<String>,
    pub shown: BTreeSet<String>,
}

impl Choices {
    /// `~/Library/Application Support/noren/tray.json`.
    pub fn path() -> Option<PathBuf> {
        let home = std::env::var_os("HOME")?;
        Some(PathBuf::from(home).join("Library/Application Support/noren/tray.json"))
    }

    pub fn from_json(v: &Value) -> Self {
        let set = |k: &str| strings(v, k).into_iter().collect::<BTreeSet<_>>();
        Choices {
            hidden: set("hidden"),
            shown: set("shown"),
        }
    }

    pub fn to_json(&self) -> Value {
        serde_json::json!({ "hidden": self.hidden, "shown": self.shown })
    }

    pub fn load() -> Self {
        Self::path()
            .and_then(|p| std::fs::read_to_string(p).ok())
            .and_then(|t| serde_json::from_str::<Value>(&t).ok())
            .map(|v| Self::from_json(&v))
            .unwrap_or_default()
    }

    pub fn save(&self) {
        let Some(p) = Self::path() else { return };
        if let Some(dir) = p.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        let text = serde_json::to_string_pretty(&self.to_json()).unwrap_or_default();
        if let Err(e) = std::fs::write(&p, text) {
            tracing::warn!("tray: couldn't save {}: {e}", p.display());
        }
    }

    /// Shows or hides `key` in the bar.
    pub fn set(&mut self, key: &str, visible: bool) {
        if visible {
            self.hidden.remove(key);
            self.shown.insert(key.into());
        } else {
            self.shown.remove(key);
            self.hidden.insert(key.into());
        }
    }
}

/// One extra the tray knows about.
#[derive(Debug, Clone, PartialEq)]
pub struct Item {
    pub extra: Extra,
    /// Hidden behind macOS's chevron (waybar's `Passive` status).
    pub passive: bool,
    /// Drawn in the bar: by default every third-party item macOS shows (plus
    /// `show-passive-items` / `show-system-items`), then the chooser's picks.
    pub visible: bool,
}

/// Every extra not `ignore`d, in order (menu-bar order left to right, `order` first,
/// `reverse-direction` reversed), each marked visible or not.
pub fn arrange(extras: &[Extra], o: &Options, choices: &Choices) -> Vec<Item> {
    let chevrons: Vec<Rect> = extras
        .iter()
        .filter(|e| e.role == "AXButton")
        .map(|e| e.frame)
        .collect();
    let mut items: Vec<Item> = extras
        .iter()
        .filter(|e| e.role == "AXMenuBarItem")
        .filter(|e| {
            !o.ignore.iter().any(|i| {
                [&e.bundle, &e.key, &e.title, &e.description, &e.app]
                    .iter()
                    .any(|v| !v.is_empty() && *v == i)
            })
        })
        .map(|e| {
            // Behind the chevron: under it, or stacked on another item there. macOS piles
            // the items it hides into one spot; items it shows sit side by side, touching
            // by a point or two at most.
            let stacked = extras.iter().any(|o| {
                o.role == "AXMenuBarItem"
                    && o.key != e.key
                    && o.frame.overlap_x(&e.frame) > 0.5 * o.frame.w.min(e.frame.w)
            });
            let passive = stacked || chevrons.iter().any(|c| c.overlap_x(&e.frame) > 0.0);
            let system = SYSTEM_BUNDLES.contains(&e.bundle.as_str())
                && !o
                    .show_system
                    .iter()
                    .any(|s| *s == e.identifier || *s == e.key);
            let default = !system && (o.show_passive || !passive);
            let visible = if choices.hidden.contains(&e.key) {
                false
            } else {
                default || choices.shown.contains(&e.key)
            };
            Item {
                passive,
                visible,
                extra: e.clone(),
            }
        })
        .collect();
    let rank = |e: &Extra| {
        o.order
            .iter()
            .position(|k| *k == e.bundle || *k == e.key)
            .unwrap_or(usize::MAX)
    };
    items.sort_by(|a, b| {
        rank(&a.extra)
            .cmp(&rank(&b.extra))
            .then(a.extra.frame.x.total_cmp(&b.extra.frame.x))
    });
    if o.reverse {
        items.reverse();
    }
    items
}

/// An icon ready to draw: premultiplied RGBA, trimmed to its drawn pixels.
#[derive(Debug, Clone, PartialEq)]
pub struct Icon {
    pub rgba: Vec<u8>,
    pub width: usize,
    pub height: usize,
    /// Monochrome: drawn tinted with the CSS `color`.
    pub template: bool,
}

/// A menu-bar crop as an icon. On a transparent background (the composite while the bar is
/// hidden, or a notched display) pixels keep their alpha; on an opaque one alpha is the
/// luminance distance from the sampled background. Monochrome results become white templates;
/// ones with more than 5% saturated pixels, or both dark and light ones, keep their colours. `None` when nothing is drawn.
pub fn iconify(rgba: &[u8], w: usize, h: usize) -> Option<Icon> {
    if w == 0 || h == 0 || rgba.len() != w * h * 4 {
        return None;
    }
    let px = |x: usize, y: usize| -> [u8; 4] {
        let i = (y * w + x) * 4;
        [rgba[i], rgba[i + 1], rgba[i + 2], rgba[i + 3]]
    };
    let border: Vec<[u8; 4]> = (0..w)
        .flat_map(|x| [px(x, 0), px(x, h - 1)])
        .chain((0..h).flat_map(|y| [px(0, y), px(w - 1, y)]))
        .collect();
    let opaque_bg = border.iter().filter(|p| p[3] > 200).count() * 2 > border.len();
    let lum = |p: [u8; 4]| 0.2126 * p[0] as f32 + 0.7152 * p[1] as f32 + 0.0722 * p[2] as f32;
    let bg_lum = {
        let mut l: Vec<f32> = border.iter().map(|p| lum(*p)).collect();
        l.sort_by(f32::total_cmp);
        l[l.len() / 2]
    };
    // Straight (unpremultiplied) colour and the alpha we keep.
    let mut out: Vec<([f32; 3], f32)> = Vec::with_capacity(w * h);
    for y in 0..h {
        for x in 0..w {
            let p = px(x, y);
            let a = if opaque_bg {
                ((lum(p) - bg_lum).abs() / 255.0 * 2.5).min(1.0)
            } else {
                p[3] as f32 / 255.0
            };
            let pa = (p[3] as f32 / 255.0).max(1e-3);
            let c = [0, 1, 2].map(|k| (p[k] as f32 / 255.0 / pa).min(1.0));
            out.push((c, a));
        }
    }
    let inked: Vec<usize> = (0..out.len()).filter(|i| out[*i].1 > 0.25).collect();
    if inked.is_empty() {
        return None;
    }
    let saturated = inked
        .iter()
        .filter(|i| {
            let c = out[**i].0;
            let max = c[0].max(c[1]).max(c[2]);
            let min = c[0].min(c[1]).min(c[2]);
            max > 0.2 && (max - min) / max > 0.35
        })
        .count();
    // Two-tone icons (a white glyph on a dark tile) aren't templates either.
    let tone = |i: &&usize| {
        let c = out[**i].0;
        0.2126 * c[0] + 0.7152 * c[1] + 0.0722 * c[2]
    };
    let dark = inked.iter().filter(|i| tone(i) < 0.3).count();
    let light = inked.iter().filter(|i| tone(i) > 0.7).count();
    let two_tone = dark * 10 > inked.len() && light * 10 > inked.len();
    let template = opaque_bg || (saturated * 20 <= inked.len() && !two_tone);
    // Trim to the drawn pixels.
    let (mut x0, mut y0, mut x1, mut y1) = (w, h, 0, 0);
    for (i, (_, a)) in out.iter().enumerate() {
        if *a > 0.06 {
            let (x, y) = (i % w, i / w);
            x0 = x0.min(x);
            y0 = y0.min(y);
            x1 = x1.max(x + 1);
            y1 = y1.max(y + 1);
        }
    }
    let (tw, th) = (x1 - x0, y1 - y0);
    let mut px_out = Vec::with_capacity(tw * th * 4);
    for y in y0..y1 {
        for x in x0..x1 {
            let (c, a) = out[y * w + x];
            let c = if template { [1.0; 3] } else { c };
            px_out.extend(c.map(|v| (v * a * 255.0).round() as u8));
            px_out.push((a * 255.0).round() as u8);
        }
    }
    Some(Icon {
        rgba: px_out,
        width: tw,
        height: th,
        template,
    })
}

/// A written icon: its path, width / height, and whether it's a template.
type IconFile = (PathBuf, f32, bool);

/// An item's name for tooltips, labels and the chooser.
fn name_of(e: &Extra) -> String {
    [&e.title, &e.description, &e.app]
        .into_iter()
        .find(|v| !v.is_empty())
        .cloned()
        .unwrap_or_else(|| e.bundle.clone())
}

/// The chooser's rows: per extra a submenu with show/hide and open. Ids are `2 × index` for
/// show/hide and `2 × index + 1` for open.
fn chooser_menu(all: &[Item]) -> Vec<noren_macos::menu::Item> {
    use noren_macos::menu::Item as Row;
    let mut rows = vec![Row::header("Menu bar items")];
    for (i, it) in all.iter().enumerate() {
        let mut title = name_of(&it.extra);
        // Apps with several items (Raycast): number them.
        if all
            .iter()
            .filter(|o| o.extra.bundle == it.extra.bundle)
            .count()
            > 1
        {
            title = format!("{title} {}", it.extra.index + 1);
        }
        if it.passive {
            title += " (hidden by macOS)";
        }
        rows.push(Row {
            title,
            checked: it.visible,
            children: vec![
                Row::action(
                    if it.visible {
                        "Hide from bar"
                    } else {
                        "Show in bar"
                    },
                    2 * i,
                ),
                Row::action("Open", 2 * i + 1),
            ],
            ..Default::default()
        });
    }
    rows
}

const CHOOSER_KEY: &str = "noren:tray-chooser";
/// The warning shown without Accessibility; a click opens its System Settings pane.
const PERMISSION_KEY: &str = "noren:tray-permission";

/// What the worker sends the module.
#[derive(Debug, Clone, Default, PartialEq)]
struct Shown {
    /// The visible items.
    items: Vec<(Item, Option<IconFile>)>,
    /// Every item, for the chooser.
    all: Vec<Item>,
    /// Accessibility is missing.
    no_access: bool,
}

fn render(o: &Options, s: &Shown) -> Content {
    // NORE-112: without Accessibility, a warning that says how to fix it rather than nothing.
    if s.no_access {
        let hint = noren_core::permissions::Permission::Accessibility.hint();
        return Content {
            visible: true,
            classes: vec!["no-permission".into()],
            children: vec![Widget::label("⚠︎", false)
                .class("no-permission")
                .key(PERMISSION_KEY)
                .tooltip(
                    noren_core::i18n::tr("tray-no-permission", &[("hint", &hint)]),
                    false,
                )],
            ..Default::default()
        };
    }
    let children = s
        .items
        .iter()
        .map(|(it, icon)| {
            let e = &it.extra;
            let name = name_of(e);
            let w = match icon {
                Some((path, aspect, template)) => Widget::image(
                    format!(
                        "{}{}",
                        path.display(),
                        if *template { "#template" } else { "" }
                    ),
                    o.icon_size,
                )
                .aspect(*aspect),
                None => Widget::label(markup::escape(&name), true),
            };
            let w = w
                .class_if("passive", it.passive)
                .key(e.key.clone())
                .tooltip(markup::escape(&name), true);
            // Short of room, the bar drops icons before whole modules: the chooser still
            // lists and opens them.
            if o.chooser {
                w.droppable()
            } else {
                w
            }
        })
        .collect::<Vec<_>>();
    let mut children = children;
    if o.chooser && !s.all.is_empty() {
        let chooser = Widget::image("sf:ellipsis", o.icon_size)
            .class("tray-chooser")
            .key(CHOOSER_KEY)
            .tooltip(noren_core::i18n::tr("tray-chooser", &[]), false);
        if o.reverse != o.chooser_first {
            children.insert(0, chooser);
        } else {
            children.push(chooser);
        }
    }
    Content {
        visible: !s.no_access && !children.is_empty(),
        children,
        ..Default::default()
    }
}

/// Where captured icons are written (`$TMPDIR/noren-tray`).
fn icon_dir() -> PathBuf {
    std::env::temp_dir().join("noren-tray")
}

struct Worker {
    opts: Options,
    choices: Arc<Mutex<Choices>>,
    known: HashMap<i32, (sys::App, Vec<Extra>)>,
    /// Apps seen recently: re-asked a few times, since status items appear after launch.
    fresh: HashMap<i32, u8>,
    last_full: Option<Instant>,
    last_capture: Option<Instant>,
    last_layout: Vec<(String, i64)>,
    files: HashMap<String, (u64, PathBuf, f32, bool)>,
    captures: u32,
    warned_capture: bool,
}

impl Worker {
    /// Rescans apps: all of them every minute, otherwise the ones with extras and new ones.
    fn scan(&mut self) -> Vec<Extra> {
        let apps = sys::running_apps();
        let live: HashSet<i32> = apps.iter().map(|a| a.pid).collect();
        self.known.retain(|pid, _| {
            let keep = live.contains(pid);
            if !keep {
                sys::forget(*pid);
            }
            keep
        });
        let full = self
            .last_full
            .is_none_or(|t| t.elapsed() > Duration::from_secs(60));
        if full {
            self.last_full = Some(Instant::now());
        }
        let mut retry = vec![];
        for app in apps {
            let new = !self.known.contains_key(&app.pid);
            if new {
                self.fresh.insert(app.pid, 3);
            }
            let has = self.known.get(&app.pid).is_some_and(|(_, e)| !e.is_empty());
            let fresh = self.fresh.get(&app.pid).copied().unwrap_or(0) > 0;
            if full || has || fresh {
                match sys::extras_of(&app, 0.25) {
                    Some(extras) => {
                        self.known.insert(app.pid, (app, extras));
                    }
                    // No answer in time: keep what we knew and ask again next round.
                    None => {
                        retry.push(app.pid);
                        self.known.entry(app.pid).or_insert((app, vec![]));
                    }
                }
            }
        }
        self.fresh.retain(|_, n| {
            *n = n.saturating_sub(1);
            *n > 0
        });
        for pid in retry {
            self.fresh.insert(pid, 2);
        }
        let mut all: Vec<Extra> = self.known.values().flat_map(|(_, e)| e.clone()).collect();
        all.sort_by(|a, b| a.frame.x.total_cmp(&b.frame.x));
        all
    }

    fn tick(&mut self) -> Shown {
        if !sys::accessibility(false) {
            return Shown {
                no_access: true,
                ..Default::default()
            };
        }
        let extras = self.scan();
        let choices = self
            .choices
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone();
        let all = arrange(&extras, &self.opts, &choices);
        let items: Vec<Item> = all.iter().filter(|i| i.visible).cloned().collect();
        let layout: Vec<(String, i64)> = items
            .iter()
            .map(|i| (i.extra.key.clone(), (i.extra.frame.x * 2.0) as i64))
            .collect();
        let capture_ok = self.opts.icons && sys::screen_recording(false);
        if self.opts.icons && !capture_ok && !self.warned_capture {
            self.warned_capture = true;
            tracing::warn!(
                "tray: no Screen Recording permission, showing names instead of icons \
                 (System Settings → Privacy & Security → Screen & System Audio Recording)"
            );
        }
        let due = layout != self.last_layout
            || self
                .last_capture
                .is_none_or(|t| t.elapsed() > Duration::from_secs(self.opts.icon_interval));
        if capture_ok && due && !items.is_empty() {
            self.last_layout = layout;
            self.last_capture = Some(Instant::now());
            self.captures += 1;
            let frames: Vec<Rect> = items.iter().map(|i| i.extra.frame).collect();
            // Re-pick the composite window now and then: MenuBarAgent recreates them.
            let rescore = self.captures.is_multiple_of(60);
            if let Some(shot) = sys::capture_menu_bar(&frames, 2.0, rescore) {
                for it in items.iter().filter(|i| !i.passive) {
                    if let Some(icon) = shot
                        .crop(&it.extra.frame)
                        .and_then(|(px, w, h)| iconify(&px, w, h))
                    {
                        self.store(&it.extra.key, icon);
                    }
                }
            }
        }
        Shown {
            items: items
                .into_iter()
                .map(|it| {
                    let icon = capture_ok
                        .then(|| self.files.get(&it.extra.key))
                        .flatten()
                        .map(|(_, p, a, t)| (p.clone(), *a, *t));
                    (it, icon)
                })
                .collect(),
            all,
            no_access: false,
        }
    }

    /// Writes `icon` under a content-hashed name (the renderer caches by path).
    fn store(&mut self, key: &str, mut icon: Icon) {
        let mut h = std::collections::hash_map::DefaultHasher::new();
        icon.rgba.hash(&mut h);
        icon.template.hash(&mut h);
        let hash = h.finish();
        if self.files.get(key).is_some_and(|f| f.0 == hash) {
            return;
        }
        let dir = icon_dir();
        let _ = std::fs::create_dir_all(&dir);
        let safe: String = key
            .chars()
            .map(|c| {
                if c.is_ascii_alphanumeric() || c == '.' {
                    c
                } else {
                    '_'
                }
            })
            .collect();
        let path = dir.join(format!("{safe}-{hash:016x}.png"));
        let (w, h) = (icon.width, icon.height);
        if !sys::write_png(&path, &mut icon.rgba, w, h) {
            return;
        }
        let aspect = w as f32 / h.max(1) as f32;
        if let Some((_, old, ..)) = self
            .files
            .insert(key.into(), (hash, path, aspect, icon.template))
        {
            let _ = std::fs::remove_file(old);
        }
    }
}

pub fn create(config: &Value) -> Box<dyn Module> {
    Box::new(Tray(Options::from_config(config)))
}

struct Tray(Options);

impl Module for Tray {
    fn run(self: Box<Self>, mut ctx: Ctx) -> BoxFuture {
        Box::pin(async move {
            let opts = self.0;
            // Ask once, lazily (only a configured tray asks).
            if !sys::accessibility(true) {
                tracing::warn!(
                    "tray: needs Accessibility (System Settings → Privacy & Security → \
                     Accessibility); hidden until it's granted (`noren doctor`)"
                );
            }
            if opts.icons {
                sys::screen_recording(true);
            }
            let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel::<Shown>();
            // To the worker: `true` re-reads now, `false` (or a hang-up) stops it.
            let (ctrl_tx, ctrl_rx) = std::sync::mpsc::channel::<bool>();
            let choices = Arc::new(Mutex::new(Choices::load()));
            let worker_opts = opts.clone();
            let worker_choices = choices.clone();
            let spawned = std::thread::Builder::new()
                .name("noren-tray".into())
                .spawn(move || {
                    let mut w = Worker {
                        opts: worker_opts,
                        choices: worker_choices,
                        known: HashMap::new(),
                        fresh: HashMap::new(),
                        last_full: None,
                        last_capture: None,
                        last_layout: vec![],
                        files: HashMap::new(),
                        captures: 0,
                        warned_capture: false,
                    };
                    let _ = std::fs::remove_dir_all(icon_dir());
                    let mut last = None;
                    loop {
                        // Locked, asleep or switched away: no captures (they'd light the
                        // capture dot for nothing).
                        while crate::schedule::paused() {
                            match ctrl_rx.recv_timeout(Duration::from_secs(1)) {
                                Ok(false)
                                | Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => return,
                                _ => {}
                            }
                        }
                        let shown = w.tick();
                        if last.as_ref() != Some(&shown) {
                            if tx.send(shown.clone()).is_err() {
                                return;
                            }
                            last = Some(shown);
                        }
                        match ctrl_rx.recv_timeout(Duration::from_secs(2)) {
                            Ok(true) | Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {}
                            _ => return,
                        }
                    }
                });
            if let Err(e) = spawned {
                tracing::warn!("tray: couldn't start its worker: {e}");
                return;
            }
            // Chooser picks come back from the main thread.
            let (pick_tx, mut picks) = tokio::sync::mpsc::unbounded_channel::<(Vec<Item>, usize)>();
            let mut shown = Shown::default();
            ctx.publish(render(&opts, &shown));
            loop {
                tokio::select! {
                    s = rx.recv() => match s {
                        Some(s) => {
                            shown = s;
                            ctx.publish(render(&opts, &shown));
                        }
                        None => return,
                    },
                    Some((all, id)) = picks.recv() => {
                        let Some(it) = all.get(id / 2) else { continue };
                        let key = it.extra.key.clone();
                        if id % 2 == 0 {
                            let mut c = choices.lock().unwrap_or_else(|e| e.into_inner());
                            c.set(&key, !it.visible);
                            c.save();
                            drop(c);
                            let _ = ctrl_tx.send(true);
                        } else {
                            press(key, false);
                        }
                    }
                    cmd = ctx.commands.recv() => match cmd {
                        None => {
                            let _ = ctrl_tx.send(false);
                            return;
                        }
                        Some(Command::Event { name, target: Some(key), .. }) => {
                            let menu = match name.as_str() {
                                "on-click" => false,
                                "on-click-right" => true,
                                _ => continue,
                            };
                            if key == PERMISSION_KEY {
                                let _ = noren_macos::permissions::open_settings(
                                    noren_core::permissions::Permission::Accessibility,
                                );
                            } else if key == CHOOSER_KEY {
                                let all = shown.all.clone();
                                let tx = pick_tx.clone();
                                noren_macos::menu::pick_on_main(chooser_menu(&all), move |id| {
                                    if let Some(id) = id {
                                        let _ = tx.send((all, id));
                                    }
                                });
                            } else {
                                press(key, menu);
                            }
                        }
                        Some(_) => {}
                    },
                }
            }
        })
    }
}

/// Clicks an item off the async thread: `AXPress` blocks while the app tracks its menu.
fn press(key: String, menu: bool) {
    let _ = std::thread::Builder::new()
        .name("noren-tray-press".into())
        .spawn(move || {
            if !sys::press(&key, menu) {
                tracing::debug!("tray: couldn't press {key}");
            }
        });
}

#[cfg(test)]
mod tests {
    #[test]
    fn without_accessibility_says_how_to_fix_it() {
        let o = Options::from_config(&serde_json::json!({}));
        let c = render(
            &o,
            &Shown {
                no_access: true,
                ..Default::default()
            },
        );
        assert!(c.visible);
        assert_eq!(c.classes, ["no-permission"]);
        assert_eq!(c.children[0].key.as_deref(), Some(PERMISSION_KEY));
        let tip = c.children[0]
            .tooltip
            .as_ref()
            .map(|t| t.text.clone())
            .unwrap_or_default();
        assert!(
            tip.contains("noren permissions open accessibility"),
            "{tip}"
        );
    }

    use super::*;
    use serde_json::json;

    fn extra(bundle: &str, index: usize, x: f64, role: &str, ident: &str) -> Extra {
        Extra {
            key: if ident.is_empty() {
                format!("{bundle}#{index}")
            } else {
                format!("{bundle}#{ident}")
            },
            bundle: bundle.into(),
            app: bundle.rsplit('.').next().unwrap_or("").into(),
            index,
            role: role.into(),
            identifier: ident.into(),
            frame: Rect {
                x,
                y: 7.5,
                w: 24.0,
                h: 24.0,
            },
            ..Default::default()
        }
    }

    /// The live layout from this Mac (docs/spikes/tray.md): hidden items stack under the
    /// chevron at x = 1067.
    fn menubar() -> Vec<Extra> {
        vec![
            extra("com.tinyspeck.slackmacgap", 0, 1051.0, "AXMenuBarItem", ""),
            extra("com.apple.MenuBarAgent", 6, 1067.0, "AXButton", ""),
            extra("com.raycast.macos", 0, 1153.0, "AXMenuBarItem", ""),
            extra("me.damir.dropover-mac", 0, 1225.0, "AXMenuBarItem", ""),
            extra("com.logi.ghub", 0, 1331.0, "AXMenuBarItem", ""),
            extra("io.tailscale.ipn.macsys", 0, 1447.0, "AXMenuBarItem", ""),
            extra(
                "com.apple.MenuBarAgent",
                2,
                1486.0,
                "AXMenuBarItem",
                "com.apple.menuextra.wifi",
            ),
            extra(
                "com.apple.MenuBarAgent",
                5,
                1610.0,
                "AXMenuBarItem",
                "com.apple.menuextra.controlcenter",
            ),
        ]
    }

    /// The keys drawn in the bar.
    fn keys(items: &[Item]) -> Vec<&str> {
        items
            .iter()
            .filter(|i| i.visible)
            .map(|i| i.extra.key.as_str())
            .collect()
    }

    #[test]
    fn arranges_like_the_menu_bar() {
        let o = Options::from_config(&json!({}));
        assert_eq!(o.icon_size, 16.0);
        let none = Choices::default();
        let items = arrange(&menubar(), &o, &none);
        assert_eq!(items.len(), 7, "hidden ones stay listed for the chooser");
        assert_eq!(
            keys(&items),
            [
                "com.raycast.macos#0",
                "me.damir.dropover-mac#0",
                "com.logi.ghub#0",
                "io.tailscale.ipn.macsys#0"
            ]
        );
        let o = Options::from_config(&json!({
            "show-passive-items": true,
            "show-system-items": ["com.apple.menuextra.controlcenter"],
            "ignore": ["com.logi.ghub"],
            "order": ["io.tailscale.ipn.macsys"],
            "reverse-direction": true
        }));
        let items: Vec<Item> = arrange(&menubar(), &o, &none)
            .into_iter()
            .filter(|i| i.visible)
            .collect();
        assert_eq!(
            keys(&items),
            [
                "com.apple.MenuBarAgent#com.apple.menuextra.controlcenter",
                "me.damir.dropover-mac#0",
                "com.raycast.macos#0",
                "com.tinyspeck.slackmacgap#0",
                "io.tailscale.ipn.macsys#0",
            ]
        );
        assert!(items[3].passive);
        let c = render(
            &o,
            &Shown {
                items: items.iter().map(|i| (i.clone(), None)).collect(),
                all: items.clone(),
                no_access: false,
            },
        );
        assert!(c.visible);
        let chooser = c.children.last().unwrap();
        // reverse-direction puts the chooser first.
        assert_eq!(c.children[0].key.as_deref(), Some(CHOOSER_KEY));
        assert_ne!(chooser.key.as_deref(), Some(CHOOSER_KEY));
        assert!(c.children[4].classes.contains(&"passive".to_string()));
        assert_eq!(c.children[1].text, "MenuBarAgent");
        assert_eq!(
            c.children[1].key.as_deref(),
            Some("com.apple.MenuBarAgent#com.apple.menuextra.controlcenter")
        );
    }

    #[test]
    fn stacked_items_are_hidden_without_the_chevron() {
        // MenuBarAgent didn't answer, so no chevron: the pile still gives hidden items away.
        let mut pile = vec![
            extra("com.raycast.macos", 1, 1033.0, "AXMenuBarItem", ""),
            extra(
                "com.anthropic.claudefordesktop",
                0,
                1043.0,
                "AXMenuBarItem",
                "",
            ),
            extra("com.tinyspeck.slackmacgap", 0, 1051.0, "AXMenuBarItem", ""),
            extra("com.raycast.macos", 0, 1153.0, "AXMenuBarItem", ""),
            // Touches its neighbour by 2 pt, as Raycast's two items do.
            extra("com.raycast.macos", 2, 1175.0, "AXMenuBarItem", ""),
        ];
        pile[0].frame.w = 52.0;
        pile[1].frame.w = 42.0;
        pile[2].frame.w = 34.0;
        let o = Options::from_config(&json!({}));
        let items = arrange(&pile, &o, &Choices::default());
        assert_eq!(keys(&items), ["com.raycast.macos#0", "com.raycast.macos#2"]);
        assert!(items.iter().filter(|i| i.passive).count() == 3);
    }

    #[test]
    fn chooser_hides_and_shows_items() {
        let o = Options::from_config(&json!({}));
        let mut c = Choices::default();
        c.set("com.raycast.macos#0", false);
        c.set("com.tinyspeck.slackmacgap#0", true);
        c.set("com.apple.MenuBarAgent#com.apple.menuextra.wifi", true);
        let items = arrange(&menubar(), &o, &c);
        assert_eq!(
            keys(&items),
            [
                "com.tinyspeck.slackmacgap#0",
                "me.damir.dropover-mac#0",
                "com.logi.ghub#0",
                "io.tailscale.ipn.macsys#0",
                "com.apple.MenuBarAgent#com.apple.menuextra.wifi",
            ]
        );
        // Round-trips through the state file's JSON.
        assert_eq!(Choices::from_json(&c.to_json()), c);
        // The menu: a header, then one submenu per item with show/hide and open.
        let rows = chooser_menu(&items);
        assert_eq!(rows.len(), 1 + items.len());
        let raycast = items
            .iter()
            .position(|i| i.extra.key == "com.raycast.macos#0")
            .unwrap();
        let row = &rows[1 + raycast];
        assert!(!row.checked);
        assert_eq!(row.children[0].title, "Show in bar");
        assert_eq!(row.children[0].id, Some(2 * raycast));
        assert_eq!(row.children[1].id, Some(2 * raycast + 1));
        assert!(
            rows[1].title.ends_with("(hidden by macOS)"),
            "{}",
            rows[1].title
        );
        // The chooser button follows the items.
        let shown = Shown {
            items: vec![],
            all: items.clone(),
            no_access: false,
        };
        let content = render(&o, &shown);
        assert!(
            content.visible,
            "the chooser stays reachable with every item hidden"
        );
        let first = Options::from_config(&json!({"chooser-position": "start"}));
        let shown_one = Shown {
            items: vec![(items[1].clone(), None)],
            ..shown.clone()
        };
        let c = render(&first, &shown_one);
        assert_eq!(c.children[0].key.as_deref(), Some(CHOOSER_KEY));
        assert_eq!(c.children.len(), 2);
        let off = Options::from_config(&json!({"chooser": false}));
        assert!(!render(&off, &shown).visible);
    }

    fn image(w: usize, h: usize, f: impl Fn(usize, usize) -> [u8; 4]) -> Vec<u8> {
        let mut out = Vec::with_capacity(w * h * 4);
        for y in 0..h {
            for x in 0..w {
                out.extend(f(x, y));
            }
        }
        out
    }

    #[test]
    fn white_glyph_on_transparent_becomes_trimmed_template() {
        // A 2×3 white glyph at (3, 2) in an 8×8 transparent crop.
        let px = image(8, 8, |x, y| {
            if (3..5).contains(&x) && (2..5).contains(&y) {
                [255, 255, 255, 255]
            } else {
                [0, 0, 0, 0]
            }
        });
        let icon = iconify(&px, 8, 8).unwrap();
        assert!(icon.template);
        assert_eq!((icon.width, icon.height), (2, 3));
        assert_eq!(&icon.rgba[..4], &[255, 255, 255, 255]);
        assert!(iconify(&vec![0; 8 * 8 * 4], 8, 8).is_none());
    }

    #[test]
    fn coloured_icons_keep_colour_and_opaque_backgrounds_key_out() {
        let red = image(4, 4, |x, _| {
            if x < 2 {
                [200, 0, 0, 255]
            } else {
                [0, 0, 0, 0]
            }
        });
        let icon = iconify(&red, 4, 4).unwrap();
        assert!(!icon.template);
        assert_eq!(&icon.rgba[..4], &[200, 0, 0, 255]);
        // Black glyph on a light grey menu bar.
        // A white G on a black tile (Logitech G Hub).
        let tile = image(6, 6, |x, y| match (x, y) {
            (0 | 5, _) | (_, 0 | 5) => [0, 0, 0, 0],
            (2, _) => [255, 255, 255, 255],
            _ => [0, 0, 0, 255],
        });
        assert!(!iconify(&tile, 6, 6).unwrap().template);
        let grey = image(6, 6, |x, y| {
            if x == 2 && y == 2 {
                [0, 0, 0, 255]
            } else {
                [220, 220, 220, 255]
            }
        });
        let icon = iconify(&grey, 6, 6).unwrap();
        assert!(icon.template);
        assert_eq!((icon.width, icon.height), (1, 1));
        assert!(icon.rgba[3] > 250);
    }
}
