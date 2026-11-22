//! Local file audio source using Symphonia decoder with streaming
//!
//! # Format Support
//!
//! This module provides universal audio format support through Symphonia,
//! with an abstract conversion layer that handles all sample formats uniformly.
//!
//! ## Supported Formats
//! - **Containers**: MP3, FLAC, OGG, WAV, AAC, OPUS, M4A, etc.
//! - **Sample types**: All Symphonia formats (F32, F64, S8, S16, S24, S32, U8, U16, U24, U32)
//! - **Channel layouts**: Mono (duplicated to stereo), Stereo, Multi-channel (mixed to stereo)
//!
//! ## Architecture
//!
//! The design uses a background decoder thread to avoid blocking the audio callback:
//!
//! ```text
//! Audio Callback Thread          Decoder Thread
//!        │                              │
//!        │  read_samples()              │ decode_next_packet()
//!        │  (non-blocking read)         │ (disk I/O, resampling)
//!        │       ▲                      │      │
//!        │       └──────────────────────┴──────┘
//!        │            output_buffer (Arc<Mutex<>>)
//! ```
//!
//! 1. **Background Decoder Thread**:
//!    - Continuously decodes packets and fills `output_buffer`
//!    - Handles all disk I/O and resampling off the audio thread
//!    - Keeps buffer at ~5 seconds of audio
//!
//! 2. **Non-blocking `read_samples()`**:
//!    - Only reads from `output_buffer` (no decoding)
//!    - Returns available samples or silence if buffer empty
//!    - Never blocks on disk I/O
//!
//! 3. **Format Conversion** (`convert_to_f32_interleaved`):
//!    - Handles all Symphonia sample formats
//!    - Normalizes to [-1.0, 1.0] range

use crossbeam_channel::{bounded, Receiver, Sender};
use rtrb::{Consumer, Producer, RingBuffer};
use rubato::{
    Resampler, SincFixedIn, SincInterpolationParameters, SincInterpolationType, WindowFunction,
};
use soul_playback::{AudioSource, PlaybackError, Result};
use std::collections::VecDeque;
use std::fs::File;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, AtomicU8, AtomicUsize, Ordering};
use std::sync::Arc;
use std::thread::{self, JoinHandle};
use std::time::Duration;
use symphonia::core::audio::{AudioBufferRef, Signal};
use symphonia::core::codecs::DecoderOptions;
use symphonia::core::formats::FormatOptions;
use symphonia::core::io::MediaSourceStream;
use symphonia::core::meta::MetadataOptions;
use symphonia::core::probe::Hint;
use symphonia::core::units::TimeBase;
use tracing;

/// Decoded audio kept ahead of playback, applied to newly created sources.
static READ_AHEAD_MS: AtomicU32 = AtomicU32::new(DEFAULT_READ_AHEAD_MS);
pub const DEFAULT_READ_AHEAD_MS: u32 = 5000;
/// The decoder starts new packets when half the buffer is free and retains overflow until
/// complete frames can be published (hi-res FLAC frames reach ~170 ms).
pub const MIN_READ_AHEAD_MS: u32 = 500;
pub const MAX_READ_AHEAD_MS: u32 = 10_000;

/// Set how much decoded audio (in ms) new sources buffer ahead of playback.
pub fn set_read_ahead_ms(ms: u32) {
    READ_AHEAD_MS.store(
        ms.clamp(MIN_READ_AHEAD_MS, MAX_READ_AHEAD_MS),
        Ordering::Relaxed,
    );
}

pub fn read_ahead_ms() -> u32 {
    READ_AHEAD_MS.load(Ordering::Relaxed)
}

/// Minimum buffer level (in samples) before source is considered ready for playback
/// At stereo 48kHz, 24000 samples = 250ms of audio (fast start, 5s background buffer for safety)
///
/// This MUST be filled BEFORE playback starts to prevent buffer underrun.
/// The user reported jitter on first play but not on "previous track" because:
/// - First play: file not cached → slow disk I/O → buffer underrun
/// - Previous track: file cached → fast I/O → no underrun
///
/// Prebuffer before playback starts.
///
/// Trade-off:
/// - Higher = more safety margin for slow disks, but higher latency
/// - Lower = faster start, but risk of underrun on slow systems
///
/// 12000 samples = ~125ms at 48kHz stereo, which provides:
/// - Very fast perceived response (< 200ms feels instant)
/// - Enough buffer for smooth startup
/// - The 5-second background buffer provides long-term safety
const MIN_BUFFER_SAMPLES: usize = 12000;

static PCM_UNDERRUNS: AtomicU64 = AtomicU64::new(0);
static PCM_REFILLS: AtomicU64 = AtomicU64::new(0);
static PCM_INCOMPLETE_FRAMES: AtomicU64 = AtomicU64::new(0);

/// Process-wide counters recorded without locks or I/O on the audio thread.
/// Counts are cumulative across sources; they are not per-song measurements.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PcmRecoveryDiagnostics {
    pub underruns: u64,
    pub refills: u64,
    pub incomplete_frames_avoided: u64,
}

pub fn pcm_recovery_diagnostics() -> PcmRecoveryDiagnostics {
    PcmRecoveryDiagnostics {
        underruns: PCM_UNDERRUNS.load(Ordering::Relaxed),
        refills: PCM_REFILLS.load(Ordering::Relaxed),
        incomplete_frames_avoided: PCM_INCOMPLETE_FRAMES.load(Ordering::Relaxed),
    }
}

/// Publish complete interleaved frames with a single release, never individual samples.
/// A preempted decoder must not expose only the left channel to the consuming thread.
fn publish_pending_frames(producer: &mut Producer<f32>, pending: &mut VecDeque<f32>, channels: usize) {
    let channels = channels.max(1);
    let count = pending.len().min(producer.slots()) / channels * channels;
    if count == 0 { return; }
    if let Ok(mut chunk) = producer.write_chunk_uninit(count) {
        let (first, second) = chunk.as_mut_slices();
        for slot in first.iter_mut().chain(second.iter_mut()) {
            slot.write(pending.pop_front().expect("reserved complete PCM frames"));
        }
        // SAFETY: every reserved slot above was initialized before publication.
        unsafe { chunk.commit(count) };
    }
}


/// Encoder delay values by codec type (in frames, not samples)
///
/// Most audio codecs add "encoder delay" - padding samples at file start:
/// - MP3: ~1152 frames (26ms @ 44.1kHz)
/// - AAC: ~1024-2112 frames
/// - FLAC: ~0 frames (lossless, no encoder delay)
/// - WAV/PCM: ~0 frames (raw audio)
///
/// These samples contain codec startup artifacts (DC offset, filter ramp-up,
/// near-silence with sudden jumps) that cause audible pops if played directly.
///
/// CRITICAL: Using wrong values causes audible issues:
/// - Too high (like 1200 for FLAC): Skips actual music, causes stuttering/repeats
/// - Too low: Pops and clicks at playback start
fn get_encoder_delay_frames(codec_params: &symphonia::core::codecs::CodecParameters) -> usize {
    // Check codec type from CodecParameters
    use symphonia::core::codecs::CODEC_TYPE_AAC;
    use symphonia::core::codecs::CODEC_TYPE_FLAC;
    use symphonia::core::codecs::CODEC_TYPE_MP3;
    use symphonia::core::codecs::CODEC_TYPE_PCM_F32LE;
    use symphonia::core::codecs::CODEC_TYPE_PCM_S16LE;
    use symphonia::core::codecs::CODEC_TYPE_PCM_S24LE;

    match codec_params.codec {
        CODEC_TYPE_MP3 => 1152, // Standard MP3 encoder delay
        CODEC_TYPE_AAC => 1024, // Typical AAC encoder delay
        CODEC_TYPE_FLAC => 0,   // FLAC is lossless, no encoder delay
        CODEC_TYPE_PCM_S16LE | CODEC_TYPE_PCM_S24LE | CODEC_TYPE_PCM_F32LE => 0, // Raw PCM
        _ => 512,               // Conservative default for unknown codecs (Vorbis, Opus, etc.)
    }
}

const BACKEND_AUTO: u8 = 0;
const BACKEND_RUBATO: u8 = 1;
const BACKEND_R8BRAIN: u8 = 2;
const BACKEND_SOXR: u8 = 3;

const QUALITY_FAST: u8 = 0;
const QUALITY_BALANCED: u8 = 1;
const QUALITY_HIGH: u8 = 2;
const QUALITY_MAXIMUM: u8 = 3;

// Read by decoder threads when a new source is created; atomics keep this lock-free
// because sources are also created from the audio processing thread.
static RESAMPLER_BACKEND: AtomicU8 = AtomicU8::new(BACKEND_AUTO);
static RESAMPLER_PHASE: AtomicU8 = AtomicU8::new(0);
/// Applies to newly created sources; already buffered audio is not modified.
pub fn set_resampler_phase(phase: &str) {
    RESAMPLER_PHASE.store(
        u8::from(matches!(phase, "minimum" | "intermediate")),
        Ordering::Relaxed,
    );
}
pub fn resampler_phase() -> &'static str {
    if RESAMPLER_PHASE.load(Ordering::Relaxed) == 1 {
        "minimum"
    } else {
        "linear"
    }
}
static SOXR_PHASE: AtomicU8 = AtomicU8::new(0);
pub fn set_soxr_phase(phase: &str) {
    SOXR_PHASE.store(
        match phase {
            "minimum" => 2,
            "intermediate" => 1,
            _ => 0,
        },
        Ordering::Relaxed,
    );
}
pub fn soxr_phase() -> &'static str {
    match SOXR_PHASE.load(Ordering::Relaxed) {
        2 => "minimum",
        1 => "intermediate",
        _ => "linear",
    }
}
static RESAMPLER_QUALITY: AtomicU8 = AtomicU8::new(QUALITY_HIGH);

/// Select the resampler backend used for newly created sources ("auto", "rubato", "r8brain").
pub fn set_resampler_backend(backend: &str) {
    let value = match backend {
        "rubato" => BACKEND_RUBATO,
        "r8brain" => BACKEND_R8BRAIN,
        "soxr" => BACKEND_SOXR,
        _ => BACKEND_AUTO,
    };
    RESAMPLER_BACKEND.store(value, Ordering::Relaxed);
}

/// Select the resampler quality used for newly created sources ("fast", "balanced", "high", "maximum").
pub fn set_resampler_quality(quality: &str) {
    let value = match quality {
        "fast" => QUALITY_FAST,
        "balanced" => QUALITY_BALANCED,
        "maximum" => QUALITY_MAXIMUM,
        _ => QUALITY_HIGH,
    };
    RESAMPLER_QUALITY.store(value, Ordering::Relaxed);
}

fn use_r8brain() -> bool {
    cfg!(feature = "r8brain")
        && matches!(
            RESAMPLER_BACKEND.load(Ordering::Relaxed),
            BACKEND_AUTO | BACKEND_R8BRAIN
        )
}

/// Resampler most recently created by a decoder thread (backend in high nibble, quality low).
static IN_USE_RESAMPLER: AtomicU8 = AtomicU8::new(0);

fn record_in_use_resampler(backend: u8) {
    let quality = RESAMPLER_QUALITY.load(Ordering::Relaxed);
    IN_USE_RESAMPLER.store((backend << 4) | quality, Ordering::Relaxed);
}

