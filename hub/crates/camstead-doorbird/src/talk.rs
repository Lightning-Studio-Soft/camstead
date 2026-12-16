//! Talk: the door station's speaker through `audio-transmit.cgi`, one
//! long POST of `audio/basic` (µ-law at 8 kHz) with a length it never
//! reaches, paced as it's spoken (go2rtc's DoorBird back-channel, MIT,
//! read for the request's shape). One talker at a time: a second gets
//! `503`. The upload ending is the talk ending.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use async_trait::async_trait;
use bytes::Bytes;
use camstead_core::driver::{DriverError, TalkSink};
use reqwest::header::{CONTENT_LENGTH, CONTENT_TYPE};
use tokio::sync::mpsc;
use tracing::{debug, info};

use crate::api::Device;

/// Longer than any talk.
const ENDLESS: &str = "9999999";
/// 20 ms of µ-law.
const PIECE: usize = 160;

/// ITU-T G.711 µ-law from 16-bit linear PCM.
pub fn mulaw(pcm: i16) -> u8 {
    const BIAS: i32 = 0x84;
    const CLIP: i32 = 32635;
    let mut v = i32::from(pcm);
    let sign = if v < 0 {
        v = -v;
        0x80
    } else {
        0
    };
    let v = v.min(CLIP) + BIAS;
    // The segment: log2 of the top bits, 0 to 7.
    let top = (v >> 7) as u32;
    let exponent = if top == 0 { 0 } else { (31 - top.leading_zeros()).min(7) as i32 };
    let mantissa = (v >> (exponent + 3)) & 0x0f;
    !((sign | (exponent << 4) | mantissa) as u8)
}

/// µ-law back to linear (the fake's ear, tests).
pub fn mulaw_decode(b: u8) -> i16 {
    let b = !b;
    let sign = b & 0x80;
    let exponent = i32::from((b >> 4) & 0x07);
    let mantissa = i32::from(b & 0x0f);
    let v = (((mantissa << 3) + 0x84) << exponent) - 0x84;
    (if sign != 0 { -v } else { v }) as i16
}

/// The door station's speaker, while someone talks.
pub struct DoorbirdTalk {
    tx: Option<mpsc::Sender<Bytes>>,
    pending: Vec<u8>,
    ended: Arc<AtomicBool>,
    task: tokio::task::JoinHandle<()>,
}

impl DoorbirdTalk {
    pub async fn open(device: Arc<Device>) -> Result<Self, DriverError> {
        device.check()?;
        device.paced().await;
        let (tx, rx) = mpsc::channel::<Bytes>(16);
        let body = reqwest::Body::wrap_stream(futures::stream::unfold(rx, |mut rx| async move {
            rx.recv().await.map(|b| (Ok::<_, std::io::Error>(b), rx))
        }));
        let request = device
            .post_long("audio-transmit.cgi")
            .header(CONTENT_TYPE, "audio/basic")
            .header(CONTENT_LENGTH, ENDLESS)
            .body(body);
        let ended = Arc::new(AtomicBool::new(false));
        let done = Arc::clone(&ended);
        let task = tokio::spawn(async move {
            match request.send().await {
                // It answers when the talk ends, or at once: a refused login,
                // a speaker someone else holds.
                Ok(resp) => match device.answer(resp, "talk") {
                    Ok(r) => debug!(status = %r.status(), "talk: the DoorBird ended it"),
                    Err(e) => info!("talk: the DoorBird didn't take it: {e}"),
                },
                Err(e) => debug!("talk: the upload ended ({})", camstead_bridge::transport_error(&e)),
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
            _ => Err(DriverError::Offline("the DoorBird's speaker stopped taking sound".into())),
        }
    }
}

#[async_trait]
impl TalkSink for DoorbirdTalk {
    fn sample_rate(&self) -> u32 {
        8000
    }

    async fn send_pcm(&mut self, samples: &[i16]) -> Result<(), DriverError> {
        if self.ended.load(Ordering::SeqCst) {
            return Err(DriverError::Offline("the DoorBird ended the talk".into()));
        }
        self.pending.extend(samples.iter().map(|s| mulaw(*s)));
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
        // What's queued goes before the body ends.
        if let Some(tx) = &self.tx {
            for _ in 0..25 {
                if tx.capacity() == tx.max_capacity() || self.ended.load(Ordering::SeqCst) {
                    break;
                }
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
        }
        self.tx = None;
        let _ = tokio::time::timeout(Duration::from_secs(2), &mut self.task).await;
        self.task.abort();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mulaw_round_trips_within_its_step() {
        for x in [-32768i16, -20000, -1000, -100, -1, 0, 1, 100, 1000, 20000, 32767] {
            let back = mulaw_decode(mulaw(x));
            let step = (i32::from(x).abs() / 8).max(16);
            assert!((i32::from(back) - i32::from(x).clamp(-32635, 32635)).abs() <= step, "{x} → {back}");
        }
        assert_eq!(mulaw(0), 0xff);
    }
}
