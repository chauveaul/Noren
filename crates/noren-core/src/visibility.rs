//! Whether a bar is on screen (NORE-87): waybar's modes, `start_hidden`, the SIGUSR1 /
//! `noren msg toggle` switch, hide mode's modifier, and noren's edge-hover `autohide`.
//!
//! waybar's modes (`mode`):
//! - `dock` (default): shown, reserving space (with makiwm; see [`Visibility::reserves_space`]).
//! - `hide`: hidden; shown on top while the bar modifier is held (⌘ here, Super on sway).
//! - `invisible`: hidden.
//! - `overlay`: shown on top of windows, reserving nothing.
//!
//! `toggle` flips the user switch, which hides the bar in any mode.

use crate::geometry::Rect;

/// A bar mode.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Mode {
    #[default]
    Dock,
    Hide,
    Invisible,
    Overlay,
}

impl Mode {
    pub fn parse(s: &str) -> Option<Mode> {
        Some(match s {
            "dock" => Mode::Dock,
            "hide" => Mode::Hide,
            "invisible" => Mode::Invisible,
            "overlay" => Mode::Overlay,
            _ => return None,
        })
    }

    pub fn name(self) -> &'static str {
        match self {
            Mode::Dock => "dock",
            Mode::Hide => "hide",
            Mode::Invisible => "invisible",
            Mode::Overlay => "overlay",
        }
    }
}

/// When hide mode's modifier counts as pressed (`modifier-reset`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ModifierReset {
    /// Shown while held (waybar's default).
    #[default]
    Press,
    /// Shown from press until the modifier is released without another key in between —
    /// here: shown while held, and for a moment after release.
    Release,
}

/// One bar's visibility inputs.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Visibility {
    pub mode: Mode,
    /// The user switch (`toggle`/`show`/`hide`, SIGUSR1); starts as `!start_hidden`.
    pub user_visible: bool,
    /// noren's `autohide`: hidden until the pointer reaches the bar's screen edge.
    pub autohide: bool,
    /// Hide mode's modifier is held.
    pub modifier_held: bool,
    /// The pointer is at the bar's edge or over the bar (autohide).
    pub pointer_near: bool,
    /// noren's `fullscreen: "hide"`.
    pub hide_in_fullscreen: bool,
    /// A fullscreen window fills the bar's display (see [`fills_display`]).
    pub fullscreen: bool,
}

/// What the window should do.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Shown {
    pub visible: bool,
    /// Above normal windows (overlay mode, or hide mode while revealed).
    pub on_top: bool,
}

impl Visibility {
    pub fn new(mode: Mode, start_hidden: bool, autohide: bool) -> Self {
        Visibility {
            mode,
            user_visible: !start_hidden,
            autohide,
            ..Default::default()
        }
    }

    pub fn shown(&self) -> Shown {
        if !self.user_visible {
            return Shown {
                visible: false,
                on_top: false,
            };
        }
        // Over a fullscreen app only hide mode's ⌘ brings the bar back.
        let revealed = self.mode == Mode::Hide && self.modifier_held;
        if self.hide_in_fullscreen && self.fullscreen && !revealed {
            return Shown {
                visible: false,
                on_top: false,
            };
        }
        match self.mode {
            Mode::Invisible => Shown {
                visible: false,
                on_top: false,
            },
            Mode::Hide => Shown {
                visible: self.modifier_held,
                on_top: true,
            },
            Mode::Overlay => Shown {
                visible: !self.autohide || self.pointer_near,
                on_top: true,
            },
            Mode::Dock => Shown {
                visible: !self.autohide || self.pointer_near,
                on_top: false,
            },
        }
    }

    /// Whether the bar keeps windows out of its strip (an exclusive zone, NORE-432): a dock-mode
    /// bar the user hasn't hidden and that doesn't autohide, as waybar drops the zone for
    /// hidden and overlay bars. A fullscreen app hiding the bar keeps the zone, so windows on
    /// other workspaces don't re-tile.
    pub fn reserves_space(&self) -> bool {
        self.user_visible && self.mode == Mode::Dock && !self.autohide
    }

    /// Whether something must be polled: the modifier (hide mode) or the pointer (autohide).
    pub fn needs_polling(&self) -> bool {
        self.user_visible && (self.mode == Mode::Hide || self.autohide)
    }
}

/// Whether a normal window at `win` fills a display as a fullscreen app does: edge to edge,
/// from the display top (or, on a notched display, the bottom of the notch strip, where macOS
/// puts fullscreen apps) to the bottom. Tiled and maximized windows start below the menu bar
/// strip plus a gap, so they don't count.
pub fn fills_display(win: Rect, display: Rect, notch_height: f64) -> bool {
    const SLACK: f64 = 1.0;
    win.x <= display.x + SLACK
        && win.x + win.w >= display.x + display.w - SLACK
        && win.y <= display.y + notch_height + SLACK
        && win.y + win.h >= display.y + display.h - SLACK
}

