//! Real-time mixer on a CoreAudio output stream (via cpal).
//!
//! The control side sends small commands over a lock-free channel; the audio
//! callback owns all mixing state, so nothing on the hot path blocks.

use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};
use std::thread;

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use crossbeam_channel::{Receiver, Sender, bounded, unbounded};

use super::bank::Clip;
use super::decode::SOURCE_RATE;
use super::dsp::{Biquad, Compressor, Shape, Smooth, pan_gains};

const MAX_VOICES: usize = 64;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ToneParams {
    /// Lowshelf gain at 320 Hz in dB.
    pub low_db: f32,
    /// Highshelf gain at 2600 Hz in dB.
    pub high_db: f32,
    /// Lowpass cutoff in Hz.
    pub lowpass: f32,
    /// Linear output gain before the compressor.
    pub out_gain: f32,
}

impl ToneParams {
    /// The original mapping: x is Thock(-1)..Clack(+1), y is Warm(-1)..Bright(+1).
    pub fn from_pad(x: f32, y: f32, volume: f32, soft: bool) -> Self {
        ToneParams {
            low_db: -8.0 * x,
            high_db: 7.0 * x + 3.0 * y,
            lowpass: if y < 0.0 { 18_000.0 * 2f32.powf(2.6 * y) } else { 18_000.0 },
            out_gain: volume * volume * 2.2 * if soft { 0.4 } else { 1.0 },
        }
    }
}

enum Cmd {
    Play { clip: Clip, gain: f32, pan: f32, rate: f32, choke: bool },
    Tone(ToneParams),
    Ambience(Option<Arc<Vec<f32>>>),
    AmbienceGain(f32),
}

#[derive(Clone)]
pub struct Engine {
    tx: Sender<Cmd>,
    restart: Sender<()>,
    level: Arc<AtomicU32>,
    /// Sounds sent to the mixer, for tests and diagnostics.
    pub plays: Arc<std::sync::atomic::AtomicUsize>,
}

impl Engine {
    pub fn start(initial: ToneParams) -> Engine {
        let (tx, rx) = bounded::<Cmd>(1024);
        let (restart, restart_rx) = unbounded::<()>();
        let level = Arc::new(AtomicU32::new(0));
        let lvl = level.clone();
        thread::Builder::new()
            .name("clanker-audio".into())
            .spawn(move || audio_thread(rx, restart_rx, lvl, initial))
            .expect("spawn audio thread");
        Engine { tx, restart, level, plays: Default::default() }
    }

    pub fn play(&self, clip: Clip, gain: f32, pan: f32, rate: f32) {
        self.play_ex(clip, gain, pan, rate, false);
    }

    /// `choke`: fade out any other choking sound still playing (memes), so
    /// fast typing stays "huzz huzz huzz" instead of a pile-up.
    pub fn play_ex(&self, clip: Clip, gain: f32, pan: f32, rate: f32, choke: bool) {
        self.plays.fetch_add(1, Ordering::Relaxed);
        let _ = self.tx.try_send(Cmd::Play { clip, gain, pan, rate, choke });
    }
    pub fn set_tone(&self, p: ToneParams) {
        let _ = self.tx.try_send(Cmd::Tone(p));
    }
    pub fn set_ambience(&self, loop_samples: Option<Arc<Vec<f32>>>) {
        let _ = self.tx.try_send(Cmd::Ambience(loop_samples));
    }
    pub fn set_ambience_gain(&self, g: f32) {
        let _ = self.tx.try_send(Cmd::AmbienceGain(g));
    }
    /// Re-open the default output device (after headphones are plugged in, etc).
    pub fn restart(&self) {
        let _ = self.restart.send(());
    }
    /// Smoothed output peak, 0..1, for the notch level meter.
    pub fn level(&self) -> f32 {
        f32::from_bits(self.level.load(Ordering::Relaxed))
    }
}

fn audio_thread(rx: Receiver<Cmd>, restart: Receiver<()>, level: Arc<AtomicU32>, initial: ToneParams) {
    let mut tone = initial;
    let mut ambience: (Option<Arc<Vec<f32>>>, f32) = (None, 0.5);
    loop {
        let stream = open_stream(rx.clone(), level.clone(), tone, ambience.clone());
        if let Err(e) = &stream {
            eprintln!("clanker: audio output unavailable: {e}");
        }
        // Block until asked to reopen; while waiting, remember the latest
        // state so a reopened stream resumes where it was.
        if restart.recv().is_err() {
            return;
        }
        while restart.try_recv().is_ok() {}
        if let Ok((_, state)) = stream {
            let s = state.lock();
            tone = s.0;
            ambience = s.1.clone();
        }
    }
}

