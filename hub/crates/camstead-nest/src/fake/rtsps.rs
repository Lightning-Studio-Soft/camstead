//! The fake's RTSPS server, as Google's for the older Nest cameras: TLS
//! with a certificate its own authority signed (the hub trusts it only
//! through that authority, as it trusts Google's through the web's), a
//! stream's link checked by its `auth` token, interleaved TCP, the test
//! pattern as H.264 (FU-A) and an AAC-LC tone (RFC 3640, AAC-hbr). The
//! connection closes when the stream is stopped or expires unextended.

use std::sync::Arc;
use std::time::Duration;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as B64;
use rustls::pki_types::{CertificateDer, PrivateKeyDer, PrivatePkcs8KeyDer};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use tokio::sync::{mpsc, oneshot};
use tokio_rustls::TlsAcceptor;

use super::{AAC_TONE, Shared};

/// The fake's authority and its server certificate.
pub struct Tls {
    ca: Vec<u8>,
    config: Arc<rustls::ServerConfig>,
}

impl Default for Tls {
    fn default() -> Self {
        Self::new()
    }
}

impl Tls {
    /// A new authority, and a certificate for `127.0.0.1` and `localhost`
    /// it signed.
    pub fn new() -> Self {
        let ca_key = rcgen::KeyPair::generate().expect("a key");
        let mut ca_params = rcgen::CertificateParams::new(Vec::<String>::new()).expect("params");
        ca_params.is_ca = rcgen::IsCa::Ca(rcgen::BasicConstraints::Unconstrained);
        ca_params
            .distinguished_name
            .push(rcgen::DnType::CommonName, "Fake Google Nest test authority");
        ca_params.key_usages = vec![rcgen::KeyUsagePurpose::KeyCertSign, rcgen::KeyUsagePurpose::CrlSign];
        let ca = ca_params.self_signed(&ca_key).expect("the authority");
        let issuer = rcgen::Issuer::from_params(&ca_params, &ca_key);
        let leaf_key = rcgen::KeyPair::generate().expect("a key");
        let mut leaf_params = rcgen::CertificateParams::new(vec!["localhost".to_string(), "127.0.0.1".to_string()]).expect("params");
        leaf_params
            .distinguished_name
            .push(rcgen::DnType::CommonName, "stream.fake-nest.test");
        let leaf = leaf_params.signed_by(&leaf_key, &issuer).expect("the server certificate");
        let key = PrivateKeyDer::Pkcs8(PrivatePkcs8KeyDer::from(leaf_key.serialize_der()));
        let provider = rustls::crypto::aws_lc_rs::default_provider();
        let config = rustls::ServerConfig::builder_with_provider(Arc::new(provider))
            .with_safe_default_protocol_versions()
            .expect("versions")
            .with_no_client_auth()
            .with_single_cert(vec![leaf.der().clone(), ca.der().clone()], key)
            .expect("a server config");
        Self {
            ca: ca.der().to_vec(),
            config: Arc::new(config),
        }
    }

    pub fn ca_der(&self) -> Vec<u8> {
        self.ca.clone()
    }

    pub fn acceptor(&self) -> TlsAcceptor {
        TlsAcceptor::from(Arc::clone(&self.config))
    }
}

/// The ADTS frames of `aac`, headers removed.
pub fn adts_frames(aac: &[u8]) -> Vec<Vec<u8>> {
    let mut out = Vec::new();
    let mut at = 0;
    while at + 7 <= aac.len() {
        if aac[at] != 0xff || aac[at + 1] & 0xf0 != 0xf0 {
            break;
        }
        let len = (usize::from(aac[at + 3] & 0x03) << 11) | (usize::from(aac[at + 4]) << 3) | (usize::from(aac[at + 5]) >> 5);
        let header = if aac[at + 1] & 1 == 0 { 9 } else { 7 };
        if len < header || at + len > aac.len() {
            break;
        }
        out.push(aac[at + header..at + len].to_vec());
        at += len;
    }
    out
}

pub(crate) async fn serve(listener: TcpListener, acceptor: TlsAcceptor, s: Arc<Shared>) {
    loop {
        let Ok((tcp, _)) = listener.accept().await else { continue };
        let acceptor = acceptor.clone();
        let s = Arc::clone(&s);
        tokio::spawn(async move {
            if let Ok(Ok(tls)) = tokio::time::timeout(Duration::from_secs(10), acceptor.accept(tcp)).await {
                connection(tls, s).await;
            }
        });
    }
}

struct Request {
    method: String,
    url: String,
    cseq: String,
    transport: Option<String>,
}

