//! waybar's graphs (AGraph): `cpu_graph` and `custom-graph/<name>`. The last `datapoints`
//! values (0–100) drawn `width` points wide as a `line` (with a 30% fill under it), a `bar`
//! (the latest value, in four bands of rising opacity) or a `gauge` (a half dial with a
//! needle), in the CSS `color`: the module is a box holding one image, an inline SVG tinted
//! like a template icon. noren adds `height` (points, default 16).

use std::collections::VecDeque;
use std::f64::consts::PI;
use std::fmt::Write as _;
use std::sync::Mutex;

use serde_json::Value;

use crate::runtime::Widget;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Line,
    Bar,
    Gauge,
}

#[derive(Debug, Clone, PartialEq)]
pub struct GraphConfig {
    pub kind: Kind,
    /// Points wide (waybar's `width`, default 100).
    pub width: f64,
    /// Points tall (noren's `height`, default 16).
    pub height: f64,
    /// Values kept (waybar's `datapoints`, default 20).
    pub datapoints: usize,
}

impl GraphConfig {
    pub fn from_config(c: &Value) -> GraphConfig {
        let uint = |k: &str| c.get(k).and_then(Value::as_u64).filter(|n| *n > 0);
        GraphConfig {
            kind: match c.get("graph_type").and_then(Value::as_str) {
                Some("bar") => Kind::Bar,
                Some("gauge") => Kind::Gauge,
                _ => Kind::Line,
            },
            width: uint("width").unwrap_or(100) as f64,
            height: c
                .get("height")
                .and_then(Value::as_f64)
                .filter(|h| *h > 0.0)
                .unwrap_or(16.0),
            datapoints: uint("datapoints").unwrap_or(20) as usize,
        }
    }
}

/// The values so far, oldest first, at most `datapoints`.
#[derive(Debug, Default)]
pub struct History(Mutex<VecDeque<f64>>);

impl History {
    pub fn push(&self, value: f64, cap: usize) {
        let mut v = self.0.lock().unwrap_or_else(|e| e.into_inner());
        v.push_back(value.clamp(0.0, 100.0));
        while v.len() > cap.max(1) {
            v.pop_front();
        }
    }

    pub fn values(&self) -> Vec<f64> {
        self.0
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .iter()
            .copied()
            .collect()
    }
}

fn num(x: f64) -> String {
    let s = format!("{x:.2}");
    s.trim_end_matches('0').trim_end_matches('.').to_string()
}

