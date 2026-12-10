//! The bar window (NORE-57..64): a borderless, non-activating `NSPanel` that never becomes key
//! or main, joins every Space, and sits at the level its `layer`/`menubar` mode asks for.
//! Its content view is flipped (top-left origin, like the layout) and layer-backed, and turns
//! pointer events into [`PointerEvent`]s for the app.

use std::cell::RefCell;

use noren_core::geometry::Rect;
use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2::{define_class, msg_send, AnyThread, DefinedClass, MainThreadMarker, MainThreadOnly};
use objc2_app_kit::{
    NSBackingStoreType, NSColor, NSEvent, NSPanel, NSResponder, NSTrackingArea,
    NSTrackingAreaOptions, NSView, NSWindow, NSWindowCollectionBehavior, NSWindowStyleMask,
};
use objc2_core_graphics::{CGWindowLevelForKey, CGWindowLevelKey};
use objc2_foundation::{NSObject, NSPoint, NSRect, NSSize};
use objc2_quartz_core::CALayer;

/// waybar's `layer` key.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Layer {
    /// Above windows: level 24/25 depending on the `menubar` mode.
    #[default]
    Top,
    /// Behind windows, above desktop icons.
    Bottom,
    /// Above everything, including fullscreen apps' menu bar (screen-saver level).
    Overlay,
}

impl Layer {
    pub fn from_config(v: Option<&str>) -> Layer {
        match v {
            Some("bottom") => Layer::Bottom,
            Some("overlay") => Layer::Overlay,
            _ => Layer::Top,
        }
    }

    /// The `NSWindowLevel` for this layer (NORE-61). `top_level` comes from
    /// [`noren_core::geometry::Menubar::level`].
    pub fn window_level(self, top_level: isize) -> isize {
        match self {
            Layer::Top => top_level,
            Layer::Bottom => {
                CGWindowLevelForKey(CGWindowLevelKey::DesktopIconWindowLevelKey) as isize + 1
            }
            Layer::Overlay => 1000,
        }
    }
}

/// Pointer input in view coordinates (points, top-left origin).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum PointerEvent {
    Moved {
        x: f64,
        y: f64,
    },
    Exited,
    /// `button`: 0 left, 1 right, 2 middle, 3+ extra buttons.
    Down {
        x: f64,
        y: f64,
        button: isize,
    },
    Up {
        x: f64,
        y: f64,
        button: isize,
    },
    Scroll {
        x: f64,
        y: f64,
        dx: f64,
        dy: f64,
        precise: bool,
    },
}

pub type PointerHandler = Box<dyn Fn(PointerEvent)>;

define_class!(
    // SAFETY: NSPanel has no subclassing requirements; BarPanel doesn't implement Drop.
    #[unsafe(super(NSPanel, NSWindow, NSResponder, NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "NorenBarPanel"]
    pub struct BarPanel;

    impl BarPanel {
        /// The bar never takes keyboard focus away from the app you're using (NORE-64).
        #[unsafe(method(canBecomeKeyWindow))]
        fn can_become_key(&self) -> bool {
            false
        }

        #[unsafe(method(canBecomeMainWindow))]
        fn can_become_main(&self) -> bool {
            false
        }
    }
);

pub struct ViewIvars {
    handler: RefCell<Option<PointerHandler>>,
}

define_class!(
    // SAFETY: NSView has no subclassing requirements; BarView doesn't implement Drop.
    #[unsafe(super(NSView, NSResponder, NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "NorenBarView"]
    #[ivars = ViewIvars]
    pub struct BarView;

    impl BarView {
        #[unsafe(method(isFlipped))]
        fn is_flipped(&self) -> bool {
            true
        }

        /// Clicks work without activating noren first.
        #[unsafe(method(acceptsFirstMouse:))]
        fn accepts_first_mouse(&self, _event: Option<&NSEvent>) -> bool {
            true
        }

        #[unsafe(method(updateTrackingAreas))]
        fn update_tracking_areas(&self) {
            for area in self.trackingAreas().iter() {
                self.removeTrackingArea(&area);
            }
            let opts = NSTrackingAreaOptions::MouseEnteredAndExited
                | NSTrackingAreaOptions::MouseMoved
                | NSTrackingAreaOptions::ActiveAlways
                | NSTrackingAreaOptions::InVisibleRect;
            let owner: &AnyObject = self.as_ref();
            // SAFETY: the view owns the area and outlives it; no user info.
            let area = unsafe {
                NSTrackingArea::initWithRect_options_owner_userInfo(NSTrackingArea::alloc(), NSRect::ZERO, opts, Some(owner), None)
            };
            self.addTrackingArea(&area);
            // SAFETY: calling the superclass implementation, as AppKit requires.
            let _: () = unsafe { msg_send![super(self), updateTrackingAreas] };
        }

        #[unsafe(method(mouseMoved:))]
        fn mouse_moved(&self, event: &NSEvent) {
            let (x, y) = self.local(event);
            self.emit(PointerEvent::Moved { x, y });
        }

        #[unsafe(method(mouseEntered:))]
        fn mouse_entered(&self, event: &NSEvent) {
            let (x, y) = self.local(event);
            self.emit(PointerEvent::Moved { x, y });
        }

        #[unsafe(method(mouseExited:))]
        fn mouse_exited(&self, _event: &NSEvent) {
            self.emit(PointerEvent::Exited);
        }

        #[unsafe(method(mouseDown:))]
        fn mouse_down(&self, event: &NSEvent) {
            self.button(event, true);
        }

        #[unsafe(method(mouseUp:))]
        fn mouse_up(&self, event: &NSEvent) {
            self.button(event, false);
        }

        #[unsafe(method(rightMouseDown:))]
        fn right_mouse_down(&self, event: &NSEvent) {
            self.button(event, true);
        }

        #[unsafe(method(rightMouseUp:))]
        fn right_mouse_up(&self, event: &NSEvent) {
            self.button(event, false);
        }

        #[unsafe(method(otherMouseDown:))]
        fn other_mouse_down(&self, event: &NSEvent) {
            self.button(event, true);
        }

        #[unsafe(method(otherMouseUp:))]
        fn other_mouse_up(&self, event: &NSEvent) {
            self.button(event, false);
        }

        #[unsafe(method(scrollWheel:))]
        fn scroll_wheel(&self, event: &NSEvent) {
            let (x, y) = self.local(event);
            self.emit(PointerEvent::Scroll {
                x,
                y,
                dx: event.scrollingDeltaX(),
                dy: event.scrollingDeltaY(),
                precise: event.hasPreciseScrollingDeltas(),
            });
        }
    }
);