/// A switch request: `toggle`, `show`, `hide`, or a mode name (waybar's `on-sigusr1` values).
pub fn apply_action(v: &mut Visibility, action: &str) -> bool {
    match action {
        "toggle" => v.user_visible = !v.user_visible,
        "show" => v.user_visible = true,
        "hide" => v.user_visible = false,
        m => match Mode::parse(m) {
            Some(mode) => v.mode = mode,
            None => return false,
        },
    }
    true
}

/// Whether the pointer at `(x, y)` (global, top-left origin) is near a bar whose frame is
/// `bar` on a display `display` (both `(x, y, w, h)`): touching the display edge the bar sits
/// on, or inside the bar (so it stays while used).
pub fn pointer_near(
    pointer: (f64, f64),
    bar: (f64, f64, f64, f64),
    display: (f64, f64, f64, f64),
) -> bool {
    let (px, py) = pointer;
    let (bx, by, bw, bh) = bar;
    let (dx, dy, dw, dh) = display;
    let inside = |x: f64, y: f64, w: f64, h: f64| px >= x && px < x + w && py >= y && py < y + h;
    if inside(bx, by, bw, bh) {
        return true;
    }
    if !inside(dx, dy, dw, dh) {
        return false;
    }
    const EDGE: f64 = 2.0;
    let cx = bx + bw / 2.0 - dx;
    let cy = by + bh / 2.0 - dy;
    // The bar's edge: the display edge closest to the bar's center.
    let dists = [cy, dh - cy, cx, dw - cx];
    let edge = (0..4)
        .min_by(|a, b| dists[*a].total_cmp(&dists[*b]))
        .unwrap_or(0);
    let in_span_x = px >= bx && px < bx + bw;
    let in_span_y = py >= by && py < by + bh;
    match edge {
        0 => py < dy + EDGE && in_span_x,
        1 => py >= dy + dh - EDGE && in_span_x,
        2 => px < dx + EDGE && in_span_y,
        _ => px >= dx + dw - EDGE && in_span_y,
    }
}

/// Debounces a raw "pointer is near" signal for autohide (NORE-92): reveal once it has held
/// for `show_after`, conceal once it has been false for `hide_after`. Brushing past the edge on
/// the way to the menu bar doesn't flash the bar, and leaving it briefly doesn't drop it.
#[derive(Debug, Clone)]
pub struct Hysteresis {
    pub show_after: std::time::Duration,
    pub hide_after: std::time::Duration,
    state: bool,
    /// When the raw signal last differed from `state`.
    since: Option<std::time::Instant>,
}

impl Default for Hysteresis {
    fn default() -> Self {
        Hysteresis {
            show_after: std::time::Duration::from_millis(150),
            hide_after: std::time::Duration::from_millis(600),
            state: false,
            since: None,
        }
    }
}

