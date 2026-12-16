//! `rendezvous-ws` Lambda: the API Gateway WebSocket API's `$connect`,
//! `$disconnect` and `$default` routes (contracts/signaling.md). Needs no
//! signing keys: hubs authenticate with their own Ed25519 key.

#[tokio::main]
async fn main() -> Result<(), lambda_runtime::Error> {
    camstead_platform::logging::init();
    camstead_aws::rendezvous_ws::run().await
}
