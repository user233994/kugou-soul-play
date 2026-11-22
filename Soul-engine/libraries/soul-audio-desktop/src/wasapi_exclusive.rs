//! WASAPI exclusive-mode output (Windows).
//!
//! cpal only opens WASAPI in shared mode, so exclusive playback drives `IAudioClient`
//! directly. All COM work happens on a dedicated render thread (MTA): the thread
//! negotiates a format, reports it back, then waits for the ring-buffer consumer
//! before starting the event- or timer-driven render loop.

#![allow(unsafe_code)]

use crossbeam_channel::{bounded, Receiver, Sender};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, OnceLock};
use std::thread::{JoinHandle, Thread};
use std::time::{Duration, Instant};
use windows::core::{HSTRING, PCWSTR};
use windows::Win32::Foundation::{CloseHandle, HANDLE, S_OK, WAIT_OBJECT_0, WAIT_TIMEOUT};
use windows::Win32::Media::Audio::{
    IAudioClient, IAudioRenderClient, IMMDevice, IMMDeviceEnumerator, MMDeviceEnumerator,
    AUDCLNT_BUFFERFLAGS_SILENT, AUDCLNT_E_BUFFER_ERROR, AUDCLNT_E_BUFFER_SIZE_NOT_ALIGNED,
    AUDCLNT_SHAREMODE_EXCLUSIVE,
    AUDCLNT_STREAMFLAGS_EVENTCALLBACK, WAVEFORMATEX, WAVEFORMATEXTENSIBLE, WAVEFORMATEXTENSIBLE_0,
};
use windows::Win32::Media::KernelStreaming::{KSDATAFORMAT_SUBTYPE_PCM, WAVE_FORMAT_EXTENSIBLE};
use windows::Win32::Media::Multimedia::KSDATAFORMAT_SUBTYPE_IEEE_FLOAT;
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CoUninitialize, CLSCTX_ALL, COINIT_MULTITHREADED,
};
use windows::Win32::System::Threading::{CreateEventW, WaitForSingleObject};

/// Sample encoding written to the endpoint buffer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SampleEncoding {
    Int16,
    Int24Packed,
    Int24In32,
    Int32,
    Float32,
}

impl SampleEncoding {
    pub fn container_bits(self) -> u16 {
        match self {
            Self::Int16 => 16,
            Self::Int24Packed => 24,
            Self::Int24In32 | Self::Int32 | Self::Float32 => 32,
        }
    }

    pub fn valid_bits(self) -> u16 {
        match self {
            Self::Int16 => 16,
            Self::Int24Packed | Self::Int24In32 => 24,
            Self::Int32 | Self::Float32 => 32,
        }
    }

    pub fn is_float(self) -> bool {
        self == Self::Float32
    }

    fn bytes(self) -> usize {
        self.container_bits() as usize / 8
    }
}

/// Format the endpoint was actually opened with.
#[derive(Debug, Clone, Copy)]
pub struct ExclusiveFormat {
    pub sample_rate: u32,
    pub channels: u16,
    pub encoding: SampleEncoding,
    pub buffer_frames: u32,
}

/// What to try when opening the endpoint.
#[derive(Debug, Clone)]
pub struct ExclusiveRequest {
    /// WASAPI endpoint id (as returned by `IMMDevice::GetId`)
    pub device_id: String,
    /// Sample rates to try, in order of preference
    pub rates: Vec<u32>,
    /// Encoding to try first (others are tried afterwards, highest resolution first)
    pub preferred_encoding: Option<SampleEncoding>,
    /// Requested period in frames (used when `period_ms` is not set)
    pub period_frames: Option<u32>,
    /// Requested device buffer in milliseconds; clamped to what the endpoint supports
    pub period_ms: Option<u32>,
}

type StartPayload = (rtrb::Consumer<f32>, Arc<OnceLock<Thread>>);

/// Read-only counters shared with the control thread. No logging, locks or allocations
/// are performed in the render callback while collecting these diagnostics.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RenderRecoveryDiagnostics {
    pub rendered_periods: u64,
    pub underruns: u64,
    pub refills: u64,
    pub late_periods: u64,
    pub buffer_errors: u64,
    pub wait_timeouts: u64,
    pub incomplete_frames_avoided: u64,
    pub queued_samples: usize,
}

#[derive(Default)]
struct RenderCounters {
    rendered_periods: AtomicU64,
    underruns: AtomicU64,
    refills: AtomicU64,
    late_periods: AtomicU64,
    buffer_errors: AtomicU64,
    wait_timeouts: AtomicU64,
    incomplete_frames_avoided: AtomicU64,
    queued_samples: AtomicUsize,
}
impl RenderCounters {
    fn snapshot(&self) -> RenderRecoveryDiagnostics {
        RenderRecoveryDiagnostics {
            rendered_periods: self.rendered_periods.load(Ordering::Relaxed),
            underruns: self.underruns.load(Ordering::Relaxed),
            refills: self.refills.load(Ordering::Relaxed),
            late_periods: self.late_periods.load(Ordering::Relaxed),
            buffer_errors: self.buffer_errors.load(Ordering::Relaxed),
            wait_timeouts: self.wait_timeouts.load(Ordering::Relaxed),
            incomplete_frames_avoided: self.incomplete_frames_avoided.load(Ordering::Relaxed),
            queued_samples: self.queued_samples.load(Ordering::Relaxed),
        }
    }
}

