//! RTP packets and the few RTCP packets the hub sends a camera: receiver
//! reports (so it keeps streaming) and picture loss indications (for a
//! keyframe at once).

/// An RTP packet's header fields and payload.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Packet<'a> {
    pub marker: bool,
    pub payload_type: u8,
    pub seq: u16,
    pub timestamp: u32,
    pub ssrc: u32,
    pub payload: &'a [u8],
}

impl<'a> Packet<'a> {
    pub fn parse(p: &'a [u8]) -> Option<Self> {
        let header = crate::srtp::rtp_header_len(p)?;
        let mut end = p.len();
        if p[0] & 0x20 != 0 {
            // Padding: its last byte says how much.
            let pad = usize::from(*p.last()?);
            end = end.checked_sub(pad).filter(|e| *e >= header)?;
        }
        Some(Self {
            marker: p[1] & 0x80 != 0,
            payload_type: p[1] & 0x7f,
            seq: u16::from_be_bytes([p[2], p[3]]),
            timestamp: u32::from_be_bytes([p[4], p[5], p[6], p[7]]),
            ssrc: u32::from_be_bytes([p[8], p[9], p[10], p[11]]),
            payload: &p[header..end],
        })
    }
}

/// An RTP packet's bytes (the fake camera sends them).
pub fn packet(marker: bool, payload_type: u8, seq: u16, timestamp: u32, ssrc: u32, payload: &[u8]) -> Vec<u8> {
    let mut p = Vec::with_capacity(12 + payload.len());
    p.push(0x80);
    p.push((u8::from(marker) << 7) | (payload_type & 0x7f));
    p.extend_from_slice(&seq.to_be_bytes());
    p.extend_from_slice(&timestamp.to_be_bytes());
    p.extend_from_slice(&ssrc.to_be_bytes());
    p.extend_from_slice(payload);
    p
}

/// An empty receiver report from `ssrc`.
pub fn receiver_report(ssrc: u32) -> Vec<u8> {
    let mut p = vec![0x80, 201, 0, 1];
    p.extend_from_slice(&ssrc.to_be_bytes());
    p
}

/// A receiver report followed by a picture loss indication about `media`.
pub fn picture_loss(ssrc: u32, media: u32) -> Vec<u8> {
    let mut p = receiver_report(ssrc);
    p.extend_from_slice(&[0x81, 206, 0, 2]);
    p.extend_from_slice(&ssrc.to_be_bytes());
    p.extend_from_slice(&media.to_be_bytes());
    p
}

/// A sender report (the fake camera's), `ntp` as 64-bit NTP time.
pub fn sender_report(ssrc: u32, ntp: u64, rtp_time: u32, packets: u32, octets: u32) -> Vec<u8> {
    let mut p = vec![0x80, 200, 0, 6];
    p.extend_from_slice(&ssrc.to_be_bytes());
    p.extend_from_slice(&ntp.to_be_bytes());
    p.extend_from_slice(&rtp_time.to_be_bytes());
    p.extend_from_slice(&packets.to_be_bytes());
    p.extend_from_slice(&octets.to_be_bytes());
    p
}

/// The RTCP packet types in a compound packet.
pub fn rtcp_types(p: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    let mut i = 0;
    while i + 4 <= p.len() {
        out.push(p[i + 1]);
        let words = usize::from(u16::from_be_bytes([p[i + 2], p[i + 3]]));
        i += 4 * (words + 1);
    }
    out
}

/// Whether a compound packet asks for a keyframe (PLI, or FIR).
pub fn wants_keyframe(p: &[u8]) -> bool {
    let mut i = 0;
    while i + 4 <= p.len() {
        let (fmt, pt) = (p[i] & 0x1f, p[i + 1]);
        if pt == 206 && (fmt == 1 || fmt == 4) {
            return true;
        }
        i += 4 * (usize::from(u16::from_be_bytes([p[i + 2], p[i + 3]])) + 1);
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn packets_round_trip() {
        let b = packet(true, 99, 7, 90_000, 42, b"abc");
        let p = Packet::parse(&b).unwrap();
        assert!(p.marker);
        assert_eq!(
            (p.payload_type, p.seq, p.timestamp, p.ssrc, p.payload),
            (99, 7, 90_000, 42, &b"abc"[..])
        );
        let mut padded = b.clone();
        padded[0] |= 0x20;
        padded.extend_from_slice(&[0, 0, 3]);
        assert_eq!(Packet::parse(&padded).unwrap().payload, b"abc");
        assert!(Packet::parse(&[0x80, 0]).is_none());
    }

    #[test]
    fn rtcp_compounds() {
        let p = picture_loss(1, 2);
        assert_eq!(rtcp_types(&p), vec![201, 206]);
        assert!(wants_keyframe(&p));
        assert!(!wants_keyframe(&receiver_report(1)));
        assert_eq!(rtcp_types(&sender_report(1, 2, 3, 4, 5)), vec![200]);
    }
}
