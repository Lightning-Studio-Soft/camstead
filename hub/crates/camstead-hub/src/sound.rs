//! Sound alerts the hub hears itself (ADR 0117): a task per camera listens
//! to the sound of the stream the hub keeps connected, as clips take it
//! (`Source::subscribe_aac`), decodes it to PCM and tells the camera
//! manager what it hears (`sound`, `cry`), which joins the camera's own
//! detections there.
//!
//! Privacy: the sound is looked at in memory, a window at a time, and
//! dropped. Nothing here stores, logs or sends it, nor any score.

use std::sync::Arc;
use std::time::Duration;

use camstead_core::sound_detection::SoundChoices;
use camstead_media::audio::{AacFrame, AudioCodec, AudioConfig, PcmDecoder};
use camstead_media::{MediaEngine, SourceKey};
use camstead_sound::detector::{HOP_SLOW, Settings};
use camstead_sound::resample::To16k;
use camstead_sound::{Classifier, Detector, Heard};
use tokio::sync::{OnceCell, broadcast, watch};
use tracing::{info, warn};

/// No sound this long: whatever was heard has ended, and the stream is
/// asked again (its source may have been replaced).
const SILENT: Duration = Duration::from_secs(10);

/// The crying classifier, once per hub, and how often it may look.
#[derive(Clone)]
pub struct Ears {
    pub classifier: Arc<dyn Classifier>,
    pub hop: usize,
}

static EARS: OnceCell<Result<Ears, &'static str>> = OnceCell::const_new();

/// Whether this build carries the classifier (feature `sound-classifier`).
pub const CLASSIFIER_BUILT: bool = cfg!(feature = "sound-classifier");

/// The classifier, loaded and timed the first time a camera listens for
/// crying; why not when it can't be: `slow`, `no_model`, `failed`.
pub async fn ears() -> Result<Ears, &'static str> {
    EARS.get_or_init(|| async {
        match tokio::task::spawn_blocking(load).await {
            Ok(r) => r,
            Err(_) => Err("failed"),
        }
    })
    .await
    .clone()
}

/// Why crying isn't listened for on this hub, once known: `None` while the
/// classifier hasn't been needed yet (it loads with the first camera).
pub fn cry_unavailable() -> Option<&'static str> {
    if !CLASSIFIER_BUILT {
        return Some("no_model");
    }
    EARS.get().and_then(|r| r.as_ref().err().copied())
}

#[cfg(feature = "sound-classifier")]
fn load() -> Result<Ears, &'static str> {
    use camstead_sound::yamnet::Yamnet;
    let model = Yamnet::load().map_err(|err| {
        warn!("sound classifier didn't load: {err}");
        "failed"
    })?;
    let ms = model.inference().as_secs_f64() * 1000.0;
    if !model.affordable() {
        info!(inference_ms = ms, "crying detection off: this hub is too slow for it");
        return Err("slow");
    }
    info!(inference_ms = ms, "sound classifier loaded");
    let hop = model.hop();
    Ok(Ears {
        classifier: Arc::new(model),
        hop,
    })
}

#[cfg(not(feature = "sound-classifier"))]
fn load() -> Result<Ears, &'static str> {
    Err("no_model")
}

/// Listens to one camera while its choices say so, until they're dropped
/// (the camera is). `key`: the stream to hear. `heard` is told every
/// change, and nothing heard whenever listening stops.
pub async fn listen(
    engine: Arc<MediaEngine>,
    key: SourceKey,
    mut choices: watch::Receiver<SoundChoices>,
    heard: impl Fn(Heard) + Send + Sync + 'static,
) {
    loop {
        let Ok(c) = choices.wait_for(SoundChoices::any).await.map(|c| *c) else {
            return;
        };
        let ears = if c.cry { ears().await.ok() } else { None };
        let Some(source) = engine.source(&key) else {
            // No stream yet (or none at all): look again in a while.
            tokio::select! {
                () = tokio::time::sleep(SILENT) => {}
                changed = choices.changed() => if changed.is_err() { return },
            }
            continue;
        };
        let frames = source.subscribe_aac();
        drop(source);
        let lookup = {
            let engine = Arc::clone(&engine);
            let key = key.clone();
            move || engine.source(&key).and_then(|s| s.audio_config())
        };
        let mut ear = Ear::new(c, ears, lookup);
        let stop = tokio::select! {
            stop = ear.run(frames, &heard) => stop,
            changed = choices.changed() => changed.is_err(),
        };
        heard(Heard::default());
        if stop {
            return;
        }
    }
}

