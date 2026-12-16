//! The encrypted HAP session after pair-verify: frames of at most 1024
//! plaintext bytes, each `length (u16 LE) | ciphertext | tag`, the length
//! as associated data, ChaCha20-Poly1305 keyed per direction with a nonce
//! that counts the frames.

use bytes::{Buf, BytesMut};

use crate::crypto;

/// The most plaintext one frame carries.
pub const FRAME: usize = 1024;
const TAG: usize = 16;

/// The two directions' keys.
#[derive(Clone)]
pub struct Keys {
    pub send: [u8; 32],
    pub recv: [u8; 32],
}

impl Keys {
    /// From pair-verify's shared secret, for the controller (the hub).
    pub fn controller(shared: &[u8; 32]) -> Self {
        Self {
            send: crypto::hkdf(shared, "Control-Salt", "Control-Write-Encryption-Key"),
            recv: crypto::hkdf(shared, "Control-Salt", "Control-Read-Encryption-Key"),
        }
    }

    /// The same session from the accessory's side (the fake).
    pub fn accessory(shared: &[u8; 32]) -> Self {
        let c = Self::controller(shared);
        Self {
            send: c.recv,
            recv: c.send,
        }
    }

    pub fn split(self) -> (Sealer, Opener) {
        (
            Sealer { key: self.send, count: 0 },
            Opener {
                key: self.recv,
                count: 0,
                buf: BytesMut::new(),
            },
        )
    }
}

/// Seals what one side sends.
pub struct Sealer {
    key: [u8; 32],
    count: u64,
}

impl Sealer {
    pub fn seal(&mut self, plain: &[u8]) -> Vec<u8> {
        let mut out = Vec::with_capacity(plain.len() + (plain.len() / FRAME + 1) * (2 + TAG));
        for chunk in plain.chunks(FRAME) {
            let len = (chunk.len() as u16).to_le_bytes();
            out.extend_from_slice(&len);
            out.extend_from_slice(&crypto::seal(&self.key, crypto::counter_nonce(self.count), &len, chunk));
            self.count += 1;
        }
        out
    }
}

/// Opens what the other side sends, frame by frame.
pub struct Opener {
    key: [u8; 32],
    count: u64,
    buf: BytesMut,
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("a frame that doesn't decrypt (the session's keys disagree)")]
pub struct FrameError;

impl Opener {
    pub fn push(&mut self, bytes: &[u8]) {
        self.buf.extend_from_slice(bytes);
    }

    /// The next whole frame's plaintext; `Ok(None)` until one is there.
    pub fn next_frame(&mut self) -> Result<Option<Vec<u8>>, FrameError> {
        if self.buf.len() < 2 {
            return Ok(None);
        }
        let len = usize::from(u16::from_le_bytes([self.buf[0], self.buf[1]]));
        if len > FRAME {
            return Err(FrameError);
        }
        if self.buf.len() < 2 + len + TAG {
            return Ok(None);
        }
        let aad = [self.buf[0], self.buf[1]];
        let plain = crypto::open(&self.key, crypto::counter_nonce(self.count), &aad, &self.buf[2..2 + len + TAG]).ok_or(FrameError)?;
        self.count += 1;
        self.buf.advance(2 + len + TAG);
        Ok(Some(plain))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn both_sides_agree_across_frames() {
        let shared = [7u8; 32];
        let (mut c_seal, mut c_open) = Keys::controller(&shared).split();
        let (mut a_seal, mut a_open) = Keys::accessory(&shared).split();
        let big = vec![0x5a; 2500];
        let wire = c_seal.seal(&big);
        assert_eq!(wire.len(), 2500 + 3 * (2 + TAG));
        let mut got = Vec::new();
        for piece in wire.chunks(100) {
            a_open.push(piece);
            while let Some(p) = a_open.next_frame().unwrap() {
                got.extend(p);
            }
        }
        assert_eq!(got, big);
        c_open.push(&a_seal.seal(b"EVENT/1.0 200 OK\r\n\r\n"));
        assert_eq!(c_open.next_frame().unwrap().unwrap(), b"EVENT/1.0 200 OK\r\n\r\n");
        // A frame sealed with the wrong count fails.
        let mut other = Keys::controller(&shared).split().0;
        a_open.push(&other.seal(b"x"));
        assert_eq!(a_open.next_frame(), Err(FrameError));
    }
}