/// After an output underrun, retain new PCM until an existing two-period safety
/// margin is available. This does not enlarge the ring, seek, reload, reset SRC,
/// or release the user's exclusive endpoint.
struct RenderRefill {
    waiting: bool,
    target: usize,
}
impl RenderRefill {
    fn new(period_samples: usize, capacity: usize) -> Self {
        Self { waiting: false, target: period_samples.saturating_mul(2).min(capacity) }
    }
    fn render(&mut self, ring: &mut rtrb::Consumer<f32>, out: &mut [f32], channels: usize,
        counters: &RenderCounters) {
        let available = ring.slots();
        counters.queued_samples.store(available, Ordering::Relaxed);
        if self.waiting {
            if available < self.target && !ring.is_abandoned() {
                out.fill(0.0);
                return;
            }
            self.waiting = false;
            counters.refills.fetch_add(1, Ordering::Relaxed);
        }
        if available % channels.max(1) != 0 {
            counters.incomplete_frames_avoided.fetch_add(1, Ordering::Relaxed);
        }
        let read = fill_from_ring_channels(ring, out, channels);
        counters.queued_samples.store(ring.slots(), Ordering::Relaxed);
        if read < out.len() {
            self.waiting = true;
            counters.underruns.fetch_add(1, Ordering::Relaxed);
        }
    }
}


/// Handle to an exclusive-mode render stream. Dropping it stops playback and
/// releases the device.
pub struct ExclusiveStream {
    format: ExclusiveFormat,
    counters: Arc<RenderCounters>,
    shutdown: Arc<AtomicBool>,
    start_tx: Option<Sender<StartPayload>>,
    thread: Option<JoinHandle<()>>,
}

impl ExclusiveStream {
    /// Open the endpoint in exclusive mode and negotiate a format.
    /// The render loop does not run until [`ExclusiveStream::start`] is called.
    pub fn open(
        request: ExclusiveRequest,
        on_error: Box<dyn Fn(String) + Send>,
    ) -> Result<Self, String> {
        Self::open_with_policy(request, on_error, false)
    }

    /// Automatic selection: prefer the highest valid bit depth at each candidate rate.
    /// Legacy/manual callers keep the existing encoding preference order via `open`.
    pub fn open_auto(request: ExclusiveRequest, on_error: Box<dyn Fn(String) + Send>) -> Result<Self, String> {
        Self::open_with_policy(request, on_error, true)
    }

    fn open_with_policy(request: ExclusiveRequest, on_error: Box<dyn Fn(String) + Send>, highest_precision: bool) -> Result<Self, String> {
        let (info_tx, info_rx) = bounded::<Result<ExclusiveFormat, String>>(1);
        let (start_tx, start_rx) = bounded::<StartPayload>(1);
        let shutdown = Arc::new(AtomicBool::new(false));
        let shutdown_thread = Arc::clone(&shutdown);
        let counters = Arc::new(RenderCounters::default());
        let thread_counters = Arc::clone(&counters);

        let thread = std::thread::Builder::new()
            .name("soul-wasapi-exclusive".to_string())
            .spawn(move || {
                render_thread_main(&request, &info_tx, &start_rx, &shutdown_thread, &*on_error,
                    highest_precision, &thread_counters);
            })
            .map_err(|e| format!("failed to spawn WASAPI render thread: {e}"))?;

        let format = match info_rx.recv_timeout(Duration::from_secs(5)) {
            Ok(Ok(format)) => format,
            Ok(Err(e)) => {
                let _ = thread.join();
                return Err(e);
            }
            Err(_) => {
                shutdown.store(true, Ordering::Relaxed);
                drop(start_tx);
                let _ = thread.join();
                return Err("timed out opening WASAPI exclusive stream".to_string());
            }
        };

        Ok(Self {
            format,
            counters,
            shutdown,
            start_tx: Some(start_tx),
            thread: Some(thread),
        })
    }

    pub fn format(&self) -> ExclusiveFormat {
        self.format
    }

    pub fn recovery_diagnostics(&self) -> RenderRecoveryDiagnostics {
        self.counters.snapshot()
    }


    /// Hand the ring consumer to the render thread and start the device.
    pub fn start(
        &mut self,
        ring: rtrb::Consumer<f32>,
        proc_thread: Arc<OnceLock<Thread>>,
    ) -> Result<(), String> {
        let tx = self
            .start_tx
            .take()
            .ok_or_else(|| "WASAPI exclusive stream already started".to_string())?;
        tx.send((ring, proc_thread))
            .map_err(|_| "WASAPI render thread exited before start".to_string())
    }
}

