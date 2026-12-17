mod ambient;
mod dsp;
mod queue;
mod voices;

use std::sync::{Arc, Mutex};

use ambient::AmbientBed;
use dsp::{soft_clip, spatialize, Rng};
use queue::{AtomicListenerState, SfxCommand, SfxRingBuffer};
use voices::VoicePool;

pub const DEFAULT_SAMPLE_RATE: f32 = 48_000.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SfxKind {
    FootstepGrass,
    FootstepRoad,
    Jump,
    Interact,
    Coin,
    QuestComplete,
    PhotoShutter,
    KickBall,
    HornCar,
    HornAuto,
    HornBike,
    TempleBell,
    ConchShell,
    PressureCooker,
    SchoolBell,
    DholBeat,
    DogBark,
    UiClick,
}

impl SfxKind {
    pub const ALL: [SfxKind; 18] = [
        SfxKind::FootstepGrass,
        SfxKind::FootstepRoad,
        SfxKind::Jump,
        SfxKind::Interact,
        SfxKind::Coin,
        SfxKind::QuestComplete,
        SfxKind::PhotoShutter,
        SfxKind::KickBall,
        SfxKind::HornCar,
        SfxKind::HornAuto,
        SfxKind::HornBike,
        SfxKind::TempleBell,
        SfxKind::ConchShell,
        SfxKind::PressureCooker,
        SfxKind::SchoolBell,
        SfxKind::DholBeat,
        SfxKind::DogBark,
        SfxKind::UiClick,
    ];

    #[inline]
    pub(crate) const fn to_u8(self) -> u8 {
        match self {
            SfxKind::FootstepGrass => 0,
            SfxKind::FootstepRoad => 1,
            SfxKind::Jump => 2,
            SfxKind::Interact => 3,
            SfxKind::Coin => 4,
            SfxKind::QuestComplete => 5,
            SfxKind::PhotoShutter => 6,
            SfxKind::KickBall => 7,
            SfxKind::HornCar => 8,
            SfxKind::HornAuto => 9,
            SfxKind::HornBike => 10,
            SfxKind::TempleBell => 11,
            SfxKind::ConchShell => 12,
            SfxKind::PressureCooker => 13,
            SfxKind::SchoolBell => 14,
            SfxKind::DholBeat => 15,
            SfxKind::DogBark => 16,
            SfxKind::UiClick => 17,
        }
    }

