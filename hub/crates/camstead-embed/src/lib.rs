//! The Camstead hub inside the app: "Just this phone" (ADR 0012, ADR 0018).
//!
//! The app runs the real hub on the phone and pairs with it like any other
//! hub, so every screen works unchanged. It keeps its data in the app's
//! private folder, with camera passwords and its other secrets sealed by a
//! key the phone's Keychain or Keystore holds ([`Config::secret_key`],
//! ADR 0044). Two modes:
//! - **this phone only** (default): it listens on the phone itself
//!   (`127.0.0.1`), with no away access and no alerts;
//! - **home** ("Make this the hub", Android): an old phone kept at home is
//!   the hub. It listens on the home network too, with away access and
//!   alerts like any hub, and an Android foreground service keeps it running
//!   (`app/android/…/HubService.kt`, through [`jni`]).
//!
//! The interface is C functions taking and returning JSON strings
//! (`dart:ffi` in `app/lib/core/hub/phone_hub.dart`). Every string this
//! library returns must be given back to [`camstead_hub_free`].

use std::ffi::{CStr, CString, c_char};
use std::net::{Ipv4Addr, SocketAddr, TcpListener};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, mpsc};
use std::thread::JoinHandle;
use std::time::Duration;

use anyhow::{Context, Result, anyhow};
use axum_server::Handle;
use axum_server::tls_rustls::RustlsConfig;
use camstead_core::api::{AddCameraRequest, MovedCamera};
use camstead_core::clock::{Clock, SystemClock};
use camstead_hub::push::AwayAlerts;
use camstead_hub::{HubOptions, api, cloud, net, pairing, reach, relay};
use serde::{Deserialize, Serialize};

/// What the app passes to [`camstead_hub_start`].
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Config {
    /// The app's private folder for the hub (database, keys, clips).
    pub data_dir: PathBuf,
    /// HTTPS API port on `127.0.0.1` (the pairing link names it, so it stays
    /// the same between launches). 0 picks a free one (tests).
    pub api_port: u16,
    /// UDP port for live video (0: a free one).
    #[serde(default)]
    pub udp_port: u16,
    /// Home mode: the hub of the home, on the home network (`0.0.0.0`),
    /// with away access and alerts. Starting in the other mode restarts it.
    #[serde(default)]
    pub home: bool,
    /// What "Camstead cloud" points to (the app's build); the hub's default
    /// when absent.
    #[serde(default)]
    pub cloud_url: Option<String>,
    /// The phone's key (32 bytes, base64url), from the Keychain (this
    /// device only) or behind the Android Keystore: it seals the camera
    /// passwords and the hub's other secrets in its database (ADR 0044).
    /// The app always gives it; without one the database stays plain, and
    /// a sealed one refuses to open. Never logged (its `Debug` is redacted).
    #[serde(default)]
    pub secret_key: Option<camstead_store::SecretsKey>,
}

/// What [`camstead_hub_start`] answers.
#[derive(Debug, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Started {
    pub hub_id: String,
    /// `127.0.0.1:<port>`.
    pub address: String,
    pub fingerprint: String,
    /// Devices paired already (0 on the first launch).
    pub devices: u32,
    pub home: bool,
    /// Where other phones at home reach it (`host:port`); empty unless home.
    #[serde(default)]
    pub lan: Vec<String>,
    /// Its secrets are sealed with the phone's key.
    #[serde(default)]
    pub sealed: bool,
}

struct Running {
    runtime: tokio::runtime::Runtime,
    handle: Handle<SocketAddr>,
    thread: Option<JoinHandle<()>>,
    state: camstead_hub::state::AppState,
    address: String,
    home: bool,
    /// Which phone key it was started with ([`camstead_store::SecretsKey::id`]).
    key_id: Option<String>,
    /// `hub.lock` in its data folder (ADR 0109): let go after the hub stopped.
    lock: Option<camstead_hub::instance::HubLock>,
}

static HUB: Mutex<Option<Running>> = Mutex::new(None);

/// A hub was started in this process (by the app, or by the service).
static STARTED: AtomicBool = AtomicBool::new(false);

