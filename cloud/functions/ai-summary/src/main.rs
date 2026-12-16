//! `ai-summary` Lambda: Cloud AI's hourly pass (EventBridge schedule; ADR
//! 0116, `camstead_cloud_ai::SummaryJob`). Collects the daily summaries the
//! Message Batches API has finished and starts one batch for the homes that
//! are due. Without `anthropic/api_key` it does nothing.

use std::sync::Arc;

use lambda_runtime::{LambdaEvent, service_fn};
use serde_json::Value;

#[tokio::main]
async fn main() -> Result<(), lambda_runtime::Error> {
    camstead_platform::logging::init();
    let job = camstead_wiring::ai_summary_aws().await?.map(Arc::new);
    lambda_runtime::run(service_fn(move |_event: LambdaEvent<Value>| {
        let job = job.clone();
        async move {
            let Some(job) = job else {
                tracing::info!("Cloud AI isn't set up (anthropic/api_key); nothing to summarize");
                return Ok::<Value, lambda_runtime::Error>(Value::Null);
            };
            let report = job.run().await.map_err(|e| e.message)?;
            Ok(serde_json::to_value(report)?)
        }
    }))
    .await
}
