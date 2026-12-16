//! The catalog: `catalog.json`, compiled in. One entry per brand and
//! product line, merged from the 2026-10-18 research
//! (`docs/research/2026-10-18-camera-brands.md`, ADR 0052).

use std::collections::{BTreeMap, HashSet};
use std::sync::LazyLock;

use camstead_core::catalog::{
    CatalogBrand, CatalogPreset, CatalogReady, CatalogResponse, ChannelRange, CloudPassword, Confidence, Lockout, PresetKind, Verification,
};
use serde::Deserialize;

use crate::template::{self, Vars};

const SOURCE: &str = include_str!("../catalog.json");

static CATALOG: LazyLock<Catalog> = LazyLock::new(|| Catalog::parse(SOURCE).expect("catalog.json parses (tests check it)"));

/// The compiled-in catalog.
pub fn catalog() -> &'static Catalog {
    &CATALOG
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Catalog {
    pub schema: u32,
    /// Brand names in the order of the app's "Popular" section.
    #[serde(default)]
    pub popular: Vec<String>,
    /// What to do on the camera first, per brand (the app's "Get it ready").
    #[serde(default)]
    pub ready: Vec<Ready>,
    pub presets: Vec<Preset>,
}

/// A brand's "Get it ready" lines and the maker's page that explains them.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Ready {
    pub brand: String,
    pub steps: Vec<String>,
    /// The maker's page. Empty (or none) when no page matches.
    #[serde(default)]
    pub url: Option<String>,
    pub confidence: Confidence,
    /// For whoever works on it: a better page that wouldn't load, what the
    /// steps rest on (not shown).
    #[serde(default)]
    pub notes: Option<String>,
}

/// How a camera of this line streams, and where.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Rtsp {
    /// Its RTSP port, then others some models use instead (Foscam: 88, then
    /// 554). The first that takes a connection is used.
    pub ports: Vec<u16>,
    /// `{host}`, `{port}`, `{ch}` (from 1), `{ch0}` (from 0), `{ch:02}`,
    /// `{ch0:02}`, and `{user}`/`{pass}` where the login goes in the path.
    pub main: String,
    #[serde(default)]
    pub sub: Option<String>,
    /// digest, basic, either, none: what the research found (the RTSP
    /// client answers whatever the camera asks).
    #[serde(default)]
    pub auth: Option<String>,
    /// The camera wants the login in the path (`{user}`, `{pass}`).
    #[serde(default)]
    pub login_in_path: bool,
    /// The same streams over RTSPS (ADR 0055), tried first where one of
    /// its ports answers: Wyze's default, Bosch INTEOX from firmware 8.90.
    #[serde(default)]
    pub tls: Option<RtspTls>,
}

