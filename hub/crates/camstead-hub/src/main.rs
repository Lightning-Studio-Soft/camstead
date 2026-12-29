//! `camstead-hub`: the home hub. See `contracts/hub-api.md` for its API.

use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use anyhow::{Context, Result, bail};
use axum_server::tls_rustls::RustlsConfig;
use camstead_core::clock::{Clock, SystemClock};
use camstead_core::driver::DriverFactory;
use camstead_extdriver::{DriverCommand, ExtFactory};
use camstead_hub::cloud::{Cloud, Locked};
use camstead_hub::identity::Identity;
use camstead_hub::net::Interfaces;
use camstead_hub::push::AwayAlerts;
use camstead_hub::reach::{Reach, ReachConfig, Turn};
use camstead_hub::{HubOptions, api, dev, net, pairing, state};
use camstead_store::Store;
use clap::{Parser, Subcommand};
use tracing::{error, info, warn};

#[derive(Parser)]
#[command(name = "camstead-hub", version, about = "Camstead home hub")]
struct Cli {
    /// Where the hub keeps its database, keys and snapshots.
    #[arg(long, env = "CAMSTEAD_DATA_DIR", default_value_os_t = default_data_dir())]
    data_dir: PathBuf,
    /// HTTPS port for the app API.
    #[arg(long, env = "CAMSTEAD_PORT", default_value_t = 8443)]
    port: u16,
    /// UDP port for WebRTC video.
    #[arg(long, env = "CAMSTEAD_UDP_PORT", default_value_t = 8555)]
    udp_port: u16,
    /// Serve a developer test page on this loopback address (e.g. 127.0.0.1:8181).
    #[arg(long)]
    dev_http: Option<SocketAddr>,
    /// Force the helper (rendezvous + push relay) for remote access and push,
    /// instead of the owner's choice in the app: your own (cloud/selfhost), or
    /// http://127.0.0.1:8787 for one on this machine.
    #[arg(long, env = "CAMSTEAD_CLOUD_URL")]
    cloud_url: Option<String>,
    /// Home network and VPN only, whatever the owner chooses in the app.
    #[arg(long, env = "CAMSTEAD_NO_CLOUD", conflicts_with = "cloud_url")]
    no_cloud: bool,
    /// Run as the hub inside the app in Phone only: home only, but linked to
    /// the account; cameras with a plan upload themselves (QA, ADR 0034).
    #[arg(long, env = "CAMSTEAD_THIS_PHONE", conflicts_with_all = ["cloud_url", "no_cloud"], hide = true)]
    this_phone: bool,
    /// What "Camstead cloud" points to (staging and tests).
    #[arg(long, env = "CAMSTEAD_HOSTED_CLOUD_URL", default_value = camstead_hub::cloud::CAMSTEAD_CLOUD_URL, hide = true)]
    hosted_cloud_url: String,
    /// Extra addresses phones try away from home, comma separated `host[:port]`
    /// (a Tailscale MagicDNS name, a WireGuard IP). Tailscale, WireGuard and
    /// ZeroTier interfaces are found on their own.
    #[arg(long, env = "CAMSTEAD_ADVERTISE", value_delimiter = ',')]
    advertise: Vec<String>,
    /// TURN servers for phones away from home, comma separated
    /// (`host:port` or `turn:`/`turns:` URLs; coturn with `use-auth-secret`).
    #[arg(long, env = "CAMSTEAD_TURN", value_delimiter = ',')]
    turn: Vec<String>,
    /// The TURN server's `static-auth-secret`.
    #[arg(long, env = "CAMSTEAD_TURN_SECRET", hide_env_values = true)]
    turn_secret: Option<String>,
    /// STUN servers for remote access, comma separated.
    #[arg(
        long,
        env = "CAMSTEAD_STUN",
        value_delimiter = ',',
        default_value = camstead_hub::reach::DEFAULT_STUN
    )]
    stun: Vec<String>,
    /// Seconds before the relay status is asked again for the video rule
    /// (ADR 0015; QA shortens it).
    #[arg(long, env = "CAMSTEAD_RELAY_STATUS_SECS", default_value_t = camstead_hub::relay::DEFAULT_STATUS_TTL.as_secs(), hide = true)]
    relay_status_secs: u64,
    /// An external camera driver to run (repeat for more; comma separated in
    /// the environment): an executable that speaks the driver protocol
    /// (contracts/driver-protocol.md). Its brand comes after the built-in ones.
    #[arg(long = "driver", env = "CAMSTEAD_DRIVERS", value_delimiter = ',')]
    drivers: Vec<PathBuf>,
    /// Publish cameras, detections, event pictures and Home/Away to an MQTT
    /// broker with Home Assistant discovery, and take commands from it:
    /// `mqtt://[user:pass@]host[:port]`, `mqtts://` for TLS. Anyone who can
    /// publish on the broker can change Home/Away, privacy mode and
    /// floodlights, and sound sirens.
    #[arg(long, env = "CAMSTEAD_MQTT_URL", hide_env_values = true)]
    mqtt_url: Option<String>,
    /// The broker's password, instead of the one in --mqtt-url.
    #[arg(long, env = "CAMSTEAD_MQTT_PASSWORD", hide_env_values = true)]
    mqtt_password: Option<String>,
    /// Prefix of the bridge's state and command topics [default: camstead].
    #[arg(long, env = "CAMSTEAD_MQTT_PREFIX")]
    mqtt_prefix: Option<String>,
    /// Home Assistant's MQTT discovery prefix [default: homeassistant].
    #[arg(long, env = "CAMSTEAD_MQTT_DISCOVERY_PREFIX")]
    mqtt_discovery_prefix: Option<String>,
    /// Address ranges that count as the home network for rejoining by signing
    /// in to a Camstead account, besides the networks the hub is on itself
    /// (comma separated CIDRs, e.g. a second network at home).
    #[arg(long = "home-network", env = "CAMSTEAD_HOME_NETWORKS", value_delimiter = ',')]
    home_networks: Vec<String>,
    #[command(subcommand)]
    cmd: Option<Cmd>,
}

