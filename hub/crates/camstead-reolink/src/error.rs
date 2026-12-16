use std::time::Duration;

/// Everything that can go wrong talking to a Reolink device.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("can't reach {host}:{port}: {source}")]
    Connect {
        host: String,
        port: u16,
        #[source]
        source: std::io::Error,
    },
    #[error("camera rejected the username or password")]
    AuthFailed,
    #[error("no answer within {0:?}")]
    Timeout(Duration),
    #[error("connection to the camera closed")]
    Disconnected,
    #[error("camera answered cmd {cmd} with status {status}")]
    Status { cmd: u32, status: u16 },
    #[error("camera API error for {cmd}: code {code} ({detail})")]
    Api { cmd: String, code: i64, detail: String },
    #[error("unexpected data from camera: {0}")]
    Protocol(String),
    #[error(transparent)]
    Xml(#[from] crate::baichuan::xml::XmlError),
    #[error("HTTP error: {0}")]
    Http(String),
    #[error("not supported by this camera: {0}")]
    Unsupported(String),
}

pub type Result<T, E = Error> = std::result::Result<T, E>;
