//! Camera administration and advanced network on a real camera, through the
//! driver's own code (`camstead_reolink::admin`, `camstead_reolink::network`).
//! One request at a time; never a siren, a reboot, a reset, firmware, or a
//! change to the camera's address, ports or the admin account.
//!
//! ```text
//! CAM_USER=… CAM_PASS=… cargo run -p camstead-reolink --example admin_network_probe -- <host> <private dir> <mode>
//! ```
//!
//! Every mode saves what it reads raw in `<private dir>` (a `private/`
//! folder: replies can hold identifiers) and prints the driver's view.
//!
//! - `read`: users, time, firmware, network and services; nothing written.
//! - `users`: a temporary guest is added, its password changed (old one
//!   refused, new one accepted over HTTPS and Baichuan) and deleted; then a
//!   temporary admin changes *its own* password, as the hub does for its
//!   login ("Secure this camera"), checked the same way, and is deleted.
//!   The user list is compared with the first read.
//! - `time`: the zone set to America/New_York (with its DST rule), the hour
//!   and date formats changed, the clock set from this machine's; read back;
//!   then everything put back as it was and compared with the first read
//!   (the clock's fields aside, which only moved on).
//! - `check-firmware`: the camera asks Reolink's servers whether there's a
//!   newer firmware (`CheckFirmware`; nothing is installed).
//! - `secure-dry-run`: what "Secure this camera" would do to the admin
//!   account, stopping before `ModifyUser`.
//! - `wifi`: the camera's Wi-Fi as the driver reads it (ADR 0045):
//!   `GetWifi`, `GetLocalLink`, `GetWifiSignal` raw in `wifi-raw.json`,
//!   then `wifi::get` (those and `GetAbility`) with Baichuan 115's dBm.
//!   Never `ScanWifi`, `TestWifi` or `SetWifi`; the network's name and
//!   password are never printed.
//! - `sessions`: who is logged in (`GetOnline`): sessions by user, and a
//!   digest of the other users' entries, so two runs show whether another
//!   login (the owner's phone) kept its sessions. Raw in `online-*.json`.
//!
//! `CAM_USER` is the login's user (default `admin`); an empty `CAM_PASS`
//! as admin is a reset camera's factory login.

use std::io::Read as _;
use std::path::{Path, PathBuf};

use camstead_core::admin::{CameraTime, CameraTimePatch, DateFormat, HourFormat, NewCameraUser, STRONG_LENGTH, UserLevel, strong_password};
use camstead_core::random::Random;
use camstead_reolink::baichuan::{BaichuanClient, Credentials, DEFAULT_PORT};
use camstead_reolink::http::HttpApi;
use camstead_reolink::{admin, network, wifi};
use chrono::Utc;
use serde_json::{Value, json};

type Res<T> = Result<T, Box<dyn std::error::Error>>;

/// The operating system's randomness, for the temporary users' passwords.
struct OsRandom;

impl Random for OsRandom {
    fn fill(&self, dest: &mut [u8]) {
        std::fs::File::open("/dev/urandom")
            .and_then(|mut f| f.read_exact(dest))
            .expect("/dev/urandom");
    }
}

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

/// Every read the admin and network pages make, raw.
async fn raw(http: &HttpApi, user: &str) -> Value {
    let mut out = serde_json::Map::new();
    let reads: [(&str, u8, Value); 12] = [
        ("GetDevInfo", 0, json!({})),
        ("GetAbility", 0, json!({ "User": { "userName": user } })),
        ("GetUser", 1, json!({})),
        ("GetOnline", 0, json!({})),
        ("GetTime", 1, json!({})),
        ("GetNtp", 1, json!({})),
        ("GetLocalLink", 1, json!({})),
        ("GetNetPort", 1, json!({})),
        ("GetUpnp", 1, json!({})),
        ("GetP2p", 1, json!({})),
        ("GetAutoMaint", 1, json!({})),
        ("GetSysCfg", 1, json!({})),
    ];
    for (cmd, action, param) in reads {
        let reply = match http.cmd_full(cmd, action, param).await {
            Ok(v) => v,
            Err(e) => json!({ "error": e.to_string() }),
        };
        out.insert(cmd.to_string(), reply);
    }
    Value::Object(out)
}

