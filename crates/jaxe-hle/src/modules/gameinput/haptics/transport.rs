//! DualSense audio transport. Protocol references: Darner Native ff37fe3
//! (paired 0x39 speaker packets), Tequila 156812b (HID mode switching).
//! The mixer runs at 48 kHz. A haptics block spans 512 frames, the speaker
//! takes 480 stereo samples of Opus over that same interval.
use super::super::playstation::crc32;

/// Preserve game rumble during audio playback without asking the controller
/// to switch back to its legacy motors. Apply short ramps at level changes.
#[derive(Default)]
pub(super) struct Motors {
    phase: [f32; 2],
    level: [f32; 2],
}

impl Motors {
    pub(super) fn fading(&self) -> bool {
        self.level != [0.; 2]
    }
    pub(super) fn mix(&mut self, frames: &mut [[f32; 2]], (low, high): (u16, u16), gain: f32) {
        let target = [low, high].map(|speed| 0.32 * f32::from(speed) / 65535.);
        for frame in frames {
            for i in 0..2 {
                let delta = target[i] - self.level[i];
                self.level[i] = if delta.abs() < 0.00001 {
                    target[i]
                } else {
                    self.level[i] + delta * 0.008
                };
                let mut value = if frame[i].is_finite() {
                    frame[i] * gain
                } else {
                    0.
                };
                if self.level[i] > 0. {
                    self.phase[i] = (self.phase[i] + [75., 155.][i] / 48000.).fract();
                    value += self.level[i] * (self.phase[i] * std::f32::consts::TAU).sin();
                }
                frame[i] = value.clamp(-1., 1.);
            }
        }
    }
}

const BLOCK: usize = 512;
const VOICE: usize = 200;
const MONO: usize = 480;
const SHORT: usize = 142;
const PAIR: usize = 547;

pub(super) struct Encoder {
    opus: Option<opus_pure::OpusEncoder>,
    sequence: u8,
}

impl Encoder {
    pub(super) fn new(speaker: bool) -> Self {
        let opus = if speaker {
            opus_pure::OpusEncoder::new(48000, 2, opus_pure::Application::RestrictedLowDelay)
                .ok()
                .map(|mut codec| {
                    codec.rate_control = opus_pure::RateControl::Cbr;
                    codec.bitrate_bps = (VOICE * 800) as i32;
                    codec.complexity = 5;
                    codec
                })
        } else {
            None
        };
        Self { opus, sequence: 0 }
    }

    fn voice(&mut self, input: &[f32], payload: &mut [u8]) -> bool {
        let Some(codec) = self.opus.as_mut() else {
            return false;
        };
        let mut pcm = [0.; MONO * 2];
        for (i, pair) in pcm.chunks_exact_mut(2).enumerate() {
            let at = i * BLOCK;
            let n = at / MONO;
            let mix = (at % MONO) as f32 / MONO as f32;
            pair.fill(input[n] * (1. - mix) + input[n + 1] * mix);
        }
        matches!(codec.encode(&pcm, MONO, payload), Ok(VOICE))
    }

