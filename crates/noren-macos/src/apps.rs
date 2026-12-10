//! Running apps (for `wlr/taskbar` without makiwm): the Dock's regular apps, and the
//! activate / hide / quit actions on them.

use objc2_app_kit::{
    NSApplicationActivationOptions, NSApplicationActivationPolicy, NSRunningApplication,
    NSWorkspace,
};

/// A regular (Dock) app.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RunningApp {
    pub pid: i32,
    pub bundle: String,
    pub name: String,
    /// Frontmost.
    pub active: bool,
    pub hidden: bool,
}

/// The regular apps, in launch order.
pub fn regular() -> Vec<RunningApp> {
    NSWorkspace::sharedWorkspace()
        .runningApplications()
        .iter()
        .filter(|a| a.activationPolicy() == NSApplicationActivationPolicy::Regular)
        .filter(|a| a.processIdentifier() > 0)
        .map(|a| RunningApp {
            pid: a.processIdentifier(),
            bundle: a
                .bundleIdentifier()
                .map(|s| s.to_string())
                .unwrap_or_default(),
            name: a.localizedName().map(|s| s.to_string()).unwrap_or_default(),
            active: a.isActive(),
            hidden: a.isHidden(),
        })
        .collect()
}

fn app(pid: i32) -> Option<objc2::rc::Retained<NSRunningApplication>> {
    NSRunningApplication::runningApplicationWithProcessIdentifier(pid)
}

/// Brings the app forward (unhiding it).
pub fn activate(pid: i32) -> bool {
    app(pid).is_some_and(|a| {
        a.unhide();
        a.activateWithOptions(NSApplicationActivationOptions::ActivateAllWindows)
    })
}

/// Hides or unhides the app (macOS's take on minimizing all its windows).
pub fn set_hidden(pid: i32, hidden: bool) -> bool {
    app(pid).is_some_and(|a| if hidden { a.hide() } else { a.unhide() })
}

/// Asks the app to quit.
pub fn quit(pid: i32) -> bool {
    app(pid).is_some_and(|a| a.terminate())
}

#[cfg(test)]
mod tests {
    #[test]
    fn lists_apps() {
        for a in super::regular() {
            assert!(a.pid > 0, "{a:?}");
        }
    }
}
