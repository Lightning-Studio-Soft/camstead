//! Frames as the media engine's units (ADR 0059, 0060): H.264 and H.265 as
//! they come (Annex B), G.711 as is, AAC without its ADTS header, and the
//! sound the engine doesn't take (16-bit PCM, Opus) as G.711 A-law (what
//! go2rtc's `pkg/wyze/producer.go` hands on, turned into the engine's
//! formats).

use bytes::Bytes;
use camstead_cloudkeys::sound::{OpusToAlaw, alaw};
use camstead_cloudkeys::{AudioCodec, AudioFormat, Unit, VideoCodec};

use crate::codec;
use crate::frame::{CHANNEL_AUDIO, Packet};

/// Turns one camera's frames into units (it keeps an Opus decoder).
#[derive(Default)]
pub struct Units {
    opus: Option<OpusToAlaw>,
}

impl Units {
    /// The frame as a unit, or `None` for what the engine can't take (MJPEG,
    /// MP3, ADPCM…).
    pub fn convert(&mut self, p: &Packet) -> Option<Unit> {
        let ts_ms = p.ts_us / 1000;
        if p.channel != CHANNEL_AUDIO {
            let v = match p.codec {
                codec::H264 => VideoCodec::H264,
                codec::H265 => VideoCodec::H265,
                _ => return None,
            };
            let keyframe = p.keyframe || camstead_cloudkeys::feed::is_keyframe(v, &p.payload);
            return Some(Unit::Video {
                codec: v,
                data: Bytes::copy_from_slice(&p.payload),
                keyframe,
                ts_ms,
            });
        }
        let (rate, channels) = codec::audio_params(p.flags);
        match p.codec {
            codec::PCMU | codec::PCMA => Some(Unit::Audio {
                format: AudioFormat::g711(
                    if p.codec == codec::PCMA {
                        AudioCodec::Pcma
                    } else {
                        AudioCodec::Pcmu
                    },
                    rate,
                    channels,
                ),
                data: Bytes::copy_from_slice(&p.payload),
                ts_ms,
            }),
            codec::PCML => {
                // Little-endian 16-bit samples, mixed to mono.
                let ch = usize::from(channels.max(1));
                let samples: Vec<i16> = p.payload.as_chunks::<2>().0.iter().map(|b| i16::from_le_bytes(*b)).collect();
                let out: Vec<u8> = samples
                    .chunks(ch)
                    .map(|f| alaw((f.iter().map(|s| i32::from(*s)).sum::<i32>() / f.len() as i32) as i16))
                    .collect();
                Some(Unit::Audio {
                    format: AudioFormat::g711(AudioCodec::Pcma, rate, 1),
                    data: Bytes::from(out),
                    ts_ms,
                })
            }
            id if codec::is_aac(id) => {
                if let Some((format, header)) = AudioFormat::from_adts(&p.payload) {
                    return Some(Unit::Audio {
                        format,
                        data: Bytes::copy_from_slice(p.payload.get(header..)?),
                        ts_ms,
                    });
                }
                Some(Unit::Audio {
                    format: AudioFormat::aac_lc(rate, channels)?,
                    data: Bytes::copy_from_slice(&p.payload),
                    ts_ms,
                })
            }
            codec::OPUS => {
                let opus = match &mut self.opus {
                    Some(o) => o,
                    None => self.opus.insert(OpusToAlaw::new(2).ok()?),
                };
                Some(Unit::Audio {
                    format: OpusToAlaw::format(),
                    data: opus.convert(&p.payload)?,
                    ts_ms,
                })
            }
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::frame::{CHANNEL_IVIDEO, CHANNEL_PVIDEO};

    fn packet(channel: u8, codec: u8, flags: u8, payload: Vec<u8>) -> Packet {
        Packet {
            channel,
            codec,
            ts_us: 1_500_000,
            payload,
            keyframe: false,
            frame_no: 1,
            flags,
        }
    }

    #[test]
    fn video_and_every_sound() {
        let mut u = Units::default();
        let idr = vec![0, 0, 0, 1, 0x65, 0x88];
        match u.convert(&packet(CHANNEL_IVIDEO, codec::H264, 0, idr.clone())) {
            Some(Unit::Video {
                codec,
                keyframe,
                ts_ms,
                data,
            }) => {
                assert_eq!((codec, keyframe, ts_ms, data.to_vec()), (VideoCodec::H264, true, 1500, idr));
            }
            other => panic!("{other:?}"),
        }
        assert!(u.convert(&packet(CHANNEL_PVIDEO, codec::MJPEG, 0, vec![1])).is_none());
        let flags = codec::audio_flags(16_000, false);
        match u.convert(&packet(CHANNEL_AUDIO, codec::PCMU, flags, vec![0xff; 320])) {
            Some(Unit::Audio { format, data, .. }) => {
                assert_eq!((format.codec, format.sample_rate, data.len()), (AudioCodec::Pcmu, 16_000, 320));
            }
            other => panic!("{other:?}"),
        }
        let pcm: Vec<u8> = [1000i16, -1000, 0, 0].iter().flat_map(|s| s.to_le_bytes()).collect();
        match u.convert(&packet(CHANNEL_AUDIO, codec::PCML, codec::audio_flags(8000, true), pcm)) {
            Some(Unit::Audio { format, data, .. }) => {
                assert_eq!(
                    (format.codec, format.channels, data.len()),
                    (AudioCodec::Pcma, 1, 2),
                    "stereo pairs mixed"
                );
            }
            other => panic!("{other:?}"),
        }
        let adts = [0xff, 0xf1, 0x60, 0x40, 0x10, 0x1f, 0xfc, 0xaa, 0xbb];
        match u.convert(&packet(CHANNEL_AUDIO, codec::AAC_ADTS, flags, adts.to_vec())) {
            Some(Unit::Audio { format, data, .. }) => assert_eq!((format.codec, data.to_vec()), (AudioCodec::Aac, vec![0xaa, 0xbb])),
            other => panic!("{other:?}"),
        }
    }
}
