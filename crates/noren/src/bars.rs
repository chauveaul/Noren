//! The running bars: one per (display, matching config) pair. Everything here lives on the
//! main thread, in [`APP`].

use std::cell::RefCell;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::SystemTime;

use noren_core::bar::BarModel;
use noren_core::geometry::{bar_frame, Display};
use noren_core::layout::{layout, natural_size, BarLayout, NodeKind};
use noren_core::output::{assign_names, configs_for, OutputNames};
use noren_core::visibility::{self, Mode, Visibility};
use noren_css::{state, ComputedStyle, NodeId, Styler};
use noren_macos::events::{Observer, SystemEvent};
use noren_macos::panel::{BarWindow, Layer, PointerEvent};
use noren_macos::MainThreadMarker;
use noren_modules::label::click_event;
use noren_modules::runtime::{
    Command, Content, InstanceId, OutputInfo, ScrollDir, TooltipContent, Widget,
};
use noren_render::{Label, Measurer, Renderer, TextEngine};
use serde_json::Value;

use crate::config::{self, Sources};
use crate::host::{Host, Want};

thread_local! {
    pub static APP: RefCell<Option<App>> = const { RefCell::new(None) };
}

/// Run `f` with the app, if it's up and not already borrowed (re-entrant AppKit callbacks are
/// dropped rather than panicking). Returns whether `f` ran.
pub fn with_app(f: impl FnOnce(&mut App)) -> bool {
    APP.with(|a| {
        if let Ok(mut a) = a.try_borrow_mut() {
            if let Some(app) = a.as_mut() {
                f(app);
                return true;
            }
        }
        false
    })
}

/// A module slot bound to a running instance.
struct Binding {
    /// Index into the bar's `model.modules`.
    slot: usize,
    id: InstanceId,
    /// The node's classes from the config (`module`, the instance name), which the module's
    /// own classes are added to.
    base_classes: Vec<String>,
    tooltip: Option<TooltipContent>,
    bar_classes: Vec<String>,
    /// A box module's widgets as last applied (rebuilt only when they change).
    children: Vec<Widget>,
}

/// A box module's child widget that reacts to the pointer.
struct WidgetNode {
    key: Option<String>,
    tooltip: Option<TooltipContent>,
}

struct Bar {
    model: BarModel,
    config: Value,
    display: Display,
    styles: Vec<Option<ComputedStyle>>,
    labels: HashMap<NodeId, Label>,
    /// Box modules' child widgets with a click key or a tooltip.
    widgets: HashMap<NodeId, WidgetNode>,
    window: BarWindow,
    renderer: Renderer,
    layout: BarLayout,
    hovered: Vec<NodeId>,
    bindings: Vec<Binding>,
    window_classes: Vec<String>,
    /// The node a button is held on (`:active`).
    pressed: Option<NodeId>,
    /// Precise-scroll distance not yet turned into steps (NORE-239).
    scrolled: (f64, f64),
    /// The config error shown in the bar, if any (NORE-211).
    error_node: Option<NodeId>,
    /// `id`, else `name`, else `bar-<n>`: what `--bar` matches.
    id: String,
    vis: Visibility,
    /// Whether the window is (or is fading) on screen.
    on_screen: bool,
    /// Bumped per fade, so a newer fade cancels an older one.
    fade: u64,
    /// Debounced edge hover for `autohide` (NORE-92).
    edge: visibility::Hysteresis,
    /// The bar has transparent areas between modules, which pass clicks through (NORE-62).
    has_gaps: bool,
    /// Clicks currently pass through (`passthrough`, or the pointer is over a gap).
    through: bool,
    /// The cursor last set over this bar (NORE-243).
    cursor: Option<String>,
    /// Per drawer: open, and the transition generation (a newer one cancels older steps).
    drawers: Vec<(bool, u64)>,
    animator: crate::animate::Animator,
    /// A transition or animation is running: relayout on every tick.
    animating: bool,
    /// Per slider: its value (0..=1).
    slider_values: Vec<f64>,
    /// The slider being dragged.
    dragging: Option<usize>,
    /// The space the bar reserves along its display's edge, from its last placement (NORE-432).
    zone: Option<noren_core::geometry::ExclusiveZone>,
}

pub struct App {
    mtm: MainThreadMarker,
    sources: Sources,
    config_path: Option<PathBuf>,
    /// Every config file read: the main one and its includes.
    config_files: Vec<PathBuf>,
    style_path: Option<PathBuf>,
    dark: bool,
    config: Value,
    styler: Styler,
    text: TextEngine,
    bars: Vec<Bar>,
    host: Host,
    _observer: Option<Observer>,
    screens_generation: u64,
    /// Why nobody sees the bar right now (lock, display sleep, user switch); work pauses while
    /// any holds (NORE-99).
    away: std::collections::HashSet<noren_macos::events::AwayReason>,
    /// Files whose changes trigger a reload, with their last-seen mtimes.
    pub watched: Vec<(PathBuf, Option<SystemTime>)>,
    /// The last config or style error, shown in an error strip until fixed (NORE-211).
    error: Option<String>,
    /// Logged "run noren msg reload" once per change burst.
    told_reload: bool,
    /// `subscribe` connections.
    pub subscribers: Vec<tokio::sync::mpsc::UnboundedSender<noren_ipc::Event>>,
    /// The exclusive zones makiwm holds for the bars (NORE-432).
    zones: tokio::sync::watch::Sender<Vec<noren_modules::niri::ZoneClaim>>,
}

pub fn mtime(p: &Path) -> Option<SystemTime> {
    std::fs::metadata(p).and_then(|m| m.modified()).ok()
}

fn module_labels(model: &BarModel, config: &Value) -> HashMap<NodeId, Label> {
    let mut out = HashMap::new();
    for m in &model.modules {
        if m.kind.starts_with("group/") || m.kind.ends_with("/slider") {
            continue;
        }
        let c = config.get(&m.name);
        let num = |k: &str| {
            c.and_then(|c| c.get(k))
                .and_then(Value::as_u64)
                .map(|v| v as usize)
        };
        // Modules without an implementation yet show their name, so the layout is visible.
        let implemented = noren_modules::registration(&m.name).is_some();
        out.insert(
            m.node,
            Label {
                text: if implemented {
                    String::new()
                } else {
                    m.name.clone()
                },
                markup: false,
                min_length: num("min-length"),
                max_length: num("max-length"),
                align: c
                    .and_then(|c| c.get("align"))
                    .and_then(Value::as_f64)
                    .map(|v| v as f32),
                rotate: model.props.get(m.node).map(|p| p.rotate).unwrap_or(0),
                ..Default::default()
            },
        );
    }
    out
}

/// GTK button numbers from AppKit's: left, right, middle, back, forward.
fn gtk_button(appkit: isize) -> u8 {
    match appkit {
        0 => 1,
        1 => 3,
        2 => 2,
        3 => 8,
        4 => 9,
        n => (n + 1).clamp(0, 255) as u8,
    }
}

impl App {
    pub fn new(mtm: MainThreadMarker, sources: Sources) -> anyhow::Result<App> {
        let host = Host::new()?;
        noren_macos::theme::apply_appearance_override(mtm);
        let dark = noren_macos::theme::scheme(mtm) == noren_css::ColorScheme::Dark;
        let config_path = sources.config_path();
        let (config, config_files, error) =
            match config::load(config_path.as_deref(), sources.bar_filter.as_deref()) {
                Ok(l) => (l.value, l.files, None),
                Err(e) => {
                    // No last good config at startup: run the default and show the error.
                    tracing::error!("{e}; using the default config");
                    let l = config::load(None, None).expect("the bundled config parses");
                    let files = config_path.iter().cloned().collect();
                    (l.value, files, Some(e.to_string()))
                }
            };
        let style_path = sources.style_path(config_path.as_deref(), dark);
        tracing::info!(config = ?config_path, style = ?style_path, "resolved files");
        let sheet = config::load_style(style_path.as_deref());
        let mut styler = Styler::new(sheet, noren_macos::theme::scheme(mtm));
        styler.prefs = noren_macos::input::display_prefs(mtm);
        noren_modules::schedule::set_low_power(noren_macos::power::low_power_mode());
        styler.theme = noren_macos::theme::theme_colors(mtm);
        let (zones, claims) = tokio::sync::watch::channel(vec![]);
        host.handle()
            .spawn(noren_modules::niri::hold_exclusive_zones(claims));
        let mut app = App {
            mtm,
            sources,
            config_path,
            config_files,
            style_path,
            dark,
            config,
            styler,
            text: TextEngine::new(mtm),
            bars: vec![],
            host,
            _observer: None,
            screens_generation: 0,
            away: Default::default(),
            watched: vec![],
            error,
            told_reload: false,
            subscribers: vec![],
            zones,
        };
        app.rewatch();
        Ok(app)
    }

    /// Asks for Location once when a `network` module is configured: macOS only hands the
    /// Wi-Fi name to apps allowed to use it (NORE-301). Only possible from `Noren.app`.
    pub fn request_location(&self, mtm: MainThreadMarker) {
        use noren_core::permissions::{used, Permission};
        let Some((_, users)) = used(&self.config)
            .into_iter()
            .find(|(p, _)| *p == Permission::Location)
        else {
            return;
        };
        // NORE-111: asked only when a module needs it, and the log says why.
        for (name, need) in &users {
            tracing::info!("{name}: asking for Location: {}", need.reason());
        }
        use noren_macos::location;
        match location::request(mtm) {
            None => tracing::info!(
                "network: the Wi-Fi name needs Location, which only Noren.app can ask for \
                 (scripts/bundle.sh); showing essid-fallback"
            ),
            Some(location::Status::Authorized) => {}
            Some(s) if !location::services_enabled() => tracing::warn!(
                "network: Location Services is off (System Settings → Privacy & Security → \
                 Location Services), so the Wi-Fi name stays hidden ({s:?})"
            ),
            Some(s) => tracing::info!("network: Location authorization {s:?}"),
        }
    }

    pub fn start(&mut self, socket: PathBuf) {
        self._observer = Some(Observer::new(self.mtm, on_system_event));
        noren_modules::exec::prime_login_env();
        crate::ipc::start(&self.host.handle(), socket);
        self.rebuild();
    }

    /// The top-level options (the first bar's, as waybar reads them).
    pub fn bar_options(&self) -> noren_config::BarOptions {
        let first = match &self.config {
            Value::Array(a) => a.first().cloned().unwrap_or(Value::Null),
            v => v.clone(),
        };
        noren_config::BarOptions::from_config(&first)
    }

    fn rewatch(&mut self) {
        let mut files = self.config_files.clone();
        if let Some(s) = &self.style_path {
            files.push(s.clone());
        }
        // `@import`ed sheets too.
        let imports: Vec<PathBuf> = self
            .styler
            .user_sheet()
            .files
            .iter()
            .filter(|f| !files.contains(f))
            .cloned()
            .collect();
        files.extend(imports);
        self.watched = files
            .into_iter()
            .map(|f| {
                let t = mtime(&f);
                (f, t)
            })
            .collect();
    }