/// Backend and quality of the resampler actually running in the decoder, if any was created.
pub fn in_use_resampler() -> Option<(&'static str, &'static str)> {
    let v = IN_USE_RESAMPLER.load(Ordering::Relaxed);
    let backend = match v >> 4 {
        BACKEND_RUBATO => "rubato",
        BACKEND_R8BRAIN => "r8brain",
        BACKEND_SOXR => "soxr",
        _ => return None,
    };
    let quality = match v & 0x0f {
        QUALITY_FAST => "fast",
        QUALITY_BALANCED => "balanced",
        QUALITY_MAXIMUM => "maximum",
        _ => "high",
    };
    Some((backend, quality))
}

/// Native format of an audio file, read from its container/codec headers.
#[derive(Debug, Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SourceFormatInfo {
    /// Display label, e.g. "FLAC", "MP3", "WAV"
    pub format: String,
    pub sample_rate: Option<u32>,
    pub channels: Option<u16>,
    /// Bit depth (lossless/PCM only; lossy codecs have none)
    pub bits_per_sample: Option<u16>,
    /// Average bitrate over the whole file
    pub bitrate_kbps: Option<u32>,
    pub lossless: bool,
}

/// Probe a file's native format without decoding audio.
pub fn probe_source_format(path: &Path) -> Option<SourceFormatInfo> {
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or_default()
        .to_ascii_uppercase();
    let file = File::open(path).ok()?;
    let file_len = file.metadata().ok().map(|m| m.len());

    if matches!(ext.as_str(), "DSF" | "DFF" | "DSDIFF") {
        return Some(SourceFormatInfo {
            format: "DSD".to_string(),
            sample_rate: None,
            channels: None,
            bits_per_sample: Some(1),
            bitrate_kbps: None,
            lossless: true,
        });
    }

    let mss = MediaSourceStream::new(Box::new(file), Default::default());
    let mut hint = Hint::new();
    hint.with_extension(&ext.to_ascii_lowercase());
    let probed = symphonia::default::get_probe()
        .format(
            &hint,
            mss,
            &FormatOptions::default(),
            &MetadataOptions::default(),
        )
        .ok()?;
    let params = &probed.format.default_track()?.codec_params;

    let short_name = symphonia::default::get_codecs()
        .get_codec(params.codec)
        .map_or("", |d| d.short_name);
    let is_pcm = short_name.starts_with("pcm");
    let lossless = is_pcm || matches!(short_name, "flac" | "alac" | "wavpack");
    let format = if is_pcm || short_name.is_empty() {
        ext.clone()
    } else {
        short_name.to_ascii_uppercase()
    };

    let sample_rate = params.sample_rate;
    let bitrate_kbps = match (file_len, params.n_frames, sample_rate) {
        (Some(len), Some(frames), Some(rate)) if frames > 0 && rate > 0 => {
            let seconds = frames as f64 / f64::from(rate);
            Some((len as f64 * 8.0 / seconds / 1000.0).round() as u32)
        }
        _ => None,
    };

    Some(SourceFormatInfo {
        format,
        sample_rate,
        channels: params.channels.map(|c| c.count() as u16),
        bits_per_sample: if lossless {
            params.bits_per_sample.map(|b| b as u16)
        } else {
            None
        },
        bitrate_kbps,
        lossless,
    })
}

/// r8brain keeps process-wide static filter caches that the C runtime destroys at
/// exit while detached decoder threads may still be creating/destroying resamplers.
/// An atexit hook registered after those statics runs before their destructors: it
/// blocks new r8brain construction/destruction and waits for in-flight calls.
#[cfg(feature = "r8brain")]
mod r8brain_exit_guard {
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
    use std::sync::Once;
    use std::time::{Duration, Instant};

    static SHUTTING_DOWN: AtomicBool = AtomicBool::new(false);
    static IN_FLIGHT: AtomicUsize = AtomicUsize::new(0);
    static REGISTER: Once = Once::new();

    extern "C" {
        fn atexit(callback: extern "C" fn()) -> i32;
    }

    extern "C" fn on_exit() {
        SHUTTING_DOWN.store(true, Ordering::SeqCst);
        let deadline = Instant::now() + Duration::from_secs(1);
        while IN_FLIGHT.load(Ordering::SeqCst) > 0 && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    #[allow(unsafe_code)]
    fn register() {
        REGISTER.call_once(|| {
            // Current header-only r8brain initializes caches lazily. They must
            // exist BEFORE this handler is registered (atexit runs in reverse).
            r8brain_rs::initialize_caches();
            // SAFETY: `on_exit` is a plain extern "C" fn with no captured state.
            unsafe {
                atexit(on_exit);
            }
        });
    }

    /// Run an r8brain call that touches its static caches; `None` once exit has begun.
    pub(super) fn guarded<R>(f: impl FnOnce() -> R) -> Option<R> {
        register();
        IN_FLIGHT.fetch_add(1, Ordering::SeqCst);
        let result = if SHUTTING_DOWN.load(Ordering::SeqCst) {
            None
        } else {
            Some(f())
        };
        IN_FLIGHT.fetch_sub(1, Ordering::SeqCst);
        result
    }
}

/// r8brain state: one mono resampler per channel with pre-allocated scratch buffers.
#[cfg(feature = "r8brain")]
struct R8BrainChannels {
    resamplers: Vec<r8brain_rs::Resampler>,
    in_scratch: Vec<f64>,
    out_scratch: Vec<Vec<f64>>,
    ratio: f64,
    max_in_frames: usize,
    frames_in: u64,
    frames_out: u64,
}

#[cfg(feature = "r8brain")]
impl R8BrainChannels {
    /// Returns `None` only while the process is exiting.
    fn new(
        source_rate: u32,
        target_rate: u32,
        channels: usize,
        max_in_frames: usize,
    ) -> Option<Self> {
        use r8brain_rs::PrecisionProfile;
        let quality = RESAMPLER_QUALITY.load(Ordering::Relaxed);
        let settings = || match quality {
            QUALITY_FAST => (3.0, PrecisionProfile::Bits16),
            QUALITY_BALANCED => (2.0, PrecisionProfile::Bits24),
            QUALITY_MAXIMUM => (0.5, PrecisionProfile::Bits32),
            _ => (1.0, PrecisionProfile::Bits24),
        };
        let phase = if RESAMPLER_PHASE.load(Ordering::Relaxed) == 1 {
            r8brain_rs::Phase::Minimum
        } else {
            r8brain_rs::Phase::Linear
        };
        let trans_band = settings().0;
        let ratio = target_rate as f64 / source_rate as f64;
        let resamplers: Vec<r8brain_rs::Resampler> = r8brain_exit_guard::guarded(|| {
            (0..channels)
                .map(|_| {
                    let (band, profile) = settings();
                    r8brain_rs::Resampler::with_phase(
                        source_rate as f64,
                        target_rate as f64,
                        max_in_frames,
                        band,
                        profile,
                        phase,
                    )
                })
                .collect()
        })?;
        let out_len = resamplers
            .iter()
            .map(|r| r.max_output_len())
            .max()
            .unwrap_or(0);
        tracing::info!(
            "[DecoderThread] r8brain resampler created: {}Hz -> {}Hz, transition band {}%",
            source_rate,
            target_rate,
            trans_band
        );
        Some(Self {
            resamplers,
            in_scratch: Vec::with_capacity(max_in_frames),
            out_scratch: vec![vec![0.0; out_len]; channels],
            ratio,
            max_in_frames,
            frames_in: 0,
            frames_out: 0,
        })
    }

    fn process(&mut self, input: &[Vec<f32>]) -> Vec<Vec<f32>> {
        let mut produced = usize::MAX;
        for (ch, resampler) in self.resamplers.iter_mut().enumerate() {
            self.in_scratch.clear();
            self.in_scratch
                .extend(input[ch].iter().map(|&s| f64::from(s)));
            let n = resampler.process(&self.in_scratch, &mut self.out_scratch[ch]);
            produced = produced.min(n);
        }
        self.frames_in += input.first().map_or(0, Vec::len) as u64;
        self.frames_out += produced as u64;
        self.out_scratch
            .iter()
            .map(|buf| buf[..produced].iter().map(|&s| s as f32).collect())
            .collect()
    }

    /// Process the final partial chunk, then feed silence until the filter tail
    /// has delivered every output frame owed for the input consumed so far.
    fn finish(&mut self, remaining: &[Vec<f32>]) -> Vec<Vec<f32>> {
        let channels = self.resamplers.len();
        let mut out: Vec<Vec<f32>> = vec![Vec::new(); channels];
        if remaining.first().is_some_and(|c| !c.is_empty()) {
            for (ch, data) in self.process(remaining).into_iter().enumerate() {
                out[ch].extend(data);
            }
        }
        let expected = (self.frames_in as f64 * self.ratio).round() as u64;
        let silence = vec![vec![0.0f32; self.max_in_frames]; channels];
        // Bounded: r8brain latency is far below 64 chunks at any supported ratio.
        for _ in 0..64 {
            if self.frames_out >= expected {
                break;
            }
            let frames_in_before = self.frames_in;
            for (ch, data) in self.process(&silence).into_iter().enumerate() {
                out[ch].extend(data);
            }
            self.frames_in = frames_in_before;
        }
        let overshoot = (self.frames_out.saturating_sub(expected)) as usize;
        for ch in &mut out {
            let keep = ch.len().saturating_sub(overshoot);
            ch.truncate(keep);
        }
        out
    }

    fn reset(&mut self) {
        for resampler in &mut self.resamplers {
            resampler.clear();
        }
        self.frames_in = 0;
        self.frames_out = 0;
    }
}

#[cfg(feature = "r8brain")]
impl Drop for R8BrainChannels {
    fn drop(&mut self) {
        let resamplers = std::mem::take(&mut self.resamplers);
        let mut pending = Some(resamplers);
        let _ = r8brain_exit_guard::guarded(|| drop(pending.take()));
        // Exit has begun: releasing now would race r8brain's static destructors.
        std::mem::forget(pending);
    }
}

/// Native interleaved multichannel libsoxr state; independent of the r8brain settings.
struct SoxrChannels {
    core: soul_soxr::Resampler,
    channels: usize,
}
impl SoxrChannels {
    fn new(src: u32, dst: u32, channels: usize) -> std::result::Result<Self, String> {
        let phase = match SOXR_PHASE.load(Ordering::Relaxed) {
            2 => soul_soxr::Phase::Minimum,
            1 => soul_soxr::Phase::Intermediate,
            _ => soul_soxr::Phase::Linear,
        };
        let core = soul_soxr::Resampler::new(
            src,
            dst,
            channels,
            RESAMPLER_QUALITY.load(Ordering::Relaxed) as u32,
            phase,
        )?;
        tracing::info!(
            ?phase,
            src,
            dst,
            channels,
            "[DecoderThread] libsoxr resampler created"
        );
        Ok(Self { core, channels })
    }
    fn planar(&self, input: Vec<f64>) -> Vec<Vec<f32>> {
        let mut output = vec![Vec::with_capacity(input.len() / self.channels); self.channels];
        for frame in input.chunks_exact(self.channels) {
            for (ch, value) in frame.iter().enumerate() {
                output[ch].push(*value as f32);
            }
        }
        output
    }
    fn process(&mut self, input: &[Vec<f32>]) -> std::result::Result<Vec<Vec<f32>>, String> {
        if input.len() != self.channels || input.iter().any(|c| c.len() != input[0].len()) {
            return Err("Invalid channel layout".into());
        }
        let mut interleaved = Vec::with_capacity(input[0].len() * self.channels);
        for i in 0..input[0].len() {
            for ch in input {
                interleaved.push(f64::from(ch[i]));
            }
        }
        let output = self.core.process(&interleaved)?;
        Ok(self.planar(output))
    }
    fn finish(&mut self, input: &[Vec<f32>]) -> std::result::Result<Vec<Vec<f32>>, String> {
        let mut output = self.process(input)?;
        let tail = self.core.finish()?;
        let tail = self.planar(tail);
        for (out, tail) in output.iter_mut().zip(tail) {
            out.extend(tail);
        }
        Ok(output)
    }
}

/// Resampler used by the decoder thread (rubato sinc or r8brain).
enum DecoderResampler {
    Rubato(SincFixedIn<f32>),
    Soxr(SoxrChannels),
    #[cfg(feature = "r8brain")]
    R8Brain(R8BrainChannels),
}

impl DecoderResampler {
    fn output_delay(&self) -> usize {
        match self {
            Self::Rubato(r) => r.output_delay(),
            Self::Soxr(_) => 0, // Native output is delay-compensated; do not trim its samples.
            // r8brain compensates its own latency internally.
            #[cfg(feature = "r8brain")]
            Self::R8Brain(_) => 0,
        }
    }

