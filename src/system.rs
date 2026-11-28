//! macOS integration: frontmost app, microphone and headphone state, full
//! screen detection, haptics, notch geometry and the privacy prompts.

use std::ffi::{CStr, CString, c_void};
use std::process::Command;

use objc2::encode::{Encode, Encoding};
use objc2::runtime::AnyObject;
use objc2::{class, msg_send};
use objc2_foundation::NSRect;

use crate::settings::Strength;

// ---------- Objective-C helpers ----------

unsafe fn nsstring_to_string(s: *mut AnyObject) -> Option<String> {
    if s.is_null() {
        return None;
    }
    let p: *const std::os::raw::c_char = unsafe { msg_send![s, UTF8String] };
    if p.is_null() {
        return None;
    }
    Some(unsafe { CStr::from_ptr(p) }.to_string_lossy().into_owned())
}

unsafe fn nsstring(s: &str) -> *mut AnyObject {
    let c = CString::new(s).unwrap_or_default();
    unsafe { msg_send![class!(NSString), stringWithUTF8String: c.as_ptr()] }
}

#[derive(Clone, Debug, PartialEq, Default)]
pub struct FrontApp {
    pub bundle: String,
    pub name: String,
    pub pid: i32,
}

/// The app the user is typing into. Main thread only.
pub fn frontmost_app() -> Option<FrontApp> {
    unsafe {
        let ws: *mut AnyObject = msg_send![class!(NSWorkspace), sharedWorkspace];
        let app: *mut AnyObject = msg_send![ws, frontmostApplication];
        if app.is_null() {
            return None;
        }
        let bundle: *mut AnyObject = msg_send![app, bundleIdentifier];
        let name: *mut AnyObject = msg_send![app, localizedName];
        let pid: i32 = msg_send![app, processIdentifier];
        Some(FrontApp {
            bundle: nsstring_to_string(bundle).unwrap_or_default(),
            name: nsstring_to_string(name).unwrap_or_default(),
            pid,
        })
    }
}

/// Bundle id and display name of an .app on disk.
pub fn app_info(path: &std::path::Path) -> Option<(String, String)> {
    unsafe {
        let p = nsstring(path.to_str()?);
        let bundle: *mut AnyObject = msg_send![class!(NSBundle), bundleWithPath: p];
        if bundle.is_null() {
            return None;
        }
        let id: *mut AnyObject = msg_send![bundle, bundleIdentifier];
        let id = nsstring_to_string(id)?;
        let fm: *mut AnyObject = msg_send![class!(NSFileManager), defaultManager];
        let display: *mut AnyObject = msg_send![fm, displayNameAtPath: p];
        let name = nsstring_to_string(display)
            .map(|n| n.trim_end_matches(".app").to_string())
            .unwrap_or_else(|| id.clone());
        Some((id, name))
    }
}

// ---------- Haptics ----------

/// A tap from the Force Touch trackpad. Main thread only.
pub fn haptic(strength: Strength) {
    // NSHapticFeedbackPattern: generic 0, alignment 1, levelChange 2.
    let pattern: isize = match strength {
        Strength::Light => 1,
        Strength::Medium => 0,
        Strength::Strong => 2,
    };
    unsafe {
        let performer: *mut AnyObject = msg_send![class!(NSHapticFeedbackManager), defaultPerformer];
        if !performer.is_null() {
            // NSHapticFeedbackPerformanceTimeNow = 1
            let _: () = msg_send![performer, performFeedbackPattern: pattern, performanceTime: 1usize];
        }
    }
}

// ---------- Screen / notch ----------

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct NSEdgeInsets {
    top: f64,
    left: f64,
    bottom: f64,
    right: f64,
}

unsafe impl Encode for NSEdgeInsets {
    const ENCODING: Encoding =
        Encoding::Struct("NSEdgeInsets", &[f64::ENCODING, f64::ENCODING, f64::ENCODING, f64::ENCODING]);
}

#[derive(Clone, Copy, Debug, serde::Serialize)]
pub struct NotchGeometry {
    /// Width of the primary screen in points.
    pub screen_w: f64,
    /// Width and height of the hardware notch; zero on Macs without one.
    pub notch_w: f64,
    pub notch_h: f64,
    pub menu_bar_h: f64,
    pub has_notch: bool,
}

