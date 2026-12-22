//! The setup window. Draws page.html with the messages the reader
//! (../../main.rs) writes to standard input, as the person at the Mac.
//!
//! While setup runs the window holds the whole screen, and the reader's
//! messages say when. Nothing else may keep it there: a reader that ends or
//! falls silent, and a window that hangs, both give the Mac back.

mod rows;

use dispatch2::{DispatchQueue, MainThreadBound};
use objc2::rc::Retained;
use objc2::runtime::{ProtocolObject, Sel};
use objc2::{define_class, msg_send, sel, DefinedClass, MainThreadMarker, MainThreadOnly, Message};
use objc2_app_kit::{
    NSApplication, NSApplicationActivationPolicy, NSApplicationDelegate,
    NSApplicationPresentationOptions, NSApplicationTerminateReply, NSBackingStoreType, NSMenu,
    NSMenuItem, NSRequestUserAttentionType, NSRunningApplication, NSScreen, NSWindow,
    NSWindowStyleMask, NSWorkspace,
};
use objc2_foundation::{NSObject, NSObjectProtocol, NSPoint, NSRect, NSSize, NSString};
use objc2_web_kit::{
    WKErrorDomain, WKNavigationDelegate, WKScriptMessage, WKScriptMessageHandler,
    WKUserContentController, WKWebView, WKWebViewConfiguration, WKWebsiteDataStore,
};
use rows::Rows;
use serde_json::Value;
use std::cell::{Cell, OnceCell, RefCell};
use std::io::BufRead;
use std::sync::{mpsc, Arc};
use std::time::{Duration, Instant};

const NAME: &str = "Setup Your Mac";

/// The reader writes every second. Without news for this long, let go.
const SILENT: Duration = Duration::from_secs(15);

const NORMAL: NSWindowStyleMask = NSWindowStyleMask::Titled
    .union(NSWindowStyleMask::Closable)
    .union(NSWindowStyleMask::Miniaturizable)
    .union(NSWindowStyleMask::Resizable);
/// AppKit raises an exception for the others without hideDock, and for
/// hideMenuBar without it. They hold while this is the active application.
const KIOSK: NSApplicationPresentationOptions = NSApplicationPresentationOptions::HideDock
    .union(NSApplicationPresentationOptions::HideMenuBar)
    .union(NSApplicationPresentationOptions::DisableProcessSwitching)
    .union(NSApplicationPresentationOptions::DisableForceQuit)
    .union(NSApplicationPresentationOptions::DisableSessionTermination)
    .union(NSApplicationPresentationOptions::DisableHideApplication);

struct Window {
    window: Retained<Frame>,
    page: Retained<WKWebView>,
}

#[derive(Default)]
struct State {
    ui: OnceCell<Window>,
    rows: OnceCell<RefCell<Rows>>,
    /// Quit from the Dock menu before setup finished: only the icon comes back.
    background: bool,
    locked: Cell<bool>,
    /// Closing the window ends the program: setup is done, or its reader gone.
    finished: Cell<bool>,
    heard: Cell<Option<Instant>>,
}

define_class!(
    // SAFETY: NSWindow can be subclassed, and this has no Drop.
    #[unsafe(super(NSWindow))]
    #[thread_kind = MainThreadOnly]
    struct Frame;

    impl Frame {
        /// A window without a title bar otherwise takes no keyboard input.
        #[unsafe(method(canBecomeKeyWindow))]
        fn can_become_key(&self) -> bool {
            true
        }
    }
);

