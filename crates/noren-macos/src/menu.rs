//! A native pop-up menu at the pointer (NORE-351 `noren audio menu`, the tray's item chooser).
//! Runs on the main thread and returns the picked item's id.

use std::sync::atomic::{AtomicIsize, Ordering};

use objc2::rc::Retained;
use objc2::runtime::{NSObject, NSObjectProtocol};
use objc2::{define_class, msg_send, sel, MainThreadMarker, MainThreadOnly};
use objc2_app_kit::{
    NSApplication, NSApplicationActivationPolicy, NSControlStateValueOff, NSControlStateValueOn,
    NSEvent, NSMenu, NSMenuItem,
};
use objc2_foundation::NSString;

static PICKED: AtomicIsize = AtomicIsize::new(-1);

define_class!(
    // SAFETY: NSObject has no subclassing requirements; MenuTarget doesn't implement Drop.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "NorenMenuTarget"]
    struct MenuTarget;

    unsafe impl NSObjectProtocol for MenuTarget {}

    impl MenuTarget {
        #[unsafe(method(pick:))]
        fn pick(&self, sender: &NSMenuItem) {
            PICKED.store(sender.tag(), Ordering::SeqCst);
        }
    }
);

impl MenuTarget {
    fn new(mtm: MainThreadMarker) -> Retained<Self> {
        // SAFETY: NSObject's init.
        unsafe { msg_send![Self::alloc(mtm), init] }
    }
}

/// One menu row: pickable with an `id`, a submenu with `children`, else a disabled header.
#[derive(Debug, Clone, Default)]
pub struct Item {
    pub title: String,
    pub checked: bool,
    pub id: Option<usize>,
    pub children: Vec<Item>,
    /// A separator line (the other fields are ignored).
    pub separator: bool,
}

impl Item {
    pub fn header(title: impl Into<String>) -> Self {
        Item {
            title: title.into(),
            ..Default::default()
        }
    }

    pub fn separator() -> Self {
        Item {
            separator: true,
            ..Default::default()
        }
    }

    pub fn action(title: impl Into<String>, id: usize) -> Self {
        Item {
            title: title.into(),
            id: Some(id),
            ..Default::default()
        }
    }
}

fn build(mtm: MainThreadMarker, target: &MenuTarget, items: &[Item]) -> Retained<NSMenu> {
    let menu = NSMenu::new(mtm);
    menu.setAutoenablesItems(false);
    for it in items {
        if it.separator {
            menu.addItem(&NSMenuItem::separatorItem(mtm));
            continue;
        }
        let pickable = it.id.is_some() && it.children.is_empty();
        // SAFETY: a plain menu item with our target's action.
        let row = unsafe {
            NSMenuItem::initWithTitle_action_keyEquivalent(
                NSMenuItem::alloc(mtm),
                &NSString::from_str(&it.title),
                if pickable { Some(sel!(pick:)) } else { None },
                &NSString::from_str(""),
            )
        };
        row.setTag(it.id.map_or(-1, |i| i as isize));
        row.setEnabled(pickable || !it.children.is_empty());
        if pickable {
            // SAFETY: the target outlives the menu tracking below.
            unsafe { row.setTarget(Some(target)) };
        }
        row.setState(if it.checked {
            NSControlStateValueOn
        } else {
            NSControlStateValueOff
        });
        if !it.children.is_empty() {
            row.setSubmenu(Some(&build(mtm, target, &it.children)));
        }
        menu.addItem(&row);
    }
    menu
}

/// Shows `items` at the pointer and returns the picked id. Blocks while the menu tracks. From a
/// command-line process (no NSApplication yet) it sets the app up as an accessory first.
pub fn pick(mtm: MainThreadMarker, items: &[Item]) -> Option<usize> {
    let app = NSApplication::sharedApplication(mtm);
    if app.activationPolicy() == NSApplicationActivationPolicy::Prohibited {
        app.setActivationPolicy(NSApplicationActivationPolicy::Accessory);
        #[allow(deprecated)]
        app.activateIgnoringOtherApps(true);
    }
    let target = MenuTarget::new(mtm);
    let menu = build(mtm, &target, items);
    PICKED.store(-1, Ordering::SeqCst);
    let at = NSEvent::mouseLocation();
    menu.popUpMenuPositioningItem_atLocation_inView(None, at, None);
    usize::try_from(PICKED.load(Ordering::SeqCst)).ok()
}

/// [`pick`] from any thread: runs on the main queue, then calls `done` (on the main thread).
pub fn pick_on_main(items: Vec<Item>, done: impl FnOnce(Option<usize>) + Send + 'static) {
    dispatch2::DispatchQueue::main().exec_async(move || {
        let picked = MainThreadMarker::new().and_then(|mtm| pick(mtm, &items));
        done(picked);
    });
}
