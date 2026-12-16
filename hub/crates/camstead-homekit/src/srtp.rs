//! SRTP and SRTCP with AES_CM_128_HMAC_SHA1_80 or AES_256_CM_HMAC_SHA1_80
//! (RFC 3711, RFC 6188), the suites HAP cameras use: session keys derived
//! from the master key and salt (key derivation rate 0), AES in counter
//! mode, a 10-byte HMAC-SHA1 tag, the rollover counter guessed from the
//! sequence numbers. Checked against RFC 3711's appendix B.

use aws_lc_rs::cipher::{AES_128, AES_256, EncryptingKey, EncryptionContext, UnboundCipherKey};
use aws_lc_rs::hmac;
use aws_lc_rs::iv::FixedLength;

const TAG: usize = 10;

/// Derives `len` bytes with `label` from the master key and salt (RFC 3711
/// §4.3.1, `r = 0`): AES-CM of `salt XOR (label << 48)`.
fn derive(master_key: &[u8], master_salt: &[u8], label: u8, len: usize) -> Vec<u8> {
    let mut iv = [0u8; 16];
    iv[..14].copy_from_slice(&master_salt[..14]);
    iv[7] ^= label;
    let mut out = vec![0u8; len];
    ctr(master_key, iv, &mut out);
    out
}

/// AES-CTR over `data` in place, from `iv`.
fn ctr(key: &[u8], iv: [u8; 16], data: &mut [u8]) {
    let alg = if key.len() == 32 { &AES_256 } else { &AES_128 };
    let k = EncryptingKey::ctr(UnboundCipherKey::new(alg, key).expect("an AES key")).expect("CTR");
    k.less_safe_encrypt(data, EncryptionContext::Iv128(FixedLength::from(iv)))
        .expect("CTR never fails");
}

/// The session keys of one direction (RTP and RTCP).
#[derive(Clone)]
struct SessionKeys {
    key: Vec<u8>,
    salt: [u8; 14],
    auth: hmac::Key,
}

impl SessionKeys {
    fn new(master_key: &[u8], master_salt: &[u8], labels: (u8, u8, u8)) -> Self {
        let key = derive(master_key, master_salt, labels.0, master_key.len());
        let auth = derive(master_key, master_salt, labels.1, 20);
        let salt: [u8; 14] = derive(master_key, master_salt, labels.2, 14).try_into().expect("14 bytes");
        Self {
            key,
            salt,
            auth: hmac::Key::new(hmac::HMAC_SHA1_FOR_LEGACY_USE_ONLY, &auth),
        }
    }

    /// The IV for `ssrc` and packet `index` (48 bits).
    fn iv(&self, ssrc: u32, index: u64) -> [u8; 16] {
        let mut iv = [0u8; 16];
        iv[..14].copy_from_slice(&self.salt);
        for (i, b) in ssrc.to_be_bytes().iter().enumerate() {
            iv[4 + i] ^= b;
        }
        for (i, b) in index.to_be_bytes()[2..].iter().enumerate() {
            iv[8 + i] ^= b;
        }
        iv
    }

    fn tag(&self, parts: &[&[u8]]) -> [u8; TAG] {
        let mut ctx = hmac::Context::with_key(&self.auth);
        for p in parts {
            ctx.update(p);
        }
        let full = ctx.sign();
        let mut out = [0u8; TAG];
        out.copy_from_slice(&full.as_ref()[..TAG]);
        out
    }
}

/// The length of an RTP header, its CSRCs and extension included.
pub fn rtp_header_len(p: &[u8]) -> Option<usize> {
    if p.len() < 12 || p[0] >> 6 != 2 {
        return None;
    }
    let mut n = 12 + 4 * usize::from(p[0] & 0x0f);
    if p[0] & 0x10 != 0 {
        let words = usize::from(u16::from_be_bytes([*p.get(n + 2)?, *p.get(n + 3)?]));
        n += 4 + 4 * words;
    }
    (n <= p.len()).then_some(n)
}

/// One direction of an SRTP session (one master key and salt).
pub struct Context {
    rtp: SessionKeys,
    rtcp: SessionKeys,
    /// Receiving: the rollover counter and highest sequence number seen.
    roc: u32,
    last_seq: Option<u16>,
    /// Sending RTP: our own rollover counter.
    send_roc: u32,
    send_last: Option<u16>,
    /// Sending RTCP: its index.
    rtcp_index: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum SrtpError {
    #[error("too short")]
    Short,
    #[error("its tag doesn't check out")]
    Tag,
}

impl Context {
    /// `master_key` 16 bytes (AES-128) or 32 (AES-256), `master_salt` 14.
    pub fn new(master_key: &[u8], master_salt: &[u8]) -> Option<Self> {
        if !matches!(master_key.len(), 16 | 32) || master_salt.len() != 14 {
            return None;
        }
        Some(Self {
            rtp: SessionKeys::new(master_key, master_salt, (0, 1, 2)),
            rtcp: SessionKeys::new(master_key, master_salt, (3, 4, 5)),
            roc: 0,
            last_seq: None,
            send_roc: 0,
            send_last: None,
            rtcp_index: 0,
        })
    }

