//! The kit against both sample drivers (they must pass) and against broken
//! drivers (they must fail). Streams come from a tiny RTSP server that
//! answers DESCRIBE with a test pattern's SDP, so no camera is needed.

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use tokio::io::{AsyncReadExt, AsyncWriteExt};

/// ffmpeg's testsrc2 at 896×512 through mediamtx, as it describes itself.
const SDP: &str = "v=0\r\no=- 0 0 IN IP4 127.0.0.1\r\ns=No Name\r\nc=IN IP4 0.0.0.0\r\nt=0 0\r\nm=video 0 RTP/AVP 96\r\na=control:trackID=0\r\na=rtpmap:96 H264/90000\r\na=fmtp:96 packetization-mode=1; profile-level-id=42C01F; sprop-parameter-sets=Z0LAH9oDgEGwEQAAAwABAAADABSPGDKg,aM4PyA==\r\n";

/// Answers OPTIONS and DESCRIBE on 127.0.0.1; returns the port.
async fn rtsp_server() -> u16 {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    tokio::spawn(async move {
        while let Ok((mut sock, _)) = listener.accept().await {
            tokio::spawn(async move {
                let mut buf = Vec::new();
                let mut chunk = [0u8; 4096];
                loop {
                    let Ok(n) = sock.read(&mut chunk).await else { return };
                    if n == 0 {
                        return;
                    }
                    buf.extend_from_slice(&chunk[..n]);
                    while let Some(end) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
                        let head = String::from_utf8_lossy(&buf[..end]).into_owned();
                        buf.drain(..end + 4);
                        let mut lines = head.lines();
                        let first = lines.next().unwrap_or_default().to_string();
                        let cseq = lines
                            .find_map(|l| l.strip_prefix("CSeq:").or_else(|| l.strip_prefix("Cseq:")))
                            .unwrap_or("1")
                            .trim()
                            .to_string();
                        let url = first.split(' ').nth(1).unwrap_or_default().to_string();
                        let reply = if first.starts_with("DESCRIBE") {
                            format!(
                                "RTSP/1.0 200 OK\r\nCSeq: {cseq}\r\nContent-Base: {url}/\r\nContent-Type: application/sdp\r\nContent-Length: {}\r\n\r\n{SDP}",
                                SDP.len()
                            )
                        } else {
                            format!("RTSP/1.0 200 OK\r\nCSeq: {cseq}\r\nPublic: OPTIONS, DESCRIBE\r\n\r\n")
                        };
                        if sock.write_all(reply.as_bytes()).await.is_err() {
                            return;
                        }
                    }
                }
            });
        }
    });
    port
}

fn hub_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// The Rust sample (`camstead-driver-sdk`'s example), built if it's stale.
fn rust_sample() -> PathBuf {
    let status = Command::new(env!("CARGO"))
        .current_dir(hub_dir())
        .args(["build", "-q", "-p", "camstead-driver-sdk", "--example", "sample"])
        .status()
        .expect("cargo runs");
    assert!(status.success(), "building the sample driver");
    let exe = std::env::current_exe().unwrap();
    // target/<profile>/deps/kit-… → target/<profile>/examples/sample
    exe.parent()
        .unwrap()
        .parent()
        .unwrap()
        .join("examples")
        .join(format!("sample{}", std::env::consts::EXE_SUFFIX))
}

fn works(program: &Path, args: &[&str]) -> bool {
    Command::new(program).args(args).output().is_ok_and(|o| o.status.success())
}

/// `python3`, or on Windows `python` (the installer's name for it).
fn python() -> Option<&'static str> {
    ["python3", "python"]
        .into_iter()
        .take(if cfg!(windows) { 2 } else { 1 })
        .find(|p| works(Path::new(p), &["--version"]))
}

/// A POSIX shell for the scripted drivers: `sh` on the PATH, or Git for
/// Windows' `bin\sh.exe` (which puts its own sed and printf on the PATH).
fn shell() -> Option<String> {
    if works(Path::new("sh"), &["-c", "exit 0"]) {
        return Some("sh".into());
    }
    #[cfg(windows)]
    for root in ["ProgramFiles", "ProgramW6432"].into_iter().filter_map(std::env::var_os) {
        let sh = PathBuf::from(root).join("Git").join("bin").join("sh.exe");
        if works(&sh, &["-c", "exit 0"]) {
            return sh.to_str().map(String::from);
        }
    }
    eprintln!("SKIPPED: no sh (on Windows, Git for Windows has one)");
    None
}

