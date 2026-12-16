//! H.265 (HEVC) helpers, ADR 0049: our own RFC 7798 depacketizer (single
//! NAL units, aggregation packets, fragmentation units) to Annex B with
//! VPS/SPS/PPS in front of every IRAP picture, the SPS fields the hub needs
//! (picture size, frame rate, profile) and the `hvcC` record for MP4.
//!
//! Like the H.264 side (`h264.rs`) it reads raw RTP rather than retina's
//! demuxer, and never rejects a stream over an SPS it can't read all of:
//! the size comes from the SPS's first fields, the frame rate from its VUI
//! when it gets that far.

use crate::sps::{Reader, unescape};

const START_CODE: [u8; 4] = [0, 0, 0, 1];

pub const NAL_VPS: u8 = 32;
pub const NAL_SPS: u8 = 33;
pub const NAL_PPS: u8 = 34;
pub const NAL_AUD: u8 = 35;
/// RTP aggregation packet and fragmentation unit (RFC 7798 §4.4.2, §4.4.3).
const NAL_AP: u8 = 48;
const NAL_FU: u8 = 49;

/// The NAL unit type (6 bits after the forbidden bit).
pub fn nal_type(nal: &[u8]) -> u8 {
    nal.first().map_or(0xff, |b| (b >> 1) & 0x3f)
}

/// Coded slice of a picture (types 0–31).
pub fn is_vcl(t: u8) -> bool {
    t < 32
}

/// Intra random access point: BLA, IDR, CRA (16–23). Decoding can start here.
pub fn is_irap(t: u8) -> bool {
    (16..=23).contains(&t)
}

pub fn is_parameter_set(t: u8) -> bool {
    matches!(t, NAL_VPS | NAL_SPS | NAL_PPS)
}

/// What the hub reads of an H.265 SPS.
#[derive(Debug, Clone, PartialEq)]
pub struct HevcSps {
    pub width: u32,
    pub height: u32,
    /// `time_scale / num_units_in_tick` from the VUI, when it has timing.
    pub fps: Option<f64>,
    /// `general_profile_idc`: 1 Main, 2 Main 10, 3 Main Still Picture.
    pub profile_idc: u8,
    pub tier: u8,
    /// `general_level_idc` (30 × the level: 93 is 3.1, 153 is 5.1).
    pub level_idc: u8,
    pub chroma_format_idc: u32,
    pub bit_depth_luma: u32,
    pub bit_depth_chroma: u32,
    pub max_sub_layers: u8,
    pub temporal_id_nesting: bool,
    /// The 12 bytes of `general_profile_tier_level` as the SPS has them
    /// (profile space, tier, profile, compatibility, constraints, level).
    pub general_ptl: [u8; 12],
}

/// Reads an H.265 SPS NAL unit (2-byte header included). `None` when even
/// its size can't be read; the frame rate is `None` when its VUI can't.
pub fn parse_sps(nal: &[u8]) -> Option<HevcSps> {
    if nal_type(nal) != NAL_SPS || nal.len() < 4 {
        return None;
    }
    let rbsp = unescape(nal);
    let mut r = Reader::up_to_stop_bit(&rbsp);
    r.bits(16)?; // NAL header
    r.bits(4)?; // sps_video_parameter_set_id
    let max_sub_layers_minus1 = r.bits(3)?;
    let temporal_id_nesting = r.bit()? == 1;
    let general_ptl: [u8; 12] = rbsp.get(3..15)?.try_into().ok()?;
    profile_tier_level(&mut r, max_sub_layers_minus1)?;
    r.ue()?; // sps_seq_parameter_set_id
    let chroma_format_idc = r.ue()?;
    let separate_planes = if chroma_format_idc == 3 { r.bit()? } else { 0 };
    let pic_width = r.ue()?;
    let pic_height = r.ue()?;
    let mut crop = [0u32; 4];
    if r.bit()? == 1 {
        for c in &mut crop {
            *c = r.ue()?;
        }
    }
    let (sub_w, sub_h) = match (chroma_format_idc, separate_planes) {
        (1, _) => (2, 2),
        (2, _) => (2, 1),
        _ => (1, 1),
    };
    let width = pic_width.checked_sub(sub_w * crop[0].checked_add(crop[1])?)?;
    let height = pic_height.checked_sub(sub_h * crop[2].checked_add(crop[3])?)?;
    if width == 0 || height == 0 {
        return None;
    }
    let bit_depth_luma = r.ue()?.checked_add(8)?;
    let bit_depth_chroma = r.ue()?.checked_add(8)?;
    let fps = after_bit_depth(&mut r, max_sub_layers_minus1);
    Some(HevcSps {
        width,
        height,
        fps,
        profile_idc: general_ptl[0] & 0x1f,
        tier: (general_ptl[0] >> 5) & 1,
        level_idc: general_ptl[11],
        chroma_format_idc,
        bit_depth_luma,
        bit_depth_chroma,
        max_sub_layers: u8::try_from(max_sub_layers_minus1 + 1).ok()?,
        temporal_id_nesting,
        general_ptl,
    })
}

