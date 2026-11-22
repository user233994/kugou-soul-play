//! Private child-process IPC. stdin/stdout are inherited anonymous pipes, never TCP.
//! stdout is reserved for one JSON response per line; audio stays in this process.
use serde::Deserialize;
use serde_json::{json, Value};
use soul_audio_desktop::{AudioBackend, DesktopPlayback, ExclusiveConfig, LocalAudioSource, PlaybackCommand, PlaybackEvent};
use soul_playback::{AudioSource, PlaybackConfig, QueueTrack, TrackSource};
use std::{io::{self, BufRead, Write}, path::PathBuf, sync::mpsc, time::{Duration, Instant}};

const VERSION: u32 = 1;
const MAX_LINE: usize = 64 * 1024;

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Request {
    version: u32,
    id: u64,
    command: Command,
}

#[derive(Debug, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
enum Command {
    Hello,
    Status,
    Devices,
    Load { path: PathBuf, track_id: String },
    Play,
    Pause,
    Stop,
    Seek { seconds: f64 },
    Volume { percent: u8 },
    Configure { exclusive: bool, rate: u32, backend: String, quality: String, phase: String },
    Device { name: Option<String> },
    Exclusive { enabled: bool },
    Buffers { device_ms: Option<u32>, read_ahead_ms: u32 },
    Shutdown,
}

impl Request {
    fn parse(line: &str) -> Result<Self, String> {
        if line.len() > MAX_LINE { return Err("Request exceeds 64 KiB".into()); }
        let raw: Value = serde_json::from_str(line).map_err(|e| e.to_string())?;
        if let Some(command) = raw.get("command").and_then(Value::as_object) {
            if ["hello", "status", "devices", "play", "pause", "stop", "shutdown"].contains(&command.get("op").and_then(Value::as_str).unwrap_or("")) && command.len() != 1 {
                return Err("Unknown command field".into());
            }
        }
        let request: Self = serde_json::from_value(raw).map_err(|e| e.to_string())?;
        if request.version != VERSION { return Err("Unsupported protocol version; expected 1".into()); }
        match &request.command {
            Command::Buffers { device_ms, read_ahead_ms } if device_ms.is_some_and(|v| !(3..=1000).contains(&v)) || !(500..=10000).contains(read_ahead_ms) => return Err("Invalid device/read-ahead buffer".into()),
            Command::Seek { seconds } if !seconds.is_finite() || *seconds < 0.0 || *seconds > 31_536_000.0 => return Err("Invalid seek position".into()),
            Command::Volume { percent } if *percent > 100 => return Err("Volume must be 0..100".into()),
            Command::Load { path, track_id } if !(path.is_absolute() || path.to_string_lossy().starts_with("http://") || path.to_string_lossy().starts_with("https://")) || track_id.is_empty() || track_id.len() > 256 => return Err("Load requires an absolute path and nonempty track_id (max 256 bytes)".into()),
            Command::Configure { rate, backend, quality, phase, .. } => {
                if *rate != 0 && !(8000..=384000).contains(rate) { return Err("Invalid sample rate".into()); }
                if !["auto", "r8brain", "soxr", "rubato"].contains(&backend.as_str()) { return Err("Invalid resampler".into()); }
                if !["fast", "balanced", "high", "maximum"].contains(&quality.as_str()) { return Err("Invalid quality".into()); }
                if !["linear", "intermediate", "minimum"].contains(&phase.as_str()) { return Err("Invalid phase".into()); }
                if backend == "rubato" && phase != "linear" { return Err("Rubato does not support selectable phase".into()); }
            }
            _ => {}
        }
        Ok(request)
    }
}

