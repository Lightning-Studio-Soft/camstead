//! H.265 end to end in the media crate (ADR 0049): RTP recorded from a
//! test pattern (`docs/qa/2026-10-18-h265/h265_qa.sh fixture`: ffmpeg's
//! libx265 `testsrc2`, 320×180, 10 fps, a keyframe a second, through
//! mediamtx) depacketized into access units, written as fragmented MP4
//! with `hvc1`/`hvcC`, read back, trimmed and joined. ffprobe and ffmpeg
//! check the files when they're on the PATH (the dev shell has them).

use std::sync::Arc;
use std::time::Instant;

use camstead_media::h265::{self, Depacketizer, NAL_PPS, NAL_SPS, NAL_VPS};
use camstead_media::mp4::{self, Fmp4Writer, Joiner, Sample, VideoConfig};
use camstead_media::{VideoCodec, VideoFrame};

const FIXTURE: &[u8] = include_bytes!("fixtures/h265_testsrc.rtp");

struct Packet<'a> {
    marker: bool,
    ts: u32,
    seq: u16,
    payload: &'a [u8],
}

fn packets() -> (String, Vec<Packet<'static>>) {
    let nl = FIXTURE.iter().position(|b| *b == b'\n').unwrap();
    let head = std::str::from_utf8(&FIXTURE[..nl]).unwrap().to_string();
    let mut out = Vec::new();
    let mut i = nl + 1;
    while i + 9 <= FIXTURE.len() {
        let len = usize::from(u16::from_be_bytes([FIXTURE[i + 7], FIXTURE[i + 8]]));
        out.push(Packet {
            marker: FIXTURE[i] == 1,
            ts: u32::from_be_bytes(FIXTURE[i + 1..i + 5].try_into().unwrap()),
            seq: u16::from_be_bytes([FIXTURE[i + 5], FIXTURE[i + 6]]),
            payload: &FIXTURE[i + 9..i + 9 + len],
        });
        i += 9 + len;
    }
    assert_eq!(i, FIXTURE.len(), "the fixture parses to its end");
    (head, out)
}

/// Every access unit of the fixture, as the source would make frames.
fn frames() -> Vec<Arc<VideoFrame>> {
    let (_, pkts) = packets();
    let mut d = Depacketizer::new();
    let mut out = Vec::new();
    let mut last_seq: Option<u16> = None;
    for p in &pkts {
        let loss = last_seq.is_some_and(|s| s.wrapping_add(1) != p.seq);
        last_seq = Some(p.seq);
        for au in d.push(p.payload, p.ts, p.marker, loss) {
            out.push(Arc::new(VideoFrame {
                seq: out.len() as u64,
                data: Arc::from(au.data.into_boxed_slice()),
                keyframe: au.keyframe,
                ts90k: u64::from(au.rtp_ts),
                received: Instant::now(),
                discontinuity: false,
                session: 1,
                codec: VideoCodec::H265,
            }));
        }
    }
    out
}

#[test]
fn the_fixture_is_h265_with_fragments_and_parameter_sets() {
    let (head, pkts) = packets();
    assert_eq!(head, "CSRTP1 h265 90000");
    let types: Vec<u8> = pkts.iter().map(|p| h265::nal_type(p.payload)).collect();
    assert!(types.contains(&49), "keyframes come in fragmentation units");
    assert!(
        types.iter().any(|t| [NAL_VPS, NAL_SPS, NAL_PPS, 48].contains(t)),
        "parameter sets in band (alone or aggregated)"
    );
}

