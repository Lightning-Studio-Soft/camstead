//! `recording-sweep` Lambda: what is deleted on a schedule (EventBridge).
//!
//! - Homes (`camstead_homes::sweep`). Daily: hub backups past their 90
//!   days. Hourly (`{"only":"purges"}`) and daily: deleted accounts' alert
//!   history.
//! - Cloud recording (`camstead_recording::sweep`). Daily: decides every
//!   account with plans again (a lapse retires its prefixes) and deletes
//!   retired prefixes past their `deleteAt` from the R2 bucket, after the
//!   purge pass. Hourly: the purge pass alone, deleting deleted accounts'
//!   clips. Without `cloudflare/r2` this part does nothing.
//!
//! Each runs even when the other fails; the run fails if either did.

use std::sync::Arc;

use lambda_runtime::{LambdaEvent, service_fn};
use serde_json::{Value, json};

#[tokio::main]
async fn main() -> Result<(), lambda_runtime::Error> {
    camstead_platform::logging::init();
    let homes = Arc::new(camstead_wiring::homes_sweeper_aws().await);
    let recording = camstead_wiring::sweeper_aws().await?.map(Arc::new);
    lambda_runtime::run(service_fn(move |event: LambdaEvent<Value>| {
        let (homes, recording) = (homes.clone(), recording.clone());
        async move {
            let purges = event.payload["only"] == "purges";
            let homes = if purges {
                homes.run_purges().await
            } else {
                homes.run_once().await
            };
            if let Err(e) = &homes {
                tracing::error!(error = %e.message, "homes sweep failed");
            }
            let recording = match recording {
                None => {
                    tracing::info!("cloud recording isn't set up (cloudflare/r2)");
                    Value::Null
                }
                Some(s) if purges => {
                    serde_json::to_value(s.run_purges().await.map_err(|e| e.message)?)?
                }
                Some(s) => serde_json::to_value(s.run_once().await.map_err(|e| e.message)?)?,
            };
            let homes = homes.map_err(|e| e.message)?;
            Ok::<Value, lambda_runtime::Error>(json!({ "homes": homes, "recording": recording }))
        }
    }))
    .await
}
