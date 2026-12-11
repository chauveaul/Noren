//! What a config may contain (NORE-200): the bar options noren reads with their waybar defaults,
//! validation (unknown keys with suggestions, wrong types, options macOS can't honor), and the
//! JSON Schema editors use.
//!
//! The option table (`data/options.json`) is generated from waybar's man pages by
//! `scripts/waybar-inventory.py`, together with `docs/parity.md`, so the validator, the schema
//! and the parity matrix can't drift apart.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::OnceLock;

use serde::Deserialize;
use serde_json::{json, Map, Value};

const OPTIONS_JSON: &str = include_str!("../data/options.json");

#[derive(Debug, Deserialize)]
struct OptionInfo {
    #[serde(default)]
    types: Vec<String>,
    #[serde(default)]
    default: Option<String>,
    #[serde(default)]
    unsupported: Option<String>,
}

#[derive(Debug, Deserialize)]
struct ModuleInfo {
    #[serde(default)]
    options: BTreeMap<String, OptionInfo>,
    #[serde(default)]
    unsupported: Option<String>,
}

#[derive(Debug, Deserialize)]
struct Options {
    waybar_version: String,
    bar: BTreeMap<String, OptionInfo>,
    modules: BTreeMap<String, ModuleInfo>,
}

fn options() -> &'static Options {
    static O: OnceLock<Options> = OnceLock::new();
    O.get_or_init(|| serde_json::from_str(OPTIONS_JSON).expect("data/options.json is valid"))
}

/// waybar's man page lists the group drawer's keys with the bar options; they belong to
/// `group/<name>.drawer`.
const DRAWER_KEYS: &[&str] = &[
    "transition-duration",
    "children-class",
    "always-visible-class",
    "reveal-delay",
    "click-to-reveal",
    "start-expanded",
    "hide-leader-when-expanded",
    "transition-left-to-right",
    "empty-if-drawer-empty",
    "reveal-by-default",
];

/// Bar keys waybar reads but its man page doesn't list.
const EXTRA_BAR_KEYS: &[(&str, &[&str])] = &[
    ("margin-top", &["integer"]),
    ("margin-right", &["integer"]),
    ("margin-bottom", &["integer"]),
    ("margin-left", &["integer"]),
    ("gtk-layer-shell", &["boolean"]),
    ("$schema", &["string"]),
];

/// noren's own bar keys (ADR-008).
const NOREN_BAR_KEYS: &[(&str, &[&str])] = &[
    ("menubar", &["string"]),
    ("notch", &["string"]),
    ("notch-margin", &["number", "integer"]),
    ("notch-center", &["string"]),
    ("notch-fallback-width", &["number", "integer"]),
    ("max-segment", &["number", "integer"]),
    ("dock", &["string"]),
    ("fullscreen", &["string"]),
    ("autohide", &["boolean", "object"]),
];

/// Options every label module reads (waybar's ALabel/AModule), whether or not its man page
/// lists them.
const COMMON_MODULE_KEYS: &[&str] = &[
    "format",
    "format-alt",
    "format-alt-click",
    "format-icons",
    "states",
    "tooltip",
    "tooltip-format",
    "rotate",
    "max-length",
    "min-length",
    "align",
    "justify",
    "expand",
    "escape",
    "interval",
    "on-update",
    "smooth-scrolling-threshold",
    "reverse-scrolling",
    "reverse-mouse-scrolling",
    "menu",
    "menu-file",
    "menu-actions",
    "actions",
    "cursor",
    "hide-empty-text",
    // noren: the overflow policy's priority (higher survives longer).
    "priority",
];

/// Keys whose man-page type is narrower than what waybar accepts.
const TYPE_OVERRIDES: &[(&str, &[&str])] = &[
    ("format-icons", &["array", "object", "string"]),
    // `"once"` for custom modules.
    ("interval", &["number", "integer", "string"]),
    ("tooltip-format", &["string", "boolean"]),
    ("menu-actions", &["object"]),
];

