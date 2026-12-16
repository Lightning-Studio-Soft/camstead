//! One hub per data folder and per machine (ADR 0109): a second
//! `camstead-hub` on the same folder, or on a port another hub answers on,
//! stops at once with a message that says why, and touches nothing. The
//! Camstead app's hub takes the same checks (`camstead-embed`).

use std::process::{Command, Output, Stdio};
use std::time::{Duration, Instant};

fn free_tcp_port() -> u16 {
    std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port()
}

fn free_udp_port() -> u16 {
    camstead_udp::bind_std("0.0.0.0:0").unwrap().local_addr().unwrap().port()
}

fn hub(dir: &std::path::Path, port: u16) -> Command {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_camstead-hub"));
    cmd.arg("--data-dir")
        .arg(dir)
        .args([
            "--no-cloud",
            "--port",
            &port.to_string(),
            "--udp-port",
            &free_udp_port().to_string(),
            "run",
        ])
        .env("RUST_LOG", "info")
        .env("NO_COLOR", "1")
        .stdin(Stdio::null());
    cmd
}

/// Runs a hub that must refuse to start: its output, within a minute.
fn refused(mut cmd: Command) -> Output {
    let mut child = cmd.stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().unwrap();
    let deadline = Instant::now() + Duration::from_secs(60);
    while child.try_wait().unwrap().is_none() {
        if Instant::now() > deadline {
            let _ = child.kill();
            panic!("the second hub kept running");
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    child.wait_with_output().unwrap()
}

fn text(o: &Output) -> String {
    format!("{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr))
}

#[test]
fn a_second_hub_on_the_folder_or_the_port_stops_at_once() {
    let base = std::env::temp_dir().join(format!("camstead-one-hub-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&base);
    let (first_dir, other_dir) = (base.join("first"), base.join("other"));
    let port = free_tcp_port();
    let mut first = hub(&first_dir, port).stdout(Stdio::null()).stderr(Stdio::null()).spawn().unwrap();
    let deadline = Instant::now() + Duration::from_secs(60);
    while std::net::TcpStream::connect(("127.0.0.1", port)).is_err() {
        assert!(Instant::now() < deadline, "the first hub never served its API");
        assert!(first.try_wait().unwrap().is_none(), "the first hub stopped");
        std::thread::sleep(Duration::from_millis(200));
    }

    // The same folder, another port: the lock.
    let same_folder = refused(hub(&first_dir, free_tcp_port()));
    let out = text(&same_folder);
    assert!(!same_folder.status.success(), "{out}");
    assert!(out.contains("another Camstead hub is using"), "{out}");

    // Another folder, the same port: the port.
    let same_port = refused(hub(&other_dir, port));
    let out = text(&same_port);
    assert!(!same_port.status.success(), "{out}");
    assert!(out.contains(&format!("answers on port {port}")), "{out}");
    // It stopped before making a database of its own.
    assert!(!other_dir.join("hub.db").exists(), "{out}");

    let _ = first.kill();
    let _ = first.wait();
    let _ = std::fs::remove_dir_all(&base);
}
