//! Deterministic stand-in for the fuzz target (fuzz/, NORE-123) that runs in CI: mangled
//! stylesheets and pathological input must parse and cascade without panicking.

use std::path::Path;

use noren_css::{ColorScheme, StyleTree, Styler, Stylesheet};

fn run(css: &str) {
    let sheet =
        Stylesheet::parse_with(css, None, &mut |_| Err(std::io::Error::other("no imports")));
    let styler = Styler::new(sheet, ColorScheme::Dark);
    let mut tree = StyleTree::new();
    let w = tree.add_root("window");
    tree.set_id(w, Some("waybar"));
    let b = tree.append(w, "box");
    tree.set_classes(b, &["modules-left"]);
    let l = tree.append(b, "label");
    tree.set_id(l, Some("battery"));
    tree.set_classes(l, &["critical", "module"]);
    tree.append(b, "button");
    let mut styles = vec![];
    styler.restyle(&mut tree, &mut styles);
}

fn fixture() -> String {
    std::fs::read_to_string(
        Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/waybar-default.css"),
    )
    .unwrap()
}

#[test]
fn truncated_at_every_point() {
    let css = fixture();
    for (i, _) in css.char_indices().step_by(7) {
        run(&css[..i]);
    }
}

#[test]
fn random_mutations() {
    let css: Vec<char> = fixture().chars().collect();
    let alphabet: Vec<char> = "{}()[];:,.#@!*>+~/\\\"'- \n0123456789abcdefpx%"
        .chars()
        .collect();
    let mut seed: u64 = 0x2545_f491_4f6c_dd1d;
    let mut next = |n: usize| {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        (seed % n as u64) as usize
    };
    for _ in 0..300 {
        let mut s = css.clone();
        for _ in 0..1 + next(20) {
            let at = next(s.len());
            match next(3) {
                0 => {
                    s.remove(at);
                }
                1 => s.insert(at, alphabet[next(alphabet.len())]),
                _ => s[at] = alphabet[next(alphabet.len())],
            }
        }
        run(&s.into_iter().collect::<String>());
    }
}

#[test]
fn pathological() {
    run(&"(".repeat(100_000));
    run(&"{".repeat(100_000));
    run(&format!(
        "a {{ color: {}#fff{} }}",
        "alpha(".repeat(5_000),
        ", 0.5)".repeat(5_000)
    ));
    run(&format!("{} {{ color: red }}", ":not(".repeat(5_000)));
    run("@define-color a @b; @define-color b @a; * { color: @a; background: shade(@a, 2) }");
    run("@define-color a alpha(@a, .5); * { color: @a }");
    run("* { animation: x 1s; transition: all 1s, color 2s; } @keyframes x { }");
    run("\u{0}\u{feff}* { font: }}}}} @media { @media (prefers-color-scheme: dark) { * { color: red");
}
