//! Global, listen-only event tap. macOS only allows it once the user turns
//! Clanker on under Privacy & Security, Input Monitoring. Password fields
//! are hidden from it by macOS (secure input).

use std::ffi::c_void;
use std::sync::Arc;
use std::sync::atomic::{AtomicPtr, Ordering};

use core_foundation::base::TCFType;
use core_foundation::runloop::{CFRunLoop, kCFRunLoopCommonModes};
use core_graphics::event::{
    CGEventTap, CGEventTapLocation, CGEventTapOptions, CGEventTapPlacement, CGEventType, CallbackResult, EventField,
};

use crate::core::{Core, KeyEventKind};

static TAP_PORT: AtomicPtr<c_void> = AtomicPtr::new(std::ptr::null_mut());

#[link(name = "ApplicationServices", kind = "framework")]
unsafe extern "C" {
    fn CGEventTapEnable(tap: *mut c_void, enable: bool);
}

/// Start listening on a background thread. Returns false if macOS refused
/// (Input Monitoring not granted yet).
pub fn start(core: Arc<Core>) -> bool {
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::Builder::new()
        .name("clanker-input".into())
        .spawn(move || {
            let events = vec![
                CGEventType::KeyDown,
                CGEventType::KeyUp,
                CGEventType::FlagsChanged,
                CGEventType::LeftMouseDown,
                CGEventType::LeftMouseUp,
                CGEventType::RightMouseDown,
                CGEventType::RightMouseUp,
                CGEventType::OtherMouseDown,
                CGEventType::OtherMouseUp,
                CGEventType::ScrollWheel,
                CGEventType::MouseMoved,
                CGEventType::LeftMouseDragged,
                CGEventType::RightMouseDragged,
            ];
            let tap = CGEventTap::new(
                CGEventTapLocation::Session,
                CGEventTapPlacement::TailAppendEventTap,
                CGEventTapOptions::ListenOnly,
                events,
                move |_proxy, etype, event| {
                    handle(&core, etype, event);
                    CallbackResult::Keep
                },
            );
            let Ok(tap) = tap else {
                let _ = tx.send(false);
                return;
            };
            TAP_PORT.store(tap.mach_port().as_concrete_TypeRef() as *mut c_void, Ordering::SeqCst);
            let Ok(source) = tap.mach_port().create_runloop_source(0) else {
                let _ = tx.send(false);
                return;
            };
            CFRunLoop::get_current().add_source(&source, unsafe { kCFRunLoopCommonModes });
            tap.enable();
            let _ = tx.send(true);
            CFRunLoop::run_current();
        })
        .expect("spawn input thread");
    rx.recv().unwrap_or(false)
}

fn handle(core: &Core, etype: CGEventType, event: &core_graphics::event::CGEvent) {
    let loc = event.location();
    match etype {
        CGEventType::TapDisabledByTimeout | CGEventType::TapDisabledByUserInput => {
            // macOS switches slow taps off; turn it straight back on.
            let port = TAP_PORT.load(Ordering::SeqCst);
            if !port.is_null() {
                unsafe { CGEventTapEnable(port, true) };
            }
        }
        CGEventType::KeyDown | CGEventType::KeyUp | CGEventType::FlagsChanged => {
            let keycode = event.get_integer_value_field(EventField::KEYBOARD_EVENT_KEYCODE) as u16;
            let flags = event.get_flags().bits();
            let kind = match etype {
                CGEventType::KeyDown => KeyEventKind::Down {
                    repeat: event.get_integer_value_field(EventField::KEYBOARD_EVENT_AUTOREPEAT) != 0,
                },
                CGEventType::KeyUp => KeyEventKind::Up,
                _ => KeyEventKind::Flags,
            };
            core.on_key(keycode, kind, flags);
        }
        CGEventType::LeftMouseDown => core.on_mouse(0, true, loc.x, loc.y),
        CGEventType::LeftMouseUp => core.on_mouse(0, false, loc.x, loc.y),
        CGEventType::RightMouseDown => core.on_mouse(1, true, loc.x, loc.y),
        CGEventType::RightMouseUp => core.on_mouse(1, false, loc.x, loc.y),
        CGEventType::OtherMouseDown => core.on_mouse(2, true, loc.x, loc.y),
        CGEventType::OtherMouseUp => core.on_mouse(2, false, loc.x, loc.y),
        CGEventType::ScrollWheel => {
            let continuous = event.get_integer_value_field(EventField::SCROLL_WHEEL_EVENT_IS_CONTINUOUS) != 0;
            let delta = if continuous {
                event.get_double_value_field(EventField::SCROLL_WHEEL_EVENT_POINT_DELTA_AXIS_1)
            } else {
                event.get_integer_value_field(EventField::SCROLL_WHEEL_EVENT_DELTA_AXIS_1) as f64
            };
            core.on_scroll(delta, continuous);
        }
        CGEventType::MouseMoved | CGEventType::LeftMouseDragged | CGEventType::RightMouseDragged => {
            core.on_mouse_move(loc.x, loc.y)
        }
        _ => {}
    }
}
