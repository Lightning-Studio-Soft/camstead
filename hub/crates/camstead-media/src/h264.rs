//! H.264 helpers: the RTSP client hands us AVC (length-prefixed) access units
//! plus an `avcC` record; WebRTC packetizers want Annex B with SPS/PPS in
//! front of every keyframe.

const START_CODE: [u8; 4] = [0, 0, 0, 1];

pub const NAL_IDR: u8 = 5;
pub const NAL_SPS: u8 = 7;
pub const NAL_PPS: u8 = 8;

/// Decoder configuration from an `avcC` record (ISO 14496-15 §5.2.4.1).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AvcConfig {
    pub profile_idc: u8,
    pub profile_compat: u8,
    pub level_idc: u8,
    pub length_size: usize,
    pub sps: Vec<Vec<u8>>,
    pub pps: Vec<Vec<u8>>,
}

impl AvcConfig {
    pub fn parse(avcc: &[u8]) -> Option<Self> {
        if avcc.len() < 7 || avcc[0] != 1 {
            return None;
        }
        let length_size = usize::from(avcc[4] & 0x03) + 1;
        let mut i = 5;
        let n_sps = usize::from(avcc[i] & 0x1f);
        i += 1;
        let mut sps = Vec::with_capacity(n_sps);
        for _ in 0..n_sps {
            let len = usize::from(u16::from_be_bytes([*avcc.get(i)?, *avcc.get(i + 1)?]));
            sps.push(avcc.get(i + 2..i + 2 + len)?.to_vec());
            i += 2 + len;
        }
        let n_pps = usize::from(*avcc.get(i)?);
        i += 1;
        let mut pps = Vec::with_capacity(n_pps);
        for _ in 0..n_pps {
            let len = usize::from(u16::from_be_bytes([*avcc.get(i)?, *avcc.get(i + 1)?]));
            pps.push(avcc.get(i + 2..i + 2 + len)?.to_vec());
            i += 2 + len;
        }
        Some(AvcConfig {
            profile_idc: avcc[1],
            profile_compat: avcc[2],
            level_idc: avcc[3],
            length_size,
            sps,
            pps,
        })
    }

    /// `profile-level-id` as used in SDP (e.g. 0x640033).
    pub fn profile_level_id(&self) -> u32 {
        (u32::from(self.profile_idc) << 16) | (u32::from(self.profile_compat) << 8) | u32::from(self.level_idc)
    }
}

/// Split an AVC access unit into NAL units.
pub fn avc_nals(data: &[u8], length_size: usize) -> impl Iterator<Item = &[u8]> {
    let mut i = 0usize;
    std::iter::from_fn(move || {
        if i + length_size > data.len() {
            return None;
        }
        let mut len = 0usize;
        for b in &data[i..i + length_size] {
            len = (len << 8) | usize::from(*b);
        }
        let start = i + length_size;
        let end = start.checked_add(len)?.min(data.len());
        i = end;
        (end > start).then(|| &data[start..end])
    })
}

pub fn nal_type(nal: &[u8]) -> u8 {
    nal.first().map_or(0, |b| b & 0x1f)
}

/// Convert an AVC access unit to Annex B. On keyframes, SPS/PPS from `cfg` are
/// put in front unless the access unit already carries them.
pub fn avc_to_annexb(data: &[u8], cfg: &AvcConfig, keyframe: bool) -> Vec<u8> {
    let mut out = Vec::with_capacity(data.len() + 64);
    if keyframe && !avc_nals(data, cfg.length_size).any(|n| nal_type(n) == NAL_SPS) {
        for p in cfg.sps.iter().chain(cfg.pps.iter()) {
            out.extend_from_slice(&START_CODE);
            out.extend_from_slice(p);
        }
    }
    for nal in avc_nals(data, cfg.length_size) {
        out.extend_from_slice(&START_CODE);
        out.extend_from_slice(nal);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_avcc() -> Vec<u8> {
        let sps = [0x67, 0x64, 0x00, 0x33, 0xAC];
        let pps = [0x68, 0xEE, 0x3C, 0x80];
        let mut v = vec![1, 0x64, 0x00, 0x33, 0xFF, 0xE1];
        v.extend_from_slice(&(sps.len() as u16).to_be_bytes());
        v.extend_from_slice(&sps);
        v.push(1);
        v.extend_from_slice(&(pps.len() as u16).to_be_bytes());
        v.extend_from_slice(&pps);
        v
    }

    #[test]
    fn parses_avcc() {
        let cfg = AvcConfig::parse(&sample_avcc()).unwrap();
        assert_eq!(cfg.length_size, 4);
        assert_eq!(cfg.profile_level_id(), 0x640033);
        assert_eq!(cfg.sps.len(), 1);
        assert_eq!(cfg.pps[0], vec![0x68, 0xEE, 0x3C, 0x80]);
    }

    #[test]
    fn converts_keyframe_with_parameter_sets() {
        let cfg = AvcConfig::parse(&sample_avcc()).unwrap();
        let idr = [0x65, 0x88, 0x84];
        let mut au = (idr.len() as u32).to_be_bytes().to_vec();
        au.extend_from_slice(&idr);
        let out = avc_to_annexb(&au, &cfg, true);
        // SPS, PPS, IDR, each behind a start code.
        let nal_types: Vec<u8> = out.windows(5).filter(|w| w[..4] == START_CODE).map(|w| w[4] & 0x1f).collect();
        assert_eq!(nal_types, vec![NAL_SPS, NAL_PPS, NAL_IDR]);
    }

    #[test]
    fn p_frames_get_no_parameter_sets_and_truncated_input_is_safe() {
        let cfg = AvcConfig::parse(&sample_avcc()).unwrap();
        let p = [0x41, 0x9A, 0x00];
        let mut au = (p.len() as u32).to_be_bytes().to_vec();
        au.extend_from_slice(&p);
        assert_eq!(avc_to_annexb(&au, &cfg, false), [&START_CODE[..], &p[..]].concat());
        // A length that runs past the end is clipped, never panics.
        let bad = [0, 0, 0, 50, 0x41, 1, 2];
        assert_eq!(avc_nals(&bad, 4).count(), 1);
    }
}

/// One complete access unit from the depacketizer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AccessUnit {
    /// Annex B, with SPS/PPS in front if it's a keyframe.
    pub data: Vec<u8>,
    pub keyframe: bool,
    /// RTP timestamp (90 kHz, wraps).
    pub rtp_ts: u32,
}

