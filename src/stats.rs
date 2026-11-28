//! Daily key counts, best speed and live words per minute. Plain totals,
//! never what was typed, kept in ~/Library/Application Support/Clanker.

use std::collections::{BTreeMap, VecDeque};
use std::time::{Duration, Instant};

use chrono::{Datelike, Local, NaiveDate};
use serde::{Deserialize, Serialize};

use crate::settings::support_dir;

const WPM_WINDOW: Duration = Duration::from_secs(10);
/// Typing counts as "live" for this long after the last key.
const LIVE_FOR: Duration = Duration::from_millis(1600);
const REST_AFTER_MINUTES: u32 = 50;
const BREAK_RESETS_AFTER: Duration = Duration::from_secs(5 * 60);

#[derive(Default, Serialize, Deserialize)]
struct Stored {
    days: BTreeMap<NaiveDate, u64>,
    best_wpm: u32,
}

pub struct Stats {
    stored: Stored,
    recent: VecDeque<Instant>,
    last_key: Option<Instant>,
    dirty: bool,
    // Rest reminder: minutes with typing since the last real break.
    active_minutes: u32,
    minute_mark: Option<Instant>,
}

#[derive(Serialize)]
pub struct StatsView {
    pub today: u64,
    pub week: u64,
    pub best_wpm: u32,
    /// Last 14 days, oldest first.
    pub days: Vec<(String, u64)>,
}

impl Stats {
    fn path() -> std::path::PathBuf {
        support_dir().join("stats.json")
    }

    pub fn load() -> Stats {
        let stored = std::fs::read(Self::path())
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default();
        Stats { stored, recent: VecDeque::new(), last_key: None, dirty: false, active_minutes: 0, minute_mark: None }
    }

    pub fn save(&mut self) {
        if !self.dirty {
            return;
        }
        if let Ok(json) = serde_json::to_vec(&self.stored) {
            let _ = std::fs::write(Self::path(), json);
            self.dirty = false;
        }
    }

    /// Count one key press. Returns true when the rest reminder is due.
    pub fn key_down(&mut self, now: Instant) -> bool {
        *self.stored.days.entry(Local::now().date_naive()).or_default() += 1;
        self.dirty = true;
        if let Some(prev) = self.last_key {
            if now.duration_since(prev) > BREAK_RESETS_AFTER {
                self.active_minutes = 0;
                self.minute_mark = None;
            }
        }
        self.last_key = Some(now);
        self.recent.push_back(now);
        self.trim(now);
        let wpm = self.wpm(now);
        if wpm > self.stored.best_wpm && self.recent.len() >= 25 {
            self.stored.best_wpm = wpm;
        }
        let mark = *self.minute_mark.get_or_insert(now);
        if now.duration_since(mark) >= Duration::from_secs(60) {
            self.minute_mark = Some(now);
            self.active_minutes += 1;
            if self.active_minutes >= REST_AFTER_MINUTES {
                self.active_minutes = 0;
                return true;
            }
        }
        false
    }

    fn trim(&mut self, now: Instant) {
        while self.recent.front().is_some_and(|t| now.duration_since(*t) > WPM_WINDOW) {
            self.recent.pop_front();
        }
    }

    /// Words per minute over the last ten seconds (five keys per word).
    pub fn wpm(&mut self, now: Instant) -> u32 {
        self.trim(now);
        if self.recent.len() < 2 {
            return 0;
        }
        let span = now.duration_since(self.recent[0]).as_secs_f32().max(2.0);
        (self.recent.len() as f32 / 5.0 / (span / 60.0)).round() as u32
    }

    pub fn typing(&self, now: Instant) -> bool {
        self.last_key.is_some_and(|t| now.duration_since(t) < LIVE_FOR)
    }

    pub fn today(&self) -> u64 {
        self.stored.days.get(&Local::now().date_naive()).copied().unwrap_or(0)
    }

    pub fn view(&self) -> StatsView {
        let today = Local::now().date_naive();
        let days: Vec<(String, u64)> = (0..14)
            .rev()
            .map(|ago| {
                let d = today - chrono::Days::new(ago);
                let label = d.weekday().to_string().chars().next().unwrap_or(' ').to_string();
                (label, self.stored.days.get(&d).copied().unwrap_or(0))
            })
            .collect();
        let week = days.iter().rev().take(7).map(|(_, n)| n).sum();
        StatsView { today: self.today(), week, best_wpm: self.stored.best_wpm, days }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fresh() -> Stats {
        Stats { stored: Stored::default(), recent: VecDeque::new(), last_key: None, dirty: false, active_minutes: 0, minute_mark: None }
    }

    #[test]
    fn wpm_from_steady_typing() {
        let mut s = fresh();
        let start = Instant::now();
        // 60 keys over 10 s = 12 words in 1/6 minute = 72 wpm
        for i in 0..60 {
            s.key_down(start + Duration::from_millis(i * 166));
        }
        let wpm = s.wpm(start + Duration::from_millis(59 * 166));
        assert!((65..=80).contains(&wpm), "{wpm}");
    }

    #[test]
    fn counts_today_and_fourteen_day_view() {
        let mut s = fresh();
        for _ in 0..3 {
            s.key_down(Instant::now());
        }
        let v = s.view();
        assert_eq!(v.today, 3);
        assert_eq!(v.days.len(), 14);
        assert_eq!(v.days.last().unwrap().1, 3);
    }
}
