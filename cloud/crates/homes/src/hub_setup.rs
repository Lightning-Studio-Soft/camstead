//! §8 emailing the hub setup link (`contracts/homes.md`, ADR 0103): the
//! app's Set up a hub → On a computer → Email me, signed in.
//!
//! The email goes to the account's own address only (the profile's, which
//! only a verified sign-in sets) and says only what the template says. The
//! request body is never read: nothing a caller sends can change who gets
//! it or what it says.

use camstead_domain::homes::HubSetupEmailSent;
use camstead_platform::Response;
use camstead_platform::body::json_status;
use camstead_platform::error::{ApiError, ErrorCode};
use camstead_platform::logging::mask_email;
use http::StatusCode;

use crate::C;
use crate::mail::HomeEmail;

/// `POST /v1/me/hub-setup-email` (signed in) → `202 HubSetupEmailSent`.
pub async fn email(ctx: C) -> Result<Response, ApiError> {
    let st = &ctx.state;
    let me = st.account(&ctx)?;
    let now = st.clock.now_secs();
    st.rate
        .hit(
            "hub_setup_email_ip",
            ctx.source_ip(),
            st.limits.hub_setup_emails_per_ip_hour,
            3600,
            now,
        )
        .await?;
    let to = st
        .accounts
        .email(&me.user_id)
        .await?
        .map(|e| e.trim().to_string())
        .filter(|e| e.contains('@'))
        .ok_or_else(|| ApiError::new(ErrorCode::NoEmail))?;
    // UTC days: the window is the day since the epoch.
    st.rate
        .hit(
            "hub_setup_email",
            &me.user_id,
            st.limits.hub_setup_emails_per_day,
            86_400,
            now,
        )
        .await?;
    let sent_to = mask_email(&to);
    st.mail
        .send(&to, &HomeEmail::HubSetup, ctx.locale())
        .await?;
    tracing::info!(account = %me.user_id, to = %sent_to, "hub setup email sent");
    json_status(StatusCode::ACCEPTED, &HubSetupEmailSent { sent_to })
}