/// Geometry of the primary screen. Main thread only.
pub fn notch_geometry() -> NotchGeometry {
    unsafe {
        let screens: *mut AnyObject = msg_send![class!(NSScreen), screens];
        let count: usize = if screens.is_null() { 0 } else { msg_send![screens, count] };
        let fallback = NotchGeometry { screen_w: 1440.0, notch_w: 0.0, notch_h: 0.0, menu_bar_h: 24.0, has_notch: false };
        if count == 0 {
            return fallback;
        }
        let screen: *mut AnyObject = msg_send![screens, objectAtIndex: 0usize];
        let frame: NSRect = msg_send![screen, frame];
        let visible: NSRect = msg_send![screen, visibleFrame];
        let menu_bar_h = (frame.size.height - (visible.origin.y - frame.origin.y) - visible.size.height).max(24.0);
        let responds: bool = msg_send![screen, respondsToSelector: objc2::sel!(safeAreaInsets)];
        if !responds {
            return NotchGeometry { screen_w: frame.size.width, menu_bar_h, ..fallback };
        }
        let insets: NSEdgeInsets = msg_send![screen, safeAreaInsets];
        if insets.top <= 0.0 {
            return NotchGeometry { screen_w: frame.size.width, menu_bar_h, ..fallback };
        }
        let left: NSRect = msg_send![screen, auxiliaryTopLeftArea];
        let right: NSRect = msg_send![screen, auxiliaryTopRightArea];
        let notch_w = (frame.size.width - left.size.width - right.size.width).max(120.0);
        NotchGeometry { screen_w: frame.size.width, notch_w, notch_h: insets.top, menu_bar_h, has_notch: true }
    }
}

/// Show an overlay without making it the key window or activating Clanker.
/// Main thread only.
pub fn show_without_focus(ns_window: *mut c_void) {
    if ns_window.is_null() {
        return;
    }
    unsafe {
        let _: () = msg_send![ns_window as *mut AnyObject, orderFrontRegardless];
    }
}

/// isVisible / isOnActiveSpace / occlusion, for the diagnostic log.
pub fn window_debug(ns_window: *mut c_void) -> String {
    if ns_window.is_null() {
        return "no window".into();
    }
    unsafe {
        let w = ns_window as *mut AnyObject;
        let visible: bool = msg_send![w, isVisible];
        let active: bool = msg_send![w, isOnActiveSpace];
        let occlusion: usize = msg_send![w, occlusionState];
        let level: isize = msg_send![w, level];
        let behavior: usize = msg_send![w, collectionBehavior];
        format!("isVisible={visible} onActiveSpace={active} occlusion={occlusion:#x} level={level} behavior={behavior:#x}")
    }
}

/// Put a tao window above the menu bar and on every Space, including
/// full-screen ones. Main thread only.
pub fn make_overlay(ns_window: *mut c_void, level: isize) {
    if ns_window.is_null() {
        return;
    }
    unsafe {
        let w = ns_window as *mut AnyObject;
        let _: () = msg_send![w, setLevel: level];
        // canJoinAllSpaces | stationary | ignoresCycle | fullScreenAuxiliary
        let behavior: usize = (1 << 0) | (1 << 4) | (1 << 6) | (1 << 8);
        let _: () = msg_send![w, setCollectionBehavior: behavior];
        let _: () = msg_send![w, setHasShadow: false];
        // Clicking the notch or mini keyboard must not pull focus from the
        // app being typed in. AppKit's private switch for non-activating
        // windows; skipped if a future macOS removes it.
        let sel = objc2::sel!(_setPreventsActivation:);
        let responds: bool = msg_send![w, respondsToSelector: sel];
        if responds {
            let _: () = msg_send![w, _setPreventsActivation: true];
        }
    }
}