    /// The CRC ends the protocol packet, before any Windows HID padding.
    fn packet(&mut self, stereo: &[[f32; 2]], mono: &[f32], wire: &mut [u8]) -> bool {
        let voice = self.opus.is_some();
        let size = if voice { PAIR } else { SHORT };
        let count = if voice { 2 } else { 1 };
        if wire.len() < size
            || stereo.len() != BLOCK * count
            || (voice && mono.len() != stereo.len())
        {
            return false;
        }
        wire.fill(0);
        let seq = self.sequence;
        wire[1] = seq << 4;
        wire[2] = 0x91; // stream settings
        let start = if voice {
            wire[0] = 0x39;
            wire[3..12].copy_from_slice(&[
                6,
                0x7e,
                0x51,
                0x1f,
                0x62,
                0x3c,
                seq.wrapping_mul(2),
                0xd5,
                VOICE as u8,
            ]);
            for (voice, output) in mono
                .chunks_exact(BLOCK)
                .zip(wire[12..412].chunks_exact_mut(VOICE))
            {
                if !self.voice(voice, output) {
                    return false;
                }
            }
            wire[412..414].copy_from_slice(&[0xd2, 64]);
            414
        } else {
            wire[0] = 0x32;
            wire[3..13].copy_from_slice(&[7, 0xfe, 0, 0, 0, 0, 0x20, seq, 0x92, 64]);
            13
        };
        // Integrate each 16-sample interval before decimating to 3 kHz.
        for (chunk, out) in stereo
            .chunks_exact(16)
            .zip(wire[start..].chunks_exact_mut(2))
        {
            for channel in 0..2 {
                let mean = chunk.iter().map(|v| v[channel]).sum::<f32>() / 16.;
                out[channel] = (mean.clamp(-1., 1.) * 127.).round() as i8 as u8;
            }
        }
        let crc = crc32(&[&[0xa2], &wire[..size - 4]]);
        wire[size - 4..size].copy_from_slice(&crc.to_le_bytes());
        self.sequence = seq.wrapping_add(1);
        true
    }
}

/// Send a short tail to drain the controller buffers, then leave the radio
/// idle until there is new audio. Ignore noise below one actuator step.
#[derive(Default)]
struct Activity {
    tail: usize,
}

impl Activity {
    fn send(&mut self, audio: &[[f32; 2]], voice: &[f32]) -> bool {
        if audio.iter().flatten().any(|v| v.abs() >= 0.5 / 127.)
            || voice.iter().any(|v| v.abs() > 0.0001)
        {
            self.tail = 8 * BLOCK;
        } else if self.tail != 0 {
            self.tail = self.tail.saturating_sub(audio.len());
        } else {
            return false;
        }
        true
    }
}