/// `profile_tier_level(1, maxNumSubLayersMinus1)` (H.265 §7.3.3).
fn profile_tier_level(r: &mut Reader<'_>, max_sub_layers_minus1: u32) -> Option<()> {
    // general: profile space…level, 96 bits
    for _ in 0..3 {
        r.bits(32)?;
    }
    let mut profile_present = [false; 8];
    let mut level_present = [false; 8];
    for i in 0..max_sub_layers_minus1 as usize {
        profile_present[i] = r.bit()? == 1;
        level_present[i] = r.bit()? == 1;
    }
    if max_sub_layers_minus1 > 0 {
        for _ in max_sub_layers_minus1..8 {
            r.bits(2)?; // reserved_zero_2bits
        }
    }
    for i in 0..max_sub_layers_minus1 as usize {
        if profile_present[i] {
            r.bits(32)?;
            r.bits(32)?;
            r.bits(24)?; // 88 bits of sub-layer profile
        }
        if level_present[i] {
            r.bits(8)?;
        }
    }
    Some(())
}

/// From `log2_max_pic_order_cnt_lsb_minus4` to the VUI's timing: the frame
/// rate, or `None` where the SPS has none (or can't be read that far).
fn after_bit_depth(r: &mut Reader<'_>, max_sub_layers_minus1: u32) -> Option<f64> {
    let log2_max_poc_lsb = r.ue()?.checked_add(4)?;
    let ordering_all = r.bit()? == 1;
    let from = if ordering_all { 0 } else { max_sub_layers_minus1 };
    for _ in from..=max_sub_layers_minus1 {
        r.ue()?; // sps_max_dec_pic_buffering_minus1
        r.ue()?; // sps_max_num_reorder_pics
        r.ue()?; // sps_max_latency_increase_plus1
    }
    for _ in 0..6 {
        r.ue()?; // coding and transform block sizes, hierarchy depths
    }
    if r.bit()? == 1 && r.bit()? == 1 {
        scaling_list_data(r)?;
    }
    r.bit()?; // amp_enabled_flag
    r.bit()?; // sample_adaptive_offset_enabled_flag
    if r.bit()? == 1 {
        r.bits(8)?; // pcm bit depths
        r.ue()?;
        r.ue()?;
        r.bit()?; // pcm_loop_filter_disabled_flag
    }
    let sets = r.ue()?;
    if sets > 64 {
        return None;
    }
    let mut delta_pocs: Vec<u32> = Vec::with_capacity(sets as usize);
    for i in 0..sets as usize {
        let n = st_ref_pic_set(r, i, &delta_pocs)?;
        delta_pocs.push(n);
    }
    if r.bit()? == 1 {
        let n = r.ue()?;
        if n > 32 {
            return None;
        }
        for _ in 0..n {
            r.bits(log2_max_poc_lsb)?;
            r.bit()?;
        }
    }
    r.bit()?; // sps_temporal_mvp_enabled_flag
    r.bit()?; // strong_intra_smoothing_enabled_flag
    if r.bit()? == 0 {
        return None; // no VUI
    }
    // vui_parameters (Annex E.2.1) up to the timing info.
    if r.bit()? == 1 && r.bits(8)? == 255 {
        r.bits(32)?; // sar_width, sar_height
    }
    if r.bit()? == 1 {
        r.bit()?; // overscan_appropriate_flag
    }
    if r.bit()? == 1 {
        r.bits(4)?; // video_format, video_full_range_flag
        if r.bit()? == 1 {
            r.bits(24)?; // colour primaries, transfer, matrix
        }
    }
    if r.bit()? == 1 {
        r.ue()?;
        r.ue()?; // chroma sample locations
    }
    r.bits(3)?; // neutral_chroma, field_seq, frame_field_info
    if r.bit()? == 1 {
        for _ in 0..4 {
            r.ue()?; // default display window
        }
    }
    if r.bit()? == 0 {
        return None; // no timing
    }
    let units = r.bits(32)?;
    let scale = r.bits(32)?;
    (units > 0 && scale > 0).then(|| f64::from(scale) / f64::from(units))
}