#[test]
fn depacketizes_into_whole_pictures_at_10_fps() {
    let frames = frames();
    assert!(frames.len() >= 25, "about 3 s at 10 fps: {}", frames.len());
    assert!(frames[0].keyframe, "starts at an IRAP picture");
    let keys: Vec<usize> = frames.iter().enumerate().filter(|(_, f)| f.keyframe).map(|(i, _)| i).collect();
    assert!(keys.len() >= 2);
    assert!(keys.windows(2).all(|w| w[1] - w[0] == 10), "a keyframe every 10 frames: {keys:?}");
    for f in frames.windows(2) {
        assert_eq!(f[1].ts90k - f[0].ts90k, 9000, "100 ms apart");
    }
    for k in keys {
        let types: Vec<u8> = mp4::annexb_nals(&frames[k].data).iter().map(|n| h265::nal_type(n)).collect();
        assert_eq!(&types[..3], &[NAL_VPS, NAL_SPS, NAL_PPS], "parameter sets first: {types:?}");
        assert!(types.iter().any(|t| h265::is_irap(*t)));
    }
    let sps = mp4::annexb_nals(&frames[0].data)
        .into_iter()
        .find(|n| h265::nal_type(n) == NAL_SPS)
        .and_then(h265::parse_sps)
        .unwrap();
    assert_eq!((sps.width, sps.height), (320, 180));
    assert_eq!(sps.fps, Some(10.0), "frame rate from the SPS's VUI");
    assert_eq!(sps.profile_idc, 1, "Main");
}

/// The fixture's frames as one fMP4 file, a fragment per GOP.
fn clip(frames: &[Arc<VideoFrame>]) -> Vec<u8> {
    let config = VideoConfig::of(&frames[0]).expect("an hvcC from the keyframe");
    assert_eq!(config.codec(), VideoCodec::H265);
    assert_eq!(config.dimensions(), Some((320, 180)));
    let mut w = Fmp4Writer::new();
    let mut out = w.init_segment(&config, 320, 180);
    let mut gop: Vec<Sample> = Vec::new();
    for f in frames {
        if f.keyframe && !gop.is_empty() {
            out.extend(w.fragment(&gop));
            gop.clear();
        }
        gop.push(Sample {
            annexb: f.data.to_vec(),
            keyframe: f.keyframe,
            duration: 9000,
        });
    }
    out.extend(w.fragment(&gop));
    out
}

fn tool(name: &str) -> Option<std::path::PathBuf> {
    std::env::var_os("PATH").and_then(|p| std::env::split_paths(&p).map(|d| d.join(name)).find(|f| f.is_file()))
}