fn describe_time(t: &CameraTime) {
    let dst = t.dst.map_or("none".to_string(), |d| {
        format!(
            "{} +{} min, {}/{}/{} {:02}:{:02} → {}/{}/{} {:02}:{:02}",
            if d.enabled { "on" } else { "off" },
            d.offset_minutes,
            d.start.month,
            d.start.week,
            d.start.weekday,
            d.start.hour,
            d.start.minute,
            d.end.month,
            d.end.week,
            d.end.weekday,
            d.end.hour,
            d.end.minute
        )
    });
    let drift = t.drift_at(Utc::now());
    println!(
        "  time: UTC{:+} min · DST {dst} · {:?} · {:?} · clock {} (off by {drift} s) · DST now {:?} · NTP {:?}",
        t.utc_offset_minutes, t.hour_format, t.date_format, t.local_time, t.dst_now, t.ntp
    );
}

/// A fresh login with `creds` over HTTPS and Baichuan: whether each worked.
async fn logs_in(host: &str, creds: &Credentials) -> (bool, bool) {
    let https = match HttpApi::new(host, 443, creds.clone()) {
        Ok(api) => {
            let ok = api.cmd("GetDevInfo", 0, json!({})).await.is_ok();
            api.logout().await;
            ok
        }
        Err(_) => false,
    };
    let baichuan = BaichuanClient::connect(host, DEFAULT_PORT, creds).await.is_ok();
    (https, baichuan)
}

fn user_names(v: &Value) -> Vec<(String, String)> {
    let mut out: Vec<(String, String)> = v["value"]["User"]
        .as_array()
        .map(|l| {
            l.iter()
                .map(|u| {
                    (
                        u["userName"].as_str().unwrap_or("").to_string(),
                        u["level"].as_str().unwrap_or("").to_string(),
                    )
                })
                .collect()
        })
        .unwrap_or_default();
    out.sort();
    out
}

async fn users_roundtrip(host: &str, http: &HttpApi, creds: &Credentials, dir: &Path) -> Res<()> {
    let before = http.cmd_full("GetUser", 1, json!({})).await?;
    save(dir, "before-users.json", &before)?;
    println!("users before: {:?}", user_names(&before));
    let rng = OsRandom;

    // 1. A guest, added, its password changed from the admin session, deleted.
    let guest = "csqa-guest";
    let (pw1, pw2) = (strong_password(&rng, 16), strong_password(&rng, 16));
    let after = admin::add_user(
        http,
        &creds.username,
        &NewCameraUser {
            name: guest.into(),
            password: pw1.clone(),
            level: UserLevel::Guest,
        },
    )
    .await?;
    println!("  added {guest}: {:?}", after.user(guest).map(|u| u.level));
    let as_guest = |pw: &str| Credentials {
        username: guest.into(),
        password: pw.into(),
    };
    println!(
        "  {guest} logs in with its first password (https, baichuan): {:?}",
        logs_in(host, &as_guest(&pw1)).await
    );
    admin::set_password(http, guest, &pw2, None).await?;
    let (old, new) = (logs_in(host, &as_guest(&pw1)).await, logs_in(host, &as_guest(&pw2)).await);
    println!("  after ModifyUser: old password {old:?}, new password {new:?}");
    let after = admin::delete_user(http, &creds.username, guest).await?;
    println!("  deleted {guest}: still listed {}", after.user(guest).is_some());
    let guest_ok = old == (false, false) && new == (true, true);

    // 2. An admin that changes its own password, as the hub does for its
    // login: logged in as itself, ModifyUser on itself, then fresh logins.
    let own = "csqa-admin";
    let (pw1, pw2) = (strong_password(&rng, STRONG_LENGTH), strong_password(&rng, STRONG_LENGTH));
    admin::add_user(
        http,
        &creds.username,
        &NewCameraUser {
            name: own.into(),
            password: pw1.clone(),
            level: UserLevel::Admin,
        },
    )
    .await?;
    let as_own = |pw: &str| Credentials {
        username: own.into(),
        password: pw.into(),
    };
    let own_http = HttpApi::new(host, 443, as_own(&pw1))?;
    let users_as_own = admin::users(&own_http, own).await?;
    println!(
        "  added {own}; logged in as itself it sees {} users, itself marked hub: {}",
        users_as_own.users.len(),
        users_as_own.user(own).is_some_and(|u| u.hub)
    );
    let changed = admin::set_password(&own_http, own, &pw2, Some(&pw1)).await;
    println!("  {own} changes its own password: {changed:?}");
    own_http.logout().await;
    let (old, new) = (logs_in(host, &as_own(&pw1)).await, logs_in(host, &as_own(&pw2)).await);
    println!("  after its own ModifyUser: old password {old:?}, new password {new:?}");
    let after = admin::delete_user(http, &creds.username, own).await?;
    println!("  deleted {own}: still listed {}", after.user(own).is_some());
    let own_ok = changed.is_ok() && old == (false, false) && new == (true, true);

    let end = http.cmd_full("GetUser", 1, json!({})).await?;
    save(dir, "after-users.json", &end)?;
    let same = user_names(&end) == user_names(&before) && end["range"] == before["range"];
    println!("users after: {:?}", user_names(&end));
    println!(
        "RESULT users: guest round trip {}, own password {}, list as before {}",
        pass(guest_ok),
        pass(own_ok),
        pass(same)
    );
    if !(guest_ok && own_ok && same) {
        return Err("users round trip failed".into());
    }
    Ok(())
}