fn scaling_list_data(r: &mut Reader<'_>) -> Option<()> {
    for size_id in 0..4u32 {
        let step = if size_id == 3 { 3 } else { 1 };
        let mut matrix = 0;
        while matrix < 6 {
            if r.bit()? == 0 {
                r.ue()?; // scaling_list_pred_matrix_id_delta
            } else {
                let coefs = 64.min(1 << (4 + (size_id << 1)));
                if size_id > 1 {
                    r.se()?; // scaling_list_dc_coef_minus8
                }
                for _ in 0..coefs {
                    r.se()?;
                }
            }
            matrix += step;
        }
    }
    Some(())
}

/// One `st_ref_pic_set(idx)` in the SPS; answers its NumDeltaPocs.
fn st_ref_pic_set(r: &mut Reader<'_>, idx: usize, delta_pocs: &[u32]) -> Option<u32> {
    if idx != 0 && r.bit()? == 1 {
        // Predicted from the set before it (delta_idx_minus1 is 0 in an SPS).
        r.bit()?; // delta_rps_sign
        r.ue()?; // abs_delta_rps_minus1
        let reference = *delta_pocs.get(idx - 1)?;
        let mut n = 0;
        for _ in 0..=reference {
            let used = r.bit()? == 1;
            let use_delta = used || r.bit()? == 1;
            if use_delta {
                n += 1;
            }
        }
        return Some(n);
    }
    let negative = r.ue()?;
    let positive = r.ue()?;
    if negative > 16 || positive > 16 {
        return None;
    }
    for _ in 0..negative + positive {
        r.ue()?; // delta_poc_minus1
        r.bit()?; // used_by_curr_pic_flag
    }
    Some(negative + positive)
}

/// The `hvcC` record (ISO 14496-15 §8.3.3.1) from one VPS, SPS and PPS:
/// every parameter set in the record (`array_completeness` 1, as `hvc1`
/// wants), lengths in 4 bytes.
pub fn hvcc(vps: &[u8], sps: &[u8], pps: &[u8]) -> Option<Vec<u8>> {
    let s = parse_sps(sps)?;
    if [vps, sps, pps].iter().any(|n| n.len() > usize::from(u16::MAX)) || nal_type(vps) != NAL_VPS || nal_type(pps) != NAL_PPS {
        return None;
    }
    let mut v = Vec::with_capacity(23 + vps.len() + sps.len() + pps.len() + 15);
    v.push(1); // configurationVersion
    v.extend_from_slice(&s.general_ptl);
    v.extend_from_slice(&[0xf0, 0x00]); // min_spatial_segmentation_idc 0
    v.push(0xfc); // parallelismType 0 (unknown)
    v.push(0xfc | (s.chroma_format_idc as u8 & 0x03));
    v.push(0xf8 | ((s.bit_depth_luma - 8) as u8 & 0x07));
    v.push(0xf8 | ((s.bit_depth_chroma - 8) as u8 & 0x07));
    v.extend_from_slice(&[0, 0]); // avgFrameRate unknown
    // constantFrameRate 0, numTemporalLayers, temporalIdNested, lengthSizeMinusOne 3
    v.push(((s.max_sub_layers & 0x07) << 3) | (u8::from(s.temporal_id_nesting) << 2) | 0x03);
    v.push(3); // numOfArrays
    for nal in [vps, sps, pps] {
        v.push(0x80 | nal_type(nal)); // array_completeness 1
        v.extend_from_slice(&1u16.to_be_bytes());
        v.extend_from_slice(&(nal.len() as u16).to_be_bytes());
        v.extend_from_slice(nal);
    }
    Some(v)
}