    /// Recreate every bar: displays or config changed. Module instances whose config didn't
    /// change keep running (NORE-210).
    pub fn rebuild(&mut self) {
        let mtm = self.mtm;
        // Toggles and runtime mode changes survive a rebuild.
        let kept: HashMap<String, (bool, Mode)> = self
            .bars
            .iter()
            .map(|b| (b.id.clone(), (b.vis.user_visible, b.vis.mode)))
            .collect();
        crate::tooltip::hide(self);
        self.bars.clear();
        let mut displays = noren_macos::display::displays(mtm);
        // makiwm's output names (NORE-72), when makiwm runs.
        let wm_outputs = noren_modules::niri::outputs();
        assign_names(&mut displays, &|d| {
            let f = d.frame;
            noren_modules::niri::match_output(&wm_outputs, (f.x, f.y, f.w, f.h), &d.name)
                .map(|o| o.name.clone())
        });
        let env = |k: &str| std::env::var(k).ok();
        for d in displays {
            let mut warnings = vec![];
            let configs: Vec<Value> =
                configs_for(&self.config, &OutputNames::of(&d), &env, &mut warnings)
                    .into_iter()
                    .cloned()
                    .collect();
            for w in warnings {
                tracing::warn!("{w}");
            }
            for config in configs {
                let model = BarModel::new(&config, &d);
                for w in &model.warnings {
                    tracing::warn!("{w}");
                }
                let labels = module_labels(&model, &config);
                let primary_h = noren_macos::display::primary_height(mtm);
                let window = BarWindow::new(mtm, d.frame, primary_h, 25);
                let mut renderer = Renderer::new(window.root_layer(), d.scale);
                renderer.style_dir = self
                    .style_path
                    .as_ref()
                    .and_then(|p| p.parent().map(Path::to_path_buf));
                let idx = self.bars.len();
                window.set_pointer_handler(Some(Box::new(move |e| {
                    with_app(|app| app.pointer(idx, e));
                })));
                let window_classes = model.tree.node(model.spec.window).classes.clone();
                let opts = noren_config::BarOptions::from_config(&config);
                let id = opts
                    .id
                    .clone()
                    .or(opts.name.clone())
                    .unwrap_or_else(|| format!("bar-{idx}"));
                let mut vis = Visibility::new(
                    opts.mode
                        .as_deref()
                        .and_then(Mode::parse)
                        .unwrap_or_default(),
                    opts.start_hidden,
                    config
                        .get("autohide")
                        .and_then(Value::as_bool)
                        .unwrap_or(false),
                );
                // ➕ `fullscreen: "hide"`: off the screen while an app is fullscreen there.
                vis.hide_in_fullscreen =
                    config.get("fullscreen").and_then(Value::as_str) == Some("hide");
                if let Some((user, mode)) = kept.get(&id) {
                    vis.user_visible = *user;
                    vis.mode = *mode;
                }
                self.bars.push(Bar {
                    model,
                    config,
                    display: d.clone(),
                    styles: vec![],
                    labels,
                    widgets: HashMap::new(),
                    window,
                    renderer,
                    layout: BarLayout::default(),
                    hovered: vec![],
                    bindings: vec![],
                    window_classes,
                    pressed: None,
                    scrolled: (0.0, 0.0),
                    error_node: None,
                    id,
                    vis,
                    on_screen: false,
                    fade: 0,
                    edge: Default::default(),
                    has_gaps: false,
                    through: false,
                    cursor: None,
                    drawers: vec![],
                    animator: Default::default(),
                    animating: false,
                    slider_values: vec![],
                    dragging: None,
                    zone: None,
                });
            }
        }
        if self.bars.is_empty() {
            tracing::warn!("no bar config matches any display (check `output`)");
        }
        for b in &mut self.bars {
            b.drawers = vec![(false, 0); b.model.drawers.len()];
            b.slider_values = vec![0.0; b.model.sliders.len()];
            for k in 0..b.model.drawers.len() {
                if b.model.drawers[k].start_open {
                    let d = b.model.drawers[k].clone();
                    b.drawers[k].0 = true;
                    b.model.props[d.revealer].visible = true;
                    mark_expanded(b, &d, true);
                }
            }
        }
        self.bind_modules();
        self.show_error();
        for i in 0..self.bars.len() {
            self.relayout(i);
            self.apply_visibility(i, false);
        }
        self.publish_zones();
        self.update_poll();
    }

    /// Tells makiwm what the bars reserve (NORE-432): per display, the union of its `exclusive`
    /// bars that reserve space now. Sent only when it changed.
    fn publish_zones(&self) {
        let mut claims: Vec<noren_modules::niri::ZoneClaim> = vec![];
        for b in &self.bars {
            let exclusive = b
                .config
                .get("exclusive")
                .and_then(Value::as_bool)
                .unwrap_or(true);
            let Some(z) = b.zone.filter(|_| exclusive && b.vis.reserves_space()) else {
                continue;
            };
            let f = b.display.frame;
            let i = match claims.iter().position(|c| c.display == b.display.name) {
                Some(i) => i,
                None => {
                    claims.push(noren_modules::niri::ZoneClaim {
                        display: b.display.name.clone(),
                        frame: (f.x, f.y, f.w, f.h),
                        ..Default::default()
                    });
                    claims.len() - 1
                }
            };
            let c = &mut claims[i];
            let u = noren_core::geometry::ExclusiveZone {
                top: c.top,
                right: c.right,
                bottom: c.bottom,
                left: c.left,
            }
            .union(z);
            (c.top, c.right, c.bottom, c.left) = (u.top, u.right, u.bottom, u.left);
        }
        self.zones.send_if_modified(|cur| {
            if *cur == claims {
                return false;
            }
            tracing::debug!(?claims, "exclusive zones");
            *cur = claims;
            true
        });
    }

    /// Shows or hides bar `i` per its visibility state, fading unless Reduce Motion is on
    /// (NORE-93).
    fn apply_visibility(&mut self, i: usize, animate: bool) {
        let mtm = self.mtm;
        let bar = &mut self.bars[i];
        let shown = bar.vis.shown();
        let layer = Layer::from_config(bar.config.get("layer").and_then(Value::as_str));
        let layer = if shown.on_top && layer == Layer::Bottom {
            Layer::Top
        } else {
            layer
        };
        let autohides = noren_macos::display::menubar_autohides();
        let placement_level = bar_frame(&bar.model.geometry, &bar.display, autohides, (0.0, 0.0))
            .menubar
            .level();
        bar.window.set_level(layer.window_level(placement_level));
        self.publish_zones();
        let bar = &mut self.bars[i];
        if shown.visible == bar.on_screen {
            return;
        }
        bar.on_screen = shown.visible;
        bar.fade += 1;
        let animate = animate && !noren_macos::input::reduce_motion(mtm);
        let id = bar.id.clone();
        for tx in &self.subscribers {
            let _ = tx.send(noren_ipc::Event::Visibility {
                bar: id.clone(),
                visible: shown.visible,
            });
        }
        let bar = &mut self.bars[i];
        if !animate {
            bar.window.set_alpha(1.0);
            if shown.visible {
                bar.window.show();
            } else {
                bar.window.hide();
            }
            return;
        }
        if shown.visible {
            bar.window.set_alpha(0.0);
            bar.window.show();
        }
        let (generation, to) = (bar.fade, if shown.visible { 1.0 } else { 0.0 });
        std::thread::spawn(move || {
            const STEPS: u32 = 8;
            for step in 1..=STEPS {
                std::thread::sleep(std::time::Duration::from_millis(15));
                let t = step as f64 / STEPS as f64;
                noren_macos::on_main(move |_| {
                    with_app(|app| {
                        let Some(bar) = app.bars.get(i) else { return };
                        if bar.fade != generation {
                            return;
                        }
                        let a = if to > 0.5 { t } else { 1.0 - t };
                        bar.window.set_alpha(a);
                        if step == STEPS && to < 0.5 {
                            bar.window.hide();
                            bar.window.set_alpha(1.0);
                        }
                    });
                });
            }
        });
    }

    /// Opens or closes drawer `k` of bar `i`, sliding over `transition-duration` (instant with
    /// Reduce Motion) (NORE-191).
    fn set_drawer(&mut self, i: usize, k: usize, open: bool) {
        let mtm = self.mtm;
        let bar = &mut self.bars[i];
        let d = bar.model.drawers[k].clone();
        bar.drawers[k].0 = open;
        bar.drawers[k].1 += 1;
        mark_expanded(bar, &d, open);
        let generation = bar.drawers[k].1;
        // The revealer's full size along its axis: lay out once with it open.
        let vertical = matches!(
            bar.model.props[d.revealer].kind,
            NodeKind::Box { vertical: true, .. }
        );
        let along = |r: noren_core::geometry::Rect| if vertical { r.h } else { r.w };
        let current = if bar.model.props[d.revealer].visible {
            bar.layout.rect(d.revealer).map(along).unwrap_or(0.0) as f32
        } else {
            0.0
        };
        let mut props = bar.model.props.clone();
        props[d.revealer].visible = true;
        props[d.revealer].reveal = None;
        let f = bar.window.frame();
        let full = {
            let mut m = Measurer {
                engine: &mut self.text,
                labels: &bar.labels,
            };
            let l = layout(
                &bar.model.tree,
                &bar.styles,
                &props,
                &bar.model.spec,
                (f.w as f32, f.h as f32),
                &mut m,
            );
            l.rect(d.revealer).map(along).unwrap_or(0.0) as f32
        };
        let (from, to) = if open {
            (current, full)
        } else {
            (current, 0.0)
        };
        let instant =
            d.duration_ms == 0 || noren_macos::input::reduce_motion(mtm) || (from - to).abs() < 0.5;
        if instant {
            bar.model.props[d.revealer].visible = open;
            bar.model.props[d.revealer].reveal = None;
            self.relayout(i);
            return;
        }
        bar.model.props[d.revealer].visible = true;
        bar.model.props[d.revealer].reveal = Some(from);
        self.relayout(i);
        let duration = std::time::Duration::from_millis(d.duration_ms as u64);
        std::thread::spawn(move || {
            let start = std::time::Instant::now();
            loop {
                std::thread::sleep(std::time::Duration::from_millis(16));
                let t = (start.elapsed().as_secs_f32() / duration.as_secs_f32()).min(1.0);
                let done = t >= 1.0;
                let alive = std::sync::Arc::new(AtomicBool::new(true));
                let alive2 = alive.clone();
                noren_macos::on_main(move |_| {
                    let ran = with_app(|app| {
                        let Some(bar) = app.bars.get_mut(i) else {
                            return;
                        };
                        if bar.drawers.get(k).map(|x| x.1) != Some(generation) {
                            alive2.store(false, Ordering::Relaxed);
                            return;
                        }
                        // Ease out, like GTK's revealer.
                        let e = 1.0 - (1.0 - t).powi(3);
                        let p = &mut bar.model.props[d.revealer];
                        if done {
                            p.reveal = None;
                            p.visible = open;
                        } else {
                            p.reveal = Some(from + (to - from) * e);
                        }
                        app.relayout(i);
                    });
                    if !ran {
                        alive2.store(false, Ordering::Relaxed);
                    }
                });
                if done || !alive.load(Ordering::Relaxed) {
                    return;
                }
            }
        });
    }

