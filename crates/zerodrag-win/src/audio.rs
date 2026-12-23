use std::collections::VecDeque;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::JoinHandle;
use std::time::Duration;

/// Configuration for audio capture, resampling, and voice activity detection.
#[derive(Debug, Clone, PartialEq)]
pub struct AudioConfig {
    /// Target mono output sample rate in Hz (default: 16_000).
    pub sample_rate_hz: u32,
    /// Frame duration in milliseconds (default: 20).
    pub frame_ms: u32,
    /// Minimum normalized RMS threshold [0.0, 1.0] for speech detection.
    pub vad_rms_threshold: f32,
    /// Continuous silence duration (ms) required to emit `VadEvent::SpeechEnd` (default: 900).
    pub endpoint_silence_ms: u32,
    /// Continuous speech duration (ms) required during Thinking/Acting to emit `VadEvent::BargeIn` (default: 450).
    pub barge_in_speech_ms: u32,
}

impl Default for AudioConfig {
    fn default() -> Self {
        Self {
            sample_rate_hz: 16_000,
            frame_ms: 20,
            vad_rms_threshold: 0.025,
            endpoint_silence_ms: 900,
            barge_in_speech_ms: 450,
        }
    }
}

/// Current conversational voice pipeline state.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VoiceState {
    Idle,
    Listening,
    Thinking,
    Acting,
}

/// Events emitted by [`NoiseGateVad`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum VadEvent {
    SpeechStart,
    SpeechChunk(Vec<i16>),
    SpeechEnd,
    BargeIn,
}

/// Steady background sound (fan, hum, music) at least ~10 dB below peak speech
/// for this duration closes the utterance and raises the adaptive noise floor.
const NOISE_ESCAPE_MS: u32 = 750;
/// Amplitude ratio corresponding to -10 dB relative to peak utterance RMS.
const NOISE_ESCAPE_PEAK_RATIO: f32 = 0.316;
/// Max amplitude ratio (~6 dB) allowed within a steady noise run.
const NOISE_STEADY_SPREAD_RATIO: f32 = 2.0;

/// Max number of 20ms frames retained in the barge-in pre-roll buffer (~300ms).
const BARGE_IN_PREROLL_FRAMES: usize = 15;
/// Max number of 20ms frames retained in the speech-start pre-roll buffer (~150ms).
const SPEECH_PREROLL_FRAMES: usize = 8;

/// Fixed-size PCM-16 frame re-chunker that carries partial remainders across pushes.
#[derive(Debug, Clone)]
pub struct FrameSlicer {
    frame_samples: usize,
    remainder: Vec<i16>,
}

impl FrameSlicer {
    /// Creates a new slicer emitting frames of exactly `frame_samples` samples.
    pub fn new(frame_samples: usize) -> Self {
        Self {
            frame_samples: frame_samples.max(1),
            remainder: Vec::new(),
        }
    }

    /// Appends `samples` and returns all complete fixed-size frames ready to process.
    pub fn push(&mut self, samples: &[i16]) -> Vec<Vec<i16>> {
        if samples.is_empty() {
            return Vec::new();
        }
        self.remainder.extend_from_slice(samples);
        let full_frames = self.remainder.len() / self.frame_samples;
        if full_frames == 0 {
            return Vec::new();
        }
        let consume = full_frames * self.frame_samples;
        let mut out = Vec::with_capacity(full_frames);
        for chunk in self.remainder[..consume].chunks_exact(self.frame_samples) {
            out.push(chunk.to_vec());
        }
        self.remainder.drain(..consume);
        out
    }

    /// Discards any buffered partial remainder samples.
    pub fn clear(&mut self) {
        self.remainder.clear();
    }
}

/// Stateful RMS + adaptive noise-floor VAD with silence endpointing, steady-noise escape, and barge-in gating.
#[derive(Debug, Clone)]
pub struct NoiseGateVad {
    config: AudioConfig,
    noise_floor: f32,
    in_speech: bool,
    silence_accum_ms: u32,
    barge_in_accum_ms: u32,
    barge_in_triggered: bool,
    peak_rms: f32,
    steady_ms: u32,
    steady_lo: f32,
    steady_hi: f32,
    preroll: VecDeque<Vec<i16>>,
    speech_preroll: VecDeque<Vec<i16>>,
}

impl NoiseGateVad {
    /// Creates a new VAD instance with the given [`AudioConfig`].
    pub fn new(config: AudioConfig) -> Self {
        let initial_floor = (config.vad_rms_threshold * 0.25).clamp(0.0005, 0.25);
        Self {
            config,
            noise_floor: initial_floor,
            in_speech: false,
            silence_accum_ms: 0,
            barge_in_accum_ms: 0,
            barge_in_triggered: false,
            peak_rms: 0.0,
            steady_ms: 0,
            steady_lo: 0.0,
            steady_hi: 0.0,
            preroll: VecDeque::with_capacity(BARGE_IN_PREROLL_FRAMES),
            speech_preroll: VecDeque::with_capacity(SPEECH_PREROLL_FRAMES),
        }
    }

    /// Returns the active configuration.
    pub fn config(&self) -> &AudioConfig {
        &self.config
    }

    /// Returns the current adaptive noise floor estimate in normalized RMS units.
    pub fn noise_floor(&self) -> f32 {
        self.noise_floor
    }

    /// Resets transient speech/silence/barge-in counters while keeping config.
    pub fn reset(&mut self) {
        self.in_speech = false;
        self.silence_accum_ms = 0;
        self.barge_in_accum_ms = 0;
        self.barge_in_triggered = false;
        self.peak_rms = 0.0;
        self.steady_ms = 0;
        self.steady_lo = 0.0;
        self.steady_hi = 0.0;
        self.preroll.clear();
        self.speech_preroll.clear();
    }

    fn update_steady_noise(&mut self, rms: f32, is_speech: bool, frame_ms: u32) -> bool {
        if !is_speech {
            self.steady_ms = 0;
            return false;
        }
        self.peak_rms = self.peak_rms.max(rms);
        if rms > self.peak_rms * NOISE_ESCAPE_PEAK_RATIO {
            self.steady_ms = 0;
            return false;
        }
        let lo = if self.steady_ms > 0 {
            self.steady_lo.min(rms)
        } else {
            rms
        };
        let hi = if self.steady_ms > 0 {
            self.steady_hi.max(rms)
        } else {
            rms
        };
        if self.steady_ms > 0 && lo > 0.0 && hi <= lo * NOISE_STEADY_SPREAD_RATIO {
            self.steady_lo = lo;
            self.steady_hi = hi;
            self.steady_ms = self.steady_ms.saturating_add(frame_ms);
        } else {
            self.steady_lo = rms;
            self.steady_hi = rms;
            self.steady_ms = frame_ms;
        }
        if self.steady_ms >= NOISE_ESCAPE_MS {
            self.noise_floor = self.noise_floor.max(self.steady_hi).clamp(0.0005, 0.25);
            return true;
        }
        false
    }