#[derive(Default)]
struct Host {
    playback: Option<DesktopPlayback>,
    loaded: Option<QueueTrack>,
    loaded_format: Option<soul_audio_desktop::sources::local::SourceFormatInfo>,
    generation: u64,
    errors: Vec<String>,
    phase: String,
    device_buffer_ms: Option<u32>,
    pending_device_name: Option<String>,
    last_diagnostic_at: Option<Instant>,
    last_pcm_diagnostics: soul_audio_desktop::sources::local::PcmRecoveryDiagnostics,
    #[cfg(target_os = "windows")]
    last_render_diagnostics: Option<soul_audio_desktop::wasapi_exclusive::RenderRecoveryDiagnostics>,
}

impl Host {
    fn engine(&mut self) -> Result<&mut DesktopPlayback, String> {
        if self.playback.is_none() {
            let p = DesktopPlayback::new_with_device(PlaybackConfig::gapless(), AudioBackend::Default, self.pending_device_name.clone()).map_err(|e| e.to_string())?;
            self.playback = Some(p);
        }
        Ok(self.playback.as_mut().unwrap())
    }

    fn tick(&mut self) {
        if let Some(p) = self.playback.as_mut() {
            while let Some(event) = p.try_recv_event() {
                if let PlaybackEvent::Error(error) = event {
                    if self.errors.len() == 16 { self.errors.remove(0); }
                    self.errors.push(error);
                }
            }
            // Must run even when the parent is minimized or sends no commands.
            p.maintain_exclusive_output();
        }
        self.report_recovery_diagnostics();
    }

    // All formatting and stderr I/O happen here on the control thread, never on
    // the render/decoder hot path. At most two sanitized lines per second.
    fn report_recovery_diagnostics(&mut self) {
        let now = Instant::now();
        if self.last_diagnostic_at.is_some_and(|last| now.duration_since(last) < Duration::from_secs(1)) {
            return;
        }
        self.last_diagnostic_at = Some(now);
        let pcm = soul_audio_desktop::sources::local::pcm_recovery_diagnostics();
        if pcm != self.last_pcm_diagnostics {
            eprintln!("[Soul Audio] pcm scope=process underruns={} refills={} incomplete_frames_avoided={}",
                pcm.underruns, pcm.refills, pcm.incomplete_frames_avoided);
            self.last_pcm_diagnostics = pcm;
        }
        #[cfg(target_os = "windows")]
        {
            let render = self.playback.as_ref().and_then(DesktopPlayback::exclusive_recovery_diagnostics);
            if let Some(current) = render {
                let last = self.last_render_diagnostics.unwrap_or_default();
                if (current.underruns, current.refills, current.late_periods, current.buffer_errors,
                    current.wait_timeouts, current.incomplete_frames_avoided)
                    != (last.underruns, last.refills, last.late_periods, last.buffer_errors,
                        last.wait_timeouts, last.incomplete_frames_avoided) {
                    eprintln!("[Soul Audio] render scope=stream periods={} underruns={} refills={} late_periods={} buffer_errors={} wait_timeouts={} incomplete_frames_avoided={} queued_samples={}",
                        current.rendered_periods, current.underruns, current.refills, current.late_periods,
                        current.buffer_errors, current.wait_timeouts, current.incomplete_frames_avoided,
                        current.queued_samples);
                }
            }
            self.last_render_diagnostics = render;
        }
    }

    fn render_recovery_status(&self) -> Option<Value> {
        #[cfg(target_os = "windows")]
        { self.playback.as_ref().and_then(DesktopPlayback::exclusive_recovery_diagnostics)
            .and_then(|v| serde_json::to_value(v).ok()) }
        #[cfg(not(target_os = "windows"))]
        { None }
    }