#[derive(Subcommand)]
enum Cmd {
    /// Run the hub (default).
    Run,
    /// Print a new pairing link and QR code (valid 10 minutes). Once the hub
    /// has an owner, a phone that scans it asks the owner or an admin to
    /// let it in.
    Pair {
        /// The phone that scans it becomes the owner (the old owner an
        /// admin): to get back in without the owner's phone.
        #[arg(long)]
        owner: bool,
    },
    /// Print the hub's id, addresses and certificate fingerprint.
    Info,
    /// List paired devices.
    Devices,
    /// Remove a paired device by id, or all of them with `--all` (the next phone to pair becomes owner).
    Unpair {
        id: Option<String>,
        #[arg(long)]
        all: bool,
    },
}

/// `.data` in the current folder on Linux (the Docker image and the add-on
/// set their own); the user's application data on macOS
/// (`~/Library/Application Support/Camstead`) and Windows
/// (`%LOCALAPPDATA%\Camstead`), where a hub is started from anywhere.
fn default_data_dir() -> PathBuf {
    let home = |var: &str, below: &[&str]| -> Option<PathBuf> {
        let mut dir = PathBuf::from(std::env::var_os(var).filter(|v| !v.is_empty())?);
        dir.extend(below);
        Some(dir)
    };
    let found = if cfg!(target_os = "macos") {
        home("HOME", &["Library", "Application Support", "Camstead"])
    } else if cfg!(windows) {
        home("LOCALAPPDATA", &["Camstead"])
    } else {
        None
    };
    found.unwrap_or_else(|| PathBuf::from(".data"))
}

/// The runtime, then a restart once it has stopped: every socket and
/// database handle is closed by then, so the new hub can take them.
fn main() -> Result<()> {
    let runtime = tokio::runtime::Runtime::new()?;
    let restart = runtime.block_on(hub())?;
    runtime.shutdown_timeout(Duration::from_secs(5));
    if restart {
        return Err(restart_hub());
    }
    Ok(())
}

