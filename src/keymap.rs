//! Physical key layout, taken from the original: every key has a web-style
//! code, a label, a width in key units and a class (letter, wide, modifier).
//! Position drives spatial pan; the code drives each key's fixed pitch.

use std::collections::HashMap;
use std::sync::OnceLock;

use crate::audio::bank::KeyClass;

#[derive(Clone, Copy, Debug)]
pub struct KeyInfo {
    pub code: &'static str,
    pub label: &'static str,
    pub class: KeyClass,
    /// Left edge in key units (rows are 15 units wide).
    pub x: f32,
    pub w: f32,
}

impl KeyInfo {
    /// -1 (far left) .. +1 (far right)
    pub fn pan(&self) -> f32 {
        (self.x + self.w / 2.0) / 15.0 * 2.0 - 1.0
    }

    /// Fixed per-key pitch, identical to the original hash.
    pub fn voice(&self) -> f32 {
        let mut t: u32 = 7;
        for c in self.code.chars() {
            t = (31 * t + c as u32) % 1009;
        }
        1.0 + (t as f32 / 1009.0 - 0.5) * 0.06
    }
}

type Row = &'static [(&'static str, &'static str, f32, KeyClass)];
use KeyClass::{Key as K, Mod as M, Wide as W};

const ROWS: [Row; 6] = [
    &[
        ("Escape", "esc", 1.0, M), ("F1", "F1", 1.0, M), ("F2", "F2", 1.0, M), ("F3", "F3", 1.0, M),
        ("F4", "F4", 1.0, M), ("F5", "F5", 1.0, M), ("F6", "F6", 1.0, M), ("F7", "F7", 1.0, M),
        ("F8", "F8", 1.0, M), ("F9", "F9", 1.0, M), ("F10", "F10", 1.0, M), ("F11", "F11", 1.0, M),
        ("F12", "F12", 1.0, M), ("Delete", "del", 2.0, M),
    ],
    &[
        ("Backquote", "`", 1.0, K), ("Digit1", "1", 1.0, K), ("Digit2", "2", 1.0, K), ("Digit3", "3", 1.0, K),
        ("Digit4", "4", 1.0, K), ("Digit5", "5", 1.0, K), ("Digit6", "6", 1.0, K), ("Digit7", "7", 1.0, K),
        ("Digit8", "8", 1.0, K), ("Digit9", "9", 1.0, K), ("Digit0", "0", 1.0, K), ("Minus", "-", 1.0, K),
        ("Equal", "=", 1.0, K), ("Backspace", "delete", 2.0, M),
    ],
    &[
        ("Tab", "tab", 1.5, M), ("KeyQ", "Q", 1.0, K), ("KeyW", "W", 1.0, K), ("KeyE", "E", 1.0, K),
        ("KeyR", "R", 1.0, K), ("KeyT", "T", 1.0, K), ("KeyY", "Y", 1.0, K), ("KeyU", "U", 1.0, K),
        ("KeyI", "I", 1.0, K), ("KeyO", "O", 1.0, K), ("KeyP", "P", 1.0, K), ("BracketLeft", "[", 1.0, K),
        ("BracketRight", "]", 1.0, K), ("Backslash", "\\", 1.5, K),
    ],
    &[
        ("CapsLock", "caps", 1.75, M), ("KeyA", "A", 1.0, K), ("KeyS", "S", 1.0, K), ("KeyD", "D", 1.0, K),
        ("KeyF", "F", 1.0, K), ("KeyG", "G", 1.0, K), ("KeyH", "H", 1.0, K), ("KeyJ", "J", 1.0, K),
        ("KeyK", "K", 1.0, K), ("KeyL", "L", 1.0, K), ("Semicolon", ";", 1.0, K), ("Quote", "'", 1.0, K),
        ("Enter", "return", 2.25, M),
    ],
    &[
        ("ShiftLeft", "shift", 2.25, M), ("KeyZ", "Z", 1.0, K), ("KeyX", "X", 1.0, K), ("KeyC", "C", 1.0, K),
        ("KeyV", "V", 1.0, K), ("KeyB", "B", 1.0, K), ("KeyN", "N", 1.0, K), ("KeyM", "M", 1.0, K),
        ("Comma", ",", 1.0, K), ("Period", ".", 1.0, K), ("Slash", "/", 1.0, K), ("ShiftRight", "shift", 1.75, M),
        ("ArrowUp", "↑", 1.0, M),
    ],
    &[
        ("Fn", "fn", 1.0, M), ("ControlLeft", "⌃", 1.0, M), ("AltLeft", "⌥", 1.0, M), ("MetaLeft", "⌘", 1.25, M),
        ("Space", "", 5.75, W), ("MetaRight", "⌘", 1.25, M), ("AltRight", "⌥", 0.75, M),
        ("ArrowLeft", "←", 1.0, M), ("ArrowDown", "↓", 1.0, M), ("ArrowRight", "→", 1.0, M),
    ],
];

