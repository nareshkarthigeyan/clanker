//! Clanker: the sound of a proper mechanical switch for the keyboard you
//! already have. Menu bar app for macOS 13+.

#[macro_use]
mod log;
mod audio;
mod core;
mod input;
mod keymap;
mod memes;
mod profiles;
mod settings;
mod stats;
mod system;
mod ui;

use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

use serde_json::{Value, json};
use tao::dpi::{LogicalPosition, PhysicalPosition};
use tao::event::{Event, StartCause, WindowEvent};
use tao::event_loop::{ControlFlow, EventLoopBuilder, EventLoopProxy, EventLoopWindowTarget};
use tao::platform::macos::{ActivationPolicy, EventLoopExtMacOS, WindowExtMacOS};
use tray_icon::menu::accelerator::{Accelerator, Code, Modifiers};
use tray_icon::menu::{AboutMetadata, Menu, MenuEvent, MenuItem, PredefinedMenuItem, Submenu};
use tray_icon::{MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent};

use crate::core::{Core, Env, UserEvent};
use crate::settings::{KbPosition, NotchMode, OpenBy, Pack, packs_dir};
use crate::system::NotchGeometry;
use crate::ui::{KEYBOARD_SIZE, NOTCH_WIN, PANEL_SIZE, Ui, View};

/// Expanded notch panel, inside the overlay window (points).
const NOTCH_PANEL: (f64, f64) = (600.0, 252.0);

struct App {
    core: Arc<Core>,
    ui: Ui,
    proxy: EventLoopProxy<UserEvent>,
    tray: Option<TrayIcon>,
    geo: NotchGeometry,
    permission: bool,
    listening: bool,
    update: Option<(String, String)>,
    notch_open: bool,
    notch_open_at: Option<Instant>,
    notch_close_at: Option<Instant>,
    notch_was_live: bool,
    last_poll: Instant,
    last_save: Instant,
    last_update_check: Option<Instant>,
    output_device: u32,
    keyboard_until: Option<Instant>,
    mouse: (f64, f64),
}

fn main() {
    if std::env::args().any(|a| a == "--demo") {
        return demo();
    }

    let mut event_loop = EventLoopBuilder::<UserEvent>::with_user_event().build();
    let proxy = event_loop.create_proxy();

    let core = Core::new(proxy.clone());
    // Clanker is a menu bar app at heart: only those can float the notch
    // over other apps' full-screen spaces. Its Dock icon appears while its
    // window is open (see sync_dock).
    event_loop.set_activation_policy(ActivationPolicy::Accessory);
    {
        let p = proxy.clone();
        TrayIconEvent::set_event_handler(Some(move |e| {
            let _ = p.send_event(UserEvent::Tray(e));
        }));
        let p = proxy.clone();
        MenuEvent::set_event_handler(Some(Arc::new(move |e: MenuEvent| {
            let _ = p.send_event(UserEvent::Menu(e.id().0.clone()));
        })));
    }
    let menu_bar = app_menu();

    let mut app: Option<App> = None;
    event_loop.run(move |event, target, flow| {
        let app = app.get_or_insert_with(|| {
            menu_bar.init_for_nsapp();
            App::start(core.clone(), proxy.clone(), target)
        });
        match event {
            Event::NewEvents(StartCause::Init) => {}
            Event::UserEvent(e) => app.on_user_event(e, target),
            Event::WindowEvent { window_id, event, .. } => app.on_window_event(window_id, event),
            // Clicking the Dock icon (or opening the app again) shows the main window.
            Event::Reopen { .. } => app.show(View::Settings, target),
            Event::LoopDestroyed => app.core.stats.lock().save(),
            _ => {}
        }
        *flow = ControlFlow::WaitUntil(app.tick(target));
    });
}