fn module_types<'a>(key: &str, info: &'a OptionInfo) -> &'a [String] {
    if TYPE_OVERRIDES.iter().any(|(k, _)| *k == key) {
        &[]
    } else {
        &info.types
    }
}

/// noren's own per-module keys (ADR-008), with what they do: shown by editors through the
/// schema and in the generated module pages (scripts/gen-docs.py).
const NOREN_MODULE_KEYS: &[(&str, &[(&str, &str)])] = &[
    (
        "network",
        &[
            (
                "essid-fallback",
                "What `{essid}` shows when macOS hides the Wi-Fi name (no Location permission). Default `Wi-Fi`.",
            ),
            (
                "essid-map",
                "Names networks by their gateway's MAC address (`{\"aa:bb:cc:dd:ee:ff\": \"Home\"}`), which needs no permission.",
            ),
        ],
    ),
    (
        "temperature",
        &[
            (
                "sensor",
                "Sensor name or glob, or a list of them (`noren sensors` lists the names). Replaces waybar's hwmon paths.",
            ),
            (
                "aggregate",
                "How several matching sensors combine: `max` (default), `avg` or `min`.",
            ),
        ],
    ),
    (
        "tray",
        &[
            (
                "show-system-items",
                "macOS's own extras to show (`com.apple.menuextra.*` identifiers); hidden by default since noren's modules cover them.",
            ),
            (
                "icons",
                "`false`: no screen capture, items show as names (no Screen Recording needed).",
            ),
            ("ignore", "Items to hide: bundle ids, keys, titles or descriptions."),
            ("order", "Items to put first, in this order: bundle ids or keys."),
            (
                "icon-interval",
                "Seconds between icon recaptures while nothing moves. Default 10.",
            ),
            (
                "chooser",
                "The \"⋯\" menu listing every extra, to show, hide or open each. Default `true`.",
            ),
            ("chooser-position", "Where the chooser sits: `end` (default) or `start`."),
        ],
    ),
    (
        "cpu_graph",
        &[("height", "The graph's height in points (waybar fills the bar's). Default 16.")],
    ),
    (
        "custom-graph",
        &[("height", "The graph's height in points (waybar fills the bar's). Default 16.")],
    ),
    // waybar options its man pages leave out.
    (
        "clock",
        &[(
            "calendar",
            "The calendar tooltip's settings (`mode`, `weeks-pos`, `on-scroll`, `format`), as in waybar's wiki.",
        )],
    ),
];

/// Click, scroll and state-format keys: `on-click-right`, `on-double-click-middle`,
/// `on-click-release`, `format-charging`, `tooltip-format-wifi`, …
fn is_pattern_key(key: &str) -> bool {
    key.starts_with("format-")
        || key.starts_with("tooltip-format-")
        || key.starts_with("on-click")
        || key.starts_with("on-double-click")
        || key.starts_with("on-triple-click")
        || key.starts_with("on-scroll")
}

/// How bad a diagnostic is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Severity {
    Info,
    Warning,
    Error,
}

/// One problem found in a config.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Diagnostic {
    pub severity: Severity,
    /// Where: `bar "main" › battery › format-icon`.
    pub location: String,
    pub message: String,
}

impl std::fmt::Display for Diagnostic {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let s = match self.severity {
            Severity::Info => "info",
            Severity::Warning => "warning",
            Severity::Error => "error",
        };
        write!(f, "{s}: {}: {}", self.location, self.message)
    }
}

/// Levenshtein distance, for "did you mean".
fn distance(a: &str, b: &str) -> usize {
    let b: Vec<char> = b.chars().collect();
    let mut prev: Vec<usize> = (0..=b.len()).collect();
    for (i, ca) in a.chars().enumerate() {
        let mut cur = vec![i + 1];
        for (j, cb) in b.iter().enumerate() {
            let sub = prev[j] + usize::from(ca != *cb);
            cur.push(sub.min(prev[j + 1] + 1).min(cur[j] + 1));
        }
        prev = cur;
    }
    prev[b.len()]
}

