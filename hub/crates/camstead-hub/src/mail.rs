//! The hub's own alert mail (`contracts/hub-api.md` → "The hub's own
//! email"), for cameras that can't mail by themselves (any driver).
//!
//! - **Settings** live in `meta` (`hub_email`), the SMTP password with
//!   them, like a camera's password (in the 0600 database and in sealed
//!   backups); no reply or log carries it.
//! - **When:** the alert pipeline (`crate::push::AwayAlerts`) hands over
//!   the alerts it pushes, so Home and Away apply as for pushes (Away; a
//!   doorbell ring in any mode). The settings then say which cameras and
//!   detections mail, and the hub's quiet hours hold them back (a ring
//!   still goes).
//! - **How often:** one mail per camera every `intervalSeconds`, and at
//!   most 20 a minute and 500 a day in all, like pushes through the relay
//!   (`camstead_core::delivery::MailGate`).
//! - **What:** a short text, and the event's picture when it comes within
//!   10 s.
//! - The hub inside the app in Phone only runs only while the app does: it
//!   mails nothing (`available` false).

use std::sync::{Arc, Mutex};
use std::time::Duration;

use camstead_core::api::{Camera, Event, ModeAutomation};
use camstead_core::clock::Clock;
use camstead_core::delivery::{DEFAULT_HUB_INTERVAL, HubEmail, HubEmailRequest, MailGate, SmtpSecurity, TestOutcome, local_text, mails};
use camstead_store::Store;
use chrono::{DateTime, Utc};
use lettre::message::header::ContentType;
use lettre::message::{Attachment, Mailbox, MultiPart, SinglePart};
use lettre::transport::smtp::authentication::Credentials;
use lettre::transport::smtp::client::{Certificate, CertificateStore, Tls, TlsParameters};
use lettre::{AsyncSmtpTransport, AsyncTransport, Message, Tokio1Executor};
use tracing::{info, warn};

use crate::push::Snapshots;

pub(crate) const META: &str = "hub_email";
/// How long an alert's picture may take to come from the camera.
const PICTURE_WAIT: Duration = Duration::from_secs(10);
/// Each SMTP step; a whole mail can take a few of these.
const SMTP_TIMEOUT: Duration = Duration::from_secs(20);
/// Tests share the hub's mail rate, at most one every 10 s.
const TEST_EVERY: chrono::Duration = chrono::Duration::seconds(10);

/// The settings a fresh hub starts with: off, STARTTLS on 587.
pub fn defaults() -> HubEmailRequest {
    HubEmailRequest {
        enabled: false,
        server: String::new(),
        port: 587,
        security: SmtpSecurity::Starttls,
        username: String::new(),
        password: None,
        from: String::new(),
        recipients: Vec::new(),
        interval_seconds: DEFAULT_HUB_INTERVAL,
        picture: true,
        quiet_hours: None,
        cameras: Vec::new(),
    }
}

#[derive(Debug, Default, Clone)]
struct Status {
    last_sent_at: Option<DateTime<Utc>>,
    last_error: Option<String>,
}

pub struct HubMail {
    store: Arc<Store>,
    clock: Arc<dyn Clock>,
    available: bool,
    snapshots: Snapshots,
    gate: Mutex<MailGate>,
    status: Mutex<Status>,
}

/// Why a mail didn't go, as a [`TestOutcome`] reason.
fn reason(e: &lettre::transport::smtp::Error) -> &'static str {
    let code = e.status().map(|c| c.to_string()).unwrap_or_default();
    if e.is_tls() {
        "tls"
    } else if code.starts_with("53") {
        "login"
    } else if e.is_permanent() || e.is_transient() {
        "refused"
    } else {
        "unreachable"
    }
}

/// A name for a picture: letters, digits and dashes.
fn slug(name: &str) -> String {
    let s: String = name
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c.to_ascii_lowercase() } else { '-' })
        .collect();
    let s = s.trim_matches('-').to_string();
    if s.is_empty() { "camera".into() } else { s }
}

impl HubMail {
    pub fn new(store: Arc<Store>, clock: Arc<dyn Clock>, available: bool, snapshots: Snapshots) -> Arc<Self> {
        Arc::new(Self {
            store,
            clock,
            available,
            snapshots,
            gate: Mutex::new(MailGate::default()),
            status: Mutex::new(Status::default()),
        })
    }

