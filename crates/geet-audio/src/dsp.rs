use std::f32::consts::{PI, TAU};

/// Fast, deterministic xorshift64* PRNG with zero heap allocations.
#[derive(Debug, Clone)]
pub struct Rng {
    state: u64,
}

impl Rng {
    pub fn new(seed: u64) -> Self {
        Self {
            state: if seed == 0 { 0x9E37_79B9_7F4A_7C15 } else { seed },
        }
    }

    #[inline]
    pub fn next_u64(&mut self) -> u64 {
        let mut x = self.state;
        x ^= x >> 12;
        x ^= x << 25;
        x ^= x >> 27;
        self.state = x;
        x.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }

    /// Uniform float in `[0.0, 1.0)`.
    #[inline]
    pub fn next_f32(&mut self) -> f32 {
        ((self.next_u64() >> 40) as f32) * (1.0 / ((1u32 << 24) as f32))
    }

    /// Uniform white noise in `[-1.0, 1.0]`.
    #[inline]
    pub fn white(&mut self) -> f32 {
        self.next_f32() * 2.0 - 1.0
    }

    /// Uniform float in `[min, max]`.
    #[inline]
    pub fn range(&mut self, min: f32, max: f32) -> f32 {
        min + self.next_f32() * (max - min)
    }
}

/// Simple one-pole lowpass filter.
#[derive(Debug, Clone, Copy, Default)]
pub struct OnePoleLp {
    y: f32,
}

impl OnePoleLp {
    #[inline]
    pub fn reset(&mut self) {
        self.y = 0.0;
    }

    #[inline]
    pub fn process(&mut self, x: f32, cutoff_hz: f32, sample_rate: f32) -> f32 {
        let fc = cutoff_hz.clamp(5.0, sample_rate * 0.45);
        let alpha = (1.0 - (-TAU * fc / sample_rate).exp()).clamp(0.0, 1.0);
        self.y += alpha * (x - self.y);
        self.y
    }
}

/// Direct Form II Transposed biquad filter (RBJ cookbook coefficients).
#[derive(Debug, Clone, Copy)]
pub struct Biquad {
    b0: f32,
    b1: f32,
    b2: f32,
    a1: f32,
    a2: f32,
    z1: f32,
    z2: f32,
}

impl Default for Biquad {
    fn default() -> Self {
        Self {
            b0: 1.0,
            b1: 0.0,
            b2: 0.0,
            a1: 0.0,
            a2: 0.0,
            z1: 0.0,
            z2: 0.0,
        }
    }
}

impl Biquad {
    #[inline]
    pub fn reset(&mut self) {
        self.z1 = 0.0;
        self.z2 = 0.0;
    }

    #[inline]
    pub fn set_lowpass(&mut self, cutoff_hz: f32, q: f32, sample_rate: f32) {
        let fc = cutoff_hz.clamp(20.0, sample_rate * 0.45);
        let q = q.clamp(0.1, 20.0);
        let w0 = TAU * fc / sample_rate;
        let cos_w0 = w0.cos();
        let alpha = w0.sin() / (2.0 * q);
        let a0 = 1.0 + alpha;
        let inv_a0 = 1.0 / a0;

        self.b0 = ((1.0 - cos_w0) * 0.5) * inv_a0;
        self.b1 = (1.0 - cos_w0) * inv_a0;
        self.b2 = self.b0;
        self.a1 = (-2.0 * cos_w0) * inv_a0;
        self.a2 = (1.0 - alpha) * inv_a0;
    }

    #[inline]
    pub fn set_highpass(&mut self, cutoff_hz: f32, q: f32, sample_rate: f32) {
        let fc = cutoff_hz.clamp(20.0, sample_rate * 0.45);
        let q = q.clamp(0.1, 20.0);
        let w0 = TAU * fc / sample_rate;
        let cos_w0 = w0.cos();
        let alpha = w0.sin() / (2.0 * q);
        let a0 = 1.0 + alpha;
        let inv_a0 = 1.0 / a0;

        self.b0 = ((1.0 + cos_w0) * 0.5) * inv_a0;
        self.b1 = -(1.0 + cos_w0) * inv_a0;
        self.b2 = self.b0;
        self.a1 = (-2.0 * cos_w0) * inv_a0;
        self.a2 = (1.0 - alpha) * inv_a0;
    }

    #[inline]
    pub fn set_bandpass(&mut self, center_hz: f32, q: f32, sample_rate: f32) {
        let fc = center_hz.clamp(20.0, sample_rate * 0.45);
        let q = q.clamp(0.1, 20.0);
        let w0 = TAU * fc / sample_rate;
        let cos_w0 = w0.cos();
        let alpha = w0.sin() / (2.0 * q);
        let a0 = 1.0 + alpha;
        let inv_a0 = 1.0 / a0;

        self.b0 = alpha * inv_a0;
        self.b1 = 0.0;
        self.b2 = -alpha * inv_a0;
        self.a1 = (-2.0 * cos_w0) * inv_a0;
        self.a2 = (1.0 - alpha) * inv_a0;
    }

