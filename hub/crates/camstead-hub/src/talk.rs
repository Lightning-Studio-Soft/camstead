//! Exclusive camera-speaker leases. A phone must renew every second;
//! release, a lost peer, backgrounding or a dead client closes the speaker.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use camstead_media::{MediaEngine, audio::TalkDecoder};
use tokio::sync::watch;
use tokio::time::Instant;

use crate::cameras::CameraManager;
use crate::error::{ApiError, ApiResult};

const LEASE: Duration = Duration::from_secs(2);

#[derive(Clone, Copy)]
struct Control {
    stop: bool,
    until: Instant,
}
struct Slot {
    session: String,
    control: watch::Sender<Control>,
}
struct Inner {
    cameras: Arc<CameraManager>,
    engine: Arc<MediaEngine>,
    slots: Mutex<HashMap<String, Slot>>,
}

#[derive(Clone)]
pub struct TalkManager {
    inner: Arc<Inner>,
}

impl TalkManager {
    pub fn new(cameras: Arc<CameraManager>, engine: Arc<MediaEngine>) -> Self {
        Self {
            inner: Arc::new(Inner {
                cameras,
                engine,
                slots: Mutex::new(HashMap::new()),
            }),
        }
    }

    pub async fn start(&self, camera: &str, session: &str) -> ApiResult<()> {
        let (control, mut changes) = watch::channel(Control {
            stop: false,
            until: Instant::now() + LEASE,
        });
        {
            let mut slots = self.inner.slots.lock().expect("poisoned");
            if let Some(slot) = slots.get(camera) {
                if slot.session == session && !slot.control.borrow().stop && slot.control.borrow().until > Instant::now() {
                    slot.control.send_modify(|c| c.until = Instant::now() + LEASE);
                    return Ok(());
                }
                return Err(ApiError::conflict("talk_busy", "camera speaker is in use"));
            }
            slots.insert(
                camera.into(),
                Slot {
                    session: session.into(),
                    control: control.clone(),
                },
            );
        }
        let mut sink = match self.inner.cameras.open_talk(camera).await {
            Ok(sink) => sink,
            Err(error) => {
                self.remove(camera, session);
                return Err(error);
            }
        };
        if control.borrow().stop {
            sink.close().await;
            self.remove(camera, session);
            return Ok(());
        }
        if sink.sample_rate() != 8000 {
            sink.close().await;
            self.remove(camera, session);
            return Err(ApiError::conflict("unsupported", "unsupported speaker audio format"));
        }
        let mut decoder = match TalkDecoder::new() {
            Ok(decoder) => decoder,
            Err(_) => {
                sink.close().await;
                self.remove(camera, session);
                return Err(ApiError::conflict("unsupported", "audio decoder unavailable"));
            }
        };
        let mut audio = match self.inner.engine.attach_talk(session).await {
            Ok(audio) => audio,
            Err(_) => {
                sink.close().await;
                self.remove(camera, session);
                return Err(ApiError::conflict("talk_not_ready", "live audio is not ready"));
            }
        };
        control.send_modify(|c| c.until = Instant::now() + LEASE);
        let manager = self.clone();
        let camera = camera.to_string();
        let session = session.to_string();
        tokio::spawn(async move {
            let mut tick = tokio::time::interval(Duration::from_millis(100));
            let mut samples_sent = 0u64;
            'session: loop {
                let c = *changes.borrow_and_update();
                if c.stop || Instant::now() >= c.until {
                    break;
                }
                tokio::select! {
                    biased;
                    result = changes.changed() => if result.is_err() { break; },
                    _ = tick.tick() => {},
                    frame = audio.recv() => {
                        let Some(frame) = frame else { break };
                        if frame.received.elapsed() > Duration::from_millis(250) { continue; }
                        let Ok(frames) = decoder.decode(&frame.data) else { continue };
                        for pcm in frames {
                            let c = *changes.borrow();
                            if c.stop || Instant::now() >= c.until { break 'session; }
                            if sink.send_pcm(&pcm).await.is_err() { break 'session; }
                            samples_sent += pcm.len() as u64;
                        }
                    }
                }
            }
            manager.inner.engine.detach_talk(&session).await;
            sink.close().await;
            tracing::info!(samples_sent, "talk closed");
            manager.remove(&camera, &session);
        });
        Ok(())
    }

    /// Renew an existing lease only. A delayed heartbeat cannot reopen a
    /// speaker after release or after its earlier lease expired.
    pub fn renew(&self, session: &str) -> ApiResult<()> {
        let slots = self.inner.slots.lock().expect("poisoned");
        let slot = slots
            .values()
            .find(|s| s.session == session && !s.control.borrow().stop && s.control.borrow().until > Instant::now())
            .ok_or_else(|| ApiError::conflict("talk_expired", "talk session ended"))?;
        slot.control.send_modify(|c| c.until = Instant::now() + LEASE);
        Ok(())
    }

    pub async fn stop(&self, session: &str) {
        {
            let slots = self.inner.slots.lock().expect("poisoned");
            for slot in slots.values().filter(|s| s.session == session) {
                slot.control.send_modify(|c| c.stop = true);
            }
        }
        self.inner.engine.detach_talk(session).await;
    }

    fn remove(&self, camera: &str, session: &str) {
        let mut slots = self.inner.slots.lock().expect("poisoned");
        if slots.get(camera).is_some_and(|s| s.session == session) {
            slots.remove(camera);
        }
    }
}
