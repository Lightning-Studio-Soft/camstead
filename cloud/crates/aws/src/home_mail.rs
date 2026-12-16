//! The homes service's emails through Amazon SES v2
//! (`camstead_homes::HomeMail`; the text is `camstead_homes::mail::render`).

use async_trait::async_trait;
use aws_sdk_sesv2::types::{Body, Content, Destination, EmailContent, Message};
use camstead_homes::mail::{HomeEmail, HomeMail, render};
use camstead_platform::error::ApiError;
use camstead_platform::logging::mask_email;

pub struct SesHomeMail {
    client: aws_sdk_sesv2::Client,
    from: String,
}

impl SesHomeMail {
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
impl HomeMail for SesHomeMail {
    async fn send(&self, to: &str, email: &HomeEmail, locale: &str) -> Result<(), ApiError> {
        let r = render(email, locale);
        let message = Message::builder()
            .subject(content(&r.subject)?)
            .body(
                Body::builder()
                    .text(content(&r.text)?)
                    .html(content(&r.html)?)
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
            .map_err(|e| {
                ApiError::provider(format!("ses {} to {}: {e:?}", email.kind(), mask_email(to)))
            })?;
        Ok(())
    }
}
