//! Talk: the hub's 8 kHz speech to the camera's speaker as G.711 A-law over
//! `POST /cgi-bin/audio.cgi?action=postAudio&httptype=singlepart&channel=N`
//! (HTTP API §4.3.3): one endless request (`Content-Length: 9999999`), the
//! audio as it comes, the connection closed to stop. Sent in 1024-byte
//! pieces (128 ms), which Scrypted found Dahua doorbells prefer.
//!
//! A doorbell has one talk channel and shows a call while it's held, so it
//! is opened only while someone talks (the hub's talk lease).

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use async_trait::async_trait;
use bytes::Bytes;
use camstead_core::driver::{DriverError, TalkSink};
use reqwest::Method;
use reqwest::header::{AUTHORIZATION, CONTENT_LENGTH, CONTENT_TYPE};
use tokio::sync::mpsc;
use tracing::{debug, info};

use crate::client::{Client, Error};

/// What one upload carries before the camera's own limit matters.
const ENDLESS: &str = "9999999";
const PIECE: usize = 1024;

/// ITU-T G.711 A-law, from 16-bit linear PCM (the classic segment encoder).
pub fn alaw(pcm: i16) -> u8 {
    const SEG_END: [i32; 8] = [0x1f, 0x3f, 0x7f, 0xff, 0x1ff, 0x3ff, 0x7ff, 0xfff];
    let mut v = i32::from(pcm) >> 3;
    let mask: i32 = if v >= 0 {
        0xd5
    } else {
        v = -v - 1;
        0x55
    };
    let Some(seg) = SEG_END.iter().position(|&end| v <= end) else {
        return (0x7f ^ mask) as u8;
    };
    let seg = seg as i32;
    let mantissa = if seg < 2 { (v >> 1) & 0x0f } else { (v >> seg) & 0x0f };
    (((seg << 4) | mantissa) ^ mask) as u8
}

/// The camera's speaker, while someone talks.
pub struct DahuaTalk {
    tx: Option<mpsc::Sender<Bytes>>,
    pending: Vec<u8>,
    ended: Arc<AtomicBool>,
    task: tokio::task::JoinHandle<()>,
}

impl DahuaTalk {
    /// `channel`: the audio channel, 1-based.
    pub async fn open(client: Arc<Client>, channel: u32) -> Result<Self, Error> {
        let pq = format!("/cgi-bin/audio.cgi?action=postAudio&httptype=singlepart&channel={channel}");
        let (url, header) = client.fresh_authorization(&Method::POST, &pq).await?;
        let (tx, rx) = mpsc::channel::<Bytes>(16);
        let body = reqwest::Body::wrap_stream(futures::stream::unfold(rx, |mut rx| async move {
            rx.recv().await.map(|b| (Ok::<_, std::io::Error>(b), rx))
        }));
        let mut request = client
            .long_http()
            .post(url)
            .header(CONTENT_TYPE, "Audio/G.711A")
            .header(CONTENT_LENGTH, ENDLESS)
            .body(body);
        if let Some(h) = header {
            request = request.header(AUTHORIZATION, h);
        }
        let ended = Arc::new(AtomicBool::new(false));
        let done = Arc::clone(&ended);
        let task = tokio::spawn(async move {
            match request.send().await {
                // The camera answers when the talk ends (or at once: a
                // refused login, a speaker that's busy).
                Ok(resp) => match client.note_answer(resp).await {
                    Ok(r) => debug!(status = %r.status(), "talk: the camera ended it"),
                    Err(e) => info!("talk: the camera didn't take it: {e}"),
                },
                Err(e) => debug!("talk: the upload ended ({e})"),
            }
            done.store(true, Ordering::SeqCst);
        });
        Ok(Self {
            tx: Some(tx),
            pending: Vec::with_capacity(PIECE * 2),
            ended,
            task,
        })
    }

    async fn send_piece(&mut self, piece: Bytes) -> Result<(), DriverError> {
        let tx = self.tx.as_ref().ok_or_else(|| DriverError::Offline("talk closed".into()))?;
        match tokio::time::timeout(Duration::from_secs(1), tx.send(piece)).await {
            Ok(Ok(())) => Ok(()),
            _ => Err(DriverError::Offline("the camera's speaker stopped taking audio".into())),
        }
    }
}

#[async_trait]
impl TalkSink for DahuaTalk {
    fn sample_rate(&self) -> u32 {
        8000
    }

    async fn send_pcm(&mut self, samples: &[i16]) -> Result<(), DriverError> {
        if self.ended.load(Ordering::SeqCst) {
            return Err(DriverError::Offline("the camera ended the talk".into()));
        }
        self.pending.extend(samples.iter().map(|s| alaw(*s)));
        while self.pending.len() >= PIECE {
            let piece = Bytes::copy_from_slice(&self.pending[..PIECE]);
            self.pending.drain(..PIECE);
            self.send_piece(piece).await?;
        }
        Ok(())
    }

    async fn close(&mut self) {
        if !self.pending.is_empty() && !self.ended.load(Ordering::SeqCst) {
            let rest = Bytes::from(std::mem::take(&mut self.pending));
            let _ = self.send_piece(rest).await;
        }
        // Let the upload take what's queued before the body ends: ended short
        // of its length, the connection closes (which is how a Dahua talk
        // stops) and anything not yet written is lost.
        if let Some(tx) = &self.tx {
            for _ in 0..25 {
                if tx.capacity() == tx.max_capacity() || self.ended.load(Ordering::SeqCst) {
                    break;
                }
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        self.tx = None;
        if tokio::time::timeout(Duration::from_millis(500), &mut self.task).await.is_err() {
            self.task.abort();
        }
    }
}

impl Drop for DahuaTalk {
    fn drop(&mut self) {
        self.task.abort();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// G.711's A-law expansion, to check the encoder against.
    fn expand(a: u8) -> i32 {
        let a = a ^ 0x55;
        let seg = i32::from((a & 0x70) >> 4);
        let mut t = i32::from(a & 0x0f) << 4;
        t = match seg {
            0 => t + 8,
            1 => t + 0x108,
            s => (t + 0x108) << (s - 1),
        };
        if a & 0x80 != 0 { t } else { -t }
    }

    #[test]
    fn a_law_matches_g711() {
        assert_eq!(alaw(0), 0xd5);
        assert_eq!(alaw(i16::MAX), 0xaa);
        assert_eq!(alaw(i16::MIN), 0x2a);
        assert_eq!(alaw(-1), 0x55);
        // Every value comes back within its segment's step.
        for pcm in (i16::MIN..=i16::MAX).step_by(97) {
            let back = expand(alaw(pcm));
            let step = (i32::from(pcm).abs() / 16).max(32);
            assert!((back - i32::from(pcm)).abs() <= step, "{pcm} → {back}");
        }
    }
}