impl Hysteresis {
    /// Feeds the raw signal at `now`; returns the debounced state.
    pub fn update(&mut self, raw: bool, now: std::time::Instant) -> bool {
        if raw == self.state {
            self.since = None;
            return self.state;
        }
        let since = *self.since.get_or_insert(now);
        let wait = if raw {
            self.show_after
        } else {
            self.hide_after
        };
        if now.duration_since(since) >= wait {
            self.state = raw;
            self.since = None;
        }
        self.state
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_shown_dock_bars_reserve_space() {
        assert!(Visibility::new(Mode::Dock, false, false).reserves_space());
        assert!(!Visibility::new(Mode::Dock, true, false).reserves_space());
        assert!(!Visibility::new(Mode::Dock, false, true).reserves_space());
        for m in [Mode::Hide, Mode::Invisible, Mode::Overlay] {
            assert!(!Visibility::new(m, false, false).reserves_space());
        }
        let mut v = Visibility::new(Mode::Dock, false, false);
        v.hide_in_fullscreen = true;
        v.fullscreen = true;
        assert!(v.reserves_space());
    }

    #[test]
    fn fullscreen_hides_when_asked() {
        // The 14" MacBook Pro: 1800×1169, notch strip 39 pt; makiwm tiles from y = 54.
        let display = Rect::new(0.0, 0.0, 1800.0, 1169.0);
        let fullscreen_app = Rect::new(0.0, 39.0, 1800.0, 1130.0);
        let makiwm_fullscreen = Rect::new(0.0, 0.0, 1800.0, 1169.0);
        let tiled = Rect::new(16.0, 54.0, 1768.0, 1099.0);
        let maximized = Rect::new(0.0, 54.0, 1800.0, 1115.0);
        assert!(fills_display(fullscreen_app, display, 39.0));
        assert!(fills_display(makiwm_fullscreen, display, 39.0));
        assert!(!fills_display(tiled, display, 39.0));
        assert!(!fills_display(maximized, display, 39.0));
        // Another display to the right: windows there don't fill this one.
        assert!(!fills_display(
            Rect::new(1800.0, 0.0, 2560.0, 1440.0),
            display,
            39.0
        ));
        // A notch-less external display: fullscreen starts at its top.
        let ext = Rect::new(1800.0, -200.0, 2560.0, 1440.0);
        assert!(fills_display(
            Rect::new(1800.0, -200.0, 2560.0, 1440.0),
            ext,
            0.0
        ));
        assert!(!fills_display(
            Rect::new(1800.0, -175.0, 2560.0, 1415.0),
            ext,
            0.0
        ));

        let mut v = Visibility::new(Mode::Overlay, false, false);
        v.fullscreen = true;
        assert!(v.shown().visible, "fullscreen: show is the default");
        v.hide_in_fullscreen = true;
        assert!(!v.shown().visible);
        v.fullscreen = false;
        assert!(v.shown().visible);
        // Hide mode: ⌘ still reveals the bar over a fullscreen app.
        let mut h = Visibility::new(Mode::Hide, false, false);
        h.hide_in_fullscreen = true;
        h.fullscreen = true;
        assert!(!h.shown().visible);
        h.modifier_held = true;
        assert!(h.shown().visible);
    }

    #[test]
    fn modes() {
        let mut v = Visibility::new(Mode::Dock, false, false);
        assert_eq!(
            v.shown(),
            Shown {
                visible: true,
                on_top: false
            }
        );
        v.mode = Mode::Overlay;
        assert_eq!(
            v.shown(),
            Shown {
                visible: true,
                on_top: true
            }
        );
        v.mode = Mode::Invisible;
        assert!(!v.shown().visible);
        v.mode = Mode::Hide;
        assert!(!v.shown().visible && v.needs_polling());
        v.modifier_held = true;
        assert_eq!(
            v.shown(),
            Shown {
                visible: true,
                on_top: true
            }
        );
    }

    #[test]
    fn toggles_and_start_hidden() {
        let mut v = Visibility::new(Mode::Dock, true, false);
        assert!(!v.shown().visible);
        assert!(apply_action(&mut v, "toggle"));
        assert!(v.shown().visible);
        assert!(apply_action(&mut v, "hide"));
        assert!(!v.shown().visible);
        assert!(apply_action(&mut v, "show"));
        assert!(apply_action(&mut v, "overlay"));
        assert_eq!(v.mode, Mode::Overlay);
        assert!(!apply_action(&mut v, "bogus"));
        // A toggled-off bar stays hidden whatever the mode.
        apply_action(&mut v, "toggle");
        v.mode = Mode::Hide;
        v.modifier_held = true;
        assert!(!v.shown().visible && !v.needs_polling());
    }

    #[test]
    fn autohide() {
        let mut v = Visibility::new(Mode::Dock, false, true);
        assert!(!v.shown().visible && v.needs_polling());
        v.pointer_near = true;
        assert!(v.shown().visible);
    }

    #[test]
    fn edges() {
        let display = (0.0, 0.0, 1512.0, 982.0);
        let top = (0.0, 0.0, 1512.0, 32.0);
        assert!(pointer_near((700.0, 0.0), top, display));
        assert!(pointer_near((700.0, 20.0), top, display), "inside the bar");
        assert!(!pointer_near((700.0, 40.0), top, display));
        let bottom = (100.0, 950.0, 1312.0, 32.0);
        assert!(pointer_near((500.0, 981.0), bottom, display));
        assert!(
            !pointer_near((50.0, 981.0), bottom, display),
            "outside the bar's span"
        );
        let left = (0.0, 0.0, 40.0, 982.0);
        assert!(pointer_near((0.0, 500.0), left, display));
        // A second display to the right: its edge, not ours.
        assert!(!pointer_near((1600.0, 0.0), top, display));
    }

    #[test]
    fn hysteresis() {
        use std::time::{Duration, Instant};
        let t0 = Instant::now();
        let ms = |n| t0 + Duration::from_millis(n);
        let mut h = Hysteresis::default();
        assert!(!h.update(true, ms(0)));
        assert!(!h.update(true, ms(100)));
        assert!(h.update(true, ms(160)), "held 150 ms");
        assert!(h.update(false, ms(200)));
        assert!(h.update(true, ms(300)), "came back: timer resets");
        assert!(h.update(false, ms(400)));
        assert!(h.update(false, ms(900)));
        assert!(!h.update(false, ms(1001)), "away 600 ms");
        // A brush past the edge doesn't reveal.
        assert!(!h.update(true, ms(1100)));
        assert!(!h.update(false, ms(1150)));
        assert!(!h.update(true, ms(1200)));
    }
}
