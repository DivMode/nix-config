//! What is left to do on a new Mac, in a small window beside the apps. The login job
//! opens it once the setup window is gone (modules/home/login-apps.nix), and it ends
//! when everything is done or when the person closes it.
//!
//! It shows ../setup-window/page.html in its small view, and tells it how far each
//! item is (checks.rs). It is a program of its own because the checks need a
//! permission that the setup window does not have, and because a change here then
//! reaches a new Mac with the configuration, without a new bootstrap package.
//!
//! It can hold nothing up: it never takes the keyboard, it covers a strip at the
//! left edge, and it ends by itself if the page does not come up.

mod checks;

use block2::RcBlock;
use dispatch2::{DispatchQueue, MainThreadBound};
use objc2::rc::Retained;
use objc2::runtime::ProtocolObject;
use objc2::{define_class, msg_send, DefinedClass, MainThreadMarker, MainThreadOnly, Message};
use objc2_app_kit::{
    NSAnimatablePropertyContainer, NSAnimationContext, NSAppearance, NSAppearanceNameDarkAqua,
    NSApplication, NSApplicationActivationPolicy, NSBackingStoreType, NSColor,
    NSFloatingWindowLevel, NSPanel, NSScreen, NSWindowButton, NSWindowCollectionBehavior,
    NSWindowDelegate, NSWindowStyleMask, NSWindowTitleVisibility,
};
use objc2_foundation::{
    NSNotification, NSObject, NSObjectProtocol, NSPoint, NSRect, NSSize, NSString,
};
use objc2_web_kit::{
    WKErrorDomain, WKNavigationDelegate, WKScriptMessage, WKScriptMessageHandler,
    WKUserContentController, WKWebView, WKWebViewConfiguration, WKWebsiteDataStore,
};
use std::cell::{Cell, OnceCell, RefCell};
use std::collections::BTreeMap;
use std::ptr::NonNull;
use std::sync::Arc;
use std::time::Duration;

const PAGE: &str = include_str!("../setup-window/page.html");
const WIDTH: f64 = 320.0;
/// Between the window and the edges of the screen.
const GAP: f64 = 12.0;

struct Window {
    panel: Retained<NSPanel>,
    page: Retained<WKWebView>,
}

#[derive(Default)]
struct State {
    ui: OnceCell<Window>,
    /// What the page was told, for a page that has to load again.
    told: RefCell<BTreeMap<&'static str, &'static str>>,
    checking: Cell<bool>,
    shown: Cell<bool>,
    lost: Cell<u32>,
}

define_class!(
    // SAFETY: NSObject has no subclassing requirements, and this has no Drop.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[ivars = State]
    struct App;

    unsafe impl NSObjectProtocol for App {}

    unsafe impl NSWindowDelegate for App {
        #[unsafe(method(windowWillClose:))]
        fn closed(&self, _: &NSNotification) {
            end();
        }
    }

    unsafe impl WKScriptMessageHandler for App {
        #[unsafe(method(userContentController:didReceiveScriptMessage:))]
        fn message(&self, _controller: &WKUserContentController, message: &WKScriptMessage) {
            // SAFETY: called by WebKit with a valid message.
            let body = unsafe { message.body() };
            if let Some(text) = body.downcast_ref::<NSString>() {
                self.act(&text.to_string());
            }
        }
    }

    unsafe impl WKNavigationDelegate for App {
        /// macOS ends such a process when memory is short. The list comes back, but
        /// not again and again.
        #[unsafe(method(webViewWebContentProcessDidTerminate:))]
        fn page_died(&self, page: &WKWebView) {
            self.ivars().lost.set(self.ivars().lost.get() + 1);
            if self.ivars().lost.get() > 3 {
                end();
            }
            load(page);
        }
    }
);

impl App {
    fn open(mtm: MainThreadMarker) -> Retained<Self> {
        let this = Self::alloc(mtm).set_ivars(State::default());
        // SAFETY: NSObject's init takes no arguments and returns the object.
        let app: Retained<Self> = unsafe { msg_send![super(this), init] };

        let frame = NSRect::new(NSPoint::ZERO, NSSize::new(WIDTH, 456.0));
        // A click in it leaves the app the person works in active. Raycast closes its
        // restore page when another app becomes active.
        let panel = NSPanel::initWithContentRect_styleMask_backing_defer(
            NSPanel::alloc(mtm),
            frame,
            NSWindowStyleMask::Titled
                | NSWindowStyleMask::Closable
                | NSWindowStyleMask::FullSizeContentView
                | NSWindowStyleMask::NonactivatingPanel,
            NSBackingStoreType::Buffered,
            false,
        );
        // SAFETY: Rust owns the panel, so AppKit must not release it when it closes.
        unsafe { panel.setReleasedWhenClosed(false) };
        panel.setTitle(&NSString::from_str("Left for you"));
        panel.setTitleVisibility(NSWindowTitleVisibility::Hidden);
        panel.setTitlebarAppearsTransparent(true);
        for button in [
            NSWindowButton::MiniaturizeButton,
            NSWindowButton::ZoomButton,
        ] {
            if let Some(button) = panel.standardWindowButton(button) {
                button.setHidden(true);
            }
        }
        // Above the apps' windows (3), below the questions of macOS (mostly 8).
        panel.setLevel(NSFloatingWindowLevel);
        panel.setHidesOnDeactivate(false);
        panel.setBecomesKeyOnlyIfNeeded(true);
        panel.setCollectionBehavior(
            NSWindowCollectionBehavior::CanJoinAllSpaces
                | NSWindowCollectionBehavior::FullScreenAuxiliary,
        );
        // --back in the page.
        panel.setBackgroundColor(Some(&NSColor::colorWithSRGBRed_green_blue_alpha(
            23.0 / 255.0,
            24.0 / 255.0,
            27.0 / 255.0,
            1.0,
        )));
        panel.setDelegate(Some(ProtocolObject::from_ref(&*app)));

        // SAFETY: plain configuration on the main thread. The controller keeps this
        // object, which lives as long as the program.
        let page = unsafe {
            let settings = WKWebViewConfiguration::new(mtm);
            settings.setWebsiteDataStore(&WKWebsiteDataStore::nonPersistentDataStore(mtm));
            settings
                .userContentController()
                .addScriptMessageHandler_name(
                    ProtocolObject::from_ref(&*app),
                    &NSString::from_str("setup"),
                );
            let page =
                WKWebView::initWithFrame_configuration(WKWebView::alloc(mtm), frame, &settings);
            page.setNavigationDelegate(Some(ProtocolObject::from_ref(&*app)));
            page
        };
        // A dropped file or link would replace the page.
        page.unregisterDraggedTypes();
        load(&page);
        panel.setContentView(Some(&page));
        let _ = app.ivars().ui.set(Window { panel, page });
        app
    }