/// RTP → H.264 access units (RFC 6184: single NAL, STAP-A, FU-A).
///
/// Deliberately doesn't parse SPS contents: some cameras (the E1 Pro's sub
/// stream) send a truncated VUI that strict parsers reject while every
/// decoder plays it fine.
#[derive(Debug, Default)]
pub struct Depacketizer {
    nals: Vec<Vec<u8>>,
    fu: Option<Vec<u8>>,
    ts: Option<u32>,
    sps: Option<Vec<u8>>,
    pps: Option<Vec<u8>>,
    /// After packet loss, drop everything until the next IDR.
    wait_idr: bool,
}

impl Depacketizer {
    pub fn new() -> Self {
        Self {
            wait_idr: true,
            ..Default::default()
        }
    }

    /// Seed parameter sets (e.g. from the SDP's sprop-parameter-sets).
    pub fn set_parameters(&mut self, sps: Vec<u8>, pps: Vec<u8>) {
        self.sps = Some(crate::sps::sanitize(&sps).unwrap_or(sps));
        self.pps = Some(pps);
    }

    pub fn sps(&self) -> Option<&[u8]> {
        self.sps.as_deref()
    }

    /// `profile-level-id` from the current SPS (bytes 1..4), if known.
    pub fn profile_level_id(&self) -> Option<u32> {
        let s = self.sps.as_ref()?;
        (s.len() >= 4).then(|| (u32::from(s[1]) << 16) | (u32::from(s[2]) << 8) | u32::from(s[3]))
    }

    /// Feed one RTP payload. Returns a finished access unit when one completes.
    pub fn push(&mut self, payload: &[u8], rtp_ts: u32, marker: bool, loss: bool) -> Vec<AccessUnit> {
        let mut done = Vec::new();
        if loss {
            self.nals.clear();
            self.fu = None;
            self.wait_idr = true;
        }
        // A new timestamp means the previous unit is complete even without a marker.
        if self.ts.is_some_and(|t| t != rtp_ts) && !self.nals.is_empty() {
            done.extend(self.finish());
        }
        self.ts = Some(rtp_ts);

        if let Some(&first) = payload.first() {
            match first & 0x1f {
                1..=23 => self.add_nal(payload.to_vec()),
                24 => {
                    // STAP-A: [u16 size][NAL]…
                    let mut i = 1;
                    while i + 2 <= payload.len() {
                        let len = usize::from(u16::from_be_bytes([payload[i], payload[i + 1]]));
                        i += 2;
                        if len == 0 || i + len > payload.len() {
                            break;
                        }
                        self.add_nal(payload[i..i + len].to_vec());
                        i += len;
                    }
                }
                28 if payload.len() >= 2 => {
                    // FU-A
                    let header = payload[1];
                    let (start, end) = (header & 0x80 != 0, header & 0x40 != 0);
                    if start {
                        let mut nal = Vec::with_capacity(payload.len() * 4);
                        nal.push((first & 0xe0) | (header & 0x1f));
                        nal.extend_from_slice(&payload[2..]);
                        self.fu = Some(nal);
                    } else if let Some(nal) = self.fu.as_mut() {
                        nal.extend_from_slice(&payload[2..]);
                    }
                    if end && let Some(nal) = self.fu.take() {
                        self.add_nal(nal);
                    }
                }
                _ => {} // STAP-B, MTAP, FU-B: not used by cameras we support
            }
        }

        if marker {
            done.extend(self.finish());
        }
        done
    }