/// The parameter sets an `hvcC` record carries, in its order.
pub fn hvcc_nals(record: &[u8]) -> Option<Vec<Vec<u8>>> {
    let arrays = usize::from(*record.get(22)?);
    let mut at = 23;
    let mut out = Vec::new();
    for _ in 0..arrays {
        let n = u16::from_be_bytes(record.get(at + 1..at + 3)?.try_into().ok()?);
        at += 3;
        for _ in 0..n {
            let len = usize::from(u16::from_be_bytes(record.get(at..at + 2)?.try_into().ok()?));
            out.push(record.get(at + 2..at + 2 + len)?.to_vec());
            at += 2 + len;
        }
    }
    Some(out)
}

/// The `hvcC` record from the parameter sets in an Annex B keyframe.
pub fn hvcc_from_keyframe(annexb: &[u8]) -> Option<Vec<u8>> {
    let nals = crate::mp4::annexb_nals(annexb);
    let find = |t: u8| nals.iter().find(|n| nal_type(n) == t).copied();
    hvcc(find(NAL_VPS)?, find(NAL_SPS)?, find(NAL_PPS)?)
}

/// The picture size of an Annex B keyframe, from its SPS.
pub fn keyframe_dimensions(annexb: &[u8]) -> Option<(u32, u32)> {
    crate::mp4::annexb_nals(annexb)
        .into_iter()
        .find(|n| nal_type(n) == NAL_SPS)
        .and_then(parse_sps)
        .map(|s| (s.width, s.height))
}

/// One complete access unit from the depacketizer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AccessUnit {
    /// Annex B, with VPS/SPS/PPS in front if it's an IRAP picture.
    pub data: Vec<u8>,
    pub keyframe: bool,
    /// RTP timestamp (90 kHz, wraps).
    pub rtp_ts: u32,
}

/// RTP → H.265 access units (RFC 7798: single NAL unit packets,
/// aggregation packets, fragmentation units; no DONL, which cameras don't
/// send). Waits for an IRAP picture at the start and after loss.
#[derive(Debug, Default)]
pub struct Depacketizer {
    nals: Vec<Vec<u8>>,
    fu: Option<Vec<u8>>,
    ts: Option<u32>,
    vps: Option<Vec<u8>>,
    sps: Option<Vec<u8>>,
    pps: Option<Vec<u8>>,
    wait_irap: bool,
}

impl Depacketizer {
    pub fn new() -> Self {
        Self {
            wait_irap: true,
            ..Default::default()
        }
    }

    /// Seed parameter sets (the SDP's sprop-vps/sps/pps).
    pub fn set_parameters(&mut self, vps: Vec<u8>, sps: Vec<u8>, pps: Vec<u8>) {
        self.vps = Some(vps);
        self.sps = Some(sps);
        self.pps = Some(pps);
    }

    pub fn sps(&self) -> Option<&[u8]> {
        self.sps.as_deref()
    }

