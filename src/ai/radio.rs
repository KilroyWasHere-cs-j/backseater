//! Military radio effect: band-limited voice, light compression and grit, a faint
//! carrier hiss, and the squelch burst on key-up and the "kshh" tail on release.

use std::f32::consts::PI;

/// Second-order filter section (RBJ cookbook), Butterworth-ish Q.
#[derive(Clone, Copy)]
struct Biquad {
    b0: f32,
    b1: f32,
    b2: f32,
    a1: f32,
    a2: f32,
    x1: f32,
    x2: f32,
    y1: f32,
    y2: f32,
}

impl Biquad {
    fn new(highpass: bool, freq: f32, sr: f32) -> Self {
        let q = std::f32::consts::FRAC_1_SQRT_2;
        let w = 2.0 * PI * freq / sr;
        let (sin, cos) = w.sin_cos();
        let alpha = sin / (2.0 * q);
        let (b0, b1, b2) = if highpass {
            ((1.0 + cos) / 2.0, -(1.0 + cos), (1.0 + cos) / 2.0)
        } else {
            ((1.0 - cos) / 2.0, 1.0 - cos, (1.0 - cos) / 2.0)
        };
        let a0 = 1.0 + alpha;
        Self {
            b0: b0 / a0,
            b1: b1 / a0,
            b2: b2 / a0,
            a1: -2.0 * cos / a0,
            a2: (1.0 - alpha) / a0,
            x1: 0.0,
            x2: 0.0,
            y1: 0.0,
            y2: 0.0,
        }
    }

    fn process(&mut self, x: f32) -> f32 {
        let y = self.b0 * x + self.b1 * self.x1 + self.b2 * self.x2 - self.a1 * self.y1 - self.a2 * self.y2;
        self.x2 = self.x1;
        self.x1 = x;
        self.y2 = self.y1;
        self.y1 = y;
        y
    }
}

/// Telephone-ish passband: two high-pass and two low-pass sections.
struct Band([Biquad; 4]);

impl Band {
    fn new(sr: f32) -> Self {
        Self([
            Biquad::new(true, 380.0, sr),
            Biquad::new(true, 380.0, sr),
            Biquad::new(false, 3000.0, sr),
            Biquad::new(false, 3000.0, sr),
        ])
    }

    fn process(&mut self, x: f32) -> f32 {
        self.0.iter_mut().fold(x, |v, f| f.process(v))
    }
}

/// Tiny deterministic white-noise source, so output is reproducible and needs no crate.
struct Noise(u32);

impl Noise {
    fn next(&mut self) -> f32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 17;
        self.0 ^= self.0 << 5;
        (self.0 as f32 / u32::MAX as f32) * 2.0 - 1.0
    }
}

const KEY_UP_SECS: f32 = 0.07;
const TAIL_SECS: f32 = 0.22;

/// Run `voice` (mono, -1..1) through the radio chain. The result is longer than the
/// input by the key-up lead and the squelch tail. Peak level is normalised to `level`.
pub fn apply(voice: &[f32], sample_rate: u32, level: f32) -> Vec<f32> {
    let sr = sample_rate as f32;
    let lead = (KEY_UP_SECS * sr) as usize;
    let tail = (TAIL_SECS * sr) as usize;
    let mut voice_band = Band::new(sr);
    let mut noise_band = Band::new(sr);
    let mut noise = Noise(0x9E37_79B9);

    let mut out = Vec::with_capacity(lead + voice.len() + tail);

    // Key-up: a short burst of static that dies away quickly.
    for i in 0..lead {
        let env = (-(i as f32) / (lead as f32 * 0.35)).exp();
        out.push(noise_band.process(noise.next()) * 1.6 * env);
    }

    // Speech: compress and add grit, then a constant faint carrier hiss underneath.
    for &x in voice {
        let band = voice_band.process(x);
        let driven = (band * 3.0).tanh() / 3.0_f32.tanh();
        out.push(driven + noise_band.process(noise.next()) * 0.045);
    }

    // Release: static tail that falls away, with a hard cut at the very end.
    for i in 0..tail {
        let env = (-(i as f32) / (tail as f32 * 0.3)).exp();
        let cut = if i + (0.01 * sr) as usize >= tail { 0.0 } else { 1.0 };
        out.push(noise_band.process(noise.next()) * 1.3 * env * cut);
    }

    let peak = out.iter().fold(0.0_f32, |m, s| m.max(s.abs()));
    if peak > 0.0 {
        let gain = level / peak;
        for s in &mut out {
            *s *= gain;
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sine(freq: f32, sr: u32, secs: f32) -> Vec<f32> {
        (0..(sr as f32 * secs) as usize)
            .map(|i| 0.5 * (2.0 * PI * freq * i as f32 / sr as f32).sin())
            .collect()
    }

    fn rms(v: &[f32]) -> f32 {
        (v.iter().map(|s| s * s).sum::<f32>() / v.len() as f32).sqrt()
    }

    #[test]
    fn adds_lead_and_tail_and_stays_in_range() {
        let sr = 22050;
        let input = sine(1000.0, sr, 0.5);
        let out = apply(&input, sr, 0.8);
        let extra = ((KEY_UP_SECS + TAIL_SECS) * sr as f32) as usize;
        assert!(out.len() >= input.len() + extra - 2);
        assert!(out.iter().all(|s| s.abs() <= 0.8 + 1e-4));
    }

    #[test]
    fn rolls_off_bass_but_keeps_midrange() {
        let sr = 22050;
        let mid = apply(&sine(1200.0, sr, 1.0), sr, 1.0);
        let bass = apply(&sine(60.0, sr, 1.0), sr, 1.0);
        // Output is peak-normalised, so compare the passband filter directly instead.
        let mut b = Band::new(sr as f32);
        let bass_out: Vec<f32> = sine(60.0, sr, 1.0).into_iter().map(|x| b.process(x)).collect();
        let mut b = Band::new(sr as f32);
        let mid_out: Vec<f32> = sine(1200.0, sr, 1.0).into_iter().map(|x| b.process(x)).collect();
        assert!(rms(&bass_out[5000..]) < rms(&mid_out[5000..]) * 0.05);
        assert_eq!(mid.len(), bass.len());
    }
}