#[test]
fn writes_an_hvc1_file_that_reads_back_and_decodes() {
    let frames = frames();
    let data = clip(&frames);
    let (_, init) = mp4::parse_init(&data).unwrap();
    assert!(matches!(init.video, VideoConfig::Hevc(_)));
    assert_eq!((init.width, init.height), (320, 180));
    let nals = h265::hvcc_nals(init.video.record()).unwrap();
    assert_eq!(
        nals.iter().map(|n| h265::nal_type(n)).collect::<Vec<_>>(),
        vec![NAL_VPS, NAL_SPS, NAL_PPS]
    );
    assert!(data.windows(4).any(|w| w == b"hvc1") && !data.windows(4).any(|w| w == b"avc1"));
    let (_, frags) = mp4::parse(&data).unwrap();
    assert_eq!(frags.len(), frames.iter().filter(|f| f.keyframe).count());
    assert_eq!(mp4::duration_ticks(&data), frames.len() as u64 * 9000);

    let Some(ffprobe) = tool("ffprobe") else {
        eprintln!("no ffprobe on the PATH: the file's boxes were checked by our reader only");
        return;
    };
    let dir = std::env::temp_dir().join(format!("camstead-h265-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("clip.mp4");
    std::fs::write(&path, &data).unwrap();
    let probe = std::process::Command::new(ffprobe)
        .args(["-v", "error", "-count_frames", "-select_streams", "v:0"])
        .args([
            "-show_entries",
            "stream=codec_name,codec_tag_string,width,height,nb_read_frames,profile",
        ])
        .args(["-of", "default=nw=1"])
        .arg(&path)
        .output()
        .unwrap();
    let text = String::from_utf8_lossy(&probe.stdout).to_string();
    let err = String::from_utf8_lossy(&probe.stderr).to_string();
    assert!(probe.status.success() && err.trim().is_empty(), "ffprobe: {err}");
    for want in [
        "codec_name=hevc".to_string(),
        "codec_tag_string=hvc1".to_string(),
        "profile=Main".to_string(),
        "width=320".to_string(),
        "height=180".to_string(),
        format!("nb_read_frames={}", frames.len()),
    ] {
        assert!(text.lines().any(|l| l == want), "{want} in {text}");
    }
    if let Some(ffmpeg) = tool("ffmpeg") {
        // Every picture decodes without an error.
        let decode = std::process::Command::new(ffmpeg)
            .args(["-v", "error", "-xerror", "-i"])
            .arg(&path)
            .args(["-f", "null", "-"])
            .output()
            .unwrap();
        let err = String::from_utf8_lossy(&decode.stderr).to_string();
        assert!(decode.status.success() && err.trim().is_empty(), "ffmpeg decode: {err}");
    }
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn trims_and_joins_h265_without_reencoding_but_never_with_h264() {
    let frames = frames();
    let data = clip(&frames);
    // The second second only.
    let t = mp4::trim(&data, 90_000, 2 * 90_000 - 1).unwrap();
    assert_eq!(mp4::duration_ticks(&t), 90_000);
    assert!(matches!(mp4::parse_init(&t).unwrap().1.video, VideoConfig::Hevc(_)));
    // Two minutes of the same picture join into one export.
    let (_, init) = mp4::parse_init(&data).unwrap();
    let mut j = Joiner::new(Vec::new(), &init, None).unwrap();
    j.add(&data, 0, u64::MAX).unwrap().unwrap();
    j.add(&t, 0, u64::MAX).unwrap().unwrap();
    let (out, joined) = j.finish().unwrap();
    assert_eq!(joined.duration_ticks, frames.len() as u64 * 9000 + 90_000);
    assert_eq!(mp4::duration_ticks(&out), joined.duration_ticks);
    // An H.264 file is another picture: it can't join.
    let sps = [0x67, 0x42, 0xc0, 0x1e, 0xda, 0x02, 0x80, 0x2d, 0xd0];
    let key: Vec<u8> = [
        &[0u8, 0, 0, 1][..],
        &sps,
        &[0, 0, 0, 1, 0x68, 0xce, 0x3c, 0x80, 0, 0, 0, 1, 0x65, 0x88],
    ]
    .concat();
    let mut w = Fmp4Writer::new();
    let mut avc = w.init_segment(&VideoConfig::from_keyframe(VideoCodec::H264, &key).unwrap(), 320, 180);
    avc.extend(w.fragment(&[Sample {
        annexb: key,
        keyframe: true,
        duration: 9000,
    }]));
    let mut j = Joiner::new(Vec::new(), &init, None).unwrap();
    assert!(matches!(j.add(&avc, 0, u64::MAX), Err(mp4::JoinError::OtherVideo)));
}

#[test]
fn a_time_lapse_of_h265_keyframes_resumes_in_its_codec() {
    let frames = frames();
    let keys: Vec<&Arc<VideoFrame>> = frames.iter().filter(|f| f.keyframe).collect();
    let config = VideoConfig::of(keys[0]).unwrap();
    let mut w = Fmp4Writer::new();
    let mut data = w.init_segment(&config, 320, 180);
    data.extend(w.fragment(&[Sample {
        annexb: keys[0].data.to_vec(),
        keyframe: true,
        duration: 3000,
    }]));
    // A restart: the writer goes on from the file's fragments.
    let (_, frags) = mp4::parse(&data).unwrap();
    let mut w = Fmp4Writer::resume(frags.len() as u32, 3000, config.codec());
    data.extend(w.fragment(&[Sample {
        annexb: keys[1].data.to_vec(),
        keyframe: true,
        duration: 3000,
    }]));
    assert_eq!(mp4::duration_ticks(&data), 6000);
    // The second picture's samples carry no parameter sets (they're in hvcC).
    let (_, frags) = mp4::parse(&data).unwrap();
    let second = &data[frags[1].offset..frags[1].offset + frags[1].len];
    let mdat = second.windows(4).position(|w| w == b"mdat").unwrap() + 4;
    let first_nal = h265::nal_type(&second[mdat + 4..]);
    assert!(!h265::is_parameter_set(first_nal), "NAL type {first_nal}");
}