/// The graph as an SVG document (black on transparent, opacity for shades: it's tinted).
pub fn svg(values: &[f64], cfg: &GraphConfig) -> String {
    let (w, h) = (cfg.width, cfg.height);
    let mut body = String::new();
    let last = values.last().copied().unwrap_or(0.0);
    match cfg.kind {
        Kind::Line if !values.is_empty() => {
            // waybar's layout: datapoints slots across the width, the newest at the right.
            let n = cfg.datapoints.max(1);
            let step = w / n as f64;
            let empty = n.saturating_sub(values.len());
            let pts: Vec<(f64, f64)> = values
                .iter()
                .enumerate()
                .map(|(i, v)| ((empty + i) as f64 * step, h - v / 100.0 * (h - 1.0) - 0.5))
                .collect();
            let line: String = pts
                .iter()
                .enumerate()
                .map(|(i, (x, y))| {
                    format!("{}{} {}", if i == 0 { "M" } else { " L" }, num(*x), num(*y))
                })
                .collect();
            let (x0, x1) = (pts[0].0, pts[pts.len() - 1].0);
            let _ = write!(
                body,
                r#"<path d="{line} L{x1} {h} L{x0} {h} Z" fill-opacity="0.3"/><path d="{line}" fill="none" stroke="black" stroke-width="1.2" stroke-linejoin="round"/>"#,
                x1 = num(x1),
                x0 = num(x0),
                h = num(h)
            );
        }
        Kind::Line => {}
        Kind::Bar => {
            // Bands up to 40, 75, 85 and 100 %, each more opaque.
            let mut from = 0.0;
            for (to, alpha) in [(40.0, 0.5), (75.0, 0.7), (85.0, 0.85), (100.0, 1.0)] {
                let top = last.min(to);
                if top > from {
                    let y = h - top / 100.0 * h;
                    let bh = (top - from) / 100.0 * h;
                    let _ = write!(
                        body,
                        r#"<rect x="0" y="{}" width="{}" height="{}" fill-opacity="{alpha}"/>"#,
                        num(y),
                        num(w),
                        num(bh)
                    );
                }
                from = to;
            }
        }
        Kind::Gauge => {
            // A half dial in three bands of rising opacity, and a needle at the value.
            let stroke = (h / 4.0).clamp(1.5, 6.0);
            // The dial's flat side sits on the bottom edge, its stroke inside the box.
            let (cx, cy) = (w / 2.0, h - stroke / 2.0);
            let r = ((cy - stroke / 2.0).min(w / 2.0 - stroke / 2.0)).max(1.0);
            let at = |frac: f64| {
                let a = PI + PI * frac;
                (cx + r * a.cos(), cy + r * a.sin())
            };
            for (from, to, alpha) in [
                (0.0, 1.0 / 3.0, 0.5),
                (1.0 / 3.0, 2.0 / 3.0, 0.75),
                (2.0 / 3.0, 1.0, 1.0),
            ] {
                let (x0, y0) = at(from);
                let (x1, y1) = at(to);
                let _ = write!(
                    body,
                    r#"<path d="M{} {} A{r} {r} 0 0 1 {} {}" fill="none" stroke="black" stroke-opacity="{alpha}" stroke-width="{s}"/>"#,
                    num(x0),
                    num(y0),
                    num(x1),
                    num(y1),
                    r = num(r),
                    s = num(stroke)
                );
            }
            let (nx, ny) = at(last / 100.0);
            let _ = write!(
                body,
                r#"<path d="M{} {} L{} {}" stroke="black" stroke-width="1.5" stroke-linecap="round"/>"#,
                num(cx),
                num(cy),
                num(cx + (nx - cx) * 0.85),
                num(cy + (ny - cy) * 0.85)
            );
        }
    }
    format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" width="{w}" height="{h}" viewBox="0 0 {w} {h}">{body}</svg>"#,
        w = num(w),
        h = num(h)
    )
}

/// The module's one child: the graph as a tinted image.
pub fn widget(values: &[f64], cfg: &GraphConfig) -> Widget {
    Widget::image(
        format!("svg:{}#template", svg(values, cfg)),
        cfg.height as f32,
    )
    .aspect((cfg.width / cfg.height) as f32)
    .class("graph")
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn config_defaults_and_types() {
        let c = GraphConfig::from_config(&json!({}));
        assert_eq!(
            (c.kind, c.width, c.height, c.datapoints),
            (Kind::Line, 100.0, 16.0, 20)
        );
        let c =
            GraphConfig::from_config(&json!({"graph_type": "gauge", "width": 40, "datapoints": 5}));
        assert_eq!((c.kind, c.width, c.datapoints), (Kind::Gauge, 40.0, 5));
    }

    #[test]
    fn history_keeps_the_newest() {
        let h = History::default();
        for v in [10.0, 20.0, 30.0, 140.0] {
            h.push(v, 3);
        }
        assert_eq!(h.values(), [20.0, 30.0, 100.0]);
    }

    #[test]
    fn svgs_parse_and_place_values() {
        let line = GraphConfig::from_config(&json!({"width": 100, "datapoints": 4}));
        let s = svg(&[0.0, 100.0], &line);
        // Two of four slots: the values sit in the right half, 0 at the bottom, 100 at the top.
        assert!(s.contains("M50 15.5 L75 0.5"), "{s}");
        let bar = GraphConfig::from_config(&json!({"graph_type": "bar"}));
        assert_eq!(svg(&[90.0], &bar).matches("<rect").count(), 4);
        assert_eq!(svg(&[30.0], &bar).matches("<rect").count(), 1);
        let gauge = GraphConfig::from_config(&json!({"graph_type": "gauge"}));
        assert_eq!(svg(&[50.0], &gauge).matches("<path").count(), 4);
        for s in [
            svg(&[], &line),
            svg(&[12.0, 80.0], &line),
            svg(&[0.0], &bar),
            svg(&[100.0], &gauge),
        ] {
            assert!(s.starts_with("<svg") && s.ends_with("</svg>"));
            assert!(!s.contains("NaN"));
        }
    }
}
