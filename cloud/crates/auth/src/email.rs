//! Sending sign-in codes: SES v2 in AWS, an in-memory outbox locally.

use std::collections::BTreeMap;
use std::sync::{Mutex, OnceLock};

use async_trait::async_trait;
use aws_sdk_sesv2::types::{Body, Content, Destination, EmailContent, Message};
use camstead_platform::error::ApiError;
use camstead_platform::i18n::Bundle;
use camstead_platform::logging::mask_email;
use chrono::{DateTime, Utc};

fn bundle() -> &'static Bundle {
    static BUNDLE: OnceLock<Bundle> = OnceLock::new();
    BUNDLE
        .get_or_init(|| Bundle::from_sources(camstead_platform::i18n_sources!("../email", ["en"])))
}

/// Who sends the email, in every language (names aren't translated).
pub const SENDER_LINE: &str = "Camstead";

/// The sign-in email in `locale` (resolved with fallbacks to English).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CodeEmail {
    pub subject: String,
    pub text: String,
    pub html: String,
}

pub fn render_code_email(code: &str, locale: &str) -> CodeEmail {
    let b = bundle();
    let mut p = BTreeMap::new();
    p.insert("code".to_string(), code.to_string());
    let t = |k: &str| b.text(locale, k, &p);
    let dir = if camstead_platform::locale::is_rtl(camstead_platform::locale::normalize(locale)) {
        "rtl"
    } else {
        "ltr"
    };
    // Email clients ignore app themes; the colors are the default theme's
    // teal and neutrals.
    CodeEmail {
        subject: t("subject"),
        text: format!(
            "{}\n{}\n\n{}\n\n{SENDER_LINE}",
            t("intro"),
            t("expires"),
            t("ignore")
        ),
        html: format!(
            "<div dir=\"{dir}\" style=\"font-family:-apple-system,Segoe UI,Roboto,sans-serif;color:#10201E\">\
             <p>{}</p>\
             <p dir=\"ltr\" style=\"font-size:32px;font-weight:800;letter-spacing:6px;color:#0D9488\">{code}</p>\
             <p style=\"color:#4B5F5C\">{} {}</p>\
             <p dir=\"ltr\" style=\"color:#8A9A97;font-size:12px\">{}</p></div>",
            html_escape(&t("heading")),
            html_escape(&t("expires")),
            html_escape(&t("ignore")),
            html_escape(SENDER_LINE),
        ),
    }
}

fn html_escape(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

#[async_trait]
pub trait Mailer: Send + Sync {
    /// Sends the sign-in code in the caller's language (`locale` is any tag).
    async fn send_code(&self, to: &str, code: &str, locale: &str) -> Result<(), ApiError>;
}

/// Amazon SES v2.
pub struct SesMailer {
    client: aws_sdk_sesv2::Client,
    from: String,
}

impl SesMailer {
    pub fn new(client: aws_sdk_sesv2::Client, from: impl Into<String>) -> Self {
        Self {
            client,
            from: from.into(),
        }
    }
}

fn content(s: &str) -> Result<Content, ApiError> {
    Content::builder()
        .data(s)
        .charset("UTF-8")
        .build()
        .map_err(ApiError::internal)
}

#[async_trait]
impl Mailer for SesMailer {
    async fn send_code(&self, to: &str, code: &str, locale: &str) -> Result<(), ApiError> {
        let email = render_code_email(code, locale);
        let message = Message::builder()
            .subject(content(&email.subject)?)
            .body(
                Body::builder()
                    .text(content(&email.text)?)
                    .html(content(&email.html)?)
                    .build(),
            )
            .build();
        self.client
            .send_email()
            .from_email_address(&self.from)
            .destination(Destination::builder().to_addresses(to).build())
            .content(EmailContent::builder().simple(message).build())
            .send()
            .await
            .map_err(|e| ApiError::provider(format!("ses send to {}: {e:?}", mask_email(to))))?;
        Ok(())
    }
}

/// A sent code, as kept by [`FakeMailer`].
#[derive(Debug, Clone)]
pub struct SentCode {
    pub to: String,
    pub code: String,
    pub at: DateTime<Utc>,
    /// Resolved locale the email was rendered in.
    pub locale: String,
    pub subject: String,
    pub text: String,
}

/// Keeps codes in memory; the local server exposes them at `/_local/outbox`.
#[derive(Default)]
pub struct FakeMailer {
    sent: Mutex<Vec<SentCode>>,
}

impl FakeMailer {
    pub fn new() -> Self {
        Self::default()
    }

    /// Codes sent to `email`, newest last.
    pub fn codes_for(&self, email: &str) -> Vec<SentCode> {
        let email = email.trim().to_lowercase();
        self.sent
            .lock()
            .map(|v| v.iter().filter(|s| s.to == email).cloned().collect())
            .unwrap_or_default()
    }
}

#[async_trait]
impl Mailer for FakeMailer {
    async fn send_code(&self, to: &str, code: &str, locale: &str) -> Result<(), ApiError> {
        let email = render_code_email(code, locale);
        if let Ok(mut v) = self.sent.lock() {
            v.push(SentCode {
                to: to.to_string(),
                code: code.to_string(),
                at: Utc::now(),
                locale: camstead_platform::locale::normalize(locale).to_string(),
                subject: email.subject,
                text: email.text,
            });
        }
        tracing::info!(to = %mask_email(to), "fake mailer: code sent");
        Ok(())
    }
}

/// Lowercases and trims; `None` if it doesn't look like an address.
pub fn normalize_email(raw: &str) -> Option<String> {
    let e = raw.trim().to_lowercase();
    let (local, domain) = e.split_once('@')?;
    let ok = !local.is_empty()
        && domain.contains('.')
        && !domain.starts_with('.')
        && !domain.ends_with('.')
        && e.len() <= 254
        && !e
            .chars()
            .any(|c| c.is_whitespace() || c == ',' || c == ';' || c == '<' || c == '>')
        && !domain.contains('@');
    ok.then_some(e)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_locale_has_every_email_string() {
        let problems = bundle().check();
        assert!(problems.is_empty(), "{problems:#?}");
    }

    #[test]
    fn code_email_renders_in_english_with_fallback() {
        let en = render_code_email("424242", "en-US");
        assert_eq!(en.subject, "424242 is your Camstead code");
        assert!(en.text.starts_with("Your sign-in code is 424242."));
        assert!(en.text.ends_with(SENDER_LINE));
        assert!(en.html.contains("424242") && en.html.contains("dir=\"ltr\""));
        // Unsupported languages: English (Camstead is English-only for now).
        assert_eq!(
            render_code_email("1", "de-DE").subject,
            "1 is your Camstead code"
        );
        assert!(render_code_email("1", "ar").html.contains("dir=\"ltr\""));
    }

    #[test]
    fn email_normalization() {
        assert_eq!(
            normalize_email("  Alex@Example.COM "),
            Some("alex@example.com".into())
        );
        assert_eq!(normalize_email("a@b"), None);
        assert_eq!(normalize_email("a b@c.com"), None);
        assert_eq!(normalize_email("@c.com"), None);
        assert_eq!(normalize_email("a@@c.com"), None);
    }
}
