//! The camera's own email alerts and FTP uploads on a real camera, through
//! the driver's own code (`camstead_reolink::mail`, `camstead_reolink::ftp`).
//! One request at a time; never a siren.
//!
//! ```text
//! CAM_USER=… CAM_PASS=… cargo run -p camstead-reolink --example email_ftp_probe -- <host> <private dir> \
//!     [--sink <address> [--smtp-port 18925] [--ftp-port 18921] [--wait <s>] [--stimulus daynight]]
//! ```
//!
//! - Always: saves the raw `GetEmailV20` and `GetFtpV20` replies (with
//!   ranges) as `before-email.json` and `before-ftp.json` in `<private
//!   dir>` (a `private/` folder: they can hold logins) and prints what the
//!   driver reads, masked.
//! - `--sink <address>`: a mail and FTP server the camera can reach
//!   (`docs/qa/2026-10-17-email-ftp/sinks.py`). The probe sets the camera's
//!   email to it with a test login (`SINK_PASS`, `qa-pass-1234`), sends
//!   the camera's test mail in plain and with STARTTLS, sets video
//!   attachments; sets the camera's FTP to it (FTPS, passive, a test
//!   folder, the sub stream's video) and sends its test file. `--wait`
//!   leaves both set that long for a real alert (`--stimulus daynight`
//!   switches day and night to black and white and back first, as
//!   detection_probe does). Then it puts both back exactly as they were
//!   (the raw replies it saved) and checks they read the same.
//!
//! `CAM_USER` is the login's user (default `admin`); an empty `CAM_PASS`
//! as admin is a reset camera's factory login.

use std::path::{Path, PathBuf};
use std::time::Duration;

use camstead_core::api::StreamId;
use camstead_core::delivery::{
    AlarmWeek, CameraEmail, CameraEmailPatch, CameraFtp, CameraFtpPatch, EmailAttachment, FtpContent, FtpSecurity, FtpTransfer, Trigger,
};
use camstead_reolink::baichuan::Credentials;
use camstead_reolink::http::HttpApi;
use camstead_reolink::{ftp, mail};
use serde_json::{Map, Value, json};

type Res<T> = Result<T, Box<dyn std::error::Error>>;

fn save(dir: &Path, name: &str, value: &Value) -> Res<()> {
    let path = dir.join(name);
    std::fs::write(&path, serde_json::to_vec_pretty(value)?)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600))?;
    }
    Ok(())
}

fn arg<'a>(args: &'a [String], name: &str) -> Option<&'a str> {
    args.iter()
        .position(|a| a == name)
        .and_then(|i| args.get(i + 1))
        .map(String::as_str)
}

fn weeks(w: &[AlarmWeek]) -> String {
    w.iter()
        .map(|w| format!("{} {}/168 h", w.trigger.as_str(), w.count()))
        .collect::<Vec<_>>()
        .join(", ")
}

fn describe_email(e: &CameraEmail) {
    println!(
        "  email: {} · {}:{} tls {} · login {} · password {} · sender name {:?} · recipients {} of {} · attach {:?} of {:?} · every {} s of {:?}",
        if e.enabled { "on" } else { "off" },
        e.server,
        e.port,
        e.tls,
        if e.username.is_empty() { "none" } else { "set (masked)" },
        if e.has_password { "set" } else { "not set" },
        e.sender_name,
        e.recipients.iter().filter(|r| !r.is_empty()).count(),
        e.recipients.len(),
        e.attachment,
        e.attachments,
        e.interval_seconds,
        e.intervals,
    );
    println!("    schedule: {}", weeks(&e.schedule));
}

fn describe_ftp(f: &CameraFtp) {
    println!(
        "  ftp: {} · {}:{} {:?} of {:?} · {:?} · login {} · password {} · folder {:?} · {:?} {:?} (of {:?} / {:?}) · a picture every {} s",
        if f.enabled { "on" } else { "off" },
        f.server,
        f.port,
        f.security,
        f.securities,
        f.transfer,
        if f.username.is_empty() { "none" } else { "set (masked)" },
        if f.has_password { "set" } else { "not set" },
        f.folder,
        f.stream,
        f.content,
        f.streams,
        f.contents,
        f.picture_interval_seconds,
    );
    println!("    schedule: {}", weeks(&f.schedule));
}

fn email_patch(e: &CameraEmail) -> CameraEmailPatch {
    CameraEmailPatch {
        revision: e.revision.clone(),
        enabled: None,
        server: None,
        port: None,
        tls: None,
        username: None,
        password: None,
        sender_name: None,
        recipients: None,
        attachment: None,
        interval_seconds: None,
        schedule: None,
    }
}

async fn raw(http: &HttpApi, cmd: &str) -> Res<Value> {
    Ok(http.cmd_full(cmd, 1, json!({ "channel": 0 })).await?)
}

