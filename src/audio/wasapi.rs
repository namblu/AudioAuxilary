//! Windows WASAPI capture: system loopback or microphone, converted to 48 kHz
//! stereo float by the Windows audio engine, then encoded to Opus + PCM.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, SyncSender};
use std::time::Duration;

use opus::{Application, Bitrate, Channels, Encoder, Signal};
use wasapi::{
    initialize_mta, AudioCaptureClient, AudioClient, Device, DeviceEnumerator, Direction, Handle,
    SampleType, StreamMode, WaveFormat,
};

use super::DeviceInfo;
use crate::config::SourceKind;
use crate::events::StreamInfo;
use crate::util::now_ms;
use crate::{CHANNELS, FRAME_MS, FRAME_SAMPLES, SAMPLE_RATE};

/// WASAPI float32 stereo: 2 channels * 4 bytes.
const BYTES_PER_FRAME: usize = (CHANNELS as usize) * 4;
const SAMPLES_PER_FRAME: usize = FRAME_SAMPLES * CHANNELS as usize;
/// Generous read buffer (8192 frames = ~170 ms at 48 kHz).
const READ_BUFFER_FRAMES: usize = 8192;
/// Maximum size of a single Opus packet (stereo, 20 ms, up to 510 kbps).
const MAX_OPUS_BYTES: usize = 4000;

#[derive(Clone, Debug)]
pub struct CaptureRequest {
    pub stream_id: u64,
    pub source: SourceKind,
    pub device_id: Option<String>,
    pub bitrate_kbps: u32,
}

struct Prepared {
    client: AudioClient,
    capture: AudioCaptureClient,
    event: Handle,
    encoder: Encoder,
    info: StreamInfo,
}

fn endpoint_direction(kind: SourceKind) -> Direction {
    match kind {
        SourceKind::System => Direction::Render,
        SourceKind::Microphone => Direction::Capture,
    }
}

fn com_init() -> Result<(), String> {
    match initialize_mta().ok() {
        Ok(()) => Ok(()),
        // RPC_E_CHANGED_MODE: the thread (for example the GUI thread inside
        // winit/OLE) is already in a single-threaded apartment. WASAPI works
        // there too, so an existing apartment is fine.
        Err(e) if e.code().0 as u32 == 0x8001_0106 => Ok(()),
        Err(e) => Err(format!("could not initialize Windows audio (COM): {e}")),
    }
}

fn clean_name(name: &str) -> String {
    name.trim()
        .trim_end_matches(" (Default)")
        .trim()
        .to_string()
}

pub fn enumerate_devices(kind: SourceKind) -> Result<Vec<DeviceInfo>, String> {
    com_init()?;
    let enumerator =
        DeviceEnumerator::new().map_err(|e| format!("audio service unavailable: {e}"))?;
    let endpoint = endpoint_direction(kind);
    let default_id = enumerator
        .get_default_device(endpoint)
        .ok()
        .and_then(|d| d.get_id().ok());
    let collection = enumerator
        .get_device_collection(endpoint)
        .map_err(|e| format!("could not list audio devices: {e}"))?;

    let mut devices = Vec::new();
    for device in &collection {
        let Ok(device) = device else { continue };
        if !matches!(device.get_state(), Ok(wasapi::DeviceState::Active)) {
            continue;
        }
        let Ok(id) = device.get_id() else { continue };
        let Ok(name) = device.get_friendlyname() else {
            continue;
        };
        let name = clean_name(&name);
        if name.is_empty() {
            continue;
        }
        devices.push(DeviceInfo {
            is_default: default_id.as_deref() == Some(id.as_str()),
            id,
            name,
        });
    }
    // Default device first, then alphabetical.
    devices.sort_by(|a, b| {
        b.is_default
            .cmp(&a.is_default)
            .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
    });
    Ok(devices)
}

