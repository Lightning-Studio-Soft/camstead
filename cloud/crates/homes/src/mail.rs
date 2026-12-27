//! The homes service's emails (`email/en.json`): a camera taken over after
//! a factory reset, a request to join, and the hub setup link the account
//! asked for (§8). Short, in the default theme's teal, with only the
//! reader's own name for the camera: never a serial, a hash or a secret.
//! SES in Camstead cloud (`camstead_aws::SesHomeMail`), an outbox locally
//! ([`FakeHomeMail`], `/_local/home-mail`).

use std::collections::BTreeMap;
use std::sync::{Mutex, OnceLock};

use async_trait::async_trait;
use camstead_platform::error::ApiError;
use camstead_platform::i18n::Bundle;
use camstead_platform::logging::mask_email;
use chrono::{DateTime, Utc};

fn bundle() -> &'static Bundle {
    static BUNDLE: OnceLock<Bundle> = OnceLock::new();
    BUNDLE
        .get_or_init(|| Bundle::from_sources(camstead_platform::i18n_sources!("../email", ["en"])))
}

/// Who sends it, in every language.
pub const SENDER_LINE: &str = "Camstead";

/// The hub setup page the §8 email links to. Fixed here: nothing in the
/// request can change it.
pub const HUB_SETUP_URL: &str = "https://mycamstead.com/hub";

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HomeEmail {
    /// Someone reset the camera and added it to their home (§3).
    TakenOver { camera_name: String },
    /// Someone asked to see the camera (§3).
    JoinRequested { camera_name: String },
    /// Someone asked to join the home (§2a).
    HomeRequested { home_name: String },
    /// The account asked for the hub setup link (§8). Nothing in it comes
    /// from the request.
    HubSetup,
}

