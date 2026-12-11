//! The CSS-styled module menu's model (NORE-252): rows, which one is highlighted, keyboard
//! moves, and where a menu or submenu goes on screen. The panel and drawing live in `noren`;
//! this part has no AppKit so it can be tested.

use crate::geometry::Rect;

/// One row of a menu.
#[derive(Debug, Clone, PartialEq)]
pub enum Row {
    /// A pickable item; `submenu` items open a child menu instead of running an action.
    Item {
        label: String,
        submenu: bool,
    },
    Separator,
}

impl Row {
    pub fn selectable(&self) -> bool {
        matches!(self, Row::Item { .. })
    }
}

/// A menu's rows, their vertical extents (top-left origin, in the menu's coordinates) and the
/// highlighted row.
#[derive(Debug, Clone, Default)]
pub struct Nav {
    pub rows: Vec<Row>,
    /// `(y, height)` of each row.
    pub extents: Vec<(f64, f64)>,
    pub hover: Option<usize>,
}

impl Nav {
    pub fn new(rows: Vec<Row>) -> Nav {
        Nav {
            rows,
            ..Default::default()
        }
    }

    /// The selectable row under `y`, if any (separators and padding hit nothing).
    pub fn row_at(&self, y: f64) -> Option<usize> {
        self.extents
            .iter()
            .position(|&(top, h)| y >= top && y < top + h)
            .filter(|&i| self.rows[i].selectable())
    }

    /// Moves the highlight to the next (or previous) selectable row, wrapping around as GTK
    /// does. With nothing highlighted, down starts at the first row and up at the last.
    pub fn step(&mut self, down: bool) {
        let n = self.rows.len();
        if n == 0 || !self.rows.iter().any(Row::selectable) {
            self.hover = None;
            return;
        }
        let mut i = match (self.hover, down) {
            (Some(h), true) => (h + 1) % n,
            (Some(h), false) => (h + n - 1) % n,
            (None, true) => 0,
            (None, false) => n - 1,
        };
        while !self.rows[i].selectable() {
            i = if down { (i + 1) % n } else { (i + n - 1) % n };
        }
        self.hover = Some(i);
    }

    /// Whether the highlighted row opens a submenu.
    pub fn hover_opens_submenu(&self) -> bool {
        matches!(
            self.hover.map(|h| &self.rows[h]),
            Some(Row::Item { submenu: true, .. })
        )
    }
}

/// Stacks rows of `(width, height)` top to bottom: the widest row's width, the total height,
/// and each row's `(y, height)`.
pub fn stack(sizes: &[(f64, f64)]) -> (f64, f64, Vec<(f64, f64)>) {
    let mut y = 0.0;
    let mut extents = Vec::with_capacity(sizes.len());
    for &(_, h) in sizes {
        extents.push((y, h));
        y += h;
    }
    let w = sizes.iter().map(|s| s.0).fold(0.0, f64::max);
    (w, y, extents)
}

/// A top-level menu of `size` at the pointer: its top-left corner there (GTK's
/// `popup_at_pointer`), moved left or up to stay on `display`.
pub fn place_at(pointer: (f64, f64), size: (f64, f64), display: Rect) -> Rect {
    let (w, h) = size;
    let x = if pointer.0 + w > display.max_x() {
        pointer.0 - w
    } else {
        pointer.0
    };
    let y = if pointer.1 + h > display.max_y() {
        pointer.1 - h
    } else {
        pointer.1
    };
    Rect::new(
        x.clamp(display.x, (display.max_x() - w).max(display.x)),
        y.clamp(display.y, (display.max_y() - h).max(display.y)),
        w,
        h,
    )
}

/// A submenu of `size` beside `row` (its parent row, in global coordinates): to the right,
/// or to the left when it wouldn't fit, top aligned with the row and kept on `display`.
pub fn place_beside(row: Rect, size: (f64, f64), display: Rect) -> Rect {
    let (w, h) = size;
    let x = if row.max_x() + w <= display.max_x() {
        row.max_x()
    } else {
        row.x - w
    };
    Rect::new(
        x.clamp(display.x, (display.max_x() - w).max(display.x)),
        row.y.clamp(display.y, (display.max_y() - h).max(display.y)),
        w,
        h,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(l: &str) -> Row {
        Row::Item {
            label: l.into(),
            submenu: false,
        }
    }

    fn nav() -> Nav {
        let rows = vec![
            item("Lock"),
            Row::Separator,
            item("Suspend"),
            Row::Item {
                label: "More".into(),
                submenu: true,
            },
            Row::Separator,
        ];
        let sizes = [
            (60.0, 24.0),
            (10.0, 7.0),
            (80.0, 24.0),
            (50.0, 24.0),
            (10.0, 7.0),
        ];
        let (w, h, extents) = stack(&sizes);
        assert_eq!((w, h), (80.0, 86.0));
        Nav {
            extents,
            ..Nav::new(rows)
        }
    }

    #[test]
    fn hit_testing_skips_separators() {
        let n = nav();
        assert_eq!(n.row_at(0.0), Some(0));
        assert_eq!(n.row_at(23.9), Some(0));
        assert_eq!(n.row_at(26.0), None, "the separator");
        assert_eq!(n.row_at(31.0), Some(2));
        assert_eq!(n.row_at(60.0), Some(3));
        assert_eq!(n.row_at(85.0), None);
        assert_eq!(n.row_at(-1.0), None);
        assert_eq!(n.row_at(200.0), None);
    }

    #[test]
    fn keys_wrap_and_skip_separators() {
        let mut n = nav();
        n.step(true);
        assert_eq!(n.hover, Some(0));
        n.step(true);
        assert_eq!(n.hover, Some(2));
        n.step(true);
        assert_eq!(n.hover, Some(3));
        assert!(n.hover_opens_submenu());
        n.step(true);
        assert_eq!(n.hover, Some(0), "wraps past the trailing separator");
        n.step(false);
        assert_eq!(n.hover, Some(3));
        let mut fresh = nav();
        fresh.step(false);
        assert_eq!(fresh.hover, Some(3), "up starts at the bottom");
        let mut empty = Nav::new(vec![Row::Separator]);
        empty.step(true);
        assert_eq!(empty.hover, None);
    }

    #[test]
    fn placement_stays_on_the_display() {
        let d = Rect::new(0.0, 0.0, 1800.0, 1169.0);
        assert_eq!(
            place_at((100.0, 30.0), (200.0, 100.0), d),
            Rect::new(100.0, 30.0, 200.0, 100.0)
        );
        // Near the right edge it opens to the left of the pointer.
        assert_eq!(place_at((1700.0, 30.0), (200.0, 100.0), d).x, 1500.0);
        // Near the bottom it opens upward.
        assert_eq!(place_at((100.0, 1100.0), (200.0, 100.0), d).y, 1000.0);
        let row = Rect::new(100.0, 60.0, 200.0, 24.0);
        assert_eq!(
            place_beside(row, (150.0, 80.0), d),
            Rect::new(300.0, 60.0, 150.0, 80.0)
        );
        let edge = Rect::new(1600.0, 60.0, 200.0, 24.0);
        assert_eq!(place_beside(edge, (150.0, 80.0), d).x, 1450.0, "flips left");
        let low = Rect::new(100.0, 1150.0, 200.0, 24.0);
        assert_eq!(place_beside(low, (150.0, 80.0), d).y, 1089.0);
    }
}