type Shared = Arc<parking_lot::Mutex<(ToneParams, (Option<Arc<Vec<f32>>>, f32))>>;

fn open_stream(
    rx: Receiver<Cmd>,
    level: Arc<AtomicU32>,
    tone: ToneParams,
    ambience: (Option<Arc<Vec<f32>>>, f32),
) -> Result<(cpal::Stream, Shared), String> {
    let host = cpal::default_host();
    let device = host.default_output_device().ok_or("no output device")?;
    let supported = device.default_output_config().map_err(|e| e.to_string())?;
    let mut config = supported.config();
    // About 128 frames, as in the original's "next 128 audio frames".
    config.buffer_size = cpal::BufferSize::Fixed(128);
    let channels = config.channels as usize;
    let rate = config.sample_rate as f32;
    let shared: Shared = Arc::new(parking_lot::Mutex::new((tone, ambience.clone())));
    let make_mixer = || {
        let mut m = Mixer::new(rate, tone, shared.clone());
        m.amb_level = ambience.1;
        m.set_ambience(ambience.0.clone());
        m
    };
    let mixer = make_mixer();

    let build = |cfg: cpal::StreamConfig, mut mixer: Mixer, rx: Receiver<Cmd>, level: Arc<AtomicU32>| {
        device.build_output_stream::<f32, _, _>(
            cfg,
            move |out: &mut [f32], _| {
                while let Ok(cmd) = rx.try_recv() {
                    mixer.apply(cmd);
                }
                let peak = mixer.render(out, channels);
                let prev = f32::from_bits(level.load(Ordering::Relaxed));
                let next = if peak > prev { peak } else { prev * 0.92 };
                level.store(next.to_bits(), Ordering::Relaxed);
            },
            |e| eprintln!("clanker: audio stream error: {e}"),
            None,
        )
    };
    let stream = match build(config.clone(), mixer, rx.clone(), level.clone()) {
        Ok(s) => s,
        Err(_) => {
            // Some devices refuse a fixed buffer size; fall back to the default.
            config.buffer_size = cpal::BufferSize::Default;
            build(config, make_mixer(), rx, level).map_err(|e| e.to_string())?
        }
    };
    stream.play().map_err(|e| e.to_string())?;
    Ok((stream, shared))
}

struct Voice {
    clip: Clip,
    pos: f64,
    step: f64,
    gl: f32,
    gr: f32,
    choke: bool,
    /// Frames left in a fade-out after being choked, and the fade length.
    fade: Option<(u32, u32)>,
}

struct Ambience {
    data: Arc<Vec<f32>>,
    pos: f64,
    gain: Smooth,
    dying_frames: Option<usize>,
}

struct Mixer {
    rate: f32,
    voices: Vec<Voice>,
    low: Biquad,
    high: Biquad,
    lp: Biquad,
    low_db: Smooth,
    high_db: Smooth,
    lp_hz: Smooth,
    out: Smooth,
    comp: Compressor,
    amb: Vec<Ambience>,
    amb_level: f32,
    counter: usize,
    shared: Shared,
}

impl Mixer {
    fn new(rate: f32, t: ToneParams, shared: Shared) -> Mixer {
        let mut m = Mixer {
            rate,
            voices: Vec::with_capacity(MAX_VOICES),
            low: Biquad::default(),
            high: Biquad::default(),
            lp: Biquad::default(),
            low_db: Smooth::new(t.low_db, rate, 0.02),
            high_db: Smooth::new(t.high_db, rate, 0.02),
            lp_hz: Smooth::new(t.lowpass, rate, 0.02),
            out: Smooth::new(t.out_gain, rate, 0.01),
            comp: Compressor::new(rate),
            amb: Vec::new(),
            amb_level: 0.5,
            counter: 0,
            shared,
        };
        m.update_filters();
        m
    }

    fn update_filters(&mut self) {
        self.low.set(Shape::LowShelf, self.rate, 320.0, self.low_db.value, 0.0);
        self.high.set(Shape::HighShelf, self.rate, 2600.0, self.high_db.value, 0.0);
        self.lp.set(Shape::LowPass, self.rate, self.lp_hz.value, 0.0, -3.0);
    }