    fn reset(&mut self) -> std::result::Result<(), String> {
        match self {
            Self::Rubato(r) => r.reset(),
            Self::Soxr(r) => r.core.clear()?,
            #[cfg(feature = "r8brain")]
            Self::R8Brain(r) => r.reset(),
        }
        Ok(())
    }

    fn process(&mut self, input: &[Vec<f32>]) -> std::result::Result<Vec<Vec<f32>>, String> {
        match self {
            Self::Rubato(r) => r.process(input, None).map_err(|e| e.to_string()),
            Self::Soxr(r) => r.process(input),
            #[cfg(feature = "r8brain")]
            Self::R8Brain(r) => Ok(r.process(input)),
        }
    }
}

/// Commands sent to the decoder thread
#[derive(Debug)]
enum DecoderCommand {
    /// Seek to a position
    Seek(Duration),
    /// Stop decoding and exit thread
    Stop,
}

/// Shared state between audio thread and decoder thread
struct SharedState {
    /// Fatal input errors must not become an endless buffering loop.
    input_failed: AtomicBool,
    input_error: std::sync::OnceLock<String>,
    input_cancelled: Arc<AtomicBool>,
    #[cfg(test)]
    decoder_test_hold: AtomicBool,
    /// Total samples read by audio callback (at target rate)
    samples_read: AtomicUsize,
    /// Whether decoder has reached end of file
    is_eof: AtomicBool,
    /// Whether a seek is pending (decoder will reset)
    seek_pending: AtomicBool,
    /// Generation counter - incremented on each seek to invalidate stale ring buffer samples
    /// This solves the 3-5 second audio delay by skipping old samples after seek
    generation: AtomicUsize,
    /// Number of samples that were stale (pre-seek) in the ring buffer when the last seek
    /// was processed.  The consumer drains exactly this many samples when it sees a
    /// generation change, leaving any fresh post-seek samples intact.
    stale_sample_count: AtomicUsize,
}

/// Audio source for local files with background decoder thread
///
/// Uses Symphonia to decode audio files from disk in a background thread.
/// The audio callback only reads from a pre-filled buffer, never blocking on I/O.
/// Maintains a 5-second lock-free ring buffer for smooth, glitch-free playback.
/// Automatically resamples audio to match target sample rate.
///
/// Supports all formats: MP3, FLAC, OGG, WAV, AAC, OPUS
pub struct LocalAudioSource {
    path: PathBuf,
    source_format: SourceFormatInfo,
    source_sample_rate: u32, // Sample rate of the audio file
    target_sample_rate: u32, // Target output sample rate
    channels: u16,

    // Lock-free ring buffer (consumer side for audio callback)
    buffer_consumer: Consumer<f32>,

    // Shared state with decoder thread (lock-free atomics)
    shared: Arc<SharedState>,
    output_buffer_capacity: usize, // Max samples to buffer

    // Communication with decoder thread
    command_tx: Sender<DecoderCommand>,
    _decoder_thread: JoinHandle<()>,

    // Position tracking
    total_duration: Duration,
    needs_resampling: bool,

    // Track last seen generation to detect seeks and drain stale buffer
    last_generation: usize,
    // An underrun reuses startup prebuffering without resetting decoder/SRC state.
    rebuffering: bool,
}

// ===== Helper Functions for Decoder Thread =====

/// Skip encoder delay samples from decoded audio
///
/// Encoder delay (codec startup artifacts) causes pops if played directly.
/// This function skips the first ENCODER_DELAY_FRAMES worth of samples.
///
/// # Arguments
/// * `samples` - Decoded samples to process
/// * `skip_target` - Total samples to skip
/// * `samples_skipped` - Current skip counter
/// * `pending_output` - Complete frames waiting for atomic ring publication
///
/// # Returns
/// Updated skip counter
fn skip_encoder_delay(
    samples: Vec<f32>,
    skip_target: usize,
    mut samples_skipped: usize,
    pending_output: &mut VecDeque<f32>,
) -> usize {
    for sample in samples {
        if samples_skipped < skip_target {
            samples_skipped += 1;
            continue; // Drop sample
        }
        // Retain the complete packet if the ring fills; the main loop publishes
        // complete frames before decoding the next packet (also without SRC).
        pending_output.push_back(sample);
    }
    samples_skipped
}

/// Handle seek command - reset decoder and buffers
///
/// Performs seek operation and resets all decoder state.
/// Returns reset skip counters (resampler_skip, encoder_delay_skip).
fn handle_seek_command(
    format_reader: &mut Box<dyn symphonia::core::formats::FormatReader>,
    decoder: &mut Box<dyn symphonia::core::codecs::Decoder>,
    resampler: &mut Option<DecoderResampler>,
    input_buffer: &mut VecDeque<f32>,
    producer: &mut Producer<f32>,
    shared: &Arc<SharedState>,
    position: Duration,
    track_id: u32,
    time_base: TimeBase,
    target_sample_rate: u32,
    channels: u16,
) -> std::result::Result<(usize, usize), String> {
    // Perform seek using Time mode for better accuracy with VBR files
    let secs = position.as_secs();
    let frac = (position.as_nanos() % 1_000_000_000) as f64 / 1_000_000_000.0;
    let time = symphonia::core::units::Time::new(secs, frac);

    let seeked_to = format_reader
        .seek(
            symphonia::core::formats::SeekMode::Accurate,
            symphonia::core::formats::SeekTo::Time {
                time,
                track_id: Some(track_id),
            },
        )
        .map_err(|e| format!("Seek failed: {}", e))?;

    // Reset decoder state
    decoder.reset();
    input_buffer.clear();
    if let Some(ref mut r) = resampler {
        r.reset()?;
    }

    // Calculate actual position from seek result using time_base
    // This is crucial for VBR files where the actual position may differ from requested
    let actual_position = Duration::from_secs_f64(
        seeked_to.actual_ts as f64 * time_base.numer as f64 / time_base.denom as f64,
    );

    // Log seek accuracy for debugging VBR issues
    let seek_error_ms = actual_position
        .saturating_sub(position)
        .max(position.saturating_sub(actual_position))
        .as_millis();

    if seek_error_ms > 50 {
        tracing::warn!(
            requested_ms = position.as_millis(),
            actual_ms = actual_position.as_millis(),
            error_ms = seek_error_ms,
            "[DecoderThread] Seek accuracy issue: landed {}ms from target",
            seek_error_ms
        );
    }

    // Record how many samples are currently in the ring buffer: these are all
    // stale (pre-seek) and must be drained by the consumer before it reads
    // post-seek audio.  Store before incrementing generation so the consumer
    // can read this value once it sees the generation change via Acquire.
    let capacity = producer.buffer().capacity();
    let stale_count = capacity - producer.slots();
    shared
        .stale_sample_count
        .store(stale_count, Ordering::Relaxed);

    // Update position to ACTUAL position (not requested).
    // This fixes position drift with VBR files where seek lands at a different position.
    shared.samples_read.store(
        (actual_position.as_secs_f64() * target_sample_rate as f64 * channels as f64) as usize,
        Ordering::Relaxed,
    );
    shared.is_eof.store(false, Ordering::Relaxed);

    // Increment generation to signal the consumer.  Release ordering makes
    // stale_sample_count, samples_read, and is_eof visible to any Acquire load.
    shared.generation.fetch_add(1, Ordering::Release);

    // Clear seek_pending AFTER generation so the consumer's Acquire load of
    // seek_pending also synchronises generation and the metadata stores above.
    shared.seek_pending.store(false, Ordering::Release);

    tracing::info!(
        "[DecoderThread] Seek completed: requested={:?}, actual={:?}, generation={}, reset all skip counters",
        position,
        actual_position,
        shared.generation.load(Ordering::Acquire) - 1
    );

    // Return reset skip counters (resampler_skip, encoder_delay_skip)
    Ok((0, 0))
}

fn open_decode_input(path: &Path, cancel: Option<Arc<AtomicBool>>) -> std::io::Result<Box<dyn symphonia::core::io::MediaSource>> {
    let source = path.to_string_lossy();
    if source.starts_with("https://") || source.starts_with("http://") {
        Ok(Box::new(match cancel {
            Some(cancel)=>super::http::HttpMediaSource::open_cancellable(&source,cancel)?,
            None=>super::http::HttpMediaSource::open(&source)?,
        }))
    } else { Ok(Box::new(File::open(path)?)) }
}

impl LocalAudioSource {
    /// Create a new streaming local audio source with background decoder
    ///
    /// Spawns a background thread that handles all decoding and resampling.
    /// The audio callback only reads from a pre-filled buffer, never blocking.
    ///
    /// # Arguments
    /// * `path` - Path to audio file
    /// * `target_sample_rate` - Target output sample rate (e.g., 44100, 48000)
    ///
    /// # Returns
    /// * `Ok(source)` - Audio source ready for streaming playback
    /// * `Err(_)` - Failed to open or probe file
    pub fn new(path: impl AsRef<Path>, target_sample_rate: u32) -> Result<Self> {
        let path = path.as_ref().to_path_buf();

        // Log buffer settings for debugging - this confirms new code is running
        tracing::info!(
            "[LocalAudioSource] INIT: MIN_BUFFER_SAMPLES={} (~{}ms at 48kHz stereo)",
            MIN_BUFFER_SAMPLES,
            MIN_BUFFER_SAMPLES * 1000 / 96000
        );

        // Open the file and probe it to get metadata
        let file = open_decode_input(&path,None)
            .map_err(|e| PlaybackError::AudioSource(format!("Failed to open file: {}", e)))?;

        let mss = MediaSourceStream::new(file, Default::default());

        let mut hint = Hint::new();
        if let Some(ext) = path.extension().and_then(|e| e.to_str()) {
            hint.with_extension(ext);
        }

        let probed = symphonia::default::get_probe()
            .format(
                &hint,
                mss,
                &FormatOptions::default(),
                &MetadataOptions::default(),
            )
            .map_err(|e| PlaybackError::AudioSource(format!("Failed to probe file: {}", e)))?;

        let format_reader = probed.format;

        let track = format_reader
            .default_track()
            .ok_or_else(|| PlaybackError::AudioSource("No audio tracks found".into()))?;

        let params = &track.codec_params;
        let codec = symphonia::default::get_codecs().get_codec(params.codec).map_or("", |d| d.short_name);
        let lossless = codec.starts_with("pcm") || matches!(codec, "flac" | "alac" | "wavpack");
        let clean_path = path.to_string_lossy();
        let clean_path = clean_path.split('?').next().unwrap_or("");
        let format = if codec.starts_with("pcm") { std::path::Path::new(clean_path).extension().and_then(|e|e.to_str()).unwrap_or("PCM").to_ascii_uppercase() } else { codec.to_ascii_uppercase() };
        let source_format = SourceFormatInfo {
            format, sample_rate: params.sample_rate, channels: params.channels.map(|c|c.count() as u16),
            bits_per_sample: if lossless { params.bits_per_sample.map(|b|b as u16) } else { None },
            bitrate_kbps: None, lossless,
        };
        let sample_rate = track.codec_params.sample_rate.unwrap_or(44100);
        let channels = track.codec_params.channels.map(|c| c.count()).unwrap_or(2) as u16;
        let track_id = track.id;
        let time_base = track
            .codec_params
            .time_base
            .unwrap_or(TimeBase::new(1, sample_rate));

        let total_duration = track
            .codec_params
            .n_frames
            .map(|frames| Duration::from_secs_f64(frames as f64 / sample_rate as f64))
            .unwrap_or(Duration::MAX);

        let needs_resampling = sample_rate != target_sample_rate;

        tracing::info!(
            "[LocalAudioSource] Loading file: path={}, source_rate={}Hz, target_rate={}Hz, channels={}, resampling={}",
            if path.to_string_lossy().starts_with("http") { "[network audio]".into() } else { path.display().to_string() },
            sample_rate,
            target_sample_rate,
            channels,
            needs_resampling
        );

        // Must hold at least twice the readiness threshold or `is_ready` could never be reached.
        let output_buffer_capacity =
            (read_ahead_ms() as usize * target_sample_rate as usize / 1000 * channels as usize)
                .max(MIN_BUFFER_SAMPLES * 2);

        // Create lock-free ring buffer
        let (producer, consumer) = RingBuffer::new(output_buffer_capacity);

        // Create shared state (lock-free atomics)
        let shared = Arc::new(SharedState {
            input_failed: AtomicBool::new(false),
            input_error: std::sync::OnceLock::new(),
            input_cancelled: Arc::new(AtomicBool::new(false)),
            #[cfg(test)]
            decoder_test_hold: AtomicBool::new(false),
            samples_read: AtomicUsize::new(0),
            is_eof: AtomicBool::new(false),
            seek_pending: AtomicBool::new(false),
            generation: AtomicUsize::new(0),
            stale_sample_count: AtomicUsize::new(0),
        });

        // Create command channel
        let (command_tx, command_rx) = bounded::<DecoderCommand>(4);

        // Clone data for decoder thread
        let path_clone = path.clone();
        let shared_clone = shared.clone();

        // Spawn background decoder thread
        let decoder_thread = thread::Builder::new()
            .name(format!(
                "decoder-{}",
                if path.to_string_lossy().starts_with("http://") || path.to_string_lossy().starts_with("https://") {
                    "network-audio".into()
                } else {
                    path.file_name().unwrap_or_default().to_string_lossy()
                }
            ))
            .spawn(move || {
                Self::decoder_thread_main(
                    path_clone,
                    sample_rate,
                    target_sample_rate,
                    channels,
                    track_id,
                    time_base,
                    producer,
                    shared_clone,
                    command_rx,
                );
            })
            .map_err(|e| {
                PlaybackError::AudioSource(format!("Failed to spawn decoder thread: {}", e))
            })?;

        tracing::debug!("[LocalAudioSource] Background decoder thread started");

        // NOTE: We do NOT wait for buffer to fill here anymore!
        // This was causing 50-200ms delay on playback start.
        //
        // The buffer will fill in the background decoder thread while we return immediately.
        // The TrackLoader and PlaybackManager will check `is_ready()` before starting playback,
        // ensuring smooth, glitch-free playback without blocking the play command.
        //
        // Old behavior (REMOVED):
        // - Block for up to 1 second waiting for 250ms of audio to buffer
        // - Caused 50-200ms delay on every track load (especially with "Maximum" resampling quality)
        //
        // New behavior (CURRENT):
        // - Return immediately after spawning decoder thread
        // - Decoder fills buffer in background (decoding + resampling)
        // - `is_ready()` returns true when MIN_BUFFER_SAMPLES (250ms) is buffered
        // - TrackLoader waits for `is_ready()` AFTER returning the source (non-blocking)
        // - PlaybackManager checks `is_ready()` before starting audio output
        //
        // This eliminates the blocking delay while maintaining buffer safety.

        Ok(Self {
            path,
            source_format,
            source_sample_rate: sample_rate,
            target_sample_rate,
            channels,
            buffer_consumer: consumer,
            shared,
            output_buffer_capacity,
            command_tx,
            _decoder_thread: decoder_thread,
            total_duration,
            needs_resampling,
            last_generation: 0,
            rebuffering: false,
        })
    }