/// The value object as it was, without the read-only `support*` fields.
fn restorable(reply: &Value, key: &str) -> Value {
    let mut v: Map<String, Value> = reply["value"][key].as_object().cloned().unwrap_or_default();
    v.retain(|k, _| !k.starts_with("support"));
    json!({ key: v })
}

/// The camera's day and night to black and white and back: the picture
/// changes all over (detection_probe's stimulus).
async fn daynight(http: &HttpApi) -> Res<()> {
    let isp = http.cmd("GetIsp", 0, json!({ "channel": 0 })).await?;
    let was = isp["Isp"]["dayNight"].as_str().ok_or("no day and night setting")?.to_string();
    let other = if was == "Black&White" { "Color" } else { "Black&White" };
    http.cmd("SetIsp", 0, json!({ "Isp": { "channel": 0, "dayNight": other } })).await?;
    tokio::time::sleep(Duration::from_secs(6)).await;
    http.cmd("SetIsp", 0, json!({ "Isp": { "channel": 0, "dayNight": was } })).await?;
    let now = http.cmd("GetIsp", 0, json!({ "channel": 0 })).await?;
    println!(
        "  stimulus: day and night {was} -> {other} -> {} (put back: {})",
        now["Isp"]["dayNight"].as_str().unwrap_or("?"),
        now["Isp"]["dayNight"].as_str() == Some(was.as_str())
    );
    Ok(())
}

async fn email_round(http: &HttpApi, sink: &str, port: u16, password: &str) -> Res<u32> {
    let mut failures = 0;
    let e = mail::get(http, 0).await?;
    let mut p = email_patch(&e);
    p.enabled = Some(true);
    p.server = Some(sink.into());
    p.port = Some(port);
    p.tls = Some(false);
    p.username = Some("camera@qa.test".into());
    p.password = Some(password.into());
    p.sender_name = Some("QA camera".into());
    p.recipients = Some(
        e.recipients
            .iter()
            .enumerate()
            .map(|(i, _)| Some(if i == 0 { "owner@qa.test".into() } else { String::new() }))
            .collect(),
    );
    p.attachment = Some(EmailAttachment::Picture);
    p.interval_seconds = e.intervals.first().copied();
    // Every detection mails, around the clock.
    p.schedule = Some(e.schedule.iter().map(|w| AlarmWeek::always(w.trigger)).collect());
    let set = mail::set(http, 0, &p).await?;
    println!("  email set to the sink (plain, a test login), read back:");
    describe_email(&set);
    let ok = set.enabled && set.server == sink && set.has_password && !set.recipients[0].is_empty();
    println!("  email read back as written: {}", if ok { "ok" } else { "FAILED" });
    failures += u32::from(!ok);

    let outcome = mail::test(http, 0).await?;
    println!("  test mail, plain: {outcome:?}");
    failures += u32::from(!outcome.ok);

    let mut p = email_patch(&set);
    p.tls = Some(true);
    let tls = mail::set(http, 0, &p).await?;
    let outcome = mail::test(http, 0).await?;
    println!("  test mail, encrypted (tls {}): {outcome:?}", tls.tls);
    failures += u32::from(!outcome.ok);

    // Video attached, and pets left out of the schedule: a partial table.
    let mut p = email_patch(&tls);
    p.tls = Some(false);
    p.attachment = tls.attachments.contains(&EmailAttachment::Video).then_some(EmailAttachment::Video);
    p.schedule = Some(vec![AlarmWeek::never(Trigger::Pet)]);
    let after = mail::set(http, 0, &p).await?;
    let pets = after.schedule.iter().find(|w| w.trigger == Trigger::Pet).map(AlarmWeek::count);
    println!(
        "  email: attachment now {:?}, pets {:?}/168 h, motion {:?}/168 h",
        after.attachment,
        pets,
        after.schedule.iter().find(|w| w.trigger == Trigger::Motion).map(AlarmWeek::count)
    );
    // Stale revision: refused before anything is written.
    let stale = mail::set(http, 0, &email_patch(&e)).await;
    println!("  email with a stale revision: {stale:?}");
    failures += u32::from(stale.is_ok());
    Ok(failures)
}

