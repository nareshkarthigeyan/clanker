//! Windows and their web views. Every view is a page in `ui/`, served from
//! the binary over the `clanker://` scheme, talking to Rust over IPC.

use std::borrow::Cow;
use std::collections::HashMap;

use serde_json::{Value, json};
use tao::dpi::{LogicalPosition, LogicalSize};
use tao::event_loop::{EventLoopProxy, EventLoopWindowTarget};
use tao::platform::macos::{WindowBuilderExtMacOS, WindowExtMacOS};
use tao::window::{Window, WindowBuilder, WindowId};
use wry::http::{Response, header::CONTENT_TYPE};
use wry::{WebView, WebViewBuilder};

use crate::core::{Core, Status, UserEvent};
use crate::profiles::PROFILES;
use crate::system::{self, NotchGeometry};

pub const VERSION: &str = env!("CARGO_PKG_VERSION");

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum View {
    Panel,
    Settings,
    Onboard,
    Notch,
    Keyboard,
}

impl View {
    fn page(self) -> &'static str {
        match self {
            View::Panel => "panel.html",
            View::Settings => "settings.html",
            View::Onboard => "onboard.html",
            View::Notch => "notch.html",
            View::Keyboard => "keyboard.html",
        }
    }
}

/// Size of the notch overlay window; the visible shape is drawn inside it.
/// The overlay window is exactly the expanded panel, so it never covers
/// anything beyond what it draws.
pub const NOTCH_WIN: (f64, f64) = (600.0, 252.0);
pub const PANEL_SIZE: (f64, f64) = (360.0, 580.0);
pub const KEYBOARD_SIZE: (f64, f64) = (300.0, 112.0);

fn asset(path: &str) -> Option<(&'static [u8], &'static str)> {
    let html = "text/html; charset=utf-8";
    Some(match path {
        "panel.html" => (include_bytes!("../ui/panel.html"), html),
        "settings.html" => (include_bytes!("../ui/settings.html"), html),
        "onboard.html" => (include_bytes!("../ui/onboard.html"), html),
        "notch.html" => (include_bytes!("../ui/notch.html"), html),
        "keyboard.html" => (include_bytes!("../ui/keyboard.html"), html),
        "common.css" => (include_bytes!("../ui/common.css"), "text/css"),
        "common.js" => (include_bytes!("../ui/common.js"), "text/javascript"),
        "icon.png" => (include_bytes!("../assets/icon.png"), "image/png"),
        _ => return None,
    })
}

pub struct Ui {
    pub windows: HashMap<View, (Window, WebView)>,
}

impl Ui {
    pub fn new() -> Ui {
        Ui { windows: HashMap::new() }
    }

    pub fn view_for(&self, id: WindowId) -> Option<View> {
        self.windows.iter().find(|(_, (w, _))| w.id() == id).map(|(v, _)| *v)
    }

    pub fn window(&self, v: View) -> Option<&Window> {
        self.windows.get(&v).map(|(w, _)| w)
    }

    /// Create a view's window if needed and return it.
    pub fn ensure(
        &mut self,
        view: View,
        target: &EventLoopWindowTarget<UserEvent>,
        proxy: &EventLoopProxy<UserEvent>,
        geo: &NotchGeometry,
    ) -> &Window {
        if !self.windows.contains_key(&view) {
            let window = build_window(view, target, geo);
            let proxy = proxy.clone();
            let webview = WebViewBuilder::new()
                .with_custom_protocol("clanker".into(), |_id, req| {
                    let path = req.uri().path().trim_start_matches('/').to_string();
                    match asset(&path) {
                        Some((body, mime)) => Response::builder()
                            .header(CONTENT_TYPE, mime)
                            .body(Cow::Borrowed(body))
                            .unwrap(),
                        None => Response::builder().status(404).body(Cow::Borrowed(&b""[..])).unwrap(),
                    }
                })
                .with_url(format!("clanker://localhost/{}", view.page()))
                .with_transparent(true)
                .with_accept_first_mouse(true)
                .with_devtools(cfg!(debug_assertions))
                .with_ipc_handler(move |req| {
                    let _ = proxy.send_event(UserEvent::Ipc(view, req.body().clone()));
                })
                .build(&window)
                .expect("create web view");
            if matches!(view, View::Notch | View::Keyboard) {
                system::make_overlay(window.ns_window(), if view == View::Notch { 27 } else { 26 });
                let _ = window.set_ignore_cursor_events(true);
            }
            self.windows.insert(view, (window, webview));
        }
        &self.windows[&view].0
    }

