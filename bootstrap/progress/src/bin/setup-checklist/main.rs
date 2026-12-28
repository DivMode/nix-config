//! What is left to do on a new Mac, in a small window beside the apps. It is open
//! while a file is there, which the login job makes once the setup window is gone
//! (modules/home/login-apps.nix). So it comes back after a restart, until everything is
//! done or the person closes it.
//!
//! It shows ../setup-window/page.html in its small view, and tells it how far each
//! item is (checks.rs). A click on an item opens the place where it is done, and the
//! window goes beside it with the steps (places.rs). It is a program of its own because the checks need a
//! permission that the setup window does not have, and because a change here then
//! reaches a new Mac with the configuration, without a new bootstrap package.
//!
//! It can hold nothing up: it never takes the keyboard, and it ends by itself if the
//! page does not come up.

mod checks;
mod places;

use block2::RcBlock;
use dispatch2::{DispatchQueue, MainThreadBound};
use objc2::rc::Retained;
use objc2::runtime::ProtocolObject;
use objc2::{define_class, msg_send, DefinedClass, MainThreadMarker, MainThreadOnly, Message};
use objc2_app_kit::{
    NSAnimatablePropertyContainer, NSAnimationContext, NSAppearance, NSAppearanceNameDarkAqua,
    NSApplication, NSApplicationActivationPolicy, NSBackingStoreType, NSColor, NSEvent,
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
use places::GAP;
use std::cell::{Cell, OnceCell, RefCell};
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::process::Command;
use std::ptr::NonNull;
use std::sync::Arc;
use std::time::{Duration, Instant};

const PAGE: &str = include_str!("../setup-window/page.html");
const WIDTH: f64 = 320.0;
const MOVE: Duration = Duration::from_millis(250);
/// The login job opens these by itself, one when the one before is done
/// (askPermissions in modules/home/new-mac.nix). Their steps then come by themselves.
const OPENING: [&str; 3] = ["shottr", "microphone", "raycast"];

/// Where the program has put the window.
#[derive(Clone, Copy)]
struct Goal {
    /// The upper left corner that it asked for.
    corner: NSPoint,
    /// What came of it, on the screen as a whole.
    frame: NSRect,
    since: Instant,
}

struct Window {
    panel: Retained<NSPanel>,
    page: Retained<Page>,
}

#[derive(Default)]
struct State {
    ui: OnceCell<Window>,
    /// What the page was told, for a page that has to load again.
    told: RefCell<BTreeMap<&'static str, &'static str>>,
    checking: Cell<bool>,
    shown: Cell<bool>,
    lost: Cell<u32>,
    /// The item whose steps it shows.
    guided: RefCell<Option<String>>,
    /// The first item that is not done.
    next: RefCell<String>,
    /// Which steps have come by themselves. Who goes back to the list stays there.
    offered: RefCell<Vec<&'static str>>,
    height: Cell<f64>,
    goal: Cell<Option<Goal>>,
    /// The person has put the window somewhere else.
    moved: Cell<bool>,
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

define_class!(
    // SAFETY: WKWebView can be subclassed, and this has no Drop.
    #[unsafe(super(WKWebView))]
    #[thread_kind = MainThreadOnly]
    struct Page;

    impl Page {
        /// Otherwise the first click in a window that is not active does nothing else
        /// than to choose the window.
        #[unsafe(method(acceptsFirstMouse:))]
        fn first_click(&self, _: Option<&NSEvent>) -> bool {
            true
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
            let page: Retained<Page> = msg_send![
                super(Page::alloc(mtm).set_ivars(())),
                initWithFrame: frame,
                configuration: &*settings,
            ];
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
                *self.ivars().guided.borrow_mut() = None;
                self.run("beside()");
                for (id, word) in self.ivars().told.borrow().iter() {
                    self.tell(id, word);
                }
                if !self.ivars().checking.replace(true) {
                    self.check();
                }
            }
            "close" => self.leave(),
            "list" => *self.ivars().guided.borrow_mut() = None,
            _ => match message.split_once(' ') {
                Some(("height", height)) => {
                    if let Ok(height) = height.parse() {
                        self.ivars().height.set(height);
                        self.fit(self.corner());
                    }
                }
                Some(("next", id)) => *self.ivars().next.borrow_mut() = id.into(),
                Some(("guide", id)) => {
                    let opening = OPENING.iter().find(|opening| **opening == id);
                    self.ivars().offered.borrow_mut().extend(opening);
                    *self.ivars().guided.borrow_mut() = Some(id.into());
                    self.ivars().moved.set(false);
                    self.follow();
                }
                Some(("open", id)) => {
                    if let Some((app, place)) = self.place(id) {
                        let helper = id == "computer" && app == places::SETTINGS;
                        std::thread::spawn(move || {
                            if helper {
                                places::show_computer_use();
                            }
                            Command::new("/usr/bin/open").arg(place).status()
                        });
                    }
                }
                _ => {}
            },
        }
    }

    fn check(&self) {
        let app = Arc::new(MainThreadBound::new(self.retain(), self.mtm()));
        let watch = app.clone();
        checks::start(move |id, word| {
            // For an agent who looks into a tick that does not come.
            eprintln!("{id}: {word}");
            on_main(&app, move |app| {
                app.ivars().told.borrow_mut().insert(id, word);
                app.tell(id, word);
            });
        });
        std::thread::spawn(move || loop {
            std::thread::sleep(Duration::from_millis(400));
            on_main(&watch, App::follow);
        });
    }

    fn place(&self, id: &str) -> Option<(&'static str, &'static str)> {
        places::place(id, self.ivars().told.borrow().get(id).copied())
    }

    /// The window of the app where an item is done.
    fn app_of(&self, id: &str) -> Option<NSRect> {
        let first = NSScreen::screens(self.mtm())
            .firstObject()?
            .frame()
            .size
            .height;
        places::window(self.place(id)?.0, first)
    }

    /// Keeps the steps beside their app, also when that one opens late or moves.
    fn follow(&self) {
        let state = self.ivars();
        if !state.shown.get() {
            return;
        }
        let Some(id) = state.guided.borrow().clone() else {
            let next = OPENING.iter().find(|id| **id == *state.next.borrow());
            if let Some(id) = next.filter(|id| !state.offered.borrow().contains(id)) {
                if self.app_of(id).is_some() {
                    self.run(&format!("guide({id:?})"));
                }
            }
            return;
        };
        let now = self.corner();
        // Nobody wants a window back that they have just put away, or one that goes
        // elsewhere to show its last tick.
        if state.moved.get() || state.told.borrow().get(&*id) == Some(&"done") {
            return;
        }
        let Some(app) = self.app_of(&id) else {
            return;
        };
        let middle = NSPoint::new(
            app.origin.x + app.size.width / 2.0,
            app.origin.y + app.size.height / 2.0,
        );
        let Some(screen) = self.screen_at(middle) else {
            return;
        };
        let corner = places::beside(app, screen.visibleFrame(), WIDTH);
        if now != Some(corner) {
            self.fit(Some(corner));
        }
    }

    fn screen_at(&self, point: NSPoint) -> Option<Retained<NSScreen>> {
        NSScreen::screens(self.mtm()).iter().find(|screen| {
            let (from, size) = (screen.frame().origin, screen.frame().size);
            (from.x..from.x + size.width).contains(&point.x)
                && (from.y..=from.y + size.height).contains(&point.y)
        })
    }

    /// The upper left corner, where the program or the person has put it.
    fn corner(&self) -> Option<NSPoint> {
        let goal = self.ivars().goal.get()?;
        let now = self.ivars().ui.get()?.panel.frame();
        // macOS rounds to whole points, and an own move takes its time.
        let away = |now: f64, goal: f64| (now - goal).abs() > 2.0;
        if goal.since.elapsed() < MOVE * 2
            || !(away(now.origin.x, goal.frame.origin.x) || away(now.origin.y, goal.frame.origin.y))
        {
            return Some(goal.corner);
        }
        self.ivars().moved.set(true);
        Some(NSPoint::new(now.origin.x, now.origin.y + now.size.height))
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

    /// As tall as the page, with its upper left corner there. It first comes in the
    /// middle of the left edge.
    fn fit(&self, corner: Option<NSPoint>) {
        let state = self.ivars();
        let Some(ui) = state.ui.get() else {
            return;
        };
        let screen = corner
            .and_then(|corner| self.screen_at(corner))
            .or_else(|| NSScreen::mainScreen(self.mtm()));
        let Some(room) = screen.map(|screen| screen.visibleFrame()) else {
            return;
        };
        let height = state.height.get().min(room.size.height - 2.0 * GAP);
        let corner = corner.unwrap_or(NSPoint::new(
            room.origin.x + GAP,
            room.origin.y + (room.size.height + height) / 2.0,
        ));
        let bottom = (corner.y - height).max(room.origin.y + GAP);
        let frame = NSRect::new(NSPoint::new(corner.x, bottom), NSSize::new(WIDTH, height));
        state.goal.set(Some(Goal {
            corner,
            frame,
            since: Instant::now(),
        }));
        if state.shown.replace(true) {
            let panel = ui.panel.clone();
            let slide = RcBlock::new(move |context: NonNull<NSAnimationContext>| {
                // SAFETY: AppKit calls the block with a valid context.
                unsafe { context.as_ref() }.setDuration(MOVE.as_secs_f64());
                panel.animator().setFrame_display(frame, true);
            });
            NSAnimationContext::runAnimationGroup_completionHandler(&slide, None);
        } else {
            ui.panel.setFrame_display(frame, true);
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

fn on_main(app: &Arc<MainThreadBound<Retained<App>>>, act: impl FnOnce(&App) + Send + 'static) {
    let app = app.clone();
    DispatchQueue::main().exec_async(move || {
        if let Some(mtm) = MainThreadMarker::new() {
            act(app.get(mtm));
        }
    });
}

fn load(page: &WKWebView) {
    // SAFETY: the page is this program's own.
    unsafe { page.loadHTMLString_baseURL(&NSString::from_str(PAGE), None) };
}

/// The file that keeps it open.
fn wanted() -> Option<PathBuf> {
    std::env::args_os().nth(1).map(PathBuf::from)
}

/// For good, unlike the end of the session.
fn end() -> ! {
    if let Some(file) = wanted() {
        let _ = std::fs::remove_file(file);
    }
    checks::stop();
    std::process::exit(0);
}

/// setup-checklist FILE
fn main() {
    if !wanted().is_some_and(|file| file.exists()) {
        return;
    }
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
        on_main(&seen, |app| {
            if !app.ivars().shown.get() {
                end();
            }
        });
    });
    app.run();
}
