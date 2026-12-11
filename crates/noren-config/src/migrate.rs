//! `noren migrate` (NORE-511): turns a Linux waybar config into one that runs well on macOS.
//!
//! It edits the text rather than re-serializing JSON, so comments, order and formatting
//! survive. Three kinds of rule, each reported with its line:
//! - **modules** (NORE-512): compositor modules become their macOS counterparts
//!   (`sway/workspaces` → `niri/workspaces`, which follows makiwm, AeroSpace, yabai or Spaces);
//!   ones with no counterpart are reported for you to remove.
//! - **commands**: Linux tools in `on-click`/`exec` strings become macOS ones
//!   (`pactl`/`wpctl`/`pamixer` → `noren audio`, `brightnessctl` → `noren brightness`,
//!   `pavucontrol` → `noren audio menu`, settings apps → System Settings).
//! - **options**: bar options macOS can't honour are commented out.
//!
//! With `notch` (the target Mac's built-in display has one), a top bar's `modules-center`
//! moves to the start of `modules-right`, so it doesn't sit beside the notch at a side noren
//! picks at runtime (NORE-514).

use regex::Regex;
use serde_json::Value;

/// One change, or one thing left for you.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Change {
    /// 1-based line in the input (0: the whole file).
    pub line: usize,
    pub kind: Kind,
    pub message: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// Rewritten.
    Changed,
    /// Left alone, but worth a look.
    Note,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Migration {
    pub text: String,
    pub changes: Vec<Change>,
}

/// Compositor modules and what replaces them on macOS. `None`: nothing does.
pub const MODULES: &[(&str, Option<&str>, &str)] = &[
    (
        "sway/workspaces",
        Some("niri/workspaces"),
        "follows makiwm, AeroSpace, yabai or Spaces",
    ),
    (
        "hyprland/workspaces",
        Some("niri/workspaces"),
        "follows makiwm, AeroSpace, yabai or Spaces",
    ),
    (
        "river/tags",
        Some("niri/workspaces"),
        "follows makiwm, AeroSpace, yabai or Spaces",
    ),
    (
        "dwl/tags",
        Some("niri/workspaces"),
        "follows makiwm, AeroSpace, yabai or Spaces",
    ),
    (
        "wlr/workspaces",
        Some("niri/workspaces"),
        "follows makiwm, AeroSpace, yabai or Spaces",
    ),
    (
        "ext/workspaces",
        Some("niri/workspaces"),
        "follows makiwm, AeroSpace, yabai or Spaces",
    ),
    (
        "wayfire/workspaces",
        Some("niri/workspaces"),
        "follows makiwm, AeroSpace, yabai or Spaces",
    ),
    (
        "mango/workspaces",
        Some("niri/workspaces"),
        "follows makiwm, AeroSpace, yabai or Spaces",
    ),
    (
        "umbriel/workspaces",
        Some("niri/workspaces"),
        "follows makiwm, AeroSpace, yabai or Spaces",
    ),
    (
        "sway/window",
        Some("niri/window"),
        "the focused window's title and app",
    ),
    (
        "hyprland/window",
        Some("niri/window"),
        "the focused window's title and app",
    ),
    (
        "river/window",
        Some("niri/window"),
        "the focused window's title and app",
    ),
    (
        "dwl/window",
        Some("niri/window"),
        "the focused window's title and app",
    ),
    (
        "wayfire/window",
        Some("niri/window"),
        "the focused window's title and app",
    ),
    (
        "mango/window",
        Some("niri/window"),
        "the focused window's title and app",
    ),
    (
        "umbriel/window",
        Some("niri/window"),
        "the focused window's title and app",
    ),
    (
        "sway/language",
        Some("niri/language"),
        "the macOS input source; click to switch",
    ),
    (
        "hyprland/language",
        Some("niri/language"),
        "the macOS input source; click to switch",
    ),
    (
        "mango/language",
        Some("niri/language"),
        "the macOS input source; click to switch",
    ),
    (
        "sway/mode",
        None,
        "binding modes don't exist on macOS; AeroSpace users have `aerospace/mode`",
    ),
    (
        "hyprland/submap",
        None,
        "submaps don't exist on macOS; AeroSpace users have `aerospace/mode`",
    ),
    ("river/mode", None, "binding modes don't exist on macOS"),
    ("mango/keymode", None, "binding modes don't exist on macOS"),
    ("sway/scratchpad", None, "there's no scratchpad on macOS"),
    ("hyprland/windowcount", None, "no counterpart yet"),
    ("river/layout", None, "no counterpart"),
    ("umbriel/layout", None, "no counterpart"),
    ("mango/layout", None, "no counterpart"),
    ("gamemode", None, "Feral GameMode is Linux-only"),
    ("jack", None, "no JACK server on macOS by default"),
    ("sndio", None, "sndio is OpenBSD's audio system"),
    ("gps", None, "gpsd is Linux-only"),
    ("wwan", None, "no ModemManager on macOS"),
];

