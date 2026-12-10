//! Format string fuzz target: parsing and rendering never panic, whatever the arguments.
#![no_main]

use libfuzzer_sys::fuzz_target;
use noren_format::{Args, FormatString};

fuzz_target!(|data: &[u8]| {
    let Ok(s) = std::str::from_utf8(data) else { return };
    let f = FormatString::new(s);
    let args = Args::new()
        .positional(3)
        .arg("a", "text")
        .arg("b", -1.5)
        .arg("c", 7)
        .arg("d", true);
    let _ = f.try_render(&args);
    let _ = f.render(&args);
});