    /// Check if this source requires resampling
    ///
    /// Returns true if the source sample rate differs from the target sample rate.
    pub fn needs_resampling(&self) -> bool {
        self.needs_resampling
    }

    /// Background decoder thread main function
    ///
    /// Continuously decodes packets and fills the output buffer.
    /// Handles seek commands and stops when requested.
    fn decoder_thread_main(
        path: PathBuf,
        source_sample_rate: u32,
        target_sample_rate: u32,
        channels: u16,
        track_id: u32,
        time_base: TimeBase,
        mut producer: Producer<f32>,
        shared: Arc<SharedState>,
        command_rx: Receiver<DecoderCommand>,
    ) {
        // Re-open file for this thread (can't send format_reader across threads)
        let file = match open_decode_input(&path,Some(shared.input_cancelled.clone())) {
            Ok(f) => f,
            Err(e) => {
                let _=shared.input_error.set(e.to_string());
                shared.input_failed.store(true, Ordering::Release);
                tracing::error!("[DecoderThread] Failed to open file: {}", e);
                return;
            }
        };

        let mss = MediaSourceStream::new(file, Default::default());

        let mut hint = Hint::new();
        if let Some(ext) = path.extension().and_then(|e| e.to_str()) {
            hint.with_extension(ext);
        }

        let probed = match symphonia::default::get_probe().format(
            &hint,
            mss,
            &FormatOptions::default(),
            &MetadataOptions::default(),
        ) {
            Ok(p) => p,
            Err(e) => {
                tracing::error!("[DecoderThread] Failed to probe file: {}", e);
                return;
            }
        };

        let mut format_reader = probed.format;

        let track = if let Some(t) = format_reader.default_track() {
            t
        } else {
            tracing::error!("[DecoderThread] No audio track found");
            return;
        };

        let mut decoder = match symphonia::default::get_codecs()
            .make(&track.codec_params, &DecoderOptions::default())
        {
            Ok(d) => d,
            Err(e) => {
                tracing::error!("[DecoderThread] Failed to create decoder: {}", e);
                return;
            }
        };

        // Setup resampler if needed
        let needs_resampling = source_sample_rate != target_sample_rate;
        let resampler_chunk_frames = 1024;

        let mut resampler =
            if needs_resampling && RESAMPLER_BACKEND.load(Ordering::Relaxed) == BACKEND_SOXR {
                match SoxrChannels::new(source_sample_rate, target_sample_rate, channels as usize) {
                    Ok(r) => Some(DecoderResampler::Soxr(r)),
                    Err(error) => {
                        tracing::error!(%error,"libsoxr initialization failed");
                        return;
                    }
                }
            } else if needs_resampling && use_r8brain() {
                #[cfg(feature = "r8brain")]
                {
                    R8BrainChannels::new(
                        source_sample_rate,
                        target_sample_rate,
                        channels as usize,
                        resampler_chunk_frames,
                    )
                    .map(DecoderResampler::R8Brain)
                }
                #[cfg(not(feature = "r8brain"))]
                {
                    None
                }
            } else if needs_resampling {
                let params = SincInterpolationParameters {
                    sinc_len: 256,
                    f_cutoff: 0.95,
                    interpolation: SincInterpolationType::Linear,
                    oversampling_factor: 256,
                    window: WindowFunction::BlackmanHarris2,
                };

                let resample_ratio = target_sample_rate as f64 / source_sample_rate as f64;

                match SincFixedIn::<f32>::new(
                    resample_ratio,
                    2.0,
                    params,
                    resampler_chunk_frames,
                    channels as usize,
                ) {
                    Ok(r) => {
                        tracing::debug!(
                            "[DecoderThread] Resampler created (output_delay: {} frames)",
                            r.output_delay()
                        );
                        Some(DecoderResampler::Rubato(r))
                    }
                    Err(e) => {
                        tracing::error!("[DecoderThread] Failed to create resampler: {}", e);
                        return;
                    }
                }
            } else {
                None
            };
        match &resampler {
            Some(DecoderResampler::Rubato(_)) => record_in_use_resampler(BACKEND_RUBATO),
            Some(DecoderResampler::Soxr(_)) => record_in_use_resampler(BACKEND_SOXR),
            #[cfg(feature = "r8brain")]
            Some(DecoderResampler::R8Brain(_)) => record_in_use_resampler(BACKEND_R8BRAIN),
            None => {}
        }

        // Input buffer for accumulating samples before resampling
        let mut input_buffer: VecDeque<f32> =
            VecDeque::with_capacity(resampler_chunk_frames * channels as usize * 4);
        let mut is_eof = false;
        let mut pending_output = VecDeque::<f32>::new();

        // Track resampler output delay to skip initial filter ramp-up
        // The sinc resampler produces N output_delay frames of "warming up" audio
        // that contains filter artifacts (amplitude ramp from 0 to full)
        // Skipping these prevents jitter/artifacts at playback start
        let resampler_skip_samples = resampler
            .as_ref()
            .map(|r| {
                let delay_frames = r.output_delay();
                let skip_samples = delay_frames * channels as usize;
                tracing::debug!(
                    "[DecoderThread] Will skip first {} samples ({} frames) for resampler settling",
                    skip_samples,
                    delay_frames
                );
                skip_samples
            })
            .unwrap_or(0);
        let mut resampler_samples_skipped: usize = 0;

        // Track encoder delay to skip codec startup artifacts
        // Get codec-specific encoder delay (FLAC=0, MP3=1152, AAC=1024, etc.)
        let encoder_delay_frames = get_encoder_delay_frames(&track.codec_params);
        let encoder_delay_skip_samples = encoder_delay_frames * channels as usize;
        let mut encoder_delay_samples_skipped: usize = 0;

        tracing::info!(
            "[DecoderThread] Decoder thread ready, codec={:?}, encoder_delay_frames={}, will skip {} encoder delay samples, {} resampler samples",
            track.codec_params.codec,
            encoder_delay_frames,
            encoder_delay_skip_samples,
            resampler_skip_samples
        );

        loop {
            // Check for commands (non-blocking)
            match command_rx.try_recv() {
                Ok(DecoderCommand::Stop) => {
                    tracing::debug!("[DecoderThread] Stop command received, exiting");
                    break;
                }
                Ok(DecoderCommand::Seek(position)) => {
                    tracing::debug!("[DecoderThread] Seek command: {:?}", position);

                    // Use helper function to handle seek
                    match handle_seek_command(
                        &mut format_reader,
                        &mut decoder,
                        &mut resampler,
                        &mut input_buffer,
                        &mut producer,
                        &shared,
                        position,
                        track_id,
                        time_base,
                        target_sample_rate,
                        channels,
                    ) {
                        Ok((resampler_reset, encoder_reset)) => {
                            resampler_samples_skipped = resampler_reset;
                            encoder_delay_samples_skipped = encoder_reset;
                            is_eof = false;
                            pending_output.clear();
                        }
                        Err(e) => {
                            tracing::error!("[DecoderThread] Seek failed: {}", e);
                        }
                    }
                }
                Err(crossbeam_channel::TryRecvError::Empty) => {
                    // No command, continue decoding
                }
                Err(crossbeam_channel::TryRecvError::Disconnected) => {
                    tracing::debug!("[DecoderThread] Command channel disconnected, exiting");
                    break;
                }
            }

            #[cfg(test)]
            if shared.decoder_test_hold.load(Ordering::Acquire) {
                thread::sleep(Duration::from_millis(1));
                continue;
            }

            // Flush bursts without dropping samples when the ring is full. Commands
            // are checked each iteration so pause/seek/shutdown cannot deadlock here.
            publish_pending_frames(&mut producer, &mut pending_output, channels as usize);
            if !pending_output.is_empty() {
                if is_eof && pending_output.len() < usize::from(channels).max(1) {
                    let _ = shared.input_error.set("PCM ended with an incomplete audio frame".into());
                    shared.input_failed.store(true, Ordering::Release);
                    break;
                }
                thread::sleep(Duration::from_millis(2));
                continue;
            }
            if is_eof {
                shared.is_eof.store(true, Ordering::Release);
            }

            // Check if buffer needs filling
            let buffer_len = producer.slots();

            // If buffer is full enough, sleep a bit to avoid spinning
            if buffer_len < producer.buffer().capacity() / 2 {
                thread::sleep(Duration::from_millis(10));
                continue;
            }

            // If EOF, nothing more to decode
            if is_eof {
                thread::sleep(Duration::from_millis(50));
                continue;
            }

            // Decode next packet
            let decode_start = std::time::Instant::now();
            let packet = match format_reader.next_packet() {
                Ok(packet) => packet,
                Err(symphonia::core::errors::Error::IoError(e))
                    if e.kind() == std::io::ErrorKind::UnexpectedEof =>
                {
                    is_eof = true;

                    // Flush resampler (r8brain also holds a filter tail even when the buffer is empty)
                    if needs_resampling {
                        Self::flush_resampler_static(
                            &mut input_buffer,
                            &mut resampler,
                            channels as usize,
                            resampler_chunk_frames,
                            &mut pending_output,
                        );
                    }

                    // EOF is published only after the queued tail reaches the ring.
                    tracing::debug!("[DecoderThread] Reached end of file");
                    continue;
                }
                Err(symphonia::core::errors::Error::IoError(e)) => {
                    let _=shared.input_error.set(e.to_string());
                    shared.input_failed.store(true, Ordering::Release);
                    break;
                }
                Err(e) => {
                    tracing::warn!(
                        error = %e,
                        "[DecoderThread] Error reading packet"
                    );
                    thread::sleep(Duration::from_millis(10));
                    continue;
                }
            };

            // Skip packets from other tracks
            if packet.track_id() != track_id {
                continue;
            }

            // Decode the packet
            let decoded = match decoder.decode(&packet) {
                Ok(d) => d,
                Err(e) => {
                    tracing::warn!(
                        error = %e,
                        decode_time_us = decode_start.elapsed().as_micros(),
                        "[DecoderThread] Decode error"
                    );
                    continue;
                }
            };

            // Convert to f32 samples
            let samples = match Self::convert_to_f32_interleaved(decoded, channels) {
                Ok(s) => s,
                Err(e) => {
                    tracing::error!(
                        error = %e,
                        "[DecoderThread] Conversion error"
                    );
                    continue;
                }
            };

            let decode_time_us = decode_start.elapsed().as_micros();
            if decode_time_us > 10000 {
                // Log slow decodes (>10ms)
                tracing::warn!(
                    decode_time_us = decode_time_us,
                    samples_decoded = samples.len(),
                    "[DecoderThread] Slow packet decode detected"
                );
            }

            if needs_resampling {
                // Skip encoder delay BEFORE resampling
                // Add samples to input buffer (after encoder delay skip)
                for sample in samples {
                    if encoder_delay_samples_skipped < encoder_delay_skip_samples {
                        encoder_delay_samples_skipped += 1;
                        continue; // Skip this sample
                    }
                    input_buffer.push_back(sample);
                }

                // Log when encoder delay skip completes (resampling path)
                if encoder_delay_samples_skipped >= encoder_delay_skip_samples
                    && encoder_delay_samples_skipped - encoder_delay_skip_samples < 100
                {
                    tracing::debug!(
                        "[DecoderThread] Encoder delay skipping complete (resampling path, skipped {} samples)",
                        encoder_delay_skip_samples
                    );
                }

                // Process resampling (with resampler delay skipping)
                resampler_samples_skipped = Self::process_resampling_with_skip(
                    &mut input_buffer,
                    &mut resampler,
                    channels as usize,
                    resampler_chunk_frames,
                    &mut pending_output,
                    resampler_skip_samples,
                    resampler_samples_skipped,
                );
            } else {
                // No resampling - add directly to output buffer WITH encoder delay skip
                encoder_delay_samples_skipped = skip_encoder_delay(
                    samples,
                    encoder_delay_skip_samples,
                    encoder_delay_samples_skipped,
                    &mut pending_output,
                );

                // Log when encoder delay skip completes
                if encoder_delay_samples_skipped >= encoder_delay_skip_samples
                    && encoder_delay_samples_skipped - encoder_delay_skip_samples < 100
                {
                    // Log only once (within 100 samples of completion)
                    tracing::debug!(
                        "[DecoderThread] Encoder delay skipping complete (skipped {} samples)",
                        encoder_delay_skip_samples
                    );
                }
            }
        }

        tracing::debug!("[DecoderThread] Decoder thread exiting");
    }

