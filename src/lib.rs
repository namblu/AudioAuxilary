//! Audio Auxilary — stream PC audio to any device on your local network.

pub const APP_NAME: &str = "Audio Auxilary";
pub const APP_SLUG: &str = "audio-auxilary";
pub const VERSION: &str = env!("CARGO_PKG_VERSION");
pub const DEFAULT_PORT: u16 = 8765;
pub const SAMPLE_RATE: u32 = 48_000;
pub const CHANNELS: u16 = 2;
pub const FRAME_MS: u32 = 20;
pub const FRAME_SAMPLES: usize = (SAMPLE_RATE as usize * FRAME_MS as usize) / 1000;

pub mod audio;
pub mod codec;
pub mod config;
pub mod discovery;
pub mod engine;
pub mod events;
pub mod legacy;
pub mod media;
pub mod qr;
pub mod server;
pub mod util;

#[cfg(windows)]
pub mod gui;

/// Bitrate choices shown in the app and accepted by the CLI.
pub const QUALITY_PRESETS: &[(u32, &str, &str)] = &[
    (64, "Low", "Great for voice and podcasts"),
    (96, "Standard", "Light on bandwidth"),
    (128, "High", "Balanced for music"),
    (160, "Studio", "Rich, detailed audio"),
    (192, "Maximum", "Best quality on strong Wi-Fi"),
];

pub fn quality_label(kbps: u32) -> &'static str {
    QUALITY_PRESETS
        .iter()
        .find(|(rate, _, _)| *rate == kbps)
        .map(|(_, name, _)| *name)
        .unwrap_or("Custom")
}
