use std::f32::consts::TAU;

use crate::dsp::{
    advance_phase, env_ahr, equal_power_pan, exp_glide, osc_saw, osc_sine, osc_triangle, Biquad,
    OnePoleLp, Rng,
};
use crate::ListenerState;

const MAX_BIRDS: usize = 4;

#[derive(Debug, Clone, Copy, Default)]
struct BirdVoice {
    active: bool,
    is_koel: bool,
    age: f32,
    duration: f32,
    base_freq: f32,
    note_count: u8,
    note_step: f32,
    up_mask: u8,
    phase: f32,
    gain: f32,
    pan_l: f32,
    pan_r: f32,
}

impl BirdVoice {
    fn spawn_chirp(&mut self, rng: &mut Rng, activity: f32) {
        self.active = true;
        self.is_koel = false;
        self.age = 0.0;
        self.note_count = 2 + (rng.next_u64() % 3) as u8; // 2..4 chirps
        self.note_step = rng.range(0.08, 0.12);
        self.duration = (self.note_count as f32) * self.note_step + 0.08;
        self.base_freq = rng.range(2600.0, 4900.0);
        self.up_mask = (rng.next_u64() & 0xFF) as u8;
        self.phase = 0.0;
        self.gain = (0.04 + 0.09 * activity) * rng.range(0.75, 1.15);
        let (l, r) = equal_power_pan(rng.range(-0.8, 0.8));
        self.pan_l = l;
        self.pan_r = r;
    }

    fn spawn_koel(&mut self, rng: &mut Rng, activity: f32) {
        self.active = true;
        self.is_koel = true;
        self.age = 0.0;
        self.note_count = 3;
        self.note_step = 0.9;
        self.duration = 2.85;
        self.base_freq = rng.range(660.0, 720.0);
        self.up_mask = 0;
        self.phase = 0.0;
        self.gain = (0.05 + 0.10 * activity) * rng.range(0.85, 1.15);
        let (l, r) = equal_power_pan(rng.range(-0.75, 0.75));
        self.pan_l = l;
        self.pan_r = r;
    }

    #[inline]
    fn sample(&mut self, inv_sr: f32) -> (f32, f32) {
        if !self.active {
            return (0.0, 0.0);
        }
        let t = self.age;
        self.age += inv_sr;
        if self.age >= self.duration {
            self.active = false;
            return (0.0, 0.0);
        }

        let mono = if self.is_koel {
            // Koel: 3 rising "ku-oo" calls spaced 0.9s apart, climbing slightly each call.
            let idx = (t / 0.9).floor() as i32;
            if idx < 0 || idx >= 3 {
                0.0
            } else {
                let lt = t - (idx as f32) * 0.9;
                let k = 1.0 + (idx as f32) * 0.07;
                let (f, env) = if lt < 0.28 {
                    let f = exp_glide(self.base_freq * k, self.base_freq * 1.29 * k, lt, 0.28);
                    let e = env_ahr(lt, 0.03, 0.05, 0.20) * 0.8;
                    (f, e)
                } else if lt < 0.85 {
                    let st = lt - 0.30;
                    if st < 0.0 {
                        (self.base_freq * k, 0.0)
                    } else {
                        let f = exp_glide(
                            self.base_freq * 1.32 * k,
                            self.base_freq * 2.20 * k,
                            st,
                            0.52,
                        );
                        let e = env_ahr(st, 0.04, 0.14, 0.34);
                        (f, e)
                    }
                } else {
                    (self.base_freq * k, 0.0)
                };
                let p = advance_phase(&mut self.phase, f, inv_sr);
                osc_sine(p) * env
            }
        } else {
            let idx = (t / self.note_step).floor() as u8;
            if idx >= self.note_count {
                0.0
            } else {
                let lt = t - (idx as f32) * self.note_step;
                let note_dur = self.note_step * 0.65;
                if lt > note_dur {
                    0.0
                } else {
                    let up = ((self.up_mask >> (idx & 7)) & 1) == 1;
                    let f0 = self.base_freq * (1.0 + 0.05 * (idx as f32));
                    let f1 = f0 * if up { 1.3 } else { 0.75 };
                    let f = exp_glide(f0, f1, lt, note_dur);
                    let e = env_ahr(lt, 0.006, 0.005, (note_dur - 0.011).max(0.01));
                    let p = advance_phase(&mut self.phase, f, inv_sr);
                    osc_sine(p) * e
                }
            }
        };

        let s = mono * self.gain;
        (s * self.pan_l, s * self.pan_r)
    }
}

