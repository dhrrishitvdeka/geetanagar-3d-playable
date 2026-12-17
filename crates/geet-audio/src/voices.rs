use std::f32::consts::TAU;

use crate::dsp::{
    advance_phase, env_ahr, equal_power_pan, exp_glide, lerp_clamped, osc_saw, osc_sine,
    osc_square, osc_triangle, Biquad, OnePoleLp, Rng,
};
use crate::SfxKind;

pub const MAX_VOICES: usize = 32;

#[derive(Debug, Clone, Copy)]
struct Voice {
    active: bool,
    kind: SfxKind,
    age: f32,
    duration: f32,
    gain: f32,
    pan_l: f32,
    pan_r: f32,
    pitch: f32,
    variant: u8,
    phases: [f32; 8],
    f1: Biquad,
    f2: Biquad,
    lp: OnePoleLp,
}

impl Default for Voice {
    fn default() -> Self {
        Self {
            active: false,
            kind: SfxKind::UiClick,
            age: 0.0,
            duration: 0.0,
            gain: 0.0,
            pan_l: 0.707_106_77,
            pan_r: 0.707_106_77,
            pitch: 1.0,
            variant: 0,
            phases: [0.0; 8],
            f1: Biquad::default(),
            f2: Biquad::default(),
            lp: OnePoleLp::default(),
        }
    }
}

impl Voice {
    fn init(
        &mut self,
        kind: SfxKind,
        gain: f32,
        pan: f32,
        sample_rate: f32,
        rng: &mut Rng,
    ) {
        self.active = true;
        self.kind = kind;
        self.age = 0.0;
        self.gain = gain;
        let (l, r) = equal_power_pan(pan);
        self.pan_l = l;
        self.pan_r = r;
        self.pitch = rng.range(0.95, 1.05);
        self.variant = (rng.next_u64() & 0xFF) as u8;
        self.phases = [0.0; 8];
        self.f1.reset();
        self.f2.reset();
        self.lp.reset();

        self.duration = match kind {
            SfxKind::FootstepGrass => {
                self.f1.set_bandpass(1100.0 * self.pitch, 0.85, sample_rate);
                0.10
            }
            SfxKind::FootstepRoad => {
                self.f1.set_bandpass(1850.0 * self.pitch, 1.1, sample_rate);
                0.08
            }
            SfxKind::Jump => {
                self.f1.set_bandpass(750.0, 1.2, sample_rate);
                0.20
            }
            SfxKind::Interact => 0.18,
            SfxKind::Coin => 0.52,
            SfxKind::QuestComplete => 1.35,
            SfxKind::PhotoShutter => {
                self.f1.set_highpass(2500.0, 0.7, sample_rate);
                self.f2.set_bandpass(2100.0, 1.2, sample_rate);
                0.18
            }
            SfxKind::KickBall => {
                self.f1.set_lowpass(950.0, 0.8, sample_rate);
                0.30
            }
            SfxKind::HornCar => {
                self.f1.set_lowpass(2100.0, 0.9, sample_rate);
                0.55
            }
            SfxKind::HornAuto => {
                self.f1.set_bandpass(1050.0, 1.1, sample_rate);
                self.f2.set_lowpass(2500.0, 0.8, sample_rate);
                0.52
            }
            SfxKind::HornBike => {
                self.f1.set_lowpass(2800.0, 1.0, sample_rate);
                0.30
            }
            SfxKind::TempleBell => {
                self.f1.set_bandpass(2600.0, 1.0, sample_rate);
                3.6
            }
            SfxKind::ConchShell => {
                self.f1.set_lowpass(1200.0, 2.2, sample_rate);
                self.f2.set_bandpass(1500.0, 1.2, sample_rate);
                1.85
            }
            SfxKind::PressureCooker => {
                self.f1.set_bandpass(2400.0 * self.pitch, 5.5, sample_rate);
                self.f2.set_highpass(4500.0, 0.7, sample_rate);
                1.45
            }
            SfxKind::SchoolBell => {
                self.f1.set_bandpass(3000.0, 1.0, sample_rate);
                1.85
            }
            SfxKind::DholBeat => {
                self.f1.set_bandpass(1300.0 * self.pitch, 1.3, sample_rate);
                0.36
            }
            SfxKind::DogBark => {
                self.f1.set_bandpass(780.0, 3.0, sample_rate);
                self.f2.set_bandpass(1350.0, 1.5, sample_rate);
                0.52
            }
            SfxKind::UiClick => {
                self.f1.set_highpass(4000.0, 0.7, sample_rate);
                0.055
            }
        };
    }

