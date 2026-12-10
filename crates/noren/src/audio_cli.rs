//! `noren audio` (NORE-348): volume, mute, devices and a device menu, for keybinds and
//! `on-click` (replaces `wpctl`, `pactl` and `pavucontrol` in configs).
//!
//! It talks to CoreAudio directly, so it works with or without the bar running; the bar sees
//! the change through its CoreAudio listeners at once.

use anyhow::{bail, Result};
use clap::{Subcommand, ValueEnum};
use noren_macos::audio;
use noren_modules::audio::parse_volume;

#[derive(Debug, Subcommand)]
pub enum AudioAction {
    /// Print or change the output volume: `+5%`, `-5%`, `40%`.
    Volume {
        #[arg(allow_hyphen_values = true)]
        change: Option<String>,
    },
    /// Print or change output mute.
    Mute { state: Option<MuteState> },
    /// The default input: `noren audio source mute toggle`, `noren audio source volume 60%`.
    Source {
        #[command(subcommand)]
        action: SourceAction,
    },
    /// List output and input devices (`*` marks the defaults).
    List,
    /// Make a device (by name, part of a name, or id) the default output, or input.
    SetDefault {
        device: String,
        #[arg(long)]
        input: bool,
    },
    /// Pick the default output (or input) from a menu at the pointer.
    Menu {
        #[arg(long)]
        input: bool,
    },
}

#[derive(Debug, Subcommand)]
pub enum SourceAction {
    Volume {
        #[arg(allow_hyphen_values = true)]
        change: Option<String>,
    },
    Mute {
        state: Option<MuteState>,
    },
}

#[derive(Debug, Clone, Copy, ValueEnum)]
pub enum MuteState {
    Toggle,
    On,
    Off,
}

pub fn run(action: AudioAction) -> Result<()> {
    match action {
        AudioAction::Volume { change } => volume(false, change),
        AudioAction::Mute { state } => mute(false, state),
        AudioAction::Source { action } => match action {
            SourceAction::Volume { change } => volume(true, change),
            SourceAction::Mute { state } => mute(true, state),
        },
        AudioAction::List => {
            let out = audio::default_device(false);
            let inp = audio::default_device(true);
            for (title, input, default) in [("Outputs", false, out), ("Inputs", true, inp)] {
                println!("{title}:");
                for d in
                    audio::devices()
                        .into_iter()
                        .filter(|d| if input { d.inputs } else { d.outputs })
                {
                    let vol = audio::volume(d.id, input)
                        .map(|v| format!("{:.0}%", v * 100.0))
                        .unwrap_or_else(|| "-".into());
                    let mark = if Some(d.id) == default { '*' } else { ' ' };
                    println!(
                        " {mark} {:>4}  {:<40} {:>4}  {}",
                        d.id,
                        d.name,
                        vol,
                        d.transport.trim()
                    );
                }
            }
            Ok(())
        }
        AudioAction::SetDefault { device, input } => {
            let id = find(&device, input)?;
            if !audio::set_default(id, input) {
                bail!("CoreAudio refused to switch to {device:?}");
            }
            Ok(())
        }
        AudioAction::Menu { input } => menu(input),
    }
}

fn current(input: bool) -> Result<u32> {
    match audio::default_device(input) {
        Some(d) => Ok(d),
        None => bail!(
            "no default {} device",
            if input { "input" } else { "output" }
        ),
    }
}

fn volume(input: bool, change: Option<String>) -> Result<()> {
    let dev = current(input)?;
    let Some(now) = audio::volume(dev, input) else {
        bail!("{} has no software volume", audio::device(dev).name);
    };
    let now = (now * 100.0).round() as u16;
    match change {
        None => println!("{now}%"),
        Some(c) => {
            let v = parse_volume(&c, now).map_err(anyhow::Error::msg)?;
            if !audio::set_volume(dev, input, v as f32 / 100.0) {
                bail!("couldn't set the volume");
            }
        }
    }
    Ok(())
}

fn mute(input: bool, state: Option<MuteState>) -> Result<()> {
    let dev = current(input)?;
    let now = audio::muted(dev, input).unwrap_or(false);
    let want = match state {
        None => {
            println!("{}", if now { "muted" } else { "unmuted" });
            return Ok(());
        }
        Some(MuteState::Toggle) => !now,
        Some(MuteState::On) => true,
        Some(MuteState::Off) => false,
    };
    if !audio::set_muted(dev, input, want) {
        bail!("{} can't be muted", audio::device(dev).name);
    }
    Ok(())
}

/// A device by id, exact name, or unique part of a name (case-insensitive).
fn find(query: &str, input: bool) -> Result<u32> {
    let devs: Vec<_> = audio::devices()
        .into_iter()
        .filter(|d| if input { d.inputs } else { d.outputs })
        .collect();
    if let Ok(id) = query.parse::<u32>() {
        if devs.iter().any(|d| d.id == id) {
            return Ok(id);
        }
    }
    if let Some(d) = devs.iter().find(|d| d.name == query || d.uid == query) {
        return Ok(d.id);
    }
    let q = query.to_lowercase();
    let hits: Vec<_> = devs
        .iter()
        .filter(|d| d.name.to_lowercase().contains(&q))
        .collect();
    match hits.as_slice() {
        [d] => Ok(d.id),
        [] => bail!(
            "no {} device matches {query:?} (see `noren audio list`)",
            if input { "input" } else { "output" }
        ),
        _ => bail!(
            "{query:?} matches several devices: {}",
            hits.iter()
                .map(|d| d.name.as_str())
                .collect::<Vec<_>>()
                .join(", ")
        ),
    }
}

fn menu(input: bool) -> Result<()> {
    let Some(mtm) = noren_macos::MainThreadMarker::new() else {
        bail!("the menu must run on the main thread");
    };
    let default = audio::default_device(input);
    let devs: Vec<_> = audio::devices()
        .into_iter()
        .filter(|d| if input { d.inputs } else { d.outputs })
        .collect();
    let mut items = vec![noren_macos::menu::Item::header(if input {
        "Input"
    } else {
        "Output"
    })];
    items.extend(
        devs.iter()
            .enumerate()
            .map(|(k, d)| noren_macos::menu::Item {
                checked: Some(d.id) == default,
                ..noren_macos::menu::Item::action(d.name.clone(), k + 1)
            }),
    );
    if let Some(i) = noren_macos::menu::pick(mtm, &items) {
        if let Some(d) = i.checked_sub(1).and_then(|k| devs.get(k)) {
            audio::set_default(d.id, input);
        }
    }
    Ok(())
}