/// Starts the hub, or answers for the one already running in that mode
/// (a different mode restarts it, and so does a key it wasn't started with:
/// the Android service may have started it before the app had made one).
pub fn start(cfg: Config) -> Result<Started> {
    let mut slot = HUB.lock().map_err(|_| anyhow!("hub lock poisoned"))?;
    let key_id = cfg.secret_key.as_ref().map(camstead_store::SecretsKey::id);
    match slot.as_ref() {
        Some(r) if r.home == cfg.home && (key_id.is_none() || r.key_id == key_id) => return started(r),
        Some(_) => shut_down(slot.take()),
        None => {}
    }
    let _ = rustls::crypto::aws_lc_rs::default_provider().install_default();
    std::fs::create_dir_all(&cfg.data_dir).with_context(|| format!("creating {}", cfg.data_dir.display()))?;
    init_logging(&cfg.data_dir);

    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .thread_name("camstead-hub")
        .enable_all()
        .build()?;
    // One hub per data folder and per machine (ADR 0109): a computer may
    // run the standalone hub too. Before the port, so a refusal names the
    // other hub rather than the port.
    let lock = camstead_hub::instance::claim(&cfg.data_dir, cfg.api_port)?;
    // Bound before anything starts, so a taken port fails here.
    let ip = if cfg.home { Ipv4Addr::UNSPECIFIED } else { Ipv4Addr::LOCALHOST };
    let listener = TcpListener::bind(SocketAddr::from((ip, cfg.api_port))).with_context(|| format!("port {} is taken", cfg.api_port))?;
    listener.set_nonblocking(true)?;
    let local = listener.local_addr()?;

    let alerts = AwayAlerts::default();
    let state = runtime.block_on(camstead_hub::start(HubOptions {
        data_dir: cfg.data_dir.clone(),
        interfaces: net::interfaces(),
        watch_network: true,
        watch_disk: true,
        advertise: Vec::new(),
        api_port: local.port(),
        udp_port: cfg.udp_port,
        clock: Arc::new(SystemClock),
        factories: vec![
            Arc::new(camstead_reolink::ReolinkFactory::new()),
            Arc::new(camstead_hikvision::HikvisionFactory::new()),
            Arc::new(camstead_dahua::DahuaFactory::new()),
            Arc::new(camstead_dvrip::DvripFactory::new()),
            Arc::new(camstead_unifi::UnifiFactory::new()),
            // Bridges (ADR 0074): Home Assistant (ADR 0075).
            Arc::new(camstead_homeassistant::HaFactory::default()),
            // A Synology's Surveillance Station (ADR 0076).
            Arc::new(camstead_synology::SynologyFactory::default()),
            // Frigate (ADR 0077).
            Arc::new(camstead_frigate::FrigateFactory::default()),
            // Blue Iris (ADR 0078).
            Arc::new(camstead_blueiris::BlueIrisFactory::default()),
            // Flussonic Media Server (ADR 0092).
            Arc::new(camstead_flussonic::FlussonicFactory::default()),
            // Milestone XProtect (ADR 0098).
            Arc::new(camstead_xprotect::XprotectFactory::default()),
            // TP-Link Kasa (ADR 0079).
            Arc::new(camstead_kasa::KasaFactory::default()),
            // DoorBird (ADR 0080).
            Arc::new(camstead_doorbird::DoorbirdFactory::default()),
            // ESeeCloud and dvr163 devices (ADR 0081).
            Arc::new(camstead_bubble::BubbleFactory::default()),
            // GoPro on the phone's USB or its own Wi-Fi (ADR 0091).
            Arc::new(camstead_gopro::GoproFactory::default()),
            // Creality K2 printers' cameras (ADR 0093).
            Arc::new(camstead_creality::CrealityFactory::default()),
            // Ring through Ring's cloud (ADR 0061).
            Arc::new(camstead_ring::RingFactory::default()),
            // Google Nest through Google's SDM API (ADR 0064).
            Arc::new(camstead_nest::NestFactory::default()),
            // Arlo through Arlo's cloud (ADR 0065).
            Arc::new(camstead_arlo::ArloFactory::default()),
            // Blink through Blink's cloud (ADR 0066).
            Arc::new(camstead_blink::BlinkFactory::default()),
            // Tuya through Tuya's cloud (ADR 0067).
            Arc::new(camstead_tuya::TuyaFactory::default()),
            // SimpliSafe through SimpliSafe's cloud (ADR 0068).
            Arc::new(camstead_simplisafe::SimplisafeFactory::default()),
            // Wyze through Wyze's cloud (ADR 0070).
            Arc::new(camstead_wyze::WyzeFactory::default()),
            // Ivideon through Ivideon's cloud (ADR 0101).
            Arc::new(camstead_ivideon::IvideonFactory::default()),
            // HomeKit cameras paired by the hub (ADR 0062): by brand only.
            Arc::new(camstead_homekit::HomekitFactory::default()),
            // Matter cameras (ADR 0063): by brand, with the setup code. Not
            // in the iPhone app's own hub until rs-matter is CSA-certified
            // (App Store guideline 2.5.17, ADR 0102): the catalog then
            // leaves the Matter preset out there.
            #[cfg(not(target_os = "ios"))]
            Arc::new(camstead_matter::MatterFactory::default()),
            // ADR 0060: by brand only, with the owner's opt-in.
            Arc::new(camstead_xiaomi::XiaomiFactory::new()),
            Arc::new(camstead_eufy::EufyFactory::new()),
            // Vivint (ADR 0072): keys from its cloud, video on the LAN.
            Arc::new(camstead_vivint::VivintFactory::default()),
            // Roborock vacuums' cameras (ADR 0094): video on the LAN.
            Arc::new(camstead_roborock::RoborockFactory::default()),
            // Verkada through its API (ADR 0073).
            Arc::new(camstead_verkada::VerkadaFactory::default()),
            Arc::new(camstead_onvif::OnvifFactory::new()),
            // Tapo (ADR 0059): after ONVIF, as in the hub binary.
            Arc::new(camstead_tapo::TapoFactory::new()),
            Arc::new(camstead_rtsp::RtspFactory),
        ],
        // This phone only: no away access, no alerts (the app is the only
        // client, and it's open).
        notifier: if cfg.home { alerts.notifier() } else { Arc::new(|_, _| {}) },
        cloud_url: None,
        // This phone only: home only, but linked to the account (cameras that
        // upload themselves, ADR 0034).
        no_cloud: false,
        this_phone: !cfg.home,
        hosted_cloud_url: cfg.cloud_url.clone().unwrap_or_else(|| cloud::CAMSTEAD_CLOUD_URL.into()),
        stun_servers: if cfg.home {
            reach::DEFAULT_STUN.split(',').map(str::to_string).collect()
        } else {
            Vec::new()
        },
        turn: None,
        relay_status_ttl: relay::DEFAULT_STATUS_TTL,
        // The app can't restart its hub, so it restores no backup.
        home_networks: Vec::new(),
        can_restart: false,
        random: Arc::new(camstead_hub::admin::SystemRandom),
        secrets_key: cfg.secret_key.clone(),
    }))?;
    if cfg.home {
        alerts.connect(&state)?;
        // The hub of the home sends its own alerts; through the cloud they'd
        // come twice.
        runtime.block_on(state.cloud_alerts.set_enabled(false));
    }

    let tls = runtime.block_on(RustlsConfig::from_pem(
        state.identity.cert_pem.clone(),
        state.identity.key_pem.clone(),
    ))?;
    let handle = Handle::new();
    // Tokio's listener needs the runtime it will run on.
    let server = {
        let _rt = runtime.enter();
        axum_server::from_tcp_rustls(listener, tls)?.handle(handle.clone())
    };
    let app = api::router(state.clone());
    let (ready_tx, ready_rx) = mpsc::channel();
    let rt = runtime.handle().clone();
    let serve_handle = handle.clone();
    let thread = std::thread::Builder::new().name("camstead-hub-api".into()).spawn(move || {
        rt.block_on(async move {
            let serve = tokio::spawn(server.serve(app.into_make_service_with_connect_info::<SocketAddr>()));
            if serve_handle.listening().await.is_some() {
                let _ = ready_tx.send(());
            }
            if let Ok(Err(e)) = serve.await {
                tracing::warn!("api stopped: {e}");
            }
        });
    })?;
    ready_rx
        .recv_timeout(Duration::from_secs(10))
        .map_err(|_| anyhow!("the hub didn't start listening"))?;
    tracing::info!(hub = %state.identity.hub_id, address = %local, home = cfg.home, "phone hub started");

    let running = Running {
        runtime,
        handle,
        thread: Some(thread),
        state,
        address: SocketAddr::from((Ipv4Addr::LOCALHOST, local.port())).to_string(),
        home: cfg.home,
        key_id,
        lock: Some(lock),
    };
    let out = started(&running)?;
    *slot = Some(running);
    STARTED.store(true, Ordering::SeqCst);
    Ok(out)
}

/// The Android service's start (`jni.rs`): only when nothing started a hub
/// in this process yet, that is at boot, after an update, or when Android
/// restarted the process for the service. Otherwise the app runs the hub,
/// and a late start from the service (it starts on its own thread) must
/// not undo what the app did since: stop it, erase it, change its mode.
pub fn start_for_service(cfg: Config) -> Result<Option<Started>> {
    start_unless(&STARTED, cfg)
}