impl HomeEmail {
    pub fn kind(&self) -> &'static str {
        match self {
            HomeEmail::TakenOver { .. } => "takenOver",
            HomeEmail::JoinRequested { .. } => "joinRequested",
            HomeEmail::HomeRequested { .. } => "homeRequested",
            HomeEmail::HubSetup => "hubSetup",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Rendered {
    pub subject: String,
    pub text: String,
    pub html: String,
}

fn html_escape(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

/// The email in `locale` (any tag; English for now).
pub fn render(email: &HomeEmail, locale: &str) -> Rendered {
    let b = bundle();
    // `{camera}` in the texts; the home's name for a home.
    let (prefix, camera) = match email {
        HomeEmail::TakenOver { camera_name } => ("takenOver", camera_name),
        HomeEmail::JoinRequested { camera_name } => ("join", camera_name),
        HomeEmail::HomeRequested { home_name } => ("joinHome", home_name),
        HomeEmail::HubSetup => return render_hub_setup(locale),
    };
    let text_for = |camera: &str| {
        let mut p = BTreeMap::new();
        p.insert("camera".to_string(), camera.to_string());
        p.insert("home".to_string(), camera.to_string());
        move |k: &str| b.text(locale, &format!("{prefix}.{k}"), &p)
    };
    let t = text_for(camera);
    let h = text_for(&html_escape(camera));
    let last = match email {
        HomeEmail::TakenOver { .. } => "check",
        _ => "expires",
    };
    Rendered {
        subject: t("subject"),
        text: format!(
            "{}\n\n{}\n{}\n\n{SENDER_LINE}",
            t("heading"),
            t("body"),
            t(last)
        ),
        html: format!(
            "<div style=\"font-family:-apple-system,Segoe UI,Roboto,sans-serif;color:#10201E\">\
             <p style=\"font-size:20px;font-weight:700;color:#0D9488\">{}</p>\
             <p>{}</p>\
             <p style=\"color:#4B5F5C\">{}</p>\
             <p style=\"color:#8A9A97;font-size:12px\">{SENDER_LINE}</p></div>",
            // The templates are ours; only `{camera}` came from a person,
            // and it is escaped.
            h("heading"),
            h("body"),
            h(last),
        ),
    }
}

/// §8: the setup page's link and four steps, in the default theme's teal.
/// Every word is ours (the templates and [`HUB_SETUP_URL`]).
fn render_hub_setup(locale: &str) -> Rendered {
    let b = bundle();
    let with_link = |link: &str| {
        let mut p = BTreeMap::new();
        p.insert("link".to_string(), link.to_string());
        move |k: &str| b.text(locale, &format!("hubSetup.{k}"), &p)
    };
    let t = with_link(HUB_SETUP_URL);
    const STEPS: [&str; 4] = ["step1", "step2", "step3", "step4"];
    let text_steps: Vec<String> = STEPS
        .iter()
        .enumerate()
        .map(|(i, k)| format!("{}. {}", i + 1, t(k)))
        .collect();
    // The link goes in as a placeholder after the template is escaped, so
    // the anchor is the only markup.
    let anchor = format!(
        "<a href=\"{HUB_SETUP_URL}\" style=\"color:#0D9488;font-weight:700\">{HUB_SETUP_URL}</a>"
    );
    let html_steps: String = STEPS
        .iter()
        .map(|k| {
            let raw = b.get(locale, &format!("hubSetup.{k}")).unwrap_or_default();
            let mut p = BTreeMap::new();
            p.insert("link".to_string(), anchor.clone());
            let line = camstead_platform::i18n::fill(&html_escape(raw), &p);
            format!("<li style=\"margin-bottom:8px\">{line}</li>")
        })
        .collect();
    Rendered {
        subject: t("subject"),
        text: format!(
            "{}\n\n{}\n\n{}\n\n{}\n\n{SENDER_LINE}",
            t("heading"),
            text_steps.join("\n"),
            t("android"),
            t("asked"),
        ),
        html: format!(
            "<div style=\"font-family:-apple-system,Segoe UI,Roboto,sans-serif;color:#10201E\">\
             <p style=\"font-size:20px;font-weight:700;color:#0D9488\">{}</p>\
             <ol style=\"padding-left:20px\">{html_steps}</ol>\
             <p>{}</p>\
             <p style=\"color:#4B5F5C\">{}</p>\
             <p style=\"color:#8A9A97;font-size:12px\">{SENDER_LINE}</p></div>",
            html_escape(&t("heading")),
            html_escape(&t("android")),
            html_escape(&t("asked")),
        ),
    }
}

#[async_trait]
pub trait HomeMail: Send + Sync {
    async fn send(&self, to: &str, email: &HomeEmail, locale: &str) -> Result<(), ApiError>;
}

/// A sent email, as [`FakeHomeMail`] keeps it.
#[derive(Debug, Clone)]
pub struct SentHomeEmail {
    pub to: String,
    pub kind: &'static str,
    pub subject: String,
    pub text: String,
    pub at: DateTime<Utc>,
}

/// Keeps emails in memory; the local server shows them at
/// `/_local/home-mail?email=`.
#[derive(Default)]
pub struct FakeHomeMail {
    sent: Mutex<Vec<SentHomeEmail>>,
}

impl FakeHomeMail {
    pub fn new() -> Self {
        Self::default()
    }

    /// Every email sent, oldest first.
    pub fn all(&self) -> Vec<SentHomeEmail> {
        self.sent.lock().map(|v| v.clone()).unwrap_or_default()
    }

    /// Emails sent to `email`, oldest first.
    pub fn sent_to(&self, email: &str) -> Vec<SentHomeEmail> {
        let email = email.trim().to_lowercase();
        self.sent
            .lock()
            .map(|v| v.iter().filter(|s| s.to == email).cloned().collect())
            .unwrap_or_default()
    }
}

#[async_trait]
impl HomeMail for FakeHomeMail {
    async fn send(&self, to: &str, email: &HomeEmail, locale: &str) -> Result<(), ApiError> {
        let r = render(email, locale);
        if let Ok(mut v) = self.sent.lock() {
            v.push(SentHomeEmail {
                to: to.trim().to_lowercase(),
                kind: email.kind(),
                subject: r.subject,
                text: r.text,
                at: Utc::now(),
            });
        }
        tracing::info!(to = %mask_email(to), kind = email.kind(), "fake mailer: home email sent");
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_locale_has_every_string() {
        assert!(bundle().check().is_empty(), "{:?}", bundle().check());
    }

    #[test]
    fn emails_name_the_camera_and_nothing_else() {
        let r = render(
            &HomeEmail::TakenOver {
                camera_name: "Front <Door>".into(),
            },
            "en",
        );
        assert_eq!(r.subject, "Your camera moved to another home");
        assert!(r.text.starts_with("Front <Door> was reset"));
        assert!(r.html.contains("Front &lt;Door&gt; was reset"));
        assert!(!r.html.contains("<Door>"));
        let r = render(
            &HomeEmail::JoinRequested {
                camera_name: "Porch".into(),
            },
            "pt-BR",
        );
        assert_eq!(r.subject, "Someone asked to join");
        assert!(r.text.contains("Someone asked to see Porch."));
        assert!(r.text.contains("7 days"));
    }

    /// contracts/homes.md §2a: the home's own name, and where to answer.
    #[test]
    fn a_request_to_join_a_home_says_where_to_answer() {
        let r = render(
            &HomeEmail::HomeRequested {
                home_name: "Lake <House>".into(),
            },
            "en",
        );
        assert_eq!(r.subject, "Someone wants to join Lake <House>");
        assert!(r.text.contains("Settings, Account, Requests"));
        assert!(r.text.contains("Only approve people you know."));
        assert!(r.html.contains("Lake &lt;House&gt;"));
        assert!(!r.html.contains("<House>"));
    }

    /// contracts/homes.md §8, word for word.
    #[test]
    fn the_hub_setup_email_is_the_contracts() {
        let r = render(&HomeEmail::HubSetup, "en-US");
        assert_eq!(r.subject, "Set up your Camstead hub");
        assert_eq!(
            r.text,
            "Your hub, on a computer at home\n\n\
             1. On a computer that stays on at home, open https://mycamstead.com/hub\n\
             2. Follow the steps for your Mac, Windows PC or Linux.\n\
             3. Start the hub. It shows a QR code.\n\
             4. In the Camstead app, tap Pair hub and scan the code.\n\n\
             An old Android phone can be the hub too. The page shows how.\n\n\
             You asked for this email in the Camstead app.\n\n\
             Camstead"
        );
        // One link, ours, and the only markup inside the steps.
        assert_eq!(r.html.matches("<a ").count(), 1);
        assert!(r.html.contains("href=\"https://mycamstead.com/hub\""));
        assert_eq!(r.html.matches("<li").count(), 4);
        assert!(!r.html.contains("{link}"));
    }
}
