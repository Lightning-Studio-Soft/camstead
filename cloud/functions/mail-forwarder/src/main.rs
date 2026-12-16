//! `mail-forwarder` Lambda (prod): mail to support@ → the support inbox
//! (SSM `/camstead/{env}/support/inbox`), with the sender as Reply-To. See
//! `src/lib.rs` for the rewrite.
//!
//! Env: MAIL_BUCKET, MAIL_OBJECT_PREFIX (the S3 receipt action's), SUPPORT_ADDRESS.

use aws_sdk_sesv2::primitives::Blob;
use aws_sdk_sesv2::types::{Destination, EmailContent, RawMessage};
use camstead_aws::config::{Ssm, aws_config, ssm_prefix};
use camstead_platform::config::Env;
use lambda_runtime::{LambdaEvent, service_fn};
use serde_json::Value;

#[tokio::main]
async fn main() -> Result<(), lambda_runtime::Error> {
    camstead_platform::logging::init();
    let aws = aws_config().await;
    let inbox = Ssm::new(&aws)
        .get(&format!("{}/support/inbox", ssm_prefix(Env::from_env())))
        .await
        .map_err(|e| e.message)?
        .ok_or("missing SSM support/inbox")?;
    let bucket = std::env::var("MAIL_BUCKET")?;
    let prefix = std::env::var("MAIL_OBJECT_PREFIX").unwrap_or_default();
    let address =
        std::env::var("SUPPORT_ADDRESS").unwrap_or_else(|_| "support@mycamstead.com".into());
    let s3 = aws_sdk_s3::Client::new(&aws);
    let ses = aws_sdk_sesv2::Client::new(&aws);
    lambda_runtime::run(service_fn(move |event: LambdaEvent<Value>| {
        let (s3, ses) = (s3.clone(), ses.clone());
        let (inbox, bucket, prefix, address) = (
            inbox.clone(),
            bucket.clone(),
            prefix.clone(),
            address.clone(),
        );
        async move {
            let Some(id) = mail_forwarder::message_id(&event.payload) else {
                tracing::error!("no SES messageId in the event");
                return Ok::<_, lambda_runtime::Error>(());
            };
            if mail_forwarder::spam_or_virus_failed(&event.payload) {
                tracing::warn!(mail = id, "spam or virus verdict FAIL: not forwarded");
                return Ok(());
            }
            let key = format!("{prefix}{id}");
            let raw = s3
                .get_object()
                .bucket(&bucket)
                .key(&key)
                .send()
                .await?
                .body
                .collect()
                .await?
                .into_bytes();
            let rewritten = mail_forwarder::rewrite(&raw, &address);
            ses.send_email()
                .from_email_address(&address)
                .destination(Destination::builder().to_addresses(&inbox).build())
                .content(
                    EmailContent::builder()
                        .raw(RawMessage::builder().data(Blob::new(rewritten)).build()?)
                        .build(),
                )
                .send()
                .await?;
            tracing::info!(mail = id, "forwarded to the support inbox");
            Ok(())
        }
    }))
    .await
}