/// A line's `rtsps://` addresses next to its plain ones.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct RtspTls {
    pub ports: Vec<u16>,
    pub main: String,
    #[serde(default)]
    pub sub: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum OnvifState {
    /// On by default with the camera's own login.
    On,
    Off,
    /// It has its own user list: the camera's login isn't an ONVIF one.
    NeedsUser,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Onvif {
    #[serde(default)]
    pub state: Option<OnvifState>,
    #[serde(default)]
    pub port: Option<u16>,
    #[serde(default)]
    pub profiles: Vec<String>,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Codecs {
    #[serde(default)]
    pub main: Option<String>,
    #[serde(default)]
    pub sub: Option<String>,
    #[serde(default)]
    pub audio: Option<String>,
}

/// A maker's discovery protocol the hub speaks.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ProbeKind {
    /// Hikvision's SADP, UDP 37020.
    Sadp,
    /// Dahua's DHIP discovery, UDP 37810.
    Dhip,
}

/// How a device of this line is recognised on the home network.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Match {
    /// ONVIF `Manufacturer` or WS-Discovery name words.
    #[serde(default)]
    pub onvif: Vec<String>,
    /// HTTP `Server:` header (or login realm) words.
    #[serde(default)]
    pub http: Vec<String>,
    /// MAC prefixes (IEEE MA-L, MA-M): weak, shared by a maker's products.
    #[serde(default)]
    pub oui: Vec<String>,
    /// Ports that are all open on such a device.
    #[serde(default)]
    pub ports: Vec<u16>,
    #[serde(default)]
    pub probes: Vec<ProbeKind>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Preset {
    pub id: String,
    pub brand: String,
    #[serde(default)]
    pub aliases: Vec<String>,
    pub line: String,
    pub kind: PresetKind,
    #[serde(default)]
    pub platform: Option<String>,
    #[serde(default)]
    pub models: Option<String>,
    /// Added by a driver of the hub's own (`reolink`), not by this preset.
    #[serde(default)]
    pub driver: Option<String>,
    /// A driver of the hub's own that speaks this line's firmware (`dahua`,
    /// ADR 0054; `hikvision`; `xiongmai`, DVRIP, ADR 0057): tried first
    /// where its check without a login answers, then ONVIF and the preset's
    /// RTSP addresses.
    #[serde(default)]
    pub native: Option<String>,
    /// Added from the link the maker's app shows (a token, a generated login).
    #[serde(default)]
    pub link: bool,
    #[serde(default)]
    pub link_hint: Option<String>,
    /// The login is an API key made on the maker's console (a `driver`
    /// preset: `unifi`, ADR 0056).
    #[serde(default)]
    pub api_key: bool,
    /// That key is a server's access token (Home Assistant's, ADR 0075):
    /// the form is worded for a token and a server. Only with `api_key`.
    #[serde(default)]
    pub token: bool,
    /// The login is the owner's account in the maker's cloud (a `driver`
    /// preset: `ring`, ADR 0061): email, password, then the account's code.
    #[serde(default)]
    pub sign_in: bool,
    /// The login is the owner's own OAuth client and the maker's consent
    /// page (a `driver` preset: `nest`, ADR 0064).
    #[serde(default)]
    pub oauth: bool,
    /// The owner signs in on the maker's own page in the phone's browser,
    /// and pastes back the address it ends on (a `driver` preset:
    /// `simplisafe`, ADR 0068): the form asks for the account's email alone.
    #[serde(default)]
    pub consent: bool,
    /// The sign-in also asks for the developer API key the owner made on
    /// the maker's console, with its id (a `signIn` preset: `wyze`, ADR
    /// 0070).
    #[serde(default)]
    pub maker_key: bool,
    /// The login is a setup code (a `driver` preset: `homekit`, the
    /// label's code, ADR 0062; `matter`, the code the camera's other app
    /// shows when it shares it, ADR 0063).
    #[serde(default)]
    pub setup_code: bool,
    /// The camera takes no login (a `driver` preset: `gopro`, ADR 0091;
    /// `creality`, ADR 0093): the form asks for the address alone.
    #[serde(default)]
    pub no_login: bool,
    /// The form asks for the owner's cloud password, beside the camera's
    /// login or alone (Tapo's TP-Link password, ADR 0059); only with a
    /// `native` driver that takes it.
    #[serde(default)]
    pub cloud_password: Option<CloudPassword>,
    /// The maker whose cloud hands out this line's keys (ADR 0060: a
    /// `driver` preset: `xiaomi`, `eufy`): the form asks for that maker's
    /// account and the owner's opt-in, off by default.
    #[serde(default)]
    pub maker_cloud: Option<String>,
    /// The research's form of such a link, for reference.
    #[serde(default)]
    pub link_example: Option<String>,
    #[serde(default)]
    pub rtsp: Option<Rtsp>,
    #[serde(default)]
    pub channels: Option<ChannelRange>,
    /// The camera's picture over HTTP: an RTSP camera added with the preset
    /// keeps it when a JPEG comes back as it's added (`camstead_rtsp::snapshot`).
    #[serde(default)]
    pub snapshot: Option<String>,
    #[serde(default)]
    pub onvif: Option<Onvif>,
    #[serde(default)]
    pub codecs: Option<Codecs>,
    #[serde(default)]
    pub default_user: Option<String>,
    #[serde(default)]
    pub lockout: Option<Lockout>,
    #[serde(default)]
    pub setup: Vec<String>,
    #[serde(default, rename = "match")]
    pub matches: Match,
    /// Why it's left out of the default list (cloud only, MJPEG only…).
    #[serde(default)]
    pub unlisted: Option<String>,
    pub verified: Verification,
    /// For whoever works on it: quirks, codecs, events (not shown).
    #[serde(default)]
    pub notes: Option<String>,
    /// The research section first, then the maker's documents and code.
    #[serde(default)]
    pub sources: Vec<String>,
}

impl Preset {
    /// In the list the app shows by default: verified somewhere, and
    /// something the hub can add.
    pub fn listed(&self) -> bool {
        self.unlisted.is_none()
            && self.verified >= Verification::Community
            && (self.driver.is_some()
                || self.link
                || self
                    .rtsp
                    .as_ref()
                    .is_some_and(|r| r.main.starts_with("rtsp://") || r.main.starts_with("rtsps://")))
    }

    /// Whether the hub should try ONVIF with the camera's own login first.
    pub fn onvif_first(&self) -> bool {
        self.kind != PresetKind::Recorder && self.onvif.as_ref().and_then(|o| o.state) == Some(OnvifState::On)
    }

    pub fn wire(&self) -> CatalogPreset {
        CatalogPreset {
            id: self.id.clone(),
            line: self.line.clone(),
            kind: self.kind,
            platform: self.platform.clone(),
            models: self.models.clone(),
            driver: self.driver.clone(),
            link: self.link,
            link_hint: self.link_hint.clone(),
            api_key: self.api_key,
            token: self.token,
            sign_in: self.sign_in,
            oauth: self.oauth,
            consent: self.consent,
            maker_key: self.maker_key,
            setup_code: self.setup_code,
            no_login: self.no_login,
            cloud_password: self.cloud_password,
            maker_cloud: self.maker_cloud.clone(),
            channels: self.channels,
            default_user: self.default_user.clone(),
            lockout: self.lockout,
            setup: self.setup.clone(),
            verified: self.verified,
            unlisted: if self.listed() {
                None
            } else {
                Some(self.unlisted.clone().unwrap_or_else(|| match self.verified {
                    Verification::Unverified => "not verified yet".into(),
                    _ => "nothing the hub can add yet".into(),
                }))
            },
        }
    }
}

impl Ready {
    pub fn wire(&self) -> CatalogReady {
        CatalogReady {
            steps: self.steps.clone(),
            // A low match is a general page: the steps go out without it.
            url: self
                .url
                .clone()
                .filter(|u| !u.trim().is_empty() && self.confidence != Confidence::Low),
            confidence: self.confidence,
        }
    }
}

impl Catalog {
    pub fn parse(json: &str) -> Result<Self, serde_json::Error> {
        serde_json::from_str(json)
    }

    pub fn get(&self, id: &str) -> Option<&Preset> {
        self.presets.iter().find(|p| p.id == id)
    }

    /// `GET /v1/catalog`: brands by name (case aside), each with its lines
    /// in the catalog's order; `all` adds the presets left out by default.
    pub fn wire(&self, all: bool) -> CatalogResponse {
        let mut brands: BTreeMap<String, CatalogBrand> = BTreeMap::new();
        for p in self.presets.iter().filter(|p| all || p.listed()) {
            let key = p.brand.to_lowercase();
            let b = brands.entry(key.clone()).or_insert_with(|| CatalogBrand {
                name: p.brand.clone(),
                aliases: Vec::new(),
                popular: self.popular.iter().position(|n| n.to_lowercase() == key).map(|i| i as u32 + 1),
                ready: self.ready.iter().find(|r| r.brand.to_lowercase() == key).map(Ready::wire),
                presets: Vec::new(),
            });
            for a in &p.aliases {
                if !b.aliases.contains(a) {
                    b.aliases.push(a.clone());
                }
            }
            b.presets.push(p.wire());
        }
        CatalogResponse {
            brands: brands.into_values().collect(),
        }
    }

    /// What's wrong with `ready` and `popular`: the app's "Get it ready"
    /// lines and its Popular section.
    fn ready_problems(&self, brands: &HashSet<String>, out: &mut Vec<String>) {
        let mut seen = HashSet::new();
        for r in &self.ready {
            let b = r.brand.as_str();
            let mut bad = |why: String| out.push(format!("ready {b}: {why}"));
            if !brands.contains(&b.to_lowercase()) {
                bad("no preset has this brand".into());
            }
            if !seen.insert(b.to_lowercase()) {
                bad("listed twice".into());
            }
            if r.steps.is_empty() || r.steps.len() > 6 {
                bad(format!("{} steps, one to six are needed", r.steps.len()));
            }
            for s in &r.steps {
                // The app's copy rules: one short line, no semicolons or
                // parentheses. `$` is fine: the demo copy is a raw Dart string.
                if s.trim().is_empty() || s.split_whitespace().count() > 9 || s.chars().count() > 60 {
                    bad(format!("a step is empty or too long: {s}"));
                }
                if s.contains([';', '(', ')', '\\', '!']) {
                    bad(format!("a step has a character the copy rules refuse: {s}"));
                }
            }
            if r.confidence == Confidence::Low && r.url.as_deref().is_some_and(|u| !u.trim().is_empty()) {
                bad("a low match has no url: put the page in notes".into());
            }
            if let Some(u) = r.url.as_deref().map(str::trim).filter(|u| !u.is_empty())
                && (!u.starts_with("https://") || u.contains(char::is_whitespace) || u.contains(['\'', '"', '\\']))
            {
                bad(format!("the page isn't a plain https address: {u}"));
            }
        }
        for b in brands {
            if !seen.contains(b) {
                out.push(format!("ready {b}: the brand has no \"ready\" lines"));
            }
        }
        let mut ranked = HashSet::new();
        for n in &self.popular {
            if !brands.contains(&n.to_lowercase()) {
                out.push(format!("popular {n}: no preset has this brand"));
            }
            if !ranked.insert(n.to_lowercase()) {
                out.push(format!("popular {n}: listed twice"));
            }
        }
    }

    /// Everything wrong with the catalog (empty when it's fine). `tests/`
    /// asserts it's empty, so a bad entry fails `make check`.
    pub fn problems(&self) -> Vec<String> {
        let mut out = Vec::new();
        let mut ids = HashSet::new();
        let mut bad = |id: &str, why: String| out.push(format!("{id}: {why}"));
        if self.schema != 1 {
            bad("catalog", format!("schema {} isn't 1", self.schema));
        }
        let brands: HashSet<String> = self.presets.iter().map(|p| p.brand.to_lowercase()).collect();
        for p in &self.presets {
            let id = p.id.as_str();
            if !ids.insert(id) {
                bad(id, "two presets have this id".into());
            }
            if id.is_empty() || !id.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-') {
                bad(id, "the id must be a lowercase slug".into());
            }
            if p.brand.trim().is_empty() || p.line.trim().is_empty() {
                bad(id, "a brand and a line are needed".into());
            }
            if p.line.chars().count() > 32 {
                bad(id, format!("the line is over 32 characters: {}", p.line));
            }
            for a in &p.aliases {
                if a.to_lowercase() != p.brand.to_lowercase() && brands.contains(&a.to_lowercase()) {
                    bad(id, format!("the alias {a} is another brand's name"));
                }
            }
            if let Some(d) = &p.driver
                && ![
                    "reolink",
                    "unifi",
                    "tapo",
                    "xiaomi",
                    "eufy",
                    "ring",
                    "homekit",
                    "matter",
                    "nest",
                    "arlo",
                    "blink",
                    "tuya",
                    "simplisafe",
                    "wyze",
                    "vivint",
                    "verkada",
                    "homeassistant",
                    "synology",
                    "frigate",
                    "blueiris",
                    "kasa",
                    "doorbird",
                    "bubble",
                    "gopro",
                    "flussonic",
                    "creality",
                    "roborock",
                    "xprotect",
                    "ivideon",
                ]
                .contains(&d.as_str())
            {
                bad(id, format!("unknown driver {d}"));
            }
            if p.api_key && (p.driver.is_none() || p.link || p.rtsp.is_some() || p.default_user.is_some()) {
                bad(id, "an API key preset is a driver's, with no link, addresses or user".into());
            }
            if p.token && !p.api_key {
                bad(id, "a token is an API key preset's".into());
            }
            // ADR 0072: Vivint's sign-in gives keys for video on the LAN,
            // so its preset carries ADR 0060's opt-in too; Roborock's the
            // same (ADR 0094); no other.
            let opt_in_ok = p.maker_cloud.is_none() || matches!(p.driver.as_deref(), Some("vivint" | "roborock"));
            if p.sign_in && (p.driver.is_none() || p.api_key || !opt_in_ok || p.link || p.rtsp.is_some() || p.default_user.is_some()) {
                bad(id, "a sign-in preset is a driver's, with no key, link, addresses or user".into());
            }
            if matches!(p.driver.as_deref(), Some("vivint" | "roborock")) && !(p.sign_in && p.maker_cloud.is_some()) {
                bad(id, "Vivint's and Roborock's presets sign in, with the maker's opt-in".into());
            }
            // ADR 0064: the owner's OAuth client is the nest driver's alone,
            // and its preset asks for nothing else.
            if p.oauth
                != (p.driver.as_deref() == Some("nest")
                    && !p.sign_in
                    && !p.api_key
                    && p.maker_cloud.is_none()
                    && !p.link
                    && p.rtsp.is_none()
                    && p.default_user.is_none())
            {
                bad(id, "an OAuth preset is the nest driver's, and asks for nothing else".into());
            }
            // ADR 0068: a sign-in on the maker's own page is the simplisafe
            // driver's, and its preset asks for the email alone.
            if p.consent
                != (p.driver.as_deref() == Some("simplisafe")
                    && !p.sign_in
                    && !p.api_key
                    && !p.oauth
                    && p.maker_cloud.is_none()
                    && !p.link
                    && p.rtsp.is_none()
                    && p.default_user.is_none())
            {
                bad(
                    id,
                    "a sign-in on the maker's page is the simplisafe driver's, and asks for the email alone".into(),
                );
            }
            // ADR 0070: a developer API key beside the sign-in is the wyze
            // driver's, on its sign-in preset.
            if p.maker_key != (p.driver.as_deref() == Some("wyze") && p.sign_in) {
                bad(id, "a sign-in with the maker's API key is the wyze driver's sign-in preset".into());
            }
            // ADR 0062, 0063: the setup code is the homekit and matter
            // drivers' alone, and their presets ask for the code alone.
            if p.setup_code
                != (matches!(p.driver.as_deref(), Some("homekit" | "matter"))
                    && !p.api_key
                    && !p.sign_in
                    && p.maker_cloud.is_none()
                    && p.cloud_password.is_none()
                    && !p.link
                    && p.rtsp.is_none()
                    && p.default_user.is_none())
            {
                bad(
                    id,
                    "a setup-code preset is the homekit or matter driver's, and their presets ask for the code alone".into(),
                );
            }
            // ADR 0091, 0093: a camera without a login is a driver's, and
            // its preset asks for nothing but the address.
            if p.no_login
                && (p.driver.is_none()
                    || p.api_key
                    || p.sign_in
                    || p.oauth
                    || p.consent
                    || p.setup_code
                    || p.maker_cloud.is_some()
                    || p.cloud_password.is_some()
                    || p.link
                    || p.rtsp.is_some()
                    || p.default_user.is_some()
                    || p.lockout.is_some())
            {
                bad(id, "a preset without a login is a driver's, and asks for the address alone".into());
            }
            if let Some(m) = &p.maker_cloud {
                // ADR 0060: the maker's login, its driver, nothing else.
                if p.driver.is_none() || p.link || p.rtsp.is_some() || p.default_user.is_some() || p.api_key {
                    bad(
                        id,
                        "a maker-cloud preset is a driver's, with no link, addresses, user or key".into(),
                    );
                }
                if m.trim().is_empty() || m.chars().count() > 16 {
                    bad(id, format!("the maker's name {m:?}"));
                }
            }
            if p.driver
                .as_deref()
                .is_some_and(|d| ["xiaomi", "eufy", "vivint", "roborock"].contains(&d))
                && p.maker_cloud.is_none()
            {
                bad(id, "this driver gets its keys from the maker's cloud: name the maker".into());
            }
            if let Some(n) = &p.native
                && !["dahua", "hikvision", "xiongmai", "tapo"].contains(&n.as_str())
            {
                bad(id, format!("unknown native driver {n}"));
            }
            // The cloud password goes only to the drivers that take it
            // (ADR 0059): alone with a driver of its own, or beside the
            // camera's login with a native one and addresses to fall back on.
            match p.cloud_password {
                Some(CloudPassword::Only)
                    if p.driver.as_deref() != Some("tapo") || p.api_key || p.link || p.rtsp.is_some() || p.default_user.is_some() =>
                {
                    bad(
                        id,
                        "a cloud password alone is the tapo driver's, with no link, key, addresses or user".into(),
                    )
                }
                Some(CloudPassword::Optional) if p.native.as_deref() != Some("tapo") || p.rtsp.is_none() => bad(
                    id,
                    "a cloud password beside the login needs the tapo native driver and addresses".into(),
                ),
                _ => {}
            }
            if p.native.is_some() && p.rtsp.is_none() {
                bad(id, "a native driver's preset still needs RTSP addresses to fall back on".into());
            }
            if p.link {
                if p.link_hint.as_deref().is_none_or(|h| !h.starts_with("rtsp")) {
                    bad(id, "a link preset needs an rtsp link hint".into());
                }
                if p.rtsp.is_some() {
                    bad(id, "a link preset has no address templates".into());
                }
            }
            if let Some(r) = &p.rtsp {
                check_rtsp(p, r, &mut bad);
            }
            match (p.kind, p.channels) {
                (PresetKind::Recorder, None) => bad(id, "a recorder needs its channel range".into()),
                (PresetKind::Recorder, Some(c)) if c.first > c.max || c.first > 1 || c.max > 255 => {
                    bad(id, format!("channels {}..{} make no sense", c.first, c.max))
                }
                (PresetKind::Camera | PresetKind::Doorbell, Some(_)) => bad(id, "only recorders take a channel".into()),
                _ => {}
            }
            if p.listed() {
                let wanted = if p.driver.is_some() { 0..=1 } else { 1..=2 };
                if !wanted.contains(&p.setup.len()) {
                    bad(id, format!("{} setup lines (one or two)", p.setup.len()));
                }
            }
            for line in &p.setup {
                check_copy(id, line, &mut bad);
            }
            if let Some(u) = &p.default_user
                && (u.is_empty() || u.len() > 32 || u.contains(char::is_whitespace))
            {
                bad(id, format!("default user {u:?}"));
            }
            if let Some(l) = p.lockout
                && (l.tries == 0 || l.minutes == 0)
            {
                bad(id, "a lockout needs tries and minutes".into());
            }
            for o in &p.matches.oui {
                if !is_oui(o) {
                    bad(id, format!("{o} isn't a MAC prefix"));
                }
            }
            if p.sources
                .first()
                .is_none_or(|s| !s.starts_with("docs/research/2026-10-18-camera-brands.md#"))
            {
                bad(id, "the first source is the research section".into());
            }
        }
        self.ready_problems(&brands, &mut out);
        out
    }
}

