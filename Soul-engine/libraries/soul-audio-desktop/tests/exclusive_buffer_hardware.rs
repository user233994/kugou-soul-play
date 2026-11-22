//! Opt-in silent tests for large exclusive buffers on an explicitly released endpoint.
#![cfg(all(target_os = "windows", feature = "wasapi-exclusive"))]
#![allow(unsafe_code)]

use std::time::{Duration, Instant};
use windows::core::{HSTRING, PCWSTR};
use windows::Win32::Foundation::{CloseHandle, WAIT_OBJECT_0};
use windows::Win32::Media::Audio::{
    IAudioClient, IAudioClock, IAudioRenderClient, IMMDeviceEnumerator, MMDeviceEnumerator,
    AUDCLNT_BUFFERFLAGS_SILENT, AUDCLNT_SHAREMODE_EXCLUSIVE, AUDCLNT_STREAMFLAGS_EVENTCALLBACK,
    WAVEFORMATEX, WAVEFORMATEXTENSIBLE, WAVEFORMATEXTENSIBLE_0,
};
use windows::Win32::Media::KernelStreaming::{KSDATAFORMAT_SUBTYPE_PCM, WAVE_FORMAT_EXTENSIBLE};
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CoUninitialize, CLSCTX_ALL, COINIT_MULTITHREADED,
};
use windows::Win32::System::Threading::{CreateEventW, WaitForSingleObject};