    /// The rollover counter a received `seq` belongs to (RFC 3711 §3.3.1).
    fn guess(&self, seq: u16) -> u32 {
        let Some(s_l) = self.last_seq else { return self.roc };
        if s_l < 32768 {
            if i32::from(seq) - i32::from(s_l) > 32768 {
                self.roc.wrapping_sub(1)
            } else {
                self.roc
            }
        } else if i32::from(s_l) - 32768 > i32::from(seq) {
            self.roc.wrapping_add(1)
        } else {
            self.roc
        }
    }

    /// A received SRTP packet's RTP packet (header and plain payload).
    pub fn unprotect_rtp(&mut self, packet: &[u8]) -> Result<Vec<u8>, SrtpError> {
        if packet.len() < 12 + TAG {
            return Err(SrtpError::Short);
        }
        let (body, tag) = packet.split_at(packet.len() - TAG);
        let header = rtp_header_len(body).ok_or(SrtpError::Short)?;
        let seq = u16::from_be_bytes([body[2], body[3]]);
        let ssrc = u32::from_be_bytes([body[8], body[9], body[10], body[11]]);
        let roc = self.guess(seq);
        if self.rtp.tag(&[body, &roc.to_be_bytes()]) != tag {
            return Err(SrtpError::Tag);
        }
        let index = (u64::from(roc) << 16) | u64::from(seq);
        let mut out = body.to_vec();
        ctr(&self.rtp.key, self.rtp.iv(ssrc, index), &mut out[header..]);
        // Accepted: move the window forward.
        match self.last_seq {
            None => self.last_seq = Some(seq),
            Some(_) if roc == self.roc.wrapping_add(1) => {
                self.roc = roc;
                self.last_seq = Some(seq);
            }
            Some(s_l) if roc == self.roc && seq > s_l => self.last_seq = Some(seq),
            _ => {}
        }
        Ok(out)
    }

    /// An RTP packet as SRTP (the fake camera sends them).
    pub fn protect_rtp(&mut self, packet: &[u8]) -> Vec<u8> {
        let header = rtp_header_len(packet).unwrap_or(12.min(packet.len()));
        let seq = u16::from_be_bytes([packet[2], packet[3]]);
        let ssrc = u32::from_be_bytes([packet[8], packet[9], packet[10], packet[11]]);
        if self.send_last.is_some_and(|l| seq < l && l - seq > 32768) {
            self.send_roc = self.send_roc.wrapping_add(1);
        }
        self.send_last = Some(seq);
        let index = (u64::from(self.send_roc) << 16) | u64::from(seq);
        let mut out = packet.to_vec();
        ctr(&self.rtp.key, self.rtp.iv(ssrc, index), &mut out[header..]);
        let tag = self.rtp.tag(&[&out, &self.send_roc.to_be_bytes()]);
        out.extend_from_slice(&tag);
        out
    }

    /// An RTCP compound packet as SRTCP: the first 8 bytes stay clear,
    /// then `E | index` and the tag.
    pub fn protect_rtcp(&mut self, packet: &[u8]) -> Vec<u8> {
        let ssrc = u32::from_be_bytes([packet[4], packet[5], packet[6], packet[7]]);
        let index = self.rtcp_index & 0x7fff_ffff;
        self.rtcp_index = self.rtcp_index.wrapping_add(1);
        let mut out = packet.to_vec();
        ctr(&self.rtcp.key, self.rtcp.iv(ssrc, u64::from(index)), &mut out[8..]);
        out.extend_from_slice(&(0x8000_0000 | index).to_be_bytes());
        let tag = self.rtcp.tag(&[&out]);
        out.extend_from_slice(&tag);
        out
    }

