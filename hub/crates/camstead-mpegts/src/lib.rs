//! MPEG-TS (ISO/IEC 13818-1) as the hub's drivers read it: the demuxer that
//! takes a stream's packets apart, and a muxer for the hub's talk (and the
//! fakes). Tapo's encrypted stream carries it (ADR 0059; `camstead_tapo::ts`
//! is this crate), so do Blink's live view (ADR 0066) and HLS segments
//! (Verkada, ADR 0073; `camstead_cloudkeys::hls`). Ported from go2rtc's
//! `pkg/mpegts` (MIT, see `NOTICE`), with the stream types Tapo uses for
//! sound: 0x90 for G.711 A-law at 8 kHz and, on newer firmware, 0x91 for
//! µ-law at 16 kHz.
//!
//! A packetised elementary stream (one picture, one piece of sound) ends
//! where its header says, or where the next one of its stream starts: a
//! picture leaves the demuxer when the next picture's first packet comes.

use std::collections::HashMap;

/// A transport packet's size.
pub const PACKET: usize = 188;
const SYNC: u8 = 0x47;
/// Where the muxer puts its program map and its streams.
const PMT_PID: u16 = 0x1000;
const FIRST_PID: u16 = 0x100;

/// The stream types the hub reads.
pub mod stream_type {
    /// AAC in ADTS.
    pub const AAC: u8 = 0x0f;
    pub const H264: u8 = 0x1b;
    pub const H265: u8 = 0x24;
    /// Private data: how ffmpeg writes G.711 (the fixtures).
    pub const PRIVATE: u8 = 0x06;
    /// Tapo's G.711 A-law, 8 kHz.
    pub const PCMA_TAPO: u8 = 0x90;
    /// Tapo's G.711 µ-law, 16 kHz (newer firmware, go2rtc#1954).
    pub const PCMU_TAPO: u8 = 0x91;
}

/// One packetised elementary stream: a picture or a piece of sound.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Pes {
    pub pid: u16,
    pub stream_type: u8,
    /// 33-bit 90 kHz stamps, as sent.
    pub pts: Option<u64>,
    pub dts: Option<u64>,
    pub data: Vec<u8>,
}

impl Pes {
    /// When it's decoded: the DTS, else the PTS.
    pub fn decode_time(&self) -> Option<u64> {
        self.dts.or(self.pts)
    }
}

#[derive(Debug, Default)]
struct Track {
    stream_type: u8,
    started: bool,
    pts: Option<u64>,
    dts: Option<u64>,
    /// The payload's length when the PES header gave it (0 there: unbounded).
    length: Option<usize>,
    buf: Vec<u8>,
}

impl Track {
    fn take(&mut self, pid: u16) -> Option<Pes> {
        if !self.started || self.buf.is_empty() {
            self.started = false;
            self.buf.clear();
            return None;
        }
        self.started = false;
        self.length = None;
        Some(Pes {
            pid,
            stream_type: self.stream_type,
            pts: self.pts.take(),
            dts: self.dts.take(),
            data: std::mem::take(&mut self.buf),
        })
    }

    /// The first packet of a PES: its header, then the start of its payload.
    fn begin(&mut self, payload: &[u8]) {
        self.started = false;
        self.buf.clear();
        if payload.len() < 9 || payload[..3] != [0, 0, 1] {
            return;
        }
        let packet_length = usize::from(u16::from_be_bytes([payload[4], payload[5]]));
        let flags = payload[7] >> 6;
        let header = usize::from(payload[8]);
        let body = 9 + header;
        if body > payload.len() {
            return;
        }
        self.pts = (flags & 2 != 0).then(|| payload.get(9..14).map(time)).flatten();
        self.dts = (flags == 3).then(|| payload.get(14..19).map(time)).flatten();
        self.length = (packet_length != 0).then(|| packet_length.saturating_sub(3 + header));
        self.started = true;
        self.buf.extend_from_slice(&payload[body..]);
    }

    fn complete(&self) -> bool {
        self.started && self.length.is_some_and(|n| self.buf.len() >= n)
    }
}

/// A 33-bit stamp from its 5 bytes (marker bits ignored).
fn time(b: &[u8]) -> u64 {
    (u64::from(b[0] >> 1) & 7) << 30 | u64::from(b[1]) << 22 | u64::from(b[2] >> 1) << 15 | u64::from(b[3]) << 7 | u64::from(b[4] >> 1)
}

