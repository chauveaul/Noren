//! The running bars: one per (display, matching config) pair. Everything here lives on the
//! main thread, in [`APP`].

use std::cell::RefCell;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use anyhow::{Context, Result};
use noren_core::bar::BarModel;
use noren_core::geometry::{bar_frame, Display};
use noren_core::layout::{layout, natural_size, BarLayout};
use noren_core::output::{assign_names, configs_for, OutputNames};
use noren_css::{state, ComputedStyle, NodeId, Styler, Stylesheet};
use noren_macos::events::{Observer, SystemEvent};
use noren_macos::panel::{BarWindow, Layer, PointerEvent};
use noren_macos::MainThreadMarker;
use noren_render::{Label, Measurer, Renderer, TextEngine};
use serde_json::Value;

thread_local! {
    pub static APP: RefCell<Option<App>> = const { RefCell::new(None) };
}

/// Run `f` with the app, if it's up and not already borrowed (re-entrant AppKit callbacks are
/// dropped rather than panicking).
pub fn with_app(f: impl FnOnce(&mut App)) {
    APP.with(|a| {
        if let Ok(mut a) = a.try_borrow_mut() {
            if let Some(app) = a.as_mut() {
                f(app)
            }
        }
    })
}

struct Bar {
    model: BarModel,
    config: Value,
    display: Display,
    styles: Vec<Option<ComputedStyle>>,
    labels: HashMap<NodeId, Label>,
    window: BarWindow,
    renderer: Renderer,
    layout: BarLayout,
    hovered: Vec<NodeId>,
}

pub struct App {
    mtm: MainThreadMarker,
    config_path: PathBuf,
    style_path: Option<PathBuf>,
    config: Value,
    styler: Styler,
    text: TextEngine,
    bars: Vec<Bar>,
    _observer: Option<Observer>,
    screens_generation: u64,
    /// Files whose changes trigger a reload, with their last-seen mtimes.
    pub watched: Vec<(PathBuf, Option<SystemTime>)>,
}

pub fn mtime(p: &Path) -> Option<SystemTime> {
    std::fs::metadata(p).and_then(|m| m.modified()).ok()
}

fn load_config(path: &Path) -> Result<Value> {
    let src =
        std::fs::read_to_string(path).with_context(|| format!("reading {}", path.display()))?;
    let (v, trailing) = noren_config::jsonc::parse(&src).map_err(|e| {
        anyhow::anyhow!("{}:{}:{}: {}", path.display(), e.line, e.column, e.message)
    })?;
    if trailing {
        tracing::warn!("{}: ignoring text after the config value", path.display());
    }
    Ok(v)
}

fn load_style(path: Option<&Path>) -> Stylesheet {
    let Some(path) = path else {
        tracing::warn!("no style.css found; using the built-in defaults only");
        return Stylesheet::default();
    };
    match Stylesheet::load(path) {
        Ok(s) => {
            for d in &s.diagnostics {
                match d.severity {
                    noren_css::Severity::Error => tracing::error!("{d}"),
                    noren_css::Severity::Warning => tracing::warn!("{d}"),
                    noren_css::Severity::Info => tracing::debug!("{d}"),
                }
            }
            s
        }
        Err(e) => {
            tracing::error!("can't read {}: {e}", path.display());
            Stylesheet::default()
        }
    }
}

/// A label per module showing its name until modules arrive in M2, with the module's
/// `min-length`/`max-length`/`align`/`rotate`.
fn placeholder_labels(model: &BarModel, config: &Value) -> HashMap<NodeId, Label> {
    let mut out = HashMap::new();
    for m in &model.modules {
        if m.kind.starts_with("group/") {
            continue;
        }
        let c = config.get(&m.name);
        let num = |k: &str| {
            c.and_then(|c| c.get(k))
                .and_then(Value::as_u64)
                .map(|v| v as usize)
        };
        out.insert(
            m.node,
            Label {
                text: m.name.clone(),
                markup: false,
                min_length: num("min-length"),
                max_length: num("max-length"),
                align: c
                    .and_then(|c| c.get("align"))
                    .and_then(Value::as_f64)
                    .map(|v| v as f32),
                rotate: model.props.get(m.node).map(|p| p.rotate).unwrap_or(0),
            },
        );
    }
    out
}

impl App {
    pub fn new(
        mtm: MainThreadMarker,
        config_path: PathBuf,
        style_path: Option<PathBuf>,
    ) -> Result<App> {
        let config = load_config(&config_path)?;
        let sheet = load_style(style_path.as_deref());
        let mut styler = Styler::new(sheet, noren_macos::theme::scheme(mtm));
        styler.theme = noren_macos::theme::theme_colors(mtm);
        let mut app = App {
            mtm,
            config_path,
            style_path,
            config,
            styler,
            text: TextEngine::new(mtm),
            bars: vec![],
            _observer: None,
            screens_generation: 0,
            watched: vec![],
        };
        app.rewatch();
        Ok(app)
    }

    pub fn start(&mut self) {
        self._observer = Some(Observer::new(self.mtm, on_system_event));
        self.rebuild();
    }