/// Runs the command; true when a restored backup asks for a restart.
async fn hub() -> Result<bool> {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env().unwrap_or_else(|_| "info,str0m=warn,retina=warn,dimpl=warn".into()),
        )
        .compact()
        .init();
    let _ = rustls::crypto::aws_lc_rs::default_provider().install_default();

    let mut cli = Cli::parse();
    std::fs::create_dir_all(&cli.data_dir).with_context(|| format!("creating {}", cli.data_dir.display()))?;
    // Home Assistant add-on options (hub/config.yaml); flags and env win.
    let addon = camstead_hub::addon::options(&cli.data_dir);
    let list = |s: Option<String>| -> Vec<String> { s.map(|s| s.split(',').map(|a| a.trim().to_string()).collect()).unwrap_or_default() };
    if cli.cloud_url.is_none() {
        cli.cloud_url = addon.cloud_url;
    }
    if cli.advertise.is_empty() {
        cli.advertise = list(addon.advertise);
    }
    if cli.turn.is_empty() {
        cli.turn = list(addon.turn_url);
    }
    if cli.turn_secret.is_none() {
        cli.turn_secret = addon.turn_secret;
    }
    if cli.drivers.is_empty() {
        cli.drivers = list(addon.drivers).into_iter().map(PathBuf::from).collect();
    }
    cli.drivers.retain(|d| !d.as_os_str().is_empty());
    if cli.mqtt_url.is_none() {
        cli.mqtt_url = addon.mqtt_url;
    }
    if cli.mqtt_password.is_none() {
        cli.mqtt_password = addon.mqtt_password;
    }
    if cli.mqtt_prefix.is_none() {
        cli.mqtt_prefix = addon.mqtt_prefix;
    }
    if cli.mqtt_discovery_prefix.is_none() {
        cli.mqtt_discovery_prefix = addon.mqtt_discovery_prefix;
    }
    let mut advertise = Vec::new();
    for a in cli.advertise.iter().filter(|a| !a.trim().is_empty()) {
        match net::advertised(a, cli.port) {
            Some(a) => advertise.push(a),
            None => bail!("--advertise {a:?} isn't host[:port]"),
        }
    }
    cli.turn.retain(|t| !t.trim().is_empty());
    let turn = match (cli.turn.is_empty(), cli.turn_secret.clone().filter(|s| !s.is_empty())) {
        (true, _) => None,
        (false, Some(secret)) => Some(Turn {
            urls: cli.turn.clone(),
            secret,
        }),
        (false, None) => bail!("--turn needs --turn-secret (the TURN server's static-auth-secret)"),
    };
    let cfg = ReachConfig {
        api_port: cli.port,
        advertise,
        helper_url: cli.cloud_url.clone(),
        stun: cli.stun.clone(),
        turn,
    };
    let interfaces = net::interfaces();
    let reach = Reach::new(cfg.clone(), interfaces.clone());

    let done: Result<()> = match cli.cmd.take().unwrap_or(Cmd::Run) {
        Cmd::Pair { owner } => {
            let store = Arc::new(Store::open(&cli.data_dir.join("hub.db"))?);
            let identity = Identity::load_or_create(&cli.data_dir, &store)?;
            let helper = Cloud::new(Arc::clone(&store), locked(&cli), cli.hosted_cloud_url.clone()).effective();
            print_pairing(&store, &identity, &reach, helper.as_deref(), owner)
        }
        Cmd::Info => {
            let store = Store::open(&cli.data_dir.join("hub.db"))?;
            let identity = Identity::load_or_create(&cli.data_dir, &store)?;
            println!("hub id:       {}", identity.hub_id);
            println!("name:         {}", store.meta("hub_name")?.unwrap_or_else(|| "Home".into()));
            println!("home network: {}", reach.lan_addresses().join(", "));
            println!("vpn:          {}", reach.vpn_addresses().join(", "));
            let cloud = Cloud::new(
                Arc::new(Store::open(&cli.data_dir.join("hub.db"))?),
                locked(&cli),
                cli.hosted_cloud_url.clone(),
            )
            .settings();
            println!(
                "away access: {}{}{}",
                cloud.mode.as_str(),
                cloud.url.map(|u| format!(" ({u})")).unwrap_or_default(),
                if cloud.chosen { "" } else { ", not chosen yet" }
            );
            println!("cert sha256:  {}", identity.cert_fingerprint);
            println!("public key:   {}", identity.public_key);
            println!("paired:       {} device(s)", store.device_count()?);
            Ok(())
        }
        Cmd::Devices => {
            let store = Store::open(&cli.data_dir.join("hub.db"))?;
            for d in store.devices()? {
                println!("{}  {:<6}  {:<8}  {}", d.id, d.role.as_str(), d.platform.as_str(), d.name);
            }
            Ok(())
        }
        Cmd::Unpair { id, all } => {
            let store = Store::open(&cli.data_dir.join("hub.db"))?;
            let targets: Vec<String> = match (id, all) {
                (_, true) => store.devices()?.into_iter().map(|d| d.id).collect(),
                (Some(id), false) => vec![id],
                (None, false) => bail!("give a device id (see `devices`) or --all"),
            };
            for id in targets {
                if store.delete_device(&id)? {
                    println!("removed {id}");
                }
            }
            Ok(())
        }
        Cmd::Run => {
            let mqtt = mqtt_config(&cli)?;
            return run(cli, cfg, interfaces, mqtt).await;
        }
    };
    done.map(|()| false)
}

