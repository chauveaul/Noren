//! `niri/language` (NORE-276), after waybar's `modules/niri/language.cpp`: the current keyboard
//! layout in `label#language`, with the layout's short name as a class (`#language.us`).
//!
//! macOS's current input source is the truth: makiwm only mirrors it (and switches layouts
//! through it), and makiwm 0.4.11 reports its layouts once without `KeyboardLayoutSwitched`
//! events, so its index goes stale. makiwm's report is the fallback when macOS gives none.
//! The layout is described from the enabled input sources (see [`crate::language`]).
//!
//! `format-<lang>` and `format-<lang>-<variant>` (`<lang>` is `{shortDescription}`) replace
//! `{}` in `format`, as in waybar; otherwise `{}`/`{long}`, `{short}`, `{shortDescription}`
//! and `{variant}` are filled in, and the result is trimmed.

use noren_format::{markup, Args};
use serde_json::Value;

use crate::label::{LabelConfig, LabelState, Render};
use crate::language::{self, Layout, SourceInfo};
use crate::niri::{self, State};
use crate::runtime::{BoxFuture, Command, Content, Ctx, Module};

pub fn create(config: &Value) -> Box<dyn Module> {
    Box::new(Language {
        label: LabelConfig::from_config(config, "{}", false),
        config: config.clone(),
    })
}

struct Language {
    label: LabelConfig,
    config: Value,
}

/// noren's click-to-cycle: the enabled source after the current one (wrapping), or before it
/// with `back`.
pub fn next_source(inputs: &Inputs, back: bool) -> Option<String> {
    let n = inputs.enabled.len();
    if n < 2 {
        return None;
    }
    let cur = inputs
        .current
        .as_ref()
        .and_then(|c| inputs.enabled.iter().position(|e| e.id == c.id))
        .unwrap_or(0);
    let i = if back {
        (cur + n - 1) % n
    } else {
        (cur + 1) % n
    };
    Some(inputs.enabled[i].id.clone())
}

/// What the module knows: makiwm's layouts (if it sends them) and macOS's input sources.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Inputs {
    pub current: Option<SourceInfo>,
    pub enabled: Vec<SourceInfo>,
}

/// The layout to show: macOS's current input source, else makiwm's current layout.
pub fn current(state: &State, inputs: &Inputs) -> Option<Layout> {
    if let Some(s) = &inputs.current {
        return Some(language::layout(s));
    }
    let k = state.keyboard.as_ref()?;
    k.names
        .get(k.current_idx)
        .map(|name| language::layout_named(name, &inputs.enabled))
}

/// waybar's `doUpdate`.
pub fn render(cfg: &LabelConfig, config: &Value, label: &LabelState, l: &Layout) -> Content {
    let lang_format = |key: String| config.get(&key).and_then(Value::as_str).map(str::to_owned);
    let special = lang_format(format!("format-{}-{}", l.short_description, l.variant))
        .filter(|_| !l.variant.is_empty())
        .or_else(|| lang_format(format!("format-{}", l.short_description)));
    let long = markup::escape(&l.long);
    // waybar fills only `{}` when a `format-<lang>` matches (named fields there are a format
    // error); filling them too changes nothing for working configs.
    let args = Args::new()
        .positional(special.clone().unwrap_or_else(|| long.clone()))
        .arg("long", long.clone())
        .arg("short", l.short.clone())
        .arg("shortDescription", l.short_description.clone())
        .arg("variant", l.variant.clone());
    let classes = if l.short.is_empty() {
        vec![]
    } else {
        vec![l.short.clone()]
    };
    let mut c = label.render(
        cfg,
        Render {
            args,
            classes,
            ..Default::default()
        },
    );
    if special.is_none() {
        c.text = c.text.trim().to_string();
    }
    c.visible = !c.text.is_empty();
    c
}

fn to_info(s: noren_macos::input_source::Source) -> SourceInfo {
    SourceInfo {
        id: s.id,
        name: s.name,
        languages: s.languages,
    }
}

fn read_inputs() -> Inputs {
    let s = noren_macos::input_source::latest().unwrap_or_default();
    Inputs {
        current: s.current.map(to_info),
        enabled: s.enabled.into_iter().map(to_info).collect(),
    }
}

