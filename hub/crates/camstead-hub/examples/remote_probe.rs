//! Manual remote-access check, playing the phone's part: pair a new device
//! (with an Ed25519 key) with a running hub, then reach the hub only through
//! the rendezvous and a WebRTC data channel.
//!
//! `cargo run -p camstead-hub --example remote_probe -- '<camstead://pair?... link>' http://127.0.0.1:8787`
//! (`PROBE_IP=<this machine's LAN address>` for a hub in an emulator)
//!
//! A console link (`make pair`) pairs only a hub's first device: on a hub
//! that has an owner, pass an invite (the app's Share, or `POST
//! /v1/invites` / `POST /v1/pairing-codes` with an owner's or admin's token).

use std::net::SocketAddr;
use std::time::{Duration, Instant};

use aws_lc_rs::rand::SystemRandom;
use aws_lc_rs::signature::{ED25519, Ed25519KeyPair, KeyPair, UnparsedPublicKey};
use base64::Engine;
use base64::engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD};
use futures::{SinkExt, StreamExt};
use serde_json::{Value, json};
use str0m::change::SdpAnswer;
use str0m::net::{Protocol, Receive};
use str0m::{Candidate, Event, Input, Output, RtcConfig};
use tokio_tungstenite::tungstenite::Message;

fn param<'a>(uri: &'a str, key: &str) -> &'a str {
    uri.split(['?', '&'])
        .find_map(|kv| kv.strip_prefix(&format!("{key}=")))
        .unwrap_or("")
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let _ = rustls::crypto::aws_lc_rs::default_provider().install_default();
    let mut args = std::env::args().skip(1);
    let link = args.next().expect("pairing link");
    let cloud = args.next().unwrap_or_else(|| "http://127.0.0.1:8787".into());
    let (hub_id, addr, code) = (
        param(&link, "h").to_string(),
        param(&link, "a").split(',').next().unwrap().to_string(),
        param(&link, "c"),
    );

    // 1. Pair over the LAN with a fresh device key.
    let pkcs8 = Ed25519KeyPair::generate_pkcs8(&SystemRandom::new()).unwrap();
    let key = Ed25519KeyPair::from_pkcs8(pkcs8.as_ref()).unwrap();
    let http = reqwest::Client::builder().tls_danger_accept_invalid_certs(true).build()?;
    let paired: Value = http
        .post(format!("https://{addr}/v1/pair"))
        .json(&json!({ "code": code, "deviceName": "Remote probe", "platform": "desktop", "publicKey": URL_SAFE_NO_PAD.encode(key.public_key().as_ref()) }))
        .send()
        .await?
        .json()
        .await?;
    let device_id = paired["deviceId"].as_str().expect("paired").to_string();
    let hub_key = URL_SAFE_NO_PAD.decode(paired["hub"]["publicKey"].as_str().unwrap())?;
    println!("paired as {device_id} ({})", paired["role"]);

    // 2. A WebRTC offer with the `api` data channel. Its one candidate is on
    // the hub's network, or on `PROBE_IP` when the hub can't reach that
    // address (a hub in an emulator sees 127.0.0.1 as itself).
    let lan_ip: std::net::IpAddr = match std::env::var("PROBE_IP") {
        Ok(ip) => ip.parse()?,
        Err(_) => addr.parse::<SocketAddr>()?.ip(),
    };
    let socket = camstead_udp::bind_std(SocketAddr::new(lan_ip, 0))?;
    socket.set_nonblocking(true)?;
    let local = socket.local_addr()?;
    let mut rtc = RtcConfig::new().build(Instant::now());
    rtc.add_local_candidate(Candidate::host(local, "udp")?);
    let mut change = rtc.sdp_api();
    let cid = change.add_channel("api".into());
    let (offer, pending) = change.apply().expect("an offer");

    // 3. Through the rendezvous, signed end to end.
    let session_id = uuid::Uuid::now_v7().to_string();
    let body = URL_SAFE_NO_PAD.encode(json!({ "kind": "offer", "sdp": offer.to_sdp_string() }).to_string());
    let signed = format!("camstead-rv:{session_id}:1:{body}");
    let envelope = json!({
        "from": device_id, "seq": 1,
        "sentAt": chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true),
        "body": body, "signature": URL_SAFE_NO_PAD.encode(key.sign(signed.as_bytes()).as_ref()),
    });
    let ws_url = format!("{}/v1/device?role=device", cloud.replacen("http", "ws", 1));
    let (mut ws, _) = tokio_tungstenite::connect_async(ws_url.as_str()).await?;
    let t0 = Instant::now();
    ws.send(Message::Text(
        json!({ "type": "connect", "hubId": hub_id, "sessionId": session_id, "envelope": envelope })
            .to_string()
            .into(),
    ))
    .await?;
    let answer = loop {
        let msg = tokio::time::timeout(Duration::from_secs(15), ws.next()).await?.expect("ws open")?;
        let Message::Text(t) = msg else { continue };
        let v: Value = serde_json::from_str(&t)?;
        match v["type"].as_str() {
            Some("signal") => {
                let env = &v["envelope"];
                let (seq, body) = (env["seq"].as_u64().unwrap(), env["body"].as_str().unwrap());
                let sig = URL_SAFE_NO_PAD.decode(env["signature"].as_str().unwrap())?;
                UnparsedPublicKey::new(&ED25519, &hub_key)
                    .verify(format!("camstead-rv:{session_id}:{seq}:{body}").as_bytes(), &sig)
                    .map_err(|_| anyhow::anyhow!("hub signature doesn't verify"))?;
                let b: Value = serde_json::from_slice(&URL_SAFE_NO_PAD.decode(body)?)?;
                break b["sdp"].as_str().unwrap().to_string();
            }
            Some("error") => anyhow::bail!("rendezvous error: {v}"),
            _ => {}
        }
    };
    println!("answer via rendezvous in {:?} (hub signature verified)", t0.elapsed());
    rtc.sdp_api().accept_answer(pending, SdpAnswer::from_sdp_string(&answer)?)?;

    // 4. Run WebRTC until the channel opens, then call the API through it.
    let requests = [
        json!({ "id": 1, "method": "GET", "path": "/v1/hub", "body": null }),
        json!({ "id": 2, "method": "GET", "path": "/v1/cameras", "body": null }),
        json!({ "id": 3, "method": "GET", "path": "/v1/mode", "body": null }),
    ];
    let mut sent = false;
    let mut parts: std::collections::HashMap<u64, (usize, Vec<String>, u16)> = Default::default();
    let mut camera_id: Option<String> = None;
    let mut buf = vec![0u8; 2000];
    let deadline = Instant::now() + Duration::from_secs(30);
    let mut done = 0;
    while Instant::now() < deadline && done < 4 {
        let timeout = loop {
            match rtc.poll_output()? {
                Output::Timeout(t) => break t,
                Output::Transmit(t) => {
                    let _ = socket.send_to(&t.contents, t.destination);
                }
                Output::Event(Event::ChannelOpen(id, label)) if id == cid => {
                    println!("data channel '{label}' open after {:?}", t0.elapsed());
                    if !sent {
                        for r in &requests {
                            rtc.channel(cid).unwrap().write(false, r.to_string().as_bytes())?;
                        }
                        sent = true;
                    }
                }
                Output::Event(Event::ChannelData(d)) => {
                    let v: Value = serde_json::from_slice(&d.data)?;
                    let id = v["id"].as_u64().unwrap_or(0);
                    let entry = parts.entry(id).or_insert((
                        v["parts"].as_u64().unwrap_or(1) as usize,
                        Vec::new(),
                        v["status"].as_u64().unwrap_or(0) as u16,
                    ));
                    entry.1.push(v["data"].as_str().unwrap_or("").to_string());
                    if entry.1.len() == entry.0 {
                        let bytes: Vec<u8> = entry.1.iter().flat_map(|p| STANDARD.decode(p).unwrap()).collect();
                        let status = entry.2;
                        done += 1;
                        if id == 4 {
                            println!(
                                "#4 snapshot over the data channel: HTTP {status}, {} bytes in {} parts, JPEG={}",
                                bytes.len(),
                                entry.0,
                                bytes.starts_with(&[0xff, 0xd8])
                            );
                            continue;
                        }
                        let body: Value = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
                        println!("#{id} HTTP {status}: {}", body.to_string().chars().take(160).collect::<String>());
                        if id == 2
                            && let Some(c) = body["cameras"][0]["id"].as_str()
                        {
                            camera_id = Some(c.to_string());
                            let req = json!({ "id": 4, "method": "GET", "path": format!("/v1/cameras/{c}/snapshot"), "body": null });
                            rtc.channel(cid).unwrap().write(false, req.to_string().as_bytes())?;
                        } else if id == 2 {
                            done += 1; // no camera: skip the snapshot
                        }
                    }
                }
                Output::Event(_) => {}
            }
        };
        let wait = timeout.saturating_duration_since(Instant::now()).min(Duration::from_millis(5));
        tokio::time::sleep(wait).await;
        match socket.recv_from(&mut buf) {
            Ok((n, source)) => {
                rtc.handle_input(Input::Receive(
                    Instant::now(),
                    Receive {
                        proto: Protocol::Udp,
                        source,
                        destination: local,
                        contents: buf[..n].try_into()?,
                    },
                ))?;
            }
            Err(_) => rtc.handle_input(Input::Timeout(Instant::now()))?,
        }
    }
    println!("{} of 4 responses; camera {:?}", done.min(4), camera_id);
    Ok(())
}