    /// Whether the poller has anything to do.
    fn update_poll(&self) {
        POLL.store(
            self.bars
                .iter()
                .any(|b| b.vis.needs_polling() || b.has_gaps),
            Ordering::Relaxed,
        );
        FULLSCREEN_POLL.store(
            self.bars.iter().any(|b| b.vis.hide_in_fullscreen),
            Ordering::Relaxed,
        );
        wake(&VISIBILITY_THREAD);
    }

    /// `fullscreen: "hide"`: hides each bar whose display a window fills (`windows`: other
    /// apps' visible normal windows, from the poller thread).
    pub fn update_fullscreen(&mut self, windows: &[noren_core::geometry::Rect]) {
        for i in 0..self.bars.len() {
            let b = &self.bars[i];
            if !b.vis.hide_in_fullscreen {
                continue;
            }
            let d = &b.display;
            let full = windows
                .iter()
                .any(|w| visibility::fills_display(*w, d.frame, d.notch_height()));
            if full != b.vis.fullscreen {
                tracing::debug!(bar = %b.id, full, "fullscreen changed");
                self.bars[i].vis.fullscreen = full;
                self.apply_visibility(i, true);
            }
        }
    }

    /// Whether a bar-local point is over something that takes clicks: a module or a node with
    /// a background (NORE-62). Gaps between floating islands are not.
    fn solid_at(bar: &Bar, x: f64, y: f64) -> bool {
        bar.model.tree.preorder().into_iter().any(|n| {
            let Some(r) = bar.layout.rect(n) else {
                return false;
            };
            if !(x >= r.x && x < r.x + r.w && y >= r.y && y < r.y + r.h) {
                return false;
            }
            if bar.model.module_at(n).is_some() || Some(n) == bar.error_node {
                return true;
            }
            bar.styles
                .get(n)
                .and_then(Option::as_ref)
                .is_some_and(|st| {
                    (st.background_color.a > 0.0
                        && n != bar.model.spec.window
                        && n != bar.model.spec.main)
                        || !st.background_image.is_empty()
                        || st.border_width.horizontal() > 0.0 && n != bar.model.spec.window
                })
        })
    }

    /// Hide mode's ⌘, autohide's pointer and click-through gaps, polled while some bar needs
    /// them (NORE-62/90/92).
    pub fn poll_visibility(&mut self) {
        let mtm = self.mtm;
        let held = noren_macos::input::command_held(mtm);
        let primary_h = noren_macos::display::primary_height(mtm);
        let pointer = noren_macos::input::pointer(mtm, primary_h);
        // NORE-452: poll fast only when it matters (⌘-hide mode, or the pointer near a bar).
        const NEAR: f64 = 150.0;
        let fast = self.bars.iter().any(|b| {
            let f = b.window.frame();
            b.vis.mode == Mode::Hide
                || (pointer.0 > f.x - NEAR
                    && pointer.0 < f.x + f.w + NEAR
                    && pointer.1 > f.y - NEAR
                    && pointer.1 < f.y + f.h + NEAR)
        });
        POLL_FAST.store(fast, Ordering::Relaxed);
        for i in 0..self.bars.len() {
            let b = &mut self.bars[i];
            let f = b.window.frame();
            if b.has_gaps && b.on_screen {
                let (lx, ly) = (pointer.0 - f.x, pointer.1 - f.y);
                let inside = lx >= 0.0 && ly >= 0.0 && lx < f.w && ly < f.h;
                let passthrough = b
                    .config
                    .get("passthrough")
                    .and_then(Value::as_bool)
                    .unwrap_or(false);
                let through = passthrough || (inside && !Self::solid_at(b, lx, ly));
                if inside && through != b.through {
                    b.through = through;
                    b.window.set_click_through(through);
                }
            }
            if !b.vis.needs_polling() {
                continue;
            }
            let d = b.display.frame;
            let raw = visibility::pointer_near(pointer, (f.x, f.y, f.w, f.h), (d.x, d.y, d.w, d.h));
            let near = b.edge.update(raw, std::time::Instant::now());
            let reset = b.config.get("modifier-reset").and_then(Value::as_str) == Some("release");
            // `release`: stay revealed while the pointer is on the bar after ⌘ goes up.
            let held_now = held || (reset && b.vis.modifier_held && near);
            if b.vis.modifier_held != held_now || b.vis.pointer_near != near {
                b.vis.modifier_held = held_now;
                b.vis.pointer_near = near;
                self.apply_visibility(i, true);
            }
        }
    }

    /// `toggle` / `show` / `hide` / a mode name, for one bar (`--bar`) or all (NORE-396).
    pub fn visibility_action(&mut self, bar: Option<&str>, action: &str) -> Result<(), String> {
        let targets: Vec<usize> = (0..self.bars.len())
            .filter(|i| bar.is_none_or(|b| self.bars[*i].id == b))
            .collect();
        if targets.is_empty() {
            return Err(match bar {
                Some(b) => format!("no bar has id {b:?}"),
                None => "no bars are running".into(),
            });
        }
        for i in targets {
            if !visibility::apply_action(&mut self.bars[i].vis, action) {
                return Err(format!("unknown action {action:?} (toggle, show, hide, dock, hide, invisible, overlay)"));
            }
            self.apply_visibility(i, true);
        }
        self.update_poll();
        Ok(())
    }

    /// Starts (or reuses) an instance for every implemented module on every bar and binds the
    /// slots to them.
    fn bind_modules(&mut self) {
        let mut outputs = vec![];
        let mut slots = vec![];
        for (b, bar) in self.bars.iter().enumerate() {
            outputs.push(OutputInfo {
                name: bar.display.name.clone(),
                connector: bar.display.connector.clone(),
                display_id: bar.display.id,
            });
            for (s, m) in bar.model.modules.iter().enumerate() {
                if let Some(r) = noren_modules::registration(&m.name) {
                    slots.push((b, s, r));
                }
            }
        }
        let null = Value::Null;
        let wants: Vec<Want> = slots
            .iter()
            .map(|(b, s, r)| {
                let bar = &self.bars[*b];
                let name = bar.model.modules[*s].name.as_str();
                Want {
                    name,
                    config: bar.config.get(name).unwrap_or(&null),
                    output: &outputs[*b],
                    registration: r,
                }
            })
            .collect();
        let ids = self.host.sync(&wants);
        for ((b, s, _), id) in slots.into_iter().zip(ids) {
            let bar = &mut self.bars[b];
            let node = bar.model.modules[s].node;
            let base_classes = bar.model.tree.node(node).classes.clone();
            bar.bindings.push(Binding {
                slot: s,
                id,
                base_classes,
                tooltip: None,
                bar_classes: vec![],
                children: vec![],
            });
            // Hidden until the module publishes (waybar shows nothing before the first update).
            let wrapper = bar.model.modules[s].wrapper;
            bar.model.props[wrapper].visible = false;
        }
        // Output that arrived before these bars existed.
        let known: Vec<(InstanceId, Content)> = self
            .bars
            .iter()
            .flat_map(|b| b.bindings.iter().map(|x| x.id))
            .filter_map(|id| self.host.last(id).map(|c| (id, c.clone())))
            .collect();
        for (id, c) in known {
            for bar in &mut self.bars {
                apply(bar, id, &c);
            }
        }
    }

    /// Applies module output published since the last call (called on the main thread by the
    /// host's sink).
    pub fn apply_updates(&mut self) {
        let updates = self.host.sink.take();
        if updates.is_empty() {
            return;
        }
        let mut dirty = vec![false; self.bars.len()];
        for (id, content) in &updates {
            self.host.remember(*id, content);
            for (i, bar) in self.bars.iter_mut().enumerate() {
                dirty[i] |= apply(bar, *id, content);
            }
        }
        for (i, d) in dirty.into_iter().enumerate() {
            if d {
                self.relayout(i);
            }
        }
        crate::tooltip::refresh(self);
        if !self.subscribers.is_empty() {
            let states = self.module_states();
            let events: Vec<noren_ipc::Event> = states
                .into_iter()
                .filter(|(id, _)| updates.contains_key(id))
                .map(|(_, m)| noren_ipc::Event::Module(m))
                .collect();
            self.subscribers
                .retain(|tx| events.iter().all(|e| tx.send(e.clone()).is_ok()));
        }
    }

    /// Every bound instance with the bars showing it and its last output.
    fn module_states(&self) -> Vec<(InstanceId, noren_ipc::ModuleState)> {
        let mut out: Vec<(InstanceId, noren_ipc::ModuleState)> = vec![];
        for bar in &self.bars {
            for b in &bar.bindings {
                if let Some((_, m)) = out.iter_mut().find(|(id, _)| *id == b.id) {
                    if !m.bars.contains(&bar.id) {
                        m.bars.push(bar.id.clone());
                    }
                    continue;
                }
                let c = self.host.last(b.id);
                out.push((
                    b.id,
                    noren_ipc::ModuleState {
                        name: bar.model.modules[b.slot].name.clone(),
                        bars: vec![bar.id.clone()],
                        visible: c.is_some_and(|c| c.visible),
                        text: c.map(|c| c.text.clone()).unwrap_or_default(),
                        tooltip: c.and_then(|c| c.tooltip.as_ref()).map(|t| t.text.clone()),
                        classes: c.map(|c| c.classes.clone()).unwrap_or_default(),
                        updates_per_minute: self.host.sink.updates_per_minute(b.id),
                    },
                ));
            }
        }
        out
    }

    /// Instances whose config name or type is `module` (`battery#bat2`, `battery`,
    /// `custom/media`).
    fn instances_named(&self, module: &str) -> Vec<InstanceId> {
        let mut ids: Vec<InstanceId> = self
            .host
            .running()
            .into_iter()
            .filter(|(_, name)| {
                let r = noren_core::ModuleRef::parse(name);
                name == module || r.kind == module || r.base() == module
            })
            .map(|(id, _)| id)
            .collect();
        ids.dedup();
        ids
    }

