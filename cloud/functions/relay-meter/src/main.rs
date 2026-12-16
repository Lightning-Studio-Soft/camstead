//! `relay-meter` Lambda: the relay metering pass (EventBridge
//! schedule; `camstead_metering::poller`). Reads Cloudflare usage per hub,
//! revokes credentials past the allowance and control budget, and runs the
//! monthly budget guard. Without the Cloudflare parameter it does nothing.

use std::sync::Arc;

use lambda_runtime::{LambdaEvent, service_fn};
use serde_json::Value;

#[tokio::main]
async fn main() -> Result<(), lambda_runtime::Error> {
    camstead_platform::logging::init();
    let poller = camstead_wiring::poller_aws().await?.map(Arc::new);
    lambda_runtime::run(service_fn(move |_event: LambdaEvent<Value>| {
        let poller = poller.clone();
        async move {
            let Some(poller) = poller else {
                tracing::info!("no TURN provider set up (cloudflare/turn); nothing to meter");
                return Ok::<Value, lambda_runtime::Error>(Value::Null);
            };
            let report = poller.run_once().await.map_err(|e| e.message)?;
            Ok(serde_json::to_value(report)?)
        }
    }))
    .await
}