define_class!(
    // SAFETY: NSObject has no subclassing requirements, and this has no Drop.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[ivars = State]
    struct App;

    unsafe impl NSObjectProtocol for App {}

    unsafe impl NSApplicationDelegate for App {
        #[unsafe(method(applicationShouldHandleReopen:hasVisibleWindows:))]
        fn reopen(&self, _app: &NSApplication, _visible: bool) -> bool {
            self.show();
            true
        }

        #[unsafe(method(applicationShouldTerminateAfterLastWindowClosed:))]
        fn closed(&self, _app: &NSApplication) -> bool {
            self.ivars().finished.get()
        }

        #[unsafe(method(applicationShouldTerminate:))]
        fn quit(&self, _app: &NSApplication) -> NSApplicationTerminateReply {
            if self.ivars().locked.get() {
                NSApplicationTerminateReply::TerminateCancel
            } else {
                NSApplicationTerminateReply::TerminateNow
            }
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
        #[unsafe(method(webViewWebContentProcessDidTerminate:))]
        fn page_died(&self, _page: &WKWebView) {
            // The reader starts a new window and sends it everything again.
            std::process::exit(1);
        }
    }
);

impl App {
    fn new(background: bool, mtm: MainThreadMarker) -> Retained<Self> {
        let this = Self::alloc(mtm).set_ivars(State {
            background,
            ..State::default()
        });
        // SAFETY: NSObject's init takes no arguments and returns the object.
        unsafe { msg_send![super(this), init] }
    }

    fn open(&self) {
        let mtm = self.mtm();
        let frame = NSRect::new(NSPoint::ZERO, normal_size(mtm));
        // SAFETY: created on the main thread. Rust owns the window, so AppKit
        // must not release it when it closes.
        let window = unsafe {
            let window: Retained<Frame> = msg_send![
                super(Frame::alloc(mtm).set_ivars(())),
                initWithContentRect: frame,
                styleMask: NORMAL,
                backing: NSBackingStoreType::Buffered,
                defer: false,
            ];
            window.setReleasedWhenClosed(false);
            window
        };
        window.setTitle(&NSString::from_str(NAME));
        window.setContentMinSize(NSSize::new(540.0, 420.0));
        window.center();

        // SAFETY: plain configuration on the main thread. The controller keeps
        // this object, which lives as long as the program.
        let page = unsafe {
            let settings = WKWebViewConfiguration::new(mtm);
            settings.setWebsiteDataStore(&WKWebsiteDataStore::nonPersistentDataStore(mtm));
            settings
                .userContentController()
                .addScriptMessageHandler_name(
                    ProtocolObject::from_ref(self),
                    &NSString::from_str("setup"),
                );
            let page =
                WKWebView::initWithFrame_configuration(WKWebView::alloc(mtm), frame, &settings);
            page.setNavigationDelegate(Some(ProtocolObject::from_ref(self)));
            page.loadHTMLString_baseURL(&NSString::from_str(include_str!("page.html")), None);
            page
        };
        // A dropped file or link would replace the page.
        page.unregisterDraggedTypes();
        window.setContentView(Some(&page));
        let _ = self.ivars().ui.set(Window { window, page });
    }

    fn show(&self) {
        if let Some(ui) = self.ivars().ui.get() {
            ui.window.makeKeyAndOrderFront(None);
            #[allow(deprecated)] // activate() leaves a program launched by a daemon behind.
            NSApplication::sharedApplication(self.mtm()).activateIgnoringOtherApps(true);
        }
    }

    fn lock(&self, on: bool) {
        let Some(ui) = self.ivars().ui.get() else {
            return;
        };
        let app = NSApplication::sharedApplication(self.mtm());
        let changed = self.ivars().locked.replace(on) != on;
        if on {
            if changed {
                app.unhide(None);
                ui.window.deminiaturize(None);
                app.setPresentationOptions(KIOSK);
                ui.window.setStyleMask(NSWindowStyleMask::Borderless);
            }
            // The normal window level keeps macOS's own prompts above this one.
            let screen = ui
                .window
                .screen()
                .or_else(|| NSScreen::mainScreen(self.mtm()));
            if let Some(screen) = screen.filter(|screen| screen.frame() != ui.window.frame()) {
                ui.window.setFrame_display(screen.frame(), true);
            }
            // An application that setup starts must not end up in front. The
            // programs that show macOS's prompts have no Dock icon.
            let front = NSWorkspace::sharedWorkspace().frontmostApplication();
            if changed
                || !app.isActive()
                    && front.is_some_and(|front| {
                        front.activationPolicy() == NSApplicationActivationPolicy::Regular
                    })
            {
                self.show();
            }
        } else if changed {
            app.setPresentationOptions(NSApplicationPresentationOptions::Default);
            ui.window.setStyleMask(NORMAL);
            ui.window.setTitle(&NSString::from_str(NAME));
            ui.window.setContentSize(normal_size(self.mtm()));
            ui.window.center();
            // Behind another window: one bounce when setup ends or fails.
            if !app.isActive() {
                app.requestUserAttention(NSRequestUserAttentionType::InformationalRequest);
            }
        }
    }

    /// Nothing will say when setup is finished, so nothing may hold the Mac.
    fn lose(&self) {
        self.lock(false);
        self.ivars().finished.set(true);
        self.run("lost()");
    }

    fn run(&self, script: &str) {
        if let Some(ui) = self.ivars().ui.get() {
            // SAFETY: no completion handler, so no result to interpret.
            unsafe {
                ui.page
                    .evaluateJavaScript_completionHandler(&NSString::from_str(script), None);
            }
        }
    }

    /// What the page reports: it is ready, or what the person did.
    fn act(&self, message: &str) {
        match message {
            "ready" => {
                self.listen();
                if !self.ivars().background {
                    self.show();
                }
            }
            "close" => NSApplication::sharedApplication(self.mtm()).terminate(None),
            _ => {
                if let Some(rows) = self.ivars().rows.get() {
                    rows.borrow_mut().act(message);
                    let open = rows.borrow().open();
                    self.run(&format!("show({open:?})"));
                }
            }
        }
    }

    fn listen(&self) {
        let app = Arc::new(MainThreadBound::new(self.retain(), self.mtm()));
        let on_main = move |act: Box<dyn FnOnce(&App) + Send>| {
            let app = app.clone();
            DispatchQueue::main().exec_async(move || {
                if let Some(mtm) = MainThreadMarker::new() {
                    act(app.get(mtm));
                }
            });
        };
        let watch = on_main.clone();
        std::thread::spawn(move || {
            for line in std::io::stdin().lock().lines().map_while(Result::ok) {
                on_main(Box::new(move |app| app.update(&line)));
            }
            on_main(Box::new(App::lose));
            // The next reader opens its own window, which replaces this one.
            while alone() {
                std::thread::sleep(Duration::from_secs(1));
            }
            std::process::exit(0);
        });
        std::thread::spawn(move || loop {
            std::thread::sleep(Duration::from_secs(5));
            let (answer, answered) = mpsc::channel();
            watch(Box::new(move |app| {
                if app
                    .ivars()
                    .heard
                    .get()
                    .is_some_and(|heard| heard.elapsed() > SILENT)
                {
                    app.lose();
                }
                let _ = answer.send(());
            }));
            if answered.recv_timeout(SILENT).is_err() {
                // This window hangs. Only its end returns the Mac.
                std::process::exit(1);
            }
        });
    }

    fn update(&self, line: &str) {
        let Ok(view) = serde_json::from_str::<Value>(line) else {
            return;
        };
        let state = self.ivars();
        state.heard.set(Some(Instant::now()));
        let count = view["rows"].as_array().map_or(0, Vec::len);
        let rows = state.rows.get_or_init(|| RefCell::new(Rows::new(count)));
        rows.borrow_mut()
            .follow(view["open"].as_u64().map(|row| row as usize));
        state.finished.set(view["current"].is_null());
        self.lock(view["locked"] == Value::Bool(true));
        // Re-encoded JSON is a JavaScript literal, whatever the log contained.
        let open = rows.borrow().open();
        self.run(&format!("update({view},{open:?})"));
    }
}

fn normal_size(mtm: MainThreadMarker) -> NSSize {
    let screen = NSScreen::mainScreen(mtm).map_or(800.0, |s| s.visibleFrame().size.height);
    NSSize::new(800.0, (screen - 60.0).clamp(420.0, 800.0))
}

/// Whether no other setup window runs.
fn alone() -> bool {
    let name = NSRunningApplication::currentApplication().bundleIdentifier();
    name.is_none_or(|name| {
        NSRunningApplication::runningApplicationsWithBundleIdentifier(&name).len() <= 1
    })
}

/// Without a menu, the standard shortcuts do nothing. Quit closes the window:
/// the Dock icon stays until setup is done, and then the program ends.
fn menu(mtm: MainThreadMarker) -> Retained<NSMenu> {
    let menus: [(&str, &[(&str, Sel, &str)]); 3] = [
        (
            NAME,
            &[
                ("Hide", sel!(hide:), "h"),
                ("Quit", sel!(performClose:), "q"),
            ],
        ),
        (
            "Edit",
            &[
                ("Copy", sel!(copy:), "c"),
                ("Select All", sel!(selectAll:), "a"),
            ],
        ),
        (
            "Window",
            &[
                ("Close", sel!(performClose:), "w"),
                ("Minimize", sel!(performMiniaturize:), "m"),
            ],
        ),
    ];
    let bar = NSMenu::new(mtm);
    for (title, items) in menus {
        let menu = NSMenu::initWithTitle(NSMenu::alloc(mtm), &NSString::from_str(title));
        for (title, action, key) in items {
            // SAFETY: standard actions that take a sender.
            unsafe {
                menu.addItemWithTitle_action_keyEquivalent(
                    &NSString::from_str(title),
                    Some(*action),
                    &NSString::from_str(key),
                );
            }
        }
        let item = NSMenuItem::new(mtm);
        item.setSubmenu(Some(&menu));
        bar.addItem(&item);
    }
    bar
}

fn main() {
    // The classes are found by name, which the linker cannot see. Without this
    // one symbol, -dead_strip_dylibs (../../../../default.nix) drops WebKit.
    // SAFETY: a constant string of the framework.
    std::hint::black_box(unsafe { WKErrorDomain });
    let mtm = MainThreadMarker::new().expect("main runs on the main thread");
    let app = NSApplication::sharedApplication(mtm);
    app.setActivationPolicy(NSApplicationActivationPolicy::Regular);
    app.setMainMenu(Some(&menu(mtm)));
    let delegate = App::new(std::env::args().any(|arg| arg == "--background"), mtm);
    app.setDelegate(Some(ProtocolObject::from_ref(&*delegate)));
    delegate.open();
    app.run();
}
