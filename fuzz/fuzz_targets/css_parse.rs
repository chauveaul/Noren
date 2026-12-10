//! Parse arbitrary bytes as a stylesheet and run the cascade over a small waybar tree. The parser
//! must never panic, loop forever or recurse without bound, whatever the input.
#![no_main]

use libfuzzer_sys::fuzz_target;
use noren_css::{ColorScheme, StyleTree, Styler, Stylesheet};

fuzz_target!(|data: &[u8]| {
    let Ok(css) = std::str::from_utf8(data) else { return };
    // @import is resolved through the loader: refuse everything so fuzzing stays hermetic.
    let sheet = Stylesheet::parse_with(css, None, &mut |_| Err(std::io::Error::other("no imports while fuzzing")));
    let styler = Styler::new(sheet, ColorScheme::Dark);
    let mut tree = StyleTree::new();
    let w = tree.add_root("window");
    tree.set_id(w, Some("waybar"));
    let b = tree.append(w, "box");
    tree.set_classes(b, &["modules-left"]);
    let l = tree.append(b, "label");
    tree.set_id(l, Some("clock"));
    tree.append(b, "button");
    let mut styles = vec![];
    styler.restyle(&mut tree, &mut styles);
});