    /// Processes a mono PCM-16 frame under the current [`VoiceState`].
    pub fn process_frame(&mut self, samples: &[i16], state: VoiceState) -> Vec<VadEvent> {
        if samples.is_empty() {
            return Vec::new();
        }

        let sample_rate = self.config.sample_rate_hz.max(1) as u64;
        let frame_ms = ((samples.len() as u64 * 1000) / sample_rate).max(1) as u32;

        let rms = compute_rms_i16(samples);
        let adaptive_threshold = self.config.vad_rms_threshold.max(self.noise_floor * 2.5);
        let is_speech = rms >= adaptive_threshold;

        if !is_speech && !self.in_speech {
            self.noise_floor = (self.noise_floor * 0.95 + rms * 0.05).clamp(0.0005, 0.25);
        }

        let mut events = Vec::new();

        match state {
            VoiceState::Thinking | VoiceState::Acting => {
                self.speech_preroll.clear();
                if is_speech {
                    self.silence_accum_ms = 0;
                    self.barge_in_accum_ms = self.barge_in_accum_ms.saturating_add(frame_ms);

                    if !self.barge_in_triggered
                        && self.barge_in_accum_ms >= self.config.barge_in_speech_ms
                    {
                        self.barge_in_triggered = true;
                        self.in_speech = true;
                        self.peak_rms = rms;
                        self.steady_ms = 0;
                        events.push(VadEvent::BargeIn);
                        for buffered in self.preroll.drain(..) {
                            events.push(VadEvent::SpeechChunk(buffered));
                        }
                        events.push(VadEvent::SpeechChunk(samples.to_vec()));
                    } else if self.in_speech {
                        if self.update_steady_noise(rms, is_speech, frame_ms) {
                            self.reset();
                            events.push(VadEvent::SpeechEnd);
                        } else {
                            events.push(VadEvent::SpeechChunk(samples.to_vec()));
                        }
                    } else {
                        if self.preroll.len() >= BARGE_IN_PREROLL_FRAMES {
                            self.preroll.pop_front();
                        }
                        self.preroll.push_back(samples.to_vec());
                    }
                } else {
                    self.barge_in_accum_ms = 0;
                    self.steady_ms = 0;
                    if self.in_speech {
                        self.silence_accum_ms = self.silence_accum_ms.saturating_add(frame_ms);
                        if self.silence_accum_ms >= self.config.endpoint_silence_ms {
                            self.reset();
                            events.push(VadEvent::SpeechEnd);
                        } else {
                            events.push(VadEvent::SpeechChunk(samples.to_vec()));
                        }
                    } else {
                        self.preroll.clear();
                    }
                }
            }
            VoiceState::Idle | VoiceState::Listening => {
                self.barge_in_accum_ms = 0;
                self.barge_in_triggered = false;
                self.preroll.clear();

                if is_speech {
                    self.silence_accum_ms = 0;
                    if !self.in_speech {
                        self.in_speech = true;
                        self.peak_rms = rms;
                        self.steady_ms = 0;
                        events.push(VadEvent::SpeechStart);
                        // Flush pre-roll chunks immediately after SpeechStart (preserving VadEvent shape).
                        for buffered in self.speech_preroll.drain(..) {
                            events.push(VadEvent::SpeechChunk(buffered));
                        }
                        events.push(VadEvent::SpeechChunk(samples.to_vec()));
                    } else if self.update_steady_noise(rms, is_speech, frame_ms) {
                        self.reset();
                        events.push(VadEvent::SpeechEnd);
                    } else {
                        events.push(VadEvent::SpeechChunk(samples.to_vec()));
                    }
                } else {
                    self.steady_ms = 0;
                    if self.in_speech {
                        self.silence_accum_ms = self.silence_accum_ms.saturating_add(frame_ms);
                        if self.silence_accum_ms >= self.config.endpoint_silence_ms {
                            self.reset();
                            events.push(VadEvent::SpeechEnd);
                        } else {
                            events.push(VadEvent::SpeechChunk(samples.to_vec()));
                        }
                    } else {
                        if self.speech_preroll.len() >= SPEECH_PREROLL_FRAMES {
                            self.speech_preroll.pop_front();
                        }
                        self.speech_preroll.push_back(samples.to_vec());
                    }
                }
            }
        }

        events
    }
}

/// Signals emitted by [`EarlyPauseDetector`] to start or discard speculative transcription.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EarlySignal {
    None,
    StartEarly,
    Invalidate,
}

/// Fixed 30 ms analysis window for [`EarlyPauseDetector`].
const EARLY_WINDOW_MS: u32 = 30;
/// Absolute minimum normalized RMS (~ -45 dBFS) required to count as voice.
const EARLY_MIN_VOICE_RMS: f32 = 0.0056;
/// Absolute minimum normalized RMS (~ -51 dBFS) above which audio is no longer quiet.
const EARLY_MIN_QUIET_RMS: f32 = 0.0028;

/// Asymmetric two-threshold pause detector for starting speech-to-text before endpointing completes.
#[derive(Debug, Clone)]
pub struct EarlyPauseDetector {
    sample_rate_hz: u32,
    pause_ms: u32,
    initial_noise_floor: f32,
    noise_floor: f32,
    min_voice_rms: f32,
    min_quiet_rms: f32,
    heard: bool,
    silent_samples: u64,
    triggered: bool,
    slicer: FrameSlicer,
}

impl EarlyPauseDetector {
    /// Creates a new detector using 30 ms windows at `sample_rate_hz`.
    pub fn new(sample_rate_hz: u32, pause_ms: u32, initial_noise_floor: f32) -> Self {
        let rate = sample_rate_hz.max(1);
        let floor = initial_noise_floor.clamp(0.0001, 0.25);
        let window_samples =
            ((u64::from(rate) * u64::from(EARLY_WINDOW_MS)) / 1000).max(1) as usize;
        Self {
            sample_rate_hz: rate,
            pause_ms,
            initial_noise_floor: floor,
            noise_floor: floor,
            min_voice_rms: EARLY_MIN_VOICE_RMS,
            min_quiet_rms: EARLY_MIN_QUIET_RMS,
            heard: false,
            silent_samples: 0,
            triggered: false,
            slicer: FrameSlicer::new(window_samples),
        }
    }

    /// Feeds PCM-16 mono samples (carrying partial 30 ms remainders across calls).
    pub fn feed(&mut self, samples: &[i16]) -> EarlySignal {
        let mut invalidated = false;

        for window in self.slicer.push(samples) {
            let rms = compute_rms_i16(&window);
            let voice_thresh = self.min_voice_rms.max(self.noise_floor * 4.0);
            let quiet_thresh = self.min_quiet_rms.max(self.noise_floor * 2.0);

            let is_voice = rms > voice_thresh;
            let is_sound = !is_voice && rms > quiet_thresh;

            // Update the noise floor only before speech starts so soft trailing
            // words over steady room noise never raise the floor over themselves.
            if !self.heard && !is_voice {
                self.noise_floor = (self.noise_floor * 0.95 + rms * 0.05).clamp(0.0001, 0.25);
            }

            if !is_voice && !(is_sound && self.heard) {
                self.silent_samples = self.silent_samples.saturating_add(window.len() as u64);
                continue;
            }

            if is_voice {
                self.heard = true;
            }
            self.silent_samples = 0;
            if self.triggered {
                self.triggered = false;
                invalidated = true;
            }
        }

        if invalidated {
            return EarlySignal::Invalidate;
        }

        if self.heard
            && !self.triggered
            && self.silent_samples.saturating_mul(1000)
                >= u64::from(self.pause_ms).saturating_mul(u64::from(self.sample_rate_hz))
        {
            self.triggered = true;
            return EarlySignal::StartEarly;
        }

        EarlySignal::None
    }

    /// Clears speech/pause state and partial window remainder for a new utterance.
    pub fn reset(&mut self) {
        self.noise_floor = self.initial_noise_floor;
        self.heard = false;
        self.silent_samples = 0;
        self.triggered = false;
        self.slicer.clear();
    }
}

/// Computes normalized RMS [0.0, 1.0] for a slice of 16-bit PCM samples.
fn compute_rms_i16(samples: &[i16]) -> f32 {
    if samples.is_empty() {
        return 0.0;
    }
    let sum_sq: f64 = samples
        .iter()
        .map(|&s| {
            let norm = f64::from(s) / 32768.0;
            norm * norm
        })
        .sum();
    (sum_sq / samples.len() as f64).sqrt() as f32
}

/// Stateful linear resampler preserving fractional phase and boundary sample across packets.
#[derive(Debug, Default, Clone)]
pub struct ResamplerState {
    phase: f64,
    last_sample: Option<f32>,
}