/// Continuous procedural Geetanagar ambient bed with zero heap allocations.
pub struct AmbientBed {
    sample_rate: f32,
    inv_sr: f32,

    // Wind / leaf rustle
    wind_lp_l: OnePoleLp,
    wind_lp_r: OnePoleLp,
    wind_lfo_phase: f32,

    // Mother Teresa Rd traffic hum (y = -65.0)
    traffic_brown: OnePoleLp,
    traffic_lp: Biquad,
    traffic_hiss_bp: Biquad,
    traffic_swell_phase: f32,
    traffic_level_smooth: f32,

    // Birdsong
    birds: [BirdVoice; MAX_BIRDS],
    bird_cooldown: f32,
    koel_cooldown: f32,

    // Evening Namghar kirtan drone + taal/khol (16:30..18:00)
    kirtan_level_smooth: f32,
    kirtan_drone_p1: f32,
    kirtan_drone_p2: f32,
    kirtan_drone_p3: f32,
    kirtan_drone_lp: OnePoleLp,
    kirtan_beat_time: f32,
    kirtan_taal_p: [f32; 3],
    kirtan_khol_p: f32,
    kirtan_slap_bp: Biquad,

    // Soft Bihu dhol rhythm layer (activated when triggered)
    bihu_remaining: f32,
    bihu_time: f32,
    bihu_low_p: f32,
    bihu_slap_bp: Biquad,
}

impl AmbientBed {
    pub fn new(sample_rate: f32) -> Self {
        let mut traffic_lp = Biquad::default();
        traffic_lp.set_lowpass(480.0, 0.707, sample_rate);

        let mut traffic_hiss_bp = Biquad::default();
        traffic_hiss_bp.set_bandpass(1700.0, 0.6, sample_rate);

        let mut kirtan_slap_bp = Biquad::default();
        kirtan_slap_bp.set_bandpass(1900.0, 1.4, sample_rate);

        let mut bihu_slap_bp = Biquad::default();
        bihu_slap_bp.set_bandpass(1350.0, 1.3, sample_rate);

        Self {
            sample_rate,
            inv_sr: 1.0 / sample_rate,
            wind_lp_l: OnePoleLp::default(),
            wind_lp_r: OnePoleLp::default(),
            wind_lfo_phase: 0.0,
            traffic_brown: OnePoleLp::default(),
            traffic_lp,
            traffic_hiss_bp,
            traffic_swell_phase: 0.0,
            traffic_level_smooth: 0.08,
            birds: [BirdVoice::default(); MAX_BIRDS],
            bird_cooldown: 0.35,
            koel_cooldown: 4.0,
            kirtan_level_smooth: 0.0,
            kirtan_drone_p1: 0.0,
            kirtan_drone_p2: 0.0,
            kirtan_drone_p3: 0.0,
            kirtan_drone_lp: OnePoleLp::default(),
            kirtan_beat_time: 0.0,
            kirtan_taal_p: [0.0; 3],
            kirtan_khol_p: 0.0,
            kirtan_slap_bp,
            bihu_remaining: 0.0,
            bihu_time: 0.0,
            bihu_low_p: 0.0,
            bihu_slap_bp,
        }
    }

    /// Wake the soft Bihu dhol accompaniment groove for `duration_secs`.
    pub fn trigger_bihu_rhythm(&mut self, duration_secs: f32) {
        self.bihu_remaining = self.bihu_remaining.max(duration_secs.clamp(0.5, 16.0));
    }

    #[inline]
    fn bird_activity(hour: f32) -> f32 {
        let h = hour.rem_euclid(24.0);
        if (5.5..9.5).contains(&h) {
            1.0
        } else if (9.5..16.0).contains(&h) {
            0.55
        } else if (16.0..18.5).contains(&h) {
            0.65
        } else if (18.5..19.5).contains(&h) {
            0.65 * (19.5 - h)
        } else if (4.5..5.5).contains(&h) {
            h - 4.5
        } else {
            0.03
        }
    }

