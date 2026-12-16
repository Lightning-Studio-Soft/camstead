//! The fake's live-view server: immis as blinkpy's client speaks it
//! (`crate::immis`), over TLS with the fake's own authority. It checks the
//! 122-byte login header (the magic, a connection id and client id the
//! cloud handed out, the camera's serial), says it took the login (`0x06`),
//! then sends MPEG-TS in `0x00` messages: ffmpeg's testsrc2 H.264 at 10 fps
//! (`camstead_cloudkeys::testing`) and a 1 kHz AAC-LC tone in ADTS
//! (`camstead-media`'s `tone.aac`), muxed with `camstead_mpegts`; a ping
//! (`0x10`) every 3 s. It counts the client's keepalives, latency reports
//! and pongs, answers `0x07` with `0x08`, and ends the view itself with
//! `0x08` after the live view's `duration` or once the command is done.

use std::sync::Arc;
use std::time::Duration;

use camstead_cloudkeys::VideoCodec;
use camstead_cloudkeys::feed::is_keyframe;
use camstead_mpegts::{Muxer, stream_type};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use tokio::net::TcpListener;

use super::Shared;
use crate::immis::{ACCEPTED, END, ENDED, KEEPALIVE, LATENCY, MEDIA, PING, PONG, frame, take_frame};

const TONE: &[u8] = include_bytes!("../../../camstead-media/tests/fixtures/tone.aac");
const FPS: u64 = camstead_cloudkeys::testing::FPS as u64;

pub(crate) async fn serve(listener: TcpListener, tls: Arc<rustls::ServerConfig>, s: Arc<Shared>) {
    while let Ok((tcp, _)) = listener.accept().await {
        let s = Arc::clone(&s);
        let tls = Arc::clone(&tls);
        tokio::spawn(async move {
            tcp.set_nodelay(true).ok();
            let Ok(stream) = tokio_rustls::TlsAcceptor::from(tls).accept(tcp).await else {
                return;
            };
            session(stream, s).await;
        });
    }
}

/// The ADTS frames of the tone (headers kept), and its rate.
fn adts_frames() -> (Vec<Vec<u8>>, u64) {
    const RATES: [u64; 13] = [
        96000, 88200, 64000, 48000, 44100, 32000, 24000, 22050, 16000, 12000, 11025, 8000, 7350,
    ];
    let mut out = Vec::new();
    let mut rest = TONE;
    let mut rate = 16000;
    while rest.len() >= 7 {
        let len = (usize::from(rest[3] & 3) << 11) | (usize::from(rest[4]) << 3) | usize::from(rest[5] >> 5);
        if len < 7 || len > rest.len() {
            break;
        }
        rate = RATES[usize::from((rest[2] >> 2) & 0x0f).min(12)];
        out.push(rest[..len].to_vec());
        rest = &rest[len..];
    }
    (out, rate)
}

/// Reads the 122-byte login: the command it belongs to, if it checks out.
fn login(s: &Shared, header: &[u8]) -> Option<u64> {
    if header.len() != 122 || header[..4] != [0, 0, 0, 0x28] || header[28..30] != [1, 8] {
        return None;
    }
    let text = |b: &[u8]| String::from_utf8_lossy(b).trim_end_matches('\0').to_string();
    let serial = text(&header[8..24]);
    let client_id = u32::from_be_bytes([header[24], header[25], header[26], header[27]]);
    let connection = text(&header[102..118]);
    let command = *s.connections.lock().unwrap().get(&connection)?;
    let lv = s.commands.lock().unwrap().get(&command).cloned()?;
    (lv.running && lv.client_id == client_id && lv.serial == serial).then_some(command)
}