impl ResamplerState {
    pub fn process(&mut self, samples: &[f32], src_rate: u32, dst_rate: u32) -> Vec<i16> {
        if samples.is_empty() || src_rate == 0 || dst_rate == 0 {
            return Vec::new();
        }
        if src_rate == dst_rate {
            self.phase = 0.0;
            self.last_sample = samples.last().copied();
            return samples
                .iter()
                .map(|&s| (s.clamp(-1.0, 1.0) * 32767.0).round() as i16)
                .collect();
        }
        let ratio = f64::from(src_rate) / f64::from(dst_rate);
        let est = ((samples.len() as f64) / ratio).ceil() as usize + 1;
        let mut out = Vec::with_capacity(est);
        let mut pos = self.phase;
        let len_f = samples.len() as f64;
        while pos < len_f {
            let idx = pos.floor() as isize;
            let frac = (pos - idx as f64) as f32;
            let s0 = if idx < 0 {
                self.last_sample.unwrap_or(samples[0])
            } else {
                samples[idx as usize]
            };
            let s1 = samples.get((idx + 1) as usize).copied().unwrap_or(s0);
            let interp = s0 + (s1 - s0) * frac;
            out.push((interp.clamp(-1.0, 1.0) * 32767.0).round() as i16);
            pos += ratio;
        }
        self.phase = pos - len_f;
        self.last_sample = samples.last().copied();
        out
    }
}

/// Linearly resamples mono `f32` samples from `src_rate` Hz to `dst_rate` Hz and quantizes to PCM-16.
pub fn downsample_mono_f32_to_pcm16(samples: &[f32], src_rate: u32, dst_rate: u32) -> Vec<i16> {
    if samples.is_empty() || src_rate == 0 || dst_rate == 0 {
        return Vec::new();
    }

    if src_rate == dst_rate {
        return samples
            .iter()
            .map(|&s| (s.clamp(-1.0, 1.0) * 32767.0).round() as i16)
            .collect();
    }

    let out_len = ((samples.len() as u64 * u64::from(dst_rate)) / u64::from(src_rate)) as usize;
    if out_len == 0 {
        return Vec::new();
    }

    let ratio = f64::from(src_rate) / f64::from(dst_rate);
    let mut out = Vec::with_capacity(out_len);

    for i in 0..out_len {
        let src_pos = i as f64 * ratio;
        let idx = src_pos.floor() as usize;
        if idx >= samples.len() {
            break;
        }
        let frac = (src_pos - idx as f64) as f32;
        let s0 = samples[idx];
        let s1 = samples.get(idx + 1).copied().unwrap_or(s0);
        let interp = s0 + (s1 - s0) * frac;
        out.push((interp.clamp(-1.0, 1.0) * 32767.0).round() as i16);
    }

    out
}

/// Returns `true` when the active WASAPI capture device should be reopened on a new default endpoint.
pub fn should_reopen_device(current_id: &str, latest_default_id: Option<&str>) -> bool {
    let Some(latest) = latest_default_id else {
        return false;
    };
    !latest.is_empty() && latest != current_id
}

/// Handle to a background WASAPI capture thread.
pub struct WasapiCaptureHandle {
    stop_flag: Arc<AtomicBool>,
    join_handle: Option<JoinHandle<()>>,
}

impl WasapiCaptureHandle {
    /// Signals the background capture thread to stop and waits for it to exit.
    pub fn stop(&mut self) {
        self.stop_flag.store(true, Ordering::SeqCst);
        if let Some(handle) = self.join_handle.take() {
            let _ = handle.join();
        }
    }
}

impl Drop for WasapiCaptureHandle {
    fn drop(&mut self) {
        self.stop();
    }
}

/// Bounded digital automatic gain control (AGC) for quiet microphones
/// (for example, Bluetooth HFP headsets configured at low Windows input gain).
#[derive(Debug, Clone)]
pub struct AutoGain {
    target_rms: f32,
    min_active_rms: f32,
    max_gain: f32,
    current_gain: f32,
}

impl Default for AutoGain {
    fn default() -> Self {
        Self {
            target_rms: 0.08,
            min_active_rms: 0.004,
            max_gain: 16.0,
            current_gain: 1.0,
        }
    }
}

impl AutoGain {
    /// Returns the currently applied linear gain factor.
    pub fn current_gain(&self) -> f32 {
        self.current_gain
    }

    /// Smoothly scales `samples` in place, boosting active quiet speech toward `target_rms`
    /// while leaving near-silent background noise unamplified.
    pub fn process_in_place(&mut self, samples: &mut [f32]) {
        if samples.is_empty() {
            return;
        }
        let sum_sq: f64 = samples.iter().map(|&s| f64::from(s) * f64::from(s)).sum();
        let rms = (sum_sq / samples.len() as f64).sqrt() as f32;

        let g = self.update(rms);
        if (g - 1.0).abs() > 0.01 {
            for s in samples.iter_mut() {
                *s = (*s * g).clamp(-1.0, 1.0);
            }
        }
    }

    pub fn update(&mut self, rms: f32) -> f32 {
        let desired_gain = if rms >= self.min_active_rms {
            (self.target_rms / rms).clamp(1.0, self.max_gain)
        } else {
            1.0
        };

        // Fast attack for speech, gentle release back to 1.0x during silence.
        let alpha = if desired_gain > self.current_gain {
            0.35
        } else {
            0.10
        };
        self.current_gain = (self.current_gain + (desired_gain - self.current_gain) * alpha)
            .clamp(1.0, self.max_gain);

        self.current_gain
    }
}

/// Windows WASAPI shared-mode audio capture handle.
pub struct WasapiCapture {
    config: AudioConfig,
    src_sample_rate: u32,
    auto_gain: AutoGain,
    resampler: ResamplerState,
    #[cfg(windows)]
    inner: windows_impl::WasapiInner,
    #[cfg(target_os = "linux")]
    inner: linux_impl::Capture,
}

impl WasapiCapture {
    /// Opens the default Windows capture endpoint in shared mode.
    ///
    /// Returns `Err` gracefully if no microphone is available or COM/WASAPI initialization fails.
    pub fn open(config: AudioConfig) -> Result<Self, String> {
        #[cfg(windows)]
        {
            let (inner, src_sample_rate) = windows_impl::WasapiInner::open(&config)?;
            Ok(Self {
                config,
                src_sample_rate,
                auto_gain: AutoGain::default(),
                resampler: ResamplerState::default(),
                inner,
            })
        }
        #[cfg(target_os = "linux")]
        {
            Ok(Self {
                config,
                src_sample_rate: linux_impl::RATE,
                auto_gain: AutoGain::default(),
                resampler: ResamplerState::default(),
                inner: linux_impl::Capture::open()?,
            })
        }
        #[cfg(not(any(windows, target_os = "linux")))]
        {
            let _ = config;
            Err("WASAPI audio capture is only supported on Windows".to_string())
        }
    }