    #[inline]
    fn kirtan_target(hour: f32) -> f32 {
        let h = hour.rem_euclid(24.0);
        // Active during evening namghar hours (16:30..18:00) with gentle 15-min fade edges.
        if (16.5..=18.0).contains(&h) {
            1.0
        } else if (16.25..16.5).contains(&h) {
            (h - 16.25) / 0.25
        } else if (18.0..18.25).contains(&h) {
            (18.25 - h) / 0.25
        } else {
            0.0
        }
    }

    #[inline]
    pub fn render_sample(&mut self, listener: &ListenerState, rng: &mut Rng) -> (f32, f32) {
        let sr = self.sample_rate;
        let inv_sr = self.inv_sr;

        // 1. Gentle wind & leaf rustle (one-pole lowpass filtered PRNG with slow swell)
        let wind_lfo = 0.5 + 0.5 * (advance_phase(&mut self.wind_lfo_phase, 0.17, inv_sr) * TAU).sin();
        let wind_fc = 260.0 + 300.0 * wind_lfo;
        let wl = self.wind_lp_l.process(rng.white(), wind_fc, sr);
        let wr = self.wind_lp_r.process(rng.white(), wind_fc * 1.07, sr);
        let wind_gain = 0.055 + 0.025 * wind_lfo;
        let mut out_l = wl * wind_gain;
        let mut out_r = wr * wind_gain;

        // 2. Distant Mother Teresa Rd traffic hum attenuated by distance to y = -65.0
        let dist_road = (listener.y - (-65.0)).abs();
        let road_atten = (1.0 - ((dist_road - 6.0) / 140.0).clamp(0.0, 1.0)).powf(1.5);
        let traffic_target = road_atten.max(0.05);
        self.traffic_level_smooth += (traffic_target - self.traffic_level_smooth) * (4.0 * inv_sr);

        let swell = 0.85
            + 0.15 * (advance_phase(&mut self.traffic_swell_phase, 0.13, inv_sr) * TAU).sin();
        let raw_t = rng.white();
        let brown = self.traffic_brown.process(raw_t, 140.0, sr);
        let rumble = self.traffic_lp.process(brown) * 2.2 * swell;
        let tyre_hiss = self.traffic_hiss_bp.process(rng.white()) * 0.045;
        let traffic_sig = (rumble + tyre_hiss) * (self.traffic_level_smooth * 0.28);
        out_l += traffic_sig;
        out_r += traffic_sig;

        // 3. Morning / afternoon birdsong chirps scaled by hour (masked slightly by traffic)
        let bird_act = (Self::bird_activity(listener.hour) * (1.0 - 0.5 * self.traffic_level_smooth))
            .clamp(0.0, 1.0);
        self.bird_cooldown -= inv_sr;
        self.koel_cooldown -= inv_sr;
        if self.bird_cooldown <= 0.0 && bird_act > 0.04 {
            for b in &mut self.birds {
                if !b.active {
                    if self.koel_cooldown <= 0.0 && rng.next_f32() < 0.18 {
                        b.spawn_koel(rng, bird_act);
                        self.koel_cooldown = rng.range(12.0, 22.0);
                    } else {
                        b.spawn_chirp(rng, bird_act);
                    }
                    break;
                }
            }
            let min_gap = 0.45 / bird_act.max(0.15);
            let max_gap = 1.8 / bird_act.max(0.15);
            self.bird_cooldown = rng.range(min_gap, max_gap);
        }
        for b in &mut self.birds {
            let (bl, br) = b.sample(inv_sr);
            out_l += bl;
            out_r += br;
        }

        // 4. Evening Namghar kirtan drone & taal near evening hours (16:30..18:00)
        let kirtan_tgt = Self::kirtan_target(listener.hour);
        self.kirtan_level_smooth += (kirtan_tgt - self.kirtan_level_smooth) * (2.0 * inv_sr);
        if self.kirtan_level_smooth > 0.001 {
            // Tanpura/harmonium drone: Sa (196 Hz), Pa (294 Hz), upper Sa (392 Hz)
            let p1 = advance_phase(&mut self.kirtan_drone_p1, 196.0, inv_sr);
            let p2 = advance_phase(&mut self.kirtan_drone_p2, 294.0, inv_sr);
            let p3 = advance_phase(&mut self.kirtan_drone_p3, 392.4, inv_sr);
            let drone_raw = osc_saw(p1) * 0.45 + osc_sine(p2) * 0.32 + osc_triangle(p3) * 0.23;
            let drone = self.kirtan_drone_lp.process(drone_raw, 720.0, sr) * 0.14;

            // Rhythmic 4-beat bar (0.5s per beat) with taal cymbals & khol drum
            self.kirtan_beat_time += inv_sr;
            if self.kirtan_beat_time >= 2.0 {
                self.kirtan_beat_time -= 2.0;
            }
            let beat_idx = (self.kirtan_beat_time / 0.5).floor() as u32;
            let bt = self.kirtan_beat_time - (beat_idx as f32) * 0.5;

            // Taal cymbals (inharmonic partials 3150 * [1.0, 1.47, 2.09])
            let taal_accent = if beat_idx % 2 == 0 { 1.0 } else { 0.55 };
            let taal_env = env_ahr(bt, 0.001, 0.0, 0.34) * taal_accent;
            let tp0 = advance_phase(&mut self.kirtan_taal_p[0], 3150.0, inv_sr);
            let tp1 = advance_phase(&mut self.kirtan_taal_p[1], 3150.0 * 1.47, inv_sr);
            let tp2 = advance_phase(&mut self.kirtan_taal_p[2], 3150.0 * 2.09, inv_sr);
            let taal = (osc_sine(tp0) * 0.20 + osc_sine(tp1) * 0.14 + osc_sine(tp2) * 0.08)
                * taal_env
                * 0.22;

            // Khol low head on beats 0 and 3
            let khol = if beat_idx == 0 || beat_idx == 3 {
                let kf = exp_glide(118.0, 72.0, bt, 0.26);
                let kp = advance_phase(&mut self.kirtan_khol_p, kf, inv_sr);
                osc_sine(kp) * env_ahr(bt, 0.003, 0.0, 0.28) * 0.18
            } else {
                0.0
            };

            // High head slap on off-beat of beats 1 and 3
            let slap = if (beat_idx == 1 || beat_idx == 3) && bt >= 0.25 {
                let st = bt - 0.25;
                let se = env_ahr(st, 0.001, 0.0, 0.055);
                self.kirtan_slap_bp.process(rng.white()) * se * 0.14
            } else {
                0.0
            };

            let k_lvl = self.kirtan_level_smooth;
            out_l += (drone + taal * 0.9 + khol + slap * 1.1) * k_lvl;
            out_r += (drone + taal * 1.1 + khol + slap * 0.9) * k_lvl;
        }

        // 5. Soft Bihu dhol rhythm when triggered
        if self.bihu_remaining > 0.0 {
            self.bihu_remaining = (self.bihu_remaining - inv_sr).max(0.0);
            let fade = (self.bihu_remaining / 1.2).min(1.0);
            self.bihu_time += inv_sr;
            // Bihu 8-step cycle at ~0.16s per step (1.28s bar)
            if self.bihu_time >= 1.28 {
                self.bihu_time -= 1.28;
            }
            let step = (self.bihu_time / 0.16).floor() as u32;
            let st = self.bihu_time - (step as f32) * 0.16;

            // Low bass strokes on steps 0, 3, 4; treble stick slaps on steps 2, 5, 6, 7
            let low = if step == 0 || step == 3 || step == 4 {
                let lf = exp_glide(135.0, 74.0, st, 0.14);
                let lp = advance_phase(&mut self.bihu_low_p, lf, inv_sr);
                osc_sine(lp) * env_ahr(st, 0.002, 0.0, 0.14) * 0.14
            } else {
                0.0
            };
            let slap = if step == 2 || step == 5 || step == 6 || step == 7 {
                let se = env_ahr(st, 0.001, 0.0, 0.045);
                self.bihu_slap_bp.process(rng.white()) * se * 0.12
            } else {
                0.0
            };

            out_l += (low + slap * 0.85) * fade;
            out_r += (low + slap * 1.15) * fade;
        }

        (out_l, out_r)
    }
}
