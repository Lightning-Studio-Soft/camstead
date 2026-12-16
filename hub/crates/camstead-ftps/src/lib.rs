//! FTPS ingest for cameras without a hub (ADR 0016, ADR 0029): many cameras
//! can upload their own clips and pictures to an FTP server, and the
//! hubless Cloud setup (ADR 0012) points them at Camstead cloud's. This is
//! that server, as a library (camera code lives in the hub crates, ADR
//! 0017); the cloud's always-on ingest service runs it
//! (`examples/ftps_ingest.rs` locally; the deployment is an owner task).
//!
//! - Explicit TLS is required on both channels (`AUTH TLS`, `PROT P`): a
//!   camera's FTP password never crosses the internet in the clear.
//! - Each camera has its own login ([`Accounts`]); what it may upload and
//!   where is decided there, never by the camera.
//! - Uploads are read into memory up to a limit, recognised ([`names`]),
//!   and handed to a [`Sink`]. Nothing can be read back, listed or
//!   deleted: the server only takes files.

pub mod bucket;
pub mod cloud;
pub mod names;

use std::fmt;
use std::ops::RangeInclusive;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::SystemTime;

use async_trait::async_trait;
use bytes::Bytes;
use libunftp::ServerBuilder;
use libunftp::options::{FtpsRequired, PassiveHost};
use tokio::io::AsyncReadExt;
use unftp_core::auth::{AuthenticationError, Authenticator, Credentials, Principal, UserDetail, UserDetailError, UserDetailProvider};
use unftp_core::storage::{Error, ErrorKind, Fileinfo, Metadata, Result as StorageResult, StorageBackend};

pub use names::{UploadKind, UploadName};

/// A camera's FTP login, as the cloud set it up.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IngestCamera {
    pub user: String,
    /// The phone hub ("Just this phone") or account home the camera
    /// belongs to.
    pub hub_id: String,
    pub camera_id: String,
    /// Where its clips go now (`r<days>/<hub>/<camera>/<stream>/`, its cloud
    /// recording plan); `None` while it has none (uploads are refused).
    pub prefix: Option<String>,
}

/// Who may log in.
#[async_trait]
pub trait Accounts: Send + Sync + fmt::Debug {
    /// The camera behind `user` when `password` is its own.
    async fn login(&self, user: &str, password: &str) -> Option<IngestCamera>;
    /// The camera behind `user` (after [`Accounts::login`] accepted it).
    async fn camera(&self, user: &str) -> Option<IngestCamera>;
}

/// One uploaded file.
#[derive(Debug, Clone)]
pub struct Upload {
    /// The path as the camera sent it.
    pub path: String,
    pub name: UploadName,
    pub bytes: Bytes,
}

/// Where uploads go.
#[async_trait]
pub trait Sink: Send + Sync + fmt::Debug {
    /// Takes one upload. An error makes the camera try again later (FTP
    /// 451).
    async fn store(&self, camera: &IngestCamera, upload: Upload) -> Result<(), String>;
}

#[derive(Debug, Clone)]
pub struct Config {
    /// `host:port` to listen on (21 in production).
    pub bind: String,
    /// PEM certificate chain and key.
    pub certs_file: PathBuf,
    pub key_file: PathBuf,
    /// Data connections (passive mode only).
    pub passive_ports: RangeInclusive<u16>,
    /// The address passive replies name (the server's public IP behind NAT).
    pub passive_ip: Option<std::net::Ipv4Addr>,
    /// The largest file taken (bigger ones are refused).
    pub max_bytes: u64,
    /// Concurrent uploads buffered across all sessions at once.
    pub max_concurrent_uploads: usize,
    pub idle_secs: u64,
}

impl Config {
    pub fn new(bind: impl Into<String>, certs_file: impl Into<PathBuf>, key_file: impl Into<PathBuf>) -> Self {
        Self {
            bind: bind.into(),
            certs_file: certs_file.into(),
            key_file: key_file.into(),
            passive_ports: 50_000..=50_100,
            passive_ip: None,
            max_bytes: 200 * 1024 * 1024,
            max_concurrent_uploads: 8,
            idle_secs: 300,
        }
    }
}

