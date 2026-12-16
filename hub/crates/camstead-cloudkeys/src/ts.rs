//! MPEG-TS into a feed's units (`camstead-mpegts`'s demuxer): what a
//! maker's stream carries when it's a transport stream, Blink's live view
//! (ADR 0066) and HLS segments (ADR 0073, [`crate::hls`]). H.264 or H.265
//! access units come out as they were muxed (Annex B, the parameter sets in
//! band), AAC-LC one raw access unit per [`Unit::Audio`] from its ADTS
//! frames, every stamp on one clock in milliseconds from the first picture
//! (33-bit stamps unwrapped).

use std::collections::VecDeque;

use bytes::Bytes;
use camstead_mpegts::{Demuxer, Pes, Unwrap, stream_type};

use crate::feed::{AudioFormat, Unit, VideoCodec, is_keyframe};

/// A transport stream's bytes in, units out.
#[derive(Debug, Default)]
pub struct TsUnits {
    demux: Demuxer,
    clock: Unwrap,
    /// The first picture's stamp (90 kHz, unwrapped): the stream's zero.
    base: Option<u64>,
    /// Sound finished before the first picture, with its unwrapped stamp.
    early: Vec<(u64, Pes)>,
    queue: VecDeque<Unit>,
}

impl TsUnits {
    pub fn new() -> Self {
        Self::default()
    }

    /// More of the stream, in pieces of any size.
    pub fn push(&mut self, data: &[u8]) {
        for pes in self.demux.push(data) {
            self.units_of(pes);
        }
    }

    /// The stream (a segment) ended: what's still being gathered comes out.
    pub fn flush(&mut self) {
        for pes in self.demux.flush() {
            self.units_of(pes);
        }
    }

    /// The next unit, in the order the stream had them.
    pub fn pop(&mut self) -> Option<Unit> {
        self.queue.pop_front()
    }

    /// Units waiting.
    pub fn len(&self) -> usize {
        self.queue.len()
    }

    pub fn is_empty(&self) -> bool {
        self.queue.is_empty()
    }

    /// Bytes skipped to find packets (a stream that isn't one).
    pub fn skipped(&self) -> u64 {
        self.demux.skipped
    }

    fn units_of(&mut self, pes: Pes) {
        let Some(stamp) = pes.decode_time() else { return };
        let video = matches!(pes.stream_type, stream_type::H264 | stream_type::H265);
        let t = self.clock.next(stamp);
        // The first picture is the stream's zero: sound finished before it
        // waits for it, and sound from before it is left out.
        let Some(base) = self.base.or_else(|| video.then_some(t)) else {
            if self.early.len() < 64 {
                self.early.push((t, pes));
            }
            return;
        };
        if self.base.is_none() {
            self.base = Some(base);
            for (t, early) in std::mem::take(&mut self.early) {
                if t >= base {
                    self.unit(early, (t - base) / 90);
                }
            }
        }
        if t < base {
            return;
        }
        self.unit(pes, (t - base) / 90);
    }

    fn unit(&mut self, pes: Pes, ms: u64) {
        match pes.stream_type {
            stream_type::H264 | stream_type::H265 => {
                let codec = if pes.stream_type == stream_type::H264 {
                    VideoCodec::H264
                } else {
                    VideoCodec::H265
                };
                let keyframe = is_keyframe(codec, &pes.data);
                self.queue.push_back(Unit::Video {
                    codec,
                    data: Bytes::from(pes.data),
                    keyframe,
                    ts_ms: ms,
                });
            }
            stream_type::AAC => {
                let mut rest: &[u8] = &pes.data;
                let mut k = 0u64;
                while let Some((format, header)) = AudioFormat::from_adts(rest) {
                    let len = (usize::from(rest[3] & 3) << 11) | (usize::from(rest[4]) << 3) | usize::from(rest[5] >> 5);
                    if len <= header || len > rest.len() {
                        break;
                    }
                    let step = 1024 * 1000 / u64::from(format.sample_rate.max(1));
                    self.queue.push_back(Unit::Audio {
                        format,
                        data: Bytes::copy_from_slice(&rest[header..len]),
                        ts_ms: ms + k * step,
                    });
                    k += 1;
                    rest = &rest[len..];
                }
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use camstead_mpegts::Muxer;

    #[test]
    fn pictures_and_sound_come_out_on_one_clock() {
        let mut mux = Muxer::new(&[stream_type::H264, stream_type::AAC]);
        let key = [0, 0, 0, 1, 0x67, 1, 0, 0, 0, 1, 0x68, 2, 0, 0, 0, 1, 0x65, 3];
        // Two ADTS frames (LC, 16 kHz, mono), 3 bytes each.
        let adts = [0xff, 0xf1, 0x60, 0x40, 0x01, 0x5f, 0xfc, 1, 2, 3];
        let mut two = adts.to_vec();
        two.extend_from_slice(&adts);
        let mut ts = mux.tables();
        ts.extend(mux.pes(0, 900_000, None, &key, true));
        ts.extend(mux.pes(1, 900_000 + 900, None, &two, false));
        ts.extend(mux.pes(0, 900_000 + 9000, None, &[0, 0, 0, 1, 0x41, 7], false));
        let mut u = TsUnits::new();
        for piece in ts.chunks(100) {
            u.push(piece);
        }
        u.flush();
        let mut got = Vec::new();
        while let Some(unit) = u.pop() {
            got.push(match unit {
                Unit::Video { keyframe, ts_ms, .. } => format!("v{ts_ms}{}", if keyframe { "k" } else { "" }),
                Unit::Audio { format, data, ts_ms } => format!("a{ts_ms}/{}/{}", format.sample_rate, data.len()),
            });
        }
        assert_eq!(got, ["a10/16000/3", "a74/16000/3", "v0k", "v100"]);
        assert_eq!(u.skipped(), 0);
    }
}