/// Takes transport packets, in pieces of any size, apart into PES.
#[derive(Debug, Default)]
pub struct Demuxer {
    pending: Vec<u8>,
    pmt: Option<u16>,
    tracks: HashMap<u16, Track>,
    /// Bytes skipped to find the next packet's start.
    pub skipped: u64,
}

impl Demuxer {
    pub fn new() -> Self {
        Self::default()
    }

    /// The streams the program map lists: (pid, stream type).
    pub fn streams(&self) -> Vec<(u16, u8)> {
        let mut v: Vec<_> = self.tracks.iter().map(|(pid, t)| (*pid, t.stream_type)).collect();
        v.sort_unstable();
        v
    }

    /// More bytes of the stream: the PES they finished.
    pub fn push(&mut self, data: &[u8]) -> Vec<Pes> {
        self.pending.extend_from_slice(data);
        let mut out = Vec::new();
        let mut i = 0;
        loop {
            while i < self.pending.len() && self.pending[i] != SYNC {
                i += 1;
                self.skipped += 1;
            }
            if i + PACKET > self.pending.len() {
                break;
            }
            let mut packet = [0u8; PACKET];
            packet.copy_from_slice(&self.pending[i..i + PACKET]);
            i += PACKET;
            self.packet(&packet, &mut out);
        }
        self.pending.drain(..i);
        out
    }

    /// What's still being gathered, as it is (the stream ended).
    pub fn flush(&mut self) -> Vec<Pes> {
        let mut out: Vec<Pes> = self.tracks.iter_mut().filter_map(|(pid, t)| t.take(*pid)).collect();
        out.sort_by_key(|p| p.pid);
        out
    }

    fn packet(&mut self, p: &[u8; PACKET], out: &mut Vec<Pes>) {
        let pusi = p[1] & 0x40 != 0;
        let pid = (u16::from(p[1] & 0x1f) << 8) | u16::from(p[2]);
        let control = (p[3] >> 4) & 3;
        let mut start = 4;
        if control & 2 != 0 {
            start = 5 + usize::from(p[4]);
        }
        if control & 1 == 0 || start >= PACKET {
            return;
        }
        let payload = &p[start..];
        if pid == 0 {
            if pusi {
                self.pat(payload);
            }
            return;
        }
        if Some(pid) == self.pmt {
            if pusi {
                self.program_map(payload);
            }
            return;
        }
        let Some(track) = self.tracks.get_mut(&pid) else { return };
        if pusi {
            out.extend(track.take(pid));
            track.begin(payload);
        } else if track.started {
            track.buf.extend_from_slice(payload);
        }
        if track.complete() {
            out.extend(track.take(pid));
        }
    }

    /// A table section's bytes after its length, CRC left out.
    fn section(payload: &[u8]) -> Option<&[u8]> {
        let pointer = usize::from(*payload.first()?);
        let s = payload.get(1 + pointer..)?;
        let length = usize::from(u16::from_be_bytes([*s.get(1)?, *s.get(2)?]) & 0x0fff);
        s.get(3..(3 + length).checked_sub(4)?)
    }

    fn pat(&mut self, payload: &[u8]) {
        let Some(s) = Self::section(payload) else { return };
        for entry in s.get(5..).unwrap_or_default().as_chunks::<4>().0 {
            let program = u16::from_be_bytes([entry[0], entry[1]]);
            if program != 0 {
                self.pmt = Some(u16::from_be_bytes([entry[2], entry[3]]) & 0x1fff);
                return;
            }
        }
    }

    fn program_map(&mut self, payload: &[u8]) {
        let Some(s) = Self::section(payload) else { return };
        let Some(info) = s.get(7..9).map(|b| usize::from(u16::from_be_bytes([b[0], b[1]]) & 0x0fff)) else {
            return;
        };
        let mut i = 9 + info;
        let mut seen = Vec::new();
        while i + 5 <= s.len() {
            let stream_type = s[i];
            let pid = u16::from_be_bytes([s[i + 1], s[i + 2]]) & 0x1fff;
            let es_info = usize::from(u16::from_be_bytes([s[i + 3], s[i + 4]]) & 0x0fff);
            i += 5 + es_info;
            seen.push(pid);
            let track = self.tracks.entry(pid).or_default();
            if track.stream_type != stream_type {
                *track = Track {
                    stream_type,
                    ..Default::default()
                };
            }
        }
        self.tracks.retain(|pid, _| seen.contains(pid));
    }
}

