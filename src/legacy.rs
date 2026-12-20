//! UDP compatibility bridge for the original PCstream / audio_relay app
//! (<https://github.com/VitorRamos/audio_relay>).
//!
//! The Android client in that project speaks a very small UDP protocol:
//!
//! * it announces itself by sending `Iam a server` to UDP **4052** (any
//!   datagram on that port registers the sender);
//! * the PC sends raw PCM, 48 kHz stereo, signed 16-bit little-endian, to the
//!   registered IP on UDP **4051** in 2048-byte datagrams;
//! * the phone sends `NEXT` / `PREV` (plus our `PLAYPAUSE` extension) to UDP
//!   **4053** to control the PC's active media player.
//!
//! Audio Auxilary keeps its HTTP/WebSocket transport and simply mirrors the
//! PCM frames it already encodes to the legacy phone. The upstream aptX
//! encoder/decoder is deliberately not bundled (the upstream implementation
//! is GPLv3 and the phone defaults to its raw-PCM mode anyway).

use std::net::{IpAddr, SocketAddr};
use std::sync::Arc;

use bytes::{Bytes, BytesMut};
use tokio::net::UdpSocket;
use tokio::sync::broadcast::error::RecvError;
use tokio_util::sync::CancellationToken;

use crate::engine::EngineInner;
use crate::events::RelayEvent;
use crate::media;

/// UDP port the legacy client listens on for PCM audio.
pub const AUDIO_PORT: u16 = 4051;
/// UDP port the legacy client announces itself on (`Iam a server`).
pub const REGISTER_PORT: u16 = 4052;
/// UDP port the legacy client sends media commands to.
pub const COMMAND_PORT: u16 = 4053;
/// Datagram size the legacy Android client expects (2 KiB of s16le audio).
pub const AUDIO_CHUNK_BYTES: usize = 2048;

pub struct BoundSockets {
    pub register: UdpSocket,
    pub commands: UdpSocket,
    pub audio: UdpSocket,
}

/// Bind the three UDP sockets the bridge needs.
pub async fn bind() -> Result<BoundSockets, String> {
    let register = UdpSocket::bind(("0.0.0.0", REGISTER_PORT))
        .await
        .map_err(|e| format!("UDP port {REGISTER_PORT} is unavailable: {e}"))?;
    let commands = UdpSocket::bind(("0.0.0.0", COMMAND_PORT))
        .await
        .map_err(|e| format!("UDP port {COMMAND_PORT} is unavailable: {e}"))?;
    let audio = UdpSocket::bind(("0.0.0.0", 0))
        .await
        .map_err(|e| format!("could not open a UDP audio socket: {e}"))?;
    Ok(BoundSockets {
        register,
        commands,
        audio,
    })
}

/// Append a 20 ms PCM frame (3840 bytes) to `pending` and split off as many
/// exact 2048-byte datagrams as possible. Sixteen frames produce exactly
/// thirty datagrams, so the stream stays aligned without ever sending a
/// short packet that the original Android client would pad with stale bytes.
pub fn push_audio(pending: &mut BytesMut, pcm: &[u8]) -> Vec<Bytes> {
    pending.extend_from_slice(pcm);
    let mut packets = Vec::new();
    while pending.len() >= AUDIO_CHUNK_BYTES {
        packets.push(pending.split_to(AUDIO_CHUNK_BYTES).freeze());
    }
    packets
}

/// Run the bridge until `cancel` fires or the event channel closes.
pub async fn run(inner: Arc<EngineInner>, sockets: BoundSockets, cancel: CancellationToken) {
    let mut events = inner.subscribe();
    let mut client: Option<IpAddr> = None;
    let mut pending = BytesMut::with_capacity(AUDIO_CHUNK_BYTES * 3);
    let mut register_buf = [0u8; 512];
    let mut command_buf = [0u8; 128];

    loop {
        tokio::select! {
            biased;
            _ = cancel.cancelled() => break,

            res = sockets.register.recv_from(&mut register_buf) => {
                match res {
                    Ok((n, from)) if n > 0 => {
                        let ip = from.ip();
                        if !ip.is_unspecified() && !ip.is_multicast() && client != Some(ip) {
                            client = Some(ip);
                            pending.clear();
                            inner.register_legacy_client(ip.to_string());
                            tracing::info!(client = %ip, "legacy PCstream client registered (audio -> UDP {AUDIO_PORT})");
                        }
                    }
                    Ok(_) => {}
                    Err(e) => tracing::debug!("legacy register socket error: {e}"),
                }
            }

            res = sockets.commands.recv_from(&mut command_buf) => {
                if let Ok((n, from)) = res {
                    if let Some(action) = media::parse_legacy_command(&command_buf[..n]) {
                        tracing::info!(client = %from.ip(), action = action.label(), "legacy UDP media command");
                        inner.trigger_media(action);
                    }
                }
            }

            event = events.recv() => {
                match event {
                    Ok(RelayEvent::Frame { pcm, .. }) => {
                        if let Some(ip) = client {
                            let target = SocketAddr::new(ip, AUDIO_PORT);
                            for packet in push_audio(&mut pending, &pcm) {
                                if let Err(e) = sockets.audio.send_to(&packet, target).await {
                                    tracing::debug!("legacy UDP audio send failed: {e}");
                                    break;
                                }
                            }
                        } else {
                            pending.clear();
                        }
                    }
                    Ok(RelayEvent::StreamStarted(_)) | Ok(RelayEvent::StreamStopped { .. }) => {
                        // Drop any partial frame so a new stream starts aligned.
                        pending.clear();
                    }
                    Err(RecvError::Lagged(_)) => {}
                    Err(RecvError::Closed) => break,
                }
            }
        }
    }

    inner.unregister_legacy_client();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn emits_only_full_2048_byte_datagrams() {
        let mut pending = BytesMut::new();
        let mut packets = Vec::new();
        let frame = vec![0x5Au8; 3840]; // 20 ms of 48 kHz stereo s16le
        for frame_index in 0..16 {
            let mut frame_bytes = frame.clone();
            frame_bytes[0] = frame_index as u8;
            let sent = push_audio(&mut pending, &frame_bytes);
            assert!(pending.len() < AUDIO_CHUNK_BYTES);
            packets.extend(sent);
        }
        assert_eq!(packets.len(), 30); // 16 * 3840 / 2048
        assert!(packets.iter().all(|p| p.len() == AUDIO_CHUNK_BYTES));
        assert!(pending.is_empty());
        // Packet 15 starts at byte 15 * 2048 = 30720, which is the first byte
        // of frame 8 (8 * 3840 = 30720) and carries that frame's marker.
        assert_eq!(packets[15][0], 8);
    }

    #[test]
    fn splits_a_single_frame_into_two_datagrams() {
        let mut pending = BytesMut::new();
        let first = push_audio(&mut pending, &[1u8; 3840]);
        assert_eq!(first.len(), 1);
        assert_eq!(first[0].len(), 2048);
        assert_eq!(pending.len(), 1792);
        let second = push_audio(&mut pending, &[2u8; 3840]);
        assert_eq!(second.len(), 2);
        assert_eq!(pending.len(), 1536);
    }
}