fn start_unless(started_before: &AtomicBool, cfg: Config) -> Result<Option<Started>> {
    if started_before.swap(true, Ordering::SeqCst) {
        return Ok(None);
    }
    start(cfg).map(Some)
}

fn started(r: &Running) -> Result<Started> {
    Ok(Started {
        hub_id: r.state.identity.hub_id.clone(),
        address: r.address.clone(),
        fingerprint: r.state.identity.cert_fingerprint.clone(),
        devices: r.state.store.device_count()?,
        home: r.home,
        lan: if r.home { r.state.reach.lan_addresses() } else { Vec::new() },
        sealed: r.state.store.is_sealed(),
    })
}

/// A pairing link (valid 10 minutes) for the running hub. The first device
/// to pair becomes its owner; later ones ask the owner or an admin to let
/// them in (ADR 0107). At home it names the hub's home-network and
/// VPN addresses and its helper, like the hub's own links.
pub fn pair_link() -> Result<String> {
    let slot = HUB.lock().map_err(|_| anyhow!("hub lock poisoned"))?;
    let r = slot.as_ref().ok_or_else(|| anyhow!("the hub isn't running"))?;
    let code = pairing::random_secret();
    r.state
        .store
        .insert_pairing_code(&pairing::hash_secret(&code), None, &pairing::expires_at(SystemClock.now()))?;
    let name = r.state.hub_name();
    let (lan, vpn, helper) = if r.home {
        (
            r.state.reach.lan_addresses(),
            r.state.reach.vpn_addresses(),
            r.state.cloud.effective(),
        )
    } else {
        (vec![r.address.clone()], Vec::new(), None)
    };
    Ok(pairing::PairLink {
        hub_id: &r.state.identity.hub_id,
        hub_name: &name,
        lan: &lan,
        vpn: &vpn,
        fingerprint: &r.state.identity.cert_fingerprint,
        code: &code,
        public_key: &r.state.identity.public_key,
        helper: helper.as_deref(),
    }
    .uri())
}

/// Removes every paired device, so the next one to pair becomes the owner
/// again. Only the app that holds this hub calls it: when it lost its own
/// pairing (its secure storage was wiped) but the hub's data survived.
pub fn unpair_all() -> Result<u32> {
    let slot = HUB.lock().map_err(|_| anyhow!("hub lock poisoned"))?;
    let r = slot.as_ref().ok_or_else(|| anyhow!("the hub isn't running"))?;
    let mut removed = 0;
    for d in r.state.store.devices()? {
        if r.state.store.delete_device(&d.id)? {
            removed += 1;
        }
    }
    Ok(removed)
}

/// Every camera, as the request that adds it to another hub, passwords
/// included. Only for "Move to a hub": the app sends each one straight to
/// the new hub over its pinned HTTPS and keeps nothing; each camera that
/// moved is removed here, and this hub is erased once all have.
pub fn export_cameras() -> Result<Vec<AddCameraRequest>> {
    let slot = HUB.lock().map_err(|_| anyhow!("hub lock poisoned"))?;
    let r = slot.as_ref().ok_or_else(|| anyhow!("the hub isn't running"))?;
    Ok(r.state
        .store
        .cameras()?
        .into_iter()
        .map(|c| {
            let info: serde_json::Value = serde_json::from_str(&c.info_json).unwrap_or_default();
            let url = |k: &str| info["extra"][k].as_str().map(str::to_string);
            AddCameraRequest {
                main_url: url("mainUrl"),
                sub_url: url("subUrl"),
                host: c.host,
                username: c.username,
                password: c.password,
                name: Some(c.name),
                brand: Some(c.brand),
                // One camera of an NVR or Home Hub moves as that channel.
                channel: info["channel"].as_u64().and_then(|n| u8::try_from(n).ok()),
                take_over: false,
                preset: None,
                // Tapo's TP-Link password moves with the camera (ADR 0059).
                cloud_password: c.cloud_password,
                // The owner's opt-in to the maker's servers moves with the
                // camera (ADR 0060); a code was for the first login only.
                maker_cloud: info["extra"]["makerCloud"] == true,
                maker_code: None,
                country: info["extra"]["country"].as_str().map(str::to_string),
                matter_code: None,
                // A Nest camera's client moves inside its kept login (ADR 0064).
                oauth: None,
                // A Wyze camera's kept login needs no key (ADR 0070).
                maker_key: None,
                // What this hub knew of it: the new hub keeps the camera
                // from it, without connecting first (ADR 0018).
                moved: Some(MovedCamera { id: c.id, info }),
            }
        })
        .collect())
}

/// Stops alerts through Camstead cloud: the cameras stop posting and the
/// channels close. Before the hub is erased (otherwise cameras would keep
/// posting for a hub the phone forgot).
pub fn stop_cloud_alerts() -> Result<()> {
    let slot = HUB.lock().map_err(|_| anyhow!("hub lock poisoned"))?;
    let r = slot.as_ref().ok_or_else(|| anyhow!("the hub isn't running"))?;
    r.runtime.block_on(r.state.cloud_alerts.set_enabled(false));
    Ok(())
}

/// The phone's network changed (Wi-Fi back, another network) or the app
/// came back to the front: every camera that isn't online shows as
/// connecting and is tried again now, not at the end of its backoff
/// (ADR 0048). Answers how many cameras were down.
pub fn network_changed() -> Result<usize> {
    let slot = HUB.lock().map_err(|_| anyhow!("hub lock poisoned"))?;
    let r = slot.as_ref().ok_or_else(|| anyhow!("the hub isn't running"))?;
    Ok(r.runtime.block_on(camstead_hub::network_changed(&r.state)))
}

/// Stops the hub (cameras, live video, the API). It can start again.
pub fn stop() {
    let Ok(mut slot) = HUB.lock() else { return };
    shut_down(slot.take());
}

fn shut_down(running: Option<Running>) {
    if let Some(mut r) = running {
        // Continuous segments end cleanly (ADR 0036).
        r.runtime.block_on(r.state.local_recording.shutdown());
        r.handle.graceful_shutdown(Some(Duration::from_secs(2)));
        if let Some(t) = r.thread.take() {
            let _ = t.join();
        }
        r.runtime.shutdown_timeout(Duration::from_secs(3));
        // Only now: nothing of it holds the database any more.
        drop(r.lock.take());
        tracing::info!("phone hub stopped");
    }
}

