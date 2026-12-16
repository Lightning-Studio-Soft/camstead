//! The last group of pictures of a stream, so a new viewer can start decoding
//! immediately instead of waiting for the camera's next keyframe.

use std::sync::Arc;

use crate::frame::VideoFrame;

#[derive(Debug, Default)]
pub struct GopCache {
    frames: Vec<Arc<VideoFrame>>,
    max_frames: usize,
}

impl GopCache {
    /// `max_frames` bounds memory if a camera stops sending keyframes.
    pub fn new(max_frames: usize) -> Self {
        Self {
            frames: Vec::new(),
            max_frames,
        }
    }

    pub fn push(&mut self, frame: Arc<VideoFrame>) {
        if frame.keyframe {
            self.frames.clear();
        } else if self.frames.is_empty() {
            return; // can't start a GOP mid-way
        }
        if self.frames.len() >= self.max_frames {
            self.frames.clear();
            return;
        }
        self.frames.push(frame);
    }

    pub fn clear(&mut self) {
        self.frames.clear();
    }

    /// Keyframe first, then every frame since.
    pub fn frames(&self) -> Vec<Arc<VideoFrame>> {
        self.frames.clone()
    }

    /// [`Self::frames`], unless the newest is older than `max_age`: a stalled
    /// camera's last picture isn't live, so a viewer waits for the next
    /// keyframe instead.
    pub fn fresh_frames(&self, max_age: std::time::Duration) -> Vec<Arc<VideoFrame>> {
        match self.frames.last() {
            Some(f) if f.received.elapsed() <= max_age => self.frames.clone(),
            _ => Vec::new(),
        }
    }

    pub fn len(&self) -> usize {
        self.frames.len()
    }

    pub fn is_empty(&self) -> bool {
        self.frames.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Instant;

    fn frame(seq: u64, keyframe: bool) -> Arc<VideoFrame> {
        Arc::new(VideoFrame {
            seq,
            data: Arc::from(&[0u8][..]),
            keyframe,
            ts90k: seq * 9000,
            received: Instant::now(),
            discontinuity: false,
            session: 0,
            codec: crate::frame::VideoCodec::H264,
        })
    }

    #[test]
    fn starts_at_keyframe_and_resets_on_next() {
        let mut g = GopCache::new(100);
        g.push(frame(1, false));
        assert!(g.is_empty(), "frames before the first keyframe are useless");
        g.push(frame(2, true));
        g.push(frame(3, false));
        g.push(frame(4, false));
        assert_eq!(g.frames().iter().map(|f| f.seq).collect::<Vec<_>>(), vec![2, 3, 4]);
        g.push(frame(5, true));
        assert_eq!(g.frames().iter().map(|f| f.seq).collect::<Vec<_>>(), vec![5]);
    }

    #[test]
    fn a_stale_gop_is_not_served() {
        let mut g = GopCache::new(100);
        g.push(frame(1, true));
        g.push(frame(2, false));
        assert_eq!(g.fresh_frames(std::time::Duration::from_secs(2)).len(), 2);
        let old = Arc::new(VideoFrame {
            received: Instant::now() - std::time::Duration::from_secs(5),
            ..(*frame(3, false)).clone()
        });
        g.push(old);
        assert!(g.fresh_frames(std::time::Duration::from_secs(2)).is_empty());
    }

    #[test]
    fn bounded_without_keyframes() {
        let mut g = GopCache::new(3);
        g.push(frame(1, true));
        g.push(frame(2, false));
        g.push(frame(3, false));
        g.push(frame(4, false)); // over the cap: drop everything, wait for a keyframe
        assert!(g.is_empty());
    }
}