    /// Feed one RTP payload. Returns the access units it completed.
    pub fn push(&mut self, payload: &[u8], rtp_ts: u32, marker: bool, loss: bool) -> Vec<AccessUnit> {
        let mut done = Vec::new();
        if loss {
            self.nals.clear();
            self.fu = None;
            self.wait_irap = true;
        }
        if self.ts.is_some_and(|t| t != rtp_ts) && !self.nals.is_empty() {
            done.extend(self.finish());
        }
        self.ts = Some(rtp_ts);
        if payload.len() >= 3 {
            match nal_type(payload) {
                NAL_AP => {
                    let mut i = 2;
                    while i + 2 <= payload.len() {
                        let len = usize::from(u16::from_be_bytes([payload[i], payload[i + 1]]));
                        i += 2;
                        if len < 2 || i + len > payload.len() {
                            break;
                        }
                        self.add_nal(payload[i..i + len].to_vec());
                        i += len;
                    }
                }
                NAL_FU => {
                    let fu = payload[2];
                    let (start, end, t) = (fu & 0x80 != 0, fu & 0x40 != 0, fu & 0x3f);
                    if start {
                        let mut nal = Vec::with_capacity(payload.len() * 8);
                        nal.push((payload[0] & 0x81) | (t << 1));
                        nal.push(payload[1]);
                        nal.extend_from_slice(&payload[3..]);
                        self.fu = Some(nal);
                    } else if let Some(nal) = self.fu.as_mut() {
                        nal.extend_from_slice(&payload[3..]);
                    }
                    if end && let Some(nal) = self.fu.take() {
                        self.add_nal(nal);
                    }
                }
                t if t < 48 => self.add_nal(payload.to_vec()),
                _ => {} // PACI and reserved types
            }
        }
        if marker {
            done.extend(self.finish());
        }
        done
    }