#[cfg(windows)]
pub(super) fn play(id: u64) {
    use super::super::playstation::{AudioWriter, audio_motors, audio_target};
    use super::{ACTIVE, GAIN, SpeakerSession, Stream};
    use std::sync::atomic::Ordering;
    use std::time::{Duration, Instant};
    let Some(writer) = AudioWriter::connect(id) else {
        return;
    };
    let setting = std::env::var("JAXE_DUALSENSE_SPEAKER").ok();
    let mut encoder =
        Encoder::new(writer.length >= PAIR && super::speaker_requested(4, setting.as_deref()));
    let mut speaker = encoder
        .opus
        .as_ref()
        .and_then(|_| SpeakerSession::open(4, setting.as_deref()));
    let mut wire = vec![0; writer.length];
    let mut motors = Motors::default();
    let mut stream = None;
    let mut stereo = [[0.; 2]; 2 * BLOCK];
    let mut tmp = [[0.; 2]; 2 * BLOCK];
    let mut mono = [0.; 2 * BLOCK];
    let mut activity = Activity::default();
    let mut next = Instant::now();
    while ACTIVE.load(Ordering::Acquire) && audio_target() == Some((id, true)) {
        let frames = if speaker.is_some() { 2 * BLOCK } else { BLOCK };
        let interval = Duration::from_secs_f64(frames as f64 / 48000.);
        let audio = &mut stereo[..frames];
        audio.fill([0.; 2]);
        if let Some(ring) = super::lock().as_mut() {
            ring.trim(super::BACKLOG);
            ring.pop_into(audio);
        }
        if speaker.is_some()
            && let Some(buses) = super::SPEAKER
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .as_mut()
        {
            super::speaker_mix(buses, &mut tmp, &mut mono);
        }
        motors.mix(
            audio,
            audio_motors(id),
            f32::from_bits(GAIN.load(Ordering::Relaxed)),
        );
        // Probe the selected transport once even when the game starts silent.
        let active = activity.send(audio, &mono[..frames]);
        if (stream.is_none() || active)
            && (!encoder.packet(audio, &mono[..frames], &mut wire) || !writer.send(&wire))
        {
            if speaker.take().is_some() {
                tracing::warn!("DualSense Bluetooth speaker unavailable, trying actuators only");
                encoder = Encoder::new(false);
                mono.fill(0.);
                stream = None;
                continue;
            }
            tracing::warn!("DualSense Bluetooth stream failed, restoring ordinary rumble");
            return;
        }
        stream.get_or_insert_with(|| Stream::start(id, true));
        next += interval;
        let now = Instant::now();
        if next < now {
            next = now + interval;
        }
        std::thread::sleep(next - now);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn rumble_is_mixed_and_fades_without_nan_or_clipping() {
        let mut motors = Motors::default();
        let mut f = [[0., f32::NAN]; 512];
        motors.mix(&mut f, (65535, 0), 1.);
        assert!(f.iter().any(|v| v[0].abs() > 0.2));
        assert!(f.iter().all(|v| v[1] == 0.));
        let mut silence = [[0.; 2]; 2048];
        motors.mix(&mut silence, (0, 0), 1.);
        assert_eq!(silence[2047], [0., 0.]);
    }

    #[test]
    fn radio_sleeps_after_the_tail_and_wakes_for_either_bus() {
        let mut activity = Activity::default();
        let silent = [[0.; 2]; BLOCK];
        assert!(!activity.send(&silent, &[]));
        assert!(activity.send(&silent, &[0.2]));
        for _ in 0..8 {
            assert!(activity.send(&silent, &[]));
        }
        assert!(!activity.send(&silent, &[]));
        assert!(activity.send(&[[0., -0.5]; BLOCK], &[]));
    }

    #[test]
    fn speaker_packets_decode_to_stereo_audio() {
        let mut encoder = Encoder::new(true);
        let mut decoder = opus_pure::OpusDecoder::new(48000, 2).unwrap();
        let mut wire = [0; PAIR];
        let samples =
            std::array::from_fn::<_, { 2 * BLOCK }, _>(|i| (i as f32 * 0.08).sin() * 0.25);
        assert!(encoder.packet(&[[0.; 2]; 2 * BLOCK], &samples, &mut wire));
        for data in wire[12..412].chunks_exact(VOICE) {
            let mut pcm = [0.; MONO * 2];
            assert_eq!(decoder.decode(data, MONO, &mut pcm).unwrap(), MONO);
            assert!(pcm.iter().all(|v| v.is_finite()));
            for channel in [0, 1] {
                assert!(pcm[channel..].iter().step_by(2).any(|v| v.abs() > 0.05));
            }
        }
    }

    #[test]
    fn bluetooth_wire_sizes_samples_sequence_and_checksums() {
        let mut wire = [0; 547];
        for speaker in [true, false] {
            let mut codec = Encoder::new(speaker);
            assert_eq!(codec.opus.is_some(), speaker);
            let frames = if speaker { 1024 } else { 512 };
            let size = if speaker { 547 } else { 142 };
            let at = if speaker { 414 } else { 13 };
            let pcm: Vec<_> = (0..frames).map(|i| (i as f32 * 0.1).sin() * 0.1).collect();
            let stereo = vec![[1., -1.]; frames];
            assert!(!codec.packet(&stereo, &pcm, &mut wire[..size - 1]));
            for seq in 0..3 {
                assert!(codec.packet(&stereo, &pcm, &mut wire));
                assert_eq!(wire[0], if speaker { 0x39 } else { 0x32 });
                assert_eq!(wire[1], seq << 4);
                assert_eq!(&wire[at..at + 2], &[127, 129]);
                assert_eq!(
                    &wire[size - 4..size],
                    &crc32(&[&[0xa2], &wire[..size - 4]]).to_le_bytes()
                );
                assert!(wire[size..].iter().all(|&b| b == 0));
                if speaker {
                    assert!(wire[12..212].iter().any(|&v| v != 0));
                    assert!(wire[212..412].iter().any(|&v| v != 0));
                }
            }
        }
    }
}
