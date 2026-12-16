//! The FTPS ingest end to end: a real FTPS client (curl, as a camera's
//! FTP client would) uploads over explicit TLS; the clip lands in a bucket
//! under the camera's prefix; a wrong password, plaintext FTP and a camera
//! without a plan are refused. Skipped where curl isn't installed.

use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use camstead_core::clock::SystemClock;
use camstead_core::recording::ObjectName;
use camstead_ftps::bucket::BucketSink;
use camstead_ftps::{Accounts, Config, IngestCamera};
use futures::StreamExt;
use object_store::ObjectStore;
use object_store::memory::InMemory;

#[derive(Debug, Default)]
struct StaticAccounts(HashMap<String, (String, IngestCamera)>);

#[async_trait]
impl Accounts for StaticAccounts {
    async fn login(&self, user: &str, password: &str) -> Option<IngestCamera> {
        self.0.get(user).filter(|(p, _)| p == password).map(|(_, c)| c.clone())
    }
    async fn camera(&self, user: &str) -> Option<IngestCamera> {
        self.0.get(user).map(|(_, c)| c.clone())
    }
}

fn free_port() -> u16 {
    std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port()
}

/// A tiny MP4 whose `mvhd` says 14.7 s.
fn clip() -> Vec<u8> {
    let mut mvhd = vec![0u8, 0, 0, 0];
    mvhd.extend_from_slice(&[0; 8]);
    mvhd.extend_from_slice(&1000u32.to_be_bytes());
    mvhd.extend_from_slice(&14_700u32.to_be_bytes());
    mvhd.extend_from_slice(&[0; 80]);
    let boxed = |kind: &[u8], body: &[u8]| {
        let mut b = ((body.len() + 8) as u32).to_be_bytes().to_vec();
        b.extend_from_slice(kind);
        b.extend_from_slice(body);
        b
    };
    [
        boxed(b"ftyp", b"isom\0\0\0\0isom"),
        boxed(b"moov", &boxed(b"mvhd", &mvhd)),
        boxed(b"mdat", &[7; 2048]),
    ]
    .concat()
}

fn curl(args: &[&str]) -> std::process::Output {
    std::process::Command::new("curl").args(args).output().expect("curl")
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn clips_come_in_over_ftps_and_land_under_the_cameras_prefix() {
    if std::process::Command::new("curl").arg("--version").output().is_err() {
        eprintln!("skipped: no curl");
        return;
    }
    let dir = std::env::temp_dir().join(format!("camstead-ftps-test-{}", camstead_core::ids::new_id()));
    std::fs::create_dir_all(&dir).unwrap();
    let cert = rcgen::generate_simple_self_signed(vec!["localhost".into(), "127.0.0.1".into()]).unwrap();
    let (certs, key) = (dir.join("cert.pem"), dir.join("key.pem"));
    std::fs::write(&certs, cert.cert.pem()).unwrap();
    std::fs::write(&key, cert.signing_key.serialize_pem()).unwrap();

    let mut accounts = StaticAccounts::default();
    let porch = IngestCamera {
        user: "cam-porch".into(),
        hub_id: "hub".into(),
        camera_id: "porch".into(),
        prefix: Some("r7/hub/porch/sub/".into()),
    };
    accounts.0.insert("cam-porch".into(), ("porch-secret-1".into(), porch));
    let unpaid = IngestCamera {
        user: "cam-shed".into(),
        hub_id: "hub".into(),
        camera_id: "shed".into(),
        prefix: None,
    };
    accounts.0.insert("cam-shed".into(), ("shed-secret-2".into(), unpaid));
    let bucket: Arc<dyn ObjectStore> = Arc::new(InMemory::new());
    let sink = Arc::new(BucketSink::new(Arc::clone(&bucket), Arc::new(SystemClock)));

    let port = free_port();
    let data = free_port();
    let mut config = Config::new(format!("127.0.0.1:{port}"), &certs, &key);
    config.passive_ports = data..=data;
    tokio::spawn(camstead_ftps::serve(config, Arc::new(accounts), sink));
    for _ in 0..50 {
        if tokio::net::TcpStream::connect(("127.0.0.1", port)).await.is_ok() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }

    let file = dir.join("Porch_00_20261012153012.mp4");
    std::fs::write(&file, clip()).unwrap();
    let file = file.to_str().unwrap().to_string();
    let url = |path: &str| format!("ftp://127.0.0.1:{port}{path}");
    let upload = |user: &'static str, pass: &'static str, tls: bool, path: &'static str| {
        let (file, url) = (file.clone(), url(path));
        tokio::task::spawn_blocking(move || {
            let creds = format!("{user}:{pass}");
            let mut args = vec![
                "-sS",
                "--max-time",
                "20",
                "--ftp-create-dirs",
                "-T",
                file.as_str(),
                "--user",
                creds.as_str(),
            ];
            if tls {
                args.extend(["--ssl-reqd", "-k"]);
            }
            args.push(url.as_str());
            curl(&args)
        })
    };

    // A camera's upload, into its dated folder.
    let out = upload("cam-porch", "porch-secret-1", true, "/2026/10/12/").await.unwrap();
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    let keys: Vec<_> = bucket
        .list(None)
        .collect::<Vec<_>>()
        .await
        .into_iter()
        .map(|m| m.unwrap())
        .collect();
    assert_eq!(keys.len(), 1, "{keys:?}");
    let key = keys[0].location.to_string();
    assert!(key.starts_with("r7/hub/porch/sub/"), "{key}");
    let name = ObjectName::parse(keys[0].location.filename().unwrap()).unwrap();
    assert_eq!((name.duration_ms, name.sealed), (14_700, false));
    use object_store::ObjectStoreExt;
    let stored = bucket.get(&keys[0].location).await.unwrap().bytes().await.unwrap();
    assert_eq!(stored.as_ref(), clip().as_slice());

    // A wrong password, plain FTP, a camera without a plan: refused.
    assert!(!upload("cam-porch", "nope", true, "/").await.unwrap().status.success());
    assert!(
        !upload("cam-porch", "porch-secret-1", false, "/").await.unwrap().status.success(),
        "TLS is required"
    );
    assert!(!upload("cam-shed", "shed-secret-2", true, "/").await.unwrap().status.success());
    assert_eq!(bucket.list(None).collect::<Vec<_>>().await.len(), 1, "nothing else arrived");
    let _ = std::fs::remove_dir_all(&dir);
}