/// Is the frontmost app showing a window that covers a whole display?
/// `notch_h`: height of the camera housing on the main display (0 if none).
pub fn frontmost_is_fullscreen(pid: i32, notch_h: f64) -> bool {
    use core_foundation::array::CFArray;
    use core_foundation::base::{CFType, TCFType};
    use core_foundation::dictionary::CFDictionary;
    use core_foundation::number::CFNumber;
    use core_foundation::string::CFString;
    use core_graphics::display::CGDisplay;
    use core_graphics::window::{
        copy_window_info, kCGNullWindowID, kCGWindowListExcludeDesktopElements, kCGWindowListOptionOnScreenOnly,
    };

    let Some(list) = copy_window_info(
        kCGWindowListOptionOnScreenOnly | kCGWindowListExcludeDesktopElements,
        kCGNullWindowID,
    ) else {
        return false;
    };
    let list: CFArray<CFType> = unsafe { CFArray::wrap_under_get_rule(list.as_concrete_TypeRef()) };
    let main = CGDisplay::main().id;
    let displays: Vec<(f64, f64, f64, f64, bool)> = CGDisplay::active_displays()
        .unwrap_or_default()
        .into_iter()
        .map(|d| {
            let b = CGDisplay::new(d).bounds();
            (b.origin.x, b.origin.y, b.size.width, b.size.height, d == main)
        })
        .collect();
    let num = |d: &CFDictionary<CFString, CFType>, k: &str| -> Option<f64> {
        d.find(CFString::new(k)).and_then(|v| v.downcast::<CFNumber>()).and_then(|n| n.to_f64())
    };
    for item in list.iter() {
        let Some(dict) = item.downcast::<CFDictionary>() else { continue };
        let dict: CFDictionary<CFString, CFType> = unsafe { CFDictionary::wrap_under_get_rule(dict.as_concrete_TypeRef()) };
        if num(&dict, "kCGWindowOwnerPID").map(|p| p as i32) != Some(pid) {
            continue;
        }
        if num(&dict, "kCGWindowLayer") != Some(0.0) {
            continue;
        }
        let Some(bounds) = dict.find(CFString::new("kCGWindowBounds")).and_then(|b| b.downcast::<CFDictionary>()) else {
            continue;
        };
        let bounds: CFDictionary<CFString, CFType> =
            unsafe { CFDictionary::wrap_under_get_rule(bounds.as_concrete_TypeRef()) };
        let (x, y) = (num(&bounds, "X").unwrap_or(-1.0), num(&bounds, "Y").unwrap_or(-1.0));
        let (w, h) = (num(&bounds, "Width").unwrap_or(0.0), num(&bounds, "Height").unwrap_or(0.0));
        let near = |a: f64, b: f64| (a - b).abs() < 1.5;
        // A full-screen window fills its display exactly. On a notched main
        // display it starts just below the camera housing instead.
        let full = displays.iter().any(|&(dx, dy, dw, dh, is_main)| {
            near(x, dx) && near(w, dw)
                && ((near(y, dy) && near(h, dh)) || (is_main && notch_h > 0.0 && near(y, dy + notch_h) && near(h, dh - notch_h)))
        });
        if full {
            return true;
        }
    }
    false
}

// ---------- CoreAudio: calls and headphones ----------

#[repr(C)]
struct PropertyAddress {
    selector: u32,
    scope: u32,
    element: u32,
}

#[link(name = "CoreAudio", kind = "framework")]
unsafe extern "C" {
    fn AudioObjectGetPropertyData(
        id: u32,
        address: *const PropertyAddress,
        qualifier_size: u32,
        qualifier: *const c_void,
        size: *mut u32,
        data: *mut c_void,
    ) -> i32;
}

const fn fourcc(s: &[u8; 4]) -> u32 {
    ((s[0] as u32) << 24) | ((s[1] as u32) << 16) | ((s[2] as u32) << 8) | s[3] as u32
}

fn get_u32(object: u32, selector: &[u8; 4], scope: &[u8; 4]) -> Option<u32> {
    let addr = PropertyAddress { selector: fourcc(selector), scope: fourcc(scope), element: 0 };
    let mut value: u32 = 0;
    let mut size = std::mem::size_of::<u32>() as u32;
    let status = unsafe {
        AudioObjectGetPropertyData(object, &addr, 0, std::ptr::null(), &mut size, &mut value as *mut u32 as *mut c_void)
    };
    (status == 0).then_some(value)
}

const SYSTEM_OBJECT: u32 = 1;

pub fn default_output_device() -> u32 {
    get_u32(SYSTEM_OBJECT, b"dOut", b"glob").unwrap_or(0)
}

/// "In a call" means another app is using the microphone.
pub fn microphone_in_use() -> bool {
    let Some(input) = get_u32(SYSTEM_OBJECT, b"dIn ", b"glob").filter(|d| *d != 0) else { return false };
    get_u32(input, b"gone", b"glob").unwrap_or(0) != 0
}

