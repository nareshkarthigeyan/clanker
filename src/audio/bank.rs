//! Sample banks. Built-in switches are one FLAC of fixed-length slots;
//! user packs are folders of numbered files (down1.wav, up1.wav, space1.wav ...).

use std::collections::HashMap;
use std::path::Path;
use std::sync::Arc;

use super::decode::{SOURCE_RATE, decode_mono};
use crate::profiles;

/// Samples per slot in the built-in banks (180 ms at 44.1 kHz).
pub const SLOT: usize = 7938;
/// Variations per key class in the built-in banks.
const KEY: usize = 5;
const WIDE: usize = 2;
const MOD: usize = 3;

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum KeyClass {
    Key,
    Wide,
    Mod,
}

impl KeyClass {
    fn index(self) -> usize {
        self as usize
    }
}

#[derive(Clone)]
pub struct Clip {
    pub data: Arc<Vec<f32>>,
    pub start: usize,
    pub len: usize,
}

pub struct Bank {
    /// [class][up as usize] -> variations
    clips: [[Vec<Clip>; 2]; 3],
}

impl Bank {
    pub fn builtin(id: &str) -> Result<Bank, String> {
        let bytes = profiles::builtin_flac(id).ok_or_else(|| format!("unknown switch {id}"))?;
        let data = Arc::new(decode_mono(bytes.to_vec(), Some("flac"))?);
        // Leave 2 ms off the end of each slot, as the original does.
        let len = SLOT - (0.002 * SOURCE_RATE as f32) as usize;
        let slot = |i: usize| Clip { data: data.clone(), start: i * SLOT, len };
        let group = |base: usize, n: usize| -> [Vec<Clip>; 2] {
            [(0..n).map(|i| slot(base + i)).collect(), (0..n).map(|i| slot(base + n + i)).collect()]
        };
        let bank = Bank {
            clips: [group(0, KEY), group(2 * KEY, WIDE), group(2 * (KEY + WIDE), MOD)],
        };
        let needed = 2 * (KEY + WIDE + MOD) * SLOT;
        if data.len() < needed {
            return Err(format!("{id}: bank too short ({} < {needed})", data.len()));
        }
        Ok(bank)
    }

    /// A bank where every key plays one of `clips` on press and nothing on release.
    pub fn presses_only(clips: Vec<Clip>) -> Bank {
        Bank { clips: [[clips.clone(), Vec::new()], [clips.clone(), Vec::new()], [clips, Vec::new()]] }
    }

    /// The mouse bank: consecutive slots, down/up pairs per button.
    pub fn mouse() -> Result<Vec<Clip>, String> {
        let bytes = profiles::builtin_flac("mouse").ok_or("no mouse bank")?;
        let data = Arc::new(decode_mono(bytes.to_vec(), Some("flac"))?);
        let n = data.len() / SLOT;
        let len = SLOT - (0.002 * SOURCE_RATE as f32) as usize;
        Ok((0..n).map(|i| Clip { data: data.clone(), start: i * SLOT, len }).collect())
    }

    /// Load a user pack folder. Only `down*` files are required.
    pub fn from_folder(dir: &Path) -> Result<Bank, String> {
        let mut groups: HashMap<&'static str, Vec<(u32, Clip)>> = HashMap::new();
        let entries = std::fs::read_dir(dir).map_err(|e| e.to_string())?;
        for entry in entries.flatten() {
            let path = entry.path();
            let Some(stem) = path.file_stem().and_then(|s| s.to_str()) else { continue };
            let ext = path.extension().and_then(|e| e.to_str()).map(str::to_lowercase);
            if !matches!(ext.as_deref(), Some("wav" | "aif" | "aiff" | "mp3" | "m4a" | "flac" | "caf")) {
                continue;
            }
            let stem = stem.to_lowercase();
            let (prefix, num) = split_number(&stem);
            let key = match prefix {
                "down" => "down",
                "up" => "up",
                "space" => "space",
                "spaceup" => "spaceup",
                "mod" => "mod",
                "modup" => "modup",
                _ => continue,
            };
            let bytes = std::fs::read(&path).map_err(|e| e.to_string())?;
            let samples = decode_mono(bytes, ext.as_deref())
                .map_err(|e| format!("{}: {e}", path.display()))?;
            let len = samples.len();
            groups
                .entry(key)
                .or_default()
                .push((num, Clip { data: Arc::new(samples), start: 0, len }));
        }
        let mut take = |k: &str| -> Vec<Clip> {
            let mut v = groups.remove(k).unwrap_or_default();
            v.sort_by_key(|(n, _)| *n);
            v.into_iter().map(|(_, c)| c).collect()
        };
        let down = take("down");
        if down.is_empty() {
            return Err("a sound pack needs at least one down file, such as down1.wav".into());
        }
        let up = take("up");
        let space = take("space");
        let spaceup = take("spaceup");
        let modd = take("mod");
        let modup = take("modup");
        let or = |v: Vec<Clip>, fallback: &Vec<Clip>| if v.is_empty() { fallback.clone() } else { v };
        Ok(Bank {
            clips: [
                [down.clone(), up.clone()],
                [or(space, &down), or(spaceup, &up)],
                [or(modd, &down), or(modup, &up)],
            ],
        })
    }

