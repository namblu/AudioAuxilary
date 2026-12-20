//! Audio device discovery and capture.

use serde::{Deserialize, Serialize};

use crate::config::SourceKind;

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct DeviceInfo {
    pub id: String,
    pub name: String,
    pub is_default: bool,
}

#[cfg(windows)]
mod wasapi;
#[cfg(windows)]
pub use wasapi::{run_capture, CaptureRequest};

#[cfg(not(windows))]
mod unsupported;
#[cfg(not(windows))]
pub use unsupported::{run_capture, CaptureRequest};

/// List active playback (System) or recording (Microphone) endpoints.
pub fn list_devices(kind: SourceKind) -> Result<Vec<DeviceInfo>, String> {
    platform_list(kind)
}

#[cfg(windows)]
fn platform_list(kind: SourceKind) -> Result<Vec<DeviceInfo>, String> {
    wasapi::enumerate_devices(kind)
}

#[cfg(not(windows))]
fn platform_list(_kind: SourceKind) -> Result<Vec<DeviceInfo>, String> {
    Err("audio capture is only implemented on Windows in this build".into())
}