/// The closest candidate within a typo's reach.
pub fn suggest<'a>(key: &str, candidates: impl IntoIterator<Item = &'a str>) -> Option<&'a str> {
    let limit = (key.chars().count() / 3).clamp(1, 3);
    candidates
        .into_iter()
        .map(|c| (distance(key, c), c))
        .filter(|(d, _)| *d <= limit)
        .min()
        .map(|(_, c)| c)
}

fn json_type(v: &Value) -> &'static str {
    match v {
        Value::Null => "null",
        Value::Bool(_) => "boolean",
        Value::Number(n) if n.is_i64() || n.is_u64() => "integer",
        Value::Number(_) => "number",
        Value::String(_) => "string",
        Value::Array(_) => "array",
        Value::Object(_) => "object",
    }
}

/// Whether `v` fits one of `types` (empty = anything). Integers fit `number`, and numbers
/// fit `integer` as jsoncpp truncates them.
fn type_fits(v: &Value, types: &[impl AsRef<str>]) -> bool {
    if types.is_empty() || v.is_null() {
        return true;
    }
    let t = json_type(v);
    types.iter().any(|want| {
        let want = want.as_ref();
        want == t || (want == "number" && t == "integer") || (want == "integer" && t == "number")
    })
}

/// The option table's key for a module type: `custom/x` → `custom/<name>`.
fn table_key(kind: &str) -> String {
    let r = noren_kind(kind);
    match r {
        Some(base) => format!("{base}/<name>"),
        None => kind.to_string(),
    }
}

fn noren_kind(kind: &str) -> Option<&str> {
    match kind.split_once('/') {
        Some((b @ ("custom" | "group" | "cffi" | "custom-graph"), n)) if !n.is_empty() => Some(b),
        _ => None,
    }
}

/// Every module type the option table knows, for suggestions.
pub fn known_module_types() -> impl Iterator<Item = &'static str> {
    options().modules.keys().map(String::as_str)
}

/// Checks a config. `compiled` says whether a module type is built into this noren (so a type
/// waybar doesn't document, like `aerospace/workspaces`, still counts as known).
pub fn validate(config: &Value, compiled: &dyn Fn(&str) -> bool) -> Vec<Diagnostic> {
    let mut out = vec![];
    match config {
        Value::Object(_) => validate_bar(config, "bar".into(), compiled, &mut out),
        Value::Array(bars) => {
            if bars.is_empty() {
                out.push(Diagnostic {
                    severity: Severity::Error,
                    location: "config".into(),
                    message: "the config is an empty array: no bars".into(),
                });
            }
            for (i, b) in bars.iter().enumerate() {
                if b.is_object() {
                    let label = b
                        .get("name")
                        .or_else(|| b.get("id"))
                        .and_then(Value::as_str)
                        .map(|n| format!("bar {n:?}"))
                        .unwrap_or_else(|| format!("bar {i}"));
                    validate_bar(b, label, compiled, &mut out);
                } else {
                    out.push(Diagnostic {
                        severity: Severity::Error,
                        location: format!("bar {i}"),
                        message: format!("each bar must be an object, not {}", json_type(b)),
                    });
                }
            }
        }
        other => out.push(Diagnostic {
            severity: Severity::Error,
            location: "config".into(),
            message: format!(
                "the config must be an object or an array of objects, not {}",
                json_type(other)
            ),
        }),
    }
    out
}

/// The module references in a bar, groups included (bounded depth).
fn module_refs(bar: &Value) -> BTreeSet<String> {
    let mut refs = BTreeSet::new();
    let mut queue: Vec<(Value, usize)> = ["modules-left", "modules-center", "modules-right"]
        .iter()
        .filter_map(|k| bar.get(*k).cloned())
        .map(|v| (v, 0))
        .collect();
    while let Some((list, depth)) = queue.pop() {
        for name in list
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
        {
            if refs.insert(name.to_string()) && depth < 8 && name.starts_with("group/") {
                if let Some(children) = bar.get(name).and_then(|g| g.get("modules")) {
                    queue.push((children.clone(), depth + 1));
                }
            }
        }
    }
    refs
}