impl BarView {
    fn new(mtm: MainThreadMarker, size: NSSize) -> Retained<BarView> {
        let this = Self::alloc(mtm).set_ivars(ViewIvars {
            handler: RefCell::new(None),
        });
        // SAFETY: NSView's designated initializer.
        let view: Retained<BarView> =
            unsafe { msg_send![super(this), initWithFrame: NSRect::new(NSPoint::ZERO, size)] };
        view.setWantsLayer(true);
        view
    }

    fn local(&self, event: &NSEvent) -> (f64, f64) {
        let p = self.convertPoint_fromView(event.locationInWindow(), None);
        (p.x, p.y)
    }

    fn button(&self, event: &NSEvent, down: bool) {
        let (x, y) = self.local(event);
        let button = event.buttonNumber();
        self.emit(if down {
            PointerEvent::Down { x, y, button }
        } else {
            PointerEvent::Up { x, y, button }
        });
    }

    fn emit(&self, e: PointerEvent) {
        // Take the handler out while it runs, so a handler that replaces itself doesn't panic
        // on a double borrow.
        let h = self.ivars().handler.borrow_mut().take();
        if let Some(h) = h {
            h(e);
            let mut slot = self.ivars().handler.borrow_mut();
            if slot.is_none() {
                *slot = Some(h);
            }
        }
    }
}

/// One bar's window.
pub struct BarWindow {
    panel: Retained<BarPanel>,
    view: Retained<BarView>,
}

impl BarWindow {
    /// Create the panel at `frame` (top-left global coordinates). It isn't shown until
    /// [`BarWindow::show`].
    pub fn new(mtm: MainThreadMarker, frame: Rect, primary_height: f64, level: isize) -> BarWindow {
        let c = frame.to_cocoa(primary_height);
        let rect = NSRect::new(NSPoint::new(c.x, c.y), NSSize::new(c.w, c.h));
        let style = NSWindowStyleMask::Borderless | NSWindowStyleMask::NonactivatingPanel;
        // SAFETY: NSPanel's designated initializer, inherited by BarPanel.
        let panel: Retained<BarPanel> = unsafe {
            msg_send![BarPanel::alloc(mtm), initWithContentRect: rect, styleMask: style, backing: NSBackingStoreType::Buffered, defer: false]
        };
        panel.setOpaque(false);
        panel.setBackgroundColor(Some(&NSColor::clearColor()));
        panel.setHasShadow(false);
        // Order matters: setFloatingPanel resets the level to NSFloatingWindowLevel (M0 spike).
        panel.setFloatingPanel(true);
        panel.setLevel(level);
        // Every Space, not part of Exposé's window shuffle, and visible next to fullscreen apps
        // (NORE-60).
        panel.setCollectionBehavior(
            NSWindowCollectionBehavior::CanJoinAllSpaces
                | NSWindowCollectionBehavior::Stationary
                | NSWindowCollectionBehavior::FullScreenAuxiliary
                | NSWindowCollectionBehavior::IgnoresCycle,
        );
        panel.setHidesOnDeactivate(false);
        panel.setAcceptsMouseMovedEvents(true);
        // SAFETY: we keep our own strong reference.
        unsafe { panel.setReleasedWhenClosed(false) };
        let view = BarView::new(mtm, rect.size);
        panel.setContentView(Some(&view));
        BarWindow { panel, view }
    }

    /// The root layer of the bar's content view; the renderer builds its tree under it.
    pub fn root_layer(&self) -> Retained<CALayer> {
        self.view.layer().expect("layer-backed view")
    }

    pub fn set_frame(&self, frame: Rect, primary_height: f64) {
        let c = frame.to_cocoa(primary_height);
        self.panel.setFrame_display(
            NSRect::new(NSPoint::new(c.x, c.y), NSSize::new(c.w, c.h)),
            true,
        );
    }

    pub fn set_level(&self, level: isize) {
        self.panel.setLevel(level);
    }

    /// waybar's `passthrough`: clicks go to whatever is below the bar (NORE-63).
    pub fn set_click_through(&self, on: bool) {
        self.panel.setIgnoresMouseEvents(on);
    }

    pub fn set_pointer_handler(&self, h: Option<PointerHandler>) {
        *self.view.ivars().handler.borrow_mut() = h;
    }

    pub fn show(&self) {
        self.panel.orderFrontRegardless();
    }

    pub fn hide(&self) {
        self.panel.orderOut(None);
    }

    pub fn is_visible(&self) -> bool {
        self.panel.isVisible()
    }

    pub fn window_number(&self) -> isize {
        self.panel.windowNumber()
    }
}

impl Drop for BarWindow {
    fn drop(&mut self) {
        self.view.ivars().handler.borrow_mut().take();
        self.panel.orderOut(None);
        self.panel.close();
    }
}