/// Runs the server until it fails.
pub async fn serve(config: Config, accounts: Arc<dyn Accounts>, sink: Arc<dyn Sink>) -> Result<(), String> {
    let max = config.max_bytes;
    let uploads = Arc::new(tokio::sync::Semaphore::new(config.max_concurrent_uploads.max(1)));
    let storage_sink = Arc::clone(&sink);
    let server = ServerBuilder::<Ingest, CameraUser>::with_user_detail_provider(
        Box::new(move || Ingest {
            sink: Arc::clone(&storage_sink),
            max_bytes: max,
            uploads: Arc::clone(&uploads),
        }),
        Arc::new(CameraUsers(Arc::clone(&accounts))),
    )
    .authenticator(Arc::new(CameraAuth(Arc::clone(&accounts))))
    .greeting("Camstead ingest")
    .ftps(config.certs_file.clone(), config.key_file.clone())
    .ftps_required(FtpsRequired::All, FtpsRequired::All)
    .passive_ports(config.passive_ports.clone())
    .passive_host(match config.passive_ip {
        Some(ip) => PassiveHost::Ip(ip),
        None => PassiveHost::FromConnection,
    })
    .idle_session_timeout(config.idle_secs)
    .build()
    .map_err(|e| e.to_string())?;
    tracing::info!(bind = %config.bind, "ftps ingest listening");
    server.listen(config.bind.clone()).await.map_err(|e| e.to_string())
}

#[derive(Debug)]
struct CameraAuth(Arc<dyn Accounts>);

#[async_trait]
impl Authenticator for CameraAuth {
    async fn authenticate(&self, username: &str, creds: &Credentials) -> Result<Principal, AuthenticationError> {
        let password = creds.password.as_deref().ok_or(AuthenticationError::BadPassword)?;
        match self.0.login(username, password).await {
            Some(_) => Ok(Principal {
                username: username.to_string(),
            }),
            None => {
                tracing::info!(user = %username, "ftps ingest: refused login");
                Err(AuthenticationError::BadPassword)
            }
        }
    }
}

/// A logged-in camera.
#[derive(Debug, Clone)]
pub struct CameraUser(pub IngestCamera);

impl fmt::Display for CameraUser {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.0.user)
    }
}

impl UserDetail for CameraUser {}

#[derive(Debug)]
struct CameraUsers(Arc<dyn Accounts>);

#[async_trait]
impl UserDetailProvider for CameraUsers {
    type User = CameraUser;

    async fn provide_user_detail(&self, principal: &Principal) -> Result<CameraUser, UserDetailError> {
        self.0
            .camera(&principal.username)
            .await
            .map(CameraUser)
            .ok_or_else(|| UserDetailError::new("unknown camera"))
    }
}

/// Only directories exist, and nothing is in them.
#[derive(Debug)]
pub struct Folder;

impl Metadata for Folder {
    fn len(&self) -> u64 {
        0
    }
    fn is_dir(&self) -> bool {
        true
    }
    fn is_file(&self) -> bool {
        false
    }
    fn is_symlink(&self) -> bool {
        false
    }
    fn modified(&self) -> StorageResult<SystemTime> {
        Ok(SystemTime::UNIX_EPOCH)
    }
    fn gid(&self) -> u32 {
        0
    }
    fn uid(&self) -> u32 {
        0
    }
}

/// The storage the server sees: takes files, gives nothing back.
#[derive(Debug)]
struct Ingest {
    sink: Arc<dyn Sink>,
    max_bytes: u64,
    uploads: Arc<tokio::sync::Semaphore>,
}

fn path_text(p: &Path) -> String {
    p.to_string_lossy().replace('\\', "/")
}

#[async_trait]
impl StorageBackend<CameraUser> for Ingest {
    type Metadata = Folder;

    async fn metadata<P: AsRef<Path> + Send + fmt::Debug>(&self, _user: &CameraUser, path: P) -> StorageResult<Folder> {
        // Every path is a folder (cameras make dated ones) except files,
        // which are never kept.
        if names::parse(&path_text(path.as_ref())).kind == UploadKind::Other {
            Ok(Folder)
        } else {
            Err(ErrorKind::PermanentFileNotAvailable.into())
        }
    }

    async fn list<P: AsRef<Path> + Send + fmt::Debug>(
        &self,
        _user: &CameraUser,
        _path: P,
    ) -> StorageResult<Vec<Fileinfo<PathBuf, Folder>>> {
        Ok(vec![])
    }