fn push(out: &mut Vec<Diagnostic>, severity: Severity, location: String, message: String) {
    out.push(Diagnostic {
        severity,
        location,
        message,
    });
}

fn validate_bar(
    bar: &Value,
    label: String,
    compiled: &dyn Fn(&str) -> bool,
    out: &mut Vec<Diagnostic>,
) {
    let o = options();
    let Some(obj) = bar.as_object() else { return };
    let refs = module_refs(bar);

    for (key, v) in obj {
        let loc = format!("{label} › {key}");
        if let Some(info) = o
            .bar
            .get(key)
            .filter(|_| !DRAWER_KEYS.contains(&key.as_str()))
        {
            if !type_fits(v, &info.types) {
                push(
                    out,
                    Severity::Warning,
                    loc.clone(),
                    format!(
                        "expected {}, found {}",
                        info.types.join(" or "),
                        json_type(v)
                    ),
                );
            }
            if let Some(note) = &info.unsupported {
                push(
                    out,
                    Severity::Info,
                    loc,
                    format!("not available on macOS: {note}"),
                );
            }
            continue;
        }
        if let Some((_, types)) = EXTRA_BAR_KEYS
            .iter()
            .chain(NOREN_BAR_KEYS)
            .find(|(k, _)| k == key)
        {
            if !type_fits(v, types) {
                push(
                    out,
                    Severity::Warning,
                    loc,
                    format!("expected {}, found {}", types.join(" or "), json_type(v)),
                );
            }
            continue;
        }
        if refs.contains(key)
            || key.contains('/')
            || key.contains('#')
            || is_module_type(key, compiled)
        {
            continue; // module configs are checked below
        }
        let candidates = o
            .bar
            .keys()
            .map(String::as_str)
            .chain(EXTRA_BAR_KEYS.iter().chain(NOREN_BAR_KEYS).map(|(k, _)| *k))
            .chain(refs.iter().map(String::as_str));
        let hint = suggest(key, candidates)
            .map(|s| format!("; did you mean `{s}`?"))
            .unwrap_or_else(|| {
                "; a module config is only used if the module is in a modules list".into()
            });
        push(
            out,
            Severity::Warning,
            loc,
            format!("unknown key `{key}`{hint}"),
        );
    }

    for r in &refs {
        let m = noren_core_ref(r);
        let loc = format!("{label} › {r}");
        let table = o.modules.get(&table_key(m.0));
        if table.is_none() && !is_module_type(m.0, compiled) {
            let hint = suggest(m.0, known_module_types())
                .map(|s| format!("; did you mean `{s}`?"))
                .unwrap_or_default();
            push(
                out,
                Severity::Warning,
                loc,
                format!("unknown module type `{}`{hint}", m.0),
            );
            continue;
        }
        if let Some(note) = table.and_then(|t| t.unsupported.as_ref()) {
            if !compiled(m.0) {
                push(
                    out,
                    Severity::Warning,
                    loc.clone(),
                    format!("`{}` isn't available on macOS: {note}", m.0),
                );
            }
        }
        let Some(cfg) = bar.get(r.as_str()) else {
            continue;
        };
        let Some(cfg) = cfg.as_object() else {
            push(
                out,
                Severity::Warning,
                loc,
                format!("a module config must be an object, not {}", json_type(cfg)),
            );
            continue;
        };
        if noren_kind(m.0) == Some("group") {
            validate_group(cfg, &loc, out);
            continue;
        }
        validate_module(m.0, table, cfg, &loc, out);
    }
}

/// `(kind, instance)` of a module reference.
fn noren_core_ref(name: &str) -> (&str, Option<&str>) {
    match name.split_once('#') {
        Some((k, i)) => (k, Some(i)),
        None => (name, None),
    }
}

