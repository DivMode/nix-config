//! The setup window. Draws page.html with the messages the reader
//! (../../main.rs) writes to standard input, as the person at the Mac.
//!
//! Until setup is done the window holds the whole screen, and the reader's
//! messages say when. The page can offer the Mac earlier. The person's choice
//! goes to the reader, which lets go of the Mac and remembers it. Nothing else
//! may keep the window there: a reader that ends or falls silent, a window that
//! hangs and a page that breaks all give the Mac back. A finished setup keeps
//! the screen, so that nobody misses it, until they start using the Mac.

mod page;
mod rows;

use block2::RcBlock;
use dispatch2::{DispatchQueue, MainThreadBound};
use objc2::rc::Retained;
use objc2::runtime::{AnyObject, ProtocolObject, Sel};
use objc2::{define_class, msg_send, sel, DefinedClass, MainThreadMarker, MainThreadOnly, Message};
use objc2_app_kit::{
    NSAnimatablePropertyContainer, NSAnimationContext, NSAppearance, NSAppearanceNameDarkAqua,
    NSApplication, NSApplicationActivationPolicy, NSApplicationDelegate,
    NSApplicationPresentationOptions, NSApplicationTerminateReply, NSBackingStoreType,
    NSMainMenuWindowLevel, NSMenu, NSMenuItem, NSNormalWindowLevel, NSRequestUserAttentionType,
    NSRunningApplication, NSScreen, NSWindow, NSWindowCollectionBehavior, NSWindowStyleMask,
    NSWorkspace,
};
use objc2_foundation::{
    NSArray, NSDictionary, NSError, NSNumber, NSObject, NSObjectProtocol, NSPoint, NSRect, NSSize,
    NSString,
};
use objc2_web_kit::{
    WKErrorDomain, WKNavigationDelegate, WKScriptMessage, WKScriptMessageHandler,
    WKUserContentController, WKWebView, WKWebViewConfiguration, WKWebsiteDataStore,
};
use rows::Rows;
use serde_json::Value;
use std::cell::{Cell, OnceCell, RefCell};
use std::io::{BufRead, Write};
use std::ptr::NonNull;
use std::sync::{mpsc, Arc};
use std::time::{Duration, Instant};

const NAME: &str = "Setup Your Mac";

/// The reader writes every second. Without news for this long, let go. The page
/// has as long to answer.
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

/// Setup is done, and the desktop is one click away.
const READY: NSApplicationPresentationOptions =
    NSApplicationPresentationOptions::HideDock.union(NSApplicationPresentationOptions::HideMenuBar);