    pub fn available(&self) -> bool {
        self.available
    }

    /// The saved settings, password included (never for a reply).
    fn saved(&self) -> HubEmailRequest {
        self.store
            .meta(META)
            .ok()
            .flatten()
            .and_then(|j| serde_json::from_str(&j).ok())
            .unwrap_or_else(defaults)
    }

    fn hub_name(&self) -> String {
        self.store.meta("hub_name").ok().flatten().unwrap_or_else(|| "Home".into())
    }

    fn time_zone(&self) -> String {
        self.store
            .meta("mode_automation")
            .ok()
            .flatten()
            .and_then(|j| serde_json::from_str::<ModeAutomation>(&j).ok())
            .map_or_else(|| "UTC".into(), |a| a.time_zone)
    }

    /// `GET /v1/hub/email`.
    pub fn get(&self) -> HubEmail {
        let s = self.saved();
        let status = self.status.lock().expect("poisoned").clone();
        HubEmail {
            available: self.available,
            enabled: s.enabled,
            server: s.server,
            port: s.port,
            security: s.security,
            username: s.username,
            has_password: s.password.as_ref().is_some_and(|p| !p.is_empty()),
            from: s.from,
            recipients: s.recipients,
            interval_seconds: s.interval_seconds,
            picture: s.picture,
            quiet_hours: s.quiet_hours,
            cameras: s.cameras,
            last_sent_at: status.last_sent_at,
            last_error: status.last_error,
        }
    }

    /// `PUT /v1/hub/email`: `cameras` are the ids the hub has. A missing
    /// password keeps the saved one, `""` clears it.
    pub fn put(&self, mut req: HubEmailRequest, cameras: &[String]) -> Result<HubEmail, String> {
        req.validate()?;
        if let Some(c) = req.cameras.iter().find(|c| !cameras.contains(&c.camera_id)) {
            return Err(format!("no camera {}", c.camera_id));
        }
        req.password = match req.password.take() {
            None => self.saved().password,
            Some(p) if p.is_empty() => None,
            Some(p) => Some(p),
        };
        let json = serde_json::to_string(&req).map_err(|e| e.to_string())?;
        self.store.set_meta(META, &json).map_err(|e| e.to_string())?;
        info!(
            enabled = req.enabled,
            security = ?req.security,
            recipients = req.recipients.len(),
            cameras = req.cameras.len(),
            "hub email saved"
        );
        Ok(self.get())
    }

    /// A camera was removed: it mails no more.
    pub fn forget_camera(&self, camera_id: &str) {
        let mut s = self.saved();
        let before = s.cameras.len();
        s.cameras.retain(|c| c.camera_id != camera_id);
        if s.cameras.len() != before
            && let Ok(json) = serde_json::to_string(&s)
        {
            let _ = self.store.set_meta(META, &json);
        }
    }

    /// TLS to `server` on the hub's roots (`camstead_core::tls`): the
    /// system's certificates, or lettre's Mozilla roots where there are none.
    fn tls_parameters(server: &str) -> Result<TlsParameters, lettre::transport::smtp::Error> {
        let roots = camstead_core::tls::roots();
        let mut b = TlsParameters::builder(server.to_string());
        if roots.source() == camstead_core::tls::Source::System {
            b = b.certificate_store(CertificateStore::None);
            for cert in roots.der() {
                b = b.add_root_certificate(Certificate::from_der(cert.to_vec())?);
            }
        }
        b.build()
    }

    fn transport(s: &HubEmailRequest) -> Result<AsyncSmtpTransport<Tokio1Executor>, lettre::transport::smtp::Error> {
        let tls = match s.security {
            SmtpSecurity::Tls => Tls::Wrapper(Self::tls_parameters(&s.server)?),
            SmtpSecurity::Starttls => Tls::Required(Self::tls_parameters(&s.server)?),
            SmtpSecurity::None => Tls::None,
        };
        let mut b = AsyncSmtpTransport::<Tokio1Executor>::builder_dangerous(&s.server)
            .port(s.port)
            .timeout(Some(SMTP_TIMEOUT))
            .tls(tls);
        if !s.username.is_empty() {
            b = b.credentials(Credentials::new(s.username.clone(), s.password.clone().unwrap_or_default()));
        }
        Ok(b.build())
    }