    /// Answers one control request (NORE-396–398).
    pub fn handle_request(&mut self, req: noren_ipc::Request) -> noren_ipc::Reply {
        use noren_ipc::{Reply, Request, Response};
        let ok = Reply::Ok(Response::Handled);
        let vis = |app: &mut App, bar: Option<String>, action: &str| match app
            .visibility_action(bar.as_deref(), action)
        {
            Ok(()) => Reply::Ok(Response::Handled),
            Err(e) => Reply::Err(e),
        };
        match req {
            Request::Version => Reply::Ok(Response::Version(format!(
                "noren {}",
                env!("CARGO_PKG_VERSION")
            ))),
            Request::Protocol => Reply::Ok(Response::Protocol(noren_ipc::PROTOCOL_VERSION)),
            Request::Reload => {
                self.reload();
                let error = self.error.clone();
                for tx in &self.subscribers {
                    let _ = tx.send(noren_ipc::Event::Reloaded {
                        error: error.clone(),
                    });
                }
                match error {
                    Some(e) => Reply::Err(format!(
                        "reloaded with errors (keeping the last good config): {e}"
                    )),
                    None => ok,
                }
            }
            Request::Toggle { bar } => vis(self, bar, "toggle"),
            Request::Show { bar } => vis(self, bar, "show"),
            Request::Hide { bar } => vis(self, bar, "hide"),
            Request::SetMode { bar, mode } => {
                if Mode::parse(&mode).is_none() {
                    return Reply::Err(format!(
                        "unknown mode {mode:?} (dock, hide, invisible, overlay)"
                    ));
                }
                vis(self, bar, &mode)
            }
            Request::Signal { number } => {
                self.host.broadcast(&Command::Signal(number));
                ok
            }
            Request::Update { module } => {
                let ids = match &module {
                    Some(m) => self.instances_named(m),
                    None => self.host.running().into_iter().map(|(id, _)| id).collect(),
                };
                if ids.is_empty() {
                    return Reply::Err(format!(
                        "no running module {:?}",
                        module.unwrap_or_default()
                    ));
                }
                for id in ids {
                    self.host.send(id, Command::Refresh);
                }
                ok
            }
            Request::Set { module, value } => {
                if !value.is_object() {
                    return Reply::Err("value must be a JSON object like {\"text\": \"…\"}".into());
                }
                let ids = self.instances_named(&module);
                if ids.is_empty() {
                    return Reply::Err(format!("no running module {module:?}"));
                }
                for id in ids {
                    self.host.send(id, Command::Set(value.clone()));
                }
                ok
            }
            Request::Action { module, action } => {
                let ids = self.instances_named(&module);
                if ids.is_empty() {
                    return Reply::Err(format!("no running module {module:?}"));
                }
                for id in ids {
                    self.host.send(id, Command::Action(action.clone()));
                }
                ok
            }
            Request::Menu { module, bar } => {
                let found = self.bars.iter().enumerate().find_map(|(i, b)| {
                    if bar.as_deref().is_some_and(|id| b.id != id) {
                        return None;
                    }
                    b.model
                        .modules
                        .iter()
                        .any(|m| m.name == module)
                        .then(|| b.config.get(&module).cloned().map(|c| (i, c)))
                        .flatten()
                });
                match found {
                    Some((i, c)) if c.get("menu-file").is_some() => {
                        self.open_menu(i, &module, &c);
                        ok
                    }
                    Some(_) => Reply::Err(format!("{module} has no menu-file")),
                    None => Reply::Err(format!("no module {module:?} on a bar")),
                }
            }
            Request::List => Reply::Ok(Response::Modules(
                self.module_states().into_iter().map(|(_, m)| m).collect(),
            )),
            Request::State => Reply::Ok(Response::State(noren_ipc::State {
                version: env!("CARGO_PKG_VERSION").into(),
                protocol: noren_ipc::PROTOCOL_VERSION,
                config: self.config_path.clone(),
                style: self.style_path.clone(),
                error: self.error.clone(),
                bars: self
                    .bars
                    .iter()
                    .map(|b| noren_ipc::BarState {
                        id: b.id.clone(),
                        display: b.display.name.clone(),
                        visible: b.on_screen,
                        mode: b.vis.mode.name().into(),
                    })
                    .collect(),
                modules: self.module_states().into_iter().map(|(_, m)| m).collect(),
            })),
            Request::Screenshot { path, bar } => {
                let Some(b) = self
                    .bars
                    .iter()
                    .find(|b| bar.as_deref().is_none_or(|id| b.id == id))
                else {
                    return Reply::Err(format!("no bar {}", bar.unwrap_or_default()));
                };
                match b.renderer.snapshot() {
                    Some((w, h, mut px)) => {
                        if noren_macos::tray::write_png(Path::new(&path), &mut px, w, h) {
                            ok
                        } else {
                            Reply::Err(format!("couldn't write {path}"))
                        }
                    }
                    None => Reply::Err("the bar has no size yet".into()),
                }
            }
            Request::Debug { layout } => {
                for b in &mut self.bars {
                    b.renderer.set_debug_layout(layout);
                }
                self.relayout_all();
                Reply::Ok(Response::Handled)
            }
            Request::Inspect { bar, selectors } => {
                let Some(b) = self
                    .bars
                    .iter()
                    .find(|b| bar.as_deref().is_none_or(|id| b.id == id))
                else {
                    return Reply::Err(format!("no bar {:?}", bar.unwrap_or_default()));
                };
                if selectors {
                    // The bar's nodes plus the tooltip window's.
                    let sheet = self.styler.user_sheet();
                    let mut cov = sheet.coverage(&b.model.tree);
                    let tip = sheet.coverage(&crate::tooltip::style_tree().0);
                    for (c, t) in cov.iter_mut().zip(tip) {
                        c.now += t.now;
                        c.any_state += t.any_state;
                    }
                    return Reply::Ok(Response::Tree(noren_css::coverage_report(&cov)));
                }
                Reply::Ok(Response::Tree(inspect(b)))
            }
            Request::Subscribe => Reply::Err("subscribe is handled by the server".into()),
        }
    }

    /// Shows (or clears) the error strip: a `label#noren-error.error` first in
    /// `modules-left`, with the message in its tooltip.
    fn show_error(&mut self) {
        let msg = self.error.clone();
        for bar in &mut self.bars {
            if let Some(n) = bar.error_node.take() {
                bar.model.tree.remove(n);
                bar.labels.remove(&n);
            }
            let Some(msg) = &msg else { continue };
            let n = bar.model.tree.append(bar.model.spec.left, "label");
            bar.model.tree.set_id(n, Some("noren-error"));
            bar.model.tree.set_classes(n, &["module", "error"]);
            if bar.model.props.len() <= n {
                bar.model.props.resize(n + 1, Default::default());
            }
            bar.model.props[n] = noren_core::layout::NodeProps {
                kind: NodeKind::Leaf,
                ..Default::default()
            };
            let first_line = msg.lines().next().unwrap_or_default();
            bar.labels.insert(
                n,
                Label {
                    text: format!("⚠ {first_line}"),
                    markup: false,
                    min_length: None,
                    max_length: Some(60),
                    align: None,
                    rotate: 0,
                    ..Default::default()
                },
            );
            bar.error_node = Some(n);
        }
    }

    /// The tooltip for the module under `node`, if it has one.
    pub fn tooltip_at(&self, bar: usize, node: NodeId) -> Option<TooltipContent> {
        let b = self.bars.get(bar)?;
        if Some(node) == b.error_node {
            return self.error.clone().map(|text| TooltipContent {
                text,
                markup: false,
            });
        }
        if let Some(t) = b.widgets.get(&node).and_then(|w| w.tooltip.clone()) {
            return Some(t);
        }
        b.bindings
            .iter()
            .find(|x| {
                let m = &b.model.modules[x.slot];
                m.node == node || m.wrapper == node
            })
            .and_then(|x| x.tooltip.clone())
    }

    /// A node's rect (bar-local, top-left origin), the bar window's frame, the display's
    /// frame (global, top-left origin) and its scale.
    pub fn node_frame(
        &self,
        bar: usize,
        node: NodeId,
    ) -> Option<(
        noren_core::geometry::Rect,
        noren_core::geometry::Rect,
        noren_core::geometry::Rect,
        f64,
    )> {
        let b = self.bars.get(bar)?;
        Some((
            b.layout.rect(node)?,
            b.window.frame(),
            b.display.frame,
            b.display.scale,
        ))
    }

    /// The user's style sheet.
    pub fn user_sheet(&self) -> &noren_css::Stylesheet {
        self.styler.user_sheet()
    }

    /// Lends the styler and text engine (the tooltip styles and draws with them).
    pub fn with_styler(&mut self, f: impl FnOnce(&Styler, &mut TextEngine)) {
        f(&self.styler, &mut self.text)
    }

    /// The deepest hovered node that is a module (or the error strip).
    pub fn hovered_module(&self, bar: usize) -> Option<NodeId> {
        let b = self.bars.get(bar)?;
        // A child widget with its own tooltip (a workspace's window icon) wins.
        if let Some(n) = b
            .hovered
            .iter()
            .rev()
            .find(|n| b.widgets.get(n).is_some_and(|w| w.tooltip.is_some()))
        {
            return Some(*n);
        }
        b.hovered
            .iter()
            .rev()
            .copied()
            .find(|n| {
                Some(*n) == b.error_node
                    || b.model
                        .module_at(*n)
                        .is_some_and(|m| !m.kind.starts_with("group/"))
            })
            .map(|n| b.model.module_at(n).map(|m| m.node).unwrap_or(n))
    }

    pub fn mtm(&self) -> MainThreadMarker {
        self.mtm
    }

    /// Restyle, measure, place and draw bar `i`.
    fn relayout(&mut self, i: usize) {
        // NORE-446: a whole relayout (restyle, layout, render) should stay far under a frame.
        let started = std::time::Instant::now();
        self.relayout_inner(i);
        self.publish_zones();
        let took = started.elapsed();
        if took > std::time::Duration::from_millis(8) {
            tracing::warn!(
                bar = i,
                ?took,
                "slow relayout (budget 8 ms, docs/performance.md)"
            );
        } else {
            tracing::trace!(bar = i, ?took, "relayout");
        }
    }