    pub fn eval(&self, view: View, js: &str) {
        if let Some((_, wv)) = self.windows.get(&view) {
            let _ = wv.evaluate_script(js);
        }
    }

    pub fn call(&self, view: View, func: &str, arg: &Value) {
        self.eval(view, &format!("window.clanker && clanker.{func}({arg})"));
    }

    pub fn broadcast(&self, func: &str, arg: &Value) {
        let js = format!("window.clanker && clanker.{func}({arg})");
        for (_, wv) in self.windows.values() {
            let _ = wv.evaluate_script(&js);
        }
    }
}

fn build_window(view: View, target: &EventLoopWindowTarget<UserEvent>, geo: &NotchGeometry) -> Window {
    let overlay = |size: (f64, f64)| {
        WindowBuilder::new()
            .with_title("Clanker")
            .with_decorations(false)
            .with_transparent(true)
            .with_resizable(false)
            .with_always_on_top(true)
            .with_visible_on_all_workspaces(true)
            .with_has_shadow(false)
            .with_focused(false)
            .with_focusable(false)
            .with_visible(false)
            .with_inner_size(LogicalSize::new(size.0, size.1))
    };
    let titled = |w: f64, h: f64| {
        WindowBuilder::new()
            .with_title("Clanker")
            .with_inner_size(LogicalSize::new(w, h))
            .with_min_inner_size(LogicalSize::new(w * 0.8, h * 0.8))
            .with_titlebar_transparent(true)
            .with_title_hidden(true)
            .with_fullsize_content_view(true)
            .with_transparent(true)
            .with_visible(false)
    };
    let builder = match view {
        View::Panel => WindowBuilder::new()
            .with_title("Clanker")
            .with_decorations(false)
            .with_transparent(true)
            .with_resizable(false)
            .with_always_on_top(true)
            .with_has_shadow(true)
            .with_visible(false)
            .with_inner_size(LogicalSize::new(PANEL_SIZE.0, PANEL_SIZE.1)),
        View::Settings => titled(720.0, 540.0),
        View::Onboard => titled(520.0, 560.0).with_resizable(false),
        View::Notch => overlay(NOTCH_WIN)
            .with_position(LogicalPosition::new((geo.screen_w - NOTCH_WIN.0) / 2.0, 0.0)),
        View::Keyboard => overlay(KEYBOARD_SIZE).with_visible(false),
    };
    builder.build(target).expect("create window")
}

/// Everything the views need to draw, in one JSON object.
pub fn state(core: &Core, geo: &NotchGeometry, permission: bool, update: &Option<(String, String)>) -> Value {
    let s = core.settings.read().clone();
    let env = core.env.read().clone();
    let status = core.status();
    let stats = core.stats.lock().view();
    let playing = match &status {
        Status::Playing { profile, .. } => Some(profile.clone()),
        _ => None,
    };
    let mut profiles: Vec<Value> = PROFILES
        .iter()
        .map(|p| {
            json!({"id": p.id, "name": p.name, "kind": p.kind, "feel": p.feel, "color": p.color, "blurb": p.blurb})
        })
        .collect();
    for m in crate::memes::MEMES {
        profiles.push(json!({"id": m.id, "name": m.name, "kind": "meme", "feel": "meme", "color": m.color, "blurb": m.blurb}));
    }
    for p in &s.packs {
        profiles.push(json!({
            "id": format!("pack:{}", p.id), "name": p.name, "kind": "custom", "feel": "custom",
            "color": "#FFB27A", "blurb": "Your own sounds."
        }));
    }
    json!({
        "settings": s,
        "status": match (&status, s.gamble) {
            _ if !permission => "Needs Input Monitoring".to_string(),
            (Status::Playing { .. }, true) => format!("{} · gambling {}%", status.line(), (s.gamble_chance * 1000.0).round() / 10.0),
            _ => status.line(),
        },
        "playing": playing,
        "profiles": profiles,
        "stats": stats,
        "env": {
            "app": env.front.as_ref().map(|f| f.name.clone()),
            "inCall": env.in_call,
            "headphones": env.headphones,
            "fullscreen": env.fullscreen,
        },
        "geo": geo,
        "permission": permission,
        "version": VERSION,
        "update": update.as_ref().map(|(v, url)| json!({"version": v, "url": url})),
    })
}
