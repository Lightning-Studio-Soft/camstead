//! The `camstead-hub` binary itself, on every platform it runs on: a fresh
//! hub starts, serves its API and stops cleanly when asked the way a
//! terminal asks. Ctrl+C on Unix (SIGINT); on Windows Ctrl+Break, sent to
//! the hub's own process group, which is how one program stops a console
//! program it started (Ctrl+C can't be sent to another group there).

use std::io::{BufRead, BufReader, Read};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc;
use std::time::{Duration, Instant};

fn free_tcp_port() -> u16 {
    std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port()
}

fn free_udp_port() -> u16 {
    camstead_udp::bind_std("0.0.0.0:0").unwrap().local_addr().unwrap().port()
}

/// Every line the hub writes, from both of its outputs.
fn lines(child: &mut Child) -> mpsc::Receiver<String> {
    let (tx, rx) = mpsc::channel();
    fn forward(out: impl Read + Send + 'static, tx: mpsc::Sender<String>) {
        std::thread::spawn(move || {
            for line in BufReader::new(out).lines().map_while(Result::ok) {
                if tx.send(line).is_err() {
                    return;
                }
            }
        });
    }
    forward(child.stdout.take().unwrap(), tx.clone());
    forward(child.stderr.take().unwrap(), tx);
    rx
}

/// Waits for a line containing `text`; every line read goes into `log`.
fn wait_for(rx: &mpsc::Receiver<String>, log: &mut Vec<String>, text: &str, within: Duration) -> bool {
    let deadline = Instant::now() + within;
    while let Some(left) = deadline.checked_duration_since(Instant::now()) {
        match rx.recv_timeout(left) {
            Ok(line) => {
                let found = line.contains(text);
                log.push(line);
                if found {
                    return true;
                }
            }
            Err(_) => return false,
        }
    }
    false
}

/// Asks the hub to stop as a terminal would; false when this platform's
/// way isn't available here (a Windows test run without a console).
fn ask_to_stop(child: &Child) -> bool {
    #[cfg(unix)]
    {
        // SAFETY: kill(2) on the child this test started.
        unsafe { libc::kill(child.id() as i32, libc::SIGINT) == 0 }
    }
    #[cfg(windows)]
    {
        use windows_sys::Win32::System::Console::{CTRL_BREAK_EVENT, GenerateConsoleCtrlEvent};
        // SAFETY: the child's process group is its id (CREATE_NEW_PROCESS_GROUP).
        unsafe { GenerateConsoleCtrlEvent(CTRL_BREAK_EVENT, child.id()) != 0 }
    }
}

#[test]
fn the_hub_starts_and_stops_when_asked() {
    let dir = std::env::temp_dir().join(format!("camstead-shutdown-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let (port, udp) = (free_tcp_port(), free_udp_port());
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_camstead-hub"));
    cmd.arg("--data-dir")
        .arg(&dir)
        .args(["--no-cloud", "--port", &port.to_string(), "--udp-port", &udp.to_string(), "run"])
        .env("RUST_LOG", "info")
        .env("NO_COLOR", "1")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        // CREATE_NEW_PROCESS_GROUP: Ctrl+Break reaches the hub alone.
        cmd.creation_flags(0x0000_0200);
    }
    let mut child = cmd.spawn().expect("the hub starts");
    let rx = lines(&mut child);
    let mut log = Vec::new();
    let up = wait_for(&rx, &mut log, "api on https://", Duration::from_secs(60));
    if !up {
        let _ = child.kill();
    }
    assert!(up, "the hub never served its API:\n{}", log.join("\n"));
    // The first start made the hub's database and keys, owner-only
    // (Windows' access lists: camstead-store's `private` tests).
    for file in [dir.join("hub.db"), dir.join("identity.pk8"), dir.join("tls").join("key.pem")] {
        assert!(file.exists(), "{} is missing", file.display());
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(&file).unwrap().permissions().mode() & 0o777;
            assert_eq!(mode, 0o600, "{}", file.display());
        }
    }

    if !ask_to_stop(&child) {
        let _ = child.kill();
        let _ = child.wait();
        let _ = std::fs::remove_dir_all(&dir);
        eprintln!("SKIPPED: no console to send Ctrl+Break through");
        return;
    }
    let stopped = wait_for(&rx, &mut log, "shutting down", Duration::from_secs(10));
    let deadline = Instant::now() + Duration::from_secs(20);
    let status = loop {
        if let Some(status) = child.try_wait().unwrap() {
            break Some(status);
        }
        if Instant::now() > deadline {
            let _ = child.kill();
            break None;
        }
        std::thread::sleep(Duration::from_millis(100));
    };
    log.extend(rx.try_iter());
    let _ = std::fs::remove_dir_all(&dir);
    assert!(stopped, "no \"shutting down\":\n{}", log.join("\n"));
    assert!(status.is_some_and(|s| s.success()), "exit {status:?}:\n{}", log.join("\n"));
}