async fn ftp_round(http: &HttpApi, sink: &str, port: u16, password: &str) -> Res<u32> {
    let mut failures = 0;
    let f = ftp::get(http, 0).await?;
    let p = CameraFtpPatch {
        enabled: Some(true),
        server: Some(sink.into()),
        port: Some(port),
        security: Some(FtpSecurity::Ftps),
        transfer: Some(FtpTransfer::Passive),
        anonymous: Some(false),
        username: Some("camera".into()),
        password: Some(password.into()),
        folder: Some("qa/probe".into()),
        stream: Some(StreamId::Sub),
        content: Some(FtpContent::Video),
        ..CameraFtpPatch::off(&f.revision)
    };
    let set = ftp::set(http, 0, &p).await?;
    println!("  ftp set to the sink (FTPS, passive, qa/probe, the sub stream's video), read back:");
    describe_ftp(&set);
    let ok = set.in_use() && set.folder == "qa/probe" && set.content == FtpContent::Video && set.stream == StreamId::Sub;
    println!("  ftp read back as written: {}", if ok { "ok" } else { "FAILED" });
    failures += u32::from(!ok);
    let outcome = ftp::test(http, 0).await?;
    println!("  test upload, FTPS: {outcome:?}");
    failures += u32::from(!outcome.ok);

    // Pictures only, then video and pictures from main: what streamType says.
    for (content, stream) in [
        (FtpContent::Pictures, StreamId::Sub),
        (FtpContent::VideoAndPictures, StreamId::Main),
    ] {
        let now = ftp::get(http, 0).await?;
        let p = CameraFtpPatch {
            enabled: None,
            content: Some(content),
            stream: Some(stream),
            ..CameraFtpPatch::off(&now.revision)
        };
        let after = ftp::set(http, 0, &p).await?;
        println!(
            "  ftp content {content:?} {stream:?}: read back {:?} {:?}",
            after.content, after.stream
        );
        failures += u32::from(after.content != content);
    }
    // Back to the sub stream's video for --wait.
    let now = ftp::get(http, 0).await?;
    let p = CameraFtpPatch {
        enabled: None,
        content: Some(FtpContent::Video),
        stream: Some(StreamId::Sub),
        ..CameraFtpPatch::off(&now.revision)
    };
    ftp::set(http, 0, &p).await?;
    Ok(failures)
}

#[tokio::main]
async fn main() -> Res<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let host = args.first().ok_or("usage: email_ftp_probe <host> <private dir> [options]")?.clone();
    let dir = PathBuf::from(args.get(1).ok_or("give a private/ folder for the raw configuration")?);
    if !dir.components().any(|part| part.as_os_str() == "private") {
        return Err("raw camera settings must be saved under private/".into());
    }
    std::fs::create_dir_all(&dir)?;
    let creds = Credentials {
        username: std::env::var("CAM_USER").unwrap_or_else(|_| "admin".into()),
        password: std::env::var("CAM_PASS")?,
    };
    let http = HttpApi::new(&host, 443, creds)?;

    let before_email = raw(&http, "GetEmailV20").await?;
    save(&dir, "before-email.json", &before_email)?;
    let before_ftp = raw(&http, "GetFtpV20").await?;
    save(&dir, "before-ftp.json", &before_ftp)?;
    println!("as the driver reads them:");
    describe_email(&mail::get(&http, 0).await?);
    describe_ftp(&ftp::get(&http, 0).await?);

    let mut failures = 0;
    if let Some(sink) = arg(&args, "--sink") {
        let smtp_port: u16 = arg(&args, "--smtp-port").unwrap_or("18925").parse()?;
        let ftp_port: u16 = arg(&args, "--ftp-port").unwrap_or("18921").parse()?;
        let password = std::env::var("SINK_PASS").unwrap_or_else(|_| "qa-pass-1234".into());
        let run = async {
            println!("email:");
            let mut f = email_round(&http, sink, smtp_port, &password).await?;
            println!("ftp:");
            f += ftp_round(&http, sink, ftp_port, &password).await?;
            if let Some(secs) = arg(&args, "--wait").and_then(|s| s.parse::<u64>().ok()) {
                if arg(&args, "--stimulus") == Some("daynight") {
                    daynight(&http).await?;
                }
                println!("  both set to the sink for {secs} s (a real alert mails and uploads)");
                tokio::time::sleep(Duration::from_secs(secs)).await;
            }
            Res::Ok(f)
        };
        let outcome = run.await;
        // Always put the camera back, whatever happened.
        println!("restore:");
        http.cmd("SetEmailV20", 0, restorable(&before_email, "Email")).await?;
        http.cmd("SetFtpV20", 0, restorable(&before_ftp, "Ftp")).await?;
        let after_email = raw(&http, "GetEmailV20").await?;
        let after_ftp = raw(&http, "GetFtpV20").await?;
        save(&dir, "after-email.json", &after_email)?;
        save(&dir, "after-ftp.json", &after_ftp)?;
        for (name, before, after) in [("email", &before_email, &after_email), ("ftp", &before_ftp, &after_ftp)] {
            let same = before["value"] == after["value"] && before["range"] == after["range"];
            println!(
                "  {name}: {}",
                if same { "identical to before (value and range)" } else { "DIFFERS" }
            );
            failures += u32::from(!same);
        }
        failures += outcome?;
    }
    http.logout().await;
    if failures > 0 {
        return Err(format!("{failures} check(s) failed").into());
    }
    Ok(())
}