fn is_module_type(kind: &str, compiled: &dyn Fn(&str) -> bool) -> bool {
    noren_kind(kind).is_some() || options().modules.contains_key(kind) || compiled(kind)
}

fn validate_group(cfg: &Map<String, Value>, loc: &str, out: &mut Vec<Diagnostic>) {
    for (k, v) in cfg {
        let ok = match k.as_str() {
            "modules" => v.is_array(),
            "orientation" => v.is_string(),
            "drawer" => {
                if let Some(d) = v.as_object() {
                    for dk in d.keys() {
                        if !DRAWER_KEYS.contains(&dk.as_str()) {
                            let hint = suggest(dk, DRAWER_KEYS.iter().copied())
                                .map(|s| format!("; did you mean `{s}`?"))
                                .unwrap_or_default();
                            out.push(Diagnostic {
                                severity: Severity::Warning,
                                location: format!("{loc} › drawer › {dk}"),
                                message: format!("unknown drawer key `{dk}`{hint}"),
                            });
                        }
                    }
                }
                v.is_object() || v.is_boolean()
            }
            _ => {
                out.push(Diagnostic {
                    severity: Severity::Warning,
                    location: format!("{loc} › {k}"),
                    message: format!(
                        "unknown group key `{k}` (groups take modules, orientation, drawer)"
                    ),
                });
                true
            }
        };
        if !ok {
            out.push(Diagnostic {
                severity: Severity::Warning,
                location: format!("{loc} › {k}"),
                message: format!("unexpected {}", json_type(v)),
            });
        }
    }
}

fn validate_module(
    kind: &str,
    table: Option<&ModuleInfo>,
    cfg: &Map<String, Value>,
    loc: &str,
    out: &mut Vec<Diagnostic>,
) {
    // `custom-graph/load` looks up `custom-graph`.
    let base = noren_kind(kind).unwrap_or(kind);
    let extra: Vec<&str> = NOREN_MODULE_KEYS
        .iter()
        .find(|(k, _)| *k == base)
        .map(|(_, keys)| keys.iter().map(|(k, _)| *k).collect())
        .unwrap_or_default();
    for (k, v) in cfg {
        let info = table.and_then(|t| t.options.get(k));
        if let Some(info) = info {
            let overridden = TYPE_OVERRIDES.iter().find(|(o, _)| o == k).map(|(_, t)| *t);
            let fits = match overridden {
                Some(t) => type_fits(v, t),
                None => type_fits(v, module_types(k, info)),
            };
            if !fits {
                out.push(Diagnostic {
                    severity: Severity::Warning,
                    location: format!("{loc} › {k}"),
                    message: format!(
                        "expected {}, found {}",
                        info.types.join(" or "),
                        json_type(v)
                    ),
                });
            }
            if let Some(note) = &info.unsupported {
                out.push(Diagnostic {
                    severity: Severity::Info,
                    location: format!("{loc} › {k}"),
                    message: format!("not available on macOS: {note}"),
                });
            }
            continue;
        }
        if COMMON_MODULE_KEYS.contains(&k.as_str())
            || extra.contains(&k.as_str())
            || is_pattern_key(k)
        {
            continue;
        }
        // A module waybar doesn't document (noren's own) can't be checked key by key.
        let Some(table) = table else { continue };
        let candidates = table
            .options
            .keys()
            .map(String::as_str)
            .chain(COMMON_MODULE_KEYS.iter().copied())
            .chain(extra.iter().copied());
        let hint = suggest(k, candidates)
            .map(|s| format!("; did you mean `{s}`?"))
            .unwrap_or_default();
        out.push(Diagnostic {
            severity: Severity::Warning,
            location: format!("{loc} › {k}"),
            message: format!("unknown option `{k}` for {kind}{hint}"),
        });
    }
}