fn parse(head: &str) -> Option<Request> {
    let mut lines = head.split("\r\n");
    let mut first = lines.next()?.split_whitespace();
    let method = first.next()?.to_string();
    let url = first.next()?.to_string();
    let mut cseq = String::new();
    let mut transport = None;
    for l in lines {
        let Some((k, v)) = l.split_once(':') else { continue };
        match k.trim().to_ascii_lowercase().as_str() {
            "cseq" => cseq = v.trim().to_string(),
            "transport" => transport = Some(v.trim().to_string()),
            _ => {}
        }
    }
    Some(Request {
        method,
        url,
        cseq,
        transport,
    })
}

fn reply(cseq: &str, status: &str, headers: &[(&str, String)], body: &str) -> Vec<u8> {
    let mut r = format!("RTSP/1.0 {status}\r\nCSeq: {cseq}\r\n");
    for (k, v) in headers {
        r.push_str(&format!("{k}: {v}\r\n"));
    }
    if !body.is_empty() {
        r.push_str(&format!("Content-Type: application/sdp\r\nContent-Length: {}\r\n", body.len()));
    }
    r.push_str("\r\n");
    r.push_str(body);
    r.into_bytes()
}

/// The stream a link names, if its token is a running stream's for that
/// device: its handle.
fn stream_for(s: &Shared, url: &str) -> Option<(String, String)> {
    let u = url::Url::parse(url).ok()?;
    let device = u.path().strip_prefix("/sdm_live_stream/")?.trim_end_matches('/').to_string();
    let token = u.query_pairs().find(|(k, _)| k == "auth").map(|(_, v)| v.into_owned())?;
    let streams = s.streams.lock().unwrap();
    let (handle, _) = streams
        .iter()
        .find(|(_, st)| !st.webrtc && st.device == device && st.token == token && st.expires > std::time::Instant::now())?;
    Some((handle.clone(), device))
}

fn sdp(s: &Shared) -> String {
    let first = &s.aus[0].0;
    let mut sps = Vec::new();
    let mut pps = Vec::new();
    for nal in super::nal_units(first) {
        match nal[0] & 0x1f {
            7 => sps = nal.to_vec(),
            8 => pps = nal.to_vec(),
            _ => {}
        }
    }
    let profile = sps.get(1..4).map(hex::encode).unwrap_or_else(|| "42e01e".into());
    let (format, _) = camstead_cloudkeys::AudioFormat::from_adts(AAC_TONE).expect("the AAC tone");
    format!(
        "v=0\r\no=- 0 0 IN IP4 127.0.0.1\r\ns=Nest live stream\r\nt=0 0\r\n\
m=video 0 RTP/AVP 96\r\na=rtpmap:96 H264/90000\r\n\
a=fmtp:96 packetization-mode=1;profile-level-id={profile};sprop-parameter-sets={},{}\r\na=control:trackID=0\r\n\
m=audio 0 RTP/AVP 97\r\na=rtpmap:97 MPEG4-GENERIC/{}/{}\r\n\
a=fmtp:97 streamtype=5;profile-level-id=1;mode=AAC-hbr;sizelength=13;indexlength=3;indexdeltalength=3;config={}\r\na=control:trackID=1\r\n",
        B64.encode(&sps),
        B64.encode(&pps),
        format.sample_rate,
        format.channels,
        hex::encode(&format.asc),
    )
}

