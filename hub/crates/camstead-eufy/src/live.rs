//! A live stream as the hub takes it: a [`UnitSource`] of whole access
//! units (Annex B, the codec sniffed from each keyframe's parameter sets)
//! and AAC-LC or G.711 sound, timed on arrival (eufy's frames carry no
//! clock the hub can use).

use std::collections::VecDeque;
use std::sync::Arc;

use async_trait::async_trait;
use bytes::Bytes;
use camstead_cloudkeys::{FeedError, Unit, UnitSource, VideoCodec};
use tokio::time::Instant;

use crate::crypto::MediaKey;
use crate::media::{self, Assembler, VideoDecoder, VideoHeader, VideoKeys};
use crate::session::{Media, Session};

pub struct Live {
    session: Session,
    rsa: Arc<MediaKey>,
    decoder: VideoDecoder,
    assembler: Assembler,
    codec: Option<VideoCodec>,
    started: Instant,
    queue: VecDeque<Unit>,
}

impl Live {
    pub fn new(session: Session, rsa: Arc<MediaKey>) -> Self {
        Self {
            session,
            rsa,
            decoder: VideoDecoder::default(),
            assembler: Assembler::default(),
            codec: None,
            started: Instant::now(),
            queue: VecDeque::new(),
        }
    }

    fn now_ms(&self) -> u64 {
        self.started.elapsed().as_millis() as u64
    }
}

#[async_trait]
impl UnitSource for Live {
    async fn next(&mut self) -> Result<Unit, FeedError> {
        loop {
            if let Some(u) = self.queue.pop_front() {
                return Ok(u);
            }
            let m = self
                .session
                .media
                .recv()
                .await
                .ok_or_else(|| FeedError::Camera("the eufy session closed".into()))??;
            let ts_ms = self.now_ms();
            match m {
                Media::Video { sign_code, body } => {
                    let Some(h) = VideoHeader::parse(&body) else { continue };
                    let ecc = self.session.ecc_key();
                    let keys = VideoKeys {
                        rsa: &self.rsa,
                        ecc: ecc.as_ref(),
                    };
                    let Some(data) = self.decoder.decode(&body, sign_code, &keys) else {
                        continue;
                    };
                    let Some(au) = self.assembler.push(h, data) else { continue };
                    if au.keyframe
                        && let Some(c) = media::sniff_codec(&au.data)
                    {
                        self.codec = Some(c);
                    }
                    // Before the first keyframe's parameter sets, no codec: nothing to decode yet.
                    let Some(codec) = self.codec else { continue };
                    let keyframe = media::keyframe(codec, &au.data);
                    return Ok(Unit::Video {
                        codec,
                        data: Bytes::from(au.data),
                        keyframe,
                        ts_ms,
                    });
                }
                Media::Audio { body } => {
                    for (format, data) in media::audio_units(&body) {
                        self.queue.push_back(Unit::Audio { format, data, ts_ms });
                    }
                }
            }
        }
    }
}