/// The bar options noren reads outside geometry (which `noren_core::geometry` parses), with
/// waybar's defaults (NORE-201).
#[derive(Debug, Clone, PartialEq)]
pub struct BarOptions {
    pub id: Option<String>,
    pub name: Option<String>,
    /// `top` / `bottom` / `overlay`; waybar defaults to `bottom`.
    pub layer: String,
    /// `dock` / `hide` / `invisible` / `overlay`; `None` = waybar's default (dock).
    pub mode: Option<String>,
    pub start_hidden: bool,
    /// `press` / `release`: when hide mode's modifier counts as pressed.
    pub modifier_reset: String,
    pub exclusive: bool,
    pub passthrough: bool,
    pub reload_style_on_change: bool,
    /// What SIGUSR1 / SIGUSR2 do: `toggle`, `reload`, `show`, `hide` or a mode name.
    pub on_sigusr1: String,
    pub on_sigusr2: String,
    pub blur: bool,
}

impl Default for BarOptions {
    fn default() -> Self {
        BarOptions {
            id: None,
            name: None,
            layer: "bottom".into(),
            mode: None,
            start_hidden: false,
            modifier_reset: "press".into(),
            exclusive: true,
            passthrough: false,
            reload_style_on_change: false,
            on_sigusr1: "toggle".into(),
            on_sigusr2: "reload".into(),
            blur: false,
        }
    }
}

impl BarOptions {
    /// Reads a bar object; wrong types keep the default (`noren validate` reports them).
    pub fn from_config(bar: &Value) -> Self {
        let d = BarOptions::default();
        let s = |k: &str| bar.get(k).and_then(Value::as_str).map(str::to_owned);
        let b = |k: &str, def: bool| bar.get(k).and_then(Value::as_bool).unwrap_or(def);
        BarOptions {
            id: s("id"),
            name: s("name"),
            layer: s("layer").unwrap_or(d.layer),
            mode: s("mode"),
            start_hidden: b("start_hidden", d.start_hidden),
            modifier_reset: s("modifier-reset").unwrap_or(d.modifier_reset),
            exclusive: b("exclusive", d.exclusive),
            passthrough: b("passthrough", d.passthrough),
            reload_style_on_change: b("reload_style_on_change", d.reload_style_on_change),
            on_sigusr1: s("on-sigusr1").unwrap_or(d.on_sigusr1),
            on_sigusr2: s("on-sigusr2").unwrap_or(d.on_sigusr2),
            blur: b("blur", d.blur),
        }
    }
}

fn schema_types(types: &[impl AsRef<str>]) -> Value {
    match types.len() {
        0 => json!({}),
        1 => json!({"type": types[0].as_ref()}),
        _ => json!({"type": types.iter().map(AsRef::as_ref).collect::<Vec<_>>()}),
    }
}

fn option_schema(info: &OptionInfo) -> Value {
    let mut s = schema_types(&info.types);
    let obj = s.as_object_mut().expect("object");
    if let Some(d) = &info.default {
        obj.insert("description".into(), json!(format!("waybar default: {d}")));
    }
    if let Some(note) = &info.unsupported {
        obj.insert("deprecated".into(), json!(true));
        obj.insert(
            "description".into(),
            json!(format!("not available on macOS: {note}")),
        );
    }
    s
}

/// A regex matching config keys of module `kind` (with an optional `#instance`).
fn key_pattern(kind: &str) -> String {
    let esc = |s: &str| {
        s.chars()
            .flat_map(|c| {
                if "\\.^$|?*+()[]{}".contains(c) {
                    vec!['\\', c]
                } else {
                    vec![c]
                }
            })
            .collect::<String>()
    };
    match kind.strip_suffix("/<name>") {
        Some(base) => format!("^{}/[^#]+(#.*)?$", esc(base)),
        None => format!("^{}(#.*)?$", esc(kind)),
    }
}