impl App {
    fn start(core: Arc<Core>, proxy: EventLoopProxy<UserEvent>, target: &EventLoopWindowTarget<UserEvent>) -> App {
        let geo = system::notch_geometry();
        core.screen_w.store(geo.screen_w.to_bits(), Ordering::Relaxed);
        let permission = system::has_input_monitoring();
        let mut app = App {
            core,
            ui: Ui::new(),
            proxy,
            tray: None,
            geo,
            permission,
            listening: false,
            update: None,
            notch_open: false,
            notch_open_at: None,
            notch_close_at: None,
            notch_was_live: false,
            last_poll: Instant::now() - Duration::from_secs(10),
            last_save: Instant::now(),
            last_update_check: None,
            output_device: system::default_output_device(),
            keyboard_until: None,
            mouse: (0.0, 0.0),
        };
        clog!("start v{} geo={:?} permission={}", ui::VERSION, app.geo, app.permission);
        app.sync_tray();
        app.try_listen();
        clog!("listening={} permission={}", app.listening, app.permission);
        if !app.permission || !app.listening {
            app.show(View::Onboard, target);
        } else if !launched_at_login() {
            // Opened like any other app: show the main window.
            app.show(View::Settings, target);
        }
        app.sync_overlays(target);
        app
    }

    fn try_listen(&mut self) {
        // macOS lets a listen-only tap be created without Input Monitoring
        // and then silently drops every key, so permission is checked on
        // its own rather than inferred from the tap starting.
        self.permission = system::has_input_monitoring();
        if !self.listening {
            self.listening = input::start(self.core.clone());
        }
    }

    // ---------- Dock and menu bar ----------

    /// Dock icon while the main window (or welcome) is open, if enabled.
    /// Otherwise Clanker stays a menu bar app, which is what lets the notch
    /// appear over full-screen apps.
    fn sync_dock(&self) {
        let window_open = [View::Settings, View::Onboard]
            .iter()
            .any(|v| self.ui.window(*v).is_some_and(|w| w.is_visible()));
        let regular = self.core.settings.read().show_in_dock && window_open;
        if system::set_dock_icon(regular) {
            clog!("dock icon {}", if regular { "shown" } else { "hidden" });
            if !regular {
                // Rejoin whatever Space is in front, full screen included.
                for v in [View::Notch, View::Keyboard] {
                    if let Some(w) = self.ui.window(v).filter(|w| w.is_visible()) {
                        system::show_without_focus(w.ns_window());
                    }
                }
            }
        }
    }

    fn sync_tray(&mut self) {
        let want = self.core.settings.read().show_in_menu_bar;
        match (&self.tray, want) {
            (None, true) => {
                self.tray = TrayIconBuilder::new()
                    .with_icon_templated(keycap_icon())
                    .with_tooltip("Clanker")
                    .build()
                    .ok();
            }
            (Some(t), want) => {
                let _ = t.set_visible(want);
            }
            _ => {}
        }
    }

    fn toggle_panel(&mut self, rect: tray_icon::Rect, target: &EventLoopWindowTarget<UserEvent>) {
        let visible = self.ui.window(View::Panel).is_some_and(|w| w.is_visible());
        if visible {
            self.hide(View::Panel);
            return;
        }
        let w = self.ui.ensure(View::Panel, target, &self.proxy, &self.geo);
        let scale = w.scale_factor();
        let icon: PhysicalPosition<f64> = rect.position;
        let icon = icon.to_logical::<f64>(scale);
        let icon_w = rect.size.width as f64 / scale;
        let icon_h = rect.size.height as f64 / scale;
        let x = (icon.x + icon_w / 2.0 - PANEL_SIZE.0 / 2.0).clamp(8.0, self.geo.screen_w - PANEL_SIZE.0 - 8.0);
        w.set_outer_position(LogicalPosition::new(x, icon.y + icon_h + 6.0));
        self.show(View::Panel, target);
    }

    fn show(&mut self, view: View, target: &EventLoopWindowTarget<UserEvent>) {
        let w = self.ui.ensure(view, target, &self.proxy, &self.geo);
        w.set_visible(true);
        if matches!(view, View::Settings | View::Onboard) {
            self.sync_dock();
        }
        let w = self.ui.window(view).expect("just created");
        if matches!(view, View::Panel | View::Settings | View::Onboard) {
            w.set_focus();
            system::activate();
        }
        self.ui.eval(view, "window.clanker && clanker.appear()");
        self.push_state();
    }

    fn hide(&self, view: View) {
        if let Some(w) = self.ui.window(view) {
            w.set_visible(false);
        }
        if matches!(view, View::Settings | View::Onboard) {
            self.sync_dock();
        }
    }

    // ---------- events ----------