async fn session<S>(stream: S, s: Arc<Shared>)
where
    S: AsyncRead + AsyncWrite + Unpin + Send + 'static,
{
    let (mut read, mut write) = tokio::io::split(stream);
    let mut header = vec![0u8; 122];
    if tokio::time::timeout(Duration::from_secs(5), read.read_exact(&mut header))
        .await
        .is_err()
    {
        return;
    }
    let Some(command) = login(&s, &header) else {
        s.stat(|st| st.immis_refused += 1);
        return;
    };
    s.stat(|st| {
        st.immis_logins += 1;
        st.immis_now += 1;
    });
    let reason = run(&mut read, &mut write, &s, command).await;
    let _ = write.write_all(&frame(ENDED, 0, &[])).await;
    let _ = write.shutdown().await;
    if let Some(lv) = s.commands.lock().unwrap().get_mut(&command) {
        lv.running = false;
    }
    s.stat(|st| {
        st.immis_now = st.immis_now.saturating_sub(1);
        match reason {
            Ended::Client => st.immis_ended_by_client += 1,
            Ended::Server => st.immis_ended_by_server += 1,
            Ended::Gone => {}
        }
    });
}

enum Ended {
    Client,
    Server,
    Gone,
}

async fn run<R, W>(read: &mut R, write: &mut W, s: &Shared, command: u64) -> Ended
where
    R: AsyncRead + Unpin,
    W: AsyncWrite + Unpin,
{
    if write.write_all(&frame(ACCEPTED, 0, &[])).await.is_err() {
        return Ended::Gone;
    }
    let aus = camstead_cloudkeys::testing::pattern(VideoCodec::H264);
    let (aac, rate) = adts_frames();
    let mut mux = Muxer::new(&[stream_type::H264, stream_type::AAC]);
    let start = tokio::time::Instant::now();
    let end_at = start + Duration::from_secs(s.opts.duration);
    let (mut frame_no, mut sound_no, mut seq) = (0u64, 0u64, 0u32);
    let mut ping = tokio::time::interval(Duration::from_secs(3));
    let mut buf = Vec::new();
    let mut chunk = vec![0u8; 4096];
    loop {
        let video_at = Duration::from_millis(frame_no * 1000 / FPS);
        let audio_at = Duration::from_millis(sound_no * 1024 * 1000 / rate);
        let next = start + video_at.min(audio_at);
        tokio::select! {
            _ = tokio::time::sleep_until(next) => {
                let running = s.commands.lock().unwrap().get(&command).is_some_and(|l| l.running);
                if !running || tokio::time::Instant::now() >= end_at {
                    return Ended::Server;
                }
                let mut ts = Vec::new();
                if video_at <= audio_at {
                    let au = &aus[(frame_no as usize) % aus.len()];
                    let key = is_keyframe(VideoCodec::H264, au);
                    if key {
                        ts.extend(mux.tables());
                    }
                    let pts = 90_000 + frame_no * 90_000 / FPS;
                    ts.extend(mux.pes(0, pts, None, au, key));
                    frame_no += 1;
                    s.stat(|st| st.frames_sent += 1);
                } else {
                    let pts = 90_000 + sound_no * 1024 * 90_000 / rate;
                    ts.extend(mux.pes(1, pts, None, &aac[(sound_no as usize) % aac.len()], false));
                    sound_no += 1;
                    s.stat(|st| st.audio_frames_sent += 1);
                }
                seq += 1;
                if write.write_all(&frame(MEDIA, seq, &ts)).await.is_err() {
                    return Ended::Gone;
                }
            }
            _ = ping.tick() => {
                seq += 1;
                if write.write_all(&frame(PING, seq, &[])).await.is_err() {
                    return Ended::Gone;
                }
            }
            r = read.read(&mut chunk) => {
                let n = match r { Ok(0) | Err(_) => return Ended::Gone, Ok(n) => n };
                buf.extend_from_slice(&chunk[..n]);
                while let Some((kind, _, _)) = take_frame(&mut buf) {
                    match kind {
                        KEEPALIVE => s.stat(|st| st.keepalives += 1),
                        LATENCY => s.stat(|st| st.latency_reports += 1),
                        PONG => s.stat(|st| st.pongs += 1),
                        END => return Ended::Client,
                        _ => {}
                    }
                }
            }
        }
    }
}