    #[inline]
    pub fn process(&mut self, x: f32) -> f32 {
        let y = self.b0 * x + self.z1;
        self.z1 = self.b1 * x - self.a1 * y + self.z2;
        self.z2 = self.b2 * x - self.a2 * y;
        y
    }
}

/// Advance normalized phase in `[0.0, 1.0)`.
#[inline]
pub fn advance_phase(phase: &mut f32, freq_hz: f32, inv_sr: f32) -> f32 {
    let p = *phase;
    let mut next = p + freq_hz * inv_sr;
    if next >= 1.0 {
        next -= next.floor();
    } else if next < 0.0 {
        next += 1.0;
    }
    *phase = next;
    p
}

#[inline]
pub fn osc_sine(phase: f32) -> f32 {
    (phase * TAU).sin()
}

#[inline]
pub fn osc_saw(phase: f32) -> f32 {
    phase * 2.0 - 1.0
}

#[inline]
pub fn osc_square(phase: f32) -> f32 {
    if phase < 0.5 {
        1.0
    } else {
        -1.0
    }
}

#[inline]
pub fn osc_triangle(phase: f32) -> f32 {
    1.0 - 4.0 * (phase - 0.5).abs()
}

/// Fast attack, hold, and exponential release envelope.
#[inline]
pub fn env_ahr(t: f32, att: f32, hold: f32, rel: f32) -> f32 {
    if t < 0.0 {
        return 0.0;
    }
    if att > 0.0 && t < att {
        return t / att;
    }
    let after_att = t - att;
    if after_att < hold {
        return 1.0;
    }
    let rel_t = after_att - hold;
    if rel <= 0.0 || rel_t >= rel {
        return 0.0;
    }
    // Exponential decay from 1.0 down to ~0.001 over `rel`
    (-6.907_755 * (rel_t / rel)).exp()
}

/// Exponential frequency glide from `f0` to `f1` over `dur` seconds.
#[inline]
pub fn exp_glide(f0: f32, f1: f32, t: f32, dur: f32) -> f32 {
    if dur <= 0.0 {
        return f1;
    }
    let frac = (t / dur).clamp(0.0, 1.0);
    f0 * (f1 / f0.max(1.0)).powf(frac)
}

/// Linear interpolation clamped to `[0, 1]`.
#[inline]
pub fn lerp_clamped(a: f32, b: f32, t: f32) -> f32 {
    let k = t.clamp(0.0, 1.0);
    a + (b - a) * k
}

/// Equal-power stereo panning gains `(left, right)` for `pan` in `[-1.0, 1.0]`.
#[inline]
pub fn equal_power_pan(pan: f32) -> (f32, f32) {
    let p = pan.clamp(-1.0, 1.0);
    let angle = (p + 1.0) * 0.25 * PI;
    (angle.cos(), angle.sin())
}

/// Inverse-distance attenuation and stereo pan relative to listener `(lx, ly, heading)`.
/// Returns `(attenuated_gain, pan)`.
#[inline]
pub fn spatialize(
    world_pos: Option<[f32; 2]>,
    lx: f32,
    ly: f32,
    heading: f32,
    base_gain: f32,
) -> (f32, f32) {
    let Some([wx, wy]) = world_pos else {
        return (base_gain.max(0.0), 0.0);
    };
    if !wx.is_finite() || !wy.is_finite() {
        return (base_gain.max(0.0), 0.0);
    }

    const REF_DIST: f32 = 4.0;
    const MAX_DIST: f32 = 90.0;

    let dx = wx - lx;
    let dy = wy - ly;
    let d = dx.hypot(dy);

    let atten = if d <= REF_DIST {
        1.0
    } else if d >= MAX_DIST {
        0.0
    } else {
        let inv = REF_DIST / d;
        let u = (d - REF_DIST) / (MAX_DIST - REF_DIST);
        let window = (1.0 - u * u).max(0.0);
        (inv * window).clamp(0.0, 1.0)
    };

    // Right vector of heading h is (sin(h), -cos(h)), matching audio.js.
    let pan = if d > 0.25 {
        let proj = (dx * heading.sin() - dy * heading.cos()) / d;
        (proj * (d / 4.0).min(1.0) * 0.9).clamp(-0.9, 0.9)
    } else {
        0.0
    };

    (base_gain.max(0.0) * atten, pan)
}

/// Soft-clipping master limiter (`tanh`) guaranteeing strictly bounded finite output.
#[inline]
pub fn soft_clip(x: f32) -> f32 {
    if !x.is_finite() {
        0.0
    } else {
        x.tanh()
    }
}
