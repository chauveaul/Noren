//! VoiceOver (NORE-485): the bar draws with layers, which accessibility clients can't see, so
//! each module (and each button of a box module) is exposed as an `NSAccessibilityElement`
//! child of the bar's view, with its text, tooltip, frame and role. Pressing one (VO-Space)
//! calls back into the host, which clicks it.

use std::cell::RefCell;
use std::rc::Rc;

use objc2::rc::Retained;
use objc2::{define_class, msg_send, DefinedClass, MainThreadMarker, MainThreadOnly};
use objc2_app_kit::{
    NSAccessibility, NSAccessibilityButtonRole, NSAccessibilityElement, NSAccessibilityGroupRole,
    NSAccessibilityStaticTextRole, NSView,
};
use objc2_foundation::{NSArray, NSObjectProtocol, NSPoint, NSRect, NSSize, NSString};

/// One thing VoiceOver can land on.
#[derive(Debug, Clone, PartialEq)]
pub struct AxItem {
    /// What it reads: the module's text without markup (or a button's tooltip when it only
    /// shows an icon).
    pub label: String,
    /// Read after a pause: the tooltip.
    pub help: Option<String>,
    /// In the bar view's coordinates (top-left origin).
    pub rect: (f64, f64, f64, f64),
    /// Clickable: a button, else static text.
    pub button: bool,
}

pub type PressHandler = Rc<dyn Fn(usize)>;

pub struct ElementIvars {
    index: usize,
    press: RefCell<Option<PressHandler>>,
}

define_class!(
    // SAFETY: NSAccessibilityElement has no subclassing requirements; AxElement doesn't
    // implement Drop.
    #[unsafe(super(NSAccessibilityElement, objc2_foundation::NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "NorenAxElement"]
    #[ivars = ElementIvars]
    pub struct AxElement;

    unsafe impl NSObjectProtocol for AxElement {}

    impl AxElement {
        #[unsafe(method(accessibilityPerformPress))]
        fn perform_press(&self) -> bool {
            let press = self.ivars().press.borrow().clone();
            match press {
                Some(p) => {
                    p(self.ivars().index);
                    true
                }
                None => false,
            }
        }
    }
);

impl AxElement {
    fn new(mtm: MainThreadMarker, index: usize, press: Option<PressHandler>) -> Retained<Self> {
        let this = Self::alloc(mtm).set_ivars(ElementIvars {
            index,
            press: RefCell::new(press),
        });
        // SAFETY: NSObject's init, inherited by NSAccessibilityElement.
        unsafe { msg_send![super(this), init] }
    }
}

/// Replaces `view`'s accessibility children with `items`; `press` gets an item's index.
/// Returns the elements, which the caller keeps alive alongside the view.
pub fn set_children(
    mtm: MainThreadMarker,
    view: &NSView,
    label: &str,
    items: &[AxItem],
    press: PressHandler,
) -> Vec<Retained<NSAccessibilityElement>> {
    view.setAccessibilityElement(true);
    // SAFETY: AppKit's role constants are immutable statics.
    view.setAccessibilityRole(Some(unsafe { NSAccessibilityGroupRole }));
    view.setAccessibilityLabel(Some(&NSString::from_str(label)));
    let elements: Vec<Retained<NSAccessibilityElement>> = items
        .iter()
        .enumerate()
        .map(|(i, it)| {
            // Only buttons get the subclass that answers AXPress: plain text has no actions.
            let e: Retained<NSAccessibilityElement> = if it.button {
                Retained::into_super(AxElement::new(mtm, i, Some(press.clone())))
            } else {
                NSAccessibilityElement::new()
            };
            // SAFETY: as above.
            let role = unsafe {
                if it.button {
                    NSAccessibilityButtonRole
                } else {
                    NSAccessibilityStaticTextRole
                }
            };
            e.setAccessibilityRole(Some(role));
            e.setAccessibilityLabel(Some(&NSString::from_str(&it.label)));
            if let Some(h) = &it.help {
                e.setAccessibilityHelp(Some(&NSString::from_str(h)));
            }
            // SAFETY: the parent is the live view these elements belong to.
            unsafe { e.setAccessibilityParent(Some(view)) };
            // Parent space is the view's own (flipped) coordinate space.
            let (x, y, w, h) = it.rect;
            e.setAccessibilityFrameInParentSpace(NSRect::new(
                NSPoint::new(x, y),
                NSSize::new(w, h),
            ));
            e
        })
        .collect();
    let refs: Vec<&objc2::runtime::AnyObject> = elements
        .iter()
        .map(|e| {
            let o: &objc2::runtime::AnyObject = e;
            o
        })
        .collect();
    let array = NSArray::from_slice(&refs);
    // SAFETY: an array of NSAccessibilityElement subclasses, as the property expects.
    unsafe { view.setAccessibilityChildren(Some(&array)) };
    elements
}
