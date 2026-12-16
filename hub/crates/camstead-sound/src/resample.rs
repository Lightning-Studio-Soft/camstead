//! The camera's PCM (any rate, mono or stereo, 16-bit) to 16 kHz mono f32.

/// Streaming downmix and resample to [`crate::RATE`]. Up: linear
/// interpolation. Down: the mean of the input samples each output sample
/// spans (a box filter: enough against aliasing for detection).
#[derive(Debug, Default)]
pub struct To16k {
    rate: u32,
    /// Input position of the next output sample, in input samples from
    /// `prev`'s.
    pos: f64,
    prev: Option<f32>,
    sum: f64,
    count: u32,
}

impl To16k {
    pub fn new() -> Self {
        Self::default()
    }

    /// `pcm`'s samples at `rate` with `channels` interleaved, appended to
    /// `out` at 16 kHz mono. A new rate starts over.
    pub fn push(&mut self, pcm: &[i16], channels: usize, rate: u32, out: &mut Vec<f32>) {
        if channels == 0 || rate == 0 {
            return;
        }
        if rate != self.rate {
            *self = Self { rate, ..Self::default() };
        }
        let step = f64::from(rate) / f64::from(crate::RATE);
        for frame in pcm.chunks_exact(channels) {
            let x = frame.iter().map(|s| f32::from(*s)).sum::<f32>() / (channels as f32 * 32768.0);
            if rate == crate::RATE {
                out.push(x);
            } else if rate < crate::RATE {
                let Some(prev) = self.prev else {
                    self.prev = Some(x);
                    out.push(x);
                    self.pos = step;
                    continue;
                };
                // Output samples between prev (0.0) and x (1.0).
                while self.pos <= 1.0 {
                    out.push(prev + (x - prev) * self.pos as f32);
                    self.pos += step;
                }
                self.pos -= 1.0;
                self.prev = Some(x);
            } else {
                self.sum += f64::from(x);
                self.count += 1;
                self.pos += 1.0;
                if self.pos >= step {
                    out.push((self.sum / f64::from(self.count)) as f32);
                    self.pos -= step;
                    self.sum = 0.0;
                    self.count = 0;
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tone(rate: u32, hz: f64, seconds: f64, channels: usize) -> Vec<i16> {
        let n = (f64::from(rate) * seconds) as usize;
        (0..n)
            .flat_map(|i| {
                let v = (8000.0 * (2.0 * std::f64::consts::PI * hz * i as f64 / f64::from(rate)).sin()) as i16;
                std::iter::repeat_n(v, channels)
            })
            .collect()
    }

    fn goertzel(x: &[f32], hz: f64) -> f64 {
        let k = 2.0 * (2.0 * std::f64::consts::PI * hz / f64::from(crate::RATE)).cos();
        let (mut s1, mut s2) = (0.0, 0.0);
        for v in x {
            let s = f64::from(*v) + k * s1 - s2;
            s2 = s1;
            s1 = s;
        }
        (s1 * s1 + s2 * s2 - k * s1 * s2).max(0.0).sqrt() * 2.0 / x.len() as f64
    }

    #[test]
    fn every_rate_becomes_16k_mono_with_its_pitch() {
        for (rate, channels) in [(8000, 1), (16_000, 1), (16_000, 2), (44_100, 2), (48_000, 1), (11_025, 1)] {
            let mut r = To16k::new();
            let mut out = Vec::new();
            // In uneven pieces, as packets come.
            for piece in tone(rate, 1000.0, 1.0, channels).chunks(331 * channels) {
                r.push(piece, channels, rate, &mut out);
            }
            assert!((15_990..=16_010).contains(&out.len()), "{rate} × {channels}: {}", out.len());
            let at = goertzel(&out, 1000.0);
            assert!(at > 0.2 && at > 20.0 * goertzel(&out, 3000.0), "{rate} × {channels}: {at}");
        }
    }
}
