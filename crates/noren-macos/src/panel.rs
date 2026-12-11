//! The bar window (NORE-57..64): a borderless, non-activating `NSPanel` that never becomes key
//! or main, joins every Space, and sits at the level its `layer`/`menubar` mode asks for. A
//! styled menu (NORE-252) uses the same panel made keyable, to get the arrow keys without
//! activating noren.
//! Its content view is flipped (top-left origin, like the layout) and layer-backed, and turns
//! pointer events into [`PointerEvent`]s for the app.

use std::cell::{Cell, RefCell};

use noren_core::geometry::Rect;
use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2::{define_class, msg_send, AnyThread, DefinedClass, MainThreadMarker, MainThreadOnly};
use objc2_app_kit::{
    NSAutoresizingMaskOptions, NSBackingStoreType, NSColor, NSEvent, NSPanel, NSResponder,
    NSTrackingArea, NSTrackingAreaOptions, NSView, NSVisualEffectBlendingMode,
    NSVisualEffectMaterial, NSVisualEffectState, NSVisualEffectView, NSWindow,
    NSWindowCollectionBehavior, NSWindowOrderingMode, NSWindowStyleMask,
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
    /// The pointer moved with the left button held.
    Dragged {
        x: f64,
        y: f64,
    },
    /// `button`: 0 left, 1 right, 2 middle, 3+ extra buttons. `clicks`: 1, 2 for a double
    /// click, 3 for a triple.
    Down {
        x: f64,
        y: f64,
        button: isize,
        clicks: isize,
    },
    Up {
        x: f64,
        y: f64,
        button: isize,
        clicks: isize,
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

/// The keys a styled menu understands (NORE-252).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MenuKey {
    Up,
    Down,
    Left,
    Right,
    /// Return, Enter or Space.
    Activate,
    Escape,
}

pub type KeyHandler = Box<dyn Fn(MenuKey)>;

pub struct PanelIvars {
    keyable: Cell<bool>,
}

define_class!(
    // SAFETY: NSPanel has no subclassing requirements; BarPanel doesn't implement Drop.
    #[unsafe(super(NSPanel, NSWindow, NSResponder, NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "NorenBarPanel"]
    #[ivars = PanelIvars]
    pub struct BarPanel;

    impl BarPanel {
        /// The bar never takes keyboard focus away from the app you're using (NORE-64); only
        /// an open styled menu does, as a non-activating panel (the app stays in front).
        #[unsafe(method(canBecomeKeyWindow))]
        fn can_become_key(&self) -> bool {
            self.ivars().keyable.get()
        }

        #[unsafe(method(canBecomeMainWindow))]
        fn can_become_main(&self) -> bool {
            false
        }
    }
);

pub struct ViewIvars {
    handler: RefCell<Option<PointerHandler>>,
    keys: RefCell<Option<KeyHandler>>,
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

        /// Only a view with a key handler (a styled menu) takes key events.
        #[unsafe(method(acceptsFirstResponder))]
        fn accepts_first_responder(&self) -> bool {
            self.ivars().keys.borrow().is_some()
        }

        #[unsafe(method(keyDown:))]
        fn key_down(&self, event: &NSEvent) {
            // Virtual key codes (Carbon's kVK_*): they don't depend on the keyboard layout.
            let key = match event.keyCode() {
                126 => Some(MenuKey::Up),
                125 => Some(MenuKey::Down),
                123 => Some(MenuKey::Left),
                124 => Some(MenuKey::Right),
                36 | 76 | 49 => Some(MenuKey::Activate),
                53 => Some(MenuKey::Escape),
                _ => None,
            };
            let h = self.ivars().keys.borrow_mut().take();
            if let (Some(h), Some(k)) = (&h, key) {
                h(k);
            }
            let mut slot = self.ivars().keys.borrow_mut();
            if slot.is_none() {
                *slot = h;
            }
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

        #[unsafe(method(mouseDragged:))]
        fn mouse_dragged(&self, event: &NSEvent) {
            let (x, y) = self.local(event);
            self.emit(PointerEvent::Dragged { x, y });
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
            keys: RefCell::new(None),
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
        let clicks = event.clickCount();
        self.emit(if down {
            PointerEvent::Down {
                x,
                y,
                button,
                clicks,
            }
        } else {
            PointerEvent::Up {
                x,
                y,
                button,
                clicks,
            }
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

/// `-noren-material` names → AppKit materials; plain `-noren-backdrop-blur` uses `menu`,
/// the menu bar's own look.
fn material_named(name: Option<&str>) -> NSVisualEffectMaterial {
    match name.unwrap_or("menu") {
        "titlebar" => NSVisualEffectMaterial::Titlebar,
        "selection" => NSVisualEffectMaterial::Selection,
        "popover" => NSVisualEffectMaterial::Popover,
        "sidebar" => NSVisualEffectMaterial::Sidebar,
        "header" | "header-view" => NSVisualEffectMaterial::HeaderView,
        "sheet" => NSVisualEffectMaterial::Sheet,
        "window" | "window-background" => NSVisualEffectMaterial::WindowBackground,
        "hud" | "hud-window" => NSVisualEffectMaterial::HUDWindow,
        "fullscreen-ui" => NSVisualEffectMaterial::FullScreenUI,
        "tooltip" => NSVisualEffectMaterial::ToolTip,
        "content" | "content-background" => NSVisualEffectMaterial::ContentBackground,
        "under-window" | "under-window-background" => NSVisualEffectMaterial::UnderWindowBackground,
        "under-page" | "under-page-background" => NSVisualEffectMaterial::UnderPageBackground,
        _ => NSVisualEffectMaterial::Menu,
    }
}

/// One bar's window.
pub struct BarWindow {
    panel: Retained<BarPanel>,
    view: Retained<BarView>,
    /// Holds the backdrop effect views under the bar's own view.
    container: Retained<NSView>,
    backdrops: RefCell<Vec<Retained<NSVisualEffectView>>>,
    /// The frame last set, top-left global coordinates.
    frame: std::cell::Cell<Rect>,
    /// VoiceOver elements (NORE-485), kept alive with the view, and what they were built from.
    ax: RefCell<(
        Vec<crate::a11y::AxItem>,
        Vec<Retained<objc2_app_kit::NSAccessibilityElement>>,
    )>,
}

impl BarWindow {
    /// Create the panel at `frame` (top-left global coordinates). It isn't shown until
    /// [`BarWindow::show`].
    pub fn new(mtm: MainThreadMarker, frame: Rect, primary_height: f64, level: isize) -> BarWindow {
        let c = frame.to_cocoa(primary_height);
        let rect = NSRect::new(NSPoint::new(c.x, c.y), NSSize::new(c.w, c.h));
        let style = NSWindowStyleMask::Borderless | NSWindowStyleMask::NonactivatingPanel;
        let this = BarPanel::alloc(mtm).set_ivars(PanelIvars {
            keyable: Cell::new(false),
        });
        // SAFETY: NSPanel's designated initializer, inherited by BarPanel.
        let panel: Retained<BarPanel> = unsafe {
            msg_send![super(this), initWithContentRect: rect, styleMask: style, backing: NSBackingStoreType::Buffered, defer: false]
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
        // The bar view sits on a container so backdrop views can go underneath it.
        let container =
            NSView::initWithFrame(NSView::alloc(mtm), NSRect::new(NSPoint::ZERO, rect.size));
        container.setAutoresizesSubviews(true);
        view.setAutoresizingMask(
            NSAutoresizingMaskOptions::ViewWidthSizable
                | NSAutoresizingMaskOptions::ViewHeightSizable,
        );
        container.addSubview(&view);
        panel.setContentView(Some(&container));
        BarWindow {
            panel,
            view,
            container,
            backdrops: RefCell::new(vec![]),
            frame: std::cell::Cell::new(frame),
            ax: RefCell::new((vec![], vec![])),
        }
    }

    /// What VoiceOver finds in the bar; rebuilt only when `items` changed.
    pub fn set_accessibility(
        &self,
        label: &str,
        items: Vec<crate::a11y::AxItem>,
        press: crate::a11y::PressHandler,
    ) {
        let mut ax = self.ax.borrow_mut();
        if ax.0 == items && !ax.1.is_empty() {
            return;
        }
        let mtm = MainThreadMarker::from(&*self.view);
        ax.1 = crate::a11y::set_children(mtm, &self.view, label, &items, press);
        ax.0 = items;
    }

    /// The root layer of the bar's content view; the renderer builds its tree under it.
    pub fn root_layer(&self) -> Retained<CALayer> {
        self.view.layer().expect("layer-backed view")
    }

    /// The window's frame, top-left global coordinates.
    pub fn frame(&self) -> Rect {
        self.frame.get()
    }

    pub fn set_frame(&self, frame: Rect, primary_height: f64) {
        self.frame.set(frame);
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

    /// Makes the panel take the keyboard (a styled menu, NORE-252): arrow keys, Return and
    /// Escape go to `h` while it's key. noren isn't activated, so the app in front stays so.
    pub fn take_keys(&self, h: KeyHandler) {
        *self.view.ivars().keys.borrow_mut() = Some(h);
        self.panel.ivars().keyable.set(true);
        self.panel.makeKeyWindow();
        self.panel.makeFirstResponder(Some(&self.view));
    }

    pub fn show(&self) {
        self.panel.orderFrontRegardless();
    }

    /// Blurred, vibrant backdrops behind parts of the bar (NORE-172): one
    /// `NSVisualEffectView` per entry, at a rect in bar coordinates (top-left origin) with a
    /// corner radius and a material name (`menu`, `popover`, `hud`, `sidebar`, …).
    pub fn set_backdrops(&self, backdrops: &[(Rect, f64, Option<String>)]) {
        let mtm = self.panel.mtm();
        let mut views = self.backdrops.borrow_mut();
        while views.len() > backdrops.len() {
            if let Some(v) = views.pop() {
                v.removeFromSuperview();
            }
        }
        let h = self.container.frame().size.height;
        for (i, (r, radius, material)) in backdrops.iter().enumerate() {
            if views.len() <= i {
                let v =
                    NSVisualEffectView::initWithFrame(NSVisualEffectView::alloc(mtm), NSRect::ZERO);
                v.setBlendingMode(NSVisualEffectBlendingMode::BehindWindow);
                v.setState(NSVisualEffectState::Active);
                v.setWantsLayer(true);
                // Below the bar's view.
                self.container.addSubview_positioned_relativeTo(
                    &v,
                    NSWindowOrderingMode::Below,
                    Some(&self.view),
                );
                views.push(v);
            }
            let v = &views[i];
            v.setMaterial(material_named(material.as_deref()));
            v.setFrame(NSRect::new(
                NSPoint::new(r.x, h - r.y - r.h),
                NSSize::new(r.w, r.h),
            ));
            if let Some(l) = v.layer() {
                l.setCornerRadius(*radius);
                l.setMasksToBounds(*radius > 0.0);
            }
        }
    }

    /// Window opacity, for show/hide fades (NORE-93).
    pub fn set_alpha(&self, alpha: f64) {
        self.panel.setAlphaValue(alpha);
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
        self.view.ivars().keys.borrow_mut().take();
        self.panel.orderOut(None);
        self.panel.close();
    }
}