/// The MQTT bridge's settings, checked before anything starts. The error
/// never repeats the URL: it may hold the password.
fn mqtt_config(cli: &Cli) -> Result<Option<camstead_mqtt::Config>> {
    let Some(url) = cli.mqtt_url.as_deref().map(str::trim).filter(|u| !u.is_empty()) else {
        return Ok(None);
    };
    let config = camstead_mqtt::Config::parse(url, cli.mqtt_prefix.as_deref(), cli.mqtt_discovery_prefix.as_deref())
        .map_err(|e| anyhow::anyhow!("--mqtt-url: {e}"))?;
    Ok(Some(config.with_password(cli.mqtt_password.clone())))
}

/// The owner's away-access lock from the command line (`--no-cloud`, `--cloud-url`).
fn locked(cli: &Cli) -> Option<Locked> {
    match (cli.no_cloud, &cli.cloud_url) {
        (true, _) => Some(Locked::Off),
        _ if cli.this_phone => Some(Locked::Home),
        (false, Some(u)) => Some(Locked::Url(u.clone())),
        (false, None) => None,
    }
}

/// `owner`: shell access counts as owner (ADR 0107), so the phone that
/// scans this link becomes the owner even when the hub has one.
fn print_pairing(store: &Store, identity: &Identity, reach: &Reach, helper: Option<&str>, owner: bool) -> Result<()> {
    let (lan, vpn) = (reach.lan_addresses(), reach.vpn_addresses());
    if lan.is_empty() && vpn.is_empty() {
        bail!("no network address found; is the network up?");
    }
    let code = pairing::random_secret();
    let expires = pairing::expires_at(SystemClock.now());
    let grant = camstead_store::CodeGrant {
        role: owner.then_some(camstead_core::api::Role::Owner),
        ..Default::default()
    };
    store.insert_invite(&pairing::hash_secret(&code), None, &expires, &grant)?;
    let name = store.meta("hub_name")?.unwrap_or_else(|| "Home".into());
    let uri = pairing::PairLink {
        hub_id: &identity.hub_id,
        hub_name: &name,
        lan: &lan,
        vpn: &vpn,
        fingerprint: &identity.cert_fingerprint,
        code: &code,
        public_key: &identity.public_key,
        helper,
    }
    .uri();
    if owner {
        println!("\nScan with the Camstead app to pair as the owner (valid 10 minutes):\n");
    } else if store.device_count()? > 0 {
        println!("\nScan with the Camstead app to ask the owner to let you in (valid 10 minutes):\n");
    } else {
        println!("\nScan with the Camstead app to pair (valid 10 minutes):\n");
    }
    println!("{}", pairing::terminal_qr(&uri, qr_colour()));
    println!("{uri}\n");
    Ok(())
}

/// Whether the pairing QR is drawn black on white with colour codes (see
/// `pairing::terminal_qr`): not with NO_COLOR set (no-color.org), and on
/// Windows only in a console that takes them (Windows 10's console once
/// asked; not a file or pipe).
fn qr_colour() -> bool {
    if std::env::var_os("NO_COLOR").is_some_and(|v| !v.is_empty()) {
        return false;
    }
    #[cfg(windows)]
    {
        use windows_sys::Win32::System::Console::{
            ENABLE_VIRTUAL_TERMINAL_PROCESSING, GetConsoleMode, GetStdHandle, STD_OUTPUT_HANDLE, SetConsoleMode,
        };
        // SAFETY: the process's own standard output handle, and a mode read back from it.
        unsafe {
            let out = GetStdHandle(STD_OUTPUT_HANDLE);
            let mut mode = 0;
            if GetConsoleMode(out, &mut mode) == 0 {
                return false;
            }
            mode & ENABLE_VIRTUAL_TERMINAL_PROCESSING != 0 || SetConsoleMode(out, mode | ENABLE_VIRTUAL_TERMINAL_PROCESSING) != 0
        }
    }
    #[cfg(not(windows))]
    true
}

