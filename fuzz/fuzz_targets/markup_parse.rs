//! Pango markup parser fuzz target (NORE-182): never panics, and escaped text round-trips.
#![no_main]

use libfuzzer_sys::fuzz_target;
use noren_format::markup;

fuzz_target!(|data: &[u8]| {
    let Ok(s) = std::str::from_utf8(data) else { return };
    if let Ok(runs) = markup::parse(s) {
        let _ = markup::plain_text(&runs);
    }
    let runs = markup::parse(&markup::escape(s)).expect("escaped text is valid markup");
    assert_eq!(markup::plain_text(&runs), s);
});