    fn on_window_event(&mut self, id: tao::window::WindowId, event: WindowEvent) {
        let Some(view) = self.ui.view_for(id) else { return };
        match event {
            WindowEvent::CloseRequested => self.hide(view),
            WindowEvent::Focused(false) if view == View::Panel => self.hide(View::Panel),
            _ => {}
        }
    }

    fn on_user_event(&mut self, e: UserEvent, target: &EventLoopWindowTarget<UserEvent>) {
        match e {
            UserEvent::Tray(TrayIconEvent::Click { rect, button: MouseButton::Left, button_state: MouseButtonState::Up, .. })
            | UserEvent::Tray(TrayIconEvent::Click { rect, button: MouseButton::Right, button_state: MouseButtonState::Up, .. }) => {
                self.toggle_panel(rect, target)
            }
            UserEvent::Tray(_) => {}
            UserEvent::Menu(id) => match id.as_str() {
                "settings" => self.show(View::Settings, target),
                "quit" => {
                    self.core.stats.lock().save();
                    std::process::exit(0);
                }
                _ => {}
            },
            UserEvent::StateChanged => {
                self.sync_dock();
                self.sync_tray();
                self.sync_overlays(target);
                self.push_state();
            }
            UserEvent::Key { code, down } => {
                let js = format!("window.clanker && clanker.key({}, {down})", json!(code));
                for v in [View::Keyboard, View::Onboard, View::Panel, View::Settings] {
                    self.ui.eval(v, &js);
                }
                if down {
                    self.keyboard_until = Some(Instant::now() + Duration::from_secs(3));
                    self.sync_keyboard();
                }
            }
            UserEvent::MouseMoved(x, y) => {
                self.mouse = (x, y);
                self.on_pointer(x, y);
                self.follow_cursor();
            }
            UserEvent::MouseDown(x, y) => {
                let (open_by, mode) = { let s = self.core.settings.read(); (s.notch_open, s.notch) };
                let reachable = mode != NotchMode::Off && self.ui.window(View::Notch).is_some_and(|w| w.is_visible());
                if open_by == OpenBy::Click && reachable && self.notch_hot(x, y) {
                    self.set_notch_open(!self.notch_open);
                } else if self.notch_open && !self.in_notch_panel(x, y) {
                    self.set_notch_open(false);
                }
            }
            UserEvent::Shortcut(label) => self.ui.call(View::Notch, "shortcut", &json!(label)),
            UserEvent::Notice(text) => self.ui.call(View::Notch, "notice", &json!(text)),
            UserEvent::Haptic(kind) => {
                // Re-check: a tap queued just before the switch was turned
                // off must not play.
                let s = self.core.settings.read();
                if kind.enabled(&s) {
                    system::haptic(s.haptic_strength);
                }
            }
            UserEvent::Ipc(view, body) => self.on_ipc(view, &body, target),
        }
    }

    fn on_ipc(&mut self, view: View, body: &str, target: &EventLoopWindowTarget<UserEvent>) {
        let Ok(msg) = serde_json::from_str::<Value>(body) else { return };
        let str_of = |k: &str| msg.get(k).and_then(Value::as_str).unwrap_or_default().to_string();
        match msg.get("t").and_then(Value::as_str).unwrap_or_default() {
            "ready" => self.ui.call(view, "update", &self.state()),
            "set" => {
                if let Some(patch) = msg.get("patch") {
                    if let Some(profile) = patch.get("profile").and_then(Value::as_str) {
                        self.core.ensure_bank(profile);
                    }
                    self.core.update(patch);
                }
            }
            "preview" => {
                let up = msg.get("up").and_then(Value::as_bool).unwrap_or(false);
                self.core.preview(&str_of("id"), up);
            }
            "settings" => {
                self.hide(View::Panel);
                self.set_notch_open(false);
                self.show(View::Settings, target);
                let page = str_of("page");
                if !page.is_empty() {
                    self.ui.call(View::Settings, "go", &json!(page));
                }
            }
            "inputMonitoring" => system::request_input_monitoring(),
            "relaunch" => relaunch(),
            "haptic" => system::haptic(self.core.settings.read().haptic_strength),
            "importPack" => self.import_pack(),
            "removePack" => self.remove_pack(&str_of("id")),
            "chooseApp" => self.choose_app(),
            "open" => {
                let url = str_of("url");
                if url.starts_with("https://") {
                    let _ = std::process::Command::new("open").arg(url).spawn();
                }
            }
            "notch" => {
                let open = msg.get("open").and_then(Value::as_bool).unwrap_or(false);
                self.set_notch_open(open);
            }
            "hidePanel" => self.hide(View::Panel),
            "drag" => {
                if let Some(win) = self.ui.window(view) {
                    let _ = win.drag_window();
                }
            }
            "__update" => {
                self.update = Some((str_of("v"), str_of("u")));
                self.push_state();
            }
            "quit" => {
                self.core.stats.lock().save();
                std::process::exit(0);
            }
            _ => {}
        }
    }

