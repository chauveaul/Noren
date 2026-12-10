//! Now Playing (NORE-354): the adapter dylib (adapter/noren-mr.m, compiled by build.rs and
//! embedded here) runs inside `/usr/bin/perl`, which MediaRemote still serves on macOS 15.4+.
//! This module writes the dylib out and builds the command; the `mpris` module runs it,
//! reads its JSON lines and writes commands to it.

use std::path::PathBuf;

/// The compiled adapter (empty if clang wasn't available at build time).
const ADAPTER: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/noren-mr.dylib"));

/// Loads the dylib into perl and calls its entry point.
const PERL: &str = r#"use strict; use DynaLoader;
my $lib = DynaLoader::dl_load_file($ARGV[0], 0) or die DynaLoader::dl_error();
my $sym = DynaLoader::dl_find_symbol($lib, "noren_nowplaying_stream") or die DynaLoader::dl_error();
DynaLoader::dl_install_xsub("main::stream", $sym);
stream();"#;

/// MediaRemote commands.
pub mod cmd {
    pub const PLAY: u8 = 0;
    pub const PAUSE: u8 = 1;
    pub const TOGGLE: u8 = 2;
    pub const STOP: u8 = 3;
    pub const NEXT: u8 = 4;
    pub const PREVIOUS: u8 = 5;
}

fn cache_dir() -> PathBuf {
    std::env::temp_dir().join("noren-nowplaying")
}

/// The adapter on disk (written once per build, named by content), if there is one.
pub fn adapter_path() -> Option<PathBuf> {
    if ADAPTER.is_empty() || !std::path::Path::new("/usr/bin/perl").exists() {
        return None;
    }
    let hash = ADAPTER.iter().fold(0xcbf2_9ce4_8422_2325u64, |h, b| {
        (h ^ *b as u64).wrapping_mul(0x100_0000_01b3)
    });
    let dir = cache_dir();
    std::fs::create_dir_all(dir.join("art")).ok()?;
    let path = dir.join(format!("noren-mr-{hash:016x}.dylib"));
    if !path.exists() {
        let tmp = dir.join(format!(".noren-mr-{}.tmp", std::process::id()));
        std::fs::write(&tmp, ADAPTER).ok()?;
        std::fs::rename(&tmp, &path).ok()?;
    }
    Some(path)
}

/// The command that streams Now Playing: `perl -e … <dylib>`, artwork into the cache dir.
pub fn command() -> Option<std::process::Command> {
    let dylib = adapter_path()?;
    let mut c = std::process::Command::new("/usr/bin/perl");
    c.arg("-e")
        .arg(PERL)
        .arg(dylib)
        .env("NOREN_MR_ART_DIR", cache_dir().join("art"));
    Some(c)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn adapter_is_embedded() {
        assert!(!ADAPTER.is_empty(), "build.rs couldn't compile the adapter");
        let p = adapter_path().expect("written");
        assert!(p.exists());
    }
}