    fn set_ambience(&mut self, data: Option<Arc<Vec<f32>>>) {
        for a in &mut self.amb {
            a.gain.target = 0.0;
            a.gain.retime(self.rate, 0.25);
            a.dying_frames.get_or_insert((1.5 * self.rate) as usize);
        }
        if let Some(data) = data {
            let mut gain = Smooth::new(0.0, self.rate, 0.5);
            gain.target = 0.8 * self.amb_level;
            let start = 0.08 * SOURCE_RATE as f64;
            self.amb.push(Ambience { data, pos: start, gain, dying_frames: None });
        }
    }

    fn apply(&mut self, cmd: Cmd) {
        match cmd {
            Cmd::Play { clip, gain, pan, rate, choke } => {
                if self.voices.len() >= MAX_VOICES {
                    self.voices.remove(0);
                }
                if choke {
                    let n = (0.03 * self.rate) as u32;
                    for v in self.voices.iter_mut().filter(|v| v.choke && v.fade.is_none()) {
                        v.fade = Some((n, n));
                    }
                }
                let (l, r) = pan_gains(pan);
                let step = rate as f64 * SOURCE_RATE as f64 / self.rate as f64;
                self.voices.push(Voice { clip, pos: 0.0, step, gl: l * gain, gr: r * gain, choke, fade: None });
            }
            Cmd::Tone(t) => {
                self.low_db.target = t.low_db;
                self.high_db.target = t.high_db;
                self.lp_hz.target = t.lowpass;
                self.out.target = t.out_gain;
                self.shared.lock().0 = t;
            }
            Cmd::Ambience(a) => {
                self.shared.lock().1.0 = a.clone();
                self.set_ambience(a);
            }
            Cmd::AmbienceGain(g) => {
                self.amb_level = g;
                self.shared.lock().1.1 = g;
                for a in self.amb.iter_mut().filter(|a| a.dying_frames.is_none()) {
                    a.gain.target = 0.8 * g;
                }
            }
        }
    }

    /// Mix one buffer; returns the peak for the level meter.
    fn render(&mut self, out: &mut [f32], channels: usize) -> f32 {
        let mut peak = 0f32;
        let src_step = SOURCE_RATE as f64 / self.rate as f64;
        for frame in out.chunks_mut(channels.max(1)) {
            if self.counter % 32 == 0
                && !(self.low_db.settled() && self.high_db.settled() && self.lp_hz.settled())
            {
                self.update_filters();
            }
            self.counter = self.counter.wrapping_add(1);
            self.low_db.next();
            self.high_db.next();
            self.lp_hz.next();

            let (mut l, mut r) = (0f32, 0f32);
            self.voices.retain_mut(|v| {
                let i = v.pos as usize;
                if i + 1 >= v.clip.len {
                    return false;
                }
                let d = &v.clip.data;
                let a = d[v.clip.start + i];
                let b = d[v.clip.start + i + 1];
                let mut s = a + (b - a) * (v.pos - i as f64) as f32;
                if let Some((left, total)) = &mut v.fade {
                    if *left == 0 {
                        return false;
                    }
                    s *= *left as f32 / *total as f32;
                    *left -= 1;
                }
                l += s * v.gl;
                r += s * v.gr;
                v.pos += v.step;
                true
            });

            l = self.lp.process(0, self.high.process(0, self.low.process(0, l)));
            r = self.lp.process(1, self.high.process(1, self.low.process(1, r)));
            let g = self.out.next();
            let (mut l, mut r) = self.comp.process(l * g, r * g);

            // Ambience goes straight to the output, as in the original graph.
            self.amb.retain_mut(|a| {
                let n = a.data.len() as f64;
                let loop_start = 0.08 * SOURCE_RATE as f64;
                let loop_end = (n - loop_start).max(loop_start + 1.0);
                let i = a.pos as usize;
                let s0 = a.data[i.min(a.data.len() - 1)];
                let s1 = a.data[(i + 1).min(a.data.len() - 1)];
                let s = (s0 + (s1 - s0) * (a.pos - i as f64) as f32) * a.gain.next();
                l += s;
                r += s;
                a.pos += src_step;
                if a.pos >= loop_end {
                    a.pos -= loop_end - loop_start;
                }
                match &mut a.dying_frames {
                    Some(0) => false,
                    Some(n) => {
                        *n -= 1;
                        true
                    }
                    None => true,
                }
            });

            peak = peak.max(l.abs()).max(r.abs());
            match frame.len() {
                1 => frame[0] = (l + r) * 0.5,
                _ => {
                    frame[0] = l;
                    frame[1] = r;
                    for x in &mut frame[2..] {
                        *x = 0.0;
                    }
                }
            }
        }
        peak.min(1.0)
    }
}