    fn state(&self) -> Value {
        ui::state(&self.core, &self.geo, self.permission, &self.update)
    }

    fn push_state(&self) {
        self.ui.broadcast("update", &self.state());
    }

    // ---------- sound packs and rules ----------

    fn import_pack(&mut self) {
        let Some(dir) = rfd::FileDialog::new().set_title("Choose a folder of sounds").pick_folder() else { return };
        let name = dir.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| "My sounds".into());
        let id: String = name
            .chars()
            .map(|c| if c.is_ascii_alphanumeric() { c.to_ascii_lowercase() } else { '-' })
            .collect();
        let dest = packs_dir().join(&id);
        let _ = std::fs::remove_dir_all(&dest);
        let copied = std::fs::create_dir_all(&dest).is_ok()
            && std::fs::read_dir(&dir).map(|entries| {
                entries.flatten().filter(|e| e.path().is_file()).all(|e| std::fs::copy(e.path(), dest.join(e.file_name())).is_ok())
            }).unwrap_or(false);
        let check = if copied { audio::bank::Bank::from_folder(&dest).map(|_| ()) } else { Err("Couldn’t copy that folder.".into()) };
        match check {
            Ok(()) => {
                let mut packs = self.core.settings.read().packs.clone();
                packs.retain(|p| p.id != id);
                packs.push(Pack { id: id.clone(), name });
                let pid = format!("pack:{id}");
                self.core.forget_bank(&pid);
                self.core.update(&json!({ "packs": packs, "profile": pid }));
            }
            Err(e) => {
                let _ = std::fs::remove_dir_all(&dest);
                rfd::MessageDialog::new().set_title("That folder didn’t work").set_description(e).show();
            }
        }
    }

    fn remove_pack(&mut self, id: &str) {
        let Some(id) = id.strip_prefix("pack:") else { return };
        let mut s = self.core.settings.read().clone();
        s.packs.retain(|p| p.id != id);
        let _ = std::fs::remove_dir_all(packs_dir().join(id));
        let pid = format!("pack:{id}");
        let profile = if s.profile == pid { "creme".to_string() } else { s.profile.clone() };
        // App rules that used this pack fall back to the main choice.
        s.app_rules.retain(|r| r.action != pid);
        self.core.forget_bank(&pid);
        self.core.update(&json!({ "packs": s.packs, "profile": profile, "app_rules": s.app_rules }));
    }

    fn choose_app(&mut self) {
        let Some(path) = rfd::FileDialog::new()
            .set_title("Choose an app")
            .set_directory("/Applications")
            .add_filter("Applications", &["app"])
            .pick_file()
        else {
            return;
        };
        let Some((bundle, name)) = system::app_info(&path) else { return };
        let mut rules = self.core.settings.read().app_rules.clone();
        if !rules.iter().any(|r| r.bundle == bundle) {
            rules.push(settings::AppRule { bundle, name, action: "mute".into() });
            self.core.update(&json!({ "app_rules": rules }));
        }
    }

    // ---------- notch and mini keyboard ----------

    fn notch_rect(&self) -> (f64, f64, f64, f64) {
        let (w, h) = if self.geo.has_notch { (self.geo.notch_w, self.geo.notch_h) } else { (200.0, self.geo.menu_bar_h) };
        let x = (self.geo.screen_w - w) / 2.0;
        (x - 8.0, 0.0, w + 16.0, h + 4.0)
    }

    fn in_notch(&self, x: f64, y: f64) -> bool {
        let (rx, ry, rw, rh) = self.notch_rect();
        x >= rx && x <= rx + rw && y >= ry && y <= ry + rh
    }

    fn in_notch_panel(&self, x: f64, y: f64) -> bool {
        let rx = (self.geo.screen_w - NOTCH_PANEL.0) / 2.0;
        x >= rx - 12.0 && x <= rx + NOTCH_PANEL.0 + 12.0 && y <= NOTCH_PANEL.1 + 12.0
    }

    /// Where pointing or clicking opens the notch. On Macs without a notch
    /// the island only exists while it is showing, so there is nothing to
    /// open when it isn't.
    fn notch_hot(&self, x: f64, y: f64) -> bool {
        if !self.geo.has_notch {
            let always = self.core.settings.read().notch == NotchMode::Always;
            if !always && !self.core.stats.lock().typing(Instant::now()) {
                return false;
            }
        }
        self.in_notch(x, y)
    }

    fn on_pointer(&mut self, x: f64, y: f64) {
        let (open_by, mode) = { let s = self.core.settings.read(); (s.notch_open, s.notch) };
        if open_by != OpenBy::Point || mode == NotchMode::Off {
            self.notch_open_at = None;
            return;
        }
        if !self.notch_open {
            if self.notch_hot(x, y) {
                self.notch_open_at.get_or_insert(Instant::now() + Duration::from_millis(120));
            } else {
                self.notch_open_at = None;
            }
        } else if self.in_notch_panel(x, y) {
            self.notch_close_at = None;
        } else {
            self.notch_close_at.get_or_insert(Instant::now() + Duration::from_millis(250));
        }
    }

    fn set_notch_open(&mut self, open: bool) {
        self.notch_open_at = None;
        self.notch_close_at = None;
        if self.notch_open == open {
            return;
        }
        self.notch_open = open;
        *self.core.overlay_rect.lock() = open.then(|| ((self.geo.screen_w - NOTCH_PANEL.0) / 2.0, 0.0, NOTCH_PANEL.0, NOTCH_PANEL.1));
        clog!("notch {} (pointer {:?})", if open { "open" } else { "close" }, self.mouse);
        if let Some(w) = self.ui.window(View::Notch) {
            let _ = w.set_ignore_cursor_events(!open);
        }
        self.ui.call(View::Notch, "expand", &json!(open));
    }

    /// Show or hide the overlays to match settings and the current app.
    fn sync_overlays(&mut self, target: &EventLoopWindowTarget<UserEvent>) {
        let s = self.core.settings.read().clone();
        let fullscreen = self.core.env.read().fullscreen;
        // The window stays up even when the live notch is Off, so notices
        // (sound on/off, rest reminder, shortcuts) still have somewhere to
        // appear; the page draws nothing else in that mode.
        let notch_visible = s.notch_fullscreen || !fullscreen;
        if self.notch_open && (s.notch == NotchMode::Off || s.notch_open == OpenBy::Never) {
            self.set_notch_open(false);
        }
        if s.notch_open != OpenBy::Point {
            self.notch_open_at = None;
        }
        let was = self.ui.window(View::Notch).is_some_and(|w| w.is_visible());
        if was != notch_visible {
            clog!("notch overlay {} (mode {:?}, fullscreen {fullscreen}, show in full screen {})",
                if notch_visible { "shown" } else { "hidden" }, s.notch, s.notch_fullscreen);
        }
        if notch_visible {
            let w = self.ui.ensure(View::Notch, target, &self.proxy, &self.geo);
            w.set_outer_position(LogicalPosition::new((self.geo.screen_w - NOTCH_WIN.0) / 2.0, 0.0));
            if !w.is_visible() {
                let before = w.is_visible();
                system::show_without_focus(w.ns_window());
                clog!("notch window ordered front: visible {before} -> {} ({})", w.is_visible(), system::window_debug(w.ns_window()));
            }
        } else {
            self.set_notch_open(false);
            self.hide(View::Notch);
        }
        if s.mini_keyboard {
            self.ui.ensure(View::Keyboard, target, &self.proxy, &self.geo);
        }
        self.sync_keyboard();
        let wants = (notch_visible && s.notch != NotchMode::Off && s.notch_open == OpenBy::Point)
            || (s.mini_keyboard && s.mini_position == KbPosition::Cursor);
        self.core.want_moves.store(wants, Ordering::Relaxed);
    }

    fn sync_keyboard(&self) {
        let s = self.core.settings.read();
        let Some(w) = self.ui.window(View::Keyboard) else { return };
        let show = s.mini_keyboard
            && (s.mini_position == KbPosition::Corner || self.keyboard_until.is_some_and(|t| t > Instant::now()));
        if show && s.mini_position == KbPosition::Corner {
            let y = system::visible_bottom() - KEYBOARD_SIZE.1 - 16.0;
            w.set_outer_position(LogicalPosition::new(self.geo.screen_w - KEYBOARD_SIZE.0 - 16.0, y));
        }
        if show != w.is_visible() {
            if show && s.mini_position == KbPosition::Cursor {
                drop(s);
                self.follow_cursor();
            }
            if show {
                system::show_without_focus(w.ns_window());
            } else {
                w.set_visible(false);
            }
        }
    }

    fn follow_cursor(&self) {
        let s = self.core.settings.read();
        if !s.mini_keyboard || s.mini_position != KbPosition::Cursor {
            return;
        }
        if let Some(w) = self.ui.window(View::Keyboard) {
            let (x, y) = self.mouse;
            let x = (x + 18.0).min(self.geo.screen_w - KEYBOARD_SIZE.0 - 4.0);
            let y = if y + 26.0 + KEYBOARD_SIZE.1 > system::visible_bottom() { y - KEYBOARD_SIZE.1 - 12.0 } else { y + 26.0 };
            w.set_outer_position(LogicalPosition::new(x, y));
        }
    }

    // ---------- timers ----------

    /// Periodic work; returns when to wake next.
    fn tick(&mut self, target: &EventLoopWindowTarget<UserEvent>) -> Instant {
        let now = Instant::now();

        if self.notch_open_at.is_some_and(|t| now >= t) {
            self.set_notch_open(true);
        }
        if self.notch_close_at.is_some_and(|t| now >= t) {
            self.set_notch_open(false);
        }

        // Live notch: words per minute and output level while typing.
        let (typing, wpm) = {
            let mut st = self.core.stats.lock();
            (st.typing(now), st.wpm(now))
        };
        let level = self.core.engine.level();
        let live = typing;
        if live || self.notch_was_live {
            self.ui.call(View::Notch, "live", &json!({ "typing": typing, "wpm": wpm, "level": level }));
            self.notch_was_live = live;
        }
        if self.keyboard_until.is_some_and(|t| now >= t) {
            self.keyboard_until = None;
            self.sync_keyboard();
        }

        if now.duration_since(self.last_poll) >= Duration::from_secs(1) {
            self.last_poll = now;
            self.poll_environment(target);
        }
        if now.duration_since(self.last_save) >= Duration::from_secs(30) {
            self.last_save = now;
            self.core.stats.lock().save();
            self.core.surprise_if_new_day();
            self.push_state();
        }
        if self.last_update_check.is_none_or(|t| now.duration_since(t) >= Duration::from_secs(12 * 3600)) {
            self.last_update_check = Some(now);
            self.check_for_update();
        }

        let busy = live || self.notch_open_at.is_some() || self.notch_close_at.is_some() || self.keyboard_until.is_some();
        now + if busy { Duration::from_millis(50) } else { Duration::from_millis(500) }
    }

    fn poll_environment(&mut self, target: &EventLoopWindowTarget<UserEvent>) {
        let permission = system::has_input_monitoring();
        if permission != self.permission {
            clog!("input monitoring permission {} -> {}", self.permission, permission);
            self.permission = permission;
            if permission {
                // A tap made before permission was granted keeps getting no
                // keys, so start fresh, as macOS itself suggests.
                self.core.stats.lock().save();
                relaunch();
            }
            self.show(View::Onboard, target);
            self.push_state();
        }
        let geo = system::notch_geometry();
        if (geo.screen_w, geo.notch_w, geo.notch_h, geo.has_notch) != (self.geo.screen_w, self.geo.notch_w, self.geo.notch_h, self.geo.has_notch) {
            clog!("screen changed: {:?}", geo);
            self.geo = geo;
            self.core.screen_w.store(geo.screen_w.to_bits(), Ordering::Relaxed);
            self.set_notch_open(false);
            if let Some(w) = self.ui.window(View::Notch) {
                w.set_outer_position(LogicalPosition::new((geo.screen_w - NOTCH_WIN.0) / 2.0, 0.0));
            }
            self.push_state();
        }
        let front = system::frontmost_app();
        let notch_h = if self.geo.has_notch { self.geo.notch_h } else { 0.0 };
        let fullscreen = front.as_ref().is_some_and(|f| f.pid != std::process::id() as i32 && system::frontmost_is_fullscreen(f.pid, notch_h));
        let env = Env { in_call: system::microphone_in_use(), headphones: system::headphones_connected(), front, fullscreen };
        let fullscreen_changed = self.core.env.read().fullscreen != env.fullscreen;
        self.core.set_env(env);
        if fullscreen_changed {
            self.sync_overlays(target);
        }
        let device = system::default_output_device();
        if device != self.output_device {
            self.output_device = device;
            self.core.engine.restart();
        }
    }

    /// Optional update feed: set CLANKER_UPDATE_FEED to a URL returning
    /// {"version": "1.4.0", "url": "https://..."}.
    fn check_for_update(&mut self) {
        let Ok(feed) = std::env::var("CLANKER_UPDATE_FEED") else { return };
        let proxy = self.proxy.clone();
        std::thread::spawn(move || {
            let Ok(out) = std::process::Command::new("curl").args(["-fsSL", "--max-time", "10", &feed]).output() else { return };
            let Ok(v) = serde_json::from_slice::<Value>(&out.stdout) else { return };
            if let (Some(ver), Some(url)) = (v["version"].as_str(), v["url"].as_str()) {
                if newer(ver, ui::VERSION) {
                    let _ = proxy.send_event(UserEvent::Ipc(View::Panel, json!({"t": "__update", "v": ver, "u": url}).to_string()));
                }
            }
        });
    }
}