    fn rewatch(&mut self) {
        let mut files = vec![self.config_path.clone()];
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

    /// Recreate every bar: displays or config changed.
    pub fn rebuild(&mut self) {
        let mtm = self.mtm;
        self.bars.clear();
        let mut displays = noren_macos::display::displays(mtm);
        assign_names(&mut displays, &|_| None);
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
                let labels = placeholder_labels(&model, &config);
                let primary_h = noren_macos::display::primary_height(mtm);
                let window = BarWindow::new(mtm, d.frame, primary_h, 25);
                let mut renderer = Renderer::new(window.root_layer(), d.scale);
                renderer.style_dir = self
                    .style_path
                    .as_ref()
                    .and_then(|p| p.parent().map(Path::to_path_buf));
                let idx = self.bars.len();
                window.set_pointer_handler(Some(Box::new(move |e| {
                    with_app(|app| app.pointer(idx, e))
                })));
                self.bars.push(Bar {
                    model,
                    config,
                    display: d.clone(),
                    styles: vec![],
                    labels,
                    window,
                    renderer,
                    layout: BarLayout::default(),
                    hovered: vec![],
                });
            }
        }
        if self.bars.is_empty() {
            tracing::warn!("no bar config matches any display (check `output`)");
        }
        for i in 0..self.bars.len() {
            self.relayout(i);
            self.bars[i].window.show();
        }
    }

    /// Restyle, measure, place and draw bar `i`.
    fn relayout(&mut self, i: usize) {
        let mtm = self.mtm;
        let autohides = noren_macos::display::menubar_autohides();
        let primary_h = noren_macos::display::primary_height(mtm);
        let bar = &mut self.bars[i];
        self.styler.display = Some(bar.display.name.clone());
        self.styler.restyle(&mut bar.model.tree, &mut bar.styles);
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
            self.styler.restyle(&mut bar.model.tree, &mut bar.styles);
        }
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
        let layer = Layer::from_config(bar.config.get("layer").and_then(Value::as_str));
        bar.window
            .set_level(layer.window_level(placement.menubar.level()));
        bar.window.set_click_through(
            bar.config
                .get("passthrough")
                .and_then(Value::as_bool)
                .unwrap_or(false),
        );
        bar.window.set_frame(placement.frame, primary_h);
        bar.renderer.set_scale(bar.display.scale);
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

    /// `:hover` follows the pointer: the nodes under it and their ancestors (GTK prelight).
    fn pointer(&mut self, i: usize, e: PointerEvent) {
        let Some(bar) = self.bars.get_mut(i) else {
            return;
        };
        let hovered: Vec<NodeId> = match e {
            PointerEvent::Moved { x, y }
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
        if hovered == bar.hovered {
            return;
        }
        for n in bar.hovered.iter().filter(|n| !hovered.contains(n)) {
            if bar.model.tree.is_alive(*n) {
                bar.model.tree.set_state(*n, state::HOVER, false);
            }
        }
        for n in hovered.iter().filter(|n| !bar.hovered.contains(n)) {
            bar.model.tree.set_state(*n, state::HOVER, true);
        }
        bar.hovered = hovered;
        self.relayout(i);
    }

    /// A watched file changed (NORE-154): reload the config (rebuilding the bars) or the style
    /// (keeping the last good sheet when the new one has errors).
    pub fn reload(&mut self, changed: &[PathBuf]) {
        if changed.contains(&self.config_path) {
            match load_config(&self.config_path) {
                Ok(c) => {
                    tracing::info!("config changed, rebuilding bars");
                    self.config = c;
                    self.rebuild();
                }
                Err(e) => tracing::error!("{e:#}; keeping the previous config"),
            }
        }
        if changed.iter().any(|p| Some(p) != Some(&self.config_path)) {
            let sheet = load_style(self.style_path.as_deref());
            match self.styler.try_reload(sheet) {
                Ok(()) => {
                    tracing::info!("style reloaded");
                    self.text.clear();
                    for b in &mut self.bars {
                        b.model.tree.mark_all_dirty();
                    }
                    self.relayout_all();
                }
                Err(_) => tracing::error!("style.css has errors; keeping the previous style"),
            }
        }
        self.rewatch();
    }

    fn system_event(&mut self, ev: SystemEvent) {
        match ev {
            SystemEvent::Appearance => {
                tracing::debug!("appearance changed");
                self.styler.scheme = noren_macos::theme::scheme(self.mtm);
                self.styler.theme = noren_macos::theme::theme_colors(self.mtm);
                self.text.clear();
                for b in &mut self.bars {
                    b.model.tree.mark_all_dirty();
                }
                self.relayout_all();
            }
            SystemEvent::MenubarHiding => self.relayout_all(),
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
                        })
                    });
                });
            }
        }
    }
}

fn on_system_event(ev: SystemEvent) {
    with_app(|app| app.system_event(ev));
}

/// Poll the watched files' mtimes from a background thread and hop to the main thread on a
/// change. Polling (not kqueue) survives editors that save by renaming a new file into place.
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
                        app.reload(&changed);
                    }
                })
            });
        })
        .expect("spawn watcher thread");
}