    fn message(
        &self,
        s: &HubEmailRequest,
        subject: &str,
        body: String,
        picture: Option<(String, Vec<u8>)>,
    ) -> Result<Message, &'static str> {
        let from: lettre::Address = s.from.parse().map_err(|_| "failed")?;
        let mut b = Message::builder()
            .from(Mailbox::new(Some(format!("Camstead ({})", self.hub_name())), from))
            .subject(subject)
            .date(std::time::SystemTime::from(self.clock.now()));
        for r in &s.recipients {
            b = b.to(Mailbox::new(None, r.parse().map_err(|_| "failed")?));
        }
        let text = SinglePart::plain(body);
        let built = match picture {
            Some((name, jpeg)) => b.multipart(
                MultiPart::mixed()
                    .singlepart(text)
                    .singlepart(Attachment::new(name).body(jpeg, ContentType::parse("image/jpeg").expect("a known type"))),
            ),
            None => b.singlepart(text),
        };
        built.map_err(|_| "failed")
    }

    async fn deliver(s: &HubEmailRequest, message: Message) -> Result<(), &'static str> {
        let transport = Self::transport(s).map_err(|e| reason(&e))?;
        transport.send(message).await.map(|_| ()).map_err(|e| {
            // The code only: a server's answer could echo the login.
            warn!(code = ?e.status().map(|c| c.to_string()), "hub email: the server didn't take it");
            reason(&e)
        })
    }

    /// `POST /v1/hub/email/test`: a test mail with the saved settings.
    /// `Err` when there's nothing to test yet.
    pub async fn test(&self) -> Result<TestOutcome, String> {
        if !self.available {
            return Err("the hub inside the app sends no mail".into());
        }
        let s = self.saved();
        if s.server.is_empty() || s.from.is_empty() || s.recipients.is_empty() {
            return Err("a server, a sender and a recipient first".into());
        }
        if !self.gate.lock().expect("poisoned").allow("test", self.clock.now(), TEST_EVERY) {
            return Ok(TestOutcome::failed("refused"));
        }
        let body = format!("Your Camstead hub \"{}\" can send alert mail to this address.\r\n", self.hub_name());
        let message = match self.message(&s, "Camstead test mail", body, None) {
            Ok(m) => m,
            Err(why) => return Ok(TestOutcome::failed(why)),
        };
        Ok(match Self::deliver(&s, message).await {
            Ok(()) => {
                info!(recipients = s.recipients.len(), "hub email: test sent");
                TestOutcome::sent()
            }
            Err(why) => TestOutcome::failed(why),
        })
    }

    /// An alert the pipeline pushes: mailed when the settings say so, at
    /// most one per camera every interval.
    /// Whether its settings ask for a `kind` event on `camera_id` at `now`
    /// (`crate::alerting` then says which events of a busy camera).
    pub fn hears(&self, camera_id: &str, kind: camstead_core::api::Detection, now: DateTime<Utc>) -> bool {
        let s = self.saved();
        self.available && mails(s.enabled, &s.cameras, s.quiet_hours.as_ref(), camera_id, kind, now)
    }

    pub fn alert(self: &Arc<Self>, cam: &Camera, ev: &Event) {
        if !self.available {
            return;
        }
        let s = self.saved();
        let now = self.clock.now();
        if !mails(s.enabled, &s.cameras, s.quiet_hours.as_ref(), &cam.id, ev.kind, now) {
            return;
        }
        let interval = chrono::Duration::seconds(i64::from(s.interval_seconds));
        if !self.gate.lock().expect("poisoned").allow(&cam.id, now, interval) {
            info!(camera = %cam.name, kind = ev.kind.as_str(), "hub email: held back (interval or the hub's rate)");
            return;
        }
        let (me, cam, ev) = (Arc::clone(self), cam.clone(), ev.clone());
        tokio::spawn(async move { me.send_alert(&s, &cam, &ev).await });
    }

    /// Whether an automation's `email` step can send: a server, a sender
    /// and a recipient (the alert mail's switch doesn't matter: the rule
    /// says when), and not the hub inside the app.
    pub fn can_send(&self) -> bool {
        let s = self.saved();
        self.available && !s.server.is_empty() && !s.from.is_empty() && !s.recipients.is_empty()
    }

    /// An automation's `email` step (ADR 0038): `rule` ran because of `what`
    /// (a line of text), with the event's picture when there is one. The
    /// hub's rate applies (a slot per rule). The outcome's reason is a
    /// `camstead_core::automation::reason`.
    pub async fn automation(&self, rule_id: &str, rule: &str, what: &str, event_id: Option<&str>) -> Result<(), &'static str> {
        use camstead_core::automation::reason;
        if !self.available {
            return Err(reason::NEEDS_HUB);
        }
        if !self.can_send() {
            return Err(reason::NOT_SET_UP);
        }
        let s = self.saved();
        let now = self.clock.now();
        if !self
            .gate
            .lock()
            .expect("poisoned")
            .allow(&format!("automation:{rule_id}"), now, chrono::Duration::seconds(10))
        {
            return Err(reason::RATE);
        }
        let picture = match (s.picture, event_id) {
            (true, Some(id)) => self
                .snapshots
                .wait(id, PICTURE_WAIT)
                .await
                .map(|jpeg| (format!("{}.jpg", slug(rule)), jpeg)),
            _ => None,
        };
        let when = local_text(now, &self.time_zone());
        let subject = format!("{rule}: {what}");
        let body = format!(
            "{what}, {when}.\r\n\r\nSent by the automation \"{rule}\" on your Camstead hub \"{}\". Change it in the app: Settings, Automations.\r\n",
            self.hub_name()
        );
        let result = match self.message(&s, &subject, body, picture) {
            Ok(m) => Self::deliver(&s, m).await,
            Err(why) => Err(why),
        };
        let mut status = self.status.lock().expect("poisoned");
        match result {
            Ok(()) => {
                info!(rule, "hub email: automation mail sent");
                status.last_sent_at = Some(self.clock.now());
                status.last_error = None;
                Ok(())
            }
            Err(why) => {
                warn!(rule, "hub email: automation mail not sent ({why})");
                status.last_error = Some(why.into());
                Err(match why {
                    "unreachable" | "tls" | "login" | "refused" => reason::REFUSED,
                    _ => reason::FAILED,
                })
            }
        }
    }

    async fn send_alert(&self, s: &HubEmailRequest, cam: &Camera, ev: &Event) {
        let picture = if s.picture {
            self.snapshots.wait(&ev.id, PICTURE_WAIT).await
        } else {
            None
        };
        // "Front Door saw someone" (2026-12-05).
        let subject = camstead_alerts::push::event_sentence(&cam.name, ev);
        let when = local_text(ev.started_at, &self.time_zone());
        let body = format!(
            "{subject}, {when}.\r\n\r\nSent by your Camstead hub \"{}\". Choose what it mails in the app: Settings, Email.\r\n",
            self.hub_name()
        );
        let name = format!("{}-{}.jpg", slug(&cam.name), ev.started_at.format("%Y%m%d-%H%M%S"));
        let with_picture = picture.is_some();
        let result = match self.message(s, &subject, body, picture.map(|p| (name, p))) {
            Ok(m) => Self::deliver(s, m).await,
            Err(why) => Err(why),
        };
        let mut status = self.status.lock().expect("poisoned");
        match result {
            Ok(()) => {
                info!(camera = %cam.name, kind = ev.kind.as_str(), picture = with_picture, "hub email: alert sent");
                status.last_sent_at = Some(self.clock.now());
                status.last_error = None;
            }
            Err(why) => {
                warn!(camera = %cam.name, kind = ev.kind.as_str(), "hub email: alert not sent ({why})");
                status.last_error = Some(why.into());
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn smtp_tls_on_the_hub_roots() {
        assert!(HubMail::tls_parameters("smtp.example.com").is_ok());
    }

    #[test]
    fn picture_names() {
        assert_eq!(slug("Front Door"), "front-door");
        assert_eq!(slug("  "), "camera");
        assert_eq!(slug("Garagé 2"), "garag--2");
    }

    #[test]
    fn a_fresh_hub_mails_nothing() {
        let d = defaults();
        assert!(!d.enabled && d.cameras.is_empty() && d.password.is_none());
        assert_eq!(d.validate(), Ok(()));
    }
}
