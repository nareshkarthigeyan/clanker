//! The tone chain from the original Web Audio graph:
//! lowshelf 320 Hz -> highshelf 2600 Hz -> lowpass -> gain -> compressor.

use std::f32::consts::PI;

#[derive(Clone, Copy, Default)]
pub struct Biquad {
    b0: f32,
    b1: f32,
    b2: f32,
    a1: f32,
    a2: f32,
    z: [[f32; 2]; 2], // per-channel state (stereo)
}

pub enum Shape {
    LowShelf,
    HighShelf,
    LowPass,
}

impl Biquad {
    /// RBJ cookbook coefficients, matching Web Audio's BiquadFilterNode.
    pub fn set(&mut self, shape: Shape, rate: f32, freq: f32, gain_db: f32, q: f32) {
        let w0 = 2.0 * PI * (freq.min(rate * 0.49)) / rate;
        let (sin, cos) = w0.sin_cos();
        let (b0, b1, b2, a0, a1, a2);
        match shape {
            Shape::LowShelf | Shape::HighShelf => {
                let a = 10f32.powf(gain_db / 40.0);
                // Web Audio shelves use S = 1.
                let alpha = sin / 2.0 * (2.0f32).sqrt();
                let k = 2.0 * a.sqrt() * alpha;
                if matches!(shape, Shape::LowShelf) {
                    b0 = a * ((a + 1.0) - (a - 1.0) * cos + k);
                    b1 = 2.0 * a * ((a - 1.0) - (a + 1.0) * cos);
                    b2 = a * ((a + 1.0) - (a - 1.0) * cos - k);
                    a0 = (a + 1.0) + (a - 1.0) * cos + k;
                    a1 = -2.0 * ((a - 1.0) + (a + 1.0) * cos);
                    a2 = (a + 1.0) + (a - 1.0) * cos - k;
                } else {
                    b0 = a * ((a + 1.0) + (a - 1.0) * cos + k);
                    b1 = -2.0 * a * ((a - 1.0) + (a + 1.0) * cos);
                    b2 = a * ((a + 1.0) + (a - 1.0) * cos - k);
                    a0 = (a + 1.0) - (a - 1.0) * cos + k;
                    a1 = 2.0 * ((a - 1.0) - (a + 1.0) * cos);
                    a2 = (a + 1.0) - (a - 1.0) * cos - k;
                }
            }
            Shape::LowPass => {
                // Web Audio lowpass Q is in dB.
                let alpha = sin / (2.0 * 10f32.powf(q / 20.0));
                b0 = (1.0 - cos) / 2.0;
                b1 = 1.0 - cos;
                b2 = (1.0 - cos) / 2.0;
                a0 = 1.0 + alpha;
                a1 = -2.0 * cos;
                a2 = 1.0 - alpha;
            }
        }
        self.b0 = b0 / a0;
        self.b1 = b1 / a0;
        self.b2 = b2 / a0;
        self.a1 = a1 / a0;
        self.a2 = a2 / a0;
    }

    #[inline]
    pub fn process(&mut self, ch: usize, x: f32) -> f32 {
        // Transposed direct form II.
        let z = &mut self.z[ch];
        let y = self.b0 * x + z[0];
        z[0] = self.b1 * x - self.a1 * y + z[1];
        z[1] = self.b2 * x - self.a2 * y;
        y
    }
}

/// Stereo-linked feed-forward compressor approximating DynamicsCompressorNode
/// (threshold -5 dB, knee 4 dB, ratio 14, attack 1 ms, release 60 ms).
pub struct Compressor {
    env_db: f32,
    attack: f32,
    release: f32,
}

impl Compressor {
    const THRESHOLD: f32 = -5.0;
    const KNEE: f32 = 4.0;
    const RATIO: f32 = 14.0;

    pub fn new(rate: f32) -> Self {
        Self {
            env_db: 0.0,
            attack: (-1.0 / (0.001 * rate)).exp(),
            release: (-1.0 / (0.06 * rate)).exp(),
        }
    }

    fn reduction_db(level_db: f32) -> f32 {
        let over = level_db - Self::THRESHOLD;
        let half = Self::KNEE / 2.0;
        let out = if over <= -half {
            level_db
        } else if over >= half {
            Self::THRESHOLD + over / Self::RATIO
        } else {
            let x = over + half;
            level_db + (1.0 / Self::RATIO - 1.0) * x * x / (2.0 * Self::KNEE)
        };
        level_db - out
    }

    #[inline]
    pub fn process(&mut self, l: f32, r: f32) -> (f32, f32) {
        let peak = l.abs().max(r.abs()).max(1e-6);
        let target = Self::reduction_db(20.0 * peak.log10());
        let coef = if target > self.env_db { self.attack } else { self.release };
        self.env_db = target + coef * (self.env_db - target);
        let g = 10f32.powf(-self.env_db / 20.0);
        (l * g, r * g)
    }
}

/// One-pole smoother standing in for AudioParam.setTargetAtTime.
#[derive(Clone, Copy)]
pub struct Smooth {
    pub value: f32,
    pub target: f32,
    coef: f32,
}

impl Smooth {
    pub fn new(value: f32, rate: f32, time_constant: f32) -> Self {
        Self { value, target: value, coef: (-1.0 / (time_constant * rate)).exp() }
    }
    #[inline]
    pub fn next(&mut self) -> f32 {
        self.value = self.target + self.coef * (self.value - self.target);
        self.value
    }
    pub fn retime(&mut self, rate: f32, time_constant: f32) {
        self.coef = (-1.0 / (time_constant * rate)).exp();
    }
    pub fn settled(&self) -> bool {
        (self.value - self.target).abs() < 1e-4
    }
}

/// Equal-power stereo pan for a mono source, as StereoPannerNode does.
#[inline]
pub fn pan_gains(pan: f32) -> (f32, f32) {
    let x = (pan.clamp(-1.0, 1.0) + 1.0) / 2.0;
    ((x * PI / 2.0).cos(), (x * PI / 2.0).sin())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn flat_shelves_pass_signal_unchanged() {
        let mut f = Biquad::default();
        f.set(Shape::LowShelf, 48_000.0, 320.0, 0.0, 0.0);
        let out: Vec<f32> = (0..64).map(|i| f.process(0, if i == 0 { 1.0 } else { 0.0 })).collect();
        assert!((out[0] - 1.0).abs() < 1e-5);
        assert!(out[1..].iter().all(|v| v.abs() < 1e-5));
    }

    #[test]
    fn compressor_leaves_quiet_signal_alone() {
        let mut c = Compressor::new(48_000.0);
        let (l, _) = (0..100).fold((0.0, 0.0), |_, _| c.process(0.1, 0.1));
        assert!((l - 0.1).abs() < 1e-3);
    }

    #[test]
    fn compressor_tames_hot_signal() {
        let mut c = Compressor::new(48_000.0);
        let mut l = 0.0;
        for _ in 0..4800 {
            l = c.process(2.0, 2.0).0;
        }
        assert!(l < 1.0, "expected reduction, got {l}");
    }

    #[test]
    fn centre_pan_is_equal_power() {
        let (l, r) = pan_gains(0.0);
        assert!((l - r).abs() < 1e-6 && (l * l + r * r - 1.0).abs() < 1e-5);
    }
}