/// One listening spell: a detector fed from one subscription.
pub struct Ear<L> {
    detector: Option<Detector>,
    ears: Option<Ears>,
    decoder: Option<PcmDecoder>,
    resampler: To16k,
    config_of: L,
    last: Heard,
}

impl<L: Fn() -> Option<AudioConfig>> Ear<L> {
    /// `config_of`: the stream's AAC configuration, asked when its sound
    /// starts or changes (G.711 needs none).
    pub fn new(choices: SoundChoices, ears: Option<Ears>, config_of: L) -> Self {
        let settings = Settings {
            loud: choices.loud,
            cry: choices.cry && ears.is_some(),
            sensitivity: choices.sensitivity,
        };
        let hop = ears.as_ref().map_or(HOP_SLOW, |e| e.hop);
        Self {
            detector: Some(Detector::new(settings, hop)),
            ears,
            decoder: None,
            resampler: To16k::new(),
            config_of,
            last: Heard::default(),
        }
    }

    /// Until the frames stop (closed, or [`SILENT`] without one): `false`.
    pub async fn run(&mut self, mut frames: broadcast::Receiver<Arc<AacFrame>>, heard: &(impl Fn(Heard) + Sync)) -> bool {
        loop {
            let first = match tokio::time::timeout(SILENT, frames.recv()).await {
                Ok(Ok(f)) => f,
                Ok(Err(broadcast::error::RecvError::Lagged(_))) => continue,
                Ok(Err(broadcast::error::RecvError::Closed)) | Err(_) => return false,
            };
            // Everything already waiting, in one go.
            let mut batch = vec![first];
            while let Ok(f) = frames.try_recv() {
                batch.push(f);
            }
            let now = self.hear(&batch).await;
            if now != self.last {
                self.last = now;
                heard(now);
            }
        }
    }

    /// Frames in, what's heard after them out.
    pub async fn hear(&mut self, frames: &[Arc<AacFrame>]) -> Heard {
        let mut pcm16k = Vec::new();
        let mut pcm = Vec::new();
        for f in frames {
            pcm.clear();
            if !self.decode(f, &mut pcm) {
                continue;
            }
            self.resampler
                .push(&pcm, usize::from(f.channels.max(1)), f.sample_rate, &mut pcm16k);
        }
        let Some(mut detector) = self.detector.take() else {
            return Heard::default();
        };
        let detector = match self.ears.clone() {
            // The classifier is CPU work: off the async threads.
            Some(ears) => tokio::task::spawn_blocking(move || {
                detector.push(&pcm16k, Some(ears.classifier.as_ref()));
                detector
            })
            .await
            .ok(),
            None => {
                detector.push(&pcm16k, None);
                Some(detector)
            }
        };
        let now = detector.as_ref().map(Detector::heard).unwrap_or_default();
        self.detector = detector;
        now
    }

    fn decode(&mut self, f: &AacFrame, out: &mut Vec<i16>) -> bool {
        let matches = |d: &PcmDecoder| {
            let c = d.config();
            c.codec == f.codec && c.sample_rate == f.sample_rate && c.channels == f.channels
        };
        if !self.decoder.as_ref().is_some_and(matches) {
            let config = match f.codec {
                AudioCodec::Aac => (self.config_of)().filter(|c| c.codec == AudioCodec::Aac),
                g711 => AudioConfig::g711(g711, f.sample_rate, f.channels),
            };
            self.decoder = config.map(PcmDecoder::new);
            // New sound: the resampler starts over too.
            self.resampler = To16k::new();
        }
        match &mut self.decoder {
            Some(d) => d.decode(f, out).is_ok(),
            None => false,
        }
    }
}

#[cfg(test)]
mod tests {
    use std::time::Instant;