/// Linux commands and their macOS replacements, applied inside string values. `$1`… are the
/// pattern's groups.
pub const COMMANDS: &[(&str, &str, &str)] = &[
    (
        r"pactl set-sink-volume @DEFAULT_SINK@ ([+-]?\d+%)",
        "noren audio volume $1",
        "volume via CoreAudio",
    ),
    (
        r"pactl set-sink-mute @DEFAULT_SINK@ toggle",
        "noren audio mute toggle",
        "mute via CoreAudio",
    ),
    (
        r"pactl set-source-mute @DEFAULT_SOURCE@ toggle",
        "noren audio source mute toggle",
        "input mute via CoreAudio",
    ),
    (
        r"wpctl set-volume(?: -l [\d.]+)? @DEFAULT_AUDIO_SINK@ (\d+%)\+",
        "noren audio volume +$1",
        "volume via CoreAudio",
    ),
    (
        r"wpctl set-volume(?: -l [\d.]+)? @DEFAULT_AUDIO_SINK@ (\d+%)-",
        "noren audio volume -$1",
        "volume via CoreAudio",
    ),
    (
        r"wpctl set-mute @DEFAULT_AUDIO_SINK@ toggle",
        "noren audio mute toggle",
        "mute via CoreAudio",
    ),
    (
        r"wpctl set-mute @DEFAULT_AUDIO_SOURCE@ toggle",
        "noren audio source mute toggle",
        "input mute via CoreAudio",
    ),
    (
        r"pamixer -i (\d+)",
        "noren audio volume +$1%",
        "volume via CoreAudio",
    ),
    (
        r"pamixer -d (\d+)",
        "noren audio volume -$1%",
        "volume via CoreAudio",
    ),
    (
        r"pamixer -t",
        "noren audio mute toggle",
        "mute via CoreAudio",
    ),
    (
        r"\bpavucontrol\b",
        "noren audio menu",
        "pick the output from a menu",
    ),
    (
        r"\bhelvum\b|\bqpwgraph\b",
        "noren audio menu",
        "pick the output from a menu",
    ),
    (
        r"brightnessctl (?:-q )?set (\d+%)\+",
        "noren brightness +$1",
        "display brightness",
    ),
    (
        r"brightnessctl (?:-q )?set (\d+%)-",
        "noren brightness -$1",
        "display brightness",
    ),
    (
        r"light -A (\d+)",
        "noren brightness +$1%",
        "display brightness",
    ),
    (
        r"light -U (\d+)",
        "noren brightness -$1%",
        "display brightness",
    ),
    (
        r"\bblueman-manager\b|\bblueberry\b",
        "open x-apple.systempreferences:com.apple.BluetoothSettings",
        "Bluetooth settings",
    ),
    (
        r"\b(?:kitty|foot|alacritty) -e nmtui\b|\bnm-connection-editor\b|\bnmtui\b",
        "open x-apple.systempreferences:com.apple.Network-Settings.extension",
        "Network settings",
    ),
    (r"\bsystemctl suspend\b", "pmset sleepnow", "sleep"),
    (
        r"\b(?:swaylock|hyprlock|loginctl lock-session)\b",
        "pmset displaysleepnow",
        "locks if a password is required right after sleep",
    ),
    (r"\bxdg-open\b", "open", "macOS's opener"),
    (r"\bgnome-calendar\b", "open -a Calendar", "Calendar"),
    (
        r"\bgnome-system-monitor\b",
        "open -a 'Activity Monitor'",
        "Activity Monitor",
    ),
];