    /// Spawns a dedicated capture thread that streams resampled mono PCM-16 frames to `tx`.
    ///
    /// Returns `Err` immediately if no capture device is available or initialization fails.
    pub fn spawn(
        config: AudioConfig,
        tx: tokio::sync::mpsc::Sender<Vec<i16>>,
    ) -> Result<WasapiCaptureHandle, String> {
        let stop_flag = Arc::new(AtomicBool::new(false));
        let thread_stop = Arc::clone(&stop_flag);
        let (init_tx, init_rx) = std::sync::mpsc::sync_channel::<Result<(), String>>(1);

        let frame_sleep = Duration::from_millis(u64::from(config.frame_ms.max(5)) / 2);
        let device_check_interval = Duration::from_millis(1_000);

        let join_handle = std::thread::Builder::new()
            .name("zerodrag-wasapi-capture".to_string())
            .spawn(move || {
                let mut capture = match Self::open(config.clone()) {
                    Ok(c) => {
                        let _ = init_tx.send(Ok(()));
                        c
                    }
                    Err(err) => {
                        let _ = init_tx.send(Err(err));
                        return;
                    }
                };
                let mut last_device_check = std::time::Instant::now();

                while !thread_stop.load(Ordering::SeqCst) {
                    // Periodically check whether Windows switched the default capture endpoint
                    // (e.g. Bluetooth earphones connected/reconnected after ZeroDrag started).
                    if last_device_check.elapsed() >= device_check_interval {
                        last_device_check = std::time::Instant::now();
                        let latest_id = capture.default_capture_device_id();
                        if should_reopen_device(capture.device_id(), latest_id.as_deref()) {
                            tracing::info!(
                                old_device = %capture.device_id(),
                                new_device = ?latest_id,
                                "Default capture endpoint changed; switching WASAPI stream"
                            );
                            if let Ok(new_cap) = Self::open(config.clone()) {
                                capture.stop();
                                capture = new_cap;
                                continue;
                            }
                        }
                    }

                    match capture.poll_samples(false) {
                        Ok(samples) if !samples.is_empty() => {
                            #[cfg(target_os = "linux")]
                            if matches!(tx.try_send(samples), Err(tokio::sync::mpsc::error::TrySendError::Closed(_))) {
                                break;
                            }
                            #[cfg(not(target_os = "linux"))]
                            if tx.blocking_send(samples).is_err() {
                                break;
                            }
                        }
                        Ok(_) => {
                            std::thread::sleep(frame_sleep);
                        }
                        Err(err) => {
                            tracing::warn!(error = %err, "WASAPI capture read failed; attempting reconnect");
                            capture.stop();
                            let mut reconnected = None;
                            while !thread_stop.load(Ordering::SeqCst) {
                                std::thread::sleep(Duration::from_millis(500));
                                if thread_stop.load(Ordering::SeqCst) {
                                    break;
                                }
                                match Self::open(config.clone()) {
                                    Ok(c) => {
                                        tracing::info!("WASAPI capture stream reconnected");
                                        reconnected = Some(c);
                                        break;
                                    }
                                    Err(re_err) => {
                                        tracing::debug!(error = %re_err, "WASAPI reconnect attempt failed");
                                    }
                                }
                            }
                            match reconnected {
                                Some(c) => {
                                    capture = c;
                                    last_device_check = std::time::Instant::now();
                                }
                                None => break,
                            }
                        }
                    }
                }
            })
            .map_err(|e| format!("failed to spawn WASAPI capture thread: {e}"))?;

        match init_rx.recv() {
            Ok(Ok(())) => Ok(WasapiCaptureHandle {
                stop_flag,
                join_handle: Some(join_handle),
            }),
            Ok(Err(err)) => {
                let _ = join_handle.join();
                Err(err)
            }
            Err(_) => {
                let _ = join_handle.join();
                Err("WASAPI capture thread terminated during initialization".to_string())
            }
        }
    }

    /// Returns the capture configuration.
    pub fn config(&self) -> &AudioConfig {
        &self.config
    }

    /// Returns the native sample rate of the underlying capture device in Hz.
    pub fn device_sample_rate(&self) -> u32 {
        self.src_sample_rate
    }

    /// Returns the Windows MMDevice ID currently opened for capture.
    pub fn device_id(&self) -> &str {
        #[cfg(windows)]
        {
            self.inner.device_id()
        }
        #[cfg(not(windows))]
        {
            ""
        }
    }

    /// Queries Windows for the current default capture endpoint ID (preferring `eCommunications`).
    pub fn default_capture_device_id(&self) -> Option<String> {
        #[cfg(windows)]
        {
            self.inner.default_capture_device_id()
        }
        #[cfg(not(windows))]
        {
            None
        }
    }

    /// Reads all currently queued audio packets, downsamples to `config.sample_rate_hz`, and returns PCM-16.
    pub fn poll_pcm16(&mut self) -> Result<Vec<i16>, String> {
        self.poll_samples(true)
    }

    // The voice worker needs unmodified samples for noise estimation.
    fn poll_samples(&mut self, apply_gain: bool) -> Result<Vec<i16>, String> {
        #[cfg(any(windows, target_os = "linux"))]
        {
            let mut mono_f32 = self.inner.read_available_mono_f32()?;
            if apply_gain {
                self.auto_gain.process_in_place(&mut mono_f32);
            }
            Ok(self
                .resampler
                .process(&mono_f32, self.src_sample_rate, self.config.sample_rate_hz))
        }
        #[cfg(not(any(windows, target_os = "linux")))]
        {
            Err("WASAPI audio capture is only supported on Windows".to_string())
        }
    }

    /// Stops the underlying WASAPI stream.
    pub fn stop(&mut self) {
        #[cfg(any(windows, target_os = "linux"))]
        self.inner.stop();
    }
}

#[cfg(target_os = "linux")]
#[path = "linux/audio.rs"]
mod linux_impl;

/// Converts a packed signed 24-bit little-endian PCM sample to normalized `f32` in `[-1.0, 1.0]`.
#[cfg(any(windows, test))]
fn decode_pcm24_le_to_f32(bytes: [u8; 3]) -> f32 {
    let raw = i32::from(bytes[0]) | (i32::from(bytes[1]) << 8) | (i32::from(bytes[2]) << 16);
    let signed = (raw << 8) >> 8;
    (f64::from(signed) / 8_388_608.0) as f32
}

#[cfg(windows)]
mod windows_impl {
    use super::AudioConfig;
    use windows::Win32::Foundation::{RPC_E_CHANGED_MODE, S_FALSE, S_OK};
    use windows::Win32::Media::Audio::{
        AUDCLNT_BUFFERFLAGS_SILENT, AUDCLNT_SHAREMODE_SHARED, AUDCLNT_STREAMOPTIONS_NONE,
        AudioCategory_Communications, AudioClientProperties, IAudioCaptureClient, IAudioClient,
        IAudioClient2, IAudioRenderClient, IMMDeviceEnumerator, MMDeviceEnumerator,
        WAVE_FORMAT_PCM, WAVEFORMATEX, WAVEFORMATEXTENSIBLE, eCapture, eCommunications, eConsole,
        eRender,
    };
    use windows::Win32::System::Com::{
        CLSCTX_ALL, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx, CoTaskMemFree,
        CoUninitialize,
    };
    use windows::core::GUID;

    const WAVE_FORMAT_IEEE_FLOAT: u16 = 0x0003;
    const WAVE_FORMAT_EXTENSIBLE: u16 = 0xFFFE;
    const KSDATAFORMAT_SUBTYPE_PCM: GUID = GUID::from_u128(0x00000001_0000_0010_8000_00aa00389b71);
    const KSDATAFORMAT_SUBTYPE_IEEE_FLOAT: GUID =
        GUID::from_u128(0x00000003_0000_0010_8000_00aa00389b71);

    #[derive(Clone, Copy)]
    enum SampleFormat {
        Float32,
        Pcm16,
        Pcm24,
        Pcm32,
    }

    struct RenderSidecar {
        audio_client: IAudioClient,
        render_client: IAudioRenderClient,
        buffer_frames: u32,
    }

