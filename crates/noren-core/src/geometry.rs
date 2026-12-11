//! Bar geometry: where a bar's window goes on a display (NORE-73/74..78, NORE-83/84).
//!
//! All rects are in **global top-left coordinates**, in points: x grows right and y grows
//! down from the top of the primary display, as in Quartz (`CGDisplayBounds`).
//! [`Rect::to_cocoa`] converts to AppKit's bottom-left frame space. waybar semantics
//! (layer-shell anchors, margins and minimum sizes) are reproduced in [`bar_frame`].

use serde_json::Value;

/// A rectangle in top-left global coordinates (points).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Rect {
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
}

impl Rect {
    pub const fn new(x: f64, y: f64, w: f64, h: f64) -> Rect {
        Rect { x, y, w, h }
    }
    pub fn max_x(&self) -> f64 {
        self.x + self.w
    }
    pub fn max_y(&self) -> f64 {
        self.y + self.h
    }
    pub fn mid_x(&self) -> f64 {
        self.x + self.w / 2.0
    }

    /// AppKit frame (origin bottom-left of the primary display, y up). `primary_height` is the
    /// height of the display at global origin (`NSScreen.screens[0].frame.height`).
    pub fn to_cocoa(&self, primary_height: f64) -> Rect {
        Rect {
            x: self.x,
            y: primary_height - self.max_y(),
            w: self.w,
            h: self.h,
        }
    }

    /// Inverse of [`Rect::to_cocoa`].
    pub fn from_cocoa(r: Rect, primary_height: f64) -> Rect {
        Rect {
            x: r.x,
            y: primary_height - r.y - r.h,
            w: r.w,
            h: r.h,
        }
    }

    /// Rounded to whole points, keeping edges (not sizes) on the grid, so adjacent bars and
    /// segments don't overlap or leave a hairline gap.
    pub fn snapped(&self) -> Rect {
        let (x0, y0) = (self.x.round(), self.y.round());
        Rect {
            x: x0,
            y: y0,
            w: self.max_x().round() - x0,
            h: self.max_y().round() - y0,
        }
    }
}

/// Per-edge insets in points.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Insets {
    pub top: f64,
    pub right: f64,
    pub bottom: f64,
    pub left: f64,
}

