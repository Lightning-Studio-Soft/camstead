//! H.264 SPS repair.
//!
//! Some cameras send an SPS whose VUI is cut short (the E1 Pro's sub stream
//! stops in the middle of `time_scale`). FFmpeg shrugs, but WebRTC's receiver
//! runs every incoming SPS through its VUI rewriter and drops the parameter
//! sets when that fails, so the browser never decodes a frame and asks for
//! keyframes forever.
//!
//! [`sanitize`] keeps every VUI section that parses completely (aspect
//! ratio, colour/full-range flags, chroma location, …) and switches off the
//! sections that are truncated, producing a well-formed SPS.

/// Profiles whose SPS carries chroma format / bit depth / scaling lists.
const HIGH_PROFILES: [u8; 13] = [100, 110, 122, 244, 44, 83, 86, 118, 128, 138, 139, 134, 135];

pub(crate) struct Reader<'a> {
    data: &'a [u8],
    pos: usize, // in bits
    limit: usize,
}

impl<'a> Reader<'a> {
    #[cfg(test)]
    fn new(data: &'a [u8]) -> Self {
        Self {
            data,
            pos: 0,
            limit: data.len() * 8,
        }
    }

    /// A reader that stops at the RBSP stop bit (the last 1 bit, after
    /// dropping trailing zero bytes), the way decoders delimit an SPS.
    pub(crate) fn up_to_stop_bit(data: &'a [u8]) -> Self {
        let end = data.iter().rposition(|b| *b != 0).map_or(0, |i| i + 1);
        let limit = match data[..end].last() {
            Some(last) => (end - 1) * 8 + (7 - last.trailing_zeros() as usize),
            None => 0,
        };
        Self { data, pos: 0, limit }
    }

    pub(crate) fn bit(&mut self) -> Option<u32> {
        if self.pos >= self.limit {
            return None;
        }
        let byte = *self.data.get(self.pos / 8)?;
        let b = (byte >> (7 - (self.pos % 8))) & 1;
        self.pos += 1;
        Some(u32::from(b))
    }

    pub(crate) fn bits(&mut self, n: u32) -> Option<u32> {
        let mut v = 0u32;
        for _ in 0..n {
            v = (v << 1) | self.bit()?;
        }
        Some(v)
    }

    pub(crate) fn ue(&mut self) -> Option<u32> {
        let mut zeros = 0;
        while self.bit()? == 0 {
            zeros += 1;
            if zeros > 31 {
                return None;
            }
        }
        if zeros == 0 {
            return Some(0);
        }
        Some((1u32 << zeros) - 1 + self.bits(zeros)?)
    }

    pub(crate) fn se(&mut self) -> Option<i32> {
        let k = self.ue()?;
        Some(if k % 2 == 1 { k.div_ceil(2) as i32 } else { -((k / 2) as i32) })
    }
}

struct Writer {
    out: Vec<u8>,
    nbits: usize,
}

impl Writer {
    fn new() -> Self {
        Self { out: Vec::new(), nbits: 0 }
    }

    fn bit(&mut self, b: u32) {
        if self.nbits.is_multiple_of(8) {
            self.out.push(0);
        }
        if b & 1 == 1 {
            let last = self.out.last_mut().expect("pushed above");
            *last |= 1 << (7 - (self.nbits % 8));
        }
        self.nbits += 1;
    }

    fn copy_bits(&mut self, src: &[u8], from: usize, to: usize) {
        for pos in from..to {
            self.bit(u32::from((src[pos / 8] >> (7 - (pos % 8))) & 1));
        }
    }

    /// rbsp_trailing_bits: a 1, then zeros to the byte boundary.
    fn trailing(&mut self) {
        self.bit(1);
        while !self.nbits.is_multiple_of(8) {
            self.bit(0);
        }
    }
}

/// RBSP from a NAL unit: emulation prevention bytes (`00 00 03`) removed.
pub(crate) fn unescape(nal: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(nal.len());
    let mut zeros = 0;
    for &b in nal {
        if zeros >= 2 && b == 3 {
            zeros = 0;
            continue;
        }
        zeros = if b == 0 { zeros + 1 } else { 0 };
        out.push(b);
    }
    out
}