    /// A received SRTCP packet's RTCP.
    pub fn unprotect_rtcp(&mut self, packet: &[u8]) -> Result<Vec<u8>, SrtpError> {
        if packet.len() < 8 + 4 + TAG {
            return Err(SrtpError::Short);
        }
        let (body, tag) = packet.split_at(packet.len() - TAG);
        if self.rtcp.tag(&[body]) != tag {
            return Err(SrtpError::Tag);
        }
        let (rtcp, e_index) = body.split_at(body.len() - 4);
        let e_index = u32::from_be_bytes([e_index[0], e_index[1], e_index[2], e_index[3]]);
        let mut out = rtcp.to_vec();
        if e_index & 0x8000_0000 != 0 {
            let ssrc = u32::from_be_bytes([rtcp[4], rtcp[5], rtcp[6], rtcp[7]]);
            ctr(&self.rtcp.key, self.rtcp.iv(ssrc, u64::from(e_index & 0x7fff_ffff)), &mut out[8..]);
        }
        Ok(out)
    }
}

/// Whether a datagram on an RTP port is RTCP (RFC 5761: payload types
/// 192–223 in the second byte).
pub fn is_rtcp(p: &[u8]) -> bool {
    p.len() >= 2 && (192..=223).contains(&p[1])
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hx(s: &str) -> Vec<u8> {
        hex::decode(s).unwrap()
    }

    /// RFC 3711 appendix B.3: the session keys from a master key and salt.
    #[test]
    fn key_derivation_vectors() {
        let mk = hx("E1F97A0D3E018BE0D64FA32C06DE4139");
        let ms = hx("0EC675AD498AFEEBB6960B3AABE6");
        assert_eq!(derive(&mk, &ms, 0, 16), hx("C61E7A93744F39EE10734AFE3FF7A087"));
        assert_eq!(derive(&mk, &ms, 2, 14), hx("30CBBC08863D8C85D49DB34A9AE1"));
        assert_eq!(derive(&mk, &ms, 1, 20), hx("CEBE321F6FF7716B6FD4AB49AF256A156D38BAA4"));
    }

    /// RFC 3711 appendix B.2: AES-CM's keystream.
    #[test]
    fn keystream_vectors() {
        let mut ks = [0u8; 32];
        ctr(
            &hx("2B7E151628AED2A6ABF7158809CF4F3C"),
            hx("F0F1F2F3F4F5F6F7F8F9FAFBFCFD0000").try_into().unwrap(),
            &mut ks,
        );
        assert_eq!(ks.to_vec(), hx("E03EAD0935C95E80E166B16DD92B4EB4D23513162B02D0F72A43A2FE4A5F97AB"));
    }

    fn rtp(seq: u16, payload: &[u8]) -> Vec<u8> {
        let mut p = vec![0x80, 99];
        p.extend_from_slice(&seq.to_be_bytes());
        p.extend_from_slice(&1234u32.to_be_bytes());
        p.extend_from_slice(&0xabcd_0001u32.to_be_bytes());
        p.extend_from_slice(payload);
        p
    }

    #[test]
    fn rtp_round_trips_across_a_rollover_and_tampering_fails() {
        let (key, salt) = ([7u8; 16], [9u8; 14]);
        let mut tx = Context::new(&key, &salt).unwrap();
        let mut rx = Context::new(&key, &salt).unwrap();
        for seq in (65530u16..=65535).chain(0..5) {
            let plain = rtp(seq, &[seq as u8; 40]);
            let wire = tx.protect_rtp(&plain);
            assert_ne!(&wire[12..52], &plain[12..]);
            assert_eq!(rx.unprotect_rtp(&wire).unwrap(), plain, "seq {seq}");
        }
        assert_eq!(rx.roc, 1);
        let mut wire = tx.protect_rtp(&rtp(5, b"x"));
        wire[13] ^= 1;
        assert_eq!(rx.unprotect_rtp(&wire), Err(SrtpError::Tag));
        // Another key: refused.
        let mut other = Context::new(&[8u8; 16], &salt).unwrap();
        assert_eq!(other.unprotect_rtp(&tx.protect_rtp(&rtp(6, b"y"))), Err(SrtpError::Tag));
        assert!(Context::new(&[0; 15], &salt).is_none());
    }

    #[test]
    fn rtcp_round_trips() {
        let (key, salt) = ([1u8; 32], [2u8; 14]);
        let mut tx = Context::new(&key, &salt).unwrap();
        let mut rx = Context::new(&key, &salt).unwrap();
        let rr = [0x80, 201, 0, 1, 0, 0, 0, 42];
        let mut pli = rr.to_vec();
        pli.extend_from_slice(&[0x81, 206, 0, 2, 0, 0, 0, 42, 0, 0, 0, 7]);
        let wire = tx.protect_rtcp(&pli);
        assert!(is_rtcp(&wire));
        assert_eq!(rx.unprotect_rtcp(&wire).unwrap(), pli);
        assert!(!is_rtcp(&rtp(1, b"")));
    }
}
