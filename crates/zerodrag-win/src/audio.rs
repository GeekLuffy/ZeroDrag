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
    /// Continuous silence duration (ms) required to emit `VadEvent::SpeechEnd` (default: 400).
    pub endpoint_silence_ms: u32,
    /// Continuous speech duration (ms) required during Thinking/Acting to emit `VadEvent::BargeIn` (default: 380).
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

/// Stateful RMS + adaptive noise-floor VAD with silence endpointing and barge-in gating.
#[derive(Debug, Clone)]
pub struct NoiseGateVad {
    config: AudioConfig,
    noise_floor: f32,
    in_speech: bool,
    silence_accum_ms: u32,
    barge_in_accum_ms: u32,
    barge_in_triggered: bool,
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
                if is_speech {
                    self.silence_accum_ms = 0;
                    self.barge_in_accum_ms = self.barge_in_accum_ms.saturating_add(frame_ms);

                    if !self.barge_in_triggered
                        && self.barge_in_accum_ms >= self.config.barge_in_speech_ms
                    {
                        self.barge_in_triggered = true;
                        self.in_speech = true;
                        events.push(VadEvent::BargeIn);
                        events.push(VadEvent::SpeechChunk(samples.to_vec()));
                    } else if self.in_speech {
                        events.push(VadEvent::SpeechChunk(samples.to_vec()));
                    }
                } else {
                    self.barge_in_accum_ms = 0;
                    if self.in_speech {
                        self.silence_accum_ms = self.silence_accum_ms.saturating_add(frame_ms);
                        if self.silence_accum_ms >= self.config.endpoint_silence_ms {
                            self.in_speech = false;
                            self.barge_in_triggered = false;
                            self.silence_accum_ms = 0;
                            events.push(VadEvent::SpeechEnd);
                        } else {
                            events.push(VadEvent::SpeechChunk(samples.to_vec()));
                        }
                    }
                }
            }
            VoiceState::Idle | VoiceState::Listening => {
                self.barge_in_accum_ms = 0;
                self.barge_in_triggered = false;

                if is_speech {
                    self.silence_accum_ms = 0;
                    if !self.in_speech {
                        self.in_speech = true;
                        events.push(VadEvent::SpeechStart);
                    }
                    events.push(VadEvent::SpeechChunk(samples.to_vec()));
                } else if self.in_speech {
                    self.silence_accum_ms = self.silence_accum_ms.saturating_add(frame_ms);
                    if self.silence_accum_ms >= self.config.endpoint_silence_ms {
                        self.in_speech = false;
                        self.silence_accum_ms = 0;
                        events.push(VadEvent::SpeechEnd);
                    } else {
                        events.push(VadEvent::SpeechChunk(samples.to_vec()));
                    }
                }
            }
        }

        events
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

/// Windows WASAPI shared-mode audio capture handle.
pub struct WasapiCapture {
    config: AudioConfig,
    src_sample_rate: u32,
    #[cfg(windows)]
    inner: windows_impl::WasapiInner,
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
                inner,
            })
        }
        #[cfg(not(windows))]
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

                while !thread_stop.load(Ordering::SeqCst) {
                    match capture.poll_pcm16() {
                        Ok(samples) if !samples.is_empty() => {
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
                            // Wait briefly and retry so Bluetooth HFP profile switches or reconnects recover automatically.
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
                                Some(c) => capture = c,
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

    /// Reads all currently queued audio packets, downsamples to `config.sample_rate_hz`, and returns PCM-16.
    pub fn poll_pcm16(&mut self) -> Result<Vec<i16>, String> {
        #[cfg(windows)]
        {
            let mono_f32 = self.inner.read_available_mono_f32()?;
            Ok(downsample_mono_f32_to_pcm16(
                &mono_f32,
                self.src_sample_rate,
                self.config.sample_rate_hz,
            ))
        }
        #[cfg(not(windows))]
        {
            Err("WASAPI audio capture is only supported on Windows".to_string())
        }
    }

    /// Stops the underlying WASAPI stream.
    pub fn stop(&mut self) {
        #[cfg(windows)]
        self.inner.stop();
    }
}

#[cfg(windows)]
mod windows_impl {
    use super::AudioConfig;
    use windows::Win32::Foundation::{RPC_E_CHANGED_MODE, S_FALSE, S_OK};
    use windows::Win32::Media::Audio::{
        AUDCLNT_BUFFERFLAGS_SILENT, AUDCLNT_SHAREMODE_SHARED, IAudioCaptureClient, IAudioClient,
        IMMDeviceEnumerator, MMDeviceEnumerator, WAVE_FORMAT_PCM, WAVEFORMATEX,
        WAVEFORMATEXTENSIBLE, eCapture, eCommunications, eConsole,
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
        Pcm32,
    }

    pub(super) struct WasapiInner {
        audio_client: IAudioClient,
        capture_client: IAudioCaptureClient,
        channels: u16,
        sample_format: SampleFormat,
        com_initialized: bool,
        stopped: bool,
    }

    impl WasapiInner {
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

                Ok((
                    Self {
                        audio_client,
                        capture_client,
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
        } else if tag == WAVE_FORMAT_PCM as u16 && bits == 32 {
            SampleFormat::Pcm32
        } else if tag == WAVE_FORMAT_EXTENSIBLE {
            let ext = unsafe { *(fmt_ptr as *const WAVEFORMATEXTENSIBLE) };
            let sub = ext.SubFormat;
            if sub == KSDATAFORMAT_SUBTYPE_IEEE_FLOAT && bits == 32 {
                SampleFormat::Float32
            } else if sub == KSDATAFORMAT_SUBTYPE_PCM && bits == 16 {
                SampleFormat::Pcm16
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
}