impl Drop for ExclusiveStream {
    fn drop(&mut self) {
        self.shutdown.store(true, Ordering::Relaxed);
        self.start_tx.take();
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

struct Session {
    client: IAudioClient,
    render: IAudioRenderClient,
    event: Option<HANDLE>,
    period_hns: i64,
    format: ExclusiveFormat,
}

impl Drop for Session {
    fn drop(&mut self) {
        if let Some(event) = self.event {
            unsafe { let _ = CloseHandle(event); }
        }
    }
}

fn render_thread_main(
    request: &ExclusiveRequest,
    info_tx: &Sender<Result<ExclusiveFormat, String>>,
    start_rx: &Receiver<StartPayload>,
    shutdown: &AtomicBool,
    on_error: &dyn Fn(String),
    highest_precision: bool,
    counters: &RenderCounters,
) {
    let com_initialized = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }.is_ok();

    // Scoped so every COM object is released before CoUninitialize.
    {
        match open_session(request, highest_precision) {
            Ok(session) => {
                let _ = info_tx.send(Ok(session.format));
                if let Ok((ring, proc_thread)) = start_rx.recv() {
                    if let Err(e) = run_session(&session, ring, &proc_thread, shutdown, counters) {
                        tracing::error!("[WASAPI-Excl] Render loop stopped: {}", e);
                        on_error(e);
                    }
                }
            }
            Err(e) => {
                let _ = info_tx.send(Err(e));
            }
        }
    }

    if com_initialized {
        unsafe { CoUninitialize() };
    }
}

fn frames_to_hns(frames: u32, rate: u32) -> i64 {
    (10_000_000.0 * f64::from(frames) / f64::from(rate)).round() as i64
}

// Large endpoint capacity is not a suitable event-driven transfer period on some
// USB drivers: Initialize can succeed while the clock and events never advance.
const MAX_EVENT_PERIOD_HNS: i64 = 2_000_000;
const MAX_TIMER_BUFFER_HNS: i64 = 5_000_000;

#[derive(Clone, Copy, PartialEq, Eq)]
struct ExclusiveTiming {
    buffer_hns: i64,
    period_hns: i64,
    event_driven: bool,
}

fn exclusive_timing(requested_hns: i64, default_period: i64, min_period: i64) -> ExclusiveTiming {
    let requested_hns = requested_hns.max(min_period);
    if requested_hns > MAX_EVENT_PERIOD_HNS {
        ExclusiveTiming {
            buffer_hns: requested_hns.min(MAX_TIMER_BUFFER_HNS.max(min_period)),
            period_hns: default_period.max(min_period),
            event_driven: false,
        }
    } else {
        ExclusiveTiming { buffer_hns: requested_hns, period_hns: requested_hns, event_driven: true }
    }
}

fn requested_period_hns(request: &ExclusiveRequest, rate: u32) -> Option<i64> {
    request
        .period_ms
        .map(|ms| i64::from(ms) * 10_000)
        .or_else(|| request.period_frames.map(|f| frames_to_hns(f, rate)))
}

/// Initialize a fresh exclusive client, re-creating it once with the aligned
/// buffer if the driver reports AUDCLNT_E_BUFFER_SIZE_NOT_ALIGNED.
fn initialize_exclusive(
    device: &IMMDevice,
    wfx: &WAVEFORMATEXTENSIBLE,
    timing: ExclusiveTiming,
    rate: u32,
) -> windows::core::Result<IAudioClient> {
    let init = |client: &IAudioClient, buffer_hns: i64| unsafe {
        client.Initialize(
            AUDCLNT_SHAREMODE_EXCLUSIVE,
            if timing.event_driven { AUDCLNT_STREAMFLAGS_EVENTCALLBACK } else { 0 },
            buffer_hns,
            if timing.event_driven { buffer_hns } else { timing.period_hns },
            format_ptr(wfx),
            None,
        )
    };

    let client: IAudioClient = unsafe { device.Activate(CLSCTX_ALL, None) }?;
    match init(&client, timing.buffer_hns) {
        Ok(()) => Ok(client),
        Err(e) if e.code() == AUDCLNT_E_BUFFER_SIZE_NOT_ALIGNED => {
            let aligned_frames = unsafe { client.GetBufferSize() }?;
            drop(client);
            let client: IAudioClient = unsafe { device.Activate(CLSCTX_ALL, None) }?;
            init(&client, frames_to_hns(aligned_frames, rate))?;
            Ok(client)
        }
        Err(e) => Err(e),
    }
}

fn make_format(rate: u32, channels: u16, encoding: SampleEncoding) -> WAVEFORMATEXTENSIBLE {
    let block_align = channels * encoding.container_bits() / 8;
    WAVEFORMATEXTENSIBLE {
        Format: WAVEFORMATEX {
            wFormatTag: WAVE_FORMAT_EXTENSIBLE as u16,
            nChannels: channels,
            nSamplesPerSec: rate,
            nAvgBytesPerSec: rate * u32::from(block_align),
            nBlockAlign: block_align,
            wBitsPerSample: encoding.container_bits(),
            cbSize: (std::mem::size_of::<WAVEFORMATEXTENSIBLE>()
                - std::mem::size_of::<WAVEFORMATEX>()) as u16,
        },
        Samples: WAVEFORMATEXTENSIBLE_0 {
            wValidBitsPerSample: encoding.valid_bits(),
        },
        dwChannelMask: if channels == 1 { 0x4 } else { 0x3 },
        SubFormat: if encoding.is_float() {
            KSDATAFORMAT_SUBTYPE_IEEE_FLOAT
        } else {
            KSDATAFORMAT_SUBTYPE_PCM
        },
    }
}

fn format_ptr(format: &WAVEFORMATEXTENSIBLE) -> *const WAVEFORMATEX {
    std::ptr::from_ref(format).cast()
}

fn encoding_candidates(preferred: Option<SampleEncoding>) -> Vec<SampleEncoding> {
    let mut list: Vec<SampleEncoding> = preferred.into_iter().collect();
    for enc in [
        SampleEncoding::Int32,
        SampleEncoding::Int24In32,
        SampleEncoding::Int24Packed,
        SampleEncoding::Int16,
        SampleEncoding::Float32,
    ] {
        if !list.contains(&enc) {
            list.push(enc);
        }
    }
    list
}

/// WASAPI cannot enumerate all exclusive formats. Probe the common PCM tiers plus
/// source, mix and driver-advertised range endpoints; only exact S_OK pairs qualify.
/// No shared-mode format list is treated as an exclusive-mode capability guarantee.
pub fn automatic_rate_candidates(source: Option<u32>, advertised: impl IntoIterator<Item=u32>) -> Vec<u32> {
    let mut rates: Vec<u32> = crate::device::STANDARD_SAMPLE_RATES.iter().copied()
        .chain([8000, 11025, 12000, 16000, 22050, 24000, 32000, 64000, 128000, 256000])
        .chain(advertised).filter(|r| *r > 0).collect();
    rates.sort_unstable_by(|a,b| b.cmp(a)); rates.dedup();
    if let Some(source) = source.filter(|r| *r > 0) {
        rates.retain(|r| *r != source); rates.insert(0, source);
    }
    rates
}

fn automatic_encodings() -> Vec<SampleEncoding> {
    // Int24In32 is 24 VALID bits, never a 32-bit output just because the container is 32.
    // Float32 is explicitly reported as float; it is not claimed to have 32 integer bits.
    vec![SampleEncoding::Int32, SampleEncoding::Float32, SampleEncoding::Int24In32,
         SampleEncoding::Int24Packed, SampleEncoding::Int16]
}

fn select_supported_format(rates: &[u32], encodings: &[SampleEncoding], mut supported: impl FnMut(u32,SampleEncoding)->bool) -> Option<(u32,SampleEncoding)> {
    for &rate in rates { for &encoding in encodings { if supported(rate,encoding) { return Some((rate,encoding)); } } }
    None
}

fn activate(device: &IMMDevice) -> Result<IAudioClient, String> {
    unsafe { device.Activate::<IAudioClient>(CLSCTX_ALL, None) }
        .map_err(|e| format!("IMMDevice::Activate failed: {e}"))
}

fn open_session(request: &ExclusiveRequest, highest_precision: bool) -> Result<Session, String> {
    const CHANNELS: u16 = 2;

    let enumerator: IMMDeviceEnumerator =
        unsafe { CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL) }
            .map_err(|e| format!("failed to create device enumerator: {e}"))?;
    let device = unsafe { enumerator.GetDevice(&HSTRING::from(request.device_id.as_str())) }
        .map_err(|e| format!("endpoint not found: {e}"))?;
    let client = activate(&device)?;