fn escape(rbsp: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(rbsp.len() + 4);
    let mut zeros = 0;
    for &b in rbsp {
        if zeros >= 2 && b <= 3 {
            out.push(3);
            zeros = 0;
        }
        zeros = if b == 0 { zeros + 1 } else { 0 };
        out.push(b);
    }
    out
}

fn skip_scaling_list(r: &mut Reader<'_>, size: usize) -> Option<()> {
    let (mut last, mut next) = (8i32, 8i32);
    for _ in 0..size {
        if next != 0 {
            let delta = r.se()?;
            next = (last + delta + 256) % 256;
        }
        last = if next == 0 { last } else { next };
    }
    Some(())
}

fn skip_hrd(r: &mut Reader<'_>) -> Option<()> {
    let cpb_cnt = r.ue()? + 1;
    r.bits(4)?; // bit_rate_scale
    r.bits(4)?; // cpb_size_scale
    for _ in 0..cpb_cnt.min(32) {
        r.ue()?; // bit_rate_value_minus1
        r.ue()?; // cpb_size_value_minus1
        r.bit()?; // cbr_flag
    }
    r.bits(5)?; // initial_cpb_removal_delay_length_minus1
    r.bits(5)?; // cpb_removal_delay_length_minus1
    r.bits(5)?; // dpb_output_delay_length_minus1
    r.bits(5)?; // time_offset_length
    Some(())
}

/// Parse up to the VUI flag; returns the bit position of `vui_parameters_present_flag`.
fn parse_to_vui(r: &mut Reader<'_>) -> Option<usize> {
    r.bits(8)?; // NAL header
    let profile_idc = r.bits(8)? as u8;
    r.bits(16)?; // constraint flags + level_idc
    r.ue()?; // seq_parameter_set_id
    if HIGH_PROFILES.contains(&profile_idc) {
        let chroma_format_idc = r.ue()?;
        if chroma_format_idc == 3 {
            r.bit()?; // separate_colour_plane_flag
        }
        r.ue()?; // bit_depth_luma_minus8
        r.ue()?; // bit_depth_chroma_minus8
        r.bit()?; // qpprime_y_zero_transform_bypass_flag
        if r.bit()? == 1 {
            let lists = if chroma_format_idc == 3 { 12 } else { 8 };
            for i in 0..lists {
                if r.bit()? == 1 {
                    skip_scaling_list(r, if i < 6 { 16 } else { 64 })?;
                }
            }
        }
    }
    r.ue()?; // log2_max_frame_num_minus4
    match r.ue()? {
        0 => {
            r.ue()?; // log2_max_pic_order_cnt_lsb_minus4
        }
        1 => {
            r.bit()?;
            r.se()?;
            r.se()?;
            let n = r.ue()?;
            for _ in 0..n.min(256) {
                r.se()?;
            }
        }
        _ => {}
    }
    r.ue()?; // max_num_ref_frames
    r.bit()?; // gaps_in_frame_num_value_allowed_flag
    r.ue()?; // pic_width_in_mbs_minus1
    r.ue()?; // pic_height_in_map_units_minus1
    if r.bit()? == 0 {
        r.bit()?; // mb_adaptive_frame_field_flag
    }
    r.bit()?; // direct_8x8_inference_flag
    if r.bit()? == 1 {
        for _ in 0..4 {
            r.ue()?; // frame_crop_*_offset
        }
    }
    Some(r.pos)
}

/// The VUI fields in order; each section starts with a presence flag
/// (`LowDelay` is the single `low_delay_hrd_flag`, present only after an HRD).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Section {
    AspectRatio,
    Overscan,
    VideoSignal,
    ChromaLoc,
    Timing,
    NalHrd,
    VclHrd,
    LowDelay,
    PicStruct,
    BitstreamRestriction,
}

const SECTIONS: [Section; 10] = [
    Section::AspectRatio,
    Section::Overscan,
    Section::VideoSignal,
    Section::ChromaLoc,
    Section::Timing,
    Section::NalHrd,
    Section::VclHrd,
    Section::LowDelay,
    Section::PicStruct,
    Section::BitstreamRestriction,
];

/// Where the VUI breaks off: rewrite from bit `pos` (the start of section
/// `at`). `nal_hrd`/`vcl_hrd` say whether those HRDs were present (and
/// complete) before the break.
#[derive(Debug)]
struct Truncation {
    at: Section,
    pos: usize,
    nal_hrd: bool,
    vcl_hrd: bool,
}