    /// Choose a variation, never the same one twice in a row for a class.
    pub fn pick(&self, class: KeyClass, up: bool, last: &mut [[usize; 2]; 3], rnd: f32) -> Option<Clip> {
        let list = &self.clips[class.index()][up as usize];
        if list.is_empty() {
            return None;
        }
        let n = list.len();
        let mut i = ((rnd * n as f32) as usize).min(n - 1);
        let prev = &mut last[class.index()][up as usize];
        if n > 1 && i == *prev {
            i = (i + 1) % n;
        }
        *prev = i;
        Some(list[i].clone())
    }
}

fn split_number(stem: &str) -> (&str, u32) {
    let cut = stem.trim_end_matches(|c: char| c.is_ascii_digit()).len();
    (&stem[..cut], stem[cut..].parse().unwrap_or(0))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_builtin_bank_decodes_with_full_layout() {
        for p in profiles::PROFILES {
            let bank = Bank::builtin(p.id).unwrap_or_else(|e| panic!("{e}"));
            assert_eq!(bank.clips[0][0].len(), KEY);
            assert_eq!(bank.clips[1][1].len(), WIDE);
            assert_eq!(bank.clips[2][0].len(), MOD);
        }
    }

    #[test]
    fn every_switch_sounds_different() {
        let first = |id: &str| {
            let b = Bank::builtin(id).unwrap();
            let c = &b.clips[0][0][0];
            c.data[c.start..c.start + 2000].to_vec()
        };
        let mut seen: Vec<(&str, Vec<f32>)> = Vec::new();
        for p in profiles::PROFILES {
            let s = first(p.id);
            if let Some((other, _)) = seen.iter().find(|(_, o)| *o == s) {
                panic!("{} and {} decode to the same press", p.id, other);
            }
            seen.push((p.id, s));
        }
    }

    #[test]
    fn mouse_bank_has_slots() {
        assert!(Bank::mouse().unwrap().len() >= 6);
    }

    #[test]
    fn pick_never_repeats() {
        let bank = Bank::builtin("creme").unwrap();
        let mut last = [[usize::MAX; 2]; 3];
        let mut prev = None;
        for i in 0..50 {
            let c = bank.pick(KeyClass::Key, false, &mut last, 0.3).unwrap();
            if let Some(p) = prev {
                assert_ne!(p, c.start, "repeat at {i}");
            }
            prev = Some(c.start);
        }
    }

    fn write_wav(path: &Path, freq: f32, rate: u32) {
        let n = rate as usize / 10;
        let mut data = Vec::new();
        for i in 0..n {
            let v = ((i as f32 / rate as f32) * freq * std::f32::consts::TAU).sin() * 0.5;
            data.extend_from_slice(&((v * 32767.0) as i16).to_le_bytes());
        }
        let mut f = Vec::new();
        f.extend_from_slice(b"RIFF");
        f.extend_from_slice(&(36 + data.len() as u32).to_le_bytes());
        f.extend_from_slice(b"WAVEfmt ");
        f.extend_from_slice(&16u32.to_le_bytes());
        f.extend_from_slice(&1u16.to_le_bytes()); // PCM
        f.extend_from_slice(&1u16.to_le_bytes()); // mono
        f.extend_from_slice(&rate.to_le_bytes());
        f.extend_from_slice(&(rate * 2).to_le_bytes());
        f.extend_from_slice(&2u16.to_le_bytes());
        f.extend_from_slice(&16u16.to_le_bytes());
        f.extend_from_slice(b"data");
        f.extend_from_slice(&(data.len() as u32).to_le_bytes());
        f.extend_from_slice(&data);
        std::fs::write(path, f).unwrap();
    }

    #[test]
    fn user_pack_folder_loads_with_fallbacks() {
        let dir = std::env::temp_dir().join(format!("clanker-pack-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        write_wav(&dir.join("down1.wav"), 440.0, 48_000);
        write_wav(&dir.join("Down2.WAV"), 660.0, 22_050);
        write_wav(&dir.join("up1.wav"), 880.0, 44_100);
        write_wav(&dir.join("space1.wav"), 220.0, 44_100);
        std::fs::write(dir.join("notes.txt"), "ignored").unwrap();
        let bank = Bank::from_folder(&dir).unwrap();
        assert_eq!(bank.clips[0][0].len(), 2, "two letter presses");
        assert_eq!(bank.clips[0][1].len(), 1, "one release");
        assert_eq!(bank.clips[1][0].len(), 1, "space press");
        assert_eq!(bank.clips[2][0].len(), 2, "big keys fall back to letters");
        // Resampled to the engine rate: 0.1 s at any input rate is ~4410 samples.
        assert!((bank.clips[0][0][1].len as i32 - 4410).abs() < 5);
        std::fs::remove_file(dir.join("down1.wav")).unwrap();
        std::fs::remove_file(dir.join("Down2.WAV")).unwrap();
        assert!(Bank::from_folder(&dir).is_err(), "a pack without down files is refused");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn numbered_names_split() {
        assert_eq!(split_number("spaceup12"), ("spaceup", 12));
        assert_eq!(split_number("down"), ("down", 0));
    }
}