    let encodings = if highest_precision { automatic_encodings() } else { encoding_candidates(request.preferred_encoding) };
    let chosen = select_supported_format(&request.rates, &encodings, |rate, encoding| {
        let wfx = make_format(rate, CHANNELS, encoding);
        (unsafe { client.IsFormatSupported(AUDCLNT_SHAREMODE_EXCLUSIVE, format_ptr(&wfx), None) }) == S_OK
    }).map(|(rate,encoding)| (rate,encoding,make_format(rate,CHANNELS,encoding)));
    let (rate, encoding, wfx) = chosen.ok_or_else(|| {
        format!(
            "device rejected every exclusive format (rates tried: {:?})",
            request.rates
        )
    })?;

    let mut default_period = 0i64;
    let mut min_period = 0i64;
    unsafe { client.GetDevicePeriod(Some(&raw mut default_period), Some(&raw mut min_period)) }
        .map_err(|e| format!("GetDevicePeriod failed: {e}"))?;
    drop(client);
    let requested_hns = requested_period_hns(request, rate).unwrap_or(default_period);
    let timing = exclusive_timing(requested_hns, default_period, min_period);
    let default_timing = exclusive_timing(default_period, default_period, min_period);
    if timing.buffer_hns < requested_hns {
        tracing::warn!(
            "[WASAPI-Excl] Requested buffer {:.1} ms limited to {:.1} ms for timer-driven exclusive output",
            requested_hns as f64 / 10_000.0, timing.buffer_hns as f64 / 10_000.0
        );
    }
    let (client, timing) = match initialize_exclusive(&device, &wfx, timing, rate) {
        Ok(client) => (client, timing),
        Err(e) if timing != default_timing => {
            tracing::warn!(
                "[WASAPI-Excl] Buffer of {:.1} ms rejected ({}), using device default {:.1} ms",
                timing.buffer_hns as f64 / 10_000.0,
                e,
                default_timing.buffer_hns as f64 / 10_000.0
            );
            (initialize_exclusive(&device, &wfx, default_timing, rate)
                .map_err(|e| format!("IAudioClient::Initialize failed: {e}"))?, default_timing)
        }
        Err(e) => return Err(format!("IAudioClient::Initialize failed: {e}")),
    };

    let event = if timing.event_driven {
        Some(unsafe { CreateEventW(None, false, false, PCWSTR::null()) }
            .map_err(|e| format!("CreateEvent failed: {e}"))?)
    } else { None };
    let configure_event = event.map_or(Ok(()), |event| unsafe { client.SetEventHandle(event) });
    let buffer_frames = match configure_event.and_then(|()| unsafe { client.GetBufferSize() }) {
        Ok(frames) => frames,
        Err(e) => {
            if let Some(event) = event { unsafe { let _ = CloseHandle(event); } }
            return Err(format!("failed to configure event/buffer: {e}"));
        }
    };
    let render: IAudioRenderClient = match unsafe { client.GetService() } {
        Ok(r) => r,
        Err(e) => {
            if let Some(event) = event { unsafe { let _ = CloseHandle(event); } }
            return Err(format!("GetService(IAudioRenderClient) failed: {e}"));
        }
    };