/// Turns 33-bit stamps that wrap (every 26.5 hours) into a count that only
/// goes forward: each one is placed nearest the last.
#[derive(Debug, Default)]
pub struct Unwrap {
    last: Option<u64>,
}

impl Unwrap {
    const WRAP: u64 = 1 << 33;

    pub fn next(&mut self, stamp: u64) -> u64 {
        let stamp = stamp & (Self::WRAP - 1);
        let Some(last) = self.last else {
            self.last = Some(stamp + Self::WRAP);
            return stamp + Self::WRAP;
        };
        let era = last / Self::WRAP;
        let out = [era.saturating_sub(1), era, era + 1]
            .into_iter()
            .map(|e| e * Self::WRAP + stamp)
            .min_by_key(|v| v.abs_diff(last))
            .unwrap_or(last);
        self.last = Some(out);
        out
    }
}

/// MPEG-2's CRC-32 (PSI tables): polynomial 0x04C11DB7, not reflected.
pub fn crc32(data: &[u8]) -> u32 {
    let mut crc = u32::MAX;
    for b in data {
        crc ^= u32::from(*b) << 24;
        for _ in 0..8 {
            crc = if crc & 0x8000_0000 != 0 {
                (crc << 1) ^ 0x04c1_1db7
            } else {
                crc << 1
            };
        }
    }
    crc
}

/// Packs PES into transport packets: one program, its streams on 0x100…
#[derive(Debug)]
pub struct Muxer {
    tracks: Vec<(u16, u8, u8)>,
    pat_cc: u8,
    pmt_cc: u8,
}

impl Muxer {
    pub fn new(stream_types: &[u8]) -> Self {
        Self {
            tracks: stream_types
                .iter()
                .enumerate()
                .map(|(i, t)| (FIRST_PID + i as u16, *t, 0))
                .collect(),
            pat_cc: 0,
            pmt_cc: 0,
        }
    }

    /// The program association and map tables, two packets.
    pub fn tables(&mut self) -> Vec<u8> {
        let mut pat = vec![0x00, 0xb0, 0, 0x00, 0x01, 0xc1, 0x00, 0x00, 0x00, 0x01];
        pat.extend_from_slice(&(0xe000 | PMT_PID).to_be_bytes());
        let mut pmt = vec![0x02, 0xb0, 0, 0x00, 0x01, 0xc1, 0x00, 0x00];
        pmt.extend_from_slice(&(0xe000 | self.tracks.first().map_or(0x1fff, |t| t.0)).to_be_bytes());
        pmt.extend_from_slice(&[0xf0, 0x00]);
        for (pid, stream_type, _) in &self.tracks {
            pmt.push(*stream_type);
            pmt.extend_from_slice(&(0xe000 | pid).to_be_bytes());
            pmt.extend_from_slice(&[0xf0, 0x00]);
        }
        let mut out = Vec::with_capacity(2 * PACKET);
        for (pid, mut table, cc) in [(0u16, pat, &mut self.pat_cc), (PMT_PID, pmt, &mut self.pmt_cc)] {
            let length = (table.len() - 3 + 4) as u16;
            table[1] = 0xb0 | ((length >> 8) as u8 & 0x0f);
            table[2] = length as u8;
            let crc = crc32(&table);
            table.extend_from_slice(&crc.to_be_bytes());
            let mut payload = vec![0u8];
            payload.extend_from_slice(&table);
            out.extend_from_slice(&packets(pid, cc, &payload, None));
        }
        out
    }

