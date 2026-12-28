//! Where each item is done, and where the small window goes beside it.

use objc2::msg_send;
use objc2::rc::Retained;
use objc2_app_kit::NSRunningApplication;
use objc2_foundation::{NSArray, NSDictionary, NSNumber, NSPoint, NSRect, NSSize, NSString};
use std::path::PathBuf;
use std::process::Command;

/// Between the window and the app beside it, and the edges of the screen.
pub const GAP: f64 = 12.0;

pub const SETTINGS: &str = "com.apple.systempreferences";

/// Reveal the real app for dragging into Screen Recording, even before it has asked.
pub fn show_computer_use() {
    let Some(home) = std::env::var_os("HOME") else {
        eprintln!("Computer Use: HOME is missing");
        return;
    };
    let home = PathBuf::from(home);
    // After first launch ChatGPT has a second copy, even if an update moved
    // the one inside ChatGPT.app that the Applications link points to.
    for path in [
        "Applications/ChatGPT Computer Use.app",
        ".codex/computer-use/Codex Computer Use.app",
    ] {
        let Ok(bundle) = home.join(path).canonicalize() else {
            continue;
        };
        if Command::new("/usr/bin/open")
            .arg("-R")
            .arg(bundle)
            .status()
            .is_ok_and(|status| status.success())
        {
            return;
        }
    }
    eprintln!("Computer Use: could not reveal either copy of the helper in Finder");
}

/// The app of an item, and what `open` needs to show the right part of it. The word is
/// the last answer of its check.
pub fn place(id: &str, word: Option<&str>) -> Option<(&'static str, &'static str)> {
    Some(match id {
        // Its Computer Use page is one click further. ChatGPT 26.1218 has that page, but
        // not in the list of those that a link may open.
        "computer" if word == Some("settings") => ("com.openai.codex", "codex://settings"),
        "shottr" | "computer" => (
            SETTINGS,
            "x-apple.systempreferences:com.apple.preference.security?Privacy_ScreenCapture",
        ),
        "microphone" if word == Some("refused") => (
            SETTINGS,
            "x-apple.systempreferences:com.apple.preference.security?Privacy_Microphone",
        ),
        "microphone" => ("com.FluidApp.app", "/Applications/FluidVoice.app"),
        "raycast" => ("com.raycast.macos", "/Applications/Raycast.app"),
        "onepassword" => ("com.1password.1password", "/Applications/1Password.app"),
        "t3" | "claude" => ("com.t3tools.t3code", "/Applications/T3 Code (Beta).app"),
        "account" => (
            SETTINGS,
            "x-apple.systempreferences:com.apple.systempreferences.AppleIDSettings",
        ),
        "chrome" => ("com.google.Chrome", "/Applications/Google Chrome.app"),
        "chatgpt" => ("com.openai.codex", "/Applications/ChatGPT.app"),
        // AutoFill & Passwords is one click further. No link to it was found.
        "autofill" | "passwords" | "provider" | "cleanup" | "codes" => (
            SETTINGS,
            "x-apple.systempreferences:com.apple.systempreferences.GeneralSettings",
        ),
        _ => return None,
    })
}

/// The app's largest window on the screen. macOS counts from the top of the first
/// screen, and AppKit from its bottom.
pub fn window(app: &str, first_screen: f64) -> Option<NSRect> {
    let apps =
        NSRunningApplication::runningApplicationsWithBundleIdentifier(&NSString::from_str(app));
    let process = |app: Retained<NSRunningApplication>| {
        // SAFETY: a pid_t. The binding for it would add the libc crate.
        let process: i32 = unsafe { msg_send![&*app, processIdentifier] };
        f64::from(process)
    };
    let processes: Vec<f64> = apps.iter().map(process).collect();
    if processes.is_empty() {
        return None;
    }
    const ON_SCREEN_ONLY: u32 = 1;
    // SAFETY: returns an array of dictionaries that the caller owns, or null.
    let windows = unsafe { Retained::from_raw(CGWindowListCopyWindowInfo(ON_SCREEN_ONLY, 0)) }?;
    let number = |values: &NSDictionary<NSString>, key: &str| {
        let value = values.objectForKey(&NSString::from_str(key))?;
        value.downcast_ref::<NSNumber>().map(NSNumber::as_f64)
    };
    windows
        .iter()
        .filter(|window| {
            number(window, "kCGWindowOwnerPID").is_some_and(|owner| processes.contains(&owner))
                && number(window, "kCGWindowAlpha") != Some(0.0)
        })
        .filter_map(|window| {
            let bounds = window.objectForKey(&NSString::from_str("kCGWindowBounds"))?;
            // SAFETY: CGWindow.h documents a dictionary of numbers by name.
            let bounds: Retained<NSDictionary<NSString>> =
                unsafe { Retained::cast_unchecked(bounds) };
            let side = |key| number(&bounds, key);
            let (width, height) = (side("Width")?, side("Height")?);
            // Menu bar items and small panels are no place to work in.
            (width > 300.0 && height > 200.0).then_some(NSRect::new(
                NSPoint::new(side("X")?, first_screen - side("Y")? - height),
                NSSize::new(width, height),
            ))
        })
        .max_by(|a, b| (a.size.width * a.size.height).total_cmp(&(b.size.width * b.size.height)))
}

/// The upper left corner beside an app: on its right if there is room, else on its
/// left. If neither side has room it covers the app's left edge, since the buttons to
/// click are mostly on the right.
pub fn beside(app: NSRect, room: NSRect, width: f64) -> NSPoint {
    let right = app.origin.x + app.size.width + GAP;
    let left = (app.origin.x - GAP - width).max(room.origin.x + GAP);
    let fits = right + width + GAP <= room.origin.x + room.size.width;
    let top = app.origin.y + app.size.height - 40.0;
    NSPoint::new(
        if fits { right } else { left },
        top.min(room.origin.y + room.size.height - GAP),
    )
}

#[link(name = "CoreGraphics", kind = "framework")]
extern "C" {
    fn CGWindowListCopyWindowInfo(
        option: u32,
        relative: u32,
    ) -> *mut NSArray<NSDictionary<NSString>>;
}