    tracing::info!(
        "[WASAPI-Excl] Opened endpoint: {} Hz, {} ch, {}-bit{} ({} valid), buffer {} frames, {}-driven",
        rate,
        CHANNELS,
        encoding.container_bits(),
        if encoding.is_float() { " float" } else { "" },
        encoding.valid_bits(),
        buffer_frames,
        if timing.event_driven { "event" } else { "timer" }
    );

    Ok(Session {
        client,
        render,
        event,
        period_hns: timing.period_hns,
        format: ExclusiveFormat {
            sample_rate: rate,
            channels: CHANNELS,
            encoding,
            buffer_frames,
        },
    })
}

fn run_session(
    session: &Session,
    mut ring: rtrb::Consumer<f32>,
    proc_thread: &OnceLock<Thread>,
    shutdown: &AtomicBool,
    counters: &RenderCounters,
) -> Result<(), String> {
    let frames = session.format.buffer_frames;
    let samples = frames as usize * session.format.channels as usize;
    let encoding = session.format.encoding;
    let mut scratch = vec![0.0f32; samples];
    let mut refill = RenderRefill::new(samples, ring.buffer().capacity());
    let period = if session.event.is_some() {
        Duration::from_secs_f64(f64::from(frames) / f64::from(session.format.sample_rate))
    } else {
        Duration::from_nanos(session.period_hns.max(1) as u64 * 100)
    };
    let poll_interval = (period / 2).clamp(Duration::from_millis(1), Duration::from_millis(20));
    // Event waits must outlast one complete endpoint period.
    let wait_ms =
        (u64::from(frames) * 2000 / u64::from(session.format.sample_rate)).max(500) as u32;

    unsafe {
        let ptr = session
            .render
            .GetBuffer(frames)
            .map_err(|e| format!("initial GetBuffer failed: {e}"))?;
        std::ptr::write_bytes(ptr, 0, samples * encoding.bytes());
        session
            .render
            .ReleaseBuffer(frames, AUDCLNT_BUFFERFLAGS_SILENT.0 as u32)
            .map_err(|e| format!("initial ReleaseBuffer failed: {e}"))?;
    }

    let priority_frames = (period.as_secs_f64() * f64::from(session.format.sample_rate)).round() as u32;
    let _rt = RenderPriorityGuard(audio_thread_priority::promote_current_thread_to_real_time(
        priority_frames.max(1),
        session.format.sample_rate,
    )
    .map_err(|e| tracing::warn!("[WASAPI-Excl] RT priority promotion failed: {:?}", e))
    .ok());

    unsafe { session.client.Start() }.map_err(|e| format!("IAudioClient::Start failed: {e}"))?;

    let mut consecutive_timeouts = 0u32;
    let mut transient_buffer_errors = 0u32;
    let mut previous_event = Instant::now();
    let result = loop {
        if shutdown.load(Ordering::Relaxed) {
            break Ok(());
        }
        let wait = if let Some(event) = session.event {
            unsafe { WaitForSingleObject(event, wait_ms) }
        } else {
            std::thread::sleep(poll_interval);
            WAIT_OBJECT_0
        };
        if wait != WAIT_OBJECT_0 {
            if wait != WAIT_TIMEOUT {
                break Err(format!("endpoint event wait failed: {}", wait.0));
            }
            counters.wait_timeouts.fetch_add(1, Ordering::Relaxed);
            consecutive_timeouts += 1;
            if consecutive_timeouts >= 4 {
                break Err("endpoint stopped signalling (device removed?)".to_string());
            }
            if let Some(t) = proc_thread.get() { t.unpark(); }
            continue;
        }
        consecutive_timeouts = 0;
        let now = Instant::now();
        if now.duration_since(previous_event) > period * 2 {
            counters.late_periods.fetch_add(1, Ordering::Relaxed);
        }
        previous_event = now;

        // Timer-driven exclusive output has a large capacity but small transfers.
        // Never request more than the space the endpoint has actually consumed.
        let writable_frames = if session.event.is_some() { frames } else {
            match unsafe { session.client.GetCurrentPadding() } {
                Ok(padding) => frames.saturating_sub(padding),
                Err(e) => break Err(format!("GetCurrentPadding failed: {e}")),
            }
        };
        if writable_frames == 0 { continue; }
        let writable_samples = writable_frames as usize * usize::from(session.format.channels);
        let ptr = match unsafe { session.render.GetBuffer(writable_frames) } {
            Ok(p) => { transient_buffer_errors = 0; p },
            Err(e) if e.code() == AUDCLNT_E_BUFFER_ERROR => {
                // A late exclusive packet can temporarily have no writable buffer.
                // Do NOT consume PCM or reset the decoder: retry on the next pass.
                counters.buffer_errors.fetch_add(1, Ordering::Relaxed);
                transient_buffer_errors += 1;
                if transient_buffer_errors >= 4 {
                    break Err(format!("GetBuffer failed after 4 transient buffer errors: {e}"));
                }
                if let Some(t) = proc_thread.get() { t.unpark(); }
                continue;
            }
            Err(e) => break Err(format!("GetBuffer failed: {e}")),
        };
        let pcm = &mut scratch[..writable_samples];
        refill.render(&mut ring, pcm, usize::from(session.format.channels), counters);
        unsafe {
            let out = std::slice::from_raw_parts_mut(ptr, writable_samples * encoding.bytes());
            encode(pcm, encoding, out);
        }
        if let Err(e) = unsafe { session.render.ReleaseBuffer(writable_frames, 0) } {
            break Err(format!("ReleaseBuffer failed: {e}"));
        }
        counters.rendered_periods.fetch_add(1, Ordering::Relaxed);
        if let Some(t) = proc_thread.get() {
            t.unpark();
        }
    };

    unsafe {
        let _ = session.client.Stop();
    }
    result
}