fn open_device(
    enumerator: &DeviceEnumerator,
    req: &CaptureRequest,
) -> Result<(Device, String), String> {
    let endpoint = endpoint_direction(req.source);
    let device = match &req.device_id {
        Some(id) if !id.trim().is_empty() => enumerator.get_device(id.trim()).map_err(|_| {
            "The selected audio device is no longer available. Pick another device.".to_string()
        })?,
        _ => enumerator.get_default_device(endpoint).map_err(|e| {
            format!(
                "No default {} device is available: {e}",
                req.source.short_label()
            )
        })?,
    };
    if let Ok(state) = device.get_state() {
        if !matches!(state, wasapi::DeviceState::Active) {
            return Err("The selected audio device is disabled or unplugged.".into());
        }
    }
    let fallback = match req.source {
        SourceKind::System => "Default playback device".to_string(),
        SourceKind::Microphone => "Default microphone".to_string(),
    };
    let name = device
        .get_friendlyname()
        .map(|n| clean_name(&n))
        .ok()
        .filter(|n| !n.is_empty())
        .unwrap_or(fallback);
    Ok((device, name))
}

fn prepare(req: &CaptureRequest) -> Result<Prepared, String> {
    com_init()?;
    let enumerator =
        DeviceEnumerator::new().map_err(|e| format!("audio service unavailable: {e}"))?;
    let (device, device_name) = open_device(&enumerator, req)?;

    let mut client = device
        .get_iaudioclient()
        .map_err(|e| format!("could not open '{device_name}': {e}"))?;

    // Ask the shared-mode audio engine for canonical float stereo at 48 kHz.
    // AUTOCONVERTPCM (set by `autoconvert: true`) handles sample-rate and
    // channel-layout conversion inside Windows.
    let format = WaveFormat::new(
        32,
        32,
        SampleType::Float,
        SAMPLE_RATE as usize,
        CHANNELS as usize,
        None,
    );
    let (default_period, _min_period) = client
        .get_device_period()
        .map_err(|e| format!("could not query device timing: {e}"))?;
    let mode = StreamMode::EventsShared {
        autoconvert: true,
        buffer_duration_hns: default_period,
    };
    client
        .initialize_client(&format, Direction::Capture, mode, None)
        .map_err(|e| friendly_init_error(&device_name, req.source, e))?;

    let event = client
        .set_get_eventhandle()
        .map_err(|e| format!("could not create capture event: {e}"))?;
    let capture = client
        .get_audiocaptureclient()
        .map_err(|e| format!("could not open capture stream: {e}"))?;

    let mut encoder = Encoder::new(SAMPLE_RATE, Channels::Stereo, Application::Audio)
        .map_err(|e| format!("Opus encoder init failed: {e}"))?;
    let _ = encoder.set_bitrate(Bitrate::Bits(
        (req.bitrate_kbps.clamp(16, 256) * 1000) as i32,
    ));
    let _ = encoder.set_vbr(true);
    let _ = encoder.set_vbr_constraint(true);
    let _ = encoder.set_complexity(8);
    let _ = encoder.set_signal(Signal::Music);
    let _ = encoder.set_force_channels(Some(Channels::Stereo));

    let info = StreamInfo {
        id: req.stream_id,
        source: req.source,
        source_label: req.source.label().to_string(),
        device_name,
        sample_rate: SAMPLE_RATE,
        channels: CHANNELS,
        frame_ms: FRAME_MS,
        frame_samples: FRAME_SAMPLES as u32,
        bitrate_kbps: req.bitrate_kbps,
        started_at_ms: now_ms(),
    };

    Ok(Prepared {
        client,
        capture,
        event,
        encoder,
        info,
    })
}

fn friendly_init_error(
    device_name: &str,
    source: SourceKind,
    err: impl std::fmt::Display,
) -> String {
    match source {
        SourceKind::System => format!(
            "Could not start system audio capture on '{device_name}'. Make sure the device is enabled and playing audio isn't blocked by exclusive-mode apps. ({err})"
        ),
        SourceKind::Microphone => format!(
            "Could not start microphone capture on '{device_name}'. Check Windows microphone privacy settings. ({err})"
        ),
    }
}