fn newer(a: &str, b: &str) -> bool {
    let parse = |s: &str| s.split('.').map(|p| p.parse::<u32>().unwrap_or(0)).collect::<Vec<_>>();
    parse(a) > parse(b)
}

fn relaunch() {
    if let Some(path) = system::app_bundle_path() {
        let _ = std::process::Command::new("sh")
            .args(["-c", &format!("sleep 0.5; open \"{path}\"")])
            .spawn();
    }
    std::process::exit(0);
}

/// The standard Mac menu bar: app, Edit (for text fields) and Window menus.
fn app_menu() -> Menu {
    let cmd = |code| Some(Accelerator::new(Modifiers::META, code));
    let about = AboutMetadata {
        name: Some("Clanker".into()),
        version: Some(ui::VERSION.into()),
        comments: Some("The sound of a proper switch, for the keyboard you already have.".into()),
        ..Default::default()
    };
    let app = Submenu::with_items(
        "Clanker",
        true,
        &[
            &PredefinedMenuItem::about(Some("About Clanker"), Some(about)),
            &PredefinedMenuItem::separator(),
            &MenuItem::with_id("settings", "Settings…", true, cmd(Code::Comma)),
            &PredefinedMenuItem::separator(),
            &PredefinedMenuItem::services(None),
            &PredefinedMenuItem::separator(),
            &PredefinedMenuItem::hide(Some("Hide Clanker")),
            &PredefinedMenuItem::hide_others(None),
            &PredefinedMenuItem::show_all(None),
            &PredefinedMenuItem::separator(),
            &MenuItem::with_id("quit", "Quit Clanker", true, cmd(Code::KeyQ)),
        ],
    )
    .expect("app menu");
    let edit = Submenu::with_items(
        "Edit",
        true,
        &[
            &PredefinedMenuItem::undo(None),
            &PredefinedMenuItem::redo(None),
            &PredefinedMenuItem::separator(),
            &PredefinedMenuItem::cut(None),
            &PredefinedMenuItem::copy(None),
            &PredefinedMenuItem::paste(None),
            &PredefinedMenuItem::select_all(None),
        ],
    )
    .expect("edit menu");
    let window = Submenu::with_items(
        "Window",
        true,
        &[
            &PredefinedMenuItem::minimize(None),
            &PredefinedMenuItem::close_window(None),
            &PredefinedMenuItem::separator(),
            &PredefinedMenuItem::bring_all_to_front(None),
        ],
    )
    .expect("window menu");
    window.set_as_windows_menu_for_nsapp();
    Menu::with_items(&[&app, &edit, &window]).expect("menu bar")
}