/// Wired headphones, or a Bluetooth / USB headset as the current output.
pub fn headphones_connected() -> bool {
    let out = default_output_device();
    if out == 0 {
        return false;
    }
    if get_u32(out, b"ssrc", b"outp") == Some(fourcc(b"hdpn")) {
        return true;
    }
    matches!(get_u32(out, b"tran", b"glob"), Some(t) if t == fourcc(b"blue") || t == fourcc(b"blea") || t == fourcc(b"usb "))
}

// ---------- Privacy and system settings ----------

#[link(name = "ApplicationServices", kind = "framework")]
unsafe extern "C" {
    fn CGPreflightListenEventAccess() -> bool;
    fn CGRequestListenEventAccess() -> bool;
}

pub fn has_input_monitoring() -> bool {
    unsafe { CGPreflightListenEventAccess() }
}

pub fn request_input_monitoring() {
    unsafe {
        CGRequestListenEventAccess();
    }
    let _ = Command::new("open")
        .arg("x-apple.systempreferences:com.apple.preference.security?Privacy_ListenEvent")
        .spawn();
}

fn osascript(script: &str) -> bool {
    Command::new("osascript").args(["-e", script]).status().map(|s| s.success()).unwrap_or(false)
}

/// Uses macOS's own menu bar auto-hide; macOS asks once for permission.
pub fn set_mac_menu_bar_hidden(hidden: bool) -> bool {
    osascript(&format!(
        "tell application \"System Events\" to set autohide menu bar of dock preferences to {hidden}"
    ))
}

pub fn app_bundle_path() -> Option<String> {
    let exe = std::env::current_exe().ok()?;
    exe.ancestors()
        .find(|p| p.extension().is_some_and(|e| e == "app"))
        .map(|p| p.display().to_string())
}

/// Open at login through a per-user LaunchAgent, started with `--login` so
/// the app stays quiet in the menu bar instead of opening its window.
pub fn set_open_at_login(enabled: bool) -> bool {
    let Some(home) = dirs::home_dir() else { return false };
    let plist = home.join("Library/LaunchAgents/com.clanker.app.login.plist");
    if !enabled {
        return std::fs::remove_file(&plist).is_ok() || !plist.exists();
    }
    let Ok(exe) = std::env::current_exe() else { return false };
    let body = format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>Label</key><string>com.clanker.app.login</string>
  <key>ProgramArguments</key><array><string>{}</string><string>--login</string></array>
  <key>RunAtLoad</key><true/>
  <key>ProcessType</key><string>Interactive</string>
</dict>
</plist>
"#,
        exe.display()
    );
    let _ = std::fs::create_dir_all(plist.parent().unwrap());
    std::fs::write(&plist, body).is_ok()
}

/// Show or hide the Dock icon (regular vs accessory app). Returns true if
/// it changed. Main thread only.
pub fn set_dock_icon(show: bool) -> bool {
    unsafe {
        let app: *mut AnyObject = msg_send![class!(NSApplication), sharedApplication];
        let current: isize = msg_send![app, activationPolicy];
        // NSApplicationActivationPolicyRegular = 0, Accessory = 1
        let want: isize = if show { 0 } else { 1 };
        if current == want {
            return false;
        }
        let _: bool = msg_send![app, setActivationPolicy: want];
        true
    }
}

/// Bring Clanker's windows to the front, even when it is only in the menu bar.
/// Main thread only.
pub fn activate() {
    unsafe {
        let app: *mut AnyObject = msg_send![class!(NSApplication), sharedApplication];
        let _: () = msg_send![app, activateIgnoringOtherApps: true];
    }
}

/// Bottom of the usable area of the primary screen, in top-left coordinates
/// (above the Dock). Main thread only.
pub fn visible_bottom() -> f64 {
    unsafe {
        let screens: *mut AnyObject = msg_send![class!(NSScreen), screens];
        let count: usize = if screens.is_null() { 0 } else { msg_send![screens, count] };
        if count == 0 {
            return 900.0;
        }
        let screen: *mut AnyObject = msg_send![screens, objectAtIndex: 0usize];
        let frame: NSRect = msg_send![screen, frame];
        let visible: NSRect = msg_send![screen, visibleFrame];
        frame.size.height - (visible.origin.y - frame.origin.y)
    }
}