/// The brands' own drivers (Reolink, Hikvision, Dahua, Xiongmai, UniFi, Xiaomi, eufy), then each external
/// driver that starts, then the generic ONVIF and RTSP drivers: the first
/// to recognise a camera gets it, and a driver someone installed for their
/// brand knows it better than ONVIF does. An external driver that doesn't
/// start is left out (its cameras stay stored and come back once it
/// starts); the hub runs on for the others. Tapo's (ADR 0059) sits after
/// ONVIF: it needs the owner's TP-Link password, which only its catalog
/// entries ask for, so an address added without a brand stays ONVIF's.
async fn drivers(paths: &[PathBuf]) -> (Vec<Arc<dyn DriverFactory>>, Vec<Arc<ExtFactory>>) {
    let generic: Vec<Arc<dyn DriverFactory>> = vec![
        Arc::new(camstead_onvif::OnvifFactory::new()),
        Arc::new(tapo_factory()),
        Arc::new(camstead_rtsp::RtspFactory),
    ];
    let mut all: Vec<Arc<dyn DriverFactory>> = vec![
        Arc::new(camstead_reolink::ReolinkFactory::new()),
        // Before ONVIF: Hikvision's ISAPI (ADR 0053) and a Dahua's CGI (ADR
        // 0054) give events, presets, light and talk their ONVIF doesn't;
        // Xiongmai's DVRIP (ADR 0057) alarms, presets and the codec.
        Arc::new(camstead_hikvision::HikvisionFactory::new()),
        Arc::new(camstead_dahua::DahuaFactory::new()),
        Arc::new(camstead_dvrip::DvripFactory::new()),
        // A UniFi Protect console's cameras (ADR 0056): added by brand (the
        // catalog's UniFi entry), never by probing an address.
        Arc::new(camstead_unifi::UnifiFactory::new()),
        // Bridges (ADR 0074): servers of the owner's that already hold
        // cameras, added by brand, never by probing an address: Home
        // Assistant (ADR 0075).
        Arc::new(camstead_homeassistant::HaFactory::default()),
        // A Synology's Surveillance Station (ADR 0076).
        Arc::new(camstead_synology::SynologyFactory::default()),
        // Frigate (ADR 0077).
        Arc::new(camstead_frigate::FrigateFactory::default()),
        // Blue Iris (ADR 0078).
        Arc::new(camstead_blueiris::BlueIrisFactory::default()),
        // Flussonic Media Server (ADR 0092): its streams over MSE-LD.
        Arc::new(camstead_flussonic::FlussonicFactory::default()),
        // Milestone XProtect (ADR 0098): its cameras over the API
        // Gateway's WebRTC, a basic or Windows user; never probed.
        Arc::new(camstead_xprotect::XprotectFactory::default()),
        // TP-Link Kasa cameras on the LAN (ADR 0079): by brand, with the
        // TP-Link login; never probed.
        Arc::new(camstead_kasa::KasaFactory::default()),
        // DoorBird door stations on the LAN (ADR 0080): by brand, with a
        // DoorBird user; never probed, never the door.
        Arc::new(camstead_doorbird::DoorbirdFactory::default()),
        // ESeeCloud and dvr163 recorders and cameras over their bubble
        // stream (ADR 0081): by brand, with the device login; never probed.
        Arc::new(camstead_bubble::BubbleFactory::default()),
        // GoPro cameras on the hub's USB or their own Wi-Fi (ADR 0091): by
        // brand, no login; found on USB by discovery, never probed.
        Arc::new(camstead_gopro::GoproFactory::default()),
        // Creality K2 printers' cameras over their WebRTC on the LAN (ADR
        // 0093): by brand, no login; never probed.
        Arc::new(camstead_creality::CrealityFactory::default()),
        // Ring's cameras and doorbells through Ring's cloud (ADR 0061):
        // signed in by brand, never probed; no video until the owner says.
        Arc::new(camstead_ring::RingFactory::default()),
        // Google Nest through Google's SDM API (ADR 0064): the owner's own
        // project and consent, by brand, never probed; no video until the
        // owner says.
        Arc::new(camstead_nest::NestFactory::default()),
        // Arlo's cameras and doorbells through Arlo's cloud (ADR 0065):
        // signed in by brand, never probed; no video until the owner says.
        Arc::new(camstead_arlo::ArloFactory::default()),
        // Blink's cameras, Minis and doorbells through Blink's cloud (ADR
        // 0066): the same.
        Arc::new(camstead_blink::BlinkFactory::default()),
        // Tuya and Smart Life cameras through Tuya's cloud (ADR 0067): the
        // owner's own cloud project, by brand, never probed; no video
        // until the owner says.
        Arc::new(camstead_tuya::TuyaFactory::default()),
        // SimpliSafe's cameras and doorbells through SimpliSafe's cloud
        // (ADR 0068): signed in on its own page by brand, never probed; no
        // video until the owner says; never the alarm.
        Arc::new(camstead_simplisafe::SimplisafeFactory::default()),
        // Wyze's cameras and doorbells through Wyze's cloud (ADR 0070):
        // signed in with the owner's developer key by brand, never probed;
        // no video until the owner says.
        Arc::new(camstead_wyze::WyzeFactory::default()),
        // Ivideon's cameras through Ivideon's cloud (ADR 0101): signed in
        // by brand, never probed; no video until the owner says.
        Arc::new(camstead_ivideon::IvideonFactory::default()),
        // HomeKit cameras (ADR 0062): found by mDNS, paired with their
        // setup code by brand, never probed.
        Arc::new(homekit_factory()),
        // Matter cameras (ADR 0063): added by brand with the setup code the
        // camera's other app shares, as one more admin; never probed. Not
        // in iOS builds (ADR 0102).
        #[cfg(not(target_os = "ios"))]
        Arc::new(camstead_matter::MatterFactory::default()),
        // Cameras whose keys come from their maker's cloud (ADR 0060): by
        // brand only, with the owner's opt-in; never probed.
        Arc::new(camstead_xiaomi::XiaomiFactory::new()),
        Arc::new(camstead_eufy::EufyFactory::new()),
        // Vivint (ADR 0072): the account's RTSP logins from Vivint's
        // cloud, video on the LAN; signed in by brand with the opt-in,
        // never probed, never the alarm.
        Arc::new(camstead_vivint::VivintFactory::default()),
        // Roborock vacuums' cameras (ADR 0094): keys and the camera's
        // commands through Roborock's cloud with the opt-in, video on the
        // LAN; signed in by brand, never probed, never a move.
        Arc::new(camstead_roborock::RoborockFactory::default()),
        // Verkada (ADR 0073): the organization's API key by brand, never
        // probed; video through Verkada's cloud only once the owner says.
        Arc::new(camstead_verkada::VerkadaFactory::default()),
    ];
    let mut external = Vec::new();
    for path in paths {
        let taken: Vec<String> = all.iter().chain(&generic).map(|f| f.brand().to_string()).collect();
        let taken: Vec<&str> = taken.iter().map(String::as_str).collect();
        match ExtFactory::start(DriverCommand::new(path), &taken).await {
            Ok(f) => {
                all.push(Arc::clone(&f) as Arc<dyn DriverFactory>);
                external.push(f);
            }
            Err(e) => error!(driver = %path.display(), "external driver not started: {e}"),
        }
    }
    all.extend(generic);
    (all, external)
}

