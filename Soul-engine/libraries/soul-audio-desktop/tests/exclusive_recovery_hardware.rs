//! Opt-in silent render-starvation test on an explicitly selected, unused endpoint.
//! No default-device selection, network, user profile, or pause/resume commands.
#![cfg(all(target_os = "windows", feature = "wasapi-exclusive"))]

use soul_audio_desktop::wasapi_exclusive::{ExclusiveRequest, ExclusiveStream};
use std::sync::{atomic::{AtomicBool, Ordering}, Arc, Mutex, OnceLock};
use std::thread;
use std::time::{Duration, Instant};

#[test]
#[ignore = "Silent hardware test: requires SOUL_TEST_DEVICE for an unused Windows render endpoint"]
fn exclusive_starvation_refills_without_pause_resume_or_device_reopen() {
    let device = std::env::var("SOUL_TEST_DEVICE").expect("explicit unused endpoint required");
    assert!(device.starts_with("{0.0.0.00000000}."), "use a stable render endpoint ID");
    let errors = Arc::new(Mutex::new(Vec::<String>::new()));
    let output_errors = Arc::clone(&errors);
    let mut stream = ExclusiveStream::open(ExclusiveRequest {
        device_id: device, rates: vec![96_000, 48_000, 44_100], preferred_encoding: None,
        period_frames: None, period_ms: Some(20),
    }, Box::new(move |e| output_errors.lock().unwrap().push(e))).expect("test endpoint must open exclusively");
    let format = stream.format();
    let samples = format.buffer_frames as usize * usize::from(format.channels);
    let capacity = samples + (format.sample_rate as usize * usize::from(format.channels) / 10).max(8192);
    let (mut producer, consumer) = rtrb::RingBuffer::<f32>::new(capacity);
    let held = Arc::new(AtomicBool::new(false));
    let shutdown = Arc::new(AtomicBool::new(false));
    let producer_held = Arc::clone(&held);
    let producer_shutdown = Arc::clone(&shutdown);
    let feeder = thread::spawn(move || {
        while !producer_shutdown.load(Ordering::Relaxed) {
            if producer_held.load(Ordering::Acquire) { thread::sleep(Duration::from_millis(1)); continue; }
            let n = producer.slots().min(1024) / 2 * 2;
            if n == 0 { thread::park_timeout(Duration::from_millis(5)); continue; }
            if let Ok(mut chunk) = producer.write_chunk(n) {
                let (first, second) = chunk.as_mut_slices();
                first.fill(0.0);
                second.fill(0.0);
                chunk.commit_all();
            }
        }
    });
    let producer_thread = Arc::new(OnceLock::new());
    producer_thread.set(feeder.thread().clone()).unwrap();
    stream.start(consumer, producer_thread).unwrap();
    let mut records = Vec::new();
    // Always stop the owned test feeder, including assertion failures.
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        thread::sleep(Duration::from_millis(600));
        for round in 0..3 {
            let before = stream.recovery_diagnostics();
            held.store(true, Ordering::Release);
            thread::sleep(Duration::from_millis(650));
            let stalled = stream.recovery_diagnostics();
            assert!(stalled.underruns > before.underruns, "the test must actually drain the ring");
            held.store(false, Ordering::Release);
            let started = Instant::now();
            while stream.recovery_diagnostics().refills <= stalled.refills && started.elapsed() < Duration::from_secs(3) {
                thread::sleep(Duration::from_millis(10));
            }
            let recovered = stream.recovery_diagnostics();
            assert!(recovered.refills > stalled.refills, "same stream must automatically re-prime");
            let recovery_ms = started.elapsed().as_millis();
            let current_errors = errors.lock().unwrap().clone();
            assert!(current_errors.is_empty(), "no terminal render error: {current_errors:?}");
            thread::sleep(Duration::from_millis(600));
            let stable = stream.recovery_diagnostics();
            assert_eq!(stable.underruns, recovered.underruns, "stuttering must not persist after supply recovers");
            assert!(stable.rendered_periods > recovered.rendered_periods + 4);
            assert_eq!(stable.incomplete_frames_avoided, 0);
            records.push(serde_json::json!({"round":round,"before":before,"stalled":stalled,
                "recovered":recovered,"stable":stable,"recovery_ms":recovery_ms}));
        }
    }));
    held.store(false, Ordering::Release);
    shutdown.store(true, Ordering::Release);
    feeder.thread().unpark();
    let closed = Instant::now();
    drop(stream);
    feeder.join().unwrap();
    assert!(closed.elapsed() < Duration::from_secs(2), "shutdown must remain bounded");
    if let Err(error) = result { std::panic::resume_unwind(error); }
    let report = serde_json::json!({"passed":true,"actual_sample_rate":format.sample_rate,
        "actual_channels":format.channels,"actual_buffer_frames":format.buffer_frames,
        "pause_resume_commands":0,"endpoint_opens":1,"silence_only":true,"rounds":records});
    if let Ok(path) = std::env::var("SOUL_RECOVERY_REPORT") {
        std::fs::write(path, serde_json::to_vec_pretty(&report).unwrap()).unwrap();
    }
    println!("{report}");
}