fn check_rtsp(p: &Preset, r: &Rtsp, bad: &mut impl FnMut(&str, String)) {
    let id = p.id.as_str();
    if r.ports.is_empty() || r.ports.contains(&0) {
        bad(id, "RTSP ports are missing".into());
    }
    check_templates(p, r, &r.ports, [("main", Some(&r.main)), ("sub", r.sub.as_ref())], None, bad);
    if let Some(tls) = &r.tls {
        if tls.ports.is_empty() || tls.ports.contains(&0) || tls.ports.iter().any(|t| r.ports.contains(t)) {
            bad(id, "RTSPS ports are missing, or shared with plain RTSP".into());
        }
        if tls.sub.is_some() != r.sub.is_some() {
            bad(id, "RTSPS has the same streams as plain RTSP".into());
        }
        check_templates(
            p,
            r,
            &tls.ports,
            [("tls main", Some(&tls.main)), ("tls sub", tls.sub.as_ref())],
            Some(true),
            bad,
        );
    }
}

/// `tls`: whether the links must be RTSPS (`Some(true)`), or either.
fn check_templates(
    p: &Preset,
    r: &Rtsp,
    ports: &[u16],
    templates: [(&str, Option<&String>); 2],
    tls: Option<bool>,
    bad: &mut impl FnMut(&str, String),
) {
    let id = p.id.as_str();
    let channel = p.channels.map_or(1, |c| c.first.max(1));
    let vars = Vars {
        host: "192.0.2.10",
        port: ports.first().copied().unwrap_or(554),
        channel,
    };
    for (which, t) in templates {
        let Some(t) = t else { continue };
        match template::fill(t, &vars) {
            Ok(url) => {
                let is_tls = url.starts_with("rtsps://");
                if !url.starts_with("rtsp://") && !is_tls {
                    bad(id, format!("{which} isn't an rtsp:// or rtsps:// link"));
                }
                if tls == Some(true) && !is_tls {
                    bad(id, format!("{which} isn't an rtsps:// link"));
                }
                let authority = url.split("://").nth(1).and_then(|r| r.split(['/', '?']).next()).unwrap_or("");
                if authority.contains('@') {
                    bad(id, format!("{which} has a login before the host"));
                }
                if url.contains(char::is_whitespace) {
                    bad(id, format!("{which} has a space"));
                }
                let in_path = url.contains("{user}") || url.contains("{pass}");
                if in_path != r.login_in_path {
                    bad(
                        id,
                        format!("{which}: loginInPath must say whether the link holds {{user}}/{{pass}}"),
                    );
                }
            }
            Err(e) => bad(id, format!("{which}: {e}")),
        }
        if p.kind == PresetKind::Recorder && !template::uses_channel(t) {
            bad(id, format!("{which} doesn't use the channel"));
        }
    }
}

/// The app's copy rules for a line the owner reads (AGENTS.md rule 4).
fn check_copy(id: &str, line: &str, bad: &mut impl FnMut(&str, String)) {
    if line.chars().count() > 52 {
        bad(id, format!("setup line over 52 characters: {line}"));
    }
    if line.contains(['—', '–', ';', '(', ')', '!']) {
        bad(id, format!("setup line with a dash, semicolon, parenthesis or exclamation: {line}"));
    }
    if line.ends_with('.') || line.trim() != line || line.is_empty() {
        bad(id, format!("setup line ends with a period or a space: {line:?}"));
    }
}

/// `C0:56:E3`, or a longer prefix (`10:DC:B6:5`, an MA-M block).
pub(crate) fn is_oui(s: &str) -> bool {
    let hex: String = s.chars().filter(|c| *c != ':').collect();
    (6..=9).contains(&hex.len())
        && hex.chars().all(|c| c.is_ascii_hexdigit() && !c.is_ascii_lowercase())
        && s.split(':').all(|part| (1..=2).contains(&part.len()))
}