    fn status(&mut self) -> Value {
        self.tick();
        if let Some(p) = self.playback.as_ref() {
            let s = p.get_playback_snapshot();
            let active_id = s.current_track.as_ref().map(|t|t.id.as_str());
            let loaded_id = self.loaded.as_ref().map(|t|t.id.as_str());
            let supplied_source = if active_id.is_some() && active_id == loaded_id { self.loaded_format.clone() } else { None };
            let mut signal_path = p.get_signal_path_with_source(supplied_source);
            if signal_path.source.is_none() { signal_path.source = self.loaded_format.clone(); }
            json!({"generation": self.generation,
                "track_id": self.loaded.as_ref().map(|t| &t.id),
                "state": format!("{:?}", s.state).to_lowercase(),
                "position": s.position.as_secs_f64(),
                "duration": self.loaded.as_ref().filter(|t|t.duration.as_secs() <= 31_536_000).map(|t| t.duration.as_secs_f64()).unwrap_or(0.0),
                "volume": s.volume, "exclusive": p.exclusive_status(),
                "signal_path": signal_path, "errors": std::mem::take(&mut self.errors),
                "configured_phase": self.phase,
                "recovery_diagnostics": {"pcm": soul_audio_desktop::sources::local::pcm_recovery_diagnostics(),
                    "render": self.render_recovery_status()},
                "buffer_preferences": {"device_ms":self.device_buffer_ms,"read_ahead_ms":soul_audio_desktop::sources::local::read_ahead_ms()}})
        } else {
            json!({"generation": self.generation, "state": "stopped", "position": 0, "duration": 0, "errors": [],
                "recovery_diagnostics": {"pcm": soul_audio_desktop::sources::local::pcm_recovery_diagnostics(), "render": null},
                "buffer_preferences":{"device_ms":self.device_buffer_ms,"read_ahead_ms":soul_audio_desktop::sources::local::read_ahead_ms()}})
        }
    }