    /// Process resampling with initial delay skipping
    ///
    /// The sinc resampler produces `output_delay` frames of "warming up" audio
    /// at the start. These frames contain filter artifacts (amplitude ramp from 0)
    /// that can cause audible jitter/clicks at playback start.
    ///
    /// This function skips the first `skip_samples` of output to avoid these artifacts.
    ///
    /// Returns: updated `samples_skipped` counter
    fn process_resampling_with_skip(
        input_buffer: &mut VecDeque<f32>,
        resampler: &mut Option<DecoderResampler>,
        channels: usize,
        chunk_frames: usize,
        pending_output: &mut VecDeque<f32>,
        skip_samples: usize,
        mut samples_skipped: usize,
    ) -> usize {
        let Some(ref mut resampler) = resampler else {
            return samples_skipped;
        };

        let samples_per_chunk = chunk_frames * channels;

        while input_buffer.len() >= samples_per_chunk {
            let mut deinterleaved: Vec<Vec<f32>> = vec![Vec::with_capacity(chunk_frames); channels];

            for _ in 0..chunk_frames {
                for ch in 0..channels {
                    let sample = input_buffer.pop_front().unwrap();
                    deinterleaved[ch].push(sample);
                }
            }

            let resampled = match resampler.process(&deinterleaved) {
                Ok(r) => r,
                Err(e) => {
                    tracing::error!("[DecoderThread] Resampling error: {}", e);
                    return samples_skipped;
                }
            };

            let output_frames = resampled[0].len();
            let output_samples = output_frames * channels;

            // Check if we still need to skip samples (resampler settling period)
            if samples_skipped < skip_samples {
                let samples_to_skip = (skip_samples - samples_skipped).min(output_samples);
                let frames_to_skip = samples_to_skip / channels;
                let start_frame = frames_to_skip;

                if start_frame < output_frames {
                    // Partial skip - add remaining samples after skip
                    for frame_idx in start_frame..output_frames {
                        for ch in 0..channels {
                            // Enqueue for the outer backpressure-aware writer.
                            pending_output.push_back(resampled[ch][frame_idx]);
                        }
                    }
                }

                samples_skipped += samples_to_skip;

                if samples_skipped >= skip_samples {
                    tracing::debug!(
                        "[DecoderThread] Resampler settling complete, skipped {} samples",
                        samples_skipped
                    );
                }
            } else {
                // Normal operation - add all samples to output buffer
                for frame_idx in 0..output_frames {
                    for ch in 0..channels {
                        // Enqueue for the outer backpressure-aware writer.
                        pending_output.push_back(resampled[ch][frame_idx]);
                    }
                }
            }
        }

        samples_skipped
    }

    /// Static version of `flush_resampler` for use in decoder thread
    fn flush_resampler_static(
        input_buffer: &mut VecDeque<f32>,
        resampler: &mut Option<DecoderResampler>,
        channels: usize,
        chunk_frames: usize,
        pending_output: &mut VecDeque<f32>,
    ) {
        let Some(ref mut resampler) = resampler else {
            return;
        };

        let remaining_frames = input_buffer.len() / channels;
        let mut deinterleaved: Vec<Vec<f32>> = vec![Vec::with_capacity(chunk_frames); channels];

        for _ in 0..remaining_frames {
            for ch in 0..channels {
                let sample = input_buffer.pop_front().unwrap();
                deinterleaved[ch].push(sample);
            }
        }

        let (resampled, valid_output_frames) = match resampler {
            DecoderResampler::Soxr(r) => match r.finish(&deinterleaved) {
                Ok(samples) => {
                    let frames = samples[0].len();
                    (samples, frames)
                }
                Err(error) => {
                    tracing::error!(%error,"libsoxr flush failed");
                    return;
                }
            },
            DecoderResampler::Rubato(r) => {
                if remaining_frames == 0 {
                    return;
                }
                let frames_to_pad = chunk_frames - remaining_frames;
                for ch in 0..channels {
                    deinterleaved[ch].extend(std::iter::repeat_n(0.0f32, frames_to_pad));
                }
                let resampled = match r.process(&deinterleaved, None) {
                    Ok(r) => r,
                    Err(e) => {
                        tracing::error!("[DecoderThread] Flush resampling error: {}", e);
                        return;
                    }
                };
                let output_frames = resampled[0].len();
                let valid =
                    (remaining_frames as f64 / chunk_frames as f64 * output_frames as f64) as usize;
                (resampled, valid)
            }
            #[cfg(feature = "r8brain")]
            DecoderResampler::R8Brain(r) => {
                let resampled = r.finish(&deinterleaved);
                let frames = resampled.first().map_or(0, Vec::len);
                (resampled, frames)
            }
        };

        for frame_idx in 0..valid_output_frames {
            for ch in 0..channels {
                // Enqueue for the outer backpressure-aware writer.
                pending_output.push_back(resampled[ch][frame_idx]);
            }
        }
    }

