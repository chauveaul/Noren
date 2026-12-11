//! Compiles the Now Playing adapter (adapter/noren-mr.m) into a dylib that `nowplaying`
//! embeds. Without a working clang the embedded adapter is empty and `mpris` falls back to
//! AppleScript.

use std::path::PathBuf;
use std::process::Command;

fn main() {
    let src = "adapter/noren-mr.m";
    println!("cargo:rerun-if-changed={src}");
    let out = PathBuf::from(std::env::var_os("OUT_DIR").expect("OUT_DIR")).join("noren-mr.dylib");
    let ok = Command::new("xcrun")
        .args([
            "clang",
            "-dynamiclib",
            // Loaded into a system process at runtime: both architectures, whatever the
            // target (NORE-489).
            "-arch",
            "arm64",
            "-arch",
            "x86_64",
            "-fobjc-arc",
            "-O2",
            "-mmacosx-version-min=13.0",
        ])
        .args(["-framework", "Foundation", "-framework", "AppKit"])
        .arg(src)
        .arg("-o")
        .arg(&out)
        .status()
        .map(|s| s.success())
        .unwrap_or(false);
    if !ok {
        println!("cargo:warning=couldn't compile {src}; mpris will use its AppleScript fallback");
        std::fs::write(&out, b"").expect("write empty adapter");
    }
    tap();
}

/// The system-audio tap for `cava` (adapter/noren-tap.m), as a static library linked into
/// noren-macos. Without it (no clang), `noren_macos::audio_tap` reports capture unavailable.
fn tap() {
    let src = "adapter/noren-tap.m";
    println!("cargo:rerun-if-changed={src}");
    let dir = PathBuf::from(std::env::var_os("OUT_DIR").expect("OUT_DIR"));
    let oslog = "adapter/noren-oslog.c";
    println!("cargo:rerun-if-changed={oslog}");
    let obj = dir.join("noren-tap.o");
    let obj_log = dir.join("noren-oslog.o");
    let lib = dir.join("libnoren_tap.a");
    // Linked into noren itself: the target's architecture (a universal build compiles once
    // per target, NORE-489).
    let arch = match std::env::var("CARGO_CFG_TARGET_ARCH").as_deref() {
        Ok("x86_64") => "x86_64",
        _ => "arm64",
    };
    let compile = |src: &str, obj: &PathBuf| {
        Command::new("xcrun")
            .args([
                "clang",
                "-arch",
                arch,
                "-c",
                "-fobjc-arc",
                "-O2",
                "-mmacosx-version-min=13.0",
            ])
            .arg(src)
            .arg("-o")
            .arg(obj)
            .status()
            .map(|s| s.success())
            .unwrap_or(false)
    };
    let ok = compile(src, &obj)
        && compile(oslog, &obj_log)
        && Command::new("xcrun")
            .args(["ar", "rcs"])
            .arg(&lib)
            .arg(&obj)
            .arg(&obj_log)
            .status()
            .map(|s| s.success())
            .unwrap_or(false);
    if ok {
        println!("cargo:rustc-link-search=native={}", dir.display());
        println!("cargo:rustc-link-lib=static=noren_tap");
        println!("cargo:rustc-link-lib=framework=CoreAudio");
        println!("cargo:rustc-cfg=noren_tap");
    } else {
        println!("cargo:warning=couldn't compile {src} or {oslog}; cava can't capture audio and logs skip os_log");
    }
    println!("cargo:rustc-check-cfg=cfg(noren_tap)");
}
