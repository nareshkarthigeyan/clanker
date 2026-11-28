//! A small diagnostic log at ~/Library/Logs/Clanker/clanker.log.
//! It records state changes (notch, overlays, haptics, settings), never
//! keystrokes or anything typed.

use std::io::Write;
use std::path::PathBuf;
use std::sync::OnceLock;

use parking_lot::Mutex;

const MAX_BYTES: u64 = 512 * 1024;

fn file() -> &'static Mutex<Option<PathBuf>> {
    static F: OnceLock<Mutex<Option<PathBuf>>> = OnceLock::new();
    F.get_or_init(|| {
        let dir = dirs::home_dir().map(|h| h.join("Library/Logs/Clanker"));
        let path = dir.and_then(|d| std::fs::create_dir_all(&d).ok().map(|_| d.join("clanker.log")));
        Mutex::new(path)
    })
}

pub fn write(msg: &str) {
    if cfg!(test) {
        return;
    }
    let guard = file().lock();
    let Some(path) = guard.as_ref() else { return };
    if std::fs::metadata(path).is_ok_and(|m| m.len() > MAX_BYTES) {
        let _ = std::fs::rename(path, path.with_extension("old.log"));
    }
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(path) {
        let _ = writeln!(f, "{} {msg}", chrono::Local::now().format("%H:%M:%S%.3f"));
    }
}

#[macro_export]
macro_rules! clog {
    ($($arg:tt)*) => { $crate::log::write(&format!($($arg)*)) };
}