/// Login items are started with this flag by `set_open_at_login`, so a
/// login launch stays quiet in the menu bar instead of opening a window.
fn launched_at_login() -> bool {
    std::env::args().any(|a| a == "--login")
}

/// The menu bar glyph: Clanker's keycap with its C monogram, as a template image.
fn keycap_icon() -> tray_icon::Icon {
    tray_icon::Icon::from_rgba(keycap_rgba(), GLYPH as u32, GLYPH as u32).expect("icon")
}

const GLYPH: usize = 36;

fn keycap_rgba() -> Vec<u8> {
    const S: usize = GLYPH;
    let rrect = |x: f32, y: f32, (x0, y0, x1, y1): (f32, f32, f32, f32), r: f32| {
        let cx = x.clamp(x0 + r, x1 - r);
        let cy = y.clamp(y0 + r, y1 - r);
        x >= x0 && x <= x1 && y >= y0 && y <= y1 && (x - cx).powi(2) + (y - cy).powi(2) <= r * r
    };
    let mut rgba = vec![0u8; S * S * 4];
    for y in 0..S {
        for x in 0..S {
            // 4x supersampling for smooth edges.
            let mut cover = 0.0;
            for sy in 0..4 {
                for sx in 0..4 {
                    let (px, py) = (x as f32 + (sx as f32 + 0.5) / 4.0, y as f32 + (sy as f32 + 0.5) / 4.0);
                    // Solid keycap with the "C" monogram cut out of it.
                    let cap = rrect(px, py, (3.0, 4.0, 33.0, 33.0), 8.0);
                    let (dx, dy) = (px - 17.0, py - 18.5);
                    let d = (dx * dx + dy * dy).sqrt();
                    let gap = dx > 0.0 && dy.abs() < dx * 1.05; // the C opens to the right
                    let c = (d - 7.0).abs() <= 2.0 && !gap;
                    let wave = ((px - 23.2).powi(2) + (py - 18.5).powi(2)).sqrt() <= 1.7;
                    if cap && !c && !wave {
                        cover += 1.0 / 16.0;
                    }
                }
            }
            rgba[(y * S + x) * 4 + 3] = (cover * 255.0) as u8;
        }
    }
    rgba
}

