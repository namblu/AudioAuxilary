//! Non-Windows placeholder so the crate still type-checks on other platforms.

use std::sync::atomic::AtomicBool;
use std::sync::mpsc::{Receiver, SyncSender};

use crate::config::SourceKind;
use crate::events::StreamInfo;

#[derive(Clone, Debug)]
pub struct CaptureRequest {
    pub stream_id: u64,
    pub source: SourceKind,
    pub device_id: Option<String>,
    pub bitrate_kbps: u32,
}

pub fn run_capture(
    _req: &CaptureRequest,
    _stop: &AtomicBool,
    ready: &SyncSender<Result<StreamInfo, String>>,
    _go: &Receiver<()>,
    _on_frame: &mut dyn FnMut(f32, f32, &[u8], &[u8]),
) -> Result<(), String> {
    let _ = ready.send(Err(
        "Audio capture is only implemented on Windows in this build.".into(),
    ));
    Ok(())
}