#[test]
#[ignore = "Silent transport probe: requires SOUL_TEST_DEVICE for an explicitly released endpoint"]
fn probe_large_buffer_transport_modes() {
    let device = std::env::var("SOUL_TEST_DEVICE").expect("explicit endpoint ID required");
    assert!(device.starts_with("{0.0.0.00000000}."));
    let rate: u32 = std::env::var("SOUL_TEST_RATE")
        .unwrap_or_else(|_| "96000".into())
        .parse()
        .unwrap();
    let initialized = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }.is_ok();
    let result = std::panic::catch_unwind(|| {
        let mut cases = Vec::new();
        for ms in [500u32, 1000] {
            for event_driven in [true, false] {
                let enumerator: IMMDeviceEnumerator =
                    unsafe { CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL) }.unwrap();
                let endpoint =
                    unsafe { enumerator.GetDevice(&HSTRING::from(device.as_str())) }.unwrap();
                let client: IAudioClient = unsafe { endpoint.Activate(CLSCTX_ALL, None) }.unwrap();
                let mut default_period = 0i64;
                let mut minimum_period = 0i64;
                unsafe {
                    client.GetDevicePeriod(
                        Some(&raw mut default_period),
                        Some(&raw mut minimum_period),
                    )
                }
                .unwrap();
                let format = WAVEFORMATEXTENSIBLE {
                    Format: WAVEFORMATEX {
                        wFormatTag: WAVE_FORMAT_EXTENSIBLE as u16,
                        nChannels: 2,
                        nSamplesPerSec: rate,
                        nAvgBytesPerSec: rate * 6,
                        nBlockAlign: 6,
                        wBitsPerSample: 24,
                        cbSize: 22,
                    },
                    Samples: WAVEFORMATEXTENSIBLE_0 {
                        wValidBitsPerSample: 24,
                    },
                    dwChannelMask: 3,
                    SubFormat: KSDATAFORMAT_SUBTYPE_PCM,
                };
                let period = if event_driven {
                    i64::from(ms) * 10_000
                } else {
                    default_period.max(minimum_period)
                };
                if let Err(e) = unsafe {
                    client.Initialize(
                        AUDCLNT_SHAREMODE_EXCLUSIVE,
                        if event_driven {
                            AUDCLNT_STREAMFLAGS_EVENTCALLBACK
                        } else {
                            0
                        },
                        i64::from(ms) * 10_000,
                        period,
                        &raw const format as *const WAVEFORMATEX,
                        None,
                    )
                } {
                    let case = serde_json::json!({"requested_ms":ms,"event_driven":event_driven,
                        "period_hns":period,"initialize_error":e.to_string(),"initialize_hresult":format!("{:X}",e.code().0)});
                    println!("{case}");
                    cases.push(case);
                    continue;
                }
                let frames = unsafe { client.GetBufferSize() }.unwrap();
                let render: IAudioRenderClient = unsafe { client.GetService() }.unwrap();
                let clock: IAudioClock = unsafe { client.GetService() }.unwrap();
                let frequency = unsafe { clock.GetFrequency() }.unwrap();
                let event = unsafe { CreateEventW(None, false, false, PCWSTR::null()) }.unwrap();
                if event_driven {
                    unsafe { client.SetEventHandle(event) }.unwrap();
                }
                unsafe { render.GetBuffer(frames) }.unwrap();
                unsafe { render.ReleaseBuffer(frames, AUDCLNT_BUFFERFLAGS_SILENT.0 as u32) }
                    .unwrap();
                unsafe { client.Start() }.unwrap();
                let start = Instant::now();
                let mut packets = 0u64;
                let mut padding_samples = Vec::new();
                let mut errors = Vec::new();
                while start.elapsed() < Duration::from_millis(u64::from(ms) * 3 + 1000) {
                    let available = if event_driven {
                        if unsafe { WaitForSingleObject(event, ms * 2) } != WAIT_OBJECT_0 {
                            continue;
                        }
                        frames
                    } else {
                        std::thread::sleep(Duration::from_millis(5));
                        let padding = unsafe { client.GetCurrentPadding() }.unwrap();
                        if padding_samples.len() < 12 {
                            padding_samples.push(padding);
                        }
                        frames.saturating_sub(padding)
                    };
                    if available == 0 {
                        continue;
                    }
                    match unsafe { render.GetBuffer(available) } {
                        Ok(_) => {
                            if let Err(e) = unsafe {
                                render.ReleaseBuffer(available, AUDCLNT_BUFFERFLAGS_SILENT.0 as u32)
                            } {
                                errors.push(e.to_string());
                                break;
                            }
                            packets += 1;
                        }
                        Err(e) => {
                            errors.push(e.to_string());
                            break;
                        }
                    }
                }
                let mut clock_position = 0u64;
                unsafe { clock.GetPosition(&raw mut clock_position, None) }.unwrap();
                unsafe { client.Stop() }.unwrap();
                unsafe { CloseHandle(event) }.unwrap();
                let case = serde_json::json!({"requested_ms":ms,"event_driven":event_driven,
                    "period_hns":period,"default_period_hns":default_period,"minimum_period_hns":minimum_period,
                    "actual_buffer_frames":frames,"actual_ms":f64::from(frames)*1000.0/f64::from(rate),
                    "packets":packets,"clock_seconds":clock_position as f64/frequency as f64,
                    "padding_samples":padding_samples,"errors":errors});
                println!("{case}");
                cases.push(case);
            }
        }
        let passed = cases
            .iter()
            .filter(|c| c["event_driven"] == false)
            .all(|c| {
                c["initialize_hresult"] == "88890016"
                    || (c["packets"].as_u64().unwrap_or(0) > 10
                        && c["clock_seconds"].as_f64().unwrap_or(0.0) > 1.0
                        && c["errors"].as_array().is_some_and(|e| e.is_empty()))
            });
        let report = serde_json::json!({"silence_only":true,"device":device,"rate":rate,"passed":passed,"cases":cases});
        if let Ok(path) = std::env::var("SOUL_BUFFER_PROBE_REPORT") {
            std::fs::write(path, serde_json::to_vec_pretty(&report).unwrap()).unwrap();
        }
        assert!(passed, "timer-driven buffers must advance the endpoint clock or explicitly reject the requested size");
    });
    if initialized {
        unsafe { CoUninitialize() };
    }
    if let Err(e) = result {
        std::panic::resume_unwind(e);
    }
}