impl Module for Language {
    fn run(self: Box<Self>, mut ctx: Ctx) -> BoxFuture {
        Box::pin(async move {
            let mut label = LabelState::default();
            let sub = niri::subscribe();
            let mut niri_rx = sub.rx.clone();
            let (tx, mut tis_rx) = tokio::sync::mpsc::unbounded_channel::<()>();
            let _watch = noren_macos::input_source::watch(move || {
                let _ = tx.send(());
            });
            let mut inputs = read_inputs();
            loop {
                let shown = current(&niri_rx.borrow_and_update(), &inputs);
                let content = match shown {
                    Some(l) => render(&self.label, &self.config, &label, &l),
                    None => Content::hidden(),
                };
                ctx.publish(content);
                tokio::select! {
                    r = niri_rx.changed() => if r.is_err() { return },
                    Some(()) = tis_rx.recv() => inputs = read_inputs(),
                    cmd = ctx.commands.recv() => match cmd {
                        Some(Command::Event { name, ran_command, .. }) => {
                            // ➕ Without an on-click of its own, a click switches to the next
                            // layout (right click: the previous one).
                            let back = name == "on-click-right";
                            if !ran_command && (name == "on-click" || back) {
                                if let Some(id) = next_source(&inputs, back) {
                                    noren_macos::input_source::select_async(id);
                                }
                                continue;
                            }
                            label.handle_event(&self.label, &name);
                        }
                        Some(_) => {}
                        None => return,
                    },
                }
            }
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::niri::KeyboardLayouts;
    use serde_json::json;

    fn inputs() -> Inputs {
        let ca = SourceInfo {
            id: "com.apple.keylayout.Canadian".into(),
            name: "Canadian".into(),
            languages: vec!["en".into()],
        };
        let fr = SourceInfo {
            id: "com.apple.keylayout.CanadianFrench-PC".into(),
            name: "Canadian – PC".into(),
            languages: vec!["fr".into()],
        };
        Inputs {
            current: Some(ca.clone()),
            enabled: vec![ca, fr],
        }
    }

    fn show(config: Value, state: &State) -> Content {
        let cfg = LabelConfig::from_config(&config, "{}", false);
        let l = current(state, &inputs()).unwrap();
        render(&cfg, &config, &LabelState::default(), &l)
    }

    #[test]
    fn clicks_cycle_layouts() {
        let i = inputs();
        assert_eq!(
            next_source(&i, false).as_deref(),
            Some("com.apple.keylayout.CanadianFrench-PC")
        );
        assert_eq!(
            next_source(&i, true).as_deref(),
            Some("com.apple.keylayout.CanadianFrench-PC")
        );
        let one = Inputs {
            enabled: i.enabled[..1].to_vec(),
            ..i
        };
        assert_eq!(next_source(&one, false), None);
    }

    #[test]
    fn follows_macos_without_makiwm_layouts() {
        let c = show(json!({}), &State::default());
        assert_eq!(c.text, "Canadian");
        assert_eq!(c.classes, ["ca"]);
        let c = show(
            json!({"format": " {short}-{variant} ({shortDescription}) "}),
            &State::default(),
        );
        assert_eq!(c.text, "ca-eng (en)", "trimmed like waybar");
    }

    #[test]
    fn macos_wins_over_a_stale_makiwm_and_language_formats_fill_the_braces() {
        let state = State {
            keyboard: Some(KeyboardLayouts {
                names: vec!["Canadian".into(), "Canadian – PC".into()],
                current_idx: 1,
            }),
            ..Default::default()
        };
        // makiwm says "Canadian – PC" but macOS's current source is "Canadian".
        let c = show(json!({"format": "⌨ {}", "format-en": "EN"}), &state);
        assert_eq!(c.text, "⌨ EN");
        // Without macOS's answer, makiwm's index is used.
        let cfg = json!({"format": "⌨ {}", "format-fr": "FR"});
        let l = current(
            &state,
            &Inputs {
                current: None,
                ..inputs()
            },
        )
        .unwrap();
        let label = LabelConfig::from_config(&cfg, "{}", false);
        assert_eq!(
            render(&label, &cfg, &LabelState::default(), &l).text,
            "⌨ FR"
        );
        // -<variant> beats the plain language.
        let c = show(
            json!({"format-en": "EN", "format-en-eng": "EN (Canada)"}),
            &state,
        );
        assert_eq!(c.text, "EN (Canada)");
        let c = show(json!({"format": "{} {short}", "format-en": "EN"}), &state);
        assert_eq!(c.text, "EN ca");
        // An empty result hides it.
        let c = show(json!({"format-en": ""}), &State::default());
        assert!(!c.visible);
    }
}