    fn relayout_inner(&mut self, i: usize) {
        let mtm = self.mtm;
        let autohides = noren_macos::display::menubar_autohides();
        let primary_h = noren_macos::display::primary_height(mtm);
        let reduce = noren_macos::input::reduce_motion(mtm);
        let bar = &mut self.bars[i];
        self.styler.display = Some(bar.display.name.clone());
        restyle_animated(&self.styler, bar, reduce);
        let mut m = Measurer {
            engine: &mut self.text,
            labels: &bar.labels,
        };
        let content = natural_size(
            &bar.model.tree,
            &bar.styles,
            &bar.model.props,
            &bar.model.spec,
            &mut m,
        );
        let placement = bar_frame(
            &bar.model.geometry,
            &bar.display,
            autohides,
            (content.0 as f64, content.1 as f64),
        );
        for w in &placement.warnings {
            tracing::warn!("{w}");
        }
        if bar.model.apply_placement(&placement) {
            restyle_animated(&self.styler, bar, reduce);
        }
        bar.zone = Some(noren_core::geometry::ExclusiveZone::for_bar(
            bar.model.geometry.position,
            placement.frame,
            &bar.display,
        ));
        let mut m = Measurer {
            engine: &mut self.text,
            labels: &bar.labels,
        };
        let size = (placement.frame.w as f32, placement.frame.h as f32);
        bar.layout = layout(
            &bar.model.tree,
            &bar.styles,
            &bar.model.props,
            &bar.model.spec,
            size,
            &mut m,
        );
        // Sliders: size each highlight for its value in the trough just laid out, and lay out
        // again if that changed anything.
        let mut again = false;
        for (k, sl) in bar.model.sliders.iter().enumerate() {
            let (Some(tr), Some(kr)) = (bar.layout.rect(sl.trough), bar.layout.rect(sl.knob))
            else {
                continue;
            };
            let st = |n: NodeId| bar.styles.get(n).cloned().flatten().unwrap_or_default();
            let (ts, ks) = (st(sl.trough), st(sl.knob));
            let (len, knob) = if sl.vertical {
                (
                    tr.h as f32 - ts.padding.vertical() - ts.border_width.vertical(),
                    kr.h as f32 + ks.margin.vertical(),
                )
            } else {
                (
                    tr.w as f32 - ts.padding.horizontal() - ts.border_width.horizontal(),
                    kr.w as f32 + ks.margin.horizontal(),
                )
            };
            let want = noren_core::bar::Slider::highlight_len(
                bar.slider_values.get(k).copied().unwrap_or(0.0),
                len,
                knob,
            );
            let p = &mut bar.model.props[sl.highlight];
            if p.reveal.is_none_or(|r| (r - want).abs() > 0.5) {
                p.reveal = Some(want);
                again = true;
            }
        }
        if again {
            let mut m = Measurer {
                engine: &mut self.text,
                labels: &bar.labels,
            };
            bar.layout = layout(
                &bar.model.tree,
                &bar.styles,
                &bar.model.props,
                &bar.model.spec,
                size,
                &mut m,
            );
        }
        let layer = Layer::from_config(bar.config.get("layer").and_then(Value::as_str));
        let layer = if bar.vis.shown().on_top && layer == Layer::Bottom {
            Layer::Top
        } else {
            layer
        };
        bar.window
            .set_level(layer.window_level(placement.menubar.level()));
        let passthrough = bar
            .config
            .get("passthrough")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        // A transparent window and main box: clicks between islands go to the windows below.
        let clear = |n: NodeId| {
            bar.styles
                .get(n)
                .and_then(Option::as_ref)
                .is_some_and(|st| st.background_color.a == 0.0 && st.background_image.is_empty())
        };
        bar.has_gaps = !passthrough && clear(bar.model.spec.window) && clear(bar.model.spec.main);
        if !bar.has_gaps {
            bar.through = passthrough;
            bar.window.set_click_through(passthrough);
        }
        bar.window.set_frame(placement.frame, primary_h);
        // `-noren-backdrop-blur` / `-noren-material` (NORE-172).
        let backdrops: Vec<(noren_core::geometry::Rect, f64, Option<String>)> = bar
            .model
            .tree
            .preorder()
            .into_iter()
            .filter_map(|n| {
                let st = bar.styles.get(n)?.as_ref()?;
                if st.backdrop_blur <= 0.0 && st.material.is_none() {
                    return None;
                }
                let r = bar.layout.rect(n)?;
                let radius = match st.border_radius[0].0 {
                    noren_css::values::Length::Px(v) => v as f64,
                    noren_css::values::Length::Em(v) | noren_css::values::Length::Rem(v) => {
                        (v * st.font_size) as f64
                    }
                    noren_css::values::Length::Percent(p) => p as f64 / 100.0 * r.w.min(r.h),
                };
                Some((r, radius.min(r.w.min(r.h) / 2.0), st.material.clone()))
            })
            .collect();
        bar.window.set_backdrops(&backdrops);
        bar.renderer.set_scale(bar.display.scale);
        bar.renderer.render(
            &bar.model.tree,
            &bar.styles,
            &bar.layout,
            &bar.labels,
            &mut self.text,
        );
        self.update_accessibility(i);
        self.update_poll();
    }

    /// VoiceOver's view of bar `i` (NORE-485): every shown module, and each child widget of
    /// box modules (workspace buttons, tray items), with its text, tooltip and frame. A press
    /// clicks the element's center through the normal pointer path.
    fn update_accessibility(&mut self, i: usize) {
        let bar = &self.bars[i];
        let tree = &bar.model.tree;
        let plain = |text: &str, markup: bool| {
            let t = if markup {
                noren_format::markup::parse(text)
                    .map(|r| noren_format::markup::plain_text(&r))
                    .unwrap_or_else(|_| text.to_string())
            } else {
                text.to_string()
            };
            t.trim().to_string()
        };
        // A node's own label, or the first one under it.
        let label_under = |n: NodeId| {
            let mut stack = vec![n];
            while let Some(n) = stack.pop() {
                if let Some(l) = bar.labels.get(&n) {
                    let t = plain(&l.text, l.markup);
                    if !t.is_empty() {
                        return Some(t);
                    }
                }
                stack.extend(tree.children(n).iter().rev());
            }
            None
        };
        let mut items = vec![];
        for b in &bar.bindings {
            let m = &bar.model.modules[b.slot];
            if !bar.model.props[m.wrapper].visible {
                continue;
            }
            let Some(r) = bar.layout.rect(m.node) else {
                continue;
            };
            let tooltip = b
                .tooltip
                .as_ref()
                .map(|t| plain(&t.text, t.markup))
                .filter(|t| !t.is_empty());
            if noren_core::bar::is_box_module(&m.kind) {
                for (n, w) in &bar.widgets {
                    let inside =
                        std::iter::successors(Some(*n), |c| tree.parent(*c)).any(|a| a == m.node);
                    let Some(wr) = bar.layout.rect(*n).filter(|_| inside) else {
                        continue;
                    };
                    let tip = w
                        .tooltip
                        .as_ref()
                        .map(|t| plain(&t.text, t.markup))
                        .filter(|t| !t.is_empty());
                    let Some(label) = label_under(*n).or(tip.clone()) else {
                        continue;
                    };
                    items.push(noren_macos::a11y::AxItem {
                        label,
                        help: tip,
                        rect: (wr.x, wr.y, wr.w, wr.h),
                        button: w.key.is_some(),
                    });
                }
                continue;
            }
            let Some(label) = label_under(m.node).or(tooltip.clone()) else {
                continue;
            };
            let cfg = bar.config.get(&m.name);
            let button = noren_core::bar::clicks_are_actions(&m.kind)
                || cfg
                    .and_then(Value::as_object)
                    .is_some_and(|c| c.keys().any(|k| k.starts_with("on-click")));
            items.push(noren_macos::a11y::AxItem {
                label,
                help: tooltip,
                rect: (r.x, r.y, r.w, r.h),
                button,
            });
        }
        // Reading order: left to right (top to bottom on vertical bars).
        items.sort_by(|a, b| (a.rect.0 + a.rect.1).total_cmp(&(b.rect.0 + b.rect.1)));
        let centers: Vec<(f64, f64)> = items
            .iter()
            .map(|it| (it.rect.0 + it.rect.2 / 2.0, it.rect.1 + it.rect.3 / 2.0))
            .collect();
        let press: noren_macos::a11y::PressHandler = std::rc::Rc::new(move |k: usize| {
            let Some(&(x, y)) = centers.get(k) else {
                return;
            };
            with_app(|app| {
                let (button, clicks) = (0, 1);
                app.pointer(
                    i,
                    PointerEvent::Down {
                        x,
                        y,
                        button,
                        clicks,
                    },
                );
                app.pointer(
                    i,
                    PointerEvent::Up {
                        x,
                        y,
                        button,
                        clicks,
                    },
                );
            });
        });
        let label = noren_core::i18n::tr("bar-accessibility-label", &[("id", &bar.id)]);
        bar.window.set_accessibility(&label, items, press);
    }

    /// The cursor for what's under the pointer: the innermost CSS `cursor`, else the module's
    /// `cursor` option (`true` = pointer), else the arrow (NORE-243).
    fn update_cursor(&mut self, i: usize) {
        let mtm = self.mtm;
        let bar = &mut self.bars[i];
        let css = bar.hovered.iter().rev().find_map(|n| {
            bar.styles
                .get(*n)
                .and_then(Option::as_ref)
                .and_then(|st| st.cursor.clone())
        });
        let option = || {
            let m = bar
                .hovered
                .iter()
                .rev()
                .find_map(|n| bar.model.module_at(*n))?;
            match bar.config.get(&m.name)?.get("cursor")? {
                Value::Bool(true) | Value::Number(_) => Some("pointer".to_string()),
                Value::String(s) => Some(s.clone()),
                _ => None,
            }
        };
        let want = css.or_else(option);
        if want != bar.cursor {
            noren_macos::input::set_cursor(mtm, want.as_deref());
            bar.cursor = want;
        }
    }

    /// One animation frame: restyle around the running animations, then repaint, or relayout
    /// if a layout property moved (NORE-189).
    fn animation_frame(&mut self, i: usize) {
        let reduce = noren_macos::input::reduce_motion(self.mtm);
        let bar = &mut self.bars[i];
        let before = bar.styles.clone();
        restyle_animated(&self.styler, bar, reduce);
        let moved = bar.styles.iter().zip(&before).any(|(a, b)| match (a, b) {
            (Some(a), Some(b)) => noren_css::anim::layout_differs(a, b),
            _ => false,
        }) || bar.styles.len() != before.len();
        if moved {
            self.relayout(i);
            return;
        }
        bar.renderer.render(
            &bar.model.tree,
            &bar.styles,
            &bar.layout,
            &bar.labels,
            &mut self.text,
        );
    }

    fn relayout_all(&mut self) {
        for i in 0..self.bars.len() {
            self.relayout(i);
        }
    }