/// Run a capture session on the current thread.
///
/// Protocol with the engine:
/// 1. On success, sends `Ok(StreamInfo)` through `ready`, then blocks on `go`
///    until the engine has published the stream and is ready for frames.
/// 2. Calls `on_frame(rms, peak, opus_packet, pcm_s16le)` for every 20 ms frame.
/// 3. Returns `Ok(())` on a normal stop, or `Err(reason)` if the device failed
///    mid-stream. Startup errors are delivered through `ready` and return `Ok(())`.
pub fn run_capture(
    req: &CaptureRequest,
    stop: &AtomicBool,
    ready: &SyncSender<Result<StreamInfo, String>>,
    go: &Receiver<()>,
    on_frame: &mut dyn FnMut(f32, f32, &[u8], &[u8]),
) -> Result<(), String> {
    let mut prep = match prepare(req) {
        Ok(p) => p,
        Err(err) => {
            let _ = ready.send(Err(err));
            return Ok(());
        }
    };

    if let Err(e) = prep.client.start_stream() {
        let _ = ready.send(Err(friendly_init_error(
            &prep.info.device_name,
            req.source,
            e,
        )));
        return Ok(());
    }

    if ready.send(Ok(prep.info.clone())).is_err() {
        let _ = prep.client.stop_stream();
        return Ok(());
    }

    // Wait until the engine has registered the stream and broadcast `StreamStarted`.
    if go.recv_timeout(Duration::from_secs(5)).is_err() {
        let _ = prep.client.stop_stream();
        return Ok(());
    }

    let result = capture_loop(&mut prep, stop, on_frame);
    let _ = prep.client.stop_stream();
    result
}

fn capture_loop(
    prep: &mut Prepared,
    stop: &AtomicBool,
    on_frame: &mut dyn FnMut(f32, f32, &[u8], &[u8]),
) -> Result<(), String> {
    let mut byte_buf = vec![0u8; READ_BUFFER_FRAMES * BYTES_PER_FRAME];
    let mut accum: Vec<f32> = Vec::with_capacity(SAMPLES_PER_FRAME * 4);
    let mut pcm_buf = vec![0u8; SAMPLES_PER_FRAME * 2];
    let mut opus_buf = vec![0u8; MAX_OPUS_BYTES];
    let mut consecutive_errors = 0u32;

    while !stop.load(Ordering::Relaxed) {
        // Drain every packet that is currently queued.
        loop {
            if stop.load(Ordering::Relaxed) {
                break;
            }
            let packet = match prep.capture.get_next_packet_size() {
                Ok(Some(frames)) => frames,
                Ok(None) => 0,
                Err(e) => {
                    consecutive_errors += 1;
                    if consecutive_errors > 5 {
                        return Err(format!("audio capture stopped unexpectedly: {e}"));
                    }
                    break;
                }
            };
            if packet == 0 {
                consecutive_errors = 0;
                break;
            }

            let (frames_read, _info) = match prep.capture.read_from_device(&mut byte_buf) {
                Ok(v) => v,
                Err(e) => {
                    consecutive_errors += 1;
                    if consecutive_errors > 5 {
                        return Err(format!("could not read captured audio: {e}"));
                    }
                    break;
                }
            };
            consecutive_errors = 0;
            if frames_read == 0 {
                continue;
            }

            let sample_count = frames_read as usize * CHANNELS as usize;
            let raw = &byte_buf[..sample_count * 4];
            accum.reserve(sample_count);
            for chunk in raw.chunks_exact(4) {
                let sample = f32::from_le_bytes([chunk[0], chunk[1], chunk[2], chunk[3]]);
                accum.push(if sample.is_finite() {
                    sample.clamp(-1.0, 1.0)
                } else {
                    0.0
                });
            }

            while accum.len() >= SAMPLES_PER_FRAME {
                let frame = &accum[..SAMPLES_PER_FRAME];
                let (rms, peak) = frame_levels(frame);

                let opus_len = prep
                    .encoder
                    .encode_float(frame, &mut opus_buf)
                    .map_err(|e| format!("Opus encoding failed: {e}"))?;

                for (dst, sample) in pcm_buf.chunks_exact_mut(2).zip(frame.iter().copied()) {
                    let value = (sample.clamp(-1.0, 1.0) * 32767.0).round() as i16;
                    dst.copy_from_slice(&value.to_le_bytes());
                }

                on_frame(rms, peak, &opus_buf[..opus_len], &pcm_buf);
                accum.drain(..SAMPLES_PER_FRAME);
            }
        }

        // Wait for the next packet (or wake up to check the stop flag).
        // Timeouts are expected when the loopback device is silent.
        let _ = prep.event.wait_for_event(20);
    }

    Ok(())
}

fn frame_levels(frame: &[f32]) -> (f32, f32) {
    let mut sum_sq = 0.0f32;
    let mut peak = 0.0f32;
    for &s in frame {
        sum_sq += s * s;
        let a = s.abs();
        if a > peak {
            peak = a;
        }
    }
    let rms = (sum_sq / frame.len().max(1) as f32).sqrt();
    (rms, peak)
}