fn walk_vui(r: &mut Reader<'_>) -> Result<(), Truncation> {
    let (mut nal_hrd, mut vcl_hrd) = (false, false);
    for sec in SECTIONS {
        let pos = r.pos;
        let fail = |nal_hrd, vcl_hrd| Truncation {
            at: sec,
            pos,
            nal_hrd,
            vcl_hrd,
        };
        if sec == Section::LowDelay {
            if nal_hrd || vcl_hrd {
                r.bit().ok_or_else(|| fail(nal_hrd, vcl_hrd))?;
            }
            continue;
        }
        let present = r.bit().ok_or_else(|| fail(nal_hrd, vcl_hrd))? == 1;
        if !present {
            continue;
        }
        let ok = match sec {
            Section::AspectRatio => r.bits(8).and_then(|idc| if idc == 255 { r.bits(32).map(|_| ()) } else { Some(()) }),
            Section::Overscan => r.bit().map(|_| ()),
            Section::VideoSignal => r
                .bits(4)
                .and_then(|_| if r.bit()? == 1 { r.bits(24).map(|_| ()) } else { Some(()) }),
            Section::ChromaLoc => r.ue().and_then(|_| r.ue()).map(|_| ()),
            Section::Timing => r.bits(32).and_then(|_| r.bits(32)).and_then(|_| r.bit()).map(|_| ()),
            Section::NalHrd | Section::VclHrd => skip_hrd(r),
            Section::PicStruct | Section::LowDelay => Some(()),
            Section::BitstreamRestriction => r.bit().and_then(|_| (0..6).try_for_each(|_| r.ue().map(|_| ()))),
        };
        ok.ok_or_else(|| fail(nal_hrd, vcl_hrd))?;
        match sec {
            Section::NalHrd => nal_hrd = true,
            Section::VclHrd => vcl_hrd = true,
            _ => {}
        }
    }
    Ok(())
}

/// The picture size an SPS describes, cropping applied (2026-10-17: a
/// camera's new resolution is known from its first keyframe, not from what
/// the hub last read of its encoder). `None` for anything this can't read.
pub fn dimensions(nal: &[u8]) -> Option<(u32, u32)> {
    if nal.first().map(|b| b & 0x1f) != Some(7) {
        return None;
    }
    let rbsp = unescape(nal);
    let mut r = Reader::up_to_stop_bit(&rbsp);
    r.bits(8)?; // NAL header
    let profile_idc = r.bits(8)? as u8;
    r.bits(16)?; // constraint flags + level_idc
    r.ue()?; // seq_parameter_set_id
    let (mut chroma_format_idc, mut separate_planes) = (1, 0);
    if HIGH_PROFILES.contains(&profile_idc) {
        chroma_format_idc = r.ue()?;
        if chroma_format_idc == 3 {
            separate_planes = r.bit()?;
        }
        r.ue()?; // bit_depth_luma_minus8
        r.ue()?; // bit_depth_chroma_minus8
        r.bit()?; // qpprime_y_zero_transform_bypass_flag
        if r.bit()? == 1 {
            let lists = if chroma_format_idc == 3 { 12 } else { 8 };
            for i in 0..lists {
                if r.bit()? == 1 {
                    skip_scaling_list(&mut r, if i < 6 { 16 } else { 64 })?;
                }
            }
        }
    }
    r.ue()?; // log2_max_frame_num_minus4
    match r.ue()? {
        0 => {
            r.ue()?;
        }
        1 => {
            r.bit()?;
            r.se()?;
            r.se()?;
            let n = r.ue()?;
            for _ in 0..n.min(256) {
                r.se()?;
            }
        }
        _ => {}
    }
    r.ue()?; // max_num_ref_frames
    r.bit()?; // gaps_in_frame_num_value_allowed_flag
    let width_mbs = r.ue()?.checked_add(1)?;
    let height_units = r.ue()?.checked_add(1)?;
    let frame_mbs_only = r.bit()?;
    if frame_mbs_only == 0 {
        r.bit()?; // mb_adaptive_frame_field_flag
    }
    r.bit()?; // direct_8x8_inference_flag
    let mut crop = [0u32; 4];
    if r.bit()? == 1 {
        for c in &mut crop {
            *c = r.ue()?;
        }
    }
    let mono = chroma_format_idc == 0 || separate_planes == 1;
    let (sub_w, sub_h) = match chroma_format_idc {
        1 => (2, 2),
        2 => (2, 1),
        _ => (1, 1),
    };
    let (unit_x, unit_y) = if mono { (1, 1) } else { (sub_w, sub_h) };
    let fields = 2 - frame_mbs_only;
    let width = width_mbs.checked_mul(16)?.checked_sub(unit_x * (crop[0].checked_add(crop[1])?))?;
    let height = (fields * height_units)
        .checked_mul(16)?
        .checked_sub(unit_y * fields * (crop[2].checked_add(crop[3])?))?;
    (width > 0 && height > 0).then_some((width, height))
}