async fn kit(args: &[&str], driver: &[&str], envs: &[(&str, &str)]) -> Output {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_camstead-driver-kit"));
    cmd.args(args).arg("--").args(driver);
    for (k, v) in envs {
        cmd.env(k, v);
    }
    let out = tokio::task::spawn_blocking(move || cmd.output()).await.unwrap().unwrap();
    println!("{}", String::from_utf8_lossy(&out.stdout));
    out
}

fn stdout(o: &Output) -> String {
    String::from_utf8_lossy(&o.stdout).into_owned()
}

async fn passes(driver: &[&str]) {
    let port = rtsp_server().await;
    let options = format!(r#"{{"mainUrl":"rtsp://127.0.0.1:{port}/qa"}}"#);
    let out = kit(
        &[
            "--host",
            "127.0.0.1",
            "--username",
            "admin",
            "--password",
            "test-pattern",
            "--options",
            &options,
            "--events-wait",
            "10",
        ],
        driver,
        &[("SAMPLE_EVENT_SECONDS", "0.5")],
    )
    .await;
    let text = stdout(&out);
    assert!(out.status.success(), "the sample must pass the kit:\n{text}");
    for check in [
        "PASS  initialize",
        "PASS  unknown method",
        "PASS  wrong password",
        "PASS  connect",
        "PASS  stream sub",
        "H.264 896x512",
        "PASS  snapshot sub",
        "PASS  events",
        "PASS  ptz",
        "SKIP  siren                  not sounded",
        "PASS  restore",
        "PASS  closed camera",
        "PASS  stdout",
        "PASS  passwords",
        "PASS  exit",
        " 0 failed",
    ] {
        assert!(text.contains(check), "missing {check:?}:\n{text}");
    }
}

#[tokio::test]
async fn the_rust_sample_passes() {
    let sample = rust_sample();
    passes(&[sample.to_str().unwrap()]).await;
}

#[tokio::test]
async fn the_python_sample_passes() {
    let Some(python) = python() else {
        eprintln!("SKIPPED: no python3 on PATH (run the tests in the dev shell)");
        return;
    };
    let script = hub_dir().join("drivers/sample-python/driver.py");
    passes(&[python, script.to_str().unwrap()]).await;
}

#[tokio::test]
async fn a_driver_that_never_answers_fails() {
    let Some(sh) = shell() else { return };
    // Reads its input and says nothing.
    let out = kit(&["--events-wait", "1"], &[&sh, "-c", "cat > /dev/null"], &[]).await;
    let text = stdout(&out);
    assert!(!out.status.success(), "{text}");
    assert!(text.contains("FAIL  initialize") && text.contains("no answer"), "{text}");
}

#[tokio::test]
async fn a_driver_that_prints_to_stdout_fails() {
    let Some(sh) = shell() else { return };
    // Answers initialize properly, but logs to stdout, and nothing else.
    let script = r#"read -r l; echo 'starting up'; printf '%s\n' '{"jsonrpc":"2.0","id":1,"result":{"protocol":1,"brand":"noisy","name":"Noisy"}}'; while read -r l; do :; done"#;
    let out = kit(&[], &[&sh, "-c", script], &[]).await;
    let text = stdout(&out);
    assert!(!out.status.success(), "{text}");
    assert!(text.contains("PASS  initialize"), "{text}");
    assert!(text.contains("FAIL  stdout") && text.contains("isn't a JSON-RPC message"), "{text}");
    assert!(text.contains("FAIL  unknown method"), "{text}");
}

#[tokio::test]
async fn a_built_in_brand_is_refused() {
    let Some(sh) = shell() else { return };
    let script = r#"read -r l; printf '%s\n' '{"jsonrpc":"2.0","id":1,"result":{"protocol":1,"brand":"reolink","name":"Fake"}}'; while read -r l; do :; done"#;
    let out = kit(&[], &[&sh, "-c", script], &[]).await;
    assert!(!out.status.success());
    assert!(stdout(&out).contains("is a built-in brand's id"));
}