    #[inline]
    fn priority(&self) -> f32 {
        let remaining = ((self.duration - self.age) / self.duration.max(0.01)).clamp(0.0, 1.0);
        self.gain * (0.25 + 0.75 * remaining)
    }

    #[inline]
    fn sample(&mut self, sample_rate: f32, inv_sr: f32, rng: &mut Rng) -> (f32, f32) {
        if !self.active {
            return (0.0, 0.0);
        }
        let t = self.age;
        self.age += inv_sr;
        if self.age >= self.duration {
            self.active = false;
            return (0.0, 0.0);
        }

        let p = self.pitch;
        let mono = match self.kind {
            SfxKind::FootstepGrass => {
                let n = self.f1.process(rng.white()) * env_ahr(t, 0.004, 0.01, 0.075) * 0.85;
                let f = exp_glide(115.0 * p, 62.0, t, 0.06);
                let thump = osc_sine(advance_phase(&mut self.phases[0], f, inv_sr))
                    * env_ahr(t, 0.003, 0.0, 0.055)
                    * 0.25;
                n + thump
            }
            SfxKind::FootstepRoad => {
                let click = self.f1.process(rng.white()) * env_ahr(t, 0.001, 0.004, 0.045) * 1.1;
                let f = exp_glide(155.0 * p, 72.0, t, 0.055);
                let thud = osc_sine(advance_phase(&mut self.phases[0], f, inv_sr))
                    * env_ahr(t, 0.002, 0.0, 0.055)
                    * 0.42;
                click + thud
            }
            SfxKind::Jump => {
                let f = exp_glide(165.0 * p, 420.0 * p, t, 0.16);
                let body = osc_triangle(advance_phase(&mut self.phases[0], f, inv_sr))
                    * env_ahr(t, 0.008, 0.03, 0.14)
                    * 0.45;
                let air = self.f1.process(rng.white()) * env_ahr(t, 0.01, 0.02, 0.14) * 0.35;
                body + air
            }
            SfxKind::Interact => {
                let n1 = osc_triangle(advance_phase(&mut self.phases[0], 523.3 * p, inv_sr))
                    * env_ahr(t, 0.004, 0.01, 0.08)
                    * 0.42;
                let t2 = t - 0.055;
                let n2 = if t2 >= 0.0 {
                    osc_triangle(advance_phase(&mut self.phases[1], 784.0 * p, inv_sr))
                        * env_ahr(t2, 0.004, 0.01, 0.11)
                        * 0.48
                } else {
                    0.0
                };
                n1 + n2
            }
            SfxKind::Coin => {
                // B5 (987.8 Hz) -> E6 (1318.5 Hz) with light square harmonic & octave shimmer
                let p0 = advance_phase(&mut self.phases[0], 987.8 * p, inv_sr);
                let note1 = (osc_sine(p0) * 0.38 + osc_square(p0) * 0.07)
                    * env_ahr(t, 0.004, 0.01, 0.10);
                let t2 = t - 0.075;
                let note2 = if t2 >= 0.0 {
                    let p1 = advance_phase(&mut self.phases[1], 1318.5 * p, inv_sr);
                    let p2 = advance_phase(&mut self.phases[2], 2637.0 * p, inv_sr);
                    (osc_sine(p1) * 0.38 + osc_square(p1) * 0.07 + osc_sine(p2) * 0.11)
                        * env_ahr(t2, 0.004, 0.02, 0.40)
                } else {
                    0.0
                };
                note1 + note2
            }
            SfxKind::QuestComplete => {
                // Uplifting C-major arpeggio: C5, E5, G5, C6
                const NOTES: [f32; 4] = [523.3, 659.3, 784.0, 1046.5];
                let mut sum = 0.0;
                for (i, &nf) in NOTES.iter().enumerate() {
                    let lt = t - (i as f32) * 0.13;
                    if lt >= 0.0 {
                        let f = nf * p;
                        let ph1 = advance_phase(&mut self.phases[i], f, inv_sr);
                        let ph2 = advance_phase(&mut self.phases[i + 4], f * 2.0, inv_sr);
                        let env = env_ahr(lt, 0.01, 0.04, 0.78);
                        sum += (osc_triangle(ph1) * 0.30 + osc_sine(ph2) * 0.10) * env;
                    }
                }
                sum
            }
            SfxKind::PhotoShutter => {
                // Double mechanical curtain click at t=0.0 and t=0.07s
                let c1 = self.f1.process(rng.white()) * env_ahr(t, 0.001, 0.003, 0.02) * 1.1;
                let th1 = osc_sine(advance_phase(
                    &mut self.phases[0],
                    exp_glide(200.0 * p, 110.0, t, 0.05),
                    inv_sr,
                )) * env_ahr(t, 0.002, 0.0, 0.048)
                    * 0.4;
                let t2 = t - 0.07;
                let (c2, th2) = if t2 >= 0.0 {
                    let c =
                        self.f2.process(rng.white()) * env_ahr(t2, 0.001, 0.004, 0.032) * 1.0;
                    let th = osc_sine(advance_phase(
                        &mut self.phases[1],
                        exp_glide(150.0 * p, 90.0, t2, 0.055),
                        inv_sr,
                    )) * env_ahr(t2, 0.002, 0.0, 0.055)
                        * 0.32;
                    (c, th)
                } else {
                    (0.0, 0.0)
                };
                c1 + th1 + c2 + th2
            }
            SfxKind::KickBall => {
                let f = exp_glide(160.0 * p, 42.0, t, 0.24);
                let thump = osc_sine(advance_phase(&mut self.phases[0], f, inv_sr))
                    * env_ahr(t, 0.002, 0.0, 0.26)
                    * 0.95;
                let slap = self.f1.process(rng.white()) * env_ahr(t, 0.002, 0.0, 0.058) * 0.85;
                thump + slap
            }
            SfxKind::HornCar => {
                // Dual-tone Indian car horn (major third ~400 Hz & ~504 Hz + detuned pair)
                let base = 395.0 * p;
                let p0 = advance_phase(&mut self.phases[0], base, inv_sr);
                let p1 = advance_phase(&mut self.phases[1], base * 1.26, inv_sr);
                let p2 = advance_phase(&mut self.phases[2], base * 1.012, inv_sr);
                let raw = osc_square(p0) * 0.38 + osc_saw(p1) * 0.36 + osc_square(p2) * 0.26;
                let env = if (self.variant & 1) == 0 {
                    // Double beep
                    env_ahr(t, 0.012, 0.14, 0.045) + env_ahr(t - 0.25, 0.012, 0.18, 0.05)
                } else {
                    env_ahr(t, 0.012, 0.36, 0.06)
                };
                self.f1.process(raw) * env * 0.42
            }
            SfxKind::HornAuto => {
                // Nasal, buzzy auto-rickshaw dual-tone double peep (~490 Hz & ~618 Hz)
                let base = 490.0 * p;
                let p0 = advance_phase(&mut self.phases[0], base, inv_sr);
                let p1 = advance_phase(&mut self.phases[1], base * 1.26, inv_sr);
                let raw = osc_saw(p0) * 0.55 + osc_square(p1) * 0.45;
                let env = env_ahr(t, 0.01, 0.11, 0.04) + env_ahr(t - 0.22, 0.01, 0.14, 0.05);
                let shaped = self.f1.process(raw) * 1.3 + self.f2.process(raw) * 0.35;
                shaped * env * 0.42
            }
            SfxKind::HornBike => {
                // Crisp higher scooter/bike horn (~680 Hz & ~856 Hz)
                let base = 680.0 * p;
                let p0 = advance_phase(&mut self.phases[0], base, inv_sr);
                let p1 = advance_phase(&mut self.phases[1], base * 1.258, inv_sr);
                let raw = osc_square(p0) * 0.55 + osc_saw(p1) * 0.45;
                let env = env_ahr(t, 0.008, 0.18, 0.05);
                self.f1.process(raw) * env * 0.38
            }
            SfxKind::TempleBell => {
                // Metallic inharmonic partials (1.0, 2.0, 2.76, 4.07) + beating pair + strike
                let f = 430.0 * p;
                const RATIOS: [f32; 4] = [1.0, 2.0, 2.76, 4.07];
                const AMPS: [f32; 4] = [0.42, 0.24, 0.20, 0.12];
                const DECAYS: [f32; 4] = [3.5, 2.6, 2.0, 1.3];
                let mut sum = 0.0;
                for i in 0..4 {
                    let ph = advance_phase(&mut self.phases[i], f * RATIOS[i], inv_sr);
                    sum += osc_sine(ph) * AMPS[i] * env_ahr(t, 0.003, 0.0, DECAYS[i]);
                }
                // Beating fundamental pair (+1.6 Hz) and warm sub-octave
                let pb = advance_phase(&mut self.phases[4], f + 1.6, inv_sr);
                let ps = advance_phase(&mut self.phases[5], f * 0.5, inv_sr);
                sum += osc_sine(pb) * 0.22 * env_ahr(t, 0.003, 0.0, 3.4);
                sum += osc_sine(ps) * 0.14 * env_ahr(t, 0.01, 0.0, 2.4);
                let strike = self.f1.process(rng.white()) * env_ahr(t, 0.001, 0.0, 0.045) * 0.7;
                sum + strike
            }
            SfxKind::ConchShell => {
                // Warm brassy formant-filtered sawtooth with pitch swell & breath hiss
                let base = 325.0 * p;
                let swell_f = lerp_clamped(base * 0.92, base, t / 0.30);
                let vib = (advance_phase(&mut self.phases[2], 4.6, inv_sr) * TAU).sin()
                    * (base * 0.008);
                let f = swell_f + vib;
                let saw = osc_saw(advance_phase(&mut self.phases[0], f, inv_sr));
                let oct = osc_square(advance_phase(&mut self.phases[1], f * 1.995, inv_sr)) * 0.18;

                // Update resonant formant lowpass periodically to save CPU while keeping smooth sweep
                let fc = if t < 0.45 {
                    lerp_clamped(600.0, 1900.0, t / 0.45)
                } else {
                    lerp_clamped(1900.0, 1300.0, (t - 0.45) / (self.duration - 0.45))
                };
                self.f1.set_lowpass(fc, 2.2, sample_rate);

                let body = self.f1.process(saw + oct) * env_ahr(t, 0.30, 1.05, 0.45) * 0.42;
                let breath = self.f2.process(rng.white()) * env_ahr(t, 0.20, 1.10, 0.45) * 0.08;
                body + breath
            }
            SfxKind::PressureCooker => {
                // Bandpassed steam hiss + harmonic whistle with pitch ramp & wavering vibrato
                let f0 = 2350.0 * p;
                let ramp = lerp_clamped(f0 * 0.90, f0, t / 0.26);
                let vib = (advance_phase(&mut self.phases[1], 8.8, inv_sr) * TAU).sin()
                    * (f0 * 0.012);
                let whistle = osc_sine(advance_phase(&mut self.phases[0], ramp + vib, inv_sr))
                    * 0.35
                    + osc_triangle(advance_phase(&mut self.phases[2], (ramp + vib) * 2.0, inv_sr))
                        * 0.08;
                let steam_bp = self.f1.process(rng.white()) * 1.1;
                let steam_hp = self.f2.process(rng.white()) * 0.25;
                let env = env_ahr(t, 0.20, 0.85, 0.38);
                (whistle + steam_bp + steam_hp) * env * 0.55
            }
            SfxKind::SchoolBell => {
                // Hanging brass plate struck 5 times (0.28s spacing)
                let strike_idx = (t / 0.28).floor() as u32;
                let lt = if strike_idx < 5 {
                    t - (strike_idx as f32) * 0.28
                } else {
                    t - 4.0 * 0.28
                };
                let f = 820.0 * p;
                const RATIOS: [f32; 4] = [1.0, 2.32, 3.9, 5.6];
                const AMPS: [f32; 4] = [0.42, 0.24, 0.14, 0.08];
                const DECAYS: [f32; 4] = [0.65, 0.45, 0.28, 0.18];
                let mut sum = 0.0;
                for i in 0..4 {
                    let ph = advance_phase(&mut self.phases[i], f * RATIOS[i], inv_sr);
                    sum += osc_sine(ph) * AMPS[i] * env_ahr(lt, 0.001, 0.0, DECAYS[i]);
                }
                let clack = if strike_idx < 5 {
                    self.f1.process(rng.white()) * env_ahr(lt, 0.001, 0.0, 0.03) * 0.45
                } else {
                    0.0
                };
                sum + clack
            }
            SfxKind::DholBeat => {
                // Pitched low membrane sweep (140Hz -> 75Hz) + crisp treble slap transient
                let low_f = exp_glide(140.0 * p, 75.0 * p, t, 0.30);
                let membrane = osc_sine(advance_phase(&mut self.phases[0], low_f, inv_sr))
                    * env_ahr(t, 0.002, 0.0, 0.32)
                    * 0.95;
                let ring_f = exp_glide(240.0 * p, 145.0 * p, t, 0.11);
                let ring = osc_triangle(advance_phase(&mut self.phases[1], ring_f, inv_sr))
                    * env_ahr(t, 0.002, 0.0, 0.11)
                    * 0.28;
                let slap = self.f1.process(rng.white()) * env_ahr(t, 0.001, 0.0, 0.048) * 0.95;
                membrane + ring + slap
            }
            SfxKind::DogBark => {
                // Two short formant-filtered sawtooth barks ("woof-woof")
                let bark_idx = if t < 0.23 { 0 } else { 1 };
                let lt = if bark_idx == 0 { t } else { t - 0.23 };
                if lt > 0.19 {
                    0.0
                } else {
                    let base = 355.0 * p * if bark_idx == 1 { 0.96 } else { 1.0 };
                    let f = exp_glide(base * 1.15, base * 0.70, lt, 0.13);
                    let saw = osc_saw(advance_phase(&mut self.phases[0], f, inv_sr));
                    let vocal = self.f1.process(saw) * env_ahr(lt, 0.01, 0.03, 0.10) * 1.3;
                    let breath =
                        self.f2.process(rng.white()) * env_ahr(lt, 0.008, 0.02, 0.08) * 0.75;
                    (vocal + breath) * 0.65
                }
            }
            SfxKind::UiClick => {
                let f = exp_glide(1900.0 * p, 1300.0 * p, t, 0.035);
                let tone = osc_sine(advance_phase(&mut self.phases[0], f, inv_sr))
                    * env_ahr(t, 0.002, 0.0, 0.033)
                    * 0.38;
                let tick = self.f1.process(rng.white()) * env_ahr(t, 0.001, 0.0, 0.014) * 0.25;
                tone + tick
            }
        };

        let s = mono * self.gain;
        (s * self.pan_l, s * self.pan_r)
    }
}

