//! A GoPro's stream, as go2rtc's `gopro` source reads it (MIT, rewritten):
//! the webcam stopped (a camera left streaming answers a new start badly),
//! a UDP port bound, the webcam (or the preview) started, then MPEG-TS in
//! datagrams from the camera's address, H.264 (H.265 for HERO13's
//! preview), no sound. The camera is kept from powering down while it
//! streams, and stopped when the stream is dropped.

use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::time::Duration;

use async_trait::async_trait;
use camstead_cloudkeys::ts::TsUnits;
use camstead_cloudkeys::{FeedError, Unit, UnitSource};
use tokio::net::UdpSocket;
use tokio::task::JoinHandle;
use tracing::debug;

use crate::api::{self, Camera, Error};

/// How long the camera may send nothing (go2rtc's 3 s; the first picture
/// may take longer while the webcam starts).
pub const QUIET: Duration = Duration::from_secs(3);
pub const FIRST: Duration = Duration::from_secs(8);
/// GoPro's keep-alive period.
pub const KEEP_ALIVE: Duration = Duration::from_secs(3);

/// Which of the camera's streams.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    /// The webcam (USB, or Wi-Fi on HERO12 and later).
    Webcam,
    /// The viewfinder's preview, where the webcam isn't offered.
    Preview,
}

impl Mode {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Webcam => "webcam",
            Self::Preview => "preview",
        }
    }

    pub fn parse(s: Option<&str>) -> Self {
        if s == Some("preview") { Self::Preview } else { Self::Webcam }
    }
}

impl From<Error> for FeedError {
    fn from(e: Error) -> Self {
        match e {
            Error::Unsupported => FeedError::Unsupported("the GoPro doesn't stream this way".into()),
            other => FeedError::Camera(other.to_string()),
        }
    }
}

/// One stream, playing.
pub struct GoproStream {
    socket: UdpSocket,
    camera: Camera,
    from: IpAddr,
    mode: Mode,
    units: TsUnits,
    got: bool,
    keep: JoinHandle<()>,
    buf: Vec<u8>,
}

impl std::fmt::Debug for GoproStream {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("GoproStream").field("mode", &self.mode).finish_non_exhaustive()
    }
}

/// The UDP port to listen on: `port` if it's free, else any (the camera is
/// then told which).
async fn bind(port: u16) -> Result<(UdpSocket, u16), Error> {
    let any = IpAddr::V4(Ipv4Addr::UNSPECIFIED);
    let socket = match camstead_udp::bind(SocketAddr::new(any, port)).await {
        Ok(s) => s,
        Err(_) => camstead_udp::bind(SocketAddr::new(any, 0))
            .await
            .map_err(|e| Error::Failed(format!("a UDP port for the stream: {}", e.kind())))?,
    };
    let port = socket.local_addr().map_err(|e| Error::Failed(e.to_string()))?.port();
    Ok((socket, port))
}

/// Starts `mode` on `camera` (at `from`), its stream to UDP `port`.
pub async fn open(camera: &Camera, from: IpAddr, mode: Mode, port: u16) -> Result<GoproStream, Error> {
    // A camera left streaming answers a new start badly: stop it first.
    let _ = match mode {
        Mode::Webcam => camera.stop_webcam().await,
        Mode::Preview => camera.stop_preview().await,
    };
    let (socket, port) = bind(port).await?;
    match mode {
        Mode::Webcam => camera.start_webcam(port).await?,
        Mode::Preview => camera.start_preview(port).await?,
    }
    let keep = {
        let camera = camera.clone();
        tokio::spawn(async move {
            let mut tick = tokio::time::interval(KEEP_ALIVE);
            tick.tick().await;
            loop {
                tick.tick().await;
                let _ = camera.keep_alive().await;
            }
        })
    };
    debug!(mode = mode.as_str(), port, "GoPro stream started");
    Ok(GoproStream {
        socket,
        camera: camera.clone(),
        from,
        mode,
        units: TsUnits::new(),
        got: false,
        keep,
        buf: vec![0u8; 64 * 1024],
    })
}

impl GoproStream {
    pub fn mode(&self) -> Mode {
        self.mode
    }

    /// The next picture.
    pub async fn next_unit(&mut self) -> Result<Unit, Error> {
        loop {
            if let Some(u) = self.units.pop() {
                return Ok(u);
            }
            let wait = if self.got { QUIET } else { FIRST };
            let (n, source) = tokio::time::timeout(wait, self.socket.recv_from(&mut self.buf))
                .await
                .map_err(|_| {
                    Error::Failed(if self.got {
                        "the camera stopped sending".into()
                    } else {
                        "the camera sent nothing: a firewall on the hub may block its UDP".into()
                    })
                })?
                .map_err(|e| Error::Failed(format!("the stream's socket: {}", e.kind())))?;
            // Only the camera's datagrams.
            if source.ip() != self.from {
                continue;
            }
            self.got = true;
            self.units.push(&self.buf[..n]);
        }
    }
}

impl Drop for GoproStream {
    fn drop(&mut self) {
        self.keep.abort();
        let (camera, mode) = (self.camera.clone(), self.mode);
        if let Ok(rt) = tokio::runtime::Handle::try_current() {
            rt.spawn(async move {
                let _ = match mode {
                    Mode::Webcam => camera.stop_webcam().await,
                    Mode::Preview => camera.stop_preview().await,
                };
            });
        }
    }
}

#[async_trait]
impl UnitSource for GoproStream {
    async fn next(&mut self) -> Result<Unit, FeedError> {
        self.next_unit().await.map_err(FeedError::from)
    }
}

/// The port the stream asks for when nothing else is set.
pub fn default_port() -> u16 {
    api::UDP_PORT
}