impl Insets {
    pub const fn all(v: f64) -> Insets {
        Insets {
            top: v,
            right: v,
            bottom: v,
            left: v,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Position {
    #[default]
    Top,
    Bottom,
    Left,
    Right,
}

impl Position {
    pub fn is_vertical(self) -> bool {
        matches!(self, Position::Left | Position::Right)
    }
    pub fn css_class(self) -> &'static str {
        match self {
            Position::Top => "top",
            Position::Bottom => "bottom",
            Position::Left => "left",
            Position::Right => "right",
        }
    }
}

/// How a top bar shares the screen's top strip with the system menu bar (ADR-008).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Menubar {
    /// `overlay` if the menu bar auto-hides, else `below`.
    #[default]
    Auto,
    /// In the top strip at level 24: the revealed menu bar draws over it.
    Overlay,
    /// In the top strip at level 25: covers the menu bar for good.
    Replace,
    /// Under the menu bar (inside `visibleFrame`).
    Below,
}

impl Menubar {
    /// Resolve `auto` against the system "automatically hide the menu bar" preference.
    pub fn resolve(self, menubar_autohides: bool) -> Menubar {
        match self {
            Menubar::Auto if menubar_autohides => Menubar::Overlay,
            Menubar::Auto => Menubar::Below,
            m => m,
        }
    }
    /// Window level (`NSWindowLevel`) for a `layer: top` bar in this mode.
    pub fn level(self) -> isize {
        match self {
            Menubar::Overlay => 24,
            _ => 25,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum SizeSpec {
    /// Natural content size (waybar: `height` unset or 0).
    #[default]
    Auto,
    /// A minimum size in points (waybar's `set_size_request`): content can still grow it.
    Points(f64),
    /// ➕ `height: "notch"`: the display's notch height (`safeAreaInsets.top`).
    Notch,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum NotchMode {
    #[default]
    Split,
    Ignore,
}

/// Where `modules-center` goes when the notch splits the bar (NORE-82).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum NotchCenter {
    Hide,
    Left,
    #[default]
    Right,
}

/// The geometry-related keys of one bar config.
#[derive(Clone, Debug, PartialEq)]
pub struct BarGeometry {
    pub position: Position,
    pub height: SizeSpec,
    pub width: SizeSpec,
    pub margin: Insets,
    pub menubar: Menubar,
    pub notch: NotchMode,
    pub notch_margin: f64,
    pub max_segment: Option<f64>,
    pub notch_fallback_width: f64,
    pub notch_center: NotchCenter,
    /// Keep a bottom/side bar clear of the Dock (`visibleFrame`). ➕ `"dock": "ignore"` turns
    /// this off for bars that should sit on the screen edge under an auto-hiding Dock.
    pub avoid_dock: bool,
}

impl Default for BarGeometry {
    fn default() -> Self {
        BarGeometry {
            position: Position::Top,
            height: SizeSpec::Auto,
            width: SizeSpec::Auto,
            margin: Insets::default(),
            menubar: Menubar::Auto,
            notch: NotchMode::Split,
            notch_margin: 80.0,
            max_segment: None,
            notch_fallback_width: 0.0,
            notch_center: NotchCenter::Right,
            avoid_dock: true,
        }
    }
}

/// Parse waybar's margin keys (NORE-75). Like waybar, any integer `margin-<side>` key wins
/// and the sides not given are 0. Otherwise `margin` is an integer or a CSS-style string
/// with 1–4 values.
pub fn parse_margin(config: &Value, warnings: &mut Vec<String>) -> Insets {
    let side = |k: &str| config.get(k).and_then(Value::as_f64);
    let sides = ["margin-top", "margin-right", "margin-bottom", "margin-left"].map(side);
    if sides.iter().any(Option::is_some) {
        let [t, r, b, l] = sides.map(|s| s.unwrap_or(0.0));
        return Insets {
            top: t,
            right: r,
            bottom: b,
            left: l,
        };
    }
    match config.get("margin") {
        Some(Value::Number(n)) => Insets::all(n.as_f64().unwrap_or(0.0)),
        Some(Value::String(s)) => {
            let v: Result<Vec<f64>, _> = s.split_whitespace().map(str::parse::<f64>).collect();
            match v.as_deref() {
                Ok([a]) => Insets::all(*a),
                Ok([v, h]) => Insets {
                    top: *v,
                    right: *h,
                    bottom: *v,
                    left: *h,
                },
                Ok([t, h, b]) => Insets {
                    top: *t,
                    right: *h,
                    bottom: *b,
                    left: *h,
                },
                Ok([t, r, b, l]) => Insets {
                    top: *t,
                    right: *r,
                    bottom: *b,
                    left: *l,
                },
                _ => {
                    warnings.push(format!("invalid margins: {s:?} (expected 1 to 4 numbers)"));
                    Insets::default()
                }
            }
        }
        Some(other) if !other.is_null() => {
            warnings.push(format!(
                "`margin` must be a number or a string, not {other}"
            ));
            Insets::default()
        }
        _ => Insets::default(),
    }
}

fn parse_size(
    config: &Value,
    key: &str,
    allow_notch: bool,
    warnings: &mut Vec<String>,
) -> SizeSpec {
    match config.get(key) {
        None | Some(Value::Null) => SizeSpec::Auto,
        Some(Value::Number(n)) => match n.as_f64() {
            // waybar ignores 0 and 1 ("> 1" check in setPosition).
            Some(v) if v > 1.0 => SizeSpec::Points(v),
            _ => SizeSpec::Auto,
        },
        Some(Value::String(s)) if allow_notch && s == "notch" => SizeSpec::Notch,
        Some(other) => {
            warnings.push(format!(
                "`{key}` must be a number{}, not {other}",
                if allow_notch { " or \"notch\"" } else { "" }
            ));
            SizeSpec::Auto
        }
    }
}

fn parse_enum<T: Copy>(
    config: &Value,
    key: &str,
    table: &[(&str, T)],
    default: T,
    warnings: &mut Vec<String>,
) -> T {
    match config.get(key) {
        None | Some(Value::Null) => default,
        Some(Value::String(s)) => table
            .iter()
            .find(|(n, _)| n == s)
            .map(|(_, v)| *v)
            .unwrap_or_else(|| {
                let names: Vec<&str> = table.iter().map(|(n, _)| *n).collect();
                warnings.push(format!(
                    "`{key}`: unknown value {s:?} (expected one of {})",
                    names.join(", ")
                ));
                default
            }),
        Some(other) => {
            warnings.push(format!("`{key}` must be a string, not {other}"));
            default
        }
    }
}

impl BarGeometry {
    /// Read the geometry keys of one bar config object. Problems become warnings and fall back
    /// to defaults, like waybar's lenient config handling.
    pub fn from_config(config: &Value, warnings: &mut Vec<String>) -> BarGeometry {
        let d = BarGeometry::default();
        let num = |k: &str, w: &mut Vec<String>| match config.get(k) {
            None | Some(Value::Null) => None,
            Some(Value::Number(n)) => n.as_f64(),
            Some(o) => {
                w.push(format!("`{k}` must be a number, not {o}"));
                None
            }
        };
        let position = parse_enum(
            config,
            "position",
            &[
                ("top", Position::Top),
                ("bottom", Position::Bottom),
                ("left", Position::Left),
                ("right", Position::Right),
            ],
            d.position,
            warnings,
        );
        BarGeometry {
            position,
            height: parse_size(config, "height", true, warnings),
            width: parse_size(config, "width", false, warnings),
            margin: parse_margin(config, warnings),
            menubar: parse_enum(
                config,
                "menubar",
                &[
                    ("auto", Menubar::Auto),
                    ("overlay", Menubar::Overlay),
                    ("replace", Menubar::Replace),
                    ("below", Menubar::Below),
                ],
                d.menubar,
                warnings,
            ),
            notch: parse_enum(
                config,
                "notch",
                &[("split", NotchMode::Split), ("ignore", NotchMode::Ignore)],
                d.notch,
                warnings,
            ),
            notch_margin: num("notch-margin", warnings)
                .map(|v| v.max(0.0))
                .unwrap_or(d.notch_margin),
            max_segment: num("max-segment", warnings).filter(|v| *v > 0.0),
            notch_fallback_width: num("notch-fallback-width", warnings)
                .map(|v| v.max(0.0))
                .unwrap_or(0.0),
            notch_center: parse_enum(
                config,
                "notch-center",
                &[
                    ("hide", NotchCenter::Hide),
                    ("left", NotchCenter::Left),
                    ("right", NotchCenter::Right),
                ],
                d.notch_center,
                warnings,
            ),
            avoid_dock: parse_enum(
                config,
                "dock",
                &[("avoid", true), ("ignore", false)],
                true,
                warnings,
            ),
        }
    }
}

/// What noren knows about one display (NORE-66). Filled in by `noren-macos` from `NSScreen`
/// and CoreGraphics; plain data here so geometry and matching are testable.
#[derive(Clone, Debug, PartialEq)]
pub struct Display {
    /// `CGDirectDisplayID`.
    pub id: u32,
    /// `CGDisplayCreateUUIDFromDisplayID`, stable across reboots.
    pub uuid: String,
    /// `NSScreen.localizedName`, e.g. "Built-in Retina Display", "DELL U2720Q".
    pub name: String,
    /// waybar-style connector name: from makiwm's IPC when it runs, else synthesized
    /// (`eDP-1` for the built-in panel, `DP-1`, `DP-2`… left to right). See [`crate::output`].
    pub connector: String,
    pub frame: Rect,
    /// Frame minus the menu bar strip and the Dock.
    pub visible_frame: Rect,
    pub scale: f64,
    pub builtin: bool,
    /// The camera housing, in global coordinates: the gap between `auxiliaryTopLeftArea` and
    /// `auxiliaryTopRightArea`. `None` on screens without a notch.
    pub notch: Option<Rect>,
}

impl Display {
    /// `safeAreaInsets.top`: the notch height, 0 without a notch.
    pub fn notch_height(&self) -> f64 {
        self.notch.map(|n| n.h).unwrap_or(0.0)
    }
    /// Height of the system menu bar strip (frame top to visibleFrame top).
    pub fn menubar_height(&self) -> f64 {
        (self.visible_frame.y - self.frame.y).max(0.0)
    }
}

/// The result of placing one bar on one display.
#[derive(Clone, Debug, PartialEq)]
pub struct Placement {
    pub frame: Rect,
    pub menubar: Menubar,
    /// The notch gap in bar-local x coordinates when the layout must split around it.
    pub notch_gap: Option<(f64, f64)>,
    /// Size problems worth telling the user about (NORE-76).
    pub warnings: Vec<String>,
}

/// Compute a bar's frame on `display` (NORE-74). `content` is the bar's minimum content size
/// (width, height) from layout; a configured `height`/`width` smaller than that grows to fit
/// with a warning, like GTK's size request.
pub fn bar_frame(
    g: &BarGeometry,
    display: &Display,
    menubar_autohides: bool,
    content: (f64, f64),
) -> Placement {
    let mut warnings = vec![];
    let menubar = g.menubar.resolve(menubar_autohides);
    let f = display.frame;
    let v = display.visible_frame;
    let notched = display.notch.is_some();

    // The usable area. The Dock only matters if we avoid it; the menu bar strip only for
    // `below`, and only for edges that touch the top of the screen.
    let (left, right, bottom) = if g.avoid_dock {
        (v.x, v.max_x(), v.max_y())
    } else {
        (f.x, f.max_x(), f.max_y())
    };
    let top = match menubar {
        Menubar::Below => v.y,
        _ => f.y,
    };
    let area = Rect::new(left, top, right - left, bottom - top);
    let m = g.margin;

    let thickness_spec = if g.position.is_vertical() {
        g.width
    } else {
        g.height
    };
    let content_thickness = if g.position.is_vertical() {
        content.0
    } else {
        content.1
    };
    let length_spec = if g.position.is_vertical() {
        g.height
    } else {
        g.width
    };
    let content_length = if g.position.is_vertical() {
        content.1
    } else {
        content.0
    };

    let mut thickness = match thickness_spec {
        SizeSpec::Points(p) => p,
        SizeSpec::Notch if notched => display.notch_height(),
        SizeSpec::Notch => display.menubar_height().max(content_thickness),
        // Default in the strip of a notched screen: exactly the notch height (ADR-008).
        SizeSpec::Auto if g.position == Position::Top && notched && menubar != Menubar::Below => {
            display.notch_height()
        }
        SizeSpec::Auto => content_thickness,
    };
    if thickness + 0.5 < content_thickness {
        let key = if g.position.is_vertical() {
            "width"
        } else {
            "height"
        };
        warnings.push(format!(
            "configured {key} {thickness} is smaller than the content ({content_thickness:.0}); using {content_thickness:.0}"
        ));
        thickness = content_thickness;
    }

    // Along the bar: anchored to both ends unless a length is set, in which case it is
    // centered and the end margins don't apply (layer-shell semantics).
    let (along_start, along_len, m_start, m_end) = if g.position.is_vertical() {
        (area.y, area.h, m.top, m.bottom)
    } else {
        (area.x, area.w, m.left, m.right)
    };
    let (start, length) = match length_spec {
        SizeSpec::Points(p) => {
            let len = p.max(content_length).min(along_len);
            (along_start + (along_len - len) / 2.0, len)
        }
        _ => (
            along_start + m_start,
            (along_len - m_start - m_end).max(0.0),
        ),
    };

    let frame = match g.position {
        Position::Top => Rect::new(start, area.y + m.top, length, thickness),
        Position::Bottom => Rect::new(
            start,
            area.max_y() - m.bottom - thickness,
            length,
            thickness,
        ),
        Position::Left => Rect::new(area.x + m.left, start, thickness, length),
        Position::Right => Rect::new(area.max_x() - m.right - thickness, start, thickness, length),
    }
    .snapped();

    // The notch only splits a top bar that actually sits in the top strip.
    let in_strip = g.position == Position::Top
        && menubar != Menubar::Below
        && frame.y < f.y + display.notch_height();
    let notch_gap = match (g.notch, display.notch) {
        (NotchMode::Split, Some(n)) if in_strip => Some((n.x - frame.x, n.max_x() - frame.x)),
        (NotchMode::Split, None) if g.notch_fallback_width > 0.0 && g.position == Position::Top => {
            let half = g.notch_fallback_width / 2.0;
            Some((frame.w / 2.0 - half, frame.w / 2.0 + half))
        }
        _ => None,
    };
    // `below` forces `notch: ignore` (ADR-008): `in_strip` is false there.
    Placement {
        frame,
        menubar,
        notch_gap,
        warnings,
    }
}

/// The space a bar reserves along its display's edge (NORE-432): from that edge of the display
/// to the bar's far side, so it covers the bar, its margin and, for a bar below the menu bar,
/// the menu bar strip. makiwm keeps windows out of it (`SetExclusiveZone`). Only the bar's own
/// edge is non-zero.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ExclusiveZone {
    pub top: f64,
    pub right: f64,
    pub bottom: f64,
    pub left: f64,
}

impl ExclusiveZone {
    pub fn for_bar(position: Position, frame: Rect, display: &Display) -> Self {
        let d = display.frame;
        let mut z = ExclusiveZone::default();
        match position {
            Position::Top => z.top = frame.max_y() - d.y,
            Position::Bottom => z.bottom = d.max_y() - frame.y,
            Position::Left => z.left = frame.max_x() - d.x,
            Position::Right => z.right = d.max_x() - frame.x,
        }
        let clamp = |v: f64| v.clamp(0.0, d.w.max(d.h));
        ExclusiveZone {
            top: clamp(z.top),
            right: clamp(z.right),
            bottom: clamp(z.bottom),
            left: clamp(z.left),
        }
    }

    /// The edge-by-edge maximum, for two bars on one display.
    pub fn union(self, o: ExclusiveZone) -> ExclusiveZone {
        ExclusiveZone {
            top: self.top.max(o.top),
            right: self.right.max(o.right),
            bottom: self.bottom.max(o.bottom),
            left: self.left.max(o.left),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn exclusive_zone_reaches_from_the_edge_to_the_far_side() {
        let mut d = external();
        d.frame = Rect::new(1800.0, 0.0, 2560.0, 1440.0);
        let top = Rect::new(1808.0, 0.0, 2544.0, 46.0);
        assert_eq!(
            ExclusiveZone::for_bar(Position::Top, top, &d),
            ExclusiveZone {
                top: 46.0,
                ..Default::default()
            }
        );
        // Below a 24pt menu bar with an 8pt margin: the strip counts too.
        let below = Rect::new(1800.0, 32.0, 2560.0, 30.0);
        assert_eq!(ExclusiveZone::for_bar(Position::Top, below, &d).top, 62.0);
        let bottom = Rect::new(1800.0, 1400.0, 2560.0, 30.0);
        assert_eq!(
            ExclusiveZone::for_bar(Position::Bottom, bottom, &d).bottom,
            40.0
        );
        let left = Rect::new(1804.0, 0.0, 40.0, 1440.0);
        assert_eq!(ExclusiveZone::for_bar(Position::Left, left, &d).left, 44.0);
        let right = Rect::new(4320.0, 0.0, 40.0, 1440.0);
        let z = ExclusiveZone::for_bar(Position::Right, right, &d);
        assert_eq!((z.right, z.top, z.left, z.bottom), (40.0, 0.0, 0.0, 0.0));
        // Off the display (stale geometry): nothing negative or absurd.
        let off = Rect::new(0.0, -100.0, 100.0, 30.0);
        assert_eq!(ExclusiveZone::for_bar(Position::Top, off, &d).top, 0.0);
        assert_eq!(
            ExclusiveZone {
                top: 46.0,
                ..Default::default()
            }
            .union(ExclusiveZone {
                top: 30.0,
                bottom: 20.0,
                ..Default::default()
            }),
            ExclusiveZone {
                top: 46.0,
                bottom: 20.0,
                ..Default::default()
            }
        );
    }

    /// The 14" M4 measured in M0 (notch x 790 w 220 h 38), Dock at the bottom (60 pt).
    fn macbook() -> Display {
        Display {
            id: 1,
            uuid: "A".into(),
            name: "Built-in Retina Display".into(),
            connector: "eDP-1".into(),
            frame: Rect::new(0.0, 0.0, 1800.0, 1169.0),
            visible_frame: Rect::new(0.0, 38.0, 1800.0, 1169.0 - 38.0 - 60.0),
            scale: 2.0,
            builtin: true,
            notch: Some(Rect::new(790.0, 0.0, 220.0, 38.0)),
        }
    }

    fn external() -> Display {
        Display {
            id: 2,
            uuid: "B".into(),
            name: "DELL U2720Q".into(),
            connector: "DP-1".into(),
            frame: Rect::new(1800.0, -200.0, 2560.0, 1440.0),
            visible_frame: Rect::new(1800.0, -175.0, 2560.0, 1415.0),
            scale: 2.0,
            builtin: false,
            notch: None,
        }
    }

    fn geom(v: serde_json::Value) -> BarGeometry {
        let mut w = vec![];
        let g = BarGeometry::from_config(&v, &mut w);
        assert!(w.is_empty(), "{w:?}");
        g
    }

    #[test]
    fn margins_like_waybar() {
        let mut w = vec![];
        let m = |v| parse_margin(&v, &mut vec![]);
        assert_eq!(m(json!({"margin": 4})), Insets::all(4.0));
        assert_eq!(
            m(json!({"margin": "4 8"})),
            Insets {
                top: 4.0,
                right: 8.0,
                bottom: 4.0,
                left: 8.0
            }
        );
        assert_eq!(
            m(json!({"margin": "1 2 3"})),
            Insets {
                top: 1.0,
                right: 2.0,
                bottom: 3.0,
                left: 2.0
            }
        );
        assert_eq!(
            m(json!({"margin": "1 2 3 4"})),
            Insets {
                top: 1.0,
                right: 2.0,
                bottom: 3.0,
                left: 4.0
            }
        );
        // Any per-side key wins, and missing sides are 0 (not the shorthand's value).
        assert_eq!(
            m(json!({"margin": 10, "margin-top": 5})),
            Insets {
                top: 5.0,
                right: 0.0,
                bottom: 0.0,
                left: 0.0
            }
        );
        assert_eq!(
            parse_margin(&json!({"margin": "1 2 x"}), &mut w),
            Insets::default()
        );
        assert_eq!(w.len(), 1);
    }

    #[test]
    fn cocoa_round_trip() {
        let r = Rect::new(10.0, 0.0, 100.0, 30.0);
        let c = r.to_cocoa(1169.0);
        assert_eq!(c, Rect::new(10.0, 1139.0, 100.0, 30.0));
        assert_eq!(Rect::from_cocoa(c, 1169.0), r);
    }

    #[test]
    fn top_bar_menubar_modes() {
        let d = macbook();
        // auto + menu bar visible → below the menu bar, notch irrelevant.
        let p = bar_frame(&geom(json!({})), &d, false, (500.0, 26.0));
        assert_eq!(p.menubar, Menubar::Below);
        assert_eq!(p.frame, Rect::new(0.0, 38.0, 1800.0, 26.0));
        assert_eq!(p.notch_gap, None);
        // auto + auto-hide → overlay in the strip, notch height, split around the notch.
        let p = bar_frame(&geom(json!({})), &d, true, (500.0, 26.0));
        assert_eq!(p.menubar, Menubar::Overlay);
        assert_eq!(p.menubar.level(), 24);
        assert_eq!(p.frame, Rect::new(0.0, 0.0, 1800.0, 38.0));
        assert_eq!(p.notch_gap, Some((790.0, 1010.0)));
        // margins move the bar and the gap is bar-local.
        let p = bar_frame(
            &geom(json!({"menubar": "replace", "margin": "0 6"})),
            &d,
            false,
            (500.0, 26.0),
        );
        assert_eq!(p.menubar.level(), 25);
        assert_eq!(p.frame, Rect::new(6.0, 0.0, 1788.0, 38.0));
        assert_eq!(p.notch_gap, Some((784.0, 1004.0)));
        // notch: ignore
        let p = bar_frame(
            &geom(json!({"menubar": "overlay", "notch": "ignore", "height": 30})),
            &d,
            false,
            (0.0, 20.0),
        );
        assert_eq!(p.notch_gap, None);
        assert_eq!(p.frame.h, 30.0);
    }

    #[test]
    fn sizes_and_warnings() {
        let d = external();
        // Configured height smaller than content grows, with a warning (NORE-76).
        let p = bar_frame(&geom(json!({"height": 20})), &d, false, (300.0, 28.0));
        assert_eq!(p.frame.h, 28.0);
        assert_eq!(p.warnings.len(), 1);
        // A set width centers the bar and ignores side margins.
        let p = bar_frame(
            &geom(json!({"width": 1000, "margin": "4 50"})),
            &d,
            false,
            (300.0, 28.0),
        );
        assert_eq!(
            p.frame,
            Rect::new(1800.0 + 780.0, -175.0 + 4.0, 1000.0, 28.0)
        );
        // height "notch" on a notch-less screen falls back to the menu bar strip height.
        let p = bar_frame(&geom(json!({"height": "notch"})), &d, false, (300.0, 20.0));
        assert_eq!(p.frame.h, 25.0);
        // Fallback gap on notch-less screens.
        let p = bar_frame(
            &geom(json!({"notch-fallback-width": 200})),
            &d,
            false,
            (300.0, 20.0),
        );
        assert_eq!(p.notch_gap, Some((1180.0, 1380.0)));
    }

    #[test]
    fn bottom_and_vertical_bars() {
        let d = macbook();
        let p = bar_frame(
            &geom(json!({"position": "bottom", "margin": 8})),
            &d,
            false,
            (0.0, 30.0),
        );
        assert_eq!(
            p.frame,
            Rect::new(8.0, 1169.0 - 60.0 - 8.0 - 30.0, 1784.0, 30.0),
            "above the Dock"
        );
        let p = bar_frame(
            &geom(json!({"position": "bottom", "dock": "ignore"})),
            &d,
            false,
            (0.0, 30.0),
        );
        assert_eq!(p.frame.max_y(), 1169.0, "on the screen edge");
        let p = bar_frame(
            &geom(json!({"position": "left", "width": 40})),
            &d,
            false,
            (32.0, 400.0),
        );
        assert_eq!(p.frame, Rect::new(0.0, 38.0, 40.0, 1071.0));
        let p = bar_frame(
            &geom(json!({"position": "right", "height": 600})),
            &d,
            false,
            (32.0, 400.0),
        );
        assert_eq!(
            p.frame,
            Rect::new(1800.0 - 32.0, 38.0 + (1071.0 - 600.0) / 2.0, 32.0, 600.0).snapped()
        );
    }

    #[test]
    fn config_warnings() {
        let mut w = vec![];
        let g = BarGeometry::from_config(
            &json!({"menubar": "hidden", "position": 3, "notch-margin": "big"}),
            &mut w,
        );
        assert_eq!(g, BarGeometry::default());
        assert_eq!(w.len(), 3, "{w:?}");
    }
}