/// Commands with no automatic rewrite: noted, not changed.
const COMMAND_NOTES: &[(&str, &str)] = &[
    (
        r"\b(?:swaymsg|hyprctl|riverctl|niri msg)\b",
        "a compositor command: use `makiwm msg`, `aerospace` or `yabai -m`",
    ),
    (
        r"\bnotify-send\b",
        "no notify-send: `osascript -e 'display notification \"…\"'`",
    ),
    (
        r"\bsystemctl\b|\bloginctl\b",
        "no systemd: launchctl, pmset or shutdown",
    ),
    (
        r"\bwlogout\b|\bnwgbar\b",
        "no Wayland logout menu: a `menu` module with sleep/restart/shut down actions",
    ),
    (
        r"/sys/class/|/proc/",
        "Linux kernel files don't exist on macOS",
    ),
    (
        r"\bplayerctl\b",
        "use the mpris module's clicks, or `nowplaying-cli`",
    ),
];

/// Bar options with no meaning on macOS (waybar 0.16.0's ❌ rows): commented out.
const BAR_OPTIONS: &[(&str, &str)] = &[
    ("ipc", "sway's bar IPC; `noren msg` replaces it"),
    (
        "gtk-layer-shell",
        "layer shell is Wayland's; noren uses NSPanel",
    ),
    (
        "exclusive",
        "the bar reserves its space unless it overlays the menu bar",
    ),
    (
        "passthrough",
        "use `\"layer\": \"bottom\"` or a transparent window for click-through",
    ),
];

fn line_of(text: &str, offset: usize) -> usize {
    text[..offset].matches('\n').count() + 1
}