    impl RenderSidecar {
        fn open(enumerator: &IMMDeviceEnumerator) -> Option<Self> {
            let device = unsafe { enumerator.GetDefaultAudioEndpoint(eRender, eCommunications) }
                .or_else(|_| unsafe { enumerator.GetDefaultAudioEndpoint(eRender, eConsole) })
                .ok()?;
            let audio_client: IAudioClient = unsafe { device.Activate(CLSCTX_ALL, None) }.ok()?;
            if let Ok(client2) = windows::core::Interface::cast::<IAudioClient2>(&audio_client) {
                let props = AudioClientProperties {
                    cbSize: std::mem::size_of::<AudioClientProperties>() as u32,
                    bIsOffload: false.into(),
                    eCategory: AudioCategory_Communications,
                    Options: AUDCLNT_STREAMOPTIONS_NONE,
                };
                let _ = unsafe { client2.SetClientProperties(&props) };
            }
            let fmt_ptr = unsafe { audio_client.GetMixFormat() }.ok()?;
            // 100ms shared-mode render buffer in 100-nanosecond units.
            let init_res = unsafe {
                audio_client.Initialize(AUDCLNT_SHAREMODE_SHARED, 0, 1_000_000, 0, fmt_ptr, None)
            };
            unsafe { CoTaskMemFree(Some(fmt_ptr as *const _)) };
            init_res.ok()?;
            let buffer_frames = unsafe { audio_client.GetBufferSize() }.ok()?;
            let render_client: IAudioRenderClient = unsafe { audio_client.GetService() }.ok()?;
            // Prime one silent buffer so the Bluetooth HFP/SCO link spins up immediately.
            if let Ok(ptr) = unsafe { render_client.GetBuffer(buffer_frames) } {
                let _ = ptr;
                let _ = unsafe {
                    render_client.ReleaseBuffer(buffer_frames, AUDCLNT_BUFFERFLAGS_SILENT.0 as u32)
                };
            }
            unsafe { audio_client.Start() }.ok()?;
            Some(Self {
                audio_client,
                render_client,
                buffer_frames,
            })
        }

        fn keep_alive(&self) {
            if let Ok(padding) = unsafe { self.audio_client.GetCurrentPadding() } {
                let avail = self.buffer_frames.saturating_sub(padding);
                if avail > 0
                    && let Ok(ptr) = unsafe { self.render_client.GetBuffer(avail) }
                {
                    let _ = ptr;
                    let _ = unsafe {
                        self.render_client
                            .ReleaseBuffer(avail, AUDCLNT_BUFFERFLAGS_SILENT.0 as u32)
                    };
                }
            }
        }

        fn stop(&self) {
            let _ = unsafe { self.audio_client.Stop() };
        }
    }

    pub(super) struct WasapiInner {
        enumerator: IMMDeviceEnumerator,
        audio_client: IAudioClient,
        capture_client: IAudioCaptureClient,
        render_sidecar: Option<RenderSidecar>,
        device_id: String,
        channels: u16,
        sample_format: SampleFormat,
        com_initialized: bool,
        stopped: bool,
    }

    fn read_device_id(device: &windows::Win32::Media::Audio::IMMDevice) -> String {
        unsafe {
            match device.GetId() {
                Ok(pwstr) => {
                    let s = pwstr.to_string().unwrap_or_default();
                    CoTaskMemFree(Some(pwstr.0 as *const _));
                    s
                }
                Err(_) => String::new(),
            }
        }
    }

    impl WasapiInner {
        pub(super) fn device_id(&self) -> &str {
            &self.device_id
        }

        pub(super) fn default_capture_device_id(&self) -> Option<String> {
            let device = unsafe {
                self.enumerator
                    .GetDefaultAudioEndpoint(eCapture, eCommunications)
            }
            .or_else(|_| unsafe { self.enumerator.GetDefaultAudioEndpoint(eCapture, eConsole) })
            .ok()?;
            let id = read_device_id(&device);
            if id.is_empty() { None } else { Some(id) }
        }

        pub(super) fn open(config: &AudioConfig) -> Result<(Self, u32), String> {
            let hr = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
            let com_initialized = if hr == S_OK || hr == S_FALSE {
                true
            } else if hr == RPC_E_CHANGED_MODE {
                false
            } else {
                return Err(format!("CoInitializeEx failed: {hr:?}"));
            };

            let init_result = (|| -> Result<(Self, u32), String> {
                let enumerator: IMMDeviceEnumerator =
                    unsafe { CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL) }
                        .map_err(|e| format!("failed to create MMDeviceEnumerator: {e}"))?;

                // Prefer eCommunications so Bluetooth headsets immediately wake their HFP mic profile;
                // fall back to eConsole when no communications capture endpoint is configured.
                let device =
                    unsafe { enumerator.GetDefaultAudioEndpoint(eCapture, eCommunications) }
                        .or_else(|_| unsafe {
                            enumerator.GetDefaultAudioEndpoint(eCapture, eConsole)
                        })
                        .map_err(|e| format!("no default audio capture device available: {e}"))?;

                let audio_client: IAudioClient = unsafe { device.Activate(CLSCTX_ALL, None) }
                    .map_err(|e| format!("failed to activate IAudioClient: {e}"))?;

                // Mark the stream as AudioCategory_Communications (matching WebRTC/voice apps)
                // so Windows Audiosrv & Bluetooth HFP immediately activate live duplex capture.
                if let Ok(client2) = windows::core::Interface::cast::<IAudioClient2>(&audio_client)
                {
                    let props = AudioClientProperties {
                        cbSize: std::mem::size_of::<AudioClientProperties>() as u32,
                        bIsOffload: false.into(),
                        eCategory: AudioCategory_Communications,
                        Options: AUDCLNT_STREAMOPTIONS_NONE,
                    };
                    if let Err(err) = unsafe { client2.SetClientProperties(&props) } {
                        tracing::debug!(error = %err, "IAudioClient2::SetClientProperties failed");
                    }
                }

                let fmt_ptr = unsafe { audio_client.GetMixFormat() }
                    .map_err(|e| format!("failed to query WASAPI mix format: {e}"))?;

                let (src_sample_rate, channels, sample_format) =
                    match unsafe { parse_mix_format(fmt_ptr) } {
                        Ok(parsed) => parsed,
                        Err(err) => {
                            unsafe { CoTaskMemFree(Some(fmt_ptr as *const _)) };
                            return Err(err);
                        }
                    };

                // Request at least 100ms buffer in 100-nanosecond units.
                let buffer_duration_100ns = i64::from(config.frame_ms.max(20)) * 5 * 10_000;
                let init_res = unsafe {
                    audio_client.Initialize(
                        AUDCLNT_SHAREMODE_SHARED,
                        0,
                        buffer_duration_100ns,
                        0,
                        fmt_ptr,
                        None,
                    )
                };
                unsafe { CoTaskMemFree(Some(fmt_ptr as *const _)) };
                init_res.map_err(|e| format!("IAudioClient::Initialize failed: {e}"))?;

                let capture_client: IAudioCaptureClient = unsafe { audio_client.GetService() }
                    .map_err(|e| format!("failed to get IAudioCaptureClient: {e}"))?;

                unsafe { audio_client.Start() }
                    .map_err(|e| format!("IAudioClient::Start failed: {e}"))?;

                let device_id = read_device_id(&device);
                // Open a silent eRender communications sidecar so Bluetooth HFP/SCO
                // headsets establish and keep their bidirectional microphone link active.
                let render_sidecar = RenderSidecar::open(&enumerator);
                tracing::info!(
                    device_id = %device_id,
                    rate = src_sample_rate,
                    channels,
                    render_sidecar = render_sidecar.is_some(),
                    "WASAPI capture opened"
                );

                Ok((
                    Self {
                        enumerator,
                        audio_client,
                        capture_client,
                        render_sidecar,
                        device_id,
                        channels,
                        sample_format,
                        com_initialized,
                        stopped: false,
                    },
                    src_sample_rate,
                ))
            })();

            if init_result.is_err() && com_initialized {
                unsafe { CoUninitialize() };
            }

            init_result
        }