/// Logs go to `<data folder>.log` next to the data folder (replaced when the
/// app starts), since a phone has no terminal; outside the folder so erasing
/// the hub doesn't cut them off. Panics are logged too (on Android stderr
/// goes nowhere).
fn init_logging(dir: &std::path::Path) {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| {
        let Ok(file) = camstead_store::private::create(&dir.with_extension("log")) else {
            return;
        };
        let _ = tracing_subscriber::fmt()
            .with_env_filter(tracing_subscriber::EnvFilter::new("info,str0m=warn,retina=warn,dimpl=warn"))
            .with_ansi(false)
            .with_writer(Mutex::new(file))
            .try_init();
        let default = std::panic::take_hook();
        std::panic::set_hook(Box::new(move |info| {
            tracing::error!("panic: {info}");
            default(info);
        }));
    });
}

#[cfg(target_os = "android")]
mod jni;

/// JSON with everything outside ASCII escaped (`\uXXXX`, UTF-16), for JNI's
/// "modified UTF-8" (`jni.rs`). Non-ASCII only occurs inside JSON strings.
#[cfg(any(target_os = "android", test))]
fn ascii_json(json: &str) -> String {
    let mut out = String::with_capacity(json.len());
    for c in json.chars() {
        if c.is_ascii() {
            out.push(c);
        } else {
            let mut units = [0u16; 2];
            for u in c.encode_utf16(&mut units) {
                out.push_str(&format!("\\u{u:04x}"));
            }
        }
    }
    out
}

// ------------------------------------------------------------------ C ABI

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Answer<T: Serialize> {
    ok: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    value: Option<T>,
    #[serde(skip_serializing_if = "Option::is_none")]
    error: Option<String>,
}

fn answer<T: Serialize>(r: std::thread::Result<Result<T>>) -> *mut c_char {
    let a = match r {
        Ok(Ok(v)) => Answer {
            ok: true,
            value: Some(v),
            error: None,
        },
        Ok(Err(e)) => Answer {
            ok: false,
            value: None,
            error: Some(format!("{e:#}")),
        },
        Err(_) => Answer {
            ok: false,
            value: None,
            error: Some("the hub panicked".into()),
        },
    };
    let json = serde_json::to_string(&a).unwrap_or_else(|_| r#"{"ok":false,"error":"encoding"}"#.into());
    CString::new(json).map(CString::into_raw).unwrap_or(std::ptr::null_mut())
}

/// # Safety
/// `config` is a NUL-terminated UTF-8 JSON [`Config`].
#[unsafe(no_mangle)]
pub unsafe extern "C" fn camstead_hub_start(config: *const c_char) -> *mut c_char {
    answer(std::panic::catch_unwind(|| {
        if config.is_null() {
            return Err(anyhow!("no config"));
        }
        // SAFETY: the caller passes a valid NUL-terminated string.
        let raw = unsafe { CStr::from_ptr(config) }.to_str()?;
        start(serde_json::from_str(raw)?)
    }))
}

#[unsafe(no_mangle)]
pub extern "C" fn camstead_hub_pair_link() -> *mut c_char {
    answer(std::panic::catch_unwind(pair_link))
}

#[unsafe(no_mangle)]
pub extern "C" fn camstead_hub_unpair_all() -> *mut c_char {
    answer(std::panic::catch_unwind(unpair_all))
}

#[unsafe(no_mangle)]
pub extern "C" fn camstead_hub_export_cameras() -> *mut c_char {
    answer(std::panic::catch_unwind(export_cameras))
}

#[unsafe(no_mangle)]
pub extern "C" fn camstead_hub_stop_cloud_alerts() -> *mut c_char {
    answer(std::panic::catch_unwind(stop_cloud_alerts))
}

#[unsafe(no_mangle)]
pub extern "C" fn camstead_hub_network_changed() -> *mut c_char {
    answer(std::panic::catch_unwind(network_changed))
}

#[unsafe(no_mangle)]
pub extern "C" fn camstead_hub_stop() {
    let _ = std::panic::catch_unwind(stop);
}

/// What the app asks for a new Reolink camera's Wi-Fi QR.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct WifiQrRequest {
    ssid: String,
    #[serde(default)]
    password: String,
    /// The sticker's 4-character code, or its whole scanned UID.
    code: String,
}

/// The QR code's bytes (byte mode, ISO-8859-1) and the camera code used.
#[derive(Serialize)]
struct WifiQr {
    bytes: Vec<u8>,
    code: String,
}

/// A new Reolink camera's Wi-Fi QR, shown to its lens
/// (`camstead_reolink::setup`). No hub needs to run. A refusal's error is
/// `wifiQr:<code>` (`WifiQrError::code`).
fn reolink_wifi_qr(raw: &str) -> Result<WifiQr> {
    use camstead_reolink::setup;
    let req: WifiQrRequest = serde_json::from_str(raw)?;
    let code = setup::camera_code(&req.code).ok_or_else(|| anyhow!("wifiQr:{}", setup::WifiQrError::BadCode.code()))?;
    let bytes = setup::wifi_qr(&req.ssid, &req.password, &code).map_err(|e| anyhow!("wifiQr:{}", e.code()))?;
    Ok(WifiQr { bytes, code })
}

/// # Safety
/// `request` is a NUL-terminated UTF-8 JSON `{ssid, password, code}`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn camstead_reolink_wifi_qr(request: *const c_char) -> *mut c_char {
    answer(std::panic::catch_unwind(|| {
        if request.is_null() {
            return Err(anyhow!("no request"));
        }
        // SAFETY: the caller passes a valid NUL-terminated string.
        reolink_wifi_qr(unsafe { CStr::from_ptr(request) }.to_str()?)
    }))
}

// --- Reolink BLE Wi-Fi provisioning (camstead-reolink-ble, ADR 0031) ---
// The phone does the Bluetooth transport; this does the handshake crypto.

#[derive(Serialize)]
struct BleBytes {
    bytes: Vec<u8>,
}