/// HomeKit's driver, its mDNS queries sent straight to the responders in
/// `CAMSTEAD_HOMEKIT_MDNS` (`addr:port,…`): QA with fake cameras, whose
/// responders aren't on the multicast group. Only where queries go: it
/// never pairs with anything by itself.
fn homekit_factory() -> camstead_homekit::HomekitFactory {
    let Ok(spec) = std::env::var("CAMSTEAD_HOMEKIT_MDNS") else {
        return camstead_homekit::HomekitFactory::default();
    };
    let addrs: Vec<std::net::SocketAddr> = spec.split(',').filter_map(|s| s.trim().parse().ok()).collect();
    if addrs.is_empty() {
        error!("CAMSTEAD_HOMEKIT_MDNS {spec:?} isn't addr:port,…; HomeKit cameras are looked for on the LAN");
        return camstead_homekit::HomekitFactory::default();
    }
    info!(?addrs, "HomeKit's mDNS queries go to these responders (CAMSTEAD_HOMEKIT_MDNS)");
    camstead_homekit::HomekitFactory::new(camstead_homekit::Options::unicast(addrs))
}

/// Tapo's driver, its ports moved by `CAMSTEAD_TAPO_PORTS`
/// (`api=…,stream=…,rtsp=…,onvif=…,doorbell=…`): QA with fake cameras only,
/// which can't listen on 443 or 554.
fn tapo_factory() -> camstead_tapo::TapoFactory {
    let Ok(spec) = std::env::var("CAMSTEAD_TAPO_PORTS") else {
        return camstead_tapo::TapoFactory::new();
    };
    match camstead_tapo::Ports::parse(&spec) {
        Some(ports) => {
            info!(?ports, "Tapo ports moved (CAMSTEAD_TAPO_PORTS)");
            camstead_tapo::TapoFactory::with(ports, camstead_tapo::Timing::default())
        }
        None => {
            error!("CAMSTEAD_TAPO_PORTS {spec:?} isn't api=…,stream=…; Tapo's own ports are used");
            camstead_tapo::TapoFactory::new()
        }
    }
}