/// The picture size of a keyframe (Annex B with its SPS), from that SPS.
pub fn keyframe_dimensions(annexb: &[u8]) -> Option<(u32, u32)> {
    crate::mp4::annexb_nals(annexb)
        .into_iter()
        .find(|n| n.first().map(|b| b & 0x1f) == Some(7))
        .and_then(dimensions)
}

/// How a picture's samples turn into colours, from its SPS's VUI
/// (`video_signal_type`): what a picture made from a keyframe needs
/// (`camstead-picture`, ADR 0106).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct VideoSignal {
    /// Samples span 0–255 (JPEG's range), not video's 16–235.
    pub full_range: bool,
    /// `matrix_coefficients` (ITU-T H.273): 1 is BT.709, 5 and 6 BT.601,
    /// 2 unspecified.
    pub matrix: u8,
}

impl VideoSignal {
    /// What an SPS without a video signal type means: video range, no matrix said.
    pub const UNSPECIFIED: Self = Self {
        full_range: false,
        matrix: 2,
    };
}

/// The video signal type an SPS states, or [`VideoSignal::UNSPECIFIED`]
/// when it states none (or its VUI stops before it, as the E1 Pro's sub
/// stream's does after it). `None` for anything that isn't an SPS this can read.
pub fn video_signal(nal: &[u8]) -> Option<VideoSignal> {
    if nal.first().map(|b| b & 0x1f) != Some(7) {
        return None;
    }
    let rbsp = unescape(nal);
    let mut r = Reader::up_to_stop_bit(&rbsp);
    parse_to_vui(&mut r)?;
    let read = |r: &mut Reader<'_>| -> Option<VideoSignal> {
        if r.bit()? == 0 {
            return None; // no VUI
        }
        if r.bit()? == 1 && r.bits(8)? == 255 {
            r.bits(32)?; // sar_width, sar_height
        }
        if r.bit()? == 1 {
            r.bit()?; // overscan_appropriate_flag
        }
        if r.bit()? == 0 {
            return None; // no video_signal_type
        }
        r.bits(3)?; // video_format
        let full_range = r.bit()? == 1;
        let matrix = if r.bit()? == 1 {
            r.bits(16)?; // colour_primaries, transfer_characteristics
            r.bits(8)? as u8
        } else {
            2
        };
        Some(VideoSignal { full_range, matrix })
    };
    Some(read(&mut r).unwrap_or(VideoSignal::UNSPECIFIED))
}

