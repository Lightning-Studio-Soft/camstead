//! `auth-api` Lambda: /v1/auth/*, /v1/me*, /.well-known/jwks.json.

use std::sync::Arc;

use camstead_aws::Shared;
use camstead_platform::App;

#[tokio::main]
async fn main() -> Result<(), lambda_http::Error> {
    camstead_platform::logging::init();
    let shared = Shared::from_aws().await?;
    let auth = Arc::new(camstead_wiring::auth_state_aws(&shared).await?);
    camstead_aws::lambda::run(App::new().mount(camstead_auth::router(auth).into_service())).await
}