fn pass(ok: bool) -> &'static str {
    if ok { "PASS" } else { "FAIL" }
}

/// GetTime's value without the clock's fields, which move on by themselves.
fn time_settings(v: &Value) -> Value {
    let mut v = v["value"].clone();
    if let Some(t) = v["Time"].as_object_mut() {
        for k in ["year", "mon", "day", "hour", "min", "sec", "isDst"] {
            t.remove(k);
        }
    }
    v
}

async fn time_roundtrip(http: &HttpApi, dir: &Path) -> Res<()> {
    let raw_before = http.cmd_full("GetTime", 1, json!({})).await?;
    save(dir, "before-time.json", &raw_before)?;
    let before = admin::time(http).await?;
    println!("time before:");
    describe_time(&before);

    // New York, 12 h, month first; the clock from this machine's.
    let ny = CameraTimePatch {
        revision: before.revision.clone(),
        zone: Some("America/New_York".into()),
        utc_offset_minutes: None,
        dst: None,
        hour_format: Some(HourFormat::H12),
        date_format: Some(DateFormat::Mdy),
    }
    .resolve(&before, Utc::now())?;
    let changed = admin::set_time(http, &ny, Utc::now()).await?;
    println!("time changed:");
    describe_time(&changed);
    let changed_ok = changed.utc_offset_minutes == -300
        && changed.dst.is_some_and(|d| d.enabled)
        && changed.hour_format == Some(HourFormat::H12)
        && changed.drift_at(Utc::now()).abs() <= 5;
    save(dir, "changed-time.json", &http.cmd_full("GetTime", 1, json!({})).await?)?;

    // Back exactly as it was.
    let back = CameraTimePatch {
        revision: changed.revision.clone(),
        zone: None,
        utc_offset_minutes: Some(before.utc_offset_minutes),
        dst: before.dst,
        hour_format: before.hour_format,
        date_format: before.date_format,
    };
    let restored = admin::set_time(http, &back, Utc::now()).await?;
    println!("time restored:");
    describe_time(&restored);
    let raw_after = http.cmd_full("GetTime", 1, json!({})).await?;
    save(dir, "after-time.json", &raw_after)?;
    let same = time_settings(&raw_after) == time_settings(&raw_before) && raw_after["range"] == raw_before["range"];
    let clock_ok = restored.drift_at(Utc::now()).abs() <= 5;
    println!(
        "RESULT time: changed {}, settings identical to the first read {}, clock right {}",
        pass(changed_ok),
        pass(same),
        pass(clock_ok)
    );
    if !(changed_ok && same && clock_ok) {
        return Err("time round trip failed".into());
    }
    Ok(())
}

