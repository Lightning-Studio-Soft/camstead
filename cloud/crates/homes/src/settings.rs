//! §5 settings sync (Plus; `contracts/homes.md`): one JSON object per
//! account, written with the revision it was read at, so two phones never
//! overwrite each other silently.

use camstead_domain::homes::{SettingsPut, SyncedSettings};
use camstead_domain::plans::Entitlements;
use camstead_platform::Response;
use camstead_platform::body::json;
use camstead_platform::error::{ApiError, ErrorCode};
use camstead_platform::router::no_content;

use crate::C;
use crate::store::SettingsRecord;

pub fn includes_sync(e: &Entitlements) -> bool {
    e.features.settings_sync && e.is_paid()
}

async fn allowed(ctx: &C) -> Result<String, ApiError> {
    let st = &ctx.state;
    let me = st.account(ctx)?;
    let plan = st.entitlements.entitlements(&me.user_id).await?;
    if !includes_sync(&plan) {
        return Err(ApiError::new(ErrorCode::PlanRequired));
    }
    Ok(me.user_id)
}

fn view(rec: Option<SettingsRecord>) -> SyncedSettings {
    match rec {
        Some(r) => SyncedSettings {
            settings: Some(r.settings),
            revision: r.revision,
            updated_at: Some(r.updated_at),
        },
        None => SyncedSettings {
            settings: None,
            revision: 0,
            updated_at: None,
        },
    }
}

/// `GET /v1/me/settings`.
pub async fn read(ctx: C) -> Result<Response, ApiError> {
    let account = allowed(&ctx).await?;
    json(&view(ctx.state.store.settings(&account).await?))
}

/// `PUT /v1/me/settings`: `409 conflict` when another phone wrote since
/// `revision`.
pub async fn write(ctx: C) -> Result<Response, ApiError> {
    let account = allowed(&ctx).await?;
    let st = &ctx.state;
    let req: SettingsPut = ctx.json()?;
    if !req.settings.is_object() {
        return Err(ApiError::bad_request("settings must be an object"));
    }
    let size = serde_json::to_vec(&req.settings)
        .map_err(ApiError::internal)?
        .len();
    if size > st.limits.settings_max_bytes {
        return Err(ApiError::new(ErrorCode::PayloadTooLarge));
    }
    let rec = SettingsRecord {
        account_id: account,
        settings: req.settings,
        revision: req.revision + 1,
        updated_at: st.now(),
    };
    if !st.store.put_settings(&rec, req.revision).await? {
        return Err(ApiError::with_message(
            ErrorCode::Conflict,
            "Another phone changed the settings: read them again",
        ));
    }
    json(&view(Some(rec)))
}

/// `DELETE /v1/me/settings`: sync was turned off. Any plan: what an ended
/// one left goes too. Always `204`.
pub async fn remove(ctx: C) -> Result<Response, ApiError> {
    let st = &ctx.state;
    let me = st.account(&ctx)?;
    st.store.delete_settings(&me.user_id).await?;
    no_content()
}
