//! Whether a file may tell noren what to run (NORE-482). A config, its includes and cffi
//! plugins run commands and code as you, so someone else being able to write them is a way in:
//! world-writable files (or files in world-writable, non-sticky directories) are refused, and
//! group-writable ones or ones owned by another user are warned about, much like ssh's
//! `StrictModes`. See docs/security.md.

use std::os::unix::fs::MetadataExt;
use std::path::Path;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Trust {
    Ok,
    /// Loaded, with this warning.
    Warn(String),
    /// Not loaded: this explains why and how to fix it.
    Refuse(String),
}

/// The verdict for a file with `mode` owned by `owner`, in a directory with `dir_mode`, read
/// by user `me`.
pub fn verdict(path: &Path, mode: u32, owner: u32, dir_mode: Option<u32>, me: u32) -> Trust {
    let p = path.display();
    if mode & 0o002 != 0 {
        return Trust::Refuse(format!(
            "{p} is writable by every user, who could make noren run commands as you; \
             not loading it (`chmod o-w {p}`)"
        ));
    }
    if let Some(d) = dir_mode {
        // World-writable without the sticky bit: anyone can replace the file.
        if d & 0o002 != 0 && d & 0o1000 == 0 {
            return Trust::Refuse(format!(
                "{p} is in a directory every user can write to, so anyone could replace it; \
                 not loading it"
            ));
        }
    }
    if owner != me && owner != 0 {
        return Trust::Warn(format!(
            "{p} belongs to another user (uid {owner}), who can change what noren runs"
        ));
    }
    if mode & 0o020 != 0 {
        return Trust::Warn(format!(
            "{p} is writable by its group, whose members can change what noren runs \
             (`chmod g-w {p}`)"
        ));
    }
    Trust::Ok
}

/// [`verdict`] for a file on disk (symlinks followed). A file that can't be read is `Ok` here:
/// opening it reports the real error.
pub fn check(path: &Path) -> Trust {
    let Ok(m) = std::fs::metadata(path) else {
        return Trust::Ok;
    };
    let dir_mode = path
        .canonicalize()
        .ok()
        .and_then(|c| c.parent().and_then(|d| std::fs::metadata(d).ok()))
        .map(|d| d.mode());
    // SAFETY: getuid has no preconditions and can't fail.
    let me = unsafe { libc_getuid() };
    verdict(path, m.mode(), m.uid(), dir_mode, me)
}

extern "C" {
    #[link_name = "getuid"]
    fn libc_getuid() -> u32;
}

#[cfg(test)]
mod tests {
    use super::*;

    const ME: u32 = 501;

    #[test]
    fn verdicts() {
        let p = Path::new("/x/config");
        assert_eq!(verdict(p, 0o100644, ME, Some(0o40755), ME), Trust::Ok);
        assert_eq!(
            verdict(p, 0o100600, 0, Some(0o40755), ME),
            Trust::Ok,
            "root's is fine"
        );
        assert!(matches!(
            verdict(p, 0o100666, ME, Some(0o40755), ME),
            Trust::Refuse(_)
        ));
        assert!(matches!(
            verdict(p, 0o100664, ME, Some(0o40755), ME),
            Trust::Warn(_)
        ));
        assert!(matches!(
            verdict(p, 0o100644, 502, Some(0o40755), ME),
            Trust::Warn(_)
        ));
        // /tmp-like: world-writable but sticky; a world-writable plain directory isn't.
        assert_eq!(verdict(p, 0o100644, ME, Some(0o41777), ME), Trust::Ok);
        assert!(matches!(
            verdict(p, 0o100644, ME, Some(0o40777), ME),
            Trust::Refuse(_)
        ));
    }

    #[test]
    fn checks_files_on_disk() {
        use std::os::unix::fs::PermissionsExt;
        let dir = std::env::temp_dir().join(format!("noren-trust-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o700)).unwrap();
        let f = dir.join("c.jsonc");
        std::fs::write(&f, "{}").unwrap();
        std::fs::set_permissions(&f, std::fs::Permissions::from_mode(0o644)).unwrap();
        assert_eq!(check(&f), Trust::Ok);
        std::fs::set_permissions(&f, std::fs::Permissions::from_mode(0o666)).unwrap();
        assert!(matches!(check(&f), Trust::Refuse(m) if m.contains("chmod o-w")));
        assert_eq!(check(&dir.join("missing")), Trust::Ok);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