/// Fixed-capacity 32-voice SFX pool with zero heap allocations.
pub struct VoicePool {
    voices: [Voice; MAX_VOICES],
}

impl VoicePool {
    pub fn new() -> Self {
        Self {
            voices: [Voice::default(); MAX_VOICES],
        }
    }

    pub fn spawn(
        &mut self,
        kind: SfxKind,
        gain: f32,
        pan: f32,
        sample_rate: f32,
        rng: &mut Rng,
    ) {
        if gain < 0.004 {
            return;
        }

        // Find first free slot, or steal the lowest-priority active voice.
        let mut target_idx = None;
        let mut lowest_idx = 0usize;
        let mut lowest_prio = f32::INFINITY;

        for (i, v) in self.voices.iter().enumerate() {
            if !v.active {
                target_idx = Some(i);
                break;
            }
            let pr = v.priority();
            if pr < lowest_prio {
                lowest_prio = pr;
                lowest_idx = i;
            }
        }

        let idx = match target_idx {
            Some(i) => i,
            None => {
                if lowest_prio > gain {
                    return;
                }
                lowest_idx
            }
        };

        self.voices[idx].init(kind, gain, pan, sample_rate, rng);
    }

    #[inline]
    pub fn render_sample(&mut self, sample_rate: f32, inv_sr: f32, rng: &mut Rng) -> (f32, f32) {
        let mut sum_l = 0.0;
        let mut sum_r = 0.0;
        for v in &mut self.voices {
            if v.active {
                let (l, r) = v.sample(sample_rate, inv_sr, rng);
                sum_l += l;
                sum_r += r;
            }
        }
        (sum_l, sum_r)
    }

    #[cfg(test)]
    pub fn active_count(&self) -> usize {
        self.voices.iter().filter(|v| v.active).count()
    }
}