    /// Generic helper to interleave planar audio buffer to stereo f32
    ///
    /// Takes any planar buffer type and a normalization function,
    /// converts to interleaved stereo f32 format with mono->stereo duplication.
    ///
    /// # Type Parameters
    /// * `T` - Sample type (i8, i16, i32, u8, u16, u32, f32, f64, etc.)
    /// * `F` - Normalization function: T -> f32 in range [-1.0, 1.0]
    fn interleave_to_stereo_f32<T, F>(
        buf: &symphonia::core::audio::AudioBuffer<T>,
        normalize: F,
    ) -> Vec<f32>
    where
        T: symphonia::core::sample::Sample,
        F: Fn(T) -> f32,
    {
        let channels = buf.spec().channels.count();
        let frames = buf.frames();
        let mut output = Vec::with_capacity(frames * 2);

        for frame_idx in 0..frames {
            // Left channel
            output.push(normalize(buf.chan(0)[frame_idx]));
            // Right channel (duplicate left if mono)
            if channels > 1 {
                output.push(normalize(buf.chan(1)[frame_idx]));
            } else {
                output.push(normalize(buf.chan(0)[frame_idx]));
            }
        }

        output
    }

    /// Convert Symphonia `AudioBufferRef` to interleaved f32 samples
    ///
    /// Handles all Symphonia sample formats:
    /// - Float: F32, F64
    /// - Signed int: S8, S16, S24, S32
    /// - Unsigned int: U8, U16, U24, U32
    ///
    /// All formats are normalized to [-1.0, 1.0] and converted to stereo.
    fn convert_to_f32_interleaved(
        decoded: AudioBufferRef,
        _target_channels: u16,
    ) -> Result<Vec<f32>> {
        let output = match decoded {
            // Float formats - clamp to [-1.0, 1.0] to handle intersample peaks
            AudioBufferRef::F32(buf) => {
                Self::interleave_to_stereo_f32(&buf, |s| s.clamp(-1.0, 1.0))
            }
            AudioBufferRef::F64(buf) => {
                Self::interleave_to_stereo_f32(&buf, |s| (s as f32).clamp(-1.0, 1.0))
            }

            // Signed integer formats - use symmetric scaling (divide by 2^(N-1))
            // This ensures -1.0 to 1.0 range is symmetric
            AudioBufferRef::S8(buf) => Self::interleave_to_stereo_f32(&buf, |s| s as f32 / 128.0),
            AudioBufferRef::S16(buf) => {
                Self::interleave_to_stereo_f32(&buf, |s| s as f32 / 32768.0)
            }
            AudioBufferRef::S24(buf) => {
                Self::interleave_to_stereo_f32(&buf, |s| s.inner() as f32 / 8388608.0)
            }
            AudioBufferRef::S32(buf) => {
                Self::interleave_to_stereo_f32(&buf, |s| s as f32 / 2147483648.0)
            }

            // Unsigned integer formats - normalize and center around 0
            AudioBufferRef::U8(buf) => {
                Self::interleave_to_stereo_f32(&buf, |s| (s as f32 / u8::MAX as f32) * 2.0 - 1.0)
            }
            AudioBufferRef::U16(buf) => {
                Self::interleave_to_stereo_f32(&buf, |s| (s as f32 / u16::MAX as f32) * 2.0 - 1.0)
            }
            AudioBufferRef::U24(buf) => {
                // U24 range: 0 to 16777215 (2^24 - 1)
                Self::interleave_to_stereo_f32(&buf, |s| {
                    (s.inner() as f32 / 16777215.0) * 2.0 - 1.0
                })
            }
            AudioBufferRef::U32(buf) => {
                Self::interleave_to_stereo_f32(&buf, |s| (s as f32 / u32::MAX as f32) * 2.0 - 1.0)
            }
        };

        Ok(output)
    }

    /// Get file path
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Get target sample rate (output sample rate)
    pub fn sample_rate(&self) -> u32 {
        self.target_sample_rate
    }

    /// Get source sample rate (file's original sample rate)
    pub fn source_format(&self) -> SourceFormatInfo { self.source_format.clone() }

    pub fn source_sample_rate(&self) -> u32 {
        self.source_sample_rate
    }

    /// Get number of channels
    pub fn channels(&self) -> u16 {
        self.channels
    }
}

impl AudioSource for LocalAudioSource {
    /// Read samples from the pre-filled buffer (non-blocking, wait-free)
    ///
    /// This method NEVER blocks on disk I/O - it only reads from the lock-free buffer
    /// that the background decoder thread has filled. If the buffer is empty,
    /// it fills with silence to prevent glitches.
    ///
    /// Uses rtrb ring buffer for lock-free, wait-free reads from the audio thread.
    fn read_samples(&mut self, output: &mut [f32]) -> Result<usize> {
        if self.shared.input_failed.load(Ordering::Acquire) {
            return Err(PlaybackError::AudioSource(self.shared.input_error.get().cloned()
                .unwrap_or_else(||"Audio input interrupted or timed out".into())));
        }
        // Fast path: seek in progress but decoder hasn't completed it yet.
        // Return silence without draining.  The stale samples stay in the ring
        // buffer; they will be drained precisely once in the generation-change
        // path below, after the decoder has signalled completion via generation.
        if self.shared.seek_pending.load(Ordering::Acquire) {
            output.fill(0.0);
            return Ok(0);
        }

        // Decoder completed seek: drain exactly the stale samples that were in
        // the ring buffer at seek time, leaving any fresh post-seek samples.
        // The decoder stored stale_sample_count (Relaxed) before the Release
        // on generation, so this Acquire load guarantees its visibility.
        let current_generation = self.shared.generation.load(Ordering::Acquire);
        if current_generation != self.last_generation {
            let stale = self.shared.stale_sample_count.load(Ordering::Relaxed);
            Self::drain_n_samples(&mut self.buffer_consumer, stale);
            self.last_generation = current_generation;
            self.rebuffering = false;
            tracing::debug!(
                "[LocalAudioSource] Drained {} stale samples after seek (generation {} -> {})",
                stale,
                current_generation - 1,
                current_generation
            );
        }

        // Wait-free read from ring buffer using read_chunk for efficiency.
        // rtrb ring buffers are circular: when the read pointer is near the end of
        // the underlying allocation, read_chunk() returns two slices (first, second).
        // Together they contain `chunk.len()` samples.  We must copy each part to
        // its correct offset in `output` — copying the first slice to `output[..count]`
        // panics whenever the chunk wraps (first.len() < count).
        //
        // Use slots() to support partial reads near EOF: request only what is
        // available so the caller gets the actual sample count rather than 0.
        let slots = self.buffer_consumer.slots();
        let channels = usize::from(self.channels).max(1);
        let is_eof = self.shared.is_eof.load(Ordering::Acquire);
        let requested = output.len() / channels * channels;
        if requested == 0 {
            output.fill(0.0);
            return Ok(0);
        }
        let refill_target = MIN_BUFFER_SAMPLES.min(self.output_buffer_capacity / 2)
            / channels * channels;
        if self.rebuffering {
            if !is_eof && slots < refill_target {
                output.fill(0.0);
                return Ok(0);
            }
            self.rebuffering = false;
            PCM_REFILLS.fetch_add(1, Ordering::Relaxed);
        }
        if slots % channels != 0 {
            PCM_INCOMPLETE_FRAMES.fetch_add(1, Ordering::Relaxed);
            if is_eof && slots < channels {
                return Err(PlaybackError::AudioSource("PCM ended with an incomplete audio frame".into()));
            }
        }
        // Do not consume half a frame when a producer is descheduled mid-publication.
        let to_read = requested.min(slots / channels * channels);
        let read_count = if to_read > 0 {
            let chunk = self
                .buffer_consumer
                .read_chunk(to_read)
                .expect("read_chunk should succeed when to_read <= slots");
            let count = chunk.len();
            let (first, second) = chunk.as_slices();
            let first_len = first.len();
            output[..first_len].copy_from_slice(first);
            if !second.is_empty() {
                output[first_len..count].copy_from_slice(second);
            }
            chunk.commit_all();
            count
        } else {
            0
        };

        // Track first read and underruns for logging
        let samples_read = self.shared.samples_read.load(Ordering::Relaxed);
        let is_first_read = samples_read == 0;
        let is_underrun = read_count < requested && !is_eof;
        if is_underrun {
            self.rebuffering = true;
            PCM_UNDERRUNS.fetch_add(1, Ordering::Relaxed);
        }

        // Update samples read counter
        self.shared
            .samples_read
            .fetch_add(read_count, Ordering::Relaxed);

        // Log diagnostics using trace! to minimize overhead in hot path
        if is_first_read {
            tracing::trace!(
                "[LocalAudioSource::read_samples] First read: requested={}, available={}",
                output.len(),
                read_count
            );
        } else if is_underrun {
            // Underruns are logged at debug level since they indicate potential issues
            tracing::debug!(
                "[LocalAudioSource::read_samples] Buffer underrun: requested={}, available={}",
                output.len(),
                read_count
            );
        }

        // Fill remainder with silence if buffer is empty
        if read_count < output.len() {
            output[read_count..].fill(0.0);
        }

        Ok(read_count)
    }

    fn seek(&mut self, position: Duration) -> Result<()> {
        if position > self.total_duration {
            return Err(PlaybackError::InvalidSeekPosition(position));
        }

        // Mark seek as pending
        self.shared.seek_pending.store(true, Ordering::Relaxed);

        // Send seek command to decoder thread
        self.command_tx
            .send(DecoderCommand::Seek(position))
            .map_err(|e| {
                PlaybackError::AudioSource(format!("Failed to send seek command: {}", e))
            })?;

        Ok(())
    }

    fn duration(&self) -> Duration {
        self.total_duration
    }

    fn position(&self) -> Duration {
        // Calculate position based on samples read (at target sample rate)
        // Lock-free read using atomic
        let samples_read = self.shared.samples_read.load(Ordering::Relaxed);
        let frames = samples_read / self.channels as usize;
        Duration::from_secs_f64(frames as f64 / self.target_sample_rate as f64)
    }

    fn is_finished(&self) -> bool {
        // Lock-free check using atomics and ring buffer
        self.shared.is_eof.load(Ordering::Relaxed) && self.buffer_consumer.is_empty()
    }

    /// Check if source is ready for glitch-free playback
    ///
    /// Returns true when:
    /// - Buffer contains at least `MIN_BUFFER_SAMPLES` (250ms of audio at 48kHz stereo)
    /// - OR we've reached EOF (short files)
    ///
    /// This prevents buffer underrun at playback start when disk I/O is slow.
    /// Lock-free check using ring buffer slots count.
    fn is_ready(&self) -> bool {
        // Ready if we have enough samples OR if we've reached EOF (short files)
        let buffer_len = self.buffer_consumer.slots();
        buffer_len >= MIN_BUFFER_SAMPLES || self.shared.is_eof.load(Ordering::Relaxed) || self.shared.input_failed.load(Ordering::Acquire)
    }

    /// Get sample rate of the audio source (target/output rate)
    ///
    /// Returns the target sample rate after resampling, not the source file's rate.
    fn sample_rate(&self) -> Option<u32> {
        Some(self.target_sample_rate)
    }
}

impl LocalAudioSource {
    /// Drain all readable samples from the ring buffer, discarding them.
    ///
    /// Called during seek to discard pre-seek audio data so the audio callback
    /// immediately outputs silence / new-position audio instead of stale samples.
    ///
    /// Uses `consumer.slots()` as the chunk size so `read_chunk` always succeeds
    /// regardless of how full the buffer is (the previous drain loop used the
    /// ring-buffer *capacity* as chunk size, causing it to silently no-op unless
    /// the buffer was completely full).
    fn drain_ring_buffer(consumer: &mut rtrb::Consumer<f32>) -> usize {
        let mut drained = 0usize;
        loop {
            let available = consumer.slots();
            if available == 0 {
                break;
            }
            match consumer.read_chunk(available) {
                Ok(chunk) => {
                    drained += chunk.len();
                    chunk.commit_all();
                }
                Err(_) => break,
            }
        }
        drained
    }