    /// Pointer input: `:hover` follows the pointer (GTK prelight), clicks and scrolls go to
    /// the module under the pointer (NORE-237).
    fn pointer(&mut self, i: usize, e: PointerEvent) {
        let Some(bar) = self.bars.get_mut(i) else {
            return;
        };
        let hovered: Vec<NodeId> = match e {
            PointerEvent::Moved { x, y }
            | PointerEvent::Dragged { x, y }
            | PointerEvent::Down { x, y, .. }
            | PointerEvent::Up { x, y, .. }
            | PointerEvent::Scroll { x, y, .. } => bar
                .model
                .tree
                .preorder()
                .into_iter()
                .filter(|n| {
                    bar.layout
                        .rect(*n)
                        .is_some_and(|r| x >= r.x && x < r.x + r.w && y >= r.y && y < r.y + r.h)
                })
                .collect(),
            PointerEvent::Exited => vec![],
        };
        let mut changed = false;
        // Modules the pointer left get a `pointer-leave` event (GTK leave-notify: the clock
        // resets its calendar shift on it).
        let left: Vec<InstanceId> = bar
            .bindings
            .iter()
            .filter(|b| {
                let m = &bar.model.modules[b.slot];
                let was = |v: &[NodeId]| v.contains(&m.node) || v.contains(&m.wrapper);
                was(&bar.hovered) && !was(&hovered)
            })
            .map(|b| b.id)
            .collect();
        for id in left {
            self.host.send(
                id,
                Command::Event {
                    name: "pointer-leave".into(),
                    ran_command: false,
                    target: None,
                },
            );
        }
        let Some(bar) = self.bars.get_mut(i) else {
            return;
        };
        if hovered != bar.hovered {
            for n in bar.hovered.iter().filter(|n| !hovered.contains(n)) {
                if bar.model.tree.is_alive(*n) {
                    bar.model.tree.set_state(*n, state::HOVER, false);
                }
            }
            for n in hovered.iter().filter(|n| !bar.hovered.contains(n)) {
                bar.model.tree.set_state(*n, state::HOVER, true);
            }
            bar.hovered = hovered;
            changed = true;
        }
        // The innermost module under the pointer (a module inside a group before the group).
        let module = bar.hovered.iter().rev().find_map(|n| {
            bar.model
                .modules
                .iter()
                .position(|m| m.node == *n || m.wrapper == *n)
        });
        // Drawers open while the pointer is over their group (NORE-390/392): the group's
        // wrapper rect covers the gaps between children, so moving across them doesn't flicker.
        let b0 = &self.bars[i];
        let hover: Vec<(usize, bool, bool)> = b0
            .model
            .drawers
            .iter()
            .enumerate()
            .map(|(k, d)| {
                let over = b0.hovered.contains(&b0.model.modules[d.group].wrapper);
                (k, over, d.click_to_reveal)
            })
            .collect();
        for (k, over, click) in hover {
            let open = self.bars[i].drawers[k].0;
            let delay = self.bars[i].model.drawers[k].reveal_delay_ms;
            if over && !open && !click && delay > 0 {
                // `reveal-delay`: open only if still hovered after the delay.
                let generation = self.bars[i].drawers[k].1;
                std::thread::spawn(move || {
                    std::thread::sleep(std::time::Duration::from_millis(delay as u64));
                    noren_macos::on_main(move |_| {
                        with_app(|app| {
                            let Some(b) = app.bars.get(i) else { return };
                            let Some(d) = b.model.drawers.get(k) else {
                                return;
                            };
                            let still = b.hovered.contains(&b.model.modules[d.group].wrapper);
                            if still && !b.drawers[k].0 && b.drawers[k].1 == generation {
                                app.set_drawer(i, k, true);
                            }
                        });
                    });
                });
            } else if !click && over != open {
                self.set_drawer(i, k, over);
            } else if !over && open && click {
                // waybar keeps a click-revealed drawer open on leave.
            }
        }
        if let (PointerEvent::Down { button: 0, .. }, Some(s)) = (e, module) {
            let toggle = self.bars[i]
                .model
                .drawers
                .iter()
                .position(|d| d.click_to_reveal && d.leader == s);
            if let Some(k) = toggle {
                let open = self.bars[i].drawers[k].0;
                self.set_drawer(i, k, !open);
            }
        }
        match e {
            PointerEvent::Down { button, clicks, .. } => {
                let bar = &mut self.bars[i];
                if let Some(s) = module {
                    let node = bar.model.modules[s].node;
                    bar.model.tree.set_state(node, state::ACTIVE, true);
                    bar.pressed = Some(node);
                    changed = true;
                    if let Some(ev) =
                        click_event(gtk_button(button), clicks.clamp(1, 3) as u8, false)
                    {
                        self.dispatch(i, s, &ev);
                    }
                }
                crate::tooltip::hide(self);
            }
            PointerEvent::Up { button, clicks, .. } => {
                let bar = &mut self.bars[i];
                if let Some(n) = bar.pressed.take() {
                    if bar.model.tree.is_alive(n) {
                        bar.model.tree.set_state(n, state::ACTIVE, false);
                    }
                    changed = true;
                }
                if let Some(s) = module {
                    if let Some(ev) =
                        click_event(gtk_button(button), clicks.clamp(1, 3) as u8, true)
                    {
                        self.dispatch(i, s, &ev);
                    }
                }
            }
            PointerEvent::Scroll {
                dx, dy, precise, ..
            } => {
                if let Some(s) = module {
                    for dir in self.scroll_steps(i, s, dx, dy, precise) {
                        self.dispatch(i, s, dir.event());
                    }
                }
            }
            PointerEvent::Moved { .. } | PointerEvent::Exited => {}
            PointerEvent::Dragged { .. } => {}
        }
        // Sliders follow presses and drags; scrolling nudges them (NORE-187).
        if self.slider_input(i, e, module).is_some() {
            self.relayout(i);
        }
        if changed {
            self.relayout(i);
            self.update_cursor(i);
            crate::tooltip::pointer_moved(self, i);
        }
    }

    /// Slider presses, drags and scrolls: updates the value locally (so the knob follows the
    /// pointer at once) and sends it to the module. Returns the slider index if it moved.
    fn slider_input(&mut self, i: usize, e: PointerEvent, module: Option<usize>) -> Option<usize> {
        let bar = &mut self.bars[i];
        let at = |bar: &Bar, k: usize, x: f64, y: f64| {
            let sl = bar.model.sliders[k];
            let tr = bar.layout.rect(sl.trough)?;
            let kr = bar.layout.rect(sl.knob)?;
            Some(if sl.vertical {
                noren_core::bar::Slider::value_at(y as f32, tr.y as f32, tr.h as f32, kr.h as f32)
            } else {
                noren_core::bar::Slider::value_at(x as f32, tr.x as f32, tr.w as f32, kr.w as f32)
            })
        };
        let slider_of =
            |bar: &Bar| module.and_then(|s| bar.model.sliders.iter().position(|x| x.slot == s));
        let (k, v) = match e {
            PointerEvent::Down {
                x, y, button: 0, ..
            } => {
                let k = slider_of(bar)?;
                bar.dragging = Some(k);
                (k, at(bar, k, x, y)?)
            }
            PointerEvent::Dragged { x, y } => {
                let k = bar.dragging?;
                (k, at(bar, k, x, y)?)
            }
            PointerEvent::Up { .. } => {
                bar.dragging = None;
                return None;
            }
            PointerEvent::Scroll { dx, dy, .. } => {
                let k = slider_of(bar)?;
                let d = if dy.abs() >= dx.abs() { dy } else { -dx };
                if d == 0.0 {
                    return None;
                }
                (
                    k,
                    (bar.slider_values[k] + d.signum() * 0.05).clamp(0.0, 1.0),
                )
            }
            _ => return None,
        };
        if (bar.slider_values[k] - v).abs() < 1e-4 {
            return None;
        }
        bar.slider_values[k] = v;
        let slot = bar.model.sliders[k].slot;
        if let Some(b) = bar.bindings.iter().find(|b| b.slot == slot) {
            self.host.send(b.id, Command::SetValue(v));
        }
        Some(k)
    }

    /// Turns scroll deltas into steps (waybar's `AModule::getScrollDir`): a wheel notch is a
    /// step; precise (trackpad) deltas accumulate up to `smooth-scrolling-threshold`.
    fn scroll_steps(
        &mut self,
        i: usize,
        slot: usize,
        dx: f64,
        dy: f64,
        precise: bool,
    ) -> Vec<ScrollDir> {
        let bar = &mut self.bars[i];
        let name = &bar.model.modules[slot].name;
        // `reverse-scrolling` flips up/down for trackpads, `reverse-mouse-scrolling` for wheels.
        let reverse = bar
            .config
            .get(name)
            .and_then(|c| {
                c.get(if precise {
                    "reverse-scrolling"
                } else {
                    "reverse-mouse-scrolling"
                })
            })
            .and_then(Value::as_bool)
            .unwrap_or(false);
        let flip = move |d: ScrollDir| match (reverse, d) {
            (true, ScrollDir::Up) => ScrollDir::Down,
            (true, ScrollDir::Down) => ScrollDir::Up,
            (_, d) => d,
        };
        let threshold = bar
            .config
            .get(name)
            .and_then(|c| c.get("smooth-scrolling-threshold"))
            .and_then(Value::as_f64)
            // waybar's default of 0 fires on every trackpad event; trackpads send points, so
            // 10 points is the macOS default (🔁 in parity).
            .unwrap_or(if precise { 10.0 } else { 0.0 });
        let mut out = vec![];
        if !precise {
            if dy > 0.0 {
                out.push(ScrollDir::Up);
            } else if dy < 0.0 {
                out.push(ScrollDir::Down);
            } else if dx > 0.0 {
                out.push(ScrollDir::Left);
            } else if dx < 0.0 {
                out.push(ScrollDir::Right);
            }
            return out.into_iter().map(flip).collect();
        }
        bar.scrolled.0 += dx;
        bar.scrolled.1 += dy;
        let (sx, sy) = bar.scrolled;
        let dir = if sy > threshold {
            Some(ScrollDir::Up)
        } else if sy < -threshold {
            Some(ScrollDir::Down)
        } else if sx > threshold {
            Some(ScrollDir::Left)
        } else if sx < -threshold {
            Some(ScrollDir::Right)
        } else {
            None
        };
        if let Some(d) = dir {
            bar.scrolled = (0.0, 0.0);
            out.push(flip(d));
        }
        out
    }

    /// Runs what the config says for `event` on module slot `slot` of bar `i`: its command
    /// (NORE-240), an internal action from its `actions` map (NORE-241), and tells the module.
    fn dispatch(&mut self, i: usize, slot: usize, event: &str) {
        // `menu` (NORE-250): this event opens the module's menu.
        let menu = {
            let bar = &self.bars[i];
            let name = &bar.model.modules[slot].name;
            bar.config
                .get(name)
                .filter(|c| c.get("menu").and_then(Value::as_str) == Some(event))
                .cloned()
                .map(|c| (name.clone(), c))
        };
        if let Some((name, c)) = menu {
            self.open_menu(i, &name, &c);
        }
        let bar = &self.bars[i];
        let name = bar.model.modules[slot].name.clone();
        let actions_only = noren_core::bar::clicks_are_actions(&bar.model.modules[slot].kind);
        let cfg = bar.config.get(&name);
        let mut ran = false;
        if let Some(cmd) = cfg
            .and_then(|c| c.get(event))
            .and_then(Value::as_str)
            .filter(|_| !actions_only)
        {
            tracing::debug!(module = %name, event, "running {cmd:?}");
            let _rt = self.host.handle();
            let _g = _rt.enter();
            noren_modules::exec::spawn_detached(cmd, &[]);
            ran = true;
        }
        let action = cfg
            .and_then(|c| c.get("actions"))
            .and_then(|a| a.get(event))
            .and_then(Value::as_str)
            .map(str::to_owned);
        let Some(b) = bar.bindings.iter().find(|b| b.slot == slot) else {
            return;
        };
        let id = b.id;
        // The innermost keyed child widget under the pointer (a workspace button).
        let target = bar
            .hovered
            .iter()
            .rev()
            .find_map(|n| bar.widgets.get(n).and_then(|w| w.key.clone()));
        if let Some(a) = action {
            self.host.send(id, Command::Action(a));
        }
        self.host.send(
            id,
            Command::Event {
                name: event.to_string(),
                ran_command: ran,
                target,
            },
        );
    }