/// Migrates `text` (a waybar config). `notch`: the Mac it's for has a notched built-in
/// display.
pub fn migrate(text: &str, notch: bool) -> Migration {
    let mut changes = vec![];
    let mut out = text.to_string();

    // Modules: every quoted occurrence, keys and list entries alike, instances included.
    for (from, to, why) in MODULES {
        let re =
            Regex::new(&format!(r#""{}(#[^"]*)?""#, regex::escape(from))).expect("module rule");
        let found: Vec<(usize, String)> = re
            .captures_iter(&out)
            .map(|c| {
                (
                    c.get(0).unwrap().start(),
                    c.get(1).map_or(String::new(), |m| m.as_str().to_string()),
                )
            })
            .collect();
        if found.is_empty() {
            continue;
        }
        let first = line_of(&out, found[0].0);
        match to {
            Some(to) => {
                out = re
                    .replace_all(&out, format!("\"{to}$1\"").as_str())
                    .into_owned();
                changes.push(Change {
                    line: first,
                    kind: Kind::Changed,
                    message: format!("`{from}` → `{to}`: {why}"),
                });
            }
            None => changes.push(Change {
                line: first,
                kind: Kind::Note,
                message: format!("`{from}` isn't available on macOS ({why}); remove it"),
            }),
        }
    }

    // Commands, inside string values only.
    let strings = Regex::new(r#""(?:[^"\\]|\\.)*""#).expect("string literal");
    for (pattern, replacement, why) in COMMANDS {
        let re = Regex::new(pattern).expect("command rule");
        let mut hit = None;
        let replaced = strings.replace_all(&out, |caps: &regex::Captures| {
            let s = caps.get(0).unwrap();
            if re.is_match(s.as_str()) {
                hit.get_or_insert(s.start());
                re.replace_all(s.as_str(), *replacement).into_owned()
            } else {
                s.as_str().to_string()
            }
        });
        if let Some(at) = hit {
            let line = line_of(&out, at);
            let before = re
                .find(&out[at..])
                .map(|m| m.as_str().to_string())
                .unwrap_or_default();
            out = replaced.into_owned();
            changes.push(Change {
                line,
                kind: Kind::Changed,
                message: format!(
                    "`{before}` → `{}`: {why}",
                    re.replace(&before, *replacement)
                ),
            });
        }
    }
    for (pattern, why) in COMMAND_NOTES {
        let re = Regex::new(pattern).expect("note rule");
        for s in strings.find_iter(&out) {
            if re.is_match(s.as_str()) {
                changes.push(Change {
                    line: line_of(&out, s.start()),
                    kind: Kind::Note,
                    message: format!("{}: {why}", s.as_str()),
                });
            }
        }
    }

    // Bar options macOS can't honour: comment out simple one-line entries.
    for (key, why) in BAR_OPTIONS {
        let re = Regex::new(&format!(
            r#"(?m)^([ \t]*)("{key}"\s*:\s*[^,\[{{\n]+,?[ \t]*)$"#
        ))
        .expect("option rule");
        if let Some(m) = re.find(&out) {
            let line = line_of(&out, m.start());
            out = re
                .replace(
                    &out,
                    format!("${{1}}// noren migrate: {why}\n${{1}}// ${{2}}").as_str(),
                )
                .into_owned();
            changes.push(Change {
                line,
                kind: Kind::Changed,
                message: format!("commented out `{key}`: {why}"),
            });
        }
    }

    if notch {
        notch_center(&mut out, &mut changes);
    }
    changes.sort_by_key(|c| c.line);
    Migration { text: out, changes }
}

/// Moves a top bar's `modules-center` into `modules-right` (NORE-514). Only for a single-bar
/// config whose two lists are written inline (`[...]` on one line each); otherwise it notes it.
fn notch_center(out: &mut String, changes: &mut Vec<Change>) {
    let Ok((value, _)) = crate::jsonc::parse(out) else {
        return;
    };
    let bars: Vec<&Value> = match &value {
        Value::Array(a) => a.iter().collect(),
        v => vec![v],
    };
    let tops: Vec<&&Value> = bars
        .iter()
        .filter(|b| b.get("position").and_then(Value::as_str).unwrap_or("top") == "top")
        .filter(|b| {
            b.get("modules-center")
                .and_then(Value::as_array)
                .is_some_and(|a| !a.is_empty())
        })
        .collect();
    if tops.is_empty() {
        return;
    }
    let center = Regex::new(r#"(?m)^([ \t]*)"modules-center"\s*:\s*\[([^\]\n]*)\]"#).unwrap();
    let right = Regex::new(r#"(?m)"modules-right"\s*:\s*\[([^\]\n]*)\]"#).unwrap();
    let inline =
        bars.len() == 1 && center.find_iter(out).count() == 1 && right.find_iter(out).count() == 1;
    if !inline {
        changes.push(Change {
            line: 0,
            kind: Kind::Note,
            message: "this Mac has a notch: `modules-center` will sit beside it, on the side with \
                      more room; move those modules to `modules-left` or `modules-right` to choose"
                .into(),
        });
        return;
    }
    let c = center.captures(out).unwrap();
    let line = line_of(out, c.get(0).unwrap().start());
    let moved = c
        .get(2)
        .unwrap()
        .as_str()
        .trim()
        .trim_end_matches(',')
        .to_string();
    let indent = c.get(1).unwrap().as_str().to_string();
    *out = center
        .replace(out, format!("{indent}// noren migrate: moved beside the notch, to modules-right\n{indent}\"modules-center\": []").as_str())
        .into_owned();
    *out = right
        .replace(out, |r: &regex::Captures| {
            let rest = r.get(1).unwrap().as_str().trim();
            if rest.is_empty() {
                format!("\"modules-right\": [{moved}]")
            } else {
                format!("\"modules-right\": [{moved}, {rest}]")
            }
        })
        .into_owned();
    changes.push(Change {
        line,
        kind: Kind::Changed,
        message: format!(
            "this Mac has a notch: moved modules-center ({moved}) to the start of modules-right"
        ),
    });
}

/// The report `noren migrate` prints.
pub fn report(changes: &[Change]) -> String {
    let mut s = String::new();
    for c in changes {
        let mark = match c.kind {
            Kind::Changed => "changed",
            Kind::Note => "check  ",
        };
        let at = if c.line == 0 {
            "     ".to_string()
        } else {
            format!("{:>5}", c.line)
        };
        s.push_str(&format!("{mark} {at}  {}\n", c.message));
    }
    let changed = changes.iter().filter(|c| c.kind == Kind::Changed).count();
    let notes = changes.len() - changed;
    s.push_str(&format!("{changed} change(s), {notes} thing(s) to check\n"));
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    const LINUX: &str = r#"{
  // my bar
  "layer": "top",
  "ipc": true,
  "modules-left": ["hyprland/workspaces", "hyprland/submap"],
  "modules-center": ["hyprland/window"],
  "modules-right": ["pulseaudio", "clock"],
  "hyprland/workspaces": {"format": "{name}"},
  "hyprland/window#title": {"max-length": 40},
  "pulseaudio": {
    "on-click": "pavucontrol",
    "on-scroll-up": "wpctl set-volume @DEFAULT_AUDIO_SINK@ 5%+",
    "on-scroll-down": "pactl set-sink-volume @DEFAULT_SINK@ -5%"
  },
  "network": {"on-click": "kitty -e nmtui"},
  "custom/power": {"on-click": "wlogout"}
}"#;

    #[test]
    fn rewrites_modules_commands_and_options() {
        let m = migrate(LINUX, false);
        assert!(m.text.contains("// my bar"), "comments survive");
        assert!(m.text.contains(r#""niri/workspaces""#));
        assert!(
            m.text.contains(r#""niri/window#title""#),
            "instances keep their name"
        );
        assert!(m.text.contains("\"on-click\": \"noren audio menu\""));
        assert!(m.text.contains("noren audio volume +5%"));
        assert!(m.text.contains("noren audio volume -5%"));
        assert!(m.text.contains("com.apple.Network-Settings.extension"));
        assert!(m.text.contains("// \"ipc\": true,"));
        assert!(
            m.text.contains("hyprland/submap"),
            "no counterpart: left for you"
        );
        let notes: Vec<&str> = m
            .changes
            .iter()
            .filter(|c| c.kind == Kind::Note)
            .map(|c| c.message.as_str())
            .collect();
        assert!(notes.iter().any(|n| n.contains("hyprland/submap")));
        assert!(notes.iter().any(|n| n.contains("wlogout")));
        let out = crate::jsonc::parse(&m.text).expect("still valid JSONC").0;
        assert_eq!(out["modules-left"][0], "niri/workspaces");
        let ws = m
            .changes
            .iter()
            .find(|c| c.message.contains("hyprland/workspaces"))
            .unwrap();
        assert_eq!(ws.line, 5);
    }

    #[test]
    fn moves_center_beside_the_notch() {
        let m = migrate(LINUX, true);
        let out = crate::jsonc::parse(&m.text).unwrap().0;
        assert_eq!(out["modules-center"], serde_json::json!([]));
        assert_eq!(
            out["modules-right"],
            serde_json::json!(["niri/window", "pulseaudio", "clock"])
        );
        // Bottom bars and multi-line lists are only noted.
        let bottom = migrate(
            &LINUX.replace("\"layer\": \"top\"", "\"position\": \"bottom\""),
            true,
        );
        assert!(!bottom.changes.iter().any(|c| c.message.contains("notch")));
    }

    #[test]
    fn leaves_mac_configs_alone() {
        let mac =
            r#"{"modules-left": ["niri/workspaces"], "clock": {"on-click": "open -a Calendar"}}"#;
        let m = migrate(mac, true);
        assert_eq!(m.text, mac);
        assert!(m.changes.is_empty());
        assert!(report(&m.changes).contains("0 change(s)"));
    }
}