async fn connection(tls: tokio_rustls::server::TlsStream<tokio::net::TcpStream>, s: Arc<Shared>) {
    let (mut rd, mut wr) = tokio::io::split(tls);
    let (out_tx, mut out_rx) = mpsc::channel::<Vec<u8>>(512);
    let writer = tokio::spawn(async move {
        while let Some(b) = out_rx.recv().await {
            if wr.write_all(&b).await.is_err() {
                break;
            }
        }
        let _ = wr.shutdown().await;
    });
    let mut buf: Vec<u8> = Vec::new();
    let mut chunk = vec![0u8; 16 * 1024];
    let mut allowed: Option<(String, String)> = None;
    let mut media: Option<oneshot::Sender<()>> = None;
    let (ended_tx, mut ended_rx) = oneshot::channel::<()>();
    let mut ended_tx = Some(ended_tx);
    let session = format!("{:016x}", rand::random::<u64>());
    let port = *s.rtsps_port.lock().unwrap();
    'conn: loop {
        let n = tokio::select! {
            r = rd.read(&mut chunk) => match r {
                Ok(0) | Err(_) => break,
                Ok(n) => n,
            },
            _ = &mut ended_rx => break,
        };
        buf.extend_from_slice(&chunk[..n]);
        loop {
            // Interleaved data from the client (its RTCP): skipped.
            if buf.first() == Some(&b'$') {
                if buf.len() < 4 {
                    break;
                }
                let len = usize::from(u16::from_be_bytes([buf[2], buf[3]]));
                if buf.len() < 4 + len {
                    break;
                }
                buf.drain(..4 + len);
                continue;
            }
            let Some(end) = buf.windows(4).position(|w| w == b"\r\n\r\n") else {
                break;
            };
            let head = String::from_utf8_lossy(&buf[..end]).to_string();
            let body_len = head
                .lines()
                .find_map(|l| {
                    l.to_ascii_lowercase()
                        .strip_prefix("content-length:")
                        .and_then(|v| v.trim().parse::<usize>().ok())
                })
                .unwrap_or(0);
            if buf.len() < end + 4 + body_len {
                break;
            }
            buf.drain(..end + 4 + body_len);
            let Some(req) = parse(&head) else { break 'conn };
            let base = allowed
                .as_ref()
                .map(|(_, d)| format!("rtsps://127.0.0.1:{port}/sdm_live_stream/{d}/"))
                .unwrap_or_default();
            let answer = match req.method.as_str() {
                "OPTIONS" => reply(
                    &req.cseq,
                    "200 OK",
                    &[("Public", "OPTIONS, DESCRIBE, SETUP, PLAY, TEARDOWN, GET_PARAMETER".into())],
                    "",
                ),
                "DESCRIBE" => match stream_for(&s, &req.url) {
                    Some(found) => {
                        let base = format!("rtsps://127.0.0.1:{port}/sdm_live_stream/{}/", found.1);
                        allowed = Some(found);
                        reply(&req.cseq, "200 OK", &[("Content-Base", base)], &sdp(&s))
                    }
                    None => {
                        s.stat(|st| st.rtsps_refused += 1);
                        let _ = out_tx.send(reply(&req.cseq, "401 Unauthorized", &[], "")).await;
                        break 'conn;
                    }
                },
                "SETUP" if allowed.is_some() => {
                    let transport = req.transport.clone().unwrap_or_default();
                    reply(
                        &req.cseq,
                        "200 OK",
                        &[("Transport", transport), ("Session", format!("{session};timeout=60"))],
                        "",
                    )
                }
                "PLAY" if allowed.is_some() => {
                    let (handle, _) = allowed.clone().expect("checked");
                    let (stop_tx, stop_rx) = oneshot::channel();
                    // The stream's stop (StopRtspStream, or expiry) ends
                    // this connection.
                    {
                        let mut streams = s.streams.lock().unwrap();
                        if let Some(st) = streams.get_mut(&handle) {
                            st.stop = Some(stop_tx);
                        }
                    }
                    let info = format!("url={base}trackID=0;seq=0;rtptime=0,url={base}trackID=1;seq=0;rtptime=0");
                    let _ = out_tx
                        .send(reply(
                            &req.cseq,
                            "200 OK",
                            &[("Session", session.clone()), ("RTP-Info", info), ("Range", "npt=0.000-".into())],
                            "",
                        ))
                        .await;
                    s.stat(|st| st.rtsps_plays += 1);
                    let (media_stop, media_rx) = oneshot::channel();
                    media = Some(media_stop);
                    let ended = ended_tx.take();
                    tokio::spawn(send_media(Arc::clone(&s), out_tx.clone(), media_rx, stop_rx, ended));
                    continue;
                }
                "GET_PARAMETER" => reply(&req.cseq, "200 OK", &[("Session", session.clone())], ""),
                "TEARDOWN" => {
                    let _ = out_tx.send(reply(&req.cseq, "200 OK", &[("Session", session.clone())], "")).await;
                    break 'conn;
                }
                _ => reply(&req.cseq, "455 Method Not Valid in This State", &[], ""),
            };
            if out_tx.send(answer).await.is_err() {
                break 'conn;
            }
        }
    }
    if let Some(m) = media.take() {
        let _ = m.send(());
    }
    drop(out_tx);
    let _ = writer.await;
}