        pub(super) fn read_available_mono_f32(&mut self) -> Result<Vec<f32>, String> {
            if let Some(ref sidecar) = self.render_sidecar {
                sidecar.keep_alive();
            }
            let mut out = Vec::new();
            loop {
                let packet_len = unsafe { self.capture_client.GetNextPacketSize() }
                    .map_err(|e| format!("GetNextPacketSize failed: {e}"))?;
                if packet_len == 0 {
                    break;
                }

                let mut data_ptr: *mut u8 = std::ptr::null_mut();
                let mut num_frames: u32 = 0;
                let mut flags: u32 = 0;

                unsafe {
                    self.capture_client.GetBuffer(
                        &mut data_ptr,
                        &mut num_frames,
                        &mut flags,
                        None,
                        None,
                    )
                }
                .map_err(|e| format!("GetBuffer failed: {e}"))?;

                let silent = (flags & (AUDCLNT_BUFFERFLAGS_SILENT.0 as u32)) != 0;
                if silent || data_ptr.is_null() {
                    out.resize(out.len() + num_frames as usize, 0.0);
                } else {
                    let ch = usize::from(self.channels.max(1));
                    let frames = num_frames as usize;
                    match self.sample_format {
                        SampleFormat::Float32 => {
                            let slice = unsafe {
                                std::slice::from_raw_parts(data_ptr as *const f32, frames * ch)
                            };
                            for frame in slice.chunks_exact(ch) {
                                let sum: f32 = frame.iter().copied().sum();
                                out.push(sum / ch as f32);
                            }
                        }
                        SampleFormat::Pcm16 => {
                            let slice = unsafe {
                                std::slice::from_raw_parts(data_ptr as *const i16, frames * ch)
                            };
                            for frame in slice.chunks_exact(ch) {
                                let sum: f32 = frame.iter().map(|&s| f32::from(s) / 32768.0).sum();
                                out.push(sum / ch as f32);
                            }
                        }
                        SampleFormat::Pcm24 => {
                            let bytes =
                                unsafe { std::slice::from_raw_parts(data_ptr, frames * ch * 3) };
                            for frame in bytes.chunks_exact(ch * 3) {
                                let sum: f32 = frame
                                    .as_chunks::<3>()
                                    .0
                                    .iter()
                                    .map(|&b| super::decode_pcm24_le_to_f32(b))
                                    .sum();
                                out.push(sum / ch as f32);
                            }
                        }
                        SampleFormat::Pcm32 => {
                            let slice = unsafe {
                                std::slice::from_raw_parts(data_ptr as *const i32, frames * ch)
                            };
                            for frame in slice.chunks_exact(ch) {
                                let sum: f32 = frame
                                    .iter()
                                    .map(|&s| (s as f64 / 2_147_483_648.0) as f32)
                                    .sum();
                                out.push(sum / ch as f32);
                            }
                        }
                    }
                }

                unsafe { self.capture_client.ReleaseBuffer(num_frames) }
                    .map_err(|e| format!("ReleaseBuffer failed: {e}"))?;
            }

            Ok(out)
        }