/// `clanker --demo`: type a sentence through the engine without any UI.
fn demo() {
    let engine = audio::engine::Engine::start(audio::engine::ToneParams::from_pad(0.0, 0.0, 0.75, false));
    let id = std::env::args().skip_while(|a| a != "--demo").nth(1).unwrap_or_else(|| "creme".into());
    let bank = audio::bank::Bank::builtin(&id).expect("unknown switch");
    let mut last = [[usize::MAX; 2]; 3];
    let mut peak = 0f32;
    for (i, ch) in "hello world, press any key".chars().enumerate() {
        let kc: u16 = match ch {
            ' ' => 49,
            ',' => 43,
            c => "asdfhgzxcv bqweryt".find(c).map(|i| i as u16).unwrap_or(40),
        };
        let k = keymap::info_for_keycode(kc);
        let r = ((i as f32) * 0.618) % 1.0;
        if let Some(c) = bank.pick(k.class, false, &mut last, r) {
            engine.play(c, 1.0, k.pan() * 0.75, k.voice());
        }
        std::thread::sleep(Duration::from_millis(60));
        if let Some(c) = bank.pick(k.class, true, &mut last, 1.0 - r) {
            engine.play(c, 1.0, k.pan() * 0.75, k.voice());
        }
        std::thread::sleep(Duration::from_millis(70));
        peak = peak.max(engine.level());
    }
    std::thread::sleep(Duration::from_millis(400));
    println!("played {id}; output peak {peak:.3}");
}

#[cfg(test)]
mod tests {
    #[test]
    fn menu_bar_glyph_is_drawn() {
        let px = super::keycap_rgba();
        let rows: Vec<String> = px
            .chunks(super::GLYPH * 4)
            .map(|r| r.chunks(4).map(|p| match p[3] { 0..=40 => ' ', 41..=200 => '+', _ => '#' }).collect())
            .collect();
        println!("{}", rows.join("\n"));
        let filled = px.chunks(4).filter(|p| p[3] > 200).count();
        assert!(filled > 400 && filled < 1100, "{filled}");
    }
}
