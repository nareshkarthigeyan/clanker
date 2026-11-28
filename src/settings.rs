//! Persistent settings, stored as JSON in ~/Library/Application Support/Clanker.

use std::path::PathBuf;

use serde::{Deserialize, Serialize};

pub fn support_dir() -> PathBuf {
    let dir = dirs::data_dir().unwrap_or_else(|| PathBuf::from(".")).join("Clanker");
    let _ = std::fs::create_dir_all(&dir);
    dir
}

pub fn packs_dir() -> PathBuf {
    let dir = support_dir().join("Sounds");
    let _ = std::fs::create_dir_all(&dir);
    dir
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "lowercase")]
pub enum CallMode {
    #[default]
    Play,
    Soft,
    Mute,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "lowercase")]
pub enum Strength {
    #[default]
    Light,
    Medium,
    Strong,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "lowercase")]
pub enum NotchMode {
    Always,
    #[default]
    Typing,
    Off,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "lowercase")]
pub enum NotchStyle {
    #[default]
    Minimal,
    Meter,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "lowercase")]
pub enum OpenBy {
    #[default]
    Point,
    Click,
    Never,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "lowercase")]
pub enum KbPosition {
    #[default]
    Cursor,
    Corner,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct AppRule {
    pub bundle: String,
    pub name: String,
    /// "mute" or a switch id.
    pub action: String,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Pack {
    pub id: String,
    pub name: String,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Settings {
    // Sound
    pub on: bool,
    pub profile: String,
    pub volume: f32,
    pub tone_x: f32,
    pub tone_y: f32,
    pub humanise: f32,
    pub spatial: bool,
    pub key_up: bool,
    pub rhythm: bool,
    pub repeat: bool,
    pub keys: bool,
    pub mouse: bool,
    pub ambience: Option<String>,
    pub ambience_volume: f32,
    pub packs: Vec<Pack>,
    /// Gamble mode: each key press only sounds with this probability.
    pub gamble: bool,
    pub gamble_chance: f32,

    // Haptics
    pub haptic_clicks: bool,
    pub haptic_scroll: bool,
    pub haptic_typing: bool,
    pub haptic_strength: Strength,

    // Notch & keys
    pub notch: NotchMode,
    pub notch_style: NotchStyle,
    pub notch_open: OpenBy,
    pub notch_wpm: bool,
    pub notch_fullscreen: bool,
    pub notch_shortcuts: bool,
    pub mini_keyboard: bool,
    pub mini_position: KbPosition,

    // Rules
    pub call_mode: CallMode,
    pub headphones_only: bool,
    pub quiet_hours: bool,
    pub quiet_start: String,
    pub quiet_end: String,
    pub app_rules: Vec<AppRule>,

    // General
    pub show_in_dock: bool,
    pub show_in_menu_bar: bool,
    pub hide_mac_menu_bar: bool,
    pub open_at_login: bool,
    pub surprise_daily: bool,
    pub surprise_day: String,
    pub rest_reminder: bool,
    pub more_shortcuts: bool,

    pub onboarded: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            on: true,
            profile: "creme".into(),
            volume: 0.75,
            tone_x: 0.0,
            tone_y: 0.0,
            humanise: 0.5,
            spatial: true,
            key_up: true,
            rhythm: false,
            repeat: false,
            keys: true,
            mouse: true,
            ambience: None,
            ambience_volume: 0.5,
            packs: Vec::new(),
            gamble: false,
            gamble_chance: 0.05,
            haptic_clicks: false,
            haptic_scroll: false,
            haptic_typing: false,
            haptic_strength: Strength::Light,
            notch: NotchMode::Typing,
            notch_style: NotchStyle::Minimal,
            notch_open: OpenBy::Point,
            notch_wpm: true,
            notch_fullscreen: true,
            notch_shortcuts: false,
            mini_keyboard: false,
            mini_position: KbPosition::Cursor,
            call_mode: CallMode::Play,
            headphones_only: false,
            quiet_hours: false,
            quiet_start: "22:00".into(),
            quiet_end: "07:00".into(),
            app_rules: Vec::new(),
            show_in_dock: true,
            show_in_menu_bar: true,
            hide_mac_menu_bar: false,
            open_at_login: false,
            surprise_daily: false,
            surprise_day: String::new(),
            rest_reminder: false,
            more_shortcuts: false,
            onboarded: false,
        }
    }
}

impl Settings {
    fn path() -> PathBuf {
        support_dir().join("settings.json")
    }