    /// Drain exactly `n` samples (or fewer if not available) from the ring buffer, discarding them.
    ///
    /// Used after a seek to discard the exact number of stale pre-seek samples that were in the
    /// buffer at seek time, leaving any fresh post-seek samples intact.
    fn drain_n_samples(consumer: &mut rtrb::Consumer<f32>, n: usize) {
        let to_drain = n.min(consumer.slots());
        if to_drain > 0 {
            if let Ok(chunk) = consumer.read_chunk(to_drain) {
                chunk.commit_all();
            }
        }
    }
}

impl Drop for LocalAudioSource {
    fn drop(&mut self) {
        self.shared.input_cancelled.store(true,Ordering::Release);
        // Signal decoder thread to stop
        let _ = self.command_tx.send(DecoderCommand::Stop);

        // Note: We intentionally don't join the thread here because:
        // 1. The thread will exit when it receives the Stop command or when the channel disconnects
        // 2. Joining could block the audio thread if the decoder is stuck on I/O
        // 3. The JoinHandle being dropped will detach the thread, allowing it to clean up asynchronously
        //
        // The thread is designed to exit quickly when Stop is received (it checks for commands
        // on each loop iteration), so detaching is safe here.
        //
        // If deterministic cleanup is needed in the future, consider:
        // - Moving thread join to a background cleanup task
        // - Using a timeout with thread::JoinHandle::join
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    // A controlled PCM producer makes decoder starvation deterministic without audio hardware,
    // network requests, global resampler settings, or the user's library/profile.
    fn controlled_pcm_source(capacity: usize) -> (rtrb::Producer<f32>, LocalAudioSource) {
        let (producer, consumer) = rtrb::RingBuffer::new(capacity);
        let (command_tx, command_rx) = crossbeam_channel::bounded(4);
        let decoder_thread = std::thread::spawn(move || {
            while let Ok(command) = command_rx.recv() {
                if matches!(command, DecoderCommand::Stop) { break; }
            }
        });
        let source = LocalAudioSource {
            path: PathBuf::from("controlled-pcm.wav"),
            source_format: SourceFormatInfo {
                format: "WAV".into(), sample_rate: Some(48_000), channels: Some(2),
                bits_per_sample: Some(16), bitrate_kbps: None, lossless: true,
            },
            source_sample_rate: 48_000, target_sample_rate: 48_000, channels: 2,
            buffer_consumer: consumer,
            shared: Arc::new(SharedState {
                input_failed: AtomicBool::new(false), input_error: std::sync::OnceLock::new(),
                input_cancelled: Arc::new(AtomicBool::new(false)),
                decoder_test_hold: AtomicBool::new(false), samples_read: AtomicUsize::new(0),
                is_eof: AtomicBool::new(false), seek_pending: AtomicBool::new(false),
                generation: AtomicUsize::new(0), stale_sample_count: AtomicUsize::new(0),
            }),
            output_buffer_capacity: capacity, command_tx, _decoder_thread: decoder_thread,
            total_duration: Duration::from_secs(30), needs_resampling: false, last_generation: 0,
            rebuffering: false,
        };
        (producer, source)
    }

    #[test]
    fn starvation_recovery_publication_keeps_complete_frames_across_ring_wrap() {
        let (mut producer, mut consumer) = rtrb::RingBuffer::<f32>::new(6);
        let mut pending: VecDeque<f32> = (0..10).map(|i| i as f32).collect();
        publish_pending_frames(&mut producer, &mut pending, 2);
        assert_eq!(consumer.slots(), 6);
        assert_eq!(pending.len(), 4);
        assert_eq!(consumer.pop().unwrap(), 0.0); // Leave one free slot deliberately.
        publish_pending_frames(&mut producer, &mut pending, 2);
        assert_eq!(consumer.slots(), 5, "one free sample cannot publish half a frame");
        assert_eq!(consumer.pop().unwrap(), 1.0);
        publish_pending_frames(&mut producer, &mut pending, 2);
        let mut read = Vec::new();
        while let Ok(v) = consumer.pop() { read.push(v); }
        assert_eq!(read, vec![2., 3., 4., 5., 6., 7.]);
        publish_pending_frames(&mut producer, &mut pending, 2);
        assert_eq!(consumer.pop().unwrap(), 8.0);
        assert_eq!(consumer.pop().unwrap(), 9.0);
        assert!(pending.is_empty());
    }

    #[test]
    fn starvation_recovery_non_resampled_packets_are_retained_when_ring_is_full() {
        let (mut producer, mut consumer) = rtrb::RingBuffer::new(6);
        let mut pending = VecDeque::new();
        let skipped = skip_encoder_delay((0..12).map(|i| i as f32).collect(), 4, 0, &mut pending);
        assert_eq!(skipped, 4);
        assert_eq!(pending.len(), 8);
        publish_pending_frames(&mut producer, &mut pending, 2);
        assert_eq!(pending.len(), 2, "full ring must not discard the end of a packet");
        let mut read = Vec::new();
        while let Ok(v) = consumer.pop() { read.push(v); }
        publish_pending_frames(&mut producer, &mut pending, 2);
        while let Ok(v) = consumer.pop() { read.push(v); }
        assert_eq!(read, (4..12).map(|i| i as f32).collect::<Vec<_>>());
    }

    #[test]
    fn starvation_recovery_empty_read_does_not_arm_refill() {
        let (_producer, mut source) = controlled_pcm_source(24_000);
        assert_eq!(source.read_samples(&mut []).unwrap(), 0);
        assert!(!source.rebuffering);
    }

    #[test]
    fn starvation_recovery_incomplete_eof_is_an_error_not_endless_buffering() {
        let (mut producer, mut source) = controlled_pcm_source(24_000);
        producer.push(0.25).unwrap();
        source.shared.is_eof.store(true, Ordering::Release);
        assert!(source.read_samples(&mut [0.0; 2]).is_err());
    }

    #[test]
    fn starvation_recovery_preserves_incomplete_stereo_frames() {
        let (mut producer, mut source) = controlled_pcm_source(24_000);
        producer.push(0.25).unwrap(); // CPU preemption between left/right publications.
        let mut out = [9.0; 2];
        assert_eq!(source.read_samples(&mut out).unwrap(), 0,
            "never consume half a stereo frame; otherwise channel alignment can persistently slip");
        assert_eq!(source.buffer_consumer.slots(), 1);
        source.shared.is_eof.store(true, Ordering::Release);
        producer.push(-0.5).unwrap();
        assert_eq!(source.read_samples(&mut out).unwrap(), 2);
        assert_eq!(out, [0.25, -0.5]);
    }

    #[test]
    fn starvation_recovery_refills_before_consuming_trickle_pcm() {
        let (mut producer, mut source) = controlled_pcm_source(24_000);
        let mut out = [0.0; 1024];
        assert_eq!(source.read_samples(&mut out).unwrap(), 0); // Drain after a CPU stall.
        for i in 0..512 { producer.push(i as f32).unwrap(); }
        assert_eq!(source.read_samples(&mut out).unwrap(), 0,
            "underrun must re-prime, not consume each tiny refill and repeatedly stutter");
        assert_eq!(source.buffer_consumer.slots(), 512);
        for i in 512..12_000 { producer.push(i as f32).unwrap(); }
        assert_eq!(source.read_samples(&mut out).unwrap(), out.len());
        assert_eq!(out[0], 0.0);
        assert_eq!(out[1023], 1023.0);
        assert_eq!(source.shared.samples_read.load(Ordering::Relaxed), 1024);
        assert_eq!(source.read_samples(&mut out).unwrap(), out.len());
        assert_eq!(out[0], 1024.0, "refill must not skip, repeat, seek or reload PCM");
    }

    #[test]
    fn starvation_recovery_drains_short_eof_without_waiting_for_refill() {
        let (mut producer, mut source) = controlled_pcm_source(24_000);
        let mut out = [0.0; 1024];
        assert_eq!(source.read_samples(&mut out).unwrap(), 0);
        for i in 0..6 { producer.push(i as f32).unwrap(); }
        source.shared.is_eof.store(true, Ordering::Release);
        assert_eq!(source.read_samples(&mut out).unwrap(), 6);
        assert_eq!(&out[..6], &[0., 1., 2., 3., 4., 5.]);
        assert!(source.is_finished());
    }

    #[test]
    fn starvation_recovery_real_soxr_keeps_pcm_identical_after_decoder_stall() {
        // This unit test must run serially because the upstream SRC options are process globals.
        struct Options(u32, u8, u8, u8);
        impl Drop for Options {
            fn drop(&mut self) {
                READ_AHEAD_MS.store(self.0, Ordering::Relaxed);
                RESAMPLER_BACKEND.store(self.1, Ordering::Relaxed);
                RESAMPLER_QUALITY.store(self.2, Ordering::Relaxed);
                SOXR_PHASE.store(self.3, Ordering::Relaxed);
            }
        }
        let _options = Options(READ_AHEAD_MS.load(Ordering::Relaxed),
            RESAMPLER_BACKEND.load(Ordering::Relaxed), RESAMPLER_QUALITY.load(Ordering::Relaxed),
            SOXR_PHASE.load(Ordering::Relaxed));
        set_read_ahead_ms(500);
        RESAMPLER_BACKEND.store(BACKEND_SOXR, Ordering::Relaxed);
        RESAMPLER_QUALITY.store(QUALITY_MAXIMUM, Ordering::Relaxed);
        set_soxr_phase("minimum");
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("asymmetric-stereo.wav");
        let mut wav = hound::WavWriter::create(&path, hound::WavSpec {
            channels:2, sample_rate:44_100, bits_per_sample:16, sample_format:hound::SampleFormat::Int,
        }).unwrap();
        for i in 0..44_100 * 3 {
            let value = ((2.0 * std::f64::consts::PI * 997.0 * i as f64 / 44_100.0).sin() * 8000.0) as i16;
            wav.write_sample(value).unwrap(); wav.write_sample(-value).unwrap();
        }
        wav.finalize().unwrap();
        fn collect(path: &Path, stalled: bool) -> (Vec<f32>, usize) {
            let mut source = LocalAudioSource::new(path, 96_000).unwrap();
            let mut pcm = Vec::new();
            let mut block = [0.0f32; 1024];
            let mut starved_reads = 0;
            let start = std::time::Instant::now();
            while !source.is_ready() && start.elapsed() < Duration::from_secs(3) {
                thread::sleep(Duration::from_millis(2));
            }
            assert!(source.is_ready());
            let stall_after = 96_000 / 2; // quarter second of stereo output
            let mut injected = false;
            let mut held_until = None;
            while !source.is_finished() && start.elapsed() < Duration::from_secs(8) {
                if stalled && !injected && pcm.len() >= stall_after {
                    source.shared.decoder_test_hold.store(true, Ordering::Release);
                    held_until = Some(std::time::Instant::now() + Duration::from_millis(750));
                    injected = true;
                }
                if held_until.is_some_and(|until| std::time::Instant::now() >= until) {
                    source.shared.decoder_test_hold.store(false, Ordering::Release);
                    held_until = None;
                }
                let n = source.read_samples(&mut block).unwrap();
                assert_eq!(n % 2, 0, "channel alignment must never change");
                if injected && n == 0 { starved_reads += 1; }
                pcm.extend_from_slice(&block[..n]);
                thread::sleep(if stalled { Duration::from_millis(5) } else { Duration::from_millis(1) });
            }
            source.shared.decoder_test_hold.store(false, Ordering::Release);
            assert!(source.is_finished(), "the same decoder must reach EOF after recovery");
            (pcm, starved_reads)
        }
        let (reference, _) = collect(&path, false);
        let (recovered, starved_reads) = collect(&path, true);
        assert!(starved_reads > 0, "fault injection must produce a real PCM underrun");
        assert!(!reference.is_empty());
        assert_eq!(recovered.len(), reference.len(), "no samples skipped or repeated");
        assert_eq!(recovered, reference, "continuous SRC state must preserve exact PCM after recovery");
        assert!(recovered.chunks_exact(2).all(|frame| (frame[0] + frame[1]).abs() < 1.0e-6));
    }

    #[test]
    fn local_source_implements_audio_source() {
        // This test ensures the trait is implemented
        fn assert_audio_source<T: AudioSource>() {}
        assert_audio_source::<LocalAudioSource>();
    }

    #[test]
    fn probe_reports_lossless_depth_and_lossy_bitrate() {
        let flac = get_test_file("dark.flac");
        let mp3 = get_test_file("dark.mp3");
        if !flac.exists() || !mp3.exists() {
            return;
        }

        let f = probe_source_format(&flac).expect("probe flac");
        assert_eq!(f.format, "FLAC");
        assert!(f.lossless);
        assert!(f.bits_per_sample.is_some(), "FLAC must report bit depth");
        assert_eq!(f.channels, Some(2));

        let m = probe_source_format(&mp3).expect("probe mp3");
        assert_eq!(m.format, "MP3");
        assert!(!m.lossless);
        assert_eq!(m.bits_per_sample, None, "lossy codecs have no bit depth");
        let kbps = m.bitrate_kbps.expect("mp3 bitrate");
        assert!((32..=400).contains(&kbps), "implausible mp3 bitrate {kbps}");
    }

    #[cfg(feature = "r8brain")]
    #[test]
    fn r8brain_emits_exact_frame_count_and_preserves_sine() {
        let (src, dst, chunk) = (44_100u32, 96_000u32, 1024usize);
        let mut r8 = R8BrainChannels::new(src, dst, 2, chunk).expect("not exiting");
        let total_in = chunk * 20 + 300;
        let tone =
            |i: usize| (2.0 * std::f32::consts::PI * 1000.0 * i as f32 / src as f32).sin() * 0.5;

        let mut out: Vec<f32> = Vec::new();
        let mut pos = 0;
        while pos + chunk <= total_in {
            let block: Vec<f32> = (pos..pos + chunk).map(tone).collect();
            out.extend(&r8.process(&[block.clone(), block])[0]);
            pos += chunk;
        }
        let tail: Vec<f32> = (pos..total_in).map(tone).collect();
        out.extend(&r8.finish(&[tail.clone(), tail])[0]);

        let expected = (total_in as f64 * dst as f64 / src as f64).round() as usize;
        assert_eq!(out.len(), expected);

        let mid = &out[expected / 4..expected * 3 / 4];
        let peak = mid.iter().fold(0.0f32, |m, s| m.max(s.abs()));
        assert!((peak - 0.5).abs() < 0.01, "peak amplitude {peak}");
    }

    /// Helper to get test audio file paths
    fn get_test_file(filename: &str) -> PathBuf {
        let mut path = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
        path.pop(); // libraries
        path.pop(); // root
        path.push("applications/marketing/public/demo-audio");
        path.push(filename);
        path
    }

    #[test]
    fn test_mp3_format_loading() {
        let path = get_test_file("dark.mp3");
        if !path.exists() {
            println!("Skipping test - demo file not found: {:?}", path);
            return;
        }

        let source = LocalAudioSource::new(&path, 44100);
        assert!(
            source.is_ok(),
            "Failed to load MP3 file: {:?}",
            source.err()
        );

        let source = source.unwrap();
        assert_eq!(source.channels(), 2, "Expected stereo audio");
        assert!(source.sample_rate() > 0, "Sample rate should be positive");
        assert!(
            source.duration() > Duration::from_secs(0),
            "Duration should be positive"
        );
    }

    #[test]
    fn test_flac_format_loading() {
        let path = get_test_file("dark.flac");
        if !path.exists() {
            println!("Skipping test - demo file not found: {:?}", path);
            return;
        }

        let source = LocalAudioSource::new(&path, 44100);
        assert!(
            source.is_ok(),
            "Failed to load FLAC file: {:?}",
            source.err()
        );

        let source = source.unwrap();
        assert_eq!(source.channels(), 2, "Expected stereo audio");
        assert!(source.sample_rate() > 0, "Sample rate should be positive");
        assert!(
            source.duration() > Duration::from_secs(0),
            "Duration should be positive"
        );
    }

    #[test]
    fn test_format_consistency() {
        // Both MP3 and FLAC versions of the same track should have similar properties
        let mp3_path = get_test_file("dark.mp3");
        let flac_path = get_test_file("dark.flac");

        if !mp3_path.exists() || !flac_path.exists() {
            println!("Skipping test - demo files not found");
            return;
        }

        let mp3_source = LocalAudioSource::new(&mp3_path, 44100).expect("Failed to load MP3");
        let flac_source = LocalAudioSource::new(&flac_path, 44100).expect("Failed to load FLAC");

        // Both should have same channel count
        assert_eq!(mp3_source.channels(), flac_source.channels());

        // Sample rates should match target (44100)
        assert_eq!(mp3_source.sample_rate(), 44100);
        assert_eq!(flac_source.sample_rate(), 44100);
    }

    #[test]
    fn test_read_samples() {
        let path = get_test_file("dark.mp3");
        if !path.exists() {
            println!("Skipping test - demo file not found");
            return;
        }

        let mut source = LocalAudioSource::new(&path, 44100).expect("Failed to load MP3");
        let mut buffer = vec![0.0f32; 1024];

        // Wait for background decoder thread to fill buffer (max 1 second)
        let start = std::time::Instant::now();
        let mut samples_read = 0;
        while samples_read == 0 && start.elapsed() < Duration::from_secs(1) {
            std::thread::sleep(Duration::from_millis(10));
            let read = source.read_samples(&mut buffer);
            assert!(read.is_ok(), "Failed to read samples: {:?}", read.err());
            samples_read = read.unwrap();
        }

        assert!(samples_read > 0, "Should read at least some samples");
        assert!(
            samples_read <= buffer.len(),
            "Shouldn't read more than buffer size"
        );

        // Verify samples are in valid range [-1.0, 1.0]
        for (i, &sample) in buffer.iter().enumerate().take(samples_read) {
            assert!(
                (-1.0..=1.0).contains(&sample),
                "Sample {} at index {} is out of range [-1.0, 1.0]",
                sample,
                i
            );
        }
    }

    #[test]
    fn test_position_tracking() {
        let path = get_test_file("dark.mp3");
        if !path.exists() {
            println!("Skipping test - demo file not found");
            return;
        }

        let mut source = LocalAudioSource::new(&path, 44100).expect("Failed to load MP3");

        // Initial position should be 0
        assert_eq!(source.position(), Duration::from_secs(0));

        // Wait for background decoder to fill buffer and read samples (max 1 second)
        let mut buffer = vec![0.0f32; 4410]; // ~0.05 seconds at 44.1kHz stereo
        let start = std::time::Instant::now();
        let mut samples_read = 0;
        while samples_read == 0 && start.elapsed() < Duration::from_secs(1) {
            std::thread::sleep(Duration::from_millis(10));
            samples_read = source.read_samples(&mut buffer).unwrap_or(0);
        }

        assert!(samples_read > 0, "Should have read samples after waiting");

        // Position should have advanced
        assert!(
            source.position() > Duration::from_secs(0),
            "Position should advance after reading"
        );
        assert!(
            source.position() < source.duration(),
            "Position shouldn't exceed duration"
        );
    }

    #[test]
    fn test_sample_rate_conversion() {
        let path = get_test_file("dark.mp3");
        if !path.exists() {
            println!("Skipping test - demo file not found");
            return;
        }

        // Test different target sample rates
        let rates = vec![44100, 48000, 22050];

        for target_rate in rates {
            let source = LocalAudioSource::new(&path, target_rate)
                .expect("Failed to create source with target rate");

            // Verify output sample rate matches target
            assert_eq!(
                source.sample_rate(),
                target_rate,
                "Output sample rate should match target"
            );

            // Source rate might be different
            println!(
                "Source rate: {}, Target rate: {}, Needs resampling: {}",
                source.source_sample_rate(),
                source.sample_rate(),
                source.needs_resampling
            );
        }
    }

    #[test]
    fn test_playback_speed_with_resampling() {
        let path = get_test_file("dark.mp3");
        if !path.exists() {
            println!("Skipping test - demo file not found");
            return;
        }

        // Create sources with different target sample rates
        let mut source_44100 =
            LocalAudioSource::new(&path, 44100).expect("Failed to load at 44.1kHz");
        let mut source_48000 =
            LocalAudioSource::new(&path, 48000).expect("Failed to load at 48kHz");

        // Both should report the same duration (in seconds)
        let duration_44100 = source_44100.duration();
        let duration_48000 = source_48000.duration();

        assert!(
            (duration_44100.as_secs_f64() - duration_48000.as_secs_f64()).abs() < 0.1,
            "Duration should be consistent regardless of sample rate conversion (got {:.2}s vs {:.2}s)",
            duration_44100.as_secs_f64(),
            duration_48000.as_secs_f64()
        );

        // Read samples in chunks (background decoder is async)
        // We'll read ~0.5 second worth of samples in chunks
        let chunk_size = 4096;
        let target_samples_44100 = 44100; // 0.5 second stereo at 44.1kHz
        let target_samples_48000 = 48000; // 0.5 second stereo at 48kHz

        let mut total_read_44100 = 0;
        let mut total_read_48000 = 0;
        let mut buffer = vec![0.0f32; chunk_size];

        // Read from 44.1kHz source in chunks, waiting for data
        for _ in 0..100 {
            let read = source_44100.read_samples(&mut buffer).expect("Read failed");
            total_read_44100 += read;
            if total_read_44100 >= target_samples_44100 {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }

        // Read from 48kHz source in chunks, waiting for data
        for _ in 0..100 {
            let read = source_48000.read_samples(&mut buffer).expect("Read failed");
            total_read_48000 += read;
            if total_read_48000 >= target_samples_48000 {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }

        // Should have read enough samples
        assert!(
            total_read_44100 >= target_samples_44100,
            "Should read at least 0.5 second at 44.1kHz (got {} samples)",
            total_read_44100
        );
        assert!(
            total_read_48000 >= target_samples_48000,
            "Should read at least 0.5 second at 48kHz (got {} samples)",
            total_read_48000
        );

        // Position should have advanced
        let pos_44100 = source_44100.position().as_secs_f64();
        let pos_48000 = source_48000.position().as_secs_f64();

        assert!(
            pos_44100 > 0.4,
            "Position should be at least ~0.4s at 44.1kHz (got {:.2}s)",
            pos_44100
        );
        assert!(
            pos_48000 > 0.4,
            "Position should be at least ~0.4s at 48kHz (got {:.2}s)",
            pos_48000
        );
    }
}
