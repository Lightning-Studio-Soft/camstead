//! camstead-tutk's DTLS over plain UDP, for the QA's interop checks with
//! pion/dtls and go2rtc's suite (`docs/qa/2026-10-23-tutk`): never pointed
//! at a camera.
//!
//!   dtls_peer connect <addr> <enr> ccac|cbc <message>   the client
//!   dtls_peer listen <addr> <enr> ccac|cbc [verify]      the server, echoing
//!
//! Each prints one JSON line: whether the handshake finished, the suite,
//! what came back.

use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Duration;

use camstead_tutk::dtls::conn::{self, Udp, udp_inbound};
use camstead_tutk::dtls::{Config, Role, Suite};
use camstead_tutk::iotc;

fn suite(s: &str) -> Suite {
    if s == "cbc" {
        Suite::PskAes128CbcSha256
    } else {
        Suite::EcdhePskChacha20
    }
}

fn only_loopback(addr: &SocketAddr) {
    let ok = match addr.ip() {
        std::net::IpAddr::V4(v4) => v4.is_loopback() || v4.octets()[..2] == [10, 77],
        std::net::IpAddr::V6(v6) => v6.is_loopback(),
    };
    assert!(ok, "only the QA's own addresses (127.x, 10.77.x)");
}

#[tokio::main]
async fn main() {
    let args: Vec<String> = std::env::args().collect();
    let addr: SocketAddr = args[2].parse().expect("an address");
    only_loopback(&addr);
    let psk = iotc::psk(&args[3]).to_vec();
    let s = suite(&args[4]);
    match args[1].as_str() {
        "connect" => {
            let socket = Arc::new(camstead_udp::bind("127.0.0.1:0").await.expect("a socket"));
            let (inbound, _, _t) = udp_inbound(Arc::clone(&socket), Some(addr));
            let r = conn::connect(
                Config::new(Role::Client, s, psk),
                Arc::new(Udp { socket, peer: addr }),
                inbound,
                Duration::from_secs(8),
            )
            .await;
            match r {
                Ok((tx, mut rx)) => {
                    tx.send(args[5].as_bytes().to_vec()).await.expect("sent");
                    let got = tokio::time::timeout(Duration::from_secs(5), rx.recv()).await.ok().flatten();
                    println!(
                        "{}",
                        serde_json_line(&[
                            ("handshake", "true".into()),
                            ("suite", format!("\"{:#06x}\"", s.id())),
                            ("got", format!("{:?}", String::from_utf8_lossy(&got.unwrap_or_default()))),
                        ])
                    );
                    tx.close().await;
                    tokio::time::sleep(Duration::from_millis(200)).await;
                }
                Err(e) => println!(
                    "{}",
                    serde_json_line(&[("handshake", "false".into()), ("error", format!("{:?}", e.to_string()))])
                ),
            }
        }
        "listen" => {
            let socket = Arc::new(camstead_udp::bind(addr).await.expect("the address"));
            let (inbound, first, _t) = udp_inbound(Arc::clone(&socket), None);
            eprintln!("ready");
            let peer = first.await.expect("a client");
            let mut cfg = Config::new(Role::Server, s, psk);
            cfg.hello_verify = args.get(5).is_some_and(|a| a == "verify");
            match conn::connect(cfg, Arc::new(Udp { socket, peer }), inbound, Duration::from_secs(8)).await {
                Ok((tx, mut rx)) => {
                    let got = tokio::time::timeout(Duration::from_secs(5), rx.recv())
                        .await
                        .ok()
                        .flatten()
                        .unwrap_or_default();
                    let mut echo = b"echo:".to_vec();
                    echo.extend_from_slice(&got);
                    let ok = tx.send(echo).await.is_ok();
                    println!(
                        "{}",
                        serde_json_line(&[
                            ("handshake", "true".into()),
                            ("suite", format!("\"{:#06x}\"", s.id())),
                            ("got", format!("{:?}", String::from_utf8_lossy(&got))),
                            ("echoed", ok.to_string()),
                        ])
                    );
                    tokio::time::sleep(Duration::from_millis(500)).await;
                }
                Err(e) => println!(
                    "{}",
                    serde_json_line(&[("handshake", "false".into()), ("error", format!("{:?}", e.to_string()))])
                ),
            }
        }
        other => panic!("unknown command {other}"),
    }
}

/// A JSON object from already-encoded values (no serde here).
fn serde_json_line(fields: &[(&str, String)]) -> String {
    let parts: Vec<String> = fields.iter().map(|(k, v)| format!("\"{k}\":{v}")).collect();
    format!("{{{}}}", parts.join(","))
}