    async fn get<P: AsRef<Path> + Send + fmt::Debug>(
        &self,
        _user: &CameraUser,
        _path: P,
        _start_pos: u64,
    ) -> StorageResult<Box<dyn tokio::io::AsyncRead + Send + Sync + Unpin>> {
        Err(ErrorKind::PermissionDenied.into())
    }

    async fn put<P: AsRef<Path> + Send + fmt::Debug, R: tokio::io::AsyncRead + Send + Sync + Unpin + 'static>(
        &self,
        user: &CameraUser,
        input: R,
        path: P,
        start_pos: u64,
    ) -> StorageResult<u64> {
        if start_pos > 0 {
            // No resumed uploads: the camera sends the file again.
            return Err(ErrorKind::CommandNotImplemented.into());
        }
        if user.0.prefix.is_none() {
            return Err(Error::new(ErrorKind::LocalError, "no cloud recording plan for this camera"));
        }
        let _permit = tokio::time::timeout(std::time::Duration::from_secs(30), Arc::clone(&self.uploads).acquire_owned())
            .await
            .map_err(|_| Error::new(ErrorKind::LocalError, "ftps ingest busy"))?
            .map_err(|_| Error::new(ErrorKind::LocalError, "ftps ingest closed"))?;

        let path = path_text(path.as_ref());
        let name = names::parse(&path);
        if name.kind == UploadKind::Other {
            // Accepted and dropped without buffering in RAM (a camera's test file, say).
            let mut limited = input.take(self.max_bytes.saturating_add(1));
            let read = tokio::io::copy(&mut limited, &mut tokio::io::sink())
                .await
                .map_err(|e| Error::new(ErrorKind::ConnectionClosed, e))?;
            if read > self.max_bytes {
                return Err(ErrorKind::ExceededStorageAllocationError.into());
            }
            return Ok(read);
        }
        let limit = match name.kind {
            UploadKind::Picture => self.max_bytes.min(16 * 1024 * 1024),
            _ => self.max_bytes,
        };
        let mut buf = Vec::new();
        let read = match input.take(limit.saturating_add(1)).read_to_end(&mut buf).await {
            Ok(read) => read,
            Err(e) => {
                // A camera streams each file while it records: a cut upload
                // (a dropped connection) still plays up to its last whole
                // fragment, and the camera never sends it again.
                if name.kind == UploadKind::Clip
                    && let Some(end) = names::complete_fragments_end(&buf)
                {
                    buf.truncate(end);
                    let kept = Upload {
                        name,
                        path,
                        bytes: Bytes::from(buf),
                    };
                    match self.sink.store(&user.0, kept).await {
                        Ok(()) => tracing::info!(camera = %user.0.camera_id, "ftps ingest: kept a cut upload to its last whole fragment"),
                        Err(why) => tracing::warn!(camera = %user.0.camera_id, "ftps ingest: a cut upload wasn't kept: {why}"),
                    }
                }
                return Err(Error::new(ErrorKind::ConnectionClosed, e));
            }
        };
        if read as u64 > limit {
            return Err(ErrorKind::ExceededStorageAllocationError.into());
        }
        let upload = Upload {
            name,
            path,
            bytes: Bytes::from(buf),
        };
        self.sink.store(&user.0, upload).await.map_err(|why| {
            tracing::warn!(camera = %user.0.camera_id, "ftps ingest: storing failed: {why}");
            Error::new(ErrorKind::LocalError, why)
        })?;
        Ok(read as u64)
    }

    async fn del<P: AsRef<Path> + Send + fmt::Debug>(&self, _user: &CameraUser, _path: P) -> StorageResult<()> {
        Ok(())
    }

    async fn mkd<P: AsRef<Path> + Send + fmt::Debug>(&self, _user: &CameraUser, _path: P) -> StorageResult<()> {
        Ok(())
    }

    async fn rename<P: AsRef<Path> + Send + fmt::Debug>(&self, _user: &CameraUser, _from: P, _to: P) -> StorageResult<()> {
        Ok(())
    }

    async fn rmd<P: AsRef<Path> + Send + fmt::Debug>(&self, _user: &CameraUser, _path: P) -> StorageResult<()> {
        Ok(())
    }

    async fn cwd<P: AsRef<Path> + Send + fmt::Debug>(&self, _user: &CameraUser, _path: P) -> StorageResult<()> {
        Ok(())
    }
}