    #[inline]
    pub(crate) const fn from_u8(v: u8) -> Option<Self> {
        match v {
            0 => Some(SfxKind::FootstepGrass),
            1 => Some(SfxKind::FootstepRoad),
            2 => Some(SfxKind::Jump),
            3 => Some(SfxKind::Interact),
            4 => Some(SfxKind::Coin),
            5 => Some(SfxKind::QuestComplete),
            6 => Some(SfxKind::PhotoShutter),
            7 => Some(SfxKind::KickBall),
            8 => Some(SfxKind::HornCar),
            9 => Some(SfxKind::HornAuto),
            10 => Some(SfxKind::HornBike),
            11 => Some(SfxKind::TempleBell),
            12 => Some(SfxKind::ConchShell),
            13 => Some(SfxKind::PressureCooker),
            14 => Some(SfxKind::SchoolBell),
            15 => Some(SfxKind::DholBeat),
            16 => Some(SfxKind::DogBark),
            17 => Some(SfxKind::UiClick),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub struct ListenerState {
    pub x: f32,
    pub y: f32,
    pub heading: f32,
    pub hour: f32,
    pub master_volume: f32,
    pub paused: bool,
}

impl Default for ListenerState {
    fn default() -> Self {
        Self {
            x: 0.0,
            y: 0.0,
            heading: 0.0,
            hour: 9.0,
            master_volume: 0.85,
            paused: false,
        }
    }
}

/// Shared lock-free communication channel between the game thread and audio DSP state.
struct SharedControl {
    listener: AtomicListenerState,
    sfx_queue: SfxRingBuffer,
}

impl SharedControl {
    fn new(initial: ListenerState) -> Self {
        Self {
            listener: AtomicListenerState::new(initial),
            sfx_queue: SfxRingBuffer::new(),
        }
    }
}

/// Deterministic, zero-allocation procedural DSP synthesizer for Geetanagar.
///
/// Can be driven directly via [`SynthState::render_block`] for offline/headless unit tests,
/// or hosted inside [`AudioEngine`] with a `cpal` real-time output callback.
pub struct SynthState {
    sample_rate: f32,
    inv_sr: f32,
    listener: ListenerState,
    master_gain_smooth: f32,
    ambient_enabled: bool,
    ambient: AmbientBed,
    voices: VoicePool,
    rng: Rng,
    shared: Option<Arc<SharedControl>>,
}

impl SynthState {
    pub fn new(sample_rate: f32) -> Self {
        let sr = if sample_rate.is_finite() && sample_rate >= 8_000.0 {
            sample_rate
        } else {
            DEFAULT_SAMPLE_RATE
        };
        let listener = ListenerState::default();
        Self {
            sample_rate: sr,
            inv_sr: 1.0 / sr,
            listener,
            master_gain_smooth: if listener.paused {
                0.0
            } else {
                listener.master_volume.clamp(0.0, 2.0)
            },
            ambient_enabled: true,
            ambient: AmbientBed::new(sr),
            voices: VoicePool::new(),
            rng: Rng::new(0x6E65_6574_616E_6167),
            shared: None,
        }
    }

    fn with_shared(sample_rate: f32, shared: Arc<SharedControl>) -> Self {
        let mut s = Self::new(sample_rate);
        s.shared = Some(shared);
        s
    }

    #[inline]
    pub fn sample_rate(&self) -> f32 {
        self.sample_rate
    }

    #[inline]
    pub fn update_listener(&mut self, state: ListenerState) {
        self.listener = state;
    }

    /// Enable or disable the continuous ambient bed (useful for isolating SFX in tests).
    #[inline]
    pub fn set_ambient_enabled(&mut self, enabled: bool) {
        self.ambient_enabled = enabled;
    }

    /// Trigger a procedural SFX voice immediately on this synth state.
    pub fn trigger_sfx(&mut self, kind: SfxKind, world_pos: Option<[f32; 2]>, gain: f32) {
        let (atten_gain, pan) = spatialize(
            world_pos,
            self.listener.x,
            self.listener.y,
            self.listener.heading,
            gain,
        );
        self.voices
            .spawn(kind, atten_gain, pan, self.sample_rate, &mut self.rng);
        if kind == SfxKind::DholBeat && atten_gain > 0.05 {
            self.ambient.trigger_bihu_rhythm(4.5);
        }
    }

    #[inline]
    fn sync_from_shared(&mut self) {
        if let Some(shared) = &self.shared {
            self.listener = shared.listener.load();
            while let Some(cmd) = shared.sfx_queue.pop() {
                let (atten_gain, pan) = spatialize(
                    cmd.world_pos,
                    self.listener.x,
                    self.listener.y,
                    self.listener.heading,
                    cmd.gain,
                );
                self.voices
                    .spawn(cmd.kind, atten_gain, pan, self.sample_rate, &mut self.rng);
                if cmd.kind == SfxKind::DholBeat && atten_gain > 0.05 {
                    self.ambient.trigger_bihu_rhythm(4.5);
                }
            }
        }
    }

    #[inline]
    fn next_stereo_frame(&mut self) -> (f32, f32) {
        let target_gain = if self.listener.paused {
            0.0
        } else if self.listener.master_volume.is_finite() {
            self.listener.master_volume.clamp(0.0, 2.0)
        } else {
            0.0
        };
        // ~15 ms smoothing to prevent clicks on pause/volume changes
        self.master_gain_smooth += (target_gain - self.master_gain_smooth) * (65.0 * self.inv_sr);

        let (amb_l, amb_r) = if self.ambient_enabled {
            self.ambient.render_sample(&self.listener, &mut self.rng)
        } else {
            (0.0, 0.0)
        };
        let (sfx_l, sfx_r) = self
            .voices
            .render_sample(self.sample_rate, self.inv_sr, &mut self.rng);

        let g = self.master_gain_smooth;
        (soft_clip((amb_l + sfx_l) * g), soft_clip((amb_r + sfx_r) * g))
    }

    /// Render an interleaved stereo (`[L, R, L, R, ...]`) f32 PCM block with zero heap allocations.
    pub fn render_block(&mut self, out_interleaved: &mut [f32]) {
        self.sync_from_shared();
        let mut chunks = out_interleaved.chunks_exact_mut(2);
        for frame in &mut chunks {
            let (l, r) = self.next_stereo_frame();
            frame[0] = l;
            frame[1] = r;
        }
        // Handle any trailing odd sample gracefully.
        let rem = chunks.into_remainder();
        if let Some(last) = rem.first_mut() {
            let (l, r) = self.next_stereo_frame();
            *last = 0.5 * (l + r);
        }
    }

    #[cfg(feature = "audio-output")]
    fn render_into_channels<T, F>(&mut self, out: &mut [T], channels: usize, convert: F)
    where
        F: Fn(f32) -> T,
    {
        self.sync_from_shared();
        if channels == 0 {
            return;
        }
        for frame in out.chunks_mut(channels) {
            let (l, r) = self.next_stereo_frame();
            match channels {
                1 => frame[0] = convert(0.5 * (l + r)),
                2 => {
                    frame[0] = convert(l);
                    frame[1] = convert(r);
                }
                _ => {
                    frame[0] = convert(l);
                    frame[1] = convert(r);
                    for s in &mut frame[2..] {
                        *s = convert(0.0);
                    }
                }
            }
        }
    }
}

/// Lock-free procedural audio engine for Geetanagar.
///
/// Starts a 48kHz stereo `cpal` output stream when the `audio-output` feature is enabled
/// and an audio device is available; otherwise falls back silently to headless mode.
pub struct AudioEngine {
    shared: Arc<SharedControl>,
    synth: Arc<Mutex<SynthState>>,
    #[cfg(feature = "audio-output")]
    _stream: Option<cpal::Stream>,
}

impl Default for AudioEngine {
    fn default() -> Self {
        Self::new()
    }
}

impl AudioEngine {
    pub fn new() -> Self {
        let shared = Arc::new(SharedControl::new(ListenerState::default()));

        #[cfg(feature = "audio-output")]
        {
            if let Some((stream, synth)) = try_start_cpal_stream(Arc::clone(&shared)) {
                return Self {
                    shared,
                    synth,
                    _stream: Some(stream),
                };
            }
            let synth = Arc::new(Mutex::new(SynthState::with_shared(
                DEFAULT_SAMPLE_RATE,
                Arc::clone(&shared),
            )));
            Self {
                shared,
                synth,
                _stream: None,
            }
        }

        #[cfg(not(feature = "audio-output"))]
        {
            log::debug!("geet-audio: initialized in headless mode (audio-output disabled)");
            let synth = Arc::new(Mutex::new(SynthState::with_shared(
                DEFAULT_SAMPLE_RATE,
                Arc::clone(&shared),
            )));
            Self { shared, synth }
        }
    }

    /// Lock-free update of the listener's world position, heading, time-of-day, volume, and pause flag.
    #[inline]
    pub fn update_listener(&self, state: ListenerState) {
        self.shared.listener.store(state);
    }

    /// Lock-free enqueue of a procedural sound effect.
    #[inline]
    pub fn play_sfx(&self, kind: SfxKind, world_pos: Option<[f32; 2]>, gain: f32) {
        let _ = self.shared.sfx_queue.push(SfxCommand {
            kind,
            world_pos,
            gain,
        });
    }

    /// Render an interleaved stereo f32 PCM block deterministically (ideal for headless testing).
    pub fn render_block(&mut self, out_interleaved: &mut [f32]) {
        if let Ok(mut synth) = self.synth.lock() {
            synth.render_block(out_interleaved);
        } else {
            out_interleaved.fill(0.0);
        }
    }
}

#[cfg(feature = "audio-output")]
fn try_start_cpal_stream(
    shared: Arc<SharedControl>,
) -> Option<(cpal::Stream, Arc<Mutex<SynthState>>)> {
    use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
    use cpal::{SampleFormat, SampleRate, StreamConfig};

    let host = cpal::default_host();
    let device = match host.default_output_device() {
        Some(d) => d,
        None => {
            log::info!("geet-audio: no audio output device detected; running in headless mode");
            return None;
        }
    };

    // Prefer 48kHz stereo if supported; otherwise use the device's default output config.
    let (stream_config, sample_format) = match device.supported_output_configs() {
        Ok(configs) => {
            let mut chosen: Option<(StreamConfig, SampleFormat)> = None;
            for range in configs {
                let target_sr = SampleRate(48_000);
                if range.channels() >= 2
                    && range.min_sample_rate() <= target_sr
                    && range.max_sample_rate() >= target_sr
                {
                    let fmt = range.sample_format();
                    let cfg = range.with_sample_rate(target_sr).config();
                    if fmt == SampleFormat::F32 {
                        chosen = Some((cfg, fmt));
                        break;
                    } else if chosen.is_none() {
                        chosen = Some((cfg, fmt));
                    }
                }
            }
            if let Some(c) = chosen {
                c
            } else {
                let def = device.default_output_config().ok()?;
                let fmt = def.sample_format();
                (def.config(), fmt)
            }
        }
        Err(_) => {
            let def = device.default_output_config().ok()?;
            let fmt = def.sample_format();
            (def.config(), fmt)
        }
    };

    let sample_rate = stream_config.sample_rate.0 as f32;
    let channels = stream_config.channels as usize;
    let synth = Arc::new(Mutex::new(SynthState::with_shared(sample_rate, shared)));
    let synth_cb = Arc::clone(&synth);

    let err_fn = |err| {
        log::warn!("geet-audio: output stream error: {err}");
    };

    let stream_res = match sample_format {
        SampleFormat::F32 => device.build_output_stream(
            &stream_config,
            move |data: &mut [f32], _: &cpal::OutputCallbackInfo| {
                if let Ok(mut s) = synth_cb.try_lock() {
                    s.render_into_channels(data, channels, |x| x);
                } else {
                    data.fill(0.0);
                }
            },
            err_fn,
            None,
        ),
        SampleFormat::I16 => device.build_output_stream(
            &stream_config,
            move |data: &mut [i16], _: &cpal::OutputCallbackInfo| {
                if let Ok(mut s) = synth_cb.try_lock() {
                    s.render_into_channels(data, channels, |x| {
                        (x.clamp(-1.0, 1.0) * (i16::MAX as f32)) as i16
                    });
                } else {
                    data.fill(0);
                }
            },
            err_fn,
            None,
        ),
        SampleFormat::U16 => device.build_output_stream(
            &stream_config,
            move |data: &mut [u16], _: &cpal::OutputCallbackInfo| {
                if let Ok(mut s) = synth_cb.try_lock() {
                    s.render_into_channels(data, channels, |x| {
                        ((x.clamp(-1.0, 1.0) * 0.5 + 0.5) * (u16::MAX as f32)) as u16
                    });
                } else {
                    data.fill(u16::MAX / 2);
                }
            },
            err_fn,
            None,
        ),
        other => {
            log::info!("geet-audio: unsupported sample format {other:?}; falling back to headless");
            return None;
        }
    };

    let stream = match stream_res {
        Ok(s) => s,
        Err(e) => {
            log::info!("geet-audio: failed to build output stream ({e}); falling back to headless");
            return None;
        }
    };

    if let Err(e) = stream.play() {
        log::info!("geet-audio: failed to start output stream ({e}); falling back to headless");
        return None;
    }

    Some((stream, synth))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn analyze_stereo(buf: &[f32]) -> (f32, f32, f32, f32) {
        let mut peak = 0.0f32;
        let mut energy_l = 0.0f32;
        let mut energy_r = 0.0f32;
        let mut all_finite = true;
        for frame in buf.chunks_exact(2) {
            let l = frame[0];
            let r = frame[1];
            if !l.is_finite() || !r.is_finite() {
                all_finite = false;
            }
            peak = peak.max(l.abs()).max(r.abs());
            energy_l += l * l;
            energy_r += r * r;
        }
        assert!(all_finite, "PCM output contained NaN or Inf");
        assert!(peak <= 1.0, "PCM output exceeded [-1.0, 1.0] bound: {peak}");
        let frames = (buf.len() / 2).max(1) as f32;
        (peak, (energy_l / frames).sqrt(), (energy_r / frames).sqrt(), energy_l + energy_r)
    }

    #[test]
    fn every_sfx_kind_produces_nonzero_finite_bounded_pcm() {
        for &kind in &SfxKind::ALL {
            let mut synth = SynthState::new(DEFAULT_SAMPLE_RATE);
            synth.set_ambient_enabled(false);
            synth.update_listener(ListenerState {
                master_volume: 1.0,
                paused: false,
                ..ListenerState::default()
            });
            synth.trigger_sfx(kind, None, 0.9);

            // Render 0.4s (19200 stereo frames = 38400 samples)
            let mut buf = vec![0.0f32; 19_200 * 2];
            synth.render_block(&mut buf);

            let (peak, rms_l, rms_r, _) = analyze_stereo(&buf);
            assert!(
                peak > 0.005,
                "SfxKind::{kind:?} produced near-silent peak {peak}"
            );
            assert!(
                rms_l > 0.0005 && rms_r > 0.0005,
                "SfxKind::{kind:?} produced weak stereo RMS ({rms_l}, {rms_r})"
            );
        }
    }

    #[test]
    fn ambient_bed_varies_by_hour_and_road_distance() {
        // Near Mother Teresa Rd (y = -65) vs far away (y = 220)
        let mut near_synth = SynthState::new(DEFAULT_SAMPLE_RATE);
        near_synth.update_listener(ListenerState {
            x: 0.0,
            y: -65.0,
            heading: 0.0,
            hour: 12.0,
            master_volume: 1.0,
            paused: false,
        });

        let mut far_synth = SynthState::new(DEFAULT_SAMPLE_RATE);
        far_synth.update_listener(ListenerState {
            x: 0.0,
            y: 220.0,
            heading: 0.0,
            hour: 12.0,
            master_volume: 1.0,
            paused: false,
        });

        let mut buf_near = vec![0.0f32; 48_000 * 2];
        let mut buf_far = vec![0.0f32; 48_000 * 2];
        near_synth.render_block(&mut buf_near);
        far_synth.render_block(&mut buf_far);

        let (peak_near, _, _, energy_near) = analyze_stereo(&buf_near);
        let (peak_far, _, _, energy_far) = analyze_stereo(&buf_far);
        assert!(peak_near > 0.01 && peak_far > 0.002);
        assert!(
            energy_near > energy_far,
            "Traffic hum should be louder near Mother Teresa Rd y=-65 ({energy_near}) than at y=220 ({energy_far})"
        );

        // Evening namghar kirtan hours (17:15) vs quiet night (23:00)
        let mut eve_synth = SynthState::new(DEFAULT_SAMPLE_RATE);
        eve_synth.update_listener(ListenerState {
            x: 0.0,
            y: 220.0,
            heading: 0.0,
            hour: 17.25,
            master_volume: 1.0,
            paused: false,
        });

        let mut night_synth = SynthState::new(DEFAULT_SAMPLE_RATE);
        night_synth.update_listener(ListenerState {
            x: 0.0,
            y: 220.0,
            heading: 0.0,
            hour: 23.0,
            master_volume: 1.0,
            paused: false,
        });

        let mut buf_eve = vec![0.0f32; 48_000 * 2];
        let mut buf_night = vec![0.0f32; 48_000 * 2];
        eve_synth.render_block(&mut buf_eve);
        night_synth.render_block(&mut buf_night);

        let (_, _, _, energy_eve) = analyze_stereo(&buf_eve);
        let (_, _, _, energy_night) = analyze_stereo(&buf_night);
        assert!(
            energy_eve > energy_night * 1.5,
            "Evening kirtan bed ({energy_eve}) should be clearly louder than quiet night ({energy_night})"
        );
    }

    #[test]
    fn stereo_panning_and_distance_attenuation() {
        // Heading = 0 -> right vector is (sin(0), -cos(0)) = (0, -1)
        // So world_pos = (0, -12) is to the listener's RIGHT, (0, +12) is to the LEFT.
        let mut right_synth = SynthState::new(DEFAULT_SAMPLE_RATE);
        right_synth.set_ambient_enabled(false);
        right_synth.update_listener(ListenerState {
            x: 0.0,
            y: 0.0,
            heading: 0.0,
            hour: 9.0,
            master_volume: 1.0,
            paused: false,
        });
        right_synth.trigger_sfx(SfxKind::TempleBell, Some([0.0, -12.0]), 1.0);
        let mut buf_r = vec![0.0f32; 8_000 * 2];
        right_synth.render_block(&mut buf_r);
        let (_, rms_l, rms_r, _) = analyze_stereo(&buf_r);
        assert!(
            rms_r > rms_l * 2.0,
            "Expected right-panned sound to be louder on R ({rms_r}) than L ({rms_l})"
        );

        // Distance attenuation: 5m vs 40m
        let mut close_synth = SynthState::new(DEFAULT_SAMPLE_RATE);
        close_synth.set_ambient_enabled(false);
        close_synth.trigger_sfx(SfxKind::HornCar, Some([5.0, 0.0]), 1.0);
        let mut buf_close = vec![0.0f32; 8_000 * 2];
        close_synth.render_block(&mut buf_close);
        let (_, _, _, e_close) = analyze_stereo(&buf_close);

        let mut dist_synth = SynthState::new(DEFAULT_SAMPLE_RATE);
        dist_synth.set_ambient_enabled(false);
        dist_synth.trigger_sfx(SfxKind::HornCar, Some([40.0, 0.0]), 1.0);
        let mut buf_dist = vec![0.0f32; 8_000 * 2];
        dist_synth.render_block(&mut buf_dist);
        let (_, _, _, e_dist) = analyze_stereo(&buf_dist);

        assert!(
            e_close > e_dist * 4.0,
            "Expected closer sound ({e_close}) to be much louder than distant sound ({e_dist})"
        );
    }

    #[test]
    fn master_limiter_and_voice_pool_stay_bounded_and_pause_mutes() {
        let mut synth = SynthState::new(DEFAULT_SAMPLE_RATE);
        synth.update_listener(ListenerState {
            master_volume: 2.0,
            paused: false,
            ..ListenerState::default()
        });
        // Trigger more than MAX_VOICES (32) simultaneously
        for i in 0..48 {
            let kind = SfxKind::ALL[i % SfxKind::ALL.len()];
            synth.trigger_sfx(kind, None, 1.5);
        }
        assert!(synth.voices.active_count() <= voices::MAX_VOICES);

        let mut buf = vec![0.0f32; 12_000 * 2];
        synth.render_block(&mut buf);
        let (peak, _, _, _) = analyze_stereo(&buf);
        assert!(peak > 0.5 && peak <= 1.0);

        // Pause and verify output decays to silence
        synth.update_listener(ListenerState {
            master_volume: 1.0,
            paused: true,
            ..ListenerState::default()
        });
        let mut warmup = vec![0.0f32; 16_000 * 2];
        synth.render_block(&mut warmup);
        let mut muted = vec![0.0f32; 4_000 * 2];
        synth.render_block(&mut muted);
        let (muted_peak, _, _, _) = analyze_stereo(&muted);
        assert!(
            muted_peak < 1e-4,
            "Paused audio should mute cleanly, got peak {muted_peak}"
        );
    }

    #[test]
    fn audio_engine_headless_end_to_end() {
        let mut engine = AudioEngine::new();
        engine.update_listener(ListenerState {
            x: 10.0,
            y: -40.0,
            heading: 0.5,
            hour: 7.5,
            master_volume: 0.9,
            paused: false,
        });
        engine.play_sfx(SfxKind::ConchShell, Some([14.0, -38.0]), 0.85);
        engine.play_sfx(SfxKind::DholBeat, None, 0.8);

        let mut buf = vec![0.0f32; 24_000 * 2];
        engine.render_block(&mut buf);
        let (peak, rms_l, rms_r, _) = analyze_stereo(&buf);
        assert!(peak > 0.05 && rms_l > 0.005 && rms_r > 0.005);
    }
}