/// The camera's Wi-Fi, read only: the raw replies saved, then the driver's
/// read. Prints no network name and no password.
async fn wifi_read(host: &str, http: &HttpApi, creds: &Credentials, dir: &Path) -> Res<()> {
    let mut out = serde_json::Map::new();
    for cmd in ["GetWifi", "GetLocalLink", "GetWifiSignal"] {
        let reply = match http.cmd_full(cmd, 0, json!({})).await {
            Ok(v) => v,
            Err(e) => json!({ "error": e.to_string() }),
        };
        out.insert(cmd.into(), reply);
    }
    let out = Value::Object(out);
    save(dir, "wifi-raw.json", &out)?;
    let w = &out["GetWifi"]["value"]["Wifi"];
    println!(
        "  GetWifi: network set {}, freq {}, freqPolicy {}, protocol {}",
        w["ssid"].as_str().is_some_and(|s| !s.is_empty()),
        w["freq"],
        w["freqPolicy"],
        w["protocol"]
    );
    println!(
        "  GetLocalLink activeLink {} · GetWifiSignal wifiSignal {}",
        out["GetLocalLink"]["value"]["LocalLink"]["activeLink"], out["GetWifiSignal"]["value"]["wifiSignal"]
    );
    // dBm over Baichuan (115), as the driver asks it; none if it's slow.
    let dbm = match BaichuanClient::connect(host, DEFAULT_PORT, creds).await {
        Ok(bc) => match tokio::time::timeout(std::time::Duration::from_secs(5), bc.wifi_signal(0)).await {
            Ok(Ok(d)) => Some(d),
            Ok(Err(e)) => {
                println!("  Baichuan 115: {e}");
                None
            }
            Err(_) => {
                println!("  Baichuan 115: no answer in 5 s");
                None
            }
        },
        Err(e) => {
            println!("  Baichuan login: {e}");
            None
        }
    };
    let got = wifi::get(http, &creds.username, dbm).await?;
    println!(
        "  driver: link {:?} · signal {:?} · band {:?} · can test {} · can scan {} · network set {}",
        got.link,
        got.signal,
        got.band,
        got.can_test,
        got.can_scan,
        !got.ssid.is_empty()
    );
    Ok(())
}

/// `GetOnline`'s sessions: every object in its value's lists.
fn sessions(online: &Value) -> Vec<Value> {
    online["value"]
        .as_object()
        .into_iter()
        .flat_map(|m| m.values())
        .filter_map(Value::as_array)
        .flatten()
        .cloned()
        .collect()
}

/// Who is logged in now: counts by user, and for the other users a digest
/// of their entries (addresses and session ids aren't printed).
async fn sessions_read(http: &HttpApi, creds: &Credentials, dir: &Path) -> Res<()> {
    use std::hash::{DefaultHasher, Hash, Hasher};
    let online = http.cmd_full("GetOnline", 0, json!({})).await?;
    save(dir, &format!("online-{}.json", Utc::now().format("%H%M%S")), &online)?;
    let list = sessions(&online);
    let mut by_user = std::collections::BTreeMap::<String, usize>::new();
    let mut others: Vec<String> = vec![];
    for s in &list {
        let user = s["userName"].as_str().unwrap_or("?").to_string();
        if user != creds.username {
            others.push(s.to_string());
        }
        *by_user.entry(user).or_default() += 1;
    }
    others.sort();
    let mut h = DefaultHasher::new();
    others.hash(&mut h);
    let keys: std::collections::BTreeSet<&str> = list
        .iter()
        .filter_map(Value::as_object)
        .flat_map(|o| o.keys().map(String::as_str))
        .collect();
    println!(
        "  sessions: {} ({by_user:?}) · fields {keys:?} · other users' entries digest {:016x}",
        list.len(),
        h.finish()
    );
    Ok(())
}