        pub(super) fn stop(&mut self) {
            if !self.stopped {
                let _ = unsafe { self.audio_client.Stop() };
                if let Some(ref sidecar) = self.render_sidecar {
                    sidecar.stop();
                }
                self.stopped = true;
            }
        }
    }

    impl Drop for WasapiInner {
        fn drop(&mut self) {
            self.stop();
            if self.com_initialized {
                unsafe { CoUninitialize() };
            }
        }
    }

    unsafe fn parse_mix_format(
        fmt_ptr: *const WAVEFORMATEX,
    ) -> Result<(u32, u16, SampleFormat), String> {
        if fmt_ptr.is_null() {
            return Err("WASAPI GetMixFormat returned null".to_string());
        }
        let fmt = unsafe { *fmt_ptr };
        let tag = fmt.wFormatTag;
        let bits = fmt.wBitsPerSample;

        let sample_format = if tag == WAVE_FORMAT_IEEE_FLOAT && bits == 32 {
            SampleFormat::Float32
        } else if tag == WAVE_FORMAT_PCM as u16 && bits == 16 {
            SampleFormat::Pcm16
        } else if tag == WAVE_FORMAT_PCM as u16 && bits == 24 {
            SampleFormat::Pcm24
        } else if tag == WAVE_FORMAT_PCM as u16 && bits == 32 {
            SampleFormat::Pcm32
        } else if tag == WAVE_FORMAT_EXTENSIBLE {
            let ext = unsafe { *(fmt_ptr as *const WAVEFORMATEXTENSIBLE) };
            let sub = ext.SubFormat;
            if sub == KSDATAFORMAT_SUBTYPE_IEEE_FLOAT && bits == 32 {
                SampleFormat::Float32
            } else if sub == KSDATAFORMAT_SUBTYPE_PCM && bits == 16 {
                SampleFormat::Pcm16
            } else if sub == KSDATAFORMAT_SUBTYPE_PCM && bits == 24 {
                SampleFormat::Pcm24
            } else if sub == KSDATAFORMAT_SUBTYPE_PCM && bits == 32 {
                SampleFormat::Pcm32
            } else {
                return Err(format!(
                    "unsupported extensible WASAPI format: bits={bits}, subformat={sub:?}"
                ));
            }
        } else {
            return Err(format!("unsupported WASAPI format: tag={tag}, bits={bits}"));
        };

        Ok((fmt.nSamplesPerSec, fmt.nChannels, sample_format))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn make_frame(amplitude: i16, samples: usize) -> Vec<i16> {
        vec![amplitude; samples]
    }

    #[test]
    fn vad_ignores_brief_noise_spikes_below_380ms() {
        let cfg = AudioConfig::default();
        let frame_samples = (cfg.sample_rate_hz * cfg.frame_ms / 1000) as usize;
        let mut vad = NoiseGateVad::new(cfg);

        // 10 frames * 20ms = 200ms (< 380ms) of loud noise during Thinking.
        for _ in 0..10 {
            let events = vad.process_frame(&make_frame(8_000, frame_samples), VoiceState::Thinking);
            assert!(
                !events.contains(&VadEvent::BargeIn),
                "brief spike < 380ms must not trigger BargeIn"
            );
        }

        // Followed by silence resets the barge-in accumulator.
        let events = vad.process_frame(&make_frame(0, frame_samples), VoiceState::Thinking);
        assert!(events.is_empty());

        // Another 200ms spike still must not trigger BargeIn.
        for _ in 0..10 {
            let events = vad.process_frame(&make_frame(8_000, frame_samples), VoiceState::Acting);
            assert!(!events.contains(&VadEvent::BargeIn));
        }
    }

    #[test]
    fn vad_triggers_barge_in_on_at_least_380ms_speech() {
        let cfg = AudioConfig::default();
        let frame_samples = (cfg.sample_rate_hz * cfg.frame_ms / 1000) as usize;
        let mut vad = NoiseGateVad::new(cfg);

        let mut saw_barge_in = false;
        // 22 frames * 20ms = 440ms (< 450ms); 23rd frame hits 460ms continuous speech.
        for i in 0..23 {
            let events = vad.process_frame(&make_frame(6_000, frame_samples), VoiceState::Acting);
            if i < 22 {
                assert!(
                    !events.contains(&VadEvent::BargeIn),
                    "BargeIn should not fire before 450ms (frame {i})"
                );
            } else {
                saw_barge_in = events.contains(&VadEvent::BargeIn);
            }
        }
        assert!(
            saw_barge_in,
            "expected BargeIn at >= 450ms continuous speech"
        );
    }

    #[test]
    fn vad_emits_speech_end_after_900ms_silence() {
        let cfg = AudioConfig::default();
        let frame_samples = (cfg.sample_rate_hz * cfg.frame_ms / 1000) as usize;
        let mut vad = NoiseGateVad::new(cfg);

        // Start speech in Listening state.
        let start_events =
            vad.process_frame(&make_frame(6_000, frame_samples), VoiceState::Listening);
        assert!(start_events.contains(&VadEvent::SpeechStart));

        // 44 frames * 20ms = 880ms of silence (< 900ms): must not end yet.
        for i in 0..44 {
            let events = vad.process_frame(&make_frame(0, frame_samples), VoiceState::Listening);
            assert!(
                !events.contains(&VadEvent::SpeechEnd),
                "SpeechEnd fired too early at frame {i}"
            );
        }

        // 45th frame reaches 900ms silence: must emit SpeechEnd.
        let end_events = vad.process_frame(&make_frame(0, frame_samples), VoiceState::Listening);
        assert!(
            end_events.contains(&VadEvent::SpeechEnd),
            "expected SpeechEnd after 900ms of silence"
        );
    }

    #[test]
    fn vad_steady_noise_escape_ends_utterance_and_raises_floor() {
        let cfg = AudioConfig::default();
        let frame_samples = (cfg.sample_rate_hz * cfg.frame_ms / 1000) as usize;
        let mut vad = NoiseGateVad::new(cfg);
        let initial_floor = vad.noise_floor();

        // Loud speech frame sets peak_rms (~0.49).
        let start = vad.process_frame(&make_frame(16_000, frame_samples), VoiceState::Listening);
        assert!(start.contains(&VadEvent::SpeechStart));

        // Steady background music/hum (~0.061 RMS: above 0.025 threshold, <= 0.316 * 0.49 peak).
        let mut escaped = false;
        for _ in 0..45 {
            let evs = vad.process_frame(&make_frame(2_000, frame_samples), VoiceState::Listening);
            if evs.contains(&VadEvent::SpeechEnd) {
                escaped = true;
                break;
            }
        }
        assert!(
            escaped,
            "steady noise for >= 750ms must emit SpeechEnd via steady-noise escape"
        );
        assert!(
            vad.noise_floor() > initial_floor,
            "steady-noise escape must raise noise_floor above initial {initial_floor}, got {}",
            vad.noise_floor()
        );
    }

    #[test]
    fn downsample_48khz_to_16khz_converts_length_and_values() {
        // 20ms at 48kHz = 960 samples -> 20ms at 16kHz = 320 samples.
        let src: Vec<f32> = (0..960)
            .map(|i| ((i as f32 / 960.0) * 2.0 - 1.0) * 0.5)
            .collect();

        let dst = downsample_mono_f32_to_pcm16(&src, 48_000, 16_000);
        assert_eq!(dst.len(), 320);

        // First sample ~ -0.5 -> ~ -16384
        assert!(
            (dst[0] - (-16_384)).abs() <= 4,
            "unexpected first sample: {}",
            dst[0]
        );
        // Midpoint sample ~ 0.0
        assert!(
            dst[160].abs() <= 50,
            "unexpected midpoint sample: {}",
            dst[160]
        );
        // Last sample ~ +0.5
        assert!(
            (dst[319] - 16_333).abs() <= 64,
            "unexpected last sample: {}",
            dst[319]
        );
    }

    #[test]
    fn should_reopen_device_detects_endpoint_switch() {
        assert!(!should_reopen_device("dev-a", None));
        assert!(!should_reopen_device("dev-a", Some("")));
        assert!(!should_reopen_device("dev-a", Some("dev-a")));
        assert!(should_reopen_device("dev-a", Some("dev-b")));
        assert!(should_reopen_device("", Some("dev-b")));
    }

    #[test]
    fn pre_gain_detection_ignores_boosted_noise() {
        let mut gate = NoiseGateVad::new(AudioConfig {
            vad_rms_threshold: 0.025,
            ..AudioConfig::default()
        });
        let mut gain = AutoGain::default();
        let frame = [320_i16; 320];
        for _ in 0..20 {
            gain.update(compute_rms_i16(&frame));
            assert!(gate.process_frame(&frame, VoiceState::Listening).is_empty());
        }
        assert!(gain.current_gain() * compute_rms_i16(&frame) > 0.025);
    }

    #[test]
    fn auto_gain_leaves_silence_unboosted_and_boosts_quiet_speech() {
        let mut agc = AutoGain::default();
        // Low idle floor (~0.0006, matching quiet Bluetooth headset idle).
        let mut noise = vec![0.0006_f32; 320];
        agc.process_in_place(&mut noise);
        assert!(
            (agc.current_gain() - 1.0).abs() < 0.05,
            "noise should not trigger gain boost, got {}",
            agc.current_gain()
        );

        // Quiet speech (~0.006 RMS from headset at ~7% Windows input volume).
        let mut quiet_speech = vec![0.006_f32; 320];
        for _ in 0..8 {
            let mut frame = vec![0.006_f32; 320];
            agc.process_in_place(&mut frame);
            quiet_speech = frame;
        }
        assert!(
            quiet_speech[0] > 0.025,
            "quiet speech should be boosted above VAD threshold, got {}",
            quiet_speech[0]
        );
        assert!(
            agc.current_gain() <= 16.0,
            "gain must remain bounded, got {}",
            agc.current_gain()
        );
    }

    #[test]
    fn frame_slicer_carries_remainder_across_pushes() {
        let mut slicer = FrameSlicer::new(320);

        let first = slicer.push(&[1i16; 200]);
        assert!(first.is_empty());

        let second = slicer.push(&[2i16; 500]);
        assert_eq!(second.len(), 2);
        assert_eq!(second[0].len(), 320);
        assert_eq!(second[0][0], 1);
        assert_eq!(second[0][200], 2);
        assert_eq!(second[1].len(), 320);
        assert!(second[1].iter().all(|&s| s == 2));

        // 60 samples remain in the buffer; clearing discards them.
        slicer.clear();
        let third = slicer.push(&[3i16; 320]);
        assert_eq!(third.len(), 1);
        assert!(third[0].iter().all(|&s| s == 3));
    }

    #[test]
    fn vad_steady_noise_resets_on_silence_dip() {
        let cfg = AudioConfig::default();
        let frame_samples = (cfg.sample_rate_hz * cfg.frame_ms / 1000) as usize;
        let mut vad = NoiseGateVad::new(cfg);

        // Establish high peak_rms (~0.49).
        let start = vad.process_frame(&make_frame(16_000, frame_samples), VoiceState::Listening);
        assert!(start.contains(&VadEvent::SpeechStart));

        // 25 frames * 20ms = 500ms of steady noise (< 750ms).
        for _ in 0..25 {
            let evs = vad.process_frame(&make_frame(2_000, frame_samples), VoiceState::Listening);
            assert!(!evs.contains(&VadEvent::SpeechEnd));
        }

        // Brief silence dip resets steady_ms.
        let dip = vad.process_frame(&make_frame(0, frame_samples), VoiceState::Listening);
        assert!(!dip.contains(&VadEvent::SpeechEnd));

        // Another 25 frames (500ms) must not combine with the previous run to hit 750ms.
        for _ in 0..25 {
            let evs = vad.process_frame(&make_frame(2_000, frame_samples), VoiceState::Listening);
            assert!(
                !evs.contains(&VadEvent::SpeechEnd),
                "separate noise bursts must not accumulate across silence"
            );
        }
    }

    #[test]
    fn vad_barge_in_emits_preroll_chunks() {
        let cfg = AudioConfig::default();
        let frame_samples = (cfg.sample_rate_hz * cfg.frame_ms / 1000) as usize;
        let mut vad = NoiseGateVad::new(cfg);

        let mut trigger_events = Vec::new();
        for i in 0..23 {
            let amp = 6_000 + i as i16;
            let events = vad.process_frame(&make_frame(amp, frame_samples), VoiceState::Acting);
            if i < 22 {
                assert!(!events.contains(&VadEvent::BargeIn));
            } else {
                trigger_events = events;
            }
        }

        assert_eq!(trigger_events.first(), Some(&VadEvent::BargeIn));
        let chunks: Vec<i16> = trigger_events
            .iter()
            .filter_map(|e| match e {
                VadEvent::SpeechChunk(c) => Some(c[0]),
                _ => None,
            })
            .collect();
        // 15 pre-roll frames (indices 7..22) plus the triggering frame (index 22).
        assert_eq!(chunks.len(), BARGE_IN_PREROLL_FRAMES + 1);
        assert_eq!(chunks.first(), Some(&(6_000 + 7)));
        assert_eq!(chunks.last(), Some(&(6_000 + 22)));
    }

    #[test]
    fn vad_listening_emits_preroll_chunks_on_speech_start() {
        let cfg = AudioConfig::default();
        let frame_samples = (cfg.sample_rate_hz * cfg.frame_ms / 1000) as usize;
        let mut vad = NoiseGateVad::new(cfg);

        // Push 10 low-amplitude pre-roll frames; only the last SPEECH_PREROLL_FRAMES are kept.
        for i in 0..10i16 {
            let events = vad.process_frame(&make_frame(i, frame_samples), VoiceState::Listening);
            assert!(events.is_empty());
        }

        let start_events =
            vad.process_frame(&make_frame(6_000, frame_samples), VoiceState::Listening);
        assert_eq!(start_events.first(), Some(&VadEvent::SpeechStart));
        let chunks: Vec<i16> = start_events
            .iter()
            .filter_map(|e| match e {
                VadEvent::SpeechChunk(c) => Some(c[0]),
                _ => None,
            })
            .collect();
        assert_eq!(chunks.len(), SPEECH_PREROLL_FRAMES + 1);
        assert_eq!(chunks.first(), Some(&2));
        assert_eq!(chunks.last(), Some(&6_000));
    }

    #[test]
    fn vad_barge_in_speech_end_resets_state() {
        let cfg = AudioConfig::default();
        let frame_samples = (cfg.sample_rate_hz * cfg.frame_ms / 1000) as usize;
        let mut vad = NoiseGateVad::new(cfg);

        // Trigger barge-in with loud speech (23 frames * 20ms = 460ms >= 450ms).
        for _ in 0..23 {
            vad.process_frame(&make_frame(16_000, frame_samples), VoiceState::Acting);
        }
        assert!(vad.barge_in_triggered);
        assert!(vad.peak_rms > 0.0);

        // Add one lower-amplitude speech frame to populate steady_lo / steady_hi.
        vad.process_frame(&make_frame(2_000, frame_samples), VoiceState::Acting);
        assert!(vad.steady_lo > 0.0);
        assert!(vad.steady_hi > 0.0);

        // 45 frames * 20ms = 900ms of silence triggers SpeechEnd and full reset.
        let mut saw_end = false;
        for _ in 0..45 {
            let events = vad.process_frame(&make_frame(0, frame_samples), VoiceState::Acting);
            if events.contains(&VadEvent::SpeechEnd) {
                saw_end = true;
            }
        }
        assert!(
            saw_end,
            "expected SpeechEnd after 900ms silence during barge-in"
        );
        assert!(!vad.in_speech);
        assert!(!vad.barge_in_triggered);
        assert_eq!(vad.barge_in_accum_ms, 0);
        assert_eq!(vad.silence_accum_ms, 0);
        assert_eq!(vad.peak_rms, 0.0);
        assert_eq!(vad.steady_ms, 0);
        assert_eq!(vad.steady_lo, 0.0);
        assert_eq!(vad.steady_hi, 0.0);
        assert!(vad.preroll.is_empty());
        assert!(vad.speech_preroll.is_empty());
    }

    #[test]
    fn decode_pcm24_le_to_f32_converts_signed_bounds() {
        assert_eq!(decode_pcm24_le_to_f32([0x00, 0x00, 0x00]), 0.0);
        let max_pos = decode_pcm24_le_to_f32([0xFF, 0xFF, 0x7F]);
        assert!((max_pos - 1.0).abs() < 1e-6 && max_pos <= 1.0);
        assert_eq!(decode_pcm24_le_to_f32([0x00, 0x00, 0x80]), -1.0);
        let minus_one = decode_pcm24_le_to_f32([0xFF, 0xFF, 0xFF]);
        assert!(minus_one < 0.0 && minus_one.abs() < 1e-6);
        assert!((decode_pcm24_le_to_f32([0x00, 0x00, 0x40]) - 0.5).abs() < 1e-6);
        assert!((decode_pcm24_le_to_f32([0x00, 0x00, 0xC0]) - (-0.5)).abs() < 1e-6);
    }

    #[test]
    fn early_pause_triggers_after_quiet_pause() {
        let mut detector = EarlyPauseDetector::new(16_000, 250, 0.001);
        let win = 480; // 30 ms at 16 kHz

        // Feed voice in split chunks to exercise remainder carry-over.
        assert_eq!(detector.feed(&make_frame(6_000, 300)), EarlySignal::None);
        assert_eq!(detector.feed(&make_frame(6_000, 660)), EarlySignal::None);

        // 8 quiet windows = 240 ms (< 250 ms): must not trigger yet.
        for i in 0..8 {
            assert_eq!(
                detector.feed(&make_frame(0, win)),
                EarlySignal::None,
                "StartEarly fired too early at quiet window {i}"
            );
        }

        // 9th quiet window = 270 ms (>= 250 ms): emits StartEarly once.
        assert_eq!(detector.feed(&make_frame(0, win)), EarlySignal::StartEarly);
        assert_eq!(detector.feed(&make_frame(0, win)), EarlySignal::None);
    }

    #[test]
    fn early_pause_invalidates_when_speech_resumes() {
        let mut detector = EarlyPauseDetector::new(16_000, 250, 0.001);
        let win = 480; // 30 ms at 16 kHz

        assert_eq!(
            detector.feed(&make_frame(6_000, win * 2)),
            EarlySignal::None
        );
        assert_eq!(
            detector.feed(&make_frame(0, win * 9)),
            EarlySignal::StartEarly
        );

        // Soft trailing sound (~0.0046 RMS: above quiet_thresh 0.0028, below voice_thresh 0.0056)
        // must invalidate the early run.
        assert_eq!(
            detector.feed(&make_frame(150, win)),
            EarlySignal::Invalidate
        );

        // Reset restores initial idle state.
        detector.reset();
        assert_eq!(detector.feed(&make_frame(0, win * 10)), EarlySignal::None);
    }

    #[test]
    #[ignore = "requires live Windows audio capture hardware"]
    fn live_wasapi_opens_default_device_and_reads_packets() {
        let mut cap = WasapiCapture::open(AudioConfig::default()).expect("open default capture");
        assert!(!cap.device_id().is_empty(), "expected non-empty device id");
        assert_eq!(
            cap.default_capture_device_id().as_deref(),
            Some(cap.device_id())
        );

        let mut total_samples = 0usize;
        let mut max_rms = 0.0_f32;
        let deadline = std::time::Instant::now() + Duration::from_secs(2);
        while std::time::Instant::now() < deadline {
            let pcm = cap.poll_pcm16().expect("poll pcm16");
            if !pcm.is_empty() {
                max_rms = max_rms.max(compute_rms_i16(&pcm));
                total_samples += pcm.len();
            }
            std::thread::sleep(Duration::from_millis(15));
        }
        eprintln!(
            "live WASAPI OK: device={} rate={}Hz samples={} max_rms={:.6} gain={:.2}x",
            cap.device_id(),
            cap.device_sample_rate(),
            total_samples,
            max_rms,
            cap.auto_gain.current_gain()
        );
        assert!(
            total_samples > 0,
            "expected live PCM frames from default capture device"
        );
    }
}
