//! The unified log (Console.app, `log stream --predicate 'subsystem == "io.github.chauveaul.noren"'`)
//! through a C shim (adapter/noren-oslog.c), since `os_log` is a macro.

#[cfg(noren_tap)]
extern "C" {
    fn noren_os_log(level: i32, msg: *const std::ffi::c_char);
}

/// Log levels the shim maps to os_log types.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Level {
    Error = 0,
    Warn = 1,
    Info = 2,
    Debug = 3,
}

/// Writes one message to the unified log (no-op if the shim wasn't built).
pub fn log(level: Level, msg: &str) {
    #[cfg(noren_tap)]
    if let Ok(c) = std::ffi::CString::new(msg.replace('\0', " ")) {
        // SAFETY: a valid NUL-terminated string for the duration of the call.
        unsafe { noren_os_log(level as i32, c.as_ptr()) };
    }
    #[cfg(not(noren_tap))]
    let _ = (level, msg);
}