#[tokio::main]
async fn main() -> Res<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let host = args
        .first()
        .ok_or("usage: admin_network_probe <host> <private dir> <mode>")?
        .clone();
    let dir = PathBuf::from(args.get(1).ok_or("give a private/ folder for the raw configuration")?);
    if !dir.components().any(|part| part.as_os_str() == "private") {
        return Err("raw camera settings must be saved under private/".into());
    }
    std::fs::create_dir_all(&dir)?;
    let creds = Credentials {
        username: std::env::var("CAM_USER").unwrap_or_else(|_| "admin".into()),
        password: std::env::var("CAM_PASS")?,
    };
    let http = HttpApi::new(&host, 443, creds.clone())?;
    let mode = args.get(2).map(String::as_str).unwrap_or("read");
    let result = match mode {
        "read" => {
            save(&dir, "raw.json", &raw(&http, &creds.username).await)?;
            let users = admin::users(&http, &creds.username).await?;
            println!(
                "  users: {:?} · levels {:?} · names {:?} · passwords {:?}",
                users.users.iter().map(|u| (&u.name, u.level, u.hub)).collect::<Vec<_>>(),
                users.levels,
                users.name_length,
                users.password_length
            );
            describe_time(&admin::time(&http).await?);
            let f = admin::firmware(&http, &creds.username).await?;
            println!(
                "  firmware: {:?} built {:?} · hardware {:?} · online check {} · upload {} · files {:?}",
                f.version, f.build_date, f.hardware, f.online_check, f.upload, f.file_types
            );
            let n = network::get(&http).await?;
            println!(
                "  network: {:?} {} / {} via {} · DNS auto {} ({}, {}) · link {:?} · UPnP {:?} · P2P {:?}",
                n.mode, n.address, n.mask, n.gateway, n.dns_auto, n.dns_primary, n.dns_secondary, n.link, n.upnp, n.p2p
            );
            for s in &n.services {
                println!(
                    "    {:?}: {} on {}{}{}",
                    s.kind,
                    if s.enabled { "on" } else { "off" },
                    s.port,
                    if s.needed { " (the hub needs it)" } else { "" },
                    if s.always_on { " (always on)" } else { "" }
                );
            }
            Ok(())
        }
        "wifi" => wifi_read(&host, &http, &creds, &dir).await,
        "sessions" => sessions_read(&http, &creds, &dir).await,
        "users" => users_roundtrip(&host, &http, &creds, &dir).await,
        "time" => time_roundtrip(&http, &dir).await,
        // Deletes the temporary users a failed run left (csqa-*), nothing else.
        "cleanup" => {
            let users = admin::users(&http, &creds.username).await?;
            for u in users.users.iter().filter(|u| u.name.starts_with("csqa-")) {
                admin::delete_user(&http, &creds.username, &u.name).await?;
                println!("  deleted {}", u.name);
            }
            let end = http.cmd_full("GetUser", 1, json!({})).await?;
            println!("users now: {:?}", user_names(&end));
            Ok(())
        }
        // Which ModifyUser shape the camera takes, on a temporary guest.
        "modify-shapes" => {
            let guest = "csqa-guest";
            let rng = OsRandom;
            let mut pw = strong_password(&rng, 16);
            admin::add_user(
                &http,
                &creds.username,
                &NewCameraUser {
                    name: guest.into(),
                    password: pw.clone(),
                    level: UserLevel::Guest,
                },
            )
            .await?;
            type Shape = fn(&str, &str, &str) -> Value;
            let shapes: [(&str, Shape); 4] = [
                (
                    "userName+password",
                    |n, _, new| json!({ "User": { "userName": n, "password": new } }),
                ),
                (
                    "userName+oldPassword+newPassword",
                    |n, old, new| json!({ "User": { "userName": n, "oldPassword": old, "newPassword": new } }),
                ),
                (
                    "userName+password+oldPassword",
                    |n, old, new| json!({ "User": { "userName": n, "password": new, "oldPassword": old } }),
                ),
                (
                    "userName+newPassword",
                    |n, _, new| json!({ "User": { "userName": n, "newPassword": new } }),
                ),
            ];
            for (label, shape) in shapes {
                let next = strong_password(&rng, 16);
                match http.cmd("ModifyUser", 0, shape(guest, &pw, &next)).await {
                    Ok(v) => {
                        let works = logs_in(
                            &host,
                            &Credentials {
                                username: guest.into(),
                                password: next.clone(),
                            },
                        )
                        .await;
                        println!("  {label}: accepted ({v}); the new password logs in {works:?}");
                        if works.0 {
                            pw = next;
                        }
                    }
                    Err(camstead_reolink::Error::Api { code, detail, .. }) => println!("  {label}: refused, code {code} ({detail})"),
                    Err(e) => println!("  {label}: {e}"),
                }
            }
            admin::delete_user(&http, &creds.username, guest).await?;
            let end = http.cmd_full("GetUser", 1, json!({})).await?;
            println!("users now: {:?}", user_names(&end));
            Ok(())
        }
        "check-firmware" => {
            let (available, version) = admin::check_firmware(&http).await?;
            println!("RESULT CheckFirmware (the camera asked Reolink's servers): available {available:?}, version {version:?}");
            Ok(())
        }
        "secure-dry-run" => {
            let users = admin::users(&http, &creds.username).await?;
            let hub = users.hub_user().ok_or("the login isn't in the camera's users")?;
            let factory = creds.password.is_empty();
            let new = strong_password(&OsRandom, STRONG_LENGTH);
            println!(
                "  the hub's login: {} ({:?}); factory password {factory}; protected from deletion: {:?}",
                hub.name,
                hub.level,
                users.refuse_delete(&hub.name).map(|r| r.code)
            );
            println!(
                "  a new password of {} letters and digits would be set with ModifyUser on {} (within {:?}: {}), \
                 checked with fresh HTTPS and Baichuan logins, then kept. Stopped here: nothing was sent.",
                new.len(),
                hub.name,
                users.password_length,
                camstead_core::admin::valid_password(&new, users.password_length)
            );
            Ok(())
        }
        other => Err(format!("unknown mode {other}").into()),
    };
    http.logout().await;
    result
}
