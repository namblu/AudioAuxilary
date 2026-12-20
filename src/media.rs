//! Remote media transport control.
//!
//! The original PCstream Android app sends `NEXT` / `PREV` over UDP and the
//! Linux sender translates them into MPRIS calls. On Windows the equivalent
//! is synthesizing the standard media keys (`VK_MEDIA_*`), which every
//! player (Spotify, browsers, foobar2000, …) understands without needing to
//! know which app currently owns playback.

use serde_json::Value;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MediaAction {
    Previous,
    PlayPause,
    Next,
}

impl MediaAction {
    /// Parse the action names accepted from WebSocket clients and UDP.
    pub fn parse(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "next" | "next_track" | "nexttrack" | "skip_next" => Some(MediaAction::Next),
            "prev" | "previous" | "prev_track" | "previoustrack" | "skip_previous" => {
                Some(MediaAction::Previous)
            }
            "playpause" | "play_pause" | "toggle" | "toggle_play_pause" | "pause" => {
                Some(MediaAction::PlayPause)
            }
            _ => None,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            MediaAction::Previous => "previous",
            MediaAction::PlayPause => "play_pause",
            MediaAction::Next => "next",
        }
    }
}

/// Parse a datagram sent to the legacy PCstream command port (4053).
///
/// The original app sends null-terminated ASCII (`NEXT\0`, `PREV\0`). We also
/// accept `PLAYPAUSE` / `TOGGLE` so other UDP remotes can use the port.
pub fn parse_legacy_command(payload: &[u8]) -> Option<MediaAction> {
    let text = String::from_utf8_lossy(payload);
    let text = text
        .trim_matches(|c: char| c == '\0' || c.is_whitespace())
        .to_ascii_uppercase();
    if text.is_empty() {
        return None;
    }
    if text.contains("NEXT") {
        Some(MediaAction::Next)
    } else if text.contains("PREV") {
        Some(MediaAction::Previous)
    } else if text.contains("PLAYPAUSE") || text.contains("PLAY_PAUSE") || text.contains("TOGGLE") {
        Some(MediaAction::PlayPause)
    } else {
        None
    }
}

/// Parse a WebSocket text message such as `{"type":"media","action":"next"}`.
pub fn parse_ws_command(text: &str) -> Option<MediaAction> {
    let value: Value = serde_json::from_str(text).ok()?;
    if value.get("type").and_then(Value::as_str) != Some("media") {
        return None;
    }
    MediaAction::parse(value.get("action").and_then(Value::as_str)?)
}

/// Press a media key on the host. Returns `true` when the key event was
/// synthesized (always `false` on platforms without host media control).
pub fn trigger(action: MediaAction) -> bool {
    #[cfg(windows)]
    {
        // User32 keybd_event is the simplest dependency-free way to inject a
        // virtual-key press. Media keys are handled globally by Shell / SMTC,
        // independent of which window has focus.
        #[link(name = "user32")]
        unsafe extern "system" {
            fn keybd_event(bvk: u8, bscan: u8, dwflags: u32, dwextrainfo: usize);
        }
        const KEYEVENTF_KEYUP: u32 = 0x0002;
        let vk: u8 = match action {
            MediaAction::Next => 0xB0,      // VK_MEDIA_NEXT_TRACK
            MediaAction::Previous => 0xB1,  // VK_MEDIA_PREV_TRACK
            MediaAction::PlayPause => 0xB3, // VK_MEDIA_PLAY_PAUSE
        };
        unsafe {
            keybd_event(vk, 0, 0, 0);
            keybd_event(vk, 0, KEYEVENTF_KEYUP, 0);
        }
        true
    }
    #[cfg(not(windows))]
    {
        let _ = action;
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_websocket_action_names() {
        assert_eq!(MediaAction::parse("next"), Some(MediaAction::Next));
        assert_eq!(
            MediaAction::parse(" PREVIOUS "),
            Some(MediaAction::Previous)
        );
        assert_eq!(
            MediaAction::parse("play_pause"),
            Some(MediaAction::PlayPause)
        );
        assert_eq!(MediaAction::parse("rewind"), None);
    }

    #[test]
    fn parses_legacy_udp_commands() {
        assert_eq!(parse_legacy_command(b"NEXT\0"), Some(MediaAction::Next));
        assert_eq!(parse_legacy_command(b"prev\0"), Some(MediaAction::Previous));
        assert_eq!(
            parse_legacy_command(b"TOGGLE"),
            Some(MediaAction::PlayPause)
        );
        assert_eq!(parse_legacy_command(b""), None);
        assert_eq!(parse_legacy_command(b"hello"), None);
    }

    #[test]
    fn parses_websocket_json_commands() {
        assert_eq!(
            parse_ws_command(r#"{"type":"media","action":"next"}"#),
            Some(MediaAction::Next)
        );
        assert_eq!(
            parse_ws_command(r#"{"type":"media","action":"playpause"}"#),
            Some(MediaAction::PlayPause)
        );
        assert_eq!(
            parse_ws_command(r#"{"type":"media","action":"unknown"}"#),
            None
        );
        assert_eq!(parse_ws_command(r#"{"type":"hello"}"#), None);
        assert_eq!(parse_ws_command("not json"), None);
    }
}
