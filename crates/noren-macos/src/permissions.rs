//! The state of each permission in `noren_core::permissions` (NORE-110), without prompting,
//! and System Settings deep links (NORE-113).

use objc2::msg_send;
use objc2::runtime::AnyClass;

pub use noren_core::permissions::Permission;

/// Where a permission stands for this process.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum State {
    Granted,
    Denied,
    /// macOS will ask the first time a module needs it.
    NotAsked,
    /// Only Noren.app can have it: a bare binary has no usage string, and macOS denies
    /// without asking.
    NeedsBundle,
    /// The system offers no way to check (System Audio Recording): cava finds out when it
    /// starts capturing.
    Unknown,
}

impl State {
    pub fn ok(self) -> bool {
        matches!(self, State::Granted | State::NotAsked | State::Unknown)
    }

    /// What the state means, localized (NORE-486).
    pub fn describe(self) -> String {
        let id = match self {
            State::Granted => "state-granted",
            State::Denied => "state-denied",
            State::NotAsked => "state-not-asked",
            State::NeedsBundle => "state-needs-bundle",
            State::Unknown => "state-unknown",
        };
        noren_core::i18n::tr(id, &[])
    }
}

/// The current state, never prompting.
pub fn state(p: Permission) -> State {
    let bundled = crate::location::bundle_id().is_some();
    match p {
        Permission::Accessibility => yes_no(crate::tray::accessibility(false)),
        Permission::ScreenRecording => yes_no(crate::tray::screen_recording(false)),
        Permission::SystemAudio if !crate::audio_tap::permitted() => State::NeedsBundle,
        Permission::SystemAudio => State::Unknown,
        Permission::Location if !bundled => State::NeedsBundle,
        Permission::Location if !crate::location::services_enabled() => State::Denied,
        Permission::Location => match crate::location::status() {
            Some(crate::location::Status::Authorized) => State::Granted,
            Some(crate::location::Status::NotDetermined) => State::NotAsked,
            Some(_) => State::Denied,
            None => State::Unknown,
        },
        Permission::Bluetooth if !crate::bluetooth::permitted() => State::NeedsBundle,
        Permission::Bluetooth => bluetooth_authorization(),
    }
}

fn yes_no(granted: bool) -> State {
    if granted {
        State::Granted
    } else {
        State::Denied
    }
}

/// `CBManager.authorization` (macOS 10.15+). CoreBluetooth is public; it's loaded here only
/// so binaries that never ask don't link it.
fn bluetooth_authorization() -> State {
    // SAFETY: dlopen of a system framework by absolute path; the handle is kept (never
    // closed) so the class stays registered.
    unsafe {
        libc::dlopen(
            c"/System/Library/Frameworks/CoreBluetooth.framework/CoreBluetooth".as_ptr(),
            libc::RTLD_LAZY,
        );
    }
    let Some(cls) = AnyClass::get(c"CBManager") else {
        return State::Unknown;
    };
    // SAFETY: a class property returning CBManagerAuthorization (NSInteger).
    let raw: isize = unsafe { msg_send![cls, authorization] };
    match raw {
        0 => State::NotAsked,
        3 => State::Granted,
        _ => State::Denied,
    }
}

/// Opens System Settings at the permission's pane.
pub fn open_settings(p: Permission) -> std::io::Result<()> {
    std::process::Command::new("/usr/bin/open")
        .arg(p.settings_url())
        .status()
        .map(|_| ())
}

/// The user's preferred languages, most preferred first (`NSLocale.preferredLanguages`).
pub fn preferred_languages() -> Vec<String> {
    let Some(cls) = AnyClass::get(c"NSLocale") else {
        return vec![];
    };
    // SAFETY: a class property returning NSArray<NSString>.
    let langs: Option<objc2::rc::Retained<objc2_foundation::NSArray<objc2_foundation::NSString>>> =
        unsafe { msg_send![cls, preferredLanguages] };
    langs
        .map(|a| a.iter().map(|s| s.to_string()).collect())
        .unwrap_or_default()
}
