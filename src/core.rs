//! The app's brain: turns key and mouse events into sounds, applies rules,
//! shortcuts and stats, and tells the UI thread what changed.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Instant;

use chrono::{Local, NaiveTime};
use parking_lot::{Mutex, RwLock};
use tao::event_loop::EventLoopProxy;

use crate::audio::bank::{Bank, Clip, KeyClass};
use crate::audio::decode::decode_mono;
use crate::audio::engine::{Engine, ToneParams};
use crate::keymap::{self, KeyInfo};
use crate::profiles::{self, PROFILES};
use crate::settings::{CallMode, Settings, packs_dir};
use crate::stats::Stats;
use crate::system::FrontApp;

/// Where the core sends events for the UI thread.
pub type Notify = Arc<dyn Fn(UserEvent) + Send + Sync>;

#[derive(Debug, Clone)]
pub enum UserEvent {
    /// A message from one of the web views.
    Ipc(crate::ui::View, String),
    /// Settings or environment changed; push state to every view.
    StateChanged,
    Key { code: &'static str, down: bool },
    MouseMoved(f64, f64),
    MouseDown(f64, f64),
    Shortcut(String),
    Notice(String),
    /// A trackpad tap; the main thread re-checks the matching setting.
    Haptic(HapticKind),
    Tray(tray_icon::TrayIconEvent),
    /// A Mac menu bar command, by id.
    Menu(String),
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum HapticKind {
    Typing,
    Click,
    Scroll,
}

impl HapticKind {
    /// Is this kind of tap still switched on?
    pub fn enabled(self, s: &Settings) -> bool {
        match self {
            HapticKind::Typing => s.haptic_typing,
            HapticKind::Click => s.haptic_clicks,
            HapticKind::Scroll => s.haptic_scroll,
        }
    }
}

/// What the rest of the system tells us, refreshed about once a second.
#[derive(Clone, Debug, Default)]
pub struct Env {
    pub front: Option<FrontApp>,
    pub in_call: bool,
    pub headphones: bool,
    pub fullscreen: bool,
}

/// Why Clanker is or isn't playing right now, as the menu shows it.
#[derive(Clone, Debug, PartialEq)]
pub enum Status {
    Playing { profile: String, soft: bool },
    Paused,
    QuietHours,
    WaitingForHeadphones,
    MutedInApp(String),
    MutedInCall,
}

impl Status {
    pub fn line(&self) -> String {
        match self {
            Status::Playing { profile, soft: false } => format!("Playing {}", profile_name(profile)),
            Status::Playing { profile, soft: true } => format!("Playing {} softly, in a call", profile_name(profile)),
            Status::Paused => "Paused".into(),
            Status::QuietHours => "Quiet hours".into(),
            Status::WaitingForHeadphones => "Waiting for headphones".into(),
            Status::MutedInApp(app) => format!("Muted in {app}"),
            Status::MutedInCall => "Muted during a call".into(),
        }
    }
}

pub fn profile_name(id: &str) -> String {
    if let Some(p) = PROFILES.iter().find(|p| p.id == id) {
        return p.name.to_string();
    }
    if let Some(m) = crate::memes::MEMES.iter().find(|m| m.id == id) {
        return m.name.to_string();
    }
    id.strip_prefix("pack:").unwrap_or(id).to_string()
}

struct Hot {
    last_pick: HashMap<String, [[usize; 2]; 3]>,
    last_key_at: Option<Instant>,
    held: HashSet<u16>,
    rng: u64,
    scroll_accum: f64,
    last_move_sent: Option<Instant>,
    /// Keys whose press won the gamble, so their release plays too.
    gamble_won: HashSet<&'static str>,
    /// Keys whose press was a shortcut, so their release stays quiet too.
    swallowed: HashSet<u16>,
}

pub struct Core {
    pub settings: RwLock<Settings>,
    pub env: RwLock<Env>,
    pub stats: Mutex<Stats>,
    pub engine: Engine,
    banks: Arc<RwLock<HashMap<String, Arc<Bank>>>>,
    loading: Arc<Mutex<HashSet<String>>>,
    mouse: RwLock<Vec<Clip>>,
    hot: Mutex<Hot>,
    status: RwLock<Status>,
    notify: Notify,
    /// Save settings to disk on change (off in tests).
    persist: bool,
    /// Screen width in points, for panning mouse clicks.
    pub screen_w: AtomicU64,
    /// Whether overlays want mouse-move events (notch hover, mini keyboard).
    pub want_moves: std::sync::atomic::AtomicBool,
    /// The open notch panel, in screen points, while it takes clicks.
    pub overlay_rect: Mutex<Option<(f64, f64, f64, f64)>>,
    /// Sound banks that failed to load, so they aren't retried every key.
    failed: Mutex<HashSet<String>>,
}

impl Core {
    pub fn new(proxy: EventLoopProxy<UserEvent>) -> Arc<Core> {
        let proxy = Mutex::new(proxy);
        Core::with_settings(Settings::load(), Arc::new(move |e| {
            let _ = proxy.lock().send_event(e);
        }), true)
    }

    pub fn with_settings(settings: Settings, notify: Notify, persist: bool) -> Arc<Core> {
        let tone = ToneParams::from_pad(settings.tone_x, settings.tone_y, settings.volume, false);
        let core = Arc::new(Core {
            engine: Engine::start(tone),
            settings: RwLock::new(settings),
            env: RwLock::new(Env::default()),
            stats: Mutex::new(Stats::load()),
            banks: Arc::new(RwLock::new(HashMap::new())),
            loading: Arc::new(Mutex::new(HashSet::new())),
            mouse: RwLock::new(Vec::new()),
            hot: Mutex::new(Hot {
                last_pick: HashMap::new(),
                last_key_at: None,
                held: HashSet::new(),
                rng: 0x9E37_79B9_7F4A_7C15 ^ std::process::id() as u64,
                scroll_accum: 0.0,
                last_move_sent: None,
                gamble_won: HashSet::new(),
                swallowed: HashSet::new(),
            }),
            status: RwLock::new(Status::Paused),
            notify,
            persist,
            screen_w: AtomicU64::new(1440f64.to_bits()),
            want_moves: std::sync::atomic::AtomicBool::new(false),
            overlay_rect: Mutex::new(None),
            failed: Mutex::new(HashSet::new()),
        });
        let c = core.clone();
        std::thread::spawn(move || {
            if let Ok(m) = Bank::mouse() {
                *c.mouse.write() = m;
            }
        });
        core.surprise_if_new_day();
        core.refresh();
        core.apply_ambience();
        core
    }

    fn rand(&self, hot: &mut Hot) -> f32 {
        // xorshift64*
        let mut x = hot.rng;
        x ^= x >> 12;
        x ^= x << 25;
        x ^= x >> 27;
        hot.rng = x;
        ((x.wrapping_mul(0x2545_F491_4F6C_DD1D) >> 40) as f32) / (1u64 << 24) as f32
    }

    pub fn status(&self) -> Status {
        self.status.read().clone()
    }

    fn send(&self, e: UserEvent) {
        (self.notify)(e);
    }

    // ---------- state ----------

    /// Recompute status and tone after any change to settings or environment.
    pub fn refresh(&self) {
        let s = self.settings.read();
        let env = self.env.read();
        let status = compute_status(&s, &env, Local::now().time());
        let soft = matches!(status, Status::Playing { soft: true, .. });
        self.engine.set_tone(ToneParams::from_pad(s.tone_x, s.tone_y, s.volume, soft));
        if let Status::Playing { profile, .. } = &status {
            self.ensure_bank(profile);
        }
        drop((s, env));
        *self.status.write() = status;
    }

    /// Apply a settings patch from the UI or a shortcut.
    pub fn update(&self, patch: &serde_json::Value) {
        let (changed, ambience_changed, menu_bar, login) = {
            let mut s = self.settings.write();
            let before = s.clone();
            let changed = s.merge(patch);
            if let (Ok(a), Ok(b)) = (serde_json::to_value(&before), serde_json::to_value(&*s)) {
                let diff: Vec<String> = b.as_object().into_iter().flatten()
                    .filter(|(k, v)| a.get(k.as_str()) != Some(v))
                    .map(|(k, v)| format!("{k}={v}")).collect();
                let rejected: Vec<&String> = patch.as_object().into_iter().flatten()
                    .filter(|(k, v)| b.get(k.as_str()) != Some(v)).map(|(k, _)| k).collect();
                if !diff.is_empty() || !rejected.is_empty() {
                    clog!("settings {} {}", diff.join(" "), if rejected.is_empty() { String::new() } else { format!("(not applied as sent: {rejected:?})") });
                }
            }
            if changed && self.persist {
                s.save();
            }
            (
                changed,
                (before.ambience != s.ambience, before.ambience_volume != s.ambience_volume),
                (before.hide_mac_menu_bar != s.hide_mac_menu_bar).then_some(s.hide_mac_menu_bar),
                (before.open_at_login != s.open_at_login).then_some(s.open_at_login),
            )
        };
        if !changed {
            // Still resync the windows: they show the change optimistically,
            // and a rejected or clamped value must snap back.
            self.send(UserEvent::StateChanged);
            return;
        }
        let (loop_changed, volume_changed) = ambience_changed;
        if loop_changed {
            self.apply_ambience();
        } else if volume_changed {
            self.engine.set_ambience_gain(self.settings.read().ambience_volume);
        }
        if let Some(hidden) = menu_bar {
            std::thread::spawn(move || crate::system::set_mac_menu_bar_hidden(hidden));
        }
        if let Some(on) = login {
            std::thread::spawn(move || crate::system::set_open_at_login(on));
        }
        self.refresh();
        self.send(UserEvent::StateChanged);
    }

    pub fn set_env(&self, env: Env) {
        let changed = {
            let cur = self.env.read();
            cur.front != env.front || cur.in_call != env.in_call || cur.headphones != env.headphones || cur.fullscreen != env.fullscreen
        };
        *self.env.write() = env;
        let before = self.status();
        self.refresh();
        if changed || before != self.status() {
            self.send(UserEvent::StateChanged);
        }
    }

    pub fn surprise_if_new_day(&self) {
        let today = Local::now().date_naive().to_string();
        let pick = {
            let s = self.settings.read();
            if !s.surprise_daily || s.surprise_day == today {
                return;
            }
            let seed = today.bytes().fold(7u64, |a, b| a.wrapping_mul(31).wrapping_add(b as u64));
            let pool: Vec<String> = self.same_kind_ids(&s.profile).into_iter().filter(|id| *id != s.profile && id != "meme:roulette").collect();
            if pool.is_empty() {
                return;
            }
            pool[(seed % pool.len() as u64) as usize].clone()
        };
        self.update(&serde_json::json!({ "profile": pick, "surprise_day": today }));
    }

    fn apply_ambience(&self) {
        let (amb, vol) = {
            let s = self.settings.read();
            (s.ambience.clone(), s.ambience_volume)
        };
        self.engine.set_ambience_gain(vol);
        let engine = self.engine.clone();
        match amb {
            None => engine.set_ambience(None),
            Some(id) => {
                std::thread::spawn(move || {
                    let Some(bytes) = profiles::ambience_m4a(&id) else { return };
                    match decode_mono(bytes.to_vec(), Some("m4a")) {
                        Ok(samples) => engine.set_ambience(Some(Arc::new(samples))),
                        Err(e) => eprintln!("clanker: ambience {id}: {e}"),
                    }
                });
            }
        }
    }

    /// Warm a sample bank in the background (switch picked, app rule).
    pub fn ensure_bank(&self, id: &str) {
        if self.banks.read().contains_key(id) || !self.loading.lock().insert(id.to_string()) {
            return;
        }
        let (id, banks, loading) = (id.to_string(), self.banks.clone(), self.loading.clone());
        std::thread::spawn(move || {
            load_into(&banks, &id);
            loading.lock().remove(&id);
        });
    }

    /// The bank for a switch, loading it right now if needed. A built-in bank
    /// decodes in about a millisecond, so the very first press already
    /// plays its own switch instead of falling silent.
    fn bank(&self, id: &str) -> Option<Arc<Bank>> {
        if let Some(b) = self.banks.read().get(id) {
            return Some(b.clone());
        }
        if self.failed.lock().contains(id) {
            return None;
        }
        // Meme Roulette decodes every clip and packs read from disk: too slow
        // for the input thread, so they load in the background. Everything
        // else decodes in a millisecond or two and loads right here, even if
        // a background warm-up is already on its way.
        if id == "meme:roulette" || id.starts_with("pack:") {
            self.ensure_bank(id);
            return None;
        }
        let b = load_into(&self.banks, id);
        if b.is_none() {
            self.failed.lock().insert(id.to_string());
        }
        b
    }

    pub fn forget_bank(&self, id: &str) {
        self.banks.write().remove(id);
        self.failed.lock().remove(id);
    }

    // ---------- input ----------

    /// From the event tap thread. Must stay quick.
    pub fn on_key(&self, keycode: u16, kind: KeyEventKind, flags: u64) {
        let now = Instant::now();
        let (down, repeat) = match kind {
            KeyEventKind::Down { repeat } => (true, repeat),
            KeyEventKind::Up => (false, false),
            KeyEventKind::Flags => {
                let mut hot = self.hot.lock();
                let Some(mask) = keymap::modifier_flag_mask(keycode) else { return };
                let down = if keycode == 57 {
                    // Caps lock reports one event per press: play it as a
                    // press followed straight away by its release.
                    drop(hot);
                    self.on_key(keycode, KeyEventKind::Down { repeat: false }, flags);
                    self.on_key(keycode, KeyEventKind::Up, flags);
                    return;
                } else if hot.held.contains(&keycode) {
                    hot.held.remove(&keycode);
                    false
                } else if flags & mask != 0 {
                    hot.held.insert(keycode);
                    true
                } else {
                    false
                };
                (down, false)
            }
        };
        let info = keymap::info_for_keycode(keycode);

        if down && !repeat && self.handle_shortcut(keycode, flags) {
            self.hot.lock().swallowed.insert(keycode);
            return;
        }
        if !down && self.hot.lock().swallowed.remove(&keycode) {
            return;
        }

        if down && !repeat {
            let rest_due = self.stats.lock().key_down(now);
            let s = self.settings.read();
            if rest_due && s.rest_reminder {
                self.send(UserEvent::Notice("Time to rest your hands".into()));
            }
            if s.haptic_typing {
                clog!("haptic: typing");
                self.send(UserEvent::Haptic(HapticKind::Typing));
            }
            let is_modifier = keymap::modifier_flag_mask(keycode).is_some();
            if s.notch_shortcuts && !is_modifier && flags & (FLAG_CMD | FLAG_CTRL) != 0 {
                self.send(UserEvent::Shortcut(shortcut_label(flags, &info)));
            }
        }
        if !repeat {
            self.send(UserEvent::Key { code: info.code, down });
        }
        self.play_key(&info, down, repeat, now);
    }

    fn play_key(&self, info: &KeyInfo, down: bool, repeat: bool, now: Instant) {
        let s = self.settings.read();
        if !s.keys || (repeat && !s.repeat) || (!down && !s.key_up) {
            return;
        }
        let Status::Playing { profile, .. } = self.status() else { return };
        let Some(bank) = self.bank(&profile) else { return };
        let mut hot = self.hot.lock();
        // Gamble mode: silent unless the press wins; a winning key also
        // plays its release.
        if s.gamble {
            if down {
                let roll = self.rand(&mut hot);
                if roll >= s.gamble_chance {
                    hot.gamble_won.remove(info.code);
                    return;
                }
                hot.gamble_won.insert(info.code);
            } else if !hot.gamble_won.remove(info.code) {
                return;
            }
        }
        let meme = crate::memes::is_meme(&profile);
        let r1 = self.rand(&mut hot);
        let r2 = self.rand(&mut hot);
        let r3 = self.rand(&mut hot);
        let last = hot.last_pick.entry(profile).or_insert([[usize::MAX; 2]; 3]);
        let Some(clip) = bank.pick(info.class, !down, last, r1) else { return };

        // Humanise at 50 matches the original exactly.
        let h = s.humanise * 2.0;
        let mut gain = 1.0 - 0.1 * r2 * h;
        let rate = info.voice() * (1.0 + (r3 - 0.5) * 0.05 * h);
        if s.rhythm && down {
            let dt = hot.last_key_at.map(|t| now.duration_since(t).as_secs_f32()).unwrap_or(1.0);
            gain *= rhythm_gain(dt);
        }
        if down {
            hot.last_key_at = Some(now);
        }
        let pan = if s.spatial { 0.75 * info.pan() } else { 0.0 };
        drop(hot);
        if meme {
            // Memes keep their own pitch and cut off the one before.
            self.engine.play_ex(clip, gain, pan, 1.0 + (r3 - 0.5) * 0.04 * h, true);
        } else {
            self.engine.play(clip, gain, pan, rate);
        }
    }

    fn handle_shortcut(&self, keycode: u16, flags: u64) -> bool {
        let hyper = FLAG_CTRL | FLAG_ALT | FLAG_CMD;
        if flags & hyper != hyper {
            return false;
        }
        let (on, more, profile, volume) = {
            let s = self.settings.read();
            (s.on, s.more_shortcuts, s.profile.clone(), s.volume)
        };
        match keycode {
            keymap::KEYCODE_K => {
                self.update(&serde_json::json!({ "on": !on }));
                self.send(UserEvent::Notice(if on { "Sound off" } else { "Sound on" }.into()));
            }
            keymap::KEYCODE_LEFT | keymap::KEYCODE_RIGHT if more => {
                let ids = self.same_kind_ids(&profile);
                let i = ids.iter().position(|p| *p == profile).unwrap_or(0);
                let next = if keycode == keymap::KEYCODE_RIGHT { (i + 1) % ids.len() } else { (i + ids.len() - 1) % ids.len() };
                self.update(&serde_json::json!({ "profile": ids[next] }));
                self.send(UserEvent::Notice(profile_name(&ids[next])));
            }
            keymap::KEYCODE_UP | keymap::KEYCODE_DOWN if more => {
                let step = if keycode == keymap::KEYCODE_UP { 0.05 } else { -0.05 };
                let v = ((volume + step) * 100.0).round() / 100.0;
                self.update(&serde_json::json!({ "volume": v.clamp(0.0, 1.0) }));
                self.send(UserEvent::Notice(format!("Volume {}", (v.clamp(0.0, 1.0) * 100.0).round())));
            }
            _ => return false,
        }
        true
    }

    /// Memes cycle among memes; switches and your own packs among themselves.
    pub fn same_kind_ids(&self, current: &str) -> Vec<String> {
        if crate::memes::is_meme(current) {
            crate::memes::MEMES.iter().map(|m| m.id.to_string()).collect()
        } else {
            let mut ids: Vec<String> = PROFILES.iter().map(|p| p.id.to_string()).collect();
            ids.extend(self.settings.read().packs.iter().map(|p| format!("pack:{}", p.id)));
            ids
        }
    }

    pub fn on_mouse(&self, button: u8, down: bool, x: f64, y: f64) {
        let s = self.settings.read();
        // Clicks on the open notch panel are Clanker's own: no click sound
        // or haptic on top of whatever the control does.
        let on_overlay = self.overlay_rect.lock().is_some_and(|(rx, ry, rw, rh)| x >= rx && x <= rx + rw && y >= ry && y <= ry + rh);
        if down {
            if s.haptic_clicks && !on_overlay {
                clog!("haptic: click");
                self.send(UserEvent::Haptic(HapticKind::Click));
            }
            self.send(UserEvent::MouseDown(x, y));
        }
        if on_overlay {
            return;
        }
        if !s.mouse || !matches!(self.status(), Status::Playing { .. }) {
            return;
        }
        // Inside Clanker's own windows the switch preview should be heard,
        // not the generic mouse click on top of it.
        let own = self.env.read().front.as_ref().is_some_and(|f| f.pid == std::process::id() as i32);
        if own {
            return;
        }
        let mouse = self.mouse.read();
        let slot = button as usize * 2 + (!down) as usize;
        let Some(clip) = mouse.get(slot).or_else(|| mouse.get((!down) as usize)).cloned() else { return };
        drop(mouse);
        let w = f64::from_bits(self.screen_w.load(Ordering::Relaxed)).max(1.0);
        let pan = if s.spatial { 0.75 * ((x / w) * 2.0 - 1.0) as f32 } else { 0.0 };
        let mut hot = self.hot.lock();
        let r = self.rand(&mut hot);
        drop(hot);
        self.engine.play(clip, 0.9, pan, 1.0 + (r - 0.5) * 0.05);
    }

    pub fn on_scroll(&self, delta: f64, continuous: bool) {
        let s = self.settings.read();
        if !s.haptic_scroll {
            return;
        }
        let mut hot = self.hot.lock();
        hot.scroll_accum += delta.abs();
        let step = if continuous { 36.0 } else { 1.0 };
        if hot.scroll_accum >= step {
            hot.scroll_accum = 0.0;
            clog!("haptic: scroll");
            self.send(UserEvent::Haptic(HapticKind::Scroll));
        }
    }

    pub fn on_mouse_move(&self, x: f64, y: f64) {
        if !self.want_moves.load(Ordering::Relaxed) {
            return;
        }
        let mut hot = self.hot.lock();
        let now = Instant::now();
        if hot.last_move_sent.is_some_and(|t| now.duration_since(t).as_millis() < 16) {
            return;
        }
        hot.last_move_sent = Some(now);
        drop(hot);
        self.send(UserEvent::MouseMoved(x, y));
    }

    /// Play a switch from the UI (press and hold to preview).
    pub fn preview(&self, id: &str, up: bool) {
        let Some(bank) = self.bank(id) else { return };
        let mut hot = self.hot.lock();
        let r = self.rand(&mut hot);
        let last = hot.last_pick.entry(id.to_string()).or_insert([[usize::MAX; 2]; 3]);
        if let Some(clip) = bank.pick(KeyClass::Key, up, last, r) {
            drop(hot);
            self.engine.play_ex(clip, 1.0, 0.0, 1.0, crate::memes::is_meme(id));
        }
    }
}

fn load_into(banks: &RwLock<HashMap<String, Arc<Bank>>>, id: &str) -> Option<Arc<Bank>> {
    let bank = if crate::memes::is_meme(id) {
        crate::memes::bank(id)
    } else {
        match id.strip_prefix("pack:") {
            Some(pack) => Bank::from_folder(&packs_dir().join(pack)),
            None => Bank::builtin(id),
        }
    };
    match bank {
        Ok(b) => {
            let b = Arc::new(b);
            banks.write().insert(id.to_string(), b.clone());
            Some(b)
        }
        Err(e) => {
            eprintln!("clanker: {e}");
            None
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub enum KeyEventKind {
    Down { repeat: bool },
    Up,
    Flags,
}

pub const FLAG_SHIFT: u64 = 0x0002_0000;
pub const FLAG_CTRL: u64 = 0x0004_0000;
pub const FLAG_ALT: u64 = 0x0008_0000;
pub const FLAG_CMD: u64 = 0x0010_0000;

fn shortcut_label(flags: u64, info: &KeyInfo) -> String {
    let mut s = String::new();
    if flags & FLAG_CTRL != 0 {
        s.push('⌃');
    }
    if flags & FLAG_ALT != 0 {
        s.push('⌥');
    }
    if flags & FLAG_SHIFT != 0 {
        s.push('⇧');
    }
    if flags & FLAG_CMD != 0 {
        s.push('⌘');
    }
    s.push_str(match info.label {
        "" => "Space",
        l => l,
    });
    s
}

/// Fast bursts land a little harder, slow typing plays softer.
pub fn rhythm_gain(seconds_since_last: f32) -> f32 {
    let t = ((seconds_since_last - 0.06) / (0.6 - 0.06)).clamp(0.0, 1.0);
    1.15 - t * 0.35
}

fn in_quiet_hours(start: &str, end: &str, now: NaiveTime) -> bool {
    let parse = |s: &str| NaiveTime::parse_from_str(s, "%H:%M").ok();
    let (Some(a), Some(b)) = (parse(start), parse(end)) else { return false };
    if a <= b { now >= a && now < b } else { now >= a || now < b }
}

pub fn compute_status(s: &Settings, env: &Env, now: NaiveTime) -> Status {
    if !s.on {
        return Status::Paused;
    }
    if s.quiet_hours && in_quiet_hours(&s.quiet_start, &s.quiet_end, now) {
        return Status::QuietHours;
    }
    if s.headphones_only && !env.headphones {
        return Status::WaitingForHeadphones;
    }
    let mut profile = s.profile.clone();
    if let Some(front) = &env.front {
        if let Some(rule) = s.app_rules.iter().find(|r| r.bundle == front.bundle) {
            if rule.action == "mute" {
                return Status::MutedInApp(rule.name.clone());
            }
            profile = rule.action.clone();
        }
    }
    if env.in_call {
        match s.call_mode {
            CallMode::Mute => return Status::MutedInCall,
            CallMode::Soft => return Status::Playing { profile, soft: true },
            CallMode::Play => {}
        }
    }
    Status::Playing { profile, soft: false }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings::AppRule;

    fn t(h: u32, m: u32) -> NaiveTime {
        NaiveTime::from_hms_opt(h, m, 0).unwrap()
    }

    #[test]
    fn quiet_hours_wrap_midnight() {
        assert!(in_quiet_hours("22:00", "07:00", t(23, 0)));
        assert!(in_quiet_hours("22:00", "07:00", t(6, 59)));
        assert!(!in_quiet_hours("22:00", "07:00", t(12, 0)));
        assert!(in_quiet_hours("09:00", "17:00", t(12, 0)));
    }

    #[test]
    fn status_priorities() {
        let mut s = Settings::default();
        let mut env = Env::default();
        assert_eq!(compute_status(&s, &env, t(12, 0)), Status::Playing { profile: "creme".into(), soft: false });

        s.app_rules.push(AppRule { bundle: "com.apple.Notes".into(), name: "Notes".into(), action: "walnut".into() });
        s.app_rules.push(AppRule { bundle: "com.apple.Music".into(), name: "Music".into(), action: "mute".into() });
        env.front = Some(FrontApp { bundle: "com.apple.Notes".into(), name: "Notes".into(), pid: 1 });
        assert_eq!(compute_status(&s, &env, t(12, 0)), Status::Playing { profile: "walnut".into(), soft: false });
        env.front = Some(FrontApp { bundle: "com.apple.Music".into(), name: "Music".into(), pid: 2 });
        assert_eq!(compute_status(&s, &env, t(12, 0)), Status::MutedInApp("Music".into()));

        env.front = None;
        env.in_call = true;
        s.call_mode = CallMode::Soft;
        assert!(matches!(compute_status(&s, &env, t(12, 0)), Status::Playing { soft: true, .. }));
        s.call_mode = CallMode::Mute;
        assert_eq!(compute_status(&s, &env, t(12, 0)), Status::MutedInCall);

        s.headphones_only = true;
        assert_eq!(compute_status(&s, &env, t(12, 0)), Status::WaitingForHeadphones);
        s.on = false;
        assert_eq!(compute_status(&s, &env, t(12, 0)), Status::Paused);
    }

    #[test]
    fn rhythm_is_bounded() {
        assert!((rhythm_gain(0.01) - 1.15).abs() < 1e-6);
        assert!((rhythm_gain(5.0) - 0.8).abs() < 1e-6);
    }
}

#[cfg(test)]
mod behaviour {
    //! Drives the real core with simulated key and mouse events.
    use super::*;
    use std::sync::atomic::Ordering::Relaxed;

    const A: u16 = 0;
    const SHIFT: u16 = 56;
    const HYPER: u64 = FLAG_CTRL | FLAG_ALT | FLAG_CMD;

    fn core(edit: impl FnOnce(&mut Settings)) -> (Arc<Core>, Arc<Mutex<Vec<UserEvent>>>) {
        let mut s = Settings { volume: 0.0, ..Settings::default() };
        edit(&mut s);
        let events = Arc::new(Mutex::new(Vec::new()));
        let sink = events.clone();
        let c = Core::with_settings(s, Arc::new(move |e| sink.lock().push(e)), false);
        (c, events)
    }
    fn plays(c: &Core) -> usize {
        c.engine.plays.load(Relaxed)
    }
    fn down(c: &Core, k: u16, flags: u64) {
        c.on_key(k, KeyEventKind::Down { repeat: false }, flags);
    }

    #[test]
    fn press_and_release_play() {
        let (c, _) = core(|_| {});
        down(&c, A, 0);
        c.on_key(A, KeyEventKind::Up, 0);
        assert_eq!(plays(&c), 2);
    }

    #[test]
    fn release_sound_can_be_turned_off() {
        let (c, _) = core(|s| s.key_up = false);
        down(&c, A, 0);
        c.on_key(A, KeyEventKind::Up, 0);
        assert_eq!(plays(&c), 1);
    }

    #[test]
    fn key_repeat_is_quiet_unless_enabled() {
        let (c, _) = core(|_| {});
        c.on_key(A, KeyEventKind::Down { repeat: true }, 0);
        assert_eq!(plays(&c), 0);
        c.update(&serde_json::json!({ "repeat": true }));
        c.on_key(A, KeyEventKind::Down { repeat: true }, 0);
        assert_eq!(plays(&c), 1);
    }

    #[test]
    fn keys_off_and_paused_are_silent() {
        let (c, _) = core(|s| s.keys = false);
        down(&c, A, 0);
        assert_eq!(plays(&c), 0);
        let (c, _) = core(|s| s.on = false);
        down(&c, A, 0);
        assert_eq!(plays(&c), 0);
    }

    #[test]
    fn modifiers_press_and_release_through_flags() {
        let (c, _) = core(|_| {});
        c.on_key(SHIFT, KeyEventKind::Flags, FLAG_SHIFT);
        c.on_key(SHIFT, KeyEventKind::Flags, 0);
        assert_eq!(plays(&c), 2);
        assert_eq!(c.stats.lock().today() > 0, true);
    }

    #[test]
    fn shortcut_release_stays_quiet() {
        let (c, _) = core(|_| {});
        down(&c, keymap::KEYCODE_K, HYPER); // off
        down(&c, keymap::KEYCODE_K, HYPER); // on again
        c.on_key(keymap::KEYCODE_K, KeyEventKind::Up, HYPER);
        assert_eq!(plays(&c), 0, "neither the shortcut press nor its release clicks");
    }

    #[test]
    fn cycling_stays_within_memes_or_switches() {
        let (c, _) = core(|s| { s.more_shortcuts = true; s.profile = "meme:huzz".into(); });
        for _ in 0..80 {
            down(&c, keymap::KEYCODE_RIGHT, HYPER);
            assert!(c.settings.read().profile.starts_with("meme:"));
        }
        c.update(&serde_json::json!({ "profile": "creme" }));
        for _ in 0..80 {
            down(&c, keymap::KEYCODE_RIGHT, HYPER);
            assert!(!c.settings.read().profile.starts_with("meme:"));
        }
    }

    #[test]
    fn clicks_on_the_open_notch_are_silent() {
        let (c, events) = core(|s| s.haptic_clicks = true);
        for _ in 0..200 {
            if !c.mouse.read().is_empty() { break; }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        *c.overlay_rect.lock() = Some((456.0, 0.0, 600.0, 252.0));
        c.on_mouse(0, true, 700.0, 100.0);
        assert_eq!(plays(&c), 0);
        assert!(!events.lock().iter().any(|e| matches!(e, UserEvent::Haptic(_))));
        c.on_mouse(0, true, 100.0, 600.0);
        assert_eq!(plays(&c), 1, "clicks elsewhere still play");
    }

    #[test]
    fn caps_lock_presses_and_releases() {
        let (c, events) = core(|_| {});
        c.on_key(57, KeyEventKind::Flags, 0x0001_0000);
        assert_eq!(plays(&c), 2, "press and release");
        let keys: Vec<bool> = events.lock().iter().filter_map(|e| match e {
            UserEvent::Key { code: "CapsLock", down } => Some(*down),
            _ => None,
        }).collect();
        assert_eq!(keys, vec![true, false], "lights up, then goes dark");
    }

    #[test]
    fn pause_shortcut_toggles_without_a_sound() {
        let (c, events) = core(|_| {});
        down(&c, keymap::KEYCODE_K, HYPER);
        assert!(!c.settings.read().on);
        assert_eq!(c.status(), Status::Paused);
        assert_eq!(plays(&c), 0);
        assert!(events.lock().iter().any(|e| matches!(e, UserEvent::Notice(t) if t == "Sound off")));
        down(&c, keymap::KEYCODE_K, HYPER);
        assert!(c.settings.read().on);
    }

    #[test]
    fn switch_and_volume_shortcuts_need_more_shortcuts() {
        let (c, _) = core(|_| {});
        down(&c, keymap::KEYCODE_RIGHT, HYPER);
        assert_eq!(c.settings.read().profile, "creme", "off by default");
        c.update(&serde_json::json!({ "more_shortcuts": true, "volume": 0.5 }));
        down(&c, keymap::KEYCODE_RIGHT, HYPER);
        assert_eq!(c.settings.read().profile, "holythock");
        down(&c, keymap::KEYCODE_LEFT, HYPER);
        down(&c, keymap::KEYCODE_LEFT, HYPER);
        assert_eq!(&c.settings.read().profile, c.same_kind_ids("creme").last().unwrap(), "wraps around");
        down(&c, keymap::KEYCODE_UP, HYPER);
        assert!((c.settings.read().volume - 0.55).abs() < 1e-6);
        down(&c, keymap::KEYCODE_DOWN, HYPER);
        down(&c, keymap::KEYCODE_DOWN, HYPER);
        assert!((c.settings.read().volume - 0.45).abs() < 1e-6);
    }

    #[test]
    fn per_app_rules_mute_or_switch() {
        let (c, _) = core(|s| {
            s.app_rules.push(crate::settings::AppRule { bundle: "com.apple.Music".into(), name: "Music".into(), action: "mute".into() });
        });
        c.set_env(Env { front: Some(FrontApp { bundle: "com.apple.Music".into(), name: "Music".into(), pid: 1 }), ..Env::default() });
        down(&c, A, 0);
        assert_eq!(plays(&c), 0);
        assert_eq!(c.status().line(), "Muted in Music");
    }

    #[test]
    fn calls_can_mute() {
        let (c, _) = core(|s| s.call_mode = CallMode::Mute);
        c.set_env(Env { in_call: true, ..Env::default() });
        down(&c, A, 0);
        assert_eq!(plays(&c), 0);
    }

    #[test]
    fn mouse_clicks_play_and_tap_haptics() {
        let (c, events) = core(|s| s.haptic_clicks = true);
        // Mouse bank loads on a background thread at start.
        for _ in 0..200 {
            if !c.mouse.read().is_empty() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        c.on_mouse(0, true, 100.0, 100.0);
        c.on_mouse(0, false, 100.0, 100.0);
        assert_eq!(plays(&c), 2);
        assert!(events.lock().iter().any(|e| matches!(e, UserEvent::Haptic(HapticKind::Click))));
    }

    #[test]
    fn gamble_mode_plays_about_the_set_share() {
        let (c, _) = core(|s| {
            s.gamble = true;
            s.gamble_chance = 0.10;
            s.key_up = false;
        });
        for _ in 0..4000 {
            down(&c, A, 0);
            c.on_key(A, KeyEventKind::Up, 0);
        }
        let n = plays(&c);
        assert!((280..=520).contains(&n), "expected about 400 of 4000, got {n}");
    }

    #[test]
    fn gamble_release_only_follows_a_winning_press() {
        let (c, _) = core(|s| {
            s.gamble = true;
            s.gamble_chance = 0.25;
        });
        for _ in 0..2000 {
            down(&c, A, 0);
            c.on_key(A, KeyEventKind::Up, 0);
        }
        assert_eq!(plays(&c) % 2, 0, "every winning press pairs with its release");
    }

    #[test]
    fn memes_play_as_switches() {
        let (c, _) = core(|s| s.profile = "meme:huzz".into());
        down(&c, A, 0);
        c.on_key(A, KeyEventKind::Up, 0);
        assert_eq!(plays(&c), 1, "a press, and no release sound");
        assert_eq!(c.status().line(), "Playing Huzz");
    }

    #[test]
    fn shortcuts_shown_only_when_asked() {
        let (c, events) = core(|_| {});
        down(&c, 8, FLAG_CMD); // ⌘C
        assert!(!events.lock().iter().any(|e| matches!(e, UserEvent::Shortcut(_))));
        c.update(&serde_json::json!({ "notch_shortcuts": true }));
        down(&c, 8, FLAG_CMD);
        assert!(events.lock().iter().any(|e| matches!(e, UserEvent::Shortcut(s) if s == "⌘C")));
    }
}