    /// One PES of stream `track` (as given to [`Self::new`]) in packets. A
    /// picture's first packet carries the clock (PCR) and, for a keyframe,
    /// the random access mark.
    pub fn pes(&mut self, track: usize, pts: u64, dts: Option<u64>, data: &[u8], keyframe: bool) -> Vec<u8> {
        let (pid, stream_type, _) = self.tracks[track];
        let video = matches!(stream_type, stream_type::H264 | stream_type::H265);
        let stamps: Vec<(u8, u64)> = match dts.filter(|d| *d != pts) {
            Some(d) => vec![(0x3, pts), (0x1, d)],
            None => vec![(0x2, pts)],
        };
        let header_len = 5 * stamps.len();
        let mut pes = vec![0, 0, 1, if video { 0xe0 } else { 0xc0 }];
        let length = 3 + header_len + data.len();
        // Pictures leave their length out (unbounded), as cameras and ffmpeg do.
        let length = if video || length > usize::from(u16::MAX) { 0 } else { length };
        pes.extend_from_slice(&(length as u16).to_be_bytes());
        pes.push(0x80);
        pes.push(if stamps.len() == 2 { 0xc0 } else { 0x80 });
        pes.push(header_len as u8);
        for (marker, t) in &stamps {
            pes.extend_from_slice(&stamp(*marker, *t));
        }
        pes.extend_from_slice(data);
        let pcr = video.then_some((dts.unwrap_or(pts), keyframe));
        let cc = &mut self.tracks[track].2;
        packets(pid, cc, &pes, pcr)
    }
}

fn stamp(marker: u8, t: u64) -> [u8; 5] {
    let t = t & ((1 << 33) - 1);
    [
        (marker << 4) | (((t >> 30) as u8 & 0x07) << 1) | 1,
        (t >> 22) as u8,
        (((t >> 15) as u8) << 1) | 1,
        (t >> 7) as u8,
        ((t as u8) << 1) | 1,
    ]
}

/// `payload` (a PES, or a table after its pointer) in packets of `pid`;
/// the first may carry a PCR (and the keyframe mark), the last is stuffed.
fn packets(pid: u16, cc: &mut u8, payload: &[u8], pcr: Option<(u64, bool)>) -> Vec<u8> {
    const ROOM: usize = PACKET - 4;
    let mut out = Vec::with_capacity((payload.len() / 176 + 2) * PACKET);
    let mut rest = payload;
    let mut first = true;
    loop {
        // The adaptation field after its length byte: flags and the clock.
        let mut af: Vec<u8> = Vec::new();
        if first && let Some((t, key)) = pcr {
            let base = t & ((1 << 33) - 1);
            af.push(if key { 0x50 } else { 0x10 });
            af.extend_from_slice(&[
                (base >> 25) as u8,
                (base >> 17) as u8,
                (base >> 9) as u8,
                (base >> 1) as u8,
                (((base & 1) as u8) << 7) | 0x7e,
                0,
            ]);
        }
        let mut af_size = if af.is_empty() { 0 } else { 1 + af.len() };
        if rest.len() < ROOM - af_size {
            // The last packet: the field grows to fill it (a length byte
            // alone, or flags and stuffing).
            let need = ROOM - rest.len();
            if af.is_empty() && need >= 2 {
                af.push(0x00);
            }
            af.extend(std::iter::repeat_n(0xff, need.saturating_sub(1 + af.len())));
            af_size = need;
        }
        let take = (ROOM - af_size).min(rest.len());
        out.push(SYNC);
        out.push((if first { 0x40 } else { 0 }) | ((pid >> 8) as u8 & 0x1f));
        out.push(pid as u8);
        out.push((if af_size > 0 { 0x30 } else { 0x10 }) | (*cc & 0x0f));
        *cc = cc.wrapping_add(1) & 0x0f;
        if af_size > 0 {
            out.push((af_size - 1) as u8);
            out.extend_from_slice(&af);
        }
        out.extend_from_slice(&rest[..take]);
        rest = &rest[take..];
        first = false;
        debug_assert_eq!(out.len() % PACKET, 0);
        if rest.is_empty() {
            return out;
        }
    }
}