async fn run(cli: Cli, cfg: ReachConfig, interfaces: Interfaces, mqtt: Option<camstead_mqtt::Config>) -> Result<bool> {
    let mut home_networks = Vec::new();
    for raw in cli.home_networks.iter().filter(|n| !n.trim().is_empty()) {
        match net::Cidr::parse(raw) {
            Some(c) => home_networks.push(c),
            None => bail!("--home-network {raw:?} isn't an address range (192.168.0.0/16)"),
        }
    }
    // One hub per data folder and per machine (ADR 0109): before any
    // camera is touched. The lock goes with this function, before a
    // restore's restart starts the next hub.
    let _lock = camstead_hub::instance::claim(&cli.data_dir, cli.port)?;
    // Bound now, so a port that is taken fails before anything starts.
    let api = std::net::TcpListener::bind(SocketAddr::new(IpAddr::V4(Ipv4Addr::UNSPECIFIED), cli.port))
        .with_context(|| format!("port {} is taken", cli.port))?;
    api.set_nonblocking(true)?;
    let alerts = AwayAlerts::default();
    let (factories, external) = drivers(&cli.drivers).await;

    let state = camstead_hub::start(HubOptions {
        data_dir: cli.data_dir.clone(),
        interfaces,
        watch_network: true,
        watch_disk: true,
        advertise: cfg.advertise,
        api_port: cli.port,
        udp_port: cli.udp_port,
        clock: Arc::new(SystemClock),
        factories,
        notifier: alerts.notifier(),
        cloud_url: cfg.helper_url.clone(),
        no_cloud: cli.no_cloud,
        this_phone: cli.this_phone,
        hosted_cloud_url: cli.hosted_cloud_url.clone(),
        stun_servers: cfg.stun,
        turn: cfg.turn,
        relay_status_ttl: Duration::from_secs(cli.relay_status_secs),
        home_networks,
        can_restart: true,
        random: Arc::new(camstead_hub::admin::SystemRandom),
        secrets_key: None,
    })
    .await?;
    alerts.connect(&state)?;
    // Connects in the background; a broker that's down never holds the hub up.
    let mqtt = match mqtt {
        Some(config) => Some(camstead_hub::mqtt::spawn(&state, config)?),
        None => None,
    };

    info!(hub = %state.identity.hub_id, lan = %state.reach.lan_addresses().join(", "), vpn = %state.reach.vpn_addresses().join(", "), fingerprint = %state.identity.cert_fingerprint, "camstead hub {}", state::VERSION);
    if state.store.device_count()? == 0 {
        print_pairing(
            &state.store,
            &state.identity,
            &state.reach,
            state.cloud.effective().as_deref(),
            false,
        )?;
    }

    if let Some(dev_addr) = cli.dev_http {
        if !dev_addr.ip().is_loopback() {
            bail!("--dev-http has no authentication and only binds to loopback (got {dev_addr})");
        }
        let listener = tokio::net::TcpListener::bind(dev_addr).await?;
        let app = dev::router(state.clone());
        info!("dev page on http://{dev_addr}");
        tokio::spawn(async move {
            if let Err(e) = axum::serve(listener, app).await {
                warn!("dev page stopped: {e}");
            }
        });
    }

    let tls = RustlsConfig::from_pem(state.identity.cert_pem.clone(), state.identity.key_pem.clone()).await?;
    let handle = axum_server::Handle::new();
    let shutdown = handle.clone();
    tokio::spawn(async move {
        stop_asked().await;
        info!("shutting down");
        shutdown.graceful_shutdown(Some(Duration::from_secs(3)));
    });
    // A restore restarts the hub with the backup's identity (crate::backup).
    let backups = Arc::clone(&state.backups);
    let restarting = Arc::clone(&state.backups);
    let restart = handle.clone();
    tokio::spawn(async move {
        backups.restart.wait().await;
        info!("restarting with the restored backup");
        restart.graceful_shutdown(Some(Duration::from_secs(3)));
    });
    // Continuous segments are closed before the hub stops (ADR 0036).
    let local_recording = Arc::clone(&state.local_recording);
    // Time lapses close their files too (a restart goes on with them).
    let timelapse = Arc::clone(&state.timelapse);
    let app = api::router(state).layer(tower_http::trace::TraceLayer::new_for_http());
    info!("api on https://{}", api.local_addr()?);
    // The peer's address: rejoining as owner works only from home.
    let served = axum_server::from_tcp_rustls(api, tls)?
        .handle(handle)
        .serve(app.into_make_service_with_connect_info::<SocketAddr>())
        .await;
    local_recording.shutdown().await;
    timelapse.shutdown().await;
    if let Some(mqtt) = mqtt {
        mqtt.shutdown(camstead_hub::mqtt::SHUTDOWN_WAIT).await;
    }
    for d in &external {
        d.shutdown().await;
    }
    served?;
    Ok(restarting.restart.requested())
}