/// How much of the Mac the window takes.
#[derive(Clone, Copy, Default, PartialEq)]
enum Cover {
    #[default]
    Nothing,
    /// The whole screen, for as long as setup runs.
    Held,
    /// The whole screen, until they close it.
    Ready,
}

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
    cover: Cell<Cover>,
    /// Closing the window ends the program: setup is done, or its reader gone.
    finished: Cell<bool>,
    heard: Cell<Option<Instant>>,
    /// Since when the page owes an answer.
    asked: Cell<Option<Instant>>,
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
            if self.ivars().cover.get() == Cover::Held {
                NSApplicationTerminateReply::TerminateCancel
            } else {
                NSApplicationTerminateReply::TerminateNow
            }
        }
    }

    impl App {
        /// Close and Quit. A window without a title bar has no button to press.
        #[unsafe(method(dismiss:))]
        fn dismiss(&self, sender: Option<&AnyObject>) {
            match (self.ivars().cover.get(), self.ivars().ui.get()) {
                (Cover::Ready, _) => self.leave(),
                (_, Some(ui)) => ui.window.performClose(sender),
                _ => {}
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
            broken();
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

    fn open(&self, html: &str) {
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
        // The lock returns with another style. AppKit raises an exception when
        // the full-screen style changes outside its own transition (seen when
        // setting it), and that would end this program.
        window.setCollectionBehavior(
            NSWindowCollectionBehavior::FullScreenNone
                | NSWindowCollectionBehavior::FullScreenDisallowsTiling,
        );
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
            page.loadHTMLString_baseURL(&NSString::from_str(html), None);
            page
        };
        self.ivars().asked.set(Some(Instant::now()));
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

    /// A new style takes the keyboard from the page: the focused accessibility
    /// element was then the window, and the page in a window never restyled.
    fn restyle(ui: &Window, style: NSWindowStyleMask) {
        ui.window.setStyleMask(style);
        ui.window.makeFirstResponder(Some(&ui.page));
    }

    fn cover(&self, cover: Cover) {
        let Some(ui) = self.ivars().ui.get() else {
            return;
        };
        let app = NSApplication::sharedApplication(self.mtm());
        let before = self.ivars().cover.replace(cover);
        let changed = cover != before;
        if cover == Cover::Nothing {
            if changed {
                app.setPresentationOptions(NSApplicationPresentationOptions::Default);
                ui.window.setLevel(NSNormalWindowLevel);
                Self::restyle(ui, NORMAL);
                ui.window.setTitle(&NSString::from_str(NAME));
                ui.window.setContentSize(normal_size(self.mtm()));
                ui.window.center();
                self.call();
            }
            return;
        }
        let covers = before == Cover::Nothing;
        if covers {
            app.unhide(None);
            ui.window.deminiaturize(None);
        }
        if changed {
            app.setPresentationOptions(if cover == Cover::Held { KIOSK } else { READY });
        }
        if covers {
            Self::restyle(ui, NSWindowStyleMask::Borderless);
        }
        // Above the Dock, which hides on request but shows itself again when it
        // restarts (a test Mac, 2026-12-23). Setup restarts it for its settings. But
        // never above a question, which waits for an answer that setup may need: not
        // when another application is active, nor after a click beside a panel.
        let level = if (covers || app.isActive()) && !panel_waits() {
            NSMainMenuWindowLevel
        } else {
            NSNormalWindowLevel
        };
        if ui.window.level() != level {
            ui.window.setLevel(level);
        }
        let screen = ui
            .window
            .screen()
            .or_else(|| NSScreen::mainScreen(self.mtm()));
        if let Some(screen) = screen.filter(|screen| screen.frame() != ui.window.frame()) {
            ui.window.setFrame_display(screen.frame(), true);
        }
        // An application that setup starts must not end up in front. The
        // programs that show macOS's prompts have no Dock icon.
        let behind = || {
            let front = NSWorkspace::sharedWorkspace().frontmostApplication();
            !app.isActive()
                && front.is_some_and(|front| {
                    front.activationPolicy() == NSApplicationActivationPolicy::Regular
                })
        };
        if covers || (changed || cover == Cover::Held) && behind() {
            self.show();
        }
    }

    /// The window fades into the desktop, and its exit brings back the Dock and
    /// menu bar. Asked for before the fade, they made it jump to the right (a
    /// test Mac on macOS 27, 2026-12-23).
    fn leave(&self) {
        let Some(ui) = self.ivars().ui.get() else {
            return;
        };
        ui.window.setIgnoresMouseEvents(true);
        let window = ui.window.clone();
        let fade = RcBlock::new(move |context: NonNull<NSAnimationContext>| {
            // SAFETY: AppKit calls the block with a valid context.
            unsafe { context.as_ref() }.setDuration(0.4);
            window.animator().setAlphaValue(0.0);
        });
        // The reader takes a successful exit after setup as seen.
        let gone = RcBlock::new(|| std::process::exit(0));
        NSAnimationContext::runAnimationGroup_completionHandler(&fade, Some(&gone));
    }

    /// Behind another window: one bounce when setup ends or lets go of the Mac.
    fn call(&self) {
        let app = NSApplication::sharedApplication(self.mtm());
        if !app.isActive() {
            app.requestUserAttention(NSRequestUserAttentionType::InformationalRequest);
        }
    }

    /// Nothing will say when setup is finished, so nothing may hold the Mac.
    fn lose(&self) {
        if self.ivars().finished.get() {
            return;
        }
        self.cover(Cover::Nothing);
        self.ivars().finished.set(true);
        self.run("lost()");
    }

    fn run(&self, script: &str) {
        if let Some(ui) = self.ivars().ui.get() {
            let asked = &self.ivars().asked;
            asked.set(asked.get().or(Some(Instant::now())));
            let app = self.retain();
            let answer = RcBlock::new(move |_: *mut AnyObject, error: *mut NSError| {
                if !error.is_null() {
                    broken();
                }
                app.ivars().asked.set(None);
            });
            // SAFETY: WebKit calls the block on the main thread, and nothing
            // interprets the result.
            unsafe {
                ui.page.evaluateJavaScript_completionHandler(
                    &NSString::from_str(script),
                    Some(&answer),
                );
            }
        }
    }

    /// What the page reports: it is ready, or what the person did.
    fn act(&self, message: &str) {
        match message {
            "ready" => {
                self.ivars().asked.set(None);
                self.listen();
                if !self.ivars().background {
                    self.show();
                }
            }
            // Without a reader the window lets go by itself.
            "release" => {
                let _ = writeln!(std::io::stdout(), "released");
            }
            "close" => self.leave(),
            _ => {
                if let Some(rows) = self.ivars().rows.get() {
                    rows.borrow_mut().act(message);
                    let open = rows.borrow().open();
                    self.run(&format!("show({open:?})"));
                }
            }
        }
    }

    /// Runs a closure with this object on the main thread, from any other.
    fn on_main(&self) -> impl Fn(Box<dyn FnOnce(&App) + Send>) + Send + 'static {
        let app = Arc::new(MainThreadBound::new(self.retain(), self.mtm()));
        move |act| {
            let app = app.clone();
            DispatchQueue::main().exec_async(move || {
                if let Some(mtm) = MainThreadMarker::new() {
                    act(app.get(mtm));
                }
            });
        }
    }

    fn listen(&self) {
        let on_main = self.on_main();
        std::thread::spawn(move || {
            for line in std::io::stdin().lock().lines().map_while(Result::ok) {
                on_main(Box::new(move |app| app.update(&line)));
            }
            // The reader opens another window for a new page, and a new reader
            // opens its own. Either replaces this one, once it can be seen.
            let mut seconds = 0;
            while alone() {
                std::thread::sleep(Duration::from_secs(1));
                seconds += 1;
                if seconds == 3 {
                    on_main(Box::new(App::lose));
                }
            }
            std::thread::sleep(Duration::from_secs(1));
            std::process::exit(0);
        });
    }

    fn watch(&self) {
        let on_main = self.on_main();
        std::thread::spawn(move || loop {
            std::thread::sleep(Duration::from_secs(5));
            let (answer, answered) = mpsc::channel();
            on_main(Box::new(move |app| {
                let late = |since: &Cell<Option<Instant>>| {
                    since.get().is_some_and(|since| since.elapsed() > SILENT)
                };
                if late(&app.ivars().asked) {
                    broken();
                }
                if late(&app.ivars().heard) {
                    app.lose();
                }
                let _ = answer.send(());
            }));
            if answered.recv_timeout(SILENT).is_err() {
                broken();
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
        let done = view["phase"] == "done";
        if done && !state.finished.get() && state.cover.get() == Cover::Nothing {
            self.call();
        }
        state.finished.set(done);
        self.cover(match (view["locked"] == Value::Bool(true), done) {
            (false, _) => Cover::Nothing,
            (true, false) => Cover::Held,
            (true, true) => Cover::Ready,
        });
        // Re-encoded JSON is a JavaScript literal, whatever the log contained.
        let open = rows.borrow().open();
        self.run(&format!("update({view},{open:?})"));
    }
}

/// Only the end of a window that hangs returns the Mac. The reader opens
/// another, shows it the built-in page and sends it everything again.
fn broken() -> ! {
    std::process::exit(1);
}

fn normal_size(mtm: MainThreadMarker) -> NSSize {
    let screen = NSScreen::mainScreen(mtm).map_or(800.0, |s| s.visibleFrame().size.height);
    NSSize::new(800.0, (screen - 60.0).clamp(420.0, 800.0))
}

/// Whether another program shows a window between the ordinary ones and the Dock,
/// at level 20. The questions of macOS are such panels, mostly at level 8.
fn panel_waits() -> bool {
    const ON_SCREEN_ONLY: u32 = 1;
    // SAFETY: returns an array of dictionaries that the caller owns, or null.
    let windows = unsafe { Retained::from_raw(CGWindowListCopyWindowInfo(ON_SCREEN_ONLY, 0)) };
    let number = |window: &NSDictionary<NSString>, key| {
        let value = window.objectForKey(&NSString::from_str(key))?;
        value.downcast_ref::<NSNumber>().map(NSNumber::as_f64)
    };
    windows.is_some_and(|windows| {
        windows.iter().any(|window| {
            number(&window, "kCGWindowLayer").is_some_and(|level| (1.0..20.0).contains(&level))
                // FluidVoice keeps an invisible one.
                && number(&window, "kCGWindowAlpha") != Some(0.0)
                && number(&window, "kCGWindowOwnerPID") != Some(f64::from(std::process::id()))
        })
    })
}

#[link(name = "CoreGraphics", kind = "framework")]
extern "C" {
    fn CGWindowListCopyWindowInfo(
        option: u32,
        relative: u32,
    ) -> *mut NSArray<NSDictionary<NSString>>;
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
            &[("Hide", sel!(hide:), "h"), ("Quit", sel!(dismiss:), "q")],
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
                ("Close", sel!(dismiss:), "w"),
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

/// setup-window [--background] [PAGE]
fn main() {
    // The classes are found by name, which the linker cannot see. Without this
    // one symbol, -dead_strip_dylibs (../../../../default.nix) drops WebKit.
    // SAFETY: a constant string of the framework.
    std::hint::black_box(unsafe { WKErrorDomain });
    let mtm = MainThreadMarker::new().expect("main runs on the main thread");
    let app = NSApplication::sharedApplication(mtm);
    app.setActivationPolicy(NSApplicationActivationPolicy::Regular);
    app.setMainMenu(Some(&menu(mtm)));
    // Dark like the page, also before setup has made the whole Mac dark.
    // SAFETY: a constant string of the framework.
    app.setAppearance(
        NSAppearance::appearanceNamed(unsafe { NSAppearanceNameDarkAqua }).as_deref(),
    );
    let (background, page): (Vec<_>, Vec<_>) = std::env::args_os()
        .skip(1)
        .partition(|arg| arg == "--background");
    let page = page
        .first()
        .and_then(|path| std::fs::read_to_string(path).ok());
    let delegate = App::new(!background.is_empty(), mtm);
    app.setDelegate(Some(ProtocolObject::from_ref(&*delegate)));
    delegate.open(&page::choose(page));
    delegate.watch();
    app.run();
}
