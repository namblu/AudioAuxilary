//! Opus encoding helpers and PCM conversion utilities.

use opus::{Application, Bitrate, Channels, Decoder, Encoder, Signal};

use crate::{CHANNELS, FRAME_SAMPLES, SAMPLE_RATE};

/// Thin, owned Opus encoder configured for stereo 48 kHz music at 20 ms frames.
pub struct OpusEncoder {
    inner: Encoder,
}

impl OpusEncoder {
    pub fn new(bitrate_kbps: u32) -> Result<Self, String> {
        let mut inner = Encoder::new(SAMPLE_RATE, Channels::Stereo, Application::Audio)
            .map_err(|e| format!("Opus encoder init failed: {e}"))?;
        let _ = inner.set_bitrate(Bitrate::Bits((bitrate_kbps.clamp(16, 256) * 1000) as i32));
        let _ = inner.set_vbr(true);
        let _ = inner.set_vbr_constraint(true);
        let _ = inner.set_complexity(8);
        let _ = inner.set_signal(Signal::Music);
        let _ = inner.set_force_channels(Some(Channels::Stereo));
        Ok(Self { inner })
    }

    /// Encode exactly one 20 ms stereo frame.
    pub fn encode(&mut self, frame: &[f32]) -> Result<Vec<u8>, String> {
        if frame.len() != FRAME_SAMPLES * CHANNELS as usize {
            return Err(format!(
                "expected {} samples for a 20 ms stereo frame, got {}",
                FRAME_SAMPLES * CHANNELS as usize,
                frame.len()
            ));
        }
        self.inner
            .encode_vec_float(frame, 4000)
            .map_err(|e| format!("Opus encode failed: {e}"))
    }
}

/// Decoder used by tests and diagnostic tools.
pub struct OpusDecoder {
    inner: Decoder,
}

impl OpusDecoder {
    pub fn new() -> Result<Self, String> {
        let inner = Decoder::new(SAMPLE_RATE, Channels::Stereo)
            .map_err(|e| format!("Opus decoder init failed: {e}"))?;
        Ok(Self { inner })
    }

    /// Decode a packet into interleaved stereo float samples.
    pub fn decode(&mut self, packet: &[u8]) -> Result<Vec<f32>, String> {
        let mut out = vec![0f32; 5760 * CHANNELS as usize];
        let samples = self
            .inner
            .decode_float(packet, &mut out, false)
            .map_err(|e| format!("Opus decode failed: {e}"))?;
        out.truncate(samples * CHANNELS as usize);
        Ok(out)
    }
}

/// Convert interleaved float samples in `[-1, 1]` to little-endian signed 16-bit PCM.
pub fn f32_to_s16le(samples: &[f32], out: &mut Vec<u8>) {
    out.clear();
    out.reserve(samples.len() * 2);
    for &sample in samples {
        let value = (sample.clamp(-1.0, 1.0) * 32767.0).round() as i16;
        out.extend_from_slice(&value.to_le_bytes());
    }
}

/// Reinterpret little-endian signed 16-bit PCM as floats in `[-1, 1]`.
pub fn s16le_to_f32(bytes: &[u8]) -> Vec<f32> {
    bytes
        .chunks_exact(2)
        .map(|b| i16::from_le_bytes([b[0], b[1]]) as f32 / 32768.0)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sine_frame(freq: f32, amp: f32) -> Vec<f32> {
        let mut samples = Vec::with_capacity(FRAME_SAMPLES * 2);
        for i in 0..FRAME_SAMPLES {
            let t = i as f32 / SAMPLE_RATE as f32;
            let v = (2.0 * std::f32::consts::PI * freq * t).sin() * amp;
            samples.push(v);
            samples.push(v);
        }
        samples
    }

    #[test]
    fn opus_roundtrip_keeps_audio_recognisable() {
        let mut enc = OpusEncoder::new(128).unwrap();
        let mut dec = OpusDecoder::new().unwrap();
        let input = sine_frame(440.0, 0.5);
        let packet = enc.encode(&input).unwrap();
        assert!(!packet.is_empty());
        assert!(
            packet.len() < 2000,
            "packet unexpectedly large: {}",
            packet.len()
        );
        let decoded = dec.decode(&packet).unwrap();
        assert_eq!(decoded.len(), input.len());
        // After codec delay, energy should still be clearly present.
        let energy: f32 = decoded.iter().map(|s| s * s).sum::<f32>() / decoded.len() as f32;
        assert!(energy > 0.01, "decoded energy too low: {energy}");
    }

    #[test]
    fn pcm_conversion_roundtrip() {
        let input = vec![-1.0, -0.5, 0.0, 0.5, 1.0];
        let mut bytes = Vec::new();
        f32_to_s16le(&input, &mut bytes);
        assert_eq!(bytes.len(), 10);
        let back = s16le_to_f32(&bytes);
        for (a, b) in input.iter().zip(back.iter()) {
            assert!((a - b).abs() < 1e-3);
        }
    }
}