// All production callers pass the actual channel count. The test wrapper defaults
// to stereo, which is the currently negotiated WASAPI PCM layout.
#[cfg(test)]
fn fill_from_ring(ring: &mut rtrb::Consumer<f32>, out: &mut [f32]) {
    fill_from_ring_channels(ring, out, 2);
}

fn fill_from_ring_channels(ring: &mut rtrb::Consumer<f32>, out: &mut [f32], channels: usize) -> usize {
    let channels = channels.max(1);
    let to_read = out.len().min(ring.slots()) / channels * channels;
    if to_read > 0 {
        if let Ok(chunk) = ring.read_chunk(to_read) {
            let (a, b) = chunk.as_slices();
            out[..a.len()].copy_from_slice(a);
            out[a.len()..a.len() + b.len()].copy_from_slice(b);
            chunk.commit_all();
        }
    }
    out[to_read..].fill(0.0);
    to_read
}

struct RenderPriorityGuard(Option<audio_thread_priority::RtPriorityHandle>);
impl Drop for RenderPriorityGuard {
    fn drop(&mut self) {
        if let Some(handle) = self.0.take() {
            let _ = audio_thread_priority::demote_current_thread_from_real_time(handle);
        }
    }
}

/// Convert f32 samples in [-1, 1] to the endpoint's little-endian encoding.
fn encode(input: &[f32], encoding: SampleEncoding, out: &mut [u8]) {
    let bytes = encoding.bytes();
    for (sample, dst) in input.iter().zip(out.chunks_exact_mut(bytes)) {
        let s = f64::from(sample.clamp(-1.0, 1.0));
        match encoding {
            SampleEncoding::Float32 => dst.copy_from_slice(&(s as f32).to_le_bytes()),
            SampleEncoding::Int16 => {
                let v = (s * 32767.0).round() as i16;
                dst.copy_from_slice(&v.to_le_bytes());
            }
            SampleEncoding::Int24Packed => {
                let v = (s * 8_388_607.0).round() as i32;
                dst.copy_from_slice(&v.to_le_bytes()[..3]);
            }
            SampleEncoding::Int24In32 => {
                let v = ((s * 8_388_607.0).round() as i32) << 8;
                dst.copy_from_slice(&v.to_le_bytes());
            }
            SampleEncoding::Int32 => {
                let v = (s * 2_147_483_647.0).round() as i32;
                dst.copy_from_slice(&v.to_le_bytes());
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn starvation_recovery_render_never_consumes_half_a_frame() {
        let (mut producer, mut consumer) = rtrb::RingBuffer::new(8);
        producer.push(0.25).unwrap();
        let mut out = [9.0; 4];
        fill_from_ring(&mut consumer, &mut out);
        assert_eq!(consumer.slots(), 1,
            "the endpoint must retain an incomplete stereo frame, not shift every following frame");
        assert_eq!(out, [0.0; 4]);
        producer.push(-0.5).unwrap();
        fill_from_ring(&mut consumer, &mut out);
        assert_eq!(&out[..2], &[0.25, -0.5]);
    }

    #[test]
    fn starvation_recovery_render_refills_without_consuming_trickle_or_restarting() {
        let (mut producer, mut consumer) = rtrb::RingBuffer::new(12);
        let mut refill = RenderRefill::new(4, 12);
        let counters = RenderCounters::default();
        let mut out = [0.0; 4];
        refill.render(&mut consumer, &mut out, 2, &counters);
        assert_eq!(counters.snapshot().underruns, 1);
        for v in [0.1, -0.1, 0.2, -0.2] { producer.push(v).unwrap(); }
        refill.render(&mut consumer, &mut out, 2, &counters);
        assert_eq!(consumer.slots(), 4, "retain first period to build the existing safety margin");
        assert_eq!(out, [0.0; 4]);
        for v in [0.3, -0.3, 0.4, -0.4] { producer.push(v).unwrap(); }
        refill.render(&mut consumer, &mut out, 2, &counters);
        assert_eq!(out, [0.1, -0.1, 0.2, -0.2]);
        refill.render(&mut consumer, &mut out, 2, &counters);
        assert_eq!(out, [0.3, -0.3, 0.4, -0.4]);
        assert_eq!(counters.snapshot().refills, 1);
        assert_eq!(counters.snapshot().underruns, 1);
    }

    #[test]
    fn starvation_recovery_render_drains_abandoned_short_tail() {
        let (mut producer, mut consumer) = rtrb::RingBuffer::new(12);
        let counters = RenderCounters::default();
        let mut refill = RenderRefill::new(4, 12);
        let mut out = [0.0; 4];
        refill.render(&mut consumer, &mut out, 2, &counters);
        producer.push(0.2).unwrap();
        producer.push(-0.2).unwrap();
        drop(producer);
        refill.render(&mut consumer, &mut out, 2, &counters);
        assert_eq!(out, [0.2, -0.2, 0.0, 0.0]);
        assert_eq!(consumer.slots(), 0);
    }

    #[test]
    fn encode_int24_in_32_is_left_justified() {
        let mut out = [0u8; 8];
        encode(&[1.0, -1.0], SampleEncoding::Int24In32, &mut out);
        assert_eq!(
            i32::from_le_bytes(out[..4].try_into().unwrap()),
            8_388_607 << 8
        );
        assert_eq!(
            i32::from_le_bytes(out[4..].try_into().unwrap()),
            -8_388_607 << 8
        );
    }

    #[test]
    fn encode_packed_24_uses_three_bytes_and_clamps() {
        let mut out = [0u8; 6];
        encode(&[2.0, -0.5], SampleEncoding::Int24Packed, &mut out);
        assert_eq!(&out[..3], &8_388_607i32.to_le_bytes()[..3]);
        let neg = i32::from_le_bytes([out[3], out[4], out[5], 0xFF]);
        assert_eq!(neg, (-0.5f64 * 8_388_607.0).round() as i32);
    }

    #[test]
    fn preferred_encoding_is_tried_first_without_duplicates() {
        let list = encoding_candidates(Some(SampleEncoding::Int16));
        assert_eq!(list[0], SampleEncoding::Int16);
        assert_eq!(list.len(), 5);
        assert_eq!(encoding_candidates(None)[0], SampleEncoding::Int32);
    }

    #[test]
    fn period_conversion_rounds_to_100ns_units() {
        assert_eq!(frames_to_hns(480, 48_000), 100_000);
        assert_eq!(frames_to_hns(441, 44_100), 100_000);
    }

    #[test]
    fn requested_period_prefers_milliseconds_over_frames() {
        let mut request = ExclusiveRequest {
            device_id: String::new(),
            rates: vec![],
            preferred_encoding: None,
            period_frames: Some(4800),
            period_ms: Some(200),
        };
        assert_eq!(requested_period_hns(&request, 48_000), Some(2_000_000));
        request.period_ms = None;
        assert_eq!(requested_period_hns(&request, 48_000), Some(1_000_000));
        request.period_frames = None;
        assert_eq!(requested_period_hns(&request, 48_000), None);
    }

    #[test]
    fn small_buffers_preserve_event_driven_periods() {
        for ms in [3, 5, 10, 20, 50, 100, 200] {
            let timing = exclusive_timing(ms * 10_000, 100_000, 30_000);
            assert!(timing.event_driven);
            assert_eq!(timing.buffer_hns, ms * 10_000);
            assert_eq!(timing.period_hns, timing.buffer_hns);
        }
        assert_eq!(exclusive_timing(0, 100_000, 30_000).period_hns, 30_000);
    }

    #[test]
    fn large_buffers_are_capacity_not_a_single_transfer_period() {
        let timing = exclusive_timing(5_000_000, 100_000, 30_000);
        assert!(!timing.event_driven);
        assert_eq!(timing.buffer_hns, 5_000_000);
        assert_eq!(timing.period_hns, 100_000);
        let requested_second = exclusive_timing(10_000_000, 100_000, 30_000);
        assert!(!requested_second.event_driven);
        assert_eq!(requested_second.buffer_hns, 5_000_000);
        assert_eq!(requested_second.period_hns, 100_000);
        assert_eq!(exclusive_timing(5_000_000, 10_000, 30_000).period_hns, 30_000);
    }

    /// Opens the real default endpoint exclusively and renders ~1s of silence.
    /// Run manually: cargo test -p soul-audio-desktop --features wasapi-exclusive -- --ignored
    #[test]
    #[ignore = "requires a real audio device"]
    fn opens_default_device_exclusively() {
        use cpal::traits::{DeviceTrait, HostTrait};
        let device = cpal::default_host()
            .default_output_device()
            .expect("no default output device");
        let request = ExclusiveRequest {
            device_id: device.id().expect("device id").1,
            rates: vec![
                device
                    .default_output_config()
                    .expect("config")
                    .sample_rate(),
                48_000,
                44_100,
            ],
            preferred_encoding: None,
            period_frames: None,
            period_ms: Some(100),
        };
        let mut stream = ExclusiveStream::open(request, Box::new(|e| panic!("render error: {e}")))
            .expect("exclusive open failed");
        let fmt = stream.format();
        println!("exclusive format: {fmt:?}");
        let (_producer, consumer) = rtrb::RingBuffer::new(8192);
        stream
            .start(consumer, Arc::new(OnceLock::new()))
            .expect("start failed");
        std::thread::sleep(Duration::from_secs(1));
        drop(stream);
    }

    /// Probes which exclusive periods the default endpoint accepts.
    #[test]
    #[ignore = "requires a real audio device"]
    fn probe_exclusive_periods() {
        use cpal::traits::{DeviceTrait, HostTrait};
        let device = cpal::default_host()
            .default_output_device()
            .expect("no default output device");
        let id = device.id().expect("device id").1;
        let rate = device
            .default_output_config()
            .expect("config")
            .sample_rate();
        for ms in [3u32, 10, 100, 500, 1000] {
            let request = ExclusiveRequest {
                device_id: id.clone(),
                rates: vec![rate],
                preferred_encoding: None,
                period_frames: None,
                period_ms: Some(ms),
            };
            let failed = Arc::new(AtomicBool::new(false));
            let failed_cb = Arc::clone(&failed);
            match ExclusiveStream::open(
                request,
                Box::new(move |_| failed_cb.store(true, Ordering::Relaxed)),
            ) {
                Ok(mut s) => {
                    let f = s.format();
                    let (_producer, consumer) = rtrb::RingBuffer::new(
                        f.buffer_frames as usize * f.channels as usize + 8192,
                    );
                    s.start(consumer, Arc::new(OnceLock::new()))
                        .expect("start failed");
                    std::thread::sleep(Duration::from_millis(u64::from(ms) * 3 + 300));
                    drop(s);
                    println!(
                        "PROBE requested {ms} ms -> {} frames = {:.1} ms, render ok = {}",
                        f.buffer_frames,
                        f64::from(f.buffer_frames) * 1000.0 / f64::from(f.sample_rate),
                        !failed.load(Ordering::Relaxed)
                    );
                }
                Err(e) => println!("PROBE requested {ms} ms -> error: {e}"),
            }
        }
    }
}

#[cfg(test)]
mod automatic_format_policy_tests {
    use super::*;
    fn choose(source:u32,supported:&[(u32,SampleEncoding)])->Option<(u32,SampleEncoding)>{
        let rates=automatic_rate_candidates(Some(source),supported.iter().map(|x|x.0));
        select_supported_format(&rates,&automatic_encodings(),|rate,enc|supported.contains(&(rate,enc)))
    }
    #[test]
    fn exact_source_rate_wins_even_if_other_rate_has_more_bits(){
        assert_eq!(choose(44100,&[(44100,SampleEncoding::Int16),(192000,SampleEncoding::Int32)]),Some((44100,SampleEncoding::Int16)));
    }
    #[test]
    fn highest_depth_at_exact_rate_is_selected(){
        assert_eq!(choose(44100,&[(44100,SampleEncoding::Int16),(44100,SampleEncoding::Int24In32),(44100,SampleEncoding::Int32),(192000,SampleEncoding::Int32)]),Some((44100,SampleEncoding::Int32)));
    }
    #[test]
    fn fallback_uses_highest_rate_and_a_valid_depth_pair_not_cross_product(){
        assert_eq!(choose(50000,&[(96000,SampleEncoding::Int32),(192000,SampleEncoding::Int24In32),(192000,SampleEncoding::Int16)]),Some((192000,SampleEncoding::Int24In32)));
        assert_eq!(SampleEncoding::Int24In32.valid_bits(),24);
    }
    #[test]
    fn reported_nonstandard_tier_participates_in_highest_fallback(){
        assert_eq!(choose(50000,&[(192000,SampleEncoding::Int32),(250000,SampleEncoding::Int24Packed)]),Some((250000,SampleEncoding::Int24Packed)));
    }
    #[test]
    fn candidates_are_unique_source_first_then_descending(){
        let rates=automatic_rate_candidates(Some(44100),[48000,48000,384000,0,250000]);
        assert_eq!(rates[0],44100);assert!(rates[1..].windows(2).all(|w|w[0]>w[1]));assert!(!rates.contains(&0));
        assert_eq!(choose(44100,&[]),None);
    }
    #[test]
    fn float_output_is_explicit_and_legacy_preference_order_is_unchanged(){
        assert_eq!(choose(44100,&[(44100,SampleEncoding::Int16),(44100,SampleEncoding::Float32)]),Some((44100,SampleEncoding::Float32)));
        assert_eq!(encoding_candidates(None),vec![SampleEncoding::Int32,SampleEncoding::Int24In32,SampleEncoding::Int24Packed,SampleEncoding::Int16,SampleEncoding::Float32]);
        assert_eq!(encoding_candidates(Some(SampleEncoding::Int16))[0],SampleEncoding::Int16);
    }
}

#[cfg(test)]
mod automatic_format_hardware_probe {
    use super::*;
    use cpal::traits::{DeviceTrait,HostTrait};
    #[test]
    #[ignore = "Read-only capability probe of the explicitly selected Windows endpoint"]
    fn automatic_format_policy_hardware_capabilities() {
        let name=std::env::var("SOUL_TEST_DEVICE").expect("Select an endpoint explicitly");
        let device=cpal::default_host().output_devices().unwrap().find(|d|d.description().is_ok_and(|v|v.name()==name)).expect("Selected endpoint must exist");
        let id=device.id().unwrap().1;
        let mut advertised=vec![44100,50000,32000];
        for config in device.supported_output_configs().unwrap(){advertised.push(config.min_sample_rate());advertised.push(config.max_sample_rate());}
        let rates=automatic_rate_candidates(None,advertised);
        let initialized=unsafe{CoInitializeEx(None,COINIT_MULTITHREADED)}.is_ok();
        {
            let enumerator:IMMDeviceEnumerator=unsafe{CoCreateInstance(&MMDeviceEnumerator,None,CLSCTX_ALL)}.unwrap();
            let endpoint=unsafe{enumerator.GetDevice(&HSTRING::from(id))}.unwrap();let client=activate(&endpoint).unwrap();let mut count=0;
            for rate in rates {for enc in automatic_encodings(){
                let format=make_format(rate,2,enc);
                if unsafe{client.IsFormatSupported(AUDCLNT_SHAREMODE_EXCLUSIVE,format_ptr(&format),None)}==S_OK {
                    println!("CAP {rate} {:?} {} {} {}",enc,enc.valid_bits(),enc.container_bits(),enc.is_float());count+=1;
                }
            }}
            assert!(count>0,"Endpoint returned no supported exclusive PCM pairs");
        }
        if initialized{unsafe{CoUninitialize()}};
    }
}