    pub fn load() -> Settings {
        std::fs::read(Self::path())
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default()
    }

    pub fn save(&self) {
        let tmp = Self::path().with_extension("json.tmp");
        if let Ok(json) = serde_json::to_vec_pretty(self) {
            if std::fs::write(&tmp, json).is_ok() {
                let _ = std::fs::rename(tmp, Self::path());
            }
        }
    }

    /// Apply a partial JSON object from the UI. Unknown keys are ignored and
    /// values are validated by round-tripping through the typed struct.
    pub fn merge(&mut self, patch: &serde_json::Value) -> bool {
        let Ok(base) = serde_json::to_value(&*self) else { return false };
        let Some(p) = patch.as_object() else { return false };
        // Apply each key on its own, so one bad value can't sink the rest.
        let mut current = base;
        for (k, v) in p {
            let Some(obj) = current.as_object() else { break };
            if !obj.contains_key(k) {
                continue;
            }
            let mut trial = current.clone();
            trial.as_object_mut().unwrap().insert(k.clone(), v.clone());
            if serde_json::from_value::<Settings>(trial.clone()).is_ok() {
                current = trial;
            }
        }
        let Ok(mut next) = serde_json::from_value::<Settings>(current) else { return false };
        next.volume = next.volume.clamp(0.0, 1.0);
        next.ambience_volume = next.ambience_volume.clamp(0.0, 1.0);
        next.humanise = next.humanise.clamp(0.0, 1.0);
        next.gamble_chance = next.gamble_chance.clamp(0.005, 0.25);
        next.tone_x = next.tone_x.clamp(-1.0, 1.0);
        next.tone_y = next.tone_y.clamp(-1.0, 1.0);
        // Never hide Clanker from both the Dock and the menu bar.
        if !next.show_in_dock && !next.show_in_menu_bar {
            if patch.get("show_in_dock") == Some(&serde_json::Value::Bool(false)) {
                next.show_in_menu_bar = true;
            } else {
                next.show_in_dock = true;
            }
        }
        // Turning "Surprise me daily" on starts tomorrow, not right now.
        if next.surprise_daily && !self.surprise_daily {
            next.surprise_day = chrono::Local::now().date_naive().to_string();
        }
        let changed = next != *self;
        *self = next;
        changed
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn merge_applies_and_clamps() {
        let mut s = Settings::default();
        assert!(s.merge(&serde_json::json!({"volume": 3.0, "profile": "walnut", "bogus": 1})));
        assert_eq!(s.volume, 1.0);
        assert_eq!(s.profile, "walnut");
    }

    #[test]
    fn dock_and_menu_bar_never_both_hidden() {
        let mut s = Settings::default();
        s.merge(&serde_json::json!({ "show_in_menu_bar": false }));
        s.merge(&serde_json::json!({ "show_in_dock": false }));
        assert!(!s.show_in_dock && s.show_in_menu_bar, "hiding the Dock brings the menu bar back");
        s.merge(&serde_json::json!({ "show_in_menu_bar": false }));
        assert!(s.show_in_dock && !s.show_in_menu_bar, "hiding the menu bar brings the Dock back");
    }

    #[test]
    fn merge_rejects_bad_types() {
        let mut s = Settings::default();
        assert!(!s.merge(&serde_json::json!({"volume": "loud"})));
        assert_eq!(s.volume, 0.75);
    }

    #[test]
    fn one_bad_key_does_not_sink_the_rest() {
        let mut s = Settings::default();
        assert!(s.merge(&serde_json::json!({"volume": "loud", "mouse": false})));
        assert!(!s.mouse);
        assert_eq!(s.volume, 0.75);
    }

    #[test]
    fn old_files_fill_missing_fields() {
        let s: Settings = serde_json::from_str(r#"{"profile":"pond"}"#).unwrap();
        assert_eq!(s.profile, "pond");
        assert!(s.spatial);
    }
}
