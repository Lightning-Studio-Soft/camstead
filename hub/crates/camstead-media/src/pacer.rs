//! Spreads a viewer's packets over time. A keyframe (about 200 KB on the
//! E1 Pro's main stream) or a GOP re-send written at once leaves the hub
//! within a millisecond; over Wi-Fi a burst like that lost a third of its
//! packets (2026-10-10, main stream to an iPhone), and the picture froze
//! until the next keyframe. Like libwebrtc's pacer: a token bucket at a few
//! times the stream's own rate, so steady video is never held back.

use std::collections::VecDeque;
use std::time::{Duration, Instant};

/// Pace at this many times the rate the viewer's packets arrived at lately…
const FACTOR: f64 = 3.0;
/// …but never slower than this (sub streams, the first GOP) or faster than
/// this (bytes per second).
const MIN_RATE: f64 = 6_000_000.0 / 8.0;
const MAX_RATE: f64 = 60_000_000.0 / 8.0;
/// Packets may leave back to back up to this many bytes.
const BUCKET: f64 = 16_000.0;
/// The rate is measured over this window.
const WINDOW: Duration = Duration::from_secs(2);
/// More queued than this is dropped from the front (memory bound; at
/// [`MIN_RATE`] that's over 5 s of video).
const MAX_QUEUED: usize = 4_000_000;

/// One datagram waiting to leave.
pub(crate) trait Datagram {
    fn len(&self) -> usize;
}

pub(crate) struct Pacer<T> {
    queue: VecDeque<T>,
    queued: usize,
    tokens: f64,
    last: Instant,
    /// Bytes pushed lately, by when (for the rate).
    window: VecDeque<(Instant, usize)>,
    window_bytes: usize,
}

impl<T: Datagram> Pacer<T> {
    pub fn new(now: Instant) -> Self {
        Self {
            queue: VecDeque::new(),
            queued: 0,
            tokens: BUCKET,
            last: now,
            window: VecDeque::new(),
            window_bytes: 0,
        }
    }

    /// The pacing rate now, bytes per second.
    pub fn rate(&self) -> f64 {
        let measured = self.window_bytes as f64 / WINDOW.as_secs_f64();
        (measured * FACTOR).clamp(MIN_RATE, MAX_RATE)
    }

    pub fn push(&mut self, now: Instant, datagram: T) {
        let len = datagram.len();
        self.window.push_back((now, len));
        self.window_bytes += len;
        while let Some(&(at, n)) = self.window.front() {
            if now.duration_since(at) <= WINDOW {
                break;
            }
            self.window.pop_front();
            self.window_bytes -= n;
        }
        self.queue.push_back(datagram);
        self.queued += len;
        while self.queued > MAX_QUEUED
            && let Some(old) = self.queue.pop_front()
        {
            self.queued -= old.len();
        }
    }

    fn refill(&mut self, now: Instant) {
        let dt = now.saturating_duration_since(self.last).as_secs_f64();
        self.last = now;
        self.tokens = (self.tokens + dt * self.rate()).min(BUCKET);
    }

    /// The next datagram that may leave now.
    pub fn pop(&mut self, now: Instant) -> Option<T> {
        self.refill(now);
        if self.tokens < 0.0 {
            return None;
        }
        let datagram = self.queue.pop_front()?;
        let len = datagram.len();
        self.queued -= len;
        self.tokens -= len as f64;
        Some(datagram)
    }

    /// When the next queued datagram may leave; `None` when none is queued.
    pub fn next_at(&self, now: Instant) -> Option<Instant> {
        if self.queue.is_empty() {
            return None;
        }
        if self.tokens >= 0.0 {
            return Some(now);
        }
        Some(now + Duration::from_secs_f64(-self.tokens / self.rate()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    impl Datagram for usize {
        fn len(&self) -> usize {
            *self
        }
    }

    /// Drains [p] in 1 ms steps; returns when each datagram left (ms).
    fn drain(p: &mut Pacer<usize>, start: Instant) -> Vec<u64> {
        let mut out = Vec::new();
        for ms in 0..10_000u64 {
            let now = start + Duration::from_millis(ms);
            while p.pop(now).is_some() {
                out.push(ms);
            }
            if p.next_at(now).is_none() {
                break;
            }
        }
        out
    }

    #[test]
    fn a_small_burst_leaves_at_once() {
        let t0 = Instant::now();
        let mut p = Pacer::new(t0);
        for _ in 0..10 {
            p.push(t0, 1200);
        }
        assert!(drain(&mut p, t0).iter().all(|&ms| ms == 0));
    }

    #[test]
    fn a_keyframe_is_spread_out() {
        // 200 KB at once, as an HD keyframe: about 270 ms at 6 Mbps.
        let t0 = Instant::now();
        let mut p = Pacer::new(t0);
        for _ in 0..170 {
            p.push(t0, 1200);
        }
        let times = drain(&mut p, t0);
        assert_eq!(times.len(), 170, "nothing dropped");
        let last = *times.last().unwrap();
        assert!((200..=400).contains(&last), "took {last} ms");
        // Never more than the bucket back to back.
        let first_ms = times.iter().filter(|&&ms| ms == 0).count();
        assert!(first_ms * 1200 <= BUCKET as usize + 1200);
    }

    #[test]
    fn a_fast_stream_is_paced_faster() {
        let t0 = Instant::now();
        let mut slow = Pacer::<usize>::new(t0);
        let mut fast = Pacer::<usize>::new(t0);
        // 8 Mbps for a second, through the pacer.
        for ms in 0..1000u64 {
            let now = t0 + Duration::from_millis(ms);
            fast.push(now, 1000);
            while fast.pop(now).is_some() {}
        }
        slow.push(t0, 1);
        assert!(fast.rate() > slow.rate() * 1.5, "{} vs {}", fast.rate(), slow.rate());
        assert!(fast.rate() <= MAX_RATE);
    }

    #[test]
    fn the_queue_is_bounded() {
        let t0 = Instant::now();
        let mut p = Pacer::new(t0);
        for _ in 0..5_000 {
            p.push(t0, 1200);
        }
        assert!(p.queued <= MAX_QUEUED);
    }
}