    fn execute(&mut self, command: Command) -> Result<Value, String> {
        match command {
            Command::Hello => return Ok(json!({"protocol": VERSION, "engine": "soul",
                "transport": "private-stdio", "capabilities": ["local_file", "http_stream", "seek", "volume", "wasapi_exclusive", "resampling", "devices"],
                "resamplers": ["auto", "r8brain", "soxr", "rubato"],
                "phase_note": "r8brain minimum is FIR minimum, not PRO full-chain minimum",
                "configuration_applies": "newly_created_sources"})),
            Command::Status => return Ok(self.status()),
            Command::Shutdown => return Ok(json!({"shutdown": true})),
            Command::Devices => return soul_audio_desktop::device::list_devices(AudioBackend::Default)
                .map(|devices| json!(devices)).map_err(|e| e.to_string()),
            Command::Load { path, track_id } => {
                if !path.to_string_lossy().starts_with("http://") && !path.to_string_lossy().starts_with("https://") && !path.is_file() { return Err("Audio file does not exist".into()); }
                // Validate/decode metadata before stopping the current source.
                let rate = self.engine()?.get_current_sample_rate();
                let source = LocalAudioSource::new(&path, rate).map_err(|e| e.to_string())?;
                let source_format = source.source_format();
                let track = QueueTrack { id: track_id, path, title: String::new(), artist: String::new(), album: None,
                    duration: source.duration(), track_number: None, source: TrackSource::Single };
                drop(source);
                let p = self.engine()?;
                p.send_command_with_output(PlaybackCommand::Stop).map_err(|e| e.to_string())?;
                p.prepare_exclusive_source_rate(source_format.sample_rate);
                p.send_command_with_output(PlaybackCommand::ClearQueue).map_err(|e| e.to_string())?;
                p.send_command_with_output(PlaybackCommand::AddToQueue(track.clone())).map_err(|e| e.to_string())?;
                self.loaded = Some(track);
                self.loaded_format = Some(source_format);
                self.generation += 1;
                self.errors.clear();
            }
            Command::Configure { exclusive, rate, backend, quality, phase } => {
                let source_sample_rate = self.loaded_format.as_ref().and_then(|f|f.sample_rate);
                let buffer_ms = self.device_buffer_ms;
                let p = self.engine()?;
                p.set_resampling_backend(&backend)?;
                p.set_resampling_quality(&quality)?;
                p.set_resampling_target_rate(rate)?;
                soul_audio_desktop::sources::local::set_resampler_phase(&phase);
                soul_audio_desktop::sources::local::set_soxr_phase(&phase);
                if exclusive {
                    p.set_exclusive_mode(ExclusiveConfig { sample_rate: rate, source_sample_rate, buffer_ms, ..Default::default() }).map_err(|e| e.to_string())?;
                } else { p.disable_exclusive_mode().map_err(|e| e.to_string())?; }
                self.phase = phase;
            }
            Command::Exclusive { enabled } => {
                let source_sample_rate = self.loaded_format.as_ref().and_then(|f|f.sample_rate);
                let buffer_ms = self.device_buffer_ms;
                let p = self.engine()?;
                if enabled {
                    p.set_exclusive_mode(ExclusiveConfig { sample_rate: p.get_resampling_target_rate(), source_sample_rate, buffer_ms, ..Default::default() }).map_err(|e| e.to_string())?;
                } else { p.disable_exclusive_mode().map_err(|e| e.to_string())?; }
            }
            Command::Buffers { device_ms, read_ahead_ms } => {
                let source_sample_rate = self.loaded_format.as_ref().and_then(|f|f.sample_rate);
                if let Some(p) = self.playback.as_mut() {
                    if p.exclusive_status().enabled {
                        p.set_exclusive_mode(ExclusiveConfig { sample_rate:p.get_resampling_target_rate(), source_sample_rate, buffer_ms:device_ms, ..Default::default() }).map_err(|e|e.to_string())?;
                    }
                }
                self.device_buffer_ms = device_ms;
                soul_audio_desktop::sources::local::set_read_ahead_ms(read_ahead_ms);
            }
            Command::Device { name } => {
                if let Some(p) = self.playback.as_mut() { p.switch_device(AudioBackend::Default,name.clone()).map_err(|e|e.to_string())?; }
                self.pending_device_name = name;
            },
            Command::Play => {
                if self.loaded.is_none() { return Err("No source loaded".into()); }
                self.engine()?.send_command_with_output(PlaybackCommand::Play).map_err(|e| e.to_string())?;
                eprintln!("[Soul Audio] control play requested generation={}", self.generation);
            }
            Command::Pause => {
                self.engine()?.send_command_with_output(PlaybackCommand::Pause).map_err(|e| e.to_string())?;
                eprintln!("[Soul Audio] control pause requested generation={}", self.generation);
            },
            Command::Stop => self.engine()?.send_command_with_output(PlaybackCommand::Stop).map_err(|e| e.to_string())?,
            Command::Seek { seconds } => {
                let duration = self.loaded.as_ref().ok_or("No source loaded")?.duration.as_secs_f64();
                if seconds > duration { return Err("Seek exceeds source duration".into()); }
                self.engine()?.send_command_with_output(PlaybackCommand::Seek(seconds)).map_err(|e| e.to_string())?;
            }
            Command::Volume { percent } => self.engine()?.send_command_with_output(PlaybackCommand::SetVolume(percent)).map_err(|e| e.to_string())?,
        }
        // Control commands are queued; this is an acknowledgement, NOT proof of playback.
        Ok(json!({"accepted": true, "generation": self.generation}))
    }
}