#[derive(Deserialize)]
struct BleHelloRequest {
    #[serde(default = "default_mtu")]
    mtu: u32,
}
fn default_mtu() -> u32 {
    camstead_reolink_ble::DEFAULT_MTU
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct BleProvisionRequest {
    /// The camera's reassembled hello reply (random1 + its public key).
    server_hello: Vec<u8>,
    ssid: String,
    #[serde(default)]
    password: String,
    #[serde(default)]
    country: String,
    #[serde(default = "one")]
    id: u32,
}
fn one() -> u32 {
    1
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct BleProvision {
    client_auth: Vec<u8>,
    wifi_command: Vec<u8>,
    /// Key then IV (32 bytes), to read the camera's answer with
    /// `camstead_reolink_ble_reply`. Ephemeral: this provisioning only.
    session: Vec<u8>,
}

/// The name the camera with this UID advertises in setup mode.
fn reolink_ble_name(raw: &str) -> Result<serde_json::Value> {
    let req: serde_json::Value = serde_json::from_str(raw)?;
    let uid = req["uid"].as_str().ok_or_else(|| anyhow!("no uid"))?;
    Ok(serde_json::json!({ "name": camstead_reolink_ble::advertised_name(uid) }))
}

/// The first client write (encryption version + MTU).
fn reolink_ble_hello(raw: &str) -> Result<BleBytes> {
    let req: BleHelloRequest = serde_json::from_str(raw)?;
    Ok(BleBytes {
        bytes: camstead_reolink_ble::client_hello(req.mtu),
    })
}

/// After the camera's hello: a fresh handshake and the encrypted Wi-Fi
/// command. The app writes `clientAuth` then `wifiCommand`. A refusal's
/// error is `ble:<reason>`.
fn reolink_ble_provision(raw: &str) -> Result<BleProvision> {
    let req: BleProvisionRequest = serde_json::from_str(raw)?;
    let server = camstead_reolink_ble::parse_server_hello(&req.server_hello).map_err(|e| anyhow!("ble:{e}"))?;
    let p = camstead_reolink_ble::provision(&server, req.id, &req.ssid, &req.password, &req.country).map_err(|e| anyhow!("ble:{e}"))?;
    Ok(BleProvision {
        client_auth: p.client_auth,
        wifi_command: p.wifi_command,
        session: p.session.to_bytes().to_vec(),
    })
}

/// # Safety
/// `request` is a NUL-terminated UTF-8 JSON `{uid}`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn camstead_reolink_ble_name(request: *const c_char) -> *mut c_char {
    answer(std::panic::catch_unwind(|| {
        if request.is_null() {
            return Err(anyhow!("no request"));
        }
        // SAFETY: the caller passes a valid NUL-terminated string.
        reolink_ble_name(unsafe { CStr::from_ptr(request) }.to_str()?)
    }))
}

/// # Safety
/// `request` is a NUL-terminated UTF-8 JSON `{mtu?}`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn camstead_reolink_ble_hello(request: *const c_char) -> *mut c_char {
    answer(std::panic::catch_unwind(|| {
        if request.is_null() {
            return Err(anyhow!("no request"));
        }
        // SAFETY: the caller passes a valid NUL-terminated string.
        reolink_ble_hello(unsafe { CStr::from_ptr(request) }.to_str()?)
    }))
}

/// # Safety
/// `request` is a NUL-terminated UTF-8 JSON
/// `{serverHello:[u8], ssid, password?, country?, id?}`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn camstead_reolink_ble_provision(request: *const c_char) -> *mut c_char {
    answer(std::panic::catch_unwind(|| {
        if request.is_null() {
            return Err(anyhow!("no request"));
        }
        // SAFETY: the caller passes a valid NUL-terminated string.
        reolink_ble_provision(unsafe { CStr::from_ptr(request) }.to_str()?)
    }))
}

#[derive(Deserialize)]
struct BleReplyRequest {
    session: Vec<u8>,
    /// The camera's reassembled answer to the Wi-Fi command.
    reply: Vec<u8>,
}

#[derive(Serialize)]
struct BleReply {
    ok: bool,
    code: i64,
    result: i64,
}

/// The camera's answer to the Wi-Fi command: `ok` when it joined.
fn reolink_ble_reply(raw: &str) -> Result<BleReply> {
    let req: BleReplyRequest = serde_json::from_str(raw)?;
    let session = camstead_reolink_ble::Session::from_bytes(&req.session).map_err(|e| anyhow!("ble:{e}"))?;
    let r = camstead_reolink_ble::parse_reply(&session, &req.reply).map_err(|e| anyhow!("ble:{e}"))?;
    Ok(BleReply {
        ok: r.ok(),
        code: r.code,
        result: r.result,
    })
}

/// # Safety
/// `request` is a NUL-terminated UTF-8 JSON `{session:[u8], reply:[u8]}`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn camstead_reolink_ble_reply(request: *const c_char) -> *mut c_char {
    answer(std::panic::catch_unwind(|| {
        if request.is_null() {
            return Err(anyhow!("no request"));
        }
        // SAFETY: the caller passes a valid NUL-terminated string.
        reolink_ble_reply(unsafe { CStr::from_ptr(request) }.to_str()?)
    }))
}