/// Ctrl+C; on Windows also Ctrl+Break, which is how another program stops
/// a console program it started in a process group of its own. Closing the
/// console window ends the hub at once, as a closed terminal does on Unix.
async fn stop_asked() {
    #[cfg(windows)]
    {
        if let Ok(mut ctrl_break) = tokio::signal::windows::ctrl_break() {
            tokio::select! {
                _ = tokio::signal::ctrl_c() => {}
                _ = ctrl_break.recv() => {}
            }
            return;
        }
    }
    let _ = tokio::signal::ctrl_c().await;
}

/// Starts this binary again with the same arguments: the staged restore
/// goes in at start. Unix: in this process (exec).
#[cfg(unix)]
fn restart_hub() -> anyhow::Error {
    use std::os::unix::process::CommandExt;
    let exe = match std::env::current_exe() {
        Ok(e) => e,
        Err(e) => return anyhow::anyhow!("can't find the hub's binary to restart: {e}"),
    };
    let err = std::process::Command::new(exe).args(std::env::args_os().skip(1)).exec();
    anyhow::anyhow!("restarting the hub: {err}")
}

/// Windows has no exec: the new hub is a child on the same console, and
/// this process waits for it and exits as it does. Ctrl+C reaches both; the
/// child stops itself and this one only waits.
#[cfg(windows)]
fn restart_hub() -> anyhow::Error {
    let exe = match std::env::current_exe() {
        Ok(e) => e,
        Err(e) => return anyhow::anyhow!("can't find the hub's binary to restart: {e}"),
    };
    let waited = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(anyhow::Error::from)
        .and_then(|rt| {
            rt.block_on(async {
                let mut child = tokio::process::Command::new(exe).args(std::env::args_os().skip(1)).spawn()?;
                let mut ctrl_break = tokio::signal::windows::ctrl_break()?;
                loop {
                    tokio::select! {
                        status = child.wait() => return Ok::<_, anyhow::Error>(status?.code().unwrap_or(1)),
                        _ = tokio::signal::ctrl_c() => {}
                        _ = ctrl_break.recv() => {}
                    }
                }
            })
        });
    match waited {
        Ok(code) => std::process::exit(code),
        Err(e) => anyhow::anyhow!("restarting the hub: {e}"),
    }
}

#[cfg(not(any(unix, windows)))]
fn restart_hub() -> anyhow::Error {
    anyhow::anyhow!("a backup was restored: start the hub again")
}