    /// waybar's module menu (NORE-250): `menu-file` (GtkBuilder XML) at the pointer; the picked
    /// item's `menu-actions` command runs. Drawn with the style's `menu`/`menuitem` rules when
    /// it has some (NORE-252), else a native menu.
    fn open_menu(&mut self, bar: usize, module: &str, cfg: &Value) {
        let Some(file) = cfg.get("menu-file").and_then(Value::as_str) else {
            tracing::warn!(module, "`menu` is set but `menu-file` isn't");
            return;
        };
        let path =
            noren_config::expand::expand_path(file, None, &noren_config::expand::process_var)
                .into_iter()
                .next();
        let parsed = path
            .as_ref()
            .ok_or_else(|| format!("can't expand {file}"))
            .and_then(|p| std::fs::read_to_string(p).map_err(|e| format!("{}: {e}", p.display())))
            .and_then(|xml| noren_config::menu::parse(&xml));
        let tree = match parsed {
            Ok(t) => t,
            Err(e) => {
                tracing::warn!(module, "menu-file: {e}");
                return;
            }
        };
        if crate::popover::wanted(self) {
            let actions = cfg.get("menu-actions").cloned().unwrap_or(Value::Null);
            let (display, scale) = match self.bars.get(bar) {
                Some(b) => (b.display.frame, b.display.scale),
                None => return,
            };
            let rt = self.host.handle();
            crate::tooltip::hide(self);
            crate::popover::open(self, tree, actions, display, scale, rt);
            return;
        }
        let mut ids: Vec<String> = vec![];
        fn convert(
            items: &[noren_config::menu::MenuItem],
            ids: &mut Vec<String>,
        ) -> Vec<noren_macos::menu::Item> {
            items
                .iter()
                .map(|it| match it {
                    noren_config::menu::MenuItem::Separator => noren_macos::menu::Item::separator(),
                    noren_config::menu::MenuItem::Item {
                        id,
                        label,
                        children,
                    } => {
                        ids.push(id.clone());
                        let n = ids.len() - 1;
                        noren_macos::menu::Item {
                            children: convert(children, ids),
                            ..noren_macos::menu::Item::action(label.clone(), n)
                        }
                    }
                })
                .collect()
        }
        let items = convert(&tree, &mut ids);
        let actions = cfg.get("menu-actions").cloned().unwrap_or(Value::Null);
        let rt = self.host.handle();
        noren_macos::menu::pick_on_main(items, move |picked| {
            let Some(id) = picked.and_then(|i| ids.get(i)) else {
                return;
            };
            match actions.get(id).and_then(Value::as_str) {
                Some(cmd) => {
                    let _g = rt.enter();
                    noren_modules::exec::spawn_detached(cmd, &[]);
                }
                None => tracing::debug!("menu item {id:?} has no menu-actions entry"),
            }
        });
    }

    /// A watched file changed. Like waybar, changes apply on their own only with
    /// `reload_style_on_change` (ADR-004); otherwise `noren msg reload` / SIGUSR2 applies them.
    pub fn files_changed(&mut self, changed: &[PathBuf]) {
        if !self.bar_options().reload_style_on_change {
            if !self.told_reload {
                tracing::info!(
                    "{} changed; run `noren msg reload` to apply (or set \"reload_style_on_change\": true)",
                    changed[0].display()
                );
                self.told_reload = true;
            }
            self.rewatch();
            return;
        }
        let config_changed = changed.iter().any(|p| self.config_files.contains(p));
        if config_changed {
            self.reload_config();
        } else {
            self.reload_style();
        }
        self.rewatch();
    }

    /// `noren msg reload`, SIGUSR2: re-resolve and reload config and style.
    pub fn reload(&mut self) {
        self.reload_config();
        self.rewatch();
    }

    /// Reloads the config (keeping the last good one on errors) and the style, and rebuilds.
    fn reload_config(&mut self) {
        self.told_reload = false;
        self.config_path = self.sources.config_path();
        match config::load(
            self.config_path.as_deref(),
            self.sources.bar_filter.as_deref(),
        ) {
            Ok(l) => {
                tracing::info!("config loaded, rebuilding bars");
                self.config = l.value;
                self.config_files = l.files;
                self.error = None;
            }
            Err(e) => {
                tracing::error!("{e}; keeping the previous config");
                self.error = Some(e.to_string());
            }
        }
        self.load_style_sheet();
        self.text.clear();
        self.rebuild();
    }

    /// Re-resolves and reloads the style sheet only.
    fn reload_style(&mut self) {
        self.told_reload = false;
        if self.load_style_sheet() {
            self.text.clear();
            for b in &mut self.bars {
                b.model.tree.mark_all_dirty();
            }
            self.show_error();
            self.relayout_all();
        }
    }

    /// Loads the style for the current appearance; keeps the last good sheet when the new one
    /// has errors. Returns whether the style changed.
    fn load_style_sheet(&mut self) -> bool {
        self.style_path = self
            .sources
            .style_path(self.config_path.as_deref(), self.dark);
        let sheet = config::load_style(self.style_path.as_deref());
        match self.styler.try_reload(sheet) {
            Ok(()) => {
                tracing::info!("style loaded");
                if self
                    .error
                    .as_deref()
                    .is_some_and(|e| e.starts_with("style"))
                {
                    self.error = None;
                }
                true
            }
            Err(_) => {
                tracing::error!("the style sheet has errors; keeping the previous style");
                self.error = Some(format!(
                    "style: {} has errors (see the log)",
                    self.style_path
                        .as_deref()
                        .map(Path::display)
                        .map(|d| d.to_string())
                        .unwrap_or_default()
                ));
                self.show_error();
                false
            }
        }
    }

    fn system_event(&mut self, ev: SystemEvent) {
        match ev {
            SystemEvent::Appearance => {
                tracing::debug!("appearance changed");
                self.styler.scheme = noren_macos::theme::scheme(self.mtm);
                self.styler.theme = noren_macos::theme::theme_colors(self.mtm);
                self.dark = self.styler.scheme == noren_css::ColorScheme::Dark;
                // style-dark.css / style-light.css may now apply.
                let wanted = self
                    .sources
                    .style_path(self.config_path.as_deref(), self.dark);
                if wanted != self.style_path {
                    self.load_style_sheet();
                    self.rewatch();
                }
                self.text.clear();
                for b in &mut self.bars {
                    b.model.tree.mark_all_dirty();
                }
                self.relayout_all();
            }
            SystemEvent::Away(reason, away) => {
                if away {
                    self.away.insert(reason);
                } else {
                    self.away.remove(&reason);
                }
                let paused = !self.away.is_empty();
                if paused != noren_modules::schedule::paused() {
                    tracing::info!(?reason, paused, "pausing work while nobody sees the bar");
                    noren_modules::schedule::set_paused(paused);
                    wake_pollers();
                }
            }
            SystemEvent::PowerState => {
                let on = noren_macos::power::low_power_mode();
                tracing::info!(low_power = on, "power state changed");
                noren_modules::schedule::set_low_power(on);
            }
            SystemEvent::Accessibility => {
                // `@media (prefers-reduced-motion)` and friends may now match differently.
                tracing::debug!("accessibility display options changed");
                self.styler.prefs = noren_macos::input::display_prefs(self.mtm);
                for b in &mut self.bars {
                    b.model.tree.mark_all_dirty();
                }
                self.relayout_all();
            }
            SystemEvent::MenubarHiding => self.relayout_all(),
            SystemEvent::Clock => {
                // Woke up, or the time zone or clock changed: modules re-read now (clock
                // re-resolves the local zone, NORE-290).
                tracing::debug!("wake or clock change, refreshing modules");
                self.host.broadcast(&Command::Refresh);
            }
            SystemEvent::Screens => {
                // Displays arrive in bursts (hotplug, clamshell, arrangement): wait for quiet
                // before rebuilding (NORE-70).
                self.screens_generation += 1;
                let generation = self.screens_generation;
                std::thread::spawn(move || {
                    std::thread::sleep(std::time::Duration::from_millis(300));
                    noren_macos::on_main(move |_| {
                        with_app(|app| {
                            if app.screens_generation == generation {
                                tracing::info!("displays changed, rebuilding bars");
                                app.rebuild();
                            }
                        });
                    });
                });
            }
        }
    }
}

/// A drawer's group shows `.expanded` and `:hover` while open; `hide-leader-when-expanded`
/// hides the leader meanwhile.
fn mark_expanded(bar: &mut Bar, d: &noren_core::bar::Drawer, open: bool) {
    let group = bar.model.modules[d.group].node;
    if open {
        bar.model.tree.add_class(group, "expanded");
    } else {
        bar.model.tree.remove_class(group, "expanded");
    }
    bar.model.tree.set_state(group, state::HOVER, open);
    if d.hide_leader {
        let leader = bar.model.modules[d.leader].wrapper;
        bar.model.props[leader].visible = !open;
    }
}

/// Groups are `.empty` when no child is visible (waybar's `Group::update`).
fn update_group_empty(bar: &mut Bar) {
    for g in 0..bar.model.modules.len() {
        if !bar.model.modules[g].kind.starts_with("group/") {
            continue;
        }
        let drawer = bar.model.drawers.iter().find(|d| d.group == g).cloned();
        let visible = |m: &noren_core::bar::ModuleSlot| bar.model.props[m.wrapper].visible;
        let children: Vec<usize> = (0..bar.model.modules.len())
            .filter(|&c| bar.model.modules[c].group == Some(g))
            .collect();
        let has = match &drawer {
            Some(d) => {
                let in_drawer = children
                    .iter()
                    .any(|&c| c != d.leader && visible(&bar.model.modules[c]));
                let leader = visible(&bar.model.modules[d.leader]) || d.hide_leader;
                if d.empty_if_drawer_empty {
                    in_drawer
                } else {
                    in_drawer || leader
                }
            }
            None => children.iter().any(|&c| visible(&bar.model.modules[c])),
        };
        let node = bar.model.modules[g].node;
        if has == bar.model.tree.has_class(node, "empty") {
            if has {
                bar.model.tree.remove_class(node, "empty");
            } else {
                bar.model.tree.add_class(node, "empty");
            }
        }
    }
}

