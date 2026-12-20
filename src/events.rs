//! Types shared between the capture engine, HTTP API, WebSocket hub and UI.

use bytes::Bytes;
use serde::{Deserialize, Serialize};

use crate::config::{Settings, SourceKind};

/// Metadata describing a live broadcast stream.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct StreamInfo {
    pub id: u64,
    pub source: SourceKind,
    pub source_label: String,
    pub device_name: String,
    pub sample_rate: u32,
    pub channels: u16,
    pub frame_ms: u32,
    pub frame_samples: u32,
    pub bitrate_kbps: u32,
    pub started_at_ms: u64,
}

/// Events broadcast from the engine to every connected listener.
#[derive(Clone, Debug)]
pub enum RelayEvent {
    StreamStarted(StreamInfo),
    StreamStopped { reason: String },
    Frame { seq: u64, opus: Bytes, pcm: Bytes },
}

/// A browser/client currently attached to the WebSocket hub.
#[derive(Clone, Debug, Serialize)]
pub struct ListenerInfo {
    pub id: u64,
    pub addr: String,
    pub device: String,
    pub format: String,
    pub connected_at_ms: u64,
}

/// A legacy PCstream UDP client currently registered with the bridge.
#[derive(Clone, Debug, Serialize, PartialEq, Eq)]
pub struct LegacyClientInfo {
    pub addr: String,
    pub connected_at_ms: u64,
}

/// JSON payload for `GET /api/info`.
#[derive(Clone, Debug, Serialize)]
pub struct PublicInfo {
    pub app: &'static str,
    pub version: &'static str,
    pub name: String,
    pub active: bool,
    pub stream: Option<StreamInfo>,
    pub listeners: usize,
    pub port: u16,
    pub local_url: String,
    pub lan_urls: Vec<String>,
    pub mdns: bool,
    /// True when the optional UDP compatibility bridge is enabled and bound.
    pub legacy_udp: bool,
}

/// Point-in-time view used by the desktop UI and CLI.
#[derive(Clone, Debug)]
pub struct Snapshot {
    pub settings: Settings,
    pub active: bool,
    pub stream: Option<StreamInfo>,
    pub level_rms: f32,
    pub level_peak: f32,
    pub frames: u64,
    pub bytes: u64,
    pub measured_kbps: f32,
    pub listeners: Vec<ListenerInfo>,
    pub port: u16,
    pub local_url: String,
    pub lan_urls: Vec<String>,
    pub primary_url: String,
    pub mdns_active: bool,
    /// True when the optional legacy PCstream UDP bridge is bound and running.
    pub legacy_udp_active: bool,
    /// The PCstream phone currently registered with the UDP bridge, if any.
    pub legacy_client: Option<LegacyClientInfo>,
    pub last_error: Option<String>,
}