    use camstead_sound::{ClassifyError, Scores};

    use super::*;

    /// Says crying whenever it's asked.
    struct AlwaysCrying;

    impl Classifier for AlwaysCrying {
        fn classify(&self, _: &[f32]) -> Result<Scores, ClassifyError> {
            Ok(Scores { cry: 0.95 })
        }
    }

    /// 1024 samples of 8 kHz A-law, a tone or the quiet, as a camera's
    /// G.711 reaches clips.
    fn alaw(n: u64, loud: bool) -> Arc<AacFrame> {
        let data: Vec<u8> = (0..1024u32)
            .map(|i| {
                let x = if loud {
                    (12_000.0 * (2.0 * std::f32::consts::PI * 700.0 * i as f32 / 8000.0).sin()) as i16
                } else {
                    if i % 2 == 0 { 8 } else { -8 }
                };
                camstead_cloudkeys::sound::alaw(x)
            })
            .collect();
        Arc::new(AacFrame {
            data: Arc::from(data),
            ts90k: n * 1024 * 90_000 / 8000,
            ts: n * 1024,
            sample_rate: 8000,
            channels: 1,
            codec: AudioCodec::Pcma,
            received: Instant::now(),
            session: 1,
        })
    }

    fn choices(loud: bool, cry: bool) -> SoundChoices {
        SoundChoices {
            loud,
            cry,
            sensitivity: 50,
        }
    }

    async fn feed(ear: &mut Ear<impl Fn() -> Option<AudioConfig>>, from: u64, frames: u64, loud: bool) -> Vec<Heard> {
        let mut out = Vec::new();
        for n in from..from + frames {
            out.push(ear.hear(&[alaw(n, loud)]).await);
        }
        out
    }

    #[tokio::test]
    async fn a_cameras_g711_is_heard_as_a_loud_sound() {
        let mut ear = Ear::new(choices(true, false), None, || None);
        // 5 s of quiet (≈ 8 kHz / 1024 a frame), then 1.5 s of a tone.
        assert!(feed(&mut ear, 0, 40, false).await.iter().all(|h| *h == Heard::default()));
        let heard = feed(&mut ear, 40, 12, true).await;
        assert!(heard.iter().any(|h| h.sound && !h.cry), "{heard:?}");
    }

    #[tokio::test]
    async fn crying_is_heard_through_the_classifier() {
        let ears = Ears {
            classifier: Arc::new(AlwaysCrying),
            hop: camstead_sound::detector::HOP_FAST,
        };
        let mut ear = Ear::new(choices(true, true), Some(ears), || None);
        feed(&mut ear, 0, 40, false).await;
        let heard = feed(&mut ear, 40, 24, true).await;
        assert!(heard.iter().any(|h| h.cry), "{heard:?}");
        assert!(!heard.iter().any(|h| h.sound), "a cry isn't also a loud sound");
    }

    #[tokio::test]
    async fn without_its_config_aac_is_skipped_not_misread() {
        let mut ear = Ear::new(choices(true, false), None, || None);
        let mut f = (*alaw(0, true)).clone();
        f.codec = AudioCodec::Aac;
        assert_eq!(ear.hear(&[Arc::new(f)]).await, Heard::default());
        assert!(ear.decoder.is_none());
    }

    /// The listening task says nothing heard when the choices go off, and
    /// ends with the camera.
    #[tokio::test]
    async fn the_task_stops_with_its_camera() {
        let engine = Arc::new(MediaEngine::start(camstead_media::EngineConfig::default()).await.unwrap());
        let (tx, rx) = watch::channel(choices(true, false));
        let told = Arc::new(std::sync::Mutex::new(Vec::new()));
        let t = Arc::clone(&told);
        let task = tokio::spawn(listen(
            engine,
            SourceKey::new("cam", camstead_core::api::StreamId::Sub),
            rx,
            move |h| t.lock().unwrap().push(h),
        ));
        tokio::task::yield_now().await;
        tx.send_replace(choices(false, false));
        drop(tx);
        tokio::time::timeout(Duration::from_secs(5), task).await.expect("ends").unwrap();
    }
}