/// macOS virtual key code -> web code.
const MAC_CODES: &[(u16, &str)] = &[
    (0, "KeyA"), (1, "KeyS"), (2, "KeyD"), (3, "KeyF"), (4, "KeyH"), (5, "KeyG"), (6, "KeyZ"), (7, "KeyX"),
    (8, "KeyC"), (9, "KeyV"), (10, "Backquote"), (11, "KeyB"), (12, "KeyQ"), (13, "KeyW"), (14, "KeyE"),
    (15, "KeyR"), (16, "KeyY"), (17, "KeyT"), (18, "Digit1"), (19, "Digit2"), (20, "Digit3"), (21, "Digit4"),
    (22, "Digit6"), (23, "Digit5"), (24, "Equal"), (25, "Digit9"), (26, "Digit7"), (27, "Minus"),
    (28, "Digit8"), (29, "Digit0"), (30, "BracketRight"), (31, "KeyO"), (32, "KeyU"), (33, "BracketLeft"),
    (34, "KeyI"), (35, "KeyP"), (36, "Enter"), (37, "KeyL"), (38, "KeyJ"), (39, "Quote"), (40, "KeyK"),
    (41, "Semicolon"), (42, "Backslash"), (43, "Comma"), (44, "Slash"), (45, "KeyN"), (46, "KeyM"),
    (47, "Period"), (48, "Tab"), (49, "Space"), (50, "Backquote"), (51, "Backspace"), (53, "Escape"),
    (54, "MetaRight"), (55, "MetaLeft"), (56, "ShiftLeft"), (57, "CapsLock"), (58, "AltLeft"),
    (59, "ControlLeft"), (60, "ShiftRight"), (61, "AltRight"), (62, "ControlLeft"), (63, "Fn"),
    (122, "F1"), (120, "F2"), (99, "F3"), (118, "F4"), (96, "F5"), (97, "F6"), (98, "F7"), (100, "F8"),
    (101, "F9"), (109, "F10"), (103, "F11"), (111, "F12"), (117, "Delete"), (123, "ArrowLeft"),
    (124, "ArrowRight"), (125, "ArrowDown"), (126, "ArrowUp"), (76, "Enter"), (114, "Delete"),
    (115, "Delete"), (119, "Delete"), (116, "Delete"), (121, "Delete"),
    // Keypad keys share the nearest main-block sound.
    (65, "Period"), (67, "Digit8"), (69, "Equal"), (75, "Slash"), (78, "Minus"), (81, "Equal"),
    (82, "Digit0"), (83, "Digit1"), (84, "Digit2"), (85, "Digit3"), (86, "Digit4"), (87, "Digit5"),
    (88, "Digit6"), (89, "Digit7"), (91, "Digit8"), (92, "Digit9"), (71, "Delete"),
];

pub const KEYCODE_K: u16 = 40;
pub const KEYCODE_LEFT: u16 = 123;
pub const KEYCODE_RIGHT: u16 = 124;
pub const KEYCODE_DOWN: u16 = 125;
pub const KEYCODE_UP: u16 = 126;

/// Modifier keys report press and release through FlagsChanged.
pub fn modifier_flag_mask(keycode: u16) -> Option<u64> {
    Some(match keycode {
        56 | 60 => 0x0002_0000, // shift
        59 | 62 => 0x0004_0000, // control
        58 | 61 => 0x0008_0000, // option
        55 | 54 => 0x0010_0000, // command
        57 => 0x0001_0000,      // caps lock
        63 => 0x0080_0000,      // fn
        _ => return None,
    })
}

fn by_code() -> &'static HashMap<&'static str, KeyInfo> {
    static MAP: OnceLock<HashMap<&'static str, KeyInfo>> = OnceLock::new();
    MAP.get_or_init(|| {
        let mut m = HashMap::new();
        for keys in ROWS.iter() {
            let mut x = 0.0;
            for &(code, label, w, class) in keys.iter() {
                m.insert(code, KeyInfo { code, label, class, x, w });
                x += w;
            }
        }
        m
    })
}

pub fn info_for_keycode(keycode: u16) -> KeyInfo {
    let code = MAC_CODES.iter().find(|(k, _)| *k == keycode).map(|(_, c)| *c);
    code.and_then(|c| by_code().get(c).copied()).unwrap_or(KeyInfo {
        code: "Unknown",
        label: "",
        class: KeyClass::Key,
        x: 7.0,
        w: 1.0,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn layout_positions_match_original() {
        let a = info_for_keycode(0);
        assert_eq!(a.code, "KeyA");
        assert!((a.x - 1.75).abs() < 1e-6);
        let space = info_for_keycode(49);
        assert_eq!(space.class, KeyClass::Wide);
        assert!(info_for_keycode(53).pan() < -0.9);
        assert!(info_for_keycode(124).pan() > 0.85);
    }

    #[test]
    fn voice_is_stable_and_small() {
        let v = info_for_keycode(0).voice();
        assert_eq!(v, info_for_keycode(0).voice());
        assert!((0.97..=1.03).contains(&v));
    }
}