/// # Safety
/// `s` came from this library and is freed once.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn camstead_hub_free(s: *mut c_char) {
    if !s.is_null() {
        // SAFETY: made by CString::into_raw above.
        drop(unsafe { CString::from_raw(s) });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// One hub per process: tests that start it take turns.
    static SERIAL: Mutex<()> = Mutex::new(());

    fn call(f: impl FnOnce() -> *mut c_char) -> serde_json::Value {
        let p = f();
        // SAFETY: a string from this library, freed right after.
        let v = serde_json::from_str(unsafe { CStr::from_ptr(p) }.to_str().unwrap()).unwrap();
        unsafe { camstead_hub_free(p) };
        v
    }

    /// A new Reolink camera's Wi-Fi QR, with no hub running
    /// (`contracts/fixtures/setup/reolink_wifi_qr.json`, also checked from
    /// Dart): the sticker's scanned UID gives the code; refusals carry a
    /// stable code.
    #[test]
    fn reolink_wifi_qr_with_no_hub() {
        let fixture: serde_json::Value =
            serde_json::from_str(include_str!("../../../../contracts/fixtures/setup/reolink_wifi_qr.json")).unwrap();
        let ask = |req: &serde_json::Value| {
            let raw = CString::new(req.to_string()).unwrap();
            call(|| unsafe { camstead_reolink_wifi_qr(raw.as_ptr()) })
        };
        let a = ask(&fixture["request"]);
        assert_eq!(a["ok"], true, "{a}");
        assert_eq!(a["value"]["code"], fixture["answer"]["code"]);
        let bytes: Vec<u8> = serde_json::from_value(a["value"]["bytes"].clone()).unwrap();
        assert_eq!(hex::encode(&bytes), fixture["answer"]["bytesHex"].as_str().unwrap());
        assert!(bytes.contains(&0xE9), "é is the one Latin-1 byte 0xE9");

        for case in fixture["refusals"].as_array().unwrap() {
            let a = ask(&case["request"]);
            assert_eq!(a["ok"], false, "{case}");
            assert_eq!(a["error"], case["error"], "{case}");
        }
    }

    /// The Reolink BLE FFI: name, hello and a provision round (the crypto
    /// itself is proven by camstead-reolink-ble's vector tests).
    #[test]
    fn reolink_ble_ffi() {
        let ask = |f: unsafe extern "C" fn(*const c_char) -> *mut c_char, req: &str| {
            let raw = CString::new(req).unwrap();
            call(|| unsafe { f(raw.as_ptr()) })
        };
        // The advertised name from the UID vector.
        let a = ask(camstead_reolink_ble_name, r#"{"uid":"9527000NBAKA1H1U"}"#);
        assert_eq!(a["value"]["name"], "Reolink_t1olgEqnUTlNCi6c");

        // Hello is the fixed version + MTU bytes.
        let a = ask(camstead_reolink_ble_hello, r#"{"mtu":512}"#);
        let bytes: Vec<u8> = serde_json::from_value(a["value"]["bytes"].clone()).unwrap();
        assert_eq!(hex::encode(&bytes), "18000000010000000400000001000000060000000400000000020000");

        // Provision needs the camera's hello (random1 + its public key); build
        // one from the crate's vector camera key.
        let mut server_hello = Vec::new();
        let tlv = |ty: u32, v: &[u8]| {
            let mut t = ty.to_le_bytes().to_vec();
            t.extend_from_slice(&(v.len() as u32).to_le_bytes());
            t.extend_from_slice(v);
            t
        };
        server_hello.extend_from_slice(&tlv(2, &[7u8; 64])); // random1
        let camera_pub = hex::decode(
            "04d65a93977caa3d1b081852ff57a79e465f1660577304baead505dd3a48589cf\
             350185e895372df6221ea3a137557e473fddb6755f05bd507c3c533fce9c91285",
        )
        .unwrap();
        server_hello.extend_from_slice(&tlv(3, &camera_pub));
        let req = serde_json::json!({
            "serverHello": server_hello, "ssid": "Net", "password": "pw", "country": "US"
        });
        let a = ask(camstead_reolink_ble_provision, &req.to_string());
        assert_eq!(a["ok"], true, "{a}");
        let auth: Vec<u8> = serde_json::from_value(a["value"]["clientAuth"].clone()).unwrap();
        let wifi: Vec<u8> = serde_json::from_value(a["value"]["wifiCommand"].clone()).unwrap();
        assert!(!auth.is_empty() && !wifi.is_empty());

        // The camera's answer, sealed with the session provision handed back:
        // joined, then a refusal.
        let session: Vec<u8> = serde_json::from_value(a["value"]["session"].clone()).unwrap();
        assert_eq!(session.len(), 32);
        let s = camstead_reolink_ble::Session::from_bytes(&session).unwrap();
        for (json, ok) in [
            (r#"{"data":{"code":0,"result":0},"id":1,"rep":4}"#, true),
            (r#"{"data":{"code":0,"result":-1},"id":1,"rep":4}"#, false),
        ] {
            let reply = camstead_reolink_ble::seal_config(&s, json.as_bytes());
            let req = serde_json::json!({ "session": session, "reply": reply });
            let a = ask(camstead_reolink_ble_reply, &req.to_string());
            assert_eq!(a["ok"], true, "{a}");
            assert_eq!(a["value"]["ok"], ok, "{a}");
        }

        // A truncated hello is refused with a ble: error.
        let bad = serde_json::json!({ "serverHello": [1, 2, 3], "ssid": "Net", "country": "US" });
        let a = ask(camstead_reolink_ble_provision, &bad.to_string());
        assert_eq!(a["ok"], false);
        assert!(a["error"].as_str().unwrap().starts_with("ble:"), "{a}");
    }

    /// Start, answer over HTTPS on 127.0.0.1, pair link, stop, start again
    /// with the same identity.
    #[test]
    fn starts_answers_and_stops() {
        let _lock = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
        let dir = std::env::temp_dir().join(format!("camstead-embed-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let cfg = CString::new(format!(r#"{{"dataDir":{:?},"apiPort":0}}"#, dir.to_str().unwrap())).unwrap();

        let a = call(|| unsafe { camstead_hub_start(cfg.as_ptr()) });
        assert_eq!(a["ok"], true, "{a}");
        let first: Started = serde_json::from_value(a["value"].clone()).unwrap();
        assert!(first.address.starts_with("127.0.0.1:"));
        assert_eq!(first.devices, 0);

        // A second start answers for the running hub.
        let again = call(|| unsafe { camstead_hub_start(cfg.as_ptr()) });
        assert_eq!(again["value"]["address"], first.address.as_str());

        let link = call(|| camstead_hub_pair_link());
        let link = link["value"].as_str().unwrap().to_string();
        assert!(link.starts_with("camstead://pair?v=1&h="), "{link}");
        assert!(link.contains(&format!("a={}", first.address)), "{link}");
        assert!(!link.contains("&r="), "no helper on a phone hub");

        let none_removed = call(|| camstead_hub_unpair_all());
        assert_eq!(none_removed["value"], 0);
        assert_eq!(call(|| camstead_hub_export_cameras())["value"], serde_json::json!([]));
        // The phone's network changed: no camera to try again.
        let changed = call(|| camstead_hub_network_changed());
        assert_eq!(
            (changed["ok"].clone(), changed["value"].clone()),
            (true.into(), 0.into()),
            "{changed}"
        );

        let rt = tokio::runtime::Runtime::new().unwrap();
        let hub: serde_json::Value = rt.block_on(async {
            let client = reqwest::Client::builder().danger_accept_invalid_certs(true).build().unwrap();
            client
                .get(format!("https://{}/v1/hub", first.address))
                .send()
                .await
                .unwrap()
                .json()
                .await
                .unwrap()
        });
        assert_eq!(hub["id"], first.hub_id.as_str());

        camstead_hub_stop();
        let refused = rt.block_on(async {
            reqwest::Client::builder()
                .danger_accept_invalid_certs(true)
                .build()
                .unwrap()
                .get(format!("https://{}/v1/hub", first.address))
                .send()
                .await
        });
        assert!(refused.is_err(), "stopped");
        let none = call(|| camstead_hub_pair_link());
        assert_eq!(none["ok"], false);
        assert_eq!(call(|| camstead_hub_network_changed())["ok"], false, "not running");

        // The same identity after a restart (the app's pairing stays good).
        let b = call(|| unsafe { camstead_hub_start(cfg.as_ptr()) });
        assert_eq!(b["value"]["hubId"], first.hub_id.as_str());
        assert_eq!(b["value"]["fingerprint"], first.fingerprint.as_str());
        camstead_hub_stop();
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// What "Move to a hub" sends: the camera as an add request, its
    /// password and RTSP URLs included.
    #[test]
    fn exports_cameras_as_add_requests() {
        let dir = std::env::temp_dir().join(format!("camstead-embed-export-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        {
            let store = camstead_store::Store::open(&dir.join("hub.db")).unwrap();
            store
                .insert_camera(&camstead_store::CameraRecord {
                    id: "c1".into(),
                    name: "Garden".into(),
                    brand: "rtsp".into(),
                    host: String::new(),
                    username: "qa".into(),
                    password: "test-pattern".into(),
                    https_port: 0,
                    rtsp_port: 554,
                    info_json: serde_json::json!({
                        "model": null, "firmware": null, "serial": null,
                        "capabilities": camstead_core::api::Capabilities::default(),
                        "streams": [],
                        "extra": { "mainUrl": "rtsp://10.0.0.5:8554/garden", "subUrl": null },
                    })
                    .to_string(),
                    created_at: "2026-10-11T12:00:00Z".parse().unwrap(),
                    password_lost: false,
                    cloud_password: None,
                })
                .unwrap();
        }
        // This test shares the process-wide hub slot with the others.
        let _lock = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
        stop();
        start(Config {
            data_dir: dir.clone(),
            api_port: 0,
            udp_port: 0,
            home: false,
            cloud_url: None,
            secret_key: None,
        })
        .unwrap();
        let cams = export_cameras().unwrap();
        // Nothing answers at 10.0.0.5: a network change tries it again.
        let down = network_changed().unwrap();
        stop();
        let _ = std::fs::remove_dir_all(&dir);
        assert_eq!(down, 1);
        assert_eq!(cams.len(), 1);
        let c = &cams[0];
        assert_eq!(
            (c.name.as_deref(), c.brand.as_deref(), c.password.as_str()),
            (Some("Garden"), Some("rtsp"), "test-pattern")
        );
        assert_eq!(c.main_url.as_deref(), Some("rtsp://10.0.0.5:8554/garden"));
        assert_eq!(c.sub_url, None);
    }

    /// Which of `needles` the hub's database files hold anywhere.
    fn in_database(dir: &std::path::Path, needles: &[&str]) -> Vec<String> {
        let mut bytes = Vec::new();
        for f in ["hub.db", "hub.db-wal", "hub.db-shm"] {
            if let Ok(b) = std::fs::read(dir.join(f)) {
                bytes.extend_from_slice(&b);
            }
        }
        needles
            .iter()
            .filter(|n| bytes.windows(n.len()).any(|w| w == n.as_bytes()))
            .map(|n| n.to_string())
            .collect()
    }

    /// The cameras as the running hub lists them.
    fn listed() -> Vec<camstead_core::api::Camera> {
        HUB.lock().unwrap().as_ref().unwrap().state.cameras.list()
    }

    /// Phone only with the phone's key (ADR 0044), through the C interface
    /// as the app calls it: a camera added before keys (its password plain,
    /// a hub the Android service started without one) is sealed when the
    /// app starts it with its key, and the password is never in the
    /// database's files again; the same key opens it, and "Move to a hub"
    /// still gets the password. A lost key leaves the camera waiting for its
    /// password, an error-free start; no key at all is refused.
    #[test]
    fn camera_passwords_are_sealed_with_the_phones_key() {
        use base64::Engine;
        let _lock = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
        stop();
        let dir = std::env::temp_dir().join(format!("camstead-embed-sealed-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        const PASSWORD: &str = "embed-garden-Vt8Qm3Lx";
        camstead_store::Store::open(&dir.join("hub.db"))
            .unwrap()
            .insert_camera(&camstead_store::CameraRecord {
                id: "c1".into(),
                name: "Garden".into(),
                brand: "rtsp".into(),
                host: String::new(),
                username: "qa".into(),
                password: PASSWORD.into(),
                https_port: 0,
                rtsp_port: 554,
                info_json: serde_json::json!({
                    "model": null, "firmware": null, "serial": null,
                    "capabilities": camstead_core::api::Capabilities::default(),
                    "streams": [],
                    "extra": { "mainUrl": "rtsp://127.0.0.1:9/garden", "subUrl": null },
                })
                .to_string(),
                created_at: "2026-10-17T12:00:00Z".parse().unwrap(),
                password_lost: false,
                cloud_password: None,
            })
            .unwrap();
        let config = |key: Option<[u8; 32]>| {
            let mut c = serde_json::json!({ "dataDir": dir.to_str().unwrap(), "apiPort": 0 });
            if let Some(k) = key {
                c["secretKey"] = base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(k).into();
            }
            CString::new(c.to_string()).unwrap()
        };
        let start_with = |key: Option<[u8; 32]>| {
            let cfg = config(key);
            call(|| unsafe { camstead_hub_start(cfg.as_ptr()) })
        };
        let key = [7u8; 32];

        // The service at boot, before the app made a key: plain, as before.
        let plain = start_with(None);
        assert_eq!(
            (plain["ok"].clone(), plain["value"]["sealed"].clone()),
            (true.into(), false.into()),
            "{plain}"
        );
        // The app with its key: the hub starts again, sealed.
        let sealed = start_with(Some(key));
        assert_eq!(sealed["value"]["sealed"], true, "{sealed}");
        assert_eq!(sealed["value"]["hubId"], plain["value"]["hubId"], "the same hub");
        assert_eq!(start_with(Some(key))["value"]["sealed"], true, "the same key answers for it");
        assert_eq!(export_cameras().unwrap()[0].password, PASSWORD);
        stop();
        assert_eq!(in_database(&dir, &[PASSWORD]), Vec::<String>::new(), "nothing plain in the files");

        // The same key after a restart.
        assert_eq!(start_with(Some(key))["value"]["sealed"], true);
        assert_eq!(export_cameras().unwrap()[0].password, PASSWORD);
        assert!(!listed()[0].needs_password);
        stop();

        // A key that isn't the one (a phone restored without its Keychain
        // item): it starts, and the camera waits for its password.
        let other = start_with(Some([9u8; 32]));
        assert_eq!(other["ok"], true, "{other}");
        let cam = listed().remove(0);
        assert!(cam.needs_password);
        assert_eq!(cam.status, camstead_core::api::CameraStatus::AuthFailed);
        assert_eq!(export_cameras().unwrap()[0].password, "");
        stop();

        // No key for a sealed database: an error, never a crash, and
        // nothing changed.
        let refused = start_with(None);
        assert_eq!(refused["ok"], false);
        assert!(refused["error"].as_str().unwrap().contains("sealed"), "{refused}");
        assert_eq!(start_with(Some([9u8; 32]))["value"]["sealed"], true);
        assert!(listed()[0].needs_password, "still waiting, not lost again");
        stop();
        assert_eq!(in_database(&dir, &[PASSWORD]), Vec::<String>::new());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The key never shows in what's printed.
    #[test]
    fn the_config_never_prints_its_key() {
        let raw = r#"{"dataDir":"/x","apiPort":0,"secretKey":"BwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwc"}"#;
        let cfg: Config = serde_json::from_str(raw).unwrap();
        assert!(cfg.secret_key.is_some());
        let printed = format!("{cfg:?}");
        assert!(printed.contains("<redacted>"), "{printed}");
        assert!(!printed.contains("BwcHBw"), "{printed}");
        assert!(serde_json::from_str::<Config>(r#"{"dataDir":"/x","apiPort":0,"secretKey":"short"}"#).is_err());
    }

    /// "Make this the hub": the same hub (identity, pairing) restarts on the
    /// home network with its helper in pairing links, and back again.
    #[test]
    fn home_mode_is_the_same_hub_on_the_home_network() {
        let _lock = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
        stop();
        let dir = std::env::temp_dir().join(format!("camstead-embed-home-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let cfg = |home: bool| Config {
            data_dir: dir.clone(),
            api_port: 0,
            udp_port: 0,
            home,
            // A closed port: the hub tries its helper in the background.
            cloud_url: Some("http://127.0.0.1:9".into()),
            secret_key: None,
        };
        let phone = start(cfg(false)).unwrap();
        assert!(!phone.home);
        assert!(phone.lan.is_empty());

        let home = start(cfg(true)).unwrap();
        assert!(home.home, "a different mode restarts the hub");
        assert_eq!(
            (home.hub_id.as_str(), home.fingerprint.as_str()),
            (phone.hub_id.as_str(), phone.fingerprint.as_str())
        );
        assert!(home.address.starts_with("127.0.0.1:"), "this phone still pairs over loopback");
        assert!(!pair_link().unwrap().contains("&r="), "no helper until the owner chooses");
        // The app chooses Camstead cloud for its owner, as for any hub.
        {
            let slot = HUB.lock().unwrap();
            let r = slot.as_ref().unwrap();
            r.state
                .cloud
                .set(&camstead_core::api::CloudRequest {
                    mode: camstead_core::api::CloudMode::Camstead,
                    url: None,
                })
                .unwrap();
        }
        let link = pair_link().unwrap();
        assert!(link.contains("&r=http%3A%2F%2F127.0.0.1%3A9"), "the helper is in the link: {link}");
        assert!(
            !link.contains(&format!("a={}", home.address)),
            "other phones get home addresses: {link}"
        );

        // Every address it gives other phones answers (when this machine has
        // a home network), and so does loopback.
        let rt = tokio::runtime::Runtime::new().unwrap();
        let client = reqwest::Client::builder().danger_accept_invalid_certs(true).build().unwrap();
        for address in home.lan.iter().chain([&home.address]) {
            let hub: serde_json::Value = rt.block_on(async {
                client
                    .get(format!("https://{address}/v1/hub"))
                    .send()
                    .await
                    .unwrap()
                    .json()
                    .await
                    .unwrap()
            });
            assert_eq!(hub["id"], home.hub_id.as_str(), "{address}");
        }

        let back = start(cfg(false)).unwrap();
        assert!(!back.home);
        assert_eq!(back.hub_id, home.hub_id);
        assert!(!pair_link().unwrap().contains("&r="));
        stop();
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The service's start only counts when nothing started a hub before in
    /// the process: after the app stopped (or erased) it, a late one from
    /// the service changes nothing.
    #[test]
    fn the_service_starts_the_hub_only_first() {
        let _lock = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
        stop();
        let dir = std::env::temp_dir().join(format!("camstead-embed-service-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let cfg = || Config {
            data_dir: dir.clone(),
            api_port: 0,
            udp_port: 0,
            home: false,
            cloud_url: None,
            secret_key: None,
        };
        // At boot: the service is first.
        let fresh = AtomicBool::new(false);
        let first = start_unless(&fresh, cfg()).unwrap().expect("started");
        // The app then stops (erases) it; the service's late start is ignored.
        stop();
        assert_eq!(start_unless(&fresh, cfg()).unwrap(), None);
        assert!(pair_link().is_err(), "still stopped");
        // The app starts it as usual, whatever the service did.
        assert_eq!(start(cfg()).unwrap().hub_id, first.hub_id);
        stop();
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn jni_answers_are_ascii_json() {
        let json = serde_json::json!({"name": "Café 🏠", "n": 1}).to_string();
        let ascii = ascii_json(&json);
        assert!(ascii.is_ascii(), "{ascii}");
        assert!(ascii.contains(r"\ud83c\udfe0"), "{ascii}");
        assert_eq!(
            serde_json::from_str::<serde_json::Value>(&ascii).unwrap(),
            serde_json::from_str::<serde_json::Value>(&json).unwrap()
        );
    }

    /// One hub per machine (ADR 0109): the app's hub doesn't start on a
    /// folder another hub holds, nor while another hub answers on its port;
    /// it lets go of its folder when it stops.
    #[test]
    fn refuses_a_second_hub_on_the_folder_or_the_port() {
        let _lock = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
        let dir = std::env::temp_dir().join(format!("camstead-embed-one-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let cfg = |port: u16| Config {
            data_dir: dir.clone(),
            api_port: port,
            udp_port: 0,
            home: false,
            cloud_url: None,
            secret_key: None,
        };

        let other = camstead_hub::instance::HubLock::acquire(&dir).unwrap();
        let e = start(cfg(0)).expect_err("the folder is held");
        assert!(format!("{e:#}").contains("another Camstead hub is using"), "{e:#}");
        drop(other);

        let standalone = std::net::TcpListener::bind("0.0.0.0:0").unwrap();
        let port = standalone.local_addr().unwrap().port();
        let e = start(cfg(port)).expect_err("another hub answers on the port");
        assert!(format!("{e:#}").contains(&format!("answers on port {port}")), "{e:#}");
        drop(standalone);

        start(cfg(0)).expect("starts once both are free");
        // While it runs, its folder is its own.
        assert!(camstead_hub::instance::HubLock::acquire(&dir).is_err());
        stop();
        drop(camstead_hub::instance::HubLock::acquire(&dir).expect("let go when it stopped"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn bad_config_is_an_error_not_a_crash() {
        let bad = CString::new("{nope").unwrap();
        let a = call(|| unsafe { camstead_hub_start(bad.as_ptr()) });
        assert_eq!(a["ok"], false);
        assert!(a["error"].as_str().unwrap().len() > 3);
        let a = call(|| unsafe { camstead_hub_start(std::ptr::null()) });
        assert_eq!(a["ok"], false);
    }
}