    fn add_nal(&mut self, nal: Vec<u8>) {
        let nal = if nal_type(&nal) == NAL_SPS {
            crate::sps::sanitize(&nal).unwrap_or(nal)
        } else {
            nal
        };
        match nal_type(&nal) {
            NAL_SPS => self.sps = Some(nal.clone()),
            NAL_PPS => self.pps = Some(nal.clone()),
            _ => {}
        }
        self.nals.push(nal);
    }

    fn finish(&mut self) -> Option<AccessUnit> {
        let nals = std::mem::take(&mut self.nals);
        self.fu = None;
        let rtp_ts = self.ts?;
        let keyframe = nals.iter().any(|n| nal_type(n) == NAL_IDR);
        if self.wait_idr && !keyframe {
            return None;
        }
        self.wait_idr = false;
        let has_vcl = nals.iter().any(|n| matches!(nal_type(n), 1..=5));
        if !has_vcl {
            return None; // only parameter sets / SEI: they ride along with the next IDR
        }
        let mut data = Vec::with_capacity(nals.iter().map(|n| n.len() + 4).sum::<usize>() + 64);
        if keyframe && !nals.iter().any(|n| nal_type(n) == NAL_SPS) {
            for p in self.sps.iter().chain(self.pps.iter()) {
                data.extend_from_slice(&START_CODE);
                data.extend_from_slice(p);
            }
        }
        for n in &nals {
            data.extend_from_slice(&START_CODE);
            data.extend_from_slice(n);
        }
        Some(AccessUnit { data, keyframe, rtp_ts })
    }
}

#[cfg(test)]
mod depacketizer_tests {
    use super::*;

    const SPS: [u8; 5] = [0x67, 0x64, 0x00, 0x33, 0xAC];
    const PPS: [u8; 3] = [0x68, 0xEE, 0x3C];

    fn stap(nals: &[&[u8]]) -> Vec<u8> {
        let mut v = vec![24u8];
        for n in nals {
            v.extend_from_slice(&(n.len() as u16).to_be_bytes());
            v.extend_from_slice(n);
        }
        v
    }

    #[test]
    fn stap_a_then_fu_a_idr_makes_a_keyframe() {
        let mut d = Depacketizer::new();
        assert!(d.push(&stap(&[&SPS, &PPS]), 1000, false, false).is_empty());
        // IDR split in three FU-A fragments.
        assert!(d.push(&[0x7C, 0x85, 1, 2], 1000, false, false).is_empty());
        assert!(d.push(&[0x7C, 0x05, 3, 4], 1000, false, false).is_empty());
        let au = d.push(&[0x7C, 0x45, 5], 1000, true, false).pop().unwrap();
        assert!(au.keyframe);
        assert_eq!(au.rtp_ts, 1000);
        let types: Vec<u8> = au.data.windows(5).filter(|w| w[..4] == START_CODE).map(|w| w[4] & 0x1f).collect();
        assert_eq!(types, vec![NAL_SPS, NAL_PPS, NAL_IDR]);
        assert_eq!(d.profile_level_id(), Some(0x640033));
    }

    #[test]
    fn waits_for_idr_at_start_and_after_loss() {
        let mut d = Depacketizer::new();
        d.set_parameters(SPS.to_vec(), PPS.to_vec());
        assert!(d.push(&[0x41, 9], 1, true, false).is_empty(), "P-frame before any IDR is dropped");
        let idr = d.push(&[0x65, 9], 2, true, false).pop().unwrap();
        assert!(idr.keyframe);
        // SPS/PPS from the seed are put in front.
        assert_eq!(&idr.data[..5], &[0, 0, 0, 1, 0x67]);
        assert_eq!(d.push(&[0x41, 9], 3, true, false).len(), 1);
        assert!(d.push(&[0x41, 9], 4, true, true).is_empty(), "loss: wait for the next IDR");
        assert!(d.push(&[0x41, 9], 5, true, false).is_empty());
        assert!(d.push(&[0x65, 9], 6, true, false).pop().unwrap().keyframe);
    }

    #[test]
    fn timestamp_change_ends_a_unit_without_marker() {
        let mut d = Depacketizer::new();
        d.set_parameters(SPS.to_vec(), PPS.to_vec());
        assert!(d.push(&[0x65, 1], 10, false, false).is_empty());
        let au = d.push(&[0x41, 2], 20, false, false).pop().unwrap();
        assert_eq!(au.rtp_ts, 10);
        assert!(au.keyframe);
    }

    #[test]
    fn accepts_the_e1_pro_truncated_sps() {
        // The sub stream's real SPS (2026-10-04): strict parsers fail on its VUI.
        let sps = hex_sps("67640033ac1514a0e010684000013d800018ce");
        let mut d = Depacketizer::new();
        d.push(&stap(&[&sps, &PPS]), 1, false, false);
        let au = d.push(&[0x65, 1], 1, true, false).pop().unwrap();
        assert!(au.keyframe);
        assert_eq!(d.profile_level_id(), Some(0x640033));
    }

    fn hex_sps(s: &str) -> Vec<u8> {
        (0..s.len())
            .step_by(2)
            .map(|i| u8::from_str_radix(&s[i..i + 2], 16).unwrap())
            .collect()
    }
}