#[test]
#[ignore = "Silent regression: requires SOUL_TEST_DEVICE for an explicitly released endpoint"]
fn large_exclusive_buffers_keep_rendering_on_released_endpoint() {
    use soul_audio_desktop::wasapi_exclusive::{ExclusiveRequest, ExclusiveStream};
    use std::sync::{
        atomic::{AtomicBool, Ordering},
        Arc, Mutex, OnceLock,
    };
    let device = std::env::var("SOUL_TEST_DEVICE").expect("explicit endpoint required");
    assert!(device.starts_with("{0.0.0.00000000}."));
    let rate: u32 = std::env::var("SOUL_TEST_RATE")
        .unwrap_or_else(|_| "96000".into())
        .parse()
        .unwrap();
    let mut cases = Vec::new();
    for ms in [500, 1000] {
        let errors = Arc::new(Mutex::new(Vec::new()));
        let error_sink = Arc::clone(&errors);
        let mut stream = ExclusiveStream::open(
            ExclusiveRequest {
                device_id: device.clone(),
                rates: vec![rate],
                preferred_encoding: None,
                period_frames: None,
                period_ms: Some(ms),
            },
            Box::new(move |e| error_sink.lock().unwrap().push(e)),
        )
        .unwrap();
        let format = stream.format();
        let period_samples = format.buffer_frames as usize * usize::from(format.channels);
        let (mut producer, consumer) = rtrb::RingBuffer::new(period_samples + rate as usize / 5);
        let done = Arc::new(AtomicBool::new(false));
        let held = Arc::new(AtomicBool::new(false));
        let stop = Arc::clone(&done);
        let feeder_held = Arc::clone(&held);
        let feeder = std::thread::spawn(move || {
            while !stop.load(Ordering::Relaxed) {
                if feeder_held.load(Ordering::Acquire) {
                    std::thread::sleep(Duration::from_millis(1));
                    continue;
                }
                let available = producer.slots().min(1024) / 2 * 2;
                if available == 0 {
                    std::thread::park_timeout(Duration::from_millis(5));
                    continue;
                }
                if let Ok(mut chunk) = producer.write_chunk(available) {
                    let (a, b) = chunk.as_mut_slices();
                    a.fill(0.0);
                    b.fill(0.0);
                    chunk.commit_all();
                }
            }
        });
        let producer_thread = Arc::new(OnceLock::new());
        producer_thread.set(feeder.thread().clone()).unwrap();
        stream.start(consumer, producer_thread).unwrap();
        std::thread::sleep(Duration::from_secs(5));
        let before = stream.recovery_diagnostics();
        std::thread::sleep(Duration::from_millis(800));
        let after = stream.recovery_diagnostics();
        // Drain the owned PCM feeder, then refill the SAME stream without reopen/seek.
        held.store(true, Ordering::Release);
        std::thread::sleep(Duration::from_millis(850));
        let starved = stream.recovery_diagnostics();
        held.store(false, Ordering::Release);
        feeder.thread().unpark();
        let recovery_start = Instant::now();
        while stream.recovery_diagnostics().refills <= starved.refills
            && recovery_start.elapsed() < Duration::from_secs(3)
        {
            std::thread::sleep(Duration::from_millis(10));
        }
        let recovered = stream.recovery_diagnostics();
        std::thread::sleep(Duration::from_millis(800));
        let stable = stream.recovery_diagnostics();
        done.store(true, Ordering::Relaxed);
        feeder.thread().unpark();
        let closed = Instant::now();
        drop(stream);
        feeder.join().unwrap();
        let shutdown_ms = closed.elapsed().as_millis();
        let actual_ms = f64::from(format.buffer_frames) * 1000.0 / f64::from(format.sample_rate);
        let observed_errors = errors.lock().unwrap().clone();
        let passed = after.rendered_periods > before.rendered_periods + 1
            && after.wait_timeouts == 0
            && observed_errors.is_empty()
            && after.underruns == before.underruns
            && shutdown_ms < 2100
            && starved.underruns > after.underruns
            && recovered.refills > starved.refills
            && stable.underruns == recovered.underruns
            && stable.rendered_periods > recovered.rendered_periods + 10;
        let case = serde_json::json!({"requested_ms":ms,"actual_ms":actual_ms,"sample_rate":format.sample_rate,
            "before":before,"after":after,"starved":starved,"recovered":recovered,"stable":stable,
            "errors":observed_errors,"shutdown_ms":shutdown_ms,"passed":passed});
        println!("{case}");
        cases.push(case);
    }
    let passed = cases.iter().all(|c| c["passed"] == true);
    let report =
        serde_json::json!({"passed":passed,"device":device,"silence_only":true,"cases":cases});
    if let Ok(path) = std::env::var("SOUL_BUFFER_REGRESSION_REPORT") {
        std::fs::write(path, serde_json::to_vec_pretty(&report).unwrap()).unwrap();
    }
    assert!(
        passed,
        "large buffers must consume PCM continuously, not stop after the initial event"
    );
}