/// One ADTS frame's AudioSpecificConfig and raw access unit (AAC-LC).
pub fn adts(frame: &[u8]) -> Option<(Vec<u8>, &[u8])> {
    if frame.len() < 7 || frame[0] != 0xff || frame[1] & 0xf0 != 0xf0 {
        return None;
    }
    let header = if frame[1] & 1 == 0 { 9 } else { 7 };
    let length = (usize::from(frame[3] & 3) << 11) | (usize::from(frame[4]) << 3) | usize::from(frame[5] >> 5);
    let object = (frame[2] >> 6) + 1;
    let index = (frame[2] >> 2) & 0x0f;
    let channels = ((frame[2] & 1) << 2) | (frame[3] >> 6);
    let asc = vec![(object << 3) | (index >> 1), ((index & 1) << 7) | (channels << 3)];
    Some((asc, frame.get(header..length.min(frame.len()))?))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_the_muxer_packs_the_demuxer_takes_apart() {
        let mut mux = Muxer::new(&[stream_type::H264, stream_type::PCMA_TAPO]);
        let picture: Vec<u8> = (0..1000u32).map(|i| i as u8).collect();
        let sound = vec![0xd5u8; 320];
        let mut ts = mux.tables();
        ts.extend(mux.pes(0, 900_000, Some(896_400), &picture, true));
        ts.extend(mux.pes(1, 900_000, None, &sound, false));
        // A picture ends when the next one starts.
        ts.extend(mux.pes(0, 903_600, None, &[0, 0, 0, 1, 0x41, 7], false));
        assert_eq!(ts.len() % PACKET, 0);
        let mut demux = Demuxer::new();
        // In uneven pieces, as parts of a stream come.
        let mut got = Vec::new();
        for piece in ts.chunks(333) {
            got.extend(demux.push(piece));
        }
        assert_eq!(demux.streams(), vec![(0x100, stream_type::H264), (0x101, stream_type::PCMA_TAPO)]);
        assert_eq!(got.len(), 2, "{got:?}");
        assert_eq!(got[0].stream_type, stream_type::PCMA_TAPO);
        assert_eq!((got[0].pts, got[0].dts, got[0].data.len()), (Some(900_000), None, 320));
        assert_eq!(got[1].data, picture);
        assert_eq!(
            (got[1].pts, got[1].dts, got[1].decode_time()),
            (Some(900_000), Some(896_400), Some(896_400))
        );
        let last = demux.flush();
        assert_eq!(last.len(), 1);
        assert_eq!(last[0].data, [0, 0, 0, 1, 0x41, 7]);
        assert_eq!(demux.skipped, 0);
    }

    #[test]
    fn every_length_fills_whole_packets() {
        let mut mux = Muxer::new(&[stream_type::PCMA_TAPO]);
        for n in [1usize, 160, 167, 168, 169, 170, 171, 175, 176, 177, 182, 183, 184, 185, 400] {
            let data: Vec<u8> = (0..n).map(|i| (i % 251) as u8).collect();
            let ts = mux.pes(0, 1234, None, &data, false);
            assert_eq!(ts.len() % PACKET, 0, "{n}");
            let mut demux = Demuxer::new();
            let mut tables = Muxer::new(&[stream_type::PCMA_TAPO]);
            demux.push(&tables.tables());
            let got = demux.push(&ts);
            assert_eq!(got.len(), 1, "{n}");
            assert_eq!(got[0].data, data, "{n}");
        }
    }

    #[test]
    fn garbage_before_a_packet_is_skipped() {
        let mut mux = Muxer::new(&[stream_type::PCMA_TAPO]);
        let mut ts = vec![1, 2, 3];
        ts.extend(mux.tables());
        ts.extend(mux.pes(0, 10, None, &[0xd5; 80], false));
        let mut demux = Demuxer::new();
        let got = demux.push(&ts);
        assert_eq!((got.len(), demux.skipped), (1, 3));
    }

    #[test]
    fn stamps_keep_counting_across_the_wrap() {
        let mut u = Unwrap::default();
        let near_end = (1u64 << 33) - 3600;
        let a = u.next(near_end);
        let b = u.next(1800);
        assert_eq!(b - a, 5400);
        // Sound a little behind the last picture stays behind it.
        let c = u.next(near_end + 100);
        assert!(c < b);
        assert_eq!(u.next(3600) - b, 1800);
    }

    #[test]
    fn crc_of_mpeg2_tables() {
        // A PAT with program 1 on PID 0x1000, as ffmpeg writes it.
        let pat = [0x00, 0xb0, 0x0d, 0x00, 0x01, 0xc1, 0x00, 0x00, 0x00, 0x01, 0xf0, 0x00];
        assert_eq!(crc32(&pat), 0x2ab1_04b2);
    }

    #[test]
    fn adts_headers_give_the_config() {
        // AAC-LC, 16 kHz (index 8), mono, 10 bytes of frame.
        let frame = [0xff, 0xf1, 0x60, 0x40, 0x01, 0x5f, 0xfc, 1, 2, 3];
        let (asc, au) = adts(&frame).unwrap();
        assert_eq!(asc, vec![0x14, 0x08]);
        assert_eq!(au, &[1, 2, 3]);
    }
}