/// The JSON Schema (draft 2020-12) of a noren / waybar config (NORE-205).
pub fn json_schema() -> Value {
    let o = options();
    let mut defs = Map::new();
    let mut pattern_props = Map::new();
    let common_props: Map<String, Value> = COMMON_MODULE_KEYS
        .iter()
        .map(|k| (k.to_string(), json!({})))
        .collect();
    let pattern_keys = json!({
        "^format-": {"type": "string"},
        "^tooltip-format-": {"type": "string"},
        "^on-(double-|triple-)?(click|scroll)": {"type": "string"},
    });
    for (kind, m) in &o.modules {
        let def = format!("module:{kind}");
        let mut props = common_props.clone();
        for (k, info) in &m.options {
            props.insert(k.clone(), option_schema(info));
        }
        let base = kind.strip_suffix("/<name>").unwrap_or(kind);
        if let Some((_, keys)) = NOREN_MODULE_KEYS.iter().find(|(k, _)| *k == base) {
            for (k, description) in *keys {
                props.insert(k.to_string(), json!({ "description": description }));
            }
        }
        let schema = if base == "group" {
            json!({
                "type": "object",
                "properties": {
                    "modules": {"type": "array", "items": {"type": "string"}},
                    "orientation": {"enum": ["inherit", "orthogonal", "vertical", "horizontal"]},
                    "drawer": {
                        "type": "object",
                        "properties": DRAWER_KEYS.iter().map(|k| (k.to_string(), o.bar.get(*k).map(option_schema).unwrap_or(json!({})))).collect::<Map<_, _>>(),
                        "additionalProperties": false,
                    },
                },
                "additionalProperties": false,
            })
        } else {
            let mut s = json!({
                "type": "object",
                "properties": props,
                "patternProperties": pattern_keys.clone(),
                "additionalProperties": false,
            });
            if let Some(note) = &m.unsupported {
                s["deprecated"] = json!(true);
                s["description"] = json!(format!("not available on macOS: {note}"));
            }
            s
        };
        defs.insert(def.clone(), schema);
        pattern_props.insert(key_pattern(kind), json!({"$ref": format!("#/$defs/{def}")}));
    }
    let mut bar_props = Map::new();
    for (k, info) in &o.bar {
        if !DRAWER_KEYS.contains(&k.as_str()) {
            bar_props.insert(k.clone(), option_schema(info));
        }
    }
    for (k, types) in EXTRA_BAR_KEYS.iter().chain(NOREN_BAR_KEYS) {
        bar_props.insert(k.to_string(), schema_types(types));
    }
    for k in ["modules-left", "modules-center", "modules-right"] {
        bar_props.insert(
            k.into(),
            json!({"type": "array", "items": {"type": "string"}}),
        );
    }
    bar_props.insert(
        "include".into(),
        json!({"type": ["string", "array"], "items": {"type": "string"}}),
    );
    defs.insert(
        "bar".into(),
        json!({
            "type": "object",
            "properties": bar_props,
            "patternProperties": pattern_props,
        }),
    );
    json!({
        "$schema": "https://json-schema.org/draft/2020-12/schema",
        "title": format!("noren config (waybar {} schema)", o.waybar_version),
        "oneOf": [
            {"$ref": "#/$defs/bar"},
            {"type": "array", "items": {"$ref": "#/$defs/bar"}},
        ],
        "$defs": defs,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn compiled(kind: &str) -> bool {
        matches!(
            kind,
            "niri/workspaces" | "aerospace/workspaces" | "clock" | "battery"
        )
    }

    fn messages(c: Value) -> Vec<String> {
        validate(&c, &compiled)
            .iter()
            .map(ToString::to_string)
            .collect()
    }

    #[test]
    fn suggestions() {
        assert_eq!(suggest("heigth", ["height", "width"]), Some("height"));
        assert_eq!(
            suggest("format-icon", ["format-icons", "format"]),
            Some("format-icons")
        );
        assert_eq!(suggest("zzzzzz", ["height"]), None);
    }

    #[test]
    fn clean_config_has_no_diagnostics() {
        let c = crate::load::parse_str(crate::DEFAULT_CONFIG, "default".as_ref()).unwrap();
        let d = validate(&c, &compiled);
        assert!(d.iter().all(|d| d.severity == Severity::Info), "{d:#?}");
    }

    #[test]
    fn unknown_keys_types_and_unsupported() {
        let m = messages(json!({
            "heigth": 30,
            "spacing": "4",
            "ipc": true,
            "modules-left": ["sway/workspaces", "batery", "custom/x", "group/g", "aerospace/workspaces"],
            "modules-right": ["clock#utc"],
            "clock#utc": {"format": "{:%H}", "tooltip-fromat": "x", "format-alt": "y", "on-click-right": "z"},
            "custom/x": {"exec": "date", "interval": "once", "priority": 2},
            "group/g": {"modules": ["battery"], "drawer": {"transition-duraton": 3}, "bogus": 1},
            "battery": {"states": {"warning": 30}, "bat": "BAT0", "design-capacity": true},
        }));
        let has = |needle: &str| m.iter().any(|s| s.contains(needle));
        assert!(
            has("unknown key `heigth`; did you mean `height`?"),
            "{m:#?}"
        );
        assert!(
            has("bar › spacing: expected integer, found string"),
            "{m:#?}"
        );
        assert!(has("info: bar › ipc: not available on macOS"), "{m:#?}");
        assert!(
            has("`sway/workspaces` isn't available on macOS: use `niri/*`"),
            "{m:#?}"
        );
        assert!(
            has("unknown module type `batery`; did you mean `battery`?"),
            "{m:#?}"
        );
        assert!(has("clock#utc › tooltip-fromat: unknown option `tooltip-fromat` for clock; did you mean `tooltip-format`?"), "{m:#?}");
        assert!(
            has("drawer › transition-duraton: unknown drawer key"),
            "{m:#?}"
        );
        assert!(has("group/g › bogus: unknown group key"), "{m:#?}");
        assert!(
            !has("format-alt")
                && !has("on-click-right")
                && !has("custom/x")
                && !has("› aerospace/workspaces"),
            "{m:#?}"
        );
        assert!(!has("battery › states") && !has("battery › bat"), "{m:#?}");
    }

    #[test]
    fn bad_shapes() {
        assert!(messages(json!(3))[0].contains("object or an array"));
        assert!(messages(json!([]))[0].contains("empty array"));
        assert!(messages(json!([1]))[0].contains("must be an object"));
        let m = messages(json!({"modules-left": ["clock"], "clock": "nope"}));
        assert!(m[0].contains("module config must be an object"), "{m:?}");
    }

    #[test]
    fn bar_options_defaults() {
        let b = BarOptions::from_config(
            &json!({"id": "main", "mode": "hide", "start_hidden": true, "exclusive": "x"}),
        );
        assert_eq!(b.id.as_deref(), Some("main"));
        assert_eq!(b.mode.as_deref(), Some("hide"));
        assert!(b.start_hidden && b.exclusive);
        assert_eq!(b.layer, "bottom");
        assert_eq!(b.on_sigusr1, "toggle");
    }

    #[test]
    fn schema_shape() {
        let s = json_schema();
        assert!(s["$defs"]["bar"]["properties"]["height"].is_object());
        assert!(s["$defs"]["bar"]["properties"]
            .get("transition-duration")
            .is_none());
        let pats = s["$defs"]["bar"]["patternProperties"].as_object().unwrap();
        assert!(pats.contains_key("^battery(#.*)?$"));
        assert!(pats.contains_key("^custom/[^#]+(#.*)?$"));
        assert!(pats.contains_key("^sway/workspaces(#.*)?$"));
        assert_eq!(
            s["$defs"]["module:sway/workspaces"]["deprecated"],
            json!(true)
        );
        assert!(
            s["$defs"]["module:group/<name>"]["properties"]["drawer"]["properties"]["reveal-delay"]
                .is_object()
        );
    }
}
