//! GTK 3 CSS for noren: parse waybar `style.css` files, match them against a waybar-compatible
//! node tree, and compute styles. Platform-free; see ADR-002.
//!
//! ```
//! use noren_css::{ColorScheme, Styler, StyleTree, Stylesheet};
//! let sheet = Stylesheet::parse("#clock { color: #a6e3a1; padding: 0 8px; }", None);
//! let styler = Styler::new(sheet, ColorScheme::Dark);
//! let mut tree = StyleTree::new();
//! let window = tree.add_root("window");
//! let clock = tree.append(window, "label");
//! tree.set_id(clock, Some("clock"));
//! let mut styles = Vec::new();
//! styler.restyle(&mut tree, &mut styles);
//! assert_eq!(styles[clock].as_ref().unwrap().padding.left, 8.0);
//! ```

pub mod anim;
pub mod color;
pub mod computed;
mod error;
pub mod properties;
pub mod selector;
pub mod stylesheet;
pub mod theme;
pub mod tree;
pub mod values;

pub use color::{ColorExpr, Rgba};
pub use computed::{ComputedImage, ComputedShadow, ComputedStyle, Sides, Styler, MEDIUM_FONT_SIZE};
pub use error::{Diagnostic, Severity};
pub use stylesheet::{coverage_report, ColorScheme, Prefs, SelectorCoverage, Stylesheet};
pub use tree::{state, NodeId, StyleTree};