    fn add_nal(&mut self, nal: Vec<u8>) {
        match nal_type(&nal) {
            NAL_VPS => self.vps = Some(nal.clone()),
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
        let keyframe = nals.iter().any(|n| is_irap(nal_type(n)));
        if self.wait_irap && !keyframe {
            return None;
        }
        if !nals.iter().any(|n| is_vcl(nal_type(n))) {
            return None; // parameter sets or SEI alone: they go with the next picture
        }
        self.wait_irap = false;
        let mut data = Vec::with_capacity(nals.iter().map(|n| n.len() + 4).sum::<usize>() + 128);
        if keyframe {
            let has = |t: u8| nals.iter().any(|n| nal_type(n) == t);
            for (t, p) in [(NAL_VPS, &self.vps), (NAL_SPS, &self.sps), (NAL_PPS, &self.pps)] {
                if !has(t)
                    && let Some(p) = p
                {
                    data.extend_from_slice(&START_CODE);
                    data.extend_from_slice(p);
                }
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
mod tests {
    use super::*;

    fn hex(s: &str) -> Vec<u8> {
        (0..s.len())
            .step_by(2)
            .map(|i| u8::from_str_radix(&s[i..i + 2], 16).unwrap())
            .collect()
    }

    /// libx265 4.2 (nixpkgs ffmpeg 9.0.1), `testsrc2=size=640x360:rate=10`,
    /// `-x265-params keyint=10`: parameter sets as RTP sends them.
    const VPS: &str = "40010c01ffff01600000030090000003000003003fba0240";
    const SPS: &str = "42010101600000030090000003000003003fa005020171f2e5ba4a4c2f0168080000030008000003005040";
    const PPS: &str = "4401c0718312";

    #[test]
    fn reads_the_test_patterns_sps() {
        let s = parse_sps(&hex(SPS)).expect("parses");
        assert_eq!((s.width, s.height), (640, 360));
        assert_eq!(s.profile_idc, 1, "Main");
        assert_eq!(s.level_idc, 63, "level 2.1");
        assert_eq!((s.chroma_format_idc, s.bit_depth_luma, s.bit_depth_chroma), (1, 8, 8));
        assert_eq!(s.fps, Some(10.0));
        assert_eq!(s.max_sub_layers, 1);
        assert!(parse_sps(&hex(PPS)).is_none(), "not an SPS");
        assert!(parse_sps(&hex(&SPS[..20])).is_none(), "cut short");
    }

    #[test]
    fn builds_an_hvcc_record() {
        let r = hvcc(&hex(VPS), &hex(SPS), &hex(PPS)).unwrap();
        assert_eq!(r[0], 1);
        assert_eq!(r[1], 0x01, "profile space 0, tier 0, Main");
        assert_eq!(r[12], 63, "level");
        assert_eq!(r[16], 0xfd, "4:2:0");
        assert_eq!(r[21] & 0x03, 3, "4-byte lengths");
        assert_eq!(r[22], 3);
        assert_eq!(hvcc_nals(&r).unwrap(), vec![hex(VPS), hex(SPS), hex(PPS)]);
        assert!(hvcc(&hex(PPS), &hex(SPS), &hex(PPS)).is_none(), "a VPS first");
    }

    fn ap(nals: &[&[u8]]) -> Vec<u8> {
        let mut v = vec![NAL_AP << 1, 1];
        for n in nals {
            v.extend_from_slice(&(n.len() as u16).to_be_bytes());
            v.extend_from_slice(n);
        }
        v
    }

    /// An IDR_W_RADL slice (type 19) split into FUs.
    fn fu(t: u8, start: bool, end: bool, data: &[u8]) -> Vec<u8> {
        let mut v = vec![NAL_FU << 1, 1, (u8::from(start) << 7) | (u8::from(end) << 6) | t];
        v.extend_from_slice(data);
        v
    }

    fn types(au: &AccessUnit) -> Vec<u8> {
        crate::mp4::annexb_nals(&au.data).iter().map(|n| nal_type(n)).collect()
    }

    #[test]
    fn aggregation_then_fragments_make_a_keyframe() {
        let mut d = Depacketizer::new();
        assert!(d.push(&ap(&[&hex(VPS), &hex(SPS), &hex(PPS)]), 9000, false, false).is_empty());
        assert!(d.push(&fu(19, true, false, &[0xaf, 1, 2]), 9000, false, false).is_empty());
        assert!(d.push(&fu(19, false, false, &[3, 4]), 9000, false, false).is_empty());
        let au = d.push(&fu(19, false, true, &[5]), 9000, true, false).pop().unwrap();
        assert!(au.keyframe);
        assert_eq!(types(&au), vec![NAL_VPS, NAL_SPS, NAL_PPS, 19]);
        let slice = crate::mp4::annexb_nals(&au.data)[3].to_vec();
        assert_eq!(
            slice,
            vec![19 << 1, 1, 0xaf, 1, 2, 3, 4, 5],
            "the NAL header rebuilt from the FU header"
        );
        assert_eq!(keyframe_dimensions(&au.data), Some((640, 360)));
        assert!(hvcc_from_keyframe(&au.data).is_some());
    }

    #[test]
    fn waits_for_an_irap_and_puts_the_parameter_sets_in_front() {
        let mut d = Depacketizer::new();
        d.set_parameters(hex(VPS), hex(SPS), hex(PPS));
        let trail = [1u8 << 1, 1, 0xd0]; // TRAIL_R
        assert!(d.push(&trail, 1, true, false).is_empty(), "a P frame before any IRAP");
        let cra = [21u8 << 1, 1, 0xaf]; // CRA
        let key = d.push(&cra, 2, true, false).pop().unwrap();
        assert!(key.keyframe);
        assert_eq!(types(&key), vec![NAL_VPS, NAL_SPS, NAL_PPS, 21], "seeded sets in front");
        assert_eq!(d.push(&trail, 3, true, false).len(), 1);
        assert!(d.push(&trail, 4, true, true).is_empty(), "loss: wait again");
        assert!(d.push(&[39 << 1, 1, 5], 5, true, false).is_empty(), "SEI alone is no picture");
        assert!(d.push(&[19 << 1, 1, 0xaf], 6, true, false).pop().unwrap().keyframe);
    }

    #[test]
    fn a_new_timestamp_ends_a_unit_and_bad_input_is_safe() {
        let mut d = Depacketizer::new();
        d.set_parameters(hex(VPS), hex(SPS), hex(PPS));
        assert!(d.push(&[19 << 1, 1, 0xaf], 10, false, false).is_empty());
        let au = d.push(&[1 << 1, 1, 0xd0], 20, false, false).pop().unwrap();
        assert_eq!(au.rtp_ts, 10);
        // An aggregation packet whose size runs past the end, a lone FU
        // middle, a reserved type: nothing panics.
        assert!(d.push(&[NAL_AP << 1, 1, 0, 50, 1], 30, true, false).len() <= 1);
        assert!(d.push(&fu(1, false, true, &[1]), 40, true, false).is_empty());
        assert!(d.push(&[55 << 1, 1, 0], 50, true, false).is_empty());
        assert!(d.push(&[], 60, true, false).is_empty());
    }
}