fn main() {
    let (tx, rx) = mpsc::sync_channel::<String>(16);
    std::thread::spawn(move || {
        let mut input = io::stdin().lock();
        loop {
            let mut bytes = Vec::new();
            // Bound allocations before parsing; an overlong frame terminates the connection.
            let result = std::io::Read::take(&mut input, (MAX_LINE + 1) as u64).read_until(b'\n', &mut bytes);
            match result {
                Ok(0) | Err(_) => break,
                Ok(_) if bytes.len() > MAX_LINE => break,
                Ok(_) => match String::from_utf8(bytes) {
                    Ok(line) => if tx.send(line).is_err() { break; },
                    Err(_) => break,
                }
            }
        }
    });
    let mut host = Host::default();
    let mut output = io::stdout().lock();
    loop {
        host.tick();
        match rx.recv_timeout(Duration::from_millis(20)) {
            Ok(line) => {
                let parsed = Request::parse(&line);
                let id = parsed.as_ref().map(|r| r.id).unwrap_or(0);
                let shutdown = parsed.as_ref().is_ok_and(|r| matches!(r.command, Command::Shutdown));
                let response = match parsed.and_then(|r| host.execute(r.command)) {
                    Ok(data) => json!({"version": VERSION, "id": id, "ok": true, "data": data}),
                    Err(error) => json!({"version": VERSION, "id": id, "ok": false, "error": error}),
                };
                if writeln!(output, "{response}").and_then(|_| output.flush()).is_err() || shutdown { break; }
            }
            Err(mpsc::RecvTimeoutError::Timeout) => {}
            // Parent exit closes the pipe: drop engine, release device, exit.
            Err(mpsc::RecvTimeoutError::Disconnected) => break,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn parse(command: Value) -> Result<Request, String> {
        Request::parse(&json!({"version":1,"id":12,"command":command}).to_string())
    }
    #[test] fn version_and_unknown_fields_are_rejected() {
        assert!(Request::parse(r#"{"version":2,"id":1,"command":{"op":"hello"}}"#).is_err());
        assert!(parse(json!({"op":"play","unexpected":true})).is_err());
    }
    #[test] fn invalid_numeric_inputs_are_rejected() {
        assert!(parse(json!({"op":"volume","percent":101})).is_err());
        assert!(parse(json!({"op":"seek","seconds":-1})).is_err());
        assert!(parse(json!({"op":"seek","seconds":1e200})).is_err());
    }
    #[test] fn invalid_config_is_rejected_before_engine_creation() {
        assert!(parse(json!({"op":"configure","exclusive":true,"rate":1,"backend":"soxr","quality":"high","phase":"linear"})).is_err());
        assert!(parse(json!({"op":"configure","exclusive":true,"rate":96000,"backend":"rubato","quality":"high","phase":"minimum"})).is_err());
    }
    #[test] fn hello_and_status_do_not_open_an_audio_device() {
        let mut host = Host::default();
        assert_eq!(host.execute(Command::Hello).unwrap()["protocol"], 1);
        assert_eq!(host.execute(Command::Status).unwrap()["state"], "stopped");
        assert!(host.playback.is_none());
    }
    #[test] fn overlong_request_is_rejected() { assert!(Request::parse(&"x".repeat(MAX_LINE+1)).is_err()); }
}

#[cfg(test)]
mod buffer_preference_tests {
    use super::*;
    #[test]
    fn buffer_preferences_are_independent_of_opening_audio_device() {
        let mut host=Host::default();
        host.execute(Command::Buffers{device_ms:Some(20),read_ahead_ms:2000}).unwrap();
        assert!(host.playback.is_none());
        let status=host.status();
        assert_eq!(status["buffer_preferences"]["device_ms"],20);
        assert_eq!(status["buffer_preferences"]["read_ahead_ms"],2000);
        host.execute(Command::Device{name:Some("test-only-unopened-device".into())}).unwrap();
        assert!(host.playback.is_none());
        assert_eq!(host.device_buffer_ms,Some(20));
        host.execute(Command::Buffers{device_ms:None,read_ahead_ms:5000}).unwrap();
        assert!(host.status()["buffer_preferences"]["device_ms"].is_null());
    }
    #[test]
    fn buffer_input_validation_rejects_out_of_range_values() {
        for (device,ahead) in [(0,5000),(2,5000),(1001,5000),(20,499),(20,10001)] {
            assert!(Request::parse(&json!({"version":1,"id":1,"command":{"op":"buffers","device_ms":device,"read_ahead_ms":ahead}}).to_string()).is_err());
        }
    }
}