/// Applies one instance's output to every slot of `bar` bound to it. Returns whether anything
/// changed.
fn apply(bar: &mut Bar, id: InstanceId, c: &Content) -> bool {
    let mut changed = false;
    for b in bar.bindings.iter_mut().filter(|b| b.id == id) {
        let (node, is_box) = {
            let m = &bar.model.modules[b.slot];
            (m.node, noren_core::bar::is_box_module(&m.kind))
        };
        if is_box && b.children != c.children {
            rebuild_widgets(
                &mut bar.model,
                &mut bar.labels,
                &mut bar.widgets,
                node,
                &c.children,
            );
            b.children = c.children.clone();
            changed = true;
        }
        let m = &bar.model.modules[b.slot];
        if let Some(l) = bar.labels.get_mut(&m.node) {
            if l.text != c.text || l.markup != c.markup {
                l.text = c.text.clone();
                l.markup = c.markup;
                bar.model.tree.mark_dirty(m.node);
                changed = true;
            }
        }
        if bar.model.props[m.wrapper].visible != c.visible {
            bar.model.props[m.wrapper].visible = c.visible;
            changed = true;
        }
        let mut classes = b.base_classes.clone();
        for k in &c.classes {
            if !classes.contains(k) {
                classes.push(k.clone());
            }
        }
        if bar.model.tree.node(m.node).classes != classes {
            bar.model.tree.set_classes(m.node, &classes);
            changed = true;
        }
        b.tooltip = c.tooltip.clone();
        b.bar_classes = c.bar_classes.clone();
        if let (Some(v), Some(k)) = (
            c.value,
            bar.model.sliders.iter().position(|s| s.slot == b.slot),
        ) {
            if bar.dragging != Some(k) && (bar.slider_values[k] - v).abs() > f64::EPSILON {
                bar.slider_values[k] = v;
                changed = true;
            }
        }
    }
    // `window#waybar` classes from every module (`battery-critical`).
    let mut wc = bar.window_classes.clone();
    for b in &bar.bindings {
        for k in &b.bar_classes {
            if !wc.contains(k) {
                wc.push(k.clone());
            }
        }
    }
    let window = bar.model.spec.window;
    if bar.model.tree.node(window).classes != wc {
        bar.model.tree.set_classes(window, &wc);
        changed = true;
    }
    if changed {
        update_group_empty(bar);
    }
    changed
}

/// Replaces a box module's children with `list` (workspace buttons, tray icons).
fn rebuild_widgets(
    model: &mut BarModel,
    labels: &mut HashMap<NodeId, Label>,
    widgets: &mut HashMap<NodeId, WidgetNode>,
    parent: NodeId,
    list: &[Widget],
) {
    for c in model.tree.children(parent).to_vec() {
        let mut stack = vec![c];
        while let Some(n) = stack.pop() {
            labels.remove(&n);
            widgets.remove(&n);
            stack.extend(model.tree.children(n).iter().copied());
        }
        model.tree.remove(c);
    }
    for w in list {
        add_widget(model, labels, widgets, parent, w);
    }
}

fn add_widget(
    model: &mut BarModel,
    labels: &mut HashMap<NodeId, Label>,
    widgets: &mut HashMap<NodeId, WidgetNode>,
    parent: NodeId,
    w: &Widget,
) {
    let n = model.tree.append(parent, w.tag);
    model.tree.set_id(n, w.id.as_deref());
    let classes: Vec<&str> = w.classes.iter().map(String::as_str).collect();
    model.tree.set_classes(n, &classes);
    if model.props.len() <= n {
        model.props.resize(n + 1, Default::default());
    }
    let leaf = matches!(w.tag, "label" | "image");
    model.props[n] = noren_core::layout::NodeProps {
        kind: if leaf {
            NodeKind::Leaf
        } else {
            NodeKind::Box {
                vertical: false,
                spacing: 0.0,
            }
        },
        visible: !w.hidden,
        droppable: w.droppable,
        ..Default::default()
    };
    if w.tag == "image" {
        labels.insert(
            n,
            Label {
                image: w.image.clone(),
                image_size: w.image_size,
                image_aspect: w.image_aspect,
                ..Default::default()
            },
        );
    } else if w.tag == "label" {
        labels.insert(
            n,
            Label {
                text: w.text.clone(),
                markup: w.markup,
                min_length: w.min_length,
                max_length: w.max_length,
                ..Default::default()
            },
        );
    }
    if w.key.is_some() || w.tooltip.is_some() {
        widgets.insert(
            n,
            WidgetNode {
                key: w.key.clone(),
                tooltip: w.tooltip.clone(),
            },
        );
    }
    for c in &w.children {
        add_widget(model, labels, widgets, n, c);
    }
}

/// Restyles a bar around its running transitions and animations (NORE-188..190).
fn restyle_animated(styler: &Styler, bar: &mut Bar, reduce_motion: bool) {
    let shown = bar.animator.restore(&mut bar.styles);
    let before = bar.styles.clone();
    let changed = styler.restyle(&mut bar.model.tree, &mut bar.styles);
    bar.animating = bar.animator.apply(
        styler,
        &bar.model.tree,
        &mut bar.styles,
        &before,
        &shown,
        &changed,
        reduce_motion,
        std::time::Instant::now(),
    );
    if bar.animating {
        ANIMATING.store(true, Ordering::Relaxed);
        wake(&ANIMATE_THREAD);
    }
}

/// Some bar has a transition or animation running.
static ANIMATING: AtomicBool = AtomicBool::new(false);
/// A tick is queued on the main thread.
static TICK_QUEUED: AtomicBool = AtomicBool::new(false);

/// The animation and visibility threads, so flag setters can wake them (NORE-452).
static ANIMATE_THREAD: std::sync::OnceLock<std::thread::Thread> = std::sync::OnceLock::new();
static VISIBILITY_THREAD: std::sync::OnceLock<std::thread::Thread> = std::sync::OnceLock::new();

fn wake(t: &std::sync::OnceLock<std::thread::Thread>) {
    if let Some(t) = t.get() {
        t.unpark();
    }
}

/// Wakes the background pollers after a pause ends.
pub fn wake_pollers() {
    wake(&VISIBILITY_THREAD);
}

/// Relayouts animating bars about 30 times a second, and sleeps (parked, no wakeups) while
/// nothing animates.
pub fn spawn_animation_ticker() {
    let t = std::thread::Builder::new()
        .name("noren-animate".into())
        .spawn(|| loop {
            if !ANIMATING.load(Ordering::Relaxed) {
                std::thread::park();
                continue;
            }
            std::thread::sleep(std::time::Duration::from_millis(33));
            if ANIMATING.load(Ordering::Relaxed) && !TICK_QUEUED.swap(true, Ordering::AcqRel) {
                noren_macos::on_main(|_| {
                    TICK_QUEUED.store(false, Ordering::Release);
                    with_app(|app| {
                        ANIMATING.store(false, Ordering::Relaxed);
                        for i in 0..app.bars.len() {
                            if app.bars[i].animating {
                                app.animation_frame(i);
                            }
                        }
                    });
                });
            }
        })
        .expect("spawn animation thread");
    let _ = ANIMATE_THREAD.set(t.thread().clone());
}

/// Whether the visibility poller should run.
static POLL: AtomicBool = AtomicBool::new(false);
/// Some bar hides over fullscreen apps (`fullscreen: "hide"`).
static FULLSCREEN_POLL: AtomicBool = AtomicBool::new(false);
/// The pointer is near a bar, or a bar is in ⌘-hide mode: poll ten times a second.
static POLL_FAST: AtomicBool = AtomicBool::new(true);

/// Polls ⌘ and the pointer while some bar needs them: ten times a second near a bar (or in
/// hide mode), twice a second elsewhere, not at all (parked) when nothing needs it, the bar
/// isn't seen (NORE-99) or nothing is configured. Fullscreen windows: twice a second.
pub fn spawn_visibility_poller() {
    let t = std::thread::Builder::new()
        .name("noren-visibility".into())
        .spawn(|| {
            let mut last_fullscreen = std::time::Instant::now();
            loop {
                let poll = POLL.load(Ordering::Relaxed);
                let fullscreen = FULLSCREEN_POLL.load(Ordering::Relaxed);
                if noren_modules::schedule::paused() || (!poll && !fullscreen) {
                    // Woken by update_poll / wake_pollers; the timeout is a safety net.
                    std::thread::park_timeout(std::time::Duration::from_secs(5));
                    continue;
                }
                let fast = poll && POLL_FAST.load(Ordering::Relaxed);
                std::thread::sleep(std::time::Duration::from_millis(if fast {
                    100
                } else {
                    500
                }));
                if poll {
                    noren_macos::on_main(|_| {
                        with_app(|app| app.poll_visibility());
                    });
                }
                // The window list is read here, off the main thread.
                if fullscreen && last_fullscreen.elapsed() >= std::time::Duration::from_millis(500)
                {
                    last_fullscreen = std::time::Instant::now();
                    let windows = noren_macos::windows::app_windows();
                    noren_macos::on_main(move |_| {
                        with_app(|app| app.update_fullscreen(&windows));
                    });
                }
            }
        })
        .expect("spawn visibility thread");
    let _ = VISIBILITY_THREAD.set(t.thread().clone());
}

/// An indented dump of a bar's style tree: `label#clock.module:hover  12×20 @ (1200, 6)`.
fn inspect(bar: &Bar) -> String {
    let tree = &bar.model.tree;
    let mut out = String::new();
    let mut stack = vec![(bar.model.spec.window, 0usize)];
    while let Some((n, depth)) = stack.pop() {
        let rect = bar
            .layout
            .rect(n)
            .map(|r| format!("  {}×{} @ ({}, {})", r.w, r.h, r.x, r.y))
            .unwrap_or_else(|| "  (hidden)".into());
        let text = bar
            .labels
            .get(&n)
            .map(|l| format!("  {:?}", l.text))
            .unwrap_or_default();
        out.push_str(&format!(
            "{}{}{rect}{text}\n",
            "  ".repeat(depth),
            tree.describe(n)
        ));
        for c in tree.children(n).iter().rev() {
            stack.push((*c, depth + 1));
        }
    }
    out
}

fn on_system_event(ev: SystemEvent) {
    with_app(|app| app.system_event(ev));
}

/// Poll the watched files' mtimes from a background thread and hop to the main thread on a
/// change. Polling (not kqueue) survives editors that save by renaming a new file into place
/// (NORE-208); the 400 ms period also debounces editors that write in several steps.
pub fn spawn_watcher() {
    std::thread::Builder::new()
        .name("noren-watch".into())
        .spawn(|| loop {
            std::thread::sleep(std::time::Duration::from_millis(400));
            noren_macos::on_main(|_| {
                with_app(|app| {
                    let changed: Vec<PathBuf> = app
                        .watched
                        .iter()
                        .filter(|(p, t)| mtime(p) != *t)
                        .map(|(p, _)| p.clone())
                        .collect();
                    if !changed.is_empty() {
                        app.files_changed(&changed);
                    }
                });
            });
        })
        .expect("spawn watcher thread");
}