    /// What the page reports: it is ready, how tall it is, or that it can close.
    fn act(&self, message: &str) {
        match message {
            "ready" => {
                self.run("beside()");
                for (id, word) in self.ivars().told.borrow().iter() {
                    self.tell(id, word);
                }
                if !self.ivars().checking.replace(true) {
                    self.check();
                }
            }
            "close" => self.leave(),
            _ => {
                if let Some(Ok(height)) = message.strip_prefix("height ").map(str::parse) {
                    self.fit(height);
                }
            }
        }
    }

    fn check(&self) {
        let app = Arc::new(MainThreadBound::new(self.retain(), self.mtm()));
        checks::start(move |id, word| {
            let app = app.clone();
            DispatchQueue::main().exec_async(move || {
                if let Some(mtm) = MainThreadMarker::new() {
                    let app = app.get(mtm);
                    app.ivars().told.borrow_mut().insert(id, word);
                    app.tell(id, word);
                }
            });
        });
    }

    /// Both are plain words of this program.
    fn tell(&self, id: &str, word: &str) {
        self.run(&format!("tell({id:?}, {word:?})"));
    }

    fn run(&self, script: &str) {
        if let Some(ui) = self.ivars().ui.get() {
            // SAFETY: nothing waits for the result.
            unsafe {
                ui.page
                    .evaluateJavaScript_completionHandler(&NSString::from_str(script), None);
            }
        }
    }

    /// As tall as the list, with the upper edge where it was: first in the middle of
    /// the left edge, where it covers the least of the apps that open in the middle.
    fn fit(&self, height: f64) {
        let Some(ui) = self.ivars().ui.get() else {
            return;
        };
        let screen = ui
            .panel
            .screen()
            .or_else(|| NSScreen::mainScreen(self.mtm()));
        let Some(room) = screen.map(|screen| screen.visibleFrame()) else {
            return;
        };
        let height = height.clamp(100.0, room.size.height - 2.0 * GAP);
        let first = !self.ivars().shown.replace(true);
        let now = ui.panel.frame();
        let (left, top) = if first {
            (
                room.origin.x + GAP,
                room.origin.y + (room.size.height + height) / 2.0,
            )
        } else {
            (now.origin.x, now.origin.y + now.size.height)
        };
        let bottom = (top - height).max(room.origin.y + GAP);
        let frame = NSRect::new(NSPoint::new(left, bottom), NSSize::new(WIDTH, height));
        ui.panel.setFrame_display(frame, true);
        if first {
            // Without becoming active, so the keyboard stays with the app in front.
            ui.panel.orderFrontRegardless();
        }
    }

    fn leave(&self) {
        let Some(ui) = self.ivars().ui.get() else {
            return;
        };
        let panel = ui.panel.clone();
        let fade = RcBlock::new(move |context: NonNull<NSAnimationContext>| {
            // SAFETY: AppKit calls the block with a valid context.
            unsafe { context.as_ref() }.setDuration(0.4);
            panel.animator().setAlphaValue(0.0);
        });
        let gone = RcBlock::new(|| end());
        NSAnimationContext::runAnimationGroup_completionHandler(&fade, Some(&gone));
    }
}

fn load(page: &WKWebView) {
    // SAFETY: the page is this program's own.
    unsafe { page.loadHTMLString_baseURL(&NSString::from_str(PAGE), None) };
}

fn end() -> ! {
    checks::stop();
    std::process::exit(0);
}

fn main() {
    // The classes are found by name, which the linker cannot see. Without this
    // one symbol, -dead_strip_dylibs (../../../package.nix) drops WebKit.
    // SAFETY: a constant string of the framework.
    std::hint::black_box(unsafe { WKErrorDomain });
    let mtm = MainThreadMarker::new().expect("main runs on the main thread");
    let app = NSApplication::sharedApplication(mtm);
    // No Dock icon, and no menu bar of its own.
    app.setActivationPolicy(NSApplicationActivationPolicy::Accessory);
    // Dark like the page.
    // SAFETY: a constant string of the framework.
    app.setAppearance(
        NSAppearance::appearanceNamed(unsafe { NSAppearanceNameDarkAqua }).as_deref(),
    );
    let list = App::open(mtm);
    let seen = Arc::new(MainThreadBound::new(list.clone(), mtm));
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_secs(30));
        DispatchQueue::main().exec_async(move || {
            let shown =
                MainThreadMarker::new().is_some_and(|mtm| seen.get(mtm).ivars().shown.get());
            if !shown {
                end();
            }
        });
    });
    app.run();
}