/// RTP over the connection: the pattern at its frame rate, the tone at
/// AAC's. Ends when the connection does (`media`) or Google's stream does
/// (`stream`); then tells the connection (`ended`).
async fn send_media(
    s: Arc<Shared>,
    out: mpsc::Sender<Vec<u8>>,
    mut media: oneshot::Receiver<()>,
    mut stream: oneshot::Receiver<()>,
    ended: Option<oneshot::Sender<()>>,
) {
    let fps = u64::from(s.opts.fps.max(1));
    let tone = adts_frames(AAC_TONE);
    let (format, _) = camstead_cloudkeys::AudioFormat::from_adts(AAC_TONE).expect("the AAC tone");
    let mut video_tick = tokio::time::interval(Duration::from_millis(1000 / fps));
    let mut audio_tick = tokio::time::interval(Duration::from_micros(1024 * 1_000_000 / u64::from(format.sample_rate)));
    let (mut vseq, mut aseq) = (0u16, 0u16);
    let (mut frame, mut aframe) = (0u64, 0u64);
    let mut sent = 0u64;
    loop {
        tokio::select! {
            _ = &mut media => break,
            _ = &mut stream => break,
            _ = video_tick.tick() => {
                let (au, _) = &s.aus[(frame as usize) % s.aus.len()];
                let ts = (frame * 90_000 / fps) as u32;
                let nals: Vec<&[u8]> = super::nal_units(au).collect();
                for (i, nal) in nals.iter().enumerate() {
                    let last = i + 1 == nals.len();
                    for packet in h264_packets(nal, last) {
                        let (payload, marker) = packet;
                        if out.send(interleaved(0, &rtp(96, vseq, ts, 0x4e45_5354, marker, &payload))).await.is_err() {
                            return;
                        }
                        vseq = vseq.wrapping_add(1);
                    }
                }
                frame += 1;
                sent += 1;
                if sent.is_multiple_of(15) {
                    s.stat(|st| st.frames_sent += 15);
                }
            }
            _ = audio_tick.tick() => {
                let au = &tone[(aframe as usize) % tone.len()];
                let size = u16::try_from(au.len()).unwrap_or(0);
                let mut payload = vec![0x00, 0x10];
                payload.extend_from_slice(&(size << 3).to_be_bytes());
                payload.extend_from_slice(au);
                let ts = (aframe * 1024) as u32;
                if out.send(interleaved(2, &rtp(97, aseq, ts, 0x4e45_5354 + 1, true, &payload))).await.is_err() {
                    return;
                }
                aseq = aseq.wrapping_add(1);
                aframe += 1;
            }
        }
    }
    if let Some(e) = ended {
        let _ = e.send(());
    }
}

/// One NAL unit as RTP payloads (FU-A past 1200 bytes); the marker on the
/// access unit's last packet.
fn h264_packets(nal: &[u8], last_nal: bool) -> Vec<(Vec<u8>, bool)> {
    const MAX: usize = 1200;
    if nal.len() <= MAX {
        return vec![(nal.to_vec(), last_nal)];
    }
    let indicator = (nal[0] & 0xe0) | 28;
    let kind = nal[0] & 0x1f;
    let chunks: Vec<&[u8]> = nal[1..].chunks(MAX).collect();
    chunks
        .iter()
        .enumerate()
        .map(|(i, c)| {
            let start = i == 0;
            let end = i + 1 == chunks.len();
            let header = (u8::from(start) << 7) | (u8::from(end) << 6) | kind;
            let mut p = vec![indicator, header];
            p.extend_from_slice(c);
            (p, end && last_nal)
        })
        .collect()
}

fn rtp(pt: u8, seq: u16, ts: u32, ssrc: u32, marker: bool, payload: &[u8]) -> Vec<u8> {
    let mut p = Vec::with_capacity(12 + payload.len());
    p.push(0x80);
    p.push((u8::from(marker) << 7) | pt);
    p.extend_from_slice(&seq.to_be_bytes());
    p.extend_from_slice(&ts.to_be_bytes());
    p.extend_from_slice(&ssrc.to_be_bytes());
    p.extend_from_slice(payload);
    p
}

fn interleaved(channel: u8, packet: &[u8]) -> Vec<u8> {
    let mut f = Vec::with_capacity(4 + packet.len());
    f.push(b'$');
    f.push(channel);
    f.extend_from_slice(&u16::try_from(packet.len()).unwrap_or(u16::MAX).to_be_bytes());
    f.extend_from_slice(packet);
    f
}

/// The authority as a rustls root (tests that dial the fake themselves).
pub fn root(ca: &[u8]) -> CertificateDer<'static> {
    CertificateDer::from(ca.to_vec())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn big_nal_units_go_as_fu_a() {
        let mut nal = vec![0x65];
        nal.extend(std::iter::repeat_n(7u8, 3000));
        let p = h264_packets(&nal, true);
        assert_eq!(p.len(), 3);
        assert_eq!((p[0].0[0] & 0x1f, p[0].0[1] >> 6), (28, 0b10));
        assert_eq!((p[2].0[1] >> 6, p[2].1), (0b01, true));
        assert!(!p[0].1 && !p[1].1);
        let small = h264_packets(&[0x41, 1, 2], false);
        assert_eq!(small, vec![(vec![0x41, 1, 2], false)]);
    }
}