/// Returns a repaired SPS NAL (header byte included) if `nal` has a truncated
/// VUI, or `None` if it's fine (or not an SPS we understand — left untouched).
pub fn sanitize(nal: &[u8]) -> Option<Vec<u8>> {
    if nal.first().map(|b| b & 0x1f) != Some(7) {
        return None;
    }
    let rbsp = unescape(nal);
    let mut r = Reader::up_to_stop_bit(&rbsp);
    parse_to_vui(&mut r)?;
    if r.bit()? == 0 {
        return None; // no VUI
    }
    let t = match walk_vui(&mut r) {
        Ok(()) => return None,
        Err(t) => t,
    };

    // Keep everything before the broken section; write it and every later
    // section as absent.
    let mut w = Writer::new();
    w.copy_bits(&rbsp, 0, t.pos);
    let hrd_kept = (t.nal_hrd && t.at > Section::NalHrd) || (t.vcl_hrd && t.at > Section::VclHrd);
    for sec in SECTIONS.iter().copied().filter(|s| *s >= t.at) {
        if sec == Section::LowDelay && !hrd_kept {
            continue;
        }
        w.bit(0);
    }
    w.trailing();
    Some(escape(&w.out))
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

    /// The E1 Pro sub stream's SPS (2026-10-04): VUI cut off inside time_scale.
    const E1_SUB: &str = "67640033ac1514a0e010684000013d800018ce";

    #[test]
    fn reads_the_picture_size_cropping_included() {
        // The E1 Pro's sub stream (its VUI cut off doesn't matter here).
        assert_eq!(dimensions(&hex(E1_SUB)), Some((896, 512)));
        // ffmpeg's 640×360 High (2026-10-17): 23 macroblock rows, cropped by 8.
        let sps = hex("67640016acd940a02ff97011000003000100000300140f162d96");
        assert_eq!(dimensions(&sps), Some((640, 360)));
        let mut keyframe = vec![0, 0, 0, 1];
        keyframe.extend_from_slice(&sps);
        keyframe.extend_from_slice(&[0, 0, 0, 1, 0x68, 0xeb, 0xe3, 0xcb, 0x22, 0xc0, 0, 0, 0, 1, 0x65, 0x88]);
        assert_eq!(keyframe_dimensions(&keyframe), Some((640, 360)));
        // Not an SPS, or cut short: nothing.
        assert_eq!(dimensions(&[0x68, 0xeb]), None);
        assert_eq!(dimensions(&hex("67640016ac")), None);
    }

    #[test]
    fn reads_the_video_signal_type() {
        // x264 with nothing said (camstead-picture's testsrc2 fixtures).
        let plain = hex("6764000aacb2051bf26022000003000200000300281e244c90");
        assert_eq!(dimensions(&plain), Some((160, 90)));
        assert_eq!(video_signal(&plain), Some(VideoSignal::UNSPECIFIED));
        // Full range, BT.709 primaries, transfer and matrix.
        let hd = hex("674d400ad9028df93016e0202028000003000800000300a078913240");
        assert_eq!(
            video_signal(&hd),
            Some(VideoSignal {
                full_range: true,
                matrix: 1
            })
        );
        // The E1 Pro's sub stream: its VUI ends after the signal type.
        assert!(video_signal(&hex(E1_SUB)).is_some());
        // Not an SPS.
        assert_eq!(video_signal(&[0x68, 0xce, 0x3c, 0x80]), None);
    }

    #[test]
    fn repairs_the_e1_pro_sub_sps() {
        let fixed = sanitize(&hex(E1_SUB)).expect("needs repair");
        // The repaired SPS parses completely, keeps the same header and size fields…
        let rbsp = unescape(&fixed);
        let mut r = Reader::up_to_stop_bit(&rbsp);
        parse_to_vui(&mut r).unwrap();
        assert_eq!(r.bit(), Some(1), "VUI kept");
        assert!(walk_vui(&mut r).is_ok(), "VUI is complete now");
        assert_eq!(&fixed[..4], &hex(E1_SUB)[..4]);
        // …and is stable: sanitizing again changes nothing.
        assert_eq!(sanitize(&fixed), None);
    }

    #[test]
    fn repairs_it_with_a_trailing_zero_byte_too() {
        // As it arrives over RTP: one trailing zero byte after the stop bit.
        let mut nal = hex(E1_SUB);
        nal.push(0);
        let fixed = sanitize(&nal).expect("needs repair");
        assert_eq!(sanitize(&fixed), None);
    }

    #[test]
    fn leaves_good_sps_alone() {
        // 640x480 baseline, no VUI.
        assert_eq!(sanitize(&hex("6742c01eda02802dd080")), None);
        // Not an SPS.
        assert_eq!(sanitize(&[0x68, 0xce, 0x3c, 0x80]), None);
    }

    #[test]
    fn emulation_prevention_round_trips() {
        let raw = [0x00, 0x00, 0x01, 0x05, 0x00, 0x00, 0x00];
        assert_eq!(unescape(&escape(&raw)), raw);
        assert_eq!(escape(&[0, 0, 1]), vec![0, 0, 3, 1]);
    }

    #[test]
    fn exp_golomb() {
        // 1 → 0, 010 → 1, 011 → 2, 00100 → 3
        let mut r = Reader::new(&[0b1010_0110, 0b0100_0000]);
        assert_eq!(r.ue(), Some(0));
        assert_eq!(r.ue(), Some(1));
        assert_eq!(r.ue(), Some(2));
        assert_eq!(r.ue(), Some(3));
    }
}
